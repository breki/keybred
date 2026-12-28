use super::{
    Activity, App, Arc, Block, BlockKind, Context, CursorStyle, Div, FontStyle,
    FontWeight, HighlightStyle, ImageLinks, Inline, IntoElement, Monospace,
    MouseButton, Pixels, Render, Role, Row, Status, StrikethroughStyle,
    StyledText, ToolKind, TranscriptPanel, UiColors, UnderlineStyle,
    WeakEntity, Window, activity_footer, balloon_background, balloon_timestamp,
    div, ends_balloon, img, list, px, relative, rgb, settings, ui_colors,
};
use gpui::prelude::FluentBuilder;
use gpui::{
    InteractiveElement, InteractiveText, ParentElement,
    StatefulInteractiveElement, Styled,
};

impl TranscriptPanel {
    pub(super) fn row_selection(&self, index: usize) -> (bool, bool) {
        self.selection.map_or((false, false), |selection| {
            let range = selection.range();
            let selected = range.contains(&index);
            let same_balloon =
                [range.start(), range.end()].iter().any(|&&edge| {
                    self.rows.get(edge).is_some_and(|edge| {
                        edge.message == self.rows[index].message
                    })
                });
            (selected, selected || same_balloon)
        })
    }

    pub(super) fn render_row(
        &self,
        index: usize,
        panel: WeakEntity<Self>,
        window: &Window,
        cx: &App,
    ) -> impl IntoElement {
        let row = &self.rows[index];
        let images = self.image_links(row);
        let colors = ui_colors(cx);
        let cache = self.terminal.read(cx).paint_cache.borrow();
        let compact_size =
            window.text_style().font_size.to_pixels(window.rem_size()) * 0.85;
        let monospace = Monospace {
            font: &cache.appearance.font,
            size: compact_size,
        };
        let user = row.role == Role::User && row.activity.is_none();
        let starts_bubble = row.first
            || row.activity.is_some()
            || self.history_start == Some(index);
        let ends_bubble = ends_balloon(&self.rows, index);
        let (selected, selected_balloon) = self.row_selection(index);
        let background = balloon_background(
            row.role,
            row.activity.as_deref(),
            selected_balloon,
            colors,
        );
        let generation = self.generation;
        let footer = self.row_footer(index, compact_size, colors, background);
        let copy = self.code_copy_button(index, panel.clone(), cx);
        div()
            .id(("transcript-row", index))
            .on_click(move |event, _, cx| {
                let _ = panel.update(cx, |panel, cx| {
                    if panel.generation == generation {
                        panel.select(index, event.modifiers().shift);
                        if !event.modifiers().shift {
                            panel.toggle_details(index);
                        }
                        cx.notify();
                    }
                });
            })
            .w_full()
            .px_3()
            .flex()
            .when(user, Styled::justify_end)
            .when(starts_bubble, Styled::pt_2)
            .child(
                div()
                    .w(relative(0.86))
                    .min_w_0()
                    .px_2()
                    .py_1()
                    .bg(rgb(background))
                    .text_color(rgb(crate::terminal::readable_text(
                        colors.foreground,
                        background,
                    )))
                    .border_l_2()
                    .border_color(rgb(if selected {
                        colors.accent
                    } else {
                        background
                    }))
                    .when(starts_bubble, Styled::rounded_t_lg)
                    .when(ends_bubble, Styled::rounded_b_lg)
                    .child(match &row.activity {
                        Some(activity) => activity.render(
                            colors,
                            background,
                            monospace,
                            images.as_ref(),
                        ),
                        None if row.block.kind
                            == BlockKind::VoiceTranscript =>
                        {
                            render_voice_transcript(
                                row, colors, background, monospace,
                            )
                        }
                        None => render_block(
                            &row.block,
                            colors,
                            background,
                            monospace,
                            images.as_ref(),
                            0,
                            BlockControls {
                                copy,
                                selected_link: (self.selection.is_some_and(
                                    |selection| selection.cursor == index,
                                ) && self
                                    .focus
                                    .is_focused(window))
                                .then_some(self.selected_link),
                            },
                        ),
                    })
                    .children(footer),
            )
    }

    fn row_footer(
        &self,
        index: usize,
        compact_size: Pixels,
        colors: UiColors,
        background: u32,
    ) -> Option<Div> {
        let row = &self.rows[index];
        let timestamp_color =
            crate::terminal::readable_text(colors.muted, background);
        let timestamp = self.clock.as_ref().and_then(|clock| {
            balloon_timestamp(
                &self.rows,
                index,
                self.history_start.unwrap_or_default(),
            )
            .map(|time| clock.label(time))
        });
        let footer = activity_footer(
            row.activity.as_deref().and_then(Activity::wall_time),
            timestamp,
        );
        let status = row
            .activity
            .as_ref()
            .filter(|activity| {
                matches!(activity.kind, ToolKind::Command | ToolKind::Batch)
            })
            .map(|activity| {
                let (mark, color, label) = activity.execution_status(colors);
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .child(
                        div()
                            .flex_none()
                            .text_color(rgb(crate::terminal::readable_text(
                                color, background,
                            )))
                            .child(mark),
                    )
                    .children(
                        label.map(|label| {
                            div().min_w_0().truncate().child(label)
                        }),
                    )
            });
        if footer.is_none() && status.is_none() {
            return None;
        }
        Some(
            div()
                .flex()
                .justify_between()
                .gap_2()
                .text_size(compact_size)
                .text_color(rgb(timestamp_color))
                .children(status)
                .children(footer.map(|label| {
                    div().ml_auto().flex_none().text_right().child(label)
                })),
        )
    }

