import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { kindByKey } from '../src/kinds/index.js';
import { readProjects, writtenOf } from '../src/web/data.js';
import { fieldsOf, jsonOf, rulesOf } from '../src/web/fields.js';
import {
  auditLogPath, controlSocketPath, inventoryPath, listenDir, logDir, sessionDir, socketDir, withProject,
} from '../src/inventory/paths.js';
import { newToken, tokenPath } from '../src/server/token.js';
import { recordRules } from '../src/rules/rules-history.js';
import { rulesId } from '../src/rules/rules-id.js';
import {
  MAX_BYTES, MAX_LINES, OLDER_LINES, makeState,
} from '../src/web/state.js';
import { CANNOT_READ, NOT_VALID, errorText } from '../src/web/project-lines.js';
import { CELL_MAX } from '../src/web/lines.js';
import { CONNECTION, FULL, MARK } from './web-fixtures.js';
import { waitFor } from './start-helpers.js';
import { tempDir } from './temp.js';

// The state of the web page, over real files in a folder of its own. Every time is near now unless a test fixes now.

const web1 = {
  name: 'web1', host: 'web1.example.com', allow: ['uptime', 'df -h'], block: ['rm *', 'reboot'], description: 'web box',
};
const db1 = { name: 'db1', host: '192.0.2.10', allow: ['uptime'] };

function world(projects = { shop: { targets: { ssh: [web1, db1] } } }) {
  const root = tempDir('ks-web-');
  const env = { KSPROXY_CONFIG_DIR: path.join(root, 'config'), KSPROXY_STATE_DIR: path.join(root, 'state') };
  for (const [name, raw] of Object.entries(projects)) writeInventory(env, name, raw);
  return env;
}

function writeInventory(env, name, raw) {
  const file = inventoryPath(withProject(env, name === 'default' ? null : name));
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, typeof raw === 'string' ? raw : JSON.stringify(raw));
  return file;
}

const own = (env, name) => withProject(env, name === 'default' ? null : name);
const logOf = (env, name = 'shop') => auditLogPath(own(env, name));
const text = (entries) => entries.map((entry) => (typeof entry === 'string' ? entry : `${JSON.stringify(entry)}\n`)).join('');
function appendLog(file, entries) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.appendFileSync(file, text(entries));
}
function writeSessionFile(env, name, session) {
  const dir = sessionDir(own(env, name));
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, 'session.json'), typeof session === 'string' ? session : JSON.stringify(session));
}

const ago = (ms) => new Date(Date.now() - ms).toISOString();
const ready = (ts = ago(60000)) => ({ ts, event: 'session_start', pid: process.pid });
const line = (event, target, message = undefined, ts = ago(1000), kind = 'ssh') => ({
  ts, event, kind, target, ...(message === undefined ? {} : { message }),
});
const call = (extra = {}) => ({
  ts: ago(100), tool: 'ssh_exec', kind: 'ssh', target: 'web1', command: 'uptime', decision: 'allowed', rule: 'uptime', exitCode: 0, durationMs: 300, ...extra,
});
const refused = (extra = {}) => call({
  decision: 'refused', short: 'not on allowlist', reason: 'not on the allowlist', rule: undefined, exitCode: undefined, ...extra,
});
const record = (name, extra = {}) => ({
  kind: 'ssh', name, description: '', allow: ['uptime', 'df -h'], block: ['rm *', 'reboot'], host: 'web1.example.com', state: 'up', ...extra,
});
const liveSession = (targets, extra = {}) => ({
  version: 1, project: 'shop', pid: process.pid, startedAt: ago(60000), targets, ...extra,
});

function deadPid() {
  const r = spawnSync(process.execPath, ['-e', 'process.stdout.write(String(process.pid))']);
  return Number(r.stdout.toString());
}

const FAST = { followMs: 20, sessionMs: 40, waitMs: 300 };
// A state opened with its changes, and a wait for a change.
function opened(env, options = {}, toldLines = []) {
  const state = makeState(env, { ...FAST, ...options });
  for (const told of toldLines) state.told(told);
  const changes = [];
  state.open((change) => changes.push(change));
  return { state, changes };
}
const ofType = (lines, t) => lines.filter((l) => l.t === t);
const lastOf = (lines, t, test = () => true) => lines.filter((l) => l.t === t && test(l)).at(-1);
const settle = (ms = 200) => new Promise((resolve) => setTimeout(resolve, ms));
// The latest line of a type and test in the picture and the changes.
const latest = ({ state, changes }, t, test) => lastOf([...state.picture(), ...changes], t, test) ?? null;

test('nothing is read before open and after close, and no timer is left', async () => {
  const env = world();
  appendLog(logOf(env), [ready(), call()]);
  const calls = [];
  const names = ['openSync', 'readSync', 'statSync', 'readdirSync', 'fstatSync', 'readFileSync', 'lstatSync', 'existsSync'];
  const saved = Object.fromEntries(names.map((name) => [name, fs[name]]));
  for (const name of names) {
    fs[name] = (...args) => {
      calls.push(name);
      return saved[name](...args);
    };
  }
  const timers = () => process.getActiveResourcesInfo().filter((r) => r === 'Timeout').length;
  const before = timers();
  try {
    const state = makeState(env, FAST);
    state.told({ project: 'shop' });
    state.told({ stopping: true });
    assert.deepEqual(state.picture(), []);
    assert.deepEqual(state.projects(), ['shop']);
    await settle(100);
    assert.deepEqual(calls, []);
    const changes = [];
    state.open((change) => changes.push(change));
    state.open((change) => changes.push(change));
    assert.ok(calls.length > 0);
    assert.ok(state.picture().some((l) => l.t === 'log'));
    await waitFor(() => changes.some((l) => l.t === 'project'), 5000, 'the first sessions');
    calls.length = 0;
    state.close();
    state.close();
    assert.deepEqual(calls, []);
    const seen = changes.length;
    appendLog(logOf(env), [call()]);
    state.told({ project: 'other' });
    await settle(300);
    assert.deepEqual(calls, []);
    assert.equal(changes.length, seen);
    assert.deepEqual(state.picture(), []);
    assert.equal(timers(), before);
  } finally {
    Object.assign(fs, saved);
  }
});

test('counts for each hour, minute and rule, over midnight', async () => {
  const env = world();
  const at = (day, hour, minute) => new Date(2026, 11, day, hour, minute, 30).getTime();
  const now = at(16, 0, 30);
  const ts = (ms) => new Date(ms).toISOString();
  appendLog(logOf(env), [
    // Older than the 24 hours: not counted.
    call({ ts: ts(at(14, 23, 0)) }),
    call({ ts: ts(at(15, 23, 10)) }),
    refused({ ts: ts(at(15, 23, 59)), short: 'blocked', reason: 'refused for this target by the rule block[1]: reboot' }),
    call({ ts: ts(at(16, 0, 5)), command: 'df -h', rule: 'df -h' }),
    call({ ts: ts(at(16, 0, 29)), rule: 'review' }),
    refused({ ts: ts(at(16, 0, 29)), short: 'review not available' }),
    refused({ ts: ts(at(16, 0, 30)), short: 'reviewer refused: no' }),
    refused({ ts: ts(at(16, 0, 30)) }),
    refused({ ts: ts(at(16, 0, 30)), short: 'option set by ksproxy' }),
    refused({ ts: ts(at(16, 0, 30)), short: 'blocked', reason: 'no rule number' }),
    refused({ ts: ts(at(16, 0, 30)), short: 'blocked', reason: 'block[7]: no such rule' }),
    call({ ts: ts(at(16, 0, 30)), rule: 'not a rule of the file' }),
    // A call_start is no call, and a ts that is no time, or far after now, counts nothing.
    { ...call({ ts: ts(at(16, 0, 30)), callId: 'c1' }), event: 'call_start' },
    call({ ts: 'never' }),
    call({ ts: ts(at(16, 3, 0)) }),
  ]);
  const { state } = opened(env, { now: () => now });
  try {
    const counts = ofType(state.picture(), 'counts');
    assert.equal(counts.length, 1);
    const [web] = counts;
    assert.deepEqual([web.project, web.kind, web.name], ['shop', 'ssh', 'web1']);
    assert.deepEqual(web.hours, [
      { at: new Date(2026, 11, 15, 23).getTime(), allowed: 1, denied: 1 },
      { at: new Date(2026, 11, 16, 0).getTime(), allowed: 3, denied: 6 },
    ]);
    assert.deepEqual(web.minutes, [
      { at: new Date(2026, 11, 15, 23, 59).getTime(), allowed: 0, denied: 1 },
      { at: new Date(2026, 11, 16, 0, 5).getTime(), allowed: 1, denied: 0 },
      { at: new Date(2026, 11, 16, 0, 29).getTime(), allowed: 1, denied: 1 },
      { at: new Date(2026, 11, 16, 0, 30).getTime(), allowed: 1, denied: 5 },
    ]);
    assert.deepEqual(Object.fromEntries(web.rules.map((r) => [r.rule, [r.allowed, r.denied]])), {
      'allow[0]': [1, 0], 'allow[1]': [1, 0], allow: [1, 0], 'block[1]': [0, 1], block: [0, 2], reviewer: [1, 2], 'no-rule': [0, 1], 'built-in': [0, 1],
    });
  } finally {
    state.close();
  }
});

