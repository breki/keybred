# Desktop prototype

GPUI was selected on 13 December 2026. The current prototype uses GPUI
0.2.2, Alacritty terminal emulation 0.26.0 and portable-pty 0.9.0. It opens
one window, with an interactive Bash shell on Linux or PowerShell on
Windows, starting in the launching directory.

This is work in progress. A user screenshot confirms basic Linux shell
rendering and command input/output. Broader native interaction and Windows
compatibility are not yet verified. Performance numbers below cover
Keybred's local benchmark. Provider remote-control compatibility remains
unverified.

## Code boundaries

- `crates/keybred/src/terminal.rs`: headless terminal state, viewport
  snapshots, ANSI replies, paste encoding and keyboard policy.
- `crates/keybred/src/presentation.rs`: grid-aligned text/background
  grouping and resize-border hit testing.
- `crates/keybred/src/session.rs`: native PTY, bounded I/O queues and child
  lifetime. Input writes and output reads run on background threads.
- `crates/keybred/src/desktop.rs`: GPUI window, focus, clipboard, resize and
  cached row drawing. Queued PTY reads are processed in bounded batches;
  backlog yields to input and painting, without a timer on each echo read.
- The CLI captures its current directory before launching the window.
  Help/version options exit without opening a desktop window.

Each tab has its own shell, scrollback, and terminal state. New tabs start
in the directory Keybred was launched from. Background tabs keep running.
Closing a tab terminates its shell, and a shell that exits closes its tab.
Closing the final tab closes the window. Keybred saves the window's normal
size and its maximized or fullscreen state in `window.conf` alongside
`terminal.conf`. On Linux, the files are under `$XDG_CONFIG_HOME/keybred`,
or `~/.config/keybred` when `XDG_CONFIG_HOME` is unset. The directory
is `%APPDATA%\keybred` on Windows and
`~/Library/Application Support/keybred` on macOS.

Keybred restores the screen position on backends that expose it. On
Wayland, the compositor chooses the position. If the saved position is
off screen, Keybred uses the primary display.

Tabs and terminal sessions start fresh each launch. Session discovery,
splits, provider hooks and remote process persistence remain open. Large
input messages above one MiB are rejected before enqueueing.

## Controls

| Input | Effect |
|-------|--------|
| Ordinary keys | Forward to the terminal program |
| Shift+PageUp / Shift+PageDown | Navigate shell history output |
| Shift+End | Return to live output |
| Ctrl+Shift+V | Paste from the clipboard |
| Ctrl+Alt+S | Open terminal settings |
| Ctrl+Shift+T / + button | Open a terminal tab |
| Ctrl+Tab / Ctrl+Shift+Tab | Switch to the next / previous tab |
| Ctrl+Shift+W / × button | Close a terminal tab |
| Mouse wheel | Scroll history; send arrows in an alternate screen |

X11, Windows and macOS request native window decorations. Wayland uses an
application titlebar with minimize, maximize/restore and close buttons;
drag its titlebar to move, double-click to maximize and drag its outer
six-pixel border or corners to resize. Native interaction of these new
controls still needs verification.

History shortcuts are forwarded in alternate-screen applications.
The host leaves ordinary Ctrl+C, Ctrl+D, Ctrl+V and Tab available to the
shell or TUI. OS window-management keys remain the way to close or switch
the window. Mouse reporting, selection/copy and advanced keyboard protocols
are not implemented yet; they need further compatibility work.

Terminal settings lists installed fixed-width font families. The default
is Fira Code at 20 pixels, with an installed monospace fallback if Fira
Code is unavailable. Use Tab to move to Text size, then type a whole
number from 8 to 36 or press Space to open the preset dropdown. Use the
arrow keys and Enter to pick a preset. Changes preview in the current
terminal. With the dropdown closed, press Enter to apply them to all
tabs and save for future launches, or Escape to restore the previous
settings. Switching tabs cancels an unsaved preview. The Wayland
titlebar also has a Settings button.

