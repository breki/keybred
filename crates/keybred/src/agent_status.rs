//! Status metrics for an existing interactive agent session.

use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::agent_session::{AgentSession, STATE_DIR};
use crate::preferences::write_config;
use crate::session::TabProgram;
use crate::session_catalog::transcript_path;
use crate::transcript::{Checkpoint, open_log};

const LOG_TAIL: u64 = 1024 * 1024;
const STATUS_FILE: &str = "status.json";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct AgentStatus {
    pub(crate) model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) effort: Option<String>,
    pub(crate) context: Option<f64>,
    pub(crate) limits: Vec<Limit>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Limit {
    pub(crate) minutes: Option<u64>,
    pub(crate) used: f64,
    pub(crate) reset: Option<i64>,
}

impl Limit {
    pub(crate) fn reset_time(&self) -> Option<String> {
        let reset = Timestamp::from_second(self.reset?).ok()?;
        Some(
            reset
                .to_zoned_datetime(jiff::tz::TimeZone::system())
                .strftime("%a %b %d %H:%M")
                .to_string(),
        )
    }
}

#[test]
fn quota_reset_shows_the_weekday_in_local_time() {
    let reset: Timestamp = "2030-01-21T12:00:00Z".parse().unwrap();
    let limit = Limit {
        minutes: Some(1440),
        used: 34.,
        reset: Some(reset.as_second()),
    };
    let local = reset.to_zoned_datetime(jiff::tz::TimeZone::system());
    assert_eq!(
        limit.reset_time().as_deref(),
        Some(local.strftime("%a %b %d %H:%M").to_string().as_str()),
    );
}

#[derive(Deserialize, Serialize)]
struct ClaudeSnapshot {
    session_id: Uuid,
    status: AgentStatus,
}

#[derive(Default)]
pub(crate) struct AgentStatusReader {
    agent: Option<AgentSession>,
    log: Option<PathBuf>,
    cached: Option<LogSample>,
}

struct LogSample {
    length: u64,
    modified: SystemTime,
    checkpoint: Checkpoint,
    status: AgentStatus,
}

impl AgentStatusReader {
    pub(crate) fn sample(
        &mut self,
        agent: AgentSession,
        state_dir: Option<&Path>,
    ) -> AgentStatus {
        if agent.program == TabProgram::Claude
            && let Some(status) =
                state_dir.and_then(|path| read_claude(path, agent.id))
        {
            return status;
        }
        if self.agent != Some(agent) {
            self.agent = Some(agent);
            self.log = None;
            self.cached = None;
        }
        if self.log.is_none() {
            self.log = transcript_path(agent);
        }
        let status = self
            .log
            .as_deref()
            .and_then(|path| sample_log(path, agent.program, &mut self.cached));
        if status.is_none() {
            self.log = None;
            self.cached = None;
        }
        status.unwrap_or_default()
    }
}

fn read_claude(directory: &Path, id: Option<Uuid>) -> Option<AgentStatus> {
    let file = open_log(&directory.join(STATUS_FILE)).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut snapshot: ClaudeSnapshot =
        serde_json::from_reader(file.take(4096)).ok()?;
    snapshot.status.expire_limits();
    (Some(snapshot.session_id) == id).then_some(snapshot.status)
}

impl AgentStatus {
    fn retain_unreported(&mut self, previous: &Self, usage: bool, quota: bool) {
        if self.model.is_none() {
            self.model.clone_from(&previous.model);
            self.effort.clone_from(&previous.effort);
        }
        if !usage {
            self.context = previous.context;
        }
        if !quota {
            self.limits.clone_from(&previous.limits);
        }
    }

    fn expire_limits(&mut self) {
        let now = Timestamp::now().as_second();
        self.limits
            .retain(|limit| limit.reset.is_none_or(|reset| reset > now));
    }
}

