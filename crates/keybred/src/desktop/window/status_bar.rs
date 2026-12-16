//! Status bar rendering and sampling lifecycle.

use std::{collections::BTreeMap, time::Duration};

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Div, InteractiveElement, ParentElement, Pixels, Styled, Task, div,
    px, rgb,
};

use crate::desktop::status_data::{
    GitStatus, StatusData, StatusSampler, Upstream,
};
use crate::session::{Session, TabProgram};

use super::super::UiColors;
use super::{TerminalWindow, with_provider_icon};

const REFRESH_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Debug, Default, PartialEq, Eq)]
struct AgentCounts {
    claude: usize,
    codex: usize,
}

impl FromIterator<TabProgram> for AgentCounts {
    fn from_iter<T: IntoIterator<Item = TabProgram>>(programs: T) -> Self {
        let mut counts = Self::default();
        for program in programs {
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
    cache: StatusCache,
    _poller: Task<()>,
}

#[derive(Default)]
struct StatusCache {
    tabs: BTreeMap<usize, TabStatus>,
    cpu: Option<String>,
    ram: Option<u8>,
}

#[derive(PartialEq, Eq)]
struct TabStatus {
    git: Option<GitStatus>,
    disk: Option<u8>,
}

impl StatusCache {
    fn update(
        &mut self,
        sampled: Option<usize>,
        active: Option<usize>,
        data: StatusData,
    ) -> bool {
        let StatusData {
            git,
            cpu,
            ram,
            disk,
        } = data;
        let system_changed = self.cpu != cpu || self.ram != ram;
        self.cpu = cpu;
        self.ram = ram;
        let status = TabStatus { git, disk };
        let tab_changed = sampled.is_some_and(|id| {
            if self.tabs.get(&id) == Some(&status) {
                return false;
            }
            self.tabs.insert(id, status);
            true
        });
        system_changed || (tab_changed && sampled == active)
    }

    fn tab(&self, id: Option<usize>) -> Option<&TabStatus> {
        self.tabs.get(&id?)
    }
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
                        let live_id = view.tab(id).map(|_| id);
                        let active = view.tabs.active_id();
                        if let Some(bar) = &mut view.status_bar
                            && bar.cache.update(live_id, active, data)
                        {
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
            cache: StatusCache::default(),
            _poller: poller,
        }
    }

    pub(super) fn remove(&mut self, id: usize) {
        self.cache.tabs.remove(&id);
    }

    pub(super) fn render(
        &self,
        view: &TerminalWindow,
        text_size: Pixels,
        colors: UiColors,
    ) -> Div {
        let status = self.cache.tab(view.tabs.active_id());
        let counts: AgentCounts = view
            .tabs
            .entries()
            .iter()
            .map(|(_, tab)| tab.program)
            .collect();
        let git = status.and_then(|status| status.git.as_ref());
        let disk = status.and_then(|status| status.disk);
        let agents = [
            (TabProgram::Claude, counts.claude),
            (TabProgram::Codex, counts.codex),
        ]
        .map(|(program, count)| {
            div().child(
                with_provider_icon(
                    div().id(program.label()).flex().items_center().gap_1(),
                    program,
                    None,
                    text_size,
                    colors,
                )
                .child(count.to_string()),
            )
        });
        let metrics = [
            metric("CPU", self.cache.cpu.as_deref()),
            metric("RAM", self.cache.ram),
            metric("Disk", disk),
        ]
        .map(|text| div().whitespace_nowrap().child(text));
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
                    .gap_x(px(6.))
                    .children(separated(
                        agents.into_iter().chain(metrics),
                        colors.border,
                    )),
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
    let branch = div()
        .min_w_0()
        .max_w(px(180.))
        .truncate()
        .child(format!("Git {}", git.branch));
    let counts = counts.into_iter().filter(|(count, _, _)| *count > 0).map(
        |(count, suffix, color)| status_text(format!("{count}{suffix}"), color),
    );
    let lines = git
        .lines
        .as_ref()
        .filter(|lines| lines.added > 0 || lines.removed > 0)
        .map(|lines| {
            div()
                .flex()
                .child(status_text(format!("+{}", lines.added), colors.success))
                .child(status_text("/", colors.muted))
                .child(status_text(format!("−{}", lines.removed), colors.error))
        });
    let upstream = git.upstream.as_ref().map(|upstream| match upstream {
        Upstream::Unconfigured => status_text("No upstream", colors.muted),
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
                row.child(status_text(format!("↑{ahead}"), colors.success))
            })
            .when(*behind > 0, |row| {
                row.child(status_text(format!("↓{behind}"), colors.error))
            }),
    });
    let items = std::iter::once(branch)
        .chain(clean.then(|| status_text("Clean", colors.muted)))
        .chain(counts)
        .chain(lines)
        .chain(upstream);
    div()
        .flex()
        .flex_1()
        .flex_basis(px(280.))
        .min_w_0()
        .flex_wrap()
        .gap_x(px(6.))
        .children(separated(items, colors.border))
}

fn separated(
    items: impl IntoIterator<Item = Div>,
    color: u32,
) -> impl Iterator<Item = Div> {
    items.into_iter().enumerate().map(move |(index, item)| {
        item.when(index > 0, |item| {
            item.border_l_1().border_color(rgb(color)).pl(px(6.))
        })
    })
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
fn cached_git_status_follows_the_active_terminal() {
    let data = |branch: &str| StatusData {
        git: Some(GitStatus {
            branch: branch.into(),
            files: crate::desktop::status_data::GitFiles::default(),
            lines: None,
            upstream: None,
        }),
        ..StatusData::default()
    };
    let mut cache = StatusCache::default();
    assert!(cache.update(Some(1), Some(1), data("first")));
    assert!(cache.update(Some(2), Some(2), data("second")));
    assert!(!cache.update(Some(2), Some(1), data("second-updated")));
    assert!(!cache.update(None, Some(1), data("closed")));
    let branch = |id| {
        cache
            .tab(Some(id))
            .and_then(|status| status.git.as_ref())
            .map(|git| git.branch.as_str())
    };
    assert_eq!(branch(1), Some("first"));
    assert_eq!(branch(2), Some("second-updated"));
    assert_eq!(branch(3), None);
}

#[test]
fn status_items_get_a_divider_only_after_the_first_item() {
    let borders = separated([div(), div(), div()], 0)
        .map(|mut item| item.style().border_widths.left.is_some())
        .collect::<Vec<_>>();
    assert_eq!(borders, [false, true, true]);
}

#[test]
fn terminal_counts_ignore_shells_and_count_both_agents() {
    let counts: AgentCounts = [
        TabProgram::Shell,
        TabProgram::Claude,
        TabProgram::Codex,
        TabProgram::Codex,
    ]
    .into_iter()
    .collect();
    assert_eq!(
        counts,
        [TabProgram::Claude, TabProgram::Codex, TabProgram::Codex]
            .into_iter()
            .collect()
    );
    assert_eq!(
        counts,
        AgentCounts {
            claude: 1,
            codex: 2
        }
    );
}
