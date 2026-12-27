//! Session-local transcript and shell panes.

use std::{collections::BTreeMap, path::PathBuf};

use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Context, CursorStyle, Div, Entity, FocusHandle,
    InteractiveElement, IntoElement, Keystroke, MouseButton, ParentElement,
    Render, StatefulInteractiveElement, Styled, Window, div, px, relative, rgb,
};

use crate::pane_layout::Axis;
use crate::session::{Session, TabLaunch, TabProgram};
use crate::workspace::{AuxiliaryPane, AuxiliaryState};

use super::{
    Action, TerminalRole, TerminalView, TerminalWindow, live_view::LiveView,
    settings, ui_colors,
};

struct ShellPane {
    terminal: Entity<TerminalView>,
    directory: PathBuf,
}

pub(super) struct Auxiliary {
    axis: Axis,
    proportion: u8,
    visible: Option<AuxiliaryPane>,
    transcript: Option<LiveView>,
    shell: Option<ShellPane>,
    divider: FocusHandle,
    error: Option<String>,
}

impl Auxiliary {
    fn new(axis: Axis, cx: &Context<TerminalWindow>) -> Self {
        Self {
            axis,
            proportion: AuxiliaryState::DEFAULT_PROPORTION,
            visible: None,
            transcript: None,
            shell: None,
            divider: cx.focus_handle(),
            error: None,
        }
    }

    pub(super) fn replace_agent_view(
        &self,
        terminal: Entity<TerminalView>,
        cx: &mut App,
    ) {
        if let Some(transcript) = &self.transcript {
            transcript.replace_terminal(terminal, cx);
        }
    }

    pub(super) fn snapshot(&self, cx: &App) -> AuxiliaryState {
        AuxiliaryState {
            axis: self.axis,
            proportion: self.proportion,
            visible: self.visible,
            transcript: self.transcript.is_some(),
            shell_directory: self.shell.as_ref().map(|shell| {
                shell
                    .terminal
                    .read(cx)
                    .session
                    .working_directory()
                    .unwrap_or_else(|| shell.directory.clone())
            }),
            focused: false,
        }
    }

    fn focus(&self, cx: &App) -> Option<FocusHandle> {
        match self.visible? {
            AuxiliaryPane::Transcript => {
                self.transcript.as_ref().map(|view| view.focus(cx))
            }
            AuxiliaryPane::Shell => {
                self.shell().map(|shell| shell.read(cx).focus.clone())
            }
        }
    }

    pub(super) fn shell(&self) -> Option<&Entity<TerminalView>> {
        self.shell.as_ref().map(|shell| &shell.terminal)
    }

    pub(super) fn is_visible(&self) -> bool {
        self.visible.is_some()
    }

    pub(super) fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus(cx).is_some_and(|focus| focus.is_focused(window))
    }
}

struct DividerDrag(usize);

#[derive(Debug, PartialEq, Eq)]
enum PaneFocusTarget {
    Terminal,
    Auxiliary,
}

fn auxiliary_focus_target(
    axis: Axis,
    stroke: &Keystroke,
) -> Option<PaneFocusTarget> {
    let m = &stroke.modifiers;
    if !m.alt || m.control || m.shift || m.platform || m.function {
        return None;
    }
    match (axis, stroke.key.as_str()) {
        (Axis::Horizontal, "left") | (Axis::Vertical, "up") => {
            Some(PaneFocusTarget::Terminal)
        }
        (Axis::Horizontal, "right") | (Axis::Vertical, "down") => {
            Some(PaneFocusTarget::Auxiliary)
        }
        _ => None,
    }
}

#[test]
fn arrows_follow_the_auxiliary_split_without_taking_sidebar_shortcuts() {
    for (axis, key, expected) in [
        (
            Axis::Horizontal,
            "alt-left",
            Some(PaneFocusTarget::Terminal),
        ),
        (
            Axis::Horizontal,
            "alt-right",
            Some(PaneFocusTarget::Auxiliary),
        ),
        (Axis::Vertical, "alt-up", Some(PaneFocusTarget::Terminal)),
        (Axis::Vertical, "alt-down", Some(PaneFocusTarget::Auxiliary)),
        (Axis::Vertical, "ctrl-alt-up", None),
        (Axis::Vertical, "ctrl-alt-down", None),
        (Axis::Horizontal, "ctrl-alt-down", None),
        (Axis::Vertical, "alt-right", None),
        (Axis::Horizontal, "alt-up", None),
        (Axis::Horizontal, "shift-alt-right", None),
        (Axis::Horizontal, "ctrl-shift-left", None),
        (Axis::Horizontal, "ctrl-shift-right", None),
        (Axis::Vertical, "ctrl-shift-up", None),
        (Axis::Vertical, "ctrl-shift-down", None),
    ] {
        assert_eq!(
            auxiliary_focus_target(axis, &Keystroke::parse(key).unwrap()),
            expected
        );
    }
}

