//! Per-tab conversation identity from the agent's terminal or lifecycle hook.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use portable_pty::CommandBuilder;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tempfile::TempDir;
use uuid::Uuid;

use crate::preferences::write_config;
use crate::session::TabProgram;

pub(crate) const STATE_DIR: &str = "KEYBRED_AGENT_STATE_DIR";
const SESSION_FILE: &str = "session-id";
const RECORD_FLAG: &str = "--record-agent-session";
const CODEX_PREFIX_LEN: usize = 29;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct CodexReference {
    prefix: [u8; CODEX_PREFIX_LEN],
    id: Option<Uuid>,
}

impl CodexReference {
    pub(crate) fn from_title(title: &[u8]) -> Option<Self> {
        let report =
            std::str::from_utf8(title).ok()?.strip_prefix("codex | ")?;
        let (reported_id, thread) =
            report.split_once(" | ").unwrap_or((report, ""));
        let id = Uuid::parse_str(reported_id).ok();
        let prefix: [u8; CODEX_PREFIX_LEN] = reported_id
            .as_bytes()
            .get(..CODEX_PREFIX_LEN)?
            .try_into()
            .ok()?;
        if id.is_none() {
            let shortened = reported_id.strip_suffix("...")?;
            if shortened.len() != CODEX_PREFIX_LEN
                || Uuid::parse_str(&format!("{shortened}0000000")).is_err()
            {
                return None;
            }
        }
        let id = id.or_else(|| {
            Uuid::parse_str(thread)
                .ok()
                .filter(|id| id.to_string().as_bytes().starts_with(&prefix))
        });
        Some(Self { prefix, id })
    }

    pub(crate) fn id(self) -> Option<Uuid> {
        self.id
    }

    pub(crate) fn same_thread(self, other: Self) -> bool {
        self.prefix == other.prefix
    }

    pub(crate) fn resolve(
        self,
        saved: Option<Uuid>,
        worked: bool,
    ) -> Option<Uuid> {
        self.resolve_from(saved, worked, None)
    }

    pub(crate) fn resolve_from(
        self,
        saved: Option<Uuid>,
        worked: bool,
        home: Option<&Path>,
    ) -> Option<Uuid> {
        if saved.is_some_and(|id| self.matches(id)) {
            return saved;
        }
        if worked && self.id.is_some() {
            return self.id;
        }
        if let Some(home) = home {
            self.resolve_in(home, worked)
        } else {
            self.resolve_in(&codex_home()?, worked)
        }
    }

    fn resolve_in(self, home: &Path, worked: bool) -> Option<Uuid> {
        let id = self.id.or_else(|| self.find_reference(home))?;
        (worked || has_codex_rollout(&home.join("sessions"), 3, id))
            .then_some(id)
    }

    pub(crate) fn matches(self, id: Uuid) -> bool {
        id.to_string().as_bytes().starts_with(&self.prefix)
    }

    fn find_reference(self, home: &Path) -> Option<Uuid> {
        let mut matches =
            fs::read_dir(home.join("tui-thread-reference-capabilities"))
                .ok()?
                .flatten()
                .filter_map(|entry| {
                    Uuid::parse_str(entry.file_name().to_str()?).ok()
                })
                .filter(|id| self.matches(*id));
        let id = matches.next()?;
        matches.next().is_none().then_some(id)
    }
}

fn has_codex_rollout(folder: &Path, depth: u8, id: Uuid) -> bool {
    let Ok(entries) = fs::read_dir(folder) else {
        return false;
    };
    let suffix = format!("-{id}.jsonl");
    entries.flatten().any(|entry| {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            depth > 0 && has_codex_rollout(&entry.path(), depth - 1, id)
        } else {
            entry.file_name().to_str().is_some_and(|name| {
                name.starts_with("rollout-") && name.ends_with(&suffix)
            })
        }
    })
}

pub(crate) fn codex_home() -> Option<PathBuf> {
    codex_home_from(|name| std::env::var_os(name))
}

