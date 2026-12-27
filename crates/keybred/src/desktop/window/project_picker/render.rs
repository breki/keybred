use super::{
    BROWSE_SHORTCUT, Choice, Context, Control, Div, Form, IntoElement, Kind,
    Path, Pixels, ProjectPicker, State, TabProgram, TerminalWindow, Window,
    bombyx, div, project_name, px, rgb, rgba, settings, ui_colors,
};
use crate::desktop::dialog::body_height;
use gpui::prelude::FluentBuilder;
use gpui::{
    AppContext, InteractiveElement, ParentElement, Stateful,
    StatefulInteractiveElement, Styled,
};

fn control_button(
    button: Stateful<Div>,
    control: Control,
    cx: &Context<TerminalWindow>,
) -> Stateful<Div> {
    button
        .max_w_full()
        .whitespace_nowrap()
        .overflow_hidden()
        .on_click(cx.listener(move |view, _, window, cx| {
            if let Some(picker) = &mut view.project_picker {
                picker.focus_control(control);
                view.activate_picker_control(window, cx);
                cx.notify();
            }
        }))
}

impl ProjectPicker {
    pub(in crate::desktop::window) fn header_actions(
        &self,
        directory: &Path,
        text_size: Pixels,
        icons_only: bool,
        cx: &Context<TerminalWindow>,
    ) -> Option<Div> {
        if !matches!(self.form, Form::Select) {
            return None;
        }
        let colors = ui_colors(cx);
        let button = |control, id, label: Div| {
            control_button(settings::button(cx, id, label), control, cx)
                .flex_none()
                .px_1()
                .py_0()
                .text_size((text_size - px(2.)).max(px(8.)))
                .border_1()
                .border_color(rgb(if self.control == control {
                    colors.accent
                } else {
                    colors.border
                }))
        };
        let path = directory.display().to_string();
        Some(
            div()
                .flex()
                .flex_wrap()
                .gap_1()
                .max_w_full()
                .child(
                    button(
                        Control::AddProject,
                        "open-tab-add",
                        div().child(if icons_only {
                            "+"
                        } else {
                            "+ Add project…"
                        }),
                    )
                    .tooltip(|_, cx| {
                        cx.new(|_| {
                            crate::desktop::Tooltip("Add project…".into())
                        })
                        .into()
                    }),
                )
                .child(
                    button(
                        Control::LaunchDirectory,
                        "open-tab-launch-directory",
                        settings::icon_label(
                            cx,
                            if icons_only { "" } else { "Launch directory" },
                            crate::desktop::icons::SHELL,
                        ),
                    )
                    .tooltip(move |_, cx| {
                        cx.new(|_| {
                            crate::desktop::Tooltip(format!(
                                "Launch directory · {path}"
                            ))
                        })
                        .into()
                    }),
                ),
        )
    }
}

impl TerminalWindow {
    pub(in crate::desktop::window) fn render_project_picker(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let colors = ui_colors(cx);
        let picker = self.project_picker.as_ref()?;
        let directory = self.shell_directory.as_deref()?;
        let dialog_size = self
            .dialog_state(Kind::OpenTab)
            .fit(Kind::OpenTab.default_size(), window.viewport_size());
        let text_size = self.interface_style(cx).pixels();
        let compact = dialog_size.height < (text_size * 10.).max(px(240.));
        let icons_only = dialog_size.height < text_size * 10.
            && dialog_size.width < text_size * 24.;
        let header =
            picker.header_actions(directory, text_size, icons_only, cx);
        let padding = if compact { px(4.) } else { px(36.) };
        let body_height =
            (body_height(dialog_size.height, text_size) - text_size - padding)
                .max(px(1.));
        let show_details = body_height >= text_size * 3.;
        let (title, placeholder) = Self::picker_heading(picker);
        let list = match picker.form {
            Form::Select => {
                self.project_choices(picker, body_height, show_details, cx)
            }
            Form::Launch { .. } => {
                Self::worktree_choices(picker, body_height, show_details, cx)
            }
            Form::Add | Form::Bombyx { .. } => div(),
        };
        // BodySection scroll targets start at index one. Reserve index zero
        // for the launch folder even when this form has no folder to show.
        let body = div()
            .id("open-tab-body")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(if compact { px(4.) } else { px(8.) })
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
                    Self::picker_input(picker, placeholder, compact, cx)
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
            .line_height(if compact {
                text_size
            } else {
                text_size + px(8.)
            })
            .px(px(12.))
            .py(if compact { px(2.) } else { px(12.) })
            .child(body)
            .children((!compact).then(|| Self::picker_hint(picker, cx)));

        Some(self.dialog_with_header(Kind::OpenTab, title, card, header, cx))
    }

