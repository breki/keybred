//! Native GPUI frame and mouse resize controls.

use std::cell::Cell;

use gpui::prelude::FluentBuilder;
use gpui::{
    AppContext, Context, CursorStyle, Div, DragMoveEvent, FontWeight,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Point,
    Render, SharedString, Size, StatefulInteractiveElement, Styled, Window,
    div, px, rgb, rgba, size,
};

use super::super::{settings, ui_colors};
use super::{DialogSize, MARGIN, Resize};

struct GripDrag<T> {
    start: Cell<Point<Pixels>>,
    state: DialogSize,
    target: T,
}

impl<T: 'static> Render for GripDrag<T> {
    fn render(
        &mut self,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
    }
}

pub(in crate::desktop) struct Frame<T> {
    pub(in crate::desktop) target: T,
    pub(in crate::desktop) state: DialogSize,
    pub(in crate::desktop) default: Size<Pixels>,
    pub(in crate::desktop) text_size: Pixels,
    pub(in crate::desktop) title: SharedString,
    pub(in crate::desktop) header_actions: Option<Div>,
    pub(in crate::desktop) grip_focused: bool,
}

impl<T: 'static + Copy + PartialEq> Frame<T> {
    pub(in crate::desktop) fn render<V: 'static>(
        self,
        body: impl IntoElement,
        cx: &Context<V>,
        handle: impl Fn(&mut V, T, Option<Resize>, Size<Pixels>, &mut Context<V>)
        + Copy
        + 'static,
    ) -> Div {
        let Self {
            target,
            state,
            grip_focused,
            ..
        } = self;
        let default = self.default;
        let colors = ui_colors(cx);
        let maximize = if state.maximized {
            "Restore"
        } else {
            "Maximize"
        };
        let maximizer =
            settings::key_button(cx, "dialog-maximize", maximize, "Ctrl+Alt+M")
                .on_click(cx.listener(move |view, _, window, cx| {
                    handle(
                        view,
                        target,
                        Some(Resize::Toggle),
                        window.viewport_size(),
                        cx,
                    );
                }));
        let grip = settings::key_button(
            cx,
            "dialog-resize",
            "Resize ↘",
            "Drag or press Alt+Arrow keys",
        )
        .cursor(CursorStyle::ResizeUpLeftDownRight)
        .when(grip_focused, |grip| {
            grip.border_1().border_color(rgb(colors.accent))
        })
        .on_click(cx.listener(move |view, _, window, cx| {
            handle(view, target, None, window.viewport_size(), cx);
        }))
        .on_drag(
            GripDrag {
                start: Cell::default(),
                state,
                target,
            },
            |drag, _, window, cx| {
                drag.start.set(window.mouse_position());
                cx.new(|_| GripDrag {
                    start: Cell::default(),
                    state: drag.state,
                    target: drag.target,
                })
            },
        );
        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(rgba(0x11_11_1b_cc))
            .flex()
            .items_center()
            .justify_center()
            .p(px(MARGIN))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_drag_move(cx.listener(
                move |view, event: &DragMoveEvent<GripDrag<T>>, _, cx| {
                    let drag = event.drag(cx);
                    if drag.target == target {
                        let viewport = event.bounds.size;
                        let original = drag.state.fit(default, viewport);
                        let offset = event.event.position - drag.start.get();
                        // The corners move by half the size change in a centered dialog.
                        let requested = size(
                            original.width + offset.x * 2.,
                            original.height + offset.y * 2.,
                        );
                        handle(
                            view,
                            target,
                            Some(Resize::To(requested)),
                            viewport,
                            cx,
                        );
                    }
                },
            ))
            .child(card(self, body, [maximizer, grip], colors))
    }
}

fn header_height(text_size: Pixels) -> Pixels {
    text_size + px(22.)
}

fn grip_height(text_size: Pixels) -> Pixels {
    text_size + px(14.)
}

pub(in crate::desktop) fn body_height(
    height: Pixels,
    text_size: Pixels,
) -> Pixels {
    (height - header_height(text_size) - grip_height(text_size) - px(2.))
        .max(px(1.))
}

fn card<T>(
    frame: Frame<T>,
    body: impl IntoElement,
    [maximize, grip]: [gpui::Stateful<Div>; 2],
    colors: super::super::UiColors,
) -> gpui::Stateful<Div> {
    let Frame {
        title,
        header_actions,
        state,
        default,
        text_size,
        ..
    } = frame;
    let requested = state.requested.unwrap_or(default);
    div()
        .id(title.clone())
        .when_else(state.maximized, Styled::size_full, |card| {
            card.w(requested.width).h(requested.height)
        })
        .max_w_full()
        .max_h_full()
        .min_h_0()
        .min_w_0()
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded_lg()
        .border_1()
        .border_color(rgb(colors.border))
        .bg(rgb(colors.panel))
        .text_color(rgb(colors.foreground))
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_between()
                .gap_2()
                .px_3()
                .when_else(
                    header_actions.is_some(),
                    |header| {
                        header
                            .flex_wrap()
                            .min_h(header_height(text_size))
                            .py_1()
                    },
                    |header| header.h(header_height(text_size)),
                )
                .line_height(text_size + px(4.))
                .border_b_1()
                .border_color(rgb(colors.border))
                .child(
                    div()
                        .min_w_0()
                        .when(header_actions.is_some(), Styled::flex_1)
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(
                    maximize
                        .flex_none()
                        .when(header_actions.is_some(), |button| {
                            button.text_size(text_size.min(px(18.)))
                        }),
                )
                .children(header_actions),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(body),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .justify_end()
                .items_center()
                .h(grip_height(text_size))
                .line_height(text_size + px(4.))
                .px_3()
                .child(grip),
        )
}
