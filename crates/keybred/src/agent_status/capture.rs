use std::io::{self, Read, Write};
use std::path::PathBuf;

use jiff::Timestamp;

use super::{STATUS_FILE, claude_snapshot};
use crate::agent_session::STATE_DIR;
use crate::preferences::write_config;

/// Forward Claude's status-line input and publish its metrics to Keybred.
pub fn capture_agent_status() -> io::Result<()> {
    capture(
        io::stdin().lock(),
        io::stdout().lock(),
        std::env::var_os(STATE_DIR).map(PathBuf::from),
        Timestamp::now(),
    )
}

fn capture(
    mut input: impl Read,
    mut output: impl Write,
    directory: Option<PathBuf>,
    now: Timestamp,
) -> io::Result<()> {
    let mut payload = Vec::new();
    input.by_ref().take(128 * 1024).read_to_end(&mut payload)?;
    output.write_all(&payload)?;
    io::copy(&mut input, &mut output)?;
    if let Some(directory) = directory
        && directory.is_absolute()
        && directory.is_dir()
        && let Ok(raw) = serde_json::from_slice(&payload)
        && let Some(snapshot) = claude_snapshot(&raw, now.as_second())
    {
        // A missing telemetry file should not interrupt the existing renderer.
        let _ = write_config(
            &directory.join(STATUS_FILE),
            &serde_json::to_string(&snapshot)?,
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forwards_unrecognized_input_even_without_a_state_directory() {
        let directory = tempfile::tempdir().unwrap();
        let data = vec![b'x'; 128 * 1024 + 1];
        for path in [None, Some(directory.path().to_owned())] {
            let mut output = Vec::new();
            capture(data.as_slice(), &mut output, path, Timestamp::UNIX_EPOCH)
                .unwrap();
            assert_eq!(output, data);
            assert!(!directory.path().join(STATUS_FILE).exists());
        }
    }

    #[test]
    fn forwards_input_and_saves_only_unexpired_metrics() {
        let directory = tempfile::tempdir().unwrap();
        let id = uuid::Uuid::new_v4();
        let data = serde_json::json!({
            "session_id": id,
            "rate_limits": {
                "five_hour": {"used_percentage": 20, "resets_at": 100},
                "seven_day": {"used_percentage": 40, "resets_at": 101}
            }
        })
        .to_string();
        let mut output = Vec::new();
        capture(
            data.as_bytes(),
            &mut output,
            Some(directory.path().into()),
            Timestamp::from_second(100).unwrap(),
        )
        .unwrap();
        assert_eq!(output, data.as_bytes());
        let status =
            super::super::read_claude(directory.path(), Some(id), 100).unwrap();
        assert_eq!(status.limits.len(), 1);
        assert_eq!(status.limits[0].reset, Some(101));
    }
}
