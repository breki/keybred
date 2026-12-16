//! Shared layout for confirmations with a cancel and a confirm action.

use gpui::{
    Context, Div, ElementId, FontWeight, InteractiveElement, MouseButton,
    ParentElement, SharedString, Stateful, StatefulInteractiveElement, Styled,
    div, px, rgb, rgba,
};

use super::{TerminalWindow, ui_colors};

impl TerminalWindow {
    pub(super) fn confirmation_dialog(
        &self,
        cx: &Context<Self>,
        body_id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        message: impl Into<SharedString>,
        error: Option<&str>,
        buttons: [Stateful<Div>; 2],
    ) -> Div {
        let colors = ui_colors(cx);
        let line_height = self.interface_style(cx).pixels() + px(6.);
        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(rgba(0x11_11_1b_cc))
            .flex()
            .items_center()
            .justify_center()
            .p(px(12.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .w_full()
                    .max_w(px(440.))
                    .max_h_full()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .p(px(16.))
                    .rounded_lg()
                    .bg(rgb(colors.panel))
                    .text_color(rgb(colors.foreground))
                    .child(
                        div()
                            .id(body_id)
                            .min_h_0()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(12.))
                            .overflow_y_scroll()
                            .line_height(line_height)
                            .child(
                                div()
                                    .flex_none()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title.into()),
                            )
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
                            .gap(px(8.))
                            .children(buttons),
                    ),
            )
    }
}
