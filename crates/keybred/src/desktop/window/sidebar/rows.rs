use super::{
    Action, Context, Div, DragLabel, ProjectKey, Row, RowKey, SIDEBAR_ACTIONS,
    SidebarGroup, TabBadge, Target, TerminalDrag, TerminalWindow, div,
    project_name, px, rgb, settings, tab_icon, ui_colors, with_provider_icon,
};
use gpui::AppContext;
use gpui::{
    InteractiveElement, ParentElement, StatefulInteractiveElement, Styled,
};

impl TerminalWindow {
    pub(super) fn sidebar_header(&self, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .flex_wrap()
            .pl(px(8.))
            .child(div().min_w_0().flex_1().truncate().child("Projects"))
            .children(
                SIDEBAR_ACTIONS
                    .into_iter()
                    .zip(["+", "Layout", "…", "?", "‹"])
                    .enumerate()
                    .map(|(index, (action, label))| {
                        let id = ("sidebar-toolbar", index);
                        let button = if action == Action::Layout {
                            settings::button(cx, id, label)
                        } else {
                            settings::action_button(cx, id, label, action)
                        };
                        self.focus_control(
                            button.px_1().on_click(cx.listener(
                                move |view, _, window, cx| {
                                    view.run_action(action, window, cx);
                                },
                            )),
                            &Target::Toolbar(action),
                            cx,
                        )
                    }),
            )
    }

