// A kind of the owner from the inventory file to the agent, the network, the log and `ksproxy expose`, as Node does it:
// what tests/own_recorded.rs plays again in Rust.
// Run from the repository: node rust/crates/agent/tests/own/make.mjs
import { EventEmitter } from 'node:events';
import fs from 'node:fs';
import path from 'node:path';
import { PassThrough } from 'node:stream';
import zlib from 'node:zlib';
import { agentMdText } from '../../../../../src/cli/agent-md.js';
import { countText, exposedOf, exposeProblem, parseExpose, unknownKind } from '../../../../../src/server/expose.js';
import { loadInventory } from '../../../../../src/inventory/inventory.js';
import { KINDS, kindByKey } from '../../../../../src/kinds/index.js';
import { kindsOf, sessionKinds } from '../../../../../src/kinds/own.js';
import { listedTools, serve } from '../../../../../src/server/mcp.js';
import { serveAll } from '../../../../../src/server/mcp-all.js';
import { answerCall, callTool } from '../../../../../src/server/tools.js';

// The same folder on both sides.
const W = '/var/tmp/ksown';
const reviewers = { r: { baseUrl: 'https://review.example.com/v1', model: 'made-up', keyEnv: 'REVIEW_KEY' } };
const review = { reviewer: 'r', policy: 'read only' };
const inventory = JSON.stringify({
  reviewers,
  kinds: {
    shop: { program: '/bin/echo', args: ['--shop'], description: 'Orders.\nNo writes.', label: 'shp' },
    wiki: { program: '/bin/echo' },
  },
  targets: {
    shop: [
      { name: 'shop-eu', description: 'eu', allow: ['orders list', 'orders show *'], block: ['orders show secret'], review },
      { name: 'shop-us', allow: ['orders list'] },
    ],
    wiki: [{ name: 'docs', allow: ['page'] }],
    command: [{ name: 'report', program: '/bin/echo', allow: ['ok'] }],
  },
});
// A second project, with another text for one name.
const second = JSON.stringify({
  kinds: { shop: { program: '/bin/echo', description: 'The other shop.' } },
  targets: { shop: [{ name: 'shop-eu', allow: ['orders list'] }] },
});

fs.rmSync(W, { recursive: true, force: true });
for (const dir of ['cfg/projects', 'home', 'st/logs', 'st/session', 'st/p/p1/logs', 'st/p/p1/session']) fs.mkdirSync(path.join(W, dir), { recursive: true, mode: 0o700 });
const env = { PATH: process.env.PATH, HOME: `${W}/home`, KSPROXY_STATE_DIR: `${W}/st`, KSPROXY_CONFIG_DIR: `${W}/cfg`, REVIEW_KEY: 'made-up-key' };
const file = `${W}/cfg/inventory.json`;
const write = (name, text) => fs.writeFileSync(name, text, { mode: 0o600 });
write(file, inventory);

const audit = (state = `${W}/st`) => {
  const log = `${state}/logs/audit.log`;
  if (!fs.existsSync(log)) return [];
  const lines = fs.readFileSync(log, 'utf8').split('\n').filter(Boolean);
  fs.rmSync(log);
  return lines.map((line) => {
    const { ts, ...entry } = JSON.parse(line);
    if (entry.callId !== undefined) entry.callId = 'ID';
    if (entry.durationMs !== undefined) entry.durationMs = 0;
    return JSON.stringify(entry);
  });
};

// The session of a start of every target, and what start holds of each.
const own = {};
const sections = {};
async function started(name, state) {
  const loaded = loadInventory(name);
  const kinds = kindsOf(loaded);
  const calls = new Map();
  const targets = [];
  const selected = [];
  for (const kind of kinds) {
    for (const target of loaded[kind.key] ?? []) {
      const found = await kind.open(target, { env, secrets: {}, signal: new AbortController().signal });
      const entry = { kind: kind.key, target, ...found.extras };
      const record = kind.record(entry, { env, reviewed: target.review !== undefined });
      targets.push(record);
      selected.push({ kind: kind.key, name: target.name });
      calls.set(`${kind.key}:${target.name}`, { target: record, secrets: {}, opened: entry });
      sections[JSON.stringify(record)] = kindByKey(kind.key, kinds).agentSection(record);
      if (kind.base !== undefined) own[kind.key] ??= { bullet: kind.toolBullet, hint: kind.cutHint, definition: kind.tool.definition };
    }
  }
  const session = { version: 1, pid: process.pid, startedAt: '2026-12-22T10:00:00.000Z', kinds: sessionKinds(kinds, selected), targets };
  write(`${state}/session/session.json`, JSON.stringify(session));
  return { loaded, kinds, calls, session };
}

const request = (id, method, params) => JSON.stringify({ jsonrpc: '2.0', id, method, ...(params === undefined ? {} : { params }) });
const call = (id, name, args) => request(id, 'tools/call', { name, arguments: args });
async function stream(server, lines) {
  const input = new PassThrough();
  const output = new PassThrough();
  const written = [];
  output.on('data', (chunk) => written.push(chunk));
  const done = server({ input, output, env, signals: new EventEmitter() });
  input.end(lines.map((line) => `${line}\n`).join(''));
  await done;
  return { input: lines, output: Buffer.concat(written).toString().split('\n').filter(Boolean) };
}

