# Keybred

A planned keyboard-first Rust desktop terminal for ordinary shells and
Claude Code/Codex CLI sessions.

## Install

Download a Linux or Windows x86-64 ZIP from
[GitHub Releases](https://github.com/breki/keybred/releases), extract it
to a writable folder, and run Keybred from that folder. On Linux, run
`chmod +x keybred` in the extracted folder if your ZIP tool omits the
executable bit.

Keep the extracted files together in a folder dedicated to Keybred.
The updater replaces the executable and release licence notices there.

Builds from GitHub release ZIPs check for updates at launch, at most once a
day. Use **Check for Updates** in Quick Actions (Ctrl+Shift+A) for a
manual check. The update dialog shows the release notes since the
installed version. Installation starts only after approval and applies
when you choose to restart. For a separate development installation,
see the [Keybred Daily setup](docs/desktop.md#daily-use-on-linux) and its
manual update script.

## Start here

- [Product brief](docs/product-brief.md): requirements and milestone scope.
- [Research](docs/research.md): rendering and terminal-engine candidates.
- [Agent guidance](AGENTS.md) and [shared rules](CLAUDE.md).

The first milestone is a CLI launch opening one terminal window in the
launch directory, running Bash on Linux or PowerShell on Windows, with
keyboard input, scrolling and resizing. GPUI is selected for rendering,
with Alacritty terminal emulation. The CLI now launches the one-pane
prototype; native desktop verification is still in progress.

## Development

Install stable Rust 1.100 or newer with rustfmt, Clippy and
llvm-tools-preview. Full validation also uses the quality tools below.

On Ubuntu, the GPUI build also needs desktop development libraries:

```bash
sudo apt-get install libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
  libfontconfig1-dev libssl-dev libxcb1-dev
```

Install the Rust components and quality tools:

```bash
rustup component add rustfmt clippy llvm-tools-preview
cargo install --locked cargo-deny@0.20.2
cargo install --locked cargo-llvm-cov@0.9.1
cargo install --locked code-dupes@0.2.1
cargo install --locked cargo-audit@0.22.2
```

```bash
cargo run -p keybred -- --help
cargo run -p keybred
cargo xtask check
cargo xtask test
cargo xtask validate
cargo xtask validate --check
```

For latency and output-throughput checks, use the optimized build:

```bash
cargo run --release -p keybred
```

PowerShell users can run `./build.ps1 help` for wrapper commands. Bash and
Git are required for agent hooks; Node is needed only for the offline hook
and adapter tests (`node --test scripts/agent-setup.test.mjs`). There is no
Node package installation step.

## Workspace

- `crates/keybred`: terminal model, native PTY adapter and GPUI application.
- `xtask`: project commands backed by published rustbase-xtask.

The inherited web app, server deployment and copied shared-library sources
have been removed. See the
[tooling guide](docs/xtask-library.md) for shared-library configuration.
Linux and Windows are required desktop targets. CI also retains macOS
checks for the platform-neutral scaffold; this does not establish desktop
support there. Release CI builds Linux and Windows archives.

The current terminal starts Bash on Linux and PowerShell on Windows.
Scroll history with Shift+PageUp/PageDown, return to live output with
Shift+End, and paste with Ctrl+Shift+V. Ordinary keys go to the focused
terminal program. See [desktop development](docs/desktop.md) for the
architecture, current verification results and remaining checks.

## Quality and contribution rules

Run Rust tests and linting through xtask. Validation requires 90% overall
line coverage, 85% per file, zero warnings and the licence/source gates.
Dependencies must clear the 14-day cooldown before compilation; run
`cargo xtask dep-preflight` after changing dependencies. See CLAUDE.md for
TDD, exceptions, review and release rules.

The project `$commit` workflow includes review. Run `$review` on its own
to review without committing. Use `$release` to prepare a release.
The application version lives in `crates/keybred/Cargo.toml`. Release is
the only workflow that changes it; the inherited version is preserved
until a deliberate release.

## Template maintenance

This project derives from [rustbase](https://github.com/breki/rustbase).
`.template-sync.toml` records the origin. Template sync merges instructions
and project glue; shared library fixes arrive through dependency updates.
Record local differences in `docs/developer/template-feedback.md`.

## License

MIT. See [LICENSE](LICENSE).