    fn picker_hint(picker: &ProjectPicker, cx: &Context<Self>) -> Div {
        div()
            .flex_none()
            .whitespace_nowrap()
            .overflow_hidden()
            .text_color(rgb(ui_colors(cx).muted))
            .child(if picker.resize_focused() {
                "← → Width · ↑ ↓ Height"
            } else {
                "Tab to move · Arrows to choose · Enter to activate"
            })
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
        compact: bool,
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
                .py(if compact { px(0.) } else { px(6.) })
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
                        super::super::bombyx_tabs::find_vm(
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
                control_button(
                    settings::key_button(cx, id, label, shortcut),
                    control,
                    cx,
                ),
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
                    let button = super::super::super::shortcut_tooltip(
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
                        let button = super::super::super::shortcut_tooltip(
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
        height: Pixels,
        show_details: bool,
        cx: &Context<Self>,
    ) -> Div {
        let choices = picker.choices(&self.projects);
        if choices.is_empty() {
            return picker.outline(
                div()
                    .text_color(rgb(ui_colors(cx).muted))
                    .min_h(self.interface_style(cx).pixels() + px(2.))
                    .truncate()
                    .child("No matching projects"),
                Control::Projects,
                ui_colors(cx).accent,
            );
        }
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
                    choices
                        .into_iter()
                        .enumerate()
                        .scan(false, |bombyx_section, (index, choice)| {
                            let heading = show_details
                                && matches!(choice, Choice::Bombyx(_))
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
            Choice::Bombyx(vm) => (vm.target.name.clone().into(), None, None),
        };
        let label = if show_details {
            name.into_owned()
        } else {
            choice.compact_label()
        };
        let tooltip = match choice {
            Choice::Project(path) => path.display().to_string(),
            Choice::Bombyx(vm) => format!(
                "{} · {} · {}",
                vm.target.name,
                vm.target.host,
                vm.state.label()
            ),
        };
        let button = settings::button(
            cx,
            ("project-choice", index),
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .children(color.map(|color| {
                    div().size(px(9.)).rounded_full().bg(rgb(color.rgb()))
                }))
                .child(
                    div()
                        .min_w_0()
                        .when(!show_details, Styled::truncate)
                        .child(label),
                ),
        )
        .tooltip(move |_, cx| {
            cx.new(|_| crate::desktop::Tooltip(tooltip.clone())).into()
        })
        .when(!show_details, Styled::py_0);
        let row = if picker.selected == index {
            picker.outline(button, Control::Projects, colors.accent)
        } else {
            button.border_1().border_color(rgba(0))
        }
        .when(picker.selected == index, |div| div.bg(rgb(colors.raised)))
        .children(match choice {
            Choice::Bombyx(vm) if show_details => {
                Some(div().text_color(rgb(colors.muted)).child(format!(
                    "Bombyx · {} · {}",
                    vm.target.host,
                    vm.state.label()
                )))
            }
            Choice::Project(_) | Choice::Bombyx(_) => None,
        })
        .children(path.filter(|_| show_details).map(|path| {
            div()
                .min_w_0()
                .text_color(rgb(colors.muted))
                .child(path.to_string_lossy().into_owned())
        }))
        .on_click(cx.listener(move |view, _, _, cx| {
            view.choose_project(index, cx);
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
