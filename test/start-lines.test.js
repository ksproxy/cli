import test, { after, beforeEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import live, { control, liveKind, resetControl } from './fixtures/kind-live.js';
import { readAuditEntries } from '../src/audit.js';
import { main } from '../src/cli.js';
import { CAN_CHANGE } from '../src/inventory-access.js';
import { KINDS } from '../src/kinds/index.js';
import { PROJECT_KEY, sessionDir, withProject } from '../src/paths.js';
import {
  cleanupAll, fakeProcess, makeWorld, registerRun, waitFor,
} from './start-helpers.js';
import { NO_LATE_OPENING, openingsOf, rowRe } from './start-rows.js';

const WARN = `WARN ${CAN_CHANGE}\n`;

// The lines of the opening part of ksproxy start: the table, its OPENING rows (late, or at once for the kinds that may
// ask through ssh), its summary, and the log lines with --log-format.

// A live kind whose open waits until the test lets it go: its OPENING row comes once openingMs has passed.
const slow = liveKind('slow');
const openSlow = slow.open;
const gate = { open: false, waiting: 0 };
slow.open = async (target, ctx) => {
  gate.waiting += 1;
  await waitFor(() => gate.open, 20000, 'the gate to open');
  return openSlow(target, ctx);
};
// A live kind whose open gives a warning in place of UP.
const warned = liveKind('wrn');
const openWarned = warned.open;
warned.open = async (target, ctx) => ({ ...(await openWarned(target, ctx)), warn: 'opened with a warning' });
// A live kind whose open throws, as a fault of a kind would.
const thrower = liveKind('thr');
thrower.open = async () => {
  throw new Error('boom inside the kind');
};
// A live kind whose open gives notes that are not a list: openTarget throws once the target is UP.
const noted = liveKind('nte');
const openNoted = noted.open;
noted.open = async (target, ctx) => ({ ...(await openNoted(target, ctx)), notes: 5 });
// thr before wrn: a target of a kind after the one that throws gets no row.
KINDS.push(live, slow, thrower, warned, noted);
// The fixed text of the SKIPPED row of each target of a kind whose open threw.
const KIND_FAILED = 'an error stopped the open of this kind';

after(() => cleanupAll());
beforeEach(() => {
  resetControl();
  gate.open = false;
  gate.waiting = 0;
});

const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');

function writeProject(w, project, inventory) {
  const dir = path.join(w.env[CONFIG_KEY], 'projects');
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  fs.writeFileSync(path.join(dir, `${project}.json`), JSON.stringify(inventory));
}

// A world whose default inventory is inventory (makeWorld's ssh web1 is given back with ssh: true).
async function world(inventory, { ssh = false, kubernetes = [] } = {}) {
  const w = await makeWorld({ kubernetes, extraEnv: { NO_COLOR: '1' } });
  delete w.env[PROJECT_KEY];
  const file = path.join(w.env[CONFIG_KEY], 'inventory.json');
  const base = JSON.parse(fs.readFileSync(file, 'utf8'));
  fs.writeFileSync(file, JSON.stringify({ ...(ssh ? { ssh: base.ssh } : {}), kubernetes: base.kubernetes, ...inventory }));
  return w;
}

function runMain(w, argv, host = {}) {
  const proc = host.process ?? fakeProcess();
  const run = {
    proc,
    done: main(argv, w.env, { ...host, limits: { followMs: 50, ...host.limits }, process: proc }),
  };
  registerRun(run);
  return run;
}

const sessionTargets = (w) => JSON.parse(fs.readFileSync(path.join(sessionDir(w.env), 'session.json'), 'utf8')).targets.map((t) => t.name);

const readyIn = (run, text = 'Leave this running') => waitFor(() => run.proc.stdout.text.includes(text), 20000, 'the session to be ready');

test('the table: a header, one row for each line of a target, a late OPENING row, and the summary before the session lines', async () => {
  const w = await world({
    live: [
      { name: 'l1', description: 'shop live', allow: ['ping', 'pong'] },
      { name: 'l2', description: 'no token', allow: ['ping'], tokenEnv: 'LIVE_MISSING_TOKEN' },
      { name: 'l3', allow: [], say: 'hello from l3' },
    ],
    slow: [{ name: 's1', description: 'slow box', allow: ['ping'] }],
  });
  // openingMs 0: the OPENING row of the slow target comes at once, while a quick open, which awaits nothing but its own
  // promises, ends before any timer can fire, so it has none, however busy the machine is.
  const run = runMain(w, ['start', '--all'], { limits: { openingMs: 0 } });
  await waitFor(() => rowRe('slow', 'OPENING', 's1', 'slow box').test(run.proc.stderr.text), 20000, 'the late OPENING row');
  gate.open = true;
  await readyIn(run);
  const err = run.proc.stderr.text;
  const lines = err.split('\n');
  assert.equal(lines[0], `WARN ${CAN_CHANGE}`);
  assert.equal(lines[1], 'KIND  STATUS   NAME  DESCRIPTION  ALLOWED');
  assert.match(err, rowRe('live', 'UP', 'l1', 'shop live +2 rules'));
  assert.match(err, rowRe('live', 'SKIPPED', 'l2', 'no token +LIVE_MISSING_TOKEN is not set'));
  // A said line: an empty status, its text where the description begins.
  assert.ok(lines.includes('live           l3    hello from l3'), err);
  assert.ok(lines.includes('live  WARN     l3                 allowlist is empty, every command will be refused'), err);
  assert.ok(lines.includes('live  UP       l3                 no rules'), err);
  assert.ok(lines.includes('slow  OPENING  s1    slow box'), err);
  assert.match(err, rowRe('slow', 'UP', 's1', 'slow box +1 rule'));
  // A quick open has no OPENING row, and no row names the connection.
  assert.doesNotMatch(err, /live +OPENING/);
  assert.ok(!err.includes('a live object'));
  // The summary comes after the last row, between empty lines, before the session lines.
  const summary = '\n\n4 targets: 3 up, 1 skipped\n\n';
  assert.ok(err.includes(summary), err);
  assert.ok(err.indexOf(summary) > err.indexOf('slow  UP'));
  assert.equal(err.split('KIND  STATUS').length, 2);
  // The audit log keeps the connection of every target, written at once.
  assert.deepEqual(openingsOf(w.auditLog, 'l1'), ['a live object']);
  assert.deepEqual(openingsOf(w.auditLog, 's1'), ['a live object']);
  const up = fs.readFileSync(w.auditLog, 'utf8').split('\n').filter((raw) => raw.includes('"target_up"')).map((raw) => JSON.parse(raw));
  assert.deepEqual(up.map(({ target, description, count }) => ({ target, description, count })), [
    { target: 'l1', description: 'shop live', count: '2 rules' },
    { target: 'l3', description: undefined, count: 'no rules' },
    { target: 's1', description: 'slow box', count: '1 rule' },
  ]);
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  // After the table every line is a log line, with its time.
  assert.match(run.proc.stderr.text, /\n\n4 targets: 3 up, 1 skipped\n\n\d\d:\d\d:\d\d {2}-- {4}session {5}CLOSING {11}Ctrl-C\n/);
});

test('the summary counts the rows on the screen: a target that opened with only a WARN row is with a warning', async () => {
  const w = await world({
    live: [{ name: 'l1', description: 'shop live', allow: ['ping'] }, { name: 'l2', allow: ['ping'], tokenEnv: 'LIVE_MISSING_TOKEN' }],
    wrn: [{ name: 'w1', description: 'warned', allow: ['ping'] }],
  });
  const run = runMain(w, ['start', '--all'], { limits: NO_LATE_OPENING });
  await readyIn(run);
  const err = run.proc.stderr.text;
  assert.match(err, rowRe('wrn', 'WARN', 'w1', 'opened with a warning'));
  assert.doesNotMatch(err, /wrn +UP/);
  assert.ok(err.includes('\n\n3 targets: 1 up, 1 with a warning, 1 skipped\n\n'), err);
  assert.deepEqual(sessionTargets(w), ['l1', 'w1']);
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

test('a kind whose open throws: a SKIPPED row with a fixed text for each of its targets, in the log too, then the run ends with the error', async () => {
  const w = await world({
    live: [{ name: 'l1', description: 'shop live', allow: ['ping'] }],
    thr: [{ name: 't1', description: 'throws', allow: ['ping'] }, { name: 't2', allow: ['ping'] }],
    wrn: [{ name: 'w1', allow: ['ping'] }],
  });
  const run = runMain(w, ['start', '--all'], { limits: NO_LATE_OPENING });
  assert.equal(await run.done, 1);
  const err = run.proc.stderr.text;
  assert.match(err, rowRe('live', 'UP', 'l1', 'shop live +1 rule'));
  assert.match(err, rowRe('thr', 'SKIPPED', 't1', `throws +${KIND_FAILED}`));
  assert.match(err, rowRe('thr', 'SKIPPED', 't2', KIND_FAILED));
  assert.ok(err.indexOf('thr   SKIPPED  t1') < err.indexOf('thr   SKIPPED  t2'), err);
  // The run ends there: a target of a later kind is not opened and has no row.
  assert.doesNotMatch(err, /\nwrn /);
  assert.match(err, /CLOSING +error: boom inside the kind/);
  // The rows do not say the error: only CLOSING does.
  assert.equal(err.split('boom inside the kind').length, 2, err);
  const skipped = readAuditEntries(w.auditLog).map(({ entry }) => entry).filter((entry) => entry.event === 'target_skipped');
  assert.deepEqual(skipped.map(({ kind, target, message }) => ({ kind, target, message })), [
    { kind: 'thr', target: 't1', message: KIND_FAILED },
    { kind: 'thr', target: 't2', message: KIND_FAILED },
  ]);
});

test('a kind that throws once its target is UP: that target keeps its UP row, each later one of its kind is SKIPPED', async () => {
  const w = await world({ nte: [{ name: 'n1', allow: ['ping'] }, { name: 'n2', allow: ['ping'] }] });
  const run = runMain(w, ['start', '--all'], { limits: NO_LATE_OPENING });
  assert.equal(await run.done, 1);
  const err = run.proc.stderr.text;
  assert.match(err, rowRe('nte', 'UP', 'n1', '1 rule'));
  assert.doesNotMatch(err, /nte +SKIPPED +n1/);
  assert.match(err, rowRe('nte', 'SKIPPED', 'n2', KIND_FAILED));
  const skipped = readAuditEntries(w.auditLog).map(({ entry }) => entry).filter((entry) => entry.event === 'target_skipped');
  assert.deepEqual(skipped.map(({ target }) => target), ['n2']);
});

test('a target that opens before openingMs has no OPENING row, and no description means no DESCRIPTION column', async () => {
  const w = await world({ live: [{ name: 'l1', allow: ['ping'] }] });
  const run = runMain(w, ['start', '--all'], { limits: NO_LATE_OPENING });
  await readyIn(run);
  assert.equal(run.proc.stderr.text.split('\n\n')[0], [
    `WARN ${CAN_CHANGE}`,
    'KIND  STATUS   NAME  ALLOWED',
    'live  UP       l1    1 rule',
  ].join('\n'));
  assert.ok(run.proc.stderr.text.includes('\n\n1 target: 1 up\n\n'));
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);

  // A late OPENING row of a target without a description: the row ends after the name.
  const late = await world({ slow: [{ name: 's2', allow: ['ping'] }] });
  const slowRun = runMain(late, ['start', '--all'], { limits: { openingMs: 20 } });
  await waitFor(() => rowRe('slow', 'OPENING', 's2').test(slowRun.proc.stderr.text), 20000, 'the OPENING row');
  gate.open = true;
  await readyIn(slowRun);
  assert.match(slowRun.proc.stderr.text, /^slow  OPENING  s2\nslow  UP       s2    1 rule$/m);
  slowRun.proc.emit('SIGINT');
  assert.equal(await slowRun.done, 0);
});

test('an ssh target and a Kubernetes target with a tunnel show their OPENING rows at once; one without a tunnel does not', async () => {
  const w = await world({}, { ssh: true, kubernetes: [{ name: 'lab' }, { name: 'tun', description: 'tunnelled', tunnel: {} }] });
  const run = runMain(w, ['start', '--all'], { limits: NO_LATE_OPENING });
  await readyIn(run);
  const err = run.proc.stderr.text;
  assert.match(err, rowRe('ssh', 'OPENING', 'web1', 'web box'));
  assert.match(err, rowRe('kube', 'OPENING', 'tun', 'tunnelled'));
  assert.doesNotMatch(err, /kube +OPENING +lab/);
  assert.ok(err.indexOf('ssh   OPENING') < err.indexOf('ssh   UP'));
  assert.match(err, rowRe('ssh', 'UP', 'web1', 'web box +3 rules'));
  assert.match(err, rowRe('kube', 'UP', 'lab', 'lab cluster +1 rule'));
  assert.ok(!err.includes('web1.example.com'), err);
  assert.ok(err.includes('\n\n3 targets: 3 up\n\n'), err);
  assert.equal(openingsOf(w.auditLog, 'web1').length, 1);
  assert.match(openingsOf(w.auditLog, 'web1')[0], /web1\.example\.com/);
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

test('with --log-format there is no table: log lines, OPENING without the connection, UP with the description and the count', async () => {
  const w = await world({ live: [{ name: 'l1', description: 'shop live', allow: ['ping'] }, { name: 'l2', allow: ['ping', 'pong'] }] }, { ssh: true });
  const run = runMain(w, ['start', '--all', '--log-format', '{status} {name} {command}'], { limits: NO_LATE_OPENING });
  await readyIn(run);
  const lines = run.proc.stderr.text.split('\n');
  assert.ok(!run.proc.stderr.text.includes('KIND  STATUS'));
  assert.ok(!/ targets?: /.test(run.proc.stderr.text));
  assert.deepEqual(lines.filter((line) => /^(OPENING|UP) /.test(line)).map((line) => line.replace(/ +/g, ' ')), [
    'OPENING web1 web box',
    'UP web1 web box, 3 rules',
    'UP l1 shop live, 1 rule',
    'UP l2 2 rules',
  ]);
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);

  const json = runMain(w, ['start', '--all', '--log-format', 'json'], { limits: { openingMs: 60000 } });
  await readyIn(json);
  const entries = json.proc.stderr.text.split('\n').filter((line) => line.startsWith('{')).map((line) => JSON.parse(line));
  const opening = entries.filter((entry) => entry.event === 'target_opening');
  assert.deepEqual(opening.map(({ target, message }) => ({ target, message })), [{ target: 'web1', message: 'web box' }]);
  const up = entries.find((entry) => entry.event === 'target_up' && entry.target === 'l1');
  assert.equal(up.description, 'shop live');
  assert.equal(up.count, '1 rule');
  json.proc.emit('SIGINT');
  assert.equal(await json.done, 0);
});

test('several projects: one table with PROJECT/TARGET names, one summary for the whole run, before the session lines', async () => {
  const w = await world({});
  writeProject(w, 'shop', { live: [{ name: 'l1', description: 'shop live', allow: ['ping'] }] });
  writeProject(w, 'ops', {
    live: [{ name: 'l1', description: 'ops live', allow: ['ping'] }, { name: 'l2', allow: ['ping'], tokenEnv: 'LIVE_MISSING_TOKEN' }],
  });
  const run = runMain(w, ['start', '--project', 'shop,ops', '--all'], { limits: { openingMs: 60000 } });
  await waitFor(() => ['shop', 'ops'].every((name) => run.proc.stdout.text.includes(`[${name}] Leave this running`)), 20000, 'both projects');
  const err = run.proc.stderr.text;
  assert.equal(err.split('KIND  STATUS').length, 2);
  assert.ok(err.startsWith(`${WARN}KIND  STATUS   NAME     DESCRIPTION  ALLOWED\n`), err);
  assert.match(err, rowRe('live', 'UP', 'shop/l1', 'shop live +1 rule'));
  assert.match(err, rowRe('live', 'UP', 'ops/l1', 'ops live +1 rule'));
  assert.match(err, rowRe('live', 'SKIPPED', 'ops/l2', 'LIVE_MISSING_TOKEN is not set'));
  assert.equal(err.split(' targets: ').length, 2);
  assert.ok(err.includes('\n\n3 targets: 2 up, 1 skipped\n\n'), err);
  // Every row of both projects comes before the summary, and the summary before the session lines of each.
  const at = err.indexOf('3 targets:');
  assert.ok(err.lastIndexOf('live  ') < at);
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

test('a stop while a target opens ends the table without a summary, and nothing opened keeps its old text', async () => {
  const w = await world({ live: [{ name: 'h1', description: 'held', allow: ['ping'], hold: true }] });
  const run = runMain(w, ['start', '--all'], { limits: { openingMs: 20 } });
  await waitFor(() => rowRe('live', 'OPENING', 'h1', 'held').test(run.proc.stderr.text), 20000, 'the OPENING row');
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  const err = run.proc.stderr.text;
  assert.ok(!/ targets?: /.test(err), err);
  assert.match(err, /^live  OPENING  h1    held\n\d\d:\d\d:\d\d {2}live {2}h1 {10}SKIPPED {11}stopped$/m);

  const none = await world({ live: [{ name: 'l2', allow: ['ping'], tokenEnv: 'LIVE_MISSING_TOKEN' }] });
  const empty = runMain(none, ['start', '--all']);
  assert.equal(await empty.done, 1);
  assert.match(empty.proc.stderr.text, rowRe('live', 'SKIPPED', 'l2', 'LIVE_MISSING_TOKEN is not set'));
  assert.match(empty.proc.stderr.text, /nothing could be opened/);
  assert.ok(!/ targets?: /.test(empty.proc.stderr.text));
});

test('a project that fails after the others finished their part ends the table without a summary', { skip: process.getuid?.() === 0 }, async () => {
  const w = await world({});
  writeProject(w, 'shop', { live: [{ name: 'l1', description: 'shop live', allow: ['ping'] }] });
  writeProject(w, 'ops', { slow: [{ name: 's1', description: 'slow box', allow: ['ping'] }] });
  const opsSession = sessionDir(withProject(w.env, 'ops'));
  const proc = fakeProcess();
  // ops ends on its own: once s1 is up, its session folder can no longer be written.
  proc.stderr.onWrite = (text) => {
    if (/^slow +UP +ops\/s1/m.test(text)) fs.chmodSync(opsSession, 0o500);
  };
  const run = runMain(w, ['start', '--project', 'shop,ops', '--all'], { process: proc, limits: { openingMs: 60000 } });
  try {
    // shop has written its session files, so its part of the table is done, before s1 opens.
    await waitFor(() => fs.existsSync(path.join(sessionDir(withProject(w.env, 'shop')), 'session.json')), 20000, 'shop to finish its part');
    gate.open = true;
    assert.equal(await run.done, 1);
  } finally {
    fs.chmodSync(opsSession, 0o700);
  }
  const err = proc.stderr.text;
  assert.match(err, rowRe('slow', 'UP', 'ops/s1', 'slow box +1 rule'));
  assert.match(err, /^\d\d:\d\d:\d\d {2}-- {4}ops +CLOSING +error: EACCES/m);
  assert.ok(!/ targets?: /.test(err), err);
});

test('--all-projects with one project that opens: the one hint for every project, and none of its own', async () => {
  const w = await world({});
  writeProject(w, 'shop', { live: [{ name: 'l1', description: 'shop live', allow: ['ping'] }] });
  writeProject(w, 'ops', { live: [{ name: 'l2', allow: ['ping'], tokenEnv: 'LIVE_MISSING_TOKEN' }] });
  const run = runMain(w, ['start', '--all-projects', '--all'], { limits: { openingMs: 60000 } });
  await waitFor(() => run.proc.stdout.text.includes('[shop] Leave this running'), 20000, 'shop to be ready');
  await waitFor(() => run.proc.stdout.text.includes('Connect your agent'), 20000, 'the hint');
  const out = run.proc.stdout.text;
  assert.equal(out.split('Connect your agent').length, 2, out);
  assert.ok(out.includes('Connect your agent (once): ksproxy mcp-template claude --all-projects\n'), out);
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});
