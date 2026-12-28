use super::{
    App, Batch, BatchCall, BatchResult, Block, BlockControls, ClaudeCall, Div,
    Font, FontWeight, ImageLinks, Path, Pixels, Role, Row, TerminalFollowup,
    Timestamp, ToolEvent, ToolKind, ToolResult, TranscriptPanel, UiColors, div,
    render_block, rgb,
};
use gpui::prelude::FluentBuilder;
use gpui::{ParentElement, Styled};
use std::fmt::Write as _;

mod command;

#[derive(Default)]
pub(super) struct Activity {
    pub(super) title: String,
    pub(super) kind: ToolKind,
    pub(super) input: String,
    pub(super) command: Option<String>,
    pub(super) claude: Option<ClaudeCall>,
    pub(super) result: Option<ToolResult>,
    pub(super) expanded: bool,
    terminal_input_sent: bool,
    terminal_check_failed: bool,
    pub(super) batch: Batch,
    pub(super) wait: Option<WaitSeries>,
    session: Option<u64>,
    saved_command: Option<String>,
    polls: command::PollHistory,
}

pub(super) struct WaitSeries {
    pub(super) target: String,
    pub(super) earlier: Vec<ToolResult>,
}

impl WaitSeries {
    pub(super) fn append(
        &mut self,
        target: &str,
        latest: &mut Option<ToolResult>,
    ) -> bool {
        if self.target != target
            || latest
                .as_ref()
                .is_none_or(|result| !result.images.is_empty())
        {
            return false;
        }
        self.earlier.extend(latest.take());
        true
    }
}

#[test]
fn wait_series_retains_checks_and_adds_measured_time_for_the_same_task() {
    let mut latest = Some(ToolResult {
        wall_time: Some(21.),
        output: "A progress message".into(),
        ..ToolResult::default()
    });
    let mut wait = WaitSeries {
        target: "cell-one".into(),
        earlier: Vec::new(),
    };
    assert!(!wait.append("cell-two", &mut latest));
    assert!(wait.append("cell-one", &mut latest));
    assert!(!wait.append("cell-one", &mut latest));
    assert_eq!(wait.earlier[0].output, "A progress message");
    let activity = Activity {
        wait: Some(wait),
        result: Some(ToolResult {
            wall_time: Some(2.),
            status: Some("Succeeded".into()),
            ..ToolResult::default()
        }),
        ..Activity::default()
    };
    assert_eq!(activity.wall_time().as_deref(), Some("23.0 s"));
    assert_eq!(activity.status(), "Succeeded");
}

fn batch_status(results: &[BatchResult]) -> String {
    let mut labels = Vec::new();
    let failed = results
        .iter()
        .filter(|entry| entry.exit.is_some_and(|exit| exit != 0))
        .count();
    let succeeded =
        results.iter().filter(|entry| entry.exit == Some(0)).count();
    let pending = results.len() - failed - succeeded;
    if failed > 0 {
        labels.push(format!("{failed} failed"));
    }
    if succeeded > 0 {
        labels.push(format!("{succeeded} succeeded"));
    }
    if pending > 0 {
        labels.push(format!("{pending} without exit status"));
    }
    labels.join(" · ")
}

#[derive(Clone, Copy)]
pub(super) struct Monospace<'a> {
    pub(super) font: &'a Font,
    pub(super) size: Pixels,
}

impl Monospace<'_> {
    pub(super) fn style(self, element: Div) -> Div {
        element.font(self.font.clone()).text_size(self.size)
    }
}

fn batch_call_details(
    call: &BatchCall,
    result: Option<&BatchResult>,
    strip: impl Fn(String) -> Div,
    muted: gpui::Rgba,
    monospace: Monospace<'_>,
) -> Div {
    let status = result
        .and_then(|result| result.exit)
        .map(|exit| format!("Exit {exit}"));
    div()
        .flex()
        .flex_col()
        .gap_1()
        .py_1()
        .child(
            div()
                .flex()
                .justify_between()
                .gap_2()
                .child(div().min_w_0().truncate().child(call.name.clone()))
                .children(
                    status.map(|status| div().text_color(muted).child(status)),
                ),
        )
        .children(call.summary.as_ref().map(|summary| strip(summary.clone())))
        .children(
            result
                .filter(|result| !result.output.is_empty())
                .map(|result| {
                    monospace.style(div()).child(result.output.clone())
                }),
        )
}

