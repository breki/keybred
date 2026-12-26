# Shared build tooling

Keybred consumes rustbase-xtask from crates.io, pinned in
`xtask/Cargo.toml`. Its source is maintained in
[the upstream repository](https://github.com/breki/rustbase), not copied
into this workspace.

`xtask/src/helpers.rs` builds `Config::for_project("keybred", root)`.
This selects `crates/keybred/Cargo.toml` as the application version source,
`KEYBRED_DEP_AGE_ALLOW` as the local cooldown waiver variable and
`KEYBRED_AUDIT_TIMEOUT_SECS` as the audit deadline override. There is no
npm project configured. Keep the default coverage and duplication limits.

## Updating

Keybred waives the publication cooldown for its first-party
`rustbase-xtask` releases. For a fresh version, land its exact waiver in
`.dep-age-allow` on the base in a separate push before the dependency
update. For local checks before that push, set `KEYBRED_DEP_AGE_ALLOW`
to the exact `name@version` pin. The usual cooldown still applies to transitive
dependencies. Build xtask before changing its dependency pin so you have
an executable from the previous version. Then update the pin, resolve only
the relevant packages, and run `dep-age-check` with the waiver using that
executable (`target/debug/xtask` or `target/debug/xtask.exe`). For updates
that need no waiver, use `dep-preflight` from the same executable.

```bash
KEYBRED_DEP_AGE_ALLOW=rustbase-xtask@0.5.1 target/debug/xtask dep-age-check
```

Then run `cargo xtask validate`. Do not copy upstream library sources.
Compare API use in the project glue against the published version; the
upstream main branch can use APIs that are not released yet.

## Local extensions

`xtask/src/validate.rs` starts with the library's standard gate list.
Project-specific gates can extend it using the public step API. Retain
the workspace-test fallback when Coverage is skipped. Dependency cooldown
must remain ahead of any compilation of adopted dependencies.

The default groups are `template-tools`, `clean-cache` and `whoholds`.
Rustbase supplies `feedback-add` and `sync-candidates`. Rustbase
reads feedback from downstream projects and tracks its progress upstream.
Keybred keeps earlier records in `docs/developer/backfeed-ledger.toml`.

Use `cargo xtask whoholds PATH` to investigate busy files and worktrees.
Linux uses `lsof`. Windows matches command lines and can miss open
handles.

The retained `frontend` group is disabled by default and has no
application or npm dependencies here. Clippy still checks each group
alone and all groups disabled, so shared glue remains linted.

The `clean-cache` feature exposes Rustbase's `cargo xtask cleanup`.
Preview a tier before applying it. To perform the previous
incremental-only cleanup, run:

```bash
cargo xtask cleanup --apply --tier incremental
```

## Template sync

Merge these project-owned settings when syncing upstream:

- `xtask/Cargo.toml`: registry pin and selected features.
- `xtask/src/helpers.rs`: Keybred identity and settings.
- `xtask/src/main.rs`: no server deployment commands.
- `xtask/src/validate.rs`: local gate assembly and guards.

Skip the deleted application subsystems and shared-library sources.
Keep `xtask/src/backfeed.rs`, `xtask/src/sync_review.rs` and their CLI
wiring upstream. Use the pinned checkout for a review through the
pin or a separate Rustbase checkout for a newer revision.
Changes to the shared library itself belong upstream and arrive here as
a dependency bump. See `.claude/commands/template-sync.md` for the process.

### Sync through 319922b

The 0.19.0 scaffold review covered 223 candidates. Keybred adopted
the shared validation runner, template commands, process inspection,
four agent workflows, the module limit and injected-clock checks.
Active-worktree detection and the 300-second Stop hook were already
in place.

Keybred retained its desktop application, CI cache policy, explicit
private package selection, review settings and release procedures.
The web application, server deployment, copied libraries and upstream
backfeed commands were skipped. The desktop updater migration is
deferred until Keybred has an adapter for its archive and launch checks.

The `last-synced` field in `.template-sync.toml` records this review.
The `.rustbase` submodule supplies the shared agent procedures. A crate
upgrade can advance the submodule independently of `last-synced`.

### Tooling upgrade to 0.5.1

The 0.5.1 upgrade pinned the crate and agent procedures to Rustbase
commit `56fc894`. The later agent pin adds `/template-sync-review`.
Run its `sync-review` helper from Rustbase alongside the backfeed
commands. The library isolates coverage by compiler
and host, checks exact locked versions and limits registry retries.
The scaffold review stays at `319922b`.

To verify the registry workarounds, use a disposable checkout with
an empty committed lockfile and no waivers. Add the 12 historical
registry entries from `.dep-age-allow` at `eb0651c` and the four
additional suffixed versions from Keybred's lockfile. Run
`dep-preflight` and `dep-age-check` with the published xtask binary.
Both checks passed for all 16 versions, so the temporary entries
were removed.

## Security exception recorded on 13 December 2026

Validation found RUSTSEC-2026-0649, RUSTSEC-2026-0650 and
RUSTSEC-2026-0659 in the inherited serde_json lock. The tooling now
requires at least 1.0.157, which fixes all three. That version was
published on 7 December and clears the cooldown on 21 December.

The waiver expired and was removed along with the expired
`pin-project-lite` waiver. See [Updating](#updating) for the procedure
for future releases.
