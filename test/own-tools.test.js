// The agent's side of an own kind (src/kinds/own.js): the tool list, a call through ksproxy mcp and inside start,
// list_targets, AGENT.md and the server of every project. The inventory objects get their own kinds with keepKinds, as
// loadInventory gives them.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { agentMdText } from '../src/cli/agent-md.js';
import { allProjects, fixedTools } from '../src/inventory/all-projects.js';
import { KINDS } from '../src/kinds/index.js';
import { keepKinds, ownKind } from '../src/kinds/own.js';
import { listedTools } from '../src/server/mcp.js';
import { withProject } from '../src/inventory/paths.js';
import { writeSession } from '../src/server/session.js';
import {
  answerCall, callTool, listedTargets, reviewRoute, targetState, toolDefinitions,
} from '../src/server/tools.js';
import { tempDir } from './temp.js';

const TEXT = 'Read the orders of the shop.';
const shop = (more = {}) => ownKind({ name: 'shop', program: '/bin/echo', ...more });
const inventoryOf = (kind, targets) => {
  const inventory = Object.fromEntries(KINDS.map(({ key }) => [key, []]));
  inventory.shop = targets;
  keepKinds(inventory, [kind]);
  return inventory;
};
const names = (tools) => tools.map(({ name }) => name);
const descriptionOf = (tools, name) => tools.find((tool) => tool.name === name).description;

test('the tool of an own kind is listed when the inventory has a target of it, with the owner\'s text', () => {
  const tools = toolDefinitions(inventoryOf(shop({ description: TEXT }), [{ name: 'shop-eu' }]));
  assert.equal(descriptionOf(tools, 'shop_exec'), TEXT);
  assert.equal(names(tools).at(-1), 'shop_exec');
  assert.ok(!names(toolDefinitions(inventoryOf(shop(), []))).includes('shop_exec'));
});

test('a caller of expose gets the tool of an own kind only for a target that it may see', () => {
  const inventory = inventoryOf(shop(), [{ name: 'shop-eu' }]);
  assert.deepEqual(names(toolDefinitions(inventory, [], (kind, name) => kind === 'shop' && name === 'shop-eu')), ['list_targets', 'shop_exec']);
  assert.deepEqual(names(toolDefinitions(inventory, [], () => false)), ['list_targets']);
});

// A state folder, a configuration folder and, unless none, a session that runs in this process.
function world({ session, inventory } = {}) {
  const base = fs.realpathSync(tempDir('ks-ot-'));
  const env = {
    PATH: process.env.PATH, HOME: base, [['KSPROXY', 'STATE', 'DIR'].join('_')]: path.join(base, 'st'), [['KSPROXY', 'CONFIG', 'DIR'].join('_')]: path.join(base, 'cfg'),
  };
  fs.mkdirSync(path.join(base, 'st', 'logs'), { recursive: true, mode: 0o700 });
  fs.mkdirSync(path.join(base, 'cfg'), { recursive: true, mode: 0o700 });
  if (inventory !== undefined) fs.writeFileSync(path.join(base, 'cfg', 'inventory.json'), inventory);
  if (session !== undefined) writeSession(path.join(base, 'st', 'session'), { pid: process.pid, startedAt: 'now', ...session });
  const log = () => fs.readFileSync(path.join(base, 'st', 'logs', 'audit.log'), 'utf8').trim().split('\n').map((line) => JSON.parse(line));
  return { base, env, log };
}

const record = (more = {}) => ({
  kind: 'shop', name: 'shop-eu', description: 'eu', allow: ['orders list'], program: '/bin/echo', args: [], env: [], state: 'up', ...more,
});
const sessionOfShop = (more = {}) => ({ kinds: [{ name: 'shop', label: 'shop', description: TEXT }], targets: [record()], ...more });
const call = (env, args = { target: 'shop-eu', command: 'orders list' }, options = {}) => callTool('shop_exec', args, env, options);

test('a file that cannot be read lists every tool, and the own kinds of the session that runs', () => {
  const broken = world({ inventory: '{', session: sessionOfShop() });
  const tools = listedTools(broken.env);
  assert.equal(descriptionOf(tools, 'shop_exec'), TEXT);
  assert.ok(names(tools).includes('ssh_exec'));
  assert.ok(!names(listedTools(world({ inventory: '{' }).env)).includes('shop_exec'));
});

