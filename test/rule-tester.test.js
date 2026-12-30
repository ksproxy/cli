// The rule test on the side of start (src/rules/rule-tester.js): the one message type, the router, and the answers of try, line
// and examples, decided by the real kinds, with no field of a connection in any answer, and never a program, an audit
// entry or the reviewer.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { kindByKey } from '../src/kinds/index.js';
import { recordRules } from '../src/rules/rules-history.js';
import { rulesId } from '../src/rules/rules-id.js';
import {
  EXAMPLES_BUDGET_MS, FAILED_REASON, HIDDEN_REASON, MAX_EXAMPLES, MAX_INPUT, RATE_PER_SECOND, SAMPLERS, TEST_ERRORS, TEST_MODES, TO_REVIEWER, WHY,
  answerTest, byOf, cleanReason, exactInput, failure, hiddenValues, inputSize, inputTyped, makeTestRouter, readTestMessage,
  requestSample, ruleTextOf,
} from '../src/rules/rule-tester.js';
import { tempDir } from './temp.js';

const NOW = new Date('2026-12-17T10:00:00.000Z');

// A state folder with its logs folder, and its environment.
function stateFolder() {
  const dir = tempDir('ks-rt-');
  fs.mkdirSync(path.join(dir, 'logs'), { mode: 0o700 });
  return { dir, env: { KSPROXY_STATE_DIR: dir, HOME: path.join(dir, 'home') } };
}

const web1 = () => ({
  kind: 'ssh', name: 'web1', description: 'web box', allow: ['uptime', 'cat *', 'ls ...', 'regex(df (-h|-k))'], block: ['cat /etc/shadow'], host: 'web1.example.com', socket: '/tmp/ks-sock', state: 'up',
});
const lab = () => ({
  kind: 'kubernetes', name: 'lab', allow: ['get pods', 'logs *'], kubeconfig: '/tmp/kube.yaml', fileRoots: [], state: 'up',
});
const api = () => ({
  kind: 'http', name: 'api', allow: ['GET /users/*', 'POST /items +body', '* /v1/...', 'GET /a/\\*', 'regex(GET /re)', 'GET'], block: ['GET /users/admin'], baseUrl: 'https://api.example.com/x', auth: 'none', state: 'up',
});
const db = () => ({
  kind: 'postgres', name: 'db', allow: ['select \\* from items', 'select * from users where id = *', 'regex(select 1)', 'select ...'], host: 'db.example.com', port: 5432, database: 'shop', user: 'reader', state: 'up',
});

// A request of a mode, as readTestMessage gives it.
const request = (mode, kind, name, input = null, logged = null, project = 'default') => ({
  id: 7, mode, project, kind, name, input, logged,
});

// targetOf over a list of targets: open unless listed in closed.
const targetsOf = (targets, closed = []) => (kind, name) => {
  const found = targets.find((t) => t.kind === kind && t.name === name);
  if (found === undefined) return null;
  return closed.includes(name) ? { state: 'connecting' } : { state: 'open', target: found };
};

test('the texts and the fixed sets', () => {
  assert.deepEqual(TEST_MODES, ['try', 'line', 'examples']);
  assert.deepEqual(WHY, ['differs', 'clipped', 'closed', 'kind', 'old']);
  assert.deepEqual(Object.keys(TEST_ERRORS), ['bad_request', 'too_large', 'busy', 'timeout', 'unknown_target', 'closed', 'unsupported']);
  assert.deepEqual(failure('busy'), { ok: false, code: 'busy', error: 'a test is running; try again in a moment' });
  assert.equal(RATE_PER_SECOND, 5);
  assert.equal(MAX_INPUT, 1000);
  assert.equal(MAX_EXAMPLES, 3);
  assert.equal(TO_REVIEWER, 'goes to the reviewer');
});

test('exactly one message type: {test} with seven fields, each of its type; anything else is null', () => {
  const good = {
    id: 0, mode: 'try', project: 'default', kind: 'ssh', name: 'web1', input: 'uptime', logged: null,
  };
  assert.deepEqual(readTestMessage({ test: good }), good);
  assert.deepEqual(readTestMessage({ test: { ...good, mode: 'examples', input: null } }).mode, 'examples');
  const logged = { decision: 'allowed', ruleAt: 'allow[0]', rulesVersion: 'ab'.repeat(8) };
  assert.equal(readTestMessage({ test: { ...good, mode: 'line', logged } }).mode, 'line');
  assert.equal(readTestMessage({ test: { ...good, mode: 'line', input: null, logged: { ...logged, ruleAt: null, rulesVersion: null } } }).input, null);
  const bad = [
    null, [], 'x', {}, { test: good, more: 1 }, { tested: good }, { test: [] }, { test: { ...good, extra: 1 } },
    { test: Object.fromEntries(Object.entries(good).filter(([key]) => key !== 'logged')) },
    { test: { ...good, id: -1 } }, { test: { ...good, id: 1.5 } }, { test: { ...good, id: '1' } },
    { test: { ...good, mode: 'run' } }, { test: { ...good, project: '' } }, { test: { ...good, project: 'p'.repeat(201) } },
    { test: { ...good, project: 3 } }, { test: { ...good, kind: 'kube' } }, { test: { ...good, kind: 3 } }, { test: { ...good, name: '' } },
    { test: { ...good, input: null } }, { test: { ...good, mode: 'examples' } }, { test: { ...good, logged } },
    { test: { ...good, mode: 'line', logged: null } }, { test: { ...good, mode: 'line', logged: [] } },
    { test: { ...good, mode: 'line', logged: { ...logged, more: 1 } } }, { test: { ...good, mode: 'line', logged: { ...logged, decision: 'maybe' } } },
    { test: { ...good, mode: 'line', logged: { ...logged, ruleAt: 'x'.repeat(65) } } }, { test: { ...good, mode: 'line', logged: { ...logged, rulesVersion: 3 } } },
  ];
  for (const line of bad) assert.equal(readTestMessage(line), null, JSON.stringify(line));
});

