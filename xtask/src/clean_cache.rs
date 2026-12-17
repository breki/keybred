//! `cargo xtask clean-cache` -- drop stale incremental
//! cache contents without forcing a full clean.
//!
//! Long-lived projects accumulate large
//! `target/{debug,release}/incremental/` directories
//! even when incremental compilation is disabled in the
//! current profile (cargo still walks them on every
//! build for fingerprint validation, which on Windows +
//! antivirus is real overhead).
//!
//! This command empties the two incremental
//! subdirectories while preserving the dirs themselves
//! so cargo can refill them on the next build. Manual
//! invocation only -- never wire into builds or
//! deploys; auto-cleanup defeats incremental caching.
//!
//! Robustness notes:
//! - Symlinks and Windows directory junctions are
//!   unlinked, never followed. Without this guard a
//!   junction under `incremental/` could redirect
//!   `remove_dir_all` outside the workspace.
//! - Per-entry failures (locked files from AV scanners
//!   or rust-analyzer handles -- the very motivation
//!   for this tool) are collected and reported at the
//!   end, with a count per `io::ErrorKind`, rather than
//!   aborting the loop. The remaining
//!   entries and the second `incremental/` directory
//!   are still cleaned.

use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

use crate::helpers::workspace_root;

/// Incremental cache subdirectories under `target/`.
const INCREMENTAL_DIRS: &[&str] =
    &["target/debug/incremental", "target/release/incremental"];

/// Walk the incremental cache directories, delete their
/// contents, and report bytes freed per directory.
///
/// If any entry failed -- to be deleted, or to be measured
/// for its size, so one entry can appear twice -- prints the
/// errors after the summary, counted by kind first
/// (`tally`), and returns `Err` with a count. The
/// successful deletions are still applied -- this is a
/// "best effort, report what you couldn't do" tool.
pub fn clean_cache() -> Result<(), String> {
    let root = workspace_root();

    let mut total_freed: u64 = 0;
    let mut all_errors: Vec<EntryError> = Vec::new();

    for rel in INCREMENTAL_DIRS {
        let path = root.join(rel);
        if !path.exists() {
            println!("{rel:40} not present, skipping");
            continue;
        }
        let (freed, errors) = clear_dir_contents(&path)?;
        total_freed += freed;
        println!("{rel:40} freed {:>10}", fmt_bytes(freed));
        all_errors.extend(errors.into_iter().map(|e| e.under(rel)));
    }

    println!("{:40} {:>10}", "Total:", fmt_bytes(total_freed));

    if all_errors.is_empty() {
        Ok(())
    } else {
        eprintln!("\n{} entry/entries could not be deleted:", all_errors.len());
        eprintln!("  {}", tally(&all_errors));
        for e in &all_errors {
            eprintln!("  {}", e.text);
        }
        Err(format!("{} deletion error(s)", all_errors.len()))
    }
}

/// Delete every entry inside `dir`. The directory
/// itself is left intact so cargo can refill it on the
/// next build.
///
/// Returns `(bytes_freed, per_entry_errors)`. A failed
/// `read_dir` on `dir` itself is still a hard `Err` --
/// in that case nothing was cleaned. Once `read_dir`
/// succeeds, per-entry failures are collected and the
/// loop continues; this is what makes the tool useful
/// on Windows where AV or rust-analyzer can transiently
/// lock individual files.
///
/// Symlinks are unlinked (`remove_file` on Unix,
/// `remove_dir` with `remove_file` fallback on Windows
/// for directory junctions) rather than recursed into.
fn clear_dir_contents(dir: &Path) -> Result<(u64, Vec<EntryError>), String> {
    let mut freed = 0u64;
    let mut errors: Vec<EntryError> = Vec::new();

    let entries = fs::read_dir(dir)
        .map_err(|e| format!("read_dir {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                let what =
                    format_args!("read_dir entry under {}", dir.display());
                errors.push(EntryError::new(what, &e));
                continue;
            }
        };
        let path = entry.path();

        let file_type = match entry.file_type() {
            Ok(ft) => ft,
            Err(e) => {
                let what = format_args!("file_type {}", path.display());
                errors.push(EntryError::new(what, &e));
                continue;
            }
        };

        let (size, size_warnings) = dir_size(&path);
        // `dir_size` already names the failing path, which may lie
        // deeper than `path`, so nothing is added here.
        errors.extend(size_warnings);

        let outcome = delete_entry(&path, file_type);

        match outcome {
            Ok(()) => freed += size,
            Err(e) => {
                let what = format_args!("delete {}", path.display());
                errors.push(EntryError::new(what, &e));
            }
        }
    }

    Ok((freed, errors))
}