fn wait_check_label(result: &ToolResult) -> String {
    let status = result.status.as_deref().unwrap_or(if result.failed {
        "Failed"
    } else {
        "Completed"
    });
    result.wall_time.map_or_else(
        || status.to_owned(),
        |seconds| format!("{status} · {seconds:.1} s"),
    )
}

fn edit_title(file: &str, project_root: &Path) -> String {
    let path = Path::new(file);
    let relative = path.strip_prefix(project_root).unwrap_or(path);
    format!(
        "Edit · {}",
        relative.to_string_lossy().replace(['\r', '\n'], " "),
    )
}

fn visible_input(
    input: String,
    kind: ToolKind,
    batch: &Batch,
    saved_helper: bool,
) -> String {
    let unresolved = kind == ToolKind::Batch
        && batch.calls.is_empty()
        && input.contains("load(");
    if saved_helper
        || (kind == ToolKind::Other || unresolved)
            && !input.trim_start().starts_with(['{', '['])
    {
        input
    } else {
        String::new()
    }
}

impl TranscriptPanel {
    pub(super) fn apply_activity(
        &mut self,
        event: ToolEvent,
        timestamp: Option<Timestamp>,
        cx: &mut App,
    ) -> bool {
        let (id, activity) = match event {
            ToolEvent::Call {
                id,
                title,
                kind,
                input,
                command,
                claude,
                batch,
                wait_target,
                saved_helper,
                ..
            } => {
                let mut input =
                    visible_input(input, kind, &batch, saved_helper);
                let saved_command = (saved_helper && kind == ToolKind::Command)
                    .then(|| std::mem::take(&mut input));
                let title = match &claude {
                    Some(ClaudeCall::Edit { file, .. }) => {
                        edit_title(file, &self.project_root)
                    }
                    _ => title,
                };
                (
                    id,
                    Activity {
                        title,
                        kind,
                        input,
                        saved_command,
                        command,
                        claude,
                        batch,
                        wait: wait_target.map(|target| WaitSeries {
                            target,
                            earlier: Vec::new(),
                        }),
                        ..Activity::default()
                    },
                )
            }
            ToolEvent::Result { id, mut result } => {
                if let Some(&index) = self.calls.get(&id) {
                    self.update_activity_result(index, result, cx);
                    return false;
                }
                let unlinked =
                    result.followup == Some(TerminalFollowup::Unlinked);
                let activity = Activity {
                    input: result.poll_input.take().unwrap_or_default(),
                    title: if unlinked {
                        "Terminal interaction"
                    } else {
                        "Tool result"
                    }
                    .into(),
                    kind: if unlinked {
                        ToolKind::TerminalInteraction
                    } else {
                        ToolKind::Other
                    },
                    result: Some(result),
                    ..Activity::default()
                };
                (id, activity)
            }
        };
        if self.calls.contains_key(&id) {
            return false;
        }
        if let Some(wait) = &activity.wait
            && let Some(index) = self.rows.len().checked_sub(1)
            && let Some(previous) = &mut self.rows[index].activity
            && let Some(series) = &mut previous.wait
            && series.append(&wait.target, &mut previous.result)
        {
            self.calls.insert(id, index);
            self.remeasure_row(index);
            return false;
        }
        self.calls.insert(id, self.rows.len());
        if activity.images().iter().any(|block| block.image.is_some()) {
            self.image_rows.insert(self.rows.len());
        }
        self.rows.push(Row {
            role: Role::Assistant,
            message: self.rows.last().map_or(0, |row| row.message + 1),
            first: false,
            timestamp,
            block: Block::default(),
            activity: Some(Box::new(activity)),
            voice_expanded: false,
        });
        true
    }

    fn update_activity_result(
        &mut self,
        index: usize,
        result: ToolResult,
        cx: &mut App,
    ) {
        let activity = self.rows[index]
            .activity
            .as_mut()
            .expect("tool call index points to an activity row");
        if matches!(
            result.followup,
            Some(TerminalFollowup::Poll | TerminalFollowup::InputSent)
        ) {
            activity.append_terminal_result(result);
        } else {
            for image in activity
                .images()
                .iter()
                .filter_map(|block| block.image.as_ref())
            {
                image.asset.clone().remove_asset(cx);
            }
            activity.session = result.shell.and_then(|shell| shell.session);
            activity.polls = command::PollHistory::default();
            activity.result = Some(result);
        }
        if activity.images().iter().any(|block| block.image.is_some()) {
            self.image_rows.insert(index);
        } else {
            self.image_rows.remove(&index);
        }
        self.remeasure_row(index);
    }
}