test('the router: garbage and extra fields are dropped and counted; a known project gets its tester, others unknown_target', () => {
  const sent = [];
  let t = 0;
  const router = makeTestRouter({ send: (line) => sent.push(line), now: () => t });
  const asked = [];
  const off = router.register('shop', (one) => { asked.push(one); return { ok: true, n: asked.length }; });
  router.onLine({ nonsense: 1 });
  router.onLine({ test: { id: 1 } });
  router.onLine({
    test: {
      id: 1, mode: 'try', project: 'shop', kind: 'ssh', name: 'web1', input: 'x', logged: null, extra: true,
    },
  });
  assert.equal(router.dropped(), 3);
  assert.deepEqual(sent, []);
  const one = (id, project = 'shop') => ({
    test: {
      id, mode: 'try', project, kind: 'ssh', name: 'web1', input: 'x', logged: null,
    },
  });
  router.onLine(one(1));
  router.onLine(one(2, 'ops'));
  assert.deepEqual(sent, [{ tested: { id: 1, answer: { ok: true, n: 1 } } }, { tested: { id: 2, answer: failure('unknown_target') } }]);
  // A tester registered again keeps the new one when the old one is taken away.
  const later = router.register('shop', () => { throw new Error('a secret path /srv/x'); });
  off();
  router.onLine(one(3));
  assert.deepEqual(sent.at(-1), { tested: { id: 3, answer: failure('unsupported') } });
  later();
  t = 2000;
  router.onLine(one(4));
  assert.deepEqual(sent.at(-1), { tested: { id: 4, answer: failure('unknown_target') } });
});

test('the router: at most five tests in a second, then busy; a second later it takes them again', () => {
  const sent = [];
  let t = 1000;
  const router = makeTestRouter({ send: (line) => sent.push(line), now: () => t });
  router.register('default', () => ({ ok: true }));
  const one = (id) => ({
    test: {
      id, mode: 'examples', project: 'default', kind: 'ssh', name: 'web1', input: null, logged: null,
    },
  });
  for (let id = 1; id <= 7; id += 1) router.onLine(one(id));
  assert.deepEqual(sent.map(({ tested }) => tested.answer.code ?? tested.answer.ok), [true, true, true, true, true, 'busy', 'busy']);
  t += 999;
  router.onLine(one(8));
  assert.equal(sent.at(-1).tested.answer.code, 'busy');
  t += 1;
  router.onLine(one(9));
  assert.deepEqual(sent.at(-1).tested.answer, { ok: true });
  assert.equal(router.dropped(), 0);
});

test('by of each form of ruleAt, and the text of a rule of the target', () => {
  const cases = {
    'allow[2]': 'allow', 'block[0]': 'block', 'check allow[1]': 'check', check: 'check', any: 'any', programs: 'programs', none: 'none', reader: 'reader', review: 'review', odd: null,
  };
  for (const [ruleAt, by] of Object.entries(cases)) assert.equal(byOf(ruleAt), by, ruleAt);
  assert.equal(byOf(null), null);
  const target = { allow: ['a', { tool: 'get_issue', arguments: {} }, { tool: 3, arguments: {} }], block: ['b'] };
  assert.equal(ruleTextOf(target, 'allow[0]'), 'a');
  assert.equal(ruleTextOf(target, 'check allow[0]'), 'a');
  assert.equal(ruleTextOf(target, 'block[0]'), 'b');
  assert.equal(ruleTextOf(target, 'allow[1]'), 'get_issue');
  assert.equal(ruleTextOf(target, 'allow[2]'), null);
  assert.equal(ruleTextOf({ allow: [{ toString() { throw new Error('x'); } }] }, 'allow[0]'), null);
  assert.equal(ruleTextOf({ allow: [7] }, 'allow[0]'), null);
  assert.equal(ruleTextOf(target, 'allow[9]'), null);
  assert.equal(ruleTextOf({ allow: 'any' }, 'allow[0]'), null);
  assert.equal(ruleTextOf(target, 'none'), null);
  assert.equal(ruleTextOf({ allow: ['r'.repeat(3000)] }, 'allow[0]').length, 2000);
});

test('the values a test never shows, and the reason that would hold one', () => {
  const target = {
    kind: 'local', name: 'infra', description: 'repo', allow: ['ls'], block: [], state: 'up', review: true,
    cwd: '/srv/infra-zq', port: 47213, short: 22, path: '/opt/zq-bin:/usr/bin', tunnel: { host: 'tun-zq' }, jumps: ['jump-zq'], flag: true, env: { A: 'env-zq' },
  };
  const values = hiddenValues(target, { HOME: '/home/zq-home', OTHER: 'not-this' });
  for (const one of ['/srv/infra-zq', '47213', '/opt/zq-bin', '/usr/bin', 'tun-zq', 'jump-zq', 'env-zq', '/home/zq-home']) assert.ok(values.includes(one), one);
  for (const one of ['infra', 'repo', 'ls', 'up', '22', 'not-this']) assert.ok(!values.includes(one), one);
  assert.equal(cleanReason('the path /srv/infra-zq is outside', target, {}), HIDDEN_REASON);
  assert.equal(cleanReason('a word\u0007 with a bell', target, {}), 'a word\\u0007 with a bell');
  assert.equal(cleanReason('x'.repeat(600), target, {}).length, 500);
  // A value made by the cleaning alone is caught too.
  assert.equal(cleanReason('a\u0000b', { kind: 'x', other: 'a\\u0000b' }, {}), HIDDEN_REASON);
});

