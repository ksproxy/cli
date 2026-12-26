// Random input of `ksproxy mcp`, answered by Node's serve: what tests/mcp_diff.rs plays again in Rust.
// node rust/crates/agent/tests/lines/make.mjs [streams] [lines] [seed] [file] [all]
// With "all", the streams of `ksproxy mcp --all-projects`, over three projects (serveAll).
// The streams kept in the repository: node rust/crates/agent/tests/lines/make.mjs, and
// node rust/crates/agent/tests/lines/make.mjs 40 60 12 rust/crates/agent/tests/lines/all.jsonl.gz all
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import { PassThrough } from 'node:stream';
import { EventEmitter } from 'node:events';
import { KINDS } from '../../../../../src/kinds/index.js';
import { serve } from '../../../../../src/server/mcp.js';
import { serveAll } from '../../../../../src/server/mcp-all.js';
import { fake, fakeb } from '../diff/kinds.mjs';

KINDS.push(fake, fakeb);
const streams = Number(process.argv[2] ?? 60);
const each = Number(process.argv[3] ?? 60);
let seed = Number(process.argv[4] ?? 11);
const to = process.argv[5] ?? new URL('cases.jsonl.gz', import.meta.url);
const all = process.argv[6] === 'all';
const PROJECTS = ['default', 'shop', 'ops'];
// The same folder on both sides.
const W = '/var/tmp/ksmcp';

const random = () => {
  seed = (Math.imul(seed, 1103515245) + 12345) >>> 0;
  return (seed >>> 8) / 0x1000000;
};
const below = (n) => Math.floor(random() * n);
const pick = (...items) => items[below(items.length)];
const some = (p) => random() < p;

// Values as JSON text, so that a number keeps the form in which it came.
const string = () => JSON.stringify(pick('', 'a', 'é', '😀', 'x'.repeat(40), '"\\', '\u0001\u007f', '__proto__', 'constructor', 'toString', 'list_targets', ' ', '\u2028'));
const number = () => pick('0', '1', '7', '-1', '1.5', '-0', '-0.0', '1e3', '1E+2', '100e-2', '9007199254740993', '12345678901234567890', '1e21', '1.7976931348623157e308', '5e-324', '0.1', '60', '600', '601');
const value = (depth = 0) => {
  if (depth > 2) return pick('null', 'true', number(), string());
  return pick('null', 'true', 'false', number(), string(), `[${Array.from({ length: below(3) }, () => value(depth + 1)).join(',')}]`,
    object(Array.from({ length: below(3) }, () => [pick('a', 'b', '1', '0', 'length', 'toString'), value(depth + 1)])));
};
const object = (members) => `{${members.map(([k, v]) => `${JSON.stringify(k)}${pick(':', ':', ' : ', ':\t')}${v}`).join(',')}}`;
const shuffled = (list) => list.map((item) => [random(), item]).sort((a, b) => a[0] - b[0]).map(([, item]) => item);

const command = () => JSON.stringify(pick('ls', 'ls', 'cat a.txt', 'private x', 'hidden x', 'rm nr', 'ls;', '-x', '', 'echo "a"', 'x'.repeat(300), 'é', 'ls '.repeat(80), 'a b\tc'));
const words = () => pick('["get","pods"]', '[]', '["a",1]', '"x"', command());
const TOOLS = ['list_targets', 'fake_exec', 'fake_exec', 'fake_exec', 'fakeb_exec', 'ssh_exec', 'kubectl', 'local_exec', 'postgres_query', 'redis_command', 'sqlite_query', 'kafka_exec', 'command_exec'];
function callParams(names) {
  if (some(0.05)) return pick(value(), 'null', '[]', '"x"');
  const tool = some(0.9) ? pick(...TOOLS) : pick('nope', 'a__b', 'jira__missing', 'shop__jira__missing', 'x_0123abcd', 'mcp_ca', '', 'x'.repeat(100), '__proto__');
  const members = [];
  if (some(0.97)) members.push(['name', some(0.97) ? JSON.stringify(tool) : value()]);
  const nameKey = { ssh_exec: 'server', kubectl: 'cluster' }[tool] ?? 'target';
  const detailKey = { kubectl: 'args', postgres_query: 'query', sqlite_query: 'query' }[tool] ?? 'command';
  const args = [];
  if (some(0.95)) args.push([nameKey, some(0.9) ? JSON.stringify(all ? full(names) : names.length > 0 && some(0.8) ? pick(...names) : pick('one', 'none', 'x'.repeat(80))) : value()]);
  if (all && tool === 'list_targets' && some(0.5)) args.push(['project', some(0.85) ? JSON.stringify(pick('shop', 'ops', 'default', 'nope', 'Bad', 'a__b')) : value()]);
  if (some(0.93)) args.push([detailKey, some(0.93) ? (tool === 'kubectl' ? words() : command()) : value()]);
  if (some(0.1)) args.push(['timeout_seconds', some(0.6) ? number() : value()]);
  if (some(0.05)) args.push([pick('extra', 'target', nameKey), value()]);
  if (some(0.92)) members.push(['arguments', some(0.95) ? object(shuffled(args)) : value()]);
  if (some(0.03)) members.push([pick('name', 'arguments', '_meta'), value()]);
  return object(shuffled(members));
}

