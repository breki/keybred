use super::{
    App, Appearance, Bounds, CellSnapshot, DesktopError, Font, FontStyle,
    FontWeight, Frame, Pixels, RowPlan, ShapedLine, TERMINAL_PADDING,
    TerminalModel, TextRun, TextSpan, UnderlineStyle, Window, benchmark, fill,
    point, px, rgb, settings, size,
};

fn text_run(
    base_font: &Font,
    text: &str,
    color: u32,
    bold: bool,
    italic: bool,
    underline: bool,
) -> TextRun {
    let mut font = base_font.clone();
    if bold {
        font.weight = FontWeight::BOLD;
    }
    if italic {
        font.style = FontStyle::Italic;
    }
    let color = rgb(color).into();
    TextRun {
        len: text.len(),
        font,
        color,
        background_color: None,
        underline: underline.then(|| UnderlineStyle {
            thickness: px(1.),
            color: Some(color),
            wavy: false,
        }),
        strikethrough: None,
    }
}

fn shape_terminal_span(
    span: TextSpan,
    appearance: &Appearance,
    window: &Window,
) -> (usize, ShapedLine) {
    let mut run = text_run(
        &appearance.font,
        &span.text,
        span.foreground,
        span.bold,
        span.italic,
        span.underline,
    );
    let system = window.text_system();
    let size = appearance.pixels();
    let mut line = system.shape_line(
        span.text.into(),
        size,
        std::slice::from_ref(&run),
        None,
    );
    if line.text.as_ref() == "⏵"
        && !line
            .runs
            .iter()
            .any(|shaped| system.advance(shaped.font_id, size, '⏵').is_ok())
    {
        // Keep the terminal cell intact and use a supported display glyph.
        let font = system.resolve_font(&run.font);
        let replacement = if system.advance(font, size, '▶').is_ok() {
            "▶"
        } else {
            ">"
        };
        run.len = replacement.len();
        line = system.shape_line(replacement.into(), size, &[run], None);
    }
    (span.column, line)
}

pub(super) fn terminal_font(
    system: &gpui::TextSystem,
) -> Result<Font, DesktopError> {
    let names = system.all_font_names();
    let preferred = [
        "Consolas",
        "Menlo",
        "DejaVu Sans Mono",
        "Liberation Mono",
        "Cascadia Mono",
        "Noto Sans Mono",
    ];
    for family in preferred.iter().copied().chain(
        names
            .iter()
            .filter(|name| name.to_lowercase().contains("mono"))
            .map(String::as_str),
    ) {
        if !names.iter().any(|name| name == family) {
            continue;
        }
        if let Some(candidate) = settings::fixed_width_font(system, family) {
            return Ok(candidate);
        }
    }
    Err(DesktopError::Font)
}

pub(super) struct CachedRow {
    cells: Vec<CellSnapshot>,
    backgrounds: Vec<crate::presentation::BackgroundSpan>,
    text: Vec<(usize, ShapedLine)>,
}

pub(super) struct PaintCache {
    observer: Option<benchmark::PaintObserver>,
    pub(super) appearance: Appearance,
    larger: Option<Appearance>,
    frame: Frame,
    pub(super) rows: Vec<CachedRow>,
    background: Option<u32>,
    pub(super) metrics: Option<(Pixels, Pixels)>,
    pub(super) bounds: Option<Bounds<Pixels>>,
}

#[test]
fn larger_text_is_local_and_never_becomes_a_saved_size() {
    let appearance = Appearance {
        font: gpui::font("monospace"),
        size: 19,
        line_height: 120,
    };
    let mut pane = PaintCache::new(appearance.clone(), None);
    let other = PaintCache::new(appearance, None);
    pane.metrics = Some((px(10.), px(20.)));
    pane.toggle_larger_text();
    assert_eq!(pane.display_appearance().size, 29);
    assert_eq!(pane.display_appearance().line_height, 120);
    assert_eq!(pane.appearance.size, 19);
    assert_eq!(other.display_appearance().size, 19);
    assert!(pane.metrics.is_none());
    pane.toggle_larger_text();
    assert_eq!(pane.display_appearance().size, 19);

    pane.toggle_larger_text();
    pane.set_appearance(other.appearance);
    assert_eq!(pane.display_appearance().size, 19);
}

