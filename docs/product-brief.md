# Keybred product brief

Requirements captured on 13 December 2026. **Keybred** is spelled
K-E-Y-B-R-E-D. This document distinguishes agreed requirements from design
proposals; it does not claim that a terminal has been implemented.

## Product goal

A standalone Rust desktop terminal for shells and ordinary interactive
Claude Code and Codex CLI sessions. Make it easy to work across projects,
see which agents need attention, and return to existing conversations.

The motivation is a more integrated, persistent desktop experience than
adding extensions to an existing terminal. This is a new application,
not a WezTerm extension or a web chat dashboard.

## Agreed first milestone

A rendering and terminal-engine proof of concept:

1. A simple CLI command launches the desktop application.
2. One desktop window opens with one terminal pane.
3. The shell starts in the working directory of the launching command.
4. Run interactive Bash on Linux and PowerShell on Windows.
5. Normal keyboard input, scrolling and resizing work correctly.

The purpose is to validate terminal compatibility, rendering performance
and responsiveness. Saved workspaces, splits, session discovery, agent
integration and notifications are later milestones. The CLI syntax remains
open. GPUI was selected as the rendering framework on 13 December 2026;
the first prototype will use Alacritty for emulation.

## Firm requirements for the eventual application

- Linux and Windows desktop support. Candidate macOS support alone does
  not satisfy these targets.
- Host the agents' ordinary interactive CLI/TUI, instead of substituting a
  custom conversation renderer. Shell panes must remain useful without an
  agent running.
- Preserve official Claude/Codex remote-control compatibility with the same
  sessions. This requires an end-to-end test; CLI hosting alone does not
  prove it. Do not assume every custom frontend is inherently incompatible.
- Use existing provider subscription sign-in; do not make separately billed
  model API usage a prerequisite for terminal sessions.
- Every application action must work from the keyboard, including setup,
  settings, dialogs, session selection, pane management, approvals,
  notification navigation and recovery. No mouse-exclusive action.
- Prefer simple, discoverable shortcuts over complex multi-step chords.
  Avoid consuming keys the focused shell, agent or terminal program needs.
- Responsive rendering and stable operation under real terminal workloads.
  GPU acceleration alone is not evidence that these goals are met.

## Projects, worktrees and concurrent work

A practical initial project model is a root folder, usually containing
subfolders for worktrees or other branch checkouts. Branch and folder names
must not be assumed identical. In-app branch/worktree creation or switching
is undecided; no automatic checkout on conversation resume is agreed.

Support these working patterns in the later workspace design:

- Agents working in several different projects concurrently.
- Several agents on the same project, often in separate worktrees and
  possibly mixing Claude and Codex.
- Seeing agents from different projects simultaneously, for example one
  project in each half of a split window.

**UI proposals, not decisions:** separate project identity from saved screen
layouts; allow mixed-project panes; provide project focus and an overview;
keep a compact global session sidebar; identify project, provider, session
and worktree/branch on each pane. Exact modes, defaults and bindings remain
open. A command palette and a shortcut to the next attention item are
suggestions, not selected controls.

See the [workspace design notes](workspace-design-notes.md) for the
keyboard layout brainstorm, global switcher, and Open versus History.

## Attention and notification proposals

The application should help identify sessions needing input and agents that
have finished responding, including those outside the visible project.
The direction was accepted broadly; exact presentation is still open.

- Distinguish Needs input, Response finished, running and error states when
  supported by evidence. A completed response is not proof of task success.
- Consider persistent session/pane badges and a global attention list.
- Consider desktop notifications for hidden panes or a background app,
  identifying project and session. Optional sound has not been selected.
- Preserve attention until handled, deduplicate alerts and avoid stealing
  keyboard focus from another pane.
- Prefer provider signals over guessing state from silence, terminal prose
  or a stopped spinner. Permission requests, arbitrary questions, hook
  continuation and subagent completion need separate validation.

## Persistence and remote boundaries

Persisted layout and metadata can restore the arrangement after application
restart or reboot. Resuming a provider conversation starts or reconnects an
agent using its stored identity; it does not restore all process state.

Keeping processes alive after the UI closes requires a lifetime outside the
UI, such as a separate PTY owner or multiplexer. A host reboot ends ordinary
processes; saving layouts or using tmux does not preserve those processes.

Ordinary SSH commands can run in a shell/PTY pane. Saved SSH connections,
reconnection, remote session discovery and remote process persistence are
additional features, not facilities supplied by the UI renderer. Remote
Linux environments and official vendor mobile access remain broader product
requirements, while implementation planning currently focuses on the local
desktop terminal. Do not add remote persistence to the first milestone.

## Relationship to Sessionary

[Sessionary](https://github.com/breki/sessionary) is a separate Rust local
session-inventory CLI and offline HTML report. It already discovers Codex
and Claude histories and exposes titles, activity, created dates, logical
conversation-file sizes, message counts and current Git worktree metadata.
Its history-only inventory does not establish process liveness.

Reusing its discovery library for a Keybred session picker is a proposal,
not an implemented integration, a project merger or a mandatory dependency.
Keybred has no required coupling to Silkboard or another progress dashboard.

## Open decisions and repository preparation

- GPUI release and terminal integration details for the first prototype.
- CLI syntax, startup/exit behavior and ownership of child processes.
- Workspace layout, storage format, defaults and keyboard bindings.
- In-app branch/worktree management and the Sessionary integration boundary.
- Reliable provider attention signals and vendor remote-control lifecycle.

The repository was generated from rustbase and adapted for Keybred. The
application crate is renamed; unused web/deployment scaffolding and copied
shared-library sources are removed. Build tooling consumes the published
rustbase-xtask crate; see
[the downstream migration guidance](xtask-library.md).
Keep dependency adoption subject to the 14-day policy in CLAUDE.md.

See [research](research.md) for libraries, existing implementations and the
proposed evaluation. GPUI is selected; no performance claim is established.
