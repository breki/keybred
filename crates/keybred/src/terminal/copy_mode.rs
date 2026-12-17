use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::vi_mode::ViMotion;

use super::TerminalModel;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CopyMode {
    Character,
    Line,
}

impl TerminalModel {
    pub(crate) fn copy_mode(&self) -> Option<CopyMode> {
        self.term
            .mode()
            .contains(TermMode::VI)
            .then_some(self.copy_selection_kind)
    }

    pub(crate) fn start_copy_mode(&mut self) {
        if self.copy_mode().is_some() {
            return;
        }
        self.copy_selection_kind = CopyMode::Character;
        self.term.toggle_vi_mode();
    }

    pub(crate) fn stop_copy_mode(&mut self) {
        if self.copy_mode().is_none() {
            return;
        }
        self.term.selection = None;
        self.term.toggle_vi_mode();
    }

    pub(crate) fn set_copy_mode(&mut self, mode: CopyMode) {
        self.copy_selection_kind = mode;
        let kind = match mode {
            CopyMode::Character => SelectionType::Simple,
            CopyMode::Line => SelectionType::Lines,
        };
        let selection = self.term.selection.get_or_insert_with(|| {
            Selection::new(kind, self.term.vi_mode_cursor.point, Side::Left)
        });
        selection.ty = kind;
        selection.include_all();
    }

    pub(crate) fn move_copy_cursor(&mut self, motion: ViMotion, extend: bool) {
        let linewise = self.copy_selection_kind == CopyMode::Line;
        if !extend {
            self.term.selection = None;
        } else if self.term.selection.is_none() {
            self.set_copy_mode(self.copy_selection_kind);
        }

        let point = self.term.vi_mode_cursor.point;
        let target = match (linewise, motion) {
            (true, ViMotion::Up) => {
                Some(self.term.line_search_left(point).line - 1)
            }
            (true, ViMotion::Down) => {
                Some(self.term.line_search_right(point).line + 1)
            }
            _ => None,
        };
        if let Some(target) = target {
            if (self.term.topmost_line()..=self.term.bottommost_line())
                .contains(&target)
            {
                let start =
                    self.term.line_search_left(Point::new(target, Column(0)));
                self.term.vi_goto_point(start);
            }
        } else {
            self.term.vi_motion(motion);
        }
        if linewise && !extend {
            self.set_copy_mode(CopyMode::Line);
        }
    }

    pub(crate) fn copied_text(&self) -> Option<String> {
        self.term.selection_to_string()
    }

    /// Return the selected text and exit keyboard copy mode.
    pub(crate) fn complete_copy(&mut self) -> Option<String> {
        let text = self.copied_text();
        self.stop_copy_mode();
        text
    }

    pub(crate) fn start_mouse_selection(
        &mut self,
        column: usize,
        row: usize,
        side: Side,
    ) {
        self.stop_copy_mode();
        let (point, side) = self.mouse_selection_anchor(column, row, side);
        self.term.selection =
            Some(Selection::new(SelectionType::Simple, point, side));
    }

    pub(crate) fn extend_mouse_selection(
        &mut self,
        column: usize,
        row: usize,
        side: Side,
    ) {
        let (point, side) = self.mouse_selection_anchor(column, row, side);
        if let Some(selection) = &mut self.term.selection {
            selection.update(point, side);
        }
    }

    pub(crate) fn clear_mouse_selection(&mut self) -> bool {
        self.copy_mode().is_none() && self.term.selection.take().is_some()
    }