test('lines with ruleAt: counted at the index of the file for its version, or by the text in the rules history; the record shows the text', () => {
  const env = world();
  const older = { name: 'web1', allow: ['df -h', 'uptime', 'gone'], block: ['reboot'] };
  const now = rulesId('ssh', web1.allow, web1.block);
  const before = rulesId('ssh', older.allow, older.block);
  const placed = (ruleAt, rulesVersion, extra = {}) => call({
    rule: undefined, ruleAt, rulesVersion, ...extra,
  });
  appendLog(logOf(env), [
    placed('allow[1]', now, { command: 'df -h' }),
    placed('allow[0]', before, { command: 'df -h' }),
    placed('allow[2]', before),
    placed('allow[0]', 'cccccccccccccccc'),
    placed('block[0]', before, {
      decision: 'refused', short: 'blocked', reason: 'refused for this target by the rule block[0]: reboot', exitCode: undefined,
    }),
  ]);
  // Two starts: the older rules, then those of the file.
  recordRules(own(env, 'shop'), { ssh: [older] }, { version: '0.20.0', now: new Date(Date.now() - 60000) });
  recordRules(own(env, 'shop'), { ssh: [web1, db1] }, { version: '0.20.0' });
  const s = opened(env);
  try {
    const [web] = ofType(s.state.picture(), 'counts');
    assert.deepEqual(Object.fromEntries(web.rules.map((r) => [r.rule, [r.allowed, r.denied]])), {
      'allow[1]': [2, 0], allow: [2, 0], 'block[1]': [0, 1],
    });
    const lines = ofType(s.state.picture(), 'log');
    const detail = (i) => s.state.record('shop', lines[i].at).detail;
    // In the order of the log: the text of the rule from the history, or the index alone for a version it does not have.
    assert.deepEqual([detail(0).rule, detail(0).ruleAt, detail(0).rulesVersion], ['allow[1] df -h', 'allow[1]', now]);
    assert.equal(detail(1).rule, 'allow[0] df -h');
    assert.equal(detail(2).rule, 'allow[2] gone');
    assert.equal(detail(3).rule, 'allow[0]');
    assert.deepEqual([detail(4).rule, detail(4).ruleAt, detail(4).rulesVersion], ['block[0] reboot', 'block[0]', before]);
    // The cell of a line never shows the rule: only the record does, as before.
    assert.ok(lines.every((l) => !l.command.includes('rule')));
  } finally {
    s.state.close();
  }
});

test('a log renamed between two reads loses no line, and an old place gives its own line until its file is gone', async () => {
  const env = world();
  const file = logOf(env);
  appendLog(file, [ready(), call({ command: 'first' })]);
  const { state, changes } = opened(env, { followMs: 60 });
  try {
    const logs = () => ofType([...state.picture(), ...changes], 'log').map((l) => l.command);
    appendLog(file, [call({ command: 'second' })]);
    const rotated = path.join(logDir(own(env, 'shop')), 'audit-20261216-000000.log');
    fs.renameSync(file, rotated);
    appendLog(file, [call({ command: 'third' })]);
    await waitFor(() => logs().includes('third'), 5000, 'the new file');
    assert.deepEqual(ofType(changes, 'log').map((l) => l.command), ['second', 'third']);
    const second = ofType(changes, 'log').find((l) => l.command === 'second');
    // The record holds the bare command: the rule, the sizes and the reviewer stand in its detail, not after the command.
    assert.equal(state.record('shop', second.at).command, 'second');
    assert.deepEqual(state.older('shop', second.at).map((l) => l.command), ['', 'first']);
    const third = ofType(changes, 'log').find((l) => l.command === 'third');
    // Older lines go on into the older files.
    assert.deepEqual(state.older('shop', third.at).map((l) => l.command), ['', 'first', 'second']);
    fs.rmSync(rotated);
    assert.equal(state.record('shop', second.at), null);
    assert.equal(state.older('shop', second.at), null);
  } finally {
    state.close();
  }
});

test('2,100 lines of 27,000 characters stay under the limit, also with five projects', () => {
  const long = 'x'.repeat(27000);
  // One clock reading for every line: ago reads the clock at each call, and lines of five projects that are a few ms
  // apart would then be ordered by how long the building took.
  const base = Date.now();
  const many = (n) => Array.from({ length: 2100 }, (_, i) => call({ ts: new Date(base - (10000000 - i * 1000 - n)).toISOString(), command: `${i} ${long}` }));
  const one = world();
  appendLog(logOf(one), many(0));
  const single = opened(one);
  try {
    const logs = ofType(single.state.picture(), 'log');
    // A line holds at most CELL_MAX characters of its command: 2,000 of them stay under the 8 MB of the ring.
    assert.equal(logs.length, MAX_LINES);
    assert.equal(logs.at(-1).command.split(' ')[0], '2099');
    assert.equal(logs[0].command.split(' ')[0], '100');
    assert.ok(logs.every((l) => l.cut && l.command.length === CELL_MAX && l.command.endsWith('…')));
    assert.ok(JSON.stringify(single.state.picture()).length < MAX_BYTES);
  } finally {
    single.state.close();
  }
  const projects = Object.fromEntries(['p1', 'p2', 'p3', 'p4', 'p5'].map((name) => [name, { targets: { ssh: [web1] } }]));
  const five = world(projects);
  for (const [n, name] of Object.keys(projects).entries()) appendLog(logOf(five, name), many(n * 10));
  const all = opened(five);
  try {
    const logs = ofType(all.state.picture(), 'log');
    assert.equal(logs.length, MAX_LINES);
    // The newest of all projects: the last 400 lines of each.
    for (const name of Object.keys(projects)) {
      assert.deepEqual(logs.filter((l) => l.project === name).map((l) => Number(l.command.split(' ')[0])), Array.from({ length: 400 }, (_, i) => 1700 + i));
    }
    assert.ok(logs.every((l, i) => i === 0 || l.ms >= logs[i - 1].ms));
  } finally {
    all.state.close();
  }
  // A limit of bytes is kept too.
  const small = opened(one, { max: { lines: MAX_LINES, bytes: 20000 } });
  try {
    const logs = ofType(small.state.picture(), 'log');
    assert.ok(logs.length < 100 && logs.length > 0);
    // The limit is on the JSON of the lines taken one by one, as the ring counts them: the commas and brackets of an array
    // come on top, so the length of the whole array may pass it by a few bytes, by a different amount for each place and path.
    assert.ok(logs.reduce((total, l) => total + JSON.stringify(l).length, 0) <= 20000);
    assert.equal(logs.at(-1).command.split(' ')[0], '2099');
  } finally {
    small.state.close();
  }
});