impl Activity {
    pub(super) fn images(&self) -> &[Block] {
        self.result.as_ref().map_or(&[], |result| &result.images)
    }

    pub(super) fn append_terminal_result(&mut self, mut next: ToolResult) {
        if let Some(input) = next.poll_input.take() {
            let timing = next
                .wall_time
                .map_or_else(String::new, |time| format!(" · {time:.1} s"));
            self.polls.push(format!("write_stdin{timing}\n{input}"));
        }
        let Some(result) = &mut self.result else {
            self.result = Some(next);
            return;
        };
        if self.saved_command.is_some()
            && let Some(session) = next.polled_session
            && result.shell.is_none()
            && result.output.parse::<u64>() == Ok(session)
        {
            self.session = Some(session);
            result.output.clear();
            result.status = next.status.clone();
            result.shell = next.shell;
            result.failed = next.failed;
        }
        self.terminal_input_sent |=
            next.followup == Some(TerminalFollowup::InputSent);
        let exit = next.shell.and_then(|shell| shell.exit);
        self.terminal_check_failed |= next.failed && exit.is_none();
        result.append_terminal_output(&next);
        result.images.append(&mut next.images);
        if let Some(exit) = exit
            && result.shell.is_none_or(|shell| shell.exit.is_none())
        {
            result.shell = next.shell;
            result.failed = exit != 0;
            result.status = Some(if exit == 0 {
                "Succeeded".into()
            } else {
                format!("Failed · exit {exit}")
            });
        }
    }

    pub(super) fn status(&self) -> &str {
        match &self.result {
            None if self.claude.is_some() => "Awaiting result",
            None => "No result yet",
            Some(result) => result.status.as_deref().unwrap_or(
                match (result.failed, &self.claude) {
                    (true, _) => "Failed",
                    (false, Some(ClaudeCall::Edit { .. })) => "Applied",
                    (false, Some(ClaudeCall::Bash)) => "Completed",
                    (false, None) => "Result received",
                },
            ),
        }
    }

    pub(super) fn wall_time(&self) -> Option<String> {
        if let Some(time) = self.command_time() {
            return Some(format!("{time:.1} s"));
        }
        let earlier = self.wait.iter().flat_map(|series| &series.earlier);
        let mut times = earlier
            .chain(self.result.iter())
            .filter_map(|result| result.wall_time);
        let seconds = times.next()? + times.sum::<f64>();
        if matches!(self.kind, ToolKind::Command | ToolKind::Batch)
            || self.wait.is_some()
        {
            Some(format!("{seconds:.1} s"))
        } else {
            Some(format!("Wall time: {seconds} s"))
        }
    }

    fn paired_batch_results(&self) -> Option<&[BatchResult]> {
        let results = &self.result.as_ref()?.batch;
        self.batch.matches(results).then_some(results)
    }

    fn details(&self) -> impl Iterator<Item = (&'static str, &str)> {
        let result = self.result.as_ref();
        let applied = result.is_some_and(|result| !result.failed);
        let edit = match &self.claude {
            Some(ClaudeCall::Edit { changes, .. }) => Some(
                result
                    .and_then(|result| result.edit_patch.as_deref())
                    .unwrap_or(changes),
            ),
            _ => None,
        };
        let output = result
            .filter(|_| self.paired_batch_results().is_none())
            .map_or("", |result| &result.output);
        [
            ("Command", self.command.as_deref().unwrap_or("")),
            (
                if applied {
                    "Changes"
                } else {
                    "Proposed changes"
                },
                edit.unwrap_or(""),
            ),
            (
                "Output",
                if applied && edit.is_some_and(|diff| !diff.is_empty()) {
                    ""
                } else {
                    output
                },
            ),
            ("exec_command", self.saved_command.as_deref().unwrap_or("")),
            ("Tool input", self.input.as_str()),
            (
                "Terminal input",
                if self.terminal_input_sent {
                    "Input sent"
                } else {
                    ""
                },
            ),
            (
                "Terminal check",
                if self.terminal_check_failed {
                    "A check failed"
                } else {
                    ""
                },
            ),
        ]
        .into_iter()
        .filter(|(label, text)| {
            !text.is_empty()
                && (self.expanded
                    || (self.wait.is_some() && *label == "Output"))
        })
    }

