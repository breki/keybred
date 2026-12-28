use std::collections::VecDeque;

use super::{Activity, Div, Monospace, ParentElement, div};

const STOP_HOOK: &str = concat!(
    "bash -c 'root=\"$(git rev-parse --show-toplevel)\" && ",
    "bash \"$root/scripts/check-rustbase-pin.sh\" && ",
    "bash \"$root/.rustbase/scripts/codex-stop-check.sh\"' <<< '{}'"
);
pub(super) const CHECKS: &str =
    "Rustbase pin · Format · Clippy · Rustdoc · Tests";

#[derive(Default)]
pub(super) struct PollHistory {
    count: usize,
    recent: VecDeque<String>,
}

impl PollHistory {
    pub(super) fn push(&mut self, poll: String) {
        self.count += 1;
        if self.recent.len() == 16 {
            self.recent.pop_front();
        }
        self.recent.push_back(poll);
    }
}

impl Activity {
    pub(super) fn is_stop_hook(&self) -> bool {
        self.command.as_deref().is_some_and(|command| {
            command.strip_prefix("time ").unwrap_or(command) == STOP_HOOK
        })
    }

    pub(super) fn caption(&self) -> Option<&str> {
        if self.is_stop_hook() {
            Some("Keybred Stop hook")
        } else {
            self.command.as_deref()
        }
    }

    pub(super) fn command_time(&self) -> Option<f64> {
        if !self.command.as_deref()?.starts_with("time ") {
            return None;
        }
        let result = self.result.as_ref()?;
        result.shell?.exit?;
        let mut lines = result.output.trim_end().lines().rev();
        lines.next()?.strip_prefix("sys\t")?;
        lines.next()?.strip_prefix("user\t")?;
        let real = lines.next()?.strip_prefix("real\t")?.strip_suffix('s')?;
        let (minutes, seconds) = real.split_once('m')?;
        let elapsed = f64::from(minutes.parse::<u32>().ok()?) * 60.
            + seconds.parse::<f64>().ok()?;
        (elapsed.is_finite() && elapsed >= 0.).then_some(elapsed)
    }

    pub(super) fn visible_polls(&self) -> impl Iterator<Item = &str> {
        (self.polls.count > self.polls.recent.len())
            .then_some("… (earlier polls omitted)")
            .into_iter()
            .chain(self.polls.recent.iter().map(String::as_str))
            .filter(|_| self.expanded)
    }

    pub(super) fn session_label(&self) -> Option<String> {
        let session = self.session?;
        let polls = self.polls.count;
        if polls == 0 {
            return None;
        }
        let unit = if polls == 1 { "poll" } else { "polls" };
        Some(format!("Session {session} · {polls} {unit}"))
    }

    pub(super) fn command_summary(
        &self,
        monospace: Monospace<'_>,
    ) -> Option<Div> {
        self.expanded.then(|| {
            div()
                .children(self.is_stop_hook().then_some(CHECKS))
                .children(
                    self.session_label()
                        .map(|label| monospace.style(div()).child(label)),
                )
        })
    }
}

#[test]
fn hook_footer_reports_the_whole_run_and_copy_includes_poll_details() {
    use crate::transcript::{
        ShellResult, TerminalFollowup, ToolKind, ToolResult,
    };
    let mut activity = Activity {
        saved_command: Some("await eval(load('hook'))()".into()),
        kind: ToolKind::Command,
        session: Some(33401),
        command: Some(format!("time {STOP_HOOK}")),
        result: Some(ToolResult {
            status: Some("Running".into()),
            wall_time: Some(3.3),
            ..ToolResult::default()
        }),
        ..Activity::default()
    };
    activity.append_terminal_result(ToolResult {
        poll_input: Some("await eval(load('poll'))(33401,20000)".into()),
        wall_time: Some(20.),
        followup: Some(TerminalFollowup::Poll),
        ..ToolResult::default()
    });
    activity.append_terminal_result(ToolResult {
        poll_input: Some("await eval(load('poll'))(33401,30000)".into()),
        wall_time: Some(28.3),
        output: "{}\n\nreal\t1m7.115s\nuser\t3m24.608s\nsys\t0m14.893s\n"
            .into(),
        shell: Some(ShellResult {
            session: None,
            exit: Some(0),
        }),
        followup: Some(TerminalFollowup::Poll),
        ..ToolResult::default()
    });
    assert_eq!(activity.caption(), Some("Keybred Stop hook"));
    assert_eq!(activity.status(), "Succeeded");
    assert_eq!(activity.wall_time().as_deref(), Some("67.1 s"));
    assert_eq!(
        activity.session_label().as_deref(),
        Some("Session 33401 · 2 polls")
    );
    let mut copy = String::new();
    activity.append_clipboard(&mut copy);
    assert!(!copy.contains("write_stdin"));
    activity.expanded = true;
    activity.append_clipboard(&mut copy);
    assert!(copy.contains("write_stdin · 20.0 s"));
    assert!(copy.contains("write_stdin · 28.3 s"));
    assert!(copy.contains("33401,30000"));
    assert!(copy.contains(STOP_HOOK));
    activity.result.as_mut().unwrap().output =
        "real\t0m22.502s\nuser\t0m17.057s\nsys\t0m5.949s\n".into();
    assert_eq!(activity.wall_time().as_deref(), Some("22.5 s"));
    activity.command = Some(format!("printf '%s' '{STOP_HOOK}' <<< '{{}}'"));
    assert!(!activity.is_stop_hook());
    activity.command = Some("cat report".into());
    assert_eq!(activity.wall_time().as_deref(), Some("3.3 s"));
}

#[test]
fn long_poll_history_keeps_the_count_and_latest_calls() {
    let mut activity = Activity {
        session: Some(1),
        expanded: true,
        ..Activity::default()
    };
    for i in 1..=20 {
        activity.polls.push(format!("poll {i}"));
    }
    assert_eq!(
        activity.session_label().as_deref(),
        Some("Session 1 · 20 polls")
    );
    let visible: Vec<_> = activity.visible_polls().collect();
    assert_eq!(visible.len(), 17);
    assert_eq!(visible[0], "… (earlier polls omitted)");
    assert_eq!(visible[1], "poll 5");
    assert_eq!(visible[16], "poll 20");
}
