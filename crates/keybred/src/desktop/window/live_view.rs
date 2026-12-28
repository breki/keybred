//! Read-only, keyboard-navigable transcript for a single agent terminal.

use std::collections::{BTreeSet, HashMap};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    App, AppContext, ClipboardItem, Context, CursorStyle, Div, Entity,
    FocusHandle, Font, FontStyle, FontWeight, HighlightStyle, IntoElement,
    KeyDownEvent, ListAlignment, ListOffset, ListState, MouseButton, Pixels,
    Render, StrikethroughStyle, StyledText, UnderlineStyle, WeakEntity, Window,
    div, img, list, px, relative, rgb,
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

mod activity;
mod input;
mod render;
#[cfg(test)]
mod tests;

use activity::{Activity, Monospace};
use render::{BlockControls, render_block};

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

fn prepend_rows(list: &ListState, count: usize) {
    let top = list.logical_scroll_top();
    list.splice(0..0, count);
    list.scroll_to(ListOffset {
        item_ix: top.item_ix + count,
        ..top
    });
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
    voice_expanded: bool,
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
                            std::time::Instant::now(),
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
                    voice_expanded: false,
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

    fn toggle_details(&mut self, index: usize) {
        let Some(visible) = self.visible_index(index) else {
            return;
        };
        let row = &mut self.rows[index];
        if let Some(activity) = &mut row.activity {
            activity.expanded = !activity.expanded;
        } else if row.block.kind == BlockKind::VoiceTranscript {
            row.voice_expanded = !row.voice_expanded;
        } else {
            return;
        }
        self.following = false;
        self.remeasure_row(index);
        self.list.scroll_to(ListOffset {
            item_ix: visible,
            offset_in_item: px(0.),
        });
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

    fn role_label(&self, role: Role) -> &'static str {
        match role {
            Role::User => "You",
            Role::Assistant => self.program.label(),
        }
    }
}
