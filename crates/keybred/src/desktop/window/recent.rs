//! Recent terminal navigation and reopening.

use super::super::ui_colors;

use gpui::{
    Context, Div, InteractiveElement, KeyDownEvent, ParentElement,
    ScrollHandle, StatefulInteractiveElement, Styled, Window, div, px, rgb,
};

use crate::projects::project_name;
use crate::session::{TabLaunch, TabProgram};
use crate::workspace::{RecentTerminal, TabLocation};

use super::{Action, TerminalWindow, settings};

pub(super) const PLACE_SHORTCUT: &str = "Ctrl+Enter";
pub(super) const VIEW_SHORTCUT: &str = "Tab / Shift+Tab";

#[derive(Clone, Copy, PartialEq, Eq)]
enum RecentView {
    Open,
    History,
}

pub(super) struct RecentDialog {
    selected: usize,
    scroll: ScrollHandle,
    error: Option<String>,
    view: RecentView,
    query: String,
}

impl TerminalWindow {
    pub(super) fn open_recent(&mut self, cx: &mut Context<Self>) {
        self.cancel_preview(cx);
        let current = self.tabs.active_id();
        let scroll = ScrollHandle::new();
        let mut dialog = RecentDialog {
            selected: 0,
            scroll,
            error: None,
            view: RecentView::Open,
            query: String::new(),
        };
        dialog.selected = self.matching_recent(&dialog).iter()
            .position(|(_, entry)| matches!(entry, RecentTerminal::Open(id) if Some(*id) != current))
            .unwrap_or_default();
        dialog.scroll.scroll_to_item(dialog.selected);
        self.recent_dialog = Some(dialog);
        cx.notify();
    }

