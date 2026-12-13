---
name: issue
description: "Work a GitHub issue end to end -- verify it is still real, settle the approach, implement with TDD, review, and open a PR that says what was not verified"
---

Read `AGENTS.md` in the repository root for Codex tool and workflow mappings.
Then read `.claude/commands/issue.md` in full.
Follow its instructions.
Resolve paths from the repository root. Apply the user's arguments wherever
that workflow uses `$ARGUMENTS`. Read any referenced workflows before using
them. Stop and wait whenever a question requires the user's answer.
