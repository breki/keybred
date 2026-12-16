//! Quit confirmation for the application shortcut.

use super::super::ui_colors;

use gpui::{
    Context, Div, KeyDownEvent, StatefulInteractiveElement, Styled, Window, rgb,
};

use super::{TerminalWindow, settings};

#[derive(Default)]
pub(super) struct QuitDialog {
    quit_selected: bool,
    error: Option<String>,
}

impl TerminalWindow {
    pub(super) fn handle_quit_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let stroke = &event.keystroke;
        if let Some(dialog) = &mut self.quit_dialog {
            if !event.is_held {
                match stroke.key.as_str() {
                    "enter" if dialog.quit_selected => {
                        self.confirm_quit(window, cx);
                    }
                    "escape" | "enter" => self.dismiss_quit(cx),
                    "tab" | "left" | "right" => {
                        dialog.quit_selected = !dialog.quit_selected;
                        cx.notify();
                    }
                    _ => {}
                }
            }
            return true;
        }
        false
    }

    pub(super) fn open_quit(&mut self, cx: &mut Context<Self>) {
        self.quit_dialog = Some(QuitDialog::default());
        cx.notify();
    }

    fn dismiss_quit(&mut self, cx: &mut Context<Self>) {
        self.quit_dialog = None;
        cx.notify();
    }

    fn confirm_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &self.quit_dialog else {
            return;
        };
        if dialog.error.is_none()
            && let Err(error) = self.save_workspace(Some(window), cx)
        {
            self.quit_dialog = Some(QuitDialog {
                quit_selected: false,
                error: Some(format!("Could not save open tabs: {error}")),
            });
            cx.notify();
            return;
        }
        self.save_placement(window);
        window.remove_window();
    }

    pub(super) fn render_quit_dialog(&self, cx: &Context<Self>) -> Option<Div> {
        let colors = ui_colors(cx);
        let dialog = self.quit_dialog.as_ref()?;
        let quit_label = if dialog.error.is_some() {
            "Quit without saving"
        } else {
            "Quit"
        };
        let button_color = |selected| {
            if selected {
                colors.hover
            } else {
                colors.raised
            }
        };
        Some(self.confirmation_dialog(
            cx,
            super::dialogs::Kind::Quit,
            "Quit Keybred?",
            "Running terminals will close. Keybred will reopen your tabs and resume saved agent conversations when it can.",
            dialog.error.as_deref(),
            [
                settings::key_button(cx, "cancel-quit", "Cancel", "Esc")
                    .bg(rgb(button_color(!dialog.quit_selected)))
                    .on_click(cx.listener(|view, _, _, cx| view.dismiss_quit(cx))),
                settings::key_button(cx, "confirm-quit", quit_label, "Enter when selected")
                    .bg(rgb(button_color(dialog.quit_selected)))
                    .on_click(cx.listener(|view, _, window, cx| view.confirm_quit(window, cx))),
            ],
        ))
    }
}