    fn mouse_selection_anchor(
        &self,
        column: usize,
        row: usize,
        side: Side,
    ) -> (Point, Side) {
        let row = row.min(self.term.screen_lines() - 1);
        let line = i32::try_from(row).unwrap_or(i32::MAX)
            - i32::try_from(self.scroll_offset()).unwrap_or(i32::MAX);
        let last = self.term.columns() - 1;
        let point = Point::new(Line(line), Column(column.min(last)));
        (point, if column > last { Side::Right } else { side })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_selection_copies_across_soft_wraps_and_in_scrollback() {
        let mut model = TerminalModel::new(4, 3);
        model.feed(b"abcdef\r\nghi\r\nlast");
        model.scroll(1);
        model.start_mouse_selection(1, 0, Side::Left);
        model.extend_mouse_selection(1, 1, Side::Right);
        assert_eq!(model.complete_copy().as_deref(), Some("bcdef"));
        assert_eq!(model.copied_text().as_deref(), Some("bcdef"));
        assert_eq!(model.copy_mode(), None);
        model.start_mouse_selection(1, 1, Side::Right);
        model.extend_mouse_selection(1, 0, Side::Left);
        assert_eq!(model.copied_text().as_deref(), Some("bcdef"));
        model.clear_mouse_selection();
        assert!(model.copied_text().is_none());
    }

    #[test]
    fn mouse_selection_copies_the_whole_wide_glyph() {
        let mut model = TerminalModel::new(8, 2);
        model.feed("a界b".as_bytes());
        model.start_mouse_selection(2, 0, Side::Left);
        assert!(model.copied_text().is_none());
        model.extend_mouse_selection(2, 0, Side::Right);
        assert_eq!(model.copied_text().as_deref(), Some("界"));
    }

    #[test]
    fn mouse_selection_from_right_padding_includes_the_last_column() {
        let mut model = TerminalModel::new(4, 2);
        model.feed(b"abcd");
        model.start_mouse_selection(4, 0, Side::Left);
        model.extend_mouse_selection(2, 0, Side::Left);
        assert_eq!(model.copied_text().as_deref(), Some("cd"));
    }

    #[test]
    fn switching_to_alternate_screen_reanchors_copy_cursor() {
        let mut model = TerminalModel::new(8, 2);
        model.feed(b"first\r\nsecond\r\nthird\r\nfourth\r\nfifth");
        model.start_copy_mode();
        for _ in 0..4 {
            model.move_copy_cursor(ViMotion::Up, true);
        }
        assert_eq!(model.scroll_offset(), 3);

        model.feed(b"\x1b[?1049h");
        assert_eq!(model.copy_mode(), Some(CopyMode::Character));
        assert!(model.copied_text().is_none());
        assert!(model.frame().cursor.is_some());
        model.move_copy_cursor(ViMotion::Left, false);

        model.feed(b"\x1b[?1049l");
        assert!(model.frame().cursor.is_some());
    }

    #[test]
    fn whole_line_copy_joins_wraps_and_preserves_line_breaks() {
        let mut model = TerminalModel::new(8, 3);
        model.feed(b"alpha-beta\r\nsecond\r\nthird");
        model.start_copy_mode();
        model.set_copy_mode(CopyMode::Line);
        assert_eq!(model.copied_text().as_deref(), Some("third\n"));
        model.move_copy_cursor(ViMotion::Up, true);
        model.move_copy_cursor(ViMotion::Up, true);
        assert_eq!(
            model.copied_text().as_deref(),
            Some("alpha-beta\nsecond\nthird\n")
        );
        assert!(model.scroll_offset() > 0);
        assert_eq!(model.frame().cursor, Some((0, 0)));
        model.move_copy_cursor(ViMotion::Down, false);
        assert_eq!(model.copied_text().as_deref(), Some("second\n"));
        model.feed(b"\x1bcnew line");
        assert_eq!(model.copy_mode(), Some(CopyMode::Line));
        model.move_copy_cursor(ViMotion::Down, true);
        assert_eq!(model.copied_text().as_deref(), Some("new line\n\n"));
        model.set_copy_mode(CopyMode::Character);
        assert_eq!(model.copy_mode(), Some(CopyMode::Character));
    }

    #[test]
    fn character_copy_highlights_and_clears_on_exit() {
        let mut model = TerminalModel::new(8, 2);
        model.feed("aé中z".as_bytes());
        model.start_copy_mode();
        assert!(model.copied_text().is_none());
        model.move_copy_cursor(ViMotion::Left, false);
        model.move_copy_cursor(ViMotion::Left, true);
        model.start_copy_mode();
        assert_eq!(model.copied_text().as_deref(), Some("中z"));
        assert_ne!(model.frame().cells[2].background, model.theme.background);
        assert_eq!(model.complete_copy().as_deref(), Some("中z"));
        assert_eq!(model.copy_mode(), None);
        assert!(model.copied_text().is_none());
        assert_eq!(model.frame().cells[2].background, model.theme.background);

        model.start_copy_mode();
        assert!(model.complete_copy().is_none());
        assert_eq!(model.copy_mode(), None);
        model.stop_copy_mode();
        assert_eq!(model.copy_mode(), None);
    }

    #[test]
    fn selecting_a_wide_glyph_highlights_both_cells() {
        let mut model = TerminalModel::new(8, 2);
        model.feed("a界".as_bytes());
        model.start_copy_mode();
        model.move_copy_cursor(ViMotion::Left, false);
        model.move_copy_cursor(ViMotion::Left, false);
        model.move_copy_cursor(ViMotion::Right, false);
        model.set_copy_mode(CopyMode::Character);
        let frame = model.frame();
        assert_eq!(model.copied_text().as_deref(), Some("界"));
        assert_ne!(frame.cells[1].background, model.theme.background);
        assert_eq!(frame.cells[2].background, frame.cells[1].background);
    }
}