    pub(super) fn recent_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let stroke = &event.keystroke;
        if Action::RecentTerminals.matches(stroke) {
            if !event.is_held {
                self.dismiss_recent(cx);
            }
            return;
        }
        let Some(dialog) = &self.recent_dialog else {
            return;
        };
        let matching = self.matching_recent(dialog);
        let last = matching.len().saturating_sub(1);
        let selected = matching
            .get(dialog.selected)
            .map(|(index, entry)| (*index, (*entry).clone()));
        let mods = &stroke.modifiers;
        if crate::desktop::actions::shortcut_matches(PLACE_SHORTCUT, stroke) {
            if !event.is_held
                && let Some((_, RecentTerminal::Open(id))) = selected
                && self.tabs.active_id() != Some(id)
            {
                self.dismiss_recent(cx);
                self.open_placement(id, cx);
            }
            return;
        }
        if mods.control || mods.alt || mods.platform || mods.function {
            return;
        }
        match stroke.key.as_str() {
            "escape" => self.dismiss_recent(cx),
            "enter" if !event.is_held => {
                if let Some((index, _)) = selected {
                    self.activate_recent(index, window, cx);
                }
            }
            "tab" if !event.is_held => {
                let view = match dialog.view {
                    RecentView::Open => RecentView::History,
                    RecentView::History => RecentView::Open,
                };
                self.change_recent_view(view, cx);
            }
            key => {
                let Some(dialog) = &mut self.recent_dialog else {
                    return;
                };
                match key {
                    "up" => dialog.selected = dialog.selected.saturating_sub(1),
                    "down" => dialog.selected = (dialog.selected + 1).min(last),
                    "home" => dialog.selected = 0,
                    "end" => dialog.selected = last,
                    "backspace" => {
                        dialog.query.pop();
                        dialog.selected = 0;
                    }
                    _ => {
                        if let Some(text) = &stroke.key_char {
                            dialog.query.push_str(text);
                            dialog.selected = 0;
                        }
                    }
                }
                dialog.error = None;
                dialog.scroll.scroll_to_item(dialog.selected);
            }
        }
        cx.notify();
    }

    fn change_recent_view(&mut self, view: RecentView, cx: &mut Context<Self>) {
        if let Some(dialog) = &mut self.recent_dialog {
            dialog.view = view;
            dialog.selected = 0;
            dialog.error = None;
            dialog.scroll.scroll_to_item(0);
        }
        cx.notify();
    }

    fn matching_recent(
        &self,
        dialog: &RecentDialog,
    ) -> Vec<(usize, &RecentTerminal)> {
        let search = dialog.query.trim().to_lowercase();
        self.recent
            .entries()
            .iter()
            .enumerate()
            .filter(|(_, entry)| {
                let (location, program, label) = match entry {
                    RecentTerminal::Open(id)
                        if dialog.view == RecentView::Open =>
                    {
                        let Some(tab) = self.tab(*id) else {
                            return false;
                        };
                        (
                            &tab.location,
                            tab.program,
                            super::panes::tab_label(*id, tab.program),
                        )
                    }
                    RecentTerminal::Closed(location)
                        if dialog.view == RecentView::History =>
                    {
                        let program = location
                            .agent
                            .map_or(TabProgram::Shell, |agent| agent.program);
                        (location, program, String::new())
                    }
                    _ => return false,
                };
                search.is_empty()
                    || location.bombyx.as_ref().is_some_and(|vm| {
                        [vm.name.as_str(), vm.host.as_str(), vm.program.label()]
                            .iter()
                            .any(|text| text.to_lowercase().contains(&search))
                    })
                    || [
                        location.directory.to_string_lossy().to_lowercase(),
                        project_name(
                            location
                                .project
                                .as_deref()
                                .unwrap_or(&location.directory),
                        )
                        .to_lowercase(),
                        program.label().to_lowercase(),
                        label.to_lowercase(),
                    ]
                    .iter()
                    .any(|value| value.contains(&search))
            })
            .collect()
    }

    fn dismiss_recent(&mut self, cx: &mut Context<Self>) {
        self.recent_dialog = None;
        cx.notify();
    }

    fn activate_recent(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.recent.entries().get(index).cloned() {
            Some(RecentTerminal::Open(id)) => {
                self.dismiss_recent(cx);
                self.select_tab(id, window, cx);
            }
            Some(RecentTerminal::Closed(mut location)) => {
                if location.bombyx.is_some() {
                    self.dismiss_recent(cx);
                    self.show_saved_bombyx(location, None, true, window, cx);
                    return;
                }
                let saved = RecentTerminal::Closed(location.clone());
                let Some(fallback) = &self.shell_directory else {
                    return;
                };
                location.directory = location.resolve(fallback);
                let launch = location.agent.map_or(
                    TabLaunch::New(TabProgram::Shell),
                    TabLaunch::Resume,
                );
                let program = launch.program();
                self.launch_terminal(
                    launch,
                    location.directory.clone(),
                    window,
                    cx,
                    move |view, result, window, cx| match result {
                        Ok(shell) => {
                            if let Some(index) = view
                                .recent
                                .entries()
                                .iter()
                                .position(|entry| *entry == saved)
                            {
                                view.recent.forget_closed(index);
                            }
                            view.dismiss_recent(cx);
                            view.attach_tab(shell, location, window, cx);
                        }
                        Err(error) => {
                            if let Some(dialog) = &mut view.recent_dialog {
                                dialog.error = Some(format!(
                                    "Could not reopen {}: {error}",
                                    program.label()
                                ));
                            }
                            cx.notify();
                        }
                    },
                );
            }
            None => {}
        }
    }

    fn recent_filters(dialog: &RecentDialog, cx: &Context<Self>) -> Div {
        let colors = ui_colors(cx);
        div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(
                div().flex().gap(px(5.)).children(
                    [
                        (RecentView::Open, "Open", VIEW_SHORTCUT),
                        (RecentView::History, "History", VIEW_SHORTCUT),
                    ]
                    .into_iter()
                    .map(|(view, label, key)| {
                        settings::key_button(cx, label, label, key)
                            .bg(rgb(if dialog.view == view {
                                colors.selected
                            } else {
                                colors.panel
                            }))
                            .on_click(cx.listener(move |window, _, _, cx| {
                                window.change_recent_view(view, cx);
                            }))
                    }),
                ),
            )
            .child(
                div()
                    .px(px(6.))
                    .py(px(4.))
                    .border_1()
                    .border_color(rgb(colors.border))
                    .child(if dialog.query.is_empty() {
                        "Search terminals".into()
                    } else {
                        dialog.query.clone()
                    }),
            )
    }

    pub(super) fn render_recent(&self, cx: &Context<Self>) -> Option<Div> {
        let colors = ui_colors(cx);
        let dialog = self.recent_dialog.as_ref()?;
        let body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(12.))
            .p(px(16.))
                .child(Self::recent_filters(dialog, cx))
                .child(div()
                    .id("recent-terminals")
                    .min_h_0()
                    .flex_1()
                    .overflow_y_scroll()
                    .track_scroll(&dialog.scroll)
                    .children(self.matching_recent(dialog).into_iter().enumerate().filter_map(|(row, (index, entry))| {
                        let (location, program, open) = match entry {
                            RecentTerminal::Open(id) => {
                                let (_, tab) = self.tabs.entries().iter().find(|(key, _)| key == id)?;
                                (&tab.location, tab.program, true)
                            }
                            RecentTerminal::Closed(location) => {
                                let program = location.agent.map_or(TabProgram::Shell, |agent| agent.program);
                                (location, program, false)
                            }
                        };
                        let entry = entry.clone();
                        Some(super::super::shortcut_tooltip(
                            settings::button(cx, ("recent-terminal", index), recent_row(location, program, open, colors)),
                            "Open terminal", "Enter when selected",
                        )
                            .w_full()
                            .bg(rgb(if row == dialog.selected { colors.selected } else { colors.panel }))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                if view.recent.entries().get(index) == Some(&entry) {
                                    view.activate_recent(index, window, cx);
                                }
                            })))
                    })))
                .children(dialog.error.as_ref().map(|message| {
                    div().text_color(rgb(colors.error)).child(message.clone())
                }))
                .child(div().text_color(rgb(colors.muted))
                    .child(format!("↑ ↓ Select · Tab Change view · Enter Open · {PLACE_SHORTCUT} Place in Pane · Esc Close")))
        ;
        Some(self.dialog(
            super::dialogs::Kind::Recent,
            "Recent terminals",
            body,
            cx,
        ))
    }
}

fn recent_row(
    location: &TabLocation,
    program: TabProgram,
    open: bool,
    colors: super::super::UiColors,
) -> Div {
    let (name, detail, program) = location.bombyx.as_ref().map_or_else(
        || {
            (
                project_name(
                    location.project.as_deref().unwrap_or(&location.directory),
                )
                .into_owned(),
                location.directory.display().to_string(),
                program,
            )
        },
        |vm| (vm.name.clone(), format!("Bombyx · {}", vm.host), vm.program),
    );
    let (state, color) = if open {
        ("Open", colors.success)
    } else {
        ("Closed", colors.muted)
    };
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .child(format!("{name} · {}", program.label())),
                )
                .child(
                    div()
                        .truncate()
                        .text_color(rgb(colors.muted))
                        .child(detail),
                ),
        )
        .child(div().flex_none().text_color(rgb(color)).child(state))
}
