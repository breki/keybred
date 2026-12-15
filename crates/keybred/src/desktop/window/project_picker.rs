//! Project selection and folder entry for a new terminal tab.

use super::super::ui_colors;

use std::path::{Path, PathBuf};

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Div, FocusHandle, InteractiveElement, Keystroke, MouseButton,
    ParentElement, PathPromptOptions, ScrollHandle, StatefulInteractiveElement,
    Styled, Window, div, px, rgb, rgba,
};

use crate::projects::{
    Projects, launch_directory as project_launch_directory, project_name,
    project_root, project_store,
};
use crate::session::TabProgram;
use crate::workspace::TabLocation;

use super::{TerminalWindow, settings};

pub(super) struct ProjectPicker {
    focus: FocusHandle,
    scroll: ScrollHandle,
    input: String,
    selected: usize,
    select_all: bool,
    form: Form,
    browsing: bool,
    error: Option<String>,
}

enum Form {
    Select,
    Add,
    Launch(PathBuf),
}

#[derive(Clone, Copy)]
enum Choice<'a> {
    Project(&'a Path),
    Add,
    LaunchDirectory(&'a Path),
}

impl ProjectPicker {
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
        if let Some(picker) = &mut self.project_picker {
            picker.switch_form(Form::Launch(root));
        }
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
        self.project_picker = Some(ProjectPicker {
            focus,
            scroll: ScrollHandle::new(),
            input: String::new(),
            selected: 0,
            select_all: false,
            form: Form::Select,
            browsing: false,
            error,
        });
        cx.notify();
    }

    fn project_store(&self) -> Option<PathBuf> {
        self.preferences_path.as_deref().map(project_store)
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
        if modifiers.control || modifiers.platform {
            match key {
                "a" => picker.select_all = true,
                "v" => {
                    if let Some(text) =
                        cx.read_from_clipboard().and_then(|item| item.text())
                    {
                        picker.edit(Some(&text));
                    }
                }
                "o" if !matches!(picker.form, Form::Select) => {
                    self.browse_for_project(window, cx);
                }
                _ => return,
            }
        } else if !modifiers.alt {
            match key {
                "escape" => self.cancel_project_picker(window, cx),
                "enter" => match picker.form {
                    Form::Add => self.add_typed_project(cx),
                    Form::Launch(_) => self.launch_project(window, cx),
                    Form::Select => {
                        let selected = picker.selected;
                        self.choose_project(selected, window, cx);
                    }
                },
                "up" | "down" | "tab" => {
                    let length = match (&picker.form, &self.shell_directory) {
                        (Form::Launch(_), _) => TabProgram::ALL.len(),
                        (Form::Select, Some(directory)) => {
                            picker.choices(&self.projects, directory).len()
                        }
                        _ => return,
                    };
                    if key == "up" || (key == "tab" && modifiers.shift) {
                        picker.selected = picker.selected.saturating_sub(1);
                    } else {
                        picker.selected = (picker.selected + 1).min(length - 1);
                    }
                    picker.scroll.scroll_to_item(picker.selected);
                }
                "backspace" => picker.edit(None),
                _ => {
                    if let Some(text) = stroke.key_char.as_deref() {
                        picker.edit(Some(text));
                    }
                }
            }
        }
        cx.notify();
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
                picker.switch_form(Form::Launch((*root).to_owned()));
                cx.notify();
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
        if let Err(error) = self.start_tab(location, program, window, cx) {
            self.project_error(
                format!("Could not start {}: {error}", program.label()),
                cx,
            );
        }
    }

    fn launch_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = &self.project_picker else {
            return;
        };
        if picker.browsing {
            return;
        }
        let Form::Launch(root) = &picker.form else {
            return;
        };
        match project_launch_directory(root, Path::new(&picker.input)) {
            Ok(directory) => {
                let location = TabLocation {
                    directory,
                    project: Some(root.clone()),
                    agent: None,
                };
                let program = TabProgram::ALL[picker.selected];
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
        if let Some(picker) = &mut self.project_picker {
            picker.switch_form(Form::Launch(root));
            cx.notify();
        }
    }

    fn project_error(&mut self, error: String, cx: &mut Context<Self>) {
        if let Some(picker) = &mut self.project_picker {
            picker.error = Some(error);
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
            Form::Launch(root) => match project_launch_directory(root, path) {
                Ok(directory) => {
                    picker.input = directory.to_string_lossy().into_owned();
                    picker.select_all = true;
                    picker.error = None;
                }
                Err(error) => {
                    picker.error =
                        Some(format!("Could not use that folder: {error}"));
                }
            },
            Form::Add => self.add_project(path, cx),
            Form::Select => {}
        }
    }

    pub(super) fn render_project_picker(
        &self,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let colors = ui_colors(cx);
        let picker = self.project_picker.as_ref()?;
        let text_size = self.interface_style(cx).pixels();
        let launch_directory = self.shell_directory.as_deref()?;
        let (title, placeholder) = match &picker.form {
            Form::Add => ("Add project".into(), "Folder path"),
            Form::Select => ("Open project".into(), "Search projects"),
            Form::Launch(root) => (
                format!("Open tab · {}", project_name(root)),
                "Project subfolder (optional)",
            ),
        };
        let input = if picker.input.is_empty() {
            div().text_color(rgb(colors.muted)).child(placeholder)
        } else {
            div()
                .when(picker.select_all, |div| div.bg(rgb(colors.hover)))
                .child(picker.input.clone())
        };
        let card = div()
            .w_full()
            .max_w(px(560.))
            .max_h_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .rounded_lg()
            .border_1()
            .border_color(rgb(colors.border))
            .bg(rgb(colors.panel))
            .text_color(rgb(colors.foreground))
            .p(px(16.))
            .child(div().text_size(text_size + px(4.)).child(title))
            .children(match &picker.form {
                Form::Launch(root) => Some(
                    div().truncate().child(root.to_string_lossy().into_owned()),
                ),
                _ => None,
            })
            .child(
                div()
                    .flex_none()
                    .overflow_hidden()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(colors.accent))
                    .bg(rgb(colors.background))
                    .px(px(10.))
                    .py(px(8.))
                    .child(input),
            )
            .child(match picker.form {
                Form::Add => Self::add_project_controls(text_size, cx),
                Form::Select => {
                    self.project_choices(picker, launch_directory, cx)
                }
                Form::Launch(_) => Self::launch_controls(picker, text_size, cx),
            })
            .children(picker.error.as_ref().map(|message| {
                div().text_color(rgb(colors.error)).child(message.clone())
            }));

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

    fn add_project_controls(
        text_size: gpui::Pixels,
        cx: &Context<Self>,
    ) -> Div {
        let colors = ui_colors(cx);
        div()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(
                        settings::button(cx, "project-browse", "Browse…")
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.browse_for_project(window, cx);
                            })),
                    )
                    .child(
                        settings::button(
                            cx,
                            "project-add-open",
                            "Save and continue",
                        )
                        .on_click(cx.listener(
                            |view, _, _, cx| {
                                view.add_typed_project(cx);
                            },
                        )),
                    )
                    .child(
                        settings::button(cx, "project-back", "Back").on_click(
                            cx.listener(|view, _, window, cx| {
                                view.cancel_project_picker(window, cx);
                            }),
                        ),
                    ),
            )
            .child(
                div()
                    .text_size(text_size - px(2.))
                    .text_color(rgb(colors.muted))
                    .child("Enter to continue · Ctrl+O to browse"),
            )
    }

    fn launch_controls(
        picker: &ProjectPicker,
        text_size: gpui::Pixels,
        cx: &Context<Self>,
    ) -> Div {
        let colors = ui_colors(cx);
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().flex().flex_wrap().gap(px(6.)).children(
                TabProgram::ALL.into_iter().enumerate().map(
                    |(index, program)| {
                        settings::button(
                            cx,
                            ("tab-program", index),
                            program.label(),
                        )
                        .when(picker.selected == index, |button| {
                            button.bg(rgb(colors.hover))
                        })
                        .on_click(cx.listener(
                            move |view, _, _, cx| {
                                if let Some(picker) = &mut view.project_picker {
                                    picker.selected = index;
                                    picker.error = None;
                                    cx.notify();
                                }
                            },
                        ))
                    },
                ),
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(
                        settings::button(cx, "launch-browse", "Browse…").on_click(
                            cx.listener(|view, _, window, cx| {
                                view.browse_for_project(window, cx);
                            }),
                        ),
                    )
                    .child(
                        settings::button(cx, "launch-open", "Open tab").on_click(
                            cx.listener(|view, _, window, cx| {
                                view.launch_project(window, cx);
                            }),
                        ),
                    )
                    .child(settings::button(cx, "launch-back", "Back").on_click(
                        cx.listener(|view, _, window, cx| {
                            view.cancel_project_picker(window, cx);
                        }),
                    )),
            )
            .child(div().text_size(text_size - px(2.)).text_color(rgb(colors.muted)).child(
                "↑ ↓ to choose a program · Enter to open · Ctrl+O to browse",
            ))
    }

    fn project_choices(
        &self,
        picker: &ProjectPicker,
        launch_directory: &Path,
        cx: &Context<Self>,
    ) -> Div {
        let colors = ui_colors(cx);
        let secondary_size = self.interface_style(cx).pixels() - px(2.);
        div()
            .flex()
            .flex_col()
            .min_h_0()
            .gap(px(8.))
            .child(
                div()
                    .id("project-choices")
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .min_h_0()
                    .max_h(px(320.))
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
                                        .child(name.into_owned()),
                                )
                                .when(picker.selected == index, |div| {
                                    div.bg(rgb(colors.raised))
                                })
                                .children(path.map(|path| {
                                    div()
                                        .truncate()
                                        .text_size(secondary_size)
                                        .text_color(rgb(colors.muted))
                                        .child(
                                            path.to_string_lossy().into_owned(),
                                        )
                                }))
                                .on_click(
                                    cx.listener(move |view, _, window, cx| {
                                        view.choose_project(index, window, cx);
                                    }),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .text_size(secondary_size)
                    .text_color(rgb(colors.muted))
                    .child("↑ ↓ to select · Enter to open · Esc to cancel"),
            )
    }
}
