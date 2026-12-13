---
name: ask
description: "Re-put the last decision the assistant raised in prose to you as a structured AskUserQuestion, recommendation first"
---

Read `AGENTS.md` in the repository root for Codex tool and workflow mappings.
Then read `.claude/commands/ask.md` in full.
Follow its instructions.
Resolve paths from the repository root. Apply the user's arguments wherever
that workflow uses `$ARGUMENTS`. Read any referenced workflows before using
them. Stop and wait whenever a question requires the user's answer.
