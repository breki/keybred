//! Background sampling for the status bar.

use std::path::Path;
use std::process::Command;

use sysinfo::System;

use crate::session::find_path_executable;

#[derive(Default, PartialEq, Eq)]
pub(super) struct StatusData {
    pub(super) git: Option<String>,
    pub(super) cpu: Option<String>,
    pub(super) ram: Option<u8>,
    pub(super) disk: Option<u8>,
}

#[derive(Default)]
pub(super) struct StatusSampler {
    system: System,
    cpu_ready: bool,
}

impl StatusSampler {
    pub(super) fn sample(&mut self, directory: &Path) -> StatusData {
        self.system.refresh_cpu_usage();
        self.system.refresh_memory();
        let cpu = self
            .cpu_ready
            .then(|| format!("{:.0}", self.system.global_cpu_usage()));
        self.cpu_ready = !self.system.cpus().is_empty();
        let directory = directory
            .canonicalize()
            .unwrap_or_else(|_| directory.to_owned());
        StatusData {
            git: git_status(&directory),
            cpu,
            ram: percentage(
                self.system.used_memory(),
                self.system.total_memory(),
            ),
            disk: disk_usage(&directory),
        }
    }
}

#[cfg(unix)]
fn disk_usage(path: &Path) -> Option<u8> {
    let stats = rustix::fs::statvfs(path).ok()?;
    let used = stats.f_blocks.saturating_sub(stats.f_bfree);
    percentage(used, used.saturating_add(stats.f_bavail))
}

#[cfg(windows)]
fn disk_usage(path: &Path) -> Option<u8> {
    let path = path.to_string_lossy();
    let path = path
        .strip_prefix(r"\\?\")
        .unwrap_or(&path)
        .to_ascii_lowercase();
    sysinfo::Disks::new_with_refreshed_list()
        .iter()
        .filter(|disk| {
            let mount =
                disk.mount_point().to_string_lossy().to_ascii_lowercase();
            Path::new(&path).starts_with(mount)
        })
        .max_by_key(|disk| disk.mount_point().components().count())
        .and_then(|disk| {
            let total = disk.total_space();
            percentage(total.saturating_sub(disk.available_space()), total)
        })
}

fn percentage(used: u64, total: u64) -> Option<u8> {
    let total = u128::from(total);
    (u128::from(used) * 100 + total / 2)
        .checked_div(total)
        .map(|percent| u8::try_from(percent.min(100)).unwrap_or(100))
}

fn git_status(directory: &Path) -> Option<String> {
    let path = std::env::var_os("PATH")?;
    let mut command = Command::new(find_git(&path)?);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command
        .current_dir(directory)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_INDEX_FILE")
        .args([
            "--no-optional-locks",
            "-c",
            "core.fsmonitor=false",
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--no-ahead-behind",
            "--untracked-files=normal",
        ])
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| git_label(&output.stdout))
        .flatten()
}

fn find_git(path: &std::ffi::OsStr) -> Option<std::path::PathBuf> {
    let extension = if cfg!(windows) { "exe" } else { "" };
    find_path_executable(path, "git", &[extension])
}

fn git_label(output: &[u8]) -> Option<String> {
    let mut branch = None;
    let mut modified = false;
    for record in output
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty())
    {
        if let Some(head) = record.strip_prefix(b"# branch.head ") {
            branch = Some(String::from_utf8_lossy(head));
        } else if !record.starts_with(b"# ") {
            modified = true;
            break;
        }
    }
    let branch = branch?;
    let branch = if branch == "(detached)" {
        "detached HEAD"
    } else {
        &branch
    };
    let state = if modified { "Modified" } else { "Clean" };
    Some(format!("Git {branch} · {state}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_lookup_ignores_relative_path_entries() {
        let relative = std::env::join_paths([".", "./tools"]).unwrap();
        assert_eq!(find_git(&relative), None);
    }

    #[test]
    fn git_labels_cover_clean_dirty_and_detached_worktrees() {
        assert_eq!(
            git_label(b"# branch.head main\0# branch.upstream origin/main\0")
                .as_deref(),
            Some("Git main · Clean")
        );
        assert_eq!(
            git_label(b"# branch.head (detached)\0? file\0").as_deref(),
            Some("Git detached HEAD · Modified")
        );
        assert_eq!(
            git_label(b"# branch.oid (initial)\0# branch.head work\0? file\0")
                .as_deref(),
            Some("Git work · Modified")
        );
        assert_eq!(git_label(b""), None);
    }

    #[test]
    fn samples_a_local_worktree_and_reports_usage() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path();
        assert_eq!(git_status(path), None);
        let initialized = Command::new("git")
            .current_dir(path)
            .args(["init", "--quiet", "--initial-branch=sample"])
            .output()
            .unwrap();
        assert!(initialized.status.success());
        assert_eq!(git_status(path).as_deref(), Some("Git sample · Clean"));
        std::fs::write(path.join("new.txt"), "sample").unwrap();
        let values = StatusSampler::default().sample(path);
        assert_eq!(values.git.as_deref(), Some("Git sample · Modified"));
        assert_eq!(values.cpu, None);
        #[cfg(unix)]
        assert!(values.disk.is_some_and(|usage| usage <= 100));
        assert_eq!(percentage(1, 3), Some(33));
        assert_eq!(percentage(2, 3), Some(67));
        assert_eq!(percentage(0, 0), None);
        assert_eq!(percentage(u64::MAX, u64::MAX), Some(100));
    }
}
