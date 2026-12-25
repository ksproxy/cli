import test, { after, beforeEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import live from './fixtures/kind-live.js';
import { liveKind } from './fixtures/kind-live.js';
import { KINDS } from '../src/kinds/index.js';
import { main } from '../src/cli/cli.js';
import { PROJECT_KEY } from '../src/inventory/paths.js';
import {
  cleanupAll, fakeProcess, makeWorld, registerRun, waitFor,
} from './start-helpers.js';

// The end of the table of a start of several projects: the count line closes the block, after the line of every project
// that is left out, also of one whose open fails late, after every other project finished its part of the table.

// gfl fails its open once gate.open is set, so that its project is left out after the others finished their part.
const gate = { open: false };
const gfl = {
  ...liveKind('gfl'),
  async open() {
    await waitFor(() => gate.open, 20000, 'the gate to open');
    return { ok: false, error: 'it went away' };
  },
};
KINDS.push(live, gfl);

after(() => cleanupAll());
beforeEach(() => {
  gate.open = false;
});

const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');

// The default inventory has no target, so the default project is left out before it starts; shop opens, ops fails.
async function world() {
  const w = await makeWorld({ ssh: [], extraEnv: { NO_COLOR: '1' } });
  delete w.env[PROJECT_KEY];
  fs.writeFileSync(path.join(w.env[CONFIG_KEY], 'inventory.json'), '{}');
  const dir = path.join(w.env[CONFIG_KEY], 'projects');
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  const write = (project, inventory) => fs.writeFileSync(path.join(dir, `${project}.json`), JSON.stringify(inventory));
  write('shop', { live: [{ name: 'l1', description: 'shop live', allow: ['ping'] }] });
  write('ops', { gfl: [{ name: 'g1', allow: ['ping'] }] });
  return w;
}

function begin(w) {
  const proc = fakeProcess();
  const run = { proc, done: main(['start', '--all-projects', '--all'], w.env, { limits: { followMs: 50 }, process: proc }) };
  registerRun(run);
  return run;
}

const LEFT_OPS = '[ops] nothing to open: left out';

test('--all-projects: the count line comes after the left out line of a project whose open fails last', async () => {
  const w = await world();
  const run = begin(w);
  // shop has opened, and its part of the table is done: the table waits for ops.
  await waitFor(() => /live +UP +shop\/l1/.test(run.proc.stderr.text), 20000, 'the UP row of shop');
  await new Promise((resolve) => { setTimeout(resolve, 50); });
  gate.open = true;
  await waitFor(() => run.proc.stderr.text.includes(' targets: '), 20000, 'the count line');
  await waitFor(() => run.proc.stderr.text.includes(LEFT_OPS), 20000, 'the left out line of ops');
  const err = run.proc.stderr.text;
  assert.ok(err.includes(`[ops] nothing could be opened\n${LEFT_OPS}\n\n2 targets: 1 up, 1 skipped\n\n`), err);
  assert.ok(err.indexOf('[default] nothing to open: left out') < err.indexOf(' targets: '), err);
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

test('--all-projects: a Ctrl-C after the left out line, while the part of that project is held, ends the table without a count line', async () => {
  const w = await world();
  const run = begin(w);
  await waitFor(() => /live +UP +shop\/l1/.test(run.proc.stderr.text), 20000, 'the UP row of shop');
  await new Promise((resolve) => { setTimeout(resolve, 50); });
  // The Ctrl-C comes as ops is said to be left out: its part of the table is held, and the stop closes the table first.
  let sent = false;
  run.proc.stderr.onWrite = (text) => {
    if (!sent && text.includes(LEFT_OPS)) {
      sent = true;
      run.proc.emit('SIGINT');
    }
  };
  gate.open = true;
  assert.equal(await run.done, 0);
  assert.ok(sent);
  const err = run.proc.stderr.text;
  assert.ok(err.includes(`[ops] nothing could be opened\n${LEFT_OPS}\n`), err);
  assert.ok(!err.includes(' targets: '), err);
});

test('--all-projects: a Ctrl-C before the project that opened nothing ends on its own ends the table without a count line', async () => {
  const w = await world();
  const run = begin(w);
  await waitFor(() => /live +UP +shop\/l1/.test(run.proc.stderr.text), 20000, 'the UP row of shop');
  await new Promise((resolve) => { setTimeout(resolve, 50); });
  // The Ctrl-C comes as ops says that it could open nothing: its clean-up has begun, and it is not left out yet.
  let sent = false;
  run.proc.stderr.onWrite = (text) => {
    if (!sent && text.includes('[ops] nothing could be opened')) {
      sent = true;
      run.proc.emit('SIGINT');
    }
  };
  gate.open = true;
  // The stop came before ops ended on its own, so ops is not left out: its "nothing could be opened" fails the run, as
  // in 0.16.0.
  assert.equal(await run.done, 1);
  assert.ok(sent);
  const err = run.proc.stderr.text;
  assert.ok(!err.includes(' targets: '), err);
});

test('--all-projects with --view: the page is told {ended} of a project that is left out after it began, and of no other', async () => {
  const w = await world();
  const sent = [];
  const proc = fakeProcess({ stdin: { isTTY: true } });
  proc.stderr.isTTY = true;
  const openPage = async () => ({ address: 'http://127.0.0.1:1/#k=ab', send: (line) => sent.push(line), close: () => {} });
  const run = { proc, done: main(['start', '--all-projects', '--all', '--view'], w.env, { limits: { followMs: 50 }, process: proc, openPage }) };
  registerRun(run);
  await waitFor(() => /live +UP +shop\/l1/.test(run.proc.stderr.text), 20000, 'the UP row of shop');
  assert.ok(!sent.some((line) => 'ended' in line));
  gate.open = true;
  await waitFor(() => run.proc.stderr.text.includes(LEFT_OPS), 20000, 'the left out line of ops');
  const ended = sent.filter((line) => 'ended' in line);
  assert.deepEqual(ended, [{ ended: 'ops' }]);
  assert.ok(sent.findIndex((line) => line.project === 'ops') < sent.findIndex((line) => line.ended === 'ops'));
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});