fn codex_home_from(
    mut variable: impl FnMut(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    variable("CODEX_HOME").map(PathBuf::from).or_else(|| {
        let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        Some(PathBuf::from(variable(home)?).join(".codex"))
    })
}

fn codex_shared_server_available(home: Option<&Path>) -> bool {
    let Some(home) = home else {
        return false;
    };
    let socket = home.join("app-server-control/app-server-control.sock");
    #[cfg(unix)]
    {
        std::os::unix::net::UnixStream::connect(socket).is_ok()
    }
    #[cfg(windows)]
    {
        socket.exists()
    }
}

fn codex_launch_home(
    command: &CommandBuilder,
    directory: &Path,
) -> Option<PathBuf> {
    let home =
        codex_home_from(|key| command.get_env(key).map(OsStr::to_owned))?;
    Some(directory.join(home))
}

fn codex_args(shared_server: bool) -> Vec<OsString> {
    let mut args = vec![
        "-c".into(),
        "tui.terminal_title=[\"app-name\",\"session-id\",\"thread\"]".into(),
    ];
    // The title override excludes automatic attachment in Codex.
    if shared_server {
        args.extend([OsString::from("--remote"), OsString::from("unix://")]);
    }
    args
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct AgentSession {
    pub(crate) program: TabProgram,
    pub(crate) id: Option<Uuid>,
}

impl AgentSession {
    pub(crate) fn resume_args(self) -> Vec<OsString> {
        let flag = match self.program {
            TabProgram::Codex => "resume",
            TabProgram::Claude => "--resume",
            TabProgram::Shell => return Vec::new(),
        };
        let mut args = vec![flag.into()];
        if let Some(id) = self.id {
            args.push(id.to_string().into());
        } else if self.program == TabProgram::Codex {
            args.push("--all".into());
        }
        args
    }
}

pub(crate) struct AgentTracking {
    directory: TempDir,
    launch: AgentSession,
    pub(crate) codex_standalone: bool,
    codex_home: Option<PathBuf>,
}

pub(crate) struct AgentSessionProbe {
    path: PathBuf,
    launch: AgentSession,
    codex_home: Option<PathBuf>,
}

impl AgentSessionProbe {
    pub(crate) fn codex_home(&self) -> Option<&Path> {
        self.codex_home.as_deref()
    }

    pub(crate) fn state_dir(&self) -> Option<&Path> {
        self.path.parent()
    }

    pub(crate) fn read(&self) -> AgentSession {
        let recorded = fs::read_to_string(&self.path)
            .ok()
            .and_then(|contents| Uuid::parse_str(&contents).ok());
        AgentSession {
            id: recorded.or(self.launch.id),
            ..self.launch
        }
    }
}

impl AgentTracking {
    pub(crate) fn new(
        program: TabProgram,
        resume: Option<AgentSession>,
    ) -> io::Result<Self> {
        let directory = tempfile::Builder::new()
            .prefix("keybred-agent-")
            .tempdir()?;
        Ok(Self {
            directory,
            codex_standalone: false,
            codex_home: None,
            launch: AgentSession {
                program,
                id: match resume {
                    Some(session) => session.id,
                    None if program == TabProgram::Claude => {
                        Some(Uuid::new_v4())
                    }
                    None => None,
                },
            },
        })
    }

    pub(crate) fn hook_args(
        &mut self,
        command: &mut CommandBuilder,
        directory: &Path,
        require_shared: bool,
    ) -> io::Result<Vec<OsString>> {
        Ok(match self.launch.program {
            TabProgram::Codex => {
                self.codex_home = codex_launch_home(command, directory);
                let shared =
                    codex_shared_server_available(self.codex_home.as_deref());
                if require_shared && !shared {
                    return Err(io::Error::new(
                        io::ErrorKind::NotConnected,
                        "the shared Codex server is unavailable",
                    ));
                }
                self.codex_standalone = !shared;
                codex_args(shared)
            }
            TabProgram::Claude => {
                let executable = std::env::current_exe()?;
                command.env(STATE_DIR, self.directory.path());
                let hook = hook_command(&executable, RECORD_FLAG)?;
                vec![
                    "--settings".into(),
                    claude_settings(&executable, hook)?.to_string().into(),
                ]
            }
            TabProgram::Shell => unreachable!("only agents have session hooks"),
        })
    }

    pub(crate) fn launch_args(
        &self,
        resume: Option<AgentSession>,
    ) -> Vec<OsString> {
        if let Some(session) = resume {
            return session.resume_args();
        }
        self.launch.id.map_or_else(Vec::new, |id| {
            vec!["--session-id".into(), id.to_string().into()]
        })
    }

    #[cfg(test)]
    fn session(&self) -> AgentSession {
        self.probe().read()
    }

    pub(crate) fn probe(&self) -> AgentSessionProbe {
        AgentSessionProbe {
            path: self.directory.path().join(SESSION_FILE),
            launch: self.launch,
            codex_home: self.codex_home.clone(),
        }
    }

    pub(crate) fn program(&self) -> TabProgram {
        self.launch.program
    }
}

fn claude_settings(
    executable: &Path,
    recorder: String,
) -> io::Result<serde_json::Value> {
    let group = |command: String, matcher: &str| {
        let mut handler =
            json!({"type": "command", "command": command, "timeout": 3});
        if cfg!(windows) {
            handler["shell"] = json!("powershell");
        }
        json!([{"matcher": matcher, "hooks": [handler]}])
    };
    let mut settings = json!({"hooks": {"SessionStart": group(recorder, "")}});
    for (event, matcher, state) in [
        ("UserPromptSubmit", "", "working"),
        ("Stop", "", "done"),
        ("StopFailure", "", "reset"),
        ("Interrupt", "", "reset"),
        ("PermissionRequest", "", "permission"),
        ("PreToolUse", "AskUserQuestion|ExitPlanMode", "blocked"),
        ("PostToolUse", "", "clear"),
        ("PostToolUseFailure", "", "clear"),
    ] {
        let command = hook_command(
            executable,
            &format!("--report-claude-activity {state}"),
        )?;
        settings["hooks"][event] = group(command, matcher);
    }
    Ok(settings)
}

fn hook_command(executable: &Path, arguments: &str) -> io::Result<String> {
    let path = executable.to_str().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "Keybred path is not UTF-8")
    })?;
    #[cfg(windows)]
    let command = format!("& '{}' {arguments}", path.replace('\'', "''"));
    #[cfg(not(windows))]
    let command = format!("'{}' {arguments}", path.replace('\'', "'\\''"));
    Ok(command)
}

