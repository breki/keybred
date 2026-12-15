//! Resolve web links from terminal cells on demand.

use super::{Column, Dimensions, Flags, Line, Point, TerminalModel};

const MAX_LINK_CELLS: usize = 8192;

impl TerminalModel {
    pub(crate) fn copy_cursor_link(&self) -> Option<String> {
        self.copy_mode()?;
        let point = self.term.vi_mode_cursor.point;
        let offset = i32::try_from(self.term.grid().display_offset()).ok()?;
        self.link_at(
            point.column.0,
            usize::try_from(point.line.0 + offset).ok()?,
        )
    }

    /// Find a web URL at a visible grid position, including in scrollback.
    pub fn link_at(&self, column: usize, row: usize) -> Option<String> {
        let columns = self.term.columns();
        if column >= columns || row >= self.term.screen_lines() {
            return None;
        }
        let grid = self.term.grid();
        let line = Line(
            i32::try_from(row).ok()?
                - i32::try_from(grid.display_offset()).ok()?,
        );
        let point = Point::new(line, Column(column));
        if grid[point].flags.contains(Flags::HIDDEN) {
            return None;
        }
        if let Some(link) = grid[point].hyperlink() {
            return web_url(link.uri()).map(str::to_owned);
        }
        let last = Column(columns - 1);
        let wraps =
            |line| grid[Point::new(line, last)].flags.contains(Flags::WRAPLINE);
        let mut start = line;
        let mut end = line;
        let row_limit =
            i32::try_from((MAX_LINK_CELLS / columns).max(1)).ok()?;
        while start > grid.topmost_line()
            && line.0 - start.0 < row_limit
            && wraps(start - 1)
        {
            start -= 1;
        }
        while end < grid.bottommost_line()
            && end.0 - line.0 < row_limit
            && wraps(end)
        {
            end += 1;
        }
        let mut text = String::new();
        let mut click = None;
        for line_index in start.0..=end.0 {
            for col in 0..columns {
                let cell = &grid[Point::new(Line(line_index), Column(col))];
                if col == column && line_index == line.0 {
                    click = Some(text.len());
                }
                if cell.flags.intersects(
                    Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER,
                ) {
                    if col == column && line_index == line.0 {
                        click = text
                            .char_indices()
                            .next_back()
                            .map(|(index, _)| index);
                    }
                    continue;
                }
                text.push(if cell.flags.contains(Flags::HIDDEN) {
                    ' '
                } else {
                    cell.c
                });
                if let Some(marks) = cell.zerowidth() {
                    text.extend(marks);
                }
            }
        }
        plain_link(&text, click?).map(str::to_owned)
    }
}

fn web_url(url: &str) -> Option<&str> {
    let (scheme, address) = url.split_once("://")?;
    let authority = address.split(['/', '?', '#']).next()?;
    ((scheme.eq_ignore_ascii_case("https")
        || scheme.eq_ignore_ascii_case("http"))
        && !authority.is_empty()
        && !url
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace() || ch == '\\'))
    .then_some(url)
}

fn plain_link(text: &str, position: usize) -> Option<&str> {
    let boundary = |ch: char| {
        ch.is_whitespace() || matches!(ch, '<' | '>' | '"' | '\'' | '`')
    };
    let on = text.get(position..)?.chars().next()?;
    if boundary(on) {
        return None;
    }
    let start = text[..position]
        .char_indices()
        .rfind(|(_, ch)| boundary(*ch))
        .map_or(0, |(pos, ch)| pos + ch.len_utf8());
    let can_end = text[position..]
        .find(boundary)
        .map_or(text.len(), |i| position + i);
    let token = &text[start..can_end];
    let scheme = token.char_indices().find_map(|(i, _)| {
        let candidate = &token[i..];
        (candidate
            .get(..8)
            .is_some_and(|s| s.eq_ignore_ascii_case("https://"))
            || candidate
                .get(..7)
                .is_some_and(|s| s.eq_ignore_ascii_case("http://")))
        .then_some(i)
    })?;
    let mut url = &token[scheme..];
    loop {
        url = url.trim_end_matches(['.', ',', ';', ':', '!', '?']);
        let Some(close) = url.chars().next_back() else {
            break;
        };
        let open = match close {
            ')' => '(',
            ']' => '[',
            '}' => '{',
            _ => break,
        };
        if url.matches(close).count() <= url.matches(open).count() {
            break;
        }
        url = &url[..url.len() - 1];
    }
    (start + scheme..start + scheme + url.len())
        .contains(&position)
        .then(|| web_url(url))
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concealed_osc8_text_is_not_clickable() {
        let mut model = TerminalModel::new(72, 2);
        model.feed(b"\x1b]8;;https://example.test/hidden\x07\x1b[8mHidden\x1b[0mVisible\x1b]8;;\x07");
        assert_eq!(model.link_at(1, 0), None);
        assert_eq!(
            model.link_at(7, 0).as_deref(),
            Some("https://example.test/hidden")
        );
    }

    #[test]
    fn resolves_prose_links_without_trailing_punctuation() {
        let mut model = TerminalModel::new(72, 2);
        model.feed(b"See (https://example.test/a_(b)), now.");
        assert_eq!(
            model.link_at(6, 0).as_deref(),
            Some("https://example.test/a_(b)")
        );
        assert_eq!(model.link_at(4, 0), None);
        assert_eq!(model.link_at(31, 0), None);
    }

    #[test]
    fn resolves_osc8_and_skips_non_web_schemes() {
        let mut model = TerminalModel::new(72, 2);
        model.feed(b"\x1b]8;;https://example.test/real\x1b\\Label\x1b]8;;\x1b\\ \x1b]8;;file:///tmp/file\x1b\\File\x1b]8;;\x1b\\");
        assert_eq!(
            model.link_at(4, 0).as_deref(),
            Some("https://example.test/real")
        );
        assert_eq!(model.link_at(6, 0), None);
        assert_eq!(model.link_at(72, 0), None);
        assert_eq!(model.copy_cursor_link(), None);
        model.start_copy_mode();
        model.term.vi_mode_cursor.point = Point::new(Line(0), Column(2));
        assert_eq!(
            model.copy_cursor_link().as_deref(),
            Some("https://example.test/real")
        );
    }

    #[test]
    fn resolves_plain_links_across_soft_wraps_and_in_scrollback() {
        let mut model = TerminalModel::new(12, 3);
        model.feed(b"https://example.test/path\r\nnext\r\nlast");
        model.scroll(2);
        assert_eq!(
            model.link_at(2, 0).as_deref(),
            Some("https://example.test/path")
        );
        assert_eq!(
            model.link_at(1, 1).as_deref(),
            Some("https://example.test/path")
        );
    }
}
