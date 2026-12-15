//! Project navigation for visible and hidden terminals.

use super::super::ui_colors;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use gpui::{
    AppContext, Context, Div, InteractiveElement, KeyDownEvent, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, px, relative, rgb,
};

use crate::projects::project_name;

use super::panes::{DragLabel, TerminalDrag, tab_label};
use super::{
    Badge, TabBadge, TerminalWindow, settings, tab_icon, with_provider_icon,
};

const SIDEBAR_HEADING_ROWS: usize = 1;

#[derive(Clone)]
enum Row {
    OpenProject {
        root: Option<PathBuf>,
        count: usize,
        needs_input: bool,
    },
    Terminal(usize),
    SavedProjects,
    SavedProject(PathBuf),
}

#[derive(Default)]
struct OpenGroup {
    terminals: Vec<usize>,
    needs_input: bool,
}

impl TerminalWindow {
    fn sidebar_rows(&self, cx: &Context<Self>) -> Vec<Row> {
        let mut groups = BTreeMap::<Option<&Path>, OpenGroup>::new();
        for (id, tab) in self.tabs.entries() {
            let group =
                groups.entry(tab.location.project.as_deref()).or_default();
            group.terminals.push(*id);
            group.needs_input |=
                tab.view.read(cx).agent_badge() == Some(Badge::NeedsInput);
        }
        let ungrouped = groups.remove(&None).map(|group| (None, group));
        let saved = self
            .projects
            .matching("")
            .filter(|root| !groups.contains_key(&Some(*root)));
        let mut rows = Vec::new();
        for (root, group) in groups
            .iter()
            .map(|(root, group)| (*root, group))
            .chain(ungrouped.as_ref().map(|(root, group)| (*root, group)))
        {
            let root = root.map(Path::to_owned);
            let expanded = !self.sidebar.collapsed.contains(&root);
            rows.push(Row::OpenProject {
                root,
                count: group.terminals.len(),
                needs_input: group.needs_input,
            });
            if expanded {
                rows.extend(group.terminals.iter().copied().map(Row::Terminal));
            }
        }
        let mut saved = saved.peekable();
        if saved.peek().is_some() {
            rows.push(Row::SavedProjects);
            if !self.sidebar.saved_collapsed {
                rows.extend(
                    saved.map(|path| Row::SavedProject(path.to_owned())),
                );
            }
        }
        rows
    }

