//! Stage a verified binary and replace the old one after the GUI releases its lock.

use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use super::{ARCHIVE_LIMIT, UpdateError, archive_digest};

const EXE: &str = if cfg!(windows) {
    "keybred.exe"
} else {
    "keybred"
};
const HELPER: &str = if cfg!(windows) { "apply.exe" } else { "apply" };
const STAGE_PREFIX: &str = ".keybred-update-";
const LOCK: &str = ".keybred-update.lock";
const ERROR: &str = ".keybred-update.error";
const COMPLETE: &str = "completed";
pub(super) const MARKER: &str = ".keybred-production";
pub(super) const MARKER_CONTENT: &[u8] = b"Keybred production archive\n";
pub(super) const NOTICES: [&str; 2] = ["LICENSE", "THIRD-PARTY-LICENSES"];

pub(crate) struct StagedUpdate {
    stage: tempfile::TempDir,
    current_digest: String,
}

impl StagedUpdate {
    pub(crate) fn start(self) -> Result<(), UpdateError> {
        let mut command = Command::new(self.stage.path().join(HELPER));
        command.args(["--apply-release-update", &self.current_digest]);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        command.spawn()?;
        let _ = self.stage.keep();
        Ok(())
    }
}

pub(super) fn stage(
    archive: File,
    current: &Path,
) -> Result<StagedUpdate, UpdateError> {
    let folder = installation(current)?;
    let stage = tempfile::Builder::new()
        .prefix(STAGE_PREFIX)
        .tempdir_in(folder)?;
    let mut archive = zip::ZipArchive::new(archive)?;
    for name in [EXE, NOTICES[0], NOTICES[1]] {
        extract(&mut archive, name, &stage.path().join(name))?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(
            stage.path().join(EXE),
            fs::Permissions::from_mode(0o755),
        )?;
    }
    fs::copy(current, stage.path().join(HELPER))?;
    let current_digest = archive_digest(&File::open(current)?)?;
    Ok(StagedUpdate {
        stage,
        current_digest,
    })
}

fn extract(
    archive: &mut zip::ZipArchive<File>,
    name: &str,
    staged: &Path,
) -> Result<(), UpdateError> {
    let mut entry = archive.by_name(name)?;
    if !entry.is_file() || !(1..=ARCHIVE_LIMIT).contains(&entry.size()) {
        return Err(UpdateError::Invalid(
            "Update archive contains an invalid release file",
        ));
    }
    let mut target = File::create_new(staged)?;
    let size = entry.size();
    if io::copy(&mut (&mut entry).take(size + 1), &mut target)? != size {
        return Err(UpdateError::Invalid(
            "Update file size did not match the archive",
        ));
    }
    target.sync_all()?;
    Ok(())
}

fn installation(current: &Path) -> Result<&Path, UpdateError> {
    if current.file_name().and_then(std::ffi::OsStr::to_str) != Some(EXE) {
        return Err(UpdateError::Invalid(
            "Open GitHub to update this installation manually",
        ));
    }
    current
        .parent()
        .filter(|folder| {
            fs::read(folder.join(MARKER))
                .is_ok_and(|marker| marker == MARKER_CONTENT)
        })
        .ok_or(UpdateError::Invalid(
            "Open GitHub to update this installation manually",
        ))
}

fn lock_file(folder: &Path) -> io::Result<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(folder.join(LOCK))
}

/// Hold a shared installation lock until this Keybred process exits.
#[doc(hidden)]
pub fn hold_release_lock(daily: bool) -> Option<File> {
    if daily || !super::supported() {
        return None;
    }
    hold_lock(&std::env::current_exe().ok()?)
}

fn hold_lock(executable: &Path) -> Option<File> {
    let folder = installation(executable).ok()?;
    let file = lock_file(folder).ok()?;
    file.lock_shared().ok()?;
    clean_completed(folder);
    Some(file)
}

