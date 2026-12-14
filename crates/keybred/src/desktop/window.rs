//! Window chrome, tab selection, and ownership of live terminal views.

use std::path::PathBuf;

use gpui::prelude::FluentBuilder;
use gpui::{
    AppContext, Context, Decorations, Entity, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, Render, ScrollHandle,
    StatefulInteractiveElement, Styled, Window, div, px, rgb,
};

use crate::presentation::resize_edge;
use crate::terminal::BACKGROUND;

use super::tabs::Tabs;
use super::window_placement::WindowPlacement;
use super::{
    Appearance, RESIZE_BORDER, Shell, TerminalEvent, TerminalView, benchmark,
    chrome_button, native_edge, settings, start_shell, titlebar, window_title,
};

pub(super) struct TerminalWindow {
    tabs: Tabs<Entity<TerminalView>>,
    tab_scroll: ScrollHandle,
    appearance: Appearance,
    preferences_path: Option<PathBuf>,
    shell_directory: Option<PathBuf>,
    launch_error: Option<String>,
    label: &'static str,
    placement: Option<WindowPlacement>,
}

impl TerminalWindow {
    pub(super) fn new(
        shell: Shell,
        appearance: Appearance,
        observer: Option<benchmark::PaintObserver>,
        preferences_path: Option<PathBuf>,
        shell_directory: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let label = window_title(observer.is_some());
        let first = cx.new(|cx| {
            TerminalView::new(
                shell,
                appearance.clone(),
                cx,
                observer,
                preferences_path.clone(),
            )
        });
        Self::observe(1, &first, window, cx);
        first.read(cx).focus.focus(window);
        Self {
            tabs: Tabs::new(first),
            tab_scroll: ScrollHandle::new(),
            appearance,
            preferences_path,
            shell_directory,
            launch_error: None,
            label,
            placement: None,
        }
    }

