import test, { after, afterEach, beforeEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { againControl, againKind } from './fixtures/kind-again.js';
import { KINDS } from '../src/kinds/index.js';
import { askCall } from '../src/broker.js';
import { main } from '../src/cli.js';
import { askControl } from '../src/control.js';
import { askReview, startReviewServer } from '../src/review.js';
import {
  cleanupAll, fakeProcess, launch, makeWorld, ready, stopWith, waitFor,
} from './start-helpers.js';
import { NO_LATE_OPENING, rowRe } from './start-rows.js';

// The review of a target after a reconnect, and the audit entry of a reconnect. A target opened again keeps or gets
// its review when the review service of start runs and start holds the key of its reviewer, which a reconnect never
// looks up again: reviewerKeys, what the begin of start gave, by the reviewer's name. These cases run start
// in-process with the test kind agn and a reviewer stand-in on 127.0.0.1 whose verdict a test sets.

const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const LIMIT = { timeout: 60000 };
const KEY = 'review-key-k7q2m';
const OTHER_KEY = 'other-key-p3x8';
const TWO = 'AGN_TWO_VALUE';
const POLICY = 'only reads';
const C12 = 'the owner asked to connect this target again';
const C15 = 'review is off: the review service is not running';
const C16 = (reviewer) => `review is off: the running start holds no key of the reviewer ${reviewer}`;
const CALLS_OFF = 'calls are off: could not start the call service';
const C13 = 'this target is being connected again by the owner; try again in a moment';

// agn: the test kind of a reconnect; its record throws once while faults.record is set, as a step that fails inside start
// after the review of the target was decided; while faults.warn is a text, an open that works gives it as the WARN that
// replaces UP; its sessionFiles throws once while faults.files is set, as a step that fails inside start after the
// target was opened again, and gives no file otherwise.
const faults = { record: false, warn: null, files: false };
const base = againKind('agn');
KINDS.push({
  ...base,
  async open(target, ctx) {
    const r = await base.open(target, ctx);
    return r.ok && faults.warn !== null ? { ...r, warn: faults.warn } : r;
  },
  record(opened, ctx) {
    if (faults.record) {
      faults.record = false;
      throw new Error('a made-up fault');
    }
    return base.record(opened, ctx);
  },
  sessionFiles() {
    if (faults.files) {
      faults.files = false;
      throw new Error('a made-up fault');
    }
    return [];
  },
});

// The reviewer stand-in: it answers each request with the verdict of state.verdict, and keeps what it was sent.
const providers = [];
async function provider() {
  const seen = [];
  const state = { verdict: 'allow' };
  const server = http.createServer((req, res) => {
    let body = '';
    req.setEncoding('utf8');
    req.on('data', (chunk) => { body += chunk; });
    req.on('end', () => {
      seen.push({ authorization: req.headers.authorization, body: JSON.parse(body) });
      res.writeHead(200, { 'content-type': 'application/json' });
      const content = JSON.stringify({ verdict: state.verdict, certainty: 'sure', reason: 'fine' });
      res.end(JSON.stringify({ choices: [{ message: { content } }] }));
    });
  });
  await new Promise((resolve) => { server.listen(0, '127.0.0.1', resolve); });
  const p = { server, seen, state };
  p.baseUrl = `http://127.0.0.1:${server.address().port}/v1`;
  providers.push(p);
  return p;
}

after(async () => {
  cleanupAll();
  for (const p of providers) {
    p.server.closeAllConnections();
    await new Promise((resolve) => { p.server.close(resolve); });
  }
});
// Every start of a test is stopped when the test ends, also when it failed, so that one failure stays one failure.
const runs = new Set();
afterEach(async () => {
  againControl.letOpen();
  for (const run of runs) {
    run.proc.emit('SIGINT');
    await run.done.catch(() => {});
  }
  runs.clear();
});
beforeEach(() => {
  againControl.reset();
  faults.record = false;
  faults.warn = null;
  faults.files = false;
});

// The world of makeWorld with the agn targets given and four reviewers of one stand-in: r1 with the key KEY, r2 whose
// variable is not set, r3 that needs no key, and r4 with the key OTHER_KEY, which start looks up only when a target of
// r4 opens at its begin. The real environment gives no variable of the test and no session bus.
async function world(targets, extraEnv = {}) {
  const p = await provider();
  const w = await makeWorld({ ssh: [], extraEnv: { NO_COLOR: '1', AGN_REVIEW_KEY: KEY, AGN_OTHER_KEY: OTHER_KEY, ...extraEnv } });
  for (const name of ['AGN_MISSING_KEY', 'DBUS_SESSION_BUS_ADDRESS']) delete w.env[name];
  const file = path.join(w.env[CONFIG_KEY], 'inventory.json');
  const inventory = JSON.parse(fs.readFileSync(file, 'utf8'));
  inventory.agn = targets;
  inventory.reviewers = {
    r1: { baseUrl: p.baseUrl, model: 'test-model', keyEnv: 'AGN_REVIEW_KEY' },
    r2: { baseUrl: p.baseUrl, model: 'test-model', keyEnv: 'AGN_MISSING_KEY' },
    r3: { baseUrl: p.baseUrl, model: 'test-model' },
    r4: { baseUrl: p.baseUrl, model: 'test-model', keyEnv: 'AGN_OTHER_KEY' },
  };
  fs.writeFileSync(file, JSON.stringify(inventory));
  Object.assign(w, {
    provider: p,
    controlSocket: path.join(w.socketDir, 'ctl-sock'),
    callSocket: path.join(w.socketDir, 'call-sock'),
    reviewSocket: path.join(w.socketDir, 'review-sock'),
  });
  return w;
}

const target = (name, more = {}) => ({ name, description: `the ${name} box`, allow: ['ping'], ...more });
const reviewedBy = (reviewer, more = {}) => ({ review: { reviewer, policy: POLICY }, ...more });
const needing = { tokenEnv: TWO, needs: true };
const begin = (w, host = {}) => {
  const run = launch(w, { all: true }, { limits: { followMs: 50, ...NO_LATE_OPENING }, ...host });
  runs.add(run);
  return run;
};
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
const up = (name) => ({ messages: [{ line: `agn ${name} UP` }], result: { end: 0 } });
// The answer of a reconnect that left name open with WARN lines: each one but the last as an error, the last as the line.
const warned = (name, ...texts) => ({
  messages: [...texts.slice(0, -1).map((text) => ({ error: `agn ${name} WARN ${text}` })), { line: `agn ${name} WARN ${texts.at(-1)}` }],
  result: { end: 0 },
});
const call = (w, name, input) => askCall(w.callSocket, {
  kind: 'agn', name, input, timeoutSeconds: 5,
}, 10000, 'agn');
const sessionOf = (w) => JSON.parse(fs.readFileSync(path.join(w.sessionDir, 'session.json'), 'utf8'));
const recordOf = (w, name) => sessionOf(w).targets.find((t) => t.name === name);
const auditOf = (w) => fs.readFileSync(w.auditLog, 'utf8').trim().split('\n').map((line) => JSON.parse(line));
// The lines that start wrote to stderr from offset on, without the time.
const linesFrom = (run, offset) => run.proc.stderr.text.slice(offset).split('\n').filter(Boolean)
  .map((line) => line.replace(/^\d\d:\d\d:\d\d +/, '').replace(/ +/g, ' '));
// The lines of one reconnect of name in the terminal of start: REOPEN, the result UP with the description and the count
// (no OPENING: agn is not slow, and the connection is only in the audit log), then what follows it.
const reopened = (name, ...rest) => [`agn ${name} REOPEN ${C12}`, `agn ${name} UP the ${name} box, 1 rule`, ...rest];
const nonceOf = (name) => againControl.opened.filter((o) => o.name === name).at(-1).nonce;
const reached = (name) => ({ text: `exit code: 0\n--- stdout ---\n${name} reached ${nonceOf(name)}`, isError: false });
// The key never leaves start: not in a line, an audit entry or a file of the session folder.
function keyNowhere(w, run, keys = [KEY, OTHER_KEY]) {
  const files = fs.readdirSync(w.sessionDir).map((name) => path.join(w.sessionDir, name)).filter((file) => fs.statSync(file).isFile());
  for (const text of [run.proc.stderr.text, run.proc.stdout.text, fs.readFileSync(w.auditLog, 'utf8'), ...files.map((f) => fs.readFileSync(f, 'utf8'))]) {
    for (const key of keys) assert.ok(!text.includes(key), 'a key was written');
  }
}

test('a reviewed target keeps its review after a reconnect: REVIEW follows UP, and a call outside its rules still asks the reviewer', LIMIT, async () => {
  const w = await world([target('a1', reviewedBy('r1'))]);
  const run = begin(w);
  await readyAll(run, w);
  assert.equal(recordOf(w, 'a1').review, true);
  const offset = run.proc.stderr.text.length;
  assert.deepEqual(await reconnect(w, 'a1'), up('a1'));
  assert.deepEqual(linesFrom(run, offset), reopened('a1', 'agn a1 REVIEW reviewer r1, accepts sure'));
  assert.equal(recordOf(w, 'a1').review, true);
  // The reviewer says no: the call is refused; then yes: the call runs on the new entry. Each one asked the reviewer.
  w.provider.state.verdict = 'deny';
  const refused = await call(w, 'a1', 'pong');
  assert.equal(refused.isError, true);
  assert.match(refused.text, /^REFUSED \(agn a1\): .*The reviewer did not approve it\.$/);
  w.provider.state.verdict = 'allow';
  assert.deepEqual(await call(w, 'a1', 'pang'), reached('a1'));
  assert.deepEqual(w.provider.seen.map((s) => [s.authorization, JSON.parse(s.body.messages[1].content).command]), [
    [`Bearer ${KEY}`, ['pong']], [`Bearer ${KEY}`, ['pang']],
  ]);
  keyNowhere(w, run);
  assert.equal(await stopWith(run), 0);
});

test('a reviewed target skipped at start while no target had review: UP, then the WARN C15, which is the result, and no review', LIMIT, async () => {
  const w = await world([target('a1', reviewedBy('r1', needing)), target('a2')], { [TWO]: 'bad-value' });
  const run = begin(w);
  await readyAll(run, w);
  assert.equal(fs.existsSync(w.reviewSocket), false, 'no review service runs');
  againControl.good = 'bad-value';
  const offset = run.proc.stderr.text.length;
  // The result is the WARN that follows UP: the command sees that review is off. The terminal of start is as before.
  assert.deepEqual(await reconnect(w, 'a1'), warned('a1', C15));
  assert.deepEqual(linesFrom(run, offset), reopened('a1', `agn a1 WARN ${C15}`));
  const { ts, ...last } = auditOf(w).filter((e) => e.target === 'a1').at(-1);
  assert.ok(ts !== undefined);
  assert.deepEqual(last, {
    event: 'target_warn', kind: 'agn', target: 'a1', message: C15,
  });
  assert.equal(Object.hasOwn(recordOf(w, 'a1'), 'review'), false);
  // A call outside the rules is refused by them, and no reviewer is asked.
  const refused = await call(w, 'a1', 'pong');
  assert.match(refused.text, /^REFUSED \(agn a1\)/);
  assert.ok(!refused.text.includes('reviewer'), refused.text);
  assert.deepEqual(await call(w, 'a1', 'ping'), reached('a1'));
  assert.equal(w.provider.seen.length, 0);
  assert.equal(await stopWith(run), 0);
});

test('a review service that could not start does not run: a reconnect of a reviewed target says C15, as its result', LIMIT, async () => {
  const w = await world([target('a1', reviewedBy('r1'))]);
  const run = begin(w, { startReviewServer: async () => { throw new Error('no review socket'); } });
  await readyAll(run, w);
  assert.match(run.proc.stderr.text, rowRe('agn', 'WARN', 'a1', 'review is off: could not start the review service'));
  const offset = run.proc.stderr.text.length;
  assert.deepEqual(await reconnect(w, 'a1'), warned('a1', C15));
  assert.deepEqual(linesFrom(run, offset), reopened('a1', `agn a1 WARN ${C15}`));
  assert.equal(Object.hasOwn(recordOf(w, 'a1'), 'review'), false);
  assert.equal(await stopWith(run), 0);
});

// The service runs for a0, reviewed by r1. k1 to k3 are skipped at start: no key of theirs is looked up then; k4 opens
// at start, but the key of its reviewer r2 is not set.
test('the key of the reviewer at a reconnect: none needed, held, never looked up, and a lookup that failed', LIMIT, async () => {
  const w = await world([
    target('a0', reviewedBy('r1')),
    target('k1', reviewedBy('r1', needing)),
    target('k2', reviewedBy('r3', needing)),
    target('k3', reviewedBy('r4', needing)),
    target('k4', reviewedBy('r2')),
  ], { [TWO]: 'bad-value' });
  const run = begin(w);
  await readyAll(run, w);
  assert.match(run.proc.stderr.text, rowRe('agn', 'WARN', 'k4', 'review is off: AGN_MISSING_KEY is not set'));
  assert.deepEqual(sessionOf(w).targets.map((t) => [t.name, t.review]), [['a0', true], ['k4', undefined]]);
  againControl.good = 'bad-value';
  // The result of each: UP while the review is on, else the WARN C16.
  const outcome = async (name, ...texts) => {
    const offset = run.proc.stderr.text.length;
    assert.deepEqual(await reconnect(w, name), texts.length === 0 ? up(name) : warned(name, ...texts));
    return linesFrom(run, offset);
  };
  // An entry of reviewerKeys with a value: review on with that key.
  assert.deepEqual(await outcome('k1'), reopened('k1', 'agn k1 REVIEW reviewer r1, accepts sure'));
  // A reviewer whose keyEnv is null: review on with no key.
  assert.deepEqual(await outcome('k2'), reopened('k2', 'agn k2 REVIEW reviewer r3, accepts sure'));
  // No entry: the key of r4 was never looked up, though its variable is set; it is not looked up now.
  assert.deepEqual(await outcome('k3', C16('r4')), reopened('k3', `agn k3 WARN ${C16('r4')}`));
  // An entry with the error of the lookup at the begin.
  assert.deepEqual(await outcome('k4', C16('r2')), reopened('k4', `agn k4 WARN ${C16('r2')}`));
  assert.deepEqual(sessionOf(w).targets.map((t) => [t.name, t.review]), [
    ['a0', true], ['k1', true], ['k2', true], ['k3', undefined], ['k4', undefined],
  ]);
  for (const name of ['k1', 'k2', 'k3', 'k4']) assert.equal((await call(w, name, 'pong')).isError, !['k1', 'k2'].includes(name), name);
  // Only k1 and k2 asked the reviewer: k1 with the key of r1, k2 with none.
  assert.deepEqual(w.provider.seen.map((s) => [s.authorization, JSON.parse(s.body.messages[1].content).target.name]), [
    [`Bearer ${KEY}`, 'k1'], [undefined, 'k2'],
  ]);
  keyNowhere(w, run);
  assert.equal(await stopWith(run), 0);
});

test('the entry of review is out while a reconnect runs and after it failed, and back after one that opened', LIMIT, async () => {
  const w = await world([target('a1', reviewedBy('r1', needing))], { [TWO]: 'good-value' });
  const run = begin(w);
  await readyAll(run, w);
  const subject = { kind: 'agn', name: 'a1', argv: ['pong'] };
  const unavailable = { allowed: false, short: 'review not available' };
  assert.equal((await askReview(w.reviewSocket, subject)).allowed, true);
  // While the open of the reconnect waits, the service has no entry for a1.
  againControl.slow.add('a1');
  const pending = reconnect(w, 'a1');
  await waitFor(() => !againControl.slow.has('a1'), 20000, 'the open of a1 to wait');
  assert.deepEqual(await askReview(w.reviewSocket, { ...subject, argv: ['pang'] }), unavailable);
  againControl.letOpen();
  assert.deepEqual(await pending, up('a1'));
  assert.equal((await askReview(w.reviewSocket, { ...subject, argv: ['pang'] })).allowed, true);
  // A reconnect that fails leaves no entry: the skipped target is never reviewed.
  againControl.good = 'other-value';
  assert.deepEqual(await reconnect(w, 'a1'), { messages: [{ line: 'agn a1 SKIPPED the token was refused' }], result: { end: 1 } });
  assert.deepEqual(await askReview(w.reviewSocket, { ...subject, argv: ['pung'] }), unavailable);
  // A step that throws after the review was given back: the entry is taken out again.
  againControl.good = 'good-value';
  faults.record = true;
  assert.deepEqual(await reconnect(w, 'a1'), { messages: [{ line: 'agn a1 SKIPPED the reconnect failed inside start' }], result: { end: 1 } });
  assert.deepEqual(await askReview(w.reviewSocket, { ...subject, argv: ['pung'] }), unavailable);
  // And it comes back with the next reconnect that opens it.
  againControl.good = 'good-value';
  const offset = run.proc.stderr.text.length;
  assert.deepEqual(await reconnect(w, 'a1'), up('a1'));
  assert.deepEqual(linesFrom(run, offset), reopened('a1', 'agn a1 REVIEW reviewer r1, accepts sure'));
  assert.equal((await askReview(w.reviewSocket, { ...subject, argv: ['pung'] })).allowed, true);
  assert.equal(await stopWith(run), 0);
});

test('a reconnect of a brokered target while calls are off says calls are off again after UP and after its review line, as its result', LIMIT, async () => {
  const w = await world([target('a1', reviewedBy('r1')), target('a2')]);
  const run = begin(w, { startCallServer: async () => { throw new Error('no call socket'); } });
  await readyAll(run, w);
  assert.match(run.proc.stderr.text, rowRe('agn', 'WARN', 'a1', CALLS_OFF));
  let offset = run.proc.stderr.text.length;
  // The REVIEW line is never the result, and it is no WARN: the one WARN line is the result.
  assert.deepEqual(await reconnect(w, 'a1'), warned('a1', CALLS_OFF));
  assert.deepEqual(linesFrom(run, offset), reopened('a1', 'agn a1 REVIEW reviewer r1, accepts sure', `agn a1 WARN ${CALLS_OFF}`));
  offset = run.proc.stderr.text.length;
  assert.deepEqual(await reconnect(w, 'a2'), warned('a2', CALLS_OFF));
  assert.deepEqual(linesFrom(run, offset), reopened('a2', `agn a2 WARN ${CALLS_OFF}`));
  assert.equal(await stopWith(run), 0);
});

test('review off and calls off at one reconnect: the earlier WARN comes as an error, the last WARN is the result', LIMIT, async () => {
  const w = await world([target('a1', reviewedBy('r1'))]);
  const run = begin(w, {
    startReviewServer: async () => { throw new Error('no review socket'); },
    startCallServer: async () => { throw new Error('no call socket'); },
  });
  await readyAll(run, w);
  const offset = run.proc.stderr.text.length;
  const from = auditOf(w).length;
  assert.deepEqual(await reconnect(w, 'a1'), warned('a1', C15, CALLS_OFF));
  // The terminal of start and the audit log are as before: UP, then the two WARN lines.
  assert.deepEqual(linesFrom(run, offset), reopened('a1', `agn a1 WARN ${C15}`, `agn a1 WARN ${CALLS_OFF}`));
  assert.deepEqual(auditOf(w).slice(from).map((e) => [e.event, e.message]), [
    ['target_reconnect', C12], ['target_opening', 'a live object'], ['target_up', undefined],
    ['target_warn', C15], ['target_warn', CALLS_OFF],
  ]);
  assert.equal(await stopWith(run), 0);
});

test('the warning of the open and review off at one reconnect: the warning of the open comes as an error, review off is the result', LIMIT, async () => {
  const w = await world([target('a1', reviewedBy('r1', needing)), target('a2')], { [TWO]: 'bad-value' });
  const run = begin(w);
  await readyAll(run, w);
  assert.equal(fs.existsSync(w.reviewSocket), false, 'no review service runs');
  againControl.good = 'bad-value';
  faults.warn = 'the server is old';
  const offset = run.proc.stderr.text.length;
  assert.deepEqual(await reconnect(w, 'a1'), warned('a1', 'the server is old', C15));
  assert.deepEqual(linesFrom(run, offset), [
    `agn a1 REOPEN ${C12}`, 'agn a1 WARN the server is old', `agn a1 WARN ${C15}`,
  ]);
  // A second reconnect with no warning of the open: review off alone is the result; the WARNs of the first one are gone.
  faults.warn = null;
  assert.deepEqual(await reconnect(w, 'a1'), warned('a1', C15));
  assert.equal(await stopWith(run), 0);
});

test('a call to a connecting brokered target is refused at once: before its rules, the review service and call_start', LIMIT, async () => {
  const asked = [];
  const w = await world([target('a1', reviewedBy('r1'))]);
  // The review service of start, with each subject it is asked kept.
  const run = begin(w, {
    startReviewServer: async (options) => {
      const server = await startReviewServer(options);
      return {
        ...server,
        ask: (subject) => {
          asked.push(subject.name);
          return server.ask(subject);
        },
      };
    },
  });
  await readyAll(run, w);
  assert.equal((await call(w, 'a1', 'pong')).isError, false);
  assert.deepEqual(asked, ['a1']);
  againControl.slow.add('a1');
  const pending = reconnect(w, 'a1');
  await waitFor(() => !againControl.slow.has('a1'), 20000, 'the open of a1 to wait');
  const from = auditOf(w).length;
  // pong is outside the rules of a1: on an open target it goes to the review service.
  assert.deepEqual(await call(w, 'a1', 'pong'), { text: `REFUSED (agn a1): ${C13}`, isError: true });
  assert.deepEqual(asked, ['a1'], 'the review service was not asked');
  assert.deepEqual(auditOf(w).slice(from).map((e) => [e.event, e.short, e.reason]), [['call', 'target reconnecting', C13]]);
  againControl.letOpen();
  assert.deepEqual(await pending, up('a1'));
  assert.equal(await stopWith(run), 0);
});

test('a reconnect with the call service and no review prints no line after its result', LIMIT, async () => {
  const w = await world([target('a1')]);
  const run = begin(w);
  await readyAll(run, w);
  const offset = run.proc.stderr.text.length;
  assert.deepEqual(await reconnect(w, 'a1'), up('a1'));
  assert.deepEqual(linesFrom(run, offset), reopened('a1'));
  assert.equal(await stopWith(run), 0);
});

test('the audit log has target_reconnect before target_opening for each reconnect, and ksproxy log shows REOPEN', LIMIT, async () => {
  const w = await world([target('a1'), target('a2')]);
  const run = begin(w);
  await readyAll(run, w);
  const from = auditOf(w).length;
  assert.deepEqual(await reconnect(w, 'a2'), up('a2'));
  assert.deepEqual(await reconnect(w, 'a1'), up('a1'));
  assert.deepEqual(auditOf(w).slice(from).map((e) => [e.event, e.target]), [
    ['target_reconnect', 'a2'], ['target_opening', 'a2'], ['target_up', 'a2'],
    ['target_reconnect', 'a1'], ['target_opening', 'a1'], ['target_up', 'a1'],
  ]);
  assert.equal(await stopWith(run), 0);
  const proc = fakeProcess();
  assert.equal(await main(['log'], w.env, { process: proc }), 0);
  const reopen = proc.stdout.text.split('\n').filter((line) => / REOPEN /.test(line));
  assert.equal(reopen.length, 2);
  for (const [line, name] of [[reopen[0], 'a1'], [reopen[1], 'a2']]) {
    assert.match(line, new RegExp(`^\\d\\d:\\d\\d:\\d\\d {2}agn {3}${name} {10}REOPEN {12}${C12}$`));
  }
});

const SHORT_WARN = `${TWO} holds a secret shorter than 8 characters: hiding it in output can give it away`;

test('a short value with review off and calls off: the short warning and review off on stderr in the order written, calls off on stdout', LIMIT, async () => {
  const w = await world([target('a1', reviewedBy('r1', needing)), target('a2')], { [TWO]: 'bad-v' });
  const run = begin(w, {
    startReviewServer: async () => { throw new Error('no review socket'); },
    startCallServer: async () => { throw new Error('no call socket'); },
  });
  await readyAll(run, w);
  againControl.good = 'bad-v';
  const offset = run.proc.stderr.text.length;
  const proc = fakeProcess();
  assert.equal(await main(['reconnect', 'a1'], w.env, { process: proc }), 0);
  assert.equal(proc.stdout.text, `agn a1 WARN ${CALLS_OFF}\n`);
  assert.equal(proc.stderr.text, `agn a1 WARN ${SHORT_WARN}\nagn a1 WARN ${C15}\n`);
  // The terminal of start is as before.
  assert.deepEqual(linesFrom(run, offset), reopened('a1', `agn a1 WARN ${SHORT_WARN}`, `agn a1 WARN ${C15}`, `agn a1 WARN ${CALLS_OFF}`));
  assert.ok(!`${proc.stdout.text}${proc.stderr.text}`.includes('bad-v'), 'the value is in no output');
  assert.equal(await stopWith(run), 0);
});

test('a reconnect that opened with a short value and then failed inside start sends no warning, only its result', LIMIT, async () => {
  const w = await world([target('a1', needing), target('a2')], { [TWO]: 'bad-v' });
  const run = begin(w);
  await readyAll(run, w);
  againControl.good = 'bad-v';
  faults.record = true;
  const offset = run.proc.stderr.text.length;
  assert.deepEqual(await reconnect(w, 'a1'), {
    messages: [{ line: 'agn a1 SKIPPED the reconnect failed inside start' }], result: { end: 1 },
  });
  assert.ok(linesFrom(run, offset).includes(`agn a1 WARN ${SHORT_WARN}`), 'start wrote the warning');
  assert.equal(await stopWith(run), 0);
});

test('a reconnect that opened with a short value and failed at the write of the session files sends no warning, only its result', LIMIT, async () => {
  const w = await world([target('a1', needing), target('a2')], { [TWO]: 'bad-v' });
  const run = begin(w);
  await readyAll(run, w);
  againControl.good = 'bad-v';
  faults.files = true;
  const offset = run.proc.stderr.text.length;
  assert.deepEqual(await reconnect(w, 'a1'), {
    messages: [{ line: 'agn a1 SKIPPED the reconnect failed inside start' }], result: { end: 1 },
  });
  assert.equal(faults.files, false, 'the write of the session files failed after the open');
  assert.ok(linesFrom(run, offset).includes(`agn a1 WARN ${SHORT_WARN}`), 'start wrote the warning');
  assert.equal(await stopWith(run), 0);
});
