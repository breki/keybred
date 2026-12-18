//! Native PTY and child-process I/O, isolated from terminal logic.

use std::ffi::OsStr;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use portable_pty::{Child, CommandBuilder, MasterPty, PtySize};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::agent_session::{AgentSession, AgentSessionProbe, AgentTracking};
use crate::terminal::MIN_PTY_COLUMNS;

mod environment;

/// Output delivered from a PTY reader to the application.
#[derive(Debug)]
pub enum Output {
    /// Bytes to pass through the terminal parser.
    Bytes(Vec<u8>),
    /// The shell's PTY has closed.
    Closed,
    /// An I/O operation failed.
    Error(String),
}

/// Errors opening or communicating with a native terminal.
#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    /// A platform PTY operation failed.
    #[error("{operation}: {detail}")]
    Native {
        /// The operation being attempted.
        operation: &'static str,
        /// Platform-provided failure detail.
        detail: String,
    },
    /// Input is bounded so an unresponsive child cannot exhaust memory.
    #[error("terminal input queue is full or closed; input was not sent")]
    InputUnavailable,
    /// Reject a large paste atomically rather than partially sending it.
    #[error("terminal input exceeds the one MiB paste limit")]
    InputTooLarge,
    /// The agent command was not found in the resolved environment.
    #[error("{0} was not found on the terminal's PATH")]
    AgentUnavailable(&'static str),
    /// An explicit Codex reconnect requires the shared server.
    #[error("the shared Codex server is unavailable")]
    CodexServerUnavailable,
    /// Direnv found a file that cannot be loaded without approval.
    #[error(
        "direnv has not approved {path}. Review the file and run direnv allow in its folder."
    )]
    DirenvApproval {
        /// The unapproved configuration file reported by direnv.
        path: PathBuf,
    },
}

#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Default,
    Deserialize,
    Serialize,
)]
#[serde(rename_all = "lowercase")]
pub(crate) enum TabProgram {
    #[default]
    Shell,
    Codex,
    Claude,
}

impl TabProgram {
    pub(crate) const ALL: [Self; 3] = [Self::Shell, Self::Codex, Self::Claude];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Shell => "Shell",
            Self::Codex => "Codex",
            Self::Claude => "Claude Code",
        }
    }

    fn executable(self) -> Option<&'static str> {
        match self {
            Self::Shell => None,
            Self::Codex => Some("codex"),
            Self::Claude => Some("claude"),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum TabLaunch {
    New(TabProgram),
    Resume(AgentSession),
    ReconnectCodex(Uuid),
}

impl TabLaunch {
    pub(crate) fn program(self) -> TabProgram {
        match self {
            Self::New(program) => program,
            Self::Resume(session) => session.program,
            Self::ReconnectCodex(_) => TabProgram::Codex,
        }
    }

    fn resume(self) -> Option<AgentSession> {
        match self {
            Self::New(_) => None,
            Self::Resume(session) => Some(session),
            Self::ReconnectCodex(id) => Some(AgentSession {
                program: TabProgram::Codex,
                id: Some(id),
            }),
        }
    }
}

#[cfg(windows)]
fn windows_agent_needs_powershell(executable: &Path) -> bool {
    executable.extension().is_some_and(|ext| {
        ["cmd", "bat", "ps1"]
            .iter()
            .any(|kind| ext.eq_ignore_ascii_case(kind))
    })
}

pub(crate) fn find_path_executable(
    path: &OsStr,
    name: &str,
    extensions: &[&str],
) -> Option<PathBuf> {
    std::env::split_paths(path)
        // Relative entries would resolve against the new process's project directory.
        .filter(|directory| directory.is_absolute())
        .flat_map(|directory| {
            extensions.iter().map(move |extension| {
                directory.join(name).with_extension(extension)
            })
        })
        .find(|candidate| {
            let Ok(metadata) = candidate.metadata() else {
                return false;
            };
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
            }
            #[cfg(not(unix))]
            metadata.is_file()
        })
}

fn failure(
    operation: &'static str,
    detail: impl std::fmt::Display,
) -> SessionError {
    SessionError::Native {
        operation,
        detail: detail.to_string(),
    }
}

#[derive(Clone)]
pub(crate) struct SessionChild(Arc<Mutex<Box<dyn Child + Send + Sync>>>);

impl SessionChild {
    fn stop(&self) -> Result<(), SessionError> {
        let mut child = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let status = child
            .try_wait()
            .map_err(|error| failure("check agent process", error))?;
        if status.is_none() {
            if let Err(error) = child.kill()
                && child.try_wait().ok().flatten().is_none()
            {
                return Err(failure("stop agent", error));
            }
            child
                .wait()
                .map_err(|error| failure("wait for agent exit", error))?;
        }
        Ok(())
    }
}

