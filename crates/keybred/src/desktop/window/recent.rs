//! Recent terminal navigation and reopening.

use super::super::ui_colors;

use gpui::{
    Context, Div, InteractiveElement, KeyDownEvent, MouseButton, ParentElement,
    ScrollHandle, StatefulInteractiveElement, Styled, Window, div, px, rgb,
    rgba,
};

use crate::projects::project_name;
use crate::session::{Session, TabLaunch, TabProgram};
use crate::workspace::{RecentTerminal, TabLocation};

use super::{TerminalWindow, settings};

pub(super) struct RecentDialog {
    selected: usize,
    scroll: ScrollHandle,
    error: Option<String>,
}

impl TerminalWindow {
    pub(super) fn open_recent(&mut self, cx: &mut Context<Self>) {
        self.cancel_preview(cx);
        let current = self.tabs.active_id().map(RecentTerminal::Open);
        let selected = self
            .recent
            .entries()
            .iter()
            .position(|entry| Some(entry) != current.as_ref())
            .unwrap_or_default();
        let scroll = ScrollHandle::new();
        scroll.scroll_to_item(selected);
        self.recent_dialog = Some(RecentDialog {
            selected,
            scroll,
            error: None,
        });
        cx.notify();
    }

    pub(super) fn recent_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let stroke = &event.keystroke;
        if stroke.modifiers.control
            && matches!(stroke.key.as_str(), "," | "comma")
        {
            if !event.is_held {
                self.dismiss_recent(cx);
            }
            return;
        }
        let Some(dialog) = &mut self.recent_dialog else {
            return;
        };
        let last = self.recent.entries().len().saturating_sub(1);
        let next = match stroke.key.as_str() {
            "escape" => {
                self.dismiss_recent(cx);
                return;
            }
            "enter" if !event.is_held => {
                let index = dialog.selected;
                self.activate_recent(index, window, cx);
                return;
            }
            "up" => dialog.selected.saturating_sub(1),
            "down" => (dialog.selected + 1).min(last),
            "home" => 0,
            "end" => last,
            _ => return,
        };
        dialog.selected = next;
        dialog.error = None;
        dialog.scroll.scroll_to_item(next);
        cx.notify();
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
                let Some(fallback) = &self.shell_directory else {
                    return;
                };
                location.directory = location.resolve(fallback);
                let launch = location.agent.map_or(
                    TabLaunch::New(TabProgram::Shell),
                    TabLaunch::Resume,
                );
                let program = launch.program();
                match Session::start_tab(launch, &location.directory) {
                    Ok(shell) => {
                        self.recent.forget_closed(index);
                        self.dismiss_recent(cx);
                        self.attach_tab(shell, location, window, cx);
                    }
                    Err(error) => {
                        if let Some(dialog) = &mut self.recent_dialog {
                            dialog.error = Some(format!(
                                "Could not reopen {}: {error}",
                                program.label()
                            ));
                        }
                        cx.notify();
                    }
                }
            }
            None => {}
        }
    }

    pub(super) fn render_recent(&self, cx: &Context<Self>) -> Option<Div> {
        let dialog = self.recent_dialog.as_ref()?;
        let colors = ui_colors(cx);
        let text_size = self.interface_style(cx).pixels();
        Some(div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(rgba(0x11_11_1b_cc))
            .flex()
            .items_center()
            .justify_center()
            .p(px(12.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div()
                .w_full()
                .max_w(px(560.))
                .max_h_full()
                .flex()
                .flex_col()
                .gap(px(12.))
                .p(px(16.))
                .rounded_lg()
                .bg(rgb(colors.panel))
                .text_color(rgb(colors.foreground))
                .child(div().text_size(text_size + px(4.)).child("Recent terminals"))
                .child(div()
                    .id("recent-terminals")
                    .min_h_0()
                    .max_h(px(320.))
                    .overflow_y_scroll()
                    .track_scroll(&dialog.scroll)
                    .children(self.recent.entries().iter().enumerate().filter_map(|(index, entry)| {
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
                        Some(settings::button(cx, ("recent-terminal", index), recent_row(location, program, open, text_size - px(2.), colors))
                            .w_full()
                            .bg(rgb(if index == dialog.selected { colors.selected } else { colors.panel }))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.activate_recent(index, window, cx);
                            })))
                    })))
                .children(dialog.error.as_ref().map(|message| {
                    div().text_color(rgb(colors.error)).child(message.clone())
                }))
                .child(div().text_color(rgb(colors.muted)).text_size(text_size - px(2.))
                    .child("↑ ↓ Select · Enter Switch or reopen · Esc Close"))
            ))
    }
}

fn recent_row(
    location: &TabLocation,
    program: TabProgram,
    open: bool,
    secondary_size: gpui::Pixels,
    colors: super::super::UiColors,
) -> Div {
    let name = project_name(
        location.project.as_deref().unwrap_or(&location.directory),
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
                        .text_size(secondary_size)
                        .text_color(rgb(colors.muted))
                        .child(location.directory.display().to_string()),
                ),
        )
        .child(
            div()
                .flex_none()
                .text_size(secondary_size)
                .text_color(rgb(color))
                .child(state),
        )
}
