//! GPUI window and terminal drawing; native behavior needs desktop tests.

#![allow(clippy::cast_precision_loss)]

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

pub mod benchmark;

use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Application, AsyncApp, Bounds, Context, Decorations,
    FocusHandle, Font, FontFeatures, FontStyle, FontWeight, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, ParentElement, Pixels, Render,
    ResizeEdge, ScrollWheelEvent, ShapedLine, StatefulInteractiveElement,
    Styled, Task, TextRun, TitlebarOptions, UnderlineStyle, WeakEntity, Window,
    WindowBounds, WindowDecorations, WindowOptions, canvas, div, fill, font,
    point, px, rgb, size,
};

use crate::presentation::{RowPlan, WindowEdge, resize_edge};
use crate::session::{Output, Session, SessionError};
use crate::terminal::{
    BACKGROUND, CellSnapshot, Frame, InputAction, Key, TerminalModel,
    encode_key, grid_dimensions, input_action,
};

const FONT_SIZE: Pixels = px(15.);
const RESIZE_BORDER: f32 = 6.;

/// Failures starting the native terminal window.
#[derive(Debug, thiserror::Error)]
pub enum DesktopError {
    /// The shell or PTY could not be opened.
    #[error(transparent)]
    Session(#[from] SessionError),
    /// The desktop window could not be created.
    #[error("open terminal window: {0}")]
    Window(String),
    /// An installed fixed-width font could not be resolved.
    #[error(
        "no usable monospace font found; install DejaVu Sans Mono or Consolas"
    )]
    Font,
    /// The performance benchmark did not complete.
    #[error("desktop benchmark: {0}")]
    Benchmark(String),
}

/// Open one terminal in the launching directory and run until it closes.
pub fn launch(directory: &Path) -> Result<(), DesktopError> {
    let application = Application::new();
    let terminal_font = terminal_font(&application.text_system())?;
    #[cfg(target_os = "windows")]
    let (program, args): (&str, &[&str]) = ("powershell.exe", &["-NoLogo"]);
    #[cfg(not(target_os = "windows"))]
    let (program, args): (&str, &[&str]) = ("bash", &["-i"]);
    let (session, output) = Session::start(program, args, directory)?;
    run_session(application, terminal_font, session, output, None)
}

fn run_session(
    application: Application,
    terminal_font: Font,
    session: Session,
    output: flume::Receiver<Output>,
    benchmark: Option<benchmark::Run>,
) -> Result<(), DesktopError> {
    let error = Rc::new(RefCell::new(None));
    let window_error = error.clone();
    application.run(move |cx: &mut App| {
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(1000.), px(640.)), cx);
        let label = if benchmark.is_some() {
            benchmark::WINDOW_TITLE
        } else {
            "Keybred"
        };
        let observer = benchmark.as_ref().map(benchmark::Run::observer);
        match cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(label.into()),
                    ..TitlebarOptions::default()
                }),
                window_min_size: Some(size(px(320.), px(200.))),
                window_decorations: Some(
                    if cx.compositor_name() == "Wayland" {
                        WindowDecorations::Client
                    } else {
                        WindowDecorations::Server
                    },
                ),
                ..WindowOptions::default()
            },
            move |window, cx| {
                cx.new(move |cx| {
                    TerminalView::new(
                        session,
                        output,
                        terminal_font,
                        window,
                        cx,
                        observer,
                    )
                })
            },
        ) {
            Ok(window) => {
                if let Some(benchmark) = benchmark {
                    let _ = window.update(cx, |_, window, _| {
                        window.set_window_title(label);
                    });
                    benchmark.start(window, cx);
                }
            }
            Err(failure) => {
                *window_error.borrow_mut() = Some(failure.to_string());
                cx.quit();
            }
        }
        cx.activate(true);
    });
    let result = error.borrow_mut().take();
    result.map_or(Ok(()), |error| Err(DesktopError::Window(error)))
}

