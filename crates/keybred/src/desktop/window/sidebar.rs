//! Project navigation for visible and hidden terminals.

use super::super::ui_colors;

use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{
    AppContext, Context, CursorStyle, Div, InteractiveElement, KeyDownEvent,
    ParentElement, Render, StatefulInteractiveElement, Styled, Window, div, px,
    rgb, rgba,
};

use crate::bombyx::ProjectKey;
use crate::projects::project_name;
use crate::workspace::SidebarGroup;

use super::panes::{DragLabel, TerminalDrag};
use super::{
    Action, Badge, TabBadge, TerminalWindow, settings, tab_icon,
    with_provider_icon,
};

const SIDEBAR_HEADING_ROWS: usize = 1;
const SIDEBAR_ACTIONS: [Action; 4] = [
    Action::NewTerminal,
    Action::Layout,
    Action::QuickActions,
    Action::ToggleSidebar,
];

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Target {
    Toolbar(Action),
    Row(RowKey),
    TerminalMenu(usize),
    CloseTerminal(usize),
    RemoveProject(PathBuf),
    Resize,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum RowKey {
    OpenProject(SidebarGroup),
    Terminal(usize),
    SavedProjects,
    SavedProject(PathBuf),
    SavedBombyx(ProjectKey),
}

pub(super) struct RemoveProject {
    root: PathBuf,
    confirm: bool,
    error: Option<String>,
}

#[derive(Default)]
struct SidebarResize(Cell<gpui::Pixels>);

pub(super) fn watch_session_titles(
    preferences: Option<&Path>,
    cx: &mut Context<TerminalWindow>,
) {
    let executor = cx.background_executor().clone();
    let cache = preferences
        .map(|path| path.with_file_name("sidebar-session-titles.json"));
    cx.spawn(async move |view, cx| {
        loop {
            let Ok(sources) = view.read_with(cx, |view, cx| {
                if view.sidebar.hidden {
                    return Vec::new();
                }
                view.tabs
                    .entries()
                    .iter()
                    .filter(|(_, tab)| tab.location.bombyx.is_none())
                    .filter_map(|(id, tab)| Some((*id, tab.agent_lookup(cx)?)))
                    .collect()
            }) else {
                break;
            };
            if !sources.is_empty() {
                let cache = cache.clone();
                let updates = executor
                    .spawn(async move {
                        let sessions: Vec<_> = sources
                            .into_iter()
                            .map(|(tab, source)| {
                                let key = source.read().and_then(|agent| {
                                    Some((agent.program, agent.id?))
                                });
                                (tab, key)
                            })
                            .collect();
                        let wanted: std::collections::BTreeSet<_> = sessions
                            .iter()
                            .filter_map(|(_, key)| *key)
                            .collect();
                        let titles = if wanted.is_empty() {
                            BTreeMap::new()
                        } else {
                            crate::session_catalog::titles(
                                &wanted,
                                cache.as_deref(),
                            )
                        };
                        sessions
                            .into_iter()
                            .map(|(tab, key)| {
                                (
                                    tab,
                                    key.and_then(|key| {
                                        titles.get(&key).cloned()
                                    }),
                                )
                            })
                            .collect::<Vec<_>>()
                    })
                    .await;
                let _ = view.update(cx, |view, cx| {
                    let mut changed = false;
                    for (id, title) in updates {
                        if view.tab(id).is_none()
                            || view.session_titles.get(&id) == title.as_ref()
                        {
                            continue;
                        }
                        changed = true;
                        if let Some(title) = title {
                            view.session_titles.insert(id, title);
                        } else {
                            view.session_titles.remove(&id);
                        }
                    }
                    if changed {
                        cx.notify();
                    }
                });
            }
            executor.timer(Duration::from_secs(12)).await;
        }
    })
    .detach();
}

impl Render for SidebarResize {
    fn render(
        &mut self,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> impl gpui::IntoElement {
        div()
    }
}

#[derive(Clone)]
enum Row {
    OpenProject {
        group: SidebarGroup,
        needs_input: bool,
    },
    Terminal(usize),
    SavedProjects,
    SavedProject(PathBuf),
    SavedBombyx(ProjectKey),
}

impl Row {
    fn owns(&self, target: &Target) -> bool {
        match (self, target) {
            (
                Self::OpenProject { group, .. },
                Target::Row(RowKey::OpenProject(selected)),
            ) => group == selected,
            (
                Self::SavedBombyx(project),
                Target::Row(RowKey::SavedBombyx(selected)),
            ) => project == selected,
            (Self::SavedProjects, Target::Row(RowKey::SavedProjects)) => true,
            (
                Self::SavedProject(root),
                Target::Row(RowKey::SavedProject(selected)),
            )
            | (
                Self::SavedProject(root)
                | Self::OpenProject {
                    group: SidebarGroup::Local(Some(root)),
                    ..
                },
                Target::RemoveProject(selected),
            ) => root == selected,
            (
                Self::Terminal(id),
                Target::Row(RowKey::Terminal(selected))
                | Target::TerminalMenu(selected)
                | Target::CloseTerminal(selected),
            ) => id == selected,
            _ => false,
        }
    }

    fn key(&self) -> RowKey {
        match self {
            Self::OpenProject { group, .. } => {
                RowKey::OpenProject(group.clone())
            }
            Self::Terminal(id) => RowKey::Terminal(*id),
            Self::SavedProjects => RowKey::SavedProjects,
            Self::SavedProject(root) => RowKey::SavedProject(root.clone()),
            Self::SavedBombyx(project) => RowKey::SavedBombyx(project.clone()),
        }
    }

    fn controls(&self, active: Option<usize>) -> Vec<Target> {
        let mut controls = vec![Target::Row(self.key())];
        match self {
            Self::Terminal(id) => {
                if active != Some(*id) {
                    controls.push(Target::TerminalMenu(*id));
                }
                controls.push(Target::CloseTerminal(*id));
            }
            Self::OpenProject {
                group: SidebarGroup::Local(Some(root)),
                ..
            }
            | Self::SavedProject(root) => {
                controls.push(Target::RemoveProject(root.clone()));
            }
            _ => {}
        }
        controls
    }
}

#[derive(Default)]
struct OpenGroup {
    terminals: Vec<usize>,
    needs_input: bool,
}

fn adjacent_terminal_row(
    rows: &[Row],
    anchor: &Target,
    forwards: bool,
) -> Option<(usize, usize)> {
    let index = rows.iter().position(|row| row.owns(anchor))?;
    let rows = rows.iter().enumerate();
    let terminal = |(index, row): (usize, &Row)| match row {
        Row::Terminal(id) => Some((index, *id)),
        _ => None,
    };
    if forwards {
        rows.skip(index + 1).find_map(terminal)
    } else {
        rows.take(index).rev().find_map(terminal)
    }
}

impl TerminalWindow {
    pub(super) fn adjacent_sidebar_terminal(
        &self,
        forwards: bool,
        cx: &gpui::App,
    ) -> Option<(usize, usize)> {
        let id = self.tabs.active_id()?;
        let group = self.tabs.active()?.location.sidebar_group();
        let anchor = if self.sidebar.collapsed.contains(&group) {
            RowKey::OpenProject(group)
        } else {
            RowKey::Terminal(id)
        };
        adjacent_terminal_row(
            &self.sidebar_rows(cx),
            &Target::Row(anchor),
            forwards,
        )
    }

    pub(super) fn select_adjacent_sidebar_terminal(
        &mut self,
        forwards: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((index, id)) = self.adjacent_sidebar_terminal(forwards, cx)
        {
            self.select_tab(id, window, cx);
            self.sidebar_scroll
                .scroll_to_item(index + SIDEBAR_HEADING_ROWS);
        }
    }

    fn sidebar_rows(&self, cx: &gpui::App) -> Vec<Row> {
        let mut groups = BTreeMap::<SidebarGroup, OpenGroup>::new();
        for (id, tab) in self.tabs.entries() {
            let group = groups.entry(tab.location.sidebar_group()).or_default();
            group.terminals.push(*id);
            group.needs_input |=
                tab.view.read(cx).agent_badge() == Some(Badge::NeedsInput);
        }
        let ungrouped = SidebarGroup::Local(None);
        let ungrouped =
            groups.remove(&ungrouped).map(|group| (ungrouped, group));
        let saved = self
            .projects
            .matching("")
            .filter(|root| {
                !groups.contains_key(&SidebarGroup::Local(Some(
                    root.to_path_buf(),
                )))
            })
            .map(|root| Row::SavedProject(root.to_owned()))
            .chain(
                self.bombyx_projects
                    .iter()
                    .flatten()
                    .filter(|project| {
                        !groups.contains_key(&SidebarGroup::Bombyx(
                            (*project).clone(),
                        ))
                    })
                    .cloned()
                    .map(Row::SavedBombyx),
            );
        let mut rows = Vec::new();
        for (key, group) in groups
            .iter()
            .chain(ungrouped.as_ref().map(|(key, group)| (key, group)))
        {
            let expanded = !self.sidebar.collapsed.contains(key);
            rows.push(Row::OpenProject {
                group: key.clone(),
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
                rows.extend(saved);
            }
        }
        rows
    }

    fn activate_sidebar(
        &mut self,
        row: RowKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match row {
            RowKey::OpenProject(group) => {
                if !self.sidebar.collapsed.remove(&group) {
                    self.sidebar.collapsed.insert(group);
                }
            }
            RowKey::Terminal(id) if self.tab(id).is_some() => {
                self.sidebar_selection = None;
                self.select_tab(id, window, cx);
            }
            RowKey::Terminal(_) => {}
            RowKey::SavedProjects => {
                self.sidebar.saved_collapsed = !self.sidebar.saved_collapsed;
            }
            RowKey::SavedProject(root) => {
                self.sidebar_selection = None;
                self.open_saved_project(root, window, cx);
            }
            RowKey::SavedBombyx(project) => {
                self.sidebar_selection = None;
                self.open_sidebar_bombyx(project, window, cx);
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
        let Some(selected) = self.sidebar_selection.clone() else {
            return false;
        };
        if mods.control || mods.alt || mods.platform {
            return false;
        }
        match key {
            "escape" => {
                self.sidebar_selection = None;
                self.focus_active(window, cx);
            }
            "tab" => {
                let active = self.tabs.active_id();
                let controls = SIDEBAR_ACTIONS
                    .into_iter()
                    .map(Target::Toolbar)
                    .chain(std::iter::once(Target::Resize))
                    .chain(
                        self.sidebar_rows(cx)
                            .iter()
                            .flat_map(|row| row.controls(active)),
                    )
                    .collect::<Vec<_>>();
                let index =
                    controls.iter().position(|target| *target == selected);
                let next = match index {
                    Some(index) if mods.shift => {
                        index.checked_sub(1).unwrap_or(controls.len() - 1)
                    }
                    Some(index) => (index + 1) % controls.len(),
                    None => 0,
                };
                self.sidebar_selection = Some(controls[next].clone());
            }
            "up" | "down" | "home" | "end" => {
                let rows = self.sidebar_rows(cx);
                let current = rows.iter().position(|row| row.owns(&selected));
                let last = rows.len().saturating_sub(1);
                let index = match key {
                    "home" => 0,
                    "end" => last,
                    "up" => current.map_or(0, |index| index.saturating_sub(1)),
                    _ => current.map_or(0, |index| (index + 1).min(last)),
                };
                if let Some(row) = rows.get(index) {
                    self.sidebar_selection = Some(Target::Row(row.key()));
                }
            }
            "left" | "right" if selected == Target::Resize => {
                let width = f32::from(self.sidebar_width(window));
                self.resize_sidebar(
                    width + if key == "left" { -16. } else { 16. },
                    window,
                    cx,
                );
            }
            "enter" | "space" if !event.is_held => match selected {
                Target::Toolbar(action) => self.run_action(action, window, cx),
                Target::Row(row) => self.activate_sidebar(row, window, cx),
                Target::TerminalMenu(id) => self.open_placement(id, cx),
                Target::CloseTerminal(id) => self.close_tab(id, window, cx),
                Target::RemoveProject(root) => {
                    self.ask_remove_project(root, cx);
                }
                Target::Resize => {}
            },
            _ => return true,
        }
        self.scroll_sidebar_selection(cx);
        cx.notify();
        true
    }

    pub(super) fn focus_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar.hidden = false;
        let active = self.tabs.active_id();
        let rows = self.sidebar_rows(cx);
        self.sidebar_selection = Some(rows.iter()
            .find(|row| matches!(row, Row::Terminal(id) if Some(*id) == active))
            .or_else(|| rows.first())
            .map_or(Target::Toolbar(Action::NewTerminal), |row| Target::Row(row.key())));
        self.scroll_sidebar_selection(cx);
        cx.notify();
    }

    fn scroll_sidebar_selection(&self, cx: &Context<Self>) {
        if let Some(target) = &self.sidebar_selection
            && let Some(index) = self
                .sidebar_rows(cx)
                .iter()
                .position(|row| row.owns(target))
        {
            self.sidebar_scroll
                .scroll_to_item(index + SIDEBAR_HEADING_ROWS);
        }
    }

    pub(super) fn focus_sidebar_resize(&mut self, cx: &mut Context<Self>) {
        self.sidebar.hidden = false;
        self.sidebar_selection = Some(Target::Resize);
        cx.notify();
    }

    pub(super) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar.hidden = !self.sidebar.hidden;
        self.sidebar_selection = None;
        cx.notify();
    }

    fn sidebar_width(&self, window: &Window) -> gpui::Pixels {
        px(f32::from(self.sidebar.width))
            .max(px(120.))
            .min(Self::sidebar_max_width(window))
    }

    fn sidebar_max_width(window: &Window) -> gpui::Pixels {
        (window.viewport_size().width - px(150.)).clamp(px(120.), px(640.))
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn resize_sidebar(
        &mut self,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let max = f32::from(Self::sidebar_max_width(window));
        let width = width.round().clamp(120., max) as u16;
        if self.sidebar.width != width {
            self.sidebar.width = width;
            cx.notify();
        }
    }

    fn focus_control<T: Styled>(
        &self,
        control: T,
        target: &Target,
        cx: &gpui::App,
    ) -> T {
        let focused = self.sidebar_selection.as_ref() == Some(target);
        control.border_1().border_color(if focused {
            rgb(ui_colors(cx).accent)
        } else {
            rgba(0)
        })
    }

    pub(super) fn render_sidebar(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let colors = ui_colors(cx);
        if self.sidebar.hidden {
            return div()
                .w(px(32.))
                .flex_none()
                .flex()
                .flex_col()
                .bg(rgb(colors.panel))
                .child(
                    settings::action_button(
                        cx,
                        "show-projects",
                        "›",
                        Action::ToggleSidebar,
                    )
                    .on_click(
                        cx.listener(|view, _, _, cx| view.toggle_sidebar(cx)),
                    ),
                );
        }
        let rows = self.sidebar_rows(cx);
        div()
            .relative()
            .w(self.sidebar_width(window))
            .pr(px(6.))
            .min_h_0()
            .flex_none()
            .flex()
            .flex_col()
            .bg(rgb(colors.panel))
            .text_color(rgb(colors.foreground))
            .border_r_1()
            .border_color(rgb(colors.border))
            .child(self.sidebar_header(cx))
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
                        rows.iter().enumerate().map(|(index, row)| {
                            self.sidebar_row(index, row, cx)
                        }),
                    ),
            )
            .child(self.resize_handle(window, cx))
    }

    fn resize_handle(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl gpui::IntoElement {
        let colors = ui_colors(cx);
        let width = self.sidebar_width(window);
        let grip = div()
            .id("resize-project-sidebar")
            .absolute()
            .top_0()
            .bottom_0()
            .right_0()
            .w(px(6.))
            .cursor(CursorStyle::ResizeLeftRight)
            .hover(move |style| style.bg(rgb(colors.accent)))
            .on_drag(SidebarResize::default(), move |drag, _, window, cx| {
                drag.0.set(window.mouse_position().x - width);
                cx.new(|_| SidebarResize::default())
            })
            .on_drag_move(cx.listener(
                |view,
                 event: &gpui::DragMoveEvent<SidebarResize>,
                 window,
                 cx| {
                    let width = event.event.position.x - event.drag(cx).0.get();
                    view.resize_sidebar(f32::from(width), window, cx);
                },
            ));
        super::super::shortcut_tooltip(
            self.focus_control(grip, &Target::Resize, cx),
            "Resize Projects sidebar with Left or Right",
            Action::ResizeSidebar.shortcut(),
        )
    }

    fn ask_remove_project(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        self.remove_project_dialog = Some(RemoveProject {
            root,
            confirm: false,
            error: None,
        });
        cx.notify();
    }

    fn confirm_remove_project(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = &self.remove_project_dialog else {
            return;
        };
        let root = dialog.root.clone();
        let store = self
            .preferences_path
            .as_deref()
            .map(crate::projects::project_store);
        if let Err(error) = self.projects.remove(&root, store.as_deref()) {
            if let Some(dialog) = &mut self.remove_project_dialog {
                dialog.error =
                    Some(format!("Could not remove project: {error}"));
            }
            cx.notify();
            return;
        }
        for tab in self
            .tabs
            .entries_mut()
            .filter(|tab| tab.location.project.as_deref() == Some(&root))
        {
            tab.location.project = None;
            tab.view.update(cx, |terminal, cx| {
                terminal.cancel_settings(cx);
                terminal.project = None;
                terminal.reload_appearance(cx);
            });
        }
        for shell in self.auxiliary.values().filter_map(|pane| pane.shell()) {
            if shell
                .read(cx)
                .project
                .as_ref()
                .is_some_and(|project| project.root == root)
            {
                shell.update(cx, |terminal, cx| {
                    terminal.cancel_settings(cx);
                    terminal.project = None;
                    terminal.reload_appearance(cx);
                });
            }
        }
        self.recent.detach_project(&root);
        self.sidebar
            .collapsed
            .remove(&SidebarGroup::Local(Some(root)));
        if let Err(error) = self.save_workspace(None, cx) {
            if let Some(dialog) = &mut self.remove_project_dialog {
                dialog.error = Some(format!(
                    "Project removed. Could not save the workspace: {error}"
                ));
            }
            cx.notify();
            return;
        }
        self.remove_project_dialog = None;
        if self.sidebar_selection.is_some() {
            self.focus_sidebar(cx);
        }
        cx.notify();
    }

    pub(super) fn handle_remove_project_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = &mut self.remove_project_dialog else {
            return false;
        };
        if !event.is_held {
            match event.keystroke.key.as_str() {
                "enter" | "space" if dialog.confirm => {
                    self.confirm_remove_project(cx);
                }
                "escape" | "enter" | "space" => {
                    self.remove_project_dialog = None;
                }
                "left" => dialog.confirm = false,
                "right" => dialog.confirm = true,
                "tab" => dialog.confirm = !dialog.confirm,
                _ => {}
            }
            cx.notify();
        }
        true
    }

    pub(super) fn render_remove_project(
        &self,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let dialog = self.remove_project_dialog.as_ref()?;
        let colors = ui_colors(cx);
        let choice_color = |selected| {
            rgb(if selected {
                colors.selected
            } else {
                colors.raised
            })
        };
        Some(self.confirmation_dialog(
            cx,
            super::dialogs::Kind::RemoveProject,
            format!("Remove {} from Keybred?", project_name(&dialog.root)),
            "Files and Git worktrees are preserved. Open terminals keep running.",
            dialog.error.as_deref(),
            [
                settings::key_button(cx, "cancel-project-removal", "Cancel", "Esc")
                    .bg(choice_color(!dialog.confirm))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.remove_project_dialog = None;
                        cx.notify();
                    })),
                settings::key_button(cx, "confirm-project-removal", "Remove", "Enter when selected")
                    .bg(choice_color(dialog.confirm))
                    .on_click(cx.listener(|view, _, _, cx| view.confirm_remove_project(cx))),
            ],
        ))
    }

    fn sidebar_header(&self, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .flex_wrap()
            .pl(px(8.))
            .child(div().min_w_0().flex_1().truncate().child("Projects"))
            .children(
                SIDEBAR_ACTIONS
                    .into_iter()
                    .zip(["+", "Layout", "…", "‹"])
                    .enumerate()
                    .map(|(index, (action, label))| {
                        self.focus_control(
                            settings::action_button(
                                cx,
                                ("sidebar-toolbar", index),
                                label,
                                action,
                            )
                            .px_1()
                            .on_click(cx.listener(
                                move |view, _, window, cx| {
                                    view.run_action(action, window, cx);
                                },
                            )),
                            &Target::Toolbar(action),
                            cx,
                        )
                    }),
            )
    }

    fn sidebar_row(&self, index: usize, row: &Row, cx: &Context<Self>) -> Div {
        let colors = ui_colors(cx);
        let active = matches!(row, Row::Terminal(id) if self.tabs.active_id() == Some(*id));
        let key = row.key();
        let selected =
            self.sidebar_selection.as_ref() == Some(&Target::Row(key.clone()));
        let content = match row {
            Row::OpenProject { group, needs_input } => {
                self.open_project_row(group, *needs_input, colors)
            }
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
            Row::SavedBombyx(project) => {
                remote_project_label(project, colors).pl(px(13.))
            }
        };
        let remove = match &key {
            RowKey::OpenProject(SidebarGroup::Local(Some(root)))
            | RowKey::SavedProject(root) => Some(root.clone()),
            _ => None,
        };
        let row = self
            .focus_control(
                div().id(("sidebar-row", index)),
                &Target::Row(key.clone()),
                cx,
            )
            .flex_1()
            .min_w_0()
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
                view.activate_sidebar(key.clone(), window, cx);
            }))
            .child(content);
        div()
            .child(row)
            .children(remove.map(|root| {
                let button = super::super::shortcut_tooltip(
                    settings::button(cx, ("remove-project", index), "−"),
                    "Remove saved project",
                    "Enter when focused",
                );
                self.focus_control(
                    button,
                    &Target::RemoveProject(root.clone()),
                    cx,
                )
                .on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.ask_remove_project(root.clone(), cx);
                    },
                ))
            }))
            .flex()
            .items_center()
    }

    fn open_project_row(
        &self,
        group: &SidebarGroup,
        needs_input: bool,
        colors: super::super::UiColors,
    ) -> Div {
        let collapsed = self.sidebar.collapsed.contains(group);
        let arrow = if collapsed { "▸" } else { "▾" };
        let label = match group {
            SidebarGroup::Local(Some(path)) => div()
                .truncate()
                .text_color(rgb(crate::terminal::readable_text(
                    self.projects.color(path).rgb(),
                    colors.selected,
                )))
                .child(project_name(path).into_owned()),
            SidebarGroup::Local(None) => {
                div().truncate().child("No local project")
            }
            SidebarGroup::Bombyx(project) => {
                remote_project_label(project, colors)
            }
        };
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(div().flex_none().child(arrow))
            .child(label.min_w_0())
            .child(div().flex_1())
            .children(needs_input.then(|| {
                tab_icon(super::icons::NEEDS_INPUT, colors.attention, px(14.))
            }))
    }

    fn terminal_row(&self, id: usize, cx: &Context<Self>) -> Div {
        let colors = ui_colors(cx);
        let Some(tab) = self.tab(id) else {
            return div();
        };
        let name = self.session_titles.get(&id).cloned().unwrap_or_else(|| {
            if let Some(target) = &tab.location.bombyx {
                if !tab.view.read(cx).session.is_bombyx() {
                    return format!(
                        "{} · disconnected",
                        target.program.label()
                    );
                }
                return tab.program.label().into();
            }
            project_name(&tab.location.directory).into_owned()
        });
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
                .children(badge.map(|badge| badge.render(icon_size, colors)))
                .children((self.tabs.active_id() != Some(id)).then(|| {
                    self.focus_control(
                        super::super::shortcut_tooltip(
                            settings::button(cx, ("place-terminal", id), "⋯"),
                            "Place terminal from Projects navigation",
                            "Enter when focused",
                        ),
                        &Target::TerminalMenu(id),
                        cx,
                    )
                    .on_click(cx.listener(
                        move |view, _, _, cx| {
                            view.open_placement(id, cx);
                            cx.stop_propagation();
                        },
                    ))
                }))
                .child(
                    self.focus_control(
                        super::super::shortcut_tooltip(
                            settings::button(cx, ("close-terminal", id), "×"),
                            "End terminal",
                            if self.tabs.active_id() == Some(id) {
                                Action::CloseTerminal.shortcut()
                            } else {
                                "Enter when focused"
                            },
                        ),
                        &Target::CloseTerminal(id),
                        cx,
                    )
                    .on_click(cx.listener(
                        move |view, _, window, cx| {
                            view.close_tab(id, window, cx);
                            cx.stop_propagation();
                        },
                    )),
                ),
        )
    }
}

