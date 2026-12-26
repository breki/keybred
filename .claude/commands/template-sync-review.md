---
description: Review changes in both directions between Rustbase and a downstream project
argument-hint: "[--report-only | --resume PATH]"
---

Read `.rustbase/.claude/commands/template-sync-review.md` in full. Follow that
procedure in the Keybred worktree, using Keybred's project settings
and the arguments supplied to this command.

From Keybred, invoke `/template-sync-review --report-only` for the
HTML report. For a review through the pin, run the history command
in `.rustbase` with Keybred as its downstream.

```bash
cargo -q xtask sync-review .. --name keybred
```

For a newer revision, run the helper in a trusted Rustbase checkout
and pass the absolute Keybred root in place of `..`. The agent pin,
scaffold marker and published crate have independent revisions.

If those instructions are unavailable, stop and see
"Pinned Rustbase workflows" in `docs/ai-agents/codex.md`.
