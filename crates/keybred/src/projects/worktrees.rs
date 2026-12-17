//! Discover linked Git checkouts inside a project folder.

use std::collections::{BTreeSet, VecDeque};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::session::find_path_executable;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Worktree {
    pub(crate) path: PathBuf,
    pub(crate) branch: Option<String>,
}

pub(crate) fn project_worktrees(root: &Path) -> Vec<Worktree> {
    let (Some(git), Ok(root)) = (git_executable(), root.canonicalize()) else {
        return Vec::new();
    };
    let mut candidates = VecDeque::from([root.clone()]);
    let mut seen = BTreeSet::new();
    let mut result = Vec::new();
    while let Some(candidate) = candidates.pop_front() {
        if !seen.insert(candidate.clone()) {
            continue;
        }
        if !candidate.join(".git").exists() {
            let mut children: Vec<_> = fs::read_dir(&candidate)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|entry| {
                    entry.file_type().is_ok_and(|kind| kind.is_dir())
                })
                .map(|entry| entry.path())
                .collect();
            children.sort_unstable();
            candidates.extend(children);
            continue;
        }
        let mut group = worktrees(&git, &candidate);
        seen.extend(group.iter().map(|tree| tree.path.clone()));
        group.retain(|tree| tree.path.starts_with(&root));
        if group.len() < 2 {
            continue;
        }
        result.append(&mut group);
    }
    // Keep the primary checkout first as the default in a container project.
    // Paths sort the remaining checkouts independently of directory order.
    if let Some((_, rest)) = result.split_first_mut() {
        rest.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    }
    result
}

pub(super) fn infer_root(directory: &Path) -> Option<PathBuf> {
    if !directory.ancestors().any(|path| path.join(".git").exists()) {
        return None;
    }
    let trees = worktrees(&git_executable()?, directory);
    let main = &trees.first()?.path;
    let parent = main.parent().filter(|path| path.parent().is_some())?;
    let current = trees
        .iter()
        .filter(|tree| directory.starts_with(&tree.path))
        .max_by_key(|tree| tree.path.components().count())?;
    if current.path.starts_with(main)
        && trees.iter().skip(1).any(|tree| tree.path.starts_with(main))
    {
        return Some(main.clone());
    }
    if current.path.starts_with(parent)
        && trees.iter().skip(1).any(|tree| {
            tree.path.starts_with(parent) && !tree.path.starts_with(main)
        })
    {
        return Some(parent.to_owned());
    }
    None
}

fn git_executable() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let suffix = if cfg!(windows) { "exe" } else { "" };
    find_path_executable(&path, "git", &[suffix])
}

fn worktrees(git: &Path, directory: &Path) -> Vec<Worktree> {
    fn read(git: &Path, directory: &Path) -> Option<Vec<Worktree>> {
        let mut command = Command::new(git);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let output = command
            .current_dir(directory)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_COMMON_DIR")
            .args([
                "--no-optional-locks",
                "worktree",
                "list",
                "--porcelain",
                "-z",
            ])
            .output()
            .ok()?;
        output.status.success().then(|| {
            parse_worktrees(&output.stdout)
                .into_iter()
                .filter_map(|tree| {
                    let path = tree.path.canonicalize().ok()?;
                    path.is_dir().then_some(Worktree {
                        path,
                        branch: tree.branch,
                    })
                })
                .collect()
        })
    }
    read(git, directory).unwrap_or_default()
}

fn parse_worktrees(output: &[u8]) -> Vec<Worktree> {
    let mut result = Vec::new();
    let fields = output.split(|&byte| byte == 0).collect::<Vec<_>>();
    for record in fields.split(|field| field.is_empty()) {
        let Some(path) = record
            .first()
            .and_then(|field| field.strip_prefix(b"worktree "))
            .and_then(path_from_bytes)
        else {
            continue;
        };
        if record.contains(&b"bare".as_slice())
            || record.iter().any(|field| {
                *field == b"prunable" || field.starts_with(b"prunable ")
            })
        {
            continue;
        }
        let branch = record
            .iter()
            .find_map(|field| field.strip_prefix(b"branch refs/heads/"))
            .map(|name| String::from_utf8_lossy(name).into_owned());
        result.push(Worktree {
            path: PathBuf::from(path),
            branch,
        });
    }
    result
}

