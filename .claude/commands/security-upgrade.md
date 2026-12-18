---
description: Patch the dependencies a security advisory flags, through the cooldown waiver, then assess whether the deployed release is exposed
allowed-tools: Bash(cargo xtask audit:*), Bash(cargo -q xtask audit:*), Bash(cargo xtask dep-age:*), Bash(cargo -q xtask dep-age:*), Bash(cargo xtask test:*), Bash(cargo -q xtask test:*), Bash(cargo xtask validate:*), Bash(cargo -q xtask validate:*), Bash(cargo update:*), Bash(cargo tree:*), Bash(git status:*), Bash(git diff:*), Bash(git show:*), Bash(git log:*), Bash(git grep:*), Read, Grep, Edit, Write, Skill(commit), Skill(html-report), Skill(todo), AskUserQuestion
---

Read `.rustbase/.claude/commands/security-upgrade.md` in full. Follow that
procedure in the Keybred worktree, using Keybred's project settings
and the arguments supplied to this command.

If those instructions are unavailable, stop and see
"Pinned Rustbase workflows" in `docs/ai-agents/codex.md`.
