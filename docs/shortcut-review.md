# Keybred keyboard shortcut decisions

Decisions for [issue #7](https://github.com/breki/keybred/issues/7). See
the [shortcut reference](keyboard-shortcuts.md) for the application keymap.

- Workspace terminal navigation follows the sidebar with Ctrl+Alt+K/J.
  GNOME on the development machine reserves Ctrl+Alt+Up/Down for workspace
  navigation. Remove the opening-order actions and release Ctrl+Tab and
  Ctrl+Shift+Tab to programs running in terminals.
- Ctrl+Shift+O opens a project. Ctrl+O browses inside the folder steps and
  remains available to terminal programs, including Bash and Claude Code.
- Ctrl+Shift+H opens Shell, Ctrl+Shift+I toggles Session Stream, and
  Ctrl+Shift+L pauses or resumes following. Resize the auxiliary split
  with Ctrl+Alt+Shift+J and arrows. Rotate with Alt+Shift+backslash.
  Ctrl+Shift+arrows shifts focus between panes according to direction.
- Ctrl+Shift+K visits older pending agents before newer ones. Unanswered
  prompts stay pending, and a pass visits each one once before wrapping.
- Ctrl+Shift+B reconnects the active terminal. Keybred uses the appropriate
  Codex or Bombyx path. The Layout menu and Quick Actions open the
  workspace layout presets.
- Ctrl+Shift+/ opens the searchable Keyboard Shortcuts dialog, which also
  appears under Quick Actions and the Projects toolbar’s `?` button.
  Expose the shortcut and its context using the same binding as dispatch
  wherever practical.
- In Recent Terminals, Tab and Shift+Tab switch Open and History and
  Ctrl+Enter places a live terminal. Alt+Arrow resizes dialogs, including
  Recent Terminals. Other resizable dialogs also have a keyboard focus
  stop for Resize. Keep arrow navigation in copy mode, Session Stream,
  the image viewer, and the focused sidebar.
