---
name: review
description: "Review the work with three reviewers in sequence, each in one lane -- artisan on the code, red-team on what is unsafe or wrong, fresh-reader on the prose. Commits nothing"
---

Read `AGENTS.md` in the repository root for Codex tool and workflow mappings.
Then read `.claude/commands/review.md` in full.
Follow its instructions.
Resolve paths from the repository root. Apply the user's arguments wherever
that workflow uses `$ARGUMENTS`. Read any referenced workflows before using
them. Stop and wait whenever a question requires the user's answer.
