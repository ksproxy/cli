import test, { after, before, beforeEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { KINDS } from '../src/kinds/index.js';
import { decide, tokenizeSshCommand } from '../src/rules/allowlist.js';
import { clock } from '../src/log/audit.js';
import { answerCall, callTool } from '../src/server/tools.js';
import { main } from '../src/cli/cli.js';
import { writeSession } from '../src/server/session.js';
import { rulesId } from '../src/rules/rules-id.js';
import { logLine } from './log-line.js';
import { fakeProcess, waitFor } from './start-helpers.js';
import { tempDir } from './temp.js';

// A call_start entry is written just before an allowed call runs, with a callId that the entry ending the call
// carries too, so that a call cut off by a killed ksproxy still has a line in the audit log.

const CALL_ID = /^[0-9a-f]{16}$/;
const NODE_DIR = path.dirname(process.execPath);

let base;
let cwd;
let logs;
let auditLog;
let env;

function script(file, lines) {
  fs.writeFileSync(file, ['#!/usr/bin/env node', ...lines, ''].join('\n'), { mode: 0o755 });
}

before(() => {
  base = fs.realpathSync(tempDir('ks-cs-'));
  cwd = path.join(base, 'work');
  logs = path.join(base, 'st', 'logs');
  auditLog = path.join(logs, 'audit.log');
  fs.mkdirSync(cwd);
  fs.mkdirSync(path.join(base, 'st', 'session'), { recursive: true });
  fs.mkdirSync(logs, { recursive: true, mode: 0o700 });
  // Prints the last entry of the audit log as it is while the program runs.
  script(path.join(cwd, 'started.js'), [
    "const fs = require('node:fs');",
    `const lines = fs.readFileSync(${JSON.stringify(auditLog)}, 'utf8').trim().split('\\n');`,
    'process.stdout.write(lines.at(-1));',
  ]);
  // Runs until the file go appears in its folder, at most 20 s.
  script(path.join(cwd, 'wait.js'), [
    "const fs = require('node:fs');",
    "const timer = setInterval(() => { if (fs.existsSync('go')) { clearInterval(timer); process.exit(0); } }, 20);",
    'setTimeout(() => process.exit(1), 20000);',
  ]);
  env = {
    ...process.env,
    KSPROXY_STATE_DIR: path.join(base, 'st'),
    KSPROXY_CONFIG_DIR: path.join(base, 'cfg'),
  };
  const local = {
    kind: 'local', description: '', cwd, path: `${NODE_DIR}:/usr/bin:/bin`, protected: [], state: 'up',
  };
  writeSession(path.join(base, 'st', 'session'), {
    version: 1,
    pid: process.pid,
    startedAt: '2026-11-20T00:00:00.000Z',
    targets: [
      { ...local, name: 'infra', allow: ['./started.js', './wait.js'] },
      {
        ...local, name: 'checked', allow: [], review: true, programs: ['ls'],
      },
    ],
  });
});

after(() => fs.rmSync(base, { recursive: true, force: true }));

beforeEach(() => fs.rmSync(auditLog, { force: true }));

function entries() {
  if (!fs.existsSync(auditLog)) return [];
  return fs.readFileSync(auditLog, 'utf8').trim().split('\n').filter(Boolean).map((line) => JSON.parse(line));
}

async function log(args = []) {
  const proc = fakeProcess();
  const code = await main(['log', ...args], env, { process: proc });
  assert.equal(code, 0);
  return proc.stdout.text.trimEnd().split('\n');
}

const local = (command, target = 'infra', host = {}) => callTool('local_exec', { target, command }, env, host);

test('the direct path writes call_start before the program runs, and the end entry has the same callId', async () => {
  const r = await local('./started.js');
  assert.equal(r.isError, false, r.text);
  const seen = JSON.parse(r.text.slice(r.text.indexOf('--- stdout ---\n') + 15));
  const [start, end] = entries();
  assert.equal(entries().length, 2);
  assert.deepEqual(seen, start);
  assert.deepEqual(Object.keys(start), ['ts', 'event', 'tool', 'kind', 'target', 'command', 'ruleAt', 'rulesVersion', 'callId', 'decision']);
  assert.deepEqual({ ...start, ts: undefined }, {
    ts: undefined,
    event: 'call_start',
    tool: 'local_exec',
    kind: 'loc',
    target: 'infra',
    command: './started.js',
    ruleAt: 'allow[0]',
    rulesVersion: rulesId('local', ['./started.js', './wait.js'], []),
    callId: start.callId,
    decision: 'allowed',
  });
  assert.match(start.callId, CALL_ID);
  assert.equal(end.event, 'call');
  assert.equal(end.decision, 'allowed');
  assert.equal(end.exitCode, 0);
  assert.equal(end.callId, start.callId);

  await local('./started.js');
  const [, , again] = entries();
  assert.match(again.callId, CALL_ID);
  assert.notEqual(again.callId, start.callId);
});

test('a refused call on the direct path writes no call_start but has a callId of its own', async () => {
  const refused = await local('./other.js');
  assert.equal(refused.isError, true);
  const invalid = await callTool('local_exec', { target: 'infra', command: 5 }, env);
  assert.equal(invalid.isError, true);
  const denied = await local('ls', 'checked', { review: async () => ({ allowed: false, short: 'model refused: no' }) });
  assert.equal(denied.isError, true);
  const all = entries();
  assert.deepEqual(all.map((e) => [e.event, e.decision]), [['call', 'refused'], ['call', 'refused'], ['call', 'refused']]);
  for (const e of all) assert.match(e.callId, CALL_ID);
  assert.equal(new Set(all.map((e) => e.callId)).size, 3, 'each call has its own');
});

test('the call_start of the direct path has the review, from and client, as the end entry has them', async () => {
  const r = await local('ls', 'checked', {
    review: async () => ({ allowed: true, certainty: 'sure', reason: 'lists a folder' }),
    origin: { from: '192.0.2.7', client: 'claude-code' },
  });
  assert.equal(r.isError, false, r.text);
  const [start, end] = entries();
  assert.deepEqual({ ...start, ts: undefined }, {
    ts: undefined,
    event: 'call_start',
    tool: 'local_exec',
    kind: 'loc',
    target: 'checked',
    command: 'ls',
    from: '192.0.2.7',
    client: 'claude-code',
    ruleAt: 'review',
    rulesVersion: rulesId('local', [], []),
    callId: start.callId,
    decision: 'allowed',
    review: { certainty: 'sure', reason: 'lists a folder' },
  });
  assert.equal(end.callId, start.callId);
  assert.deepEqual(end.review, start.review);
  assert.equal(end.from, '192.0.2.7');
});

test('a call_start that cannot be written is reported on stderr as any audit entry, and the call still runs', async () => {
  fs.mkdirSync(auditLog);
  fs.writeFileSync(path.join(cwd, 'go'), '');
  try {
    const messages = [];
    const stderr = { write: (text) => { messages.push(text); } };
    const r = await local('./wait.js', 'infra', { stderr });
    assert.deepEqual(r, { text: 'exit code: 0', isError: false });
    assert.equal(messages.length, 2);
    for (const message of messages) assert.match(message, /^ksproxy: could not write audit log: .*EISDIR/);
  } finally {
    fs.rmSync(auditLog, { recursive: true, force: true });
    fs.rmSync(path.join(cwd, 'go'), { force: true });
  }
});

test('a direct call that has not ended shows STARTED in ksproxy log, and one line once it ends', async () => {
  fs.rmSync(path.join(cwd, 'go'), { force: true });
  const call = local('./wait.js');
  try {
    await waitFor(() => entries().length === 1, 10000, 'the call_start entry');
    const [start] = entries();
    assert.equal(start.event, 'call_start');
    const shown = await log();
    // The session was written by hand, so the rules history has none of its rules: the log shows the index alone.
    assert.deepEqual(shown, [`${clock(start.ts)}  loc   infra       STARTED           ./wait.js  (rule: allow[1])`]);
    assert.deepEqual(await log(['--denied']), ['']);
    assert.deepEqual((await log(['--json'])).map((line) => JSON.parse(line)), [start]);
  } finally {
    fs.writeFileSync(path.join(cwd, 'go'), '');
  }
  const r = await call;
  assert.equal(r.isError, false, r.text);
  const [start, end] = entries();
  assert.equal(end.callId, start.callId);
  const shown = await log();
  assert.equal(shown.length, 1);
  assert.match(shown[0], /^\d\d:\d\d:\d\d {2}loc {3}infra {7}ok {10}\d+\.\ds {2}\.\/wait\.js {2}\(rule: allow\[1\], out 0B, err 0B\)$/);
  assert.equal((await log(['--json'])).length, 2);
});

// A stand-in brokered kind: every call is decided by its words, and perform does what the test sets.
const state = {
  perform: null, hiddenThrows: false, forms: [], decision: null,
};
const probe = {
  key: 'startprobe',
  flag: 'startprobe',
  label: 'stp',
  word: 'probe',
  noun: 'probe target',
  countNoun: 'probe target(s)',
  brokered: true,
  decide(target, input) {
    if (state.decision !== null) return state.decision;
    const tokens = tokenizeSshCommand(input);
    return { ...decide(tokens, target.allow), argv: tokens };
  },
  hiddenForms() {
    if (state.hiddenThrows) throw new Error('no forms');
    return state.forms;
  },
  async perform(target, decision, context) {
    return state.perform(context);
  },
  tool: {
    name: 'startprobe_exec', nameKey: 'target', detailKey: 'command', detailIsArray: false, definition: {},
  },
};
KINDS.push(probe);

const target = {
  kind: 'startprobe', name: 'p1', allow: ['show', 'slow'], review: true,
};
const calls = new Map([['startprobe:p1', { target, secrets: { TOK: 'pw-Zq9X7kLm4R2tV8nB' } }]]);

function ask(input = 'show', {
  signal = new AbortController().signal, review = async () => ({ allowed: false, short: 'no' }), origin,
} = {}) {
  return answerCall({
    kind: 'startprobe', name: 'p1', input, timeoutSeconds: 30, ...(origin === undefined ? {} : { origin }),
  }, {
    calls, session: { targets: [target] }, env, signal, review, stderr: process.stderr,
  });
}

beforeEach(() => {
  state.perform = () => ({ exitCode: 0, stdout: 'ran', stderr: '' });
  state.hiddenThrows = false;
  state.forms = [];
  state.decision = null;
});

test('a decision that names no rule of the target, with no trace: the entries have rulesVersion and no ruleAt', async () => {
  state.decision = { allowed: true, rule: 'not a rule of the target', argv: ['show'] };
  const answer = await ask();
  assert.equal(answer.isError, false, answer.text);
  const [start, end] = entries();
  for (const entry of [start, end]) {
    assert.equal(Object.hasOwn(entry, 'ruleAt'), false);
    assert.equal(entry.rulesVersion, rulesId('startprobe', ['show', 'slow'], []));
    assert.equal(Object.hasOwn(entry, 'rule'), false);
  }
});

test('the brokered path writes call_start before perform runs, and the end entry has the same callId', async () => {
  let seen = null;
  state.perform = () => {
    seen = entries().at(-1);
    return { exitCode: 0, stdout: 'ran', stderr: '' };
  };
  const answer = await ask();
  assert.equal(answer.isError, false, answer.text);
  const [start, end] = entries();
  assert.equal(entries().length, 2);
  assert.deepEqual(seen, start);
  assert.deepEqual({ ...start, ts: undefined }, {
    ts: undefined,
    event: 'call_start',
    tool: 'startprobe_exec',
    kind: 'stp',
    target: 'p1',
    command: 'show',
    ruleAt: 'allow[0]',
    rulesVersion: rulesId('startprobe', ['show', 'slow'], []),
    callId: start.callId,
    decision: 'allowed',
  });
  assert.match(start.callId, CALL_ID);
  assert.equal(end.event, 'call');
  assert.equal(end.decision, 'allowed');
  assert.equal(end.callId, start.callId);
});

test('the end entry of a brokered call carries httpStatus when the result has a whole number from 100 to 599, and no other', async () => {
  for (const httpStatus of [100, 200, 201, 404, 500, 599]) {
    state.perform = () => ({
      exitCode: httpStatus < 300 ? 0 : 1, stdout: 'ran', stderr: '', httpStatus,
    });
    await ask();
    assert.equal(entries().at(-1).httpStatus, httpStatus);
  }
  for (const httpStatus of [99, 600, 1.5, '404', null, undefined]) {
    state.perform = () => ({
      exitCode: 1, stdout: 'ran', stderr: '', httpStatus,
    });
    const answer = await ask();
    assert.ok(!('httpStatus' in entries().at(-1)), String(httpStatus));
    assert.equal(answer.text.startsWith('exit code: 1\n'), true);
  }
});

test('a refused brokered call, or one the session stopped before it ran, writes no call_start but has a callId of its own', async () => {
  await ask('write x');
  const stopped = new AbortController();
  stopped.abort();
  await ask('show', { signal: stopped.signal });
  state.hiddenThrows = true;
  const failed = await ask();
  assert.match(failed.text, /^REFUSED \(probe p1\): /);
  // A hidden form of undefined makes the read limit throw: the call fails before it runs, so it has no start.
  state.hiddenThrows = false;
  state.forms = [undefined];
  let ran = false;
  state.perform = () => {
    ran = true;
    return { exitCode: 0, stdout: 'ran', stderr: '' };
  };
  assert.match((await ask()).text, /^REFUSED \(probe p1\): /);
  assert.equal(ran, false);
  const all = entries();
  assert.deepEqual(all.map((e) => [e.event, e.short]), [
    ['call', 'no'], ['call', 'session stopped'], ['call', 'call failed'], ['call', 'call failed'],
  ]);
  for (const e of all) assert.match(e.callId, CALL_ID);
  assert.equal(new Set(all.map((e) => e.callId)).size, 4, 'each call has its own');
});

test('the call_start of the brokered path has the review, from and client', async () => {
  const answer = await ask('peek', {
    review: async () => ({ allowed: true, certainty: 'likely', reason: 'only reads' }),
    origin: { from: '192.0.2.8', client: 'codex' },
  });
  assert.equal(answer.isError, false, answer.text);
  const [start, end] = entries();
  assert.deepEqual({ ...start, ts: undefined }, {
    ts: undefined,
    event: 'call_start',
    tool: 'startprobe_exec',
    kind: 'stp',
    target: 'p1',
    command: 'peek',
    from: '192.0.2.8',
    client: 'codex',
    ruleAt: 'review',
    rulesVersion: rulesId('startprobe', ['show', 'slow'], []),
    callId: start.callId,
    decision: 'allowed',
    review: { certainty: 'likely', reason: 'only reads' },
  });
  assert.equal(end.callId, start.callId);
});

test('a brokered call refused after it started carries the callId of its call_start', async () => {
  state.perform = () => {
    throw new Error('broken');
  };
  await ask();
  state.perform = () => ({ exitCode: 'x', stdout: '', stderr: '' });
  await ask();
  const stopping = new AbortController();
  state.perform = () => {
    stopping.abort();
    return new Promise(() => {});
  };
  await ask('show', { signal: stopping.signal });
  const all = entries();
  assert.deepEqual(all.map((e) => [e.event, e.decision, e.short]), [
    ['call_start', 'allowed', undefined], ['call', 'refused', 'call failed'],
    ['call_start', 'allowed', undefined], ['call', 'refused', 'call failed'],
    ['call_start', 'allowed', undefined], ['call', 'refused', 'session stopped'],
  ]);
  assert.equal(all[5].reason, 'the session stopped during the call');
  for (const at of [0, 2, 4]) {
    assert.match(all[at].callId, CALL_ID);
    assert.equal(all[at + 1].callId, all[at].callId);
  }
  assert.equal(new Set(all.map((e) => e.callId)).size, 3);
});

test('a brokered call that has not ended shows STARTED in ksproxy log, and one line once it ends', async () => {
  let finish;
  state.perform = () => new Promise((resolve) => {
    finish = () => resolve({ exitCode: 0, stdout: 'ran', stderr: '' });
  });
  const call = ask('slow');
  try {
    await waitFor(() => finish !== undefined, 10000, 'perform');
    const [start] = entries();
    assert.equal(start.event, 'call_start');
    assert.deepEqual(await log(), [`${clock(start.ts)}  stp   p1          STARTED           slow  (rule: allow[1])`]);
  } finally {
    finish?.();
  }
  assert.equal((await call).isError, false);
  const shown = await log();
  assert.equal(shown.length, 1);
  assert.match(shown[0], /^\d\d:\d\d:\d\d {2}stp {3}p1 {10}ok {10}\d+\.\ds {2}slow {2}\(rule: allow\[1\], out 3B, err 0B\)$/);
});

// The log lines of call_start, written by hand.
const TS = '2026-11-20T12:19:19.000Z';
const fmt = (entry, opts = { width: 240 }) => logLine({ ts: TS, ...entry }, opts).slice(10);
const START = {
  event: 'call_start', tool: 'ssh_exec', kind: 'ssh', target: 'web1', command: 'uptime', callId: 'aaaaaaaaaaaaaaaa', decision: 'allowed', rule: 'uptime',
};

test('the log line shows a call_start as a call with the status STARTED and no duration', () => {
  assert.equal(fmt(START), 'ssh   web1        STARTED           uptime');
  assert.equal(fmt(START, { verbose: true }), 'ssh   web1        STARTED           uptime  (rule: uptime)');
  assert.equal(fmt({ ...START, durationMs: 1500, exitCode: 3 }), 'ssh   web1        STARTED           uptime');
  assert.equal(
    fmt({
      ...START, rule: 'review', review: { certainty: 'sure', reason: 'only reads' }, from: '192.0.2.7', client: 'claude-code',
    }, { verbose: true }),
    'ssh   web1        STARTED           from 192.0.2.7  uptime  (rule: review, reviewer: only reads)',
  );
  assert.equal(fmt({
    event: 'call_start', tool: 'kubectl', kind: 'kube', target: 'lab', args: ['get', 'pods'], decision: 'allowed', rule: 'get ...',
  }), 'kube  lab         STARTED           get pods');
  // STARTED is not coloured.
  assert.equal(logLine({ ts: TS, ...START }, { width: 240, color: true }).slice(10), 'ssh   web1        STARTED           uptime');
});

const ID = (letter) => letter.repeat(16);
const at = (second) => `2026-11-20T12:00:${String(second).padStart(2, '0')}.000Z`;
const startOf = (second, letter, extra = {}) => ({
  ts: at(second), event: 'call_start', tool: 'ssh_exec', kind: 'ssh', target: 'web1', command: `cmd-${second}`, callId: ID(letter), decision: 'allowed', rule: 'r', ...extra,
});
const endOf = (second, start, extra = {}) => ({
  ...start, ts: at(second), event: 'call', exitCode: 0, timedOut: false, spawnError: null, durationMs: 100, stdoutBytes: 1, stderrBytes: 0, ...extra,
});

function put(name, lines) {
  fs.writeFileSync(path.join(logs, name), lines.map((line) => `${JSON.stringify(line)}\n`).join(''));
}

test('ksproxy log shows a call_start only when no call with its callId was read, and --denied, --from, --json and -n work on it', async () => {
  const a = startOf(1, 'a');
  const b = startOf(2, 'b', { from: '192.0.2.7', client: 'claude-code' });
  const c = startOf(5, 'c', { tool: 'kubectl', kind: 'kube', target: 'lab', args: ['get', 'pods'], command: undefined });
  const d = startOf(7, 'd', { from: '192.0.2.7' });
  const lines = [
    a,
    b,
    endOf(3, a),
    {
      ts: at(4), event: 'call', tool: 'ssh_exec', kind: 'ssh', target: 'web1', command: 'cat /etc/shadow', decision: 'refused', reason: 'long', short: 'not on allowlist',
    },
    c,
    { ts: at(6), event: 'call_start', target: 'web1', command: 'no-id' },
    d,
    endOf(8, d),
  ];
  put('audit.log', lines);
  try {
    assert.deepEqual(await log(), [
      `${clock(at(8))}  ssh   web1        ok          0.1s  from 192.0.2.7  cmd-7  (rule: r, out 1B, err 0B)`,
      `${clock(at(6))}  ssh   web1        STARTED           no-id`,
      `${clock(at(5))}  kube  lab         STARTED           get pods  (rule: r)`,
      `${clock(at(4))}  ssh   web1        DENIED            cat /etc/shadow  [not on allowlist]`,
      `${clock(at(3))}  ssh   web1        ok          0.1s  cmd-1  (rule: r, out 1B, err 0B)`,
      `${clock(at(2))}  ssh   web1        STARTED           from 192.0.2.7  cmd-2  (rule: r)`,
    ]);
    assert.deepEqual(await log(['-n', '5']), (await log()).slice(0, 5));
    assert.deepEqual(await log(['--denied']), [`${clock(at(4))}  ssh   web1        DENIED            cat /etc/shadow  [not on allowlist]`]);
    // The call of d, ended, is one line with --from too: its call_start is not shown.
    assert.deepEqual(await log(['--from', '192.0.2.7']), [
      `${clock(at(8))}  ssh   web1        ok          0.1s  from 192.0.2.7  cmd-7  (rule: r, out 1B, err 0B)`,
      `${clock(at(2))}  ssh   web1        STARTED           from 192.0.2.7  cmd-2  (rule: r)`,
    ]);
    assert.deepEqual((await log(['--json'])).map((line) => JSON.parse(line)), JSON.parse(JSON.stringify(lines)).reverse());
    assert.deepEqual((await log(['--json', '-n', '2'])).map((line) => JSON.parse(line).ts), [at(8), at(7)]);
  } finally {
    fs.rmSync(auditLog, { force: true });
  }
});

test('ksproxy status counts the calls of the session, and no call_start', async () => {
  const a = startOf(2, 'a');
  put('audit.log', [{ ts: at(1), event: 'session_start' }, a, endOf(3, a), startOf(4, 'b')]);
  try {
    const proc = fakeProcess();
    await main(['status'], env, { process: proc });
    assert.match(proc.stdout.text, new RegExp(`\\n {2}last call ${clock(at(3))} · 1 call this session\\n$`));
  } finally {
    fs.rmSync(auditLog, { force: true });
  }
});

test('ksproxy log pairs a call_start in a rotated file with its end in a newer file', async () => {
  const d = startOf(1, 'd');
  const e = startOf(2, 'e');
  put('audit-20261120-110000.log', [d, e]);
  put('audit.log', [endOf(3, d)]);
  try {
    assert.deepEqual(await log(), [
      `${clock(at(3))}  ssh   web1        ok          0.1s  cmd-1  (rule: r, out 1B, err 0B)`,
      `${clock(at(2))}  ssh   web1        STARTED           cmd-2  (rule: r)`,
    ]);
    assert.equal((await log(['--json'])).length, 3);
  } finally {
    fs.rmSync(path.join(logs, 'audit-20261120-110000.log'), { force: true });
    fs.rmSync(auditLog, { force: true });
  }
});
