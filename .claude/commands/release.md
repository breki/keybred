---
description: Cut a SemVer release from accumulated [Unreleased] CHANGELOG entries
allowed-tools: Bash(gh run view:*), Bash(gh run list:*), Bash(gh run watch:*), Bash(git rev-parse:*), Bash(git status:*), Bash(git diff:*), Bash(git log:*), Bash(git add:*), Bash(git commit:*), Bash(git tag:*), Bash(git describe:*), Bash(cargo xtask validate*), Bash(cargo -q xtask validate*), Bash(cargo xtask audit*), Bash(cargo -q xtask audit*), Bash(cargo clippy:*), Bash(rustc -vV), Bash(rustup target list:*), Bash(rustup target add:*), Bash(cargo update:*), Bash(cargo xtask changelog*), Bash(cargo -q xtask changelog*), Bash(cargo xtask version-sync*), Bash(cargo -q xtask version-sync*), Bash(cargo xtask verify-release-tag*), Bash(cargo -q xtask verify-release-tag*), Bash(git ls-files:*), Read, Edit, AskUserQuestion, Skill(review)
---

Read `.rustbase/.claude/commands/release.md` in full. Follow that
procedure in the Keybred worktree, using Keybred's project settings
and the arguments supplied to this command.

For post-push checks, use the read-only run, job and annotation
queries in the shared canon. The client handles `gh api` requests
through its normal permission checks.

If those instructions are unavailable, stop and see
"Pinned Rustbase workflows" in `docs/ai-agents/codex.md`.
