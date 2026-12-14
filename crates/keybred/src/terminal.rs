//! Headless terminal state and keyboard encoding.

use std::sync::mpsc::{self, Receiver, Sender};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, MIN_COLUMNS, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, Processor, Rgb};

/// Default terminal background and window clear color.
pub const BACKGROUND: u32 = 0x1e_1e_2e;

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
    /// Cursor column and row; hidden while navigating history.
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
        }
    }

    /// Parse output, retaining parser state across read boundaries.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.term, bytes);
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
        frame.columns = columns;
        frame.rows = rows;
        frame
            .cells
            .resize_with(columns * rows, CellSnapshot::default);
        for row in 0..rows {
            let line = i32::try_from(row).unwrap_or(i32::MAX)
                - i32::try_from(offset).unwrap_or(i32::MAX);
            for column in 0..columns {
                let cell =
                    &self.term.grid()[Point::new(Line(line), Column(column))];
                let mut foreground = self.resolve(cell.fg);
                let mut background = self.resolve(cell.bg);
                if cell.flags.contains(Flags::INVERSE) {
                    std::mem::swap(&mut foreground, &mut background);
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
                    cell.flags.intersects(Flags::ALL_UNDERLINES);
            }
        }
        let point = self.term.grid().cursor.point;
        frame.cursor = if offset == 0
            && self.term.mode().contains(TermMode::SHOW_CURSOR)
        {
            usize::try_from(point.line.0)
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
        const BASE: [u32; 16] = [
            0x18_18_25, 0xf3_8b_a8, 0xa6_e3_a1, 0xf9_e2_af, 0x89_b4_fa,
            0xcb_a6_f7, 0x94_e2_d5, 0xba_c2_de, 0x58_5b_70, 0xf3_8b_a8,
            0xa6_e3_a1, 0xf9_e2_af, 0x89_b4_fa, 0xcb_a6_f7, 0x94_e2_d5,
            0xcd_d6_f4,
        ];
        if let Some(Rgb { r, g, b }) = self.term.colors()[index] {
            return u32::from_be_bytes([0, r, g, b]);
        }
        match index {
            0..=15 => BASE[index],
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
            257 => BACKGROUND,
            _ => 0xcd_d6_f4,
        }
    }
}
