use super::{
    App, BlockKind, ClipboardItem, Context, KeyDownEvent, ListOffset,
    Selection, TranscriptPanel, Window, px,
};

impl TranscriptPanel {
    pub(super) fn select(&mut self, index: usize, extend: bool) {
        let Some(visible) = self.visible_index(index) else {
            return;
        };
        self.following = false;
        let anchor = self
            .selection
            .filter(|_| extend)
            .map_or(index, |sel| sel.anchor);
        self.selection = Some(Selection {
            anchor,
            cursor: index,
        });
        self.selected_link = 0;
        if self.list.bounds_for_item(visible).is_some() {
            self.list.scroll_to_reveal_item(visible);
        } else {
            self.list.scroll_to(ListOffset {
                item_ix: visible,
                offset_in_item: px(0.),
            });
        }
    }

    fn copy(&self, whole_messages: bool, cx: &App) {
        if let Some(text) = self.selected_text(whole_messages) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    pub(super) fn copy_code_block(&self, index: usize, cx: &App) -> bool {
        let Some(row) = self.rows.get(index) else {
            return false;
        };
        if row.block.kind != BlockKind::Code {
            return false;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(
            row.block.text.clone(),
        ));
        true
    }

    fn selected_text(&self, whole_messages: bool) -> Option<String> {
        let range = self.selection?.range();
        let (mut start, mut end) = (*range.start(), *range.end() + 1);
        if whole_messages {
            let first = self.rows[start].message;
            let last = self.rows[end - 1].message;
            start = self.rows.partition_point(|row| row.message < first);
            end = self.rows.partition_point(|row| row.message <= last);
        }
        let mut copied = String::new();
        for row in &self.rows[start..end] {
            if row.block.kind == BlockKind::VoiceTranscript
                && !row.voice_expanded
            {
                continue;
            }
            if !copied.is_empty() {
                copied.push_str("\n\n");
            }
            if whole_messages && row.first {
                copied.push_str(self.role_label(row.role));
                copied.push('\n');
            }
            if let Some(activity) = &row.activity {
                activity.append_clipboard(&mut copied);
            } else {
                copied.push_str(&row.block.text);
            }
        }
        (!copied.is_empty()).then_some(copied)
    }
}
impl TranscriptPanel {
    pub(super) fn key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        if !mods.alt && !mods.platform && !mods.function {
            if mods.control {
                match (key, mods.shift) {
                    ("c", true) => self.copy(false, cx),
                    ("m", true) => self.copy(true, cx),
                    ("a", false) if self.list.item_count() > 0 => {
                        self.following = false;
                        self.selected_link = 0;
                        self.selection = Some(Selection {
                            anchor: 0,
                            cursor: self.rows.len() - 1,
                        });
                    }
                    _ => {}
                }
            } else {
                self.navigation(key, mods.shift, event.is_held, window, cx);
            }
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn navigation(
        &mut self,
        key: &str,
        shift: bool,
        held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match key {
            "escape" | "tab" => {
                self.terminal.read(cx).focus.clone().focus(window, cx);
            }
            "i" if !held => {
                if let Some(images) = self
                    .selection
                    .and_then(|selected| self.rows.get(selected.cursor))
                    .and_then(|row| self.image_links(row))
                {
                    images.open(0, window, cx);
                }
            }
            "pageup" if shift => self.load_older(),
            "left" | "right"
                if !shift && let Some(selection) = self.selection =>
            {
                let count = self.rows[selection.cursor].block.links.len();
                if count > 0 {
                    self.selected_link = if key == "right" {
                        (self.selected_link + 1) % count
                    } else {
                        (self.selected_link + count - 1) % count
                    };
                }
            }
            "enter" if !held && !shift => {
                if let Some(selection) = self.selection {
                    if let Some((_, url)) = self.rows[selection.cursor]
                        .block
                        .links
                        .get(self.selected_link)
                    {
                        cx.open_url(url);
                    } else if !self.copy_code_block(selection.cursor, cx) {
                        self.toggle_details(selection.cursor);
                    }
                }
            }
            "pageup" | "pagedown" if !shift => {
                self.following = false;
                self.list.scroll_by(px(if key == "pageup" {
                    -260.
                } else {
                    260.
                }));
            }
            "up" | "down" | "home" | "end" if self.list.item_count() > 0 => {
                let start = self.history_start.unwrap_or_default();
                let last = self.rows.len() - 1;
                let current = self.selection.map_or_else(
                    || {
                        (start + self.list.logical_scroll_top().item_ix)
                            .min(last)
                    },
                    |selection| selection.cursor,
                );
                let index = match key {
                    "up" => current.saturating_sub(1).max(start),
                    "down" => (current + 1).min(last),
                    "home" => start,
                    _ => last,
                };
                self.select(index, shift);
            }
            _ => {}
        }
    }
}
