# Quick Todos

- [x] Generate an application icon for Keybred.
- [x] Use icons for agent statuses such as Working, Response ready, and
  Needs input on terminal tabs.
- [x] Add a status bar with the active terminal’s Git modification status
  when available. Show CPU, RAM, and disk usage on the right.
- [x] Replace the `- Codex` and `- Claude Code` suffixes on terminal tabs
  with the corresponding agent icon before the tab title.
- [x] Add keyboard-first terminal copy with character and whole-line
  selection. See [desktop controls](desktop.md#controls).
- [x] Add Light, Dark, and Follow System themes for the interface and
  terminal, including project color schemes. See
  [desktop controls](desktop.md#controls).
- [x] Add an optional live conversation view for local Claude Code and
  Codex sessions. Render Markdown and images, and support keyboard
  navigation and copying. See [Session Stream](desktop.md#session-stream).
  [Remote SSH support](https://github.com/breki/keybred/issues/4) is tracked
  separately.
- [x] Make URLs in terminal output clickable and open them in the default
  browser. Support both plain-text URLs and links emitted by CLI tools.
- [x] Open a JetBrains-style Quick Actions menu with Ctrl+Shift+A. Search
  for Keybred actions by name and run the selected action with Enter.
- [x] Show the current keyboard shortcut in the tooltip for each visible
  action that has a shortcut.
- [x] Cache each live transcript so closing and reopening it reuses the
  prepared content and picks up entries added since it was closed.
- [x] Initially render only the most recent blocks in a transcript. Offer
  a keyboard-accessible way to load older blocks in batches and keep
  the current reading position.
- [x] Show recorded timestamps in the transcript.
- [x] Format **Run tools** output for reading by highlighting results and
  errors and making raw JSON available on demand. Show the recorded wall
  time as a property of the activity block.
- [x] Let users remove a saved project from Keybred while preserving its
  files and Git worktrees.
- [x] Make every Projects sidebar control reachable and operable by
  keyboard. Include sidebar buttons, project headers, saved projects,
  terminal rows, and their action menus. Show visible keyboard focus
  and provide a shortcut to return focus to the terminal.
- [x] Add consistent icons to Settings and similar app actions. Keep
  their text labels and shortcut tooltips.
- [x] Make the configured app font size consistent across the interface,
  including the title bar, status bar, and transcript labels such as
  **Result received** and **Input**. Use weight and color for emphasis.
- [x] Make the Projects sidebar resizable from the keyboard and by
  dragging its edge with the mouse. Save the chosen width.
- [x] Show session titles in the Projects sidebar when available. Keep
  the provider icon to identify Codex or Claude Code, and use a
  descriptive fallback for untitled sessions and shell terminals.
- [x] Let users select terminal text by dragging with the mouse and copy
  the selection with Ctrl+Shift+C.
- [x] Make the Open Tab dialog resizable by keyboard
  and mouse. Make every field, list, and action reachable and operable
  with the keyboard across project selection and terminal launch.
  Show a visible focus indicator.
- [x] Show Git push status for the active terminal's branch in the
  status bar. Indicate whether it is up to date, ahead, behind, or
  diverged from its upstream, and show when no upstream is configured.
- [x] Display live transcript timestamps in the user's local time zone.
- [x] Show detailed Git status for the active terminal, following
  Kozmotic's status line. Show color-coded counts for staged, modified,
  untracked, and deleted items, plus added and removed lines across
  staged and unstaged changes. Show separate ↑ push and ↓ pull commit
  counts against the configured upstream, using locally known Git data.
- [x] Show separate counts for Claude Code and Codex in the status bar
  using provider icons. Include hidden agent terminals and omit shells.
- [x] Right-align each live transcript timestamp within its block.
- [x] Add an action and keyboard shortcut to switch to the previously
  focused open terminal. Repeating the shortcut toggles between the two
  most recently used terminals.
- [x] Show the link cursor when hovering over a terminal URL. Keep
  Ctrl+click as the gesture that opens it.
- [x] Add simple visual separators between status bar items.
- [x] Add a search field to the worktree picker. Filter by branch name
  or directory as the user types, and keep the results keyboard navigable.
- [x] Cache the last known Git status for each terminal's working directory.
  Show it immediately when switching to an open terminal with a cached
  sample and refresh it in the background.
- [x] Give the Recent Terminals dialog a larger default size. Let users
  resize and maximize Keybred's in-app dialogs, then restore their previous
  size, using either the keyboard or the mouse.
- [x] Show model, context usage, and recorded quota usage and reset
  times for the active agent in Keybred's status bar. Use local Codex
  logs and support an opt-in feed from Claude Code's status line.
  Label unavailable values.
- [x] Use a dotted spinner for Working, a circled check for Response ready,
  and a circled question mark for Needs input.
- [x] Move transcript timestamps to the bottom of each balloon. Show
  local time without a timezone label or offset. Include the date only
  when the message falls on a different local day.
- [x] Show the timestamp once for consecutive transcript messages in
  the same second. Round each recorded timestamp down to a whole second
  before comparing.
- [x] Use different background colors for transcript balloons based on
  message type, with readable text in both themes.
- [x] Add a keyboard-accessible **Restart agent** action for Codex and
  Claude Code terminals. Relaunch the agent in the same terminal and
  working directory, resuming the conversation when possible. This
  should work after a CLI update asks the user to restart.
- [x] Render transcript timestamps in a smaller font than the message
  text while keeping them readable in both themes.
- [x] Move recorded wall time out of the transcript body and into the
  balloon footer, immediately left of the timestamp, separated by `|`.
- [x] Refresh transcript balloon colors. Give Run Tools, Run Command,
  Terminal Interaction, and other activity types distinct backgrounds
  with readable text in light and dark themes.
- [x] Show selected transcript balloons with a lighter background
  while keeping their text readable in light and dark themes.
- [x] Remove raw JSON from transcript balloons. Keep the readable
  summaries and formatted tool output.
- [x] Use Ctrl+, to switch to the previous open terminal and Ctrl+Alt+,
  to open Recent Terminals.
- [x] Move focus between a terminal and its visible auxiliary pane with
  Ctrl+Shift+Left/Right when side by side or Ctrl+Shift+Up/Down when stacked.
- [x] Render images inline in Session Stream, including user
  attachments and images generated by agent tools when available.
- [x] Rename the live transcript view to Session Stream.
- [x] Make the full Git branch name accessible from the status bar when
  the label is truncated, using either the keyboard or the mouse.
