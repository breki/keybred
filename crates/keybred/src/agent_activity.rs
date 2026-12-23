use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, Read, Write};
use std::time::Instant;

use alacritty_terminal::vte::{Parser, Perform};
use serde::Deserialize;
use serde_json::json;

use crate::agent_session::CodexReference;
use crate::session::TabProgram;

const CLAUDE_TITLE: &str = "Keybred Claude status";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Badge {
    Working,
    ResponseReady,
    NeedsInput,
}

pub(crate) struct AgentActivity {
    parser: Parser,
    status: Status,
}

struct Status {
    program: TabProgram,
    working: bool,
    unread: bool,
    prompts: HashSet<String>,
    codex_reference: Option<CodexReference>,
    codex_worked: bool,
    ready_since: Option<Instant>,
}

impl AgentActivity {
    pub(crate) fn new(program: TabProgram) -> Self {
        Self {
            parser: Parser::new(),
            status: Status {
                program,
                working: false,
                unread: false,
                prompts: HashSet::new(),
                codex_reference: None,
                codex_worked: false,
                ready_since: None,
            },
        }
    }

    pub(crate) fn feed(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.status, bytes);
    }

    pub(crate) fn badge(&self) -> Option<Badge> {
        self.status.badge()
    }

    pub(crate) fn ready_since(&self) -> Option<Instant> {
        self.status.ready_since
    }

    #[cfg(test)]
    fn codex_session_id(
        &self,
        saved: Option<uuid::Uuid>,
    ) -> Option<uuid::Uuid> {
        self.status.codex_reference.map_or(saved, |reference| {
            reference.resolve(saved, self.status.codex_worked)
        })
    }

    pub(crate) fn codex_hint(&self) -> Option<(CodexReference, bool)> {
        self.status
            .codex_reference
            .map(|reference| (reference, self.status.codex_worked))
    }

    pub(crate) fn visit(&mut self) {
        let previous = self.status.badge();
        self.status.unread = false;
        self.status.update_readiness(previous);
    }

    pub(crate) fn reset(&mut self) {
        self.status.update("reset", "");
    }
}

impl Status {
    fn badge(&self) -> Option<Badge> {
        if !self.prompts.is_empty() {
            Some(Badge::NeedsInput)
        } else if self.working {
            Some(Badge::Working)
        } else {
            self.unread.then_some(Badge::ResponseReady)
        }
    }

    fn update_readiness(&mut self, previous: Option<Badge>) {
        let current = self.badge();
        if current != previous {
            self.ready_since = matches!(
                current,
                Some(Badge::NeedsInput | Badge::ResponseReady)
            )
            .then(Instant::now);
        }
    }

    fn update(&mut self, state: &str, id: &str) {
        let previous = self.badge();
        match (state, id) {
            ("blocked", _) => {
                if self.prompts.len() < 64 {
                    self.prompts.insert(id.to_owned());
                }
                if self.program == TabProgram::Claude {
                    self.working = true;
                }
            }
            ("clear" | "reset" | "error", "") => {
                self.prompts.clear();
                self.working = false;
                self.unread = false;
            }
            ("clear", _) => self.prompts.retain(|prompt| {
                prompt != id
                    && !prompt
                        .strip_prefix(id)
                        .is_some_and(|tail| tail.starts_with('/'))
            }),
            ("working", "") => {
                self.prompts.remove("");
                self.working = true;
                self.unread = false;
            }
            ("idle", "") => {
                self.prompts.remove("");
                self.unread |= std::mem::take(&mut self.working);
            }
            ("done", "") => {
                self.prompts.remove("");
                if self.program == TabProgram::Claude {
                    self.prompts.clear();
                }
                self.working = false;
                self.unread = true;
            }
            ("idle" | "working" | "done" | "error", _) => {
                self.prompts.remove(id);
            }
            _ => {}
        }
        self.update_readiness(previous);
    }
}

#[test]
fn readiness_uses_badge_transitions_and_survives_duplicate_reports() {
    let mut activity = AgentActivity::new(TabProgram::Codex);
    activity.status.update("working", "");
    assert_eq!(activity.ready_since(), None);
    activity.status.update("blocked", "approve");
    let blocked_at = activity.ready_since().unwrap();
    activity.status.update("blocked", "approve");
    activity.visit();
    assert_eq!(activity.ready_since(), Some(blocked_at));
    activity.status.update("clear", "approve");
    assert_eq!(activity.ready_since(), None);
    activity.status.update("done", "");
    assert!(activity.ready_since().unwrap() >= blocked_at);
    activity.visit();
    assert_eq!(activity.ready_since(), None);
    activity.status.update("done", "");
    activity.reset();
    assert_eq!(activity.ready_since(), None);
}

