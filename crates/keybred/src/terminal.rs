//! Headless terminal state and keyboard encoding.

mod copy_mode;
mod links;
pub(crate) use copy_mode::CopyMode;

use std::sync::LazyLock;
use std::sync::mpsc::{self, Receiver, Sender};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, MIN_COLUMNS, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, Processor, Rgb};

/// Default terminal background and window clear color.
pub const BACKGROUND: u32 = 0x1e_1e_2e;
const FOREGROUND: u32 = 0xcd_d6_f4;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ColorScheme {
    Dark,
    Light,
}

impl ColorScheme {
    pub(crate) fn inactive_background(self, background: u32) -> u32 {
        let shade = match self {
            // Even the brightest project tint must stay darker than the
            // untinted Session Stream when the stream has focus.
            Self::Dark => 65,
            Self::Light => 8,
        };
        mix_color(background, 0, shade)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct TerminalTheme {
    pub(crate) background: u32,
    pub(crate) foreground: u32,
    cursor: u32,
    scheme: ColorScheme,
}

impl Default for TerminalTheme {
    fn default() -> Self {
        Self::new(ColorScheme::Dark, None)
    }
}

impl TerminalTheme {
    pub(crate) const LIGHT_BACKGROUND: u32 = 0xf6_f8_fc;

    pub(crate) fn new(scheme: ColorScheme, accent: Option<u32>) -> Self {
        let (mut background, mut foreground) = match scheme {
            ColorScheme::Dark => (BACKGROUND, FOREGROUND),
            ColorScheme::Light => (Self::LIGHT_BACKGROUND, 0x20_2b_40),
        };
        let mut cursor = foreground;
        if let Some(accent) = accent {
            let tint = if scheme == ColorScheme::Light { 12 } else { 18 };
            background = mix_color(background, accent, tint);
            foreground =
                readable_text(mix_color(foreground, accent, 16), background);
            cursor = readable_text(accent, background);
        }
        Self {
            background,
            foreground,
            cursor,
            scheme,
        }
    }

    pub(crate) fn readable_text(self, foreground: u32, background: u32) -> u32 {
        if background != self.background
            || foreground == background
            || foreground == self.foreground
        {
            return foreground;
        }
        readable_text(foreground, background)
    }
}

pub(crate) fn readable_text(foreground: u32, background: u32) -> u32 {
    let background = luminance(background);
    if contrast_ratio(luminance(foreground), background) >= 4.5 {
        return foreground;
    }
    let target = if background > 0.179 { 0 } else { 0xff_ff_ff };
    let mut low = 1;
    let mut high = 100;
    while low < high {
        let weight = u32::midpoint(low, high);
        let adjusted = mix_color(foreground, target, weight);
        if contrast_ratio(luminance(adjusted), background) >= 4.5 {
            high = weight;
        } else {
            low = weight + 1;
        }
    }
    mix_color(foreground, target, low)
}

pub(crate) fn mix_color(from: u32, to: u32, percent: u32) -> u32 {
    let channel = |shift: u32| {
        let start = (from >> shift) & 0xff;
        let end = (to >> shift) & 0xff;
        ((start * (100 - percent) + end * percent + 50) / 100) << shift
    };
    channel(16) | channel(8) | channel(0)
}

#[cfg(test)]
mod theme_tests {
    use super::*;
    use crate::projects::ProjectColor;

    #[test]
    fn light_ansi_black_and_white_pairs_keep_their_contrast() {
        let mut model = TerminalModel::new(8, 2);
        model.theme = TerminalTheme::new(ColorScheme::Light, None);
        model.feed(b"\x1b[30;47mA\x1b[37;40mB\x1b[30;107mC\x1b[97;40mD");
        let frame = model.frame();
        for cell in &frame.cells[..4] {
            let foreground =
                model.theme.readable_text(cell.foreground, cell.background);
            assert!(
                contrast_ratio(
                    luminance(foreground),
                    luminance(cell.background)
                ) >= 4.5,
                "low contrast for {:?}",
                cell.text
            );
        }
    }

    #[test]
    fn light_terminal_colors_are_readable_for_every_project() {
        let mut model = TerminalModel::new(8, 2);
        for accent in std::iter::once(None)
            .chain(ProjectColor::ALL.into_iter().map(|color| Some(color.rgb())))
        {
            model.theme = TerminalTheme::new(ColorScheme::Light, accent);
            let theme = model.theme;
            for index in 0..256 {
                let resolved = model.palette(index);
                let text = theme.readable_text(resolved, theme.background);
                assert!(
                    contrast_ratio(
                        luminance(text),
                        luminance(theme.background)
                    ) >= 4.5
                );
            }
            assert!(
                contrast_ratio(
                    luminance(theme.cursor),
                    luminance(theme.background)
                ) >= 4.5
            );
        }
    }

    #[test]
    fn project_palette_preserves_readable_colors_and_lifts_dark_text() {
        let model = TerminalModel::new(8, 2);
        for color in ProjectColor::ALL {
            let theme =
                TerminalTheme::new(ColorScheme::Dark, Some(color.rgb()));
            for foreground in (0..256)
                .map(|index| model.palette(index))
                .chain([0x04_11_22, FOREGROUND, theme.foreground])
                .filter(|foreground| *foreground != theme.background)
            {
                let adjusted =
                    theme.readable_text(foreground, theme.background);
                assert!(
                    contrast_ratio(
                        luminance(adjusted),
                        luminance(theme.background)
                    ) >= 4.5
                );
            }
            assert_eq!(
                theme.readable_text(FOREGROUND, theme.background),
                FOREGROUND
            );
            assert_eq!(theme.readable_text(0x04_11_22, 0xff_ff_ff), 0x04_11_22);
            assert_eq!(
                theme.readable_text(theme.background, theme.background),
                theme.background
            );
        }
    }

    #[test]
    fn project_tints_preserve_focus_contrast_in_both_directions() {
        for scheme in [ColorScheme::Dark, ColorScheme::Light] {
            let stream = TerminalTheme::new(scheme, None).background;
            let inactive_stream = scheme.inactive_background(stream);
            for color in ProjectColor::ALL {
                let terminal =
                    TerminalTheme::new(scheme, Some(color.rgb())).background;
                let inactive_terminal = scheme.inactive_background(terminal);
                assert!(
                    luminance(terminal) > luminance(inactive_stream),
                    "{color:?}"
                );
                assert!(
                    luminance(stream) > luminance(inactive_terminal),
                    "{color:?}"
                );
            }
        }
    }

    #[test]
    fn inactive_panes_darken_default_cells_and_keep_text_readable() {
        for scheme in [ColorScheme::Dark, ColorScheme::Light] {
            let mut model = TerminalModel::new(8, 2);
            let theme =
                TerminalTheme::new(scheme, Some(ProjectColor::Blue.rgb()));
            model.theme = theme;
            model.feed(b"\x1b[38;2;118;118;118mA\x1b[37;40mB");
            let frame = model.frame();
            let background = scheme.inactive_background(theme.background);
            assert!(luminance(background) < luminance(theme.background));
            let plan = crate::presentation::RowPlan::with_theme(
                &frame.cells[..frame.columns],
                theme,
                background,
            );
            assert!(
                contrast_ratio(
                    luminance(plan.text[0].foreground),
                    luminance(background)
                ) >= 4.5
            );
            assert_eq!(plan.backgrounds[0].column, 1);
            assert_eq!(plan.backgrounds[0].color, frame.cells[1].background);
            assert_eq!(plan.text[1].foreground, frame.cells[1].foreground);
        }
    }

    #[test]
    fn row_shaping_lifts_dark_text_without_painting_default_background_cells() {
        let mut model = TerminalModel::new(8, 2);
        model.theme = TerminalTheme::new(
            ColorScheme::Dark,
            Some(ProjectColor::Blue.rgb()),
        );
        model.feed(b"\x1b[38;2;4;17;34mdark");
        let frame = model.frame();
        let plan = crate::presentation::RowPlan::with_theme(
            &frame.cells[..frame.columns],
            model.theme,
            model.theme.background,
        );
        assert!(plan.backgrounds.is_empty());
        assert_eq!(plan.text[0].text, "dark");
        assert_ne!(plan.text[0].foreground, frame.cells[0].foreground);
        assert!(
            contrast_ratio(
                luminance(plan.text[0].foreground),
                luminance(model.theme.background)
            ) >= 4.5
        );
    }

    #[test]
    fn palette_queries_follow_project_defaults_and_terminal_overrides() {
        let mut model = TerminalModel::new(8, 2);
        model.theme = TerminalTheme::new(
            ColorScheme::Dark,
            Some(ProjectColor::Peach.rgb()),
        );
        model.feed(b"\x1b[31mred\x1b[0m\x1b]11;?\x07");
        let frame = model.frame();
        assert_eq!(frame.cells[0].foreground, 0xf3_8b_a8);
        assert_eq!(frame.cells[0].background, model.theme.background);
        let [_, r, g, b] = model.theme.background.to_be_bytes();
        let expected =
            format!("rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}");
        assert!(
            String::from_utf8(model.take_responses())
                .unwrap()
                .contains(&expected)
        );
        model.feed(b"\x1b]11;#112233\x07");
        assert_eq!(model.frame().cells[0].background, 0x11_22_33);
    }
}

fn luminance(color: u32) -> f32 {
    static SRGB: LazyLock<[f32; 256]> = LazyLock::new(|| {
        std::array::from_fn(|index| {
            let channel =
                f32::from(u8::try_from(index).expect("8-bit channel")) / 255.0;
            if channel <= 0.040_45 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        })
    });
    let [_, r, g, b] = color.to_be_bytes();
    0.2126 * SRGB[usize::from(r)]
        + 0.7152 * SRGB[usize::from(g)]
        + 0.0722 * SRGB[usize::from(b)]
}

fn contrast_ratio(first: f32, second: f32) -> f32 {
    (first.max(second) + 0.05) / (first.min(second) + 0.05)
}

pub(crate) const MIN_PTY_COLUMNS: u16 = 2;
const _: () = assert!(MIN_COLUMNS == MIN_PTY_COLUMNS as usize);

/// Convert pixel bounds to valid terminal row and column counts.
pub fn grid_dimensions(
    width: f32,
    height: f32,
    cell_width: f32,
    cell_height: f32,
) -> (u16, u16) {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn cells(available: f32, cell: f32) -> u16 {
        if !available.is_finite() || !cell.is_finite() || cell <= 0.0 {
            return 1;
        }
        (available / cell).floor().clamp(1.0, f32::from(u16::MAX)) as u16
    }
    (
        cells(width, cell_width).max(MIN_PTY_COLUMNS),
        cells(height, cell_height),
    )
}

/// A key and its committed text, independent of the window framework.
#[derive(Clone, Debug, Default)]
#[allow(clippy::struct_excessive_bools)] // Independent keyboard modifiers.
pub struct Key {
    /// Platform key name, such as `up` or `enter`.
    pub name: String,
    /// Text produced by the active keyboard layout.
    pub text: Option<String>,
    /// Control modifier.
    pub control: bool,
    /// Alt modifier.
    pub alt: bool,
    /// Shift modifier.
    pub shift: bool,
    /// Operating-system command modifier.
    pub platform: bool,
}

impl Key {
    /// Construct a key from text or a terminal key name.
    pub fn text(text: &str) -> Self {
        Self {
            name: text.into(),
            text: Some(text.into()),
            ..Self::default()
        }
    }
}

/// A host action or byte sequence selected for a focused terminal.
#[derive(Debug, PartialEq, Eq)]
pub enum InputAction {
    /// Ask the platform clipboard for a paste.
    Paste,
    /// Move the viewport by a signed number of lines.
    Scroll(i32),
    /// Return the viewport to the current shell output.
    Bottom,
    /// Send these bytes to the shell.
    Send(Vec<u8>),
    /// Leave an unhandled platform key alone.
    Ignore,
}

/// Reserve paste and history shortcuts while preserving alternate screens.
pub fn input_action(
    key: &Key,
    model: &TerminalModel,
    page_rows: u16,
) -> InputAction {
    if key.name == "v" && ((key.control && key.shift) || key.platform) {
        return InputAction::Paste;
    }
    if key.shift
        && !key.control
        && !key.alt
        && !key.platform
        && !model.alternate_screen()
    {
        match key.name.as_str() {
            "up" => return InputAction::Scroll(1),
            "down" => return InputAction::Scroll(-1),
            "pageup" => return InputAction::Scroll(i32::from(page_rows)),
            "pagedown" => return InputAction::Scroll(-i32::from(page_rows)),
            "end" => return InputAction::Bottom,
            _ => {}
        }
    }
    encode_key(key, model.application_cursor())
        .map_or(InputAction::Ignore, InputAction::Send)
}

/// Encode traditional xterm keys without consuming application shortcuts.
pub fn encode_key(key: &Key, application_cursor: bool) -> Option<Vec<u8>> {
    if key.platform {
        return None;
    }
    if let Some(bytes) = named_sequence(key, application_cursor) {
        return Some(bytes);
    }
    let bytes = match key.name.as_str() {
        "enter" => vec![b'\r'],
        "escape" => vec![27],
        "backspace" if key.control => vec![8],
        "backspace" => vec![127],
        "tab" if key.control && !key.alt => {
            let modifier = 5 + u8::from(key.shift);
            return Some(format!("\x1b[27;{modifier};9~").into_bytes());
        }
        "tab" if key.shift => return Some(b"\x1b[Z".to_vec()),
        "tab" => vec![b'\t'],
        "space" if key.control => vec![0],
        "space" => vec![b' '],
        _ => {
            if key.control {
                let raw = key.name.as_bytes();
                if raw.len() != 1 || !raw[0].is_ascii() {
                    return None;
                }
                let upper = raw[0].to_ascii_uppercase();
                if (b'@'..=b'_').contains(&upper) {
                    vec![upper & 31]
                } else if upper == b'?' {
                    vec![127]
                } else {
                    return None;
                }
            } else {
                let text = key.text.clone().or_else(|| {
                    let mut characters = key.name.chars();
                    let character = characters.next()?;
                    if characters.next().is_some() {
                        return None;
                    }
                    Some(if key.shift {
                        character.to_uppercase().collect()
                    } else {
                        character.to_string()
                    })
                })?;
                text.into_bytes()
            }
        }
    };
    if key.alt {
        Some([&[27][..], &bytes].concat())
    } else {
        Some(bytes)
    }
}

#[test]
fn terminal_tab_forwarding_preserves_the_control_modifier() {
    let mut tab = Key::text("tab");
    assert_eq!(encode_key(&tab, false).as_deref(), Some(&b"\t"[..]));
    tab.shift = true;
    assert_eq!(encode_key(&tab, false).as_deref(), Some(&b"\x1b[Z"[..]));
    tab.control = true;
    assert_eq!(
        encode_key(&tab, false).as_deref(),
        Some(&b"\x1b[27;6;9~"[..])
    );
    tab.shift = false;
    assert_eq!(
        encode_key(&tab, false).as_deref(),
        Some(&b"\x1b[27;5;9~"[..])
    );
}

fn named_sequence(key: &Key, application_cursor: bool) -> Option<Vec<u8>> {
    let modifier = 1
        + u8::from(key.shift)
        + 2 * u8::from(key.alt)
        + 4 * u8::from(key.control);
    let cursor = match key.name.as_str() {
        "up" => Some('A'),
        "down" => Some('B'),
        "right" => Some('C'),
        "left" => Some('D'),
        "home" => Some('H'),
        "end" => Some('F'),
        _ => None,
    };
    if let Some(end) = cursor {
        return Some(if modifier > 1 {
            format!("\x1b[1;{modifier}{end}").into_bytes()
        } else if application_cursor {
            format!("\x1bO{end}").into_bytes()
        } else {
            format!("\x1b[{end}").into_bytes()
        });
    }
    let numbered = match key.name.as_str() {
        "insert" => Some(2),
        "delete" => Some(3),
        "pageup" => Some(5),
        "pagedown" => Some(6),
        "f5" => Some(15),
        "f6" => Some(17),
        "f7" => Some(18),
        "f8" => Some(19),
        "f9" => Some(20),
        "f10" => Some(21),
        "f11" => Some(23),
        "f12" => Some(24),
        _ => None,
    };
    if let Some(number) = numbered {
        return Some(if modifier > 1 {
            format!("\x1b[{number};{modifier}~").into_bytes()
        } else {
            format!("\x1b[{number}~").into_bytes()
        });
    }
    if let Some(end) = match key.name.as_str() {
        "f1" => Some('P'),
        "f2" => Some('Q'),
        "f3" => Some('R'),
        "f4" => Some('S'),
        _ => None,
    } {
        return Some(if modifier > 1 {
            format!("\x1b[1;{modifier}{end}").into_bytes()
        } else {
            format!("\x1bO{end}").into_bytes()
        });
    }
    None
}

/// One visible terminal cell; colors use packed RGB.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CellSnapshot {
    /// Base character and any combining marks; empty for wide spacers.
    pub text: String,
    /// Text color.
    pub foreground: u32,
    /// Cell background color.
    pub background: u32,
    /// Bold styling.
    pub bold: bool,
    /// Italic styling.
    pub italic: bool,
    /// Underline styling.
    pub underline: bool,
}

/// Visible viewport in row-major cell order.
#[derive(Clone, Debug)]
pub struct Frame {
    /// Columns in the viewport.
    pub columns: usize,
    /// Rows in the viewport.
    pub rows: usize,
    /// Every visible cell, including blank cells.
    pub cells: Vec<CellSnapshot>,
    /// Cursor column and row, including the copy cursor when active.
    pub cursor: Option<(usize, usize)>,
}

struct GridSize(usize, usize);

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        self.1
    }

    fn screen_lines(&self) -> usize {
        self.1
    }

    fn columns(&self) -> usize {
        self.0
    }
}