    pub(super) fn append_clipboard(&self, copied: &mut String) {
        copied.push_str(if self.is_stop_hook() {
            "Keybred Stop hook"
        } else {
            &self.title
        });
        copied.push_str(" · ");
        copied.push_str(self.status());
        if let Some(time) = self.wall_time() {
            copied.push('\n');
            copied.push_str(&time);
        }
        if !self.expanded
            && !self.is_stop_hook()
            && let Some(command) = self.caption()
        {
            copied.push('\n');
            copied.push_str(command.lines().next().unwrap_or(command));
        }
        if self.expanded && self.is_stop_hook() {
            let _ = write!(copied, "\n{}", command::CHECKS);
        }
        if self.expanded
            && let Some(label) = self.session_label()
        {
            let _ = write!(copied, "\n{label}");
        }
        let results = self.paired_batch_results();
        if self.expanded {
            for (index, call) in self.batch.calls.iter().enumerate() {
                let result = results.and_then(|results| results.get(index));
                let _ = write!(copied, "\n{}", call.name);
                if let Some(exit) = result.and_then(|result| result.exit) {
                    let _ = write!(copied, " · Exit {exit}");
                }
                if let Some(summary) = &call.summary {
                    let _ = write!(copied, "\n{summary}");
                }
                if let Some(result) =
                    result.filter(|result| !result.output.is_empty())
                {
                    let _ = write!(copied, "\n{}", result.output);
                }
            }
        }
        for result in self.visible_wait_checks() {
            let _ = write!(copied, "\n{}", wait_check_label(result));
            if !result.output.is_empty() {
                let _ = write!(copied, "\n{}", result.output);
            }
        }
        for (label, text) in self.details() {
            copied.push('\n');
            copied.push_str(label);
            copied.push('\n');
            copied.push_str(text);
        }
        for poll in self.visible_polls() {
            copied.push('\n');
            copied.push_str(poll);
        }
        for image in self.images() {
            copied.push('\n');
            copied.push_str(&image.text);
        }
    }