const main = await started(file, `${W}/st`);
const agentMd = agentMdText(main.session);

const orders = { target: 'shop-eu', command: 'orders list' };
const one = await stream(serve, [
  request(1, 'tools/list'),
  call(2, 'list_targets', {}),
  call(3, 'shop_exec', orders),
  call(4, 'shop_exec', { target: 'none', command: 'a' }),
  call(5, 'shop_exec', { target: 'shop-eu' }),
  call(6, 'shop_exec', []),
  call(7, 'wiki_exec', { target: 'docs', command: 'page', timeout_seconds: 5 }),
  call(8, 'nope_exec', orders),
  call(9, 'command_exec', { target: 'report', command: 'ok' }),
  call(10, 'command_exec', { target: 'shop-eu', command: 'ok' }),
]);
one.audit = audit();

write(file, '{');
const broken = await stream(serve, [request(1, 'tools/list'), call(2, 'shop_exec', orders)]);
broken.audit = audit();
write(file, inventory);

// A caller of expose that sees one target.
const only = exposedOf(parseExpose(['default/shop/shop-eu']).entries, null);
const origin = { from: '192.0.2.7', client: 'made-up' };
const listener = { tools: listedTools(env, only), calls: [] };
for (const [name, args] of [
  ['list_targets', {}],
  ['shop_exec', orders],
  ['shop_exec', { target: 'shop-us', command: 'orders list' }],
  ['shop_exec', { target: 'none', command: 'a' }],
  ['wiki_exec', { target: 'docs', command: 'page' }],
  ['wiki_exec', null],
]) {
  const answer = await callTool(name, args, env, { only, origin });
  listener.calls.push({ name, args, answer, audit: audit() });
}

// What start does with the calls that reach it.
const start = [];
for (const [kind, name, input] of [
  ['shop', 'shop-eu', 'orders list'],
  ['shop', 'shop-eu', 'orders show 7'],
  ['shop', 'shop-eu', 'orders show secret'],
  ['shop', 'shop-eu', 'orders drop 1'],
  ['shop', 'shop-us', 'orders drop 1'],
  ['wiki', 'docs', 'page'],
  ['wiki', 'none', 'page'],
]) {
  const asked = [];
  const answer = await answerCall({ kind, name, input, timeoutSeconds: 30 }, {
    calls: main.calls,
    env,
    session: main.session,
    signal: new AbortController().signal,
    review: async (subject) => {
      asked.push(subject);
      return { allowed: true, certainty: 'sure', reason: 'it only reads' };
    },
    stderr: process.stderr,
    kinds: main.kinds,
  });
  start.push({ kind, name, input, answer, asked, audit: audit() });
}

write(`${W}/cfg/projects/p1.json`, second);
const other = await started(`${W}/cfg/projects/p1.json`, `${W}/st/p/p1`);
const all = await stream(serveAll, [
  request(1, 'tools/list'),
  call(2, 'shop_exec', { target: 'p1/shop-eu', command: 'orders list' }),
  call(3, 'shop_exec', { target: 'default/shop-us', command: 'orders list' }),
  call(4, 'wiki_exec', { target: 'p1/docs', command: 'page' }),
  call(5, 'shop_exec', { target: 'shop-eu', command: 'orders list' }),
  call(6, 'list_targets', {}),
]);
all.audit = [audit(), audit(`${W}/st/p/p1`)];

const inventories = new Map([[null, main.loaded], ['p1', loadInventory(`${W}/cfg/projects/p1.json`)]]);
const expose = [
  ['default/shop'], ['default/shop/shop-eu'], ['default/wiki/docs,p1/shop'], ['default/command'], ['default'],
  ['default/dns'], ['p1/wiki'], ['default/shop/x'], ['nope/dns'], ['default,default/dns'], ['default/targets'],
].map((words) => {
  const parsed = parseExpose(words);
  if (parsed.error !== undefined) return { words, error: parsed.error };
  const problem = exposeProblem(parsed.entries, inventories);
  const counts = [null, 'p1'].map((project) => {
    const seen = exposedOf(parsed.entries, project);
    return seen === null ? null : countText(seen, inventories.get(project));
  });
  return { words, unknown: unknownKind(parsed.entries, inventories), problem, counts };
});

const fixed = KINDS.map((kind) => ({ key: kind.key, bullet: kind.toolBullet, hint: kind.cutHint ?? null }));
const made = {
  inventory, second, fixed, own, sections,
  session: { ...main.session, pid: '@PID' }, other: { ...other.session, pid: '@PID' },
  agentMd, one, broken, listener, start, all, expose,
};
fs.writeFileSync(new URL('cases.json.gz', import.meta.url), zlib.gzipSync(JSON.stringify(made), { level: 9 }));
fs.rmSync(W, { recursive: true, force: true });
