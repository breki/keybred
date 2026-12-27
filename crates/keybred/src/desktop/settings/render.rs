use super::{
    Appearance, Context, Div, Field, Group, IntoElement, Panel, ProjectColor,
    SIZE_PRESETS, TerminalTheme, TerminalView, ThemePreference, action_button,
    button, div, key_button, project_name, px, relative, rgb, ui_colors,
};
use super::{button_with_hover, settings_size};
use gpui::prelude::FluentBuilder;
use gpui::{
    InteractiveElement, ParentElement, StatefulInteractiveElement, Styled,
};

impl TerminalView {
    pub(in crate::desktop) fn render_settings(
        &self,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let panel = self.settings.as_ref()?;
        let project_name = self
            .project
            .as_ref()
            .map(|project| project_name(&project.root).into_owned());
        let title = match (&project_name, panel.project_color) {
            (Some(name), Some(_)) => format!("{name} · Project appearance"),
            _ => "Settings".into(),
        };
        let text_size = panel.interface.pixels();
        let editor = div()
            .flex_1()
            .min_h_0()
            .flex()
            .capture_any_mouse_down(cx.listener(|view, _, _, cx| {
                if let Some(panel) = &mut view.settings
                    && std::mem::take(&mut panel.resize_focused)
                {
                    cx.notify();
                }
            }))
            .child(Self::settings_sidebar(panel, cx))
            .child(self.settings_page(panel, project_name.is_some(), cx));
        Some(
            super::super::dialog::Frame {
                target: (),
                state: panel.dialog_size,
                default: settings_size(),
                text_size,
                title: title.into(),
                header_actions: None,
                grip_focused: panel.resize_focused,
            }
            .render(editor, cx, |view, (), action, viewport, cx| {
                if let Some(panel) = &mut view.settings {
                    if let Some(action) = action {
                        panel.dialog_size.apply(
                            action,
                            settings_size(),
                            viewport,
                        );
                    } else {
                        panel.resize_focused = true;
                        panel.menu = None;
                    }
                    cx.notify();
                }
            })
            .text_size(text_size)
            .when_some(panel.interface.family.clone(), |div, family| {
                div.font_family(family)
            }),
        )
    }

