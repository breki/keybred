# Desktop prototype

GPUI was selected on 13 December 2026. The current prototype uses GPUI
0.3.0, Alacritty terminal emulation 0.26.0 and portable-pty 0.9.0. It opens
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

Each terminal tab has its own process, scrollback, and terminal state.
The Projects sidebar lists the tabs. A pane displays one terminal.
With no saved tabs, Keybred opens a shell in the launch directory.
Hidden terminals keep running.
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

Keybred saves open tabs, their order, project, folders, and the selected
tab in `workspace.json`. On Linux, it reads each shell's working
directory at shutdown. When that directory is unavailable, Keybred uses
the tab's starting folder. If a saved folder no longer exists, it tries
the project root, then the new launch folder. Shell tabs start fresh
shells. Agent tabs resume saved conversations as described under
[Controls](#controls). Keybred restores the pane arrangement and sidebar
visibility with the workspace. Closing the app ends local terminal
processes. Input messages may be up to one MiB.

## Controls

| Input | Effect |
|-------|--------|
| Ordinary keys | Forward to the terminal program |
| Shift+Up / Shift+Down | Scroll one row on the primary screen. Forward to the program on the alternate screen. |
| Shift+PageUp / Shift+PageDown | Navigate shell history output |
| Shift+End | Return to live output |
| Ctrl+Alt+Z | Toggle larger text in the focused terminal |
| Ctrl+Shift+X | Enter terminal copy mode |
| Ctrl+Shift+V | Paste from the clipboard |
| Ctrl+click | Open a terminal web link in the default browser |
| Ctrl+Shift+A | Search and run a Keybred action |
| Ctrl+Shift+H | Toggle the active agent session’s shell pane |
| Ctrl+Shift+I | Toggle the active agent's Session Stream pane |
| Ctrl+Shift+L | Pause or resume the active agent's visible Session Stream |
| Alt+Left/Right | Move focus between side-by-side panes in the active terminal |
| Alt+Up/Down | Move focus between stacked panes in the active terminal |
| Ctrl+Alt+Shift+J | Focus the auxiliary split divider for arrow-key resizing |
| Alt+Shift+backslash | Switch the direction of the auxiliary split |
| Ctrl+Alt+S | Open terminal settings |
| Ctrl+Alt+Shift+S | Open the active project's appearance settings |
| Ctrl+Shift+O / + button | Open the project picker from the workspace |
| Ctrl+O inside the picker’s folder steps | Browse for a starting folder or project root |
| Ctrl+Shift+T | Start a new session with the active agent and project |
| Ctrl+Alt+Shift+E | Restart the active agent in its existing terminal |
| Ctrl+Shift+B | Reconnect a standalone Codex or disconnected Bombyx terminal |
| Ctrl+Shift+S | Open Recent agent sessions |
| Ctrl+Alt+K / Ctrl+Alt+J | Focus the previous / next terminal in sidebar order |
| Ctrl+Alt+, | Find open terminals or reopen one from History |
| Ctrl+, | Toggle between the two most recently focused open terminals |
| Ctrl+Shift+K | Jump to the next agent with a response ready or waiting for input |
| Ctrl+Alt+L | Focus the Projects sidebar |
| Ctrl+Alt+Shift+L | Focus the sidebar resize handle |
| Ctrl+Alt+B | Show or hide the project sidebar |
| Ctrl+Shift+/ | Open the Keyboard Shortcuts cheatsheet |
| Ctrl+Alt+W / Hide | Hide the active workspace pane and keep its terminals running |
| Ctrl+Shift+W / × button | End the active workspace terminal and its auxiliary shell |
| Ctrl+Shift+Q | Open the quit confirmation |
| Alt+Arrow keys | Resize the open dialog |
| Ctrl+Alt+M | Maximize or restore the open dialog |
| Left-button drag | Select terminal text for copying with Ctrl+Shift+C |
| Mouse wheel | Scroll history; send arrows in an alternate screen |

In the quit dialog, Cancel is selected initially. Press Tab, then Enter
to confirm, or Escape to keep working.

Press Ctrl+Alt+Z to enlarge text by 50% in the focused terminal or
auxiliary shell. Keybred rounds up to the next whole pixel and resizes
the running terminal so the program can redraw its prompt. Press the
shortcut again to restore the previous size. The pane layout and saved
font settings stay the same. Opening appearance settings or applying a
new font resets the temporary size.

In copy mode, use the arrows to move and Shift+arrows to extend the
selection. Press Shift+V to select whole lines or V to select characters.
Whole-line selection follows soft wraps and preserves line breaks from
the terminal output. Ctrl+Shift+C copies to the system clipboard and exits
copy mode. Press Enter to open the web link under the copy cursor, or Escape
to return control to the terminal program. Links can be visible URLs or
labeled links emitted by CLI tools.

You can also drag across terminal text with the left mouse button and
press Ctrl+Shift+C to copy it. Click terminal text without modifiers to
clear the selection. Hover over a link to see the link cursor, then use
Ctrl+click to open it.

In **Quick Actions**, search by action name or shortcut, use Up and Down
to select a result, and press Enter to run it. Hover over an action button
to see its keyboard shortcut. Press Ctrl+Shift+/ or select **Keyboard
Shortcuts** in Quick Actions to search by action name or key chord.

Open Settings with Ctrl+Alt+S, then select **Interface** with Alt+2.
Open the Theme dropdown with Space, then choose **Light**, **Dark**, or
**Follow System** with Enter. The preview updates the interface and
terminal palettes, including any project tint. Once the dropdown closes,
press Enter to save or Escape to restore the saved theme.
Follow System is the default and updates when the desktop theme changes.

### Agent session panes

The bottom of each Claude Code or Codex terminal has **Session Stream** and
**Shell** tabs. Session Stream follows the session's local log. The shell
starts in the folder where the agent session began. Use the agent's existing
Projects sidebar entry to reach both panes.

Select a tab to show its pane. Select it again to hide it. Each agent
session can show one auxiliary pane at a time. The shell keeps running
while hidden, and its tab shows **Shell · running**. Type `exit` in the
shell to end it.

Drag the divider to resize. For keyboard resizing, press Ctrl+Alt+Shift+J,
then Left/Right for a side-by-side split or Up/Down for a stacked split.
Enter or Escape returns to the agent. Use **Switch split** or
Alt+Shift+backslash to change the split direction.
Use Alt+Left/Right to focus side-by-side panes or Alt+Up/Down to focus
stacked panes. Ctrl+Alt+K/J switches terminals in sidebar order.

Keybred restores the pane selection, split direction and size, and
auxiliary focus on restart. Keybred starts a fresh shell in its saved
working directory on Linux when available and uses the agent's starting
directory otherwise. An open Session Stream reloads from the session log.
Hidden panes stay hidden.

### Session Stream

Session Stream scrolls to new messages by default. Scroll or select a
block to pause automatic scrolling while messages keep arriving.
Ctrl+Shift+L toggles following while the active agent's Stream is visible.
The toolbar button shows **Pause** while following and **Follow** while paused. Resuming
clears the selection. The pane starts with the latest 200 blocks. Click
**Load older** or press Shift+Page Up to pause following and reveal up
to 200 earlier blocks without moving your reading position. Resuming
**Follow** returns to the latest 200. Transcript balloons show recorded
timestamps at the bottom in local time. Messages from today show the
time alone. Other days show the date and time. Consecutive balloons
recorded in the same whole second share one visible timestamp. User
messages, agent replies, and tool activity use distinct backgrounds in
both themes.

Use Up and Down to select a block, Shift+Up or Shift+Down to extend,
and Ctrl+A to select the whole transcript. Ctrl+Shift+C copies the
selected blocks. The accent border marks those blocks, and the lighter
background highlights the containing balloon. Ctrl+Shift+M copies
whole messages that intersect the selection, including speaker names.
Both copy plain text with labels for images. Escape or Tab returns to
the terminal.

Click **Copy** on a code block, or select the block with Up or Down and
press Enter. This copies only that block's code, including its indentation.

Click a Markdown link to open it in your browser. From the keyboard,
select the block, choose a link with Left or Right, and press Enter.

For a Codex voice request, click **Voice transcript** or select it and
press Enter to see the conversation supplied with the prompt. The
transcript includes the final question when Codex recorded it there.
Copying includes these speaker turns while the transcript is expanded.

Tool calls and subagent invocations appear as collapsed activity rows.
Select one and press Enter, or click it, to see its details. The collapsed
command card shows the command or a label such as **Keybred Stop hook**.
A tool batch lists its tool names. The footer shows status on the left
and timing on the right.
Expanding a tool batch pairs each call's input and output where the log
records their order. Output that can't be paired stays with the batch.
Consecutive checks that wait for the same task share a card and total wait
time. Expand it to see each check.
In Codex, a command card collects output and the final exit status from
later checks. Each poll asks for output or completion of the same run.
Keybred recognizes some JavaScript helpers saved earlier in the log.
Expand a linked card to see the original command, session ID, calls and
wait times for the last 16 polls.
A timed command shows the shell's total duration in the footer when
available. Otherwise the footer shows the original call's wall time.
The expanded entry shows input sent and failed checks. A check appears
separately as
**Terminal interaction** when Keybred can't link it to a command.

Claude Code Edit cards show the project-relative path when available and
a diff. Bash cards show the command description when recorded and the
command itself.

Expand an activity to read its formatted details. Copy includes the
displayed details while the row is expanded. Long details are shown as
previews.

The activity comes from the current session's log.
Agent messages and activity appear in left-aligned bubbles. Your messages
appear in right-aligned bubbles. Activity backgrounds distinguish run
commands, tool batches, terminal interactions, and edits. Selecting a
balloon lightens its background. Recorded wall time appears in the footer
before the timestamp, separated by `|` when both are shown.

The pane shows messages as the agent writes them to disk. It renders
Markdown and embedded PNG, JPEG, and WebP images, including attachments
and images returned by tools. Animated WebP images show their first frame.
Tool images appear on the activity card, even with its details collapsed.
On Unix, Keybred opens regular files beneath the terminal's launch
folder using relative or absolute paths and rejects symlinks below
that folder. URL references, unsupported or oversized images, and older
images beyond the cache limit stay as labels.

Click an inline image to open its viewer, or select its row and press I.
Use the mouse wheel or + and − to zoom. Drag or use the arrow keys to pan.
Press 0 to fit the image and Escape to return to Session Stream. Page Up
and Page Down switch between the rendered images in the same row.

### Navigating the workspace

The **Projects** sidebar lists projects with open terminals first, then
saved projects with no open terminals. Collapse a project to hide its
terminal rows. The project still shows when an agent needs input. Select a
project in **Saved projects** to open its launcher. This section includes
local folders saved in Keybred and projects discovered from Bombyx
configuration. Bombyx projects have a remote icon and the host in
parentheses, such as **jutro (frosti)**. Terminals on different hosts
have separate groups, even if their projects share a name. Agent terminals
show the session title when available, with their provider icon. Other rows
show the launch folder for local terminals and the program for remote ones.

Press **Ctrl+Alt+L** to navigate Projects. Use Up and Down to move between
rows, and Tab or Shift+Tab to reach every control, including toolbar
buttons, terminal actions, project removal, and the resize handle.
Press Enter or Space to activate the outlined control, or Escape to
return to the terminal. Press **Ctrl+Alt+Shift+L** to go straight to the resize
handle, then use Left and Right. You can also drag the sidebar's right
edge. Keybred remembers the width when it reopens.

Press **Ctrl+Alt+K** or **Ctrl+Alt+J** to switch terminals in
sidebar order from the workspace. These shortcuts skip collapsed project
rows and stop at either end of the list. They also work with the sidebar
hidden.

The **−** control beside a local project opens a removal confirmation.
Cancel is selected first. Press Tab or Right to select **Remove**, then
Enter to confirm. Escape cancels the dialog.
Removing a project preserves its files and Git worktrees. Its running
terminals move to **No local project**.

In Keybred's in-app dialogs, use **Maximize** or **Restore** in the header,
or press Ctrl+Alt+M. Drag the bottom-right **Resize** handle or use
Alt+Arrow keys to adjust the size. Tab to the handle and use plain arrows
in dialogs with a keyboard-focusable resize handle.

**Recent terminals** opens on **Open**, even for terminals hidden in the
workspace layout. Type to filter by project, directory, provider, or
terminal label. Use Up and Down to select, Enter to switch, or Ctrl+Enter
to place the selected live terminal in a pane. Tab and Shift+Tab switch
between **Open** and **History**. Use Alt+Arrow keys to resize. History
keeps up to 50 closed terminals and can reopen their
folders or resume saved conversations.

Press Ctrl+Comma to switch directly to the previously focused open
terminal. It brings a hidden terminal into view and skips closed entries.

Use the sidebar’s **⋯** menu to show a running terminal to the right of or
below the focused pane, or to replace that pane. You can also drag a live
terminal from the sidebar onto the right or bottom edge of another pane.
**Layout** arranges visible panes as a main pane with a stack, a grid, or
the active pane only. The tinted header identifies the active terminal
and its attached Session Stream or Shell, when visible. In a split, the
lighter pane has keyboard focus. During keyboard resizing, the divider
has focus.

Open **Recent agent sessions** with Ctrl+Shift+S. It reads local Codex
and Claude Code history and
lists up to 200 sessions, newest activity first. Use the arrow keys and
Enter to resume the selected conversation or switch to its existing tab.
Keybred uses the closest saved project folder above the session’s working
directory, including the directory itself. It can also recognize a shared
project folder from linked Git worktrees. If neither applies, Keybred
creates a project at the working directory. The profile’s session catalog
cache stores file metadata, session IDs, titles, folders and activity
times. Keybred refreshes it when you open the picker.

Open the new-tab project picker with Ctrl+Shift+O. Tab and Shift+Tab move
between its form controls and **Resize** handle. A border marks keyboard
focus. Use the arrow keys within a list and Enter to activate the focused
choice or button. Press Ctrl+Alt+M to maximize or restore the picker.
Focus **Resize** and use Left or Right to change the width and Up or Down
to change the height. You can also drag the **Resize** handle with the
mouse.

Type in the project picker to search saved folders by name or path and
Bombyx projects by name or host. In a compact list, `client-a/api` is a
local folder and `api · dev` is a Bombyx project on host `dev`. Hover over
a row for its full details.

Use Up and Down to select a result, then press Enter. Choose **Shell**,
**Codex**, or **Claude Code** with Up and Down. Type a relative subfolder
or use **Browse…** (Ctrl+O) to pick a folder within the project. Press
Enter to start the selected program in the tab.

From a Claude Code or Codex terminal, press Ctrl+Shift+T to start another
session with the same agent and project. When multiple worktrees are
available, type in **Search worktrees**, then use Down and Up to choose
a result and press Enter. Otherwise the
new session starts in the active agent's starting folder. In a shell
terminal, Ctrl+Shift+T goes to the running program.

For a project folder containing linked Git worktrees, Keybred lists their
folders and branch names automatically. Tab to **Search worktrees** to
filter by branch or directory. Use the arrow keys or click a worktree to
choose the starting folder. Keybred waits for discovery
before opening the default folder. It selects the primary checkout when
it is inside the project and uses the project root when no worktrees are
found. You can type or browse to any subfolder while discovery runs.

After an agent CLI update, press Ctrl+Alt+Shift+E or select **Restart
agent** in Quick Actions. Keybred stops the current agent process and
clears its terminal scrollback. The agent starts again in the same pane
and starting folder, resuming the conversation when its session ID is
available. If the ID is unavailable, it starts a fresh conversation.

The picker header keeps **Add project…** and **Launch directory** available
while you search. From the search box, press Shift+Tab once for **Launch
directory** or twice for **Add project…**, then press Enter. In a tight
layout, the plus opens **Add project…** and the terminal icon opens
**Launch directory**. Hover over either icon to see its label.

**Add project…** accepts a typed or pasted folder path. You can also use
**Browse…** (Ctrl+O) to select the root. Saving the project opens the
same launcher. Keybred saves the roots in `projects.json` alongside
`terminal.conf`. Choose **Launch directory** to open a shell in the
original directory without saving a project. Hover over the button to see
the path.

Agent launchers find `codex` and `claude` on the terminal's resolved PATH.
When installed, mise and direnv supply the environment for the terminal's
starting folder. Keybred applies mise first and then direnv. A local
Python virtual environment can supply PATH when no tool activated one.
If direnv blocks the configuration, Keybred stops the launch and shows
the file. Choose **Open shell**, review the file, run `direnv allow`,
then reopen the agent terminal. For mise trust errors, review the project
configuration and use mise's normal approval workflow before retrying.

The sidebar shows the provider icon before each agent
terminal's name.
Keybred restores Codex and Claude Code tabs in their saved folders using each
tab's own conversation ID, even when several tabs share a folder. The agent
keeps the conversation history. Keybred saves the agent type and ID with the
workspace. If the agent cannot restart, Keybred opens a shell, shows the
error, and retains the saved conversation.

Keybred reads the conversation ID from Codex's terminal title using a
per-command title setting. Keybred assigns new Claude Code tabs an ID at
launch and uses its session hook to track conversation changes. When
restoring a saved workspace, an agent tab without a session ID opens the
agent's resume picker. In Codex that picker includes conversations from
other folders. Tabs saved by older
versions without agent information reopen as shells.

When the local Codex app server is available, Keybred opens new and
resumed Codex tabs on that server. A **Codex standalone** banner means
ChatGPT Remote can read saved messages but cannot reply to that tab.
On the terminal host, check the daemon with
`codex app-server daemon version`. If it is stopped, run
`codex app-server daemon start`.
Once the server is available, click **Reconnect** or press
**Ctrl+Shift+B**. You can also find **Reconnect active terminal**
in Quick Actions. Keybred restarts the tab on the shared server using
its saved conversation ID. Keybred checks the shared server before stopping
the current terminal. If that check fails or the conversation ID is missing,
the current terminal keeps running.

The sidebar shows a rotating dotted spinner for **Working**, a circled check for
**Response ready**, and a circled question mark for **Needs input**. Hover over the
provider icon to see its name and current status. **Response ready** marks
a finished turn in a terminal you haven't visited. **Needs input** marks
a reported permission request or interactive question. Visiting a terminal
clears its response badge and leaves outstanding prompts visible.
Press Ctrl+Shift+K to visit agents with either badge, oldest readiness
first. It includes collapsed projects and skips the active terminal.
Repeated presses visit each pending agent once before starting another pass.

Codex reports activity through its terminal protocol. Claude Code uses
hooks configured for terminals launched from the project picker. Your
agent version and hook settings determine which prompts are reported.

Keybred assigns new projects an unused color from a palette of 24. The
color follows the project across restarts and marks its sidebar group,
picker entry and terminal. **Project appearance** lets you change the color
and optionally override the global font family, size and line height.
Open it from **Terminal settings** or with Ctrl+Alt+Shift+S in a project
tab. Saving applies the project appearance to every open tab for that
project. Select **Inherit global settings** to remove a font override.
Click **Project color**, **Font settings**, or **Font** to open its
dropdown. With the keyboard, use Tab to focus the field, Space to open
the list, and the arrow keys and Enter to choose an option.

The project theme tints the terminal's default background and uses the
project color for its cursor. Text painted on that background is kept
at a 4.5:1 contrast ratio where applicable, including colors sent by
terminal applications. Application-specified backgrounds and intentional
foreground/background matches remain as supplied.

X11, Windows and macOS request native window decorations. Wayland uses an
application titlebar with minimize, maximize/restore and close buttons;
drag its titlebar to move, double-click to maximize and drag its outer
six-pixel border or corners to resize. Native interaction of these new
controls still needs verification.

History shortcuts are forwarded in alternate-screen applications.
The host leaves ordinary Ctrl+C, Ctrl+D, Ctrl+V and Tab available to the
shell or TUI, along with Ctrl+Tab and Ctrl+Shift+Tab. Use the operating
system’s window-management keys to close or switch the window. Mouse reporting and advanced keyboard protocols still need
compatibility work.

**Settings** has **Appearance** and **Interface** in the left sidebar.
Choose a group there or press Alt+1 for Appearance or Alt+2 for Interface.
Interface sets the font and text size for the app interface, including
the title bar, status bar, dialogs, and transcript labels. The default
interface size is 16 px.

Appearance lists installed fixed-width terminal font families. The default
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
Lower values bring the rows closer together. At tight settings, accents
and descenders can extend into adjacent rows. Settings shows the effective
row height in pixels. Previously saved pixel spacing is converted using
the loaded font and size.

The status bar shows the active terminal’s Git branch and counts of
staged, modified, untracked, and deleted items. A file can appear in
multiple counts, and Git can group an untracked directory into one item.
Added and removed line counts combine staged and unstaged diffs.
The ↑ and ↓ counts show how many commits the branch is ahead of or
behind its configured upstream. **↑↓ Synced** means both counts are zero.
The comparison uses local Git data, which updates when you fetch. The
bar indicates when the upstream is unconfigured or unavailable.
When you switch to an open terminal with a cached Git sample, the bar
shows that sample while it refreshes in the background. A terminal needs
its first sample before the bar can show its Git status.
Hover over the branch label to see its full name, or click it to copy
the name. From the keyboard, open Quick Actions with Ctrl+Shift+A and
choose **Copy full Git branch name**.

The status bar shows separate counts for open Claude Code and Codex
terminals next to their provider icons. Hidden agent terminals count
toward these numbers. It shows system-wide CPU and RAM usage and the
percentage used on the filesystem containing the terminal’s directory.
On Linux it follows the terminal process’s working directory. On Windows
and macOS it uses the directory where the tab started.

For the active Codex terminal, the bar shows the last recorded model and
reasoning effort, context usage, and account quotas when available. Reset
times show the local weekday, date, and time. Keybred reads these fields
from the session's local log.
For Claude Code, Keybred can read the last reported model from the
conversation. To show context and quota too, pipe Claude's status-line
data through Keybred before your existing status-line command. In
Claude Code's settings JSON, prepend the helper to `statusLine.command`.
For example, for an existing `~/.claude/statusline.sh` command:

```json
{
  "statusLine": {
    "type": "command",
    "command": "keybred --capture-agent-status | ~/.claude/statusline.sh"
  }
}
```

Use the full path to your Keybred executable if it is outside Claude's
PATH. The helper forwards the status-line input and stores the metrics
for the agent tab that received them. Outside Keybred it forwards the
input as usual. A dash means no value was available. Quota values
reflect the last report and expire when their reset time passes.

## Development and evidence

### Bombyx project VMs

Use **Open Project** (Ctrl+Shift+O) to find Bombyx projects. The picker reads
your Bombyx configuration and shows each project's host and VM state.
Install and sign in to the agent CLI inside the guest before using it.
Choose Shell, Claude Code, or Codex to run it in the guest checkout.
For stopped or uncreated VMs, select **Start & Open**. Enter any vault
password at Bombyx's prompt in the terminal.

On restart, Keybred reconnects tabs for running VMs. Use **Reconnect
active terminal** (Ctrl+Shift+B) for disconnected tabs and confirm
**Start & Open** if needed. Agent tabs with a saved conversation ID
try to resume inside the guest. If resume fails or Keybred has no ID,
you get a guest shell. Closing a tab leaves the VM running.

Use a Bombyx executable on PATH that supports `list --tsv`,
`list --tsv --offline`, and `shell --program`. The sidebar discovers
projects with the offline list. Remote transcripts and notifications are tracked
in [issue #4](https://github.com/breki/keybred/issues/4).

### Daily use on Linux

Install or update the dedicated build with the script below. Start it with
`keybred-daily`, or use `~/.local/bin/keybred-daily` if that directory is
outside your PATH. The installer also adds **Keybred Daily** and its icon
to the desktop app menu. The launcher returns immediately, and the app stays
open after you exit the shell. **Keybred Daily** starts with a fresh
workspace on first launch and restores it on subsequent launches. It saves
its workspace, recent terminals, projects, and preferences under the
separate `keybred-daily` config directory.

```bash
scripts/update-daily.sh
```

Run the script again when you want to update Daily. Installation changes
the build used on the next launch. It leaves the running window and its
terminals in place. Daily keeps earlier installed builds so their agent
hooks can continue using the same executable until those windows close.

Run the development instance with `cargo run -p keybred`. See README.md for Linux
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

GPUI 0.3.0 uses the separate `gpui_platform` crate to start the native
backend on Linux and Windows. The upgrade removes `proc-macro-error2`
from the build. It requires Rust 1.100 or newer. The maintainer approved
a local cooldown override to verify this upgrade before 23 December 2026.
The December 28 security update moved the compatible `zbus` dependency
to 6.9.0. GPUI still uses 5.19.0 for Linux accessibility and portals.
A local D-Bus peer can interrupt those connections. Keybred's audit
exception for [RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724.html)
expires after January 11, 2027 UTC. Both `cargo xtask audit` and
`cargo xtask validate` enforce the deadline and locked versions.
Remove the entry from `.cargo/audit.toml` when the dependency changes
and run `cargo xtask audit` again.

For GPUI 0.2.2, preflight pinned fresh transitive dependencies to aged versions.
pin-project-lite 0.2.19 is retained for its upstream soundness fixes;
compatible predecessors were yanked. It clears the cooldown on 16 December.
The existing serde_json security exception clears on 21 December.

For GPUI 0.2.2, `.dep-age-allow` recorded workarounds for already-aged
suffixed versions that the checker could not assess. The GPUI 0.3.0
validation checked every changed version. See **Supply-chain hygiene** in
[CLAUDE.md](../CLAUDE.md#supply-chain-hygiene) for the current waiver process.

The GPUI 0.2.2 lockfile audit found no known vulnerabilities and warnings for
unmaintained transitive libraries: async-std, instant, paste, pin-utils,
proc-macro-error2, rustls-pemfile, rustybuzz (two versions), ttf-parser
(three versions), zbus_names, zvariant and zvariant_derive. Reassess the
dependency tree when upgrading GPUI.

The licence gate includes BSD, ISC, Zlib, CC0 and LLVM
exception terms. MPL-2.0 exceptions are scoped to cbindgen, dwrote and
option-ext. The public Linux and Windows ZIP archives include the
application licence and generated third-party notices.
