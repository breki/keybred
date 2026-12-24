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
KEYBRED_DEP_AGE_ALLOW=rustbase-xtask@0.5.0 target/debug/xtask dep-age-check
```

Then run `cargo xtask validate`. Do not copy upstream library sources.
Compare API use in the project glue against the published version; the
upstream main branch can use APIs that are not released yet.

## Local extensions

`xtask/src/validate.rs` starts with the library's standard gate list.
Project-specific gates can extend it using the public step API. Retain
the workspace-test fallback when Coverage is skipped. Dependency cooldown
must remain ahead of any compilation of adopted dependencies.

The default optional groups are `template-tools` and `clean-cache`.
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
Changes to the shared library itself belong upstream and arrive here as
a dependency bump. See `.claude/commands/template-sync.md` for the process.

## Security exception recorded on 13 December 2026

Validation found RUSTSEC-2026-0649, RUSTSEC-2026-0650 and
RUSTSEC-2026-0659 in the inherited serde_json lock. The tooling now
requires at least 1.0.157, which fixes all three. That version was
published on 7 December and clears the cooldown on 21 December.

The security-fix waiver is prepared in `.dep-age-allow`. Land that file
alone on the base branch, in its own push or merged change, before
pushing the dependency update. A combined push does not satisfy the gate,
which reads the waiver at its comparison base. For a change that only
needs the serde_json waiver, use this local command:

```bash
KEYBRED_DEP_AGE_ALLOW=serde_json@1.0.157 cargo xtask validate --check
```

For the combined GPUI dependency update, supply all applicable entries
from `.dep-age-allow` in the same comma-separated variable. The
environment waiver applies to one command. Remove the serde_json file
entry after the version has cleared the cooldown.
