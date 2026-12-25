use super::{
    Context, Control, Form, RecentTerminal, TabLocation, TabProgram,
    TerminalWindow, Window, bombyx,
};

impl TerminalWindow {
    pub(super) fn scan_bombyx_picker(&mut self, cx: &mut Context<Self>) {
        let Some(picker) = &mut self.project_picker else {
            return;
        };
        picker.bombyx.scanning = true;
        let focus = picker.focus.clone();
        let executor = cx.background_executor().clone();
        cx.spawn(async move |entity, cx| {
            for offline in [true, false] {
                let projects = executor
                    .spawn(async move { bombyx::discover(offline) })
                    .await;
                let active = entity
                    .update(cx, |view, cx| {
                        if offline && let Ok(projects) = &projects {
                            view.update_sidebar_bombyx(projects);
                            cx.notify();
                        }
                        let Some(picker) = view
                            .project_picker
                            .as_mut()
                            .filter(|picker| picker.focus == focus)
                        else {
                            return false;
                        };
                        match projects {
                            Ok(projects) => {
                                picker.bombyx.projects = projects;
                                picker.bombyx.error = None;
                            }
                            Err(error) => picker.bombyx.error = Some(error),
                        }
                        picker.bombyx.scanning = offline;
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !active {
                    break;
                }
            }
        })
        .detach();
    }

    pub(in crate::desktop::window) fn show_saved_bombyx(
        &mut self,
        location: TabLocation,
        replace: Option<usize>,
        from_history: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_project_picker(window, cx);
        if let Some(picker) = &mut self.project_picker {
            picker.switch_form(Form::Bombyx {
                location,
                replace,
                choose_program: false,
                from_history,
            });
            picker.focus_control(Control::Submit);
            cx.notify();
        }
    }

    pub(in crate::desktop::window) fn open_sidebar_bombyx(
        &mut self,
        project: bombyx::ProjectKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_project_picker(window, cx);
        self.choose_bombyx_program(
            bombyx::Target {
                name: project.name,
                host: project.host,
                program: TabProgram::Shell,
            },
            cx,
        );
    }

    pub(super) fn choose_bombyx_program(
        &mut self,
        target: bombyx::Target,
        cx: &mut Context<Self>,
    ) {
        let (Some(picker), Some(directory)) =
            (&mut self.project_picker, &self.shell_directory)
        else {
            return;
        };
        picker.switch_form(Form::Bombyx {
            location: TabLocation {
                directory: directory.clone(),
                bombyx: Some(target),
                ..Default::default()
            },
            replace: None,
            choose_program: true,
            from_history: false,
        });
        picker.focus_control(Control::Program);
        cx.notify();
    }

    pub(super) fn launch_bombyx_choice(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = &self.project_picker else {
            return;
        };
        let Form::Bombyx {
            location,
            replace,
            choose_program,
            from_history,
        } = &picker.form
        else {
            return;
        };
        if picker.bombyx.scanning || picker.bombyx.error.is_some() {
            return;
        }
        let mut location = location.clone();
        let Some(target) = &mut location.bombyx else {
            return;
        };
        if *choose_program {
            target.program = TabProgram::ALL[picker.selected];
        }
        let start =
            super::super::bombyx_tabs::find_vm(&picker.bombyx.projects, target)
                .is_some_and(|vm| vm.state.needs_start());
        let history =
            from_history.then(|| RecentTerminal::Closed(location.clone()));
        if self.connect_bombyx(location, start, *replace, window, cx) {
            if let Some(history) = history
                && let Some(index) = self
                    .recent
                    .entries()
                    .iter()
                    .position(|entry| *entry == history)
            {
                self.recent.forget_closed(index);
            }
            self.project_picker = None;
            self.focus_active(window, cx);
        }
    }
}
