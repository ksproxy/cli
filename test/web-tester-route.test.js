// The rule test on the side of the page: POST /api/test of the page server (its limits and checks), the asker of the
// page process (one test with start at a time, a short queue, a rate, a time limit), the routing of start's answers in
// runPage, and the call of a log line that the page sends for a line test.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { EventEmitter } from 'node:events';
import { PassThrough } from 'node:stream';
import { runPage } from '../src/web/page-process.js';
import { MAX_TEST_BODY, startPage } from '../src/web/server.js';
import { makeState } from '../src/web/state.js';
import {
  STATUS_OF, TEST_LIMITS, failed, makeTestAsker, messageOf,
} from '../src/web/tester-route.js';
import { tempDir } from './temp.js';

const KEY = 'ef'.repeat(32);
const FILES = { 'index.html': { type: 'text/html; charset=utf-8', body: '<p>page</p>' } };

// A state with two projects; testLine gives the call of one place.
const fakeState = (extra = {}) => ({
  open() {},
  close() {},
  picture: () => [],
  projects: () => ['default', 'shop'],
  older: () => null,
  record: () => null,
  testLine: (project, at) => (at === '1:2:3' ? {
    kind: 'ssh', name: 'web1', input: 'uptime', logged: { decision: 'allowed', ruleAt: 'allow[0]', rulesVersion: null },
  } : null),
  ...extra,
});

test('the limits and the codes', () => {
  assert.deepEqual(TEST_LIMITS, {
    timeoutMs: 2000, queue: 4, perSecond: 5, inputChars: 1000,
  });
  assert.equal(MAX_TEST_BODY, 4096);
  assert.deepEqual(STATUS_OF, {
    bad_request: 400, too_large: 413, busy: 429, timeout: 503, unknown_target: 404, closed: 409, unsupported: 422,
  });
  assert.deepEqual(failed('timeout'), { status: 503, value: { ok: false, code: 'timeout', error: 'the test took too long' } });
  // What a program receives: it stays byte for byte.
  assert.equal(failed('unknown_target').value.error, 'no such target in this start');
});

test('the message of each mode: exact fields, the label of the page made the kind key, the input checked', () => {
  const state = fakeState();
  assert.deepEqual(messageOf({
    mode: 'try', project: 'shop', kind: 'kube', name: 'lab', input: ['get', 'pods'],
  }, state), {
    message: {
      mode: 'try', project: 'shop', kind: 'kubernetes', name: 'lab', input: ['get', 'pods'], logged: null,
    },
  });
  assert.deepEqual(messageOf({
    mode: 'try', project: 'shop', kind: 'http', name: 'api', input: { method: 'GET', path: '/' },
  }, state).message.input, { method: 'GET', path: '/' });
  assert.deepEqual(messageOf({
    mode: 'examples', project: 'default', kind: 'pg', name: 'db',
  }, state), {
    message: {
      mode: 'examples', project: 'default', kind: 'postgres', name: 'db', input: null, logged: null,
    },
  });
  assert.deepEqual(messageOf({ mode: 'line', project: 'shop', at: '1:2:3' }, state), {
    message: {
      mode: 'line', project: 'shop', kind: 'ssh', name: 'web1', input: 'uptime', logged: { decision: 'allowed', ruleAt: 'allow[0]', rulesVersion: null },
    },
  });
  const code = (body) => messageOf(body, state).code;
  const tryBody = {
    mode: 'try', project: 'shop', kind: 'ssh', name: 'web1', input: 'uptime',
  };
  assert.equal(code(null), 'bad_request');
  assert.equal(code([]), 'bad_request');
  assert.equal(code({ mode: 'run' }), 'bad_request');
  assert.equal(code({ mode: 'toString' }), 'bad_request');
  assert.equal(code({ ...tryBody, extra: 1 }), 'bad_request');
  assert.equal(code({ ...tryBody, project: '' }), 'bad_request');
  assert.equal(code({ ...tryBody, project: 'ops' }), 'unknown_target');
  assert.equal(code({ ...tryBody, kind: 'kubernetes' }), 'bad_request');
  assert.equal(code({ ...tryBody, kind: 3 }), 'bad_request');
  assert.equal(code({ ...tryBody, name: 'n'.repeat(201) }), 'bad_request');
  assert.equal(code({ ...tryBody, input: 3 }), 'bad_request');
  assert.equal(code({ ...tryBody, input: null }), 'bad_request');
  assert.equal(code({ ...tryBody, input: ['a', 3] }), 'bad_request');
  assert.equal(code({ ...tryBody, input: 'x'.repeat(1001) }), 'too_large');
  assert.equal(code({ ...tryBody, input: ['x'.repeat(500), 'y'.repeat(500)] }), 'too_large');
  assert.equal(code({ ...tryBody, input: { body: 'x'.repeat(1000) } }), 'too_large');
  assert.equal(messageOf({ ...tryBody, input: 'x'.repeat(1000) }, state).code, undefined);
  assert.equal(code({ mode: 'line', project: 'shop', at: '1:2' }), 'bad_request');
  assert.equal(code({ mode: 'line', project: 'shop', at: 3 }), 'bad_request');
  assert.equal(code({ mode: 'line', project: 'shop', at: '9:9:9' }), 'bad_request');
});

