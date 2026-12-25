import test, { after, beforeEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { liveKind } from './fixtures/kind-live.js';
import { readAuditEntries } from '../src/log/audit.js';
import { KINDS } from '../src/kinds/index.js';
import { REFUSED_REASONS } from '../src/kinds/mcp/index.js';
import { main } from '../src/cli/cli.js';
import { askControl } from '../src/server/control.js';
import { PROJECT_KEY, auditLogPath, controlSocketPath, withProject } from '../src/inventory/paths.js';
import {
  cleanupAll, fakeProcess, makeWorld, registerRun, waitFor,
} from './start-helpers.js';

// A refusal in a start of several projects: the table, and the lines after it, wait until every project has opened its
// targets, while the projects that finished are live. A refusal kept from the open of a target gets one DOWN line and
// one target_down entry, also when a stop comes during that wait; a refusal that comes during the wait gets its own DOWN
// line at once, and no second one when the wait ends.

const TOKEN_REFUSED = 'the server refused the token';
const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');

// rfm keeps the onRefused of each target in told; early is refused during its first open, not at a reconnect. gate opens only once gate.open is
// set, so that its project keeps the table waiting.
const told = {};
const opens = { early: 0 };
const rfm = {
  ...liveKind('rfm'),
  async open(target, ctx) {
    const live = { refused: null };
    told[target.name] = (reason) => {
      if (REFUSED_REASONS.includes(reason)) live.refused ??= reason;
      ctx.onRefused(reason);
    };
    if (target.name === 'early' && (opens.early += 1) === 1) told.early(TOKEN_REFUSED);
    return { ok: true, extras: { live } };
  },
  async probe() {
    return 'up';
  },
  refusedReason(opened) {
    return opened.live.refused;
  },
};
const gate = { open: false };
const gated = liveKind('gte');
const openGated = gated.open;
gated.open = async (target, ctx) => {
  await waitFor(() => gate.open, 20000, 'the gate to open');
  return openGated(target, ctx);
};
KINDS.push(rfm, gated);

after(() => cleanupAll());
beforeEach(() => {
  gate.open = false;
  opens.early = 0;
  for (const name of Object.keys(told)) delete told[name];
});

async function world() {
  const w = await makeWorld({ ssh: [], extraEnv: { NO_COLOR: '1' } });
  delete w.env[PROJECT_KEY];
  fs.writeFileSync(path.join(w.env[CONFIG_KEY], 'inventory.json'), '{}');
  const dir = path.join(w.env[CONFIG_KEY], 'projects');
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  const write = (project, inventory) => fs.writeFileSync(path.join(dir, `${project}.json`), JSON.stringify(inventory));
  write('shop', { rfm: [{ name: 'early', allow: ['ping'] }, { name: 'later', allow: ['ping'] }] });
  write('ops', { gte: [{ name: 'g1', allow: ['ping'] }] });
  return w;
}

function begin(w) {
  const proc = fakeProcess();
  const run = { proc, done: main(['start', '--project', 'shop,ops', '--all'], w.env, { limits: { followMs: 50 }, process: proc }) };
  registerRun(run);
  return run;
}

// The audit log of the project shop.
const shopLog = (w) => auditLogPath(withProject(w.env, 'shop'));
const downs = (w, name) => readAuditEntries(shopLog(w)).map(({ entry }) => entry)
  .filter((entry) => entry.event === 'target_down' && entry.target === name);
const downRows = (text, name) => text.split('\n').filter((line) => line.includes(name) && /\bDOWN\b/.test(line)).length;
// shop is live once its session has started: its session_start entry is in the log.
const shopLive = (w) => fs.existsSync(shopLog(w)) && readAuditEntries(shopLog(w)).some(({ entry }) => entry.event === 'session_start' && entry.targets?.some((t) => t.name === 'later'));

test('several projects: a refusal during the wait for the other projects gets one DOWN line, not a second one when the wait ends', async () => {
  const w = await world();
  const run = begin(w);
  await waitFor(() => shopLive(w) && told.later !== undefined, 20000, 'shop to be live');
  told.later(TOKEN_REFUSED);
  await waitFor(() => downs(w, 'later').length === 1, 20000, 'the DOWN entry of later');
  gate.open = true;
  await waitFor(() => run.proc.stdout.text.includes('[ops] Leave this running'), 20000, 'ops to be ready');
  await waitFor(() => run.proc.stdout.text.includes('[shop] Leave this running'), 20000, 'shop to be ready');
  assert.equal(downs(w, 'later').length, 1);
  assert.equal(downs(w, 'early').length, 1);
  const screen = run.proc.stderr.text + run.proc.stdout.text;
  assert.equal(downRows(screen, 'later'), 1, screen);
  assert.equal(downRows(screen, 'early'), 1, screen);
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

test('several projects: a refusal kept from the open is in the log also when a stop comes during the wait', async () => {
  const w = await world();
  const run = begin(w);
  await waitFor(() => shopLive(w), 20000, 'shop to be live');
  run.proc.emit('SIGINT');
  gate.open = true;
  assert.equal(await run.done, 0);
  assert.deepEqual(downs(w, 'early').map((entry) => entry.message), [TOKEN_REFUSED]);
  assert.doesNotMatch(run.proc.stderr.text, /early.*DOWN|DOWN.*early/);
});

test('several projects: a reconnect asked during the wait waits for every project, so the DOWN line kept comes before it', async () => {
  const w = await world();
  const run = begin(w);
  await waitFor(() => shopLive(w), 20000, 'shop to be live');
  const socket = controlSocketPath(withProject(w.env, 'shop'));
  await waitFor(() => fs.existsSync(socket), 20000, 'the control socket of shop');
  const asked = askControl(socket, 'early', () => {});
  gate.open = true;
  assert.deepEqual(await asked, { end: 0 });
  // The entry of the refusal is in the log once; on the screen its DOWN line comes before the UP line of the reconnect.
  assert.equal(downs(w, 'early').length, 1);
  const rows = run.proc.stderr.text.split('\n').filter((line) => line.includes('shop/early') || /\bearly\b/.test(line));
  const down = rows.findIndex((line) => /\bDOWN\b/.test(line));
  const up = rows.findLastIndex((line) => /\bUP\b/.test(line));
  assert.ok(down >= 0 && up > down, rows.join('\n'));
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});
