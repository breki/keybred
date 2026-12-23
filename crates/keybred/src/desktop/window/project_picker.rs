//! Project selection and folder entry for a new terminal tab.

use super::super::ui_colors;

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Div, FocusHandle, InteractiveElement, IntoElement, Keystroke,
    ParentElement, PathPromptOptions, Pixels, ScrollHandle,
    StatefulInteractiveElement, Styled, Task, Window, div, point, px, rgb,
    rgba,
};

use crate::projects::{
    Projects, Worktree, launch_directory as project_launch_directory,
    project_name, project_root, project_store, project_worktrees,
};
use crate::session::{TabLaunch, TabProgram};
use crate::workspace::{RecentTerminal, TabLocation};

use crate::bombyx::{self, State, Vm};

use super::super::dialog::DialogSize;
use super::{TerminalWindow, dialogs::Kind, settings};

pub(super) struct ProjectPicker {
    focus: FocusHandle,
    control: Control,
    body_scroll: ScrollHandle,
    scroll: ScrollHandle,
    worktree_scroll: ScrollHandle,
    program_scroll: ScrollHandle,
    action_scroll: ScrollHandle,
    worktrees: Vec<Worktree>,
    bombyx: BombyxDiscovery,
    worktree_search: WorktreeSearch,
    selected_worktree: Option<usize>,
    worktree_scan: Option<Task<()>>,
    finding_worktrees: bool,
    input: String,
    selected: usize,
    select_all: bool,
    form: Form,
    browsing: bool,
    error: Option<String>,
}

#[derive(Default)]
struct BombyxDiscovery {
    projects: Vec<Vm>,
    scanning: bool,
    error: Option<bombyx::DiscoveryError>,
}

#[derive(Default)]
struct WorktreeSearch {
    query: String,
    select_all: bool,
}

struct RepeatAgent {
    location: TabLocation,
    program: TabProgram,
}

enum Form {
    Select,
    Add,
    Bombyx {
        location: TabLocation,
        replace: Option<usize>,
        choose_program: bool,
        from_history: bool,
    },
    Launch {
        root: PathBuf,
        repeat: Option<RepeatAgent>,
    },
}

