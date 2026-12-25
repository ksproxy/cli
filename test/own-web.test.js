// The rule test and the web page of ksproxy start --view with the targets of an own kind (src/kinds/own.js). A file with
// "kinds" that the page cannot validate still shows its targets, and a session shows its own targets whatever the file says.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { KINDS, kindByKey } from '../src/kinds/index.js';
import { ownKind } from '../src/kinds/own.js';
import { auditLogPath, inventoryPath, sessionDir, withProject } from '../src/inventory/paths.js';
import { answerTest, readTestMessage } from '../src/rules/rule-tester.js';
import { readProjects, sessionTargets, writtenOf } from '../src/web/data.js';
import { fieldsOf, jsonOf, rulesOf } from '../src/web/fields.js';
import { kindOf } from '../src/web/page/icons.js';
import { testable } from '../src/web/page/test-parts.js';
import { itemsOf, secretsLineOf, targetLines } from '../src/web/project-lines.js';
import { makeState } from '../src/web/state.js';
import { newTally } from '../src/web/tally.js';
import { messageOf } from '../src/web/tester-route.js';
import { draw, modelOf } from './page-model.js';
import { call, logOf, oneProject } from './page-world.js';
import { nodesWhere } from './page-dom.js';
import { targetLine, projectLine, projectsLine } from '../src/web/lines.js';
import { waitFor } from './start-helpers.js';
import { tempDir } from './temp.js';

const shop = ownKind({ name: 'shop', program: 'shopctl' });
const kinds = [...KINDS, shop];
const kindOfKey = (key) => kindByKey(key, kinds);
const target = shop.validate({
  name: 'shop-eu', allow: ['orders list', 'orders show *'], env: { SHOP_TOKEN: { fromEnv: 'SHOP_TOKEN_EU' } }, description: 'eu',
}, 'shop "shop-eu"', { reviewers: {}, seenPorts: new Set() });

const message = (more) => ({
  test: {
    id: 1, mode: 'try', project: 'default', kind: 'shop', name: 'shop-eu', input: 'orders list', logged: null, ...more,
  },
});
const env = {};
const targetOf = () => ({ state: 'open', target });

test('a test of a target of an own kind is read, and decided with the kind that start gives', () => {
  assert.equal(readTestMessage(message()).kind, 'shop');
  assert.equal(readTestMessage(message({ kind: 'targets' })), null);
  const answer = answerTest(readTestMessage(message()), { env, targetOf, kindOf: kindOfKey });
  assert.deepEqual([answer.ok, answer.verdict, answer.rule], [true, 'allowed', 'orders list']);
  const refused = answerTest(readTestMessage(message({ input: 'rm -rf' })), { env, targetOf, kindOf: kindOfKey });
  assert.equal(refused.verdict, 'refused');
  const examples = answerTest(readTestMessage(message({ mode: 'examples', input: null })), { env, targetOf, kindOf: kindOfKey });
  assert.equal(examples.ok, true);
  assert.deepEqual(examples.examples.allowed.map((one) => one.input), ['orders list', 'orders show x']);
});

test('without the kind of an own name the test says that there is no such target', () => {
  assert.deepEqual(answerTest(readTestMessage(message()), { env, targetOf }), { ok: false, code: 'unknown_target', error: 'no such target in this start' });
});

test('the fields, the rules and the JSON of an own target are those of a command target: the variables, not the program', () => {
  const item = {
    kind: 'shop', label: 'shop', base: 'command', name: 'shop-eu', target, raw: null,
  };
  assert.deepEqual(fieldsOf(item), [{ name: 'env.SHOP_TOKEN', value: 'SHOP_TOKEN_EU' }, { name: 'description', value: 'eu' }]);
  assert.deepEqual(rulesOf(item).allow, ['orders list', 'orders show *']);
  const json = jsonOf(item);
  assert.equal(json.program, '[hidden]');
});

