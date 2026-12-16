//! Background agent launch and project environment approval.

use std::path::PathBuf;

use gpui::{
    Context, Div, InteractiveElement, KeyDownEvent, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, px, rgb, rgba,
};

use crate::desktop::Shell;
use crate::session::{Session, SessionError, TabLaunch, TabProgram};
use crate::workspace::TabLocation;

use super::{TerminalWindow, settings, ui_colors};

pub(super) enum AgentLaunch {
    Preparing,
    Approval {
        path: PathBuf,
        shell_selected: bool,
        error: Option<String>,
    },
}

impl TerminalWindow {
    pub(super) fn launch_terminal(
        &mut self,
        launch: TabLaunch,
        directory: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
        finish: impl FnOnce(
            &mut Self,
            Result<Shell, SessionError>,
            &mut Window,
            &mut Context<Self>,
        ) + 'static,
    ) {
        if launch.program() == TabProgram::Shell {
            finish(self, Session::start_tab(launch, &directory), window, cx);
            return;
        }
        if self.agent_launch.is_some() {
            return;
        }
        self.agent_launch = Some(AgentLaunch::Preparing);
        cx.notify();
        let launch = cx
            .background_executor()
            .spawn(async move { Session::start_tab(launch, &directory) });
        let view = cx.weak_entity();
        window
            .spawn(cx, async move |cx| {
                let result = launch.await;
                let _ = cx.update(|window, cx| {
                    let _ = view.update(cx, |view, cx| {
                        view.agent_launch = None;
                        if let Err(SessionError::DirenvApproval { path }) =
                            result
                        {
                            view.agent_launch = Some(AgentLaunch::Approval {
                                path,
                                shell_selected: false,
                                error: None,
                            });
                        } else {
                            finish(view, result, window, cx);
                        }
                        cx.notify();
                    });
                });
            })
            .detach();
    }

    pub(super) fn agent_launch_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(launch) = &mut self.agent_launch else {
            return false;
        };
        if let AgentLaunch::Approval { shell_selected, .. } = launch
            && !event.is_held
        {
            match event.keystroke.key.as_str() {
                "enter" if *shell_selected => {
                    self.open_approval_shell(window, cx);
                }
                "escape" | "enter" => self.dismiss_agent_approval(cx),
                "tab" | "left" | "right" => {
                    *shell_selected = !*shell_selected;
                    cx.notify();
                }
                _ => {}
            }
        }
        true
    }

    fn dismiss_agent_approval(&mut self, cx: &mut Context<Self>) {
        self.agent_launch = None;
        cx.notify();
    }

    fn open_approval_shell(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(AgentLaunch::Approval { path, error, .. }) =
            &mut self.agent_launch
        else {
            return;
        };
        let Some(directory) = path.parent() else {
            return;
        };
        match Session::start_tab(TabLaunch::New(TabProgram::Shell), directory) {
            Ok(shell) => {
                let location = TabLocation {
                    directory: directory.to_owned(),
                    ..Default::default()
                };
                self.agent_launch = None;
                self.recent_dialog = None;
                self.session_picker = None;
                self.attach_tab(shell, location, window, cx);
            }
            Err(reason) => {
                *error = Some(format!("Could not open shell: {reason}"));
                cx.notify();
            }
        }
    }

    pub(super) fn render_agent_launch(
        &self,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let colors = ui_colors(cx);
        match self.agent_launch.as_ref()? {
            AgentLaunch::Preparing => Some(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(rgba(0x11_11_1b_cc))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .rounded_lg()
                            .p(px(16.))
                            .bg(rgb(colors.panel))
                            .child("Preparing the agent terminal…"),
                    ),
            ),
            AgentLaunch::Approval {
                path,
                shell_selected,
                error,
            } => {
                let button_color = |selected| {
                    rgb(if selected {
                        colors.selected
                    } else {
                        colors.raised
                    })
                };
                Some(self.confirmation_dialog(
                    cx,
                    "direnv-approval-body",
                    "Direnv approval required",
                    format!(
                        "Review {} and run direnv allow in its folder. Then open the agent terminal again.",
                        path.display(),
                    ),
                    error.as_deref(),
                    [
                        settings::key_button(cx, "cancel-direnv-approval", "Cancel", "Esc")
                            .bg(button_color(!shell_selected))
                            .on_click(cx.listener(|view, _, _, cx| view.dismiss_agent_approval(cx))),
                        settings::key_button(cx, "direnv-approval-shell", "Open shell", "Enter when selected")
                            .bg(button_color(*shell_selected))
                            .on_click(cx.listener(|view, _, window, cx| view.open_approval_shell(window, cx))),
                    ],
                ))
            }
        }
    }
}
