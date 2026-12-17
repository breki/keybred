//! Native performance measurements driven by a deterministic PTY child.

use std::cell::RefCell;
use std::io::{self, Read, Write};
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{App, Application, AsyncApp, KeyDownEvent, Keystroke, WindowHandle};

use crate::preferences::{InterfacePreferences, LineHeight};
use crate::workspace::TabLocation;

use super::{
    Appearance, DesktopError, Frame, InitialTabs, Session, TerminalWindow,
    run_session, terminal_font,
};

const WARMUP: usize = 8;
const BENCHMARK_FONT_SIZE: u16 = 15;
const BENCHMARK_EXTRA_PIXELS: u16 = 2;
const SAMPLES: usize = 40;
const BULK_SAMPLES: usize = 5;
const TIMEOUT: Duration = Duration::from_secs(30);
const FOCUS_TIMEOUT: Duration = Duration::from_secs(15);
const SAMPLE_INTERVAL: Duration = Duration::from_millis(50);
pub(super) const WINDOW_TITLE: &str = "Keybred performance benchmark";

/// Run the benchmark in a real window. The executable must support
/// the benchmark example's internal `--fixture` argument.
pub fn run(executable: &Path) -> Result<(), DesktopError> {
    if !cfg!(unix) {
        return Err(DesktopError::Benchmark(
            "the PTY fixture requires Bash and stty".into(),
        ));
    }
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    if gpui::guess_compositor() == "Headless" {
        return Err(DesktopError::Benchmark(
            "a graphical session is required".into(),
        ));
    }
    let executable = executable.to_str().ok_or_else(|| {
        DesktopError::Benchmark(
            "the fixture executable path is not UTF-8".into(),
        )
    })?;
    let application = gpui_platform::application();
    let appearance = benchmark_appearance(&application)?;
    let directory = std::env::current_dir()
        .map_err(|error| DesktopError::Benchmark(error.to_string()))?;
    let (session, output) = Session::start(
        "bash",
        &[
            "--noprofile",
            "--norc",
            "-c",
            "stty raw -echo && exec \"$1\" --fixture",
            "keybred-bench",
            executable,
        ],
        &directory,
    )?;
    let (sender, samples) = flume::bounded(64);
    let result = Rc::new(RefCell::new(None));
    run_session(
        application,
        appearance,
        InitialTabs::single((session, output), TabLocation::default()),
        Some(Run {
            observer: PaintObserver(sender),
            samples,
            result: result.clone(),
        }),
        super::WindowProfile {
            label: WINDOW_TITLE,
            app_id: None,
            preferences_path: None,
            interface: InterfacePreferences::default(),
        },
        None,
    )?;
    let result = result.borrow_mut().take().ok_or_else(|| {
        DesktopError::Benchmark(
            "window or fixture closed before completion".into(),
        )
    })?;
    result.map_err(DesktopError::Benchmark)
}

/// Build the same deterministic output for native and cross-terminal runs.
pub fn workload() -> Vec<u8> {
    let mut output = Vec::new();
    for row in 0..8192 {
        let color = 31 + row % 6;
        write!(
            output,
            "\x1b[{color}mline {row:05}\x1b[0m  ASCII glyphs | čšž | 界 | 0123456789\r\n"
        ).expect("writing to a vector succeeds");
    }
    output
}

/// Open the normal terminal view with the throughput probe as its PTY child.
pub fn run_protocol_window(
    executable: &Path,
    report: &Path,
) -> Result<(), DesktopError> {
    let utf8_path = |path: &Path| {
        path.to_str().map(str::to_owned).ok_or_else(|| {
            DesktopError::Benchmark("the probe path is not UTF-8".into())
        })
    };
    let application = gpui_platform::application();
    let appearance = benchmark_appearance(&application)?;
    let directory = std::env::current_dir()
        .map_err(|error| DesktopError::Benchmark(error.to_string()))?;
    let (session, output) = Session::start(
        &utf8_path(executable)?,
        &["--probe", &utf8_path(report)?],
        &directory,
    )?;
    run_session(
        application,
        appearance,
        InitialTabs::single((session, output), TabLocation::default()),
        None,
        super::WindowProfile {
            label: "Keybred",
            app_id: None,
            preferences_path: None,
            interface: InterfacePreferences::default(),
        },
        None,
    )
}

