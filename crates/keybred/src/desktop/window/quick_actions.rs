//! Search and run actions from a keyboard-first overlay.

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Div, FocusHandle, InteractiveElement, KeyDownEvent, ParentElement,
    ScrollHandle, StatefulInteractiveElement, Styled, Window, div, rgb,
};

use super::{Action, Tab, TerminalWindow, settings, ui_colors};
use crate::session::TabProgram;
use crate::workspace::AuxiliaryPane;

#[derive(Debug, PartialEq, Eq)]
enum Reconnect {
    Bombyx,
    Codex,
}

fn reconnect_target(
    remote: bool,
    running: bool,
    standalone: bool,
) -> Option<Reconnect> {
    match (remote, running, standalone) {
        (true, false, _) => Some(Reconnect::Bombyx),
        (false, _, true) => Some(Reconnect::Codex),
        _ => None,
    }
}

#[test]
fn shared_reconnect_only_targets_the_applicable_backend() {
    assert_eq!(
        reconnect_target(true, false, false),
        Some(Reconnect::Bombyx)
    );
    assert_eq!(reconnect_target(false, true, true), Some(Reconnect::Codex));
    assert_eq!(reconnect_target(true, true, true), None);
    assert_eq!(reconnect_target(false, true, false), None);
    assert_eq!(reconnect_target(false, false, true), Some(Reconnect::Codex));
}

pub(super) struct QuickActions {
    focus: FocusHandle,
    previous: Option<FocusHandle>,
    previous_terminal: Option<usize>,
    scroll: ScrollHandle,
    query: String,
    selected: usize,
    replace_query: bool,
}

impl QuickActions {
    fn edit(&mut self, text: Option<&str>) {
        if std::mem::take(&mut self.replace_query) {
            self.query.clear();
        } else if text.is_none() {
            self.query.pop();
        }
        if let Some(text) = text {
            self.query
                .extend(text.chars().filter(|ch| !ch.is_control()));
        }
        self.selected = 0;
        self.scroll.scroll_to_item(0);
    }
}

impl TerminalWindow {
    pub(super) fn open_quick_actions(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = window.focused(cx);
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        self.quick_actions = Some(QuickActions {
            focus,
            previous,
            previous_terminal: self.tabs.active_id(),
            scroll: ScrollHandle::new(),
            query: String::new(),
            selected: 0,
            replace_query: false,
        });
        cx.notify();
    }

    fn close_quick_actions(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(previous) = self
            .quick_actions
            .take()
            .filter(|dialog| dialog.previous_terminal == self.tabs.active_id())
            .and_then(|dialog| dialog.previous)
        {
            previous.focus(window, cx);
        } else {
            self.focus_active(window, cx);
        }
        cx.notify();
    }

    pub(super) fn action_available(
        &self,
        action: Action,
        cx: &gpui::App,
    ) -> bool {
        let active = self.tabs.active();
        match action {
            Action::NewAgentSession => {
                active.is_some_and(|tab| tab.program != TabProgram::Shell)
            }
            Action::ReconnectTerminal => self.active_reconnect(cx).is_some(),
            Action::ProjectSettings => active.is_some_and(|tab| {
                tab.location.project.is_some()
                    && tab.view.read(cx).model.borrow().copy_mode().is_none()
            }),
            Action::Transcript
            | Action::AuxiliaryShell
            | Action::RestartAgent => active
                .filter(|tab| tab.location.bombyx.is_none())
                .and_then(Tab::agent_program)
                .is_some(),
            Action::ToggleStreamFollow => self
                .tabs
                .active_id()
                .and_then(|id| self.open_transcript(id))
                .is_some(),
            Action::ResizeAuxiliary | Action::RotateAuxiliary => self
                .tabs
                .active_id()
                .and_then(|id| self.auxiliary.get(&id))
                .is_some_and(super::Auxiliary::is_visible),
            Action::PreviousOpenTerminal => self.tabs.active_id()
                .and_then(|id| self.recent.previous_open(id)).is_some(),
            Action::NextAgentAttention => self.tabs.entries().iter().any(|(id, tab)| {
                Some(*id) != self.tabs.active_id() && tab.view.read(cx)
                    .activity.as_ref().and_then(crate::agent_activity::AgentActivity::ready_since).is_some()
            }),
            Action::NextSidebarTerminal | Action::PreviousSidebarTerminal => {
                self.adjacent_sidebar_terminal(
                    action == Action::NextSidebarTerminal,
                    cx,
                )
                .is_some()
            }
            Action::HidePane => self.tabs.entries().len() > 1,
            Action::CopyGitBranch => self.git_branch().is_some(),
            Action::CheckForUpdates => self.updates.is_some(),
            Action::CopySelection => active.is_some_and(|tab| {
                tab.view.read(cx).copy_selection_available()
            }),
            Action::Settings | Action::LargerText | Action::CopyMode | Action::Paste => active
                .is_some_and(|tab| {
                    let terminal = tab.view.read(cx);
                    terminal.model.borrow().copy_mode().is_none()
                        && (action == Action::Settings
                            || terminal.settings.is_none())
                }),
            Action::CloseTerminal => active.is_some(),
            _ => true,
        }
    }