const full = (names) => {
  if (names.length > 0 && some(0.75)) return pick(...names);
  const short = pick('one', 'two', 'none', 'x'.repeat(80));
  return some(0.6) ? `${pick(...PROJECTS)}/${short}` : pick(short, `nope/${short}`, `Bad/${short}`, `shop/${short}/x`, 'shop/', '/one');
};
function message(names) {
  if (all && some(0.08)) {
    const id = pick('1', '2', '"a"', '1.0', 'null', '{}', '[1]', number());
    return object(shuffled([['jsonrpc', '"2.0"'], ['method', '"notifications/cancelled"'], ['params', some(0.9) ? object([['requestId', id]]) : value()]]));
  }
  const members = [];
  if (some(0.96)) members.push(['jsonrpc', some(0.96) ? '"2.0"' : pick('"1.0"', '2', '2.0', 'null', '" 2.0"')]);
  const method = pick('tools/call', 'tools/call', 'tools/call', 'tools/call', 'tools/call', 'tools/call', 'tools/call', 'tools/call', 'tools/call', 'tools/call', 'tools/call', 'tools/call', 'tools/call', 'tools/list', 'initialize', 'ping', 'notifications/initialized', 'notifications/cancelled', 'nope', 'resources/list', '', 'TOOLS/LIST', '__proto__');
  if (some(0.95)) members.push(['method', some(0.97) ? JSON.stringify(method) : value()]);
  if (some(0.88)) members.push(['id', some(0.8) ? (all && some(0.6) ? pick('1', '2', '"a"', '1.0') : pick(number(), number(), string())) : value()]);
  if (method === 'tools/call' && some(0.95)) members.push(['params', callParams(names)]);
  else if (method === 'initialize' && some(0.9)) {
    members.push(['params', some(0.8) ? object([['protocolVersion', pick('"2024-11-05"', '"2025-03-26"', '"2025-06-18"', '"1999-01-01"', '20241105', 'null', value())]]) : value()]);
  } else if (some(0.15)) members.push(['params', value()]);
  if (some(0.04)) members.push([pick('result', 'error', 'extra', 'id', 'method'), value()]);
  return object(shuffled(members));
}

const BLANK = () => pick('', ' ', '\t', '\u00a0', '\u3000 ', '\ufeff', '\u000b\u000c', '\u1680\u2000', '\u0085', '\u200b');
function damaged(text) {
  const at = below(text.length + 1);
  const bytes = pick('', '}', '{', ',', '"', '\\', '\u0001', '\t', '\u00a0', '\ufeff', '\u2028', '\r', 'NaN', "'", '/*x*/', 'x');
  const out = pick(text.slice(0, at), text.slice(at), text.slice(0, at) + bytes + text.slice(at), text.slice(0, at) + bytes + text.slice(at + 1), `${text}${bytes}`, `${bytes}${text}`, `${text} ${text}`);
  // Half of a surrogate pair is read in a test of its own: a character is never cut in two.
  return Buffer.from(out).toString();
}
function line(names) {
  if (some(0.02)) return BLANK();
  if (some(0.02)) return pick(value(), 'nul', '[1,]', '{"a":01}', '+1', '.5', '"\t"', `${'['.repeat(60)}${']'.repeat(60)}`);
  if (some(0.001)) return object([['jsonrpc', '"2.0"'], ['id', '1'], ['method', '"ping"'], ['pad', JSON.stringify('é'.repeat(100000))]]);
  const text = message(names);
  return some(0.06) ? damaged(text) : text;
}
const END = () => pick('\n', '\n', '\n', '\n', '\n', '\n', '\r\n', '\r', '\n\n', '\u2028', '\u2029');

