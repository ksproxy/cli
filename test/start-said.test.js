import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  cleanupAll, launch, makeWorld, ready, stopWith,
} from './start-helpers.js';

// host.said, which only the interactive screen gives: each line a target says through ctx.say is told to it, as
// { ts, kind, target, text }, and is still written as before. Without the hook nothing changes.

after(cleanupAll);

const STAND_IN = fileURLToPath(new URL('./fixtures/mcp-server.js', import.meta.url));

async function notesWorld() {
  const world = await makeWorld({ ssh: [] });
  const file = path.join(world.env.KSPROXY_CONFIG_DIR, 'inventory.json');
  const inventory = JSON.parse(fs.readFileSync(file, 'utf8'));
  inventory.mcp = [{ name: 'notes', command: [process.execPath, STAND_IN, JSON.stringify({ tools: 1 })], allow: ['tool_1'] }];
  fs.writeFileSync(file, JSON.stringify(inventory));
  return world;
}

test('host.said gets each line a target says, and the line is written all the same', async () => {
  const world = await notesWorld();
  const said = [];
  const run = launch(world, { all: true }, { said: (item) => said.push(item) });
  await ready(run);
  assert.equal(said.length, 1);
  const [item] = said;
  assert.deepEqual(Object.keys(item).sort(), ['kind', 'target', 'text', 'ts']);
  assert.deepEqual({ kind: item.kind, target: item.target, text: item.text }, { kind: 'mcp', target: 'notes', text: '1 tools listed, 1 exported' });
  assert.ok(Number.isFinite(Date.parse(item.ts)));
  assert.match(run.proc.stderr.text, /mcp +notes +1 tools listed, 1 exported\n/);
  assert.equal(await stopWith(run), 0);
});

test('without host.said a said line is written as before', async () => {
  const world = await notesWorld();
  const run = launch(world, { all: true });
  await ready(run);
  assert.match(run.proc.stderr.text, /mcp +notes +1 tools listed, 1 exported\n/);
  assert.equal(await stopWith(run), 0);
});
