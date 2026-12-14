use std::fmt::Write as _;
use std::fs;
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, ensure};
use keybred::desktop::benchmark::workload;

const WARMUP: usize = 2;
const SAMPLES: usize = 10;
const STREAM_LINES: usize = 256;
const PHASES: [&str; 3] = ["idle_reply", "stream_reply", "bulk_reply"];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Backend {
    X11,
    Wayland,
}

impl Backend {
    fn name(self) -> &'static str {
        match self {
            Self::X11 => "X11",
            Self::Wayland => "Wayland",
        }
    }

    fn display_variable(self) -> &'static str {
        match self {
            Self::X11 => "DISPLAY",
            Self::Wayland => "WAYLAND_DISPLAY",
        }
    }
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn run(executable: &Path, backend: Backend) -> anyhow::Result<()> {
    ensure!(
        cfg!(target_os = "linux"),
        "the comparison currently requires Linux"
    );
    ensure!(
        std::env::var_os(backend.display_variable())
            .is_some_and(|display| !display.is_empty()),
        "the comparison requires a {} display",
        backend.name()
    );
    let version = Command::new("wezterm")
        .arg("--version")
        .output()
        .context("run wezterm --version")?;
    ensure!(version.status.success(), "wezterm --version failed");
    let path = std::env::temp_dir().join(format!(
        "keybred-compare-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    fs::create_dir(&path)?;
    let scratch = Scratch(path);
    let keybred_report = scratch.0.join("keybred.txt");
    let wezterm_report = scratch.0.join("wezterm.txt");
    let config = scratch.0.join("wezterm.lua");

    announce("Keybred", backend);
    let status = timed_command(backend)
        .arg(executable)
        .arg("--keybred-probe")
        .arg(&keybred_report)
        .status()
        .context("launch Keybred probe")?;
    check_probe_error(&keybred_report, "Keybred")?;
    ensure!(status.success(), "Keybred window exited with {status}");
    let keybred =
        Report::read(&keybred_report).context("read Keybred probe results")?;
    let (rows, cols) = keybred.grid;
    let wayland = backend == Backend::Wayland;
    fs::write(
        &config,
        format!(
            "local wezterm = require 'wezterm'\nreturn {{\n\
          enable_wayland = {wayland}, enable_tab_bar = false,\n\
          check_for_updates = false, scrollback_lines = 10000,\n\
          font = wezterm.font 'DejaVu Sans Mono', font_size = 10,\n\
          initial_rows = {rows}, initial_cols = {cols},\n}}\n"
        ),
    )?;

    announce("WezTerm", backend);
    let status = timed_command(backend)
        .arg("wezterm")
        .arg("--config-file")
        .arg(&config)
        .args(["start", "--always-new-process", "--no-auto-connect", "--"])
        .arg(executable)
        .arg("--probe")
        .arg(&wezterm_report)
        .status()
        .context("launch WezTerm probe")?;
    check_probe_error(&wezterm_report, "WezTerm")?;
    ensure!(status.success(), "WezTerm window exited with {status}");
    let wezterm =
        Report::read(&wezterm_report).context("read WezTerm probe results")?;
    ensure!(
        keybred.grid == wezterm.grid,
        "terminal grids differ: Keybred {cols}x{rows}, WezTerm {}x{}",
        wezterm.grid.1,
        wezterm.grid.0
    );
    println!(
        "backend={} grid={cols}x{rows} samples_per_phase={SAMPLES}",
        backend.name()
    );
    keybred.print("Keybred");
    wezterm.print(String::from_utf8_lossy(&version.stdout).trim());
    Ok(())
}

fn announce(terminal: &str, backend: Backend) {
    eprintln!("Running {terminal} on {}", backend.name());
    if backend == Backend::Wayland {
        eprintln!(
            "Focus the {terminal} window when it opens and leave it visible."
        );
    }
}

fn timed_command(backend: Backend) -> Command {
    let mut command = Command::new("timeout");
    command.args(["-k", "2s", "30s"]);
    match backend {
        Backend::X11 => {
            command.env_remove("WAYLAND_DISPLAY");
        }
        Backend::Wayland => {
            command.env_remove("DISPLAY");
        }
    }
    command
}

pub(super) fn probe(report: &Path) -> anyhow::Result<()> {
    let result = measure(report);
    if let Err(error) = &result {
        fs::write(report.with_extension("error"), format!("{error:#}\n"))
            .context("save failed probe details")?;
    }
    result
}

fn check_probe_error(report: &Path, terminal: &str) -> anyhow::Result<()> {
    match fs::read_to_string(report.with_extension("error")) {
        Ok(detail) => anyhow::bail!("{terminal} probe: {}", detail.trim()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).context("read saved probe error"),
    }
}

fn measure(report: &Path) -> anyhow::Result<()> {
    ensure!(
        io::stdin().is_terminal() && io::stdout().is_terminal(),
        "probe requires a PTY"
    );
    // Let the terminal apply its grid size and the operator focus the window.
    let startup_seconds = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        8
    } else {
        2
    };
    thread::sleep(Duration::from_secs(startup_seconds));
    let dimensions = stty().arg("size").output()?;
    ensure!(dimensions.status.success(), "cannot read PTY size");
    let grid = String::from_utf8(dimensions.stdout)?;
    parse_grid(&grid)?;
    let settings = stty().arg("-g").output()?;
    ensure!(settings.status.success(), "cannot save PTY settings");
    let restore =
        RestoreTty(String::from_utf8(settings.stdout)?.trim().to_owned());
    ensure!(
        stty()
            .args(["raw", "-echo", "min", "0", "time", "30"])
            .status()?
            .success(),
        "cannot configure PTY"
    );

    let payload = workload();
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut result = grid;
    let stream_bytes = payload
        .iter()
        .enumerate()
        .filter(|&(_, byte)| *byte == b'\n')
        .nth(STREAM_LINES - 1)
        .map_or(payload.len(), |(index, _)| index + 1);
    let payload_ends: [usize; PHASES.len()] = [0, stream_bytes, payload.len()];
    for (phase, end) in PHASES.into_iter().zip(payload_ends) {
        let bytes = &payload[..end];
        writeln!(result, "{phase} {}", bytes.len())?;
        for index in 0..(WARMUP + SAMPLES) {
            thread::sleep(Duration::from_millis(100));
            let start = Instant::now();
            output.write_all(bytes)?;
            output.write_all(b"\x1b[6n")?;
            output.flush()?;
            read_cursor_reply(&mut input)
                .with_context(|| format!("{phase} sample {}", index + 1))?;
            if index >= WARMUP {
                writeln!(result, "{}", start.elapsed().as_micros())?;
            }
        }
    }
    drop(restore);
    fs::write(report, result)?;
    Ok(())
}

fn stty() -> Command {
    let mut command = Command::new("stty");
    command.stdin(Stdio::inherit());
    command
}

struct RestoreTty(String);

impl Drop for RestoreTty {
    fn drop(&mut self) {
        let _ = stty().arg(&self.0).status();
    }
}

fn read_cursor_reply(input: &mut impl Read) -> anyhow::Result<()> {
    let mut reply = [0; 32];
    for index in 0..reply.len() {
        input
            .read_exact(&mut reply[index..=index])
            .context("read terminal cursor reply")?;
        if reply[index] == b'R' {
            ensure!(
                reply[..index].starts_with(b"\x1b[")
                    && reply[..index].contains(&b';'),
                "unexpected terminal cursor reply"
            );
            return Ok(());
        }
    }
    anyhow::bail!("terminal cursor reply exceeded 32 bytes")
}

fn parse_grid(line: &str) -> anyhow::Result<(u16, u16)> {
    let mut fields = line.split_whitespace();
    let rows = fields.next().context("missing row count")?.parse()?;
    let cols = fields.next().context("missing column count")?.parse()?;
    ensure!(
        rows > 0 && cols > 0 && fields.next().is_none(),
        "invalid terminal grid"
    );
    Ok((rows, cols))
}

struct Report {
    grid: (u16, u16),
    phases: Vec<Phase>,
}

struct Phase {
    label: String,
    samples: Vec<Duration>,
}

impl Report {
    fn read(path: &Path) -> anyhow::Result<Self> {
        let contents = fs::read_to_string(path)?;
        let mut lines = contents.lines();
        let grid = parse_grid(lines.next().context("missing grid size")?)?;
        let mut phases = Vec::new();
        for phase in PHASES {
            let label = lines.next().context("missing timing phase")?;
            ensure!(
                label.split_once(' ').is_some_and(|(name, _)| name == phase),
                "unexpected timing phase"
            );
            let mut samples = lines
                .by_ref()
                .take(SAMPLES)
                .map(|line| line.parse().map(Duration::from_micros))
                .collect::<Result<Vec<_>, _>>()?;
            ensure!(
                samples.len() == SAMPLES,
                "incomplete terminal timing sample"
            );
            samples.sort_unstable();
            phases.push(Phase {
                label: label.to_owned(),
                samples,
            });
        }
        ensure!(lines.next().is_none(), "unexpected extra timing data");
        Ok(Self { grid, phases })
    }

    fn print(&self, name: &str) {
        println!("{name}");
        for phase in &self.phases {
            phase.print();
        }
    }
}

impl Phase {
    fn print(&self) {
        let middle = self.samples.len() / 2;
        let lower = self.samples[middle - 1];
        let median = lower + self.samples[middle].saturating_sub(lower) / 2;
        let ms = |duration: Duration| duration.as_secs_f64() * 1000.0;
        println!(
            "  {} bytes: median {:.3} ms, range {:.3}–{:.3} ms",
            self.label,
            ms(median),
            ms(self.samples[0]),
            ms(self.samples[self.samples.len() - 1])
        );
    }
}