struct Events(Sender<Event>);

impl EventListener for Events {
    fn send_event(&self, event: Event) {
        let _ = self.0.send(event);
    }
}

/// Alacritty state and parser, usable without a display or shell process.
pub struct TerminalModel {
    term: Term<Events>,
    parser: Processor,
    events: Receiver<Event>,
    cell_pixels: (u16, u16),
    copy_selection_kind: CopyMode,
    pub(crate) theme: TerminalTheme,
}

impl TerminalModel {
    /// Create a terminal wide enough for a full-width glyph.
    pub fn new(columns: usize, rows: usize) -> Self {
        let (sender, events) = mpsc::channel();
        let config = Config {
            scrolling_history: 10_000,
            kitty_keyboard: false,
            ..Config::default()
        };
        Self {
            term: Term::new(
                config,
                &GridSize(columns.max(MIN_COLUMNS), rows.max(1)),
                Events(sender),
            ),
            parser: Processor::new(),
            events,
            cell_pixels: (0, 0),
            copy_selection_kind: CopyMode::Character,
            theme: TerminalTheme::default(),
        }
    }

    /// Parse output, retaining parser state across read boundaries.
    pub fn feed(&mut self, bytes: &[u8]) {
        let alternate = self.alternate_screen();
        self.parser.advance(&mut self.term, bytes);
        if self.copy_mode().is_some()
            && (alternate != self.alternate_screen()
                || self.term.vi_mode_cursor.point.line
                    < self.term.topmost_line())
        {
            self.term.scroll_display(Scroll::Delta(0));
        }
    }

