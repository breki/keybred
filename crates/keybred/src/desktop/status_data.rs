//! Background sampling for the status bar.

use std::path::Path;
use std::process::Command;

use sysinfo::System;

use crate::session::find_path_executable;

#[derive(Default, PartialEq, Eq)]
pub(super) struct StatusData {
    pub(super) git: Option<GitStatus>,
    pub(super) cpu: Option<String>,
    pub(super) ram: Option<u8>,
    pub(super) disk: Option<u8>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct GitStatus {
    pub(super) worktree: String,
    pub(super) push: Option<String>,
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

fn git_status(directory: &Path) -> Option<GitStatus> {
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
            "--ahead-behind",
            "--untracked-files=normal",
        ])
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| parse_git_status(&output.stdout))
        .flatten()
}

fn find_git(path: &std::ffi::OsStr) -> Option<std::path::PathBuf> {
    let extension = if cfg!(windows) { "exe" } else { "" };
    find_path_executable(path, "git", &[extension])
}

fn parse_git_status(output: &[u8]) -> Option<GitStatus> {
    let mut branch = None;
    let mut upstream = false;
    let mut divergence = None;
    let mut modified = false;
    for record in output
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty())
    {
        if let Some(head) = record.strip_prefix(b"# branch.head ") {
            branch = Some(String::from_utf8_lossy(head));
        } else if record.starts_with(b"# branch.upstream ") {
            upstream = true;
        } else if let Some(counts) = record.strip_prefix(b"# branch.ab ") {
            divergence = branch_counts(counts);
        } else if !record.starts_with(b"# ") {
            modified = true;
            break;
        }
    }
    let branch = branch?;
    let state = if modified { "Modified" } else { "Clean" };
    if branch == "(detached)" {
        return Some(GitStatus {
            worktree: format!("Git detached HEAD · {state}"),
            push: None,
        });
    }
    let push = match (upstream, divergence) {
        (false, _) => "No upstream".into(),
        (true, None) => "Upstream unavailable".into(),
        (true, Some((0, 0))) => "Up to date".into(),
        (true, Some((ahead, 0))) => format!("Ahead {ahead}"),
        (true, Some((0, behind))) => format!("Behind {behind}"),
        (true, Some((ahead, behind))) => format!("Diverged ↑{ahead} ↓{behind}"),
    };
    Some(GitStatus {
        worktree: format!("Git {branch} · {state}"),
        push: Some(push),
    })
}

fn branch_counts(counts: &[u8]) -> Option<(u64, u64)> {
    let (ahead, behind) = std::str::from_utf8(counts).ok()?.split_once(' ')?;
    Some((
        ahead.strip_prefix('+')?.parse().ok()?,
        behind.strip_prefix('-')?.parse().ok()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_push_status_against_the_local_upstream_ref() {
        let branch = "# branch.head main\0# branch.upstream origin/main\0";
        for (header, expected) in [
            ("# branch.ab +0 -0\0", "Up to date"),
            ("# branch.ab +2 -0\0", "Ahead 2"),
            ("# branch.ab +0 -3\0", "Behind 3"),
            ("# branch.ab +2 -3\0", "Diverged ↑2 ↓3"),
            ("", "Upstream unavailable"),
        ] {
            let porcelain = format!("{branch}{header}? file\0");
            let status = parse_git_status(porcelain.as_bytes()).unwrap();
            assert_eq!(status.worktree, "Git main · Modified");
            assert_eq!(status.push.as_deref(), Some(expected));
        }
    }

    #[test]
    fn git_lookup_ignores_relative_path_entries() {
        let relative = std::env::join_paths([".", "./tools"]).unwrap();
        assert_eq!(find_git(&relative), None);
    }

    #[test]
    fn git_labels_cover_clean_dirty_and_detached_worktrees() {
        let detached =
            parse_git_status(b"# branch.head (detached)\0? file\0").unwrap();
        assert_eq!(detached.worktree, "Git detached HEAD · Modified");
        assert_eq!(detached.push, None);
        let unborn = parse_git_status(
            b"# branch.oid (initial)\0# branch.head work\0? file\0",
        )
        .unwrap();
        assert_eq!(unborn.worktree, "Git work · Modified");
        assert_eq!(unborn.push.as_deref(), Some("No upstream"));
        assert_eq!(parse_git_status(b""), None);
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
        assert_eq!(git_status(path).unwrap().worktree, "Git sample · Clean");
        std::fs::write(path.join("new.txt"), "sample").unwrap();
        let values = StatusSampler::default().sample(path);
        assert_eq!(values.git.unwrap().worktree, "Git sample · Modified");
        assert_eq!(values.cpu, None);
        #[cfg(unix)]
        assert!(values.disk.is_some_and(|usage| usage <= 100));
        assert_eq!(percentage(1, 3), Some(33));
        assert_eq!(percentage(2, 3), Some(67));
        assert_eq!(percentage(0, 0), None);
        assert_eq!(percentage(u64::MAX, u64::MAX), Some(100));
    }

    #[test]
    fn samples_ahead_count_from_git_without_a_network_remote() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path();
        let git = |args: &[&str]| {
            let result = Command::new("git")
                .current_dir(path)
                .args([
                    "-c",
                    "user.name=Keybred test",
                    "-c",
                    "user.email=keybred@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "-c",
                    "core.hooksPath=.git/no-hooks",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
        };
        git(&["init", "--quiet", "--initial-branch=sample"]);
        git(&["commit", "--quiet", "--allow-empty", "-m", "starting point"]);
        git(&["branch", "tracking"]);
        git(&["branch", "--set-upstream-to=tracking"]);
        assert_eq!(
            git_status(path).unwrap().push.as_deref(),
            Some("Up to date")
        );
        git(&["commit", "--quiet", "--allow-empty", "-m", "local commit"]);
        assert_eq!(git_status(path).unwrap().push.as_deref(), Some("Ahead 1"));
    }
}