struct TerminalView {
    model: Rc<RefCell<TerminalModel>>,
    session: Rc<Session>,
    dimensions: Rc<Cell<(u16, u16)>>,
    focus: FocusHandle,
    status: Option<String>,
    paint_cache: Rc<RefCell<PaintCache>>,
    _reader: Task<()>,
}

impl TerminalView {
    fn new(
        session: Session,
        output: flume::Receiver<Output>,
        terminal_font: Font,
        window: &mut Window,
        cx: &mut Context<Self>,
        observer: Option<benchmark::PaintObserver>,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window);
        let executor = cx.background_executor().clone();
        let reader =
            cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                while let Ok(first) = output.recv_async().await {
                    let mut batch = vec![first];
                    // Bound parsing work and notify once per batch of reads.
                    while batch.len() < 8 {
                        let Ok(next) = output.try_recv() else {
                            break;
                        };
                        batch.push(next);
                    }
                    if this
                        .update(cx, |view, cx| {
                            for output in batch {
                                match output {
                                    Output::Bytes(bytes) => {
                                        view.model.borrow_mut().feed(&bytes);
                                    }
                                    Output::Error(error) => {
                                        eprintln!("terminal I/O: {error}");
                                        view.status = Some(error);
                                    }
                                    Output::Closed => {
                                        cx.quit();
                                        break;
                                    }
                                }
                            }
                            let reply = view.model.borrow().take_responses();
                            if !reply.is_empty() {
                                view.send(&reply);
                            }
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                    // A continuously ready PTY must yield to input and paint.
                    if !output.is_empty() {
                        executor.timer(Duration::from_millis(1)).await;
                    }
                }
            });
        Self {
            model: Rc::new(RefCell::new(TerminalModel::new(80, 24))),
            session: Rc::new(session),
            dimensions: Rc::new(Cell::new((80, 24))),
            focus,
            status: None,
            paint_cache: Rc::new(RefCell::new(PaintCache {
                observer,
                font: terminal_font,
                frame: Frame {
                    columns: 0,
                    rows: 0,
                    cells: Vec::new(),
                    cursor: None,
                },
                rows: Vec::new(),
                metrics: None,
            })),
            _reader: reader,
        }
    }

    fn send(&mut self, bytes: &[u8]) {
        self.status = self
            .session
            .write(bytes)
            .err()
            .map(|error| error.to_string());
    }

    fn key(
        &mut self,
        event: &KeyDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let stroke = &event.keystroke;
        let modifiers = &stroke.modifiers;
        let key = Key {
            name: stroke.key.clone(),
            text: stroke.key_char.clone(),
            control: modifiers.control,
            alt: modifiers.alt,
            shift: modifiers.shift,
            platform: modifiers.platform,
        };
        let action =
            input_action(&key, &self.model.borrow(), self.dimensions.get().1);
        match action {
            InputAction::Paste => {
                if let Some(text) =
                    cx.read_from_clipboard().and_then(|item| item.text())
                {
                    let bytes = self.model.borrow().paste(&text);
                    self.model.borrow_mut().scroll_to_bottom();
                    self.send(&bytes);
                }
            }
            InputAction::Scroll(lines) => self.model.borrow_mut().scroll(lines),
            InputAction::Bottom => self.model.borrow_mut().scroll_to_bottom(),
            InputAction::Send(bytes) => {
                self.model.borrow_mut().scroll_to_bottom();
                self.send(&bytes);
            }
            InputAction::Ignore => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    #[allow(clippy::cast_possible_truncation)]
    fn scroll(
        &mut self,
        event: &ScrollWheelEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let delta: f32 = event.delta.pixel_delta(px(20.)).y.into();
        let lines = (delta / 20.).round().clamp(-100., 100.) as i32;
        if self.model.borrow().alternate_screen() {
            let key = Key::text(if lines >= 0 { "up" } else { "down" });
            let application_cursor = self.model.borrow().application_cursor();
            if let Some(bytes) = encode_key(&key, application_cursor) {
                self.send(
                    &bytes.repeat(usize::try_from(lines.abs()).unwrap_or(0)),
                );
            }
        } else {
            self.model.borrow_mut().scroll(lines);
        }
        cx.stop_propagation();
        cx.notify();
    }
}

impl Render for TerminalView {
    fn render(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let model = self.model.clone();
        let session = self.session.clone();
        let dimensions = self.dimensions.clone();
        let paint_cache = self.paint_cache.clone();
        let label = if self.paint_cache.borrow().observer.is_some() {
            benchmark::WINDOW_TITLE
        } else {
            "Keybred"
        };
        let client =
            matches!(window.window_decorations(), Decorations::Client { .. });
        if client {
            window.set_client_inset(px(RESIZE_BORDER));
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(rgb(BACKGROUND))
            .when(client, |div| div.p(px(RESIZE_BORDER)))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_scroll_wheel(cx.listener(Self::scroll))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(
                    move |view, event: &gpui::MouseDownEvent, window, cx| {
                        if client {
                            let bounds = window.viewport_size();
                            if let Some(edge) = resize_edge(
                                event.position.x.into(),
                                event.position.y.into(),
                                bounds.width.into(),
                                bounds.height.into(),
                                RESIZE_BORDER,
                            ) {
                                window.start_window_resize(native_edge(edge));
                                cx.stop_propagation();
                                return;
                            }
                        }
                        view.focus.focus(window);
                    },
                ),
            )
            .children(client.then(|| titlebar(label)))
            .child(
                canvas(
                    move |bounds, _, _| bounds,
                    move |bounds, _, window, cx| {
                        let (width, height) =
                            paint_cache.borrow_mut().metrics(window);
                        let physical_cell = grid_dimensions(
                            (width * window.scale_factor()).into(),
                            (height * window.scale_factor()).into(),
                            1.0,
                            1.0,
                        );
                        model
                            .borrow_mut()
                            .set_cell_pixels(physical_cell.0, physical_cell.1);
                        let grid = grid_dimensions(
                            (bounds.size.width - px(16.)).into(),
                            (bounds.size.height - px(16.)).into(),
                            width.into(),
                            height.into(),
                        );
                        if dimensions.get() != grid {
                            match session.resize(grid.0, grid.1) {
                                Ok(()) => {
                                    model.borrow_mut().resize(
                                        usize::from(grid.0),
                                        usize::from(grid.1),
                                    );
                                    dimensions.set(grid);
                                }
                                Err(error) => eprintln!("{error}"),
                            }
                        }
                        paint_cache.borrow_mut().paint(
                            &model.borrow(),
                            bounds,
                            width,
                            height,
                            window,
                            cx,
                        );
                    },
                )
                .flex_1()
                .w_full()
                .min_h_0(),
            )
            .children(self.status.as_ref().map(|status| {
                div().text_color(rgb(0xf3_8b_a8)).child(status.clone())
            }))
    }
}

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

fn terminal_font(system: &gpui::TextSystem) -> Result<Font, DesktopError> {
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
        let mut candidate = font(family.to_owned());
        candidate.features = FontFeatures(std::sync::Arc::new(vec![
            ("calt".into(), 0),
            ("liga".into(), 0),
        ]));
        let id = system.resolve_font(&candidate);
        let widths: Option<Vec<_>> = [' ', 'i', 'W', '0']
            .into_iter()
            .map(|ch| {
                system
                    .advance(id, FONT_SIZE, ch)
                    .ok()
                    .map(|size| size.width)
            })
            .collect();
        if let Some(widths) = widths
            && widths[0] > px(0.)
            && widths
                .iter()
                .all(|width| (*width - widths[0]).abs() < px(0.01))
        {
            return Ok(candidate);
        }
    }
    Err(DesktopError::Font)
}

