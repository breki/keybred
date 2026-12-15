//! Status bar rendering and sampling lifecycle.

use std::time::Duration;

use gpui::{Context, Div, ParentElement, Pixels, Styled, Task, div, px, rgb};

use crate::desktop::status_data::{StatusData, StatusSampler};
use crate::session::Session;

use super::TerminalWindow;

const REFRESH_INTERVAL: Duration = Duration::from_secs(2);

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
        active_tab: Option<usize>,
        text_size: Pixels,
        colors: super::super::UiColors,
    ) -> Div {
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
            .child(git.map_or_else(
                || div().flex_1(),
                |git| {
                    div()
                        .flex()
                        .flex_1()
                        .flex_basis(px(200.))
                        .min_w_0()
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .text_ellipsis()
                                .child(git.worktree.clone()),
                        )
                        .children(git.push.as_ref().map(|push| {
                            div()
                                .flex_none()
                                .text_color(rgb(colors.muted))
                                .child(push.clone())
                        }))
                },
            ))
            .child(div().ml_auto().flex().flex_none().gap(px(12.)).children([
                metric("CPU", self.data.cpu.as_deref()),
                metric("RAM", self.data.ram),
                metric("Disk", disk),
            ]))
    }
}

fn metric(label: &str, value: Option<impl std::fmt::Display>) -> String {
    value.map_or_else(
        || format!("{label} —"),
        |value| format!("{label} {value}%"),
    )
}
