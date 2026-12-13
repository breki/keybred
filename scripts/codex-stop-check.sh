#!/usr/bin/env bash
# Codex requires JSON on successful Stop hooks; Claude accepts silence.
set -euo pipefail

root="$(git rev-parse --show-toplevel)"
cd "$root"
bash "$root/.claude/hooks/stop-check.sh"
printf '{}\n'
