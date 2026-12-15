use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Point, Side};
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
}

#[cfg(test)]
mod tests {
    use super::*;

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
        model.stop_copy_mode();
        model.stop_copy_mode();
        assert_eq!(model.copy_mode(), None);
        assert!(model.copied_text().is_none());
        assert_eq!(model.frame().cells[2].background, model.theme.background);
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
