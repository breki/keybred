//! Dialog sizes and keyboard routing for the workspace overlays.

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Div, InteractiveElement, IntoElement, KeyDownEvent, Pixels,
    SharedString, Size, Window, px, size,
};

use super::super::dialog::{DialogSize, Frame, Resize};
use super::TerminalWindow;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kind {
    OpenTab,
    Recent,
    Sessions,
    Quit,
    Layout,
    QuickActions,
    KeyboardShortcuts,
    RemoveProject,
    AgentLaunch,
    ImagePreview,
    Update,
}

impl Kind {
    pub(super) fn default_size(self) -> Size<Pixels> {
        let (width, height) = match self {
            Self::OpenTab => (640., 500.),
            Self::Recent => (760., 560.),
            Self::Sessions => (660., 520.),
            Self::Quit | Self::RemoveProject | Self::AgentLaunch => {
                (460., 264.)
            }
            Self::Layout => (360., 280.),
            Self::QuickActions => (580., 440.),
            Self::KeyboardShortcuts => (760., 550.),
            Self::ImagePreview => (800., 620.),
            Self::Update => (620., 470.),
        };
        size(px(width), px(height))
    }
}

impl TerminalWindow {
    fn open_dialogs(&self) -> impl DoubleEndedIterator<Item = Kind> {
        [
            (self.image_preview.is_some(), Kind::ImagePreview),
            (self.agent_launch.is_some(), Kind::AgentLaunch),
            (self.remove_project_dialog.is_some(), Kind::RemoveProject),
            (self.cheatsheet.is_some(), Kind::KeyboardShortcuts),
            (self.quick_actions.is_some(), Kind::QuickActions),
            (self.pane_menu.is_some(), Kind::Layout),
            (self.session_picker.is_some(), Kind::Sessions),
            (self.recent_dialog.is_some(), Kind::Recent),
            (self.quit_dialog.is_some(), Kind::Quit),
            (self.project_picker.is_some(), Kind::OpenTab),
            (self.has_update_dialog(), Kind::Update),
        ]
        .into_iter()
        .filter_map(|(open, kind)| open.then_some(kind))
    }

    fn active_dialog(&self) -> Option<Kind> {
        self.open_dialogs().next()
    }

