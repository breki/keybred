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
    link: Option<String>,
    link_range: Option<usize>,
}

fn web_url(url: &str) -> bool {
    let Some((scheme, site)) = url.split_once("://") else {
        return false;
    };
    (scheme.eq_ignore_ascii_case("https")
        || scheme.eq_ignore_ascii_case("http"))
        && !site.starts_with(['/', '?', '#'])
        && !site.is_empty()
        && !site.contains(|c: char| {
            c.is_whitespace() || c.is_control() || c == '\\'
        })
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
            Tag::Link { dest_url, .. } => {
                self.link = web_url(&dest_url).then(|| dest_url.into_string());
                self.inline.link = self.link.is_some();
            }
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
            TagEnd::Link => {
                self.inline.link = false;
                self.link = None;
                self.link_range = None;
            }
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
        let end = self.block.text.len();
        if let Some(url) = self.link.as_ref().filter(|_| start < end) {
            let index = *self.link_range.get_or_insert_with(|| {
                self.block.links.push((start..end, url.clone()));
                self.block.links.len() - 1
            });
            self.block.links[index].0.end = end;
        }
        if inline != Inline::default() && !text.is_empty() {
            self.block.highlights.push((start..end, inline));
        }
    }

    fn flush(&mut self) {
        let mut block = std::mem::take(&mut self.block);
        self.link_range = None;
        if !block.text.trim().is_empty() {
            if self.quotes > 0 && block.kind == BlockKind::Paragraph {
                block.kind = BlockKind::Quote;
            }
            self.blocks.push(block);
        }
    }
}