test('the size and the type of an input', () => {
  assert.equal(inputSize('abc'), 3);
  assert.equal(inputSize(['ab', 'c']), 4);
  assert.equal(inputSize({ a: 1 }), 7);
  const ssh = kindByKey('ssh');
  const kube = kindByKey('kubernetes');
  const http = kindByKey('http');
  assert.ok(inputTyped(ssh, 'x'));
  assert.ok(!inputTyped(ssh, ['x']));
  assert.ok(inputTyped(kube, ['get']));
  assert.ok(!inputTyped(kube, []));
  assert.ok(!inputTyped(kube, ['get', 3]));
  assert.ok(!inputTyped(kube, 'get'));
  assert.ok(inputTyped(http, { method: 'GET' }));
  assert.ok(!inputTyped(http, ['GET']));
});

test('try: the verdict, the rule, the reason and the marks in the text as logged, for each kind that marks', () => {
  const env = stateFolder().env;
  const targets = [web1(), lab(), api(), db()];
  const ask = (kind, name, input) => answerTest(request('try', kind, name, input), { env, targetOf: targetsOf(targets) });
  assert.deepEqual(ask('ssh', 'web1', 'cat /etc/hosts'), {
    ok: true, verdict: 'allowed', ruleAt: 'allow[1]', rule: 'cat *', by: 'allow', reason: null, marks: [{ from: 0, to: 3, role: 'match' }, { from: 4, to: 14, role: 'wild' }], why: null, text: 'cat /etc/hosts', ts: null,
  });
  const blocked = ask('ssh', 'web1', 'cat /etc/shadow');
  assert.deepEqual([blocked.verdict, blocked.ruleAt, blocked.by, blocked.rule, blocked.marks], ['refused', 'block[0]', 'block', 'cat /etc/shadow', [{ from: 0, to: 15, role: 'block' }]]);
  assert.match(blocked.reason, /block\[0\]/);
  const glued = ask('ssh', 'web1', 'ls; id');
  assert.deepEqual([glued.verdict, glued.by, glued.marks], ['refused', 'check', [{ from: 2, to: 3, role: 'refuse' }]]);
  const regex = ask('ssh', 'web1', 'df -h');
  assert.deepEqual([regex.verdict, regex.ruleAt, regex.marks.some((mark) => mark.role === 'group' && mark.g === 1)], ['allowed', 'allow[3]', true]);
  const kube = ask('kubernetes', 'lab', ['logs', 'p1']);
  assert.deepEqual([kube.verdict, kube.ruleAt, kube.text, kube.marks], ['allowed', 'allow[1]', 'logs p1', [{ from: 0, to: 4, role: 'match' }, { from: 5, to: 7, role: 'wild' }]]);
  const request1 = ask('http', 'api', { method: 'GET', path: '/users/7' });
  assert.deepEqual([request1.verdict, request1.ruleAt, request1.text], ['allowed', 'allow[0]', 'GET /users/7']);
  const sql = ask('postgres', 'db', 'select * from items');
  assert.deepEqual([sql.verdict, sql.ruleAt, sql.text, sql.marks.length > 0], ['allowed', 'allow[0]', 'select * from items', true]);
  const none = ask('postgres', 'db', 'delete from users');
  assert.deepEqual([none.verdict, none.by, none.why], ['refused', 'check', null]);
  // Wrong type, too long, unknown and closed targets.
  assert.deepEqual(ask('ssh', 'web1', ['uptime']), failure('bad_request'));
  assert.deepEqual(ask('ssh', 'web1', 'x'.repeat(1001)), failure('too_large'));
  assert.equal(ask('ssh', 'web1', 'x'.repeat(1000)).ok, true);
  assert.deepEqual(ask('ssh', 'nope', 'uptime'), failure('unknown_target'));
  assert.deepEqual(answerTest(request('try', 'ssh', 'web1', 'uptime'), { env, targetOf: targetsOf(targets, ['web1']) }), failure('closed'));
});

test('try: a kind without marks gives the verdict, the rule and the reason, marks null and why kind', () => {
  const env = stateFolder().env;
  const cache = {
    kind: 'redis', name: 'cache', allow: ['get *'], host: 'redis.example.com', port: 6379, state: 'up',
  };
  const answer = answerTest(request('try', 'redis', 'cache', 'get k'), { env, targetOf: targetsOf([cache]) });
  assert.deepEqual(answer, {
    ok: true, verdict: 'allowed', ruleAt: 'allow[0]', rule: 'get *', by: 'allow', reason: null, marks: null, why: 'kind', text: null, ts: null,
  });
  assert.deepEqual(answerTest(request('examples', 'redis', 'cache'), { env, targetOf: targetsOf([cache]) }), failure('unsupported'));
  for (const key of ['redis', 'mongodb', 'kafka', 'mcp', 'elasticsearch', 'rabbitmq']) {
    assert.equal(kindByKey(key).wordPlaces, undefined, key);
    assert.equal(SAMPLERS[key], undefined, key);
  }
  for (const key of ['ssh', 'local', 'command', 'kubernetes', 'http', 'postgres', 'mysql', 'sqlite']) {
    assert.equal(typeof kindByKey(key).wordPlaces, 'function', key);
    assert.notEqual(SAMPLERS[key], undefined, key);
  }
});

