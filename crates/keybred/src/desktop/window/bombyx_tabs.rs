//! Connection and workspace restore for Bombyx terminals.

use gpui::{Context, Window};

use crate::bombyx::{self, ProjectKey, State, Target, Vm};
use crate::session::{Session, TabLaunch, TabProgram};
use crate::workspace::TabLocation;

use super::{Action, TerminalRole, TerminalWindow};

impl TerminalWindow {
    pub(super) fn discover_sidebar_bombyx(cx: &mut Context<Self>) {
        let reader = cx
            .background_executor()
            .spawn(async { bombyx::discover(true) });
        cx.spawn(async move |entity, cx| {
            if let Ok(projects) = reader.await {
                let _ = entity.update(cx, |view, cx| {
                    if view.bombyx_projects.is_none() {
                        view.update_sidebar_bombyx(&projects);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    pub(super) fn update_sidebar_bombyx(&mut self, projects: &[Vm]) {
        self.bombyx_projects = Some(
            projects
                .iter()
                .map(|vm| ProjectKey::from(&vm.target))
                .collect(),
        );
    }

    pub(super) fn restore_bombyx(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let pending: Vec<_> = self
            .tabs
            .entries()
            .iter()
            .filter_map(|(id, tab)| {
                tab.location
                    .bombyx
                    .as_ref()
                    .map(|_| (*id, tab.view.entity_id()))
            })
            .collect();
        if pending.is_empty() {
            return;
        }
        let reader = cx
            .background_executor()
            .spawn(async { bombyx::discover(false) });
        for (id, _) in &pending {
            self.bombyx_status(*id, "Checking Bombyx VM…", cx);
        }
        let instance = cx.weak_entity();
        window.spawn(cx, async move |cx| {
            let projects = reader.await;
            let _ = cx.update(|window, cx| {
                let _ = instance.update(cx, |view, cx| {
                    for (id, original) in pending {
                        let Some(tab) = view.tab(id).filter(|tab| tab.view.entity_id() == original) else { continue };
                        let location = tab.location.clone();
                        let Some(target) = location.bombyx.as_ref() else { continue };
                        match projects.as_deref().ok().and_then(|projects| find_vm(projects, target)).map(|vm| vm.state) {
                            Some(State::Running) => {
                                view.connect_bombyx(location, false, Some(id), window, cx);
                            }
                            Some(State::Stopped | State::NotCreated) => view.bombyx_status(
                                id,
                                &format!("VM is stopped. Use {} ({}), then Start & Open.", Action::ReconnectTerminal.title(), Action::ReconnectTerminal.shortcut()),
                                cx,
                            ),
                            _ => view.bombyx_status(
                                id,
                                &format!("VM state unavailable. Use {} ({}) to retry.", Action::ReconnectTerminal.title(), Action::ReconnectTerminal.shortcut()),
                                cx,
                            ),
                        }
                    }
                });
            });
        }).detach();
    }

    pub(super) fn reconnect_bombyx(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.tabs.active_id() else {
            return;
        };
        let Some(tab) = self.tab(id) else { return };
        if tab.location.bombyx.is_some() {
            self.show_saved_bombyx(
                tab.snapshot(cx),
                Some(id),
                false,
                window,
                cx,
            );
        }
    }

    pub(super) fn connect_bombyx(
        &mut self,
        location: TabLocation,
        start: bool,
        replace: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(target) = &location.bombyx else {
            return false;
        };
        if let Some(id) = replace
            && self.tab(id).is_none_or(|tab| {
                let session = &tab.view.read(cx).session;
                session.is_bombyx() && session.is_running()
            })
        {
            return false;
        }
        let resume = location.agent.filter(|agent| {
            agent.id.is_some() && agent.program == target.program
        });
        let program = if (replace.is_some() || location.agent.is_some())
            && resume.is_none()
        {
            TabProgram::Shell
        } else {
            target.program
        };
        let result = Session::start_bombyx(
            target,
            &location.directory,
            start,
            resume.map_or(TabLaunch::New(program), TabLaunch::Resume),
        );
        let shell = match result {
            Ok(shell) => shell,
            Err(error) => {
                let message = format!(
                    "Could not open {} on {}: {error}",
                    target.name, target.host
                );
                if let Some(id) = replace {
                    self.bombyx_status(id, &message, cx);
                }
                self.project_error(message, cx);
                return false;
            }
        };
        if let Some(id) = replace {
            let Some(tab) = self.tabs.get_mut(id) else {
                return false;
            };
            let had_focus = tab.view.read(cx).focus.is_focused(window);
            *tab = Self::make_tab(
                shell,
                location,
                (&self.appearance, &self.interface),
                None,
                self.preferences_path.as_deref(),
                &self.projects,
                cx,
            );
            Self::observe(id, &tab.view, TerminalRole::Main, window, cx);
            if self.tabs.active_id() == Some(id) && had_focus {
                self.focus_active(window, cx);
            }
            cx.notify();
        } else {
            self.attach_tab(shell, location, window, cx);
        }
        true
    }

    fn bombyx_status(&self, id: usize, message: &str, cx: &mut Context<Self>) {
        if let Some(tab) = self.tab(id) {
            tab.view.update(cx, |terminal, cx| {
                terminal.status = Some(message.into());
                cx.notify();
            });
        }
    }
}

pub(super) fn find_vm<'a>(
    projects: &'a [Vm],
    target: &Target,
) -> Option<&'a Vm> {
    projects.iter().find(|vm| {
        vm.target.name == target.name && vm.target.host == target.host
    })
}