impl PaintCache {
    pub(super) fn new(
        appearance: Appearance,
        observer: Option<benchmark::PaintObserver>,
    ) -> Self {
        Self {
            observer,
            appearance,
            larger: None,
            frame: Frame {
                columns: 0,
                rows: 0,
                cells: Vec::new(),
                cursor: None,
            },
            rows: Vec::new(),
            background: None,
            metrics: None,
            bounds: None,
        }
    }

    fn display_appearance(&self) -> &Appearance {
        self.larger.as_ref().unwrap_or(&self.appearance)
    }

    pub(super) fn toggle_larger_text(&mut self) {
        self.larger = self.larger.is_none().then(|| Appearance {
            size: self.appearance.size + self.appearance.size.div_ceil(2),
            ..self.appearance.clone()
        });
        self.invalidate_font();
    }

    fn invalidate_font(&mut self) {
        self.metrics = None;
        self.rows.clear();
    }

    pub(super) fn set_background(&mut self, background: u32) {
        if self.background != Some(background) {
            self.background = Some(background);
            self.rows.clear();
        }
    }

    pub(super) fn set_appearance(&mut self, appearance: Appearance) {
        if self.larger.take().is_some() || self.appearance != appearance {
            self.appearance = appearance;
            self.invalidate_font();
        }
    }

    pub(super) fn metrics(&mut self, window: &Window) -> (Pixels, Pixels) {
        if let Some(metrics) = self.metrics {
            return metrics;
        }
        let appearance = self.display_appearance();
        let system = window.text_system();
        let id = system.resolve_font(&appearance.font);
        let font_size = appearance.pixels();
        let width = system
            .advance(id, font_size, ' ')
            .expect("verified monospace font")
            .width;
        let height = appearance.row_height(system);
        self.metrics = Some((width, height));
        (width, height)
    }

    pub(super) fn paint(
        &mut self,
        model: &TerminalModel,
        bounds: Bounds<Pixels>,
        width: Pixels,
        height: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.bounds = Some(bounds);
        let started = self.observer.as_ref().map(|_| std::time::Instant::now());
        model.update_frame(&mut self.frame);
        let frame = &self.frame;
        for (row, cells) in frame.cells.chunks(frame.columns).enumerate() {
            if self
                .rows
                .get(row)
                .is_some_and(|cached| cached.cells == cells)
            {
                continue;
            }
            let plan = RowPlan::with_theme(
                cells,
                model.theme,
                self.background.unwrap_or(model.theme.background),
            );
            let text = plan
                .text
                .into_iter()
                .map(|span| {
                    shape_terminal_span(span, self.display_appearance(), window)
                })
                .collect();
            let cached = CachedRow {
                cells: cells.to_vec(),
                backgrounds: plan.backgrounds,
                text,
            };
            if row < self.rows.len() {
                self.rows[row] = cached;
            } else {
                self.rows.push(cached);
            }
        }
        self.rows.truncate(frame.rows);
        window.with_content_mask(
            Some(gpui::ContentMask { bounds }),
            |window| {
                for (row, cached) in self.rows.iter().enumerate() {
                    let origin = bounds.origin
                        + point(
                            px(TERMINAL_PADDING),
                            px(TERMINAL_PADDING) + height * row as f32,
                        );
                    for span in &cached.backgrounds {
                        window.paint_quad(fill(
                            Bounds::new(
                                origin
                                    + point(width * span.column as f32, px(0.)),
                                size(width * span.columns as f32, height),
                            ),
                            rgb(span.color),
                        ));
                    }
                    for (column, line) in &cached.text {
                        if let Err(error) = line.paint(
                            origin + point(width * *column as f32, px(0.)),
                            height,
                            gpui::TextAlign::Left,
                            None,
                            window,
                            cx,
                        ) {
                            eprintln!("paint terminal text: {error}");
                        }
                    }
                }
                if let Some((column, row)) = frame.cursor {
                    let origin = bounds.origin
                        + point(
                            px(TERMINAL_PADDING) + width * column as f32,
                            px(TERMINAL_PADDING) + height * row as f32,
                        );
                    window.paint_quad(fill(
                        Bounds::new(origin, size(px(2.), height)),
                        rgb(model.cursor_color()),
                    ));
                }
            },
        );
        if let (Some(observer), Some(started)) = (&self.observer, started) {
            observer.record(started, frame, model.scroll_offset());
        }
    }
}
