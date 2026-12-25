//! Read-only, keyboard-navigable transcript for a single agent terminal.

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, ClipboardItem, Context, CursorStyle, Div, Entity,
    FocusHandle, Font, FontStyle, FontWeight, HighlightStyle,
    InteractiveElement, InteractiveText, IntoElement, KeyDownEvent,
    ListAlignment, ListOffset, ListState, MouseButton, ParentElement, Pixels,
    Render, StatefulInteractiveElement, StrikethroughStyle, Styled, StyledText,
    UnderlineStyle, WeakEntity, Window, div, img, list, px, relative, rgb,
};
use jiff::{Timestamp, civil::Date, tz::TimeZone};

use crate::session::TabProgram;
use crate::transcript::{
    Batch, BatchCall, BatchResult, Block, BlockKind, ClaudeCall, Inline,
    MAX_TRANSCRIPT_IMAGE_BYTES, MAX_TRANSCRIPT_IMAGE_PIXELS, Role, Status,
    TerminalFollowup, ToolEvent, ToolKind, ToolResult, TranscriptReader,
    Update,
};

use super::{Tab, TerminalWindow, settings};
use crate::desktop::{TerminalView, UiColors, ui_colors};

const HISTORY_PAGE_SIZE: usize = 200;

struct TranscriptClock {
    zone: TimeZone,
    today: Date,
}

impl TranscriptClock {
    fn label(&self, time: Timestamp) -> gpui::SharedString {
        let local = time.to_zoned_datetime(self.zone.clone());
        let format = if local.date() == self.today {
            "%H:%M:%S"
        } else {
            "%Y-%m-%d %H:%M:%S"
        };
        local.strftime(format).to_string().into()
    }
}

#[test]
fn timestamps_use_local_day_and_historical_offset_without_displaying_the_zone()
{
    let clock = TranscriptClock {
        zone: TimeZone::posix("EST5EDT,M3.2.0,M11.1.0").unwrap(),
        today: "2026-07-01".parse().unwrap(),
    };
    let label = |date: &str| clock.label(date.parse().unwrap());
    assert_eq!(
        label("2026-01-02T03:04:05Z").as_str(),
        "2026-01-01 22:04:05",
    );
    assert_eq!(label("2026-07-02T03:04:05Z").as_str(), "23:04:05",);
}

fn prepend_rows(list: &ListState, count: usize) {
    let top = list.logical_scroll_top();
    list.splice(0..0, count);
    list.scroll_to(ListOffset {
        item_ix: top.item_ix + count,
        ..top
    });
}

#[test]
fn older_history_preserves_the_initial_top_row() {
    let list = ListState::new(200, ListAlignment::Top, px(240.));
    prepend_rows(&list, 100);
    assert_eq!(list.logical_scroll_top().item_ix, 100);
}

pub(super) struct LiveView {
    panel: Entity<TranscriptPanel>,
}

impl LiveView {
    pub(super) fn new(
        id: usize,
        program: TabProgram,
        tab: &Tab,
        cx: &mut Context<TerminalWindow>,
    ) -> Self {
        let parent = cx.weak_entity();
        let terminal = tab.view.clone();
        let directory = tab.location.directory.clone();
        let project = tab.location.project.clone();
        let panel = cx.new(|cx| {
            TranscriptPanel::new(
                parent, id, program, terminal, directory, project, cx,
            )
        });
        Self { panel }
    }

    pub(super) fn replace_terminal(
        &self,
        terminal: Entity<TerminalView>,
        cx: &mut App,
    ) {
        self.panel.update(cx, |panel, cx| {
            panel.terminal = terminal;
            cx.notify();
        });
    }

    pub(super) fn render(&self) -> impl IntoElement {
        self.panel.clone()
    }

    pub(super) fn focus(&self, cx: &App) -> FocusHandle {
        self.panel.read(cx).focus.clone()
    }

    pub(super) fn toggle_follow(&self, cx: &mut App) {
        self.panel.update(cx, |panel, cx| {
            panel.toggle_follow();
            cx.notify();
        });
    }

    pub(super) fn release_images(&self, cx: &mut App) {
        self.panel.update(cx, |panel, cx| panel.release_images(cx));
    }
}

struct Row {
    role: Role,
    message: usize,
    first: bool,
    timestamp: Option<Timestamp>,
    block: Block,
    activity: Option<Box<Activity>>,
}

impl Row {
    fn image_blocks(&self) -> &[Block] {
        self.activity
            .as_deref()
            .map_or_else(|| std::slice::from_ref(&self.block), Activity::images)
    }

    fn image_blocks_mut(&mut self) -> &mut [Block] {
        self.activity.as_deref_mut().map_or_else(
            || std::slice::from_mut(&mut self.block),
            |activity| {
                activity
                    .result
                    .as_mut()
                    .map_or(&mut [], |result| &mut result.images)
            },
        )
    }

    fn image_assets(&self) -> impl Iterator<Item = &Arc<gpui::Image>> {
        self.image_blocks()
            .iter()
            .filter_map(|block| block.image.as_ref().map(|image| &image.asset))
    }
}

#[derive(Clone)]
struct ImageLinks {
    parent: WeakEntity<TerminalWindow>,
    focus: FocusHandle,
    images: Arc<[Arc<gpui::Image>]>,
}