    fn settings_sidebar(panel: &Panel, cx: &Context<Self>) -> Div {
        let colors = ui_colors(cx);
        let project = panel.project_color.is_some();
        let text_size = panel.interface.pixels();
        div()
            .w((text_size * 8.5).max(px(144.)))
            .max_w(relative(0.4))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(12.))
            .border_r_1()
            .border_color(rgb(colors.border))
            .children(
                [
                    (Group::Appearance, "Appearance", "Alt+1"),
                    (Group::Interface, "Interface", "Alt+2"),
                ]
                .into_iter()
                .filter(|(group, _, _)| !project || *group == Group::Appearance)
                .map(|(group, label, shortcut)| {
                    let button = button(
                        cx,
                        label,
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().text_ellipsis().child(label))
                            .children((!project).then(|| {
                                div()
                                    .text_color(rgb(colors.muted))
                                    .child(shortcut)
                            })),
                    );
                    (if project {
                        button
                    } else {
                        super::super::shortcut_tooltip(button, label, shortcut)
                    })
                    .bg(rgb(if panel.group == group {
                        colors.selected
                    } else {
                        colors.panel
                    }))
                    .on_click(cx.listener(
                        move |view, _, _, cx| view.select_group(group, cx),
                    ))
                }),
            )
    }

    fn settings_page(
        &self,
        panel: &Panel,
        has_project: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let colors = ui_colors(cx);
        let appearance = self.paint_cache.borrow().appearance.clone();
        let page = if panel.group == Group::Appearance {
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .when(has_project && panel.project_color.is_none(), |div| {
                    div.child(
                        action_button(
                            cx,
                            "project-appearance",
                            "Project appearance",
                            super::super::actions::Action::ProjectSettings,
                        )
                        .on_click(cx.listener(
                            |view, _, _, cx| {
                                view.open_appearance_settings(true, cx);
                            },
                        )),
                    )
                })
                .child(Self::appearance_fields(panel, &appearance, cx))
                .child(Self::appearance_preview(
                    &appearance,
                    self.model.borrow().theme,
                    cx,
                ))
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(Self::dropdown(panel, Field::Theme, "Theme", cx))
                .child(Self::dropdown(panel, Field::Family, "App font", cx))
                .child(Self::size_control(panel, "App font size", cx))
        };
        div()
            .id("terminal-settings")
            .flex_1()
            .min_w_0()
            .max_h_full()
            .overflow_y_scroll()
            .p(px(18.))
            .gap(px(12.))
            .flex()
            .flex_col()
            .child(page)
            .children(panel.error.as_ref().map(|error| {
                div().text_color(rgb(colors.error)).child(error.clone())
            }))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_between()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_color(rgb(colors.muted))
                            .child("Tab to switch · Space opens dropdowns"),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(
                                key_button(
                                    cx,
                                    "cancel-settings",
                                    "Cancel",
                                    "Esc",
                                )
                                .on_click(
                                    cx.listener(|view, _, _, cx| {
                                        view.cancel_settings(cx);
                                    }),
                                ),
                            )
                            .child(Self::save_button(cx)),
                    ),
            )
    }

    fn save_button(cx: &Context<Self>) -> impl IntoElement {
        let colors = ui_colors(cx);
        super::super::shortcut_tooltip(
            button_with_hover("save-settings", "Save", colors.accent_hover),
            "Save",
            "Enter",
        )
        .bg(rgb(colors.accent))
        .text_color(rgb(colors.on_accent))
        .on_click(cx.listener(|view, _, _, cx| view.save_settings(cx)))
    }

    fn appearance_fields(
        panel: &Panel,
        appearance: &Appearance,
        cx: &Context<Self>,
    ) -> Div {
        let row_pixels = f32::from(appearance.row_height(cx.text_system()));
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .when(panel.project_color.is_some(), |div| {
                div.child(Self::dropdown(
                    panel,
                    Field::Color,
                    "Project color",
                    cx,
                ))
                .child(Self::dropdown(
                    panel,
                    Field::FontSource,
                    "Font settings",
                    cx,
                ))
            })
            .when(panel.edits_font(), |div| {
                div.child(Self::dropdown(panel, Field::Family, "Font", cx))
                    .child(Self::size_control(panel, "Text size", cx))
                    .child(Self::spacing_control(
                        panel.field,
                        "Line height",
                        format!(
                            "{:.2}× · {row_pixels:.1} px",
                            f32::from(appearance.line_height) / 100.0
                        ),
                        cx,
                    ))
            })
    }

    fn appearance_preview(
        appearance: &Appearance,
        theme: TerminalTheme,
        cx: &Context<Self>,
    ) -> Div {
        div()
            .bg(rgb(theme.background))
            .text_color(rgb(theme.foreground))
            .rounded_md()
            .p(px(8.))
            .font_family(appearance.font.family.clone())
            .text_size(appearance.pixels())
            .line_height(appearance.row_height(cx.text_system()))
            .overflow_hidden()
            .child("Å A\u{0302} 0123 │ ~/project $\njp gy    │ ~/project $")
            .child(
                div().flex().flex_wrap().gap(px(10.)).children(
                    [
                        ("Info", 0x89_b4_fa),
                        ("OK", 0xa6_e3_a1),
                        ("Warning", 0xf9_e2_af),
                        ("Error", 0xf3_8b_a8),
                        ("Muted", 0x58_5b_70),
                    ]
                    .map(|(label, color)| {
                        div()
                            .text_color(rgb(
                                theme.readable_text(color, theme.background)
                            ))
                            .child(label)
                    }),
                ),
            )
    }

    fn spacing_control(
        selected: Field,
        label: &'static str,
        value: String,
        cx: &Context<Self>,
    ) -> Div {
        let colors = ui_colors(cx);
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().text_color(rgb(colors.muted)).child(label))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_row()
                    .gap(px(6.))
                    .border_1()
                    .rounded_md()
                    .p(px(2.))
                    .border_color(rgb(if selected == Field::Spacing {
                        colors.accent
                    } else {
                        colors.border
                    }))
                    .child(
                        super::super::shortcut_tooltip(
                            button(cx, "decrease-spacing", "−"),
                            "Decrease line height",
                            "Down when selected",
                        )
                        .on_click(cx.listener(
                            move |view, _, _, cx| {
                                view.adjust_setting(Field::Spacing, -1, cx);
                            },
                        )),
                    )
                    .child(
                        div().flex_1().min_w_0().text_ellipsis().child(value),
                    )
                    .child(
                        super::super::shortcut_tooltip(
                            button(cx, "increase-spacing", "+"),
                            "Increase line height",
                            "Up when selected",
                        )
                        .on_click(cx.listener(
                            move |view, _, _, cx| {
                                view.adjust_setting(Field::Spacing, 1, cx);
                            },
                        )),
                    ),
            )
    }

    fn dropdown(
        panel: &Panel,
        field: Field,
        label: &'static str,
        cx: &Context<Self>,
    ) -> Div {
        let colors = ui_colors(cx);
        let open = panel.field == field && panel.menu.is_some();
        let current = panel.selected_option(field, 0);
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().text_color(rgb(colors.muted)).child(label))
            .child(
                super::super::shortcut_tooltip(
                    button(
                        cx,
                        label,
                        Self::option_label(panel, field, current),
                    ),
                    label,
                    "Space when selected",
                )
                .flex()
                .items_center()
                .justify_between()
                .border_1()
                .border_color(rgb(if panel.field == field {
                    colors.accent
                } else {
                    colors.border
                }))
                .child(if open { "▴" } else { "▾" })
                .on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.toggle_menu(field, cx);
                    },
                )),
            )
            .children(
                panel
                    .menu
                    .filter(|_| open)
                    .map(|index| Self::options(panel, field, index, cx)),
            )
    }

    fn option_label(panel: &Panel, field: Field, index: usize) -> Div {
        let mut label = div().min_w_0().flex().gap(px(8.)).items_center();
        let text = match field {
            Field::Theme => ThemePreference::ALL[index].label().into(),
            Field::Color => {
                let color = ProjectColor::ALL[index];
                label = label.child(
                    div()
                        .flex_none()
                        .size(px(12.))
                        .rounded_sm()
                        .bg(rgb(color.rgb())),
                );
                color.label().into()
            }
            Field::FontSource => {
                ["Inherit global settings", "Override for this project"][index]
                    .into()
            }
            Field::Family if panel.group == Group::Interface => {
                index.checked_sub(1).map_or_else(
                    || "System default".into(),
                    |index| panel.interface_families[index].clone(),
                )
            }
            Field::Family => panel.families[index].family.to_string(),
            Field::Size => format!("{} px", SIZE_PRESETS[index]),
            Field::Spacing => unreachable!("line height has no dropdown"),
        };
        label.child(div().min_w_0().truncate().child(text))
    }

    fn size_control(
        panel: &Panel,
        label: &'static str,
        cx: &Context<Self>,
    ) -> Div {
        let colors = ui_colors(cx);
        let selected = panel.field == Field::Size;
        let entry = panel.size_entry();
        let value = entry.text.clone();
        let editor = button(
            cx,
            "size-entry",
            div().child(value).bg(rgb(
                if selected && entry.all_selected && panel.menu.is_none() {
                    colors.selected
                } else {
                    colors.panel
                },
            )),
        )
        .flex_1()
        .cursor_text()
        .on_click(cx.listener(|view, _, _, cx| {
            if let Some(panel) = &mut view.settings {
                panel.field = Field::Size;
                panel.menu = None;
                panel.size_entry_mut().select_all();
                cx.notify();
            }
        }));
        let trigger = button(
            cx,
            "size-dropdown",
            if selected && panel.menu.is_some() {
                "▴"
            } else {
                "▾"
            },
        )
        .on_click(
            cx.listener(|view, _, _, cx| view.toggle_menu(Field::Size, cx)),
        );
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().text_color(rgb(colors.muted)).child(label))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .border_1()
                    .rounded_md()
                    .p(px(2.))
                    .border_color(rgb(if selected {
                        colors.accent
                    } else {
                        colors.border
                    }))
                    .child(editor)
                    .child(div().text_color(rgb(colors.muted)).child("px"))
                    .child(trigger),
            )
            .children(
                panel
                    .menu
                    .filter(|_| selected)
                    .map(|index| Self::options(panel, Field::Size, index, cx)),
            )
            .children(entry.value().is_none().then(|| {
                div()
                    .text_color(rgb(colors.error))
                    .child("Enter a whole number from 8 to 36.")
            }))
    }

    fn options(
        panel: &Panel,
        field: Field,
        index: usize,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let colors = ui_colors(cx);
        let row_height = panel.interface.pixels() + px(10.);
        div()
            .id("settings-options")
            .h(if field == Field::FontSource {
                row_height * 2. + px(2.)
            } else {
                px(126.)
            })
            .flex_shrink_0()
            .overflow_y_scroll()
            .track_scroll(&panel.menu_scroll)
            .bg(rgb(colors.background))
            .rounded_md()
            .border_1()
            .border_color(rgb(colors.border))
            .children((0..panel.option_count(field)).map(|i| {
                super::super::shortcut_tooltip(
                    button(
                        cx,
                        ("settings-option", i),
                        Self::option_label(panel, field, i),
                    ),
                    "Choose option",
                    "Enter when selected",
                )
                .w_full()
                .h(row_height)
                .bg(rgb(if i == index {
                    colors.selected
                } else {
                    colors.background
                }))
                .on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.choose_option(field, i, cx);
                    },
                ))
            }))
    }
}
