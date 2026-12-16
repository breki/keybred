//! Project selection and folder entry for a new terminal tab.

use super::super::ui_colors;

use std::borrow::Cow;
use std::cell::Cell;
use std::path::{Path, PathBuf};

use gpui::prelude::FluentBuilder;
use gpui::{
    AppContext, Context, CursorStyle, Div, FocusHandle, InteractiveElement,
    IntoElement, Keystroke, MouseButton, ParentElement, PathPromptOptions,
    Pixels, Point, Render, ScrollHandle, Size, StatefulInteractiveElement,
    Styled, Task, Window, div, point, px, rgb, rgba, size,
};

use crate::projects::{
    Projects, Worktree, launch_directory as project_launch_directory,
    project_name, project_root, project_store, project_worktrees,
};
use crate::session::{TabLaunch, TabProgram};
use crate::workspace::TabLocation;

use super::{TerminalWindow, settings};

pub(super) struct ProjectPicker {
    focus: FocusHandle,
    control: Control,
    size: Size<Pixels>,
    body_scroll: ScrollHandle,
    scroll: ScrollHandle,
    worktree_scroll: ScrollHandle,
    program_scroll: ScrollHandle,
    action_scroll: ScrollHandle,
    worktrees: Vec<Worktree>,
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

struct RepeatAgent {
    location: TabLocation,
    program: TabProgram,
}

enum Form {
    Select,
    Add,
    Launch {
        root: PathBuf,
        repeat: Option<RepeatAgent>,
    },
}

#[derive(Clone, Copy)]
enum Choice<'a> {
    Project(&'a Path),
    Add,
    LaunchDirectory(&'a Path),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Input,
    Projects,
    Worktrees,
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

#[derive(Default)]
struct ResizePicker(Cell<Point<Pixels>>);

impl ResizePicker {
    fn size_at(
        &self,
        position: Point<Pixels>,
        viewport: Size<Pixels>,
    ) -> Size<Pixels> {
        // A centered dialog moves each edge by half the size change.
        let half = position - self.0.get();
        picker_size(viewport, size(half.x * 2., half.y * 2.))
    }
}

impl Render for ResizePicker {
    fn render(
        &mut self,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> impl gpui::IntoElement {
        div()
    }
}

fn picker_size(
    viewport: Size<Pixels>,
    requested: Size<Pixels>,
) -> Size<Pixels> {
    let available = |size: Pixels| (size - px(48.)).max(px(1.));
    let fit = |requested: Pixels, viewport: Pixels, minimum: Pixels| {
        let maximum = available(viewport);
        requested.clamp(minimum.min(maximum), maximum)
    };
    size(
        fit(requested.width, viewport.width, px(340.)),
        fit(requested.height, viewport.height, px(250.)),
    )
}

impl ProjectPicker {
    fn repeat_agent(&self) -> Option<&RepeatAgent> {
        match &self.form {
            Form::Launch { repeat, .. } => repeat.as_ref(),
            _ => None,
        }
    }

    fn controls(&self) -> &'static [Control] {
        use Control::{
            Back, Browse, Input, Program, Projects, Resize, Submit, Worktrees,
        };
        if self.repeat_agent().is_some() {
            return if self.worktrees.is_empty() {
                &[Submit, Back, Resize]
            } else {
                &[Worktrees, Submit, Back, Resize]
            };
        }
        match self.form {
            Form::Select => &[Input, Projects, Back, Resize],
            Form::Add => &[Input, Browse, Submit, Back, Resize],
            Form::Launch { .. } if self.worktrees.is_empty() => {
                &[Input, Program, Browse, Submit, Back, Resize]
            }
            Form::Launch { .. } => {
                &[Input, Worktrees, Program, Browse, Submit, Back, Resize]
            }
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
            Control::Worktrees => {
                self.worktree_scroll
                    .scroll_to_item(self.worktree_index().unwrap_or(0) + 1);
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
        &self,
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
        choices
    }

    fn edit(&mut self, text: Option<&str>) {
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
            self.worktree_scroll.scroll_to_item(index + 1);
        }
    }

    fn step_worktree(&mut self, forward: bool) {
        let current = self.worktree_index();
        let index = current.map_or(0, |index| {
            if forward {
                (index + 1).min(self.worktrees.len() - 1)
            } else {
                index.saturating_sub(1)
            }
        });
        self.select_worktree(index);
    }

    fn worktree_index(&self) -> Option<usize> {
        self.selected_worktree.or_else(|| {
            self.worktrees
                .iter()
                .position(|tree| self.worktree_folder(tree) == self.input)
        })
    }
}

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
        focus.focus(window);
        let mut picker = ProjectPicker {
            focus,
            control: Control::Input,
            size: size(px(560.), px(500.)),
            body_scroll: ScrollHandle::new(),
            scroll: ScrollHandle::new(),
            worktree_scroll: ScrollHandle::new(),
            program_scroll: ScrollHandle::new(),
            action_scroll: ScrollHandle::new(),
            worktrees: Vec::new(),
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
            picker.focus_control(Control::Worktrees);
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
        if (modifiers.control || modifiers.platform)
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
                "o" if !matches!(picker.form, Form::Select) => {
                    self.browse_for_project(window, cx);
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
                "enter" => self.activate_picker_control(window, cx),
                "space" if picker.control != Control::Input => {
                    self.activate_picker_control(window, cx);
                }
                "left" | "right" | "up" | "down" => {
                    self.project_picker_arrow(key, window);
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

    fn project_picker_arrow(&mut self, key: &str, window: &Window) {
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
            Control::Worktrees => picker.step_worktree(forward),
            Control::Program => {
                picker.step_choice(forward, TabProgram::ALL.len());
            }
            Control::Resize => {
                let viewport = window.viewport_size();
                let current = picker_size(viewport, picker.size);
                let delta = if forward { px(24.) } else { px(-24.) };
                let requested = if horizontal {
                    size(current.width + delta, current.height)
                } else {
                    size(current.width, current.height + delta)
                };
                picker.size = picker_size(viewport, requested);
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
            Control::Worktrees if picker.repeat_agent().is_some() => {
                self.launch_project(window, cx);
            }
            Control::Worktrees => {
                picker.select_worktree(picker.worktree_index().unwrap_or(0));
                picker.focus_control(Control::Program);
            }
            Control::Resize => {}
            _ => match picker.form {
                Form::Add => self.add_typed_project(cx),
                Form::Launch { .. } => self.launch_project(window, cx),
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
            Some(Choice::LaunchDirectory(path)) => {
                let location = TabLocation {
                    directory: (*path).to_owned(),
                    project: None,
                    agent: None,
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
        if picker.finding_worktrees && picker.input.is_empty() {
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

    fn project_error(&mut self, error: String, cx: &mut Context<Self>) {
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
                        picker.focus.focus(window);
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
            Form::Select => {}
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
        let dialog_size = picker_size(window.viewport_size(), picker.size);
        let text_size = self.interface_style(cx).pixels();
        let footer_height = text_size + px(18.);
        // The card uses 24px of padding, a 2px border and an 8px gap.
        let body_height =
            (dialog_size.height - footer_height - px(34.)).max(px(1.));
        let show_details = body_height >= text_size * 3.;
        let (heading, placeholder) = Self::picker_heading(picker, cx);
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
            Form::Add => div(),
        };
        // The heading is item zero. Keep later items in BodySection order.
        let body = div()
            .id("open-tab-body")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_2()
            .overflow_y_scroll()
            .track_scroll(&picker.body_scroll)
            .child(heading)
            .child(if picker.repeat_agent().is_none() {
                Self::picker_input(picker, placeholder, cx).into_any_element()
            } else {
                div().into_any_element()
            })
            .child(list)
            .child(Self::program_choices(picker, body_height, cx))
            .child(Self::picker_actions(picker, body_height, cx))
            .children(picker.error.as_ref().map(|message| {
                div().text_color(rgb(colors.error)).child(message.clone())
            }));
        let card = div()
            .id("open-tab-card")
            .w(dialog_size.width)
            .h(dialog_size.height)
            .flex()
            .flex_col()
            .gap(px(8.))
            .rounded_lg()
            .border_1()
            .border_color(rgb(colors.border))
            .bg(rgb(colors.panel))
            .text_color(rgb(colors.foreground))
            .line_height(text_size + px(8.))
            .p(px(12.))
            .child(body)
            .child(
                Self::resize_footer(picker, dialog_size, cx).h(footer_height),
            );

        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .justify_center()
                .items_center()
                .p(px(16.))
                .bg(rgba(0x11_11_1b_cc))
                .track_focus(&picker.focus)
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .child(card),
        )
    }

    fn picker_heading(
        picker: &ProjectPicker,
        cx: &Context<Self>,
    ) -> (Div, &'static str) {
        let colors = ui_colors(cx);
        let (title, placeholder) = match &picker.form {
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
        };
        let heading = div()
            .flex_none()
            .child(
                div()
                    .truncate()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(title),
            )
            .children(match &picker.form {
                Form::Launch { root, .. } => Some(
                    div()
                        .truncate()
                        .text_color(rgb(colors.muted))
                        .child(root.to_string_lossy().into_owned()),
                ),
                _ => None,
            });
        (heading, placeholder)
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
                .truncate()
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
        };
        let button = |control, label, id, shortcut| {
            picker.outline(
                settings::key_button(cx, id, label, shortcut)
                    .max_w_full()
                    .text_ellipsis()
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
            .children(submit.filter(|_| picker.repeat_agent().is_none()).map(
                |_| {
                    button(
                        Control::Browse,
                        "Browse…",
                        "open-tab-browse",
                        "Ctrl+O",
                    )
                },
            ))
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
                (matches!(picker.form, Form::Launch { .. })
                    && picker.repeat_agent().is_none())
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
                        .text_ellipsis(),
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

    fn resize_footer(
        picker: &ProjectPicker,
        dialog_size: Size<Pixels>,
        cx: &Context<Self>,
    ) -> Div {
        let colors = ui_colors(cx);
        let grip = picker.outline(
            settings::key_button(
                cx,
                "open-tab-resize",
                "Resize ↘",
                "Arrow keys when focused",
            )
            .cursor(CursorStyle::ResizeUpLeftDownRight)
            .on_click(cx.listener(|view, _, _, cx| {
                if let Some(picker) = &mut view.project_picker {
                    picker.focus_control(Control::Resize);
                    cx.notify();
                }
            }))
            .on_drag(ResizePicker::default(), move |drag, _, window, cx| {
                let pointer = window.mouse_position();
                drag.0.set(
                    pointer
                        - point(
                            dialog_size.width / 2.,
                            dialog_size.height / 2.,
                        ),
                );
                cx.new(|_| ResizePicker::default())
            })
            .on_drag_move(cx.listener(
                |view,
                 event: &gpui::DragMoveEvent<ResizePicker>,
                 window,
                 cx| {
                    if let Some(picker) = &mut view.project_picker {
                        picker.size = event.drag(cx).size_at(
                            event.event.position,
                            window.viewport_size(),
                        );
                        picker.focus_control(Control::Resize);
                        cx.notify();
                    }
                },
            )),
            Control::Resize,
            colors.accent,
        );
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_color(rgb(colors.muted))
                    .child(if picker.control == Control::Resize {
                        "← → Width · ↑ ↓ Height"
                    } else {
                        "Tab to move · Arrows to choose · Enter to activate"
                    }),
            )
            .child(grip.flex_none())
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
        div().flex().flex_col().flex_none().gap_1().child(
            div()
                .id("worktree-choices")
                .flex()
                .flex_col()
                .gap_1()
                .max_h(height)
                .overflow_y_scroll()
                .track_scroll(&picker.worktree_scroll)
                .child(div().text_color(rgb(colors.muted)).child("Worktrees"))
                .children(picker.worktrees.iter().enumerate().map(
                    |(index, tree)| {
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
                                div().truncate().child(name),
                            ),
                            "Select worktree",
                            "Enter when focused",
                        )
                        .when(selected, |button| button.bg(rgb(colors.raised)))
                        .children(
                            tree.branch.as_ref().filter(|_| show_details).map(
                                |branch| {
                                    div()
                                        .truncate()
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
                    },
                )),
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
        let colors = ui_colors(cx);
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
                        .map(|(index, choice)| {
                            let (name, path, color) = match choice {
                                Choice::Project(path) => (
                                    project_name(path),
                                    Some(path),
                                    Some(self.projects.color(path)),
                                ),
                                Choice::LaunchDirectory(path) => (
                                    "Launch directory".into(),
                                    Some(path),
                                    None,
                                ),
                                Choice::Add => {
                                    ("Add project…".into(), None, None)
                                }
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
                                            div()
                                                .size(px(9.))
                                                .rounded_full()
                                                .bg(rgb(color.rgb()))
                                        }))
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .child(name.into_owned()),
                                        ),
                                ),
                                "Open project choice",
                                "Enter when selected",
                            );
                            if picker.selected == index {
                                picker.outline(
                                    button,
                                    Control::Projects,
                                    colors.accent,
                                )
                            } else {
                                button.border_1().border_color(rgba(0))
                            }
                            .when(picker.selected == index, |div| {
                                div.bg(rgb(colors.raised))
                            })
                            .children(path.filter(|_| show_details).map(
                                |path| {
                                    div()
                                        .truncate()
                                        .text_color(rgb(colors.muted))
                                        .child(
                                            path.to_string_lossy().into_owned(),
                                        )
                                },
                            ))
                            .on_click(cx.listener(
                                move |view, _, window, cx| {
                                    view.choose_project(index, window, cx);
                                },
                            ))
                        }),
                ),
        )
    }
}