test('5,000 connections of a port push no call out, in the first read and as they come', async () => {
  const env = world({ shop: { targets: { ssh: [web1] }, portforwards: { ssh: [{ name: 'way', to: '192.0.2.9:80', host: 'bastion1', localPort: 18090 }] } } });
  const connection = { ts: ago(100), event: 'forward_connection', kind: 'fwd', target: 'way' };
  appendLog(logOf(env), [call({ command: 'kept' }), ...Array.from({ length: 5000 }, () => connection)]);
  const { state, changes } = opened(env, { max: { lines: 3, bytes: MAX_BYTES } });
  try {
    assert.deepEqual(ofType(state.picture(), 'log').map((l) => l.command), ['kept']);
    appendLog(logOf(env), Array.from({ length: 5000 }, () => connection));
    appendLog(logOf(env), [call({ command: 'after' })]);
    await waitFor(() => ofType(changes, 'log').length > 0, 5000, 'the call after');
    assert.deepEqual(ofType(state.picture(), 'log').map((l) => l.command), ['kept', 'after']);
    assert.deepEqual(ofType(changes, 'log').map((l) => l.command), ['after']);
    assert.equal(ofType(state.picture(), 'counts')[0].hours[0].allowed, 2);
  } finally {
    state.close();
  }
});

// The states of the targets of shop, as the latest target lines say.
function statesOf(s) {
  const out = {};
  for (const l of [...s.state.picture(), ...s.changes]) if (l.t === 'target') out[l.name] = l.state;
  return out;
}

test('each state of a target: from the log while start opens here, then from session.json joined with the log', async () => {
  const env = world({ shop: { targets: { ssh: [web1, db1, { name: 'app1', host: '192.0.2.11' }, { name: 'app2', host: '192.0.2.12' }] } } });
  appendLog(logOf(env), [
    line('target_opening', 'web1', 'web1.example.com'),
    line('target_up', 'web1'),
    line('target_warn', 'web1', 'something to know'),
    line('target_opening', 'db1', '192.0.2.10'),
    line('target_skipped', 'db1', 'it did not answer'),
    line('target_opening', 'app1', '192.0.2.11'),
  ]);
  const s = opened(env, {}, [{ project: 'shop' }]);
  try {
    await waitFor(() => latest(s, 'project')?.word === 'running here', 5000, 'the word');
    assert.deepEqual(statesOf(s), {
      web1: 'up', db1: 'skipped', app1: 'connecting', app2: null,
    });
    const since = latest(s, 'target', (l) => l.name === 'web1').since;
    assert.equal(typeof since, 'string');
    // READY, and session.json: its states, with the lines that came after it.
    appendLog(logOf(env), [line('target_up', 'app1'), ready(ago(500))]);
    writeSessionFile(env, 'shop', liveSession([record('web1'), record('app1', { state: 'down' }), record('app2', { allow: ['other'] })], {
      selected: [{ kind: 'ssh', name: 'web1' }, { kind: 'ssh', name: 'db1' }, { kind: 'ssh', name: 'app1' }, { kind: 'ssh', name: 'app2' }],
    }));
    await waitFor(() => statesOf(s).db1 === 'skipped' && statesOf(s).app1 === 'down', 5000, 'the session file');
    assert.deepEqual(statesOf(s), {
      web1: 'up', db1: 'skipped', app1: 'down', app2: 'up',
    });
    assert.equal(latest(s, 'target', (l) => l.name === 'app2').otherRules, true);
    appendLog(logOf(env), [line('target_down', 'web1', 'gone', ago(0)), line('target_reconnect', 'app1', 'again', ago(0))]);
    await waitFor(() => statesOf(s).web1 === 'down' && statesOf(s).app1 === 'connecting', 5000, 'DOWN and REOPEN');
    appendLog(logOf(env), [line('target_recovered', 'web1', undefined, ago(0))]);
    await waitFor(() => statesOf(s).web1 === 'up', 5000, 'UP again');
    // A target that the session has and the file no longer has.
    writeInventory(env, 'shop', { targets: { ssh: [db1] } });
    await waitFor(() => latest(s, 'project').targets[0].name === 'db1', 5000, 'the new file');
    assert.deepEqual(latest(s, 'project').targets.map((t) => t.name), ['db1', 'web1', 'app1', 'app2']);
    assert.deepEqual(latest(s, 'target', (l) => l.name === 'web1').fields, []);
    assert.equal(latest(s, 'target', (l) => l.name === 'web1').rules, null);
  } finally {
    s.state.close();
  }
});

test('a project of another start: opening elsewhere from the log, stopped after CLOSED, and a port with a localPort', async () => {
  const env = world({
    shop: {
      targets: { ssh: [web1] },
      portforwards: { ssh: [{ name: 'way', to: '192.0.2.9:80', host: 'bastion1', localPort: 18090, description: 'admin' }, { name: 'quiet', to: '192.0.2.9:81', host: 'bastion1' }] },
    },
  });
  appendLog(logOf(env), [line('target_opening', 'web1', 'web1.example.com')]);
  const s = opened(env);
  try {
    await waitFor(() => latest(s, 'project')?.word === 'opening elsewhere', 5000, 'the word');
    assert.equal(statesOf(s).web1, 'connecting');
    assert.deepEqual(latest(s, 'project').forwards, ['way']);
    appendLog(logOf(env), [
      line('target_up', 'web1'),
      line('target_opening', 'way', undefined, ago(900), 'fwd'),
      line('target_up', 'way', undefined, ago(900), 'fwd'),
      line('target_warn', 'way', 'port 18090 is open to every program on this machine, also to an agent with a shell. No rule and no log of what is sent.', ago(900), 'fwd'),
    ]);
    await waitFor(() => latest(s, 'forward')?.state === 'up', 5000, 'the port');
    assert.deepEqual(latest(s, 'forward'), {
      t: 'forward', project: 'shop', name: 'way', description: 'admin', port: 18090, state: 'up',
    });
    // READY with session.json: the state of the port is that of the file.
    appendLog(logOf(env), [ready(ago(800))]);
    writeSessionFile(env, 'shop', liveSession([record('web1')], { forwards: [{ name: 'way', description: 'admin', state: 'down' }, { name: 7 }] }));
    await waitFor(() => latest(s, 'forward').state === 'down', 5000, 'the state of the file');
    appendLog(logOf(env), [{ ts: ago(10), event: 'session_closing' }, { ts: ago(5), event: 'session_end' }]);
    await waitFor(() => latest(s, 'project').word === 'stopped', 5000, 'stopped');
    assert.deepEqual(statesOf(s), { web1: null });
    assert.equal(latest(s, 'forward').state, null);
  } finally {
    s.state.close();
  }
});

test('a target_skipped before session_start stays, with the missing secret of its text', async () => {
  const env = world({ shop: { targets: { postgres: [{ name: 'pg', host: '192.0.2.23', database: 'shop', user: 'reader', passwordEnv: 'PG_PASS' }], ssh: [web1] } } });
  appendLog(logOf(env), [
    ready(ago(90000)),
    { ts: ago(80000), event: 'session_end' },
    line('target_opening', 'pg', '192.0.2.23', ago(3000), 'pg'),
    line('target_skipped', 'pg', 'PG_PASS is not set', ago(3000), 'pg'),
    line('target_opening', 'web1', 'web1.example.com', ago(2000)),
    line('target_up', 'web1', undefined, ago(2000)),
    line('target_warn', 'web1', 'review is off: REVIEW_KEY is not set', ago(2000)),
    ready(ago(1000)),
  ]);
  writeSessionFile(env, 'shop', liveSession([record('web1')], { selected: [{ kind: 'postgres', name: 'pg' }, { kind: 'ssh', name: 'web1' }] }));
  const s = opened(env, {}, [
    { project: 'shop' },
    { secrets: { project: 'shop', items: [{ name: 'OTHER', source: 'store', since: '2026-12-01T00:00:00Z' }] } },
  ]);
  try {
    await waitFor(() => latest(s, 'project')?.word === 'running here', 5000, 'the word');
    assert.deepEqual(statesOf(s), { pg: 'skipped', web1: 'up' });
    assert.deepEqual(latest(s, 'secrets'), {
      t: 'secrets',
      project: 'shop',
      known: true,
      items: [
        { name: 'OTHER', source: 'store', since: '2026-12-01T00:00:00Z', state: 'set', usedBy: [] },
        { name: 'PG_PASS', source: null, since: null, state: 'missing', usedBy: [{ kind: 'pg', name: 'pg' }] },
        { name: 'REVIEW_KEY', source: null, since: null, state: 'missing', usedBy: [] },
      ],
    });
    // A reconnect that opens it: the secret is no longer missing.
    appendLog(logOf(env), [line('target_reconnect', 'pg', 'again', ago(0), 'pg'), line('target_opening', 'pg', '192.0.2.23', ago(0), 'pg')]);
    s.state.told({ secrets: { project: 'shop', items: [{ name: 'PG_PASS', source: 'typed' }] } });
    await waitFor(() => latest(s, 'secrets').items.find((i) => i.name === 'PG_PASS').state === 'set', 5000, 'the secret');
    assert.deepEqual(latest(s, 'secrets').items.map((i) => [i.name, i.source, i.state]), [['PG_PASS', 'typed', 'set'], ['REVIEW_KEY', null, 'missing']]);
  } finally {
    s.state.close();
  }
});

