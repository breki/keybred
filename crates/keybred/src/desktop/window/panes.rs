//! Layout and placement of already running terminals.

use super::super::{UiColors, ui_colors};

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Context, Div, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, ParentElement, Render, StatefulInteractiveElement, Styled,
    Window, div, px, relative, rgb, rgba,
};

use crate::pane_layout::{Axis, Pane};
use crate::projects::project_name;
use crate::session::TabProgram;

use super::{Action, Tab, TerminalWindow, settings};

pub(super) const LAST_MENU_OPTION: usize = 2;

pub(super) fn focus_stripe(colors: UiColors) -> Div {
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .h(px(3.))
        .bg(rgb(colors.accent))
}

pub(super) fn focus_badge(label: &'static str, colors: UiColors) -> Div {
    div()
        .flex_none()
        .rounded_sm()
        .px_1()
        .bg(rgb(colors.accent))
        .text_color(rgb(colors.on_accent))
        .child(label)
}

#[derive(Clone, Copy)]
pub(super) enum Placement {
    Right,
    Below,
    Replace,
}

impl Placement {
    fn axis(self) -> Option<Axis> {
        match self {
            Self::Right => Some(Axis::Horizontal),
            Self::Below => Some(Axis::Vertical),
            Self::Replace => None,
        }
    }
}

#[derive(Clone, Copy)]
enum MenuKind {
    Place { terminal: usize, target: usize },
    Layout,
}

pub(super) struct PaneMenu {
    kind: MenuKind,
    pub(super) selected: usize,
}

#[derive(Clone, Copy)]
pub(super) struct TerminalDrag(pub(super) usize);

pub(super) struct DragLabel(pub(super) String);

impl Render for DragLabel {
    fn render(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let colors = ui_colors(cx);
        div()
            .px(px(8.))
            .py(px(4.))
            .rounded_md()
            .bg(rgb(colors.subtle))
            .text_color(rgb(colors.foreground))
            .child(self.0.clone())
    }
}

impl TerminalWindow {
    pub(super) fn tab(&self, id: usize) -> Option<&Tab> {
        self.tabs
            .entries()
            .iter()
            .find(|(key, _)| *key == id)
            .map(|(_, tab)| tab)
    }

    pub(super) fn reveal_terminal(&mut self, id: usize) {
        if let Some(tab) = self.tab(id) {
            let group = tab.location.sidebar_group();
            self.sidebar.collapsed.remove(&group);
        }
    }

    pub(super) fn open_placement(&mut self, id: usize, cx: &mut Context<Self>) {
        if let Some(target) = self.tabs.active_id()
            && target != id
            && self.tab(id).is_some()
        {
            self.pane_menu = Some(PaneMenu {
                kind: MenuKind::Place {
                    terminal: id,
                    target,
                },
                selected: 0,
            });
            cx.notify();
        }
    }

    pub(super) fn open_layout_menu(&mut self, cx: &mut Context<Self>) {
        self.pane_menu = Some(PaneMenu {
            kind: MenuKind::Layout,
            selected: 0,
        });
        cx.notify();
    }

