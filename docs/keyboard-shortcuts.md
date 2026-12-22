# Keyboard shortcut reference

When adding a Keybred action that has an equivalent in PyCharm, check the
reference keymap for the familiar binding. Assign it deliberately and
document any difference. Keybred commands need to coexist with the shell
and interactive programs, so an IDE binding is a reference for equivalent
actions and does not reserve unrelated terminal keys.

Choose shortcuts that are comfortable for ten-finger touch typing.
Prefer chords users can press without looking at the keyboard or
moving their hands far from the home row.

| Keybred action | Shortcut | PyCharm action |
|---|---|---|
| Open terminal settings | Ctrl+Alt+S | ShowSettings |
| Open project appearance | Ctrl+Alt+Shift+S | ShowProjectStructureSettings |
| Toggle the agent session shell | Ctrl+Alt+1 | ActivateTerminalToolWindow |
| Toggle Session Stream | Ctrl+Alt+2 | |
| Pause or resume Session Stream | Ctrl+Shift+F | |
| Move focus between side-by-side panes in the active terminal | Ctrl+Shift+Left/Right | |
| Move focus between stacked panes in the active terminal | Ctrl+Alt+Up/Down | |
| Open the new-tab project picker | Ctrl+O | OpenFile |
| Start a new session with the active agent and project | Ctrl+Shift+T | |
| Restart the active agent | Ctrl+Alt+Shift+E | |
| Reconnect Codex to the shared server | Ctrl+Alt+Shift+R | |
| Reconnect a disconnected Bombyx terminal | Ctrl+Shift+B | |
| Next terminal tab | Ctrl+Tab | NextTab |
| Previous terminal tab | Ctrl+Shift+Tab | PreviousTab |
| Previous terminal in sidebar order | Ctrl+Shift+Up | |
| Next terminal in sidebar order | Ctrl+Shift+Down | |
| Switch to previous open terminal | Ctrl+, | |
| Next agent needing attention | Ctrl+Shift+K | |
| Open Recent Terminals | Ctrl+Alt+, | |
| Close terminal tab | Ctrl+Shift+W | CloseActiveTab |
| Confirm quitting Keybred | Ctrl+Shift+Q | |

Keybred uses its own bindings for these tab actions. Ctrl+, switches
directly, and Ctrl+Alt+, opens the searchable list.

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
