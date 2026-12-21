import test, { after, afterEach, beforeEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import net from 'node:net';
import { fileURLToPath } from 'node:url';
import { againControl, againKind } from './fixtures/kind-again.js';
import { KINDS } from '../src/kinds/index.js';
import { askCall } from '../src/broker.js';
import { askControl, startControlServer } from '../src/control.js';
import { reconnectCommand } from '../src/reconnect-cli.js';
import { stopSignals } from '../src/start.js';
import { callTool } from '../src/tools.js';
import {
  cleanupAll, fakeProcess, launch, makeWorld, ready, stopWith, waitFor,
} from './start-helpers.js';
import { NO_LATE_OPENING, rowRe } from './start-rows.js';
import { tempDir } from './temp.js';

// start keeps its whole selection as slots, one per selected target in selection order, and writes the session record
// in one place. These cases run start in-process with a test kind, agn, whose open can be refused for a bad token; the
// kind keeps the onRefused of each open in told, so that a test can refuse a target's credential as the mcp kind would.

const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const TWO = 'AGN_TWO_VALUE';
const TOKEN_REFUSED = 'the server refused the token';
const LIMIT = { timeout: 60000 };

// The kind also has sessionFiles, which writes AGN_FILE with the names of its open targets (none when no agn target is
// open) and keeps what it was given in filesSeen; warnings gives the WARN of the next open of a name, and signalsOf keeps
// the ctx.signal of each open. faults makes a step throw FAULT: open, record and close throw once (close before it
// returns a promise), files (sessionFiles) and closeAlways (close) throw while they are set, and long makes the next open fail with a reason of
// 5000 characters.
const AGN_FILE = 'agn-targets.txt';
const FAULT = 'fault-text-7731 at /made/up/place';
const told = {};
const filesSeen = [];
const warnings = new Map();
const signalsOf = {};
const faults = new Set();
const throwOnce = (step) => {
  if (!faults.has(step)) return;
  faults.delete(step);
  throw new Error(FAULT);
};
// More switches of faults, each for the next open or close: refuse makes the open call its ctx.onRefused with the reason
// of a refused token before it returns; deaf makes the open wait for gates.open, whatever its signal does (gates.open(true)
// lets it open, gates.open(false) makes it fail), and with sayLate it calls ctx.say once it is let go, and with throwLate it
// throws FAULT once it is let go; slowClose makes the close wait for gates.close. events keeps, in order,
// each call that ended (['call', NAME]) and each close (['close', NAME]). deafCall, while it is set, gives a call no signal.
const gates = { open: null, close: null };
const events = [];
const gate = (name) => new Promise((resolve) => {
  gates[name] = (value) => {
    gates[name] = null;
    resolve(value);
  };
});
const base = againKind('agn');
const agn = {
  ...base,
  async open(target, ctx) {
    told[target.name] = ctx.onRefused;
    (signalsOf[target.name] ??= []).push(ctx.signal);
    throwOnce('open');
    if (faults.delete('long')) return { ok: false, error: 'x'.repeat(5000) };
    if (faults.delete('deaf')) {
      const go = await gate('open');
      if (faults.delete('sayLate')) ctx.say('a late word of the kind');
      throwOnce('throwLate');
      if (!go) return { ok: false, error: 'the late open failed' };
    }
    const r = await base.open(target, ctx);
    if (faults.delete('refuse')) ctx.onRefused(TOKEN_REFUSED);
    return r.ok && warnings.has(target.name) ? { ...r, warn: warnings.get(target.name) } : r;
  },
  record(opened, ctx) {
    throwOnce('record');
    return base.record(opened, ctx);
  },
  close(opened, ctx) {
    if (faults.has('closeAlways')) throw new Error(FAULT);
    throwOnce('close');
    if (!faults.delete('slowClose')) {
      events.push(['close', opened.target.name]);
      return base.close(opened, ctx);
    }
    return gate('close').then(() => {
      events.push(['close', opened.target.name]);
      return base.close(opened, ctx);
    });
  },
  async perform(target, decision, ctx) {
    // deafCall: the call does not see its signal, so neither the cut nor a stop ends its wait.
    const r = await base.perform(target, decision, faults.has('deafCall') ? { ...ctx, signal: undefined } : ctx);
    events.push(['call', target.name]);
    return r;
  },
  sessionFiles(entries) {
    if (faults.has('files')) throw new Error(FAULT);
    const names = entries.map((o) => o.target.name);
    filesSeen.push({ names, a1: entries.find((o) => o.target.name === 'a1')?.again.nonce });
    return names.length === 0 ? [] : [{ name: AGN_FILE, text: `${names.join('\n')}\n` }];
  },
};
KINDS.push(agn);

after(() => cleanupAll());
// Every start of a test is stopped when the test ends, also when it failed, so that one failure stays one failure.
const runs = new Set();
afterEach(async () => {
  againControl.letOpen();
  againControl.letProbes();
  againControl.letCalls();
  gates.open?.(false);
  gates.close?.();
  for (const run of runs) {
    run.proc.emit('SIGINT');
    await run.done.catch(() => {});
  }
  runs.clear();
});
beforeEach(() => {
  againControl.reset();
  faults.clear();
  filesSeen.length = 0;
  events.length = 0;
  warnings.clear();
  for (const name of Object.keys(signalsOf)) delete signalsOf[name];
});

// The world of makeWorld (ssh web1, or the ssh targets given) with the agn targets given; extraEnv sets the variables, and
// top adds keys at the top of the inventory.
async function world(targets, extraEnv = {}, { ssh, top = {} } = {}) {
  const w = await makeWorld({ ...(ssh === undefined ? {} : { ssh }), extraEnv: { NO_COLOR: '1', ...extraEnv } });
  const file = path.join(w.env[CONFIG_KEY], 'inventory.json');
  const inventory = JSON.parse(fs.readFileSync(file, 'utf8'));
  inventory.agn = targets;
  fs.writeFileSync(file, JSON.stringify({ ...inventory, ...top }));
  w.callSocket = path.join(w.socketDir, 'call-sock');
  w.controlSocket = path.join(w.socketDir, 'ctl-sock');
  return w;
}

const target = (name, more = {}) => ({ name, description: `the ${name} box`, allow: ['ping'], ...more });
const needing = (name) => target(name, { tokenEnv: TWO, needs: true });
const tracked = (run) => {
  runs.add(run);
  return run;
};
const begin = (w, host = {}) => tracked(launch(w, { all: true }, { limits: { followMs: 50, ...NO_LATE_OPENING }, ...host }));
const sessionOf = (w) => JSON.parse(fs.readFileSync(path.join(w.sessionDir, 'session.json'), 'utf8'));
const agentMd = (w) => fs.readFileSync(path.join(w.sessionDir, 'AGENT.md'), 'utf8');
const auditOf = (w) => fs.readFileSync(w.auditLog, 'utf8').trim().split('\n').map((line) => JSON.parse(line));
const ask = (w, name) => askCall(w.callSocket, {
  kind: 'agn', name, input: 'ping', timeoutSeconds: 5,
}, 10000, 'agn');
const notOpen = (name) => ({ text: `REFUSED (agn ${name}): this target is not open in the session`, isError: true });
const inode = (w, name) => fs.statSync(path.join(w.sessionDir, name)).ino;

test('session.json lists the whole selection in selected, in selection order, and a skipped target is in no record', LIMIT, async () => {
  const w = await world([needing('a2'), target('a1'), target('a3')], { [TWO]: 'bad-value' });
  const run = begin(w);
  await ready(run);
  assert.match(run.proc.stderr.text, rowRe('agn', 'SKIPPED', 'a2', 'the a2 box +the token was refused'));
  const session = sessionOf(w);
  assert.deepEqual(session.selected, [
    { kind: 'ssh', name: 'web1' }, { kind: 'agn', name: 'a2' }, { kind: 'agn', name: 'a1' }, { kind: 'agn', name: 'a3' },
  ]);
  assert.deepEqual(Object.keys(session).filter((key) => key !== 'processStartedAt'), [
    'version', 'pid', 'startedAt', 'callGo', 'targets', 'selected',
  ]);
  // The records are those of the open targets, in selection order; the skipped one is in none of them.
  assert.deepEqual(session.targets.map((t) => [t.kind, t.name, t.state]), [['ssh', 'web1', 'up'], ['agn', 'a1', 'up'], ['agn', 'a3', 'up']]);
  const started = auditOf(w).find((entry) => entry.event === 'session_start');
  assert.deepEqual(started.targets.map((t) => t.name), ['web1', 'a1', 'a3']);
  const md = agentMd(w);
  assert.ok(!md.includes('a2'));
  assert.ok(md.indexOf('`a1`') < md.indexOf('`a3`'));
  // The call service holds the open targets only.
  assert.deepEqual(await ask(w, 'a2'), notOpen('a2'));
  const nonce = againControl.opened.find((o) => o.name === 'a1').nonce;
  assert.deepEqual(await ask(w, 'a1'), { text: `exit code: 0\n--- stdout ---\na1 reached ${nonce}`, isError: false });
  // The health loop probes the open targets on each round, and never the skipped one.
  const probed = (name) => againControl.probes.filter((p) => p.name === name).length;
  await waitFor(() => probed('a1') >= 2 && probed('a3') >= 2, 20000, 'two health rounds');
  assert.equal(probed('a2'), 0);
  assert.equal(await stopWith(run), 0);
});

test('the call service starts when a brokered target is selected, also when none of them opened', LIMIT, async () => {
  const w = await world([needing('a1'), needing('a2')], { [TWO]: 'bad-value' });
  const run = begin(w);
  await ready(run);
  assert.ok(fs.statSync(w.callSocket).isSocket());
  assert.doesNotMatch(run.proc.stderr.text, /calls are off/);
  const session = sessionOf(w);
  assert.deepEqual(session.targets.map((t) => t.name), ['web1']);
  assert.deepEqual(session.selected.map((t) => t.name), ['web1', 'a1', 'a2']);
  assert.deepEqual(await ask(w, 'a1'), notOpen('a1'));
  assert.equal(await stopWith(run), 0);
  assert.equal(fs.existsSync(w.callSocket), false);
});

test('a refusal writes session.json and AGENT.md again through the one writer, and not the files of the kinds', LIMIT, async () => {
  const w = await world([target('a1'), target('a3')]);
  const run = begin(w);
  await ready(run);
  const before = sessionOf(w);
  const md = agentMd(w);
  const nodes = { agent: inode(w, 'AGENT.md'), ssh: inode(w, 'ssh_config') };
  told.a1(TOKEN_REFUSED);
  const now = sessionOf(w);
  const expected = structuredClone(before);
  expected.targets[1].state = 'down';
  expected.targets[1].reason = TOKEN_REFUSED;
  assert.deepEqual(now, expected);
  assert.notEqual(inode(w, 'AGENT.md'), nodes.agent, 'AGENT.md is written again');
  assert.equal(agentMd(w), md);
  assert.equal(inode(w, 'ssh_config'), nodes.ssh, 'the files of the kinds are not written again');
  assert.equal(run.proc.stderr.text.split('\n').filter((line) => /agn +a1 +DOWN +the server refused the token$/.test(line)).length, 1);
  assert.equal(await stopWith(run), 0);
});

test('nothing is written once a stop began: a stop while the session is written leaves no record behind', LIMIT, async () => {
  const w = await world([target('a1')]);
  const proc = fakeProcess();
  // The WARN of the call service that could not start cannot be written: the run stops there, before the record.
  proc.stderr.onWrite = (text) => {
    if (text.includes('calls are off')) throw new Error('EPIPE');
  };
  const run = begin(w, { process: proc, startCallServer: async () => { throw new Error('no socket for you'); } });
  assert.equal(await run.done, 0);
  for (const name of ['session.json', 'AGENT.md', 'ssh_config']) {
    assert.equal(fs.existsSync(path.join(w.sessionDir, name)), false, name);
  }
});

// The reconnect of one target: the control socket of start, s/ctl-sock, takes { "reconnect": NAME } and answers with
// messages, then the end.

const C12 = 'the owner asked to connect this target again';
const C13 = 'this target is being connected again by the owner; try again in a moment';
const C17 = 'reconnect is off: the control socket could not be opened';
const AGN_DOWN = 'agn target is down';
const fakeSecretCmd = fileURLToPath(new URL('./fixtures/fake-secret-cmd.js', import.meta.url));
const mcpStandIn = fileURLToPath(new URL('./fixtures/mcp-server.js', import.meta.url));

// start is ready and its control socket listens.
async function readyAll(run, w) {
  await ready(run);
  await waitFor(() => fs.existsSync(w.controlSocket), 20000, 'the control socket');
}
// One request on the control socket: the messages before the end, and how it ended.
async function reconnect(w, name) {
  const messages = [];
  const result = await askControl(w.controlSocket, name, (message) => messages.push(message));
  return { messages, result };
}
const nonces = (name) => againControl.opened.filter((o) => o.name === name).map((o) => o.nonce);
const closedOf = (name) => againControl.closed.filter((o) => o.name === name).map((o) => o.nonce);
const recordOf = (w, name) => sessionOf(w).targets.find((t) => t.name === name);
const reached = (name, nonce) => ({ text: `exit code: 0\n--- stdout ---\n${name} reached ${nonce}`, isError: false });
const linesOf = (text, re) => text.split('\n').filter((line) => re.test(line));
const probesOf = (name, nonce) => againControl.probes.filter((p) => p.name === name && (nonce === undefined || p.nonce === nonce)).length;
// The open of name began and waits (a name of againControl.slow leaves the set when its open begins).
const openWaits = (name) => waitFor(() => !againControl.slow.has(name), 20000, `the open of ${name} to wait`);

test('reconnect: the target is closed and opened again, one result line, and the record, the files and the calls follow', LIMIT, async () => {
  const w = await world([target('a1'), target('a2')]);
  const run = begin(w);
  await readyAll(run, w);
  assert.equal(fs.statSync(w.controlSocket).mode & 0o777, 0o600);
  const [first] = nonces('a1');
  const before = sessionOf(w);
  const sshNode = inode(w, 'ssh_config');
  filesSeen.length = 0;
  const auditBefore = auditOf(w).length;
  const errBefore = run.proc.stderr.text.length;

  assert.deepEqual(await reconnect(w, 'a1'), { messages: [{ line: 'agn a1 UP' }], result: { end: 0 } });
  const [, second] = nonces('a1');
  assert.ok(second !== undefined && second !== first);
  assert.deepEqual(againControl.closed, [{ name: 'a1', nonce: first }]);
  // The audit log: the owner's request, then the lines of an open; the terminal shows the request as REOPEN, first.
  const added = auditOf(w).slice(auditBefore);
  assert.deepEqual(added.map((e) => [e.event, e.kind, e.target, e.message]), [
    ['target_reconnect', 'agn', 'a1', C12],
    ['target_opening', 'agn', 'a1', 'a live object'],
    ['target_up', 'agn', 'a1', undefined],
  ]);
  // On the screen every line of a reconnect is a log line: no OPENING (agn is not slow, and the connection is only in the
  // audit log), and UP with the description and the count.
  const said = run.proc.stderr.text.slice(errBefore);
  assert.match(said, new RegExp(`^\\d\\d:\\d\\d:\\d\\d  agn +a1 +REOPEN +${C12}\n[^\n]*agn +a1 +UP +the a1 box, 1 rule\n$`));
  // The record: the same session, a1 made again from the new entry.
  assert.deepEqual(sessionOf(w), before);
  assert.equal(inode(w, 'ssh_config'), sshNode, 'only the files of the kind of the target are written again');
  assert.deepEqual(filesSeen.map((f) => [f.names, f.a1]), [[['a1', 'a2'], second]]);
  assert.deepEqual(await ask(w, 'a1'), reached('a1', second));
  // The health loop walks the slots on each round: it probes the new entry.
  await waitFor(() => probesOf('a1', second) >= 1, 20000, 'a probe of the new entry');
  assert.equal(await stopWith(run), 0);
  assert.deepEqual(closedOf('a1'), [first, second]);
});

test('reconnect: the WARN of an open replaces UP in the result line', LIMIT, async () => {
  const w = await world([target('a1')]);
  const run = begin(w);
  await readyAll(run, w);
  warnings.set('a1', 'the server is old');
  assert.deepEqual(await reconnect(w, 'a1'), { messages: [{ line: 'agn a1 WARN the server is old' }], result: { end: 0 } });
  assert.match(run.proc.stderr.text, /agn +a1 +WARN +the server is old\n/);
  assert.equal(recordOf(w, 'a1').state, 'up');
  assert.equal(await stopWith(run), 0);
});

test('reconnect: a target skipped at start opens, in selection order; a failed reconnect leaves it out again', LIMIT, async () => {
  const w = await world([target('a1'), needing('a2')], { [TWO]: 'bad-value' });
  const run = begin(w);
  await readyAll(run, w);
  assert.match(run.proc.stderr.text, rowRe('agn', 'SKIPPED', 'a2', 'the a2 box +the token was refused'));
  assert.deepEqual(sessionOf(w).targets.map((t) => t.name), ['web1', 'a1']);
  assert.ok(!agentMd(w).includes('a2'));
  assert.deepEqual(await ask(w, 'a2'), notOpen('a2'));

  againControl.good = 'bad-value';
  assert.deepEqual(await reconnect(w, 'a2'), { messages: [{ line: 'agn a2 UP' }], result: { end: 0 } });
  const [nonce] = nonces('a2');
  assert.deepEqual(sessionOf(w).targets.map((t) => [t.name, t.state]), [['web1', 'up'], ['a1', 'up'], ['a2', 'up']]);
  const md = agentMd(w);
  assert.ok(md.indexOf('`a1`') < md.indexOf('`a2`') && md.includes('`a2`'));
  assert.equal(fs.readFileSync(path.join(w.sessionDir, AGN_FILE), 'utf8'), 'a1\na2\n');
  assert.deepEqual(await ask(w, 'a2'), reached('a2', nonce));
  await waitFor(() => probesOf('a2', nonce) >= 1, 20000, 'a probe of a2');

  againControl.good = 'good-value';
  assert.deepEqual(await reconnect(w, 'a2'), { messages: [{ line: 'agn a2 SKIPPED the token was refused' }], result: { end: 1 } });
  assert.deepEqual(closedOf('a2'), [nonce]);
  assert.deepEqual(sessionOf(w).targets.map((t) => t.name), ['web1', 'a1']);
  assert.ok(!agentMd(w).includes('a2'));
  assert.equal(fs.readFileSync(path.join(w.sessionDir, AGN_FILE), 'utf8'), 'a1\n');
  assert.deepEqual(await ask(w, 'a2'), notOpen('a2'));
  assert.deepEqual(sessionOf(w).selected.map((t) => t.name), ['web1', 'a1', 'a2']);
  assert.equal(await stopWith(run), 0);
});

test('reconnect: an open target whose reconnect fails leaves the record, the files of its kind, the calls and the health loop', LIMIT, async () => {
  const w = await world([needing('a1')], { [TWO]: 'good-value' });
  const run = begin(w);
  await readyAll(run, w);
  const [nonce] = nonces('a1');
  assert.equal(fs.readFileSync(path.join(w.sessionDir, AGN_FILE), 'utf8'), 'a1\n');
  againControl.good = 'other-value';
  assert.deepEqual(await reconnect(w, 'a1'), { messages: [{ line: 'agn a1 SKIPPED the token was refused' }], result: { end: 1 } });
  assert.deepEqual(closedOf('a1'), [nonce]);
  assert.deepEqual(sessionOf(w).targets.map((t) => t.name), ['web1']);
  assert.ok(!agentMd(w).includes('a1'));
  // The kind gives no file once none of its targets is open, and the old file goes.
  assert.equal(fs.existsSync(path.join(w.sessionDir, AGN_FILE)), false);
  assert.deepEqual(filesSeen.at(-1), { names: [], a1: undefined });
  assert.deepEqual(await ask(w, 'a1'), notOpen('a1'));
  // It can be connected again.
  againControl.good = 'good-value';
  assert.deepEqual(await reconnect(w, 'a1'), { messages: [{ line: 'agn a1 UP' }], result: { end: 0 } });
  assert.equal(await stopWith(run), 0);
});

test('reconnect: a target that left the record after a failed reconnect is passed over by the health loop', LIMIT, async () => {
  const w = await world([needing('a1'), target('a3')], { [TWO]: 'good-value' });
  const run = begin(w);
  await readyAll(run, w);
  againControl.good = 'other-value';
  assert.equal((await reconnect(w, 'a1')).result.end, 1);
  const probed = probesOf('a1');
  const rounds = probesOf('a3') + 3;
  await waitFor(() => probesOf('a3') >= rounds, 20000, 'three health rounds');
  assert.equal(probesOf('a1'), probed);
  assert.equal(await stopWith(run), 0);
});

test('reconnectCommand: the abort of its signal while the open waits ends it with 1 and no line, and the open goes on', LIMIT, async () => {
  const w = await world([target('a1')]);
  const run = begin(w);
  await readyAll(run, w);
  againControl.slow.add('a1');
  const controller = new AbortController();
  const lines = [];
  const ctx = { out: (text) => lines.push(text), err: (text) => lines.push(text) };
  const first = reconnectCommand({ project: null, named: false, rest: ['a1'] }, w.env, ctx, { signal: controller.signal });
  await openWaits('a1');
  controller.abort();
  assert.equal(await first, 1);
  assert.deepEqual(lines, []);
  againControl.letOpen();
  await waitFor(() => recordOf(w, 'a1')?.state === 'up', 20000, 'the open that the abort left going on');
  assert.equal(await stopWith(run), 0);
});

test('reconnect: a name that is not selected is refused, and nothing is opened or closed', LIMIT, async () => {
  const w = await world([target('a1'), target('a2')]);
  const run = tracked(launch(w, { named: { ssh: ['web1'], agn: ['a1'] } }, { limits: { followMs: 50 } }));
  await readyAll(run, w);
  assert.deepEqual(sessionOf(w).selected.map((t) => t.name), ['web1', 'a1']);
  for (const name of ['a2', 'zz', 'constructor']) {
    assert.deepEqual(await reconnect(w, name), { messages: [{ error: `${name} is not part of the running session` }], result: { end: 1 } });
  }
  assert.deepEqual(againControl.opened.map((o) => o.name), ['a1']);
  assert.deepEqual(againControl.closed, []);
  assert.ok(!auditOf(w).some((e) => e.event === 'target_reconnect'));
  assert.equal(await stopWith(run), 0);
});

test('a name is one target: an inventory with ssh web1 and agn web1 does not load, so start never has two slots of one name', LIMIT, async () => {
  const w = await world([target('web1')]);
  const run = begin(w);
  assert.equal(await run.done, 1);
  assert.match(run.proc.stderr.text, /agn "web1": name: duplicate name: "ssh" already has a target of this name/);
  assert.deepEqual(againControl.opened, []);
});

test('a call during a reconnect is refused at once', LIMIT, async () => {
  const w = await world([target('a1'), target('a2')]);
  const run = begin(w);
  await readyAll(run, w);
  const before = recordOf(w, 'a1');
  againControl.slow.add('a1');
  const pending = reconnect(w, 'a1');
  await openWaits('a1');
  // The record says connecting while the target is connected again; nothing else of it changes.
  assert.deepEqual(recordOf(w, 'a1'), { ...before, state: 'connecting' });
  const starts = auditOf(w).filter((e) => e.event === 'call_start').length;
  assert.deepEqual(await ask(w, 'a1'), { text: `REFUSED (agn a1): ${C13}`, isError: true });
  const refused = auditOf(w).filter((e) => e.event === 'call' && e.target === 'a1');
  assert.equal(refused.length, 1);
  assert.equal(refused[0].decision, 'refused');
  assert.equal(refused[0].short, 'target reconnecting');
  assert.equal(refused[0].reason, C13);
  assert.equal(auditOf(w).filter((e) => e.event === 'call_start').length, starts);
  assert.equal(againControl.calls.length, 0);
  // Another target runs as usual.
  assert.deepEqual(await ask(w, 'a2'), reached('a2', nonces('a2')[0]));
  againControl.letOpen();
  assert.deepEqual(await pending, { messages: [{ line: 'agn a1 UP' }], result: { end: 0 } });
  assert.deepEqual(recordOf(w, 'a1'), before);
  assert.deepEqual(await ask(w, 'a1'), reached('a1', nonces('a1')[1]));
  assert.equal(await stopWith(run), 0);
});

test('the health check leaves a reconnecting target alone, then checks its new entry', LIMIT, async () => {
  const w = await world([target('a1'), target('a2')]);
  const run = begin(w);
  await readyAll(run, w);
  againControl.slow.add('a1');
  const pending = reconnect(w, 'a1');
  await openWaits('a1');
  const probed = probesOf('a1');
  const rounds = probesOf('a2') + 3;
  await waitFor(() => probesOf('a2') >= rounds, 20000, 'three health rounds');
  assert.equal(probesOf('a1'), probed, 'no probe of a connecting target');
  againControl.letOpen();
  assert.equal((await pending).result.end, 0);
  const [, second] = nonces('a1');
  await waitFor(() => probesOf('a1', second) >= 1, 20000, 'a probe of the new entry');
  againControl.probe = 'down';
  await waitFor(() => /agn +a1 +DOWN/.test(run.proc.stderr.text), 20000, 'a DOWN line');
  const more = probesOf('a1', second) + 2;
  await waitFor(() => probesOf('a1', second) >= more, 20000, 'two more rounds');
  assert.deepEqual(linesOf(run.proc.stderr.text, /agn +a1 +DOWN/).map((line) => line.replace(/^.*DOWN +/, '')), [AGN_DOWN]);
  againControl.probe = 'up';
  assert.equal(await stopWith(run), 0);
});

test('a second reconnect of the same target is refused; a reconnect of another target runs at the same time', LIMIT, async () => {
  const w = await world([target('a1'), target('a2')]);
  const run = begin(w);
  await readyAll(run, w);
  const before = sessionOf(w);
  againControl.slow.add('a1');
  const first = reconnect(w, 'a1');
  await openWaits('a1');
  assert.deepEqual(await reconnect(w, 'a1'), { messages: [{ error: 'a1 is being connected again already' }], result: { end: 1 } });
  assert.deepEqual(await reconnect(w, 'a2'), { messages: [{ line: 'agn a2 UP' }], result: { end: 0 } });
  assert.deepEqual(sessionOf(w).targets.map((t) => [t.name, t.state]), [['web1', 'up'], ['a1', 'connecting'], ['a2', 'up']]);
  againControl.letOpen();
  assert.deepEqual(await first, { messages: [{ line: 'agn a1 UP' }], result: { end: 0 } });
  assert.deepEqual(sessionOf(w), before);
  assert.equal(nonces('a1').length, 2);
  assert.equal(nonces('a2').length, 2);
  assert.equal(auditOf(w).filter((e) => e.event === 'target_reconnect').length, 2);
  assert.deepEqual(await ask(w, 'a1'), reached('a1', nonces('a1')[1]));
  assert.deepEqual(await ask(w, 'a2'), reached('a2', nonces('a2')[1]));
  assert.equal(await stopWith(run), 0);
});

test('no other target is touched by a reconnect', LIMIT, async () => {
  const sshLog = path.join(tempDir('ksp-again-'), 'ssh.log');
  const w = await world([target('a1'), target('a2')], { [['KSPROXY', 'FAKE', 'SSH', 'LOG'].join('_')]: sshLog });
  const run = begin(w);
  await readyAll(run, w);
  // The ssh runs that open or close the connection of web1: its master, and -O exit.
  const sshOpenClose = () => fs.readFileSync(sshLog, 'utf8').trim().split('\n').map((line) => JSON.parse(line))
    .filter((argv) => argv.includes('-M') || argv.includes('exit')).length;
  const opensAndCloses = sshOpenClose();
  assert.ok(opensAndCloses >= 1);
  const before = sessionOf(w);
  const [a2Nonce] = nonces('a2');
  const auditBefore = auditOf(w).length;
  const errBefore = run.proc.stderr.text.length;
  assert.equal((await reconnect(w, 'a1')).result.end, 0);
  assert.deepEqual(againControl.closed.map((o) => o.name), ['a1']);
  assert.deepEqual(nonces('a2'), [a2Nonce]);
  assert.equal(sshOpenClose(), opensAndCloses);
  assert.deepEqual(linesOf(run.proc.stderr.text.slice(errBefore), /\b(a2|web1)\b/), []);
  assert.deepEqual(auditOf(w).slice(auditBefore).filter((e) => e.target !== 'a1'), []);
  const after = sessionOf(w);
  for (const name of ['web1', 'a2']) {
    assert.deepEqual(after.targets.find((t) => t.name === name), before.targets.find((t) => t.name === name), name);
  }
  assert.deepEqual(await ask(w, 'a2'), reached('a2', a2Nonce));
  assert.equal(await stopWith(run), 0);
});

test('the session serves the same targets at the same addresses after a reconnect of each target', LIMIT, async () => {
  const w = await world([target('a1')]);
  const run = begin(w);
  await readyAll(run, w);
  const before = sessionOf(w);
  const files = () => ['ssh_config', 'AGENT.md', 'mcp.json'].map((name) => fs.readFileSync(path.join(w.sessionDir, name), 'utf8'));
  const texts = files();
  const sshNode = inode(w, 'ssh_config');
  assert.deepEqual(await reconnect(w, 'a1'), { messages: [{ line: 'agn a1 UP' }], result: { end: 0 } });
  assert.deepEqual(await reconnect(w, 'web1'), { messages: [{ line: 'ssh web1 UP' }], result: { end: 0 } });
  assert.notEqual(inode(w, 'ssh_config'), sshNode, 'ssh_config is written again for web1');
  // selected, the order of targets, every allow list, the socket of web1, pid, startedAt and processStartedAt.
  assert.deepEqual(sessionOf(w), before);
  assert.deepEqual(files(), texts);
  assert.ok(fs.existsSync(before.targets[0].socket), 'the connection of web1 is open again at the same socket');
  assert.equal(await stopWith(run), 0);
});

test('ksproxy never reconnects by itself: not after a DOWN of the health check, not after a refused credential', LIMIT, async () => {
  const w = await world([target('a1'), target('a2')]);
  const run = begin(w);
  await readyAll(run, w);
  againControl.probe = 'down';
  const rounds = probesOf('a1') + 10;
  await waitFor(() => probesOf('a1') >= rounds, 30000, 'ten health rounds');
  told.a2(TOKEN_REFUSED);
  const more = probesOf('a1') + 3;
  await waitFor(() => probesOf('a1') >= more, 20000, 'three more rounds');
  againControl.probe = 'up';
  assert.deepEqual(againControl.opened.map((o) => o.name), ['a1', 'a2']);
  assert.deepEqual(againControl.closed, []);
  const entries = auditOf(w);
  const readyAt = entries.findIndex((e) => e.event === 'session_start');
  assert.deepEqual(entries.slice(readyAt).filter((e) => e.event === 'target_reconnect' || e.event === 'target_opening'), []);
  assert.equal(await stopWith(run), 0);
});

test('plan 3 together with a reconnect: the new entry is up, and a refusal of an old entry changes nothing', LIMIT, async () => {
  const w = await world([target('a1'), target('a2')]);
  const run = begin(w);
  await readyAll(run, w);
  const original = recordOf(w, 'a1');
  told.a1(TOKEN_REFUSED);
  assert.deepEqual(recordOf(w, 'a1'), { ...original, state: 'down', reason: TOKEN_REFUSED });
  assert.deepEqual(await reconnect(w, 'a1'), { messages: [{ line: 'agn a1 UP' }], result: { end: 0 } });
  assert.deepEqual(recordOf(w, 'a1'), original);
  const [, second] = nonces('a1');
  await waitFor(() => probesOf('a1', second) >= 1, 20000, 'the health item checked again');

  // The refusal of the second entry, which did not refuse, then a third entry: the refusal of the second one is retired.
  const told2 = told.a1;
  assert.equal((await reconnect(w, 'a1')).result.end, 0);
  const [, , third] = nonces('a1');
  const sessionNode = inode(w, 'session.json');
  const errBefore = run.proc.stderr.text.length;
  const auditBefore = auditOf(w).length;
  told2(TOKEN_REFUSED);
  assert.equal(run.proc.stderr.text.length, errBefore, 'no line');
  assert.equal(auditOf(w).length, auditBefore);
  assert.equal(inode(w, 'session.json'), sessionNode, 'no write');
  assert.deepEqual(recordOf(w, 'a1'), original);
  const now = probesOf('a1', third) + 2;
  await waitFor(() => probesOf('a1', third) >= now, 20000, 'the new entry still checked');
  assert.deepEqual(await ask(w, 'a1'), reached('a1', third));
  assert.equal(await stopWith(run), 0);
});

test('the call service starts with every brokered target skipped, and serves one that a reconnect opens', LIMIT, async () => {
  const w = await world([needing('a1'), needing('a2')], { [TWO]: 'bad-value' });
  const run = begin(w);
  await readyAll(run, w);
  assert.deepEqual(await ask(w, 'a1'), notOpen('a1'));
  againControl.good = 'bad-value';
  assert.deepEqual(await reconnect(w, 'a1'), { messages: [{ line: 'agn a1 UP' }], result: { end: 0 } });
  assert.deepEqual(await ask(w, 'a1'), reached('a1', nonces('a1')[0]));
  assert.deepEqual(await ask(w, 'a2'), notOpen('a2'));
  assert.equal(await stopWith(run), 0);
});

test('start with nothing opened ends as before and opens no control socket', LIMIT, async () => {
  const w = await world([needing('a1')], { [TWO]: 'bad-value' }, { ssh: [] });
  let asked = 0;
  const run = begin(w, {
    startControlServer: (options) => {
      asked += 1;
      return startControlServer(options);
    },
  });
  assert.equal(await run.done, 1);
  assert.match(run.proc.stderr.text, /nothing could be opened\n$/);
  assert.equal(asked, 0);
  assert.equal(fs.existsSync(w.controlSocket), false);
});

test('a reconnect-shaped line on the call socket is an unreadable call, and nothing is opened or closed', LIMIT, async () => {
  const w = await world([target('a1')]);
  const run = begin(w);
  await readyAll(run, w);
  const answer = await new Promise((resolve) => {
    const conn = net.connect(w.callSocket);
    let text = '';
    conn.setEncoding('utf8');
    conn.on('data', (chunk) => { text += chunk; });
    conn.on('error', () => {});
    conn.on('close', () => resolve(text));
    conn.write(`${JSON.stringify({ reconnect: 'a1' })}\n`);
  });
  assert.deepEqual(JSON.parse(answer.trim().split('\n').at(-1)), { text: 'REFUSED: the call could not be read', isError: true });
  assert.deepEqual(againControl.opened.map((o) => o.name), ['a1']);
  assert.deepEqual(againControl.closed, []);
  assert.ok(!auditOf(w).some((e) => e.event === 'target_reconnect'));
  assert.equal(await stopWith(run), 0);
});

test('when the control socket cannot be opened, start says so after READY and runs on', LIMIT, async () => {
  const w = await world([target('a1')]);
  const recordFirst = [];
  const run = begin(w, {
    startControlServer: async () => {
      recordFirst.push(fs.existsSync(path.join(w.sessionDir, 'session.json')));
      throw new Error('no socket here');
    },
  });
  await ready(run);
  await waitFor(() => run.proc.stderr.text.includes(C17), 20000, 'the line about the control socket');
  assert.equal(linesOf(run.proc.stderr.text, /reconnect is off/).length, 1);
  assert.deepEqual(recordFirst, [true], 'the control server starts once, after the first session record');
  assert.ok(!run.proc.stderr.text.includes('no socket here'));
  assert.deepEqual(await ask(w, 'a1'), reached('a1', nonces('a1')[0]));
  assert.equal(fs.existsSync(w.controlSocket), false);
  assert.equal(await stopWith(run), 0);
});

test('a reconnect takes a value that a variable gave at start, runs the command of another value again, and never shows either', LIMIT, async () => {
  const VALUE = 'good-value';
  const CMD = 'AGN_CMD_VALUE';
  const envFile = path.join(tempDir('ksp-again-'), 'command-ran.json');
  const w = await world([needing('a1'), target('a2', { tokenEnv: CMD, needs: true })], {
    [TWO]: VALUE, FAKE_SECRET_OUT: Buffer.from(VALUE).toString('base64'), FAKE_SECRET_ENV_FILE: envFile,
  }, { top: { secrets: { [CMD]: { command: [process.execPath, fakeSecretCmd] } } } });
  const run = begin(w);
  await readyAll(run, w);
  assert.deepEqual(sessionOf(w).targets.map((t) => t.name), ['web1', 'a1', 'a2']);
  assert.ok(fs.existsSync(envFile), 'the command ran at start');
  fs.rmSync(envFile);
  const answers = [];
  answers.push(await reconnect(w, 'a1'));
  assert.equal(fs.existsSync(envFile), false, 'the reconnect of a1 ran no command');
  answers.push(await reconnect(w, 'a2'));
  assert.deepEqual(answers, [
    { messages: [{ line: 'agn a1 UP' }], result: { end: 0 } },
    { messages: [{ line: 'agn a2 UP' }], result: { end: 0 } },
  ]);
  assert.ok(fs.existsSync(envFile), 'the reconnect of a2 ran the command again');
  assert.deepEqual(againControl.secretLengths.filter((s) => s.name === 'a1').map((s) => s.length), [VALUE.length, VALUE.length]);
  assert.equal(await stopWith(run), 0);
  const seen = [
    JSON.stringify(answers), run.proc.stdout.text, run.proc.stderr.text, fs.readFileSync(w.auditLog, 'utf8'),
    ...fs.readdirSync(w.sessionDir).map((name) => fs.readFileSync(path.join(w.sessionDir, name), 'utf8')),
  ];
  for (const text of seen) assert.ok(!text.includes(VALUE));
});

test('reconnect: the tools file of mcp goes when the only mcp target fails its reconnect', LIMIT, async () => {
  const dir = tempDir('ksp-again-');
  const toolsFile = path.join(dir, 'tools.json');
  const options = path.join(dir, 'server.json');
  fs.writeFileSync(toolsFile, JSON.stringify([{ name: 'get_issue', description: 'Get one issue', inputSchema: { type: 'object', properties: {} } }]));
  fs.writeFileSync(options, JSON.stringify({ toolsFile }));
  const m1 = {
    name: 'm1', command: [process.execPath, mcpStandIn, `@${options}`], description: 'm1 server', allow: ['get_issue'],
  };
  const w = await world([target('a1')], {}, { top: { mcp: [m1] } });
  const run = begin(w);
  await readyAll(run, w);
  const tools = path.join(w.sessionDir, 'mcp-tools.json');
  assert.ok(fs.existsSync(tools));
  fs.writeFileSync(toolsFile, 'not a list');
  assert.deepEqual(await reconnect(w, 'm1'), {
    messages: [{ line: 'mcp m1 SKIPPED the MCP server failed; its last lines are in the start terminal' }], result: { end: 1 },
  });
  assert.equal(fs.existsSync(tools), false);
  assert.deepEqual(sessionOf(w).targets.map((t) => t.name), ['web1', 'a1']);
  assert.equal(await stopWith(run), 0);
});

test('the stop signal of an entry that a reconnect closed, and of an open that failed, is dropped: only the signal of the open entry fires at the stop', LIMIT, async () => {
  const w = await world([needing('a1')], { [TWO]: 'good-value' });
  const run = begin(w);
  await readyAll(run, w);
  againControl.good = 'other-value';
  assert.equal((await reconnect(w, 'a1')).result.end, 1);
  againControl.good = 'good-value';
  assert.equal((await reconnect(w, 'a1')).result.end, 0);
  const [old, failed, now] = signalsOf.a1;
  assert.equal(await stopWith(run), 0);
  assert.deepEqual([old.aborted, failed.aborted, now.aborted], [false, false, true]);
});

test('the result line is clipped: a reason of 5000 characters gives a line of at most 2000 characters, then the end', LIMIT, async () => {
  const w = await world([target('a1')]);
  const run = begin(w);
  await readyAll(run, w);
  faults.add('long');
  const { messages, result } = await reconnect(w, 'a1');
  assert.deepEqual(result, { end: 1 });
  assert.equal(messages.length, 1);
  assert.equal(messages[0].line.length, 2000);
  assert.match(messages[0].line, /^agn a1 SKIPPED x+…$/);
  assert.equal(await stopWith(run), 0);
});

// A step of the reconnect that throws, which is not a failed open: the slot ends skipped, every entry is closed, one
// result line with C21, and the text of the error is shown nowhere.
const C21 = 'the reconnect failed inside start';

// What every row of a failed step leaves: the answer, the SKIPPED line and entry, a call that finds the target not
// open, no text of the error, a later reconnect that ends UP (so not C6), and every entry closed at the stop.
async function failedInside(w, run, name, answer) {
  assert.deepEqual(answer, { messages: [{ line: `agn ${name} SKIPPED ${C21}` }], result: { end: 1 } });
  assert.match(run.proc.stderr.text, new RegExp(`agn +${name} +SKIPPED +${C21}\n`));
  assert.ok(auditOf(w).some((e) => e.event === 'target_skipped' && e.target === name && e.message === C21));
  assert.deepEqual(await ask(w, name), notOpen(name));
  assert.deepEqual(await reconnect(w, name), { messages: [{ line: `agn ${name} UP` }], result: { end: 0 } });
  assert.equal(await stopWith(run), 0);
  const all = [JSON.stringify(answer), run.proc.stdout.text, run.proc.stderr.text, fs.readFileSync(w.auditLog, 'utf8')];
  for (const text of all) assert.ok(!text.includes('fault-text'), 'the text of the error is shown nowhere');
  const sorted = (list) => list.map((o) => o.nonce).sort();
  assert.deepEqual(sorted(againControl.closed), sorted(againControl.opened), 'every entry opened was closed');
}

test('a reconnect whose first write of the session record throws ends skipped, and its old entry is closed', LIMIT, async () => {
  const w = await world([target('a1')]);
  const run = begin(w);
  await readyAll(run, w);
  fs.chmodSync(w.sessionDir, 0o500);
  let answer;
  try {
    answer = await reconnect(w, 'a1');
  } finally {
    fs.chmodSync(w.sessionDir, 0o700);
  }
  assert.deepEqual(closedOf('a1'), nonces('a1'));
  await failedInside(w, run, 'a1', answer);
});

test('a reconnect whose record of the kind throws ends skipped, and its new entry is closed', LIMIT, async () => {
  const w = await world([target('a1')]);
  const run = begin(w);
  await readyAll(run, w);
  faults.add('record');
  const answer = await reconnect(w, 'a1');
  assert.deepEqual(closedOf('a1'), nonces('a1'));
  assert.equal(recordOf(w, 'a1'), undefined);
  await failedInside(w, run, 'a1', answer);
});

test('a reconnect whose open throws ends skipped, for an open target and for one skipped at start', LIMIT, async () => {
  const w = await world([target('a1'), needing('a2')], { [TWO]: 'bad-value' });
  const run = begin(w);
  await readyAll(run, w);
  faults.add('open');
  const first = await reconnect(w, 'a1');
  assert.equal(recordOf(w, 'a1'), undefined);
  assert.deepEqual(first, { messages: [{ line: `agn a1 SKIPPED ${C21}` }], result: { end: 1 } });
  faults.add('open');
  againControl.good = 'bad-value';
  const second = await reconnect(w, 'a2');
  assert.equal(recordOf(w, 'a2'), undefined);
  assert.deepEqual(await reconnect(w, 'a2'), { messages: [{ line: 'agn a2 UP' }], result: { end: 0 } });
  await failedInside(w, run, 'a1', first);
  assert.deepEqual(second, { messages: [{ line: `agn a2 SKIPPED ${C21}` }], result: { end: 1 } });
});

test('a reconnect whose close throws ends skipped, and its old entry gets one more close', LIMIT, async () => {
  const w = await world([target('a1')]);
  const run = begin(w);
  await readyAll(run, w);
  faults.add('close');
  const answer = await reconnect(w, 'a1');
  assert.deepEqual(closedOf('a1'), nonces('a1'));
  assert.equal(recordOf(w, 'a1'), undefined);
  await failedInside(w, run, 'a1', answer);
});

test('a reconnect whose close throws again at its one more close still ends skipped, with one result line', LIMIT, async () => {
  const w = await world([target('a1')]);
  const run = begin(w);
  await readyAll(run, w);
  faults.add('closeAlways');
  const answer = await reconnect(w, 'a1');
  faults.delete('closeAlways');
  assert.deepEqual(closedOf('a1'), [], 'an entry whose close throws each time cannot be closed');
  assert.equal(recordOf(w, 'a1'), undefined);
  assert.deepEqual(answer, { messages: [{ line: `agn a1 SKIPPED ${C21}` }], result: { end: 1 } });
  assert.deepEqual(await ask(w, 'a1'), notOpen('a1'));
  assert.deepEqual(await reconnect(w, 'a1'), { messages: [{ line: 'agn a1 UP' }], result: { end: 0 } });
  assert.equal(await stopWith(run), 0);
  assert.ok(![run.proc.stdout.text, run.proc.stderr.text].some((text) => text.includes('fault-text')));
});

test('a reconnect whose second write of the session record throws ends skipped, its new entry closed and its record gone', LIMIT, async () => {
  const w = await world([target('a1')]);
  const run = begin(w);
  await readyAll(run, w);
  faults.add('files');
  const answer = await reconnect(w, 'a1');
  assert.deepEqual(closedOf('a1'), nonces('a1'));
  assert.equal(recordOf(w, 'a1'), undefined, 'session.json is written again without the target');
  faults.delete('files');
  await failedInside(w, run, 'a1', answer);
});

test('stopSignals: drop forgets one signal, so that fire leaves it alone', () => {
  const signals = stopSignals();
  const kept = signals.signal();
  const dropped = signals.signal();
  signals.drop(dropped);
  signals.fire();
  assert.deepEqual([kept.aborted, dropped.aborted], [true, false]);
});

// What runs at the same time as a reconnect: a call or a probe that runs when it begins, a stop in the middle of it, and
// a refusal during its own open. host.limits sets the wait for a running call (callWaitMs) and the wait of a stop for
// the reconnects (reconnectStopMs) low.
const C14 = 'the target was connected again during the call';
const FAILED_INSIDE = (name) => ({ text: `REFUSED (agn ${name}): the call failed inside the session`, isError: true });
const beginWith = (w, limits = {}) => begin(w, {
  limits: {
    followMs: 50, callWaitMs: 200, reconnectStopMs: 5000, ...NO_LATE_OPENING, ...limits,
  },
});
const callsOf = (name) => againControl.calls.filter((c) => c.name === name).length;
const callWaits = (name, count = 1) => waitFor(() => callsOf(name) >= count, 20000, `a call of ${name} to run`);
const connecting = (w, name) => waitFor(() => recordOf(w, name)?.state === 'connecting', 20000, `${name} to be connecting`);
// What a stop must leave: every entry opened was closed, no socket file in the socket folder, and nothing written to the
// terminal or the audit log after the session ended.
function nothingLeft(w, run) {
  const sorted = (list) => list.map((o) => o.nonce).sort();
  assert.deepEqual(sorted(againControl.closed), sorted(againControl.opened), 'every entry opened was closed');
  assert.deepEqual(fs.readdirSync(w.socketDir), [], 'no socket file is left');
  assert.equal(auditOf(w).at(-1).event, 'session_end', 'no audit entry after the end of the session');
  assert.match(run.proc.stderr.text, /CLOSED +[^\n]*\n$/, 'no line after CLOSED');
}
// The lines of the terminal and the audit entries about the target name after the stop began (CLOSING).
function afterClosing(w, run, name) {
  const err = run.proc.stderr.text;
  const entries = auditOf(w);
  return {
    lines: linesOf(err.slice(err.indexOf('CLOSING')), new RegExp(` ${name} `)),
    entries: entries.slice(entries.findIndex((e) => e.event === 'session_closing')).filter((e) => e.target === name),
  };
}
const timed = async (promise) => {
  const from = Date.now();
  const value = await promise;
  return { value, ms: Date.now() - from };
};

test('a running call gets a short wait, then fails: the close comes after the wait and after the call ended', LIMIT, async (t) => {
  const w = await world([target('a1'), target('a2')]);
  const run = beginWith(w);
  await readyAll(run, w);
  const [first] = nonces('a1');
  againControl.holdCalls = true;
  const call = ask(w, 'a1');
  await callWaits('a1');
  const { value: answer, ms } = await timed(reconnect(w, 'a1'));
  t.diagnostic(`the reconnect took ${ms} ms with a call held and callWaitMs 200`);
  assert.deepEqual(answer, { messages: [{ line: 'agn a1 UP' }], result: { end: 0 } });
  assert.ok(ms >= 200, 'the reconnect waited callWaitMs for the call');
  assert.deepEqual(await call, FAILED_INSIDE('a1'));
  assert.deepEqual(againControl.cutCalls, ['a1']);
  // The call ended (its perform saw the cut) before the old entry was closed.
  assert.deepEqual(events, [['call', 'a1'], ['close', 'a1']]);
  assert.deepEqual(closedOf('a1'), [first]);
  const entries = auditOf(w).filter((e) => e.target === 'a1' && (e.event === 'call' || e.event === 'call_start'));
  assert.equal(entries.length, 2);
  const [started, ended] = entries;
  assert.equal(started.event, 'call_start');
  assert.equal(ended.callId, started.callId);
  assert.equal(ended.decision, 'refused');
  assert.equal(ended.reason, C14);
  assert.equal(ended.short, 'target reconnected');
  // The new entry serves calls.
  againControl.holdCalls = false;
  assert.deepEqual(await ask(w, 'a1'), reached('a1', nonces('a1')[1]));
  assert.equal(await stopWith(run), 0);
});

test('a running call that does not see its signal: the old entry is closed after about two times callWaitMs, while the call still runs', LIMIT, async (t) => {
  const w = await world([target('a1')]);
  const run = beginWith(w);
  await readyAll(run, w);
  const [first] = nonces('a1');
  againControl.holdCalls = true;
  faults.add('deafCall');
  const call = ask(w, 'a1');
  await callWaits('a1');
  const { value: answer, ms } = await timed(reconnect(w, 'a1'));
  t.diagnostic(`the reconnect took ${ms} ms with a call that does not see its signal and callWaitMs 200`);
  assert.deepEqual(answer, { messages: [{ line: 'agn a1 UP' }], result: { end: 0 } });
  assert.ok(ms >= 400 && ms < 3000, `the reconnect took ${ms} ms`);
  // The second wait ended at its limit: the old entry was closed while the call still ran.
  assert.deepEqual(closedOf('a1'), [first]);
  assert.deepEqual(events, [['close', 'a1']]);
  assert.deepEqual(againControl.cutCalls, []);
  faults.delete('deafCall');
  againControl.letCalls();
  assert.deepEqual(await call, FAILED_INSIDE('a1'));
  assert.equal(await stopWith(run), 0);
});

test('a reconnect whose first write of the session record throws cuts a running call before it closes the old entry', LIMIT, async () => {
  const w = await world([target('a1')]);
  const run = beginWith(w);
  await readyAll(run, w);
  const [first] = nonces('a1');
  againControl.holdCalls = true;
  const call = ask(w, 'a1');
  await callWaits('a1');
  fs.chmodSync(w.sessionDir, 0o500);
  let answer;
  try {
    answer = await reconnect(w, 'a1');
  } finally {
    fs.chmodSync(w.sessionDir, 0o700);
  }
  assert.deepEqual(answer, { messages: [{ line: `agn a1 SKIPPED ${C21}` }], result: { end: 1 } });
  // The call was cut, and it had ended before the old entry was closed.
  assert.deepEqual(events, [['call', 'a1'], ['close', 'a1']]);
  assert.deepEqual(againControl.cutCalls, ['a1']);
  assert.deepEqual(closedOf('a1'), [first]);
  assert.deepEqual(await call, FAILED_INSIDE('a1'));
  const ended = auditOf(w).filter((e) => e.target === 'a1' && e.event === 'call').at(-1);
  assert.deepEqual([ended.reason, ended.short], [C14, 'target reconnected']);
  // No write worked: session.json keeps what it said before the reconnect.
  assert.equal(recordOf(w, 'a1').state, 'up');
  assert.equal(await stopWith(run), 0);
});

test('a call that ends within the wait is answered as usual, and a call to another target runs meanwhile', LIMIT, async () => {
  const w = await world([target('a1'), target('a2')]);
  const run = beginWith(w, { callWaitMs: 20000 });
  await readyAll(run, w);
  const [first] = nonces('a1');
  againControl.holdCalls = true;
  const call = ask(w, 'a1');
  await callWaits('a1');
  const pending = reconnect(w, 'a1');
  await connecting(w, 'a1');
  againControl.holdCalls = false;
  assert.deepEqual(await ask(w, 'a2'), reached('a2', nonces('a2')[0]));
  assert.deepEqual(closedOf('a1'), [], 'the old entry stays open while its call runs');
  againControl.letCalls();
  assert.deepEqual(await call, reached('a1', first));
  assert.deepEqual(await pending, { messages: [{ line: 'agn a1 UP' }], result: { end: 0 } });
  assert.deepEqual(againControl.cutCalls, []);
  assert.deepEqual(events.filter(([, name]) => name === 'a1'), [['call', 'a1'], ['close', 'a1']]);
  const ended = auditOf(w).filter((e) => e.event === 'call' && e.target === 'a1');
  assert.equal(ended.length, 1);
  assert.equal(ended[0].decision, 'allowed');
  assert.equal(ended[0].exitCode, 0);
  assert.equal(await stopWith(run), 0);
});

test('the health check drops the result of a probe of the old entry that was running when the reconnect began', LIMIT, async () => {
  const w = await world([target('a1'), target('a2')]);
  const run = beginWith(w);
  await readyAll(run, w);
  const [first] = nonces('a1');
  const earlier = probesOf('a1', first);
  againControl.holdProbes = true;
  againControl.probe = 'down';
  await waitFor(() => probesOf('a1', first) > earlier, 20000, 'a held probe of a1');
  const held = probesOf('a1', first);
  assert.deepEqual(await reconnect(w, 'a1'), { messages: [{ line: 'agn a1 UP' }], result: { end: 0 } });
  const [, second] = nonces('a1');
  // The held probe answers down for the old entry; the same round then probes a2, which is also down.
  const a2Probes = probesOf('a2');
  againControl.letProbes();
  await waitFor(() => probesOf('a2') > a2Probes, 20000, 'the round to go on to a2');
  againControl.probe = 'up';
  assert.equal(probesOf('a1', first), held, 'no probe of the old entry after the reconnect');
  await waitFor(() => probesOf('a1', second) >= 2, 20000, 'two probes of the new entry');
  // The UP of start is a row of the table now: the log lines of a1 are only the UP of the reconnect.
  assert.deepEqual(linesOf(run.proc.stderr.text, /agn +a1 +(DOWN|UP)\b/).map((line) => line.replace(/^.*agn +a1 +(\w+).*$/, '$1')), ['UP']);
  assert.ok(!auditOf(w).some((e) => e.target === 'a1' && (e.event === 'target_down' || e.event === 'target_recovered')));
  // The new item is untouched: a DOWN of the new entry still follows once, with the message of its kind.
  againControl.probe = 'down';
  await waitFor(() => linesOf(run.proc.stderr.text, /agn +a1 +DOWN/).length === 1, 20000, 'a DOWN of the new entry');
  againControl.probe = 'up';
  assert.equal(await stopWith(run), 0);
});

test('a stop during a reconnect waits for it and leaves nothing open: a stop during its open', LIMIT, async (t) => {
  const w = await world([target('a1'), target('a2')]);
  const run = beginWith(w);
  await readyAll(run, w);
  againControl.slow.add('a1');
  const pending = reconnect(w, 'a1');
  await openWaits('a1');
  const { value: code, ms } = await timed(stopWith(run));
  t.diagnostic(`a stop during the open of a reconnect took ${ms} ms`);
  assert.equal(code, 0);
  assert.ok(ms < 2000, `the stop took ${ms} ms`);
  assert.deepEqual(againControl.aborted, ['a1']);
  assert.deepEqual(await pending, { messages: [], result: { gone: 'closed' } });
  assert.deepEqual(nonces('a1').length, 1, 'the reconnect opened nothing');
  // The open that the stop ended failed: it counts as a late open, with no line and no audit entry after CLOSING.
  assert.deepEqual(afterClosing(w, run, 'a1'), { lines: [], entries: [] });
  nothingLeft(w, run);
});

test('at the begin of start, an open that fails at a stop is SKIPPED stopped, as before', LIMIT, async () => {
  const w = await world([target('a1'), target('a2')]);
  againControl.slow.add('a1');
  const run = beginWith(w);
  await openWaits('a1');
  assert.equal(await stopWith(run), 0);
  assert.deepEqual(againControl.aborted, ['a1']);
  assert.equal(linesOf(run.proc.stderr.text, /agn +a1 +SKIPPED +stopped$/).length, 1);
  assert.deepEqual(auditOf(w).filter((e) => e.target === 'a1').map((e) => [e.event, e.message]), [
    ['target_opening', 'a live object'], ['target_skipped', 'stopped'],
  ]);
  assert.ok(!auditOf(w).some((e) => e.target === 'a2'), 'nothing is opened after the stop');
});

test('a stop during the close of the old entry of a reconnect waits for that close, and a request after it finds nothing listening', LIMIT, async (t) => {
  const w = await world([target('a1'), target('a2')]);
  const run = beginWith(w);
  await readyAll(run, w);
  faults.add('slowClose');
  const pending = reconnect(w, 'a1');
  await waitFor(() => gates.close !== null, 20000, 'the close of a1 to wait');
  let returned = false;
  const from = Date.now();
  const stopped = stopWith(run).then((code) => {
    returned = true;
    return code;
  });
  await waitFor(() => !fs.existsSync(w.controlSocket), 20000, 'the control socket to go');
  assert.deepEqual(await reconnect(w, 'a2'), { messages: [], result: { gone: 'refused' } });
  assert.deepEqual(await pending, { messages: [], result: { gone: 'closed' } });
  // Nothing can be waited on for a step that must not come: give the cleanup a moment, then see that it still waits.
  await new Promise((resolve) => { setTimeout(resolve, 300); });
  assert.equal(returned, false, 'start waits for the close of the reconnect');
  assert.equal(fs.existsSync(w.callSocket), false, 'the call service is closed before the wait for the reconnect');
  assert.ok(fs.readdirSync(w.socketDir).length > 0, 'the socket folder is not emptied before the close of the reconnect ended');
  assert.ok(fs.existsSync(path.join(w.sessionDir, 'session.json')));
  const waited = Date.now() - from;
  gates.close();
  assert.equal(await stopped, 0);
  t.diagnostic(`a stop during the close of the old entry took ${Date.now() - from} ms, ${waited} ms of it held by the test`);
  assert.deepEqual(nonces('a1').length, 1, 'nothing is opened once the stop began');
  const entries = auditOf(w);
  const closing = entries.findIndex((e) => e.event === 'session_closing');
  assert.deepEqual(entries.slice(closing).filter((e) => e.target === 'a1'), []);
  nothingLeft(w, run);
});

test('a stop during the wait for a running call ends the wait at once and leaves nothing open', LIMIT, async (t) => {
  const w = await world([target('a1')]);
  const run = beginWith(w, { callWaitMs: 20000 });
  await readyAll(run, w);
  againControl.holdCalls = true;
  const call = ask(w, 'a1');
  await callWaits('a1');
  const pending = reconnect(w, 'a1');
  await connecting(w, 'a1');
  const { value: code, ms } = await timed(stopWith(run));
  t.diagnostic(`a stop during the wait for a running call took ${ms} ms, with callWaitMs 20000`);
  assert.equal(code, 0);
  assert.ok(ms < 2000, `the stop took ${ms} ms`);
  assert.equal((await call).isError, true);
  assert.deepEqual(await pending, { messages: [], result: { gone: 'closed' } });
  assert.deepEqual(againControl.cutCalls, ['a1']);
  assert.deepEqual(events, [['call', 'a1'], ['close', 'a1']]);
  assert.deepEqual(nonces('a1').length, 1);
  nothingLeft(w, run);
});

test('a stop during a reconnect: an open that still ends ok during the stop is closed', LIMIT, async () => {
  const w = await world([target('a1')]);
  const run = beginWith(w);
  await readyAll(run, w);
  faults.add('deaf');
  const pending = reconnect(w, 'a1');
  await waitFor(() => gates.open !== null, 20000, 'the open of a1 to wait');
  let returned = false;
  const stopped = stopWith(run).then((code) => {
    returned = true;
    return code;
  });
  await waitFor(() => !fs.existsSync(w.controlSocket), 20000, 'the control socket to go');
  assert.equal(returned, false);
  gates.open(true);
  assert.equal(await stopped, 0);
  assert.deepEqual(await pending, { messages: [], result: { gone: 'closed' } });
  assert.equal(nonces('a1').length, 2, 'the late open gave an entry');
  // The one UP of a1 is its row of the table; the late entry has no UP log line.
  assert.equal(linesOf(run.proc.stderr.text, /^\d\d:\d\d:\d\d {2}agn +a1 +UP/).length, 0, 'no UP for the late entry');
  assert.equal(linesOf(run.proc.stderr.text, /^agn +UP +a1\b/).length, 1);
  nothingLeft(w, run);
});

test('a stop waits at most reconnectStopMs for a reconnect, which then writes nothing after the end of the session', LIMIT, async (t) => {
  const w = await world([target('a1')]);
  const run = beginWith(w, { reconnectStopMs: 300 });
  await readyAll(run, w);
  faults.add('deaf');
  const pending = reconnect(w, 'a1');
  await waitFor(() => gates.open !== null, 20000, 'the open of a1 to wait');
  const { value: code, ms } = await timed(stopWith(run));
  t.diagnostic(`a stop with an open that does not see its signal took ${ms} ms, with reconnectStopMs 300`);
  assert.equal(code, 0);
  assert.ok(ms >= 300 && ms < 3000, `the stop took ${ms} ms`);
  assert.deepEqual(await pending, { messages: [], result: { gone: 'closed' } });
  const err = run.proc.stderr.text;
  const audited = fs.readFileSync(w.auditLog, 'utf8');
  // The open ends, failed, after start returned: its SKIPPED line is written nowhere.
  gates.open(false);
  await new Promise((resolve) => { setImmediate(resolve); });
  await new Promise((resolve) => { setTimeout(resolve, 50); });
  assert.equal(run.proc.stderr.text, err);
  assert.equal(fs.readFileSync(w.auditLog, 'utf8'), audited);
  nothingLeft(w, run);
});

test('a step that throws during a stop still ends the reconnect skipped, before the end of the session, with nothing left open', LIMIT, async () => {
  const w = await world([target('a1')]);
  const run = beginWith(w, { callWaitMs: 20000 });
  await readyAll(run, w);
  againControl.holdCalls = true;
  const call = ask(w, 'a1');
  await callWaits('a1');
  const pending = reconnect(w, 'a1');
  await connecting(w, 'a1');
  faults.add('close');
  assert.equal(await stopWith(run), 0);
  await call;
  assert.deepEqual(await pending, { messages: [], result: { gone: 'closed' } });
  const entries = auditOf(w);
  const skipped = entries.findIndex((e) => e.event === 'target_skipped' && e.target === 'a1' && e.message === C21);
  assert.ok(skipped !== -1 && skipped < entries.findIndex((e) => e.event === 'session_end'));
  assert.ok(!JSON.stringify(entries).includes('fault-text') && !run.proc.stderr.text.includes('fault-text'));
  nothingLeft(w, run);
});

test('a refusal of the credential during the own open of a reconnect fails it: the new entry is closed and the target skipped', LIMIT, async () => {
  const w = await world([target('a1'), target('a2')]);
  const run = beginWith(w);
  await readyAll(run, w);
  faults.add('refuse');
  const errBefore = run.proc.stderr.text.length;
  assert.deepEqual(await reconnect(w, 'a1'), { messages: [{ line: `agn a1 SKIPPED ${TOKEN_REFUSED}` }], result: { end: 1 } });
  const [first, second] = nonces('a1');
  assert.deepEqual(closedOf('a1'), [first, second]);
  const said = run.proc.stderr.text.slice(errBefore);
  assert.match(said, new RegExp(`agn +a1 +SKIPPED +${TOKEN_REFUSED}\\n$`));
  assert.doesNotMatch(said, /DOWN/);
  assert.ok(!auditOf(w).some((e) => e.event === 'target_down'));
  assert.deepEqual(sessionOf(w).targets.map((t) => t.name), ['web1', 'a2']);
  assert.deepEqual(await ask(w, 'a1'), notOpen('a1'));
  // The refusal of the closed entry stays without effect.
  const sessionNode = inode(w, 'session.json');
  told.a1(TOKEN_REFUSED);
  assert.equal(inode(w, 'session.json'), sessionNode);
  assert.deepEqual(await reconnect(w, 'a1'), { messages: [{ line: 'agn a1 UP' }], result: { end: 0 } });
  assert.equal(await stopWith(run), 0);
  nothingLeft(w, run);
});

test('a reconnect whose command left before the end still completes: the target is up and the record is written', LIMIT, async () => {
  const w = await world([target('a1')]);
  const run = beginWith(w);
  await readyAll(run, w);
  againControl.slow.add('a1');
  const conn = net.connect(w.controlSocket);
  conn.on('error', () => {});
  await new Promise((resolve) => { conn.on('connect', resolve); });
  conn.write(`${JSON.stringify({ reconnect: 'a1' })}\n`);
  await openWaits('a1');
  await new Promise((resolve) => {
    conn.on('close', resolve);
    conn.destroy();
  });
  againControl.letOpen();
  await waitFor(() => recordOf(w, 'a1')?.state === 'up', 20000, 'the record of a1 to be up again');
  const [, second] = nonces('a1');
  assert.ok(second !== undefined);
  assert.match(run.proc.stderr.text, /^\d\d:\d\d:\d\d {2}agn +a1 +UP +the a1 box, 1 rule\n/m);
  assert.deepEqual(await ask(w, 'a1'), reached('a1', second));
  assert.equal(await stopWith(run), 0);
});

test('the catch of a reconnect drops the stop signal of the entry it held: a failed open leaves no signal for the stop', LIMIT, async () => {
  const w = await world([target('a1')]);
  const run = beginWith(w);
  await readyAll(run, w);
  faults.add('record');
  assert.deepEqual(await reconnect(w, 'a1'), { messages: [{ line: `agn a1 SKIPPED ${C21}` }], result: { end: 1 } });
  assert.equal(await stopWith(run), 0);
  const [old, held] = signalsOf.a1;
  assert.deepEqual([old.aborted, held.aborted], [false, false]);
  nothingLeft(w, run);
});

test('the catch of a reconnect retires the refusal of its new entry: a late refusal after a failed second write prints no DOWN', LIMIT, async () => {
  const w = await world([target('a1')]);
  const run = beginWith(w);
  await readyAll(run, w);
  faults.add('files');
  assert.deepEqual(await reconnect(w, 'a1'), { messages: [{ line: `agn a1 SKIPPED ${C21}` }], result: { end: 1 } });
  faults.delete('files');
  const errBefore = run.proc.stderr.text.length;
  const sessionNode = inode(w, 'session.json');
  told.a1(TOKEN_REFUSED);
  assert.equal(run.proc.stderr.text.length, errBefore, 'no DOWN line for a skipped target');
  assert.equal(inode(w, 'session.json'), sessionNode, 'no write');
  assert.equal(await stopWith(run), 0);
});

test('the agent side: a call of ksproxy mcp to a connecting brokered target is refused at once, and a skipped one is unknown', LIMIT, async () => {
  const w = await world([target('a1'), needing('a2')], { [TWO]: 'bad-value' });
  const run = beginWith(w);
  await readyAll(run, w);
  const agentCall = (name) => callTool('agn_call', { target: name, command: 'ping' }, w.env);
  assert.match((await agentCall('a2')).text, /^unknown agn target "a2"\. Open targets: /);
  againControl.slow.add('a1');
  const pending = reconnect(w, 'a1');
  await openWaits('a1');
  assert.deepEqual(await agentCall('a1'), { text: `REFUSED (agn a1): ${C13}`, isError: true });
  assert.equal(againControl.calls.length, 0);
  againControl.letOpen();
  assert.equal((await pending).result.end, 0);
  assert.deepEqual(await agentCall('a1'), reached('a1', nonces('a1')[1]));
  assert.equal(await stopWith(run), 0);
});

// The fix round of Task 3c: at a stop the call service closes before the wait for the reconnects, a call that runs at a
// stop is the stop's, and a reconnect outlived by the stop says nothing.
const auditAfterClosing = (w) => {
  const entries = auditOf(w);
  return entries.slice(entries.findIndex((e) => e.event === 'session_closing'));
};
const callEntriesOf = (entries, name) => entries.filter((e) => e.target === name && (e.event === 'call' || e.event === 'call_start'));
const STOPPED_DURING = { short: 'session stopped', reason: 'the session stopped during the call' };

for (const [how, stop, code] of [
  ['a signal', (run) => run.proc.emit('SIGINT'), 0],
  ['the fatal path', (run) => run.proc.emit('uncaughtException', new Error('boom')), 1],
]) {
  test(`a stop by ${how} during a reconnect closes the call service before it waits: a new call to another target is not run`, LIMIT, async () => {
    const w = await world([target('a1'), target('a2')]);
    const run = beginWith(w);
    await readyAll(run, w);
    faults.add('deaf');
    const pending = reconnect(w, 'a1');
    await waitFor(() => gates.open !== null, 20000, 'the open of a1 to wait');
    stop(run);
    await waitFor(() => !fs.existsSync(w.controlSocket), 20000, 'the control socket to go');
    // The wait for the reconnect lasts up to 5 s here: the call service is gone well before.
    await waitFor(() => !fs.existsSync(w.callSocket), 2000, 'the call socket to go during the wait for the reconnect');
    const answer = await ask(w, 'a2');
    assert.equal(answer.isError, true);
    assert.match(answer.text, /^REFUSED \(agn a2\): the session did not answer/);
    gates.open(false);
    assert.equal(await run.done, code);
    await pending;
    assert.deepEqual(callEntriesOf(auditAfterClosing(w), 'a2'), []);
    assert.equal(callsOf('a2'), 0);
    nothingLeft(w, run);
  });
}

test('a call that runs on the target when a stop comes during the wait of its reconnect is ended by the stop, not cut', LIMIT, async () => {
  const w = await world([target('a1')]);
  const run = beginWith(w, { callWaitMs: 20000 });
  await readyAll(run, w);
  againControl.holdCalls = true;
  const call = ask(w, 'a1');
  await callWaits('a1');
  const pending = reconnect(w, 'a1');
  await connecting(w, 'a1');
  const { value: code, ms } = await timed(stopWith(run));
  assert.equal(code, 0);
  assert.ok(ms < 2000, `the stop took ${ms} ms`);
  assert.equal((await call).isError, true);
  await pending;
  const ended = auditOf(w).filter((e) => e.event === 'call' && e.target === 'a1');
  assert.equal(ended.length, 1);
  assert.deepEqual({ short: ended[0].short, reason: ended[0].reason }, STOPPED_DURING);
  assert.deepEqual(events, [['call', 'a1'], ['close', 'a1']], 'the old entry is closed after its call ended');
  assert.equal(nonces('a1').length, 1, 'nothing is opened');
  nothingLeft(w, run);
});

test('a call that runs on another target when a stop comes during a reconnect is cut by the stop at once', LIMIT, async (t) => {
  const w = await world([target('a1'), target('a2')]);
  const run = beginWith(w);
  await readyAll(run, w);
  againControl.holdCalls = true;
  const call = ask(w, 'a2');
  await callWaits('a2');
  faults.add('deaf');
  const pending = reconnect(w, 'a1');
  await waitFor(() => gates.open !== null, 20000, 'the open of a1 to wait');
  const from = Date.now();
  run.proc.emit('SIGINT');
  const answer = await call;
  const ms = Date.now() - from;
  t.diagnostic(`the call on a2 was ended ${ms} ms after the stop, while the reconnect of a1 still ran`);
  assert.equal(answer.isError, true);
  assert.ok(ms < 2000, `the call on a2 ended ${ms} ms after the stop`);
  assert.ok(gates.open !== null, 'the reconnect still waits');
  gates.open(false);
  assert.equal(await run.done, 0);
  await pending;
  const ended = auditOf(w).filter((e) => e.event === 'call' && e.target === 'a2');
  assert.equal(ended.length, 1);
  assert.deepEqual({ short: ended[0].short, reason: ended[0].reason }, STOPPED_DURING);
  nothingLeft(w, run);
});

test('a fatal error during a reconnect whose open never ends: start returns within reconnectStopMs, the open is not awaited', LIMIT, async (t) => {
  const w = await world([target('a1')]);
  const run = beginWith(w, { reconnectStopMs: 300 });
  await readyAll(run, w);
  faults.add('deaf');
  const pending = reconnect(w, 'a1');
  await waitFor(() => gates.open !== null, 20000, 'the open of a1 to wait');
  const from = Date.now();
  run.proc.emit('uncaughtException', new Error('boom'));
  let timer;
  const late = new Promise((resolve) => { timer = setTimeout(() => resolve('still running'), 3000); });
  const ended = await Promise.race([run.done, late]);
  clearTimeout(timer);
  t.diagnostic(`the fatal path took ${Date.now() - from} ms with reconnectStopMs 300`);
  assert.equal(ended, 1);
  gates.open(false);
  await pending;
});

test('a refusal during the own open of a reconnect drops the stop signal of the new entry', LIMIT, async () => {
  const w = await world([target('a1')]);
  const run = beginWith(w);
  await readyAll(run, w);
  faults.add('refuse');
  assert.equal((await reconnect(w, 'a1')).result.end, 1);
  assert.equal(await stopWith(run), 0);
  const [old, refused] = signalsOf.a1;
  assert.deepEqual([old.aborted, refused.aborted], [false, false]);
});

test('a reconnect outlived by the wait of the stop: a step that throws after that writes no line and no audit entry', LIMIT, async () => {
  const w = await world([target('a1')]);
  const run = beginWith(w, { reconnectStopMs: 300 });
  await readyAll(run, w);
  faults.add('deaf');
  faults.add('throwLate');
  const pending = reconnect(w, 'a1');
  await waitFor(() => gates.open !== null, 20000, 'the open of a1 to wait');
  assert.equal(await stopWith(run), 0);
  assert.deepEqual(await pending, { messages: [], result: { gone: 'closed' } });
  const err = run.proc.stderr.text;
  const audited = fs.readFileSync(w.auditLog, 'utf8');
  // The open throws after start returned: the catch of the reconnect runs, and its SKIPPED line with C21 is written
  // nowhere.
  gates.open(true);
  await waitFor(() => !faults.has('throwLate'), 20000, 'the open of a1 to throw');
  await new Promise((resolve) => { setImmediate(resolve); });
  await new Promise((resolve) => { setTimeout(resolve, 50); });
  assert.equal(run.proc.stderr.text, err);
  assert.equal(fs.readFileSync(w.auditLog, 'utf8'), audited);
  nothingLeft(w, run);
});

test('a reconnect outlived by the wait of the stop: a say of its kind after that is not printed', LIMIT, async () => {
  const w = await world([target('a1')]);
  const run = beginWith(w, { reconnectStopMs: 300 });
  await readyAll(run, w);
  faults.add('deaf');
  faults.add('sayLate');
  const pending = reconnect(w, 'a1');
  await waitFor(() => gates.open !== null, 20000, 'the open of a1 to wait');
  assert.equal(await stopWith(run), 0);
  const err = run.proc.stderr.text;
  gates.open(false);
  await pending;
  await new Promise((resolve) => { setImmediate(resolve); });
  assert.equal(faults.has('sayLate'), false, 'the kind did call say');
  assert.equal(run.proc.stderr.text, err);
  assert.match(run.proc.stderr.text, /CLOSED +[^\n]*\n$/);
});
