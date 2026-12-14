use std::ffi::OsStr;
use std::path::Path;

#[path = "terminal_perf/compare.rs"]
mod compare;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let mode = args.next();
    let executable = std::env::current_exe()?;
    if mode.as_deref() == Some(OsStr::new("--fixture")) {
        keybred::desktop::benchmark::fixture(
            std::io::stdin().lock(),
            std::io::stdout().lock(),
        )?;
    } else if mode.as_deref() == Some(OsStr::new("--compare-wezterm")) {
        compare::run(&executable, compare::Backend::X11)?;
    } else if mode.as_deref() == Some(OsStr::new("--compare-wayland")) {
        compare::run(&executable, compare::Backend::Wayland)?;
    } else if mode.as_deref() == Some(OsStr::new("--keybred-probe")) {
        let report = args
            .next()
            .ok_or_else(|| anyhow::anyhow!("missing report path"))?;
        keybred::desktop::benchmark::run_protocol_window(
            &executable,
            Path::new(&report),
        )?;
    } else if mode.as_deref() == Some(OsStr::new("--probe")) {
        let report = args
            .next()
            .ok_or_else(|| anyhow::anyhow!("missing report path"))?;
        compare::probe(Path::new(&report))?;
    } else if mode.is_none() {
        keybred::desktop::benchmark::run(&executable)?;
    } else {
        anyhow::bail!(
            "usage: terminal_perf [--compare-wezterm | --compare-wayland]"
        );
    }
    Ok(())
}