    fn active_reconnect(&self, cx: &gpui::App) -> Option<Reconnect> {
        let tab = self.tabs.active()?;
        let session = &tab.view.read(cx).session;
        reconnect_target(
            tab.location.bombyx.is_some(),
            session.is_running(),
            session.is_standalone_codex(),
        )
    }

    fn matching_actions(
        &self,
        dialog: &QuickActions,
        cx: &gpui::App,
    ) -> Vec<Action> {
        Action::SEARCHABLE
            .iter()
            .copied()
            .filter(|action| {
                action.matches_query(&dialog.query)
                    && self.action_available(*action, cx)
            })
            .collect()
    }

    fn choose_action(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_quick_actions(window, cx);
        if self.action_available(action, cx) {
            self.run_action(action, window, cx);
        }
    }

    pub(super) fn run_action(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dialog_resize_focus = None;
        match action {
            Action::QuickActions => self.open_quick_actions(window, cx),
            Action::KeyboardShortcuts => self.open_cheatsheet(window, cx),
            Action::NewTerminal => self.open_project_picker(window, cx),
            Action::NewAgentSession => self.open_another_agent(window, cx),
            Action::RestartAgent => self.restart_agent(false, window, cx),
            Action::ReconnectTerminal => match self.active_reconnect(cx) {
                Some(Reconnect::Bombyx) => self.reconnect_bombyx(window, cx),
                Some(Reconnect::Codex) => self.restart_agent(true, window, cx),
                None => {}
            },
            Action::RecentTerminals => self.open_recent(cx),
            Action::RecentSessions => self.open_session_picker(cx),
            Action::PreviousOpenTerminal => {
                if let Some(id) = self
                    .tabs
                    .active_id()
                    .and_then(|id| self.recent.previous_open(id))
                {
                    self.select_tab(id, window, cx);
                }
            }
            Action::NextAgentAttention => self.select_next_agent(window, cx),
            Action::NextSidebarTerminal | Action::PreviousSidebarTerminal => {
                self.select_adjacent_sidebar_terminal(
                    action == Action::NextSidebarTerminal,
                    window,
                    cx,
                );
            }
            Action::CloseTerminal => {
                if let Some(id) = self.tabs.active_id() {
                    self.close_tab(id, window, cx);
                }
            }
            Action::Settings
            | Action::ProjectSettings
            | Action::LargerText
            | Action::CopyMode
            | Action::CopySelection
            | Action::Paste => {
                self.run_terminal_action(action, window, cx);
            }
            Action::ToggleSidebar => self.toggle_sidebar(cx),
            Action::FocusSidebar => self.focus_sidebar(cx),
            Action::ResizeSidebar => self.focus_sidebar_resize(cx),
            Action::Layout => self.open_layout_menu(cx),
            Action::HidePane => {
                if let Some(id) = self.tabs.active_id() {
                    self.hide_pane(id, window, cx);
                }
            }
            Action::Transcript | Action::AuxiliaryShell => {
                if let Some(id) = self.tabs.active_id() {
                    let pane = if action == Action::Transcript {
                        AuxiliaryPane::Transcript
                    } else {
                        AuxiliaryPane::Shell
                    };
                    self.toggle_auxiliary(id, pane, window, cx);
                }
            }
            Action::ToggleStreamFollow => {
                if let Some(stream) = self
                    .tabs
                    .active_id()
                    .and_then(|id| self.open_transcript(id))
                {
                    stream.toggle_follow(cx);
                }
            }
            Action::ResizeAuxiliary => {
                if let Some(id) = self.tabs.active_id() {
                    self.focus_auxiliary_divider(id, window, cx);
                }
            }
            Action::RotateAuxiliary => {
                if let Some(id) = self.tabs.active_id() {
                    self.rotate_auxiliary(id, cx);
                }
            }
            Action::CopyGitBranch => {
                if let Some(branch) = self.git_branch() {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                        branch.to_owned(),
                    ));
                }
            }
            Action::CheckForUpdates => self.check_updates(true, cx),
            Action::Quit => self.open_quit(cx),
        }
    }

    fn select_next_agent(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(active) = self.tabs.active_id() else {
            return;
        };
        let pending = self
            .tabs
            .entries()
            .iter()
            .filter_map(|(id, tab)| {
                Some((*id, tab.view.read(cx).activity.as_ref()?.ready_since()?))
            })
            .collect::<Vec<_>>();
        if let Some(id) = self.attention_pass.next(active, &pending) {
            self.select_tab(id, window, cx);
        }
    }

    fn run_terminal_action(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sidebar_selection = None;
        let auxiliary = matches!(
            action,
            Action::LargerText
                | Action::CopyMode
                | Action::CopySelection
                | Action::Paste
        )
        .then(|| self.focused_auxiliary_shell(window, cx))
        .flatten();
        if auxiliary.is_none() {
            self.focus_active(window, cx);
        }
        if let Some(terminal) = auxiliary.as_ref().or_else(|| self.active()) {
            terminal.update(cx, |terminal, cx| match action {
                Action::LargerText => terminal.toggle_larger_text(cx),
                Action::CopyMode => terminal.start_copy_action(cx),
                Action::CopySelection => terminal.copy_selection(cx),
                Action::Paste => terminal.paste_clipboard(cx),
                _ => terminal.toggle_appearance_settings(
                    action == Action::ProjectSettings,
                    cx,
                ),
            });
        }
    }

    pub(super) fn quick_actions_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = &self.quick_actions else {
            return;
        };
        let stroke = &event.keystroke;
        let actions = self.matching_actions(dialog, cx);
        let dialog = self.quick_actions.as_mut().expect("dialog still open");
        let key = stroke.key.as_str();
        if Action::QuickActions.matches(stroke) && !event.is_held
            || key == "escape"
        {
            self.close_quick_actions(window, cx);
            return;
        }
        let mods = &stroke.modifiers;
        if mods.control && !mods.alt && !mods.shift {
            match key {
                "a" => dialog.replace_query = true,
                "v" => {
                    if let Some(text) =
                        cx.read_from_clipboard().and_then(|item| item.text())
                    {
                        dialog.edit(Some(&text));
                    }
                }
                _ => {}
            }
        } else if !mods.control && !mods.alt && !mods.platform {
            let last = actions.len().saturating_sub(1);
            match key {
                "enter" if !event.is_held => {
                    if let Some(action) =
                        actions.get(dialog.selected.min(last)).copied()
                    {
                        self.choose_action(action, window, cx);
                    }
                    return;
                }
                "up" => {
                    dialog.selected =
                        dialog.selected.saturating_sub(1).min(last);
                }
                "down" => dialog.selected = (dialog.selected + 1).min(last),
                "home" => dialog.selected = 0,
                "end" => dialog.selected = last,
                "backspace" => dialog.edit(None),
                _ => {
                    if let Some(text) = stroke.key_char.as_deref() {
                        dialog.edit(Some(text));
                    }
                }
            }
        }
        dialog.scroll.scroll_to_item(dialog.selected);
        cx.notify();
    }

    pub(super) fn render_quick_actions(
        &self,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let dialog = self.quick_actions.as_ref()?;
        let colors = ui_colors(cx);
        let actions = self.matching_actions(dialog, cx);
        let selected = dialog.selected.min(actions.len().saturating_sub(1));
        let body = div()
            .flex_1()
            .flex()
            .flex_col()
            .min_h_0()
            .gap_2()
            .p_4()
            .child(
                div()
                    .bg(rgb(colors.background))
                    .rounded_md()
                    .p_2()
                    .when(dialog.query.is_empty(), |div| {
                        div.text_color(rgb(colors.muted))
                    })
                    .when(dialog.replace_query, |div| {
                        div.bg(rgb(colors.selected))
                    })
                    .child(if dialog.query.is_empty() {
                        "Search actions".into()
                    } else {
                        dialog.query.clone()
                    }),
            )
            .child(Self::render_action_results(dialog, actions, selected, cx))
            .child(
                div()
                    .text_color(rgb(colors.muted))
                    .child("↑ ↓ Select · Enter Run · Esc Close"),
            );
        Some(
            self.dialog(
                super::dialogs::Kind::QuickActions,
                "Quick Actions",
                body,
                cx,
            )
            .track_focus(&dialog.focus),
        )
    }

    fn render_action_results(
        dialog: &QuickActions,
        actions: Vec<Action>,
        selected: usize,
        cx: &Context<Self>,
    ) -> impl gpui::IntoElement {
        let colors = ui_colors(cx);
        div()
            .id("quick-action-results")
            .flex()
            .flex_col()
            .gap_1()
            .min_h_0()
            .flex_1()
            .overflow_y_scroll()
            .track_scroll(&dialog.scroll)
            .when(actions.is_empty(), |div| div.child("No matching actions"))
            .children(actions.into_iter().enumerate().map(|(index, action)| {
                settings::action_button(
                    cx,
                    ("quick-action", index),
                    div()
                        .flex()
                        .justify_between()
                        .gap_3()
                        .child(div().min_w_0().child(action.title()))
                        .child(
                            div()
                                .flex_none()
                                .text_color(rgb(colors.muted))
                                .child(action.shortcut()),
                        ),
                    action,
                )
                .w_full()
                .when(selected == index, |button| {
                    button.bg(rgb(colors.selected))
                })
                .on_click(cx.listener(
                    move |view, _, window, cx| {
                        view.choose_action(action, window, cx);
                    },
                ))
            }))
    }
}
