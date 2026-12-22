use clap::Parser;

#[derive(Parser)]
#[command(name = "keybred", version, about)]
struct Cli {
    /// Use the separate workspace and preferences for daily development.
    #[arg(long)]
    daily: bool,
}

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    match args.next().as_deref().and_then(std::ffi::OsStr::to_str) {
        Some("--apply-release-update") => {
            let digest = args
                .next()
                .and_then(|value| value.into_string().ok())
                .ok_or_else(|| anyhow::anyhow!("missing update checksum"))?;
            return Ok(keybred::release_update_helper(&digest)?);
        }
        Some("--capture-agent-status") => {
            return Ok(keybred::capture_agent_status()?);
        }
        Some("--record-agent-session") => {
            return Ok(keybred::record_agent_session()?);
        }
        Some("--report-claude-activity") => {
            if let Some(state) =
                args.next().and_then(|state| state.into_string().ok())
            {
                keybred::report_claude_activity(&state)?;
            }
            return Ok(());
        }
        _ => {}
    }
    let cli = Cli::parse();
    let _release_lock = keybred::hold_release_lock(cli.daily);
    let directory = std::env::current_dir()?;
    if cli.daily {
        keybred::desktop::launch_daily(&directory)?;
    } else {
        keybred::desktop::launch(&directory)?;
    }
    Ok(())
}
