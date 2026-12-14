# Keybred terminal research

Documentation reviewed on 13 December 2026. These are implementation
references and evaluation candidates, not independently tested performance,
stability or platform guarantees. Product requirements and milestone scope
are in [the product brief](product-brief.md).

## Separate the layers

1. Desktop UI and rendering: windows, panes, tabs, session navigation,
   keyboard focus, text drawing, selection and clipboard integration.
2. Terminal emulation: VT/ANSI parsing, cell grid, cursor, scrollback and
   alternate screens.
3. PTY/process management: shell/agent I/O, process lifetime and resizing.
4. Application state: layouts, projects, session identity and resume actions.

A rendering library does not automatically supply the other layers.

The [one-pane evaluation](terminal-evaluation.md) records the current
comparison, published-source checks and a proposed first experiment.
The user selected GPUI after this comparison. The first prototype uses
GPUI with an application-owned terminal view and Alacritty emulation.

## Libraries

- [GPUI](https://gpui.rs/) is Zed's Rust GPU-rendered UI framework, with
  documented Linux, Windows and macOS support. It could draw both terminal
  content and the surrounding workspace. Check API/version compatibility,
  driver behavior and terminal integration effort before choosing it.
- [alacritty_terminal](https://docs.rs/alacritty_terminal/latest/alacritty_terminal/)
  provides terminal state, a grid and VT handling. Embedding the crate does
  not automatically provide Alacritty's full graphical renderer.
- [gpui-terminal](https://docs.rs/gpui-terminal/latest/gpui_terminal/)
  provides an embeddable GPUI TerminalView using Alacritty's core. The
  inspected docs identified version 0.1.0 and showed PTY integration using
  portable-pty. Evaluate maturity and compatibility against real workloads;
  the library documentation's claims are not our test results.
- [Sugarloaf](https://github.com/raphamorim/rio/tree/main/sugarloaf), Rio's
  rendering engine, is another Rust candidate. Rio's
  [renderer documentation](https://rioterm.com/docs/config) describes
  Metal, Vulkan and optional wgpu backends. Emulation and integration remain
  separate responsibilities.

## Existing desktop implementations

- [OmniPTY](https://github.com/omnipty-terminal/omnipty), formerly found
  under oxide-terminal/oxide: Rust with GPUI and alacritty_terminal, splits
  and workspaces. Documented desktop targets are macOS and Linux; Windows
  suitability is not established by this research.
- [TerminalG](https://github.com/randlee/terminalg): Rust/GPUI terminal with
  workspace tabs and integrated Markdown, image and test-result viewers.
  Complete platform coverage and performance remain unverified.
- [rterminal](https://github.com/andelf/rterminal): GPUI canvas drawing,
  Alacritty state and a renderer-oriented screen snapshot. Its README
  describes an exploration of agent-assisted and accessibility workflows,
  rather than a general terminal replacement.
- [COSMIC Terminal](https://github.com/pop-os/cosmic-term): another Rust
  approach using Alacritty's core and cosmic-text. Its README documents
  glyphon/wgpu GPU rendering and a software fallback.
- [Zed's terminal](https://github.com/zed-industries/zed/tree/main/crates/terminal_view)
  is an existing integrated GPUI implementation. Study its architecture;
  do not assume the whole editor component is a drop-in standalone widget.

OmniPTY was suggested as the first desktop-architecture reference and
rterminal as an agent-integration reference. No candidate or fork has been
selected as a fork. GPUI is now selected as the framework. Check reuse
terms and current platform support during integration.

## Agent signals

- [Claude hooks](https://code.claude.com/docs/en/hooks) document lifecycle,
  permission and notification signals such as Stop, PermissionRequest and
  Notification. Idle notifications do not immediately identify every
  possible question.
- [Codex hooks](https://learn.chatgpt.com/docs/hooks) document Stop,
  PermissionRequest and other lifecycle events.
- [Codex app-server](https://learn.chatgpt.com/docs/app-server) supplies
  structured turn, status and approval events for deeper integration.

Installed-version behavior, arbitrary questions, permission prompts,
subagents and continued turns need testing. Hooks or app-server integration
must preserve the required normal CLI experience and official vendor
remote control of the same session. No hooks or agent settings have been
configured for Keybred.

## Evaluation proposal

The accepted first milestone is only the one-pane shell proof of concept.
As evaluation expands, test actual Claude/Codex TUIs, keyboard input, paste,
selection, resizing, scrollback and alternate-screen applications. Measure
startup time, input latency, scrolling/frame responsiveness, memory and idle
CPU/GPU use, then several panes with rapid output. Check Unicode/Slovenian
input, font fallback, scaling, keyboard accessibility and actual drivers on
both Linux and Windows.

Later, test layout restoration and correct conversation identity after
closing/reopening and after reboot. Evaluate process survival separately.
No benchmarks were run and no performance winner is established.

## Project name

Keybred is spelled K-E-Y-B-R-E-D. Before this repository was created, the
13 December 2026 name check found no GitHub repository-name matches, exact
crates.io/npm/PyPI packages, or .com registry RDAP record. An unrelated
KeyBred gaming handle appeared in web search. These were preliminary
observations, not a reservation or formal trademark clearance. The GitHub
repository now exists, so the earlier zero-result observation is historical.
