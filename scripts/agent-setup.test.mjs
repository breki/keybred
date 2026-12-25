import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

process.env.RUSTBASE_AGENT_PROJECT = fileURLToPath(new URL('../', import.meta.url));
await import('../.rustbase/scripts/agent-setup.test.mjs');

test('every Keybred command requires explicit Codex invocation', () => {
  const commands = readdirSync(new URL('../.claude/commands/', import.meta.url));
  for (const file of commands.filter((name) => name.endsWith('.md'))) {
    const name = file.slice(0, -3);
    const policy = new URL(
      `../.agents/skills/${name}/agents/openai.yaml`, import.meta.url,
    );
    assert.match(readFileSync(policy, 'utf8'), /allow_implicit_invocation: false/);
  }
});
