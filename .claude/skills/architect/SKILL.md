---
name: architect
description: >
  Project overview, structure, and conventions. Use when
  planning features, onboarding, or making architectural
  decisions.
invocation: >
  Use /architect to get a full project briefing before
  planning or designing a new feature.
---

# Keybred architecture guide

Read `docs/product-brief.md` before planning features and
`docs/research.md` for the evaluation. GPUI is selected for rendering;
the first prototype uses Alacritty terminal emulation.

## Workspace

- `crates/keybred/src/lib.rs`: application module exports and version.
- `crates/keybred/src/terminal.rs`: headless terminal model and input policy.
- `crates/keybred/src/presentation.rs`: drawing spans and resize hit tests.
- `crates/keybred/src/session.rs`: native PTY and bounded I/O transport.
- `crates/keybred/src/desktop.rs`: GPUI window, controls and cached rows.
- `crates/keybred/src/bin/keybred/main.rs`: CLI entry point.
- `crates/keybred/tests/integration_test.rs`: CLI smoke tests.
- `xtask/src/helpers.rs`: settings for published rustbase-xtask.
- `xtask/src/validate.rs`: quality-gate assembly and logs.
- `scripts/`: agent validation hooks and configuration tests.
- `.claude/`: shared workflows and review briefs.
- `.agents/skills/` and `.codex/`: Codex adapters and hooks.

The application version lives in `crates/keybred/Cargo.toml`.
Rust edition 2024, stable toolchain, MIT licence. Unsafe code is forbidden
and warnings are denied. Follow CLAUDE.md for TDD and quality gates.
Full validation runs through `cargo xtask validate`; hooks run a subset.

## First milestone

One native desktop window and terminal pane, starting in the launching
working directory, with interactive Bash on Linux and PowerShell on
Windows. Validate keyboard input, scrolling and resizing. Preserve
ordinary interactive agent CLIs and keyboard-only operation.

Evaluate desktop rendering, terminal emulation and PTY/process handling
as separate layers. Workspace persistence, splits, provider signals and
session discovery are later milestones. Do not select a web stack from
the deleted template application or treat research claims as test results.
See `docs/desktop.md` for current implementation and verification limits.

## Shared tooling

Build gates are a crates.io dependency. Do not copy their implementation
back into this repository. See `docs/xtask-library.md` for configuration
and updates. CI tests the scaffold on Linux, Windows and macOS; required
desktop targets are Linux and Windows. Release CI checks gates only and
does not publish binaries.
