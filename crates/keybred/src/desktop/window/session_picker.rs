//! Picker for existing local agent conversations.

use super::super::ui_colors;

use crate::agent_session::AgentSession;
use crate::projects::project_store;
use crate::session::TabLaunch;
use crate::session_catalog::{self, SessionSummary};
use crate::workspace::TabLocation;
use gpui::{
    Context, Div, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    ParentElement, ScrollHandle, StatefulInteractiveElement, Styled, Window,
    div, px, rgb, rgba,
};

use super::{TerminalWindow, settings};

pub(super) struct SessionPicker {
    sessions: Option<Vec<SessionSummary>>,
    selected: usize,
    scroll: ScrollHandle,
    error: Option<String>,
}

impl TerminalWindow {
    pub(super) fn open_session_picker(&mut self, cx: &mut Context<Self>) {
        self.cancel_preview(cx);
        self.session_picker = Some(SessionPicker {
            sessions: None,
            selected: 0,
            scroll: ScrollHandle::new(),
            error: None,
        });
        cx.notify();
        self.refresh_session_catalog(cx);
    }

    fn refresh_session_catalog(&mut self, cx: &mut Context<Self>) {
        if self.session_scan_running {
            return;
        }
        self.session_scan_running = true;
        let cache = self
            .preferences_path
            .as_ref()
            .map(|path| path.with_file_name("session-catalog.json"));
        let scan = cx
            .background_executor()
            .spawn(async move { session_catalog::scan(cache.as_deref()) });
        cx.spawn(async move |view, cx| {
            let sessions = scan.await;
            let _ = view.update(cx, |view, cx| {
                view.session_scan_running = false;
                if let Some(picker) = &mut view.session_picker {
                    picker.sessions = Some(sessions);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn session_picker_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let stroke = &event.keystroke;
        if stroke.key == "escape"
            || (!event.is_held
                && stroke.key == "t"
                && stroke.modifiers.control
                && stroke.modifiers.alt
                && stroke.modifiers.shift)
        {
            self.session_picker = None;
            cx.notify();
            return;
        }
        let Some(picker) = &mut self.session_picker else {
            return;
        };
        let Some(sessions) = &picker.sessions else {
            return;
        };
        let last = sessions.len().saturating_sub(1);
        let next = match stroke.key.as_str() {
            "up" => picker.selected.saturating_sub(1),
            "down" => (picker.selected + 1).min(last),
            "home" => 0,
            "end" => last,
            "enter" if !event.is_held => {
                let selected = picker.selected;
                self.choose_session(selected, window, cx);
                return;
            }
            _ => return,
        };
        picker.selected = next;
        picker.error = None;
        picker.scroll.scroll_to_item(next);
        cx.notify();
    }

    fn choose_session(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(summary) = self
            .session_picker
            .as_ref()
            .and_then(|picker| picker.sessions.as_ref())
            .and_then(|sessions| sessions.get(index))
            .cloned()
        else {
            return;
        };
        let agent = AgentSession {
            program: summary.program,
            id: Some(summary.id),
        };
        let title = summary.named_title().map(str::to_owned);
        if let Some((id, _)) = self.tabs.entries().iter().find(|(_, tab)| {
            tab.program == agent.program && tab.agent_session(cx) == Some(agent)
        }) {
            if let Some(title) = title {
                self.session_titles.insert(*id, title);
            }
            self.session_picker = None;
            self.select_tab(*id, window, cx);
            return;
        }
        let Some(directory) = summary.directory.filter(|path| path.is_dir())
        else {
            self.session_launch_error(
                "The session’s working folder is unavailable.".to_owned(),
                cx,
            );
            return;
        };
        self.launch_terminal(
            TabLaunch::Resume(agent),
            directory.clone(),
            window,
            cx,
            move |view, result, window, cx| {
                let shell = match result {
                    Ok(shell) => shell,
                    Err(error) => {
                        view.session_launch_error(error.to_string(), cx);
                        return;
                    }
                };
                let store = view.preferences_path.as_deref().map(project_store);
                let root = match view
                    .projects
                    .for_directory(&directory, store.as_deref())
                {
                    Ok(root) => root,
                    Err(error) => {
                        view.session_launch_error(
                            format!(
                                "Could not save the session’s project: {error}"
                            ),
                            cx,
                        );
                        return;
                    }
                };
                view.session_picker = None;
                view.attach_tab(
                    shell,
                    TabLocation {
                        directory,
                        project: Some(root),
                        agent: Some(agent),
                    },
                    window,
                    cx,
                );
                if let Some(title) = title
                    && let Some(id) = view.tabs.active_id()
                {
                    view.session_titles.insert(id, title);
                }
            },
        );
    }

    fn session_launch_error(&mut self, error: String, cx: &mut Context<Self>) {
        if let Some(picker) = &mut self.session_picker {
            picker.error = Some(error);
        }
        cx.notify();
    }

    pub(super) fn render_session_picker(
        &self,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let colors = ui_colors(cx);
        let picker = self.session_picker.as_ref()?;
        let content = match picker.sessions.as_deref() {
            None => div()
                .child("Reading Claude Code and Codex session history…")
                .into_any_element(),
            Some([]) => div()
                .child("No local agent sessions with a working folder found.")
                .into_any_element(),
            Some(sessions) => div()
                .id("agent-session-results")
                .min_h_0()
                .max_h(px(420.))
                .overflow_y_scroll()
                .track_scroll(&picker.scroll)
                .children(sessions.iter().enumerate().map(
                    |(index, summary)| {
                        super::super::shortcut_tooltip(
                            settings::button(
                                cx,
                                ("agent-session", index),
                                session_row(summary, colors),
                            ),
                            "Resume agent session",
                            "Enter when selected",
                        )
                        .w_full()
                        .bg(rgb(if picker.selected == index {
                            colors.selected
                        } else {
                            colors.panel
                        }))
                        .on_click(cx.listener(
                            move |view, _, window, cx| {
                                view.choose_session(index, window, cx);
                            },
                        ))
                    },
                ))
                .into_any_element(),
        };
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .bg(rgba(0x11_11_1b_cc))
                .flex()
                .items_center()
                .justify_center()
                .p(px(12.))
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .child(
                    div()
                        .w_full()
                        .max_w(px(620.))
                        .max_h_full()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .p(px(16.))
                        .rounded_lg()
                        .bg(rgb(colors.panel))
                        .text_color(rgb(colors.foreground))
                        .child(
                            div()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child("Recent agent sessions"),
                        )
                        .child(content)
                        .children(picker.error.as_ref().map(|error| {
                            div()
                                .text_color(rgb(colors.error))
                                .child(error.clone())
                        }))
                        .child(
                            div()
                                .text_color(rgb(colors.muted))
                                .child("↑ ↓ Select · Enter Open · Esc Close"),
                        ),
                ),
        )
    }
}

fn session_row(
    summary: &SessionSummary,
    colors: super::super::UiColors,
) -> Div {
    let activity = summary
        .activity
        .and_then(|milliseconds| {
            jiff::Timestamp::from_millisecond(milliseconds).ok()
        })
        .map(|timestamp| timestamp.to_string());
    div()
        .flex()
        .gap(px(12.))
        .items_center()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().truncate().child(summary.title.clone()))
                .children(summary.directory.as_ref().map(|path| {
                    div()
                        .truncate()
                        .text_color(rgb(colors.muted))
                        .child(path.display().to_string())
                })),
        )
        .child(
            div()
                .flex_none()
                .text_color(rgb(colors.muted))
                .child(summary.program.label())
                .children(activity.map(|stamp| div().child(stamp))),
        )
}
