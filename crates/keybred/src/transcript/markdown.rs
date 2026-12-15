use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use super::{Block, BlockKind, Inline};

pub(super) fn parse(text: &str) -> Vec<Block> {
    let mut document = Document::default();
    let options = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES;
    for event in Parser::new_ext(text, options) {
        document.event(event);
    }
    document.flush();
    document.blocks
}

#[derive(Default)]
struct Document {
    blocks: Vec<Block>,
    block: Block,
    inline: Inline,
    lists: Vec<Option<u64>>,
    quotes: usize,
    image: Option<(String, String)>,
    item_prefix: Option<String>,
}

impl Document {
    fn event(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) | Event::InlineHtml(text) | Event::Html(text) => {
                self.text(&text, self.inline);
            }
            Event::Code(text) => {
                self.text(
                    &text,
                    Inline {
                        code: true,
                        ..self.inline
                    },
                );
            }
            Event::SoftBreak => self.text(" ", self.inline),
            Event::HardBreak => self.text("\n", self.inline),
            Event::TaskListMarker(checked) => {
                self.text(if checked { "[x] " } else { "[ ] " }, self.inline);
            }
            Event::Rule => {
                self.flush();
                self.text("―――", Inline::default());
                self.flush();
            }
            _ => {}
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Heading { .. } => self.block.kind = BlockKind::Heading,
            Tag::BlockQuote(_) => self.quotes += 1,
            Tag::CodeBlock(_) => self.block.kind = BlockKind::Code,
            Tag::Strong => self.inline.bold = true,
            Tag::Emphasis => self.inline.italic = true,
            Tag::Strikethrough => self.inline.strike = true,
            Tag::Link { .. } => self.inline.link = true,
            Tag::List(start) => self.lists.push(start),
            Tag::Item => {
                let marker = match self.lists.last_mut() {
                    Some(Some(number)) => {
                        let prefix = format!("{number}. ");
                        *number = number.saturating_add(1);
                        prefix
                    }
                    _ => "• ".into(),
                };
                self.item_prefix = Some(format!(
                    "{}{marker}",
                    "  ".repeat(self.lists.len().saturating_sub(1))
                ));
            }
            Tag::Image { dest_url, .. } => {
                self.flush();
                self.image = Some((dest_url.into_string(), String::new()));
            }
            Tag::TableCell if !self.block.text.is_empty() => {
                self.text("  │  ", Inline::default());
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph
            | TagEnd::Heading(_)
            | TagEnd::CodeBlock
            | TagEnd::Item
            | TagEnd::TableHead
            | TagEnd::TableRow => self.flush(),
            TagEnd::BlockQuote(_) => {
                self.quotes = self.quotes.saturating_sub(1);
            }
            TagEnd::Strong => self.inline.bold = false,
            TagEnd::Emphasis => self.inline.italic = false,
            TagEnd::Strikethrough => self.inline.strike = false,
            TagEnd::Link => self.inline.link = false,
            TagEnd::List(_) => {
                self.lists.pop();
            }
            TagEnd::Image => {
                if let Some((target, label)) = self.image.take() {
                    self.blocks.push(Block::image(label, target));
                }
            }
            _ => {}
        }
    }

    fn text(&mut self, text: &str, inline: Inline) {
        if let Some((_, label)) = &mut self.image {
            label.push_str(text);
            return;
        }
        if let Some(prefix) = self.item_prefix.take() {
            self.block.text.push_str(&prefix);
        }
        let start = self.block.text.len();
        self.block.text.push_str(text);
        if inline != Inline::default() && !text.is_empty() {
            self.block
                .highlights
                .push((start..self.block.text.len(), inline));
        }
    }

    fn flush(&mut self) {
        let mut block = std::mem::take(&mut self.block);
        if !block.text.trim().is_empty() {
            if self.quotes > 0 && block.kind == BlockKind::Paragraph {
                block.kind = BlockKind::Quote;
            }
            self.blocks.push(block);
        }
    }
}