    /// Resize the grid, preserving the minimum terminal dimensions.
    pub fn resize(&mut self, columns: usize, rows: usize) {
        self.term
            .resize(GridSize(columns.max(MIN_COLUMNS), rows.max(1)));
    }

    /// Supply measured physical cell dimensions for terminal size replies.
    pub fn set_cell_pixels(&mut self, width: u16, height: u16) {
        self.cell_pixels = (width, height);
    }

    /// Move into history by a signed number of lines.
    pub fn scroll(&mut self, lines: i32) {
        self.term.scroll_display(Scroll::Delta(lines));
    }

    /// Return to the live cursor before typing into the shell.
    pub fn scroll_to_bottom(&mut self) {
        self.term.scroll_display(Scroll::Bottom);
    }

    pub(crate) fn scroll_offset(&self) -> usize {
        self.term.grid().display_offset()
    }

    /// Whether arrow keys currently require application-mode sequences.
    pub fn application_cursor(&self) -> bool {
        self.term.mode().contains(TermMode::APP_CURSOR)
    }

    /// Whether a terminal application owns the alternate screen.
    pub fn alternate_screen(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }

    /// Encode a user-requested paste, honoring bracketed-paste mode.
    pub fn paste(&self, text: &str) -> Vec<u8> {
        let clean = text.replace('\x1b', "");
        if self.term.mode().contains(TermMode::BRACKETED_PASTE) {
            format!("\x1b[200~{clean}\x1b[201~").into_bytes()
        } else {
            clean.replace("\r\n", "\n").replace('\n', "\r").into_bytes()
        }
    }