// A stand-in kind whose program, perform and every way out throw: a test that called one of them would fail.
function stubKind(decision, extra = {}) {
  const boom = (what) => () => { throw new Error(`${what} called`); };
  return {
    key: 'command',
    tool: { detailShape: 'string', detailIsArray: false, detailKey: 'command' },
    decide: () => decision,
    command: boom('command'),
    perform: boom('perform'),
    open: boom('open'),
    ...extra,
  };
}

test('try never runs a program or asks the reviewer: review on gives reviewer, a note gives refused with it', () => {
  const env = stateFolder().env;
  const target = {
    kind: 'command', name: 'tool', allow: ['git status'], review: true, program: '/usr/bin/git', state: 'up',
  };
  const ask = (kind) => answerTest(request('try', 'command', 'tool', 'git push'), { env, targetOf: targetsOf([target]), kindOf: () => kind });
  const unmatched = {
    allowed: false, reason: 'not on the allowlist', short: 'not on allowlist', unmatched: true, argv: ['git', 'push'],
  };
  assert.deepEqual(ask(stubKind(unmatched)), {
    ok: true, verdict: 'reviewer', ruleAt: 'check', rule: null, by: 'check', reason: TO_REVIEWER, marks: null, why: 'kind', text: null, ts: null,
  });
  const noted = ask(stubKind({ ...unmatched, argv: ['git', 'a"b'] }));
  assert.equal(noted.verdict, 'refused');
  assert.match(noted.reason, /^not on the allowlist\. It was not sent to the reviewer: /);
  // Without review a refusal is refused; an allowed one is allowed whatever review says.
  const plain = answerTest(request('try', 'command', 'tool', 'git push'), {
    env, targetOf: targetsOf([{ ...target, review: false }]), kindOf: () => stubKind(unmatched),
  });
  assert.equal(plain.verdict, 'refused');
  assert.equal(ask(stubKind({ allowed: true, rule: 'git status' })).verdict, 'allowed');
  // A decide that throws gives the fixed text, and its error text is never shown.
  const thrown = ask(stubKind(null, { decide: () => { throw new Error('/srv/secret-path'); } }));
  assert.deepEqual(thrown, {
    ok: true, verdict: 'refused', ruleAt: null, rule: null, by: null, reason: FAILED_REASON, marks: null, why: null, text: null, ts: null,
  });
  // Places that cannot be found: no marks.
  const lost = ask(stubKind({ allowed: true, rule: 'git status' }, { wordPlaces: () => { throw new Error('x'); } }));
  assert.deepEqual([lost.marks, lost.why], [null, 'kind']);
  const nothing = ask(stubKind({ allowed: true, rule: 'git status' }, { wordPlaces: () => null }));
  assert.deepEqual([nothing.marks, nothing.why], [null, 'kind']);
});

test('a regex rule that runs out of time gives the fixed refusal of its kind, in time', () => {
  const env = stateFolder().env;
  const slow = {
    kind: 'ssh', name: 'slow', allow: ['regex((a+)+b)'], host: 'h.example.com', state: 'up',
  };
  const started = Date.now();
  const answer = answerTest(request('try', 'ssh', 'slow', 'a'.repeat(40)), { env, targetOf: targetsOf([slow]) });
  assert.ok(Date.now() - started < 2000);
  assert.deepEqual([answer.verdict, answer.ruleAt, answer.marks], ['refused', 'none', []]);
  assert.match(answer.reason, /timed out after 100 milliseconds/);
});

