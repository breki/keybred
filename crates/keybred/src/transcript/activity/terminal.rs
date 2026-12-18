//! Correlate Codex terminal checks with the command that opened the PTY.

use std::collections::{HashMap, HashSet};

use super::{
    ShellResult, TerminalFollowup, TerminalInteraction, ToolEvent, ToolKind,
    ToolResult,
};

#[derive(Clone, Default)]
pub(in crate::transcript) struct TerminalCalls {
    commands: HashSet<String>,
    running: HashMap<u64, String>,
    checks: HashMap<String, Option<LinkedCheck>>,
}

#[derive(Clone)]
struct LinkedCheck {
    command: String,
    interaction: TerminalInteraction,
}

impl TerminalCalls {
    pub(in crate::transcript) fn expects_shell_result(&self, id: &str) -> bool {
        self.commands.contains(id) || self.checks.contains_key(id)
    }

    pub(in crate::transcript) fn retain(
        &mut self,
        event: &mut ToolEvent,
    ) -> bool {
        match event {
            ToolEvent::Call {
                id,
                kind: ToolKind::Command,
                ..
            } => {
                self.commands.insert(id.clone());
            }
            ToolEvent::Call {
                id,
                interaction: Some(interaction),
                ..
            } => {
                let check =
                    self.checks.entry(id.clone()).or_insert_with(|| {
                        self.running.get(&interaction.session).map(|command| {
                            LinkedCheck {
                                command: command.clone(),
                                interaction: *interaction,
                            }
                        })
                    });
                return check.is_none();
            }
            ToolEvent::Result { id, result } => {
                return self.result(id, result);
            }
            ToolEvent::Call { .. } => {}
        }
        true
    }

    fn result(&mut self, id: &mut String, result: &mut ToolResult) -> bool {
        if self.commands.remove(id)
            && let Some(ShellResult {
                session: Some(session),
                exit: None,
            }) = result.shell
            && result.is_running()
            && !result.failed
        {
            self.running.insert(session, id.clone());
        }
        let Some(Some(check)) = self.checks.remove(id) else {
            return true;
        };
        let TerminalInteraction {
            session,
            sent_input,
        } = check.interaction;
        if result
            .shell
            .and_then(|shell| shell.session)
            .is_some_and(|returned| returned != session)
        {
            result.followup = Some(TerminalFollowup::Unlinked);
            return true;
        }
        let exited = result.shell.is_some_and(|shell| shell.exit.is_some());
        if exited && self.running.get(&session) == Some(&check.command) {
            self.running.remove(&session);
        }
        result.followup = Some(if sent_input && (!result.failed || exited) {
            TerminalFollowup::InputSent
        } else {
            TerminalFollowup::Poll
        });
        *id = check.command;
        result.followup == Some(TerminalFollowup::InputSent)
            || result.failed
            || exited
            || !result.output.is_empty()
            || !result.images.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn feed(calls: &mut TerminalCalls, payload: &Value) -> Option<ToolEvent> {
        let shell = payload["call_id"]
            .as_str()
            .is_some_and(|id| calls.expects_shell_result(id));
        let mut event = ToolEvent::codex(payload, shell).unwrap();
        calls.retain(&mut event).then_some(event)
    }

    fn start(calls: &mut TerminalCalls, id: &str, session: u64) {
        let call = json!({
            "type":"function_call","call_id":id,"name":"exec_command",
            "arguments":r#"{"cmd":"build"}"#
        });
        assert!(feed(calls, &call).is_some());
        assert!(result(calls, id, json!({"session_id":session})).is_some());
    }

    fn check(calls: &mut TerminalCalls, id: &str, session: u64) -> bool {
        let call = json!({
            "type":"function_call","call_id":id,"name":"write_stdin",
            "arguments":json!({"session_id":session,"chars":""}).to_string()
        });
        feed(calls, &call).is_some()
    }

    fn result(
        calls: &mut TerminalCalls,
        id: &str,
        mut shell: Value,
    ) -> Option<(String, Option<TerminalFollowup>)> {
        shell["chunk_id"] = "fixture".into();
        if shell["output"].is_null() {
            shell["output"] = "log\n".into();
        }
        let payload = json!({
            "type":"function_call_output","call_id":id,"output":shell.to_string()
        });
        match feed(calls, &payload)? {
            ToolEvent::Result { id, result } => Some((id, result.followup)),
            ToolEvent::Call { .. } => panic!("expected terminal result"),
        }
    }

    #[test]
    fn checks_stay_with_their_command_when_sessions_interleave_or_are_reused() {
        let mut calls = TerminalCalls::default();
        assert!(check(&mut calls, "orphan", 7));
        start(&mut calls, "first", 7);
        start(&mut calls, "other", 8);
        assert!(!check(&mut calls, "late", 7));
        assert!(!check(&mut calls, "finish", 7));
        assert!(!check(&mut calls, "other-check", 8));
        assert!(matches!(
            result(&mut calls, "finish", json!({"exit_code":2})),
            Some((id, Some(TerminalFollowup::Poll))) if id == "first"
        ));
        assert!(check(&mut calls, "after-exit", 7));
        start(&mut calls, "replacement", 7);
        assert!(matches!(
            result(&mut calls, "late", json!({"exit_code":0})),
            Some((id, Some(TerminalFollowup::Poll))) if id == "first"
        ));
        assert!(matches!(
            result(&mut calls, "other-check", json!({"session_id":8})),
            Some((id, Some(TerminalFollowup::Poll))) if id == "other"
        ));
        assert!(!check(&mut calls, "mismatch", 7));
        assert!(matches!(
            result(&mut calls, "mismatch", json!({"session_id":8})),
            Some((id, Some(TerminalFollowup::Unlinked))) if id == "mismatch"
        ));
        assert!(!check(&mut calls, "replacement-check", 7));
        assert!(matches!(
            result(&mut calls, "replacement-check", json!({"session_id":7})),
            Some((id, Some(TerminalFollowup::Poll))) if id == "replacement"
        ));
        calls = TerminalCalls::default();
        assert!(check(&mut calls, "after-reset", 7));
    }
}