Tab to Line height and use the arrow keys to adjust it from 0.50× to
2.50×. The default 1.00× adds padding that scales with the font size.
Values below 1.00× reduce that padding. The minimum effective row height
uses the font's measured ascent and descent plus room for common accents,
so several low settings can produce the same height. Previously saved
pixel spacing is converted using the loaded font and size, subject to
that minimum.

## Development and evidence

Run the application with `cargo run -p keybred`. See README.md for Linux
development libraries. The current development session used an extracted
SDK in /tmp because system package installation required sudo; no machine
paths or SDK setup are committed as project defaults.

Use `cargo run --release -p keybred` for a manual responsiveness check
in the normal application. Use the benchmark example for timings.

Run the repeatable performance benchmark from a graphical Unix session
with Bash and `stty` installed:

```bash
cargo run --release -p keybred --example terminal_perf
```

On Wayland, focus the window titled **Keybred performance benchmark**
within 15 seconds. Keep the window visible and leave it alone until it
closes. The benchmark runs the normal PTY,
key handler and terminal renderer with a deterministic child process.
The output includes the display backend, font and available GPU details.
It reports five measured output bursts (after one warmup) and 40 measured
key echoes and scrolls each (after eight warmups). Each timed output burst
contains 8,192 lines of colored ASCII and Unicode. Tests report median and
95th-percentile times, plus throughput for the output burst.

`key_to_paint` starts at the application key handler and ends when the
paint code finishes processing the echoed character. `page_scroll_to_paint`
starts at the same handler for Shift+PageUp. `page_scroll_paint_cpu` measures
viewport preparation, text shaping and draw command construction. These
measurements end before the compositor presents the frame. The benchmark
uses synthetic input and has no timing assertions or WezTerm baseline.

An unfocused Wayland run timed out waiting for a paint after the PTY
delivered the burst. The trace showed an outstanding frame request and no
keyboard focus. Keep the window in the foreground to test Wayland
performance. The benchmark completed through X11. If XWayland is
available, run it using the X11 backend:

```bash
env -u WAYLAND_DISPLAY cargo run --release -p keybred --example terminal_perf
```

In one release build run on this X11 backend, the 516,096-byte burst
reached paint in a median of 64.2 ms (7.7 MiB/s). Median key echo and page
scroll times were both about 16 ms. Page scroll's CPU paint work took a
median of 2.7 ms. Use repeated runs with the same backend, font and window
size when comparing a change.

One focused Wayland run completed all samples. The 516,096-byte burst
reached paint in 64.7 ms median and 67.9 ms at p95 (7.61 MiB/s).
Key echo took 14.8 ms median and 17.5 ms at p95. Page scroll took
14.6 ms median and 19.0 ms at p95, with 9.8 ms median CPU paint work.
The frame stall seen in the unattended run did not reproduce in this
focused run.

On Linux with WezTerm, X11 or XWayland, and the `stty` and `timeout`
utilities, run the shared throughput comparison:

```bash
cargo run --release -p keybred --example terminal_perf -- --compare-wezterm
```

The runner opens separate windows in sequence and uses a temporary
WezTerm configuration. Leave both windows untouched during the run so
key input and resizes do not affect the results. It checks that both
windows report the same grid
size, warms up twice per phase, and reports the median and range from
ten samples per phase. It times a cursor-position reply with no preceding
output, after a 256-line burst, and after the full 8,192-line workload.
This measures PTY response time, including any preceding writes. The
native Keybred benchmark above measures through paint preparation.

To run the same comparison on Wayland:

```bash
cargo run --release -p keybred --example terminal_perf -- --compare-wayland
```

Focus each window as it opens, first Keybred and then WezTerm. There is
an eight-second startup pause per window. Leave it visible without typing
or resizing until it closes. These query timings do not measure typing
or scrolling through to a visible update.

One Wayland comparison completed on matching 107-by-44 grids. Median
query reply times for Keybred and WezTerm were 0.49 and 3.62 ms at idle,
3.14 and 4.71 ms after the shorter burst, and 49.13 and 59.38 ms after
the full burst. The sample ranges overlapped for both burst phases.

Headless tests cover colors, cursor movement, split Unicode input, wide
cells, alternate screens, keyboard sequences, scrolling, paste and size
queries. A real PTY smoke test covers launching in a path containing
spaces; a Unix test exercises shell input and resized character dimensions.
CLI tests cover help/version and invalid options without opening a window.