const target = (kind) => ({
  kind, name: pick('one', 'two', 'three'), description: pick('', 'a target', 'é😀'),
  allow: some(0.3) ? 'any' : Array.from({ length: below(4) }, () => pick('ls', 'ls *', 'cat a.txt', '* ...', 'private *')),
  state: pick('up', 'up', 'down', 'connecting'),
  ...(some(0.2) ? { block: [pick('ls', 'cat *')] } : {}),
  ...(some(0.3) ? { review: true } : {}),
});
function world() {
  const project = some(0.85) ? undefined : pick('shop', 'shop', 'Not A Project');
  const targets = Array.from({ length: below(4) }, () => target(pick('fake', 'fake', 'fake', 'fakeb')));
  const session = some(all ? 0.15 : 0.08) ? null : { version: 1, pid: '@PID', startedAt: '2026-12-22T10:00:00.000Z', targets };
  const inventory = pick(null, null, '{}', 'x', '{"mcp":[{"name":"jira","command":["/bin/true"],"allow":["get_issue"]}]}');
  const tools = some(0.3) ? [{
    target: 'jira', tool: pick('get_issue', 'search'), timeoutSeconds: 60,
    definition: { name: 'jira__get_issue', description: '[from the MCP server "jira"] é', inputSchema: { type: 'object', properties: {} } },
  }] : null;
  return { project, session: session === null ? null : JSON.stringify(session), inventory, tools, names: targets.map((t) => t.name) };
}

// The state folder of a project of the stream of every project.
const stateOf = (project) => (project === 'default' ? `${W}/st` : `${W}/st/p/${project}`);
function worlds() {
  const projects = PROJECTS.map((name) => ({ name, ...world(), project: undefined }));
  const names = projects.flatMap((p) => p.names.map((n) => `${p.name}/${n}`));
  return { projects: projects.map(({ names: _, project, ...p }) => p), names };
}
function make(one, state, inventoryFile) {
  for (const dir of [`${state}/session`, `${state}/logs`]) fs.mkdirSync(dir, { recursive: true });
  if (one.session !== null) fs.writeFileSync(`${state}/session/session.json`, one.session.replace('"@PID"', String(process.pid)));
  if (one.inventory !== null) fs.writeFileSync(inventoryFile, one.inventory);
  if (one.tools !== null) fs.writeFileSync(`${state}/session/mcp-tools.json`, JSON.stringify({ version: 1, pid: process.pid, processStartedAt: null, tools: one.tools }));
  fs.writeFileSync(`${state}/session/out`, 'out é\n');
  fs.writeFileSync(`${state}/session/err`, '');
}

const audit = (dir) => {
  const file = `${dir}/logs/audit.log`;
  let text = '';
  try {
    text = fs.readFileSync(file, 'utf8');
  } catch {
    return [];
  }
  fs.rmSync(file);
  return text.split('\n').filter(Boolean).map((l) => {
    const { ts, ...entry } = JSON.parse(l);
    if (entry.callId !== undefined) entry.callId = 'ID';
    if (entry.durationMs !== undefined) entry.durationMs = 0;
    return JSON.stringify(entry);
  });
};

async function stream() {
  const { names, ...one } = all ? worlds() : world();
  fs.rmSync(W, { recursive: true, force: true });
  for (const dir of [`${W}/cfg/projects`, `${W}/home`]) fs.mkdirSync(dir, { recursive: true });
  const env = { PATH: process.env.PATH, HOME: `${W}/home`, KSPROXY_STATE_DIR: `${W}/st`, KSPROXY_CONFIG_DIR: `${W}/cfg`, ...(one.project === undefined ? {} : { KSPROXY_PROJECT: one.project }) };
  const inventoryOf = (project) => (project === undefined || project === 'default' ? `${W}/cfg/inventory.json` : `${W}/cfg/projects/${project}.json`);
  const state = one.project === 'shop' ? `${W}/st/p/shop` : `${W}/st`;
  if (all) for (const p of one.projects) make(p, stateOf(p.name), inventoryOf(p.name));
  else make(one, state, inventoryOf(one.project === 'shop' ? 'shop' : undefined));
  let text = '';
  for (let n = 0; n < each; n += 1) text += line(names) + (n === each - 1 && some(0.3) ? '' : END());
  let bytes = Buffer.from(text);
  // Bytes that are no UTF-8, in a few places.
  if (some(0.3)) {
    const at = below(bytes.length);
    bytes = Buffer.concat([bytes.subarray(0, at), Buffer.from(pick([0xff], [0xe2, 0x80], [0xc3], [0xed, 0xa0, 0x80])), bytes.subarray(at)]);
  }
  one.input = bytes.toString('base64');
  const input = new PassThrough();
  const output = new PassThrough();
  const written = [];
  output.on('data', (chunk) => written.push(chunk));
  const done = (all ? serveAll : serve)({ input, output, env, signals: new EventEmitter() });
  input.end(bytes);
  await done;
  // What Node writes for half of a pair is a \u escape, which a cut name can leave: Rust writes U+FFFD (DIFFERENCES.md).
  one.output = Buffer.concat(written).toString();
  one.audit = all ? one.projects.map((p) => audit(stateOf(p.name))) : audit(state);
  return one;
}

const lines = [];
for (let n = 0; n < streams; n += 1) lines.push(JSON.stringify(await stream()));
fs.writeFileSync(to, zlib.gzipSync(`${lines.join('\n')}\n`, { level: 9 }));
fs.rmSync(W, { recursive: true, force: true });