// A clock and timers that the test moves.
function fakeTime() {
  const time = { now: 0, timers: new Map(), next: 0 };
  time.setTimer = (fn, ms) => {
    time.next += 1;
    time.timers.set(time.next, { fn, at: time.now + ms });
    return time.next;
  };
  time.clearTimer = (id) => time.timers.delete(id);
  time.advance = (ms) => {
    time.now += ms;
    for (const [id, timer] of [...time.timers]) {
      if (timer.at <= time.now) {
        time.timers.delete(id);
        timer.fn();
      }
    }
  };
  return time;
}

const body = (name = 'web1') => ({
  mode: 'try', project: 'shop', kind: 'ssh', name, input: 'uptime',
});

test('the asker: one test with start at a time, the answer of its id only, then the next in the queue', async () => {
  const time = fakeTime();
  const sent = [];
  const asker = makeTestAsker({
    send: (line) => sent.push(line), state: fakeState(), now: () => time.now, setTimer: time.setTimer, clearTimer: time.clearTimer,
  });
  const first = asker.ask(body('a'));
  const second = asker.ask(body('b'));
  assert.deepEqual(sent, [{
    test: {
      id: 1, mode: 'try', project: 'shop', kind: 'ssh', name: 'a', input: 'uptime', logged: null,
    },
  }]);
  // Not the id with start, not an object, nothing with start: dropped.
  asker.answer({ id: 2, answer: { ok: true } });
  asker.answer('x');
  assert.equal(sent.length, 1);
  asker.answer({ id: 1, answer: { ok: true, verdict: 'allowed' } });
  assert.deepEqual(await first, { status: 200, value: { ok: true, verdict: 'allowed' } });
  assert.equal(sent.length, 2);
  assert.equal(sent[1].test.name, 'b');
  asker.answer({ id: 2, answer: { ok: false, code: 'closed', error: 'anything' } });
  assert.deepEqual(await second, failed('closed'));
  asker.answer({ id: 2, answer: { ok: true } });
  // Answers that are not an answer, or an unknown code: unsupported.
  for (const answer of [null, { ok: 'yes' }, { ok: false, code: 'toString' }]) {
    const one = asker.ask(body());
    asker.answer({ id: sent.at(-1).test.id, answer });
    // eslint-disable-next-line no-await-in-loop
    assert.deepEqual(await one, failed('unsupported'));
  }
  assert.equal(time.timers.size, 0);
});