    /// Drain terminal replies that must be written back to the PTY.
    pub fn take_responses(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        for event in self.events.try_iter() {
            let reply = match event {
                Event::PtyWrite(text) => text,
                Event::ColorRequest(index, format) => {
                    let value = self.palette(index);
                    let [_, r, g, b] = value.to_be_bytes();
                    format(Rgb { r, g, b })
                }
                Event::TextAreaSizeRequest(format) => format(WindowSize {
                    num_lines: u16::try_from(self.term.screen_lines())
                        .unwrap_or(u16::MAX),
                    num_cols: u16::try_from(self.term.columns())
                        .unwrap_or(u16::MAX),
                    cell_width: self.cell_pixels.0,
                    cell_height: self.cell_pixels.1,
                }),
                _ => continue,
            };
            bytes.extend_from_slice(reply.as_bytes());
        }
        bytes
    }

    /// Snapshot the visible grid, including its current scroll offset.
    pub fn frame(&self) -> Frame {
        let mut frame = Frame {
            columns: 0,
            rows: 0,
            cells: Vec::new(),
            cursor: None,
        };
        self.update_frame(&mut frame);
        frame
    }

    pub(crate) fn update_frame(&self, frame: &mut Frame) {
        let columns = self.term.columns();
        let rows = self.term.screen_lines();
        let offset = self.scroll_offset();
        let content = self.term.renderable_content();
        let copy_mode = content.mode.contains(TermMode::VI);
        frame.columns = columns;
        frame.rows = rows;
        frame
            .cells
            .resize_with(columns * rows, CellSnapshot::default);
        for row in 0..rows {
            let line = i32::try_from(row).unwrap_or(i32::MAX)
                - i32::try_from(offset).unwrap_or(i32::MAX);
            for column in 0..columns {
                let point = Point::new(Line(line), Column(column));
                let cell = &self.term.grid()[point];
                let mut foreground = self.resolve(cell.fg);
                let mut background = self.resolve(cell.bg);
                if cell.flags.contains(Flags::INVERSE) {
                    std::mem::swap(&mut foreground, &mut background);
                }
                if content.selection.as_ref().is_some_and(|range| {
                    range.contains(point)
                        || cell.flags.contains(Flags::WIDE_CHAR)
                            && range.contains(Point::new(
                                point.line,
                                point.column + 1,
                            ))
                        || cell.flags.contains(Flags::WIDE_CHAR_SPACER)
                            && range.contains(Point::new(
                                point.line,
                                Column(column.saturating_sub(1)),
                            ))
                }) {
                    foreground = 0xf0_f3_ff;
                    background = 0x47_55_78;
                }
                let snapshot = &mut frame.cells[row * columns + column];
                snapshot.text.clear();
                if !cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::HIDDEN)
                {
                    snapshot.text.push(cell.c);
                    if let Some(marks) = cell.zerowidth() {
                        snapshot.text.extend(marks);
                    }
                }
                snapshot.foreground = foreground;
                snapshot.background = background;
                snapshot.bold = cell.flags.contains(Flags::BOLD);
                snapshot.italic = cell.flags.contains(Flags::ITALIC);
                snapshot.underline =
                    cell.flags.intersects(Flags::ALL_UNDERLINES)
                        || cell.hyperlink().is_some();
            }
        }
        let point = content.cursor.point;
        frame.cursor = if copy_mode
            || (offset == 0 && content.mode.contains(TermMode::SHOW_CURSOR))
        {
            let row = point.line.0 + i32::try_from(offset).unwrap_or(i32::MAX);
            usize::try_from(row)
                .ok()
                .filter(|row| *row < rows)
                .map(|row| (point.column.0, row))
        } else {
            None
        };
    }

    fn resolve(&self, color: Color) -> u32 {
        match color {
            Color::Spec(Rgb { r, g, b }) => u32::from_be_bytes([0, r, g, b]),
            Color::Indexed(index) => self.palette(usize::from(index)),
            Color::Named(name) => self.palette(name as usize),
        }
    }

    fn palette(&self, index: usize) -> u32 {
        const DARK: [u32; 16] = [
            0x18_18_25, 0xf3_8b_a8, 0xa6_e3_a1, 0xf9_e2_af, 0x89_b4_fa,
            0xcb_a6_f7, 0x94_e2_d5, 0xba_c2_de, 0x58_5b_70, 0xf3_8b_a8,
            0xa6_e3_a1, 0xf9_e2_af, 0x89_b4_fa, 0xcb_a6_f7, 0x94_e2_d5,
            0xcd_d6_f4,
        ];
        const LIGHT: [u32; 16] = [
            0x24_2e_40, 0xa5_28_49, 0x23_66_4a, 0x79_52_15, 0x21_51_a5,
            0x78_3e_89, 0x11_65_72, 0xe2_e6_f0, 0x55_61_76, 0xb7_24_4a,
            0x1b_6d_48, 0x83_51_10, 0x20_56_b2, 0x88_3d_98, 0x00_68_78,
            0xfb_fc_ff,
        ];
        if let Some(Rgb { r, g, b }) = self.term.colors()[index] {
            return u32::from_be_bytes([0, r, g, b]);
        }
        match index {
            0..=15 => match self.theme.scheme {
                ColorScheme::Dark => DARK[index],
                ColorScheme::Light => LIGHT[index],
            },
            16..=231 => {
                let n = u32::try_from(index - 16).unwrap_or(0);
                let channel = |x| if x == 0 { 0 } else { 55 + 40 * x };
                (channel(n / 36) << 16)
                    | (channel((n / 6) % 6) << 8)
                    | channel(n % 6)
            }
            232..=255 => {
                let level = 8 + 10 * u32::try_from(index - 232).unwrap_or(0);
                level * 0x01_01_01
            }
            257 => self.theme.background,
            258 => self.theme.cursor,
            _ => self.theme.foreground,
        }
    }

    pub(crate) fn cursor_color(&self) -> u32 {
        self.palette(258)
    }
}