impl Render for DividerDrag {
    fn render(
        &mut self,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
    }
}

impl TerminalWindow {
    pub(super) fn focused_auxiliary_shell(
        &self,
        window: &Window,
        cx: &App,
    ) -> Option<Entity<TerminalView>> {
        let auxiliary = self.auxiliary.get(&self.tabs.active_id()?)?;
        auxiliary
            .shell()
            .filter(|shell| {
                auxiliary.visible == Some(AuxiliaryPane::Shell)
                    && shell.read(cx).focus.is_focused(window)
            })
            .cloned()
    }

    pub(super) fn restore_auxiliary(
        &mut self,
        states: BTreeMap<usize, AuxiliaryState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for (id, saved) in states {
            let Some((tab, program)) = self
                .tab(id)
                .filter(|tab| tab.location.bombyx.is_none())
                .and_then(|tab| {
                    tab.agent_program().map(|program| (tab, program))
                })
            else {
                continue;
            };
            let mut auxiliary = Auxiliary::new(saved.axis, cx);
            auxiliary.proportion = saved.proportion.clamp(
                AuxiliaryState::MIN_PROPORTION,
                AuxiliaryState::MAX_PROPORTION,
            );
            if saved.transcript
                || saved.visible == Some(AuxiliaryPane::Transcript)
            {
                auxiliary.transcript =
                    Some(LiveView::new(id, program, tab, cx));
            }
            self.auxiliary.insert(id, auxiliary);
            if let Some(directory) = saved.shell_directory {
                self.open_auxiliary_shell(id, Some(directory), window, cx);
            }
            if let Some(auxiliary) = self.auxiliary.get_mut(&id) {
                auxiliary.visible = match saved.visible {
                    Some(AuxiliaryPane::Shell) if auxiliary.shell.is_none() => {
                        None
                    }
                    other => other,
                };
                if saved.focused
                    && self.tabs.active_id() == Some(id)
                    && let Some(focus) = auxiliary.focus(cx)
                {
                    focus.focus(window, cx);
                }
            }
        }
    }

    pub(super) fn open_transcript(&self, id: usize) -> Option<&LiveView> {
        let auxiliary = self.auxiliary.get(&id)?;
        if auxiliary.visible == Some(AuxiliaryPane::Transcript) {
            auxiliary.transcript.as_ref()
        } else {
            None
        }
    }

    fn open_auxiliary_shell(
        &mut self,
        id: usize,
        saved_directory: Option<PathBuf>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tab(id) else { return };
        let mut location = tab.location.clone();
        location.agent = None;
        if let Some(directory) =
            saved_directory.filter(|path| path.is_absolute() && path.is_dir())
        {
            location.directory = directory;
        }
        let directory = location.directory.clone();
        match Session::start_tab(TabLaunch::New(TabProgram::Shell), &directory)
        {
            Ok(shell) => {
                let terminal = Self::make_tab(
                    shell,
                    location,
                    (&self.appearance, &self.interface),
                    None,
                    self.preferences_path.as_deref(),
                    &self.projects,
                    cx,
                )
                .view;
                Self::observe(
                    id,
                    &terminal,
                    TerminalRole::AuxiliaryShell,
                    window,
                    cx,
                );
                if let Some(auxiliary) = self.auxiliary.get_mut(&id) {
                    auxiliary.shell = Some(ShellPane {
                        terminal,
                        directory,
                    });
                    auxiliary.error = None;
                }
            }
            Err(error) => {
                if let Some(auxiliary) = self.auxiliary.get_mut(&id) {
                    auxiliary.error =
                        Some(format!("Could not open session shell: {error}"));
                }
            }
        }
    }

    pub(super) fn close_auxiliary_shell(
        &mut self,
        id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(auxiliary) = self.auxiliary.get_mut(&id) {
            auxiliary.shell = None;
            if auxiliary.visible == Some(AuxiliaryPane::Shell) {
                auxiliary.visible = None;
                if self.tabs.active_id() == Some(id) {
                    self.focus_active(window, cx);
                }
            }
            cx.notify();
        }
    }

    pub(super) fn release_auxiliary(&mut self, id: usize, cx: &mut App) {
        if let Some(auxiliary) = self.auxiliary.remove(&id)
            && let Some(view) = auxiliary.transcript
        {
            view.release_images(cx);
        }
    }

