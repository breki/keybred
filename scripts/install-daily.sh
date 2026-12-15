#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 1 ]] || [[ "$1" != --launcher-only && ( ! -f "$1" || ! -x "$1" ) ]]; then
    printf 'Usage: %s <built Keybred executable> | --launcher-only\n' "$0" >&2
    exit 2
fi

data_dir="${XDG_DATA_HOME:-$HOME/.local/share}"
daily_dir="$data_dir/keybred/daily"
launcher_dir="$HOME/.local/bin"
launcher="$launcher_dir/keybred-daily"
assets="$(dirname -- "${BASH_SOURCE[0]}")/../crates/keybred/assets"
if [[ "$1" == --launcher-only && ! -x "$daily_dir/current/keybred" ]]; then
    printf 'Install a Keybred Daily build before updating its launcher.\n' >&2
    exit 1
fi
if [[ -e "$launcher" || -L "$launcher" ]]; then
    if [[ -L "$launcher" ]] ||
        ! grep -Fxq '# Keybred Daily launcher' "$launcher"; then
        printf 'The path %s is already in use.\n' "$launcher" >&2
        exit 1
    fi
fi

mkdir -p -- "$daily_dir/builds" "$launcher_dir"
pending=
launcher_tmp=$(mktemp "$launcher_dir/.keybred-daily.XXXXXX")
cleanup() {
    rm -f -- "$launcher_tmp"
    if [[ -n "$pending" ]]; then
        rm -f -- "$pending/current"
        rmdir -- "$pending"
    fi
}
trap cleanup EXIT

if [[ "$1" != --launcher-only ]]; then
    build_dir=$(mktemp -d "$daily_dir/builds/build.XXXXXX")
    pending=$(mktemp -d "$daily_dir/.install.XXXXXX")
    install -m 755 -- "$1" "$build_dir/keybred"
    ln -s -- "$build_dir" "$pending/current"
fi

cat > "$launcher_tmp" <<'LAUNCHER'
#!/usr/bin/env bash
# Keybred Daily launcher
set -euo pipefail
daily_dir="${XDG_DATA_HOME:-$HOME/.local/share}/keybred/daily"
build=$(readlink -f -- "$daily_dir/current")
if [[ ! -x "$build/keybred" ]]; then
    printf 'Install a Keybred Daily build before launching it.\n' >&2
    exit 1
fi
case "${1-}" in
    -h|--help|-V|--version) exec "$build/keybred" --daily "$@" ;;
esac

exec 9>"$daily_dir/run.lock"
flock -n -E 75 9 || {
    status=$?
    if [[ "$status" == 75 ]]; then
        printf 'Keybred Daily is already running.\n' >&2
    fi
    exit "$status"
}
log="$daily_dir/launch.log"
(umask 077; : >>"$log")
# The detached wrapper holds the lock while the application is open.
# Close its copy in the application so terminal children cannot inherit it.
setsid --fork bash -c '"$@" 9>&-; exit "$?"' bash \
    "$build/keybred" --daily "$@" </dev/null >>"$log" 2>&1
LAUNCHER
chmod 755 -- "$launcher_tmp"
install -Dm644 -- "$assets/keybred.png" \
    "$data_dir/icons/hicolor/512x512/apps/keybred.png"
install -Dm644 -- "$assets/keybred-daily.desktop" \
    "$data_dir/applications/keybred-daily.desktop"
mv -fT -- "$launcher_tmp" "$launcher"
if [[ -n "$pending" ]]; then
    mv -fT -- "$pending/current" "$daily_dir/current"
    printf 'Keybred Daily will use %s on its next launch.\n' "$build_dir"
else
    printf 'Updated the Keybred Daily launcher for the installed build.\n'
fi