#[cfg(unix)]
fn path_from_bytes(bytes: &[u8]) -> Option<&OsStr> {
    use std::os::unix::ffi::OsStrExt;
    (!bytes.is_empty()).then(|| OsStr::from_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projects::Projects;

    fn git(directory: &Path, args: &[&OsStr]) {
        let output = Command::new(git_executable().unwrap())
            .current_dir(directory)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn repository(directory: &Path) {
        fs::create_dir_all(directory).unwrap();
        git(
            directory,
            &[
                "init".as_ref(),
                "--quiet".as_ref(),
                "--initial-branch=main".as_ref(),
            ],
        );
        git(
            directory,
            &[
                "-c".as_ref(),
                "user.name=Test".as_ref(),
                "-c".as_ref(),
                "user.email=test@example.com".as_ref(),
                "-c".as_ref(),
                "commit.gpgsign=false".as_ref(),
                "commit".as_ref(),
                "--allow-empty".as_ref(),
                "-qm".as_ref(),
                "Initial".as_ref(),
            ],
        );
    }

    // Git worktree add rejects the \\?\ prefix from canonicalize on Windows.
    fn linked(directory: &Path, relative_checkout: &str, branch: &str) {
        git(
            directory,
            &[
                "worktree".as_ref(),
                "add".as_ref(),
                "--quiet".as_ref(),
                "-b".as_ref(),
                branch.as_ref(),
                relative_checkout.as_ref(),
            ],
        );
    }

    #[test]
    fn container_projects_discover_linked_checkouts_and_group_resumed_sessions()
    {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let root = base.join("project");
        let main = root.join("main");
        let task = root.join("task with spaces");
        let nested = root.join("branches/another");
        repository(&main);
        linked(&main, "../task with spaces", "task");
        fs::create_dir_all(nested.parent().unwrap()).unwrap();
        linked(&main, "../branches/another", "nested");
        linked(&main, "../../outside", "outside");
        repository(&root.join("unrelated"));

        assert_eq!(
            project_worktrees(&root),
            [
                Worktree {
                    path: main,
                    branch: Some("main".into())
                },
                Worktree {
                    path: nested.clone(),
                    branch: Some("nested".into())
                },
                Worktree {
                    path: task.clone(),
                    branch: Some("task".into())
                },
            ]
        );
        let deep = task.join("src");
        fs::create_dir(&deep).unwrap();
        let mut projects = Projects::default();
        assert_eq!(projects.for_directory(&deep, None).unwrap(), root);
        assert_eq!(projects.for_directory(&nested, None).unwrap(), root);
        assert_eq!(projects.matching("").count(), 1);
        projects.add(task.clone(), None).unwrap();
        assert_eq!(projects.for_directory(&deep, None).unwrap(), task);
    }

    #[test]
    fn git_root_can_contain_its_own_linked_checkouts() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        repository(&root);
        let checkout = root.join("task");
        linked(&root, "task", "task");
        assert_eq!(infer_root(&checkout).as_deref(), Some(root.as_path()));
        assert_eq!(project_worktrees(&root)[0].path, root);
    }

    #[test]
    fn parses_detached_checkouts_and_skips_bare_or_prunable_records() {
        let output = b"worktree /bare\0bare\0\0worktree /stale\0prunable missing\0\0worktree /new\ndetached\0detached\0\0";
        assert_eq!(
            parse_worktrees(output),
            [Worktree {
                path: PathBuf::from("/new\ndetached"),
                branch: None
            }]
        );
    }
}

#[cfg(windows)]
fn path_from_bytes(bytes: &[u8]) -> Option<&OsStr> {
    std::str::from_utf8(bytes)
        .ok()
        .filter(|path| !path.is_empty())
        .map(OsStr::new)
}
