//! Background agent launch and project environment approval.

use std::path::PathBuf;

use gpui::{
    Context, Div, KeyDownEvent, ParentElement, StatefulInteractiveElement,
    Styled, Window, div, rgb,
};

use crate::desktop::Shell;
use crate::session::{
    Session, SessionChild, SessionError, TabLaunch, TabProgram,
};
use crate::workspace::TabLocation;

use super::{
    TerminalWindow, confirmation::ConfirmationKey, settings, ui_colors,
};

pub(super) enum AgentLaunch {
    Preparing,
    Approval {
        path: PathBuf,
        shell_selected: bool,
        error: Option<String>,
    },
}

impl TerminalWindow {
    pub(super) fn restart_agent(
        &mut self,
        reconnect: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.tabs.active_id() else {
            return;
        };
        self.replace_agent(id, reconnect, window, cx);
    }

    pub(super) fn replace_agent(
        &mut self,
        id: usize,
        reconnect: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tab(id) else { return };
        let Some(program) = tab.agent_program() else {
            return;
        };
        if self.agent_launch.is_some() {
            return;
        }
        let terminal = tab.view.clone();
        if reconnect && !terminal.read(cx).session.is_standalone_codex() {
            return;
        }
        let mut location = tab.location.clone();
        location.agent =
            tab.agent_session(cx).filter(|agent| agent.id.is_some());
        let launch = if reconnect {
            let Some(session_id) = location.agent.and_then(|agent| agent.id)
            else {
                terminal.update(cx, |terminal, cx| {
                    terminal.status = Some(
                        "Codex has no saved conversation ID yet. Try again after the conversation is saved.".into(),
                    );
                    cx.notify();
                });
                return;
            };
            TabLaunch::ReconnectCodex(session_id)
        } else {
            location
                .agent
                .map_or(TabLaunch::New(program), TabLaunch::Resume)
        };
        let previous = terminal.read(cx).session.child();
        self.launch_terminal_replacing(
            launch,
            location.directory.clone(),
            Some(previous),
            window,
            cx,
            move |view, result, window, cx| {
                let Some(tab) = view.tabs.get_mut(id) else {
                    return;
                };
                let shell = match result {
                    Ok(shell) => shell,
                    Err(error) => {
                        tab.view.update(cx, |terminal, cx| {
                            let operation = if reconnect {
                                "reconnect Codex"
                            } else {
                                "restart the agent"
                            };
                            terminal.status =
                                Some(format!("Could not {operation}: {error}"));
                            cx.notify();
                        });
                        return;
                    }
                };
                *tab = Self::make_tab(
                    shell,
                    location,
                    (&view.appearance, &view.interface),
                    None,
                    view.preferences_path.as_deref(),
                    &view.projects,
                    cx,
                );
                let terminal = tab.view.clone();
                if let Some(auxiliary) = view.auxiliary.get(&id) {
                    auxiliary.replace_agent_view(terminal.clone(), cx);
                }
                Self::observe(
                    id,
                    &terminal,
                    super::TerminalRole::Main,
                    window,
                    cx,
                );
                if view.tabs.active_id() == Some(id) {
                    view.focus_active(window, cx);
                }
            },
        );
    }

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
        self.launch_terminal_replacing(
            launch, directory, None, window, cx, finish,
        );
    }

    fn launch_terminal_replacing(
        &mut self,
        launch: TabLaunch,
        directory: PathBuf,
        previous: Option<SessionChild>,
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
        let launch = cx.background_executor().spawn(async move {
            Session::start_tab_replacing(
                launch,
                &directory,
                Session::environment_deadline(),
                previous,
            )
        });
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
        if let AgentLaunch::Approval { shell_selected, .. } = launch {
            match ConfirmationKey::from_event(event, *shell_selected) {
                Some(ConfirmationKey::Confirm) => {
                    self.open_approval_shell(window, cx);
                }
                Some(ConfirmationKey::Cancel) => {
                    self.dismiss_agent_approval(cx);
                }
                Some(ConfirmationKey::Select(selected)) => {
                    *shell_selected = selected;
                    cx.notify();
                }
                None => {}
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
            AgentLaunch::Preparing => Some(self.dialog(
                super::dialogs::Kind::AgentLaunch,
                "Preparing agent terminal",
                div().p_4().child("Resolving the project environment…"),
                cx,
            )),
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
                    super::dialogs::Kind::AgentLaunch,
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
