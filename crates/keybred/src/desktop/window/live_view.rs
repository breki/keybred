//! Read-only, keyboard-navigable transcript for a single agent terminal.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::time::Duration;

use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, ClipboardItem, Context, Div, Entity, FocusHandle,
    FontStyle, FontWeight, HighlightStyle, InteractiveElement, IntoElement,
    KeyDownEvent, ListAlignment, ListOffset, ListState, MouseButton,
    ParentElement, Render, StatefulInteractiveElement, StrikethroughStyle,
    Styled, StyledText, WeakEntity, Window, div, img, list, px, rgb,
};

use crate::agent_activity::AgentActivity;
use crate::pane_layout::Axis;
use crate::session::TabProgram;
use crate::transcript::{
    Block, BlockKind, Inline, Role, Status, TranscriptReader, Update,
};

use super::{Tab, Tabs, TerminalWindow, settings};
use crate::desktop::{UiColors, ui_colors};

pub(super) struct LiveView {
    pub(super) axis: Axis,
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
        let terminal_focus = tab.view.read(cx).focus.clone();
        let directory = tab.location.directory.clone();
        let panel = cx.new(|cx| {
            TranscriptPanel::new(
                parent,
                id,
                program,
                terminal_focus,
                directory,
                cx,
            )
        });
        Self { axis, panel }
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
    block: Block,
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
    terminal_focus: FocusHandle,
    focus: FocusHandle,
    list: ListState,
    rows: Vec<Row>,
    last_message_key: Option<String>,
    selection: Option<Selection>,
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
        terminal_focus: FocusHandle,
        directory: PathBuf,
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
        let executor = cx.background_executor().clone();
        let watch = cx.spawn(async move |panel, cx| {
            let mut reader = TranscriptReader::default();
            let directory = std::sync::Arc::new(directory);
            loop {
                let Ok(Some((agent, hint))) =
                    source.read_with(cx, |view, cx| {
                        let tab = view.tab(id)?;
                        let terminal = tab.view.read(cx);
                        Some((
                            terminal.session.agent_session_probe(),
                            terminal
                                .activity
                                .as_ref()
                                .and_then(AgentActivity::codex_hint),
                        ))
                    })
                else {
                    break;
                };
                let path = directory.clone();
                let (next_reader, update) = executor
                    .spawn(async move {
                        let update = reader.poll(
                            agent.map(|probe| probe.read()),
                            hint,
                            &path,
                        );
                        (reader, update)
                    })
                    .await;
                reader = next_reader;
                let delay = if update.more { 30 } else { 650 };
                if panel
                    .update(cx, |panel, cx| panel.apply(update, cx))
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
            terminal_focus,
            focus: cx.focus_handle(),
            list,
            rows: Vec::new(),
            last_message_key: None,
            selection: None,
            following: true,
            status: Status::default(),
            generation: 0,
            _watch: watch,
        }
    }

    fn apply(&mut self, update: Update, cx: &mut Context<Self>) {
        if !update.reset
            && update.messages.is_empty()
            && self.status == update.status
        {
            return;
        }
        if update.reset {
            self.generation = self.generation.wrapping_add(1);
            self.release_images(cx);
            self.rows.clear();
            self.last_message_key = None;
            self.list.reset(0);
            self.selection = None;
        }
        self.status = update.status;
        let start = self.rows.len();
        for message in update.messages {
            let continuation = message.key.is_some()
                && message.key == self.last_message_key
                && self.rows.last().is_some_and(|row| row.role == message.role);
            let index = self
                .rows
                .last()
                .map_or(0, |row| row.message + usize::from(!continuation));
            self.last_message_key = message.key;
            self.rows.extend(message.blocks.into_iter().enumerate().map(
                |(block, content)| Row {
                    role: message.role,
                    message: index,
                    first: block == 0 && !continuation,
                    block: content,
                },
            ));
        }
        self.list.splice(start..start, self.rows.len() - start);
        if self.following {
            self.scroll_to_latest();
        }
        cx.notify();
    }

    fn release_images(&self, cx: &mut App) {
        for image in self.rows.iter().filter_map(|row| row.block.image.as_ref())
        {
            image.clone().remove_asset(cx);
        }
    }

    fn scroll_to_latest(&self) {
        self.list.scroll_to(ListOffset {
            item_ix: self.rows.len(),
            offset_in_item: px(0.),
        });
    }

    fn toggle_follow(&mut self) {
        self.following = !self.following;
        if self.following {
            self.selection = None;
            self.scroll_to_latest();
        }
    }

    fn select(&mut self, index: usize, extend: bool) {
        self.following = false;
        let anchor = self
            .selection
            .filter(|_| extend)
            .map_or(index, |sel| sel.anchor);
        self.selection = Some(Selection {
            anchor,
            cursor: index,
        });
        if self.list.bounds_for_item(index).is_some() {
            self.list.scroll_to_reveal_item(index);
        } else {
            self.list.scroll_to(ListOffset {
                item_ix: index,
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
            copied.push_str(&row.block.text);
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
                    ("a", false) if !self.rows.is_empty() => {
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
            "escape" | "tab" => self.terminal_focus.focus(window),
            "f" if !held => self.toggle_follow(),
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
            "up" | "down" | "home" | "end" if !self.rows.is_empty() => {
                let last = self.rows.len() - 1;
                let current = self.selection.map_or_else(
                    || self.list.logical_scroll_top().item_ix.min(last),
                    |selection| selection.cursor,
                );
                let index = match key {
                    "up" => current.saturating_sub(1),
                    "down" => (current + 1).min(last),
                    "home" => 0,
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
        let selected = self
            .selection
            .is_some_and(|sel| sel.range().contains(&index));
        let block = &row.block;
        let text = StyledText::new(block.text.clone()).with_highlights(
            block.highlights.iter().map(|(range, style)| {
                (range.clone(), highlight(*style, colors))
            }),
        );
        let generation = self.generation;
        div()
            .id(("transcript-row", index))
            .on_click(move |event, _, cx| {
                let _ = panel.update(cx, |panel, cx| {
                    if panel.generation == generation {
                        panel.select(index, event.modifiers().shift);
                        cx.notify();
                    }
                });
            })
            .px_3()
            .when(row.first, |item| {
                item.pt_3().child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(colors.accent))
                        .child(self.role_label(row.role)),
                )
            })
            .child(
                div()
                    .rounded_md()
                    .px_2()
                    .py_1()
                    .when(block.kind == BlockKind::Heading, |div| {
                        div.font_weight(FontWeight::BOLD)
                    })
                    .when(block.kind == BlockKind::Quote, |div| {
                        div.border_l_2()
                            .border_color(rgb(colors.border))
                            .text_color(rgb(colors.muted))
                    })
                    .when(block.kind == BlockKind::Code, |div| {
                        div.font_family("monospace").bg(rgb(colors.raised))
                    })
                    .when(selected, |div| div.bg(rgb(colors.selected)))
                    .children(block.image.as_ref().map(|image| {
                        img(image.clone()).max_w_full().max_h(px(320.))
                    }))
                    .child(text)
                    .when(
                        block.kind == BlockKind::Image && block.image.is_none(),
                        |div| {
                            div.text_color(rgb(colors.muted))
                                .child(" unavailable")
                        },
                    ),
            )
    }
}

fn highlight(style: Inline, colors: UiColors) -> HighlightStyle {
    HighlightStyle {
        font_weight: style.bold.then_some(FontWeight::BOLD),
        font_style: style.italic.then_some(FontStyle::Italic),
        color: style.link.then(|| rgb(colors.accent).into()),
        background_color: style.code.then(|| rgb(colors.raised).into()),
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
        let close = self.parent.clone();
        let rotate = self.parent.clone();
        let id = self.id;
        let empty = match self.status {
            Status::WaitingForSession => "Waiting for the agent session",
            Status::WaitingForLog => "Waiting for the agent’s conversation log",
            Status::UnreadableLog => {
                "Can’t read the conversation log. Retrying…"
            }
            Status::Following => "No messages yet",
        };
        div()
            .id("live-transcript")
            .track_focus(&self.focus)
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
            .child(self.header(close, rotate, id, cx))
            .children((!self.rows.is_empty() && self.status == Status::UnreadableLog).then(|| {
                gpui::div().px_3().py_1().text_sm().text_color(rgb(colors.error)).child(empty)
            }))
            .when_else(self.rows.is_empty(), |div| {
                div.child(gpui::div().p_3().text_color(rgb(colors.muted)).child(empty))
            }, |div| {
                div.child(list(self.list.clone(), move |index, _, cx| {
                    panel.read_with(cx, |view, cx| view.render_row(index, panel.clone(), cx).into_any_element())
                        .unwrap_or_else(|_| gpui::div().into_any_element())
                }).flex_1().min_h_0())
            })
            .child(gpui::div().px_3().py_1().text_sm().text_color(rgb(colors.muted))
                .child("↑ ↓ Select · Shift+↑ ↓ Extend · Ctrl+Shift+C Copy · Ctrl+Shift+M Copy message · Esc Terminal"))
    }
}

impl TranscriptPanel {
    fn header(
        &self,
        close: WeakEntity<TerminalWindow>,
        rotate: WeakEntity<TerminalWindow>,
        id: usize,
        cx: &Context<Self>,
    ) -> Div {
        div()
            .flex()
            .flex_none()
            .items_center()
            .flex_wrap()
            .gap_1()
            .px_2()
            .bg(rgb(ui_colors(cx).panel))
            .child(
                div()
                    .flex_1()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Transcript"),
            )
            .child(
                settings::button(
                    cx,
                    "transcript-follow",
                    if self.following { "Pause" } else { "Follow" },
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
                settings::button(cx, "transcript-direction", "Switch split")
                    .on_click(move |_, _, cx| {
                        let _ = rotate.update(cx, |view, cx| {
                            view.rotate_live_view(id, cx);
                        });
                    }),
            )
            .child(settings::button(cx, "transcript-close", "Close").on_click(
                move |_, window, cx| {
                    let _ = close.update(cx, |view, cx| {
                        view.close_live_view(id, window, cx);
                    });
                },
            ))
    }
}

impl TerminalWindow {
    pub(super) fn close_live_view(
        &mut self,
        id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(view) = self.live_views.remove(&id) {
            view.release_images(cx);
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
        if self.live_views.contains_key(&id) {
            self.close_live_view(id, window, cx);
        } else if let Some(tab) =
            self.tab(id).filter(|tab| tab.program != TabProgram::Shell)
        {
            let live = LiveView::new(Axis::Horizontal, id, tab, cx);
            let focus = live.panel.read(cx).focus.clone();
            self.live_views.insert(id, live);
            self.select_tab(id, window, cx);
            focus.focus(window);
        }
    }

    pub(super) fn live_view_shortcut(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let stroke = &event.keystroke;
        let mods = stroke.modifiers;
        if !mods.control || !mods.alt || mods.shift {
            return false;
        }
        let Some(id) = self.tabs.active_id() else {
            return false;
        };
        match stroke.key.as_str() {
            "v" if self
                .tab(id)
                .is_some_and(|tab| tab.program != TabProgram::Shell) =>
            {
                if !event.is_held {
                    self.toggle_live_view(id, window, cx);
                }
            }
            "f" if self.live_views.contains_key(&id) => {
                if !event.is_held {
                    self.sidebar_selection = None;
                    let focus = &self.live_views[&id].panel.read(cx).focus;
                    if focus.is_focused(window) {
                        self.focus_active(window, cx);
                    } else {
                        focus.focus(window);
                        cx.notify();
                    }
                }
            }
            _ => return false,
        }
        true
    }
}