fn clean_completed(folder: &Path) {
    let Ok(items) = folder.read_dir() else { return };
    for item in items.flatten() {
        if item.file_name().to_string_lossy().starts_with(STAGE_PREFIX)
            && item.file_type().is_ok_and(|kind| kind.is_dir())
            && item.path().join(COMPLETE).is_file()
        {
            let _ = fs::remove_dir_all(item.path());
        }
    }
}

pub(crate) fn installation_can_update() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    installation(&exe).is_ok_and(|folder| lock_file(folder).is_ok())
}

pub(crate) fn last_failure() -> Option<String> {
    take_failure(&std::env::current_exe().ok()?)
}

fn take_failure(executable: &Path) -> Option<String> {
    let file = installation(executable).ok()?.join(ERROR);
    let message = fs::read_to_string(&file).ok()?;
    let _ = fs::remove_file(file);
    Some(message)
}

/// Internal command used by a staged copy of the running executable.
#[doc(hidden)]
pub fn release_update_helper(expected: &str) -> Result<(), UpdateError> {
    run_helper(&std::env::current_exe()?, expected, Duration::from_secs(30))
}

fn run_helper(
    helper: &Path,
    expected: &str,
    wait: Duration,
) -> Result<(), UpdateError> {
    let stage = helper
        .parent()
        .filter(|stage| {
            stage.file_name().is_some_and(|name| {
                name.to_string_lossy().starts_with(STAGE_PREFIX)
            })
        })
        .filter(|_| helper.file_name().is_some_and(|name| name == HELPER))
        .ok_or(UpdateError::Invalid("Invalid update helper location"))?;
    let folder = stage
        .parent()
        .ok_or(UpdateError::Invalid("Invalid update stage"))?;
    let current = folder.join(EXE);
    let outcome = install(stage, &current, expected, wait);
    if matches!(&outcome, Err(UpdateError::RecoveryRequired { .. })) {
        let _ = fs::remove_file(stage.join(COMPLETE));
    } else {
        let _ = fs::write(stage.join(COMPLETE), []);
    }
    if let Err(error) = &outcome {
        let _ = fs::write(folder.join(ERROR), error.to_string());
        // If another instance is still using the installation it can display
        // the failure at its next launch. Do not start a duplicate instance.
        if !matches!(
            error,
            UpdateError::InstallationBusy
                | UpdateError::InstallationChanged
                | UpdateError::RecoveryRequired { .. }
        ) {
            let _ = Command::new(&current).spawn();
        }
    }
    outcome
}

fn install(
    stage: &Path,
    current: &Path,
    digest: &str,
    wait: Duration,
) -> Result<(), UpdateError> {
    let folder = installation(current)?;
    let lock = lock_file(folder)?;
    let deadline = Instant::now() + wait;
    loop {
        match lock.try_lock() {
            Ok(()) => break,
            Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(TryLockError::WouldBlock) => {
                return Err(UpdateError::InstallationBusy);
            }
            Err(TryLockError::Error(error)) => return Err(error.into()),
        }
    }
    if archive_digest(&File::open(current)?)? != digest {
        return Err(UpdateError::InstallationChanged);
    }
    let previous = folder.join(format!("{EXE}.previous"));
    let backup = tempfile::NamedTempFile::new_in(folder)?;
    fs::copy(current, backup.path())?;
    backup.as_file().sync_all()?;
    backup.persist(&previous).map_err(|error| error.error)?;
    activate(stage, folder, current, &previous)
}

