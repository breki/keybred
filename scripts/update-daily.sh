#!/usr/bin/env bash
set -euo pipefail

repo_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
cd -- "$repo_dir"

cargo xtask dep-preflight
cargo build --release --locked -p keybred --target-dir "$repo_dir/target"
exec "$repo_dir/scripts/install-daily.sh" "$repo_dir/target/release/keybred"