    pub(super) fn toggle_auxiliary(
        &mut self,
        id: usize,
        pane: AuxiliaryPane,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((tab, program)) = self
            .tab(id)
            .filter(|tab| tab.location.bombyx.is_none())
            .and_then(|tab| tab.agent_program().map(|program| (tab, program)))
        else {
            return;
        };
        let auxiliary = self.auxiliary.get(&id);
        if auxiliary.is_some_and(|view| view.visible == Some(pane)) {
            if let Some(view) = self.auxiliary.get_mut(&id) {
                view.visible = None;
            }
            if self.tabs.active_id() == Some(id) {
                self.focus_active(window, cx);
            }
            cx.notify();
            return;
        }
        let transcript = (pane == AuxiliaryPane::Transcript
            && auxiliary.is_none_or(|view| view.transcript.is_none()))
        .then(|| LiveView::new(id, program, tab, cx));
        let auxiliary = self
            .auxiliary
            .entry(id)
            .or_insert_with(|| Auxiliary::new(Axis::Horizontal, cx));
        if let Some(transcript) = transcript {
            auxiliary.transcript = Some(transcript);
        }
        if pane == AuxiliaryPane::Shell && auxiliary.shell.is_none() {
            self.open_auxiliary_shell(id, None, window, cx);
        }
        let auxiliary = self
            .auxiliary
            .get_mut(&id)
            .expect("auxiliary entry just created");
        if pane == AuxiliaryPane::Shell && auxiliary.shell.is_none() {
            cx.notify();
            return;
        }
        auxiliary.visible = Some(pane);
        let focus = auxiliary.focus(cx);
        self.select_tab(id, window, cx);
        if let Some(focus) = focus {
            focus.focus(window, cx);
        }
    }

    pub(super) fn rotate_auxiliary(
        &mut self,
        id: usize,
        cx: &mut Context<Self>,
    ) {
        if let Some(auxiliary) = self.auxiliary.get_mut(&id) {
            auxiliary.axis = match auxiliary.axis {
                Axis::Horizontal => Axis::Vertical,
                Axis::Vertical => Axis::Horizontal,
            };
            cx.notify();
        }
    }

    pub(super) fn focus_auxiliary_in_direction(
        &mut self,
        stroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(auxiliary) = self
            .tabs
            .active_id()
            .and_then(|id| self.auxiliary.get(&id))
            .filter(|auxiliary| auxiliary.is_visible())
        else {
            return false;
        };
        let Some(target) = auxiliary_focus_target(auxiliary.axis, stroke)
        else {
            return false;
        };
        self.sidebar_selection = None;
        if target == PaneFocusTarget::Terminal {
            self.focus_active(window, cx);
        } else if let Some(focus) = auxiliary.focus(cx) {
            focus.focus(window, cx);
            cx.notify();
        }
        true
    }

    pub(super) fn focus_auxiliary_divider(
        &mut self,
        id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(focus) = self
            .auxiliary
            .get(&id)
            .filter(|aux| aux.is_visible())
            .map(|aux| aux.divider.clone())
        {
            self.select_tab(id, window, cx);
            focus.focus(window, cx);
            cx.notify();
        }
    }

