# GPUI terminal prototype

**Status:** Awaiting native verification
**Captured:** 2026-12-13
**Started:** 2026-12-13

## Problem

Implement the agreed one-pane terminal experiment using the user's
selected GPUI framework and Alacritty terminal emulation.

## Context

Repository preparation is uncommitted. Preserve those changes. The
existing serde_json security waiver must remain in effect locally.
GPUI 0.2.2 has published Linux and Windows implementations and is aged;
0.3.0 remains within the dependency cooldown.

## Open questions

None before attempting the eligible dependency resolution. Report any
dependency or platform blocker with concrete evidence.

## Plan

Follow-up for the user's 14 December interaction report:

- Resolve an installed font by its actual family name and verify fixed
  character advances. The Linux backend does not resolve generic aliases.
- Batch adjacent ASCII cells and backgrounds; retain shaped rows until
  their contents change. Keep Unicode cells at terminal grid positions.
- Drain bounded batches of queued PTY output and yield only under backlog,
  avoiding a timer after each small echo read.
- Add titlebar controls and resize borders when the compositor requests
  client decorations. Preserve native decorations where provided.
- Test row grouping and resize edges, run native font/performance probes,
  and complete validation before asking for another interaction check.

1. Resolve GPUI 0.2.2, Alacritty 0.26 and portable-pty 0.9. Inspect
   dependency age before compiling newly adopted packages.
2. Test launch settings, terminal parsing, input mapping, scrolling and
   dimensions before implementing their behavior.
3. Implement a bounded PTY reader, shell lifetime and resize adapter.
4. Draw terminal cells using GPUI, route keyboard and paste input,
   and provide scrollback from both keyboard and wheel events.
5. Keep help/version working; bare keybred opens the terminal.
6. Validate and exercise the native application where possible. Record
   unavailable platform and interaction checks explicitly.

## Test strategy

Headless unit tests cover terminal state and input encoding. PTY smoke
tests cover a temporary launch directory and shell I/O. Native tests cover
focus, resize and scrollback. No browser UI or provider integration.

## Decisions

- 2026-12-13: The user selected GPUI after the comparison with Iced.
- 2026-12-13: Try the eligible GPUI 0.2.2 release rather than waive the
  cooldown for GPUI 0.3.0.
- 2026-12-13: The application owns the terminal view; do not adopt the
  gpui-terminal widget with its missing scrollback navigation.
- 2026-12-13: Use a temporary Linux development SDK under /tmp because
  installing system development packages requires sudo authentication.
- 2026-12-13: Preflight pinned transitive versions. Twelve suffixed
  versions were verified directly against crates.io because the published
  checker cannot assess their names. Their registry records are not
  yanked and exceed the cooldown; record exact versions in the waiver.
- 2026-12-13: pin-project-lite 0.2.19 fixes upstream soundness defects;
  its compatible predecessors were yanked. Record the security exception
  through 16 December, when this fixed version clears the cooldown.

## Progress log

- 2026-12-13: Added functional terminal test specifications. They have not
  run yet; dependency checks must finish before the first compile.
- 2026-12-13: Lockfile audit reports no vulnerabilities and 14 warnings.
  Detailed warning assessment and native verification remain pending.
- 2026-12-13: The repeat cooldown check hit crates.io HTTP 429 responses.
  Compilation uses the preceding preflight and direct registry evidence;
  full validation remains blocked until its gate can be retried.
- 2026-12-13: A serialized, rate-limited retry passed the cooldown gate:
  659 changed versions aged and 14 explicit local waiver entries. The
  wrapper preserves real registry responses; no cached verdict is faked.
- 2026-12-13: Terminal and real PTY tests pass, as do Clippy, public/private
  rustdoc, canon, records and licences. Initial measured core coverage was
  98.2 percent; native window and PTY leaves are explicitly excluded.
- 2026-12-13: A regression test caught printable GPUI keys without committed
  text being ignored. Added the single-character key-name fallback and
  reran the tests successfully.
- 2026-12-13: X11 captures of both Keybred and a minimal GPUI probe were
  black, and automated typing produced no shell marker files. Native
  rendering/input are unverified. Removed the temporary probe source.
- 2026-12-13: Running the final full validation with the explicit local
  waivers and temporary Linux SDK. Direct Linux interaction and Windows
  verification remain open; the milestone is not complete.
- 2026-12-13: Full `cargo xtask validate --check` passed all twelve gates
  with those explicit local waivers. Measured core coverage is 98.3 percent,
  duplication is 0.7 percent and audit reports zero vulnerabilities with
  fourteen maintenance warnings. The current native build also succeeds.
- 2026-12-13: Fixed native drawing order so a wide glyph is not covered by
  the adjacent cell's background. Direct visual confirmation is pending.
- 2026-12-14: The user screenshot shows a Linux shell prompt, entered `ls`,
  colored output and a returned prompt. Basic native rendering and shell
  input/output are verified. Scrollback, resize, rapid output, shutdown and
  Windows checks remain open. Normal stop checks pass after the user
  installed the native development packages, without the temporary SDK.
- 2026-12-14: The user reported slow output/typing, irregular text spacing
  and absent window controls. Native probing confirmed generic monospace
  resolved to proportional Ubuntu. A fixed-width installed family resolves
  correctly. Added grouped ASCII spans, coalesced backgrounds, cached rows,
  bounded output batching and Wayland titlebar/resize controls. Clippy and
  an optimized build pass. The new native interaction check remains open.
- 2026-12-14: In a focused 100-pass text shaping probe, calls fell from
  261,300 to 3,900 and elapsed time from 238.9 to 16.4 ms. This is not an
  end-to-end rendering benchmark. Final validation is running.
- 2026-12-14: Follow-up `cargo xtask validate --check` passed all twelve
  gates using the installed system libraries and existing local dependency
  waivers. Coverage is 98.7 percent, duplication 0.5 percent and audit has
  zero vulnerabilities with fourteen maintenance warnings. Type checking,
  tests and the optimized build pass. The updated Linux release is running
  for native interaction verification; Windows remains unverified.
