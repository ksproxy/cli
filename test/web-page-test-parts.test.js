import test from 'node:test';
import assert from 'node:assert/strict';
import {
  DEBOUNCE_MS, MAX_INPUT, TEST_RETRY_MS, answerOf, bodyOf, examplesOf, fieldOf, inputOf, tagOf, textOfInput, whyText,
} from '../src/web/page/test-parts.js';
import { WORDS } from '../src/web/page/words.js';

// What goes to POST /api/test and how an answer is read (src/web/page/test-parts.js).

test('the numbers: 1,000 characters, 80 ms before a typed text is sent, 1 s before the one new try', () => {
  assert.deepEqual([MAX_INPUT, DEBOUNCE_MS, TEST_RETRY_MS], [1000, 80, 1000]);
});

test('the label of the field: Query for a statement, Request for http, Command for the rest', () => {
  for (const kind of ['pg', 'my', 'sqlt', 'cass']) assert.equal(fieldOf(kind), WORDS.inputs.query);
  assert.equal(fieldOf('http'), WORDS.inputs.request);
  for (const kind of ['ssh', 'kube', 'loc', 'cmd', 'rds', 'mcp', 'es']) assert.equal(fieldOf(kind), WORDS.inputs.command);
});

test('the input of a try: a list of words for kube, the object METHOD /path [+body] for http, the text for the others', () => {
  assert.deepEqual(inputOf('kube', 'get  pods -n  web '), ['get', 'pods', '-n', 'web']);
  assert.deepEqual(inputOf('kube', ' '), []);
  assert.deepEqual(inputOf('http', 'GET /v1/items'), { method: 'GET', path: '/v1/items' });
  assert.deepEqual(inputOf('http', '  POST   /v1/items  +body '), { method: 'POST', path: '/v1/items', body: {} });
  assert.deepEqual(inputOf('http', 'GET /a +other'), { method: 'GET', path: '/a' });
  assert.deepEqual(inputOf('http', 'GET'), { method: 'GET', path: '' });
  assert.deepEqual(inputOf('http', ''), { method: '', path: '' });
  for (const kind of ['ssh', 'pg', 'loc', 'cmd', 'my', 'sqlt', 'rds']) assert.equal(inputOf(kind, 'ls  -l'), 'ls  -l');
});

test('the text of the field of an input of an example is the inverse of the input of a try', () => {
  assert.equal(textOfInput('uptime'), 'uptime');
  assert.equal(textOfInput(['get', 'pods']), 'get pods');
  assert.equal(textOfInput({ method: 'GET', path: '/a' }), 'GET /a');
  assert.equal(textOfInput({ method: 'POST', path: '/a', body: {} }), 'POST /a +body');
  assert.equal(textOfInput({ method: 5, path: '/a' }), '/a');
  assert.equal(textOfInput({}), '');
  assert.equal(textOfInput(null), '');
  assert.equal(textOfInput(7), '');
  for (const text of ['GET /a', 'POST /a +body']) assert.equal(textOfInput(inputOf('http', text)), text);
  assert.equal(textOfInput(inputOf('kube', 'get pods')), 'get pods');
});

test('the body of each mode has exactly the fields that the route takes', () => {
  const given = { project: 'billing', kind: 'ssh', name: 'web1', text: 'uptime', at: '1:2:3', extra: 'no' };
  assert.deepEqual(bodyOf('try', given), { mode: 'try', project: 'billing', kind: 'ssh', name: 'web1', input: 'uptime' });
  assert.deepEqual(bodyOf('try', { ...given, kind: 'kube', text: 'get pods' }), { mode: 'try', project: 'billing', kind: 'kube', name: 'web1', input: ['get', 'pods'] });
  assert.deepEqual(bodyOf('try', { ...given, kind: 'http', text: 'GET /x' }), { mode: 'try', project: 'billing', kind: 'http', name: 'web1', input: { method: 'GET', path: '/x' } });
  assert.deepEqual(bodyOf('examples', given), { mode: 'examples', project: 'billing', kind: 'ssh', name: 'web1' });
  assert.deepEqual(bodyOf('line', given), { mode: 'line', project: 'billing', at: '1:2:3' });
});