fn benchmark_appearance(
    application: &Application,
) -> Result<Appearance, DesktopError> {
    let system = application.text_system();
    Ok(Appearance::new(
        terminal_font(&system)?,
        BENCHMARK_FONT_SIZE,
        LineHeight::Pixels(BENCHMARK_EXTRA_PIXELS),
        &system,
    ))
}

/// Run the controlled child process over a raw PTY.
pub fn fixture(mut input: impl Read, mut output: impl Write) -> io::Result<()> {
    let payload = workload();
    // Alternate completion glyphs so a previous frame cannot satisfy a sample.
    let mut bulk_marker = b'!';
    output.write_all(b"\x1b[HR")?;
    output.flush()?;
    let mut byte = [0];
    while input.read(&mut byte)? == 1 {
        let marker = match byte[0] {
            b'b' => {
                output.write_all(&payload)?;
                bulk_marker = if bulk_marker == b'!' { b'~' } else { b'!' };
                bulk_marker
            }
            b'x' | b'z' => byte[0],
            _ => continue,
        };
        output.write_all(&[27, b'[', b'H', marker])?;
        output.flush()?;
    }
    Ok(())
}

pub(super) struct Run {
    observer: PaintObserver,
    samples: flume::Receiver<PaintSample>,
    result: Rc<RefCell<Option<Result<(), String>>>>,
}

impl Run {
    pub(super) fn observer(&self) -> PaintObserver {
        self.observer.clone()
    }

    pub(super) fn start(
        self,
        window: WindowHandle<TerminalWindow>,
        cx: &mut App,
    ) {
        let executor = cx.background_executor().clone();
        let timeout_result = self.result.clone();
        cx.spawn(async move |cx| {
            executor.timer(TIMEOUT).await;
            *timeout_result.borrow_mut() =
                Some(Err("timed out waiting for a measured frame".into()));
            cx.update(|app| app.quit());
        })
        .detach();
        cx.spawn(async move |cx| {
            let result = measure(window, cx, &self.samples).await;
            *self.result.borrow_mut() = Some(result);
            cx.update(|app| app.quit());
        })
        .detach();
    }
}

struct PaintSample {
    completed: Instant,
    paint: Duration,
    marker: Option<char>,
    scroll_offset: usize,
}

#[derive(Clone)]
pub(super) struct PaintObserver(flume::Sender<PaintSample>);

impl PaintObserver {
    pub(super) fn record(
        &self,
        started: Instant,
        frame: &Frame,
        scroll_offset: usize,
    ) {
        let completed = Instant::now();
        let _ = self.0.try_send(PaintSample {
            completed,
            paint: completed.duration_since(started),
            marker: frame
                .cells
                .first()
                .and_then(|cell| cell.text.chars().next()),
            scroll_offset,
        });
    }
}

async fn wait_for_paint(
    samples: &flume::Receiver<PaintSample>,
    sent: Instant,
    matches: impl Fn(&PaintSample) -> bool,
) -> Result<PaintSample, String> {
    loop {
        let sample = samples
            .recv_async()
            .await
            .map_err(|error| error.to_string())?;
        if sample.completed >= sent && matches(&sample) {
            return Ok(sample);
        }
    }
}

async fn key(
    window: WindowHandle<TerminalWindow>,
    cx: &mut AsyncApp,
    key: &'static str,
) -> Result<(Instant, usize), String> {
    // Let the previous frame present before injecting another event.
    cx.background_executor().timer(SAMPLE_INTERVAL).await;
    let event = KeyDownEvent {
        keystroke: Keystroke::parse(key).map_err(|error| error.to_string())?,
        is_held: false,
        prefer_character_input: false,
    };
    window
        .update(cx, |view, window, cx| {
            view.active()
                .ok_or("benchmark terminal closed")
                .map(|terminal| {
                    terminal.update(cx, |terminal, cx| {
                        let sent = Instant::now();
                        terminal.key(&event, window, cx);
                        (sent, terminal.model.borrow().scroll_offset())
                    })
                })
        })
        .map_err(|error| error.to_string())?
        .map_err(str::to_owned)
}

