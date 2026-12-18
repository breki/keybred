import { fileURLToPath } from 'node:url';

process.env.RUSTBASE_AGENT_PROJECT = fileURLToPath(new URL('../', import.meta.url));
await import('../.rustbase/scripts/agent-setup.test.mjs');