    fn activate_sidebar(
        &mut self,
        row: Row,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match row {
            Row::OpenProject { root, .. } => {
                if !self.sidebar.collapsed.remove(&root) {
                    self.sidebar.collapsed.insert(root);
                }
            }
            Row::Terminal(id) if self.tab(id).is_some() => {
                self.sidebar_selection = None;
                self.select_tab(id, window, cx);
            }
            Row::Terminal(_) => {}
            Row::SavedProjects => {
                self.sidebar.saved_collapsed = !self.sidebar.saved_collapsed;
            }
            Row::SavedProject(root) => {
                self.sidebar_selection = None;
                self.open_saved_project(root, window, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn sidebar_shortcut(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let stroke = &event.keystroke;
        let key = stroke.key.as_str();
        let mods = &stroke.modifiers;
        if self.sidebar_selection.is_some()
            && matches!(
                (mods.control, mods.alt, mods.shift, key),
                (true, true, _, "s") | (true, false, true, "x")
            )
        {
            self.sidebar_selection = None;
            cx.notify();
            return false;
        }
        if mods.control && mods.alt && !mods.shift {
            if event.is_held && matches!(key, "b" | "p" | "l" | "w") {
                return true;
            }
            match key {
                "b" => self.toggle_sidebar(cx),
                "p" => {
                    self.sidebar.hidden = false;
                    let active = self.tabs.active_id();
                    self.sidebar_selection = Some(self.sidebar_rows(cx).iter()
                        .position(|row| matches!(row, Row::Terminal(id) if Some(*id) == active)).unwrap_or_default());
                    if let Some(selected) = self.sidebar_selection {
                        self.sidebar_scroll
                            .scroll_to_item(selected + SIDEBAR_HEADING_ROWS);
                    }
                }
                "l" => self.open_layout_menu(cx),
                "w" => {
                    if let Some(id) = self.tabs.active_id() {
                        self.hide_pane(id, window, cx);
                    }
                }
                _ => return false,
            }
            cx.notify();
            return true;
        }
        let Some(selected) = self.sidebar_selection else {
            return false;
        };
        if mods.control || mods.alt || mods.platform {
            return false;
        }
        let rows = self.sidebar_rows(cx);
        let last = rows.len().saturating_sub(1);
        let selected = selected.min(last);
        match key {
            "up" => self.sidebar_selection = Some(selected.saturating_sub(1)),
            "down" => self.sidebar_selection = Some((selected + 1).min(last)),
            "escape" => self.sidebar_selection = None,
            "enter" if !event.is_held => {
                if let Some(row) = rows.into_iter().nth(selected) {
                    self.activate_sidebar(row, window, cx);
                }
            }
            "tab" if !event.is_held => {
                if let Some(Row::Terminal(id)) = rows.get(selected) {
                    self.open_placement(*id, cx);
                }
            }
            _ => {}
        }
        if let Some(selected) = self.sidebar_selection {
            self.sidebar_scroll
                .scroll_to_item(selected + SIDEBAR_HEADING_ROWS);
        }
        cx.notify();
        true
    }

    fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar.hidden = !self.sidebar.hidden;
        self.sidebar_selection = None;
        cx.notify();
    }

    pub(super) fn render_sidebar(&self, cx: &Context<Self>) -> Div {
        let colors = ui_colors(cx);
        if self.sidebar.hidden {
            return div()
                .w(px(32.))
                .flex_none()
                .flex()
                .flex_col()
                .bg(rgb(colors.panel))
                .child(settings::button(cx, "show-projects", "›").on_click(
                    cx.listener(|view, _, _, cx| view.toggle_sidebar(cx)),
                ));
        }
        let rows = self.sidebar_rows(cx);
        div()
            .w(px(242.))
            .max_w(relative(0.42))
            .min_h_0()
            .flex_none()
            .flex()
            .flex_col()
            .bg(rgb(colors.panel))
            .text_color(rgb(colors.foreground))
            .border_r_1()
            .border_color(rgb(colors.border))
            .child(Self::sidebar_header(cx))
            .child(
                div()
                    .id("project-sidebar")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.sidebar_scroll)
                    .px(px(5.))
                    .child(
                        div()
                            .px(px(6.))
                            .py(px(4.))
                            .text_color(rgb(colors.muted))
                            .child("Open terminals"),
                    )
                    .children(
                        rows.into_iter().enumerate().map(|(index, row)| {
                            self.sidebar_row(index, row, cx)
                        }),
                    ),
            )
    }

    fn sidebar_header(cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .pl(px(8.))
            .child(div().min_w_0().flex_1().truncate().child("Projects"))
            .child(settings::button(cx, "new-terminal", "+").on_click(
                cx.listener(|view, _, window, cx| {
                    view.sidebar_selection = None;
                    view.open_project_picker(window, cx);
                }),
            ))
            .child(settings::button(cx, "pane-layout", "Layout").on_click(
                cx.listener(|view, _, _, cx| view.open_layout_menu(cx)),
            ))
            .child(settings::button(cx, "hide-projects", "‹").on_click(
                cx.listener(|view, _, _, cx| view.toggle_sidebar(cx)),
            ))
    }

    fn sidebar_row(&self, index: usize, row: Row, cx: &Context<Self>) -> Div {
        let colors = ui_colors(cx);
        let active = matches!(row, Row::Terminal(id) if self.tabs.active_id() == Some(id));
        let selected = self.sidebar_selection == Some(index);
        let content = match &row {
            Row::OpenProject {
                root,
                count,
                needs_input,
            } => self.open_project_row(
                root.as_deref(),
                *count,
                *needs_input,
                colors,
            ),
            Row::Terminal(id) => self.terminal_row(*id, cx),
            Row::SavedProjects => div()
                .mt(px(8.))
                .border_t_1()
                .border_color(rgb(colors.border))
                .pt(px(6.))
                .text_color(rgb(colors.muted))
                .child(if self.sidebar.saved_collapsed {
                    "▸ Saved projects"
                } else {
                    "▾ Saved projects"
                }),
            Row::SavedProject(root) => div()
                .pl(px(13.))
                .truncate()
                .child(project_name(root).into_owned()),
        };
        div().child(
            div()
                .id(("sidebar-row", index))
                .w_full()
                .px(px(5.))
                .py(px(2.))
                .rounded_md()
                .bg(rgb(if selected {
                    colors.selected
                } else if active {
                    colors.subtle
                } else {
                    colors.panel
                }))
                .hover(|style| style.bg(rgb(colors.hover)))
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.activate_sidebar(row.clone(), window, cx);
                }))
                .child(content),
        )
    }

    fn open_project_row(
        &self,
        root: Option<&Path>,
        count: usize,
        needs_input: bool,
        colors: super::super::UiColors,
    ) -> Div {
        let name = root.map_or_else(
            || "Ungrouped".into(),
            |path| project_name(path).into_owned(),
        );
        let collapsed =
            self.sidebar.collapsed.contains(&root.map(Path::to_owned));
        let arrow = if collapsed { "▸" } else { "▾" };
        let color = root.map_or(colors.foreground, |path| {
            crate::terminal::readable_text(
                self.projects.color(path).rgb(),
                colors.selected,
            )
        });
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .text_color(rgb(color))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .child(format!("{arrow} {name} · {count}")),
            )
            .children(needs_input.then(|| {
                tab_icon(super::icons::NEEDS_INPUT, colors.attention, px(14.))
            }))
    }

    fn terminal_row(&self, id: usize, cx: &Context<Self>) -> Div {
        let colors = ui_colors(cx);
        let Some(tab) = self.tab(id) else {
            return div();
        };
        let name = tab_label(id, tab.program);
        let badge = tab.view.read(cx).agent_badge().map(TabBadge::from);
        let drag_label = name.clone();
        let icon_size =
            self.interface_style(cx).pixels().max(px(12.)).min(px(20.));
        let row = div()
            .id(("sidebar-terminal", id))
            .flex()
            .items_center()
            .gap(px(5.))
            .pl(px(13.))
            .on_drag(TerminalDrag(id), move |_, _, _, cx| {
                cx.new(|_| DragLabel(drag_label.clone()))
            });
        div().child(
            with_provider_icon(row, tab.program, badge, icon_size, colors)
                .child(div().min_w_0().flex_1().truncate().child(name))
                .children(badge.map(|badge| {
                    tab_icon(
                        badge.icon,
                        crate::terminal::readable_text(
                            badge.color,
                            colors.selected,
                        ),
                        icon_size,
                    )
                }))
                .child(
                    settings::button(cx, ("place-terminal", id), "⋯").on_click(
                        cx.listener(move |view, _, _, cx| {
                            view.open_placement(id, cx);
                            cx.stop_propagation();
                        }),
                    ),
                )
                .child(
                    settings::button(cx, ("close-terminal", id), "×").on_click(
                        cx.listener(move |view, _, window, cx| {
                            view.close_tab(id, window, cx);
                            cx.stop_propagation();
                        }),
                    ),
                ),
        )
    }
}
