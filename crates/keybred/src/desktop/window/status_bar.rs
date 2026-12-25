//! Status bar rendering and sampling lifecycle.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    time::Duration,
};

use crate::agent_status::{AgentStatus, AgentStatusReader, Limit};
use gpui::prelude::FluentBuilder;
use gpui::{
    AppContext, ClipboardItem, Context, CursorStyle, Div, EntityId,
    InteractiveElement, ParentElement, Pixels, StatefulInteractiveElement,
    Styled, Task, div, px, rgb,
};

use crate::desktop::status_data::{
    GitStatus, StatusData, StatusSampler, Upstream,
};
use crate::session::{Session, TabProgram};

use super::super::{Tooltip, UiColors};
use super::{TerminalWindow, with_provider_icon};

const REFRESH_INTERVAL: Duration = Duration::from_secs(2);

impl TerminalWindow {
    pub(super) fn git_branch(&self) -> Option<&str> {
        let id = self.tabs.active_id()?;
        if self.tab(id)?.location.bombyx.is_some() {
            return None;
        }
        let git = self
            .status_bar
            .as_ref()?
            .cache
            .tab(Some(id))?
            .git
            .as_ref()?;
        Some(&git.branch)
    }
}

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
    agents: BTreeMap<usize, (EntityId, AgentStatus)>,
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
            let mut agent_readers = HashMap::<EntityId, AgentStatusReader>::new();
            while let Ok(Some((id, terminal, pid, fallback, agent, live_agents))) =
                entity.read_with(cx, |view, cx| {
                    let id = view.tabs.active_id()?;
                    let tab = view.tabs.active()?;
                    Some((
                        id,
                        tab.view.entity_id(),
                        tab.view.read(cx).session.process_id(),
                        tab.location.directory.clone(),
                        tab.agent_lookup(cx).filter(|_| tab.program != TabProgram::Shell && tab.location.bombyx.is_none()),
                        view.tabs.entries().iter()
                            .filter(|(_, tab)| tab.program != TabProgram::Shell)
                            .map(|(_, tab)| tab.view.entity_id())
                            .collect::<HashSet<_>>(),
                    ))
                })
            {
                agent_readers.retain(|terminal, _| live_agents.contains(terminal));
                let mut reader = agent_readers.remove(&terminal).unwrap_or_default();
                let (next, reader, data, status) = executor
                    .spawn(async move {
                        let directory = pid
                            .and_then(Session::process_working_directory)
                            .unwrap_or(fallback);
                        let data = sampler.sample(&directory);
                        let status = agent.and_then(|lookup| {
                            let state = lookup.probe.as_ref().and_then(crate::agent_session::AgentSessionProbe::state_dir).map(std::path::Path::to_owned);
                            let agent = lookup.read()?;
                            Some(reader.sample(agent, state.as_deref(), jiff::Timestamp::now()))
                        });
                        (sampler, reader, data, status)
                    })
                    .await;
                sampler = next;
                if status.is_some() {
                    agent_readers.insert(terminal, reader);
                }
                if entity
                    .update(cx, |view, cx| {
                        let live_id = view.tab(id).filter(|tab| tab.view.entity_id() == terminal).map(|_| id);
                        let active = view.tabs.active_id();
                        if let Some(bar) = &mut view.status_bar {
                            let mut changed = bar.cache.update(live_id, active, data);
                            if live_id.is_some() && let Some(status) = status {
                                let sample = (terminal, status);
                                if bar.cache.agents.get(&id) != Some(&sample) {
                                    bar.cache.agents.insert(id, sample);
                                    changed |= active == Some(id);
                                }
                            }
                            if changed {
                                cx.notify();
                            }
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
        self.cache.agents.remove(&id);
    }

    pub(super) fn render(
        &self,
        view: &TerminalWindow,
        text_size: Pixels,
        colors: UiColors,
    ) -> Div {
        let local = view
            .tabs
            .active()
            .is_some_and(|tab| tab.location.bombyx.is_none());
        let status = self.cache.tab(view.tabs.active_id()).filter(|_| local);
        let counts: AgentCounts = view
            .tabs
            .entries()
            .iter()
            .map(|(_, tab)| tab.program)
            .collect();
        let git = status.and_then(|status| status.git.as_ref());
        let disk = status.and_then(|status| status.disk);
        let current_agent = view.tabs.active_id().and_then(|id| {
            let tab = view.tab(id)?;
            (local && tab.program != TabProgram::Shell).then(|| {
                self.cache
                    .agents
                    .get(&id)
                    .filter(|(entity, _)| *entity == tab.view.entity_id())
                    .map(|(_, status)| status)
            })
        });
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
            .children(current_agent.map(|status| agent_details(status, colors)))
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
                        current_agent.is_some(),
                    )),
            )
    }
}