test('a running call, ended, and one whose session died', async () => {
  const env = world();
  appendLog(logOf(env), [ready(), { ...call({ callId: 'c1' }), event: 'call_start' }, { ...call({ callId: 'c0', target: 'db1' }), event: 'call_start' }, call({ callId: 'c0', target: 'db1' })]);
  writeSessionFile(env, 'shop', liveSession([record('web1'), record('db1')]));
  const s = opened(env, {}, [{ project: 'shop' }]);
  try {
    await waitFor(() => latest(s, 'target', (l) => l.name === 'web1')?.running === 1, 5000, 'the running call');
    assert.equal(latest(s, 'target', (l) => l.name === 'db1').running, 0);
    // The ended call_start of the first read is no line; the running one is STARTED.
    assert.deepEqual(ofType(s.state.picture(), 'log').map((l) => [l.target, l.status]), [['session', 'READY'], ['web1', 'STARTED'], ['db1', 'ok']]);
    const started = ofType(s.state.picture(), 'log')[1];
    appendLog(logOf(env), [call({ callId: 'c1' })]);
    await waitFor(() => latest(s, 'target', (l) => l.name === 'web1').running === 0, 5000, 'the end');
    assert.deepEqual(ofType(s.changes, 'unlog'), [{ t: 'unlog', project: 'shop', at: started.at }]);
    assert.deepEqual(ofType(s.state.picture(), 'log').map((l) => l.status), ['READY', 'ok', 'ok']);
    // Older lines leave out a call_start whose end they read.
    const last = ofType(s.state.picture(), 'log').at(-1);
    assert.deepEqual(s.state.older('shop', last.at).map((l) => l.status), ['READY', 'ok']);
    assert.deepEqual(s.state.older('shop', started.at).map((l) => l.status), ['READY']);
  } finally {
    s.state.close();
  }
  const dead = world();
  appendLog(logOf(dead), [ready(), { ...call({ callId: 'c2' }), event: 'call_start' }]);
  writeSessionFile(dead, 'shop', liveSession([record('web1')], { pid: deadPid() }));
  const d = opened(dead);
  try {
    await waitFor(() => latest(d, 'project')?.word === 'stopped', 5000, 'stopped');
    assert.equal(latest(d, 'target', (l) => l.name === 'web1').running, 0);
  } finally {
    d.state.close();
  }
});

test('10,000 refused calls with 10,000 made-up target names are one count', async () => {
  const env = world();
  appendLog(logOf(env), Array.from({ length: 10000 }, (_, i) => refused({ target: `made-up-${i}` })));
  const s = opened(env);
  try {
    const counts = ofType(s.state.picture(), 'counts');
    assert.equal(counts.length, 1);
    assert.deepEqual([counts[0].kind, counts[0].name, counts[0].hours.reduce((n, h) => n + h.denied, 0)], ['--', 'unknown name', 10000]);
    assert.ok(JSON.stringify(counts).length < 2000);
    appendLog(logOf(env), Array.from({ length: 10000 }, (_, i) => refused({ target: `later-${i}` })));
    await waitFor(() => ofType(s.changes, 'counts').at(-1)?.rules[0].denied === 20000, 10000, 'the counts');
    assert.equal(ofType(s.state.picture(), 'counts').length, 1);
  } finally {
    s.state.close();
  }
});

// Every piece of a connection that FULL has, and its marks. 18082 is the local port of the port forward shop-way, which
// the page shows as 127.0.0.1:18082.
const NEVER = [MARK, ...CONNECTION.filter((piece) => piece !== '18082')];
// Only the strings and numbers that carry text count: the numeric and place fields (times, places as dev:inode:offset)
// are skipped by their key, since a short piece such as 6443 would meet them by chance. A host or a path in any string
// still fails.
const NOT_TEXT = new Set(['at', 'ms', 'since', 'time', 'date', 'ts', 'created', 'expires', 'lastCall', 'firstSeen', 'seq']);
const textsOf = (value, key = null) => {
  if (NOT_TEXT.has(key)) return [];
  if (typeof value === 'string') return [value];
  if (typeof value === 'number') return [String(value)];
  if (value === null || typeof value !== 'object') return [];
  return Object.entries(value).flatMap(([k, v]) => textsOf(v, Array.isArray(value) ? key : k));
};
const leaks = (value) => {
  const texts = textsOf(value);
  return NEVER.filter((piece) => texts.some((text) => (/^\d+$/.test(text) ? text === piece : text.includes(piece))));
};

test('a target of each kind, a port forward and extraCaFiles with marks: only fieldsOf, rulesOf, names and states leave', async () => {
  const full = {
    ...FULL,
    extraCaFiles: [`/home/someone/${MARK}-ca.pem`],
    portforwards: { ssh: [{ ...FULL.portforwards.ssh[0], description: 'shop tunnel' }] },
  };
  const env = world({ shop: full, default: full });
  const opening = (kind, target) => line('target_opening', target, `${MARK} web1.example.com:22 via bastion1`, ago(5000), kind);
  appendLog(logOf(env), [
    opening('ssh', 'web1'), opening('pg', 'pg'), opening('kube', 'kube1'), opening('fwd', 'shop-way'),
    line('target_up', 'web1'), ready(ago(4000)), call(), refused(),
  ]);
  appendLog(logOf(env, 'default'), [opening('ssh', 'web1')]);
  const items = readProjects(env).projects.find((p) => p.name === 'shop').targets;
  writeSessionFile(env, 'shop', liveSession(items.filter((t) => t.kind !== 'mcp').map((t) => ({
    ...t.target, kind: t.kind, state: 'up', extra: MARK,
  })), { forwards: [{ name: 'shop-way', description: MARK, state: 'up' }], secret: MARK }));
  fs.mkdirSync(listenDir(env), { recursive: true });
  newToken(env);
  fs.writeFileSync(path.join(listenDir(env), 'listen.json'), JSON.stringify({
    version: 1,
    pid: process.pid,
    addresses: ['127.0.0.1:7777'],
    tls: true,
    secret: MARK,
    clients: [{
      from: '127.0.0.1', client: 'claude-code', firstSeen: null, lastCall: null, calls: 2, open: 1, wrong: 1, projects: ['shop'], secret: MARK,
    }],
  }));
  const digest = JSON.parse(fs.readFileSync(tokenPath(env), 'utf8')).sha256;
  const s = opened(env, {}, [
    { project: 'shop' },
    { secrets: { project: 'shop', items: [{ name: 'PG_PASS', source: 'command', since: '2026-12-01', value: MARK, command: [MARK] }] } },
    { remembered: [{ name: 'OLD', since: '2026-10-03', value: MARK }] },
  ]);
  try {
    await waitFor(() => latest(s, 'listener')?.on === true && latest(s, 'project', (l) => l.project === 'shop')?.word === 'running here', 5000, 'the sessions');
    appendLog(logOf(env), [opening('ssh', 'web1')]);
    await waitFor(() => ofType(s.changes, 'log').length > 0, 5000, 'the OPENING line as it comes');
    const lines = [...s.state.picture(), ...s.changes].filter((l) => l.t !== 'paths');
    const openings = [...new Map(ofType(lines, 'log').filter((l) => l.status === 'OPENING').map((l) => [`${l.project} ${l.at}`, l])).values()];
    assert.equal(openings.length, 6);
    const records = openings.map((l) => s.state.record(l.project, l.at));
    const older = s.state.older('shop', ofType(lines, 'log').at(-1).at);
    assert.equal(ofType(older, 'log').filter((l) => l.status === 'OPENING').length, 4);
    // The search of the page looks in the cells of these lines: none holds the text of an OPENING line.
    assert.deepEqual(leaks([lines, records, older]), []);
    assert.ok(!JSON.stringify([lines, records, older]).includes(digest));
    assert.deepEqual(latest(s, 'listener'), {
      t: 'listener',
      on: true,
      addresses: ['127.0.0.1:7777'],
      tls: true,
      token: { state: 'ok', created: JSON.parse(fs.readFileSync(tokenPath(env), 'utf8')).created, expires: JSON.parse(fs.readFileSync(tokenPath(env), 'utf8')).expires },
      clients: [{
        from: '127.0.0.1', client: 'claude-code', connected: true, lastCall: null, calls: 2, wrong: 1, projects: ['shop'],
      }],
    });
    assert.deepEqual(latest(s, 'remembered'), { t: 'remembered', items: [{ name: 'OLD', since: '2026-10-03' }] });
    // Settings and rules are exactly those of fieldsOf and rulesOf.
    for (const project of readProjects(env).projects) {
      for (const item of project.targets) {
        const shown = latest(s, 'target', (l) => l.project === (project.name ?? 'default') && l.name === item.name && l.fields.length === fieldsOf(item).length);
        assert.deepEqual(shown.fields, fieldsOf(item), item.name);
        assert.deepEqual(shown.rules, rulesOf(item), item.name);
        // The JSON view is the entry as written, by the allowlist of jsonOf: the same tree, with no mark in it.
        assert.deepEqual(shown.json, jsonOf(item, writtenOf(item)), item.name);
        assert.deepEqual(Object.keys(shown.json), ['name', ...Object.keys(writtenOf(item)).filter((key) => key !== 'name')], item.name);
        assert.deepEqual(leaks(shown.json), [], item.name);
      }
    }
    assert.deepEqual(latest(s, 'forward'), {
      t: 'forward', project: 'shop', name: 'shop-way', description: 'shop tunnel', port: 18082, state: 'up',
    });
  } finally {
    s.state.close();
  }
});