    pub(super) fn track_placement(
        &mut self,
        placement: WindowPlacement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(target_os = "linux")]
        placement.restore_after_mapping(window);
        if placement.needs_tracking() {
            cx.observe_window_bounds(window, |view, window, _| {
                if let Some(placement) = &mut view.placement {
                    placement.capture(window);
                }
            })
            .detach();
        }
        self.placement = Some(placement);
        let view = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            let _ = view.update(cx, |view, _| view.save_placement(window));
            true
        });
    }

    pub(super) fn save_placement(&mut self, window: &Window) {
        if let Some(placement) = &mut self.placement {
            placement.save(window);
        }
    }

    pub(super) fn active(&self) -> Option<&Entity<TerminalView>> {
        self.tabs.active()
    }

    fn observe(
        id: usize,
        terminal: &Entity<TerminalView>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        cx.subscribe_in(terminal, window, move |view, _, event, window, cx| {
            match event {
                TerminalEvent::Closed => view.close_tab(id, window, cx),
                TerminalEvent::AppearanceSaved(appearance) => {
                    view.appearance = appearance.clone();
                    for (_, terminal) in view.tabs.entries() {
                        terminal.update(cx, |terminal, cx| {
                            terminal
                                .paint_cache
                                .borrow_mut()
                                .set_appearance(appearance.clone());
                            cx.notify();
                        });
                    }
                }
            }
        })
        .detach();
    }

    fn new_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(directory) = &self.shell_directory else {
            return;
        };
        let shell = match start_shell(directory) {
            Ok(shell) => shell,
            Err(error) => {
                self.launch_error =
                    Some(format!("Could not open terminal: {error}"));
                cx.notify();
                return;
            }
        };
        self.launch_error = None;
        self.cancel_preview(cx);
        let terminal = cx.new(|cx| {
            TerminalView::new(
                shell,
                self.appearance.clone(),
                cx,
                None,
                self.preferences_path.clone(),
            )
        });
        let id = self.tabs.push(terminal.clone());
        Self::observe(id, &terminal, window, cx);
        self.focus_active(window, cx);
    }

    fn cancel_preview(&self, cx: &mut Context<Self>) {
        if let Some(terminal) = self.active() {
            terminal.update(cx, TerminalView::cancel_settings);
        }
    }

    fn select_tab(
        &mut self,
        id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tabs.active_id() != Some(id) {
            self.cancel_preview(cx);
        }
        if self.tabs.select(id) {
            self.focus_active(window, cx);
        }
    }

    fn close_tab(
        &mut self,
        id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was_active = self.tabs.active_id() == Some(id);
        if self.tabs.remove(id) {
            if self.active().is_none() {
                self.save_placement(window);
                window.remove_window();
            } else if was_active {
                self.focus_active(window, cx);
            } else {
                cx.notify();
            }
        }
    }

    fn focus_active(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(terminal) = self.active() {
            terminal.read(cx).focus.focus(window);
            self.tab_scroll.scroll_to_item(self.tabs.active_index());
        }
        cx.notify();
    }

    fn shortcuts(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let stroke = &event.keystroke;
        let modifiers = &stroke.modifiers;
        if self.shell_directory.is_none()
            || modifiers.platform
            || modifiers.function
        {
            return;
        }
        match (
            modifiers.control,
            modifiers.alt,
            modifiers.shift,
            stroke.key.as_str(),
        ) {
            (true, false, true, "t") => {
                if !event.is_held {
                    self.new_tab(window, cx);
                }
            }
            (true, false, true, "w") => {
                if !event.is_held
                    && let Some(id) = self.tabs.active_id()
                {
                    self.close_tab(id, window, cx);
                }
            }
            (true, false, backwards, "tab") => {
                let Some(id) = self.tabs.adjacent(!backwards) else {
                    return;
                };
                self.select_tab(id, window, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn tab_bar(&self, cx: &Context<Self>) -> impl IntoElement {
        let active = self.tabs.active_id();
        div()
            .w_full()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .px(px(6.))
            .py(px(3.))
            .bg(rgb(0x24_25_37))
            .text_color(rgb(0xcd_d6_f4))
            .text_size(px(13.))
            .child(
                div()
                    .id("terminal-tabs")
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.))
                    .overflow_x_scroll()
                    .track_scroll(&self.tab_scroll)
                    .children(self.tabs.entries().iter().map(|(id, _)| {
                        let id = *id;
                        div()
                            .id(("terminal-tab", id))
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(6.))
                            .h(px(28.))
                            .pl(px(10.))
                            .pr(px(2.))
                            .rounded_md()
                            .cursor_pointer()
                            .when(active == Some(id), |div| {
                                div.bg(rgb(BACKGROUND))
                            })
                            .hover(|style| style.bg(rgb(0x31_32_44)))
                            .on_click(cx.listener(
                                move |view, _, window, cx| {
                                    view.select_tab(id, window, cx);
                                },
                            ))
                            .child(format!("Terminal {id}"))
                            .child(
                                settings::button(("close-terminal", id), "×")
                                    .on_click(cx.listener(
                                        move |view, _, window, cx| {
                                            view.close_tab(id, window, cx);
                                            cx.stop_propagation();
                                        },
                                    )),
                            )
                    })),
            )
            .child(settings::button("new-terminal", "+").on_click(
                cx.listener(|view, _, window, cx| view.new_tab(window, cx)),
            ))
    }
}

impl Render for TerminalWindow {
    fn render(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let client =
            matches!(window.window_decorations(), Decorations::Client { .. });
        if client {
            window.set_client_inset(px(RESIZE_BORDER));
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(rgb(BACKGROUND))
            .when(client, |div| div.p(px(RESIZE_BORDER)))
            .capture_key_down(cx.listener(Self::shortcuts))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(
                    move |view, event: &gpui::MouseDownEvent, window, cx| {
                        if client {
                            let bounds = window.viewport_size();
                            if let Some(edge) = resize_edge(
                                event.position.x.into(),
                                event.position.y.into(),
                                bounds.width.into(),
                                bounds.height.into(),
                                RESIZE_BORDER,
                            ) {
                                window.start_window_resize(native_edge(edge));
                                cx.stop_propagation();
                                return;
                            }
                        }
                        if let Some(terminal) = view.active() {
                            terminal.read(cx).focus.focus(window);
                        }
                    },
                ),
            )
            .children(client.then(|| {
                let view = cx.weak_entity();
                titlebar(
                    self.label,
                    settings::button("open-settings", "Settings").on_click(
                        cx.listener(|view, _, _, cx| {
                            if let Some(terminal) = view.active() {
                                terminal
                                    .update(cx, TerminalView::open_settings);
                            }
                        }),
                    ),
                    chrome_button("close", "×", move |window, cx| {
                        let _ = view
                            .update(cx, |view, _| view.save_placement(window));
                        window.remove_window();
                    }),
                )
            }))
            .children(self.shell_directory.is_some().then(|| self.tab_bar(cx)))
            .children(self.launch_error.as_ref().map(|status| {
                div().text_color(rgb(0xf3_8b_a8)).child(status.clone())
            }))
            .children(self.active().cloned())
    }
}