    pub(super) fn render_auxiliary_tabs(
        &self,
        id: usize,
        cx: &Context<Self>,
    ) -> Div {
        let colors = ui_colors(cx);
        let auxiliary = self.auxiliary.get(&id);
        let button = |pane, action, label| {
            let selected =
                auxiliary.is_some_and(|aux| aux.visible == Some(pane));
            settings::action_button(
                cx,
                (
                    if pane == AuxiliaryPane::Shell {
                        "auxiliary-shell"
                    } else {
                        "auxiliary-transcript"
                    },
                    id,
                ),
                label,
                action,
            )
            .bg(rgb(if selected {
                colors.selected
            } else {
                colors.raised
            }))
            .border_1()
            .border_color(rgb(if selected {
                colors.accent
            } else {
                colors.border
            }))
            .on_click(cx.listener(move |view, _, window, cx| {
                view.toggle_auxiliary(id, pane, window, cx);
            }))
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .flex_wrap()
            .gap_1()
            .px_2()
            .py_1()
            .border_t_1()
            .border_color(rgb(colors.border))
            .bg(rgb(colors.panel))
            .text_color(rgb(colors.foreground))
            .child(button(
                AuxiliaryPane::Transcript,
                Action::Transcript,
                "Session Stream",
            ))
            .child(button(
                AuxiliaryPane::Shell,
                Action::AuxiliaryShell,
                if auxiliary.is_some_and(|aux| {
                    aux.shell.is_some()
                        && aux.visible != Some(AuxiliaryPane::Shell)
                }) {
                    "Shell · running"
                } else {
                    "Shell"
                },
            ))
            .when(auxiliary.is_some_and(Auxiliary::is_visible), |strip| {
                strip.child(
                    settings::action_button(
                        cx,
                        ("rotate-auxiliary", id),
                        "Switch split",
                        Action::RotateAuxiliary,
                    )
                    .on_click(cx.listener(
                        move |view, _, _, cx| view.rotate_auxiliary(id, cx),
                    )),
                )
            })
            .children(auxiliary.and_then(|aux| aux.error.clone()).map(
                |error| {
                    div().min_w_0().text_color(rgb(colors.error)).child(error)
                },
            ))
    }

    pub(super) fn render_auxiliary_split(
        &self,
        id: usize,
        primary: Entity<TerminalView>,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let content = div()
            .id(("session-split", id))
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(primary);
        let Some(auxiliary) = self.auxiliary.get(&id) else {
            return content;
        };
        let Some(pane) = auxiliary.visible else {
            return content;
        };
        let vertical = auxiliary.axis == Axis::Vertical;
        let secondary = match pane {
            AuxiliaryPane::Transcript => self
                .open_transcript(id)
                .map(|view| view.render().into_any_element()),
            AuxiliaryPane::Shell => auxiliary.shell().map(|shell| {
                let focus = shell.read(cx).focus.clone();
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |view, _, window, cx| {
                            view.sidebar_selection = None;
                            if view.tabs.active_id() != Some(id) {
                                view.select_tab(id, window, cx);
                            }
                            focus.focus(window, cx);
                            // The window would otherwise refocus the agent.
                            cx.stop_propagation();
                        }),
                    )
                    .child(shell.clone())
                    .into_any_element()
            }),
        };
        content
            .when(vertical, Styled::flex_col)
            .on_drag_move(cx.listener(
                move |view, event: &gpui::DragMoveEvent<DividerDrag>, _, cx| {
                    if event.drag(cx).0 != id {
                        return;
                    }
                    let offset = event.event.position - event.bounds.origin;
                    let (position, length) = if vertical {
                        (offset.y, event.bounds.size.height)
                    } else {
                        (offset.x, event.bounds.size.width)
                    };
                    if length > px(0.) {
                        let proportion =
                            (100. * (1. - position / length)).round();
                        view.resize_auxiliary(id, proportion, cx);
                    }
                },
            ))
            .child(Self::auxiliary_divider(id, auxiliary, window, cx))
            .children(secondary.map(|pane| {
                div()
                    .flex()
                    .min_w_0()
                    .min_h_0()
                    .flex_shrink_0()
                    .flex_basis(relative(
                        f32::from(auxiliary.proportion) / 100.,
                    ))
                    .child(pane)
            }))
    }

    fn auxiliary_divider(
        id: usize,
        auxiliary: &Auxiliary,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let colors = ui_colors(cx);
        let vertical = auxiliary.axis == Axis::Vertical;
        let focus = auxiliary.divider.clone();
        let grip = div()
            .id(("auxiliary-divider", id))
            .flex_none()
            .track_focus(&auxiliary.divider)
            .when_else(
                vertical,
                |grip| {
                    grip.h(px(6.)).w_full().cursor(CursorStyle::ResizeUpDown)
                },
                |grip| {
                    grip.w(px(6.)).h_full().cursor(CursorStyle::ResizeLeftRight)
                },
            )
            .bg(rgb(if focus.is_focused(window) {
                colors.accent
            } else {
                colors.border
            }))
            .hover(move |style| style.bg(rgb(colors.accent)))
            .on_click(cx.listener(move |view, _, window, cx| {
                view.focus_auxiliary_divider(id, window, cx);
            }))
            .on_drag(DividerDrag(id), move |drag, _, _, cx| {
                cx.new(|_| DividerDrag(drag.0))
            })
            .on_key_down(cx.listener(
                move |view, event: &gpui::KeyDownEvent, window, cx| {
                    match (vertical, event.keystroke.key.as_str()) {
                        (_, "escape" | "enter" | "tab") => {
                            view.focus_active(window, cx);
                        }
                        (false, "left") | (true, "up") => {
                            view.step_auxiliary(id, 5., cx);
                        }
                        (false, "right") | (true, "down") => {
                            view.step_auxiliary(id, -5., cx);
                        }
                        _ => {}
                    }
                    cx.stop_propagation();
                },
            ));
        super::super::shortcut_tooltip(
            grip,
            "Resize auxiliary pane with arrow keys",
            Action::ResizeAuxiliary.shortcut(),
        )
    }

    fn step_auxiliary(&mut self, id: usize, step: f32, cx: &mut Context<Self>) {
        if let Some(auxiliary) = self.auxiliary.get(&id) {
            self.resize_auxiliary(
                id,
                f32::from(auxiliary.proportion) + step,
                cx,
            );
        }
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn resize_auxiliary(
        &mut self,
        id: usize,
        proportion: f32,
        cx: &mut Context<Self>,
    ) {
        if let Some(auxiliary) = self.auxiliary.get_mut(&id) {
            auxiliary.proportion = proportion.clamp(
                f32::from(AuxiliaryState::MIN_PROPORTION),
                f32::from(AuxiliaryState::MAX_PROPORTION),
            ) as u8;
            cx.notify();
        }
    }
}