// A folder with an inventory of one project, a session that runs in this process and lines of the log. With broken, the
// file is one that the page cannot validate.
function world({ broken = false } = {}) {
  const root = fs.realpathSync(tempDir('ks-ow-'));
  const vars = { KSPROXY_CONFIG_DIR: path.join(root, 'config'), KSPROXY_STATE_DIR: path.join(root, 'state') };
  const own = withProject(vars, null);
  const file = inventoryPath(own);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, JSON.stringify({
    kinds: { shop: { program: 'shopctl' } },
    targets: { shop: [{ name: 'shop-eu', allow: ['orders list'], env: { T: { fromEnv: 'T_EU' } } }], ssh: [{ name: 'web1', allow: ['uptime'], ...(broken ? {} : { host: 'web1.example.com' }) }] },
  }));
  return { vars, own };
}

const record = (kind, name, more = {}) => ({
  kind, name, description: '', allow: ['orders list'], state: 'up', ...more,
});
function writeSessionFile(own, session) {
  const dir = sessionDir(own);
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, 'session.json'), JSON.stringify({ pid: process.pid, startedAt: 'now', ...session }));
}

test('a file with own kinds that the page cannot validate still shows their targets, with label and base', () => {
  const { vars } = world({ broken: true });
  const [project] = readProjects(vars).projects;
  assert.notEqual(project.error, null);
  const items = project.targets.map((t) => [t.kind, t.label, t.base, t.name]);
  assert.deepEqual(items, [['ssh', undefined, undefined, 'web1'], ['shop', 'shop', 'command', 'shop-eu']]);
  const [, own] = project.targets;
  assert.deepEqual(fieldsOf(own).map((row) => row.name), ['env']);
});

test('a valid file with own kinds shows their targets with label, base and fields', () => {
  const { vars } = world();
  const [project] = readProjects(vars).projects;
  assert.equal(project.error, null);
  const own = project.targets.find((t) => t.kind === 'shop');
  assert.deepEqual([own.label, own.base, own.name, own.target.kind], ['shop', 'command', 'shop-eu', 'shop']);
  assert.deepEqual(fieldsOf(own), [{ name: 'env.T', value: 'T_EU' }]);
  assert.equal(jsonOf(own, writtenOf(own)).env.T.fromEnv, 'T_EU');
});

test('a session shows its own targets with the label of the session', () => {
  const { vars, own } = world();
  writeSessionFile(own, {
    kinds: [{ name: 'shop', label: 'sh' }],
    selected: [{ kind: 'shop', name: 'shop-eu' }, { kind: 'shop', name: 'shop-us' }],
    targets: [record('shop', 'shop-eu'), record('nope', 'x')],
  });
  assert.deepEqual(sessionTargets(vars, { name: null, targets: [] }).map((t) => [t.kind, t.label, t.base, t.name, t.state]),
    [['shop', 'sh', 'command', 'shop-eu', 'up'], ['shop', 'sh', 'command', 'shop-us', 'skipped']]);
});

const watched = (project, live = new Map()) => ({
  name: null, project, items: itemsOf(project), live, tally: newTally(), forwards: [], view: { pid: process.pid, targets: [...live.values()], word: 'running here' },
});

test('the target lines of own targets say their label and the kind that the page treats them as', () => {
  const item = {
    kind: 'shop', label: 'shop', base: 'command', name: 'shop-eu', target, raw: null,
  };
  const gone = {
    kind: 'shop', label: 'sh', base: 'command', name: 'old', state: 'up', otherRules: true,
  };
  const project = { targets: [item], error: null };
  const lines = targetLines(watched(project, new Map([['sh:old', gone]])));
  assert.deepEqual(lines.map((line) => [line.kind, line.like, line.name]), [['shop', 'cmd', 'shop-eu'], ['sh', 'cmd', 'old']]);
  const secrets = secretsLineOf({ ...watched(project), session: null }, false, undefined);
  assert.deepEqual(secrets.items.map((one) => [one.name, one.usedBy[0].kind]), [['SHOP_TOKEN_EU', 'shop']]);
});

