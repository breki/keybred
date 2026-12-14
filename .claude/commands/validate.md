---
description: Run all quality checks with stepwise progress
allowed-tools: Bash(cargo xtask:*), Bash(cargo -q xtask:*)
---

Run the full validation pipeline with concise output.

## Usage

`/validate` -- run every gate listed under **Definition of Done**
in `CLAUDE.md`. The published library supplies the order through
`step::standard`; `xtask/src/validate.rs` assembles the run.

`/validate --skip <gate>` -- leave a gate out, by its subcommand
(`coverage`, `dupes`, `test`, ...) or its name,
quoted when it has a space (`--skip "Test (xtask only)"`); repeatable. A
name matching no gate is refused with the list of subcommands, and a
set leaving out every gate is refused. A partial run names the
skipped gates before the first step and after the closing `Validate
OK`.

Which Rust tests a skip set runs (the library, `rustbase-xtask`, runs
xtask's tests in the Test gate and every other crate's in Coverage):

- `--skip coverage` -- all of them once, in a `Test (workspace)` step
  that takes Coverage's slot and replaces the Test gate
- `--skip coverage --skip test` -- none
- `--skip test` -- every crate's but xtask's, in Coverage


## Output

One line per gate (example, intermediate rows omitted):

```
[1/12] Dep-age....... OK (no dependency changes, 0.0s)
[2/12] Fmt........... OK (0.2s)
[3/12] Canon......... OK (28 files, 5 checks, 0.0s)
[4/12] Records....... OK (5 files, 109 entries, 0.0s)
[5/12] Scripts....... OK (2 scripts executable, 0.0s)
...
[11/12] Coverage...... OK (96.5% >= 90%, 10.2s)
[12/12] Audit......... OK (cargo: 0 vuln, 0 warn, 1.8s)
Validate OK (28.8s)
```

The same lines, and a failure's report, are also in
`target/validate.log`, rewritten each run. Warnings a gate prints
itself (Audit when the network is down, for example) appear on the
terminal only. A second run while one is still
going is refused; the `target/validate.log.lock` file left behind
is harmless. A run that cannot open the log for another reason
warns and is not logged, so the file then holds an earlier run's
output.


## Implementation

```
cargo -q xtask validate $ARGUMENTS
```
