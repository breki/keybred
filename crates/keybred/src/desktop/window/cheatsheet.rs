//! Searchable reference for the workspace and focused controls.

use gpui::{
    Context, Div, FocusHandle, InteractiveElement, KeyDownEvent, ParentElement,
    ScrollHandle, StatefulInteractiveElement, Styled, WeakFocusHandle, Window,
    div, rgb,
};

mod reference;

use reference::rows;

use super::{Action, TerminalWindow, dialogs::Kind, ui_colors};

pub(super) struct Cheatsheet {
    focus: FocusHandle,
    previous: Option<WeakFocusHandle>,
    previous_terminal: Option<usize>,
    scroll: ScrollHandle,
    query: String,
    selected: usize,
    replace_query: bool,
}

impl TerminalWindow {
    pub(super) fn open_cheatsheet(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = window.focused(cx).map(|handle| handle.downgrade());
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        self.cheatsheet = Some(Cheatsheet {
            focus,
            previous,
            previous_terminal: self.tabs.active_id(),
            scroll: ScrollHandle::new(),
            query: String::new(),
            selected: 0,
            replace_query: false,
        });
        cx.notify();
    }

    pub(super) fn cheatsheet_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        if key.key == "escape"
            || Action::KeyboardShortcuts.matches(key) && !event.is_held
        {
            if let Some(previous) = self
                .cheatsheet
                .take()
                .filter(|sheet| {
                    sheet.previous_terminal == self.tabs.active_id()
                })
                .and_then(|sheet| sheet.previous?.upgrade())
            {
                previous.focus(window, cx);
            } else {
                self.focus_active(window, cx);
            }
            cx.notify();
            return;
        }
        let Some(sheet) = &mut self.cheatsheet else {
            return;
        };
        let mods = &key.modifiers;
        if mods.alt || mods.function || mods.platform {
            return;
        }
        if mods.control {
            if !mods.shift && key.key == "a" {
                sheet.replace_query = true;
                cx.notify();
            }
            return;
        }
        match key.key.as_str() {
            "up" => sheet.selected = sheet.selected.saturating_sub(1),
            "down" => {
                sheet.selected = (sheet.selected + 1)
                    .min(rows(&sheet.query).len().saturating_sub(1));
            }
            "home" => sheet.selected = 0,
            "end" => {
                sheet.selected = rows(&sheet.query).len().saturating_sub(1);
            }
            key_name => {
                let text = key
                    .key_char
                    .as_deref()
                    .filter(|text| !text.chars().any(char::is_control));
                if key_name != "backspace" && text.is_none() {
                    return;
                }
                if std::mem::take(&mut sheet.replace_query) {
                    sheet.query.clear();
                } else if key_name == "backspace" {
                    sheet.query.pop();
                }
                if let Some(text) = text {
                    sheet.query.push_str(text);
                }
                sheet.selected = 0;
            }
        }
        sheet.scroll.scroll_to_item(sheet.selected);
        cx.notify();
    }

    pub(super) fn render_cheatsheet(&self, cx: &Context<Self>) -> Option<Div> {
        let sheet = self.cheatsheet.as_ref()?;
        let colors = ui_colors(cx);
        let rows = rows(&sheet.query);
        let empty = rows.is_empty();
        let body = div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .gap_2()
            .p_4()
            .child(
                div()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(colors.accent))
                    .p_2()
                    .bg(rgb(if sheet.replace_query {
                        colors.selected
                    } else {
                        colors.background
                    }))
                    .child(if sheet.query.is_empty() {
                        "Search by action or shortcut".to_owned()
                    } else {
                        sheet.query.clone()
                    }),
            )
            .child(
                div()
                    .id("keyboard-shortcut-rows")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&sheet.scroll)
                    .children(
                        empty.then(|| {
                            div().p_2().child("No matching shortcuts")
                        }),
                    )
                    .children(rows.into_iter().enumerate().map(
                        |(index, (group, title, keys))| {
                            div()
                                .flex()
                                .flex_wrap()
                                .justify_between()
                                .gap_x_3()
                                .p_2()
                                .bg(rgb(if index == sheet.selected {
                                    colors.selected
                                } else {
                                    colors.panel
                                }))
                                .child(
                                    div().flex().flex_col().child(title).child(
                                        div()
                                            .text_color(rgb(colors.muted))
                                            .child(group),
                                    ),
                                )
                                .child(
                                    div()
                                        .text_color(rgb(colors.accent))
                                        .child(keys),
                                )
                        },
                    )),
            )
            .child(
                div()
                    .text_color(rgb(colors.muted))
                    .child("↑ ↓ Browse · Esc Close"),
            );
        Some(
            self.dialog(
                Kind::KeyboardShortcuts,
                "Keyboard Shortcuts",
                body,
                cx,
            )
            .track_focus(&sheet.focus),
        )
    }
}