fn activate(
    stage: &Path,
    folder: &Path,
    current: &Path,
    previous: &Path,
) -> Result<(), UpdateError> {
    let mut replaced = Vec::new();
    let mut rollback_error = None;
    let outcome = (|| {
        for name in NOTICES {
            let installed = folder.join(name);
            let backup = stage.join(format!("{name}.previous"));
            let had_previous = match fs::copy(&installed, &backup) {
                Ok(_) => true,
                Err(error) if error.kind() == io::ErrorKind::NotFound => false,
                Err(error) => return Err(error),
            };
            replace(&stage.join(name), &installed)?;
            replaced.push((installed, backup, had_previous));
        }
        replace(&stage.join(EXE), current)?;
        if let Err(error) = Command::new(current).spawn() {
            rollback_error = replace(previous, current).err();
            return Err(error);
        }
        Ok(())
    })();
    if outcome.is_err()
        && let Err(error) = restore_notices(replaced)
    {
        rollback_error.get_or_insert(error);
    }
    if let Some(source) = rollback_error {
        return Err(UpdateError::RecoveryRequired {
            stage: stage.to_owned(),
            source,
        });
    }
    outcome.map_err(UpdateError::from)
}

fn restore_notices(replaced: Vec<(PathBuf, PathBuf, bool)>) -> io::Result<()> {
    let mut failure = None;
    for (installed, backup, had_previous) in replaced.into_iter().rev() {
        let outcome = if had_previous {
            replace(&backup, &installed)
        } else {
            fs::remove_file(installed)
        };
        if let Err(error) = outcome {
            failure.get_or_insert(error);
        }
    }
    failure.map_or(Ok(()), Err)
}

#[test]
fn rollback_restores_other_notices_even_if_one_backup_cannot_be_restored() {
    let root = tempfile::tempdir().unwrap();
    let licence = root.path().join("LICENSE");
    let licence_backup = root.path().join("LICENCE.previous");
    fs::write(&licence, b"new").unwrap();
    fs::write(&licence_backup, b"old").unwrap();
    let missing_backup = root.path().join("missing");
    let notices = root.path().join("THIRD-PARTY-LICENSES");
    assert!(
        restore_notices(vec![
            (licence.clone(), licence_backup, true),
            (notices, missing_backup, true),
        ])
        .is_err()
    );
    assert_eq!(fs::read(licence).unwrap(), b"old");
}

#[cfg(not(windows))]
fn replace(candidate: &Path, current: &Path) -> io::Result<()> {
    fs::rename(candidate, current)
}

#[cfg(windows)]
fn replace(candidate: &Path, current: &Path) -> io::Result<()> {
    // Windows can still hold the old executable shortly after the original
    // process releases the file lock during exit.
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match fs::rename(candidate, current) {
            Ok(()) => return Ok(()),
            Err(error)
                if error.kind() == io::ErrorKind::PermissionDenied
                    && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(error) => return Err(error),
        }
    }
}

#[test]
fn extraction_never_writes_archive_paths() {
    use std::io::Write as _;
    let root = tempfile::tempdir().unwrap();
    let mut zip = zip::ZipWriter::new(tempfile::tempfile().unwrap());
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored);
    zip.start_file("../unexpected", options).unwrap();
    zip.write_all(b"unexpected").unwrap();
    zip.start_file(EXE, options).unwrap();
    zip.write_all(b"replacement").unwrap();
    let mut zip = zip::ZipArchive::new(zip.finish().unwrap()).unwrap();
    let path = root.path().join(EXE);
    extract(&mut zip, EXE, &path).unwrap();
    assert_eq!(fs::read(path).unwrap(), b"replacement");
    assert_eq!(root.path().read_dir().unwrap().count(), 1);
}

#[test]
fn malformed_downloads_are_rejected_before_installation() {
    let root = tempfile::tempdir().unwrap();
    let current = root.path().join(EXE);
    fs::write(&current, b"old").unwrap();
    fs::write(root.path().join(MARKER), MARKER_CONTENT).unwrap();
    let mut zip = zip::ZipWriter::new(tempfile::tempfile().unwrap());
    zip.start_file(
        EXE,
        zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored),
    )
    .unwrap();
    assert!(stage(zip.finish().unwrap(), &current).is_err());
    assert!(stage(tempfile::tempfile().unwrap(), &current).is_err());
    assert!(
        stage(tempfile::tempfile().unwrap(), &root.path().join("renamed"))
            .is_err()
    );
    assert_eq!(fs::read(current).unwrap(), b"old");
}