#[derive(Clone, Copy)]
enum Choice<'a> {
    Project(&'a Path),
    Bombyx(&'a Vm),
    Add,
    LaunchDirectory(&'a Path),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Input,
    Projects,
    Worktrees,
    WorktreeSearch,
    Program,
    Browse,
    Submit,
    Back,
    Resize,
}

#[repr(usize)]
enum BodySection {
    Input = 1,
    List,
    Program,
    Actions,
    Error,
}

impl ProjectPicker {
    pub(super) fn focus(&self) -> &FocusHandle {
        &self.focus
    }

    pub(super) fn resize_focused(&self) -> bool {
        self.control == Control::Resize
    }

    pub(super) fn focus_resize(&mut self) {
        self.focus_control(Control::Resize);
    }

    fn repeat_agent(&self) -> Option<&RepeatAgent> {
        match &self.form {
            Form::Launch { repeat, .. } => repeat.as_ref(),
            _ => None,
        }
    }

    fn controls(&self) -> &'static [Control] {
        use Control::{
            Back, Browse, Input, Program, Projects, Resize, Submit,
            WorktreeSearch, Worktrees,
        };
        if self.repeat_agent().is_some() {
            return if self.worktrees.is_empty() {
                &[Submit, Back, Resize]
            } else {
                &[WorktreeSearch, Worktrees, Submit, Back, Resize]
            };
        }
        match self.form {
            Form::Select => &[Input, Projects, Back, Resize],
            Form::Add => &[Input, Browse, Submit, Back, Resize],
            Form::Bombyx {
                choose_program: true,
                ..
            } => &[Program, Submit, Back, Resize],
            Form::Bombyx { .. } => &[Submit, Back, Resize],
            Form::Launch { .. } if self.worktrees.is_empty() => {
                &[Input, Program, Browse, Submit, Back, Resize]
            }
            Form::Launch { .. } => &[
                Input,
                WorktreeSearch,
                Worktrees,
                Program,
                Browse,
                Submit,
                Back,
                Resize,
            ],
        }
    }

    fn focus_control(&mut self, control: Control) {
        self.control = control;
        let section = match control {
            Control::Input => BodySection::Input,
            Control::Projects => {
                self.scroll.scroll_to_item(self.selected);
                BodySection::List
            }
            Control::WorktreeSearch => BodySection::List,
            Control::Worktrees => {
                let selected = self.worktree_index();
                self.worktree_scroll.scroll_to_item(
                    self.filtered_worktrees()
                        .iter()
                        .position(|index| Some(*index) == selected)
                        .unwrap_or(0),
                );
                BodySection::List
            }
            Control::Program => {
                self.program_scroll.scroll_to_item(self.selected);
                BodySection::Program
            }
            Control::Browse | Control::Submit | Control::Back => {
                self.action_scroll.scroll_to_item(
                    if self.repeat_agent().is_some() {
                        usize::from(control == Control::Back)
                    } else {
                        match (control, &self.form) {
                            (Control::Browse, _) | (_, Form::Select) => 0,
                            (Control::Submit, _) => 1,
                            _ => 2,
                        }
                    },
                );
                BodySection::Actions
            }
            Control::Resize => return,
        };
        self.body_scroll.scroll_to_item(section as usize);
    }

    fn step_focus(&mut self, reverse: bool) {
        let controls = self.controls();
        let index = controls
            .iter()
            .position(|&control| control == self.control)
            .unwrap_or(0);
        let delta = if reverse { controls.len() - 1 } else { 1 };
        self.focus_control(controls[(index + delta) % controls.len()]);
    }

    fn step_choice(&mut self, forward: bool, length: usize) {
        self.selected = if forward {
            (self.selected + 1).min(length.saturating_sub(1))
        } else {
            self.selected.saturating_sub(1)
        };
        if self.control == Control::Projects {
            self.scroll.scroll_to_item(self.selected);
        } else if self.control == Control::Program {
            self.program_scroll.scroll_to_item(self.selected);
        }
    }

    fn outline<T: Styled>(
        &self,
        element: T,
        control: Control,
        accent: u32,
    ) -> T {
        element.border_1().border_color(if self.control == control {
            rgb(accent)
        } else {
            rgba(0)
        })
    }

    fn choices<'a>(
        &'a self,
        projects: &'a Projects,
        launch_directory: &'a Path,
    ) -> Vec<Choice<'a>> {
        let mut choices: Vec<_> = projects
            .matching(&self.input)
            .map(Choice::Project)
            .collect();
        choices.push(Choice::Add);
        if self.input.trim().is_empty() {
            choices.push(Choice::LaunchDirectory(launch_directory));
        }
        let query = self.input.trim().to_lowercase();
        choices.extend(
            self.bombyx
                .projects
                .iter()
                .filter(|vm| {
                    vm.target.name.to_lowercase().contains(&query)
                        || vm.target.host.to_lowercase().contains(&query)
                })
                .map(Choice::Bombyx),
        );
        choices
    }

    fn edit(&mut self, text: Option<&str>) {
        self.worktree_search = WorktreeSearch::default();
        self.selected_worktree = None;
        if std::mem::take(&mut self.select_all) {
            self.input.clear();
        } else if text.is_none() {
            self.input.pop();
        }
        if let Some(text) = text {
            self.input
                .extend(text.chars().filter(|ch| !ch.is_control()));
        }
        if matches!(self.form, Form::Select) {
            self.selected = 0;
            self.scroll.scroll_to_item(0);
        }
        self.error = None;
    }

    fn switch_form(&mut self, form: Form) {
        self.form = form;
        self.input.clear();
        self.selected = 0;
        self.select_all = false;
        self.error = None;
        self.worktrees.clear();
        self.worktree_search = WorktreeSearch::default();
        self.selected_worktree = None;
        self.worktree_scan = None;
        self.finding_worktrees = false;
        self.body_scroll.set_offset(point(px(0.), px(0.)));
        self.focus_control(Control::Input);
    }

    fn worktree_folder<'a>(&self, tree: &'a Worktree) -> Cow<'a, str> {
        let Form::Launch { root, .. } = &self.form else {
            return Cow::Borrowed("");
        };
        tree.path
            .strip_prefix(root)
            .unwrap_or(&tree.path)
            .to_string_lossy()
    }

    fn select_worktree(&mut self, index: usize) {
        if let Some(tree) = self.worktrees.get(index) {
            self.input = self.worktree_folder(tree).into_owned();
            self.selected_worktree = Some(index);
            self.select_all = true;
            self.error = None;
        }
    }

    fn filtered_worktrees(&self) -> Vec<usize> {
        let query = self.worktree_search.query.trim().to_lowercase();
        self.worktrees
            .iter()
            .enumerate()
            .filter_map(|(index, tree)| {
                (tree.path.to_string_lossy().to_lowercase().contains(&query)
                    || tree.branch.as_ref().is_some_and(|branch| {
                        branch.to_lowercase().contains(&query)
                    }))
                .then_some(index)
            })
            .collect()
    }

    fn edit_worktree_search(&mut self, text: Option<&str>) {
        if std::mem::take(&mut self.worktree_search.select_all) {
            self.worktree_search.query.clear();
        } else if text.is_none() {
            self.worktree_search.query.pop();
        }
        if let Some(text) = text {
            self.worktree_search
                .query
                .extend(text.chars().filter(|ch| !ch.is_control()));
        }
        let matches = self.filtered_worktrees();
        let selected = self.worktree_index();
        let position = matches
            .iter()
            .position(|index| Some(*index) == selected)
            .unwrap_or(0);
        if let Some(&index) = matches.get(position) {
            self.select_worktree(index);
            self.worktree_scroll.scroll_to_item(position);
        } else {
            self.selected_worktree = None;
        }
    }

    fn step_worktree(&mut self, forward: bool) {
        let matches = self.filtered_worktrees();
        let selected = self.worktree_index();
        let position = matches
            .iter()
            .position(|index| Some(*index) == selected)
            .map_or(0, |position| {
                if forward {
                    (position + 1).min(matches.len() - 1)
                } else {
                    position.saturating_sub(1)
                }
            });
        if let Some(&index) = matches.get(position) {
            self.select_worktree(index);
            self.worktree_scroll.scroll_to_item(position);
        }
    }

    fn worktree_index(&self) -> Option<usize> {
        self.selected_worktree.or_else(|| {
            self.worktrees
                .iter()
                .position(|tree| self.worktree_folder(tree) == self.input)
        })
    }
}