    fn code_copy_button(
        &self,
        index: usize,
        panel: WeakEntity<Self>,
        cx: &App,
    ) -> Option<gpui::Stateful<Div>> {
        (self.rows[index].block.kind == BlockKind::Code).then(|| {
            let colors = ui_colors(cx);
            let generation = self.generation;
            let button =
                settings::button(cx, ("copy-stream-code", index), "Copy")
                    .text_color(rgb(colors.foreground))
                    .border_1()
                    .border_color(rgb(colors.border))
                    .on_click(move |_, _, cx| {
                        if let Some(panel) = panel.upgrade()
                            && panel.read(cx).generation == generation
                        {
                            panel.read(cx).copy_code_block(index, cx);
                        }
                        cx.stop_propagation();
                    });
            super::super::super::shortcut_tooltip(
                button,
                "Copy code",
                "Enter when selected",
            )
        })
    }

    pub(super) fn image_links(&self, row: &Row) -> Option<ImageLinks> {
        let mut assets = row.image_assets().peekable();
        assets.peek()?;
        Some(ImageLinks {
            parent: self.parent.clone(),
            focus: self.focus.clone(),
            images: assets.cloned().collect(),
        })
    }
}

#[derive(Default)]
pub(super) struct BlockControls {
    copy: Option<gpui::Stateful<Div>>,
    selected_link: Option<usize>,
}

fn render_voice_transcript(
    row: &Row,
    colors: UiColors,
    background: u32,
    monospace: Monospace<'_>,
) -> Div {
    let label = if row.voice_expanded {
        "▾ Voice transcript"
    } else {
        "▸ Voice transcript"
    };
    div()
        .cursor(CursorStyle::PointingHand)
        .child(div().text_size(monospace.size).child(label))
        .children(row.voice_expanded.then(|| {
            render_block(
                &row.block,
                colors,
                background,
                monospace,
                None,
                0,
                BlockControls::default(),
            )
        }))
}

pub(super) fn render_block(
    block: &Block,
    colors: UiColors,
    background: u32,
    monospace: Monospace<'_>,
    images: Option<&ImageLinks>,
    slot: usize,
    controls: BlockControls,
) -> Div {
    let active_link = controls
        .selected_link
        .and_then(|index| block.links.get(index))
        .map(|(range, _)| range);
    let text = StyledText::new(block.text.clone()).with_highlights(
        block.highlights.iter().map(|(range, style)| {
            let mut styled = highlight(*style, colors, background);
            if active_link.is_some_and(|link| link.contains(&range.start)) {
                styled.underline = Some(UnderlineStyle {
                    thickness: px(2.),
                    ..UnderlineStyle::default()
                });
            }
            (range.clone(), styled)
        }),
    );
    let text = if block.links.is_empty() {
        text.into_any_element()
    } else {
        let (ranges, urls): (Vec<_>, Vec<_>) =
            block.links.iter().cloned().unzip();
        InteractiveText::new(("stream-links", slot), text)
            .on_click(ranges, move |index, _, cx| {
                cx.open_url(&urls[index]);
                cx.stop_propagation();
            })
            .into_any_element()
    };
    let muted =
        || rgb(crate::terminal::readable_text(colors.muted, background));
    div()
        .min_w_0()
        .py_1()
        .when(block.kind == BlockKind::Heading, |div| {
            div.font_weight(FontWeight::BOLD)
        })
        .when(block.kind == BlockKind::Quote, |div| {
            div.border_l_2()
                .pl_2()
                .border_color(rgb(colors.border))
                .text_color(muted())
        })
        .when(block.kind == BlockKind::Code, |div| {
            div.rounded_sm().px_2().bg(rgb(colors.background))
        })
        .children(
            controls
                .copy
                .map(|button| div().flex().justify_end().child(button)),
        )
        .children(block.image.as_ref().zip(images).map(|(image, images)| {
            let images = images.clone();
            let asset = image.asset.clone();
            #[allow(clippy::cast_precision_loss)]
            let (width, height) = (image.width as f32, image.height as f32);
            div()
                .id(("stream-image", slot))
                .relative()
                .w(px(width * (320. / height).min(1.)))
                .max_w_full()
                .aspect_ratio(width / height)
                .overflow_hidden()
                .cursor(CursorStyle::PointingHand)
                .child(
                    img(asset.clone()).absolute().top_0().left_0().size_full(),
                )
                .on_click(move |_, window, cx| {
                    if let Some(index) = images
                        .images
                        .iter()
                        .position(|candidate| Arc::ptr_eq(candidate, &asset))
                    {
                        images.open(index, window, cx);
                    }
                    cx.stop_propagation();
                })
        }))
        .child(
            div()
                .when(block.kind == BlockKind::Code, |div| monospace.style(div))
                .child(text),
        )
        .when(
            block.kind == BlockKind::Image && block.image.is_none(),
            |div| div.text_color(muted()).child(" unavailable"),
        )
}