/// Remove a single entry without following symlinks
/// or Windows directory junctions.
///
/// `file_type` is captured from the `DirEntry` and
/// covers the common case (regular file / regular
/// dir / true symlink) with no extra syscall. On
/// Windows, when `file_type.is_symlink()` is false we
/// pay one extra `symlink_metadata` to inspect
/// `FILE_ATTRIBUTE_REPARSE_POINT` -- this is required
/// because `is_symlink()` is only set for
/// `IO_REPARSE_TAG_SYMLINK`, not directory junctions
/// (`mklink /J`), and without the check a junction
/// would fall into the `is_dir()` branch and
/// `remove_dir_all` would traverse it and delete the
/// *target* tree. On Unix the helper short-circuits
/// on `is_symlink()` alone, so no extra syscall.
///
/// Dispatch: reparse point / symlink -> unlink the
/// link itself; regular dir -> `remove_dir_all`;
/// otherwise -> `remove_file`.
///
/// On Windows, directory reparse points cannot be
/// removed via `remove_file`, so we try `remove_dir`
/// first and fall back to `remove_file` for file-style
/// links. On Unix, all symlinks unlink with
/// `remove_file`.
fn delete_entry(
    path: &Path,
    file_type: std::fs::FileType,
) -> Result<(), io::Error> {
    if is_reparse_or_symlink_path(path, file_type)? {
        #[cfg(windows)]
        {
            fs::remove_dir(path).or_else(|_| fs::remove_file(path))
        }
        #[cfg(not(windows))]
        {
            fs::remove_file(path)
        }
    } else if file_type.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

/// Path-based wrapper over `is_reparse_or_symlink_meta`
/// used by deletion. Avoids the extra
/// `symlink_metadata` call on Unix by short-circuiting
/// on `file_type.is_symlink()` directly.
///
/// The `Result` is load-bearing on Windows, where
/// `symlink_metadata` can fail, and one signature has to serve
/// both platforms because the caller propagates the error with
/// `?`. Off Windows the body never returns `Err`, which trips
/// `clippy::unnecessary_wraps` -- correct about the non-Windows
/// build, wrong about the function -- so the lint is scoped off
/// there and left active on Windows.
#[cfg_attr(not(windows), allow(clippy::unnecessary_wraps))]
fn is_reparse_or_symlink_path(
    path: &Path,
    file_type: std::fs::FileType,
) -> Result<bool, io::Error> {
    if file_type.is_symlink() {
        return Ok(true);
    }
    #[cfg(windows)]
    {
        let meta = fs::symlink_metadata(path)?;
        Ok(is_reparse_or_symlink_meta(&meta))
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Ok(false)
    }
}

/// Format a byte count as a human-readable string with
/// a binary unit suffix (`B`, `KiB`, `MiB`, `GiB`,
/// `TiB`). One decimal place above `B`.
fn fmt_bytes(bytes: u64) -> String {
    const UNITS: &[&str] = &["B", "KiB", "MiB", "GiB", "TiB"];
    // Cache sizes routinely sum into the tens-of-GB
    // range, well under f64's 2^52 mantissa headroom,
    // so precision loss is not a real concern here.
    #[allow(clippy::cast_precision_loss)]
    let mut v = bytes as f64;
    let mut idx = 0;
    while v >= 1024.0 && idx + 1 < UNITS.len() {
        v /= 1024.0;
        idx += 1;
    }
    if idx == 0 {
        format!("{bytes} {}", UNITS[0])
    } else {
        format!("{v:.1} {}", UNITS[idx])
    }
}

/// One entry `clean_cache` could not process -- deleting it, or
/// measuring it for `dir_size` -- with the kind of its `io::Error`
/// kept for the tally. `text` is the message without the cache-dir
/// prefix, which `under` adds before it is printed.
#[derive(Debug)]
struct EntryError {
    text: String,
    kind: io::ErrorKind,
}

impl fmt::Display for EntryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl EntryError {
    /// `<what>: <e>`.
    fn new(what: impl fmt::Display, e: &io::Error) -> Self {
        Self {
            text: format!("{what}: {e}"),
            kind: e.kind(),
        }
    }

    /// The same error, its text prefixed with the cache dir it is in.
    fn under(self, rel: &str) -> Self {
        Self {
            text: format!("{rel}: {}", self.text),
            ..self
        }
    }
}

/// `(3 PermissionDenied, 1 NotFound)`: the errors counted by kind, in
/// the order each kind first appears, so a run of transient Windows
/// locks reads differently from one real failure.
fn tally(errors: &[EntryError]) -> String {
    let mut counts: Vec<(io::ErrorKind, usize)> = Vec::new();
    for e in errors {
        match counts.iter_mut().find(|(k, _)| *k == e.kind) {
            Some((_, n)) => *n += 1,
            None => counts.push((e.kind, 1)),
        }
    }
    // The kind's `Debug` name is a label for people: Rust does not
    // promise it stays the same across versions, and nothing parses it.
    let parts: Vec<String> =
        counts.iter().map(|(k, n)| format!("{n} {k:?}")).collect();
    format!("({})", parts.join(", "))
}

/// Return `true` if `meta` describes a symlink (any
/// platform) or a Windows reparse point of any kind
/// (symlink or directory junction).
///
/// On non-Windows, `meta.file_type().is_symlink()` is
/// the authoritative answer. On Windows that flag is
/// only set for `IO_REPARSE_TAG_SYMLINK`, so directory
/// junctions (`IO_REPARSE_TAG_MOUNT_POINT`, created by
/// `mklink /J`) need the `FILE_ATTRIBUTE_REPARSE_POINT`
/// bit checked explicitly. Without this guard a
/// junction below `target/` could redirect a tree
/// walk or `remove_dir_all` outside the workspace.
fn is_reparse_or_symlink_meta(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        meta.file_type().is_symlink()
            || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

/// Recursive byte sum for a path. Symlinks and Windows
/// reparse points (directory junctions) are not
/// followed and contribute zero bytes -- defends
/// against symlink-loop stack blow-up, against
/// attributing target sizes to the source, and against
/// walking arbitrary external trees behind a
/// `mklink /J`.
///
/// Returns `(total_bytes, warnings)`; the caller counts the
/// warnings as failures, the same as a failed delete. Every failure
/// (including a failed `symlink_metadata` or
/// `read_dir` on `path` itself) is folded into the
/// warnings vector with its specific failing path
/// attached; this is the only error channel, so
/// callers handle warnings uniformly regardless of
/// recursion depth. Bytes from successfully walked
/// entries are still summed.
fn dir_size(path: &Path) -> (u64, Vec<EntryError>) {
    let mut warnings: Vec<EntryError> = Vec::new();
    let warn = |what: &str, e: &io::Error| {
        EntryError::new(format_args!("{}: {what}", path.display()), e)
    };

    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) => {
            warnings.push(warn("symlink_metadata", &e));
            return (0, warnings);
        }
    };

    if is_reparse_or_symlink_meta(&meta) {
        return (0, warnings);
    }
    if meta.is_file() {
        return (meta.len(), warnings);
    }

    let entries = match fs::read_dir(path) {
        Ok(e) => e,
        Err(e) => {
            warnings.push(warn("read_dir", &e));
            return (0, warnings);
        }
    };

    let mut total = 0u64;
    for entry in entries {
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                warnings.push(warn("read_dir entry", &e));
                continue;
            }
        };
        let (n, mut child_warnings) = dir_size(&entry.path());
        total += n;
        warnings.append(&mut child_warnings);
    }
    (total, warnings)
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::io::Write;
    use std::path::PathBuf;

    use super::*;

    /// Per-test scratch directory under the system temp.
    /// PID + a process-wide atomic counter keep parallel
    /// test runs from colliding without adding a
    /// `tempfile` dependency. The counter is shared across
    /// threads, so no per-thread id is needed. Cleanup is
    /// the caller's responsibility (best-effort
    /// `remove_dir_all` at end of test).
    fn temp_scratch(label: &str) -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, Ordering::SeqCst);
        let pid = std::process::id();
        let dir = std::env::temp_dir()
            .join(format!("rustbase-xtask-{label}-{pid}-{seq}"));
        fs::create_dir_all(&dir).unwrap_or_else(|e| {
            panic!("failed to create scratch dir {}: {e}", dir.display())
        });
        dir
    }

    #[test]
    fn clear_dir_contents_removes_files_and_subdirs_but_keeps_root() {
        let temp = temp_scratch("clean-cache-clear");
        let inc = temp.join("incremental");
        let nested = inc.join("crate-abc-123");
        fs::create_dir_all(&nested).unwrap();
        let payload = vec![0u8; 4096];
        File::create(nested.join("data.bin"))
            .unwrap()
            .write_all(&payload)
            .unwrap();
        File::create(inc.join("toplevel.bin"))
            .unwrap()
            .write_all(&payload)
            .unwrap();

        let (freed, errors) = clear_dir_contents(&inc).unwrap();

        assert!(
            errors.is_empty(),
            "no per-entry errors expected: {errors:?}"
        );
        assert!(
            freed >= 8192,
            "freed bytes ({freed}) should account for both 4 KiB files"
        );
        assert!(inc.exists(), "incremental/ itself must remain");
        assert_eq!(
            fs::read_dir(&inc).unwrap().count(),
            0,
            "incremental/ must be empty after clear"
        );

        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn clear_dir_contents_leaves_siblings_alone() {
        let temp = temp_scratch("clean-cache-siblings");
        let inc = temp.join("incremental");
        fs::create_dir_all(&inc).unwrap();
        File::create(inc.join("inside.bin")).unwrap();
        File::create(temp.join("outside.bin")).unwrap();
        let other = temp.join("other-dir");
        fs::create_dir_all(&other).unwrap();
        File::create(other.join("keep.bin")).unwrap();

        let (_freed, errors) = clear_dir_contents(&inc).unwrap();
        assert!(errors.is_empty(), "unexpected errors: {errors:?}");

        assert!(!inc.join("inside.bin").exists());
        assert!(
            temp.join("outside.bin").exists(),
            "files outside the target dir must not be touched"
        );
        assert!(
            other.join("keep.bin").exists(),
            "sibling directories must not be touched"
        );

        let _ = fs::remove_dir_all(temp);
    }

    /// If a symlink inside `incremental/` ever pointed at
    /// something outside the workspace, following it would
    /// be catastrophic. This test plants a sibling
    /// "outside" tree, symlinks to it from inside the
    /// scratch incremental dir, runs the cleaner, and
    /// asserts the symlink target's contents survive.
    ///
    /// Symlink creation on Windows requires elevated
    /// privileges or developer mode; the test best-efforts
    /// the link creation and skips silently if the OS
    /// refuses. The Unix path always runs.
    #[test]
    fn clear_dir_contents_does_not_follow_symlinks() {
        let temp = temp_scratch("clean-cache-symlink");
        let inc = temp.join("incremental");
        fs::create_dir_all(&inc).unwrap();

        let outside = temp.join("outside-tree");
        fs::create_dir_all(&outside).unwrap();
        File::create(outside.join("must-survive.bin"))
            .unwrap()
            .write_all(&[0u8; 64])
            .unwrap();

        let link_path = inc.join("link-to-outside");
        let link_ok = create_dir_symlink(&outside, &link_path);
        if !link_ok {
            // Best-effort: symlinks unavailable on this OS
            // or under this account. The non-symlink
            // behaviour is covered by the other tests.
            let _ = fs::remove_dir_all(&temp);
            return;
        }

        let (_freed, errors) = clear_dir_contents(&inc).unwrap();
        assert!(
            errors.is_empty(),
            "symlink unlink should succeed cleanly: {errors:?}"
        );
        assert!(
            outside.join("must-survive.bin").exists(),
            "files behind the symlink must NOT be deleted"
        );
        assert!(
            !link_path.exists(),
            "the symlink entry itself should be gone"
        );

        let _ = fs::remove_dir_all(temp);
    }

    #[cfg(unix)]
    fn create_dir_symlink(src: &Path, dst: &Path) -> bool {
        std::os::unix::fs::symlink(src, dst).is_ok()
    }

    #[cfg(windows)]
    fn create_dir_symlink(src: &Path, dst: &Path) -> bool {
        std::os::windows::fs::symlink_dir(src, dst).is_ok()
    }

    #[cfg(not(any(unix, windows)))]
    fn create_dir_symlink(_src: &Path, _dst: &Path) -> bool {
        false
    }

    /// Windows-only regression test: a directory
    /// junction (`mklink /J`) is a reparse point but
    /// not a true symlink, so `FileType::is_symlink()`
    /// returns `false` for it. Without the
    /// `is_reparse_or_symlink_path` guard the cleaner would
    /// fall into the `is_dir()` branch and
    /// `remove_dir_all` would traverse the junction
    /// and delete the target tree.
    ///
    /// Junctions, unlike symlinks, do not require
    /// elevation or developer mode to create on
    /// Windows, so this test runs unconditionally on
    /// Windows CI.
    #[cfg(windows)]
    #[test]
    fn clear_dir_contents_does_not_follow_junctions() {
        use std::process::Command;

        let temp = temp_scratch("clean-cache-junction");
        let inc = temp.join("incremental");
        fs::create_dir_all(&inc).unwrap();

        let outside = temp.join("outside-tree");
        fs::create_dir_all(&outside).unwrap();
        // Use a payload bigger than the junction
        // entry's plausible metadata size so the
        // `freed` upper-bound assertion below can
        // catch a regression that walks the target.
        File::create(outside.join("must-survive.bin"))
            .unwrap()
            .write_all(&vec![0u8; 65536])
            .unwrap();

        let junction = inc.join("junction-to-outside");

        // Guard against BatBadBut (CVE-2024-24576): the
        // `cmd /c` re-parser is sensitive to a handful
        // of metacharacters in args. `temp_dir()` is
        // user-controllable via `TMP`/`TEMP`, so refuse
        // to invoke `mklink` if either path embeds one.
        let unsafe_chars = ['&', '|', '<', '>', '^', '"', '%', '\n', '\r'];
        let safe = |p: &Path| {
            p.to_str()
                .is_some_and(|s| !s.chars().any(|c| unsafe_chars.contains(&c)))
        };
        if !(safe(&junction) && safe(&outside)) {
            let _ = fs::remove_dir_all(&temp);
            return;
        }

        let status = Command::new("cmd")
            .args([
                "/c",
                "mklink",
                "/J",
                junction.to_str().unwrap(),
                outside.to_str().unwrap(),
            ])
            .status();
        let junction_ok = matches!(status, Ok(s) if s.success());
        if !junction_ok {
            // mklink unavailable in this environment;
            // bail without failing.
            let _ = fs::remove_dir_all(&temp);
            return;
        }

        let (freed, errors) = clear_dir_contents(&inc).unwrap();
        assert!(
            errors.is_empty(),
            "junction unlink should succeed cleanly: {errors:?}"
        );
        assert!(
            outside.join("must-survive.bin").exists(),
            "files behind the junction must NOT be deleted"
        );
        // `Path::exists` follows reparse points, so an
        // existing-but-broken link would also report
        // false. `symlink_metadata` reports the link
        // entry directly: `Err` here means the entry
        // itself is gone.
        assert!(
            fs::symlink_metadata(&junction).is_err(),
            "the junction entry itself should be gone"
        );
        // If `dir_size` regressed and traversed the
        // junction, `freed` would include the 64 KiB
        // payload behind the target. Bound it well
        // below that.
        assert!(
            freed < 4096,
            "junction sizing must not walk the target \
             tree (freed = {freed})"
        );

        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn fmt_bytes_under_kib() {
        assert_eq!(fmt_bytes(0), "0 B");
        assert_eq!(fmt_bytes(512), "512 B");
        assert_eq!(fmt_bytes(1023), "1023 B");
    }

    #[test]
    fn the_tally_counts_each_kind_in_first_seen_order() {
        use io::ErrorKind::{NotFound, PermissionDenied};
        let err = |kind| EntryError {
            text: "x".into(),
            kind,
        };
        let errors =
            [err(PermissionDenied), err(NotFound), err(PermissionDenied)];
        assert_eq!(tally(&errors), "(2 PermissionDenied, 1 NotFound)");
    }

    #[test]
    fn a_dir_size_warning_keeps_its_kind_and_its_text() {
        let temp = temp_scratch("gone");
        let gone = temp.join("missing");
        let (_, warnings) = dir_size(&gone);
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].kind, io::ErrorKind::NotFound);
        let text = warnings[0].to_string();
        let head = format!("{}: symlink_metadata: ", gone.display());
        assert!(text.starts_with(&head), "{text}");
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn an_entry_error_reads_what_then_the_error_and_keeps_its_kind() {
        let e = io::Error::from(io::ErrorKind::NotFound);
        let what = format!("delete {}", Path::new("x").display());
        let entry = EntryError::new(what, &e);
        assert_eq!(entry.text, format!("delete x: {e}"));
        assert_eq!(entry.kind, io::ErrorKind::NotFound);
    }

    #[test]
    fn fmt_bytes_scaling() {
        assert_eq!(fmt_bytes(1024), "1.0 KiB");
        assert_eq!(fmt_bytes(1536), "1.5 KiB");
        assert_eq!(fmt_bytes(1024 * 1024), "1.0 MiB");
        assert_eq!(fmt_bytes(3 * 1024 * 1024 * 1024), "3.0 GiB");
    }
}