test('examples: made from the target\'s own rules, each decided by the kind, at most three of each, for every kind that has them', () => {
  const { env } = stateFolder();
  // The folder of a local target lies outside the state folder, which local refuses.
  const folder = tempDir('ks-rt-repo-');
  const targets = [
    web1(), lab(), api(), db(),
    {
      kind: 'local', name: 'infra', allow: ['ls ...', 'cat *', 'make plan'], block: ['make apply'], cwd: folder, protected: [], path: '/usr/bin:/bin', state: 'up',
    },
    {
      kind: 'command', name: 'tool', allow: ['status', 'log *'], block: ['log secret'], program: '/usr/bin/git', args: [], state: 'up',
    },
    {
      kind: 'mysql', name: 'my', allow: ['select \\* from items', 'show tables'], host: 'my.example.com', port: 3306, state: 'up',
    },
    {
      kind: 'sqlite', name: 'lite', allow: ['select \\* from items'], block: ['select \\* from secrets'], onServer: true, state: 'up',
    },
  ];
  const targetOf = targetsOf(targets);
  for (const target of targets) {
    const kind = kindByKey(target.kind);
    const answer = answerTest(request('examples', target.kind, target.name), { env, targetOf });
    assert.equal(answer.ok, true, target.kind);
    const { allowed, refused } = answer.examples;
    assert.ok(allowed.length >= 1 && allowed.length <= 3, `${target.kind} ${JSON.stringify(allowed)}`);
    assert.ok(refused.length >= 1 && refused.length <= 3, `${target.kind} ${JSON.stringify(refused)}`);
    // Each example says what deciding it again gives.
    for (const one of allowed) {
      const again = answerTest(request('try', target.kind, target.name, one.input), { env, targetOf });
      assert.deepEqual([again.verdict, again.ruleAt, again.rule], ['allowed', one.ruleAt, one.rule], `${target.kind} ${JSON.stringify(one)}`);
      assert.equal(again.by, 'allow');
    }
    for (const one of refused) {
      const again = answerTest(request('try', target.kind, target.name, one.input), { env, targetOf });
      assert.deepEqual([again.verdict, again.ruleAt], ['refused', one.ruleAt], `${target.kind} ${JSON.stringify(one)}`);
    }
    assert.equal(typeof kind.decide, 'function');
  }
  // The block rule of ssh is the first refused one, then the hostile forms of the first sample.
  const ssh = answerTest(request('examples', 'ssh', 'web1'), { env, targetOf }).examples;
  assert.deepEqual(ssh.allowed.map((one) => one.input), ['uptime', 'cat x', 'ls']);
  assert.deepEqual(ssh.refused.map((one) => one.input), ['cat /etc/shadow', 'uptime; id', 'uptime | sh']);
  const kube = answerTest(request('examples', 'kubernetes', 'lab'), { env, targetOf }).examples;
  assert.deepEqual(kube.refused.map((one) => one.input[0]), ['delete', 'exec', 'xyz']);
  const http = answerTest(request('examples', 'http', 'api'), { env, targetOf }).examples;
  assert.deepEqual(http.allowed.map((one) => one.input), [{ method: 'GET', path: '/users/x' }, { method: 'POST', path: '/items', body: {} }, { method: 'GET', path: '/v1' }]);
  assert.equal(http.refused[1].input.method, 'DELETE');
  const sql = answerTest(request('examples', 'postgres', 'db'), { env, targetOf }).examples;
  assert.deepEqual(sql.refused.map((one) => one.input).slice(0, 2), ['drop table x', 'select * from items; delete from x']);
});

test('examples: allow any, regex rules only, review on, a sample that is too long, and an unknown or closed target', () => {
  const env = stateFolder().env;
  const targets = [
    {
      kind: 'ssh', name: 'any', allow: 'any', host: 'h.example.com', state: 'up',
    },
    {
      kind: 'kubernetes', name: 're', allow: ['regex(get .*)'], state: 'up', fileRoots: [],
    },
    {
      kind: 'ssh', name: 'rev', allow: ['uptime'], review: true, host: 'h.example.com', state: 'up',
    },
    {
      kind: 'ssh', name: 'long', allow: [`echo ${'x'.repeat(1001)}`, 'uptime'], host: 'h.example.com', state: 'up',
    },
    {
      kind: 'ssh', name: 'many', allow: Array.from({ length: 20 }, (_, i) => `regex(never${i}) x`.replace(') x', ')')).concat(['uptime']), host: 'h.example.com', state: 'up',
    },
  ];
  const targetOf = targetsOf(targets, ['closed']);
  const ex = (kind, name) => answerTest(request('examples', kind, name), { env, targetOf });
  // allow any: no allowed example (no rule to make one from), and nothing is refused, not even a shell tail.
  assert.deepEqual(ex('ssh', 'any').examples, { allowed: [], refused: [] });
  // Regex rules have no sample: the base input stands in for the hostile forms.
  const re = ex('kubernetes', 're').examples;
  assert.deepEqual(re.allowed, []);
  assert.deepEqual(re.refused[0].input, ['delete', 'pods']);
  // With review on, an input of no rule goes to the reviewer and is not a refused example.
  assert.ok(!ex('ssh', 'rev').examples.refused.some((one) => one.input === 'xyz'));
  // A sample over 1000 characters is passed over.
  assert.deepEqual(ex('ssh', 'long').examples.allowed.map((one) => one.input), ['uptime']);
  assert.deepEqual(ex('ssh', 'many').examples.allowed.map((one) => one.input), ['uptime']);
  assert.deepEqual(ex('ssh', 'nope'), failure('unknown_target'));
  assert.deepEqual(answerTest(request('examples', 'ssh', 'any'), { env, targetOf: targetsOf(targets, ['any']) }), failure('closed'));
});

test('examples: at most twelve decisions for each list, and a decide that throws keeps nothing', () => {
  const env = stateFolder().env;
  let decided = 0;
  const kind = stubKind(null, {
    key: 'ssh',
    wordPlaces: () => null,
    decide: () => { decided += 1; return { allowed: false, reason: 'no', short: 'no' }; },
  });
  const target = {
    kind: 'ssh', name: 'w', allow: Array.from({ length: 30 }, (_, i) => `cmd${i}`), block: Array.from({ length: 30 }, (_, i) => `bad${i}`), state: 'up',
  };
  const answer = answerTest(request('examples', 'ssh', 'w'), { env, targetOf: targetsOf([target]), kindOf: () => kind });
  assert.deepEqual(answer.examples.allowed, []);
  assert.equal(answer.examples.refused.length, 3);
  assert.equal(decided, 12 + 3);
  // No decision starts after a second: a slow list stops early, the allowed ones first.
  let clock = 0;
  decided = 0;
  const slow = stubKind(null, {
    key: 'ssh', wordPlaces: () => null, decide: () => { decided += 1; clock += 400; return { allowed: true, rule: 'cmd0' }; },
  });
  const timed = answerTest(request('examples', 'ssh', 'w'), {
    env, targetOf: targetsOf([target]), kindOf: () => slow, now: () => clock,
  });
  assert.equal(decided, 3);
  assert.deepEqual(timed.examples.refused, []);
  assert.equal(EXAMPLES_BUDGET_MS, 1000);
  const throwing = stubKind(null, { key: 'ssh', wordPlaces: () => null, decide: () => { throw new Error('x'); } });
  assert.deepEqual(answerTest(request('examples', 'ssh', 'w'), { env, targetOf: targetsOf([target]), kindOf: () => throwing }).examples, { allowed: [], refused: [] });
});