pub(super) const BROWSE_SHORTCUT: &str = "Ctrl+O";

impl TerminalWindow {
    pub(super) fn open_saved_project(
        &mut self,
        root: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_project_picker(window, cx);
        self.show_project_launcher(root, cx);
    }

    pub(super) fn open_project_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.project_picker.is_some() || self.shell_directory.is_none() {
            return;
        }
        let error =
            self.project_store()
                .and_then(|path| match Projects::load(&path) {
                    Ok(projects) => {
                        self.projects = projects;
                        None
                    }
                    Err(error) => {
                        Some(format!("Could not read saved projects: {error}"))
                    }
                });
        self.cancel_preview(cx);
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let mut picker = ProjectPicker {
            focus,
            control: Control::Input,
            body_scroll: ScrollHandle::new(),
            scroll: ScrollHandle::new(),
            worktree_scroll: ScrollHandle::new(),
            program_scroll: ScrollHandle::new(),
            action_scroll: ScrollHandle::new(),
            worktrees: Vec::new(),
            bombyx: BombyxDiscovery::default(),
            worktree_search: WorktreeSearch::default(),
            selected_worktree: None,
            worktree_scan: None,
            finding_worktrees: false,
            input: String::new(),
            selected: 0,
            select_all: false,
            form: Form::Select,
            browsing: false,
            error,
        };
        picker.focus_control(Control::Input);
        self.project_picker = Some(picker);
        self.scan_bombyx_picker(cx);
        let view = cx.weak_entity();
        window.on_next_frame(move |_, cx| {
            let _ = view.update(cx, |view, cx| {
                if let Some(picker) = &mut view.project_picker {
                    // The scroll views have their viewport bounds after the first paint.
                    picker.focus_control(picker.control);
                    cx.notify();
                }
            });
        });
        cx.notify();
    }

    fn project_store(&self) -> Option<PathBuf> {
        self.preferences_path.as_deref().map(project_store)
    }

    fn scan_bombyx_picker(&mut self, cx: &mut Context<Self>) {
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

    pub(super) fn show_saved_bombyx(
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

    pub(super) fn open_sidebar_bombyx(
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

    fn choose_bombyx_program(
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

    fn launch_bombyx_choice(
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
            super::bombyx_tabs::find_vm(&picker.bombyx.projects, target)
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

    pub(super) fn open_another_agent(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self
            .tabs
            .active()
            .filter(|tab| tab.program != TabProgram::Shell)
        else {
            return;
        };
        let mut location = tab.location.clone();
        location.agent = None;
        let program = tab.program;
        if location.bombyx.is_some() {
            self.show_saved_bombyx(location, None, false, window, cx);
            return;
        }
        let project = location.project.clone();
        let root = location
            .project
            .clone()
            .unwrap_or_else(|| location.directory.clone());
        self.open_project_picker(window, cx);
        let Some(picker) = &mut self.project_picker else {
            return;
        };
        picker.switch_form(Form::Launch {
            root,
            repeat: Some(RepeatAgent { location, program }),
        });
        picker.focus_control(Control::Back);
        picker.finding_worktrees = true;
        let executor = cx.background_executor().clone();
        let view = cx.weak_entity();
        picker.worktree_scan = Some(window.spawn(cx, async move |cx| {
            let worktrees = executor
                .spawn(async move {
                    project.as_deref().map_or_else(Vec::new, project_worktrees)
                })
                .await;
            let _ = cx.update(|window, cx| {
                let _ = view.update(cx, |view, cx| {
                    view.finish_repeat_worktrees(worktrees, window, cx);
                });
            });
        }));
        cx.notify();
    }

    fn finish_repeat_worktrees(
        &mut self,
        worktrees: Vec<Worktree>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = &mut self.project_picker else {
            return;
        };
        let Form::Launch {
            repeat: Some(repeat),
            ..
        } = &picker.form
        else {
            return;
        };
        picker.finding_worktrees = false;
        if worktrees.len() < 2 {
            picker.focus_control(Control::Submit);
            self.launch_project(window, cx);
        } else {
            let selected = worktrees
                .iter()
                .enumerate()
                .filter(|(_, tree)| {
                    repeat.location.directory.starts_with(&tree.path)
                })
                .max_by_key(|(_, tree)| tree.path.components().count())
                .map_or(0, |(index, _)| index);
            picker.worktrees = worktrees;
            picker.select_worktree(selected);
            picker.focus_control(Control::WorktreeSearch);
            cx.notify();
        }
    }

    fn show_project_launcher(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        let Some(picker) = &mut self.project_picker else {
            return;
        };
        picker.switch_form(Form::Launch {
            root: root.clone(),
            repeat: None,
        });
        picker.finding_worktrees = true;
        let executor = cx.background_executor().clone();
        picker.worktree_scan = Some(cx.spawn(async move |view, cx| {
            let worktrees = executor
                .spawn(async move { project_worktrees(&root) })
                .await;
            let _ = view.update(cx, |view, cx| {
                if let Some(picker) = &mut view.project_picker {
                    picker.finding_worktrees = false;
                    picker.worktrees = worktrees;
                    if picker.input.is_empty() {
                        picker.select_worktree(0);
                    }
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    fn cancel_project_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .project_picker
            .as_ref()
            .is_some_and(|picker| picker.browsing)
        {
            return;
        }
        if let Some(picker) = &mut self.project_picker
            && !matches!(picker.form, Form::Select)
            && picker.repeat_agent().is_none()
        {
            picker.switch_form(Form::Select);
            cx.notify();
            return;
        }
        self.project_picker = None;
        self.focus_active(window, cx);
    }

    pub(super) fn project_picker_key(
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
                if let Some(directory) = &self.shell_directory {
                    let length =
                        picker.choices(&self.projects, directory).len();
                    picker.step_choice(forward, length);
                }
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

    fn activate_picker_control(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = &mut self.project_picker else {
            return;
        };
        match picker.control {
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
                    self.choose_project(selected, window, cx);
                }
            },
        }
    }

    fn choose_project(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(picker), Some(directory)) =
            (&mut self.project_picker, &self.shell_directory)
        else {
            return;
        };
        let choices = picker.choices(&self.projects, directory);
        match choices.get(index) {
            Some(Choice::Add) => {
                picker.switch_form(Form::Add);
                cx.notify();
            }
            Some(Choice::Project(root)) => {
                let root = (*root).to_owned();
                self.show_project_launcher(root, cx);
            }
            Some(Choice::Bombyx(vm)) => {
                let target = vm.target.clone();
                self.choose_bombyx_program(target, cx);
            }
            Some(Choice::LaunchDirectory(path)) => {
                let location = TabLocation {
                    directory: (*path).to_owned(),
                    ..Default::default()
                };
                self.open_project_tab(location, TabProgram::Shell, window, cx);
            }
            None => {}
        }
    }

    fn open_project_tab(
        &mut self,
        location: TabLocation,
        program: TabProgram,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.launch_terminal(
            TabLaunch::New(program),
            location.directory.clone(),
            window,
            cx,
            move |view, result, window, cx| match result {
                Ok(shell) => view.attach_tab(shell, location, window, cx),
                Err(error) => view.project_error(
                    format!("Could not start {}: {error}", program.label()),
                    cx,
                ),
            },
        );
    }

    fn launch_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = &self.project_picker else {
            return;
        };
        if picker.browsing {
            return;
        }
        let Form::Launch { root, .. } = &picker.form else {
            return;
        };
        if (picker.finding_worktrees && picker.input.is_empty())
            || (!picker.worktree_search.query.is_empty()
                && picker.filtered_worktrees().is_empty())
        {
            return;
        }
        let worktree = picker
            .selected_worktree
            .and_then(|index| picker.worktrees.get(index))
            .map(|tree| tree.path.as_path());
        let (mut location, program, folder) =
            if let Some(repeat) = picker.repeat_agent() {
                (
                    repeat.location.clone(),
                    repeat.program,
                    worktree.unwrap_or(&repeat.location.directory),
                )
            } else {
                (
                    TabLocation {
                        project: Some(root.clone()),
                        ..Default::default()
                    },
                    TabProgram::ALL[picker.selected],
                    worktree.unwrap_or_else(|| Path::new(&picker.input)),
                )
            };
        match project_launch_directory(root, folder) {
            Ok(directory) => {
                location.directory = directory;
                self.open_project_tab(location, program, window, cx);
            }
            Err(error) => self.project_error(
                format!("Could not use that folder: {error}"),
                cx,
            ),
        }
    }

    fn add_typed_project(&mut self, cx: &mut Context<Self>) {
        let (Some(picker), Some(directory)) =
            (&self.project_picker, &self.shell_directory)
        else {
            return;
        };
        if picker.browsing {
            return;
        }
        if picker.input.is_empty() {
            self.project_error("Enter or browse for a folder.".into(), cx);
            return;
        }
        let path = directory.join(&picker.input);
        self.add_project(&path, cx);
    }

    fn add_project(&mut self, path: &Path, cx: &mut Context<Self>) {
        let root = match project_root(path) {
            Ok(root) => root,
            Err(error) => {
                self.project_error(
                    format!("Could not use that folder: {error}"),
                    cx,
                );
                return;
            }
        };
        let store = self.project_store();
        if let Err(error) = self.projects.add(root.clone(), store.as_deref()) {
            self.project_error(format!("Could not save project: {error}"), cx);
            return;
        }
        self.show_project_launcher(root, cx);
    }

    pub(super) fn project_error(
        &mut self,
        error: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(picker) = &mut self.project_picker {
            picker.error = Some(error);
            picker
                .body_scroll
                .scroll_to_item(BodySection::Error as usize);
            cx.notify();
        }
    }

    fn browse_for_project(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = &mut self.project_picker else {
            return;
        };
        if picker.browsing {
            return;
        }
        picker.browsing = true;
        picker.error = None;
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Use folder".into()),
        });
        let view = cx.weak_entity();
        window
            .spawn(cx, async move |cx| {
                let result = paths.await;
                let _ = cx.update(|window, cx| {
                    let _ = view.update(cx, |view, cx| {
                        let Some(picker) = &mut view.project_picker else {
                            return;
                        };
                        picker.browsing = false;
                        picker.focus.focus(window, cx);
                        match result {
                            Ok(Ok(Some(paths))) => {
                                if let Some(path) = paths.first() {
                                    view.use_browsed_folder(path, cx);
                                }
                            }
                            Ok(Ok(None)) => {}
                            Ok(Err(error)) => view.project_error(
                                format!("Could not open folder picker: {error}"),
                                cx,
                            ),
                            Err(_) => view.project_error(
                                "Folder picker closed unexpectedly. Enter the path to continue.".into(),
                                cx,
                            ),
                        }
                        cx.notify();
                    });
                });
            })
            .detach();
        cx.notify();
    }

    fn use_browsed_folder(&mut self, path: &Path, cx: &mut Context<Self>) {
        let Some(picker) = &mut self.project_picker else {
            return;
        };
        match &picker.form {
            Form::Launch { root, .. } => {
                match project_launch_directory(root, path) {
                    Ok(directory) => {
                        picker.input = directory.to_string_lossy().into_owned();
                        picker.worktree_search = WorktreeSearch::default();
                        picker.selected_worktree = None;
                        picker.select_all = true;
                        picker.error = None;
                        picker.focus_control(Control::Input);
                    }
                    Err(error) => {
                        picker.error =
                            Some(format!("Could not use that folder: {error}"));
                    }
                }
            }
            Form::Add => self.add_project(path, cx),
            Form::Select | Form::Bombyx { .. } => {}
        }
    }

    pub(super) fn render_project_picker(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let colors = ui_colors(cx);
        let picker = self.project_picker.as_ref()?;
        let launch_directory = self.shell_directory.as_deref()?;
        let dialog_size = self
            .dialog_state(Kind::OpenTab)
            .fit(Kind::OpenTab.default_size(), window.viewport_size());
        let text_size = self.interface_style(cx).pixels();
        let body_height =
            (super::super::dialog::body_height(dialog_size.height, text_size)
                - text_size
                - px(36.))
            .max(px(1.));
        let show_details = body_height >= text_size * 3.;
        let (title, placeholder) = Self::picker_heading(picker);
        let list = match picker.form {
            Form::Select => self.project_choices(
                picker,
                launch_directory,
                body_height,
                show_details,
                cx,
            ),
            Form::Launch { .. } => {
                Self::worktree_choices(picker, body_height, show_details, cx)
            }
            Form::Add | Form::Bombyx { .. } => div(),
        };
        // The first item keeps later items in BodySection order.
        let body = div()
            .id("open-tab-body")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_2()
            .overflow_y_scroll()
            .track_scroll(&picker.body_scroll)
            .child(
                div().flex_none().children(match &picker.form {
                    Form::Launch { root, .. } => Some(
                        div()
                            .min_w_0()
                            .text_color(rgb(colors.muted))
                            .child(root.display().to_string()),
                    ),
                    _ => None,
                }),
            )
            .child(
                if picker.repeat_agent().is_none()
                    && !matches!(picker.form, Form::Bombyx { .. })
                {
                    Self::picker_input(picker, placeholder, cx)
                        .into_any_element()
                } else {
                    div().into_any_element()
                },
            )
            .child(list)
            .child(Self::program_choices(picker, body_height, cx))
            .child(Self::picker_actions(picker, body_height, cx))
            .children(
                picker
                    .bombyx
                    .error
                    .filter(|error| {
                        matches!(picker.form, Form::Bombyx { .. })
                            || matches!(picker.form, Form::Select)
                                && *error != bombyx::DiscoveryError::Missing
                    })
                    .map(|error| {
                        div()
                            .text_color(rgb(colors.muted))
                            .child(error.message())
                    }),
            )
            .children(picker.error.as_ref().map(|message| {
                div().text_color(rgb(colors.error)).child(message.clone())
            }));
        let card = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(8.))
            .line_height(text_size + px(8.))
            .p(px(12.))
            .child(body)
            .child(
                div()
                    .flex_none()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_color(rgb(colors.muted))
                    .child(if picker.resize_focused() {
                        "← → Width · ↑ ↓ Height"
                    } else {
                        "Tab to move · Arrows to choose · Enter to activate"
                    }),
            );

        Some(self.dialog(Kind::OpenTab, title, card, cx))
    }

    fn picker_heading(picker: &ProjectPicker) -> (String, &'static str) {
        match &picker.form {
            Form::Bombyx { location, .. } => {
                let target =
                    location.bombyx.as_ref().expect("Bombyx form has a target");
                (format!("{} · Bombyx · {}", target.name, target.host), "")
            }
            Form::Add => ("Add project".into(), "Folder path"),
            Form::Select => ("Open project".into(), "Search projects"),
            Form::Launch { root, .. } => picker.repeat_agent().map_or_else(
                || {
                    (
                        format!("Open tab · {}", project_name(root)),
                        "Project subfolder (optional)",
                    )
                },
                |repeat| {
                    (
                        format!(
                            "New {} session · {}",
                            repeat.program.label(),
                            project_name(root)
                        ),
                        "",
                    )
                },
            ),
        }
    }

    fn picker_input(
        picker: &ProjectPicker,
        placeholder: &'static str,
        cx: &Context<Self>,
    ) -> impl gpui::IntoElement {
        let colors = ui_colors(cx);
        let input = if picker.input.is_empty() {
            div().text_color(rgb(colors.muted)).child(placeholder)
        } else {
            div()
                .when(
                    picker.control == Control::Input && picker.select_all,
                    |div| div.bg(rgb(colors.hover)),
                )
                .child(picker.input.clone())
        };
        picker.outline(
            div()
                .id("open-tab-input")
                .flex_none()
                // The text can be measured before the scrolling body has a width.
                .whitespace_nowrap()
                .overflow_hidden()
                .rounded_md()
                .bg(rgb(colors.background))
                .px(px(10.))
                .py(px(6.))
                .on_click(cx.listener(|view, _, _, cx| {
                    if let Some(picker) = &mut view.project_picker {
                        picker.focus_control(Control::Input);
                        cx.notify();
                    }
                }))
                .child(input),
            Control::Input,
            colors.accent,
        )
    }

    fn picker_actions(
        picker: &ProjectPicker,
        height: Pixels,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let submit = match picker.form {
            Form::Select => None,
            Form::Add => Some("Save and continue"),
            Form::Launch { .. } => Some("Open tab"),
            Form::Bombyx { ref location, .. } => {
                let state = location
                    .bombyx
                    .as_ref()
                    .and_then(|target| {
                        super::bombyx_tabs::find_vm(
                            &picker.bombyx.projects,
                            target,
                        )
                    })
                    .map_or(State::Unknown, |vm| vm.state);
                Some(if picker.bombyx.scanning {
                    "Checking VM…"
                } else if state.needs_start() {
                    "Start & Open"
                } else {
                    "Open VM terminal"
                })
            }
        };
        let button = |control, label, id, shortcut| {
            picker.outline(
                settings::key_button(cx, id, label, shortcut)
                    .max_w_full()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .on_click(cx.listener(move |view, _, window, cx| {
                        if let Some(picker) = &mut view.project_picker {
                            picker.focus_control(control);
                            view.activate_picker_control(window, cx);
                            cx.notify();
                        }
                    })),
                control,
                ui_colors(cx).accent,
            )
        };
        div()
            .id("open-tab-actions")
            .flex()
            .flex_none()
            .flex_wrap()
            .gap_2()
            .max_h(height)
            .overflow_y_scroll()
            .track_scroll(&picker.action_scroll)
            .children(
                submit
                    .filter(|_| {
                        picker.repeat_agent().is_none()
                            && !matches!(picker.form, Form::Bombyx { .. })
                    })
                    .map(|_| {
                        button(
                            Control::Browse,
                            "Browse…",
                            "open-tab-browse",
                            BROWSE_SHORTCUT,
                        )
                    }),
            )
            .children(submit.map(|label| {
                button(
                    Control::Submit,
                    label,
                    "open-tab-submit",
                    "Enter when focused",
                )
            }))
            .child(button(
                Control::Back,
                if submit.is_some() && picker.repeat_agent().is_none() {
                    "Back"
                } else {
                    "Cancel"
                },
                "open-tab-back",
                "Esc",
            ))
    }

    fn program_choices(
        picker: &ProjectPicker,
        height: Pixels,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let colors = ui_colors(cx);
        div()
            .id("open-tab-programs")
            .flex()
            .flex_none()
            .flex_wrap()
            .gap_1()
            .max_h(height)
            .overflow_y_scroll()
            .track_scroll(&picker.program_scroll)
            .children(
                (matches!(
                    picker.form,
                    Form::Launch { .. }
                        | Form::Bombyx {
                            choose_program: true,
                            ..
                        }
                ) && picker.repeat_agent().is_none())
                .then_some(TabProgram::ALL)
                .into_iter()
                .flatten()
                .enumerate()
                .map(|(index, program)| {
                    let button = super::super::shortcut_tooltip(
                        settings::button(
                            cx,
                            ("tab-program", index),
                            program.label(),
                        )
                        .max_w_full()
                        .whitespace_nowrap()
                        .overflow_hidden(),
                        program.label(),
                        "Arrow keys when focused",
                    )
                    .when(picker.selected == index, |button| {
                        button.bg(rgb(colors.hover))
                    })
                    .on_click(cx.listener(
                        move |view, _, _, cx| {
                            if let Some(picker) = &mut view.project_picker {
                                picker.selected = index;
                                picker.focus_control(Control::Program);
                                picker.error = None;
                                cx.notify();
                            }
                        },
                    ));
                    if picker.selected == index {
                        picker.outline(button, Control::Program, colors.accent)
                    } else {
                        button.border_1().border_color(rgba(0))
                    }
                }),
            )
    }

    fn worktree_search_field(
        picker: &ProjectPicker,
        cx: &Context<Self>,
    ) -> impl gpui::IntoElement {
        let colors = ui_colors(cx);
        picker.outline(
            div()
                .id("worktree-search")
                .bg(rgb(colors.background))
                .rounded_md()
                .p_2()
                .whitespace_nowrap()
                .overflow_hidden()
                .child(if picker.worktree_search.query.is_empty() {
                    div()
                        .text_color(rgb(colors.muted))
                        .child("Search worktrees")
                } else {
                    div()
                        .when(
                            picker.control == Control::WorktreeSearch
                                && picker.worktree_search.select_all,
                            |div| div.bg(rgb(colors.hover)),
                        )
                        .child(picker.worktree_search.query.clone())
                })
                .on_click(cx.listener(|view, _, _, cx| {
                    if let Some(picker) = &mut view.project_picker {
                        picker.focus_control(Control::WorktreeSearch);
                        cx.notify();
                    }
                })),
            Control::WorktreeSearch,
            colors.accent,
        )
    }

    fn worktree_choices(
        picker: &ProjectPicker,
        height: Pixels,
        show_details: bool,
        cx: &Context<Self>,
    ) -> Div {
        let colors = ui_colors(cx);
        if picker.finding_worktrees {
            return div()
                .text_color(rgb(colors.muted))
                .child("Finding worktrees…");
        }
        if picker.worktrees.is_empty() {
            return div();
        }
        let focused = picker.worktree_index().unwrap_or(0);
        let matches = picker.filtered_worktrees();
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_1()
            .child(div().text_color(rgb(colors.muted)).child("Worktrees"))
            .child(Self::worktree_search_field(picker, cx))
            .when(matches.is_empty(), |div| div.child("No matching worktrees"))
            .child(
                div()
                    .id("worktree-choices")
                    .flex()
                    .flex_col()
                    .gap_1()
                    .max_h(height)
                    .overflow_y_scroll()
                    .track_scroll(&picker.worktree_scroll)
                    .children(matches.into_iter().map(|index| {
                        let tree = &picker.worktrees[index];
                        let folder = picker.worktree_folder(tree);
                        let selected = picker.selected_worktree == Some(index)
                            || (picker.selected_worktree.is_none()
                                && picker.input == folder);
                        let name = if folder.is_empty() {
                            "Project root".to_owned()
                        } else {
                            folder.into_owned()
                        };
                        let button = super::super::shortcut_tooltip(
                            settings::button(
                                cx,
                                ("project-worktree", index),
                                div().min_w_0().child(name),
                            ),
                            "Select worktree",
                            "Enter when focused",
                        )
                        .when(selected, |button| button.bg(rgb(colors.raised)))
                        .children(
                            tree.branch.as_ref().filter(|_| show_details).map(
                                |branch| {
                                    div()
                                        .min_w_0()
                                        .text_color(rgb(colors.muted))
                                        .child(branch.clone())
                                },
                            ),
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if let Some(picker) = &mut view.project_picker {
                                picker.select_worktree(index);
                                picker.focus_control(Control::Worktrees);
                                cx.notify();
                            }
                        }));
                        if focused == index {
                            picker.outline(
                                button,
                                Control::Worktrees,
                                colors.accent,
                            )
                        } else {
                            button.border_1().border_color(rgba(0))
                        }
                    })),
            )
    }

    fn project_choices(
        &self,
        picker: &ProjectPicker,
        launch_directory: &Path,
        height: Pixels,
        show_details: bool,
        cx: &Context<Self>,
    ) -> Div {
        div().flex().flex_col().flex_none().gap(px(8.)).child(
            div()
                .id("project-choices")
                .flex()
                .flex_col()
                .gap(px(4.))
                .min_h_0()
                .max_h(height)
                .overflow_y_scroll()
                .track_scroll(&picker.scroll)
                .children(
                    picker
                        .choices(&self.projects, launch_directory)
                        .into_iter()
                        .enumerate()
                        .scan(false, |bombyx_section, (index, choice)| {
                            let heading = matches!(choice, Choice::Bombyx(_))
                                && !*bombyx_section;
                            *bombyx_section |= heading;
                            Some((index, choice, heading))
                        })
                        .map(|(index, choice, heading)| {
                            self.project_choice(
                                picker,
                                index,
                                choice,
                                heading,
                                show_details,
                                cx,
                            )
                        }),
                ),
        )
    }
    fn project_choice(
        &self,
        picker: &ProjectPicker,
        index: usize,
        choice: Choice<'_>,
        heading: bool,
        show_details: bool,
        cx: &Context<Self>,
    ) -> Div {
        let colors = ui_colors(cx);
        let (name, path, color) = match choice {
            Choice::Project(path) => (
                project_name(path),
                Some(path),
                Some(self.projects.color(path)),
            ),
            Choice::LaunchDirectory(path) => {
                ("Launch directory".into(), Some(path), None)
            }
            Choice::Bombyx(vm) => (vm.target.name.clone().into(), None, None),
            Choice::Add => ("Add project…".into(), None, None),
        };
        let button = super::super::shortcut_tooltip(
            settings::button(
                cx,
                ("project-choice", index),
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .children(color.map(|color| {
                        div().size(px(9.)).rounded_full().bg(rgb(color.rgb()))
                    }))
                    .child(div().min_w_0().child(name.into_owned())),
            ),
            "Open project choice",
            "Enter when selected",
        );
        let row = if picker.selected == index {
            picker.outline(button, Control::Projects, colors.accent)
        } else {
            button.border_1().border_color(rgba(0))
        }
        .when(picker.selected == index, |div| div.bg(rgb(colors.raised)))
        .children(match choice {
            Choice::Bombyx(vm) => {
                Some(div().text_color(rgb(colors.muted)).child(format!(
                    "Bombyx · {} · {}",
                    vm.target.host,
                    vm.state.label()
                )))
            }
            _ => None,
        })
        .children(path.filter(|_| show_details).map(|path| {
            div()
                .min_w_0()
                .text_color(rgb(colors.muted))
                .child(path.to_string_lossy().into_owned())
        }))
        .on_click(cx.listener(move |view, _, window, cx| {
            view.choose_project(index, window, cx);
        }));
        div()
            .children(
                heading.then(|| {
                    div().text_color(rgb(colors.muted)).child("Bombyx")
                }),
            )
            .child(row)
    }
}