async fn measure(
    window: WindowHandle<TerminalWindow>,
    cx: &mut AsyncApp,
    samples: &flume::Receiver<PaintSample>,
) -> Result<(), String> {
    let wayland = window
        .update(cx, |view, window, cx| {
            let terminal = view.active().ok_or("benchmark terminal closed")?;
            println!(
                "backend={} font={}",
                cx.compositor_name(),
                terminal
                    .read(cx)
                    .paint_cache
                    .borrow()
                    .appearance
                    .font
                    .family
            );
            if let Some(gpu) = window.gpu_specs() {
                println!(
                    "device={:?} driver={:?} software={}",
                    gpu.device_name, gpu.driver_name, gpu.is_software_emulated
                );
            }
            Ok::<_, &str>(cx.compositor_name() == "Wayland")
        })
        .map_err(|error| error.to_string())??;
    if wayland {
        wait_for_focus(window, cx).await?;
    }
    while samples
        .recv_async()
        .await
        .map_err(|error| error.to_string())?
        .marker
        != Some('R')
    {}

    let mut bulk = Vec::with_capacity(BULK_SAMPLES);
    for i in 0..=BULK_SAMPLES {
        let (sent, _) = key(window, cx, "b").await?;
        let marker = if i % 2 == 0 { '~' } else { '!' };
        let frame =
            wait_for_paint(samples, sent, |frame| frame.marker == Some(marker))
                .await?;
        if i > 0 {
            bulk.push(frame.completed.duration_since(sent));
        }
    }
    let bytes =
        u32::try_from(workload().len()).expect("fixed workload fits in u32");
    report("output_to_paint", &mut bulk);
    println!(
        "output_bytes={bytes} median_mib_per_second={:.2}",
        f64::from(bytes) / 1_048_576.0 / median(&bulk).as_secs_f64()
    );

    let mut echo = Vec::with_capacity(SAMPLES);
    for i in 0..(WARMUP + SAMPLES) {
        let (key_name, marker) =
            if i % 2 == 0 { ("x", 'x') } else { ("z", 'z') };
        let (sent, _) = key(window, cx, key_name).await?;
        let frame =
            wait_for_paint(samples, sent, |frame| frame.marker == Some(marker))
                .await?;
        if i >= WARMUP {
            echo.push(frame.completed.duration_since(sent));
        }
    }
    report("key_to_paint", &mut echo);

    let mut scroll = Vec::with_capacity(SAMPLES);
    let mut paint = Vec::with_capacity(SAMPLES);
    let mut offset = 0;
    for i in 0..(WARMUP + SAMPLES) {
        let (sent, next_offset) = key(window, cx, "shift-pageup").await?;
        if next_offset <= offset {
            return Err("page scroll did not move the viewport".into());
        }
        let frame = wait_for_paint(samples, sent, |frame| {
            frame.scroll_offset == next_offset
        })
        .await?;
        offset = frame.scroll_offset;
        if i >= WARMUP {
            scroll.push(frame.completed.duration_since(sent));
            paint.push(frame.paint);
        }
    }
    report("page_scroll_to_paint", &mut scroll);
    report("page_scroll_paint_cpu", &mut paint);
    Ok(())
}

async fn wait_for_focus(
    window: WindowHandle<TerminalWindow>,
    cx: &mut AsyncApp,
) -> Result<(), String> {
    let started = Instant::now();
    let mut prompted = false;
    loop {
        if window
            .update(cx, |_, window, _| window.is_window_active())
            .map_err(|error| error.to_string())?
        {
            return Ok(());
        }
        if started.elapsed() >= FOCUS_TIMEOUT {
            return Err(
                "Wayland did not focus the benchmark window within 15 seconds"
                    .into(),
            );
        }
        if !prompted {
            eprintln!("Focus the {WINDOW_TITLE} window and keep it visible.");
            prompted = true;
        }
        cx.background_executor().timer(SAMPLE_INTERVAL).await;
    }
}

fn report(name: &str, samples: &mut [Duration]) {
    samples.sort_unstable();
    let ms = |sample: Duration| sample.as_secs_f64() * 1000.0;
    let p95 = (samples.len() * 95).div_ceil(100) - 1;
    println!(
        "{name} samples={} median_ms={:.3} p95_ms={:.3}",
        samples.len(),
        ms(median(samples)),
        ms(samples[p95])
    );
}

fn median(sorted: &[Duration]) -> Duration {
    let mid = sorted.len() / 2;
    if sorted.len().is_multiple_of(2) {
        sorted[mid - 1] + sorted[mid].saturating_sub(sorted[mid - 1]) / 2
    } else {
        sorted[mid]
    }
}