fn highlight(
    style: Inline,
    colors: UiColors,
    background: u32,
) -> HighlightStyle {
    HighlightStyle {
        font_weight: style.bold.then_some(FontWeight::BOLD),
        font_style: style.italic.then_some(FontStyle::Italic),
        color: style.link.then(|| {
            rgb(crate::terminal::readable_text(colors.accent, background))
                .into()
        }),
        underline: style.link.then(|| UnderlineStyle {
            thickness: px(1.),
            ..UnderlineStyle::default()
        }),
        background_color: style.code.then(|| rgb(colors.background).into()),
        strikethrough: style.strike.then(|| StrikethroughStyle {
            thickness: px(1.),
            color: None,
        }),
        ..HighlightStyle::default()
    }
}

impl Render for TranscriptPanel {
    fn render(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let colors = ui_colors(cx);
        let panel = cx.weak_entity();
        let links_selected = self
            .selection
            .and_then(|selection| self.rows.get(selection.cursor))
            .is_some_and(|row| !row.block.links.is_empty());
        let empty = match self.status {
            Status::WaitingForSession => "Waiting for the agent session",
            Status::WaitingForLog => "Waiting for the agent’s conversation log",
            Status::UnreadableLog => {
                "Can’t read the conversation log. Retrying…"
            }
            Status::Following if self.history_start.is_none() => {
                "Reading session log…"
            }
            Status::Following => "No messages yet",
        };
        div()
            .id("live-transcript")
            .track_focus(&self.focus)
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(rgb(colors.scheme.inactive_background(colors.background)))
            .focus(|style| style.bg(rgb(colors.background)))
            .text_color(rgb(colors.foreground))
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(MouseButton::Left, cx.listener(|panel, _, window, cx| {
                let _ = panel.parent.update(cx, |view, cx| view.select_tab(panel.id, window, cx));
                panel.focus.focus(window, cx);
                cx.stop_propagation();
            }))
            .child(self.header(cx))
            .children((self.list.item_count() > 0 && self.status == Status::UnreadableLog).then(|| {
                gpui::div().px_3().py_1().text_color(rgb(colors.error)).child(empty)
            }))
            .when_else(self.list.item_count() == 0, |div| {
                div.child(gpui::div().p_3().text_color(rgb(colors.muted)).child(empty))
            }, |div| {
                div.child(list(self.list.clone(), move |index, window, cx| {
                    panel.read_with(cx, |view, cx| view.render_row(view.history_start.unwrap_or_default() + index, panel.clone(), window, cx).into_any_element())
                        .unwrap_or_else(|_| gpui::div().into_any_element())
                }).flex_1().min_h_0())
            })
            .child(gpui::div().px_3().py_1().text_color(rgb(colors.muted))
                .child(if links_selected {
                    "↑ ↓ Select · ← → Choose link · Enter Open link · Ctrl+Shift+C Copy · Esc Terminal"
                } else {
                    "↑ ↓ Select · Enter Copy code / Toggle details · Shift+↑ ↓ Extend · Ctrl+Shift+C Copy selection · Ctrl+Shift+M Copy message · Esc Terminal"
                }))
    }
}

impl TranscriptPanel {
    pub(super) fn header(&self, cx: &Context<Self>) -> Div {
        let colors = ui_colors(cx);
        div()
            .flex()
            .flex_none()
            .items_center()
            .flex_wrap()
            .gap_1()
            .px_2()
            .bg(rgb(colors.panel))
            .child(
                div()
                    .flex_1()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Session Stream"),
            )
            .children(self.history_start.filter(|&start| start > 0).map(|_| {
                settings::key_icon_button(
                    cx,
                    "transcript-older",
                    "Load older",
                    "Shift+PageUp",
                    super::super::icons::LOAD_OLDER,
                )
                .on_click(cx.listener(
                    |panel, _, window, cx| {
                        panel.load_older();
                        panel.focus.focus(window, cx);
                        cx.notify();
                    },
                ))
            }))
            .child(
                settings::key_icon_button(
                    cx,
                    "transcript-follow",
                    if self.following { "Pause" } else { "Follow" },
                    super::super::Action::ToggleStreamFollow.shortcut(),
                    if self.following {
                        super::super::icons::PAUSE
                    } else {
                        super::super::icons::FOLLOW
                    },
                )
                .on_click(cx.listener(
                    |panel, _, window, cx| {
                        panel.toggle_follow();
                        panel.focus.focus(window, cx);
                        cx.notify();
                    },
                )),
            )
    }
}