    pub(super) fn pane_menu_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = &mut self.pane_menu else {
            return;
        };
        match event.keystroke.key.as_str() {
            "escape" => self.pane_menu = None,
            "up" => menu.selected = menu.selected.saturating_sub(1),
            "tab" if !event.is_held => {
                let offset = if event.keystroke.modifiers.shift {
                    LAST_MENU_OPTION
                } else {
                    1
                };
                menu.selected =
                    (menu.selected + offset) % (LAST_MENU_OPTION + 1);
            }
            "down" => menu.selected = (menu.selected + 1).min(LAST_MENU_OPTION),
            "enter" if !event.is_held => {
                let selected = menu.selected;
                self.activate_pane_menu(selected, window, cx);
            }
            _ => return,
        }
        cx.notify();
    }

    fn activate_pane_menu(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = self.pane_menu.take() else {
            return;
        };
        let Some(active) = self.tabs.active_id() else {
            return;
        };
        self.sidebar_selection = None;
        match menu.kind {
            MenuKind::Place { terminal, target } => {
                let action =
                    [Placement::Right, Placement::Below, Placement::Replace]
                        [index];
                self.place_terminal(target, terminal, action, window, cx);
            }
            MenuKind::Layout => {
                let ids = self.layout.ids().collect::<Vec<_>>();
                let layout = match index {
                    0 => {
                        let ordered = std::iter::once(active)
                            .chain(ids.into_iter().filter(|id| *id != active))
                            .collect::<Vec<_>>();
                        Pane::main_and_stack(&ordered)
                    }
                    1 => Pane::grid(&ids),
                    _ => Some(Pane::Terminal(active)),
                };
                if let Some(layout) = layout {
                    self.layout = layout;
                }
                self.focus_active(window, cx);
            }
        }
        cx.notify();
    }

    fn place_terminal(
        &mut self,
        target: usize,
        id: usize,
        placement: Placement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tab(id).is_some()
            && self.layout.place(target, id, placement.axis())
        {
            self.select_tab(id, window, cx);
        }
    }

    pub(super) fn hide_pane(
        &mut self,
        id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.layout.contains(id) {
            return;
        }
        if let Some(layout) = self.layout.without(id) {
            self.layout = layout;
            if self.tabs.active_id() == Some(id) {
                let next = self.layout.ids().next().expect("a pane remains");
                self.select_tab(next, window, cx);
            }
        } else if let Some(next) = self.tabs.adjacent(true) {
            self.select_tab(next, window, cx);
        }
        cx.notify();
    }

    pub(super) fn render_work_area(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let layout = if self.shell_directory.is_some() {
            self.render_pane(&self.layout, window, cx)
        } else {
            div()
                .size_full()
                .flex()
                .flex_col()
                .children(self.active().cloned())
                .into_any_element()
        };
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .children(
                self.shell_directory
                    .is_some()
                    .then(|| self.render_sidebar(window, cx)),
            )
            .child(layout)
    }

    fn render_pane(
        &self,
        layout: &Pane,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let colors = ui_colors(cx);
        match layout {
            Pane::Terminal(id) => self.render_terminal_pane(*id, window, cx),
            Pane::Split {
                axis,
                first,
                second,
            } => div()
                .flex()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .gap(px(2.))
                .bg(rgb(colors.hover))
                .when(*axis == Axis::Vertical, Styled::flex_col)
                .child(self.render_pane(first, window, cx))
                .child(self.render_pane(second, window, cx))
                .into_any_element(),
        }
    }

    fn render_terminal_pane(
        &self,
        id: usize,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let colors = ui_colors(cx);
        let Some(tab) = self.tab(id) else {
            return div().into_any_element();
        };
        let active = self.tabs.active_id() == Some(id);
        let terminal_focused = self
            .auxiliary
            .get(&id)
            .is_some_and(super::Auxiliary::is_visible)
            && tab.view.read(cx).focus.is_focused(window);
        div()
            .id(("terminal-pane", id))
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .border_1()
            .border_color(rgb(if active {
                colors.accent
            } else {
                tab.location
                    .project
                    .as_deref()
                    .map_or(colors.border, |root| {
                        colors.project_border(self.projects.color(root).rgb())
                    })
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, _, window, cx| {
                    view.sidebar_selection = None;
                    if view.tabs.active_id() != Some(id) {
                        view.select_tab(id, window, cx);
                    }
                }),
            )
            .child(self.pane_header(id, tab, terminal_focused, cx))
            .children(
                tab.view
                    .read(cx)
                    .session
                    .is_standalone_codex()
                    .then(|| Self::standalone_codex_banner(id, cx)),
            )
            .child(self.render_pane_content(
                id,
                tab,
                terminal_focused,
                window,
                cx,
            ))
            .children(
                (tab.location.bombyx.is_none()
                    && tab.agent_program().is_some())
                .then(|| self.render_auxiliary_tabs(id, cx)),
            )
            .children(
                cx.has_active_drag()
                    .then(|| Self::drop_zone(id, Placement::Right, cx)),
            )
            .children(
                cx.has_active_drag()
                    .then(|| Self::drop_zone(id, Placement::Below, cx)),
            )
            .into_any_element()
    }

    fn standalone_codex_banner(id: usize, cx: &Context<Self>) -> Div {
        let colors = ui_colors(cx);
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_x_2()
            .px_2()
            .py_1()
            .bg(rgb(colors.panel))
            .text_color(rgb(colors.foreground))
            .border_b_1()
            .border_color(rgb(colors.border))
            .child(
                div()
                    .text_color(rgb(colors.attention))
                    .child("Codex standalone · Remote unavailable"),
            )
            .child(
                settings::action_button(
                    cx,
                    ("reconnect-codex", id),
                    "Reconnect",
                    Action::ReconnectTerminal,
                )
                .bg(rgb(colors.raised))
                .border_1()
                .border_color(rgb(colors.border))
                .on_click(cx.listener(
                    move |view, _, window, cx| {
                        view.replace_agent(id, true, window, cx);
                    },
                )),
            )
    }

    fn render_pane_content(
        &self,
        id: usize,
        tab: &Tab,
        terminal_focused: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let terminal = div()
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(tab.view.clone())
            .when(terminal_focused, |div| {
                div.relative().child(focus_stripe(ui_colors(cx)))
            });
        self.render_auxiliary_split(id, terminal, window, cx)
    }

    fn pane_header(
        &self,
        id: usize,
        tab: &Tab,
        terminal_focused: bool,
        cx: &Context<Self>,
    ) -> Div {
        let colors = ui_colors(cx);
        let project = tab.location.project.as_deref();
        let name = tab.location.bombyx.as_ref().map_or_else(
            || tab_label(id, tab.program),
            |vm| format!("{} · {} · {}", vm.name, vm.host, vm.program.label()),
        );
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(5.))
            .px(px(6.))
            .bg(rgb(colors.panel))
            .text_color(rgb(colors.foreground))
            .children(project.map(|root| {
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(crate::terminal::readable_text(
                        self.projects.color(root).rgb(),
                        colors.panel,
                    )))
                    .child(format!("{} ·", project_name(root)))
            }))
            .child(div().min_w_0().flex_1().truncate().child(name))
            .children(
                terminal_focused
                    .then(|| focus_badge("Terminal focused", colors)),
            )
            .children((self.tabs.entries().len() > 1).then(|| {
                settings::action_button(
                    cx,
                    ("hide-pane", id),
                    "Hide",
                    Action::HidePane,
                )
                .on_click(cx.listener(
                    move |view, _, window, cx| {
                        view.hide_pane(id, window, cx);
                        cx.stop_propagation();
                    },
                ))
            }))
    }

    fn drop_zone(
        target: usize,
        placement: Placement,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let colors = ui_colors(cx);
        let right = matches!(placement, Placement::Right);
        div()
            .id(("pane-drop", target * 2 + usize::from(right)))
            .absolute()
            .right_0()
            .bottom_0()
            .when_else(
                right,
                |div| div.top_0().w(relative(0.25)),
                |div| div.left_0().h(relative(0.25)),
            )
            .drag_over::<TerminalDrag>(move |style, _, _, _| {
                style.bg(rgba((colors.accent << 8) | 0x55))
            })
            .on_drop(cx.listener(
                move |view, drag: &TerminalDrag, window, cx| {
                    view.place_terminal(target, drag.0, placement, window, cx);
                },
            ))
    }

    pub(super) fn render_pane_menu(&self, cx: &Context<Self>) -> Option<Div> {
        let colors = ui_colors(cx);
        let menu = self.pane_menu.as_ref()?;
        let (title, items) = match menu.kind {
            MenuKind::Place { .. } => (
                "Place terminal",
                ["Show to the right", "Show below", "Replace active pane"],
            ),
            MenuKind::Layout => (
                "Layout",
                ["Main pane and stack", "Grid", "Active pane only"],
            ),
        };
        let body = div()
            .id("pane-menu-items")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_3()
            .gap_1()
            .children(items.into_iter().enumerate().map(|(index, item)| {
                settings::key_button(
                    cx,
                    ("pane-menu-item", index),
                    item,
                    "Enter when selected",
                )
                .w_full()
                .bg(rgb(if index == menu.selected {
                    colors.selected
                } else {
                    colors.panel
                }))
                .on_click(cx.listener(
                    move |view, _, window, cx| {
                        view.activate_pane_menu(index, window, cx);
                    },
                ))
            }));
        Some(self.dialog(super::dialogs::Kind::Layout, title, body, cx))
    }
}

pub(super) fn tab_label(id: usize, program: TabProgram) -> String {
    if program == TabProgram::Shell {
        format!("Terminal {id}")
    } else {
        program.label().into()
    }
}
