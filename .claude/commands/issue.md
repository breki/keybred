---
description: Work a GitHub issue end to end -- verify it is still real, settle the approach, implement with TDD, review, and open a PR that says what was not verified
argument-hint: "<issue number>"
allowed-tools: Bash(gh issue:*), Bash(gh pr:*), Bash(gh run:*), Bash(git status:*), Bash(git diff:*), Bash(git log:*), Bash(git show:*), Bash(git branch:*), Bash(git checkout:*), Bash(git fetch:*), Bash(git pull:*), Bash(git push:*), Bash(git rm:*), Bash(git merge-base:*), Bash(git add -N:*), Bash(git reset --:*), Bash(git ls-files:*), Bash(cargo xtask*), Bash(cargo -q xtask*), Bash(rustup update:*), Bash(wc:*), Bash(grep:*), Read, Write, Edit, Glob, Grep, Agent, AskUserQuestion, Skill(commit), Skill(review), Skill(todo)
---

Read `.rustbase/.claude/commands/issue.md` in full. Follow that
procedure in the Keybred worktree, using Keybred's project settings
and the arguments supplied to this command.

For post-push checks, use the read-only run, job and annotation
queries in the shared canon. The client handles `gh api` requests
through its normal permission checks.

If those instructions are unavailable, stop and see
"Pinned Rustbase workflows" in `docs/ai-agents/codex.md`.
