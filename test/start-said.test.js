import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  cleanupAll, launch, makeWorld, ready, stopWith,
} from './start-helpers.js';
import { rowRe } from './start-rows.js';

// A line that a target says through ctx.say is written as a row of the table.

after(cleanupAll);

const STAND_IN = fileURLToPath(new URL('./fixtures/mcp-server.js', import.meta.url));
const OUTPUT = `a made-up line of the server ${'x'.repeat(100)}`;

// A server to open, and an MCP server that writes OUTPUT to its stderr and ends at its first request: its open says
// the failure, then that line.
async function notesWorld() {
  const world = await makeWorld();
  const file = path.join(world.env.KSPROXY_CONFIG_DIR, 'inventory.json');
  const inventory = JSON.parse(fs.readFileSync(file, 'utf8'));
  inventory.mcp = [{ name: 'notes', command: [process.execPath, STAND_IN, JSON.stringify({ stderrText: `${OUTPUT}\n`, exitAt: 1 })], allow: ['tool_1'] }];
  fs.writeFileSync(file, JSON.stringify(inventory));
  return world;
}

test('a line that a target says through ctx.say is written as a row', async () => {
  const world = await notesWorld();
  const run = launch(world, { all: true });
  await ready(run);
  assert.match(run.proc.stderr.text, rowRe('mcp', '', 'notes', `stderr: ${OUTPUT}`));
  assert.equal(await stopWith(run), 0);
});