test('the asker: a full queue and more than five a second are busy; a test with no answer in 2 s times out', async () => {
  const time = fakeTime();
  const sent = [];
  const asker = makeTestAsker({
    send: (line) => sent.push(line), state: fakeState(), now: () => time.now, setTimer: time.setTimer, clearTimer: time.clearTimer,
  });
  const waits = [1, 2, 3, 4, 5].map((n) => asker.ask(body(`t${n}`)));
  // Five taken (one with start, four waiting): the sixth is busy for the rate and the queue alike.
  assert.deepEqual(await asker.ask(body()), failed('busy'));
  assert.equal(sent.length, 1);
  time.advance(1000);
  // The queue is still full.
  assert.deepEqual(await asker.ask(body()), failed('busy'));
  // The time runs out for all of them: each is timeout, the waiting ones too, which start never gets.
  time.advance(1000);
  for (const wait of waits) {
    // eslint-disable-next-line no-await-in-loop
    assert.deepEqual(await wait, failed('timeout'));
  }
  assert.deepEqual(sent.map((line) => line.test.name), ['t1']);
  // A late answer of a test that timed out is dropped.
  asker.answer({ id: 1, answer: { ok: true } });
  // Rate: five in a second.
  const quick = [];
  for (let n = 0; n < 5; n += 1) {
    quick.push(asker.ask(body()));
    asker.answer({ id: sent.at(-1).test.id, answer: { ok: true, n } });
  }
  await Promise.all(quick);
  assert.deepEqual(await asker.ask(body()), failed('busy'));
  time.advance(1000);
  const again = asker.ask(body());
  asker.answer({ id: sent.at(-1).test.id, answer: { ok: true } });
  assert.equal((await again).status, 200);
  // A body that is not a test is answered at once and counts for nothing; a state that throws is bad_request.
  assert.deepEqual(await asker.ask({ mode: 'x' }), failed('bad_request'));
  const broken = makeTestAsker({ send: () => {}, state: { projects() { throw new Error('/srv/x'); } } });
  assert.deepEqual(await broken.ask(body()), failed('bad_request'));
});

test('the asker: a send that throws gives timeout, with the real timers', async () => {
  const asker = makeTestAsker({ send: () => { throw new Error('closed'); }, state: fakeState(), limits: { timeoutMs: 20 } });
  assert.deepEqual(await asker.ask(body()), failed('timeout'));
});

// One request to the page; the answer in full.
function request(page, { method = 'POST', path: where = '/api/test', headers = {}, body: sent } = {}) {
  const all = {
    Host: `127.0.0.1:${page.port}`, Origin: `http://127.0.0.1:${page.port}`, Authorization: `Bearer ${KEY}`, 'Content-Type': 'application/json', ...headers,
  };
  for (const [name, value] of Object.entries(all)) {
    if (value === null) delete all[name];
  }
  return new Promise((resolve, reject) => {
    const req = http.request({
      host: '127.0.0.1', port: page.port, path: where, method, headers: all, agent: false, setHost: false,
    }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => resolve({ status: res.statusCode, headers: res.headers, json: JSON.parse(Buffer.concat(chunks).toString() || 'null') }));
    });
    req.on('error', reject);
    req.end(sent);
  });
}

async function withPage(fn, ask) {
  const page = await startPage({
    key: KEY, files: FILES, state: fakeState(), ask,
  });
  try {
    await fn(page);
  } finally {
    await page.close();
  }
}

