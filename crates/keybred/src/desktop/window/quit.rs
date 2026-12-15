//! Quit confirmation for the application shortcut.

use super::super::ui_colors;

use gpui::{
    Context, Div, InteractiveElement, KeyDownEvent, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, px, rgb, rgba,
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
        let modifiers = &stroke.modifiers;
        if self.shell_directory.is_some()
            && stroke.key == "q"
            && modifiers.control
            && modifiers.shift
            && !modifiers.alt
            && !modifiers.platform
            && !modifiers.function
        {
            if !event.is_held {
                self.quit_dialog = Some(QuitDialog::default());
                cx.notify();
            }
            return true;
        }
        false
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
            && let Err(error) = self.save_workspace(cx)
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
        let text_size = self.interface_style(cx).pixels();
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
        Some(div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(rgba(0x11_11_1b_cc))
            .flex()
            .items_center()
            .justify_center()
            .p(px(12.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .child(div()
                .w_full()
                .max_w(px(400.))
                .flex()
                .flex_col()
                .gap(px(12.))
                .p(px(16.))
                .rounded_lg()
                .bg(rgb(colors.panel))
                .text_color(rgb(colors.foreground))
                .child(div().text_size(text_size + px(4.)).child("Quit Keybred?"))
                .child(
                    div().flex_none().min_w_0().line_height(text_size + px(6.)).child(
                        "Running terminals will close. Keybred will reopen your tabs and resume saved agent conversations when it can.",
                    ),
                )
                .children(dialog.error.as_ref().map(|message| {
                    div().flex_none().min_w_0().line_height(text_size + px(6.)).text_color(rgb(colors.error)).child(message.clone())
                }))
                .child(div().flex().flex_none().flex_wrap().justify_end().gap(px(8.))
                    .child(settings::button(cx, "cancel-quit", "Cancel")
                        .bg(rgb(button_color(!dialog.quit_selected)))
                        .on_click(cx.listener(|view, _, _, cx| view.dismiss_quit(cx))))
                    .child(settings::button(cx, "confirm-quit", quit_label)
                        .bg(rgb(button_color(dialog.quit_selected)))
                        .on_click(cx.listener(|view, _, window, cx| view.confirm_quit(window, cx))))),
            ))
    }
}
