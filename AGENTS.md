# Codex project instructions

When you ask the user a question, stop and wait for their answer.
Do not choose an option, infer consent from silence, or use a timeout
to proceed. Do not continue work that depends on the answer.

Read `CLAUDE.md` in full before working in this repository. It is the
shared source for architecture, coding standards, TDD, quality gates,
dependency cooldown, commits, releases, and collaboration conventions.
Read it separately from this file: it exceeds Codex's default project
instruction size limit. Follow its project rules with the Codex mappings
below; system, developer, and explicit user instructions take precedence.

## Keybred context

Read `docs/product-brief.md` before implementation. Consult
`docs/research.md` for candidate libraries and source links. Keep the agreed
one-pane proof of concept separate from later workspace/agent features.
The prototype uses GPUI and Alacritty. Preserve the ordinary agent CLI/TUI
and keyboard-only operation.

The shared workflow entry points load their procedures from the pinned
`.rustbase/` checkout. Run them in the Keybred worktree. Keybred's
review timing is selected in `.rustbase-review`. See the setup instructions
in `docs/ai-agents/codex.md`.

## Shared Rustbase instructions

Read `.rustbase/docs/ai-agents/shared-canon.md` and
`.rustbase/docs/ai-agents/shared-codex.md` from the pinned checkout.
Follow Keybred's local decisions in `CLAUDE.md`.

Keybred overrides the version confirmation in step 3 of the shared
release procedure. Use the requested bump when given. Otherwise use
the result of `cargo -q xtask changelog infer-bump` without asking.

## Validation

After pushing to Keybred, check every GitHub Actions run for the pushed
commit, including release runs and retries. Read job annotations and
warning lines in the logs even when a job succeeds. Report distinct
warnings, their impact and any fixes alongside the run results.
For each run, list jobs across attempts with
`gh api --paginate 'repos/breki/keybred/actions/runs/RUN_ID/jobs?filter=all'`.
For each job, read its annotations with
`gh api --paginate repos/breki/keybred/check-runs/JOB_ID/annotations`.

`.codex/hooks.json` runs the pinned Rustbase Stop hook and adapts
its output to the Codex JSON protocol.
Both run fmt-check, clippy, rustdoc, and tests for changed Rust files.
The hook is a fast subset; full validation remains `cargo xtask validate`.
If the client cannot run hooks, run the fast subset explicitly after Rust
changes. See `docs/ai-agents/codex.md` for setup and verification.

Make shared workflow changes in Rustbase. Update local discovery
files when changing which workflows Keybred exposes.