test('a call of an own kind goes to the session that runs it, and is logged with its label', async () => {
  const w = world({ session: sessionOfShop() });
  assert.deepEqual(await call(w.env), { text: 'REFUSED (shop shop-eu): the session did not answer', isError: true });
  const [entry] = w.log();
  assert.deepEqual([entry.tool, entry.kind, entry.target, entry.command, entry.short], ['shop_exec', 'shop', 'shop-eu', 'orders list', 'session did not answer']);
  assert.deepEqual(await call(w.env, { target: 'x', command: 'a' }), { text: 'unknown shop target: "x"; targets that are open: shop-eu', isError: true });
  assert.deepEqual(await call(w.env, { target: 'shop-eu' }), { text: 'invalid arguments: command must be a string', isError: true });
  assert.deepEqual(await call(w.env, []), { text: 'invalid arguments: expected an object', isError: true });
});

test('a call of a target that is being connected again is refused', async () => {
  const w = world({ session: sessionOfShop({ targets: [record({ state: 'connecting' })] }) });
  assert.equal((await call(w.env)).text, 'REFUSED (shop shop-eu): this target is being connected again by the user; try again in a moment');
});

test('a session without the kind knows no tool of it, and no session says how to start one', async () => {
  const unknown = { text: 'unknown tool: shop_exec', isError: true };
  assert.deepEqual(await call(world({ session: { targets: [] } }).env), unknown);
  assert.deepEqual(await call(world({ session: sessionOfShop({ kinds: 'shop' }) }).env), unknown);
  const none = await call(world().env);
  assert.equal(none.isError, true);
  assert.match(none.text, /^no session is running;/);
});

test('a caller of expose that sees no target of an own kind gets an unknown tool, and the log says so', async () => {
  const w = world({ session: sessionOfShop() });
  for (const [args, short] of [[{ target: 'shop-eu', command: 'orders list' }, 'not exposed'], [{ target: 'x', command: 'a' }, 'unknown target']]) {
    assert.deepEqual(await call(w.env, args, { only: () => false }), { text: 'unknown tool: shop_exec', isError: true });
    assert.equal(w.log().at(-1).short, short);
  }
  assert.deepEqual(await call(w.env, null, { only: () => false }), { text: 'unknown tool: shop_exec', isError: true });
  assert.equal((await call(w.env, undefined, { only: (kind) => kind === 'shop' })).text, 'REFUSED (shop shop-eu): the session did not answer');
});

test('an own target has its recorded state while start answers, and its kinds come from the session', async () => {
  const w = world({ session: sessionOfShop() });
  const session = { ...sessionOfShop(), pid: process.pid };
  const [shown] = await listedTargets(session, w.env);
  assert.deepEqual([shown.kind, shown.name, shown.state], ['shop', 'shop-eu', 'down']);
  assert.equal(await targetState(record(), w.env, [...KINDS, shop()]), 'down');
  assert.equal(await targetState(record(), w.env), 'error');
});

// The target as start holds it: validated, opened and recorded, with a program that prints its words.
async function opened(more = {}) {
  const w = world();
  const kind = shop();
  const target = kind.validate({ name: 'shop-eu', allow: ['orders list'], ...more }, 'shop "shop-eu"', { reviewers: { r: {} }, seenPorts: new Set() });
  const found = await kind.open(target, { env: w.env, secrets: {}, signal: new AbortController().signal });
  const entry = { kind: 'shop', target, ...found.extras };
  const calls = new Map([['shop:shop-eu', {
    target: kind.record(entry, { env: w.env, reviewed: more.review !== undefined }), secrets: {}, opened: entry,
  }]]);
  const ask = (input, options = {}) => answerCall({
    kind: 'shop', name: 'shop-eu', input, timeoutSeconds: 30,
  }, {
    calls, env: w.env, session: { targets: [] }, signal: new AbortController().signal, review: async () => null, stderr: process.stderr, ...options,
  });
  return { ...w, ask, kinds: [...KINDS, kind] };
}

