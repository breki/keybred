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

mod rows;
mod titles;

pub(super) use titles::watch_session_titles;

const SIDEBAR_HEADING_ROWS: usize = 1;
const SIDEBAR_ACTIONS: [Action; 5] = [
    Action::NewTerminal,
    Action::Layout,
    Action::QuickActions,
    Action::KeyboardShortcuts,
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
    pub(super) confirm: bool,
    error: Option<String>,
}

#[derive(Default)]
struct SidebarResize(Cell<gpui::Pixels>);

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
        use super::confirmation::ConfirmationKey;
        let Some(dialog) = &mut self.remove_project_dialog else {
            return false;
        };
        match ConfirmationKey::from_event(event, dialog.confirm) {
            Some(ConfirmationKey::Confirm) => self.confirm_remove_project(cx),
            Some(ConfirmationKey::Cancel) => self.remove_project_dialog = None,
            Some(ConfirmationKey::Select(selected)) => {
                dialog.confirm = selected;
            }
            None => return true,
        }
        cx.notify();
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