impl Perform for Status {
    fn osc_dispatch(&mut self, params: &[&[u8]], _: bool) {
        match (self.program, params) {
            (TabProgram::Codex, [b"0" | b"2", title]) => {
                if let Some(reference) = CodexReference::from_title(title) {
                    let same = self.codex_reference.is_some_and(|previous| {
                        previous.same_thread(reference)
                    });
                    if same && reference.id().is_none() {
                        return;
                    }
                    if !same {
                        self.codex_worked =
                            self.working && self.codex_reference.is_none();
                    }
                    self.codex_reference = Some(reference);
                }
            }
            (TabProgram::Codex, [b"7501", report])
                if report.len() <= 4096
                    && let Ok(report) = std::str::from_utf8(report) =>
            {
                let mut app = "";
                let mut state = "";
                let mut id = "";
                for (key, value) in
                    report.split(':').filter_map(|pair| pair.split_once('='))
                {
                    match key {
                        "app" => app = value,
                        "state" => state = value,
                        "id" => id = value,
                        _ => {}
                    }
                }
                if valid_id(id)
                    && (app == "codex" || app.is_empty() && state == "clear")
                {
                    if state == "working" && id.is_empty() {
                        self.codex_worked = true;
                    }
                    self.update(state, id);
                }
            }
            (TabProgram::Claude, [b"777", b"notify", title, report])
                if *title == CLAUDE_TITLE.as_bytes()
                    && let Ok(report) = std::str::from_utf8(report)
                    && let Some((state, id)) = report.split_once(':') =>
            {
                if state == "clear" {
                    for id in id
                        .split(',')
                        .filter(|id| !id.is_empty() && valid_id(id))
                    {
                        self.update("clear", id);
                    }
                } else if valid_id(id) {
                    self.update(state, id);
                }
            }
            _ => {}
        }
    }
}

fn valid_id(id: &str) -> bool {
    id.len() <= 128
        && id.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || b"_./+-".contains(&byte)
        })
}

#[derive(Default, Deserialize)]
struct ClaudeEvent {
    #[serde(rename = "tool_use_id")]
    id: Option<String>,
    #[serde(rename = "tool_name")]
    name: Option<String>,
    #[serde(rename = "tool_input")]
    input: Option<serde_json::Value>,
}

impl ClaudeEvent {
    fn permission_id(&self) -> Option<String> {
        // PermissionRequest omits the tool use ID supplied at tool completion.
        let mut hash = DefaultHasher::new();
        self.name.as_ref()?.hash(&mut hash);
        self.input.as_ref()?.to_string().hash(&mut hash);
        Some(format!("permission-{:016x}", hash.finish()))
    }
}

/// Return an in-terminal status update to an interactive Claude Code hook.
pub fn report_claude_activity(state: &str) -> io::Result<()> {
    write_claude_activity(state, io::stdin().lock(), io::stdout().lock())
}