struct CachedRow {
    cells: Vec<CellSnapshot>,
    backgrounds: Vec<crate::presentation::BackgroundSpan>,
    text: Vec<(usize, ShapedLine)>,
}

struct PaintCache {
    observer: Option<benchmark::PaintObserver>,
    font: Font,
    frame: Frame,
    rows: Vec<CachedRow>,
    metrics: Option<(Pixels, Pixels)>,
}

impl PaintCache {
    fn metrics(&mut self, window: &Window) -> (Pixels, Pixels) {
        *self.metrics.get_or_insert_with(|| {
            let system = window.text_system();
            let id = system.resolve_font(&self.font);
            let width = system
                .advance(id, FONT_SIZE, ' ')
                .expect("verified monospace font")
                .width;
            let height = ((system.ascent(id, FONT_SIZE)
                + system.descent(id, FONT_SIZE))
                * 1.2)
                .ceil();
            (width, height)
        })
    }

    fn paint(
        &mut self,
        model: &TerminalModel,
        bounds: Bounds<Pixels>,
        width: Pixels,
        height: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) {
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
            let plan = RowPlan::new(cells);
            let text = plan
                .text
                .into_iter()
                .map(|span| {
                    let run = text_run(
                        &self.font,
                        &span.text,
                        span.foreground,
                        span.bold,
                        span.italic,
                        span.underline,
                    );
                    let line = window.text_system().shape_line(
                        span.text.into(),
                        FONT_SIZE,
                        &[run],
                        None,
                    );
                    (span.column, line)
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
                        + point(px(8.), px(8.) + height * row as f32);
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
                            px(8.) + width * column as f32,
                            px(8.) + height * row as f32,
                        );
                    window.paint_quad(fill(
                        Bounds::new(origin, size(px(2.), height)),
                        rgb(0xcd_d6_f4),
                    ));
                }
            },
        );
        if let (Some(observer), Some(started)) = (&self.observer, started) {
            observer.record(started, frame, model.scroll_offset());
        }
    }
}

