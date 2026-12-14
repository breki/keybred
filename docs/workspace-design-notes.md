# Workspace, layout and session history ideas

These are design notes for later Keybred work. Layouts are manually
controlled, and their exact defaults and shortcuts are still open.

## What this should make easier

Over days or weeks, projects accumulate tabs and splits. It becomes hard
to see which terminals are still open, find a particular shell or agent,
and rearrange several panes with the mouse. Even within one project,
the useful layout changes as work shifts between writing, watching tests,
and following several agents.

Keep familiar tabs and splits available. Let the user change what they
see without stopping a running terminal or rebuilding the layout.

## Temporary views and keyboard resizing

- **Focus** gives the active terminal the entire content area. Toggling it
  off restores the previous arrangement and pane sizes.
- **Compare** places two existing terminals side by side, including
  terminals from different tabs or projects. Try 50/50 and 70/30 presets
  so the user can give one more room with a single shortcut. Exiting
  Compare restores the original arrangement.
- **Overview** starts as a searchable list across projects. Optional
  previews could make similar terminals easier to tell apart. The user
  can select one terminal to focus or two to compare.
- **Resize mode** lets the user move a split divider with arrow keys.
  A shortcut enters the mode and Escape returns to terminal input.

For example, focus the Claude terminal while writing a prompt, then
compare it with a Bash terminal running tests. Each view shows the same
running terminal, and drafts and processes stay with their sessions.

Pane focus and font size can be separate controls. The related
[larger-text toggle](https://github.com/breki/keybred/issues/2) would
keep Claude or Codex in charge of the draft, completions and pickers.

## Global switcher

One shortcut opens the switcher regardless of the current tab or project.
Show one row per open terminal with its project, terminal label, working
directory or worktree, and when it was last used. A recent-first view
supports jumping back to ongoing work. Grouping by project supports
scanning everything that is open. Search and selection work by keyboard.

Open the switcher on **Open** by default. Offer a separate **History**
view one keystroke away:

| View | What it contains | Default action |
|---|---|---|
| Open | Live terminals, including terminals hidden from the layout | Switch to the same running terminal |
| History | Past terminal runs and agent conversations | Open a fresh shell in the same folder, or resume a supported conversation |

**Hide** removes a terminal from the current layout. It stays live and
findable in Open. **End session** stops the terminal run and leaves a
history entry if history is enabled. Switching layouts does not end a
session. A reboot ends ordinary local processes even if their entries
and layouts can be restored.

## Project, conversation, terminal and pane

- A **project** says where work belongs. A worktree or directory can
  identify the checkout used for a particular task.
- An **agent conversation** says what you were working on. A provider
  conversation can span several terminal runs or restarts.
- A **terminal run** is a live shell or agent process, or the record of
  one that has ended.
- A **pane** is a place in a layout where a live terminal is shown.

For example, a Monday Claude conversation and its Tuesday resumption
after a reboot should appear as one conversation in History. If it is
already open, jump to the live terminal. If it is closed, offer
**Resume conversation** when the provider supports it. A past Bash
entry can offer **Open in same folder** to start a new shell. It cannot
restore the old process.

## Questions to explore

- Start with Focus and Compare for layout experiments and a keyboard
  switcher for discovery. See how often manual resize and live previews
  are still needed.
- Decide what History retains: metadata, saved terminal output, and any
  provider history Keybred can discover. Define retention and how to
  distinguish imported history from sessions opened in Keybred.
- Verify how to recognize the same agent conversation across runs and
  whether resuming it preserves the provider features people rely on.
- Decide which layouts and metadata to restore. Keep persistence after
  closing the application separate from hiding a terminal within it.