fn write_claude_activity(
    state: &str,
    input: impl Read,
    mut output: impl Write,
) -> io::Result<()> {
    let (state, id) = match state {
        "blocked" | "permission" | "clear" => {
            let mut parser =
                serde_json::Deserializer::from_reader(input.take(64 * 1024));
            let event =
                ClaudeEvent::deserialize(&mut parser).unwrap_or_default();
            let permission = event.permission_id();
            let id = event.id.filter(|id| valid_id(id));
            match state {
                "permission" => {
                    ("blocked", id.or(permission).unwrap_or_default())
                }
                "blocked" => ("blocked", id.unwrap_or_default()),
                _ => {
                    let ids = id
                        .into_iter()
                        .chain(permission)
                        .collect::<Vec<_>>()
                        .join(",");
                    if ids.is_empty() {
                        return Ok(());
                    }
                    ("clear", ids)
                }
            }
        }
        "working" | "done" | "reset" => (state, String::new()),
        _ => return Ok(()),
    };
    let sequence = format!("\x1b]777;notify;{CLAUDE_TITLE};{state}:{id}\x07");
    serde_json::to_writer(&mut output, &json!({"terminalSequence": sequence}))?;
    writeln!(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_saves_the_thread_announced_by_its_own_terminal() {
        let mut activity = AgentActivity::new(TabProgram::Codex);
        activity.feed(b"\x1b]0;codex | 01a27624-682d-7e73-9a07-f9c24... | 01a27624-682d-7e73-9a07-f9c247e080e5\x1b\\");
        activity.feed(b"\x1b]7501;state=working:app=codex\x07");
        activity.feed(
            b"\x1b]2;codex | 01a27624-682d-7e73-9a07-f9c24... | Renamed\x07",
        );
        let id = uuid::Uuid::parse_str("01a27624-682d-7e73-9a07-f9c247e080e5")
            .unwrap();
        assert_eq!(activity.codex_session_id(None), Some(id));
        activity.feed(b"\x1b]0;codex | 01a27624-682d-7e73-9a07-f9c25... | 01a27624-682d-7e73-9a07-f9c257e080e5\x07");
        activity.feed(b"\x1b]7501;state=working:app=codex\x07");
        assert_ne!(activity.codex_session_id(Some(id)), Some(id));
    }

    #[test]
    fn codex_uses_complete_sequences_and_keeps_pending_approvals() {
        let mut activity = AgentActivity::new(TabProgram::Codex);
        activity.feed(b"\x1b]7501;state=idle:app=codex\x1b\\");
        assert_eq!(activity.badge(), None);
        activity.feed(b"normal output\x1b]7501;state=work");
        activity.feed(b"ing:app=codex\x07");
        assert_eq!(activity.badge(), Some(Badge::Working));
        activity.feed(b"\x1b]7501;state=blocked:app=codex:id=approval\x07");
        activity.feed(b"\x1b]7501;state=idle:app=codex\x07");
        activity.visit();
        assert_eq!(activity.badge(), Some(Badge::NeedsInput));
        activity.feed(b"\x1b]7501;state=clear:id=approval\x07");
        assert_eq!(activity.badge(), None);
        activity.feed(b"\x1b]7501;state=working:app=codex\x07\x1b]7501;state=idle:app=codex\x07");
        assert_eq!(activity.badge(), Some(Badge::ResponseReady));
        activity.visit();
        assert_eq!(activity.badge(), None);
    }

    #[test]
    fn claude_clears_only_the_prompt_that_was_handled() {
        let mut activity = AgentActivity::new(TabProgram::Claude);
        activity
            .feed(b"\x1b]777;notify;Keybred Claude status;blocked:tool1\x07");
        activity
            .feed(b"\x1b]777;notify;Keybred Claude status;blocked:tool2\x07");
        activity.feed(b"\x1b]777;notify;Keybred Claude status;clear:tool2\x07");
        assert_eq!(activity.badge(), Some(Badge::NeedsInput));
        activity.feed(b"\x1b]777;notify;Keybred Claude status;clear:tool1\x07");
        assert_eq!(activity.badge(), Some(Badge::Working));
        activity.feed(b"\x1b]777;notify;Keybred Claude status;done:\x07");
        assert_eq!(activity.badge(), Some(Badge::ResponseReady));
        activity.reset();
        assert_eq!(activity.badge(), None);
    }

    #[test]
    fn ignores_unrelated_and_malformed_status_reports() {
        let mut activity = AgentActivity::new(TabProgram::Codex);
        activity.feed(b"\x1b]7501;state=blocked:app=other\x07");
        activity.feed(b"\x1b]7501;state=blocked:app=codex:id=invalid id\x07");
        activity.feed(b"\x1b]7501;state=bogus:app=codex:extra=ignored\x07");
        activity.feed(b"\x1b]777;notify;Keybred Claude status;done:\x07");
        assert_eq!(activity.badge(), None);
        activity.feed(b"\x1b]7501;state=blocked:app=codex:id=prompt/step\x07");
        activity.feed(b"\x1b]7501;state=working:app=codex:id=other\x07");
        assert_eq!(activity.badge(), Some(Badge::NeedsInput));
        activity.feed(b"\x1b]7501;state=clear:id=prompt\x07");
        assert_eq!(activity.badge(), None);
    }

    #[test]
    fn claude_hook_reports_status_without_changing_provider_decisions() {
        let mut activity = AgentActivity::new(TabProgram::Claude);
        let event: &[u8] =
            br#"{"tool_use_id":"tool1","tool_input":{"text":"private"}}"#;
        for (signal, input, badge) in [
            ("working", &b""[..], Some(Badge::Working)),
            ("blocked", event, Some(Badge::NeedsInput)),
            ("clear", event, Some(Badge::Working)),
            ("done", &b""[..], Some(Badge::ResponseReady)),
            ("reset", &b""[..], None),
        ] {
            let mut output = Vec::new();
            write_claude_activity(signal, input, &mut output).unwrap();
            let message: serde_json::Value =
                serde_json::from_slice(&output).unwrap();
            assert_eq!(message.as_object().unwrap().len(), 1);
            activity
                .feed(message["terminalSequence"].as_str().unwrap().as_bytes());
            assert_eq!(activity.badge(), badge);
        }
        let mut output = Vec::new();
        write_claude_activity("ignored", &b""[..], &mut output).unwrap();
        write_claude_activity("clear", &b"{}"[..], &mut output).unwrap();
        assert_eq!(output, Vec::<u8>::new());
    }

    #[test]
    fn claude_matches_a_permission_without_a_tool_use_id() {
        let mut activity = AgentActivity::new(TabProgram::Claude);
        let tool: &[u8] =
            br#"{"tool_name":"Edit","tool_input":{"path":"one"}}"#;
        let other: &[u8] =
            br#"{"tool_name":"Edit","tool_input":{"path":"two"}}"#;
        for (signal, input, badge) in [
            ("permission", tool, Some(Badge::NeedsInput)),
            ("clear", other, Some(Badge::NeedsInput)),
            ("clear", tool, Some(Badge::Working)),
        ] {
            let mut output = Vec::new();
            write_claude_activity(signal, input, &mut output).unwrap();
            let message: serde_json::Value =
                serde_json::from_slice(&output).unwrap();
            activity
                .feed(message["terminalSequence"].as_str().unwrap().as_bytes());
            assert_eq!(activity.badge(), badge);
        }
    }
}