fn sample_log(
    path: &Path,
    program: TabProgram,
    cached: &mut Option<LogSample>,
) -> Option<AgentStatus> {
    let mut file = open_log(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() {
        return None;
    }
    let length = metadata.len();
    let modified = metadata.modified().ok();
    if let Some(sample) = cached
        && sample.length == length
        && Some(sample.modified) == modified
    {
        sample.status.expire_limits();
        return Some(sample.status.clone());
    }
    let previous = cached.as_ref().filter(|sample| {
        sample.length < length
            && Checkpoint::read(&mut file, sample.length).ok()
                == Some(sample.checkpoint)
    });
    let start = length.saturating_sub(LOG_TAIL);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut tail = Vec::new();
    Read::by_ref(&mut file)
        .take(LOG_TAIL)
        .read_to_end(&mut tail)
        .ok()?;
    // Both ends can fall inside an unfinished JSONL record.
    let mut lines = tail.split(|byte| *byte == b'\n');
    if start != 0 {
        lines.next();
    }
    lines.next_back();
    let mut status = AgentStatus::default();
    let mut usage = false;
    let mut quota = false;
    for line in lines.rev() {
        let Ok(value) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        match program {
            TabProgram::Claude
                if value["type"] == "assistant"
                    && value["isSidechain"] != true =>
            {
                status.model = model(&value["message"]["model"]);
                if status.model.is_some() {
                    break;
                }
            }
            TabProgram::Codex => {
                let payload = &value["payload"];
                if !usage
                    && value["type"] == "event_msg"
                    && payload["type"] == "token_count"
                {
                    status.context = codex_context(&payload["info"]);
                    usage = !payload["info"].is_null();
                }
                if !quota
                    && value["type"] == "event_msg"
                    && payload["type"] == "token_count"
                    && let Some(limits) = payload["rate_limits"].as_object()
                {
                    status.limits = codex_limits(limits);
                    quota = true;
                }
                if value["type"] == "turn_context"
                    && status.model.is_none()
                    && let Some(model) = model(&payload["model"])
                {
                    status.model = Some(model);
                    status.effort = codex_effort(&payload["effort"]);
                }
                if usage && quota && status.model.is_some() {
                    break;
                }
            }
            _ => {}
        }
    }
    if let Some(previous) = previous {
        status.retain_unreported(&previous.status, usage, quota);
    }
    status.expire_limits();
    *cached = modified.and_then(|modified| {
        Some(LogSample {
            length,
            modified,
            checkpoint: Checkpoint::read(&mut file, length).ok()?,
            status: status.clone(),
        })
    });
    Some(status)
}

fn model(value: &Value) -> Option<String> {
    let value = value.as_str()?;
    (!value.trim().is_empty() && value != "<synthetic>").then(|| {
        value
            .chars()
            .filter(|ch| !ch.is_control())
            .take(72)
            .collect()
    })
}

fn codex_effort(value: &Value) -> Option<String> {
    let effort = value.as_str()?;
    (!effort.is_empty()
        && effort.len() <= 16
        && effort.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')
        }))
    .then(|| effort.to_owned())
}

fn codex_limits(limits: &serde_json::Map<String, Value>) -> Vec<Limit> {
    ["primary", "secondary"]
        .into_iter()
        .filter_map(|key| {
            let limit = limits.get(key)?;
            read_limit(limit, "used_percent", limit["window_minutes"].as_u64())
        })
        .collect()
}

#[allow(clippy::cast_precision_loss)]
fn codex_context(info: &Value) -> Option<f64> {
    let used = info.pointer("/last_token_usage/total_tokens")?.as_u64()?;
    let capacity = info["model_context_window"].as_u64()?;
    (capacity > 0).then(|| (used as f64 / capacity as f64 * 100.).min(100.))
}

fn read_limit(
    value: &Value,
    used_key: &str,
    minutes: Option<u64>,
) -> Option<Limit> {
    let used = value[used_key].as_f64()?;
    let reset = value["resets_at"].as_i64();
    (used >= 0.
        && reset.is_none_or(|reset| reset > Timestamp::now().as_second()))
    .then_some(Limit {
        minutes,
        used,
        reset,
    })
}

fn claude_snapshot(raw: &Value) -> Option<ClaudeSnapshot> {
    let session_id = raw["session_id"].as_str()?.parse().ok()?;
    let status = AgentStatus {
        model: model(&raw["model"]["display_name"])
            .or_else(|| model(&raw["model"]["id"])),
        effort: None,
        context: raw
            .pointer("/context_window/used_percentage")
            .and_then(Value::as_f64)
            .filter(|used| (0. ..=100.).contains(used)),
        limits: [("five_hour", 300), ("seven_day", 10080)]
            .into_iter()
            .filter_map(|(name, minutes)| {
                read_limit(
                    &raw["rate_limits"][name],
                    "used_percentage",
                    Some(minutes),
                )
            })
            .collect(),
    };
    Some(ClaudeSnapshot { session_id, status })
}

