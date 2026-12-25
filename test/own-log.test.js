// The log, the rules history and the review of a target of an own kind (src/kinds/own.js). A line keeps the label and
// the command of its kind with no inventory at all, since the file can have lost the kind.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { ruleShown } from '../src/log/audit.js';
import { KINDS } from '../src/kinds/index.js';
import { keepKinds, ownKind } from '../src/kinds/own.js';
import { lineSubjects, selectionOf } from '../src/log/log-read.js';
import { askReview, startReviewServer } from '../src/rules/review.js';
import { recordRules, ruleTextAt, rulesHistoryPath } from '../src/rules/rules-history.js';
import { rulesId } from '../src/rules/rules-id.js';
import { logLine } from './log-line.js';
import { tempDir } from './temp.js';

const TS = '2026-11-21T02:05:07.000Z';
const line = (more, options = {}) => logLine({
  ts: TS, target: 't', decision: 'allowed', exitCode: 0, ...more,
}, options).slice(10);
const call = (more) => line({ event: 'call', command: 'orders list', ...more });

test('a call of an own kind shows its label and its command', () => {
  assert.equal(call({ tool: 'shop_exec', kind: 'shop' }), 'shop  t           ok                orders list');
  assert.equal(call({ tool: 'warehouse_exec', kind: 'wh' }), 'wh    t           ok                orders list');
  assert.equal(
    call({ tool: 'shop_exec', kind: 'shop', decision: 'refused', short: 'not on allowlist' }),
    'shop  t           DENIED            orders list  [not on allowlist]',
  );
  assert.equal(line({ event: 'call_start', tool: 'shop_exec', kind: 'shop', command: 'orders list' }), 'shop  t           STARTED           orders list');
});

test('the tool of an own kind decides before the label: such a line is not read as a call of another kind', () => {
  // httpie_exec with the label http is no http call, whose detail is its request.
  assert.equal(call({ tool: 'httpie_exec', kind: 'http' }), 'http  t           ok                orders list');
  assert.equal(call({ tool: 'kubectl_exec', kind: 'kube' }), 'kube  t           ok                orders list');
});

test('a label of an own call that has not the shape of a label shows as --', () => {
  for (const kind of [undefined, 'shops', 'Shop', 'a b', 7]) {
    assert.equal(call({ tool: 'shop_exec', kind }), '--    t           ok                orders list', String(kind));
  }
});

test('a line of an own call never shows a label of ksproxy: it shows the first signs of its own name', () => {
  for (const kind of ['ssh', 'loc', 'fwd']) assert.equal(call({ tool: 'shop_exec', kind }), 'shop  t           ok                orders list', kind);
  assert.equal(call({ tool: 'warehouse_exec', kind: 'ssh' }), 'ware  t           ok                orders list');
});

test('a line with no tool shows its label when it has the shape of one, else --', () => {
  // Without verbose the line of a target ends after UP.
  const up = (kind) => line({ event: 'target_up', kind, message: 'm' }, { verbose: true });
  assert.equal(up('shop'), 'shop  t           UP                m');
  assert.equal(up('wh'), 'wh    t           UP                m');
  assert.equal(up('bogus'), '--    t           UP                m');
  assert.equal(up('Shop'), '--    t           UP                m');
});

test('the text of the rule of an own call is asked for under the name of its kind', () => {
  const asked = [];
  const shown = ruleShown(
    {
      tool: 'shop_exec', kind: 'sh', target: 't', rulesVersion: 'v', ruleAt: 'allow[0]',
    },
    (...args) => {
      asked.push(args);
      return 'orders list';
    },
  );
  assert.equal(shown, 'allow[0] orders list');
  assert.deepEqual(asked, [['shop', 't', 'v', 'allow[0]']]);
});

const session = (more) => ({ selected: [{ kind: 'ssh', name: 'web1' }, { kind: 'shop', name: 'shop-eu' }], targets: [], ...more });

test('the selection of a session knows the own kinds that the session names', () => {
  const named = session({ kinds: [{ name: 'shop', label: 'shop' }] });
  assert.deepEqual(selectionOf(named), named.selected);
  assert.deepEqual(lineSubjects(named), [{ skipped: named.selected[0] }, { skipped: named.selected[1] }]);
  assert.equal(selectionOf(session()), null);
  assert.equal(selectionOf(session({ kinds: 'shop' })), null);
});

const allow = ['orders list'];
const stateFolder = () => {
  const dir = tempDir('ks-own-');
  fs.mkdirSync(path.join(dir, 'logs'), { mode: 0o700 });
  return dir;
};

test('the history records the rules of the own targets of an inventory, and a reader finds their text', () => {
  const dir = stateFolder();
  const inventory = Object.fromEntries(KINDS.map((kind) => [kind.key, []]));
  inventory.shop = [{ name: 'shop-eu', allow }];
  keepKinds(inventory, [ownKind({ name: 'shop', program: 'shopctl' })]);
  assert.equal(recordRules(dir, inventory, { version: '0.28.0' }), 1);
  const v = rulesId('shop', allow, []);
  assert.equal(ruleTextAt(dir, 'shop', 'shop-eu', v, 'allow[0]'), 'orders list');
});

test('a compaction keeps the records of an own kind, with no inventory to say that it is one', () => {
  const dir = stateFolder();
  const record = (kind, name, one) => JSON.stringify({
    ts: TS, kind, name, v: rulesId(kind, [one], []), allow: [one], block: [], version: '0.28.0',
  });
  fs.writeFileSync(rulesHistoryPath(dir), `${record('shop', 'shop-eu', 'orders list')}\n${record('Shop', 'x', 'y')}\n`);
  recordRules(dir, Object.fromEntries(KINDS.map((kind) => [kind.key, []])), { version: '0.28.0', limit: 1 });
  const written = fs.readFileSync(rulesHistoryPath(dir), 'utf8').trim().split('\n').map((one) => JSON.parse(one));
  assert.deepEqual(written.map((one) => one.kind), ['shop']);
});

const reviewer = { name: 'r', baseUrl: 'https://api.example.com/v1/', model: 'm', keyEnv: null, timeoutSeconds: 1, maxCalls: 3 };
const review = { reviewer: 'r', policy: 'read only', accept: ['sure'] };
const approve = async () => new Response(JSON.stringify({ choices: [{ message: { content: '{"verdict":"allow","certainty":"sure","reason":"fine"}' } }] }));

test('the review server takes a target of an own kind when it gets the list that holds it', async () => {
  const dir = fs.realpathSync(tempDir('ks-own-'));
  const subject = { kind: 'shop', name: 'shop-eu', argv: ['orders', 'list'] };
  const targets = new Map([['shop:shop-eu', { reviewer, key: null, review }]]);
  const ask = async (name, options) => {
    const socket = path.join(dir, name);
    const server = await startReviewServer({ socket, targets, fetchImpl: approve, ...options });
    try {
      return await askReview(socket, subject);
    } finally {
      await server.close();
    }
  };
  assert.deepEqual(await ask('a', {}), { allowed: false, short: 'review not available' });
  assert.deepEqual(await ask('b', { kinds: [...KINDS, ownKind({ name: 'shop', program: 'shopctl' })] }), { allowed: true, certainty: 'sure', reason: 'fine' });
});