Coverage measures terminal parsing, key encoding and terminal-model policy.
It excludes native window placement, painting, application bindings
including tab and settings shortcuts, and PTY transport. Exercise those
paths in a native window.

An early Linux validation passed all twelve gates with the explicit local
dependency waivers below. Measured core coverage was 98.3 percent and pooled
duplication 0.7 percent. The native build succeeded. These checks do not
establish working window rendering or keyboard focus.

An early X11 automation attempt produced black captures of both Keybred
and a minimal GPUI display probe. Keyboard-driven output marker files were
not produced either. These results do not isolate an application renderer
defect from a desktop automation limitation. The temporary probe source
was removed after the comparison.

On 14 December 2026, the user supplied a screenshot of the running Linux
prototype showing a shell prompt, an entered `ls` command, colored directory
output and a returned prompt. This confirms basic text rendering and shell
input/output. After installing native development packages, the normal stop
checks passed without the temporary SDK environment.

Isolated Linux X11 checks covered tab creation, switching and closure,
independent shell state, saving appearance settings, and restoring
position, size and window mode. An isolated Wayland check covered restoring
size and window mode. Windows interaction, real Claude and Codex TUIs, and
official provider remote control still need native checks.

## Rendering and responsiveness follow-up

On 14 December the user reported slow output and typing, irregular text
spacing and absent window controls. The Linux backend matches actual font
family names: the generic `monospace` request fell back to Ubuntu. A native
probe measured advances of 3.645, 13.86 and 3.435 pixels for `i`, `W` and
space at 15 pixels. DejaVu Sans Mono measured 9.031 pixels for all three.
The application now selects an installed font with verified equal advances
and disables contextual and standard ligatures.

Drawing now groups adjacent ASCII cells with the same style, retains
shaped rows until their cells change and coalesces non-default backgrounds.
Unicode cells retain their terminal column positions. A temporary native
GPUI probe compared text shaping for 100 passes over a 120-by-40 sample:
261,300 per-cell calls took 238.9 ms; 3,900 grouped calls took 16.4 ms.
This measures shaping-call overhead, not total frame time, input latency or
parity with WezTerm. The temporary probe source was removed after the run.
At that stage the optimized application needed direct interaction checks.
Follow-up Linux validation passed with 98.7 percent measured core
coverage and 0.5 percent duplication, using the installed system libraries
and the existing explicit local dependency waivers. Type checking, tests
and the release build pass; audit reports zero vulnerabilities and the same
fourteen maintenance warnings.

## Dependency decisions

GPUI 0.2.2 predates the 14-day cooldown and includes Linux and Windows
backends. GPUI 0.3.0 remains within the cooldown until 23 December 2026.
The current version choice is for the prototype, not a long-term pin.

Preflight pinned fresh transitive dependencies to aged versions.
pin-project-lite 0.2.19 is retained for its upstream soundness fixes;
compatible predecessors were yanked. It clears the cooldown on 16 December.
The existing serde_json security exception clears on 21 December.

The published build checker cannot assess twelve suffixed versions used by
this graph. Their dates and non-yanked status were checked directly against
crates.io and recorded in `.dep-age-allow`. Those entries are checker
workarounds for already-aged versions, not new-release exceptions. The
waiver file must land separately on the comparison base before pushing the
dependency changes. Local checks use the same explicit entries in
`KEYBRED_DEP_AGE_ALLOW` until that happens.

The lockfile audit found no known vulnerabilities and fourteen warnings for
unmaintained transitive libraries: async-std, instant, paste, pin-utils,
proc-macro-error2, rustls-pemfile, rustybuzz (two versions), ttf-parser
(three versions), zbus_names, zvariant and zvariant_derive. Reassess the
dependency tree when upgrading GPUI.

The licence gate includes the new BSD, ISC, Zlib, CC0, NCSA and LLVM
exception terms. MPL-2.0 exceptions are scoped to cbindgen, dwrote and
option-ext. Distribution and third-party notices still need a packaging
review; release CI currently publishes no binaries.