    pub(super) fn render_dialogs<'a>(
        &'a self,
        window: &'a Window,
        cx: &'a Context<Self>,
    ) -> impl Iterator<Item = Div> + 'a {
        self.open_dialogs()
            .rev()
            .filter_map(move |kind| match kind {
                Kind::ImagePreview => self.render_image_preview(cx),
                Kind::AgentLaunch => self.render_agent_launch(cx),
                Kind::RemoveProject => self.render_remove_project(cx),
                Kind::QuickActions => self.render_quick_actions(cx),
                Kind::KeyboardShortcuts => self.render_cheatsheet(cx),
                Kind::Layout => self.render_pane_menu(cx),
                Kind::Sessions => self.render_session_picker(cx),
                Kind::Recent => self.render_recent(cx),
                Kind::Quit => self.render_quit_dialog(cx),
                Kind::OpenTab => self.render_project_picker(window, cx),
                Kind::Update => self.render_update_dialog(cx),
            })
    }

    pub(super) fn handle_dialog_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let current = self.active_dialog();
        if self.dialog_resize_focus != current {
            self.dialog_resize_focus = None;
        }
        if let (Some(kind), Some(action)) =
            (current, DialogSize::key(&event.keystroke))
        {
            if !event.is_held || !matches!(action, Resize::Toggle) {
                self.resize_dialog(kind, action, window.viewport_size(), cx);
            }
            return true;
        }
        if let Some(kind) = current
            && self.dialog_grip_key(kind, event, window, cx)
        {
            return true;
        }
        if matches!(current, None | Some(Kind::OpenTab))
            && self.shell_directory.is_some()
            && super::Action::Quit.matches(&event.keystroke)
        {
            if !event.is_held {
                self.open_quit(cx);
            }
            return true;
        }
        match current {
            Some(Kind::ImagePreview) => {
                self.image_preview_key(event, window, cx);
            }
            Some(Kind::AgentLaunch) => {
                return self.agent_launch_key(event, window, cx);
            }
            Some(Kind::RemoveProject) => {
                return self.handle_remove_project_key(event, cx);
            }
            Some(Kind::Quit) => return self.handle_quit_key(event, window, cx),
            Some(Kind::QuickActions) => {
                self.quick_actions_key(event, window, cx);
            }
            Some(Kind::KeyboardShortcuts) => {
                self.cheatsheet_key(event, window, cx);
            }
            Some(Kind::Layout) => self.pane_menu_key(event, window, cx),
            Some(Kind::Sessions) => self.session_picker_key(event, window, cx),
            Some(Kind::Recent) => self.recent_key(event, window, cx),
            Some(Kind::OpenTab) => {
                self.project_picker_key(
                    &event.keystroke,
                    event.is_held,
                    window,
                    cx,
                );
            }
            Some(Kind::Update) => self.update_key(event, window, cx),
            None => return false,
        }
        true
    }

    fn dialog_grip_key(
        &mut self,
        kind: Kind,
        event: &KeyDownEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if matches!(kind, Kind::Recent | Kind::OpenTab) {
            return false;
        }
        let stroke = &event.keystroke;
        let mods = &stroke.modifiers;
        if mods.control || mods.alt || mods.platform || mods.function {
            return false;
        }
        let key = stroke.key.as_str();
        if self.dialog_resize_focus == Some(kind) {
            if matches!(key, "tab" | "escape") && !event.is_held {
                self.dialog_resize_focus = None;
                if key == "tab" {
                    self.select_dialog_edge(kind, mods.shift);
                }
                cx.notify();
                return true;
            }
            if let Some(action) = DialogSize::arrow(key) {
                self.resize_dialog(kind, action, window.viewport_size(), cx);
            }
            return true;
        }
        if key == "tab" && self.dialog_tab_edge(kind, mods.shift) {
            if !event.is_held {
                self.dialog_resize_focus = Some(kind);
                cx.notify();
            }
            return true;
        }
        false
    }

    fn confirmation_selection(&mut self, kind: Kind) -> Option<&mut bool> {
        match kind {
            Kind::Quit => self
                .quit_dialog
                .as_mut()
                .map(|dialog| &mut dialog.quit_selected),
            Kind::RemoveProject => self
                .remove_project_dialog
                .as_mut()
                .map(|dialog| &mut dialog.confirm),
            Kind::AgentLaunch => match &mut self.agent_launch {
                Some(super::agent_launch::AgentLaunch::Approval {
                    shell_selected,
                    ..
                }) => Some(shell_selected),
                _ => None,
            },
            _ => None,
        }
    }

    fn dialog_tab_edge(&mut self, kind: Kind, backwards: bool) -> bool {
        match kind {
            Kind::Layout => self.pane_menu.as_ref().is_none_or(|menu| {
                menu.selected
                    == if backwards {
                        0
                    } else {
                        super::panes::LAST_MENU_OPTION
                    }
            }),
            Kind::Update => self.update_tab_edge(backwards),
            _ => self
                .confirmation_selection(kind)
                .is_none_or(|selected| *selected != backwards),
        }
    }

    fn select_dialog_edge(&mut self, kind: Kind, last: bool) {
        match kind {
            Kind::Layout => {
                if let Some(menu) = &mut self.pane_menu {
                    menu.selected = if last {
                        super::panes::LAST_MENU_OPTION
                    } else {
                        0
                    };
                }
            }
            Kind::Update => self.select_update_edge(last),
            _ => {
                if let Some(selected) = self.confirmation_selection(kind) {
                    *selected = last;
                }
            }
        }
    }

    pub(super) fn dialog_state(&self, kind: Kind) -> DialogSize {
        self.dialog_sizes.get(&kind).copied().unwrap_or_default()
    }

    pub(super) fn resize_dialog(
        &mut self,
        kind: Kind,
        action: Resize,
        viewport: Size<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.dialog_sizes.entry(kind).or_default().apply(
            action,
            kind.default_size(),
            viewport,
        );
        cx.notify();
    }

    pub(super) fn dialog(
        &self,
        kind: Kind,
        title: impl Into<SharedString>,
        body: impl IntoElement,
        cx: &Context<Self>,
    ) -> Div {
        self.dialog_with_header(kind, title, body, None, cx)
    }

    pub(super) fn dialog_with_header(
        &self,
        kind: Kind,
        title: impl Into<SharedString>,
        body: impl IntoElement,
        header_actions: Option<Div>,
        cx: &Context<Self>,
    ) -> Div {
        let focus = self
            .project_picker
            .as_ref()
            .filter(|_| kind == Kind::OpenTab);
        let text_size = self.interface_style(cx).pixels();
        Frame {
            target: kind,
            title: title.into(),
            header_actions,
            state: self.dialog_state(kind),
            default: kind.default_size(),
            text_size,
            grip_focused: self.dialog_resize_focus == Some(kind)
                || focus.is_some_and(
                    super::project_picker::ProjectPicker::resize_focused,
                ),
        }
        .render(body, cx, |view, kind, action, viewport, cx| {
            if view.active_dialog() != Some(kind) {
                return;
            }
            if kind == Kind::OpenTab
                && let Some(picker) = &mut view.project_picker
                && action.is_none()
            {
                picker.focus_resize();
                cx.notify();
            }
            if action.is_none() && !matches!(kind, Kind::OpenTab | Kind::Recent)
            {
                view.dialog_resize_focus = Some(kind);
                cx.notify();
            }
            if let Some(action) = action {
                view.resize_dialog(kind, action, viewport, cx);
            }
        })
        .when_some(focus, |overlay, picker| overlay.track_focus(picker.focus()))
    }
}