fn remote_project_label(
    project: &ProjectKey,
    colors: super::super::UiColors,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(tab_icon(
            super::icons::REMOTE_PROJECT,
            colors.accent,
            px(14.),
        ))
        .child(div().min_w_0().truncate().child(project.name.clone()))
        .child(
            div()
                .flex_none()
                .whitespace_nowrap()
                .text_color(rgb(colors.muted))
                .child(format!("({})", project.host)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_navigation_follows_visible_sidebar_rows() {
        let collapsed = SidebarGroup::Local(Some(PathBuf::from("project")));
        let rows = [
            Row::Terminal(7),
            Row::Terminal(2),
            Row::OpenProject {
                group: collapsed.clone(),
                needs_input: false,
            },
            Row::Terminal(5),
            Row::SavedProjects,
            Row::SavedProject(PathBuf::from("saved")),
        ];
        let navigate = |anchor, forwards| {
            adjacent_terminal_row(&rows, &Target::Row(anchor), forwards)
        };
        assert_eq!(navigate(RowKey::Terminal(2), true), Some((3, 5)));
        assert_eq!(navigate(RowKey::Terminal(5), false), Some((1, 2)));
        assert_eq!(navigate(RowKey::Terminal(7), false), None);
        assert_eq!(navigate(RowKey::Terminal(5), true), None);
        assert_eq!(
            navigate(RowKey::OpenProject(collapsed), true),
            Some((3, 5))
        );
    }
}