test('the JSON view of an inventory that is not valid, with a mark in every field and a field of a later version: no mark in the whole stream, every value [hidden]', async () => {
  const marks = {
    host: `${MARK}-1`, port: `${MARK}-2`, user: `${MARK}-3`, database: `${MARK}-4`, url: `${MARK}-5`, baseUrl: `${MARK}-6`, tunnel: { host: `${MARK}-7`, jumps: [`${MARK}-8`] }, jumps: [`${MARK}-9`], options: [`${MARK}-10`],
    headers: { Authorization: `${MARK}-11` }, init: [`${MARK}-12`], identityFile: `${MARK}-13`, folder: `${MARK}-14`, program: `${MARK}-15`, kubeconfig: `${MARK}-16`,
    description: `${MARK}-17`, passwordEnv: `${MARK}-18`, allow: [`${MARK}-19`], block: [`${MARK}-20`], futureField: { host: `${MARK}-21`, list: [`${MARK}-22`] },
  };
  const env = world({ later: { targets: { ssh: [{ name: 'web1', ...marks }], postgres: [{ name: 'pg', ...marks }], http: [{ name: 'api', ...marks }] } } });
  const s = opened(env);
  try {
    await waitFor(() => latest(s, 'target', (l) => l.project === 'later' && l.kind === 'ssh') !== undefined, 5000, 'the target lines');
    const lines = [...s.state.picture(), ...s.changes].filter((l) => l.t !== 'paths');
    assert.deepEqual(leaks(lines), []);
    assert.ok(!JSON.stringify(lines).includes(MARK));
    const hidden = Object.fromEntries(Object.keys(marks).map((key) => [key, '[hidden]']));
    hidden.tunnel = { host: '[hidden]', jumps: '[hidden]' };
    hidden.headers = { Authorization: '[hidden]' };
    hidden.futureField = { host: '[hidden]', list: '[hidden]' };
    for (const [kind, name] of [['ssh', 'web1'], ['pg', 'pg'], ['http', 'api']]) {
      const one = latest(s, 'target', (l) => l.project === 'later' && l.kind === kind);
      assert.deepEqual(one.json, { name, ...hidden }, name);
      assert.equal(one.rules, null);
    }
  } finally {
    s.state.close();
  }
});

test('a broken inventory, one that cannot be read, a broken session.json and a projects folder that cannot be read', async () => {
  const env = world({
    shop: '{ not json',
    raw: { targets: { ssh: [{ name: 'web1', host: 'web1.example.com', description: 'web box', bogus: true }, { host: 'x' }] } },
    locked: { targets: { ssh: [web1] } },
  });
  const root = typeof process.getuid === 'function' && process.getuid() === 0;
  fs.chmodSync(inventoryPath(own(env, 'locked')), 0o000);
  writeSessionFile(env, 'shop', '{ broken');
  appendLog(logOf(env), [ready()]);
  const s = opened(env);
  try {
    await waitFor(() => latest(s, 'project', (l) => l.project === 'shop')?.word === 'stopped', 5000, 'the word');
    const project = (name) => latest(s, 'project', (l) => l.project === name);
    assert.equal(project('shop').error, NOT_VALID);
    assert.deepEqual(project('shop').targets, []);
    assert.equal(project('raw').error, NOT_VALID);
    assert.deepEqual(project('raw').targets, [{ kind: 'ssh', name: 'web1' }]);
    assert.deepEqual(latest(s, 'target', (l) => l.project === 'raw'), {
      t: 'target',
      project: 'raw',
      kind: 'ssh',
      name: 'web1',
      description: null,
      state: null,
      since: null,
      otherRules: false,
      running: 0,
      fields: [{ name: 'description', value: 'set' }],
      rules: null,
      // The entry of a file that is not valid: its name, and every other value hidden.
      json: {
        name: 'web1', host: '[hidden]', description: '[hidden]', bogus: '[hidden]',
      },
    });
    if (!root) assert.equal(project('locked').error, CANNOT_READ);
  } finally {
    fs.chmodSync(inventoryPath(own(env, 'locked')), 0o600);
    s.state.close();
  }
  if (root) return;
  const folder = world({ default: { targets: { ssh: [web1] } }, shop: { targets: { ssh: [web1] } } });
  fs.chmodSync(path.join(folder.KSPROXY_CONFIG_DIR, 'projects'), 0o000);
  const f = opened(folder);
  try {
    assert.deepEqual(ofType(f.state.picture(), 'projects'), [{ t: 'projects', names: ['default'], problem: true }]);
  } finally {
    fs.chmodSync(path.join(folder.KSPROXY_CONFIG_DIR, 'projects'), 0o700);
    f.state.close();
  }
});

// A server on the control socket of a project that counts its connections and answers each line.
async function countingServer(env, name) {
  fs.mkdirSync(socketDir(own(env, name)), { recursive: true });
  const server = net.createServer((conn) => {
    server.count += 1;
    conn.on('data', () => conn.end('{}\n'));
  });
  server.count = 0;
  await new Promise((resolve) => { server.listen(controlSocketPath(own(env, name)), resolve); });
  return server;
}

test('no connection to the control socket of this start, and one for each change of the session.json of another', async () => {
  const env = world({ shop: { targets: { ssh: [web1] } }, other: { targets: { ssh: [web1] } } });
  for (const name of ['shop', 'other']) {
    appendLog(logOf(env, name), [ready()]);
    writeSessionFile(env, name, liveSession([record('web1')], { project: name }));
  }
  const here = await countingServer(env, 'shop');
  const there = await countingServer(env, 'other');
  const s = opened(env, {}, [{ project: 'shop' }]);
  try {
    await waitFor(() => latest(s, 'project', (l) => l.project === 'other')?.word === 'running elsewhere', 5000, 'the word');
    await settle(300);
    assert.deepEqual([here.count, there.count], [0, 1]);
    writeSessionFile(env, 'other', liveSession([record('web1')], { project: 'other', startedAt: ago(1) }));
    await waitFor(() => there.count === 2, 5000, 'the second connection');
    await settle(300);
    assert.deepEqual([here.count, there.count], [0, 2]);
  } finally {
    s.state.close();
    here.close();
    there.close();
  }
});

