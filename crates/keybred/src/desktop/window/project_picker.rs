//! Project selection and folder entry for a new terminal tab.

use super::super::ui_colors;

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use gpui::{
    Context, Div, FocusHandle, IntoElement, Keystroke, PathPromptOptions,
    Pixels, ScrollHandle, Styled, Task, Window, div, point, px, rgb, rgba,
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

mod discovery;
mod input;
mod render;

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
}

impl Choice<'_> {
    fn compact_label(self) -> String {
        match self {
            Self::Project(path) => {
                let name = project_name(path);
                match path.parent().and_then(Path::file_name) {
                    Some(parent) => {
                        format!("{}/{name}", parent.to_string_lossy())
                    }
                    None => name.into_owned(),
                }
            }
            Self::Bombyx(vm) => {
                format!("{} · {}", vm.target.name, vm.target.host)
            }
        }
    }
}

fn project_matches<'a>(
    projects: &'a Projects,
    vms: &'a [Vm],
    input: &str,
) -> Vec<Choice<'a>> {
    let query = input.trim().to_lowercase();
    let remote = vms.iter().filter(|vm| {
        vm.target.name.to_lowercase().contains(&query)
            || vm.target.host.to_lowercase().contains(&query)
    });
    projects
        .matching(input)
        .map(Choice::Project)
        .chain(remote.map(Choice::Bombyx))
        .collect()
}

#[test]
fn compact_project_rows_distinguish_paths_and_hosts() {
    let first = Path::new("client-a/api");
    let second = Path::new("client-b/api");
    assert_eq!(Choice::Project(first).compact_label(), "client-a/api");
    assert_eq!(Choice::Project(second).compact_label(), "client-b/api");
    let vm = Vm {
        target: bombyx::Target {
            name: "api".into(),
            host: "dev".into(),
            program: TabProgram::Shell,
        },
        state: State::Running,
    };
    assert_eq!(Choice::Bombyx(&vm).compact_label(), "api · dev");
}

#[test]
fn project_search_only_lists_local_and_bombyx_projects() {
    let mut projects = Projects::default();
    let root = std::env::temp_dir().join("keybred-local");
    projects.add(root.clone(), None).unwrap();
    let remote = Vm {
        target: bombyx::Target {
            name: "remote".into(),
            host: "dev-host".into(),
            program: TabProgram::Shell,
        },
        state: State::Running,
    };
    let vms = [remote];
    assert!(matches!(
        project_matches(&projects, &vms, "").as_slice(),
        [Choice::Project(path), Choice::Bombyx(_)] if *path == root
    ));
    assert!(matches!(
        project_matches(&projects, &vms, " DEV-HOST ").as_slice(),
        [Choice::Bombyx(_)]
    ));
    assert!(project_matches(&projects, &vms, "missing").is_empty());
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    AddProject,
    LaunchDirectory,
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
            Form::Select => &[
                Control::AddProject,
                Control::LaunchDirectory,
                Input,
                Projects,
                Back,
                Resize,
            ],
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
            Control::AddProject
            | Control::LaunchDirectory
            | Control::Resize => {
                return;
            }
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

    fn choices<'a>(&'a self, projects: &'a Projects) -> Vec<Choice<'a>> {
        project_matches(projects, &self.bombyx.projects, &self.input)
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

    fn choose_project(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(picker) = &self.project_picker else {
            return;
        };
        let choices = picker.choices(&self.projects);
        match choices.get(index) {
            Some(Choice::Project(root)) => {
                let root = (*root).to_owned();
                self.show_project_launcher(root, cx);
            }
            Some(Choice::Bombyx(vm)) => {
                let target = vm.target.clone();
                self.choose_bombyx_program(target, cx);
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
}