test('POST /api/test: its checks and limits, each with a fixed answer; then ask\'s answer', async () => {
  const bodies = [];
  const ask = async (value) => {
    bodies.push(value);
    if (value.fail) throw new Error('/srv/secret');
    return { status: 200, value: { ok: true, got: value } };
  };
  await withPage(async (page) => {
    const good = JSON.stringify({ a: 1 });
    const ok = await request(page, { body: good });
    assert.deepEqual([ok.status, ok.json], [200, { ok: true, got: { a: 1 } }]);
    assert.equal(ok.headers['x-content-type-options'], 'nosniff');
    assert.equal((await request(page, { body: good, headers: { 'Content-Type': 'application/json; charset=utf-8' } })).status, 200);
    // Host, Origin (required on POST), the key.
    assert.deepEqual((await request(page, { body: good, headers: { Host: 'evil.example:80' } })).json, { error: 'not allowed' });
    assert.equal((await request(page, { body: good, headers: { Origin: 'http://evil.example' } })).status, 403);
    const bare = await request(page, { body: good, headers: { Origin: null } });
    assert.deepEqual([bare.status, bare.json], [403, { error: 'not allowed' }]);
    assert.equal((await request(page, { body: good, headers: { Authorization: null } })).status, 401);
    assert.equal((await request(page, { body: good, headers: { Authorization: `Bearer ${'0'.repeat(64)}` } })).status, 401);
    // The method: POST only here, GET only elsewhere.
    const get = await request(page, { method: 'GET' });
    assert.deepEqual([get.status, get.headers.allow], [405, 'POST']);
    const post = await request(page, { path: '/api/record', body: good });
    assert.deepEqual([post.status, post.headers.allow], [405, 'GET']);
    // The type, the size, JSON.
    const typed = await request(page, { body: good, headers: { 'Content-Type': 'text/plain' } });
    assert.deepEqual([typed.status, typed.json], [415, { ok: false, code: 'bad_request', error: 'the test is not valid' }]);
    assert.equal((await request(page, { body: good, headers: { 'Content-Type': null } })).status, 415);
    const big = await request(page, { body: JSON.stringify({ a: 'x'.repeat(MAX_TEST_BODY) }) });
    assert.deepEqual([big.status, big.json], [413, { ok: false, code: 'too_large', error: 'the test is too large' }]);
    assert.equal((await request(page, { body: `"${'x'.repeat(MAX_TEST_BODY - 2)}"` })).status, 200);
    assert.equal((await request(page, { body: '{"a":' })).status, 400);
    assert.equal((await request(page, { body: '' })).status, 400);
    // ask that rejects: a fixed answer.
    assert.deepEqual((await request(page, { body: '{"fail":true}' })).json, { error: 'failed' });
  }, ask);
  assert.equal(bodies.length, 4);
  // Without ask the route is not there.
  await withPage(async (page) => {
    assert.equal((await request(page, { body: '{}' })).status, 404);
  });
});

test('POST /api/test: a body sent in pieces past the limit is cut after the answer', async () => {
  await withPage(async (page) => {
    const answer = await new Promise((resolve, reject) => {
      const req = http.request({
        host: '127.0.0.1',
        port: page.port,
        path: '/api/test',
        method: 'POST',
        agent: false,
        setHost: false,
        headers: {
          Host: `127.0.0.1:${page.port}`, Origin: `http://127.0.0.1:${page.port}`, Authorization: `Bearer ${KEY}`, 'Content-Type': 'application/json', 'Transfer-Encoding': 'chunked',
        },
      }, (res) => {
        res.resume();
        res.on('end', () => resolve(res.statusCode));
      });
      req.on('error', reject);
      req.write('x'.repeat(3000));
      req.write('x'.repeat(3000));
      req.write('x'.repeat(3000));
      setTimeout(() => req.end(), 50);
    });
    assert.equal(answer, 413);
  }, async () => ({ status: 200, value: { ok: true } }));
});

function fakeProc() {
  const proc = new EventEmitter();
  proc.env = { TZ: 'UTC' };
  proc.stdin = new PassThrough();
  proc.stdout = new PassThrough();
  proc.out = '';
  proc.stdout.on('data', (chunk) => { proc.out += chunk; });
  proc.exits = [];
  proc.exit = (code) => proc.exits.push(code);
  return proc;
}