fn agent_details(status: Option<&AgentStatus>, colors: UiColors) -> Div {
    let model = status
        .and_then(|status| status.model.as_deref())
        .unwrap_or("Model —");
    let context = status.and_then(|status| status.context).map_or_else(
        || "Context —".to_owned(),
        |used| format!("Context {used:.0}% used"),
    );
    let limits = status.map_or(&[][..], |status| status.limits.as_slice());
    let effort = status.and_then(|status| status.effort.as_deref());
    let items = [
        div()
            .min_w_0()
            .flex()
            .gap_1()
            .child(
                div()
                    .min_w_0()
                    .max_w(px(180.))
                    .truncate()
                    .child(model.to_owned()),
            )
            .children(effort.map(|effort| {
                status_text(format!("· {effort}"), colors.muted)
            })),
        status_text(context, colors.muted),
    ];
    div()
        .flex()
        .flex_wrap()
        .min_w_0()
        .gap_x(px(6.))
        .children(separated(
            items
                .into_iter()
                .chain(
                    limits
                        .is_empty()
                        .then(|| status_text("Quota —", colors.muted)),
                )
                .chain(limits.iter().map(|limit| {
                    status_text(quota_label(limit), colors.muted)
                })),
            colors.border,
            false,
        ))
}

fn quota_label(limit: &Limit) -> String {
    let label = match limit.minutes {
        Some(minutes) if minutes > 0 && minutes % 1440 == 0 => {
            format!("{}d", minutes / 1440)
        }
        Some(minutes) if minutes > 0 && minutes % 60 == 0 => {
            format!("{}h", minutes / 60)
        }
        Some(minutes) => format!("{minutes}m"),
        None => "Quota".into(),
    };
    let used = limit.used;
    limit.reset_time().map_or_else(
        || format!("{label} {used:.0}% used"),
        |reset| format!("{label} {used:.0}% used · resets {reset}"),
    )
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
    let tooltip = format!("{} · Click to copy", git.branch);
    let name = git.branch.clone();
    let branch = div().min_w_0().max_w(px(180.)).child(
        div()
            .id("status-git-branch")
            .truncate()
            .cursor(CursorStyle::PointingHand)
            .child(format!("Git {}", git.branch))
            .tooltip(move |_, cx| cx.new(|_| Tooltip(tooltip.clone())).into())
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(name.clone()));
            }),
    );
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
    let upstream = git
        .upstream
        .as_ref()
        .map(|upstream| upstream_details(upstream, colors));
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
        .children(separated(items, colors.border, false))
}

fn upstream_details(upstream: &Upstream, colors: UiColors) -> Div {
    let Upstream::Tracked { ahead, behind } = *upstream else {
        let label = match upstream {
            Upstream::Unconfigured => "No upstream",
            _ => "Upstream unavailable",
        };
        return status_text(label, colors.muted);
    };
    let synced = ahead == 0 && behind == 0;
    let tooltip = if synced {
        "Local branch matches its upstream".to_owned()
    } else {
        format!("Upstream · {ahead} to push · {behind} to pull")
    };
    div().child(
        div()
            .id("status-git-upstream")
            .flex()
            .gap_1()
            .when(synced, |row| {
                row.child(status_text("↑↓ Synced", colors.muted))
            })
            .when(ahead > 0, |row| {
                row.child(status_text(format!("↑{ahead}"), colors.success))
            })
            .when(behind > 0, |row| {
                row.child(status_text(format!("↓{behind}"), colors.error))
            })
            .tooltip(move |_, cx| cx.new(|_| Tooltip(tooltip.clone())).into()),
    )
}

fn separated(
    items: impl IntoIterator<Item = Div>,
    color: u32,
    leading: bool,
) -> impl Iterator<Item = Div> {
    items.into_iter().enumerate().map(move |(index, item)| {
        item.when(leading || index > 0, |item| {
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
    let borders = |leading| {
        separated([div(), div(), div()], 0, leading)
            .map(|mut item| item.style().border_widths.left.is_some())
            .collect::<Vec<_>>()
    };
    assert_eq!(borders(false), [false, true, true]);
    assert_eq!(borders(true), [true, true, true]);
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