impl ImageLinks {
    fn open(&self, index: usize, window: &mut Window, cx: &mut App) {
        let _ = self.parent.update(cx, |view, cx| {
            view.open_image_preview(
                self.images.clone(),
                index,
                self.focus.clone(),
                window,
                cx,
            );
        });
    }
}

fn ends_balloon(rows: &[Row], index: usize) -> bool {
    rows.get(index + 1)
        .is_none_or(|next| next.message != rows[index].message)
}

fn balloon_timestamp(
    rows: &[Row],
    index: usize,
    history_start: usize,
) -> Option<Timestamp> {
    let row = &rows[index];
    let time = row.timestamp?;
    if !ends_balloon(rows, index) {
        return None;
    }
    let first =
        rows[..index].partition_point(|row| row.message < rows[index].message);
    let previous = first
        .checked_sub(1)
        .filter(|&previous| previous >= history_start)
        .and_then(|previous| rows[previous].timestamp);
    let second = |time: Timestamp| {
        time.as_second() - i64::from(time.subsec_nanosecond() < 0)
    };
    (previous.map(second) != Some(second(time))).then_some(time)
}

fn balloon_background(
    role: Role,
    activity: Option<&Activity>,
    selected: bool,
    colors: UiColors,
) -> u32 {
    let background = if let Some(activity) = activity {
        let tint = match activity.kind {
            ToolKind::Batch => colors.attention,
            ToolKind::Command => colors.success,
            ToolKind::TerminalInteraction => colors.accent,
            ToolKind::Edit => colors.error,
            ToolKind::Other => 0xa0_78_d0,
        };
        crate::terminal::mix_color(colors.raised, tint, 26)
    } else if role == Role::User {
        colors.selected
    } else {
        colors.raised
    };
    if selected {
        crate::terminal::mix_color(background, 0xff_ff_ff, 20)
    } else {
        background
    }
}

fn activity_footer(
    time: Option<String>,
    timestamp: Option<gpui::SharedString>,
) -> Option<gpui::SharedString> {
    match (time, timestamp) {
        (Some(time), Some(timestamp)) => {
            Some(format!("{time} | {timestamp}").into())
        }
        (Some(time), None) => Some(time.into()),
        (None, timestamp) => timestamp,
    }
}

#[test]
fn balloon_timestamps_use_only_the_last_block_and_skip_matching_seconds() {
    let rows = [
        (0, "2026-07-01T22:04:05.001Z"),
        (0, "2026-07-01T22:04:05.001Z"),
        (1, "2026-07-01T22:04:05.999Z"),
        (2, "2026-07-01T22:04:06Z"),
        (3, "1969-12-31T23:59:59.999Z"),
        (4, "1970-01-01T00:00:00.001Z"),
    ]
    .map(|(message, time)| Row {
        role: Role::Assistant,
        message,
        first: true,
        timestamp: Some(time.parse().unwrap()),
        block: Block::default(),
        activity: None,
    });
    assert_eq!(balloon_timestamp(&rows, 0, 0), None);
    assert_eq!(balloon_timestamp(&rows, 1, 0), rows[1].timestamp);
    assert_eq!(balloon_timestamp(&rows, 2, 0), None);
    assert_eq!(balloon_timestamp(&rows, 2, 2), rows[2].timestamp);
    assert_eq!(balloon_timestamp(&rows, 3, 0), rows[3].timestamp);
    assert_eq!(balloon_timestamp(&rows, 4, 0), rows[4].timestamp);
    assert_eq!(balloon_timestamp(&rows, 5, 0), rows[5].timestamp);
}

#[test]
fn balloon_types_have_distinct_colors_in_both_themes() {
    use crate::preferences::ThemePreference;
    for theme in [ThemePreference::Light, ThemePreference::Dark] {
        let colors = UiColors::resolve(theme, gpui::WindowAppearance::Dark);
        let user = balloon_background(Role::User, None, false, colors);
        let agent = balloon_background(Role::Assistant, None, false, colors);
        let tool = balloon_background(
            Role::Assistant,
            Some(&Activity::default()),
            false,
            colors,
        );
        assert_ne!(user, agent);
        assert_ne!(agent, tool);
        assert_ne!(user, tool);
        let activity_colors: std::collections::BTreeSet<_> = [
            ToolKind::Batch,
            ToolKind::Command,
            ToolKind::TerminalInteraction,
            ToolKind::Edit,
            ToolKind::Other,
        ]
        .into_iter()
        .map(|kind| {
            let activity = Activity {
                kind,
                ..Activity::default()
            };
            let normal = balloon_background(
                Role::Assistant,
                Some(&activity),
                false,
                colors,
            );
            let selected = balloon_background(
                Role::Assistant,
                Some(&activity),
                true,
                colors,
            );
            assert_ne!(normal, selected);
            normal
        })
        .collect();
        assert_eq!(activity_colors.len(), 5);
    }
}

#[test]
fn activity_footer_omits_the_separator_when_the_timestamp_is_hidden() {
    let footer = |time: Option<&str>, stamp: Option<&str>| {
        activity_footer(
            time.map(str::to_owned),
            stamp.map(|stamp| stamp.to_owned().into()),
        )
        .map(|text| text.to_string())
    };
    assert_eq!(
        footer(Some("Wall time: 0 s"), Some("14:12:07")).as_deref(),
        Some("Wall time: 0 s | 14:12:07")
    );
    assert_eq!(
        footer(Some("Wall time: 0 s"), None).as_deref(),
        Some("Wall time: 0 s")
    );
    assert_eq!(footer(None, Some("14:12:07")).as_deref(), Some("14:12:07"));
    assert_eq!(footer(None, None), None);
}

