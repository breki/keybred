use clap::Parser;

#[derive(Parser)]
#[command(name = "keybred", version, about)]
struct Cli {}

fn main() -> anyhow::Result<()> {
    Cli::parse();
    let directory = std::env::current_dir()?;
    keybred::desktop::launch(&directory)?;
    Ok(())
}