test('the samples of the rules of http and of SQL', () => {
  assert.deepEqual(requestSample('GET /users/*'), { method: 'GET', path: '/users/x' });
  assert.deepEqual(requestSample('* /a/\\*/...'), { method: 'GET', path: '/a/*' });
  assert.deepEqual(requestSample('POST / +body'), { method: 'POST', path: '/', body: {} });
  assert.equal(requestSample('regex(GET /x)'), null);
  assert.equal(requestSample('GET'), null);
  assert.equal(requestSample('GET users'), null);
  assert.equal(requestSample(3), null);
  const sql = SAMPLERS.postgres.sample;
  assert.equal(sql('select \\* from t where id = *'), 'select * from t where id = 0');
  assert.equal(sql('regex(select 1)'), null);
  assert.equal(sql('select ... from'), null);
  assert.equal(sql('...'), null);
  assert.equal(sql({}), null);
  assert.equal(SAMPLERS.ssh.sample({}), null);
  assert.equal(SAMPLERS.ssh.sample('...'), null);
  assert.deepEqual(SAMPLERS.kubernetes.hostile(['get']), [['delete', 'pod', 'x'], ['exec', 'pod', 'x', '--', 'id']]);
});

test('the input of a line as the call had it, or null when the log may keep only part of it', () => {
  const ssh = kindByKey('ssh');
  const pg = kindByKey('postgres');
  const kube = kindByKey('kubernetes');
  const http = kindByKey('http');
  const clipped = `${'a'.repeat(1999)}…`;
  assert.equal(exactInput(ssh, 'uptime'), 'uptime');
  assert.equal(exactInput(ssh, clipped), null);
  assert.equal(exactInput(ssh, `${'a'.repeat(1999)}b`), `${'a'.repeat(1999)}b`);
  assert.equal(exactInput(ssh, ['x']), null);
  // A SQL query is logged whole.
  assert.equal(exactInput(pg, clipped), clipped);
  assert.deepEqual(exactInput(kube, ['get', 'pods']), ['get', 'pods']);
  assert.equal(exactInput(kube, Array(50).fill('a')), null);
  assert.equal(exactInput(kube, ['get', `${'a'.repeat(499)}…`]), null);
  assert.deepEqual(exactInput(http, { method: 'GET', path: '/a', body: false }), { method: 'GET', path: '/a' });
  assert.equal(exactInput(http, { method: 'GET', path: '/a', body: true }), null);
  assert.equal(exactInput(http, {
    method: 'GET', path: '/a', query: 'a=1', body: false,
  }), null);
  assert.equal(exactInput(http, { method: `${'G'.repeat(19)}…`, path: '/a' }), null);
  assert.equal(exactInput(http, { method: 'GET', path: `/${'a'.repeat(510)}…` }), null);
  assert.equal(exactInput(http, { method: null, path: '/a' }), null);
  assert.equal(exactInput(http, { method: 'GET', path: null }), null);
});

// A logged part.
const loggedOf = (decision, ruleAt, rulesVersion) => ({ decision, ruleAt, rulesVersion });

test('line: marks only when deciding again agrees with the line; else why, and the rule text and ts from the history', () => {
  const { dir, env } = stateFolder();
  const target = web1();
  recordRules(dir, { ssh: [target] }, { version: '0.19.1', now: NOW });
  const v = rulesId('ssh', target.allow, target.block);
  const targetOf = targetsOf([target, { ...web1(), name: 'shut' }], ['shut']);
  const line = (input, logged, name = 'web1', kind = 'ssh') => answerTest(request('line', kind, name, input, logged), { env, targetOf });
  assert.deepEqual(line('cat /etc/hosts', loggedOf('allowed', 'allow[1]', v)), {
    ok: true, verdict: 'allowed', ruleAt: 'allow[1]', rule: 'cat *', by: 'allow', reason: null, marks: [{ from: 0, to: 3, role: 'match' }, { from: 4, to: 14, role: 'wild' }], why: null, text: 'cat /etc/hosts', ts: NOW.toISOString(),
  });
  const blocked = line('cat /etc/shadow', loggedOf('refused', 'block[0]', v));
  assert.deepEqual([blocked.why, blocked.rule, blocked.marks, blocked.ts], [null, 'cat /etc/shadow', [{ from: 0, to: 15, role: 'block' }], NOW.toISOString()]);
  assert.match(blocked.reason, /block\[0\]/);
  // Differs: another rule now, another outcome now, or other rules than the line's.
  const differs = line('cat /etc/hosts', loggedOf('allowed', 'allow[0]', v));
  assert.deepEqual(differs, {
    ok: true, verdict: 'allowed', ruleAt: 'allow[0]', rule: 'uptime', by: 'allow', reason: null, marks: null, why: 'differs', text: null, ts: NOW.toISOString(),
  });
  assert.equal(line('cat /etc/hosts', loggedOf('refused', 'allow[1]', v)).why, 'differs');
  const otherV = rulesId('ssh', ['uptime'], []);
  const other = line('cat /etc/hosts', loggedOf('allowed', 'allow[1]', otherV));
  assert.deepEqual([other.why, other.rule, other.ts], ['differs', null, null]);
  // Clipped, closed, old, kind.
  assert.equal(line(`${'a'.repeat(1999)}…`, loggedOf('refused', 'none', v)).why, 'clipped');
  assert.equal(line('uptime', loggedOf('allowed', 'allow[0]', v), 'shut').why, 'closed');
  assert.equal(line('uptime', loggedOf('allowed', 'allow[0]', v), 'gone').why, 'closed');
  assert.deepEqual(line('uptime', loggedOf('allowed', null, null)), {
    ok: true, verdict: 'allowed', ruleAt: null, rule: null, by: null, reason: null, marks: null, why: 'old', text: null, ts: null,
  });
  assert.equal(line('uptime', loggedOf('allowed', 'allow[0]', 'not-an-id')).why, 'old');
  const redis = line('get k', loggedOf('allowed', 'allow[0]', v), 'cache', 'redis');
  assert.deepEqual([redis.why, redis.rule, redis.marks], ['kind', null, null]);
});

