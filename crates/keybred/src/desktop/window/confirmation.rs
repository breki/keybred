//! Shared layout for confirmations with a cancel and a confirm action.

use gpui::{
    Context, Div, InteractiveElement, ParentElement, SharedString, Stateful,
    StatefulInteractiveElement, Styled, div, px, rgb,
};

use super::{TerminalWindow, dialogs::Kind, ui_colors};

impl TerminalWindow {
    pub(super) fn confirmation_dialog(
        &self,
        cx: &Context<Self>,
        kind: Kind,
        title: impl Into<SharedString>,
        message: impl Into<SharedString>,
        error: Option<&str>,
        buttons: [Stateful<Div>; 2],
    ) -> Div {
        let colors = ui_colors(cx);
        let line_height = self.interface_style(cx).pixels() + px(6.);
        let body = div()
            .flex()
            .flex_1()
            .min_h_0()
            .flex_col()
            .gap_3()
            .p_4()
            .child(
                div()
                    .id("confirmation-body")
                    .min_h_0()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .overflow_y_scroll()
                    .line_height(line_height)
                    .child(
                        div()
                            .flex_none()
                            .text_color(rgb(colors.muted))
                            .child(message.into()),
                    )
                    .children(error.map(|message| {
                        div()
                            .flex_none()
                            .text_color(rgb(colors.error))
                            .child(message.to_owned())
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .flex_wrap()
                    .justify_end()
                    .gap_2()
                    .children(buttons),
            );
        self.dialog(kind, title, body, cx)
    }
}