#[test]
fn cleanup_preserves_pending_stages_and_consumes_failure_once() {
    let root = tempfile::tempdir().unwrap();
    let current = root.path().join(EXE);
    let completed = root.path().join(".keybred-update-finished");
    let pending = root.path().join(".keybred-update-pending");
    fs::create_dir(&completed).unwrap();
    fs::create_dir(&pending).unwrap();
    fs::write(root.path().join(MARKER), MARKER_CONTENT).unwrap();
    fs::write(completed.join(COMPLETE), []).unwrap();
    fs::write(root.path().join(ERROR), "Failed previously").unwrap();
    let lock = hold_lock(&current).unwrap();
    assert!(!completed.exists());
    assert!(pending.is_dir());
    assert_eq!(take_failure(&current).as_deref(), Some("Failed previously"));
    assert!(take_failure(&current).is_none());
    assert!(hold_release_lock(true).is_none());
    assert!(run_helper(&root.path().join(HELPER), "", Duration::ZERO).is_err());
    drop(lock);
}

#[cfg(unix)]
#[test]
fn installation_keeps_the_previous_build_and_rolls_back_if_launch_fails() {
    use std::{io::Write as _, os::unix::fs::PermissionsExt};
    let root = tempfile::tempdir().unwrap();
    let current = root.path().join(EXE);
    let old = b"#!/bin/sh\nexit 0\n";
    let new = b"#!/bin/sh\nexit 2\n";
    fs::write(root.path().join(MARKER), MARKER_CONTENT).unwrap();
    fs::write(&current, old).unwrap();
    let notices = root.path().join("THIRD-PARTY-LICENSES");
    fs::write(&notices, b"old notices").unwrap();
    fs::set_permissions(&current, fs::Permissions::from_mode(0o755)).unwrap();
    let prepare = |contents: &[u8]| {
        let mut writer = zip::ZipWriter::new(tempfile::tempfile().unwrap());
        writer
            .start_file(
                EXE,
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored),
            )
            .unwrap();
        writer.write_all(contents).unwrap();
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        writer.start_file("THIRD-PARTY-LICENSES", options).unwrap();
        writer.write_all(b"new notices").unwrap();
        writer.start_file("LICENSE", options).unwrap();
        writer.write_all(b"license text").unwrap();
        stage(writer.finish().unwrap(), &current).unwrap()
    };
    let invalid = prepare(b"#!/does/not/exist\n");
    assert!(
        run_helper(
            &invalid.stage.path().join(HELPER),
            &invalid.current_digest,
            Duration::from_secs(2)
        )
        .is_err()
    );
    assert_eq!(fs::read(&current).unwrap(), old);
    assert_eq!(fs::read(&notices).unwrap(), b"old notices");
    let valid = prepare(new);
    let helper = valid.stage.path().join(HELPER);
    let lock = hold_lock(&current).unwrap();
    assert!(matches!(
        run_helper(&helper, &valid.current_digest, Duration::ZERO),
        Err(UpdateError::InstallationBusy)
    ));
    drop(lock);
    assert!(matches!(
        run_helper(&helper, "stale", Duration::from_secs(2)),
        Err(UpdateError::InstallationChanged)
    ));
    assert!(take_failure(&current).is_some());
    assert_eq!(fs::read(&current).unwrap(), old);
    run_helper(&helper, &valid.current_digest, Duration::from_secs(2)).unwrap();
    assert_eq!(fs::read(&current).unwrap(), new);
    assert_eq!(fs::read(&notices).unwrap(), b"new notices");
    assert_eq!(
        fs::read(root.path().join(format!("{EXE}.previous"))).unwrap(),
        old
    );
    prepare(new).start().unwrap();
}
