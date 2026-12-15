//! Status bar rendering and sampling lifecycle.

use std::time::Duration;

use gpui::prelude::FluentBuilder;
use gpui::{Context, Div, ParentElement, Pixels, Styled, Task, div, px, rgb};

use crate::desktop::status_data::{
    GitStatus, StatusData, StatusSampler, Upstream,
};
use crate::session::{Session, TabProgram};

use super::super::UiColors;
use super::TerminalWindow;

const REFRESH_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Debug, Default, PartialEq, Eq)]
struct TerminalCounts {
    open: usize,
    claude: usize,
    codex: usize,
}

impl FromIterator<TabProgram> for TerminalCounts {
    fn from_iter<T: IntoIterator<Item = TabProgram>>(programs: T) -> Self {
        let mut counts = Self::default();
        for program in programs {
            counts.open += 1;
            match program {
                TabProgram::Claude => counts.claude += 1,
                TabProgram::Codex => counts.codex += 1,
                TabProgram::Shell => {}
            }
        }
        counts
    }
}

pub(super) struct StatusBar {
    tab: Option<usize>,
    data: StatusData,
    _poller: Task<()>,
}

impl StatusBar {
    pub(super) fn new(cx: &mut Context<TerminalWindow>) -> Self {
        let executor = cx.background_executor().clone();
        let poller = cx.spawn(async move |entity, cx| {
            let mut sampler = StatusSampler::default();
            while let Ok(Some((id, pid, fallback))) =
                entity.read_with(cx, |view, cx| {
                    let id = view.tabs.active_id()?;
                    let tab = view.tabs.active()?;
                    Some((
                        id,
                        tab.view.read(cx).session.process_id(),
                        tab.location.directory.clone(),
                    ))
                })
            {
                let (next, data) = executor
                    .spawn(async move {
                        let directory = pid
                            .and_then(Session::process_working_directory)
                            .unwrap_or(fallback);
                        let data = sampler.sample(&directory);
                        (sampler, data)
                    })
                    .await;
                sampler = next;
                if entity
                    .update(cx, |view, cx| {
                        if let Some(bar) = &mut view.status_bar
                            && (bar.tab != Some(id) || bar.data != data)
                        {
                            bar.tab = Some(id);
                            bar.data = data;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
                executor.timer(REFRESH_INTERVAL).await;
            }
        });
        Self {
            tab: None,
            data: StatusData::default(),
            _poller: poller,
        }
    }

    pub(super) fn render(
        &self,
        view: &TerminalWindow,
        text_size: Pixels,
        colors: UiColors,
    ) -> Div {
        let active_tab = view.tabs.active_id();
        let counts: TerminalCounts = view
            .tabs
            .entries()
            .iter()
            .map(|(_, tab)| tab.program)
            .collect();
        let git = (self.tab == active_tab)
            .then_some(self.data.git.as_ref())
            .flatten();
        let disk = (self.tab == active_tab).then_some(self.data.disk).flatten();
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap_x(px(12.))
            .px(px(8.))
            .min_h(text_size + px(10.))
            .py_1()
            .text_color(rgb(colors.foreground))
            .bg(rgb(colors.panel))
            .border_t_1()
            .border_color(rgb(colors.border))
            .child(
                git.map_or_else(
                    || div().flex_1(),
                    |git| git_details(git, colors),
                ),
            )
            .child(
                div()
                    .ml_auto()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap_x(px(12.))
                    .child(
                        div().flex().flex_wrap().gap_x(px(6.)).children(
                            [
                                format!("{} open", counts.open),
                                format!("Claude {}", counts.claude),
                                format!("Codex {}", counts.codex),
                            ]
                            .map(|text| div().whitespace_nowrap().child(text)),
                        ),
                    )
                    .children(
                        [
                            metric("CPU", self.data.cpu.as_deref()),
                            metric("RAM", self.data.ram),
                            metric("Disk", disk),
                        ]
                        .map(|text| div().whitespace_nowrap().child(text)),
                    ),
            )
    }
}

fn git_details(git: &GitStatus, colors: UiColors) -> Div {
    let files = &git.files;
    let counts = [
        (files.staged, "staged", colors.success),
        (files.modified, "mod", colors.attention),
        (files.untracked, "new", colors.accent),
        (files.deleted, "del", colors.error),
    ];
    let clean = counts.iter().all(|(count, _, _)| *count == 0);
    div()
        .flex()
        .flex_1()
        .flex_basis(px(280.))
        .min_w_0()
        .flex_wrap()
        .gap_x(px(8.))
        .child(
            div()
                .min_w_0()
                .max_w(px(180.))
                .truncate()
                .child(format!("Git {}", git.branch)),
        )
        .when(clean, |bar| bar.child(status_text("Clean", colors.muted)))
        .children(counts.into_iter().filter(|(count, _, _)| *count > 0).map(
            |(count, suffix, color)| {
                status_text(format!("{count}{suffix}"), color)
            },
        ))
        .children(
            git.lines
                .as_ref()
                .filter(|lines| lines.added > 0 || lines.removed > 0)
                .map(|lines| {
                    div()
                        .flex()
                        .child(status_text(
                            format!("+{}", lines.added),
                            colors.success,
                        ))
                        .child(status_text("/", colors.muted))
                        .child(status_text(
                            format!("−{}", lines.removed),
                            colors.error,
                        ))
                }),
        )
        .children(git.upstream.as_ref().map(|upstream| {
            match upstream {
                Upstream::Unconfigured => {
                    status_text("No upstream", colors.muted)
                }
                Upstream::Unavailable => {
                    status_text("Upstream unavailable", colors.muted)
                }
                Upstream::Tracked {
                    ahead: 0,
                    behind: 0,
                } => status_text("Up to date", colors.muted),
                Upstream::Tracked { ahead, behind } => div()
                    .flex()
                    .gap_1()
                    .when(*ahead > 0, |row| {
                        row.child(status_text(
                            format!("↑{ahead}"),
                            colors.success,
                        ))
                    })
                    .when(*behind > 0, |row| {
                        row.child(status_text(
                            format!("↓{behind}"),
                            colors.error,
                        ))
                    }),
            }
        }))
}

fn status_text(text: impl gpui::IntoElement, color: u32) -> Div {
    div().whitespace_nowrap().text_color(rgb(color)).child(text)
}

fn metric(label: &str, value: Option<impl std::fmt::Display>) -> String {
    value.map_or_else(
        || format!("{label} —"),
        |value| format!("{label} {value}%"),
    )
}

#[test]
fn terminal_counts_include_shells_and_both_agents() {
    let counts: TerminalCounts = [
        TabProgram::Shell,
        TabProgram::Claude,
        TabProgram::Codex,
        TabProgram::Codex,
    ]
    .into_iter()
    .collect();
    assert_eq!(
        counts,
        TerminalCounts {
            open: 4,
            claude: 1,
            codex: 2
        }
    );
}
