use super::{
    BROWSE_SHORTCUT, Context, Control, DialogSize, Form, Keystroke, Kind,
    TabLocation, TabProgram, TerminalWindow, Window,
};

impl TerminalWindow {
    pub(in crate::desktop::window) fn project_picker_key(
        &mut self,
        stroke: &Keystroke,
        held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = &mut self.project_picker else {
            return;
        };
        if picker.browsing {
            return;
        }
        let key = stroke.key.as_str();
        let modifiers = &stroke.modifiers;
        if crate::desktop::actions::shortcut_matches(BROWSE_SHORTCUT, stroke)
            && matches!(picker.form, Form::Launch { .. } | Form::Add)
            && picker.repeat_agent().is_none()
        {
            if !held {
                self.browse_for_project(window, cx);
            }
            return;
        }
        if (modifiers.control || modifiers.platform)
            && picker.control == Control::WorktreeSearch
            && matches!(key, "a" | "v")
        {
            if key == "a" {
                picker.worktree_search.select_all = true;
            } else if let Some(text) =
                cx.read_from_clipboard().and_then(|item| item.text())
            {
                picker.edit_worktree_search(Some(&text));
            }
        } else if (modifiers.control || modifiers.platform)
            && picker.repeat_agent().is_none()
        {
            match key {
                "a" => {
                    picker.focus_control(Control::Input);
                    picker.select_all = true;
                }
                "v" => {
                    if let Some(text) =
                        cx.read_from_clipboard().and_then(|item| item.text())
                    {
                        picker.focus_control(Control::Input);
                        picker.edit(Some(&text));
                    }
                }
                _ => return,
            }
        } else if !modifiers.control
            && !modifiers.platform
            && !modifiers.alt
            && !modifiers.function
        {
            match key {
                "escape" => self.cancel_project_picker(window, cx),
                "tab" => picker.step_focus(modifiers.shift),
                "enter" if !held => self.activate_picker_control(window, cx),
                "space"
                    if !held
                        && !matches!(
                            picker.control,
                            Control::Input | Control::WorktreeSearch
                        ) =>
                {
                    self.activate_picker_control(window, cx);
                }
                "left" | "right" | "up" | "down" => {
                    self.project_picker_arrow(key, window, cx);
                }
                "backspace" if picker.control == Control::WorktreeSearch => {
                    picker.edit_worktree_search(None);
                }
                _ if picker.control == Control::WorktreeSearch => {
                    if let Some(text) = stroke.key_char.as_deref() {
                        picker.edit_worktree_search(Some(text));
                    }
                }
                "backspace" if picker.control == Control::Input => {
                    picker.edit(None);
                }
                _ => {
                    if picker.repeat_agent().is_none()
                        && let Some(text) = stroke.key_char.as_deref()
                    {
                        picker.focus_control(Control::Input);
                        picker.edit(Some(text));
                    }
                }
            }
        }
        cx.notify();
    }

    fn project_picker_arrow(
        &mut self,
        key: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = &mut self.project_picker else {
            return;
        };
        let forward = matches!(key, "right" | "down");
        let horizontal = matches!(key, "left" | "right");
        if picker.control == Control::Input {
            match picker.form {
                Form::Select if !horizontal => {
                    picker.focus_control(Control::Projects);
                }
                Form::Launch { .. }
                    if horizontal && !picker.worktrees.is_empty() =>
                {
                    picker.focus_control(Control::Worktrees);
                }
                Form::Launch { .. } if !horizontal => {
                    picker.focus_control(Control::Program);
                }
                _ => return,
            }
        }
        match picker.control {
            Control::Projects if !horizontal => {
                let length = picker.choices(&self.projects).len();
                picker.step_choice(forward, length);
            }
            Control::WorktreeSearch
                if key == "down" && !picker.filtered_worktrees().is_empty() =>
            {
                picker.focus_control(Control::Worktrees);
            }
            Control::Worktrees
                if key == "up"
                    && picker.filtered_worktrees().first().copied()
                        == picker.worktree_index() =>
            {
                picker.focus_control(Control::WorktreeSearch);
            }
            Control::Worktrees => picker.step_worktree(forward),
            Control::Program => {
                picker.step_choice(forward, TabProgram::ALL.len());
            }
            Control::Resize => {
                if let Some(action) = DialogSize::arrow(key) {
                    self.resize_dialog(
                        Kind::OpenTab,
                        action,
                        window.viewport_size(),
                        cx,
                    );
                }
            }
            _ => {}
        }
    }

    pub(in crate::desktop::window) fn activate_picker_control(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = &mut self.project_picker else {
            return;
        };
        match picker.control {
            Control::AddProject => picker.switch_form(Form::Add),
            Control::LaunchDirectory => {
                if let Some(directory) = self.shell_directory.clone() {
                    let location = TabLocation {
                        directory,
                        ..Default::default()
                    };
                    self.open_project_tab(
                        location,
                        TabProgram::Shell,
                        window,
                        cx,
                    );
                }
            }
            Control::Back => self.cancel_project_picker(window, cx),
            Control::Browse => self.browse_for_project(window, cx),
            Control::Program if matches!(picker.form, Form::Bombyx { .. }) => {
                picker.focus_control(Control::Submit);
            }
            Control::WorktreeSearch | Control::Worktrees
                if picker.filtered_worktrees().is_empty() => {}
            Control::WorktreeSearch | Control::Worktrees
                if picker.repeat_agent().is_some() =>
            {
                self.launch_project(window, cx);
            }
            Control::WorktreeSearch | Control::Worktrees => {
                picker.select_worktree(
                    picker
                        .worktree_index()
                        .unwrap_or_else(|| picker.filtered_worktrees()[0]),
                );
                picker.focus_control(Control::Program);
            }
            Control::Resize => {}
            _ => match picker.form {
                Form::Add => self.add_typed_project(cx),
                Form::Launch { .. } => self.launch_project(window, cx),
                Form::Bombyx { .. } => self.launch_bombyx_choice(window, cx),
                Form::Select => {
                    let selected = picker.selected;
                    self.choose_project(selected, cx);
                }
            },
        }
    }
}
