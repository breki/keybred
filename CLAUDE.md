# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code)
when working with code in this repository.

Codex enters through `AGENTS.md` and uses adapters for the same
workflows. Keep shared rules here; see `docs/ai-agents/codex.md`
for the Codex setup and tool mappings.

**IMPORTANT: The working directory is already set to the
project root. NEVER use `cd` to the project root or
`git -C <dir>` -- blanket permission rules cannot be
set for commands starting with `cd` or `git -C`, so
they require manual approval every time.**

Before using the shared canon and workflows, check the Rustbase pin with
`git submodule status -- .rustbase`. If it does not start with a space,
follow the setup instructions in `docs/ai-agents/codex.md` first.

@.rustbase/docs/ai-agents/shared-canon.md

## Project Overview

Keybred is a planned keyboard-first Rust desktop terminal. Read
[the product brief](docs/product-brief.md) before planning or implementing
features; it distinguishes agreed requirements, the first milestone,
proposals and open decisions. [Research](docs/research.md) records candidate
libraries and implementations without choosing a stack.

- **Intended platform**: native Rust desktop UI using GPUI and Alacritty.
- **Required desktop targets**: Linux and Windows.
- **Initial milestone**: one terminal pane in the launching directory,
  interactive Bash/PowerShell, keyboard input, scrolling and resizing.
- **Current repository**: adapted rustbase scaffold. The application is
  named Keybred; its GPUI desktop terminal is in progress.
- Keep real sessions, local machine details and credentials out of Git.
- Use the [keyboard shortcut reference](docs/keyboard-shortcuts.md) when
  assigning shortcuts to equivalent Keybred actions. Preserve terminal
  keystrokes outside Keybred commands.

### Workspace crates

| Crate | Purpose |
|-------|---------|
| `crates/keybred` | Application library and CLI scaffold |
| `xtask` | Project build commands using published rustbase-xtask |

The inherited web application, server deployment and copied shared-library
sources have been removed. The CLI opens the GPUI terminal prototype;
native interaction checks remain open in `docs/desktop.md`. Shared quality
gates come from the pinned crates.io dependency in `xtask/Cargo.toml`.

## Build commands

```bash
cargo run -p keybred -- --help
cargo xtask check             # type-check all targets
cargo xtask validate          # every gate
cargo xtask validate --check  # read-only formatting
cargo xtask validate --skip <gate>  # explicitly partial run
cargo xtask test [filter]     # tests only
cargo xtask test --ignored    # ignored tests
cargo xtask clippy            # workspace and xtask feature combinations
cargo xtask doc               # public and private rustdoc
cargo xtask module-size       # at most 1,000 non-test lines per module
cargo xtask clock-check       # injected time for core decisions
cargo xtask canon-check       # instruction paths and references
cargo xtask records-check     # backlog ids and references
cargo xtask scripts-check     # indexed executable script modes
cargo xtask coverage          # 90% overall, 85% per file
cargo xtask fmt [--check]     # Rust formatting
cargo xtask dupes             # code duplication
cargo xtask audit             # security advisories
cargo xtask deny              # offline licences, bans and sources
cargo xtask licenses          # third-party licence notices
cargo xtask dep-age cargo <pkg> [ver]  # publication age
cargo xtask dep-age cargo <pkg> --latest-aged  # newest aged version
cargo xtask dep-age-check [--base <ref>]  # changed dependencies
cargo xtask dep-preflight     # pin changed dependencies before compiling
cargo xtask changelog add --kind <kind> "text"
cargo xtask changelog infer-bump
cargo xtask changelog promote --version <v> --date <d>
cargo xtask version-sync
cargo xtask verify-release-tag <tag>
cargo xtask todo <list|add|done> ...
cargo xtask whoholds PATH     # processes using a file or directory
cargo xtask cleanup           # preview workspace build-cache cleanup
```

Never use raw `cargo test` or `cargo clippy`; use xtask. The release
workflow's explicit cross-target lint is the scoped exception.
Use `cargo -q xtask` in agent workflows to suppress Cargo build progress.
Use `/template-sync-review` to review both directions before applying
changes through `/template-sync` or recording them with
`/template-improve`.

### PowerShell build wrapper

`build.ps1` provides `build`, `build-only`, `test`, `clippy`, `coverage`,
`validate`, `clean` and `help`. `build` validates before building the
release binary. Run it from the workspace root.

## Collaboration

See the corresponding section in the shared canon.

## Test-Driven Development

See the corresponding section in the shared canon.

## Commits and releases

**All commits must go through the `/commit` skill.**
Never use `git commit` directly. No "Co-Authored-By",
no emoji. (The exception is `/release`, which makes one direct bookkeeping
commit for the version bump.)

**When git has no author identity, ask for it.** Do not
offer one inferred from earlier commits as the default: past
commits may use a different address than the operator wants
on this machine.

Committing and releasing are separate:

- **`/commit`** loads the pinned Rustbase procedure and uses Keybred's
  review timing from `.rustbase-review`. Version decisions and release
  lockfile updates belong to `/release`.
- **`/release`** is the sole version-bumper. It infers the
  bump from the accumulated `[Unreleased]` entries
  (`**BREAKING:**` or a non-empty `### Removed` -> major,
  `### Added` -> minor, else patch; override available),
  bumps `crates/keybred/Cargo.toml`, promotes
  `[Unreleased]` to a dated section, runs the **release
  gates** (`cargo xtask validate`, plus a **cross-platform
  clippy** on another target and a **standalone `cargo xtask
  audit`** -- because `validate` lints only the current
  platform and its audit step degrades to a *warning* when
  the advisory DB is unreachable, so "Validate OK" alone
  guarantees neither), commits the bookkeeping, and creates
  an **annotated** tag (`git tag -a vX.Y.Z`). When the project tracks
  `.github/release-signers`, the tag is signed (`git tag -s`)
  and checked with `cargo xtask verify-release-tag`.