    pub(super) fn sidebar_row(
        &self,
        index: usize,
        row: &Row,
        cx: &Context<Self>,
    ) -> Div {
        let colors = ui_colors(cx);
        let active = matches!(row, Row::Terminal(id) if self.tabs.active_id() == Some(*id));
        let key = row.key();
        let selected =
            self.sidebar_selection.as_ref() == Some(&Target::Row(key.clone()));
        let content = match row {
            Row::OpenProject { group, needs_input } => {
                self.open_project_row(group, *needs_input, colors)
            }
            Row::Terminal(id) => self.terminal_row(*id, cx),
            Row::SavedProjects => div()
                .mt(px(8.))
                .border_t_1()
                .border_color(rgb(colors.border))
                .pt(px(6.))
                .text_color(rgb(colors.muted))
                .child(if self.sidebar.saved_collapsed {
                    "▸ Saved projects"
                } else {
                    "▾ Saved projects"
                }),
            Row::SavedProject(root) => div()
                .pl(px(13.))
                .truncate()
                .child(project_name(root).into_owned()),
            Row::SavedBombyx(project) => {
                remote_project_label(project, colors).pl(px(13.))
            }
        };
        let remove = match &key {
            RowKey::OpenProject(SidebarGroup::Local(Some(root)))
            | RowKey::SavedProject(root) => Some(root.clone()),
            _ => None,
        };
        let row = self
            .focus_control(
                div().id(("sidebar-row", index)),
                &Target::Row(key.clone()),
                cx,
            )
            .flex_1()
            .min_w_0()
            .px(px(5.))
            .py(px(2.))
            .rounded_md()
            .bg(rgb(if selected {
                colors.selected
            } else if active {
                colors.subtle
            } else {
                colors.panel
            }))
            .hover(|style| style.bg(rgb(colors.hover)))
            .on_click(cx.listener(move |view, _, window, cx| {
                view.activate_sidebar(key.clone(), window, cx);
            }))
            .child(content);
        div()
            .child(row)
            .children(remove.map(|root| {
                let button = super::super::super::shortcut_tooltip(
                    settings::button(cx, ("remove-project", index), "−"),
                    "Remove saved project",
                    "Enter when focused",
                );
                self.focus_control(
                    button,
                    &Target::RemoveProject(root.clone()),
                    cx,
                )
                .on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.ask_remove_project(root.clone(), cx);
                    },
                ))
            }))
            .flex()
            .items_center()
    }

    fn open_project_row(
        &self,
        group: &SidebarGroup,
        needs_input: bool,
        colors: super::super::super::UiColors,
    ) -> Div {
        let collapsed = self.sidebar.collapsed.contains(group);
        let arrow = if collapsed { "▸" } else { "▾" };
        let label = match group {
            SidebarGroup::Local(Some(path)) => div()
                .truncate()
                .text_color(rgb(crate::terminal::readable_text(
                    self.projects.color(path).rgb(),
                    colors.selected,
                )))
                .child(project_name(path).into_owned()),
            SidebarGroup::Local(None) => {
                div().truncate().child("No local project")
            }
            SidebarGroup::Bombyx(project) => {
                remote_project_label(project, colors)
            }
        };
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(div().flex_none().child(arrow))
            .child(label.min_w_0())
            .child(div().flex_1())
            .children(needs_input.then(|| {
                tab_icon(
                    super::super::icons::NEEDS_INPUT,
                    colors.attention,
                    px(14.),
                )
            }))
    }

    fn terminal_row(&self, id: usize, cx: &Context<Self>) -> Div {
        let colors = ui_colors(cx);
        let Some(tab) = self.tab(id) else {
            return div();
        };
        let name = self.session_titles.get(&id).cloned().unwrap_or_else(|| {
            if let Some(target) = &tab.location.bombyx {
                if !tab.view.read(cx).session.is_bombyx() {
                    return format!(
                        "{} · disconnected",
                        target.program.label()
                    );
                }
                return tab.program.label().into();
            }
            project_name(&tab.location.directory).into_owned()
        });
        let badge = tab.view.read(cx).agent_badge().map(TabBadge::from);
        let drag_label = name.clone();
        let icon_size =
            self.interface_style(cx).pixels().max(px(12.)).min(px(20.));
        let row = div()
            .id(("sidebar-terminal", id))
            .flex()
            .items_center()
            .gap(px(5.))
            .pl(px(13.))
            .on_drag(TerminalDrag(id), move |_, _, _, cx| {
                cx.new(|_| DragLabel(drag_label.clone()))
            });
        div().child(
            with_provider_icon(row, tab.program, badge, icon_size, colors)
                .child(div().min_w_0().flex_1().truncate().child(name))
                .children(badge.map(|badge| badge.render(icon_size, colors)))
                .children((self.tabs.active_id() != Some(id)).then(|| {
                    self.focus_control(
                        super::super::super::shortcut_tooltip(
                            settings::button(cx, ("place-terminal", id), "⋯"),
                            "Place terminal from Projects navigation",
                            "Enter when focused",
                        ),
                        &Target::TerminalMenu(id),
                        cx,
                    )
                    .on_click(cx.listener(
                        move |view, _, _, cx| {
                            view.open_placement(id, cx);
                            cx.stop_propagation();
                        },
                    ))
                }))
                .child(
                    self.focus_control(
                        super::super::super::shortcut_tooltip(
                            settings::button(cx, ("close-terminal", id), "×"),
                            "End terminal",
                            if self.tabs.active_id() == Some(id) {
                                Action::CloseTerminal.shortcut()
                            } else {
                                "Enter when focused"
                            },
                        ),
                        &Target::CloseTerminal(id),
                        cx,
                    )
                    .on_click(cx.listener(
                        move |view, _, window, cx| {
                            view.close_tab(id, window, cx);
                            cx.stop_propagation();
                        },
                    )),
                ),
        )
    }
}

fn remote_project_label(
    project: &ProjectKey,
    colors: super::super::super::UiColors,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(tab_icon(
            super::super::icons::REMOTE_PROJECT,
            colors.accent,
            px(14.),
        ))
        .child(div().min_w_0().truncate().child(project.name.clone()))
        .child(
            div()
                .flex_none()
                .whitespace_nowrap()
                .text_color(rgb(colors.muted))
                .child(format!("({})", project.host)),
        )
}