/// Forward Claude's status-line input and publish its metrics to Keybred.
pub fn capture_agent_status() -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut payload = Vec::new();
    input.by_ref().take(128 * 1024).read_to_end(&mut payload)?;
    let mut output = io::stdout().lock();
    output.write_all(&payload)?;
    io::copy(&mut input, &mut output)?;
    if let Some(directory) = std::env::var_os(STATE_DIR).map(PathBuf::from)
        && directory.is_absolute()
        && directory.is_dir()
        && let Ok(raw) = serde_json::from_slice(&payload)
        && let Some(snapshot) = claude_snapshot(&raw)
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
    use serde_json::json;
    use std::fmt::Write as _;

    #[test]
    fn codex_uses_current_context_and_latest_reported_quota() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("rollout.jsonl");
        let reset = Timestamp::now().as_second() + 300;
        let records = [
            json!({"type": "turn_context", "payload": {"model": "fixture-model", "effort": "high"}}),
            json!({"type": "event_msg", "payload": {
                "type": "token_count",
                "rate_limits": {
                    "primary": {"used_percent": 23.5, "window_minutes": 300, "resets_at": reset},
                    "secondary": {"used_percent": 99, "window_minutes": 10080, "resets_at": 1}
                }
            }}),
            json!({"type": "event_msg", "payload": {
                "type": "token_count",
                "info": {
                    "last_token_usage": {"total_tokens": 25},
                    "total_token_usage": {"total_tokens": 9999},
                    "model_context_window": 100
                }
            }}),
        ];
        let mut contents = String::new();
        for record in records {
            writeln!(contents, "{record}").unwrap();
        }
        contents.push_str(
            r#"{"type":"turn_context","payload":{"model":"unfinished"}}"#,
        );
        std::fs::write(&path, contents).unwrap();
        let mut cached = None;
        let status = sample_log(&path, TabProgram::Codex, &mut cached).unwrap();
        assert_eq!(
            sample_log(&path, TabProgram::Codex, &mut cached),
            Some(status.clone())
        );
        assert_eq!(status.model.as_deref(), Some("fixture-model"));
        assert_eq!(status.effort.as_deref(), Some("high"));
        assert_eq!(status.context, Some(25.));
        assert_eq!(
            status.limits,
            [Limit {
                minutes: Some(300),
                used: 23.5,
                reset: Some(reset)
            }]
        );
        assert!(status.limits[0].reset_time().is_some());
        let mut append = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        append.write_all(b"\n").unwrap();
        append
            .write_all(&vec![b' '; usize::try_from(LOG_TAIL).unwrap()])
            .unwrap();
        append.write_all(b"\n").unwrap();
        assert_eq!(
            sample_log(&path, TabProgram::Codex, &mut cached),
            Some(status)
        );
        writeln!(
            append,
            "{}",
            json!({"type": "turn_context", "payload": {"model": "next-model"}})
        )
        .unwrap();
        let next = sample_log(&path, TabProgram::Codex, &mut cached).unwrap();
        assert_eq!(next.model.as_deref(), Some("next-model"));
        assert_eq!(next.effort, None);
        std::fs::write(&path, b"{}\n").unwrap();
        assert_eq!(
            sample_log(&path, TabProgram::Codex, &mut cached),
            Some(AgentStatus::default())
        );
        assert_eq!(
            codex_context(
                &json!({"model_context_window": 0, "last_token_usage": {"total_tokens": 3}})
            ),
            None
        );
    }

    #[test]
    fn claude_snapshot_contains_metrics_and_matches_only_its_session() {
        let directory = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4();
        let snapshot = claude_snapshot(&json!({
            "session_id": id,
            "model": {"display_name": "Fixture Claude"},
            "context_window": {"used_percentage": 12.5},
            "rate_limits": {"seven_day": {"used_percentage": 40}},
            "transcript_path": "/private/history.jsonl"
        }))
        .unwrap();
        let encoded = serde_json::to_string(&snapshot).unwrap();
        assert!(!encoded.contains("/private"));
        write_config(&directory.path().join(STATUS_FILE), &encoded).unwrap();
        assert!(read_claude(directory.path(), Some(Uuid::new_v4())).is_none());
        let status = read_claude(directory.path(), Some(id)).unwrap();
        assert_eq!(status.model.as_deref(), Some("Fixture Claude"));
        assert_eq!(status.context, Some(12.5));
        assert_eq!(status.limits[0].minutes, Some(10080));
        assert!(status.limits[0].reset_time().is_none());
        let mut reader = AgentStatusReader::default();
        assert_eq!(
            reader.sample(
                AgentSession {
                    program: TabProgram::Claude,
                    id: Some(id)
                },
                Some(directory.path())
            ),
            status
        );
    }

    #[test]
    fn claude_log_model_ignores_synthetic_and_sidechain_messages() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("claude.jsonl");
        std::fs::write(&path, concat!(
            "{\"type\":\"assistant\",\"message\":{\"model\":\"fixture-model\"}}\n",
            "{\"type\":\"assistant\",\"message\":{\"model\":\"<synthetic>\"}}\n",
            "{\"type\":\"assistant\",\"isSidechain\":true,\"message\":{\"model\":\"subagent\"}}\n",
        )).unwrap();
        let status = sample_log(&path, TabProgram::Claude, &mut None).unwrap();
        assert_eq!(status.model.as_deref(), Some("fixture-model"));
        assert!(status.context.is_none());
        assert_eq!(status.limits, []);
        assert_eq!(
            sample_log(directory.path(), TabProgram::Claude, &mut None),
            None
        );
    }
}
