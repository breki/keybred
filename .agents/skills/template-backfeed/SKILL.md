---
name: template-backfeed
description: "Apply template-improvement suggestions from a downstream rustbase project back into this template"
---

Read `AGENTS.md` in the repository root for Codex tool and workflow mappings.
Then read `.claude/commands/template-backfeed.md` in full.
Follow its instructions.
Resolve paths from the repository root. Apply the user's arguments wherever
that workflow uses `$ARGUMENTS`. Read any referenced workflows before using
them. Stop and wait whenever a question requires the user's answer.
