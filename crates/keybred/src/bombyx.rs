//! Project discovery and interactive terminal launch through Bombyx.

use std::path::PathBuf;
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use crate::session::{TabProgram, find_path_executable};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct Target {
    pub(crate) name: String,
    pub(crate) host: String,
    pub(crate) program: TabProgram,
}

#[derive(
    Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize,
)]
pub(crate) struct ProjectKey {
    pub(crate) name: String,
    pub(crate) host: String,
}

impl From<&Target> for ProjectKey {
    fn from(target: &Target) -> Self {
        Self {
            name: target.name.clone(),
            host: target.host.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    Running,
    Stopped,
    NotCreated,
    Unknown,
}

impl State {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Running => "Running",
            Self::Stopped => "Stopped",
            Self::NotCreated => "Not created",
            Self::Unknown => "State unknown",
        }
    }

    pub(crate) fn needs_start(self) -> bool {
        matches!(self, Self::Stopped | Self::NotCreated)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Vm {
    pub(crate) target: Target,
    pub(crate) state: State,
}

pub(crate) fn executable() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let extensions: &[&str] = if cfg!(windows) { &[".exe"] } else { &[""] };
    find_path_executable(&path, "bombyx", extensions)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DiscoveryError {
    Missing,
    Unavailable,
}

impl DiscoveryError {
    pub(crate) fn message(self) -> &'static str {
        match self {
            Self::Missing => "Bombyx was not found on PATH.",
            Self::Unavailable => {
                "Could not read Bombyx projects. Check the registry and use a Bombyx build with list --tsv."
            }
        }
    }
}

pub(crate) fn discover(offline: bool) -> Result<Vec<Vm>, DiscoveryError> {
    discover_from(executable(), offline)
}

fn discover_from(
    executable: Option<PathBuf>,
    offline: bool,
) -> Result<Vec<Vm>, DiscoveryError> {
    let executable = executable.ok_or(DiscoveryError::Missing)?;
    let mut command = Command::new(executable);
    command
        .args(["list", "--tsv"])
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    if offline {
        command.arg("--offline");
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000);
    }
    // A nonzero exit can still carry projects from reachable hosts.
    let result = command.output().map_err(|_| DiscoveryError::Unavailable)?;
    parse(&result.stdout).ok_or(DiscoveryError::Unavailable)
}

fn parse(output: &[u8]) -> Option<Vec<Vm>> {
    let mut lines = std::str::from_utf8(output).ok()?.lines();
    if lines.next() != Some("name\thost\tstate") {
        return None;
    }
    Some(
        lines
            .filter_map(|row| {
                let mut fields = row.split('\t');
                let name = fields.next()?;
                let host = fields.next()?;
                let state = match fields.next()? {
                    "running" => State::Running,
                    "stopped" => State::Stopped,
                    "not created" => State::NotCreated,
                    _ => State::Unknown,
                };
                if fields.next().is_some()
                    || [name, host].iter().any(|field| {
                        field.is_empty()
                            || field.starts_with('-')
                            || field.chars().any(char::is_control)
                    })
                {
                    return None;
                }
                Some(Vm {
                    target: Target {
                        name: name.into(),
                        host: host.into(),
                        program: TabProgram::Shell,
                    },
                    state,
                })
            })
            .collect(),
    )
}

#[test]
fn picker_accepts_only_machine_readable_project_rows() {
    let input = b"name\thost\tstate\nlocal\tdevhost\trunning\r\nremote\tother\tnot created\nsleeping\tother\tstopped\noffline\tother\tunknown\n--start\tdevhost\tstopped\n";
    let entries = parse(input).unwrap();
    assert_eq!(entries.len(), 4);
    assert_eq!(entries[0].target.host, "devhost");
    assert_eq!(entries[0].state, State::Running);
    assert!(entries[1].state.needs_start());
    assert_eq!(
        entries
            .iter()
            .map(|vm| vm.state.label())
            .collect::<Vec<_>>(),
        ["Running", "Not created", "Stopped", "State unknown"]
    );
    assert_eq!(parse(b"NAME HOST STATE\n"), None);
    assert_eq!(parse(&[0xff]), None);
}

#[test]
#[cfg(unix)]
fn discovery_keeps_partial_results_and_can_list_offline() {
    use std::os::unix::fs::PermissionsExt as _;

    let fixture = tempfile::tempdir().unwrap();
    let executable = fixture.path().join("bombyx");
    std::fs::write(
        &executable,
        r#"#!/bin/sh
[ "$1" = list ] && [ "$2" = --tsv ] || exit 2
printf 'name\thost\tstate\n'
if [ "$3" = --offline ]; then
    printf 'fixture\thost\tunknown\n'
    exit 0
fi
printf 'fixture\thost\trunning\n'
exit 1
"#,
    )
    .unwrap();
    std::fs::set_permissions(
        &executable,
        std::fs::Permissions::from_mode(0o700),
    )
    .unwrap();
    assert_eq!(
        discover_from(Some(executable.clone()), true).unwrap()[0].state,
        State::Unknown
    );
    assert_eq!(
        discover_from(Some(executable), false).unwrap()[0].state,
        State::Running
    );
    for error in [DiscoveryError::Missing, DiscoveryError::Unavailable] {
        assert!(error.message().contains("Bombyx"));
    }
    assert_eq!(discover_from(None, false), Err(DiscoveryError::Missing));
    assert_eq!(
        discover_from(Some(fixture.path().join("missing")), false),
        Err(DiscoveryError::Unavailable)
    );
}