test('the page of start reads own targets from the file and the log, and finds their kind for a rule test', async () => {
  const { vars, own } = world();
  writeSessionFile(own, { kinds: [{ name: 'shop', label: 'shop' }], targets: [record('shop', 'shop-eu')] });
  fs.mkdirSync(path.dirname(auditLogPath(own)), { recursive: true });
  const at = new Date().toISOString();
  fs.writeFileSync(auditLogPath(own), `${JSON.stringify({ ts: at, event: 'call', tool: 'shop_exec', kind: 'shop', target: 'shop-eu', command: 'orders list', decision: 'allowed' })}\n`);
  const state = makeState(vars);
  state.open(() => {});
  try {
    await waitFor(() => state.picture().some((line) => line.t === 'target' && line.kind === 'shop'), 5000, 'the target line');
    const line = state.picture().find((one) => one.t === 'target' && one.kind === 'shop');
    assert.deepEqual([line.name, line.like], ['shop-eu', 'cmd']);
    const place = state.picture().find((one) => one.t === 'log').at;
    assert.deepEqual(state.testLine('default', place), {
      kind: 'shop', name: 'shop-eu', input: 'orders list', logged: { decision: 'allowed', ruleAt: null, rulesVersion: null },
    });
    const body = { mode: 'try', project: 'default', kind: 'shop', name: 'shop-eu', input: 'orders list' };
    assert.equal(messageOf(body, state).message.kind, 'shop');
    // A target that only the session has is found too.
    writeSessionFile(own, { kinds: [{ name: 'shop', label: 'shop' }], targets: [record('shop', 'shop-eu'), record('shop', 'shop-us')] });
    await waitFor(() => messageOf({ ...body, name: 'shop-us' }, state).message?.kind === 'shop', 5000, 'the target of the session');
    assert.deepEqual(messageOf({ ...body, name: 'x' }, state), { code: 'bad_request' });
    assert.equal(state.kindOfLabel('shop', 'shop', 'shop-eu'), undefined);
    assert.deepEqual(messageOf({ ...body, project: 'nope' }, state), { code: 'unknown_target' });
  } finally {
    state.close();
  }
  assert.equal(state.kindOfLabel('default', 'shop', 'shop-eu'), undefined);
});

test('a label that the page has no icon for takes the icon of the kind that it is like', () => {
  assert.deepEqual(kindOf('shop', 'cmd'), { icon: kindOf('cmd').icon, name: 'shop' });
  assert.deepEqual(kindOf('shop'), { icon: 'k-other', name: 'shop' });
  assert.equal(kindOf('ssh', undefined).icon, 'k-ssh');
  assert.equal(testable('shop', 'cmd'), true);
  assert.equal(testable('shop'), false);
});

test('a row of the log of an own target has the icon of command, once its target line says what it is like', () => {
  const icons = (like) => {
    const lines = [
      ...oneProject().filter((line) => line.t !== 'log'),
      targetLine({
        project: 'billing', kind: 'shop', ...(like === undefined ? {} : { like }), name: 'shop-eu', description: 'eu', state: 'up', since: null, fields: [], rules: null, json: null,
      }),
      logOf('billing', call({ tool: 'shop_exec', kind: 'shop', target: 'shop-eu', command: 'orders list' }), '1:9:100', 1000),
    ];
    const doc = draw(modelOf(lines, '#/logs'));
    return nodesWhere(doc.body, (node) => (node.getAttribute('class') ?? '').split(' ').includes('i-k-cmd')).length;
  };
  assert.equal(icons('cmd'), icons(undefined) + 1);
});

test('the rules of an own target have a Test button only when the line says what it is like', () => {
  const buttons = (like) => {
    const lines = [
      ...oneProject().filter((line) => !['projects', 'project'].includes(line.t)),
      projectsLine({ names: ['billing'], problem: false }),
      projectLine({
        project: 'billing', word: 'running here', own: true, error: null, startedAt: null, calls: 0, lastCall: null, more: 0,
        targets: [{ kind: 'shop', name: 'shop-eu' }], forwards: [],
      }),
      targetLine({
        project: 'billing', kind: 'shop', ...(like === undefined ? {} : { like }), name: 'shop-eu', description: 'eu', state: 'up', since: null, fields: [], rules: { allow: ['orders list'], block: [] }, json: null,
      }),
    ];
    const doc = draw(modelOf(lines, '#/targets/billing/shop/shop-eu'));
    return nodesWhere(doc.body, (node) => node.getAttribute('data-act') === 'rule').length;
  };
  assert.equal(buttons('cmd'), 1);
  assert.equal(buttons(undefined), 0);
});
