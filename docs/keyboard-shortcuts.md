# Keyboard shortcut reference

When adding a Keybred action that has an equivalent in PyCharm, check the
reference keymap for the familiar binding. Assign it deliberately and
document any difference. Keybred commands need to coexist with the shell
and interactive programs, so an IDE binding is a reference for equivalent
actions and does not reserve unrelated terminal keys.

Choose shortcuts that are comfortable for ten-finger touch typing.
Prefer chords users can press without looking at the keyboard or
moving their hands far from the home row. The [shortcut review][review]
records the decisions for issue #7.

[review]: shortcut-review.md

| Keybred action | Shortcut | PyCharm action |
|---|---|---|
| Quick Actions | Ctrl+Shift+A | GotoAction |
| Keyboard Shortcuts | Ctrl+Shift+/ | |
| Open terminal settings | Ctrl+Alt+S | ShowSettings |
| Toggle larger text in the focused terminal or shell | Ctrl+Alt+Z | |
| Open project appearance | Ctrl+Alt+Shift+S | ShowProjectStructureSettings |
| Toggle the agent session shell | Ctrl+Shift+H | ActivateTerminalToolWindow |
| Toggle Session Stream | Ctrl+Shift+I | |
| Pause or resume Session Stream | Ctrl+Shift+L | |
| Move focus between side-by-side panes in the active terminal | Alt+Left/Right | |
| Move focus between stacked panes in the active terminal | Alt+Up/Down | |
| Focus the auxiliary split divider | Ctrl+Alt+Shift+J | |
| Switch auxiliary split direction | Alt+Shift+backslash | |
| Open the new-tab project picker | Ctrl+Shift+O | OpenFile |
| Browse for a folder inside the project picker | Ctrl+O | |
| Start a new session with the active agent and project | Ctrl+Shift+T | |
| Restart the active agent | Ctrl+Alt+Shift+E | |
| Reconnect a standalone Codex or disconnected Bombyx terminal | Ctrl+Shift+B | |
| Previous terminal in sidebar order | Ctrl+Alt+K | |
| Next terminal in sidebar order | Ctrl+Alt+J | |
| Switch to previous open terminal | Ctrl+, | |
| Next agent needing attention, oldest first | Ctrl+Shift+K | |
| Open Recent Terminals | Ctrl+Alt+, | |
| Open Recent Agent Sessions | Ctrl+Shift+S | |
| Focus Projects | Ctrl+Alt+L | |
| Focus the Projects resize handle | Ctrl+Alt+Shift+L | |
| Close terminal tab | Ctrl+Shift+W | CloseActiveTab |
| Confirm quitting Keybred | Ctrl+Shift+Q | |

Ctrl+, switches directly, and Ctrl+Alt+, opens the searchable list. Use
Tab or Shift+Tab there to switch between Open and History, or Ctrl+Enter
to place a live terminal. Ctrl+Tab and Ctrl+Shift+Tab are available to
programs running in Keybred terminals.

The [PyCharm keymap snapshot](reference/pycharm-keymap.tsv) records the
active Linux scheme, **Visual Studio copy**, and the two layers it
inherits from: **Visual Studio** and **$default**. Search the first
column by action ID. Read the most specific layer that lists the action:
Visual Studio copy first, then Visual Studio, then $default. Multiple
rows in the same layer are alternatives. A row with `-` for the first
keystroke has no keyboard binding in that layer. The last column records
the second keystroke when a binding is a chord.

For example, the custom layer binds RecentFiles to Ctrl+E and Ctrl+comma
and ToggleFullScreen to Shift+Alt+P. These are references for future
actions, with the actual Keybred assignments still open.

The snapshot covers keyboard entries in the three keymap definitions.
Plugins can also register actions at runtime. Update the snapshot when
the chosen reference keymap changes.
