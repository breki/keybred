//! Read-only, keyboard-navigable transcript for a single agent terminal.

use std::collections::{BTreeMap, HashMap};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, ClipboardItem, Context, Div, Entity, FocusHandle, Font,
    FontStyle, FontWeight, HighlightStyle, InteractiveElement, IntoElement,
    KeyDownEvent, ListAlignment, ListOffset, ListState, MouseButton,
    ParentElement, Render, StatefulInteractiveElement, StrikethroughStyle,
    Styled, StyledText, WeakEntity, Window, div, img, list, px, relative, rgb,
};
use jiff::{Timestamp, tz::TimeZone};

use crate::pane_layout::Axis;
use crate::session::TabProgram;
use crate::transcript::{
    Block, BlockKind, ClaudeCall, Inline, Role, Status, ToolEvent, ToolResult,
    TranscriptReader, Update,
};

use super::{Action, Tab, Tabs, TerminalWindow, panes, settings};
use crate::desktop::{TerminalView, UiColors, ui_colors};

const HISTORY_PAGE_SIZE: usize = 200;

fn timestamp_label(time: Timestamp, zone: &TimeZone) -> gpui::SharedString {
    time.to_zoned_datetime(zone.clone())
        .strftime("%Y-%m-%d %H:%M:%S %:z")
        .to_string()
        .into()
}

#[test]
fn timestamps_use_the_offset_at_the_recorded_instant() {
    let zone = TimeZone::posix("EST5EDT,M3.2.0,M11.1.0").unwrap();
    let label = |date: &str| timestamp_label(date.parse().unwrap(), &zone);
    assert_eq!(
        label("2026-01-02T03:04:05Z").as_str(),
        "2026-01-01 22:04:05 -05:00",
    );
    assert_eq!(
        label("2026-07-02T03:04:05Z").as_str(),
        "2026-07-01 23:04:05 -04:00",
    );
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
    pub(super) axis: Axis,
    open: bool,
    panel: Entity<TranscriptPanel>,
}

impl LiveView {
    pub(super) fn restore(
        settings: &BTreeMap<usize, Axis>,
        tabs: &Tabs<Tab>,
        cx: &mut Context<TerminalWindow>,
    ) -> BTreeMap<usize, Self> {
        tabs.entries()
            .iter()
            .filter_map(|(id, tab)| {
                let axis = *settings.get(id)?;
                (tab.program != TabProgram::Shell)
                    .then(|| (*id, Self::new(axis, *id, tab, cx)))
            })
            .collect()
    }

    pub(super) fn new(
        axis: Axis,
        id: usize,
        tab: &Tab,
        cx: &mut Context<TerminalWindow>,
    ) -> Self {
        let parent = cx.weak_entity();
        let program = tab.program;
        let terminal = tab.view.clone();
        let directory = tab.location.directory.clone();
        let project = tab.location.project.clone();
        let panel = cx.new(|cx| {
            TranscriptPanel::new(
                parent, id, program, terminal, directory, project, cx,
            )
        });
        Self {
            axis,
            open: true,
            panel,
        }
    }

    pub(super) fn render(&self) -> impl IntoElement {
        self.panel.clone()
    }

    pub(super) fn release_images(&self, cx: &mut App) {
        self.panel.update(cx, |panel, cx| panel.release_images(cx));
    }
}

struct Row {
    role: Role,
    message: usize,
    first: bool,
    timestamp: Option<gpui::SharedString>,
    block: Block,
    activity: Option<Box<Activity>>,
}