/// One PTY and its shell. Dropping it terminates and reaps the shell.
pub struct Session {
    master: Box<dyn MasterPty + Send>,
    input: flume::Sender<Vec<u8>>,
    child: SessionChild,
    agent: Option<AgentTracking>,
    bombyx: bool,
}

impl Session {
    pub(crate) fn environment_deadline() -> Instant {
        Instant::now() + Duration::from_secs(8)
    }

    /// Start a command in the supplied directory with xterm-compatible I/O.
    pub fn start(
        program: &str,
        args: &[&str],
        directory: &Path,
    ) -> Result<(Self, flume::Receiver<Output>), SessionError> {
        let mut command = CommandBuilder::new(program);
        command.args(args);
        Self::start_command(command, directory, "start terminal command")
    }

    pub(crate) fn start_tab(
        launch: TabLaunch,
        directory: &Path,
    ) -> Result<(Self, flume::Receiver<Output>), SessionError> {
        Self::start_tab_before(launch, directory, Self::environment_deadline())
    }

    pub(crate) fn start_bombyx(
        target: &crate::bombyx::Target,
        directory: &Path,
        start: bool,
        launch: TabLaunch,
    ) -> Result<(Self, flume::Receiver<Output>), SessionError> {
        let program = launch.program();
        let resume = launch.resume();
        let executable = crate::bombyx::executable()
            .ok_or(SessionError::AgentUnavailable("bombyx"))?;
        let mut command = CommandBuilder::new(executable);
        command.args(["shell", "--expected-host", &target.host]);
        if start {
            command.arg("--start");
        }
        let tracking = if let Some(name) = program.executable() {
            let tracking = AgentTracking::new(program, resume)
                .map_err(|error| failure("prepare remote session", error))?;
            command.args(["--program", name]);
            if let Some(id) = tracking.probe().read().id {
                let flag = if resume.is_some() {
                    "--resume-id"
                } else {
                    "--new-session-id"
                };
                command.args([flag, &id.to_string()]);
            }
            Some(tracking)
        } else {
            None
        };
        command.args(["--", &target.name]);
        let (mut session, output) =
            Self::start_command(command, directory, "open Bombyx terminal")?;
        session.agent = tracking;
        session.bombyx = true;
        Ok((session, output))
    }

    pub(crate) fn waiting_bombyx(
        directory: &Path,
    ) -> Result<(Self, flume::Receiver<Output>), SessionError> {
        #[cfg(windows)]
        return Self::start("cmd.exe", &["/d", "/c", "exit"], directory);
        #[cfg(not(windows))]
        Self::start("/bin/sh", &["-c", "exit"], directory)
    }

    pub(crate) fn start_tab_before(
        launch: TabLaunch,
        directory: &Path,
        deadline: Instant,
    ) -> Result<(Self, flume::Receiver<Output>), SessionError> {
        Self::start_tab_replacing(launch, directory, deadline, None)
    }