    pub(super) fn render(
        &self,
        colors: UiColors,
        background: u32,
        monospace: Monospace<'_>,
        images: Option<&ImageLinks>,
    ) -> Div {
        if matches!(self.kind, ToolKind::Command | ToolKind::Batch) {
            return self
                .render_execution(colors, background, monospace, images);
        }
        let marker = if self.expanded { "▾" } else { "▸" };
        let muted = crate::terminal::readable_text(colors.muted, background);
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_none().child(marker))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.title.clone()),
                    )
                    .child(
                        div()
                            .text_color(rgb(
                                if self
                                    .result
                                    .as_ref()
                                    .is_some_and(|result| result.failed)
                                {
                                    crate::terminal::readable_text(
                                        colors.error,
                                        background,
                                    )
                                } else {
                                    muted
                                },
                            ))
                            .child(self.status().to_owned()),
                    ),
            )
            .when(!self.expanded, |div| {
                div.children(self.command.as_deref().map(|command| {
                    monospace.style(gpui::div()).truncate().child(
                        command.lines().next().unwrap_or(command).to_owned(),
                    )
                }))
            })
            .children(self.wait_checks(monospace))
            .children(self.details().map(|(label, text)| {
                div()
                    .min_w_0()
                    .child(div().text_color(rgb(muted)).child(label))
                    .child(monospace.style(div()).child(text.to_owned()))
            }))
            .children(self.images().iter().enumerate().map(|(index, image)| {
                render_block(
                    image,
                    colors,
                    background,
                    monospace,
                    images,
                    index,
                    BlockControls::default(),
                )
            }))
            .children(
                self.output_placeholder()
                    .map(|message| div().text_color(rgb(muted)).child(message)),
            )
    }

    fn visible_wait_checks(&self) -> impl Iterator<Item = &ToolResult> {
        self.wait
            .iter()
            .flat_map(|wait| &wait.earlier)
            .filter(|result| {
                self.expanded || result.failed || !result.output.is_empty()
            })
    }

    fn wait_checks(
        &self,
        monospace: Monospace<'_>,
    ) -> impl Iterator<Item = Div> {
        self.visible_wait_checks().map(move |result| {
            div().child(wait_check_label(result)).children(
                (!result.output.is_empty()).then(|| {
                    monospace.style(div()).child(result.output.clone())
                }),
            )
        })
    }

    fn render_execution(
        &self,
        colors: UiColors,
        background: u32,
        monospace: Monospace<'_>,
        images: Option<&ImageLinks>,
    ) -> Div {
        let paired = self.paired_batch_results();
        let marker = if self.expanded { "▾" } else { "▸" };
        let caption = if let Some(command) = self.caption() {
            format!("{marker} {command}")
        } else if self.batch.calls.is_empty() {
            format!("{marker} {}", self.title)
        } else {
            let names = self
                .batch
                .calls
                .iter()
                .map(|call| call.name.as_str())
                .collect::<Vec<_>>()
                .join(" · ");
            format!("{marker} {names}")
        };
        let muted =
            rgb(crate::terminal::readable_text(colors.muted, background));
        let strip = |text: String| {
            monospace
                .style(div())
                .min_w_0()
                .rounded_sm()
                .px_2()
                .bg(rgb(colors.background))
                .text_color(rgb(colors.foreground))
                .child(text)
        };
        let per_call =
            self.batch.calls.iter().enumerate().map(|(index, call)| {
                let result = paired.and_then(|results| results.get(index));
                batch_call_details(call, result, strip, muted, monospace)
            });
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap_1()
            .child(strip(caption).when(!self.expanded, Styled::truncate))
            .children(self.command_summary(monospace))
            .children(per_call.filter(|_| self.expanded))
            .children(
                self.expanded
                    .then(|| self.title.strip_prefix("Run command · "))
                    .flatten()
                    .map(|description| {
                        div().text_color(muted).child(description.to_owned())
                    }),
            )
            .children(
                self.details()
                    .filter(|(label, _)| {
                        *label != "Command" || self.is_stop_hook()
                    })
                    .map(|(label, text)| {
                        div().child(div().text_color(muted).child(label)).child(
                            monospace.style(div()).child(text.to_owned()),
                        )
                    }),
            )
            .children(
                self.visible_polls()
                    .map(|poll| monospace.style(div()).child(poll.to_owned())),
            )
            .children(self.images().iter().enumerate().map(|(index, image)| {
                render_block(
                    image,
                    colors,
                    background,
                    monospace,
                    images,
                    index,
                    BlockControls::default(),
                )
            }))
    }

    pub(super) fn execution_status(
        &self,
        colors: UiColors,
    ) -> (&'static str, u32, Option<String>) {
        let result = self.result.as_ref();
        let (mark, color, label) = if result.is_some_and(|result| result.failed)
        {
            ("!", colors.error, Some(self.status().to_owned()))
        } else if result.is_none_or(ToolResult::is_running) {
            ("·", colors.attention, Some(self.status().to_owned()))
        } else {
            ("✓", colors.success, None)
        };
        let label = if self.saved_command.is_some() {
            Some(self.status().to_owned())
        } else if self.kind == ToolKind::Batch {
            Some(
                self.paired_batch_results()
                    .map_or_else(|| self.status().to_owned(), batch_status),
            )
        } else {
            label
        };
        (mark, color, label)
    }

    fn output_placeholder(&self) -> Option<&'static str> {
        if !self.expanded || !self.images().is_empty() {
            return None;
        }
        if self.result.as_ref().is_some_and(|result| {
            result.is_running() && result.output.is_empty()
        }) {
            return Some("No output yet");
        }
        self.details()
            .next()
            .is_none()
            .then_some("No details recorded")
    }
}

#[test]
fn command_footer_keeps_the_status_even_without_timing() {
    let colors = UiColors::resolve(
        crate::preferences::ThemePreference::Dark,
        gpui::WindowAppearance::Dark,
    );
    let mut activity = Activity {
        kind: ToolKind::Command,
        ..Activity::default()
    };
    assert_eq!(
        activity.execution_status(colors),
        ("·", colors.attention, Some("No result yet".into()))
    );
    activity.result = Some(ToolResult::default());
    assert_eq!(
        activity.execution_status(colors),
        ("✓", colors.success, None)
    );
    let result = activity.result.as_mut().unwrap();
    result.failed = true;
    result.status = Some("Failed · exit 2".into());
    assert_eq!(
        activity.execution_status(colors),
        ("!", colors.error, Some("Failed · exit 2".into()))
    );
}