#[derive(Default)]
struct Activity {
    title: String,
    kind: ToolKind,
    input: String,
    command: Option<String>,
    claude: Option<ClaudeCall>,
    result: Option<ToolResult>,
    expanded: bool,
    terminal_input_sent: bool,
    terminal_check_failed: bool,
    batch: Batch,
    wait: Option<WaitSeries>,
}

struct WaitSeries {
    target: String,
    earlier: Vec<ToolResult>,
}

impl WaitSeries {
    fn append(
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
struct Monospace<'a> {
    font: &'a Font,
    size: Pixels,
}

impl Monospace<'_> {
    fn style(self, element: Div) -> Div {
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

impl Activity {
    fn images(&self) -> &[Block] {
        self.result.as_ref().map_or(&[], |result| &result.images)
    }

    fn append_terminal_result(&mut self, mut next: ToolResult) {
        let Some(result) = &mut self.result else {
            self.result = Some(next);
            return;
        };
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

    fn status(&self) -> &str {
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

    fn wall_time(&self) -> Option<String> {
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

    fn append_clipboard(&self, copied: &mut String) {
        copied.push_str(&self.title);
        copied.push_str(" · ");
        copied.push_str(self.status());
        if let Some(time) = self.wall_time() {
            copied.push('\n');
            copied.push_str(&time);
        }
        if !self.expanded
            && let Some(command) = &self.command
        {
            copied.push('\n');
            copied.push_str(command.lines().next().unwrap_or(command));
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
        for image in self.images() {
            copied.push('\n');
            copied.push_str(&image.text);
        }
    }

    fn render(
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
        let caption = if let Some(command) = &self.command {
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
                self.details().filter(|(label, _)| *label != "Command").map(
                    |(label, text)| {
                        div().child(div().text_color(muted).child(label)).child(
                            monospace.style(div()).child(text.to_owned()),
                        )
                    },
                ),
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

    fn execution_status(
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
        let label = if self.kind == ToolKind::Batch {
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

#[derive(Clone, Copy)]
struct Selection {
    anchor: usize,
    cursor: usize,
}

impl Selection {
    fn range(self) -> RangeInclusive<usize> {
        self.anchor.min(self.cursor)..=self.anchor.max(self.cursor)
    }
}

struct TranscriptPanel {
    parent: WeakEntity<TerminalWindow>,
    id: usize,
    program: TabProgram,
    terminal: Entity<TerminalView>,
    project_root: PathBuf,
    focus: FocusHandle,
    list: ListState,
    rows: Vec<Row>,
    image_rows: BTreeSet<usize>,
    calls: HashMap<String, usize>,
    last_message_key: Option<String>,
    selection: Option<Selection>,
    selected_link: usize,
    // Index in rows for GPUI list item zero. Selection and calls use rows
    // indices. Set after the first read catches up with the log.
    history_start: Option<usize>,
    following: bool,
    status: Status,
    clock: Option<TranscriptClock>,
    generation: u64,
    _watch: gpui::Task<()>,
}

impl TranscriptPanel {
    fn new(
        parent: WeakEntity<TerminalWindow>,
        id: usize,
        program: TabProgram,
        terminal: Entity<TerminalView>,
        directory: PathBuf,
        project: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Self {
        let list = ListState::new(0, ListAlignment::Top, px(240.));
        let panel = cx.weak_entity();
        list.set_scroll_handler(move |_, _, cx| {
            let _ = panel.update(cx, |panel, cx| {
                if panel.following {
                    panel.following = false;
                    cx.notify();
                }
            });
        });
        let source = parent.clone();
        let project_root = project.unwrap_or_else(|| directory.clone());
        let executor = cx.background_executor().clone();
        let watch = cx.spawn(async move |panel, cx| {
            let zone = executor.spawn(async { TimeZone::system() }).await;
            let mut reader = TranscriptReader::default();
            let directory = std::sync::Arc::new(directory);
            loop {
                let Ok(Some((open, source))) =
                    source.read_with(cx, |view, cx| {
                        let tab = view.tab(id)?;
                        let open = view.open_transcript(id);
                        Some((
                            open.is_some(),
                            open.and_then(|_| tab.agent_lookup(cx)),
                        ))
                    })
                else {
                    break;
                };
                if !open {
                    executor.timer(Duration::from_millis(650)).await;
                    continue;
                }
                let path = directory.clone();
                let (next_reader, update) = executor
                    .spawn(async move {
                        let update = reader.poll(
                            source
                                .as_ref()
                                .and_then(super::AgentLookup::recorded),
                            source.and_then(|source| source.hint),
                            &path,
                        );
                        (reader, update)
                    })
                    .await;
                reader = next_reader;
                let delay = if update.more { 30 } else { 650 };
                if panel
                    .update(cx, |panel, cx| panel.apply(update, &zone, cx))
                    .is_err()
                {
                    break;
                }
                executor.timer(Duration::from_millis(delay)).await;
            }
        });
        Self {
            parent,
            id,
            program,
            terminal,
            project_root,
            focus: cx.focus_handle(),
            list,
            rows: Vec::new(),
            image_rows: BTreeSet::new(),
            calls: HashMap::new(),
            last_message_key: None,
            selection: None,
            selected_link: 0,
            history_start: None,
            following: true,
            status: Status::default(),
            clock: None,
            generation: 0,
            _watch: watch,
        }
    }

    fn apply(
        &mut self,
        update: Update,
        zone: &TimeZone,
        cx: &mut Context<Self>,
    ) {
        let today = Timestamp::now().to_zoned_datetime(zone.clone()).date();
        let day_changed =
            self.clock.as_ref().is_none_or(|clock| clock.today != today);
        let catching_up = self.history_start.is_none();
        if !update.reset
            && update.messages.is_empty()
            && self.status == update.status
            && !day_changed
            && !(catching_up
                && !update.more
                && update.status == Status::Following)
        {
            return;
        }
        if day_changed {
            self.clock = Some(TranscriptClock {
                zone: zone.clone(),
                today,
            });
            self.remeasure_rows(0..self.list.item_count());
        }
        if update.reset {
            self.generation = self.generation.wrapping_add(1);
            self.release_images(cx);
            self.rows.clear();
            self.image_rows.clear();
            self.calls.clear();
            self.last_message_key = None;
            self.list.reset(0);
            self.selection = None;
            self.history_start = None;
        }
        self.status = update.status;
        let previous_last = self.rows.len().checked_sub(1);
        for message in update.messages {
            let mut continuation = message.key.is_some()
                && message.key == self.last_message_key
                && self.rows.last().is_some_and(|row| {
                    row.activity.is_none() && row.role == message.role
                });
            for mut block in message.blocks {
                if let Some(event) = block.activity.take() {
                    if self.apply_activity(*event, message.timestamp, cx) {
                        self.last_message_key = None;
                        continuation = false;
                    }
                    continue;
                }
                let index = self
                    .rows
                    .last()
                    .map_or(0, |row| row.message + usize::from(!continuation));
                let timestamp = self
                    .rows
                    .last()
                    .filter(|_| continuation)
                    .and_then(|row| row.timestamp)
                    .or(message.timestamp);
                if block.image.is_some() {
                    self.image_rows.insert(self.rows.len());
                }
                self.rows.push(Row {
                    role: message.role,
                    message: index,
                    first: !continuation,
                    timestamp,
                    block,
                    activity: None,
                });
                self.last_message_key.clone_from(&message.key);
                continuation = true;
            }
        }
        self.limit_images(cx);
        if let Some(index) = previous_last
            && !ends_balloon(&self.rows, index)
        {
            self.remeasure_row(index);
        }
        if self.history_start.is_none()
            && !update.more
            && self.status == Status::Following
        {
            self.history_start =
                Some(self.rows.len().saturating_sub(HISTORY_PAGE_SIZE));
        }
        if self.following {
            self.show_recent();
        } else {
            self.append_visible_rows();
        }
        cx.notify();
    }

    fn apply_activity(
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
                ..
            } => {
                let input = if kind == ToolKind::Other
                    && !input.trim_start().starts_with(['{', '['])
                {
                    input
                } else {
                    String::new()
                };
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
            ToolEvent::Result { id, result } => {
                if let Some(&index) = self.calls.get(&id) {
                    self.update_activity_result(index, result, cx);
                    return false;
                }
                let unlinked =
                    result.followup == Some(TerminalFollowup::Unlinked);
                let activity = Activity {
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
            activity.result = Some(result);
        }
        if activity.images().iter().any(|block| block.image.is_some()) {
            self.image_rows.insert(index);
        } else {
            self.image_rows.remove(&index);
        }
        self.remeasure_row(index);
    }

    fn remeasure_row(&self, index: usize) {
        if let Some(index) = self.visible_index(index) {
            self.remeasure_rows(index..index + 1);
        }
    }

    fn remeasure_rows(&self, range: std::ops::Range<usize>) {
        if range.is_empty() {
            return;
        }
        let scroll = self.list.logical_scroll_top();
        let count = range.len();
        self.list.splice(range, count);
        self.list.scroll_to(scroll);
    }

    fn balloon_end(&self, index: usize) -> Option<usize> {
        let message = self.rows.get(index)?.message;
        Some(self.rows.partition_point(|row| row.message <= message) - 1)
    }

    fn visible_index(&self, index: usize) -> Option<usize> {
        index
            .checked_sub(self.history_start?)
            .filter(|&index| index < self.list.item_count())
    }

    fn append_visible_rows(&self) {
        if let Some(start) = self.history_start {
            let count = self.list.item_count();
            let missing = (self.rows.len() - start).saturating_sub(count);
            if missing > 0 {
                self.list.splice(count..count, missing);
            }
        }
    }

    fn show_recent(&mut self) {
        let Some(start) = self.history_start else {
            return;
        };
        let recent = self.rows.len().saturating_sub(HISTORY_PAGE_SIZE);
        let remove = (recent - start).min(self.list.item_count());
        if remove > 0 {
            self.list.splice(0..remove, 0);
        }
        self.history_start = Some(recent);
        self.append_visible_rows();
        if remove > 0
            && let Some(index) = self.balloon_end(recent)
        {
            self.remeasure_row(index);
        }
        self.scroll_to_latest();
    }

    fn load_older(&mut self) {
        if let Some(start) = self.history_start.filter(|&start| start > 0) {
            let next = start.saturating_sub(HISTORY_PAGE_SIZE);
            self.following = false;
            self.history_start = Some(next);
            prepend_rows(&self.list, start - next);
            if let Some(index) = self.balloon_end(start) {
                self.remeasure_row(index);
            }
        }
    }

    fn toggle_activity(&mut self, index: usize) {
        if let Some(visible) = self.visible_index(index)
            && let Some(activity) = &mut self.rows[index].activity
        {
            self.following = false;
            activity.expanded = !activity.expanded;
            self.remeasure_row(index);
            self.list.scroll_to(ListOffset {
                item_ix: visible,
                offset_in_item: px(0.),
            });
        }
    }

    fn release_images(&self, cx: &mut App) {
        for &index in &self.image_rows {
            for block in self.rows[index].image_blocks() {
                if let Some(image) = &block.image {
                    image.asset.clone().remove_asset(cx);
                }
            }
        }
    }

    fn limit_images(&mut self, cx: &mut App) {
        let mut pixels = MAX_TRANSCRIPT_IMAGE_PIXELS;
        let mut bytes = MAX_TRANSCRIPT_IMAGE_BYTES;
        let mut changed = Vec::new();
        for &index in self.image_rows.iter().rev() {
            for block in self.rows[index].image_blocks_mut().iter_mut().rev() {
                let Some(image) = &block.image else {
                    continue;
                };
                let size = image.asset.bytes().len() as u64;
                if image.pixels <= pixels && size <= bytes {
                    pixels -= image.pixels;
                    bytes -= size;
                } else if let Some(image) = block.image.take() {
                    image.asset.remove_asset(cx);
                    if changed.last() != Some(&index) {
                        changed.push(index);
                    }
                }
            }
        }
        for index in changed {
            if self.rows[index]
                .image_blocks()
                .iter()
                .all(|block| block.image.is_none())
            {
                self.image_rows.remove(&index);
            }
            self.remeasure_row(index);
        }
    }

    fn scroll_to_latest(&self) {
        self.list.scroll_to(ListOffset {
            item_ix: self.list.item_count(),
            offset_in_item: px(0.),
        });
    }

    fn toggle_follow(&mut self) {
        self.following = !self.following;
        if self.following {
            self.selection = None;
            self.show_recent();
        }
    }

    fn select(&mut self, index: usize, extend: bool) {
        let Some(visible) = self.visible_index(index) else {
            return;
        };
        self.following = false;
        let anchor = self
            .selection
            .filter(|_| extend)
            .map_or(index, |sel| sel.anchor);
        self.selection = Some(Selection {
            anchor,
            cursor: index,
        });
        self.selected_link = 0;
        if self.list.bounds_for_item(visible).is_some() {
            self.list.scroll_to_reveal_item(visible);
        } else {
            self.list.scroll_to(ListOffset {
                item_ix: visible,
                offset_in_item: px(0.),
            });
        }
    }

    fn copy(&self, whole_messages: bool, cx: &App) {
        if let Some(text) = self.selected_text(whole_messages) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn copy_code_block(&self, index: usize, cx: &App) -> bool {
        let Some(row) = self.rows.get(index) else {
            return false;
        };
        if row.block.kind != BlockKind::Code {
            return false;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(
            row.block.text.clone(),
        ));
        true
    }

    fn selected_text(&self, whole_messages: bool) -> Option<String> {
        let range = self.selection?.range();
        let (mut start, mut end) = (*range.start(), *range.end() + 1);
        if whole_messages {
            let first = self.rows[start].message;
            let last = self.rows[end - 1].message;
            start = self.rows.partition_point(|row| row.message < first);
            end = self.rows.partition_point(|row| row.message <= last);
        }
        let mut copied = String::new();
        for row in &self.rows[start..end] {
            if !copied.is_empty() {
                copied.push_str("\n\n");
            }
            if whole_messages && row.first {
                copied.push_str(self.role_label(row.role));
                copied.push('\n');
            }
            if let Some(activity) = &row.activity {
                activity.append_clipboard(&mut copied);
            } else {
                copied.push_str(&row.block.text);
            }
        }
        Some(copied)
    }

    fn role_label(&self, role: Role) -> &'static str {
        match role {
            Role::User => "You",
            Role::Assistant => self.program.label(),
        }
    }

    fn key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        if !mods.alt && !mods.platform && !mods.function {
            if mods.control {
                match (key, mods.shift) {
                    ("c", true) => self.copy(false, cx),
                    ("m", true) => self.copy(true, cx),
                    ("a", false) if self.list.item_count() > 0 => {
                        self.following = false;
                        self.selected_link = 0;
                        self.selection = Some(Selection {
                            anchor: 0,
                            cursor: self.rows.len() - 1,
                        });
                    }
                    _ => {}
                }
            } else {
                self.navigation(key, mods.shift, event.is_held, window, cx);
            }
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn navigation(
        &mut self,
        key: &str,
        shift: bool,
        held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match key {
            "escape" | "tab" => {
                self.terminal.read(cx).focus.clone().focus(window, cx);
            }
            "i" if !held => {
                if let Some(images) = self
                    .selection
                    .and_then(|selected| self.rows.get(selected.cursor))
                    .and_then(|row| self.image_links(row))
                {
                    images.open(0, window, cx);
                }
            }
            "pageup" if shift => self.load_older(),
            "left" | "right"
                if !shift && let Some(selection) = self.selection =>
            {
                let count = self.rows[selection.cursor].block.links.len();
                if count > 0 {
                    self.selected_link = if key == "right" {
                        (self.selected_link + 1) % count
                    } else {
                        (self.selected_link + count - 1) % count
                    };
                }
            }
            "enter" if !held && !shift => {
                if let Some(selection) = self.selection {
                    if let Some((_, url)) = self.rows[selection.cursor]
                        .block
                        .links
                        .get(self.selected_link)
                    {
                        cx.open_url(url);
                    } else if !self.copy_code_block(selection.cursor, cx) {
                        self.toggle_activity(selection.cursor);
                    }
                }
            }
            "pageup" | "pagedown" if !shift => {
                self.following = false;
                self.list.scroll_by(px(if key == "pageup" {
                    -260.
                } else {
                    260.
                }));
            }
            "up" | "down" | "home" | "end" if self.list.item_count() > 0 => {
                let start = self.history_start.unwrap_or_default();
                let last = self.rows.len() - 1;
                let current = self.selection.map_or_else(
                    || {
                        (start + self.list.logical_scroll_top().item_ix)
                            .min(last)
                    },
                    |selection| selection.cursor,
                );
                let index = match key {
                    "up" => current.saturating_sub(1).max(start),
                    "down" => (current + 1).min(last),
                    "home" => start,
                    _ => last,
                };
                self.select(index, shift);
            }
            _ => {}
        }
    }

    fn row_selection(&self, index: usize) -> (bool, bool) {
        self.selection.map_or((false, false), |selection| {
            let range = selection.range();
            let selected = range.contains(&index);
            let same_balloon =
                [range.start(), range.end()].iter().any(|&&edge| {
                    self.rows.get(edge).is_some_and(|edge| {
                        edge.message == self.rows[index].message
                    })
                });
            (selected, selected || same_balloon)
        })
    }

    fn render_row(
        &self,
        index: usize,
        panel: WeakEntity<Self>,
        window: &Window,
        cx: &App,
    ) -> impl IntoElement {
        let row = &self.rows[index];
        let images = self.image_links(row);
        let colors = ui_colors(cx);
        let cache = self.terminal.read(cx).paint_cache.borrow();
        let compact_size =
            window.text_style().font_size.to_pixels(window.rem_size()) * 0.85;
        let monospace = Monospace {
            font: &cache.appearance.font,
            size: compact_size,
        };
        let user = row.role == Role::User && row.activity.is_none();
        let starts_bubble = row.first
            || row.activity.is_some()
            || self.history_start == Some(index);
        let ends_bubble = ends_balloon(&self.rows, index);
        let (selected, selected_balloon) = self.row_selection(index);
        let background = balloon_background(
            row.role,
            row.activity.as_deref(),
            selected_balloon,
            colors,
        );
        let generation = self.generation;
        let footer = self.row_footer(index, compact_size, colors, background);
        let copy = self.code_copy_button(index, panel.clone(), cx);
        div()
            .id(("transcript-row", index))
            .on_click(move |event, _, cx| {
                let _ = panel.update(cx, |panel, cx| {
                    if panel.generation == generation {
                        panel.select(index, event.modifiers().shift);
                        if !event.modifiers().shift {
                            panel.toggle_activity(index);
                        }
                        cx.notify();
                    }
                });
            })
            .w_full()
            .px_3()
            .flex()
            .when(user, Styled::justify_end)
            .when(starts_bubble, Styled::pt_2)
            .child(
                div()
                    .w(relative(0.86))
                    .min_w_0()
                    .px_2()
                    .py_1()
                    .bg(rgb(background))
                    .text_color(rgb(crate::terminal::readable_text(
                        colors.foreground,
                        background,
                    )))
                    .border_l_2()
                    .border_color(rgb(if selected {
                        colors.accent
                    } else {
                        background
                    }))
                    .when(starts_bubble, Styled::rounded_t_lg)
                    .when(ends_bubble, Styled::rounded_b_lg)
                    .child(match &row.activity {
                        Some(activity) => activity.render(
                            colors,
                            background,
                            monospace,
                            images.as_ref(),
                        ),
                        None => render_block(
                            &row.block,
                            colors,
                            background,
                            monospace,
                            images.as_ref(),
                            0,
                            BlockControls {
                                copy,
                                selected_link: (self.selection.is_some_and(
                                    |selection| selection.cursor == index,
                                ) && self
                                    .focus
                                    .is_focused(window))
                                .then_some(self.selected_link),
                            },
                        ),
                    })
                    .children(footer),
            )
    }

    fn row_footer(
        &self,
        index: usize,
        compact_size: Pixels,
        colors: UiColors,
        background: u32,
    ) -> Option<Div> {
        let row = &self.rows[index];
        let timestamp_color =
            crate::terminal::readable_text(colors.muted, background);
        let timestamp = self.clock.as_ref().and_then(|clock| {
            balloon_timestamp(
                &self.rows,
                index,
                self.history_start.unwrap_or_default(),
            )
            .map(|time| clock.label(time))
        });
        let footer = activity_footer(
            row.activity.as_deref().and_then(Activity::wall_time),
            timestamp,
        );
        let status = row
            .activity
            .as_ref()
            .filter(|activity| {
                matches!(activity.kind, ToolKind::Command | ToolKind::Batch)
            })
            .map(|activity| {
                let (mark, color, label) = activity.execution_status(colors);
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .child(
                        div()
                            .flex_none()
                            .text_color(rgb(crate::terminal::readable_text(
                                color, background,
                            )))
                            .child(mark),
                    )
                    .children(
                        label.map(|label| {
                            div().min_w_0().truncate().child(label)
                        }),
                    )
            });
        if footer.is_none() && status.is_none() {
            return None;
        }
        Some(
            div()
                .flex()
                .justify_between()
                .gap_2()
                .text_size(compact_size)
                .text_color(rgb(timestamp_color))
                .children(status)
                .children(footer.map(|label| {
                    div().ml_auto().flex_none().text_right().child(label)
                })),
        )
    }

    fn code_copy_button(
        &self,
        index: usize,
        panel: WeakEntity<Self>,
        cx: &App,
    ) -> Option<gpui::Stateful<Div>> {
        (self.rows[index].block.kind == BlockKind::Code).then(|| {
            let colors = ui_colors(cx);
            let generation = self.generation;
            let button =
                settings::button(cx, ("copy-stream-code", index), "Copy")
                    .text_color(rgb(colors.foreground))
                    .border_1()
                    .border_color(rgb(colors.border))
                    .on_click(move |_, _, cx| {
                        if let Some(panel) = panel.upgrade()
                            && panel.read(cx).generation == generation
                        {
                            panel.read(cx).copy_code_block(index, cx);
                        }
                        cx.stop_propagation();
                    });
            super::super::shortcut_tooltip(
                button,
                "Copy code",
                "Enter when selected",
            )
        })
    }

    fn image_links(&self, row: &Row) -> Option<ImageLinks> {
        let mut assets = row.image_assets().peekable();
        assets.peek()?;
        Some(ImageLinks {
            parent: self.parent.clone(),
            focus: self.focus.clone(),
            images: assets.cloned().collect(),
        })
    }
}

#[derive(Default)]
struct BlockControls {
    copy: Option<gpui::Stateful<Div>>,
    selected_link: Option<usize>,
}

fn render_block(
    block: &Block,
    colors: UiColors,
    background: u32,
    monospace: Monospace<'_>,
    images: Option<&ImageLinks>,
    slot: usize,
    controls: BlockControls,
) -> Div {
    let active_link = controls
        .selected_link
        .and_then(|index| block.links.get(index))
        .map(|(range, _)| range);
    let text = StyledText::new(block.text.clone()).with_highlights(
        block.highlights.iter().map(|(range, style)| {
            let mut styled = highlight(*style, colors, background);
            if active_link.is_some_and(|link| link.contains(&range.start)) {
                styled.underline = Some(UnderlineStyle {
                    thickness: px(2.),
                    ..UnderlineStyle::default()
                });
            }
            (range.clone(), styled)
        }),
    );
    let text = if block.links.is_empty() {
        text.into_any_element()
    } else {
        let (ranges, urls): (Vec<_>, Vec<_>) =
            block.links.iter().cloned().unzip();
        InteractiveText::new(("stream-links", slot), text)
            .on_click(ranges, move |index, _, cx| {
                cx.open_url(&urls[index]);
                cx.stop_propagation();
            })
            .into_any_element()
    };
    let muted =
        || rgb(crate::terminal::readable_text(colors.muted, background));
    div()
        .min_w_0()
        .py_1()
        .when(block.kind == BlockKind::Heading, |div| {
            div.font_weight(FontWeight::BOLD)
        })
        .when(block.kind == BlockKind::Quote, |div| {
            div.border_l_2()
                .pl_2()
                .border_color(rgb(colors.border))
                .text_color(muted())
        })
        .when(block.kind == BlockKind::Code, |div| {
            div.rounded_sm().px_2().bg(rgb(colors.background))
        })
        .children(
            controls
                .copy
                .map(|button| div().flex().justify_end().child(button)),
        )
        .children(block.image.as_ref().zip(images).map(|(image, images)| {
            let images = images.clone();
            let asset = image.asset.clone();
            #[allow(clippy::cast_precision_loss)]
            let (width, height) = (image.width as f32, image.height as f32);
            div()
                .id(("stream-image", slot))
                .relative()
                .w(px(width * (320. / height).min(1.)))
                .max_w_full()
                .aspect_ratio(width / height)
                .overflow_hidden()
                .cursor(CursorStyle::PointingHand)
                .child(
                    img(asset.clone()).absolute().top_0().left_0().size_full(),
                )
                .on_click(move |_, window, cx| {
                    if let Some(index) = images
                        .images
                        .iter()
                        .position(|candidate| Arc::ptr_eq(candidate, &asset))
                    {
                        images.open(index, window, cx);
                    }
                    cx.stop_propagation();
                })
        }))
        .child(
            div()
                .when(block.kind == BlockKind::Code, |div| monospace.style(div))
                .child(text),
        )
        .when(
            block.kind == BlockKind::Image && block.image.is_none(),
            |div| div.text_color(muted()).child(" unavailable"),
        )
}

fn highlight(
    style: Inline,
    colors: UiColors,
    background: u32,
) -> HighlightStyle {
    HighlightStyle {
        font_weight: style.bold.then_some(FontWeight::BOLD),
        font_style: style.italic.then_some(FontStyle::Italic),
        color: style.link.then(|| {
            rgb(crate::terminal::readable_text(colors.accent, background))
                .into()
        }),
        underline: style.link.then(|| UnderlineStyle {
            thickness: px(1.),
            ..UnderlineStyle::default()
        }),
        background_color: style.code.then(|| rgb(colors.background).into()),
        strikethrough: style.strike.then(|| StrikethroughStyle {
            thickness: px(1.),
            color: None,
        }),
        ..HighlightStyle::default()
    }
}

impl Render for TranscriptPanel {
    fn render(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let colors = ui_colors(cx);
        let panel = cx.weak_entity();
        let links_selected = self
            .selection
            .and_then(|selection| self.rows.get(selection.cursor))
            .is_some_and(|row| !row.block.links.is_empty());
        let empty = match self.status {
            Status::WaitingForSession => "Waiting for the agent session",
            Status::WaitingForLog => "Waiting for the agent’s conversation log",
            Status::UnreadableLog => {
                "Can’t read the conversation log. Retrying…"
            }
            Status::Following if self.history_start.is_none() => {
                "Reading session log…"
            }
            Status::Following => "No messages yet",
        };
        div()
            .id("live-transcript")
            .track_focus(&self.focus)
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(rgb(colors.scheme.inactive_background(colors.background)))
            .focus(|style| style.bg(rgb(colors.background)))
            .text_color(rgb(colors.foreground))
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(MouseButton::Left, cx.listener(|panel, _, window, cx| {
                let _ = panel.parent.update(cx, |view, cx| view.select_tab(panel.id, window, cx));
                panel.focus.focus(window, cx);
                cx.stop_propagation();
            }))
            .child(self.header(cx))
            .children((self.list.item_count() > 0 && self.status == Status::UnreadableLog).then(|| {
                gpui::div().px_3().py_1().text_color(rgb(colors.error)).child(empty)
            }))
            .when_else(self.list.item_count() == 0, |div| {
                div.child(gpui::div().p_3().text_color(rgb(colors.muted)).child(empty))
            }, |div| {
                div.child(list(self.list.clone(), move |index, window, cx| {
                    panel.read_with(cx, |view, cx| view.render_row(view.history_start.unwrap_or_default() + index, panel.clone(), window, cx).into_any_element())
                        .unwrap_or_else(|_| gpui::div().into_any_element())
                }).flex_1().min_h_0())
            })
            .child(gpui::div().px_3().py_1().text_color(rgb(colors.muted))
                .child(if links_selected {
                    "↑ ↓ Select · ← → Choose link · Enter Open link · Ctrl+Shift+C Copy · Esc Terminal"
                } else {
                    "↑ ↓ Select · Enter Copy code / Toggle activity · Shift+↑ ↓ Extend · Ctrl+Shift+C Copy selection · Ctrl+Shift+M Copy message · Esc Terminal"
                }))
    }
}

impl TranscriptPanel {
    fn header(&self, cx: &Context<Self>) -> Div {
        let colors = ui_colors(cx);
        div()
            .flex()
            .flex_none()
            .items_center()
            .flex_wrap()
            .gap_1()
            .px_2()
            .bg(rgb(colors.panel))
            .child(
                div()
                    .flex_1()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Session Stream"),
            )
            .children(self.history_start.filter(|&start| start > 0).map(|_| {
                settings::key_icon_button(
                    cx,
                    "transcript-older",
                    "Load older",
                    "Shift+PageUp",
                    super::icons::LOAD_OLDER,
                )
                .on_click(cx.listener(
                    |panel, _, window, cx| {
                        panel.load_older();
                        panel.focus.focus(window, cx);
                        cx.notify();
                    },
                ))
            }))
            .child(
                settings::key_icon_button(
                    cx,
                    "transcript-follow",
                    if self.following { "Pause" } else { "Follow" },
                    super::Action::ToggleStreamFollow.shortcut(),
                    if self.following {
                        super::icons::PAUSE
                    } else {
                        super::icons::FOLLOW
                    },
                )
                .on_click(cx.listener(
                    |panel, _, window, cx| {
                        panel.toggle_follow();
                        panel.focus.focus(window, cx);
                        cx.notify();
                    },
                )),
            )
    }
}

#[test]
fn expanded_batch_copy_includes_call_details_and_visible_wait_checks() {
    let activity = Activity {
        title: "Run tools".into(),
        kind: ToolKind::Batch,
        batch: Batch::parse(
            r#"text(await tools.exec_command({cmd:"one"})); text(await tools.exec_command({cmd:"two"}))"#,
        ),
        expanded: true,
        result: Some(ToolResult {
            batch: vec![
                BatchResult {
                    output: "First output".into(),
                    exit: Some(1),
                },
                BatchResult {
                    output: "Second output".into(),
                    exit: Some(0),
                },
            ],
            ..ToolResult::default()
        }),
        ..Activity::default()
    };
    let mut copied = String::new();
    activity.append_clipboard(&mut copied);
    for value in [
        "one",
        "two",
        "Exit 1",
        "Exit 0",
        "First output",
        "Second output",
    ] {
        assert!(copied.contains(value), "missing {value:?} in {copied:?}");
    }
    let mut wait_text = String::new();
    Activity {
        wait: Some(WaitSeries {
            target: "cell".into(),
            earlier: vec![ToolResult {
                output: "Earlier progress".into(),
                ..ToolResult::default()
            }],
        }),
        ..Activity::default()
    }
    .append_clipboard(&mut wait_text);
    assert!(wait_text.contains("Earlier progress"));
}