#[derive(Default)]
struct Activity {
    title: String,
    input: String,
    command: Option<String>,
    claude: Option<ClaudeCall>,
    result: Option<ToolResult>,
    expanded: bool,
    raw: bool,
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
        self.result
            .as_ref()?
            .wall_time
            .map(|seconds| format!("Wall time: {seconds} s"))
    }

    fn has_raw_details(&self) -> bool {
        self.claude.is_some()
            || self
                .result
                .as_ref()
                .is_some_and(|result| result.raw_json.is_some())
    }

    fn attach_result(&mut self, mut result: ToolResult, program: TabProgram) {
        if program == TabProgram::Claude && self.claude.is_none() {
            result.raw_json = None;
        }
        self.result = Some(result);
        self.raw &= self.has_raw_details();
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
        let raw_claude = self.raw && self.claude.is_some();
        let output = result.map_or("", |result| &result.output);
        [
            (
                "Command",
                if raw_claude {
                    ""
                } else {
                    self.command.as_deref().unwrap_or("")
                },
            ),
            (
                if applied {
                    "Changes"
                } else {
                    "Proposed changes"
                },
                if self.raw { "" } else { edit.unwrap_or("") },
            ),
            if raw_claude {
                (
                    "Raw result",
                    result
                        .and_then(|result| result.raw_json.as_deref())
                        .unwrap_or(output),
                )
            } else if self.raw {
                (
                    "Raw JSON",
                    self.result
                        .as_ref()
                        .and_then(|result| result.raw_json.as_deref())
                        .unwrap_or(""),
                )
            } else {
                (
                    "Output",
                    if applied && edit.is_some_and(|diff| !diff.is_empty()) {
                        ""
                    } else {
                        output
                    },
                )
            },
            (
                "Tool input",
                if self.raw || !self.has_raw_details() {
                    self.input.as_str()
                } else {
                    ""
                },
            ),
        ]
        .into_iter()
        .filter(|(_, text)| self.expanded && !text.is_empty())
    }

    fn render(&self, colors: UiColors, monospace: &Font) -> Div {
        let marker = if self.expanded { "▾" } else { "▸" };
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
                                    colors.error
                                } else {
                                    colors.muted
                                },
                            ))
                            .child(self.status().to_owned()),
                    ),
            )
            .children(
                self.wall_time().map(|time| {
                    div().text_color(rgb(colors.muted)).child(time)
                }),
            )
            .when(!self.expanded, |div| {
                div.children(self.command.as_deref().map(|command| {
                    gpui::div().font(monospace.clone()).truncate().child(
                        command.lines().next().unwrap_or(command).to_owned(),
                    )
                }))
            })
            .children(self.details().map(|(label, text)| {
                div()
                    .min_w_0()
                    .child(div().text_color(rgb(colors.muted)).child(label))
                    .child(div().font(monospace.clone()).child(text.to_owned()))
            }))
            .when(self.expanded && self.details().next().is_none(), |div| {
                div.child(gpui::div().text_color(rgb(colors.muted)).child(
                    if self.has_raw_details() {
                        "No output"
                    } else {
                        "No details recorded"
                    },
                ))
            })
    }
}