#[test]
fn terminal_followups_preserve_timing_and_the_first_explicit_exit() {
    use crate::transcript::ShellResult;

    let mut activity = Activity {
        command: Some("build".into()),
        expanded: true,
        result: Some(ToolResult {
            output: "first ".into(),
            status: Some("Running".into()),
            wall_time: Some(0.3),
            ..ToolResult::default()
        }),
        ..Activity::default()
    };
    activity.append_terminal_result(ToolResult {
        output: "line\n".into(),
        followup: Some(TerminalFollowup::InputSent),
        ..ToolResult::default()
    });
    activity.append_terminal_result(ToolResult {
        failed: true,
        followup: Some(TerminalFollowup::Poll),
        ..ToolResult::default()
    });
    assert_eq!(activity.status(), "Running");
    activity.append_terminal_result(ToolResult {
        output: "last line\n".into(),
        shell: Some(ShellResult {
            session: None,
            exit: Some(2),
        }),
        ..ToolResult::default()
    });
    activity.append_terminal_result(ToolResult {
        status: Some("Running".into()),
        wall_time: Some(5.0),
        ..ToolResult::default()
    });
    assert_eq!(activity.status(), "Failed · exit 2");
    assert_eq!(activity.wall_time().as_deref(), Some("Wall time: 0.3 s"));
    let details: Vec<_> = activity.details().collect();
    assert!(details.contains(&("Output", "first line\nlast line\n")));
    assert!(details.contains(&("Terminal input", "Input sent")));
    assert!(details.contains(&("Terminal check", "A check failed")));
}

#[test]
fn running_command_shows_no_output_yet_below_its_command() {
    let mut activity = Activity {
        command: Some("git status".into()),
        expanded: true,
        result: Some(ToolResult {
            output: String::new(),
            images: Vec::new(),
            failed: false,
            status: Some("Running".into()),
            wall_time: None,
            edit_patch: None,
            ..ToolResult::default()
        }),
        ..Activity::default()
    };
    assert_eq!(activity.details().next(), Some(("Command", "git status")));
    assert_eq!(activity.output_placeholder(), Some("No output yet"));
    activity.result.as_mut().unwrap().output = "First output".into();
    assert_eq!(activity.output_placeholder(), None);
}

#[test]
fn terminal_output_shows_readable_result_without_raw_metadata() {
    let activity = Activity {
        title: "Terminal interaction".into(),
        input: String::new(),
        command: None,
        claude: None,
        result: Some(ToolResult {
            output: "main -> main\n".into(),
            images: Vec::new(),
            failed: false,
            status: Some("Succeeded".into()),
            wall_time: Some(0.0),
            edit_patch: None,
            ..ToolResult::default()
        }),
        expanded: true,
        kind: ToolKind::TerminalInteraction,
        ..Activity::default()
    };
    assert_eq!(activity.status(), "Succeeded");
    assert_eq!(activity.wall_time().as_deref(), Some("Wall time: 0 s"));
    assert_eq!(
        activity.details().collect::<Vec<_>>(),
        [("Output", "main -> main\n")],
    );
}

#[test]
fn claude_edit_shows_the_applied_diff() {
    let mut activity = Activity {
        title: edit_title(
            "/work/project/src/main.rs",
            Path::new("/work/project"),
        ),
        input: String::new(),
        command: None,
        claude: Some(ClaudeCall::Edit {
            file: "/work/project/src/main.rs".into(),
            changes: "-old\n+new".into(),
        }),
        result: None,
        expanded: true,
        kind: ToolKind::Edit,
        ..Activity::default()
    };
    assert_eq!(activity.title, "Edit · src/main.rs");
    assert_eq!(activity.status(), "Awaiting result");
    assert_eq!(
        activity.details().collect::<Vec<_>>(),
        [("Proposed changes", "-old\n+new")],
    );

    activity.result = Some(ToolResult {
        output: "The file has been updated successfully.".into(),
        images: Vec::new(),
        failed: false,
        status: None,
        wall_time: None,
        edit_patch: Some(" line 1\n-old\n+new\n line 3".into()),
        ..ToolResult::default()
    });
    assert_eq!(activity.status(), "Applied");
    assert_eq!(
        activity.details().collect::<Vec<_>>(),
        [("Changes", " line 1\n-old\n+new\n line 3")],
    );
}
