mod audit_waiver;
mod helpers;
mod validate;

use clap::{Parser, Subcommand};
use rustbase_xtask::cli::{self, LibCommand};

use helpers::tasks_config;

// No description: clap would otherwise print the doc comment of a
// command enum, the library's included, as one.
#[derive(Parser)]
#[command(name = "xtask", about = None, long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: XCommand,
}

/// The library's subcommands, then this project's own.
#[derive(Subcommand)]
enum XCommand {
    #[command(flatten)]
    Lib(LibCommand),
    /// Enforce the non-test line limit on application modules
    ModuleSize,
    /// Find direct clock reads in core decision logic
    ClockCheck,
    /// Run every gate in order (CLAUDE.md, Definition of Done)
    Validate {
        /// Check formatting read-only (`fmt --check`)
        /// instead of auto-fixing it in place. Use in CI
        /// or before partial staging.
        #[arg(long)]
        check: bool,
        /// Leave a gate out of this run, by its subcommand
        /// (`coverage`, `dupes`, `test` for the xtask tests)
        /// or its name; repeatable. An unknown name is refused
        /// with the list
        #[arg(long, value_name = "GATE")]
        skip: Vec<String>,
    },
}

fn main() {
    let cli = Cli::parse();

    let result = match cli.command {
        XCommand::Lib(cmd) => {
            let config = tasks_config();
            if matches!(cmd, LibCommand::Audit) {
                audit_waiver::check(&config.root)
                    .and_then(|()| cli::run(cmd, &config))
            } else {
                cli::run(cmd, &config)
            }
        }
        XCommand::ModuleSize => {
            validate::module_size().map(|detail| println!("{detail}"))
        }
        XCommand::ClockCheck => {
            validate::clock_check().map(|detail| println!("{detail}"))
        }
        XCommand::Validate { check, skip } => validate::validate(check, &skip),
    };

    if let Err(e) = result {
        eprintln!("{}", error_line(&e));
        std::process::exit(1);
    }
}

/// The line a failed command ends with, which `validate` also writes
/// to its log.
fn error_line(e: &str) -> String {
    format!("xtask error: {e}")
}