    pub(crate) fn start_tab_replacing(
        launch: TabLaunch,
        directory: &Path,
        deadline: Instant,
        previous: Option<SessionChild>,
    ) -> Result<(Self, flume::Receiver<Output>), SessionError> {
        let program = launch.program();
        let resume = launch.resume();
        let Some(name) = program.executable() else {
            #[cfg(target_os = "windows")]
            let (shell, args): (&str, &[&str]) =
                ("powershell.exe", &["-NoLogo"]);
            #[cfg(not(target_os = "windows"))]
            let (shell, args): (&str, &[&str]) = ("bash", &["-i"]);
            return Self::start(shell, args, directory);
        };
        let env = environment::resolve(directory, deadline)?;
        let executable = environment::agent(&env, name)
            .ok_or(SessionError::AgentUnavailable(name))?;
        let reconnect = matches!(launch, TabLaunch::ReconnectCodex(_));
        #[cfg(windows)]
        if reconnect
            && !environment::codex_daemon_running(
                &executable,
                directory,
                &env,
                deadline,
            )
        {
            return Err(SessionError::CodexServerUnavailable);
        }
        let mut tracking =
            AgentTracking::new(program, resume).map_err(|error| {
                failure("prepare agent session tracking", error)
            })?;
        let mut args = tracking.launch_args(resume);
        #[cfg(target_os = "windows")]
        let use_powershell = windows_agent_needs_powershell(&executable);
        #[cfg(target_os = "windows")]
        let mut command = if use_powershell {
            let mut command = CommandBuilder::new("powershell.exe");
            command.args([
                "-NoLogo",
                "-NoProfile",
                "-Command",
                "$agentArgs = @(ConvertFrom-Json -InputObject $env:KEYBRED_AGENT_ARGS); & $env:KEYBRED_AGENT_PATH @agentArgs; exit $LASTEXITCODE",
            ]);
            command
        } else {
            CommandBuilder::new(executable.as_os_str())
        };
        #[cfg(not(target_os = "windows"))]
        let mut command = CommandBuilder::new(executable);
        environment::configure(&mut command, &env);
        #[cfg(target_os = "windows")]
        if use_powershell {
            command.env("KEYBRED_AGENT_PATH", &executable);
        }
        args.extend(
            tracking
                .hook_args(&mut command, directory, reconnect)
                .map_err(|error| {
                    if reconnect
                        && error.kind() == std::io::ErrorKind::NotConnected
                    {
                        SessionError::CodexServerUnavailable
                    } else {
                        failure("configure agent session hook", error)
                    }
                })?,
        );
        #[cfg(target_os = "windows")]
        if use_powershell {
            let args = args
                .iter()
                .map(|arg| arg.to_string_lossy())
                .collect::<Vec<_>>();
            command.env(
                "KEYBRED_AGENT_ARGS",
                serde_json::to_string(&args).map_err(|error| {
                    failure("configure agent arguments", error)
                })?,
            );
        } else {
            command.args(args);
        }
        #[cfg(not(target_os = "windows"))]
        command.args(args);
        if let Some(previous) = previous {
            previous.stop()?;
        }
        let (mut session, output) =
            Self::start_command(command, directory, "start agent")?;
        session.agent = Some(tracking);
        Ok((session, output))
    }

    pub(crate) fn agent_session_probe(&self) -> Option<AgentSessionProbe> {
        self.agent.as_ref().map(AgentTracking::probe)
    }

    pub(crate) fn agent_program(&self) -> Option<TabProgram> {
        self.agent.as_ref().map(AgentTracking::program)
    }

    pub(crate) fn is_standalone_codex(&self) -> bool {
        self.agent
            .as_ref()
            .is_some_and(|agent| agent.codex_standalone)
    }

    pub(crate) fn child(&self) -> SessionChild {
        self.child.clone()
    }

    pub(crate) fn is_running(&self) -> bool {
        self.child.0.try_lock().is_ok_and(|mut child| {
            child.try_wait().is_ok_and(|status| status.is_none())
        })
    }

    pub(crate) fn is_bombyx(&self) -> bool {
        self.bombyx
    }

    fn start_command(
        mut command: CommandBuilder,
        directory: &Path,
        operation: &'static str,
    ) -> Result<(Self, flume::Receiver<Output>), SessionError> {
        let pair = portable_pty::native_pty_system()
            .openpty(pty_size(80, 24))
            .map_err(|error| failure("open PTY", error))?;
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|error| failure("open PTY reader", error))?;
        let mut writer = pair
            .master
            .take_writer()
            .map_err(|error| failure("open PTY writer", error))?;
        command.cwd(directory);
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        let child = pair
            .slave
            .spawn_command(command)
            .map_err(|error| failure(operation, error))?;
        drop(pair.slave);
        let (input, pending_input) = flume::bounded::<Vec<u8>>(32);
        let (output, received_output) = flume::bounded(128);
        let session = Self {
            master: pair.master,
            input,
            child: SessionChild(Arc::new(Mutex::new(child))),
            agent: None,
            bombyx: false,
        };
        let errors = output.clone();
        thread::Builder::new()
            .name("keybred-pty-write".into())
            .spawn(move || {
                while let Ok(bytes) = pending_input.recv() {
                    if let Err(error) =
                        writer.write_all(&bytes).and_then(|()| writer.flush())
                    {
                        let _ = errors.send(Output::Error(error.to_string()));
                        break;
                    }
                }
            })
            .map_err(|error| failure("start PTY writer", error))?;
        thread::Builder::new()
            .name("keybred-pty-read".into())
            .spawn(move || {
                let mut buffer = [0; 8192];
                loop {
                    match reader.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(count) => {
                            if output
                                .send(Output::Bytes(buffer[..count].to_vec()))
                                .is_err()
                            {
                                return;
                            }
                        }
                        Err(error)
                            if error.kind()
                                == std::io::ErrorKind::Interrupted => {}
                        // Linux reports EIO when the slave closes normally.
                        Err(error)
                            if cfg!(unix)
                                && error.raw_os_error() == Some(5) =>
                        {
                            break;
                        }
                        Err(error) => {
                            let _ =
                                output.send(Output::Error(error.to_string()));
                            break;
                        }
                    }
                }
                let _ = output.send(Output::Closed);
            })
            .map_err(|error| failure("start PTY reader", error))?;
        Ok((session, received_output))
    }

    /// Queue a complete input message without blocking the UI thread.
    pub fn write(&self, bytes: &[u8]) -> Result<(), SessionError> {
        if bytes.len() > 1024 * 1024 {
            return Err(SessionError::InputTooLarge);
        }
        self.input
            .try_send(bytes.to_vec())
            .map_err(|_| SessionError::InputUnavailable)
    }

    /// Tell the shell the visible terminal's character dimensions.
    pub fn resize(&self, columns: u16, rows: u16) -> Result<(), SessionError> {
        self.master
            .resize(pty_size(columns, rows))
            .map_err(|error| failure("resize PTY", error))
    }

    pub(crate) fn working_directory(&self) -> Option<std::path::PathBuf> {
        Self::process_working_directory(self.process_id()?)
    }

    pub(crate) fn process_id(&self) -> Option<u32> {
        self.child.0.try_lock().ok()?.process_id()
    }

    pub(crate) fn process_working_directory(pid: u32) -> Option<PathBuf> {
        #[cfg(target_os = "linux")]
        {
            let path = std::fs::read_link(format!("/proc/{pid}/cwd")).ok()?;
            (path.is_absolute() && path.is_dir()).then_some(path)
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = pid;
            None
        }
    }
}