test('line: old lines are never decided again; a decide that throws or no places give differs and kind', () => {
  const { env } = stateFolder();
  const target = {
    kind: 'command', name: 'tool', allow: ['git status'], state: 'up',
  };
  const v = rulesId('command', target.allow, undefined);
  let decided = 0;
  const kindOf = (extra) => () => stubKind(null, {
    wordPlaces: () => null, decide: () => { decided += 1; return { allowed: true, rule: 'git status' }; }, ...extra,
  });
  const ask = (logged, extra = {}) => answerTest(request('line', 'command', 'tool', 'git status', logged), { env, targetOf: targetsOf([target]), kindOf: kindOf(extra) });
  assert.equal(ask(loggedOf('allowed', 'allow[0]', null)).why, 'old');
  assert.equal(decided, 0);
  assert.equal(ask(loggedOf('allowed', 'allow[0]', v)).why, 'kind');
  assert.equal(decided, 1);
  assert.equal(ask(loggedOf('allowed', 'allow[0]', v), { decide: () => { throw new Error('x'); } }).why, 'differs');
  // A history that cannot be read: the index alone.
  const unreadable = answerTest(request('line', 'command', 'tool', 'git status', loggedOf('allowed', 'allow[0]', v)), {
    env: { get KSPROXY_STATE_DIR() { throw new Error('no'); } }, targetOf: targetsOf([target]), kindOf: kindOf({}),
  });
  assert.deepEqual([unreadable.rule, unreadable.ts], [null, null]);
});

test('line: the reviewer — an approved line agrees with a refusal that goes to the reviewer; a refusal of it with ruleAt none', () => {
  const { env } = stateFolder();
  const target = {
    kind: 'ssh', name: 'rev', allow: ['uptime'], review: true, host: 'h.example.com', state: 'up',
  };
  const v = rulesId('ssh', target.allow, undefined);
  const line = (logged, input = 'whoami') => answerTest(request('line', 'ssh', 'rev', input, logged), { env, targetOf: targetsOf([target]) });
  const approved = line(loggedOf('allowed', 'review', v));
  assert.deepEqual([approved.verdict, approved.by, approved.why, approved.marks, approved.reason], ['allowed', 'review', null, [], null]);
  const refusedByReviewer = line(loggedOf('refused', 'none', v));
  assert.deepEqual([refusedByReviewer.verdict, refusedByReviewer.why, refusedByReviewer.reason], ['refused', null, null]);
  assert.equal(line(loggedOf('refused', 'review', v)).why, 'differs');
  assert.equal(line(loggedOf('allowed', 'review', v), 'uptime').why, 'differs');
  // A refused line that agrees, with the note of reviewRoute: a word too long for the reviewer.
  const noted = line(loggedOf('refused', 'none', v), 'a'.repeat(201));
  assert.equal(noted.why, null);
  assert.match(noted.reason, /It was not sent to the reviewer: a word is longer than 200 characters\.$/);
  const checked = line(loggedOf('refused', 'check', v), 'who"ami');
  assert.deepEqual([checked.why, checked.verdict], [null, 'refused']);
  const plain = answerTest(request('line', 'ssh', 'rev', 'a"b', loggedOf('refused', 'check', v)), { env, targetOf: targetsOf([{ ...target, review: false }]) });
  assert.equal(plain.why, null);
});

test('line: a kube and an http line agree; a clipped kube or http line does not decide', () => {
  const { dir, env } = stateFolder();
  const k = lab();
  const h = api();
  recordRules(dir, { kubernetes: [k], http: [h] }, { version: '0.19.1', now: NOW });
  const targetOf = targetsOf([k, h]);
  const kv = rulesId('kubernetes', k.allow, k.block);
  const hv = rulesId('http', h.allow, h.block);
  const kube = answerTest(request('line', 'kubernetes', 'lab', ['logs', 'p1'], loggedOf('allowed', 'allow[1]', kv)), { env, targetOf });
  assert.deepEqual([kube.why, kube.text, kube.rule], [null, 'logs p1', 'logs *']);
  const http = answerTest(request('line', 'http', 'api', { method: 'GET', path: '/users/7', body: false }, loggedOf('allowed', 'allow[0]', hv)), { env, targetOf });
  assert.deepEqual([http.why, http.text, http.rule], [null, 'GET /users/7', 'GET /users/*']);
  const body = answerTest(request('line', 'http', 'api', { method: 'POST', path: '/items', body: true }, loggedOf('allowed', 'allow[1]', hv)), { env, targetOf });
  assert.deepEqual([body.why, body.rule], ['clipped', 'POST /items +body']);
  assert.equal(answerTest(request('line', 'kubernetes', 'lab', null, loggedOf('refused', 'none', kv)), { env, targetOf }).why, 'clipped');
});