test('an answer is read field by field, each only when it has its type; marks that are none are null; anything else is no answer', () => {
  const full = {
    ok: true, verdict: 'refused', ruleAt: 'block[0]', rule: 'rm *', by: 'block', reason: 'no', marks: [{ from: 0, to: 2, role: 'block' }], why: null, text: 'rm x', ts: '2026-12-15T14:02:00.000Z', host: 'x',
  };
  assert.deepEqual(answerOf(full), {
    verdict: 'refused', ruleAt: 'block[0]', rule: 'rm *', reason: 'no', marks: [{ from: 0, to: 2, role: 'block' }], why: null, text: 'rm x', ts: '2026-12-15T14:02:00.000Z',
  });
  assert.deepEqual(answerOf({ ok: true, verdict: 'allowed' }), {
    verdict: 'allowed', ruleAt: null, rule: null, reason: null, marks: null, why: null, text: null, ts: null,
  });
  assert.equal(answerOf({ ok: true, verdict: 'reviewer', marks: [], why: 'kind', ruleAt: 5, rule: {}, reason: [], text: 7, ts: 1 }).marks, null);
  assert.deepEqual(answerOf({ ok: true, verdict: 'reviewer', marks: 'x', why: 'kind', ruleAt: 5, rule: {}, reason: [], text: 7, ts: 1 }), {
    verdict: 'reviewer', ruleAt: null, rule: null, reason: null, marks: null, why: 'kind', text: null, ts: null,
  });
  for (const bad of [null, undefined, 5, 'x', [], {}, { ok: false, verdict: 'allowed' }, { ok: true }, { ok: true, verdict: 'maybe' }, { verdict: 'allowed' }]) assert.equal(answerOf(bad), null);
});

test('the examples of an answer are texts of the field, a list for each group; nothing else is an answer', () => {
  const json = {
    ok: true,
    examples: {
      allowed: [{ input: 'uptime', ruleAt: 'allow[0]', rule: 'uptime' }, { input: ['get', 'pods'] }, { input: { method: 'GET', path: '/a' } }, { input: '' }, null, {}],
      refused: [{ input: 'rm x' }],
    },
  };
  assert.deepEqual(examplesOf(json), { allowed: ['uptime', 'get pods', 'GET /a'], refused: ['rm x'] });
  assert.deepEqual(examplesOf({ ok: true, examples: { allowed: 'x' } }), { allowed: [], refused: [] });
  for (const bad of [null, undefined, 4, {}, { ok: false }, { ok: true }, { ok: true, examples: null }, { ok: true, examples: 'x' }]) assert.equal(examplesOf(bad), null);
});

test('the tag of the place that decided: the place as it is, and words for no rule, a check and the reviewer', () => {
  assert.equal(tagOf(null), null);
  assert.equal(tagOf('allow[3]'), 'allow[3]');
  assert.equal(tagOf('block[0]'), 'block[0]');
  for (const place of ['any', 'programs', 'reader']) assert.equal(tagOf(place), place);
  assert.equal(tagOf('none'), WORDS.tags.none);
  assert.equal(tagOf('check'), WORDS.tags.check);
  assert.equal(tagOf('check allow[1]'), WORDS.tags.check);
  assert.equal(tagOf('review'), WORDS.tags.review);
  assert.equal(tagOf('checkers'), 'checkers');
});

test('the short reason that there are no marks: fixed words, the name of the target only for a target that is not open; none for no reason or an old line', () => {
  assert.equal(whyText('kind', 'web1'), 'Kind has no marks');
  assert.equal(whyText('differs', 'web1'), 'Not highlighted: the result differs now');
  assert.equal(whyText('clipped', 'web1'), 'Not highlighted: only part is logged');
  assert.equal(whyText('closed', 'web1'), 'Not highlighted: web1 is not open in this session');
  for (const none of ['old', null, 'else']) assert.equal(whyText(none, 'web1'), null);
});

test('the kinds that can be tested are those that the server can: a tool that takes no object, and http', async () => {
  const { KINDS } = await import('../src/kinds/index.js');
  const { TESTABLE_KINDS, testable } = await import('../src/web/page/test-parts.js');
  const byServer = KINDS.filter((kind) => kind.tool.detailShape !== 'object' || kind.label === 'http').map((kind) => kind.label);
  assert.deepEqual([...TESTABLE_KINDS].sort(), byServer.sort());
  for (const label of ['es', 'mq', 'mgo', 'mcp', 'fwd', '--', 'nothing']) assert.equal(testable(label), false, label);
  for (const label of ['ssh', 'loc', 'cmd', 'kube', 'http', 'pg', 'my', 'sqlt', 'rds', 'kfk', 'cass']) assert.equal(testable(label), true, label);
});

test('an http line with a query goes back to the query field: the path has no ?', () => {
  assert.deepEqual(inputOf('http', 'GET /x/a?a=1'), { method: 'GET', path: '/x/a', query: { a: '1' } });
  assert.deepEqual(inputOf('http', 'POST /x?a=1&b=two%20words&a=3 +body'), { method: 'POST', path: '/x', query: { a: '3', b: 'two words' }, body: {} });
  assert.deepEqual(inputOf('http', 'GET /x?'), { method: 'GET', path: '/x', query: {} });
  assert.deepEqual(inputOf('http', 'GET /x'), { method: 'GET', path: '/x' });
});
