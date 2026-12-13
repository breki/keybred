import assert from 'node:assert/strict';
import {
  mkdtempSync, mkdirSync, writeFileSync, readFileSync, readdirSync, rmSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { delimiter, join, resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import { test } from 'node:test';

const root = resolve(import.meta.dirname, '..');

// Mock tools keep hook tests offline and prevent changes to the real index.
function fixture(t) {
  const dir = mkdtempSync(join(tmpdir(), 'rustbase-hooks-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const bin = join(dir, 'bin');
  mkdirSync(bin);
  const log = join(dir, 'cargo.log');
  writeFileSync(join(bin, 'git'), `#!/usr/bin/env bash
if [[ "$1" == rev-parse ]]; then
  printf '%s\\n' "$TEST_ROOT"
elif [[ "$1" == diff && "$TEST_CHANGED" == yes ]]; then
  printf 'crates/rustbase/src/lib.rs\\n'
fi
`, { mode: 0o755 });
  writeFileSync(join(bin, 'cargo'), `#!/usr/bin/env bash
printf '%s\\n' "$*" >> "$TEST_LOG"
if [[ "$*" == "$TEST_FAIL" ]]; then
  printf 'deliberate test failure\\n' >&2
  exit 1
fi
`, { mode: 0o755 });
  return {
    run(input, { changed = 'yes', fail = '', codex = false } = {}) {
      const hookConfig = JSON.parse(readFileSync(
        join(root, '.codex/hooks.json'), 'utf8',
      ));
      const args = codex
        ? ['-c', hookConfig.hooks.Stop[0].hooks[0].command]
        : [join(root, '.claude/hooks/stop-check.sh')];
      const result = spawnSync('bash', args, {
        cwd: dir,
        input: JSON.stringify(input),
        encoding: 'utf8',
        timeout: 5000,
        env: { ...process.env, PATH: `${bin}${delimiter}${process.env.PATH}`,
          TEST_ROOT: root, TEST_CHANGED: changed, TEST_LOG: log,
          TEST_FAIL: fail },
      });
      assert.ifError(result.error);
      const calls = (() => {
        try { return readFileSync(log, 'utf8').trim().split('\n'); }
        catch (error) { if (error.code === 'ENOENT') return []; throw error; }
      })();
      return { ...result, calls };
    },
  };
}

test('false stop_hook_active runs all four quality stages', (t) => {
  const result = fixture(t).run({ stop_hook_active: false });
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(result.calls, [
    'fmt --all -- --check', 'xtask clippy', 'xtask doc', 'xtask test',
  ]);
});

test('an active continuation skips recursive checks', (t) => {
  const result = fixture(t).run({ stop_hook_active: true });
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(result.calls, []);
});

test('no Rust changes skips checks', (t) => {
  const result = fixture(t).run({}, { changed: 'no' });
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(result.calls, []);
});

for (const stage of ['fmt --all -- --check', 'xtask clippy', 'xtask doc',
  'xtask test']) {
  test(`Codex blocks with the failure details from ${stage}`, (t) => {
    const result = fixture(t).run({ stop_hook_active: false }, {
      fail: stage, codex: true,
    });
    assert.equal(result.status, 2);
    assert.match(result.stderr, /deliberate test failure/);
    assert.equal(result.stdout, '');
    assert.equal(result.calls.at(-1), stage);
  });
}

test('Codex returns JSON after checking from outside the root', (t) => {
  const result = fixture(t).run({ stop_hook_active: false }, { codex: true });
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(JSON.parse(result.stdout), {});
  assert.equal(result.calls.length, 4);
});

test('Codex returns JSON when no checks are needed', (t) => {
  const result = fixture(t).run({}, { changed: 'no', codex: true });
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(JSON.parse(result.stdout), {});
  assert.deepEqual(result.calls, []);
});

test('every shared command and domain skill has a matching adapter', () => {
  const commands = readdirSync(join(root, '.claude/commands'))
    .filter((name) => name.endsWith('.md'));
  const domains = readdirSync(join(root, '.claude/skills'));
  const sources = [
    ...commands.map((name) => [name.slice(0, -3), `.claude/commands/${name}`]),
    ...domains.map((name) => [name, `.claude/skills/${name}/SKILL.md`]),
  ];
  assert.deepEqual(readdirSync(join(root, '.agents/skills')).sort(),
    sources.map(([name]) => name).sort());
  for (const [name, source] of sources) {
    const dir = join(root, '.agents/skills', name);
    const adapter = readFileSync(join(dir, 'SKILL.md'), 'utf8');
    assert.ok(adapter.startsWith(`---\nname: ${name}\n`));
    assert.match(adapter, /\ndescription: "[^\n]+"\n---\n/);
    assert.ok(adapter.includes(`\`${source}\``));
    assert.ok(readFileSync(join(root, source), 'utf8').length > 0);
    if (source.startsWith('.claude/commands/')) {
      assert.equal(readFileSync(join(dir, 'agents/openai.yaml'), 'utf8'),
        'policy:\n  allow_implicit_invocation: false\n');
    }
  }
});

test('every shared reviewer has a Codex role pointing to its brief', () => {
  const names = readdirSync(join(root, '.claude/agents'))
    .filter((name) => name.endsWith('.md')).map((name) => name.slice(0, -3));
  assert.deepEqual(readdirSync(join(root, '.codex/agents')).sort(),
    names.map((name) => `${name}.toml`).sort());
  for (const name of names) {
    const role = readFileSync(join(root, '.codex/agents', `${name}.toml`),
      'utf8');
    assert.ok(role.startsWith(`name = "${name}"\n`));
    assert.ok(role.includes(`.claude/agents/${name}.md`));
    assert.match(role, /developer_instructions = """/);
    assert.match(role, /do not edit files, commit, or push/);
  }
});