test('start runs and refuses a call of an own kind with the kinds that it holds', async () => {
  const w = await opened();
  assert.deepEqual(await w.ask('orders list', { kinds: w.kinds }), { text: 'exit code: 0\n--- stdout ---\norders list', isError: false });
  const refused = await w.ask('orders show 1', { kinds: w.kinds });
  assert.match(refused.text, /^REFUSED \(shop shop-eu\): not on the allowlist/);
  assert.equal(w.log().at(-1).kind, 'shop');
  assert.equal((await w.ask('orders list')).text, 'REFUSED: this target is not open in the session');
});

test('a reviewer is asked about a call of an own kind, under the name of the kind', async () => {
  const w = await opened({ review: { reviewer: 'r', policy: 'read only' } });
  const asked = [];
  const answer = await w.ask('orders show 1', {
    kinds: w.kinds,
    review: async (subject) => {
      asked.push(subject);
      return { allowed: true, certainty: 'sure', reason: 'fine' };
    },
  });
  assert.equal(answer.text, 'exit code: 0\n--- stdout ---\norders show 1');
  assert.deepEqual(asked, [{ kind: 'shop', name: 'shop-eu', argv: ['orders', 'show', '1'] }]);
  const decision = { allowed: false, unmatched: true, argv: ['a'] };
  assert.deepEqual(reviewRoute(shop(), decision, true), { argv: ['a'] });
  assert.deepEqual(reviewRoute('command', decision, true), { argv: ['a'] });
});

test('AGENT.md has the section, the tool line and the cut hint of an own kind', () => {
  const session = {
    kinds: [{ name: 'shop', label: 'shop', description: 'Orders.\nNo writes.' }], targets: [record()],
  };
  const text = agentMdText(session);
  assert.ok(text.includes('- `shop_exec { target, command, timeout_seconds? }` - Orders. No writes.\n'), text);
  assert.ok(text.includes('shop-eu'), text);
  assert.ok(text.includes('`shop_exec`: '), text);
  assert.ok(!text.includes('command_exec'), text);
});

test('the server of every project lists one tool for a name, with each text when two projects differ', () => {
  const projects = (...texts) => texts.map((text, i) => ({
    project: i === 0 ? null : `p${i}`, inventory: inventoryOf(shop(text === undefined ? {} : { description: text }), [{ name: 'shop-eu' }]),
  }));
  const one = fixedTools({ projects: projects(TEXT, TEXT), problem: null });
  assert.equal(names(one).filter((name) => name === 'shop_exec').length, 1);
  assert.equal(descriptionOf(one, 'shop_exec'), TEXT);
  const tool = one.find(({ name }) => name === 'shop_exec');
  assert.equal(tool.inputSchema.properties.target.description, 'Target as PROJECT/TARGET, as list_targets names it');
  assert.equal(descriptionOf(fixedTools({ projects: projects('A.', 'B.'), problem: null }), 'shop_exec'), 'default: A. p1: B.');
  // A file that cannot be read lists every tool, and the own kinds of the good files stay.
  const broken = [...projects(TEXT), { project: 'x', env: {}, inventory: null }];
  const listed = fixedTools({ projects: broken, problem: null });
  assert.equal(descriptionOf(listed, 'shop_exec'), TEXT);
  assert.ok(names(listed).includes('kubectl'));
});

test('the server of every project takes the own kinds of a session whose file cannot be read, and routes by the name', async () => {
  const w = world({ inventory: '{', session: sessionOfShop() });
  const all = allProjects(w.env);
  assert.equal(descriptionOf(all.tools(), 'shop_exec'), TEXT);
  const routed = all.projectOfCall('shop_exec', { target: 'default/shop-eu', command: 'orders list' });
  assert.equal(routed.project, null);
  assert.equal((await routed.run({})).text, 'REFUSED (shop default/shop-eu): the session did not answer');
  assert.equal(withProject(w.env, null).HOME, w.base);
  const gone = all.projectOfCall('warehouse_exec', { target: 'default/shop-eu', command: 'a' });
  assert.deepEqual(await gone.run({}), { text: 'unknown tool: warehouse_exec', isError: true });
});