fn pty_size(columns: u16, rows: u16) -> PtySize {
    PtySize {
        cols: columns.max(MIN_PTY_COLUMNS),
        rows: rows.max(1),
        pixel_width: 0,
        pixel_height: 0,
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let Ok(mut process) = self.child.0.try_lock() else {
            // A restart is already stopping and reaping this process.
            return;
        };
        if process.try_wait().ok().flatten().is_none() {
            let _ = process.kill();
        }
        let child = self.child.clone();
        thread::spawn(move || {
            if let Ok(mut process) = child.0.lock() {
                let _ = process.wait();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::TerminalModel;
    use std::time::{Duration, Instant};

    #[test]
    fn shell_starts_in_the_supplied_directory_and_exits() {
        let directory =
            tempfile::Builder::new().prefix("kb ").tempdir().unwrap();
        let (program, args): (&str, &[&str]) = if cfg!(windows) {
            (
                "powershell.exe",
                &["-NoProfile", "-Command", "(Get-Location).Path"],
            )
        } else {
            ("bash", &["--noprofile", "--norc", "-c", "pwd"])
        };
        let (session, output) =
            Session::start(program, args, directory.path()).unwrap();
        assert!(matches!(
            session.write(&vec![0; 1024 * 1024 + 1]),
            Err(SessionError::InputTooLarge)
        ));

        // The shell can expand a short Windows path or resolve a Unix symlink.
        let expected = directory.path().canonicalize().unwrap();
        let expected = expected.to_string_lossy();
        // PowerShell prints drive and network paths without the verbatim prefix.
        #[cfg(windows)]
        let expected = expected
            .strip_prefix(r"\\?\UNC\")
            .map(|path| format!(r"\\{path}"))
            .unwrap_or_else(|| {
                expected
                    .strip_prefix(r"\\?\")
                    .unwrap_or(&expected)
                    .to_owned()
            });
        let expected: &str = expected.as_ref();
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut bytes = Vec::new();
        let mut model = TerminalModel::new(80, 24);
        while !String::from_utf8_lossy(&bytes).contains(expected) {
            match output.recv_deadline(deadline) {
                Ok(Output::Bytes(chunk)) => {
                    // Windows ConPTY can wait for a cursor position reply at startup.
                    model.feed(&chunk);
                    let replies = model.take_responses();
                    if !replies.is_empty() {
                        session.write(&replies).unwrap();
                    }
                    bytes.extend(chunk);
                }
                result => panic!(
                    "expected shell directory {expected:?}, received {result:?} after output {:?}",
                    String::from_utf8_lossy(&bytes)
                ),
            }
        }

        // Check the child directly because the pseudoconsole can outlive it.
        loop {
            if let Some(status) =
                session.child.0.lock().unwrap().try_wait().unwrap()
            {
                assert!(status.success(), "shell failed: {status}");
                break;
            }
            assert!(Instant::now() < deadline, "shell did not exit");
            thread::sleep(Duration::from_millis(10));
        }
    }
}
