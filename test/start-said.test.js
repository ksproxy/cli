import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  cleanupAll, fakeProcess, launch, makeWorld, ready, stopWith,
} from './start-helpers.js';
import { rowRe } from './start-rows.js';

// host.said, which only a host that runs starts in one process gives: each line a target says through ctx.say is told to it, as
// { ts, kind, target, text }, and is still written as before. Without the hook nothing changes.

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

test('host.said gets each line a target says, and the line is written all the same', async () => {
  const world = await notesWorld();
  const said = [];
  const run = launch(world, { all: true }, { said: (item) => said.push(item) });
  await ready(run);
  assert.equal(said.length, 2);
  const [item, output] = said;
  assert.deepEqual(Object.keys(item).sort(), ['kind', 'target', 'text', 'ts']);
  assert.deepEqual({ kind: item.kind, target: item.target }, { kind: 'mcp', target: 'notes' });
  assert.match(item.text, /^the MCP server failed: /);
  assert.equal(output.text, `stderr: ${OUTPUT}`);
  assert.ok(Number.isFinite(Date.parse(item.ts)));
  assert.match(run.proc.stderr.text, rowRe('mcp', '', 'notes', 'the MCP server failed: .*'));
  assert.match(run.proc.stderr.text, rowRe('mcp', '', 'notes', `stderr: ${OUTPUT}`));
  assert.equal(await stopWith(run), 0);
});

test('host.said gets the output of another program whole, also when the table cuts it at the width', async () => {
  const world = await notesWorld();
  const said = [];
  const proc = fakeProcess();
  Object.assign(proc.stderr, { isTTY: true, columns: 60 });
  const run = launch(world, { all: true }, { process: proc, said: (item) => said.push(item.text) });
  await ready(run);
  assert.equal(said.at(-1), `stderr: ${OUTPUT}`);
  const lines = proc.stderr.text.split('\n').filter((line) => line.includes('stderr: a made-up line'));
  assert.equal(lines.length, 1, proc.stderr.text);
  assert.ok(lines[0].length === 60 && lines[0].endsWith('…'), lines[0]);
  assert.equal(await stopWith(run), 0);
});

test('without host.said a said line is written as before', async () => {
  const world = await notesWorld();
  const run = launch(world, { all: true });
  await ready(run);
  assert.match(run.proc.stderr.text, rowRe('mcp', '', 'notes', `stderr: ${OUTPUT}`));
  assert.equal(await stopWith(run), 0);
});
