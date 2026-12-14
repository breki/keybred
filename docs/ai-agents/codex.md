# Codex setup

Open this repository in Codex, or run `codex` from its root.
`AGENTS.md` tells Codex to read the full shared `CLAUDE.md` and maps
Claude tool names to the tools available in the current client.
There is no model pin or repository override of your approval policy.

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

Every command under `.claude/commands/` and the architecture skill under
`.claude/skills/` have an adapter. Command workflows require explicit
invocation; the architecture skill can also activate
when relevant. The adapters read the original workflow files, including
any referenced procedures, so edits to shared instructions apply to both
agents. Arguments come from the user's invocation.

The `$commit` skill runs the project's snapshot-based review before
staging. Use `$review` to run the same workflow independently. Codex's
built-in `/review` is a separate feature. `$review` uses the `artisan`,
`red-team`, and `fresh-reader` roles under `.codex/agents/`; each reads
its shared `.claude/agents/` brief. The shared procedure determines which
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

The hook invokes `scripts/codex-stop-check.sh` with Bash, finds the
repository root, and calls the existing `.claude/hooks/stop-check.sh`.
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
bash -n scripts/codex-stop-check.sh .claude/hooks/stop-check.sh
```

The hook tests use temporary mock Git and Cargo commands. They verify
the continuation guard, successful JSON output, and blocking at each
failed stage without building the workspace or modifying its index.
They also check that every shared workflow has a Codex adapter.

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
