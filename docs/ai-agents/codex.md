# Codex setup

## Pinned Rustbase workflows

After cloning Keybred or updating its Rustbase pin, initialize the
shared checkout:

```bash
git submodule update --init .rustbase
```

Check the checkout with `git submodule status -- .rustbase`. A leading
`-` marks an uninitialized checkout and `+` marks a revision mismatch.
Run the setup command before using shared workflows in either case.

Both clients read the shared canon and applicable command procedures
from that checkout. Keybred selects its review timing in
`.rustbase-review` and keeps desktop verification in `CLAUDE.md`.

After setup, open the repository in Claude Code or Codex. Both read
Keybred's local instructions. `AGENTS.md` also directs Codex to the
shared canon and tool mappings in the pinned checkout.

## Project workflows

Codex discovers the project adapters in `.agents/skills/`. Type `$` to
select one, or use `/skills` in Codex CLI. For example:

```text
$check
$test greeting
$validate --check
$implement <todo-slug>
$review
$commit
```

Both Codex and Claude Code expose the pinned workflows below. Use
`$` in Codex and `/` in Claude Code.

- `handoff` writes a local summary for the next session.
- `docs-audit` reports documentation problems without editing files.
- `backlog-report` combines the local backlog and GitHub issues.
- `template-sync-review` reviews committed changes in both directions.
  From Keybred, use `$template-sync-review --report-only` for the
  HTML report or `$template-sync-review --resume PATH` for a saved
  decision record.
- `rustbase-adopt` previews changes to workflows and crates and waits
  for approval before editing either repository.

Every command under `.claude/commands/` and the architecture skill under
`.claude/skills/` have an adapter. Command workflows require explicit
invocation; the architecture skill can also activate when relevant.
For example, the Codex check adapter reads `.claude/commands/check.md`.
That Keybred entry point leads to `.rustbase/.claude/commands/check.md`,
which contains the procedure both clients follow. Edit reusable procedures
in Rustbase and update Keybred's pin to adopt the changes. Arguments
come from the user's invocation.

The `$commit` skill runs the shared workflow at the review timing
selected in `.rustbase-review`. Use `$review` to review independently.
Codex's built-in `/review` is a separate feature. `$review` uses the `artisan`,
`red-team`, and `fresh-reader` roles under `.codex/agents/`. Each local
entry point under `.claude/agents/` points to its shared brief under
`.rustbase/.claude/agents/`. The shared procedure determines which
stages run and their sequence. These reviewers are read-only by
instruction; Claude's tool allowlists do not enforce Codex isolation.
Clients without named roles can pass the briefs to generic subagents.
Clients without delegation must disclose that limitation and perform the
lanes sequentially without claiming independent review.

When a workflow asks a question, Codex must wait for the user's answer.
The permission grants in Claude frontmatter do not grant Codex access.
Commits use the project's footer with `Codex` as the agent name.

## Validation hook

The repository's `.codex/hooks.json` registers a Stop hook. In a trusted
project, open `/hooks` in Codex CLI to review and trust its definition.
New or changed hook definitions need review before Codex runs them.
This is a Codex requirement; see the [official hook guide][hooks].

The hook checks the pin with `scripts/check-rustbase-pin.sh`. With a
matching checkout it invokes `.rustbase/scripts/codex-stop-check.sh`
against Keybred.
For changed Rust files it runs:

1. `cargo fmt --all -- --check`
2. `cargo xtask clippy`
3. `cargo xtask doc`
4. `cargo xtask test`

A failed stage returns exit code 2 with its diagnostic on stderr;
success returns an empty JSON object for Codex. The continuation guard
skips a second invocation only when `stop_hook_active` is `true`.
These are the same fast checks used by Claude; full validation remains
`cargo xtask validate`. In a client without hooks, run the fast checks
explicitly after Rust changes. Bash and Git must be available, including
on Windows (for example through Git Bash).

## Verify and maintain

Run the offline adapter and hook checks:

```bash
node --test scripts/agent-setup.test.mjs
bash -n scripts/check-rustbase-pin.sh
bash -n .rustbase/scripts/codex-stop-check.sh
bash -n .rustbase/.claude/hooks/stop-check.sh
```

The hook tests use temporary mock Git and Cargo commands. They verify
the continuation guard, successful JSON output, and blocking at each
failed stage without building the workspace or modifying its index.
The pinned tests check installed adapters. Keybred also checks every local
Claude command for a matching Codex adapter with explicit invocation.

Use the prerequisites and quality commands in `README.md` and `CLAUDE.md`
for normal development. After setup, confirm the project skills appear
in a fresh Codex session and review the hook through `/hooks`.

When adding or removing a Claude command or domain skill, update the
matching Codex adapter. When editing a review role, keep its substantive
criteria in the shared role brief. Keep adapters in sync when removing
shared domain skills.
The current `cargo xtask canon-check` scans the Claude canon; the Node
checks above cover adapter parity and hook behavior separately.

The integration follows the official [skills guide][skills] and
[subagent guide][agents].

[skills]: https://learn.chatgpt.com/docs/build-skills
[agents]: https://learn.chatgpt.com/docs/subagents
[hooks]: https://learn.chatgpt.com/docs/hooks