test('told: only good names, sources and dates; remembered null; stopping; the default project; projects', async () => {
  const env = world({ default: { targets: { ssh: [web1] } } });
  const s = opened(env);
  try {
    s.state.told({ project: 'default' });
    s.state.told({ project: 7 });
    s.state.told({ secrets: { project: null, items: [{ name: 'GOOD', source: 'env' }, { name: 'bad name', source: 'env' }, { name: 'X', source: 'elsewhere' }, 'no object', { name: 'Y', source: 'store', since: 'yesterday' }] } });
    s.state.told({ secrets: { project: 7, items: [] } });
    s.state.told({ secrets: { project: 'shop', items: 'none' } });
    s.state.told({ remembered: null });
    s.state.told({ stopping: false });
    await waitFor(() => latest(s, 'remembered') !== null, 5000, 'the told lines');
    assert.deepEqual(latest(s, 'remembered'), { t: 'remembered', items: null });
    assert.deepEqual(latest(s, 'secrets').items.map((i) => [i.name, i.source, i.since, i.state]), [['GOOD', 'env', null, 'set'], ['Y', 'store', null, 'set']]);
    assert.equal(latest(s, 'project').own, true);
    s.state.told({ stopping: true });
    await waitFor(() => latest(s, 'hello').stopping, 5000, 'stopping');
    assert.deepEqual(s.state.projects(), ['default']);
    assert.equal(s.state.older('nothing', '1:2:3'), null);
    assert.equal(s.state.older('default', 'no place'), null);
    assert.equal(s.state.record('default', '1:2:3'), null);
  } finally {
    s.state.close();
  }
});

test('a project added later is read and followed; one that is gone is no longer; a read that fails is tried again', async () => {
  const env = world();
  let fail = false;
  const s = opened(env, {
    now: () => {
      if (fail) throw new Error('now failed');
      return Date.now();
    },
  });
  try {
    writeInventory(env, 'more', { targets: { ssh: [web1] } });
    appendLog(logOf(env, 'more'), [call({ command: 'from more' })]);
    await waitFor(() => ofType(s.changes, 'log').some((l) => l.project === 'more'), 5000, 'the new project');
    assert.deepEqual(latest(s, 'projects').names, ['more', 'shop']);
    appendLog(logOf(env, 'more'), [call({ command: 'followed' })]);
    await waitFor(() => ofType(s.changes, 'log').some((l) => l.command === 'followed'), 5000, 'followed');
    fs.rmSync(inventoryPath(own(env, 'more')));
    await waitFor(() => latest(s, 'projects').names.length === 1, 5000, 'gone');
    fail = true;
    await settle(200);
    fail = false;
    appendLog(logOf(env), [call({ command: 'still' })]);
    await waitFor(() => ofType(s.changes, 'log').some((l) => l.command === 'still'), 5000, 'still read');
  } finally {
    s.state.close();
  }
});

