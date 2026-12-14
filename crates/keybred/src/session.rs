//! Native PTY and child-process I/O, isolated from terminal logic.

use std::io::{Read, Write};
use std::path::Path;
use std::thread;

use portable_pty::{Child, CommandBuilder, MasterPty, PtySize};

use crate::terminal::MIN_PTY_COLUMNS;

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

/// One PTY and its shell. Dropping it terminates and reaps the shell.
pub struct Session {
    master: Box<dyn MasterPty + Send>,
    input: flume::Sender<Vec<u8>>,
    child: Option<Box<dyn Child + Send + Sync>>,
}

impl Session {
    /// Start a command in the supplied directory with xterm-compatible I/O.
    pub fn start(
        program: &str,
        args: &[&str],
        directory: &Path,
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
        let mut command = CommandBuilder::new(program);
        command.args(args);
        command.cwd(directory);
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        let child = pair
            .slave
            .spawn_command(command)
            .map_err(|error| failure("start shell", error))?;
        drop(pair.slave);
        let (input, pending_input) = flume::bounded::<Vec<u8>>(32);
        let (output, received_output) = flume::bounded(128);
        let session = Self {
            master: pair.master,
            input,
            child: Some(child),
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
        if let Some(mut child) = self.child.take() {
            if child.try_wait().ok().flatten().is_none() {
                let _ = child.kill();
            }
            thread::spawn(move || {
                let _ = child.wait();
            });
        }
    }
}
