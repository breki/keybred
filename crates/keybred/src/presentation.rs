//! Grid-aligned drawing plans, independent of the native renderer.

use crate::terminal::{CellSnapshot, TerminalTheme, readable_text};

/// Adjacent cells with one background color.
#[derive(Debug)]
pub struct BackgroundSpan {
    /// First grid column.
    pub column: usize,
    /// Number of grid columns.
    pub columns: usize,
    /// Packed RGB color.
    pub color: u32,
}

/// Text that can be shaped together at one grid position.
#[derive(Debug)]
pub struct TextSpan {
    /// First grid column.
    pub column: usize,
    /// Adjacent ASCII text, or one Unicode terminal cell.
    pub text: String,
    /// Packed RGB color.
    pub foreground: u32,
    /// Bold styling.
    pub bold: bool,
    /// Italic styling.
    pub italic: bool,
    /// Underline styling.
    pub underline: bool,
}

impl TextSpan {
    fn same_style(&self, cell: &CellSnapshot, foreground: u32) -> bool {
        self.foreground == foreground
            && self.bold == cell.bold
            && self.italic == cell.italic
            && self.underline == cell.underline
    }
}

/// Coalesced background and text operations for one terminal row.
#[derive(Debug)]
pub struct RowPlan {
    /// Non-default backgrounds, painted before any glyphs.
    pub backgrounds: Vec<BackgroundSpan>,
    /// Text spans positioned in grid columns.
    pub text: Vec<TextSpan>,
}

impl RowPlan {
    /// Group ASCII cells while keeping Unicode and hidden cells aligned.
    pub fn new(cells: &[CellSnapshot]) -> Self {
        let theme = TerminalTheme::default();
        Self::with_theme(cells, theme, theme.background)
    }

    pub(crate) fn with_theme(
        cells: &[CellSnapshot],
        theme: TerminalTheme,
        pane_background: u32,
    ) -> Self {
        let mut plan = Self {
            backgrounds: Vec::new(),
            text: Vec::new(),
        };
        let mut previous_colors = None;
        for (column, cell) in cells.iter().enumerate() {
            if cell.background != theme.background {
                if let Some(last) = plan.backgrounds.last_mut()
                    && last.color == cell.background
                    && last.column + last.columns == column
                {
                    last.columns += 1;
                } else {
                    plan.backgrounds.push(BackgroundSpan {
                        column,
                        columns: 1,
                        color: cell.background,
                    });
                }
            }
            if cell.text.is_empty() {
                continue;
            }
            let colors = (cell.foreground, cell.background);
            let foreground = match previous_colors {
                Some((previous, adjusted)) if previous == colors => adjusted,
                _ => {
                    let adjusted = if colors.1 == theme.background
                        && pane_background != theme.background
                    {
                        if colors.0 == colors.1 {
                            pane_background
                        } else {
                            readable_text(colors.0, pane_background)
                        }
                    } else {
                        theme.readable_text(colors.0, colors.1)
                    };
                    previous_colors = Some((colors, adjusted));
                    adjusted
                }
            };
            let ascii = cell.text.len() == 1 && cell.text.is_ascii();
            if ascii
                && let Some(last) = plan.text.last_mut()
                && last.text.is_ascii()
                && last.column + last.text.len() == column
                && last.same_style(cell, foreground)
            {
                last.text.push_str(&cell.text);
            } else {
                plan.text.push(TextSpan {
                    column,
                    text: cell.text.clone(),
                    foreground,
                    bold: cell.bold,
                    italic: cell.italic,
                    underline: cell.underline,
                });
            }
        }
        for span in &mut plan.text {
            if !span.underline {
                span.text.truncate(span.text.trim_end_matches(' ').len());
            }
        }
        plan.text.retain(|span| !span.text.is_empty());
        plan
    }
}

/// Window border or corner used for compositor-managed resizing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowEdge {
    /// Top border.
    Top,
    /// Bottom border.
    Bottom,
    /// Left border.
    Left,
    /// Right border.
    Right,
    /// Top-left corner.
    TopLeft,
    /// Top-right corner.
    TopRight,
    /// Bottom-left corner.
    BottomLeft,
    /// Bottom-right corner.
    BottomRight,
}

/// Hit-test the resize border without intercepting terminal content.
pub fn resize_edge(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    border: f32,
) -> Option<WindowEdge> {
    match (
        x < border,
        x >= width - border,
        y < border,
        y >= height - border,
    ) {
        (true, _, true, _) => Some(WindowEdge::TopLeft),
        (_, true, true, _) => Some(WindowEdge::TopRight),
        (true, _, _, true) => Some(WindowEdge::BottomLeft),
        (_, true, _, true) => Some(WindowEdge::BottomRight),
        (_, _, true, _) => Some(WindowEdge::Top),
        (_, _, _, true) => Some(WindowEdge::Bottom),
        (true, _, _, _) => Some(WindowEdge::Left),
        (_, true, _, _) => Some(WindowEdge::Right),
        _ => None,
    }
}
