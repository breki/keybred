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
    pub(super) branch: String,
    pub(super) files: GitFiles,
    pub(super) lines: Option<DiffLines>,
    pub(super) upstream: Option<Upstream>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct GitFiles {
    pub(super) staged: usize,
    pub(super) modified: usize,
    pub(super) untracked: usize,
    pub(super) deleted: usize,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct DiffLines {
    pub(super) added: u64,
    pub(super) removed: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Upstream {
    Unconfigured,
    Unavailable,
    Tracked { ahead: u64, behind: u64 },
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
    let git = find_git(&path)?;
    let mut status = parse_git_status(&run_git(
        &git,
        directory,
        &[
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--ahead-behind",
            "--untracked-files=normal",
        ],
    )?)?;
    let files = &status.files;
    if files.staged > 0 || files.modified > 0 || files.deleted > 0 {
        status.lines = diff_lines(&git, directory);
    }
    Some(status)
}

fn run_git(git: &Path, directory: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let mut command = Command::new(git);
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
        .env("GIT_NO_LAZY_FETCH", "1")
        .args(["--no-optional-locks", "-c", "core.fsmonitor=false"])
        .args(args)
        .output()
        .ok()?;
    output.status.success().then_some(output.stdout)
}

fn diff_lines(git: &Path, directory: &Path) -> Option<DiffLines> {
    let mut args = vec![
        "diff",
        "--numstat",
        "-z",
        "--no-ext-diff",
        "--no-textconv",
        "--no-relative",
        "--",
    ];
    let unstaged = run_git(git, directory, &args)?;
    args.insert(1, "--cached");
    let staged = run_git(git, directory, &args)?;
    let mut lines = DiffLines::default();
    for output in [&unstaged, &staged] {
        add_numstat(output, &mut lines);
    }
    Some(lines)
}

fn add_numstat(output: &[u8], lines: &mut DiffLines) {
    let mut records = output.split(|byte| *byte == 0);
    while let Some(record) = records.next() {
        let mut fields = record.splitn(3, |byte| *byte == b'\t');
        let (Some(added), Some(removed), Some(path)) =
            (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        if path.is_empty() {
            // In -z mode renames and copies carry two separate path records.
            records.nth(1);
        }
        if let (Some(added), Some(removed)) = (count(added), count(removed)) {
            lines.added = lines.added.saturating_add(added);
            lines.removed = lines.removed.saturating_add(removed);
        }
    }
}

fn count(value: &[u8]) -> Option<u64> {
    std::str::from_utf8(value).ok()?.parse().ok()
}

fn find_git(path: &std::ffi::OsStr) -> Option<std::path::PathBuf> {
    let extension = if cfg!(windows) { "exe" } else { "" };
    find_path_executable(path, "git", &[extension])
}

fn parse_git_status(output: &[u8]) -> Option<GitStatus> {
    let mut branch = None;
    let mut upstream = false;
    let mut divergence = None;
    let mut files = GitFiles::default();
    let mut records = output.split(|byte| *byte == 0);
    while let Some(record) = records.next() {
        if let Some(head) = record.strip_prefix(b"# branch.head ") {
            branch = Some(String::from_utf8_lossy(head));
        } else if record.starts_with(b"# branch.upstream ") {
            upstream = true;
        } else if let Some(counts) = record.strip_prefix(b"# branch.ab ") {
            divergence = branch_counts(counts);
        } else {
            match record {
                [b'?', b' ', ..] => files.untracked += 1,
                [b'u', b' ', ..] => files.modified += 1,
                [kind @ (b'1' | b'2'), b' ', index, worktree, b' ', ..] => {
                    files.staged += usize::from(*index != b'.');
                    files.modified +=
                        usize::from(!matches!(worktree, b'.' | b'D'));
                    files.deleted +=
                        usize::from(*index == b'D' || *worktree == b'D');
                    if *kind == b'2' {
                        records.next();
                    }
                }
                _ => {}
            }
        }
    }
    let branch = branch?;
    let detached = branch == "(detached)";
    Some(GitStatus {
        branch: if detached {
            "detached HEAD".into()
        } else {
            branch.into_owned()
        },
        files,
        lines: None,
        upstream: (!detached).then_some(match (upstream, divergence) {
            (false, _) => Upstream::Unconfigured,
            (true, None) => Upstream::Unavailable,
            (true, Some((ahead, behind))) => {
                Upstream::Tracked { ahead, behind }
            }
        }),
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
            (
                "# branch.ab +0 -0\0",
                Upstream::Tracked {
                    ahead: 0,
                    behind: 0,
                },
            ),
            (
                "# branch.ab +2 -0\0",
                Upstream::Tracked {
                    ahead: 2,
                    behind: 0,
                },
            ),
            (
                "# branch.ab +0 -3\0",
                Upstream::Tracked {
                    ahead: 0,
                    behind: 3,
                },
            ),
            (
                "# branch.ab +2 -3\0",
                Upstream::Tracked {
                    ahead: 2,
                    behind: 3,
                },
            ),
            ("", Upstream::Unavailable),
        ] {
            let porcelain = format!("{branch}{header}? file\0");
            let status = parse_git_status(porcelain.as_bytes()).unwrap();
            assert_eq!(status.branch, "main");
            assert_eq!(status.upstream, Some(expected));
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
        assert_eq!(detached.branch, "detached HEAD");
        assert_eq!(detached.files.untracked, 1);
        assert_eq!(detached.upstream, None);
        let unborn = parse_git_status(
            b"# branch.oid (initial)\0# branch.head work\0? file\0",
        )
        .unwrap();
        assert_eq!(unborn.branch, "work");
        assert_eq!(unborn.upstream, Some(Upstream::Unconfigured));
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
        assert_eq!(git_status(path).unwrap().files, GitFiles::default());
        std::fs::write(path.join("new.txt"), "sample").unwrap();
        let values = StatusSampler::default().sample(path);
        assert_eq!(values.git.unwrap().files.untracked, 1);
        assert_eq!(values.cpu, None);
        #[cfg(unix)]
        assert!(values.disk.is_some_and(|usage| usage <= 100));
        assert_eq!(percentage(1, 3), Some(33));
        assert_eq!(percentage(2, 3), Some(67));
        assert_eq!(percentage(0, 0), None);
        assert_eq!(percentage(u64::MAX, u64::MAX), Some(100));
    }

    #[test]
    fn samples_git_counts_and_line_totals_without_a_network_remote() {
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
        std::fs::write(path.join("tracked.txt"), "base\n").unwrap();
        std::fs::write(path.join("deleted.txt"), "one\ntwo\n").unwrap();
        git(&["add", "--", "tracked.txt", "deleted.txt"]);
        git(&["commit", "--quiet", "-m", "starting point"]);
        git(&["branch", "tracking"]);
        git(&["branch", "--set-upstream-to=tracking"]);
        assert_eq!(
            git_status(path).unwrap().upstream,
            Some(Upstream::Tracked {
                ahead: 0,
                behind: 0
            })
        );
        git(&["commit", "--quiet", "--allow-empty", "-m", "local commit"]);
        std::fs::write(path.join("tracked.txt"), "base\nstaged\n").unwrap();
        git(&["add", "--", "tracked.txt"]);
        std::fs::write(path.join("tracked.txt"), "base\nstaged\nunstaged\n")
            .unwrap();
        std::fs::remove_file(path.join("deleted.txt")).unwrap();
        std::fs::write(path.join("new.txt"), "untracked\n").unwrap();
        let status = git_status(path).unwrap();
        assert_eq!(
            status.upstream,
            Some(Upstream::Tracked {
                ahead: 1,
                behind: 0
            })
        );
        assert_eq!(
            status.files,
            GitFiles {
                staged: 1,
                modified: 1,
                untracked: 1,
                deleted: 1
            }
        );
        assert_eq!(
            status.lines,
            Some(DiffLines {
                added: 2,
                removed: 2
            })
        );
    }

    #[test]
    fn rename_paths_are_not_parsed_as_file_counts_or_line_totals() {
        let status = parse_git_status(
            b"# branch.head main\0\x32 R. renamed\0? old filename\0? actual untracked\0u UU conflict\0",
        ).unwrap();
        assert_eq!(
            status.files,
            GitFiles {
                staged: 1,
                modified: 1,
                untracked: 1,
                deleted: 0
            }
        );

        let mut lines = DiffLines::default();
        add_numstat(
            b"2\t3\t\0\x39\t9\told\0new\0-\t-\timage.png\0\x31\t4\tnormal\0",
            &mut lines,
        );
        assert_eq!(
            lines,
            DiffLines {
                added: 3,
                removed: 7
            }
        );
    }
}
