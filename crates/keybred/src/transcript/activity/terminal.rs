//! Correlate Codex terminal checks with the command that opened the PTY.

use serde_json::Value;
use std::collections::HashMap;

use super::{
    ShellResult, TerminalFollowup, TerminalInteraction, ToolEvent, ToolKind,
    ToolResult,
    helpers::{Helpers, Invocation},
};

#[derive(Clone, Default)]
pub(in crate::transcript) struct TerminalCalls {
    helpers: Helpers,
    commands: HashMap<String, bool>,
    running: HashMap<u64, Running>,
    candidates: HashMap<u64, Option<String>>,
    checks: HashMap<String, Option<LinkedCheck>>,
}

#[derive(Clone)]
struct Running {
    command: String,
    saved: bool,
}

#[derive(Clone)]
struct LinkedCheck {
    command: String,
    interaction: TerminalInteraction,
    poll_input: Option<String>,
    candidate: bool,
}

impl TerminalCalls {
    pub(in crate::transcript) fn expects_shell_result(&self, id: &str) -> bool {
        self.commands.contains_key(id) || self.checks.contains_key(id)
    }

    pub(in crate::transcript) fn retain(
        &mut self,
        event: &mut ToolEvent,
        payload: &Value,
    ) -> bool {
        if payload["name"] == "exec"
            && let Some(input) = payload["input"].as_str()
            && let ToolEvent::Call {
                kind,
                title,
                command,
                interaction,
                saved_helper,
                ..
            } = event
            && let Some(invocation) = self.helpers.observe(input)
        {
            *saved_helper = true;
            match invocation {
                Invocation::Launch(cmd) => {
                    *kind = ToolKind::Command;
                    *title = "Run command".into();
                    *command = Some(super::preview(&cmd, super::PREVIEW_BYTES));
                }
                Invocation::Poll(check) => {
                    *kind = ToolKind::TerminalInteraction;
                    *title = "Terminal interaction".into();
                    *interaction = Some(check);
                }
            }
        }
        match event {
            ToolEvent::Call {
                id,
                kind: ToolKind::Command,
                saved_helper,
                ..
            } => {
                self.commands.insert(id.clone(), *saved_helper);
            }
            ToolEvent::Call {
                id,
                interaction: Some(interaction),
                saved_helper,
                input,
                ..
            } => {
                let check =
                    self.checks.entry(id.clone()).or_insert_with(|| {
                        let session = interaction.session;
                        let (command, saved) =
                            if let Some(run) = self.running.get(&session) {
                                (&run.command, run.saved)
                            } else {
                                (self.candidates.get(&session)?.as_ref()?, true)
                            };
                        Some(LinkedCheck {
                            command: command.clone(),
                            interaction: *interaction,
                            candidate: !self.running.contains_key(&session),
                            poll_input: (*saved_helper
                                || saved && !interaction.sent_input)
                                .then(|| input.clone()),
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
        if let Some(saved) = self.commands.remove(id) {
            if saved
                && !result.failed
                && result.shell.is_none()
                && result.images.is_empty()
                && result.wall_time.is_some()
                && let Ok(session) = result.output.parse::<u64>()
                && !self.running.contains_key(&session)
            {
                // This helper prints either a session ID or stdout. Keep the
                // number visible until a matching shell response confirms it.
                self.candidates
                    .entry(session)
                    .and_modify(|candidate| *candidate = None)
                    .or_insert_with(|| Some(id.clone()));
            }
            if let Some(ShellResult {
                session: Some(session),
                exit: None,
            }) = result.shell
                && result.is_running()
                && !result.failed
            {
                self.candidates.remove(&session);
                self.running.insert(
                    session,
                    Running {
                        command: id.clone(),
                        saved,
                    },
                );
            }
        }
        let Some(Some(check)) = self.checks.remove(id) else {
            return true;
        };
        let TerminalInteraction {
            session,
            sent_input,
        } = check.interaction;
        let candidate = self.candidates.get(&session).and_then(Option::as_ref);
        let current = self
            .running
            .get(&session)
            .is_some_and(|run| run.command == check.command);
        let confirmed = candidate == Some(&check.command);
        let evidence = result.shell.is_some_and(|shell| {
            shell.session == Some(session) || shell.exit.is_some()
        });
        if (check.candidate && !confirmed && !current)
            || ((check.candidate || check.poll_input.is_some()) && !evidence)
            || result
                .shell
                .and_then(|shell| shell.session)
                .is_some_and(|returned| returned != session)
        {
            result.followup = Some(TerminalFollowup::Unlinked);
            result.poll_input = check.poll_input;
            return true;
        }
        let exited = result.shell.is_some_and(|shell| shell.exit.is_some());
        if confirmed {
            self.candidates.remove(&session);
            if !exited {
                self.running.insert(
                    session,
                    Running {
                        command: check.command.clone(),
                        saved: true,
                    },
                );
            }
        }
        if exited && current {
            self.running.remove(&session);
        }
        result.followup = Some(if sent_input && (!result.failed || exited) {
            TerminalFollowup::InputSent
        } else {
            TerminalFollowup::Poll
        });
        *id = check.command;
        result.polled_session = Some(session);
        result.poll_input = check.poll_input;
        result.poll_input.is_some()
            || result.followup == Some(TerminalFollowup::InputSent)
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
        calls.retain(&mut event, payload).then_some(event)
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
    fn saved_helpers_preserve_numeric_output_until_a_poll_confirms_it() {
        let mut calls = TerminalCalls::default();
        let helper = |id, input| json!({"type":"custom_tool_call","call_id":id,"name":"exec","input":input});
        let setup = concat!(
            r#"store('run',`async(cmd,opts={})=>tools.exec_command({cmd,login:false,...opts})`)"#,
            "\n",
            r#"store('esc',`async(cmd,justification,extra={})=>{let r=await eval(load('run'))(cmd,{sandbox_permissions:'require_escalated',justification,...extra});text(r.session_id??r.output);if(r.exit_code)text(r.exit_code)}`)"#,
            "\n",
            r#"store('poll',`async(id,wait=1000)=>text(await tools.write_stdin({session_id:id,chars:'',yield_time_ms:wait,max_output_tokens:500}))`)"#
        );
        feed(&mut calls, &helper("setup", setup));
        let launch = r#"await eval(load('esc'))("echo 7","example")"#;
        feed(&mut calls, &helper("print", launch));
        let printed = json!({"type":"custom_tool_call_output","call_id":"print",
            "output":"Script completed\nWall time 0.1 seconds\nOutput:\n7"});
        assert!(matches!(feed(&mut calls,&printed),
            Some(ToolEvent::Result{result,..}) if result.output == "7" && !result.is_running()));
        let poll = "await eval(load('poll'))(7,1000)";
        assert!(feed(&mut calls, &helper("check", poll)).is_none());
        assert!(matches!(result(&mut calls,"check",json!({"session_id":8})),
            Some((id,Some(TerminalFollowup::Unlinked))) if id=="check"));
        feed(
            &mut calls,
            &helper("replace", "store ('poll',`async()=>text(7)`)"),
        );
        assert!(matches!(
            feed(&mut calls, &helper("later", poll)),
            Some(ToolEvent::Call {
                kind: ToolKind::Batch,
                ..
            })
        ));
        let next = json!({"type":"custom_tool_call_output","call_id":"second",
            "output":"Script completed\nWall time 0.1 seconds\nOutput:\n7"});
        feed(&mut calls, &helper("second", launch));
        feed(&mut calls, &next);
        assert!(check(&mut calls, "ambiguous", 7));
        assert!(
            matches!(result(&mut calls,"ambiguous",json!({"exit_code":2})),
            Some((id,None)) if id=="ambiguous")
        );
        let single = json!({"type":"custom_tool_call_output","call_id":"third",
            "output":"Script completed\nWall time 0.1 seconds\nOutput:\n12"});
        feed(&mut calls, &helper("third", launch));
        feed(&mut calls, &single);
        assert!(!check(&mut calls, "direct", 12));
        let response = json!({"type":"function_call_output","call_id":"direct",
            "output":r#"{"chunk_id":"x","exit_code":0,"output":""}"#});
        assert!(matches!(feed(&mut calls,&response),
            Some(ToolEvent::Result {id,result}) if id=="third" && result.poll_input.is_some()));

        feed(&mut calls, &helper("number", launch));
        feed(
            &mut calls,
            &json!({"type":"custom_tool_call_output","call_id":"number",
            "output":"Script completed\nWall time 0.1 seconds\nOutput:\n13"}),
        );
        feed(
            &mut calls,
            &json!({"type":"function_call","call_id":"send","name":"write_stdin",
            "arguments":r#"{"session_id":13,"chars":"yes\n"}"#}),
        );
        let failed = json!({"type":"function_call_output","call_id":"send",
            "output":"Unknown session 13","is_error":true});
        assert!(matches!(feed(&mut calls,&failed),
            Some(ToolEvent::Result {id,result}) if id=="send" && result.followup==Some(TerminalFollowup::Unlinked)));

        start(&mut calls, "owner", 14);
        feed(&mut calls, &helper("stdout", launch));
        feed(
            &mut calls,
            &json!({"type":"custom_tool_call_output","call_id":"stdout",
            "output":"Script completed\nWall time 0.1 seconds\nOutput:\n14"}),
        );
        assert!(!check(&mut calls, "done", 14));
        result(&mut calls, "done", json!({"exit_code":0}));
        assert!(check(&mut calls, "after", 14));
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