#[test]
fn terminal_output_keeps_script_input_and_metadata_in_the_raw_view() {
    let mut activity = Activity {
        title: "Terminal interaction".into(),
        input: "poll script".into(),
        command: None,
        claude: None,
        result: Some(ToolResult {
            output: "main -> main\n".into(),
            failed: false,
            status: Some("Succeeded".into()),
            wall_time: Some(0.0),
            raw_json: Some(r#"{"exit_code":0}"#.into()),
            edit_patch: None,
        }),
        expanded: true,
        raw: false,
    };
    assert_eq!(activity.status(), "Succeeded");
    assert_eq!(activity.wall_time().as_deref(), Some("Wall time: 0 s"));
    assert_eq!(
        activity.details().collect::<Vec<_>>(),
        [("Output", "main -> main\n")],
    );
    activity.raw = true;
    assert_eq!(
        activity.details().collect::<Vec<_>>(),
        [
            ("Raw JSON", r#"{"exit_code":0}"#),
            ("Tool input", "poll script")
        ],
    );
}

#[test]
fn claude_edit_shows_the_applied_diff_and_keeps_raw_details() {
    let mut activity = Activity {
        title: edit_title(
            "/work/project/src/main.rs",
            Path::new("/work/project"),
        ),
        input: r#"{"old_string":"old","new_string":"new"}"#.into(),
        command: None,
        claude: Some(ClaudeCall::Edit {
            file: "/work/project/src/main.rs".into(),
            changes: "-old\n+new".into(),
        }),
        result: None,
        expanded: true,
        raw: false,
    };
    assert_eq!(activity.title, "Edit · src/main.rs");
    assert_eq!(activity.status(), "Awaiting result");
    assert_eq!(
        activity.details().collect::<Vec<_>>(),
        [("Proposed changes", "-old\n+new")],
    );
    assert!(activity.has_raw_details());

    activity.result = Some(ToolResult {
        output: "The file has been updated successfully.".into(),
        failed: false,
        status: None,
        wall_time: None,
        raw_json: None,
        edit_patch: Some(" line 1\n-old\n+new\n line 3".into()),
    });
    assert_eq!(activity.status(), "Applied");
    assert_eq!(
        activity.details().collect::<Vec<_>>(),
        [("Changes", " line 1\n-old\n+new\n line 3")],
    );
    activity.raw = true;
    assert_eq!(
        activity.details().collect::<Vec<_>>(),
        [
            ("Raw result", "The file has been updated successfully."),
            ("Tool input", activity.input.as_str()),
        ],
    );
}

#[test]
fn generic_claude_activity_keeps_the_tool_input_visible() {
    let mut activity = Activity {
        input: r#"{"file_path":"src/lib.rs"}"#.into(),
        expanded: true,
        ..Activity::default()
    };
    activity.attach_result(
        ToolResult {
            output: "file contents".into(),
            failed: false,
            status: None,
            wall_time: None,
            raw_json: Some(
                r#"[{"type":"text","text":"file contents"}]"#.into(),
            ),
            edit_patch: None,
        },
        TabProgram::Claude,
    );
    assert_eq!(
        activity.details().collect::<Vec<_>>(),
        [
            ("Output", "file contents"),
            ("Tool input", activity.input.as_str())
        ],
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
    calls: HashMap<String, usize>,
    last_message_key: Option<String>,
    selection: Option<Selection>,
    // Index in rows for GPUI list item zero. Selection and calls use rows
    // indices. Set after the first read catches up with the log.
    history_start: Option<usize>,
    following: bool,
    status: Status,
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
            calls: HashMap::new(),
            last_message_key: None,
            selection: None,
            history_start: None,
            following: true,
            status: Status::default(),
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
        let catching_up = self.history_start.is_none();
        if !update.reset
            && update.messages.is_empty()
            && self.status == update.status
            && !(catching_up
                && !update.more
                && update.status == Status::Following)
        {
            return;
        }
        if update.reset {
            self.generation = self.generation.wrapping_add(1);
            self.release_images(cx);
            self.rows.clear();
            self.calls.clear();
            self.last_message_key = None;
            self.list.reset(0);
            self.selection = None;
            self.history_start = None;
        }
        self.status = update.status;
        for message in update.messages {
            let timestamp =
                message.timestamp.map(|time| timestamp_label(time, zone));
            let mut continuation = message.key.is_some()
                && message.key == self.last_message_key
                && self.rows.last().is_some_and(|row| {
                    row.activity.is_none() && row.role == message.role
                });
            for mut block in message.blocks {
                if let Some(event) = block.activity.take() {
                    if self.apply_activity(*event, timestamp.clone()) {
                        self.last_message_key = None;
                        continuation = false;
                    }
                    continue;
                }
                let index = self
                    .rows
                    .last()
                    .map_or(0, |row| row.message + usize::from(!continuation));
                self.rows.push(Row {
                    role: message.role,
                    message: index,
                    first: !continuation,
                    timestamp: timestamp.clone(),
                    block,
                    activity: None,
                });
                self.last_message_key.clone_from(&message.key);
                continuation = true;
            }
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
        timestamp: Option<gpui::SharedString>,
    ) -> bool {
        let (id, activity) = match event {
            ToolEvent::Call {
                id,
                title,
                input,
                command,
                claude,
            } => {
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
                        input,
                        command,
                        claude,
                        ..Activity::default()
                    },
                )
            }
            ToolEvent::Result { id, result } => {
                if let Some(&index) = self.calls.get(&id) {
                    let activity = self.rows[index]
                        .activity
                        .as_mut()
                        .expect("tool call index points to an activity row");
                    activity.attach_result(result, self.program);
                    self.remeasure_activity(index);
                    return false;
                }
                let mut activity = Activity {
                    title: "Tool result".into(),
                    ..Activity::default()
                };
                activity.attach_result(result, self.program);
                (id, activity)
            }
        };
        if self.calls.contains_key(&id) {
            return false;
        }
        self.calls.insert(id, self.rows.len());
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

    fn remeasure_activity(&self, index: usize) {
        let Some(index) = self.visible_index(index) else {
            return;
        };
        let scroll = self.list.logical_scroll_top();
        self.list.splice(index..index + 1, 1);
        self.list.scroll_to(scroll);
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
        self.scroll_to_latest();
    }

    fn load_older(&mut self) {
        if let Some(start) = self.history_start.filter(|&start| start > 0) {
            let next = start.saturating_sub(HISTORY_PAGE_SIZE);
            self.following = false;
            self.history_start = Some(next);
            prepend_rows(&self.list, start - next);
        }
    }

    fn toggle_activity(&mut self, index: usize) {
        if let Some(visible) = self.visible_index(index)
            && let Some(activity) = &mut self.rows[index].activity
        {
            self.following = false;
            activity.expanded = !activity.expanded;
            self.remeasure_activity(index);
            self.list.scroll_to(ListOffset {
                item_ix: visible,
                offset_in_item: px(0.),
            });
        }
    }

    fn toggle_raw(&mut self, index: usize) {
        if self.visible_index(index).is_some()
            && let Some(activity) = &mut self.rows[index].activity
            && activity.has_raw_details()
        {
            self.following = false;
            activity.expanded = true;
            activity.raw = !activity.raw;
            self.remeasure_activity(index);
        }
    }

    fn release_images(&self, cx: &mut App) {
        for image in self.rows.iter().filter_map(|row| row.block.image.as_ref())
        {
            image.clone().remove_asset(cx);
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
                copied.push_str(&activity.title);
                copied.push_str(" · ");
                copied.push_str(activity.status());
                if let Some(time) = activity.wall_time() {
                    copied.push('\n');
                    copied.push_str(&time);
                }
                if !activity.expanded
                    && let Some(command) = &activity.command
                {
                    copied.push('\n');
                    copied.push_str(command.lines().next().unwrap_or(command));
                }
                for (label, text) in activity.details() {
                    copied.push('\n');
                    copied.push_str(label);
                    copied.push('\n');
                    copied.push_str(text);
                }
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
            "escape" | "tab" => self.terminal.read(cx).focus.focus(window),
            "f" if !held => self.toggle_follow(),
            "pageup" if shift => self.load_older(),
            "enter" if !held && !shift => {
                if let Some(selection) = self.selection {
                    self.toggle_activity(selection.cursor);
                }
            }
            "r" if !held && !shift => {
                if let Some(selection) = self.selection {
                    self.toggle_raw(selection.cursor);
                }
            }
            "o" if !held => {
                let _ = self
                    .parent
                    .update(cx, |view, cx| view.rotate_live_view(self.id, cx));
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

    fn render_row(
        &self,
        index: usize,
        panel: WeakEntity<Self>,
        cx: &App,
    ) -> impl IntoElement {
        let row = &self.rows[index];
        let colors = ui_colors(cx);
        let cache = self.terminal.read(cx).paint_cache.borrow();
        let monospace = &cache.appearance.font;
        let user = row.role == Role::User && row.activity.is_none();
        let background = if user { colors.selected } else { colors.raised };
        let starts_bubble = row.first
            || row.activity.is_some()
            || self.history_start == Some(index);
        let ends_bubble = self
            .rows
            .get(index + 1)
            .is_none_or(|next| next.message != row.message);
        let selected = self
            .selection
            .is_some_and(|sel| sel.range().contains(&index));
        let generation = self.generation;
        let raw_panel = panel.clone();
        let timestamp_color =
            crate::terminal::readable_text(colors.muted, background);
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
                    .border_l_2()
                    .border_color(rgb(if selected {
                        colors.accent
                    } else {
                        background
                    }))
                    .when(starts_bubble, Styled::rounded_t_lg)
                    .when(ends_bubble, Styled::rounded_b_lg)
                    .child(
                        div()
                            .text_right()
                            .text_color(rgb(timestamp_color))
                            .child(
                                row.timestamp.clone().unwrap_or_else(|| {
                                    "Time unavailable".into()
                                }),
                            ),
                    )
                    .child(row.activity.as_ref().map_or_else(
                        || {
                            render_block(
                                &row.block, colors, background, monospace,
                            )
                        },
                        |activity| activity.render(colors, monospace),
                    ))
                    .children(
                        self.raw_output_button(row, index, raw_panel, cx),
                    ),
            )
    }
    fn raw_output_button(
        &self,
        row: &Row,
        index: usize,
        panel: WeakEntity<Self>,
        cx: &App,
    ) -> Option<gpui::Stateful<Div>> {
        let activity = row.activity.as_ref()?;
        if !activity.expanded || !activity.has_raw_details() {
            return None;
        }
        let generation = self.generation;
        let label = if activity.raw {
            "Readable output"
        } else if activity.claude.is_some() {
            "Raw details"
        } else {
            "Raw JSON"
        };
        Some(
            settings::key_button(cx, ("transcript-raw", index), label, "R")
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    let _ = panel.update(cx, |panel, cx| {
                        if panel.generation == generation {
                            panel.select(index, false);
                            panel.toggle_raw(index);
                            panel.focus.focus(window);
                            cx.notify();
                        }
                    });
                }),
        )
    }
}

fn render_block(
    block: &Block,
    colors: UiColors,
    background: u32,
    monospace: &Font,
) -> Div {
    let text = StyledText::new(block.text.clone()).with_highlights(
        block.highlights.iter().map(|(range, style)| {
            (range.clone(), highlight(*style, colors, background))
        }),
    );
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
            div.rounded_sm()
                .px_2()
                .font(monospace.clone())
                .bg(rgb(colors.background))
        })
        .children(
            block
                .image
                .as_ref()
                .map(|image| img(image.clone()).max_w_full().max_h(px(320.))),
        )
        .child(text)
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let colors = ui_colors(cx);
        let focused = self.focus.is_focused(window);
        let panel = cx.weak_entity();
        let close = self.parent.clone();
        let rotate = self.parent.clone();
        let id = self.id;
        let empty = match self.status {
            Status::WaitingForSession => "Waiting for the agent session",
            Status::WaitingForLog => "Waiting for the agent’s conversation log",
            Status::UnreadableLog => {
                "Can’t read the conversation log. Retrying…"
            }
            Status::Following if self.history_start.is_none() => {
                "Reading transcript…"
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
            .bg(rgb(colors.background))
            .text_color(rgb(colors.foreground))
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(MouseButton::Left, cx.listener(|panel, _, window, cx| {
                let _ = panel.parent.update(cx, |view, cx| view.select_tab(panel.id, window, cx));
                panel.focus.focus(window);
                cx.stop_propagation();
            }))
            .child(self.header(close, rotate, id, focused, cx))
            .children((self.list.item_count() > 0 && self.status == Status::UnreadableLog).then(|| {
                gpui::div().px_3().py_1().text_color(rgb(colors.error)).child(empty)
            }))
            .when_else(self.list.item_count() == 0, |div| {
                div.child(gpui::div().p_3().text_color(rgb(colors.muted)).child(empty))
            }, |div| {
                div.child(list(self.list.clone(), move |index, _, cx| {
                    panel.read_with(cx, |view, cx| view.render_row(view.history_start.unwrap_or_default() + index, panel.clone(), cx).into_any_element())
                        .unwrap_or_else(|_| gpui::div().into_any_element())
                }).flex_1().min_h_0())
            })
            .child(gpui::div().px_3().py_1().text_color(rgb(colors.muted))
                .child("↑ ↓ Select · Enter Toggle activity · Shift+↑ ↓ Extend · Ctrl+Shift+C Copy · Ctrl+Shift+M Copy message · Esc Terminal"))
            .children(focused.then(|| panes::focus_stripe(colors)))
    }
}

impl TranscriptPanel {
    fn header(
        &self,
        close: WeakEntity<TerminalWindow>,
        rotate: WeakEntity<TerminalWindow>,
        id: usize,
        focused: bool,
        cx: &Context<Self>,
    ) -> Div {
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
                    .child("Transcript"),
            )
            .children(focused.then(|| panes::focus_badge("Focused", colors)))
            .children(self.history_start.filter(|&start| start > 0).map(|_| {
                settings::key_button(
                    cx,
                    "transcript-older",
                    "Load older",
                    "Shift+PageUp",
                )
                .on_click(cx.listener(
                    |panel, _, window, cx| {
                        panel.load_older();
                        panel.focus.focus(window);
                        cx.notify();
                    },
                ))
            }))
            .child(
                settings::key_button(
                    cx,
                    "transcript-follow",
                    if self.following { "Pause" } else { "Follow" },
                    "F",
                )
                .on_click(cx.listener(
                    |panel, _, window, cx| {
                        panel.toggle_follow();
                        panel.focus.focus(window);
                        cx.notify();
                    },
                )),
            )
            .child(
                settings::key_button(
                    cx,
                    "transcript-direction",
                    "Switch split",
                    "O",
                )
                .on_click(move |_, _, cx| {
                    let _ = rotate.update(cx, |view, cx| {
                        view.rotate_live_view(id, cx);
                    });
                }),
            )
            .child(
                settings::action_button(
                    cx,
                    "transcript-close",
                    "Close",
                    Action::Transcript,
                )
                .on_click(move |_, window, cx| {
                    let _ = close.update(cx, |view, cx| {
                        view.close_live_view(id, window, cx);
                    });
                }),
            )
    }
}

