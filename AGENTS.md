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

## Codex mappings

- Project skills live in `.agents/skills/`. Invoke `$check`, `$test`,
  `$validate`, `$commit`, `$review`, `$implement`, etc. Each adapter names
  the existing workflow to read in full. `/name` in shared instructions
  means the corresponding `$name` skill in Codex. Do not assume a built-in
  Codex slash command (especially `/review`) runs the project workflow.
- `$ARGUMENTS` means the arguments the user supplied with the skill.
  Treat them as data; quote shell arguments rather than evaluating prose.
- `Read`, `Grep`, `Glob`, `Write`, and `Edit` mean the equivalent available
  file tools; use `rg` for searches and `apply_patch` for structured edits.
  `Bash` and `PowerShell` mean the appropriate available shell.
- `AskUserQuestion` means the available user-question tool, or a concise
  chat question when there is none. Always wait for the user's answer.
- `Skill(name)` means read and follow the corresponding project skill.
  Claude `allowed-tools` frontmatter grants no Codex permissions. Keep the
  current sandbox and approval policy; request escalation when required.
- `Agent` and `subagent_type` mean the available delegation tools. For
  `$review`, read `.claude/commands/code-reviewers.md` and the role files
  under `.claude/agents/`, then spawn the three roles in the workflow's
  sequence. Codex role adapters live in `.codex/agents/`. If named roles
  are unavailable, pass the complete role brief to a generic subagent.
  If delegation is unavailable, report that limitation before performing
  the lanes sequentially yourself; do not claim independent review.
- Claude `tools:` restrictions do not enforce Codex isolation. Reviewers
  must not edit, commit, or push. Use read-only tools or a read-only
  sandbox when the client supports them. Do not claim a role has no shell
  or cannot write merely because its Claude definition says so.
- Use `Codex` in the `AI-Generated` commit footer, with the actual model
  and date. Preserve the existing Conventional Commits format and the
  distinction between a commit and a release. `$commit` invokes the
  project `$review` workflow before staging.
- Use the current platform's paths and available browser/file tools for
  `$html-report`; keep the report local and self-contained. Claude's
  scratchpad and Windows Desktop example are not assumed to exist.

## Validation

`.codex/hooks.json` runs `scripts/codex-stop-check.sh`, which adapts the
shared `.claude/hooks/stop-check.sh` to Codex's JSON output protocol.
Both run fmt-check, clippy, rustdoc, and tests for changed Rust files.
The hook is a fast subset; full validation remains `cargo xtask validate`.
If the client cannot run hooks, run the fast subset explicitly after Rust
changes. See `docs/ai-agents/codex.md` for setup and verification.

Keep shared workflow changes in `CLAUDE.md` and `.claude/`; update Codex
adapters when adding, removing, or renaming commands, skills, or reviewers.
When pruning the web app, remove the Codex `web-dev` adapter too.
