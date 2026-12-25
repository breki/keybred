use super::{
    App, IntoElement, MouseButton, Pixels, ResizeEdge, UiColors, Window,
    WindowEdge, div, px, rgb,
};
use gpui::img;
use gpui::{
    InteractiveElement, ParentElement, StatefulInteractiveElement, Styled,
};
use std::sync::Arc;

pub(super) fn native_edge(edge: WindowEdge) -> ResizeEdge {
    match edge {
        WindowEdge::Top => ResizeEdge::Top,
        WindowEdge::Bottom => ResizeEdge::Bottom,
        WindowEdge::Left => ResizeEdge::Left,
        WindowEdge::Right => ResizeEdge::Right,
        WindowEdge::TopLeft => ResizeEdge::TopLeft,
        WindowEdge::TopRight => ResizeEdge::TopRight,
        WindowEdge::BottomLeft => ResizeEdge::BottomLeft,
        WindowEdge::BottomRight => ResizeEdge::BottomRight,
    }
}

pub(super) fn titlebar(
    label: &'static str,
    icon: Option<Arc<gpui::RenderImage>>,
    text_size: Pixels,
    colors: UiColors,
    settings_button: impl IntoElement,
    close_button: impl IntoElement,
) -> impl IntoElement {
    div()
        .h(text_size + px(18.))
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .bg(rgb(colors.raised))
        .text_color(rgb(colors.foreground))
        .text_size(text_size)
        .on_mouse_down(MouseButton::Left, |event, window, cx| {
            if event.click_count == 2 {
                window.zoom_window();
            } else {
                window.start_window_move();
            }
            cx.stop_propagation();
        })
        .on_mouse_down(MouseButton::Right, |event, window, cx| {
            window.show_window_menu(event.position);
            cx.stop_propagation();
        })
        .child(
            div()
                .flex_1()
                .flex()
                .items_center()
                .gap(px(6.))
                .pl(px(10.))
                .children(icon.map(|icon| img(icon).size(px(20.)).flex_none()))
                .child(label),
        )
        .child(settings_button)
        .child(chrome_button(colors, "minimize", "−", |window, _| {
            window.minimize_window();
        }))
        .child(chrome_button(colors, "maximize", "□", |window, _| {
            window.zoom_window();
        }))
        .child(close_button)
}

pub(super) fn chrome_button(
    colors: UiColors,
    id: &'static str,
    label: &'static str,
    action: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .w(px(42.))
        .h(px(32.))
        .flex()
        .items_center()
        .justify_center()
        .hover(|style| style.bg(rgb(colors.hover)))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, cx| {
            action(window, cx);
            cx.stop_propagation();
        })
        .child(label)
}