impl TerminalWindow {
    pub(super) fn open_transcript(&self, id: usize) -> Option<&LiveView> {
        self.live_views.get(&id).filter(|view| view.open)
    }

    pub(super) fn close_live_view(
        &mut self,
        id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(view) = self.live_views.get_mut(&id) {
            view.open = false;
            if self.tabs.active_id() == Some(id) {
                self.focus_active(window, cx);
            }
            cx.notify();
        }
    }

    pub(super) fn rotate_live_view(
        &mut self,
        id: usize,
        cx: &mut Context<Self>,
    ) {
        if let Some(view) = self.live_views.get_mut(&id) {
            view.axis = match view.axis {
                Axis::Horizontal => Axis::Vertical,
                Axis::Vertical => Axis::Horizontal,
            };
            cx.notify();
        }
    }

    pub(super) fn toggle_live_view(
        &mut self,
        id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.open_transcript(id).is_some() {
            self.close_live_view(id, window, cx);
            return;
        }
        if let Some(view) = self.live_views.get_mut(&id) {
            view.open = true;
        } else if let Some(tab) =
            self.tab(id).filter(|tab| tab.program != TabProgram::Shell)
        {
            let live = LiveView::new(Axis::Horizontal, id, tab, cx);
            self.live_views.insert(id, live);
        }
        if let Some(view) = self.open_transcript(id) {
            let focus = view.panel.read(cx).focus.clone();
            self.select_tab(id, window, cx);
            focus.focus(window);
        }
    }

    pub(super) fn focus_transcript(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self
            .tabs
            .active_id()
            .and_then(|id| self.open_transcript(id))
        else {
            return;
        };
        let focus = view.panel.read(cx).focus.clone();
        self.sidebar_selection = None;
        if focus.is_focused(window) {
            self.focus_active(window, cx);
        } else {
            focus.focus(window);
            cx.notify();
        }
    }
}