test('the text an agent typed stands in its log line as typed, and nothing of the connection of the target leaves with it', () => {
  const BOOTSTRAP = 'kafka-broker-mark.example.com:9093';
  const HOST = 'es-host-mark.example.com';
  const env = world({
    default: { targets: { kafka: [{ name: 'kafka-prod', bootstrap: BOOTSTRAP, allow: ['topics --list'] }], elasticsearch: [{ name: 'es-prod', url: `https://${HOST}:9200`, allow: ['GET /'] }] } },
  });
  const typed = 'topics --list --bootstrap-server kafka:9093';
  appendLog(auditLogPath(withProject(env, null)), [ready(), {
    ts: ago(900), tool: 'kafka_exec', kind: 'kafka', target: 'kafka-prod', command: typed, decision: 'refused', short: 'option set by ksproxy', reason: 'the option --bootstrap-server is set by ksproxy for this target and cannot be given',
  }, {
    ts: ago(800), tool: 'elasticsearch_request', kind: 'es', target: 'es-prod', request: { method: 'GET', path: '/' }, decision: 'allowed', rule: 'GET /', exitCode: 0, durationMs: 10, httpStatus: 200,
  }]);
  const state = makeState(env, FAST);
  state.open(() => {});
  const lines = state.picture();
  state.close();
  const texts = JSON.stringify(lines);
  assert.equal(ofType(lines, 'project')[0].error, null);
  assert.ok(ofType(lines, 'target').every((l) => l.rules !== null));
  const refusal = ofType(lines, 'log').find((l) => l.target === 'kafka-prod');
  assert.equal(refusal.command, `${typed}  [option set by ksproxy]`);
  assert.equal(refusal.kind, 'kfk');
  assert.equal(ofType(lines, 'log').find((l) => l.target === 'es-prod').kind, 'es');
  for (const piece of [BOOTSTRAP, 'kafka-broker-mark', HOST, 'es-host-mark']) assert.equal(texts.includes(piece), false, piece);
  // The port is looked for where a connection could show it (after a colon, or as the value of a port key), never as bare digits:
  // the picture holds times in ms, ids and offsets, and the start of an hour such as 1797559200000 holds 9200 by chance.
  for (const pattern of [/:9200(?!\d)/, /"port":\s*"?9200(?!\d)/]) assert.doesNotMatch(texts, pattern, String(pattern));
});

test('records: a call whole with its detail, a line of no entry, and a place that is no line', () => {
  const env = world();
  const long = `${'y'.repeat(CELL_MAX + 500)} end`;
  appendLog(logOf(env), [
    call({
      command: long, from: '192.0.2.40', client: 'claude', callId: 'c9', stdoutBytes: 12, timedOut: false, review: { certainty: 'sure', reason: 'fine' }, host: MARK,
    }),
    { ts: ago(10), event: 'forward_connection', kind: 'fwd', target: 'way' },
    '[1, 2]\n',
    'not json\n',
  ]);
  const s = opened(env);
  try {
    const [first] = ofType(s.state.picture(), 'log');
    assert.equal(first.cut, true);
    assert.equal(first.command.length, CELL_MAX);
    assert.ok(first.command.endsWith('…'));
    const whole = s.state.record('shop', first.at);
    assert.equal(whole.command, long);
    assert.deepEqual(whole.detail, {
      decision: 'allowed', rule: 'uptime', from: '192.0.2.40', client: 'claude', callId: 'c9', exitCode: 0, durationMs: 300, stdoutBytes: 12, timedOut: false, review: { certainty: 'sure', reason: 'fine' },
    });
    const [dev, ino, offset] = first.at.split(':');
    const size = fs.statSync(logOf(env)).size;
    const lines = fs.readFileSync(logOf(env), 'utf8').split('\n');
    const second = Number(offset) + Buffer.byteLength(lines[0]) + 1;
    const third = second + Buffer.byteLength(lines[1]) + 1;
    assert.equal(s.state.record('shop', `${dev}:${ino}:${second}`), null);
    assert.equal(s.state.record('shop', `${dev}:${ino}:${third}`), null);
    assert.equal(s.state.record('shop', `${dev}:${ino}:${third + Buffer.byteLength(lines[2]) + 1}`), null);
    assert.equal(s.state.record('shop', `${dev}:${ino}:5`), null);
    assert.equal(s.state.record('shop', `${dev}:${ino}:${size + 10}`), null);
    assert.equal(s.state.record('shop', `${dev}:${ino}:${size}`), null);
    assert.deepEqual(s.state.older('shop', `${dev}:${ino}:${size}`).map((l) => l.status), ['ok']);
  } finally {
    s.state.close();
  }
});

test('records hold the bare command: no from before it, no rule, size, reason or review after it; the line of the table keeps them', () => {
  const env = world();
  appendLog(logOf(env), [
    call({ command: 'select 1', from: '192.0.2.40', stdoutBytes: 12, stderrBytes: 3, review: { certainty: 'sure', reason: 'only reads' } }),
    call({ command: 'drop table x', decision: 'refused', rule: undefined, short: 'not on allowlist', reason: 'a long reason', from: '192.0.2.40' }),
    { ts: ago(10), event: 'list', from: '192.0.2.40' },
  ]);
  const s = opened(env);
  try {
    const lines = ofType(s.state.picture(), 'log');
    assert.equal(lines.length, 3);
    const byStatus = (status) => lines.find((line) => line.status === status);
    const ok = s.state.record('shop', byStatus('ok').at);
    assert.equal(ok.command, 'select 1');
    assert.equal(ok.detail.stdoutBytes, 12);
    assert.equal(ok.detail.stderrBytes, 3);
    assert.equal(ok.detail.review.reason, 'only reads');
    assert.equal(ok.detail.from, '192.0.2.40');
    assert.equal(byStatus('ok').command, 'from 192.0.2.40  select 1  (reviewer: only reads)');
    const denied = s.state.record('shop', byStatus('DENIED').at);
    assert.equal(denied.command, 'drop table x');
    assert.deepEqual([denied.detail.short, denied.detail.reason], ['not on allowlist', 'a long reason']);
    assert.equal(byStatus('DENIED').command, 'from 192.0.2.40  drop table x  [not on allowlist]');
    assert.equal(s.state.record('shop', byStatus('LIST').at).command, 'list_targets');
  } finally {
    s.state.close();
  }
});

test('records and lines: the code of a web answer shows as the status, and an httpStatus out of range is ignored', () => {
  const env = world();
  const web = { kind: 'http', tool: 'http_request', target: 'api' };
  appendLog(logOf(env), [
    call({ ...web, command: 'GET /a', exitCode: 0, httpStatus: 201 }),
    call({ ...web, command: 'GET /b', exitCode: 1, httpStatus: 404 }),
    ...[99, 600, 1.5, '404', null].map((httpStatus) => call({ ...web, command: 'GET /c', exitCode: 1, httpStatus })),
  ]);
  const s = opened(env);
  try {
    const lines = ofType(s.state.picture(), 'log');
    assert.deepEqual(lines.map((l) => [l.status, l.color]), [
      ['201', 'green'], ['404', 'yellow'], ['exit 1', 'yellow'], ['exit 1', 'yellow'], ['exit 1', 'yellow'], ['exit 1', 'yellow'], ['exit 1', 'yellow'],
    ]);
    assert.equal(s.state.record('shop', lines[1].at).detail.httpStatus, 404);
    for (const line of lines.slice(2)) assert.ok(!('httpStatus' in s.state.record('shop', line.at).detail));
  } finally {
    s.state.close();
  }
});

test('older gives OLDER_LINES lines, from older files too', () => {
  const env = world();
  const dir = logDir(own(env, 'shop'));
  appendLog(path.join(dir, 'audit-20261211-000000.log'), Array.from({ length: 50 }, (_, i) => call({ command: `old ${i}` })));
  fs.mkdirSync(path.join(dir, 'audit-20261210-000000.log'));
  appendLog(logOf(env), Array.from({ length: 300 }, (_, i) => call({ command: String(i) })));
  const s = opened(env);
  try {
    const logs = ofType(s.state.picture(), 'log');
    const older = s.state.older('shop', logs.at(-1).at);
    assert.equal(older.length, OLDER_LINES);
    assert.deepEqual([older[0].command, older.at(-1).command], ['99', '298']);
    const few = s.state.older('shop', logs.find((l) => l.command === '3').at);
    assert.deepEqual(few.map((l) => l.command), [...Array.from({ length: 50 }, (_, i) => `old ${i}`), '0', '1', '2']);
  } finally {
    s.state.close();
  }
});

test('what the follower gives that is no entry, an entry that gives no cells, and lines read while closing', async () => {
  const env = world();
  appendLog(logOf(env), ['{"event":"target_up","kind":"ssh","target":{"toString":5}}\n', call({ command: 'one' })]);
  const s = opened(env);
  try {
    assert.deepEqual(ofType(s.state.picture(), 'log').map((l) => l.command), ['one']);
    appendLog(logOf(env), ['[1]\n', '5\n', '{"event":"target_up","kind":"ssh","target":{"toString":5}}\n', call({ command: 'two' })]);
    await waitFor(() => ofType(s.changes, 'log').length === 1, 5000, 'the next call');
    assert.deepEqual(ofType(s.changes, 'log').map((l) => l.command), ['two']);
    // Read by the last read of the follower while it stops, and a told line just before: nothing goes out.
    appendLog(logOf(env), [call({ command: 'three' })]);
    s.state.told({ stopping: true });
    const seen = s.changes.length;
    s.state.close();
    await settle(100);
    assert.equal(s.changes.length, seen);
  } finally {
    s.state.close();
  }
});

test('a log that is a folder, an older file that is a folder, and older files left out of the first read', () => {
  const env = world();
  fs.mkdirSync(logOf(env), { recursive: true });
  const dir = logDir(own(env, 'shop'));
  fs.mkdirSync(path.join(dir, 'audit-20261216-000000.log'));
  const old = (stamp) => path.join(dir, `audit-${stamp}.log`);
  appendLog(old('20261215-000000'), [ready(ago(3000)), call({ command: 'kept' })]);
  appendLog(old('20261214-000000'), [call({ command: 'too old', ts: ago(3 * 86400000) })]);
  fs.utimesSync(old('20261214-000000'), new Date(Date.now() - 3 * 86400000), new Date(Date.now() - 3 * 86400000));
  fs.utimesSync(old('20261215-000000'), new Date(Date.now() - 3 * 86400000), new Date(Date.now() - 3 * 86400000));
  const s = opened(env);
  try {
    assert.deepEqual(ofType(s.state.picture(), 'log').map((l) => l.command), ['', 'kept']);
    const kept = ofType(s.state.picture(), 'log')[1];
    assert.deepEqual(s.state.older('shop', kept.at).map((l) => l.command), ['too old', '']);
    assert.deepEqual(s.state.older('shop', `${kept.at.split(':').slice(0, 2).join(':')}:0`).map((l) => l.command), ['too old']);
  } finally {
    s.state.close();
  }
});

test('the sessions: a tick that waits is not started twice, a close during the wait sends nothing, and a read that throws', async () => {
  const env = world({ shop: { targets: { ssh: [web1] } }, other: { targets: { ssh: [web1] } } });
  writeSessionFile(env, 'other', liveSession([record('web1')], { project: 'other' }));
  fs.mkdirSync(socketDir(own(env, 'other')), { recursive: true });
  const conns = new Set();
  const silent = net.createServer((conn) => conns.add(conn));
  await new Promise((resolve) => { silent.listen(controlSocketPath(own(env, 'other')), resolve); });
  try {
    const s = opened(env, { sessionMs: 10, waitMs: 200 });
    await waitFor(() => conns.size === 1, 5000, 'the wait');
    await settle(50);
    assert.equal(conns.size, 1);
    s.state.close();
    const seen = s.changes.length;
    await settle(300);
    assert.equal(s.changes.length, seen);
  } finally {
    for (const conn of conns) conn.destroy();
    silent.close();
  }
  fs.mkdirSync(listenDir(env), { recursive: true });
  fs.writeFileSync(path.join(listenDir(env), 'listen.json'), JSON.stringify({
    version: 1, pid: process.pid, addresses: ['127.0.0.1:7777'], tls: false, clients: [],
  }));
  let fail = true;
  const t = opened(env, {
    live: () => {
      if (fail) throw new Error('no');
      return true;
    },
  });
  try {
    await settle(150);
    assert.equal(latest(t, 'listener').on, false);
    fail = false;
    await waitFor(() => latest(t, 'listener').on, 5000, 'the listener');
    assert.deepEqual(latest(t, 'listener').token, { state: 'none', created: null, expires: null });
  } finally {
    t.state.close();
  }
});

test('an onChange that throws does not stop the state', async () => {
  const env = world();
  const state = makeState(env, FAST);
  const changes = [];
  let fail = false;
  state.open((change) => {
    if (fail) {
      fail = false;
      throw new Error('cannot take it');
    }
    changes.push(change);
  });
  try {
    await waitFor(() => ofType(changes, 'project').length > 0, 5000, 'the first tick');
    fail = true;
    state.told({ stopping: true });
    await waitFor(() => !fail, 5000, 'the throw');
    appendLog(logOf(env), [call({ command: 'later' })]);
    await waitFor(() => ofType(changes, 'log').length === 1, 5000, 'the next');
    assert.equal(ofType(changes, 'log')[0].command, 'later');
  } finally {
    state.close();
  }
});

test('a project added later: its first read keeps only the lines that stay, they go out once, and a removed project sends nothing', async () => {
  const env = world();
  appendLog(logOf(env), [call({ command: 'shop', ts: ago(10) })]);
  const s = opened(env, { max: { lines: 50, bytes: MAX_BYTES } });
  try {
    writeInventory(env, 'more', { targets: { ssh: [web1] } });
    appendLog(logOf(env, 'more'), Array.from({ length: 3000 }, (_, i) => call({ command: `more ${i}`, ts: ago(100000 - i) })));
    await waitFor(() => latest(s, 'projects').names.length === 2, 5000, 'the new project');
    await settle(100);
    const sent = ofType(s.changes, 'log');
    assert.equal(sent.length, 49);
    assert.deepEqual(sent.map((l) => l.command), Array.from({ length: 49 }, (_, i) => `more ${2951 + i}`));
    assert.deepEqual(ofType(s.state.picture(), 'log').map((l) => l.command).at(-1), 'shop');
    fs.rmSync(inventoryPath(own(env, 'more')));
    await waitFor(() => latest(s, 'projects').names.length === 1, 5000, 'gone');
    const seen = s.changes.length;
    appendLog(logOf(env, 'more'), [call({ command: 'after' })]);
    await settle(150);
    assert.ok(!s.changes.slice(seen).some((l) => l.project === 'more'));
  } finally {
    s.state.close();
  }
});

test('a project added later with six full log files stays within 64 MB of heap', () => {
  const env = world();
  const script = `
    import fs from 'node:fs';
    import path from 'node:path';
    import { auditLogPath, inventoryPath, withProject } from './src/inventory/paths.js';
    import { makeState } from './src/web/state.js';
    const env = JSON.parse(process.argv[1]);
    const s = makeState(env, { sessionMs: 100, followMs: 100 });
    let changes = 0;
    s.open(() => { changes += 1; });
    const own = withProject(env, 'late');
    fs.mkdirSync(path.dirname(inventoryPath(own)), { recursive: true });
    fs.writeFileSync(inventoryPath(own), JSON.stringify({ targets: { ssh: [{ name: 'web1', host: 'web1.example.com' }] } }));
    const log = auditLogPath(own);
    fs.mkdirSync(path.dirname(log), { recursive: true });
    const line = JSON.stringify({ ts: new Date().toISOString(), tool: 'ssh_exec', kind: 'ssh', target: 'web1', command: 'u', decision: 'allowed', exitCode: 0 }) + '\\n';
    const text = line.repeat(Math.floor(5 * 1024 * 1024 / line.length));
    for (let i = 0; i < 5; i += 1) fs.writeFileSync(path.join(path.dirname(log), 'audit-2026121' + i + '-000000.log'), text);
    fs.writeFileSync(log, text);
    setTimeout(() => { s.close(); process.stdout.write(String(changes)); }, 3000);
  `;
  const r = spawnSync(process.execPath, ['--max-old-space-size=64', '--input-type=module', '-e', script, JSON.stringify(env)], {
    cwd: path.resolve(path.dirname(new URL(import.meta.url).pathname), '..'), encoding: 'utf8', timeout: 60000,
  });
  assert.equal(r.status, 0, r.stderr);
  assert.ok(Number(r.stdout) > 0 && Number(r.stdout) < MAX_LINES + 100, r.stdout);
});

test('the first read counts the calls of a target that only the session has, with the rules of the session', () => {
  const env = world();
  appendLog(logOf(env), [
    ready(),
    call({ target: 'app9' }),
    refused({ short: 'blocked', reason: 'blocked by block[0]: rm *' }),
  ]);
  writeSessionFile(env, 'shop', liveSession([record('app9'), record('web1', { block: ['other'] })]));
  const s = opened(env);
  try {
    const counts = ofType(s.state.picture(), 'counts');
    assert.deepEqual(counts.map((c) => [c.name, c.rules.map((r) => r.rule)]), [['app9', ['allow']], ['web1', ['block']]]);
  } finally {
    s.state.close();
  }
});

test('the names start tells are at most 1,000, and a secret file of a kind is never listed', async () => {
  const env = world();
  const ssh = kindByKey('ssh');
  const saved = ssh.secrets;
  ssh.secrets = () => ({ env: ['WEB_KEY'], files: [`/home/someone/${MARK}`], users: ['WEB_USER'] });
  const s = opened(env);
  try {
    for (let i = 0; i < 1005; i += 1) s.state.told({ project: `p${i}` });
    s.state.told({ project: 'p1' });
    assert.equal(s.state.projects().length, 1001);
    await waitFor(() => latest(s, 'secrets').items.length > 0, 5000, 'the secrets');
    assert.deepEqual(latest(s, 'secrets').items.map((i) => i.name), ['WEB_KEY']);
    assert.deepEqual(leaks(s.changes), []);
  } finally {
    ssh.secrets = saved;
    s.state.close();
  }
});

test('the paths line: once, in the picture, only node and bin, whatever the options hold; in no other line, record, older line or error', async () => {
  const NODE = '/opt/node/bin/node';
  const BIN = '/opt/ksproxy/bin/ksproxy.js';
  const env = world({ shop: { targets: { ssh: [web1] } }, broken: '{ not json' });
  appendLog(logOf(env), [ready(), call()]);
  const s = opened(env, {
    node: NODE, bin: BIN, extra: 'x', host: 'web1.example.com',
  });
  try {
    const picture = s.state.picture();
    assert.deepEqual(ofType(picture, 'paths'), [{ t: 'paths', node: NODE, bin: BIN }]);
    assert.deepEqual(Object.keys(ofType(picture, 'paths')[0]), ['t', 'node', 'bin']);
    await settle(150);
    const log = ofType(picture, 'log')[0];
    const others = [...picture.filter((l) => l.t !== 'paths'), ...s.changes, ...s.state.older('shop', log.at), s.state.record('shop', log.at)];
    assert.ok(ofType(picture, 'project').some((l) => l.error !== null));
    for (const l of others) assert.ok(!JSON.stringify(l).includes('/opt/'), JSON.stringify(l));
    assert.equal(ofType(s.changes, 'paths').length, 0);
  } finally {
    s.state.close();
  }
});

test('the paths line by default: this node and bin/ksproxy.js of this tree', () => {
  const env = world();
  const s = opened(env);
  try {
    const [line] = ofType(s.state.picture(), 'paths');
    assert.equal(line.node, process.execPath);
    assert.equal(line.bin, path.join(path.dirname(new URL('../package.json', import.meta.url).pathname), 'bin', 'ksproxy.js'));
    assert.ok(fs.existsSync(line.bin));
  } finally {
    s.state.close();
  }
});

test('told {ended}: the project is no longer run by this start, with its secrets, and a bad name is ignored', async () => {
  const env = world({ shop: FULL });
  const s = opened(env);
  try {
    s.state.told({ project: 'shop' });
    s.state.told({ project: null });
    s.state.told({ secrets: { project: 'shop', items: [{ name: 'PG_PASS', source: 'env' }] } });
    await waitFor(() => latest(s, 'project', (l) => l.project === 'shop')?.own === true, 5000, 'own');
    s.state.told({ ended: 7 });
    s.state.told({ ended: 'shop' });
    s.state.told({ ended: null });
    await waitFor(() => latest(s, 'project', (l) => l.project === 'shop')?.own === false, 5000, 'not own');
    assert.ok(!s.state.projects().includes('default'));
    assert.deepEqual(latest(s, 'secrets', (l) => l.project === 'shop').items.filter((i) => i.state === 'set'), []);
  } finally {
    s.state.close();
  }
});

test('the error of a project says it could not be read by the flag of the error, not by its text', () => {
  assert.equal(CANNOT_READ, 'could not read the inventory');
  // A value that the API of the page sends.
  assert.equal(NOT_VALID, 'not valid');
  assert.equal(errorText('any words', true), CANNOT_READ);
  assert.equal(errorText('could not read inventory "/x": y', undefined), NOT_VALID);
  assert.equal(errorText(null, undefined), null);
});
