# One-pane terminal evaluation

Initial review on 13 December 2026. This comparison preceded dependency
adoption and compilation. GPUI has since been selected and the prototype
implemented; [desktop development](desktop.md) records its verification.
No completed rendering benchmark or desktop compatibility claim exists.

The [product brief](product-brief.md) defines the first milestone: one
window, a shell in the launching directory, keyboard input, scrolling and
resizing on Linux and Windows. Ordinary Claude/Codex terminal applications
and keyboard-only operation must remain possible.

## Decision: GPUI

On 13 December 2026 the user selected **GPUI** after reviewing the Iced
and GPUI routes. Proceed with GPUI, Alacritty terminal emulation and a
PTY adapter. Keybred will own terminal drawing, input and scrollback
integration. This supersedes the earlier recommendation to try Iced
first; it is a framework choice, not a performance result.

| Route | What Keybred would own | Main issue to settle |
|-------|------------------------|----------------------|
| Iced + iced_term | Launch, shell settings, event wiring, key policy | Actual TUI and keyboard behavior |
| GPUI + Alacritty + portable-pty | Terminal drawing and interaction as well as launch | More custom terminal-view code |
| GPUI + gpui-terminal | Host integration plus missing component features | Published widget lacks scrollback navigation |
| Sugarloaf + terminal engine | Window/event integration and surrounding UI | Renderer is only part of the application |
| Fork a terminal application | A larger application and its inherited features | Windows support and unnecessary scope |

## Published component findings

[iced_term 0.8.0](https://docs.rs/crate/iced_term/0.8.0) is MIT-licensed,
uses Iced 0.14 and Alacritty 0.25.1, and advertises input, selection,
scrolling and resizing. Its documentation says it was tested on Linux,
Windows and macOS, while warning that its API is unstable. These are
upstream claims; Keybred has not reproduced them.

The [published archive][iced-archive] was inspected directly because the
README's example uses an older shell-setting name. The archive's
`src/settings.rs` exposes program, arguments, environment and working
directory settings. Its Windows default is WSL, so Keybred must explicitly
select PowerShell. The backend forwards these settings to Alacritty's PTY
creation. A public backend command permits scrolling; Keybred can route a
keyboard action to it. The backend's destructor requests event-loop
shutdown; process cleanup still needs testing on each OS.

The archive records source commit
`e0e90be2c160bd68f1bf544a51bf772d75b98ffc`. This inspection describes the
published package, not an assumption that the moving repository branch
has identical APIs. No additional portable-pty dependency is required for
this route: iced_term already uses Alacritty's PTY implementation.

[gpui-terminal 0.1.0](https://docs.rs/crate/gpui-terminal/0.1.0) uses GPUI
0.2.2, Alacritty 0.25.1 and portable-pty 0.9. Its published limitations
include missing scrollback navigation and mouse selection. The
[repository README](https://github.com/zortax/gpui-terminal) reports the
same gaps. The scrolling requirement therefore prevents treating it as a
complete drop-in component. Adding a scrollbar alone would not supply
the missing scrollback interaction.

## Rendering and application alternatives

[GPUI 0.3.0](https://docs.rs/crate/gpui/0.3.0) documents native Linux and
Windows support and an Apache-2.0 licence. It is pre-1.0. Its docs also
describe optional fixes that require application-level Git patches;
those would need deliberate treatment under this project's registry-only
source policy. The gpui-terminal 0.1.0 dependency on GPUI 0.2.2 does not
establish compatibility with GPUI 0.3.0.

[Alacritty's terminal crate](https://docs.rs/crate/alacritty_terminal/0.26.0)
supplies emulation rather than a complete graphical terminal. A custom
GPUI route would combine terminal state, a renderer and process I/O.
[portable-pty](https://docs.rs/portable-pty/0.9.0/portable_pty/) provides
cross-platform PTY interfaces, including resize and child-process handles.
The adapter still owns how output reaches the UI and how input is encoded.

[Sugarloaf](https://github.com/raphamorim/rio/tree/main/sugarloaf) is Rio's
renderer. It remains a reference for terminal drawing, but choosing it
would also require window/event integration, emulation, process handling
and the surrounding application UI. Its current Linux Vulkan build
instructions require a shader compiler. No release/API combination was
selected or built in this review.

[OmniPTY](https://github.com/omnipty-terminal/omnipty) is an MIT-licensed
GPUI/Alacritty application whose documented targets are Linux and macOS.
Treat it as an architecture reference; its README does not establish our
required Windows support. [TerminalG](https://github.com/randlee/terminalg)
also advertises a broader workspace, but its README's status section
still lists terminal emulation as a future phase. Neither README proves
that a fork is a smaller path to this milestone.

[egui_term](https://docs.rs/crate/egui_term/0.1.0) includes scrolling and
resizing, but its published documentation explicitly says Windows is
untested. It is another fallback, with weaker platform evidence than
iced_term for this review.

## Dependency eligibility

The existing xtask publication-age check reported:

| Candidate | Published | Age at review | 14-day policy |
|-----------|-----------|---------------|---------------|
| iced_term 0.8.0 | 27 March 2026 | 261 days | Eligible |
| gpui 0.3.0 | 9 December 2026 | 4 days | Clears 23 December |

No cooldown exception is proposed for a UI experiment. A GPUI experiment
could evaluate an older eligible release or wait for 0.3.0; older releases
must be checked against their own platform implementation and APIs.
Their behavior cannot be inferred from the latest website.

This checks candidate release age only. Before building either route,
resolve and inspect the complete changed dependency tree, apply the
cooldown to transitives, and check licences and advisories. The existing
serde_json security waiver remains a separate repository-preparation
commit-order requirement, documented in [the tooling guide](xtask-library.md).

## Earlier Iced prototype proposal (superseded)

Keep the integration in the application crate with the CLI entry point
launching a small desktop module. Keep shell-selection and launch-setting
logic separate from the window and widget integration so it can be tested
without a display. No saved state, session inventory or agent hooks.

1. Capture the launching directory before opening the window. Select
   interactive Bash on Linux and PowerShell on Windows explicitly.
   Define missing-shell errors and exit behavior in the implementation
   plan before coding.
2. Resolve eligible Iced/iced_term dependencies and inspect the lockfile
   before compiling. Preserve help/version behavior in the CLI.
3. Open one window and give its terminal initial keyboard focus. Connect
   output notifications, resize events, shell exit and window close.
4. Provide keyboard scrollback navigation while preserving keys needed by
   terminal applications. Test focus and alternate-screen behavior rather
   than assuming the widget's defaults satisfy Keybred.
5. Test launch settings first, then native behavior. Record OS, versions,
   hardware, workloads and observed results before judging the renderer.

## Acceptance and evidence

| Check | Linux | Windows |
|-------|-------|---------|
| Launch from a path with spaces; shell reports that directory | Bash | PowerShell |
| Type text, arrows, Tab, Ctrl-C and shell history | Required | Required |
| Enter Slovenian characters, combining marks and wide glyphs | Required | Required |
| Navigate scrollback from the keyboard; return to live output | Required | Required |
| Resize during output; verify shell dimensions and cursor | Required | Required |
| Exercise paste, alternate screen and a normal interactive TUI | Required | Required |
| Exit shell and close window; check for leftover processes | Required | Required |

Record cold/warm startup, idle CPU and memory, output responsiveness and
input latency using a stated measurement method. No numerical target or
performance winner is established yet. Agent CLI smoke tests follow basic
shell success. Official provider remote control of the same session
requires its own later end-to-end verification.

[iced-archive]: https://static.crates.io/crates/iced_term/iced_term-0.8.0.crate