Release tags record validated source. Release CI publishes Linux and
Windows archives after it confirms the tagged commit is on main, GitHub
verifies its signature, and the release gates and package checks pass.
Sign every commit in a release batch, including the version bump.

### Review policy

Keybred selects its review timing in `.rustbase-review`. The pinned Rustbase
canon defines when review runs and what the reviewers do. Apply Keybred's
native application checks under **Definition of Done** whenever a review
or commit covers desktop UI changes.

## Definition of Done

A task is done when relevant tests pass, `cargo xtask check` passes,
the diff has been reviewed and `cargo xtask validate` passes. Verify
application behavior manually. Desktop UI work must be exercised in the
native application on the platforms affected; automated tests alone do
not prove keyboard focus, rendering or interaction correctness.

Use in-app events for automated tests on a live Wayland desktop.
System-wide input simulation, including XTest through XWayland, can
trigger Ubuntu's Remote Desktop permission prompt.

Validation runs dependency cooldown first, then formatting, module
size, clock reads, canon, records, script modes, duplication, Clippy,
public/private rustdoc,
licences, xtask tests, application coverage and audit. The gates enforce:

- Rust modules are limited to 1,000 lines. The checker excludes
  `#[cfg(test)]` items, files named `tests.rs`, `test_support.rs` or
  `*_tests.rs`, and files under `tests/`. Standalone `#[test]` functions
  count toward the limit.
- Core decision functions take time from their callers. Read clocks at
  the UI, CLI, benchmark and I/O boundaries.
- No warnings; all xtask feature combinations compile cleanly.
- Coverage at least 90% overall and 85% per file.
- Duplication at most 6% pooled and 12% in each application crate.
- Only approved licences and registry sources.
- Changed dependencies pass the 14-day cooldown before compilation.
- Canon paths and cross-references resolve, known tool grants cover
  commands, prose fits 80 columns, and cited backlog ids exist.
- Record ids are unique kebab-case; dependency references resolve.
- Shebang scripts under `scripts/` are indexed executable.

`cargo xtask validate --check` checks formatting without changing files.
`--skip <gate>` reports a partial run. Skipping Coverage still runs all
workspace tests unless Test is skipped too. Audit warns if unavailable
inside validation; standalone `cargo xtask audit` fails in that case and
is required for release.

The gates are implemented by the published rustbase-xtask library;
`xtask/src/helpers.rs` supplies Keybred settings, and
`xtask/src/validate.rs` passes project settings to the shared runner.
The optional `frontend`
feature is disabled by default. Its retained guards reject a future web
application that would otherwise escape validation; it is still linted
by the feature-combination checks.

## Semantic Versioning

Follow [Semantic Versioning 2.0.0](https://semver.org/):

- **MAJOR** -- breaking changes
- **MINOR** -- new features, backwards-compatible
- **PATCH** -- bug fixes, documentation, internal refactors

The version lives in `crates/keybred/Cargo.toml` and is
the **single source of truth**. `/release` is the only thing
that changes it; it computes the bump from the accumulated
`[Unreleased]` CHANGELOG entries (see "Commits and
releases").

### Release settings

- Primary package `keybred` and manifest `crates/keybred/Cargo.toml`.
- Cross-target lint covers `x86_64-pc-windows-msvc` and
  `x86_64-unknown-linux-gnu`. The macOS lint is temporarily paused.
- The operator pushes the signed release commit and annotated tag when
  ready. The tag starts the public binary release workflow.

## Skills

The project exposes applicable Rustbase workflows. Keybred owns the
architecture guide and follows its local desktop verification rules.

### Keybred template-sync settings

Preserve the published-library pin and feature selection in
`xtask/Cargo.toml`, project configuration in `xtask/src/helpers.rs`,
commands in `xtask/src/main.rs`, and gate assembly in
`xtask/src/validate.rs`. Keep the removed web and deployment paths
absent. Update reusable agent material through the `.rustbase/` pin.
Retain Keybred's local discovery files, architecture skill, and
`.rustbase-review` selection.

## Optional xtask features

| Feature | Default | Purpose |
|-|-|-|
| `template-tools` | On | Template sync and feedback commands |
| `whoholds` | On | Find processes using build files or worktrees |
| `clean-cache` | On | Clean build caches without following links |
| `frontend` | Off | Retained shared-library web validation adapter |

`cargo xtask clippy` checks the workspace, all features off and each
feature alone. Keep each group's modules and helpers gated together.
There is no server deployment feature. Changes to shared quality gates
belong upstream in rustbase-xtask, then reach Keybred as a version bump.
Project-specific gates extend the list in `xtask/src/validate.rs`.

## Supply-chain hygiene

Use the shared supply-chain guidance for the Rust dependency graph.
The project uses the published rustbase-xtask library and has no npm
dependency phases. Use `KEYBRED_AUDIT_TIMEOUT_SECS` for the audit
timeout and `KEYBRED_DEP_AGE_ALLOW` for a local cooldown allowance.

Keybred waives the cooldown for first-party crates published from the
Rustbase repository, including `rustbase-xtask`. Verify the release, then
record the exact version in `.dep-age-allow` and land the waiver on the
base before adopting it. Third-party dependencies use the normal cooldown.
The CI notice check selects the private `keybred` application package.

Keybred records validated source tags. For an exposure assessment,
identify the version of the installed desktop binary with the operator
and confirm which lockfile built it.