fn native_edge(edge: WindowEdge) -> ResizeEdge {
    match edge {
        WindowEdge::Top => ResizeEdge::Top,
        WindowEdge::Bottom => ResizeEdge::Bottom,
        WindowEdge::Left => ResizeEdge::Left,
        WindowEdge::Right => ResizeEdge::Right,
        WindowEdge::TopLeft => ResizeEdge::TopLeft,
        WindowEdge::TopRight => ResizeEdge::TopRight,
        WindowEdge::BottomLeft => ResizeEdge::BottomLeft,
        WindowEdge::BottomRight => ResizeEdge::BottomRight,
    }
}

fn titlebar(label: &'static str) -> impl IntoElement {
    div()
        .h(px(32.))
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .bg(rgb(0x31_32_44))
        .text_color(rgb(0xcd_d6_f4))
        .text_size(px(14.))
        .on_mouse_down(MouseButton::Left, |event, window, cx| {
            if event.click_count == 2 {
                window.zoom_window();
            } else {
                window.start_window_move();
            }
            cx.stop_propagation();
        })
        .on_mouse_down(MouseButton::Right, |event, window, cx| {
            window.show_window_menu(event.position);
            cx.stop_propagation();
        })
        .child(div().flex_1().pl(px(10.)).child(label))
        .child(chrome_button("minimize", "−", |window| {
            window.minimize_window();
        }))
        .child(chrome_button("maximize", "□", |window| {
            window.zoom_window();
        }))
        .child(chrome_button("close", "×", Window::remove_window))
}

fn chrome_button(
    id: &'static str,
    label: &'static str,
    action: impl Fn(&mut Window) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .w(px(42.))
        .h(px(32.))
        .flex()
        .items_center()
        .justify_center()
        .hover(|style| style.bg(rgb(0x45_47_5a)))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, cx| {
            action(window);
            cx.stop_propagation();
        })
        .child(label)
}