#[derive(Deserialize)]
struct HookInput {
    session_id: Uuid,
    hook_event_name: String,
    agent_id: Option<String>,
}

/// Record the conversation ID supplied by the agent's `SessionStart` hook.
pub fn record_agent_session() -> io::Result<()> {
    let Some(directory) = std::env::var_os(STATE_DIR) else {
        return Ok(());
    };
    record(Path::new(&directory), io::stdin().lock())
}

fn record(directory: &Path, input: impl Read) -> io::Result<()> {
    // The agent may leave its input pipe open until the hook exits.
    let mut decoder =
        serde_json::Deserializer::from_reader(input.take(64 * 1024));
    let event = match HookInput::deserialize(&mut decoder) {
        Ok(event) => event,
        Err(error) if error.is_eof() => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    if event.hook_event_name == "SessionStart"
        && event.agent_id.is_none()
        && directory.is_absolute()
        && directory.is_dir()
    {
        write_config(
            &directory.join(SESSION_FILE),
            &event.session_id.to_string(),
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configures_each_agents_session_identity() {
        let mut command = CommandBuilder::new("agent");
        assert_eq!(
            codex_args(false),
            [
                "-c",
                "tui.terminal_title=[\"app-name\",\"session-id\",\"thread\"]"
            ]
        );

        let mut claude = AgentTracking::new(TabProgram::Claude, None).unwrap();
        let args = claude
            .hook_args(&mut command, Path::new("."), false)
            .unwrap();
        let [flag, config] = args.as_slice() else {
            panic!("expected a settings flag and value")
        };
        assert_eq!(flag, "--settings");
        let config: serde_json::Value =
            serde_json::from_str(config.to_str().unwrap()).unwrap();
        let handler = &config["hooks"]["SessionStart"][0]["hooks"][0];
        assert_eq!(handler["type"], "command");
        assert!(handler["command"].as_str().unwrap().ends_with(RECORD_FLAG));
    }

    #[test]
    fn codex_explicitly_attaches_and_preserves_title_tracking() {
        let mut expected = codex_args(false);
        expected
            .extend([OsString::from("--remote"), OsString::from("unix://")]);
        assert_eq!(codex_args(true), expected);
    }

    #[test]
    fn reconnect_requires_the_server_in_the_agents_environment() {
        let home = tempfile::tempdir().unwrap();
        let mut codex = AgentTracking::new(TabProgram::Codex, None).unwrap();
        let mut command = CommandBuilder::new("codex");
        command.env("CODEX_HOME", home.path());
        assert_eq!(
            codex.hook_args(&mut command, home.path(), false).unwrap(),
            codex_args(false)
        );
        assert!(codex.codex_standalone);
        assert_eq!(
            codex
                .hook_args(&mut command, home.path(), true)
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotConnected
        );
        assert_eq!(codex.probe().codex_home(), Some(home.path()));
    }

    #[test]
    fn codex_named_title_resolves_to_existing_history_and_never_guesses() {
        let home = tempfile::tempdir().unwrap();
        let cache = home.path().join("tui-thread-reference-capabilities");
        fs::create_dir(&cache).unwrap();
        let id =
            Uuid::parse_str("01a27624-682d-7e73-9a07-f9c247e080e5").unwrap();
        let title = b"codex | 01a27624-682d-7e73-9a07-f9c24... | Named thread";
        let reference = CodexReference::from_title(title).unwrap();
        assert_eq!(reference.id(), None);
        assert_eq!(reference.resolve(Some(id), false), Some(id));
        assert_eq!(reference.resolve_in(home.path(), true), None);
        fs::write(cache.join(id.to_string()), "").unwrap();
        assert_eq!(reference.resolve_in(home.path(), false), None);
        let folder = home.path().join("sessions/2026/12/14");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(format!("rollout-fixture-{id}.jsonl")), "")
            .unwrap();
        assert_eq!(
            reference.resolve_from(None, false, Some(home.path())),
            Some(id)
        );
        fs::write(cache.join("01a27624-682d-7e73-9a07-f9c247e080e6"), "")
            .unwrap();
        assert_eq!(reference.resolve_in(home.path(), true), None);
        assert!(CodexReference::from_title(b"codex | invalid").is_none());
    }

    #[test]
    fn hook_records_each_tabs_id_and_ignores_subagents() {
        let first = AgentTracking::new(TabProgram::Codex, None).unwrap();
        let second = AgentTracking::new(TabProgram::Codex, None).unwrap();
        let first_id = "00000000-0000-0000-0000-000000000001";
        let second_id = "00000000-0000-0000-0000-000000000002";
        for (tab, id) in [(&first, first_id), (&second, second_id)] {
            let event =
                json!({"session_id": id, "hook_event_name": "SessionStart"});
            record(tab.directory.path(), event.to_string().as_bytes()).unwrap();
        }
        let event = json!({
            "session_id": second_id,
            "hook_event_name": "SessionStart",
            "agent_id": "subagent"
        });
        record(first.directory.path(), event.to_string().as_bytes()).unwrap();
        assert_eq!(first.session().resume_args(), ["resume", first_id]);
        assert_eq!(second.session().resume_args(), ["resume", second_id]);
    }

    #[test]
    fn uses_exact_resume_flag_and_falls_back_to_picker_without_id() {
        let resumed = AgentSession {
            program: TabProgram::Claude,
            id: Some(Uuid::from_u128(2)),
        };
        let tracking =
            AgentTracking::new(TabProgram::Claude, Some(resumed)).unwrap();
        assert_eq!(
            tracking.session().resume_args(),
            ["--resume", "00000000-0000-0000-0000-000000000002"]
        );
        assert_eq!(
            AgentSession {
                id: None,
                ..resumed
            }
            .resume_args(),
            ["--resume"]
        );
        let fresh = AgentTracking::new(TabProgram::Claude, None).unwrap();
        let id = fresh.session().id.unwrap().to_string();
        assert_eq!(fresh.launch_args(None), ["--session-id", &id]);
        assert_eq!(fresh.launch_args(Some(resumed)), resumed.resume_args());
        assert_eq!(
            AgentTracking::new(TabProgram::Codex, None)
                .unwrap()
                .launch_args(None),
            Vec::<OsString>::new()
        );
    }
}