// The values of the connection of each fixture: none of them may be in an answer.
const MARKERS = ['mkhost-zq', '47213', 'mkuser-zq', 'mkdb-zq', 'mkurl-zq', 'mktun-zq', 'mkjump-zq', 'mkopt-zq', 'mkcwd-zq', 'mkenv-zq', 'mkprog-zq', 'mksock-zq', 'mkpath-zq', 'mkkube-zq'];

test('no field of a connection in any answer: every kind, every mode, refusals whose reason names one', () => {
  const { env } = stateFolder();
  const cwd = path.join(tempDir('ks-rt-repo-'), 'mkcwd-zq');
  fs.mkdirSync(cwd);
  const conn = {
    host: 'mkhost-zq.example', port: 47213, user: 'mkuser-zq', database: 'mkdb-zq', url: 'https://mkurl-zq.example/mcp', tunnel: { host: 'mktun-zq', localPort: 47213 }, jumps: ['mkjump-zq'], options: ['-o', 'mkopt-zq'], env: { A: 'mkenv-zq' },
  };
  const targets = [
    {
      kind: 'ssh', name: 'web1', allow: ['uptime', 'cat *'], block: ['cat /etc/shadow'], ...conn, socket: '/tmp/mksock-zq', init: ['mkprog-zq'], state: 'up',
    },
    {
      kind: 'local', name: 'infra', allow: ['ls ...', 'cat *'], paths: ['mkpath-zq'], cwd, protected: ['/tmp/mkpath-zq/secret'], path: '/opt/mkprog-zq:/usr/bin', ...conn, state: 'up',
    },
    {
      kind: 'kubernetes', name: 'lab', allow: ['get pods', 'apply -f *'], kubeconfig: '/tmp/mkkube-zq.yaml', fileRoots: [cwd], ...conn, state: 'up',
    },
    {
      kind: 'http', name: 'api', allow: ['GET /users/*'], baseUrl: 'https://mkurl-zq.example/v1', ...conn, auth: 'none', state: 'up',
    },
    {
      kind: 'command', name: 'tool', allow: ['status'], program: '/usr/bin/mkprog-zq', args: ['mkopt-zq'], cwd, ...conn, state: 'up',
    },
    {
      kind: 'postgres', name: 'db', allow: ['select \\* from items'], ...conn, state: 'up',
    },
    {
      kind: 'mysql', name: 'my', allow: ['select \\* from items'], ...conn, state: 'up',
    },
    {
      kind: 'sqlite', name: 'lite', allow: ['select \\* from items'], file: path.join(cwd, 'mkdb-zq.db'), program: '/usr/bin/mkprog-zq', protected: [], ...conn, state: 'up',
    },
    {
      kind: 'redis', name: 'cache', allow: ['get *'], ...conn, state: 'up',
    },
  ];
  const targetOf = targetsOf(targets);
  const inputs = {
    ssh: ['uptime', 'cat mkhost-zq', 'cat /etc/shadow', 'rm -rf /', 'ls; id'],
    local: ['ls', 'cat /etc/passwd', 'cat ../x', 'cat other/x', 'rm x'],
    kubernetes: [['get', 'pods'], ['apply', '-f', '/etc/x.yaml'], ['delete', 'pod']],
    http: [{ method: 'GET', path: '/users/1' }, { method: 'DELETE', path: '/x' }],
    command: ['status', '--mkopt-zq', 'push'],
    postgres: ['select * from items', 'drop table x'],
    mysql: ['select * from items', 'drop table x'],
    sqlite: ['select * from items', '.shell id'],
    redis: ['get k', 'flushall'],
  };
  const answers = [];
  for (const target of targets) {
    for (const input of inputs[target.kind]) answers.push(answerTest(request('try', target.kind, target.name, input), { env, targetOf }));
    if (SAMPLERS[target.kind] !== undefined) answers.push(answerTest(request('examples', target.kind, target.name), { env, targetOf }));
    answers.push(answerTest(request('line', target.kind, target.name, inputs[target.kind][0], loggedOf('allowed', 'allow[0]', rulesId(target.kind, target.allow, target.block))), { env, targetOf }));
  }
  const json = JSON.stringify(answers);
  // A value of the input itself may come back in text; take those out before the check.
  const shown = json.replaceAll('cat mkhost-zq', '').replaceAll('--mkopt-zq', '');
  for (const marker of MARKERS) assert.ok(!shown.includes(marker), `${marker} in ${json}`);
  assert.ok(json.includes(HIDDEN_REASON), 'a reason that named a value was hidden');
  for (const answer of answers) {
    const keys = Object.keys(answer);
    assert.ok(['ok,verdict,ruleAt,rule,by,reason,marks,why,text,ts', 'ok,examples'].includes(keys.join(',')), keys.join(','));
  }
});