test('runPage: a test goes to start on standard output, and start\'s answer, {tested}, goes back to the request', async () => {
  const proc = fakeProc();
  const told = [];
  const state = fakeState({ told: (line) => told.push(line) });
  let page;
  await runPage(proc, {
    make: () => state, key: KEY, files: FILES, start: async (options) => { page = await startPage(options); return page; },
  });
  const pending = request(page, {
    body: JSON.stringify({
      mode: 'examples', project: 'shop', kind: 'cmd', name: 'tool',
    }),
  });
  await new Promise((resolve) => {
    const wait = () => (proc.out.includes('"test"') ? resolve() : setTimeout(wait, 5));
    wait();
  });
  const lines = proc.out.trim().split('\n').map((line) => JSON.parse(line));
  assert.deepEqual(lines[1], {
    test: {
      id: 1, mode: 'examples', project: 'shop', kind: 'command', name: 'tool', input: null, logged: null,
    },
  });
  proc.stdin.write(`${JSON.stringify({ tested: { id: 1, answer: { ok: true, examples: { allowed: [], refused: [] } } } })}\n{"project":"shop"}\n`);
  const answer = await pending;
  assert.deepEqual([answer.status, answer.json], [200, { ok: true, examples: { allowed: [], refused: [] } }]);
  // The answer is not a line of the state; other lines still are.
  assert.deepEqual(told, [{ project: 'shop' }]);
  proc.stdin.end();
  await new Promise((resolve) => { setImmediate(resolve); });
  assert.deepEqual(proc.exits, [0]);
});

test('state.testLine: the call of a line of the log, with what it says; null for anything that is not a call', () => {
  const dir = tempDir('ks-tl-');
  const logs = path.join(dir, 'logs');
  fs.mkdirSync(logs, { recursive: true });
  const file = path.join(logs, 'audit.log');
  const entries = [
    {
      ts: '2026-12-17T10:00:00.000Z', event: 'call', tool: 'ssh_exec', kind: 'ssh', target: 'web1', command: 'uptime', decision: 'allowed', rule: 'uptime', ruleAt: 'allow[0]', rulesVersion: 'ab'.repeat(8),
    },
    {
      ts: '2026-12-17T10:00:01.000Z', event: 'call_start', tool: 'kubectl', kind: 'kube', target: 'lab', args: ['get', 'pods'], decision: 'allowed', callId: '1',
    },
    {
      ts: '2026-12-17T10:00:02.000Z', tool: 'http_request', kind: 'http', target: 'api', request: { method: 'GET', path: '/', body: false }, decision: 'refused', reason: 'no', short: 'no', ruleAt: 'none', rulesVersion: 3,
    },
    { ts: '2026-12-17T10:00:03.000Z', event: 'session_start' },
    {
      ts: '2026-12-17T10:00:04.000Z', event: 'call', kind: 'odd', target: 'x', command: 'y', decision: 'allowed',
    },
    {
      ts: '2026-12-17T10:00:05.000Z', event: 'call', kind: 'ssh', target: 7, command: 'y', decision: 'allowed',
    },
    {
      ts: '2026-12-17T10:00:06.000Z', event: 'call', kind: 'ssh', target: 'web1', decision: 'refused',
    },
  ];
  const text = entries.map((entry) => `${JSON.stringify(entry)}\n`).join('');
  fs.writeFileSync(file, text);
  const st = fs.statSync(file);
  const offsets = [];
  let at = 0;
  for (const entry of entries) {
    offsets.push(at);
    at += Buffer.byteLength(`${JSON.stringify(entry)}\n`);
  }
  const place = (i) => `${st.dev}:${st.ino}:${offsets[i]}`;
  const state = makeState({ KSPROXY_STATE_DIR: dir });
  assert.deepEqual(state.testLine('default', place(0)), {
    kind: 'ssh', name: 'web1', input: 'uptime', logged: { decision: 'allowed', ruleAt: 'allow[0]', rulesVersion: 'ab'.repeat(8) },
  });
  assert.deepEqual(state.testLine('default', place(1)), {
    kind: 'kubernetes', name: 'lab', input: ['get', 'pods'], logged: { decision: 'allowed', ruleAt: null, rulesVersion: null },
  });
  assert.deepEqual(state.testLine('default', place(2)), {
    kind: 'http', name: 'api', input: { method: 'GET', path: '/', body: false }, logged: { decision: 'refused', ruleAt: 'none', rulesVersion: null },
  });
  for (const i of [3, 4, 5, 6]) assert.equal(state.testLine('default', place(i)), null, String(i));
  assert.equal(state.testLine('default', '1:1:1'), null);
});
