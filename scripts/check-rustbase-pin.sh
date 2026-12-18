#!/usr/bin/env bash
set -euo pipefail

root="$(git rev-parse --show-toplevel)"
cd "$root"

if ! pin_status="$(git submodule status -- .rustbase)" ||
   [[ "$pin_status" != " "* ]]; then
    printf '%s\n' \
        'Rustbase agent tooling is missing or does not match the recorded pin.' \
        'Run git submodule update --init .rustbase before using shared tooling.' >&2
    exit 2
fi
