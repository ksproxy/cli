// Random calls of the tools, made by Node: what tests/tools_diff.rs plays again in Rust.
// node rust/crates/agent/tests/diff/make.mjs [count] [seed] [file]
// The cases kept in the repository: node rust/crates/agent/tests/diff/make.mjs, and as Node is on a Mac, which takes
// upper and lower case of a folder name for the same:
// KSP_PLATFORM=darwin node rust/crates/agent/tests/diff/make.mjs 1500 7 rust/crates/agent/tests/diff/darwin.jsonl.gz
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import { KINDS } from '../../../../../src/kinds/index.js';
import { exposedOf, parseExpose } from '../../../../../src/server/expose.js';
import { answerCall, callTool } from '../../../../../src/server/tools.js';
import { fake, fakeb } from './kinds.mjs';

KINDS.push(fake, fakeb);
// The scrub reads process.platform at each call.
if (process.env.KSP_PLATFORM !== undefined) Object.defineProperty(process, 'platform', { value: process.env.KSP_PLATFORM });
const count = Number(process.argv[2] ?? 1500);
let seed = Number(process.argv[3] ?? 7);
const to = process.argv[4] ?? new URL('cases.jsonl.gz', import.meta.url);
// The same folder on both sides: the length of a path decides where an output is cut.
const W = '/var/tmp/ksdiff';

const random = () => {
  seed = (Math.imul(seed, 1103515245) + 12345) >>> 0;
  return (seed >>> 8) / 0x1000000;
};
const below = (n) => Math.floor(random() * n);
const pick = (...items) => items[below(items.length)];
const some = (p) => random() < p;

const WORDS = ['ls', '-l', 'cat', 'a.txt', 'nr', 'private', 'hidden', 'x'.repeat(201), 'rm', '*', ';', '"q"', 'é', '', '$(x)', '--x=1'];
const RULES = ['ls', 'ls *', 'ls ...', 'cat *', 'cat a.txt', '* ...', 'regex(ls .*)', 'regex(cat (a|b))', 'private *', 'hidden *', 'rm', 'ls -l'];
const command = () => (some(0.6) ? pick('ls', 'cat a.txt', 'ls -l a.txt', 'private x', 'hidden x', 'rm nr') : Array.from({ length: pick(1, 1, 2, 2, 3, 70) }, () => (some(0.7) ? pick('ls', 'cat', 'a.txt', '-l') : pick(...WORDS))).join(pick(' ', ' ', '  ', '\t')));
const ODD = () => pick(null, true, false, 0, 1, -1, 1.5, 60, 601, 1e300, '', 'a', [], ['a'], {}, { a: 1 }, { length: 100 }, { toString: 1 }, [null], [{ toString: 2 }], 'x'.repeat(70), '😀'.repeat(40));
const allow = () => (some(0.55) ? 'any' : some(0.08) ? ODD() : Array.from({ length: below(4) }, () => (some(0.95) ? pick(...RULES) : ODD())));

const SECRET = 'S3cr3t-value-0123456789';
const SHORT = 'abc';
const LONG = `L${'o'.repeat(1500)}ng`;
const UNITS = () => pick('a', 'b', 'é', '€', '😀', ' ', '\n', '\n', '\t', 'line of output\n', `${W}/st`, `${W}/st/session/x`, `${W}/dir-one`, `${W}/dir-one/sub`,
  `${W.toUpperCase()}/ST`, `${W}/s`, SECRET, SECRET.slice(0, 9), 'user-name', SHORT, 'Zm9vYmFy', '"', '\\', '\u0001', { b: [255] }, { b: [0xe2, 0x82] }, { b: [0x80] });
function chunks() {
  const size = pick('none', 'small', 'small', 'small', 'small', 'medium', 'large');
  if (size === 'none') return [];
  const list = Array.from({ length: 1 + below(12) }, () => [UNITS(), 1 + below(size === 'small' ? 5 : 60)]);
  if (size !== 'small') {
    // Sizes around the limits: the visible 256 KiB, the margin of 32 KiB behind it, the end part of 16 KiB.
    const total = pick(1024, 16384, 52000, 262144, 262144 + 1024, 294912, 299000, 400000, 600000) + below(9) - 4;
    const unit = pick('a', 'ab\n', 'é', '😀', 'line of output\n', `${W}/st\n`, '  ', '\n', SECRET);
    const times = Math.max(1, Math.floor(total / Buffer.byteLength(unit)));
    list.splice(below(list.length + 1), 0, [unit, size === 'medium' ? Math.max(1, Math.floor(times / 40)) : times]);
  }
  return list;
}
const bytes = (list) => Buffer.concat(list.map(([unit, n]) => {
  const one = typeof unit === 'string' ? Buffer.from(unit) : Buffer.from(unit.b);
  return Buffer.concat(Array(n).fill(one));
}));

const name = () => pick('one', 'one', 'one', 'two', 'three', 'none', 'o ne', '', 'x'.repeat(80), '__proto__', 'constructor');
function target(kind) {
  const t = { kind, name: pick('one', 'one', 'two', 'three'), description: pick('', 'a target', 'é'), allow: allow(), state: pick('up', 'up', 'up', 'down', 'connecting') };
  if (some(0.2)) t.block = some(0.8) ? [pick(...RULES)] : pick([], ODD());
  if (some(0.3)) t.review = pick(true, true, false, 'true', 1);
  if (some(0.2)) t.maxOutputKiB = pick(256, 257, 512, 4096, 5000, 100, '512', 300.5);
  if (some(0.4)) t.dirs = pick([`${W}/dir-one`], [`${W}/dir-one`, `${W}/dir-one/sub`], ['x'], [`${W}/s`], [`${W.toUpperCase()}/ST`]);
  if (some(0.3)) t.code = pick(1, 2, 255, 0);
  if (some(0.02)) t.missing = true;
  if (some(0.1)) t.gone = true;
  if (some(0.1)) t.extra = pick(1, 'x', ['a']);
  return t;
}
function broken(t) {
  const out = { ...t };
  for (let n = pick(1, 1, 2); n > 0; n -= 1) {
    const key = pick('kind', 'name', 'description', 'allow', 'state', 'block', 'review', 'maxOutputKiB', 'startedAt');
    if (some(0.4)) delete out[key];
    else out[key] = ODD();
  }
  // A broken target never becomes one of a real kind, whose decisions the Rust side does not have.
  return out;
}
function session() {
  const targets = Array.from({ length: below(4) + 1 }, () => {
    const t = target(pick('fake', 'fake', 'fake', 'fakeb', 'zzz'));
    return some(0.15) ? broken(t) : some(0.02) ? pick(null, 1, 'x', [], {}) : t;
  });
  const s = { version: 1, pid: '@PID', startedAt: '2026-12-22T10:00:00.000Z', targets };
  const names = targets.filter((t) => t?.kind === 'fake' && typeof t.name === 'string').map((t) => t.name);
  if (some(0.1)) delete s.startedAt;
  if (some(0.03)) s.startedAt = ODD();
  if (some(0.02)) s.targets = ODD();
  if (some(0.01)) delete s.targets;
  return { text: JSON.stringify(s), names };
}

// What askReview can give.
const review = () => pick(
  { allowed: true, certainty: 'sure', reason: 'it only reads' }, { allowed: true, certainty: 'likely', reason: '' },
  { allowed: false, short: 'no' }, { allowed: false, short: 'review not available' }, 'throw',
);
const askOf = (given) => async () => {
  if (given === 'throw') throw new Error('no reviewer');
  return given;
};

function args(names) {
  if (some(0.03)) return pick('[]', '"x"', 'null', '1');
  const out = {};
  if (!some(0.04)) out.target = some(0.9) ? (names.length > 0 && some(0.85) ? pick(...names) : name()) : ODD();
  if (!some(0.04)) out.command = some(0.92) ? command() : ODD();
  if (some(0.1)) out.timeout_seconds = some(0.5) ? pick(1, 60, 600) : ODD();
  if (some(0.05)) out.extra = ODD();
  return JSON.stringify(out);
}

const env = {
  PATH: process.env.PATH, HOME: `${W}/home`, KSPROXY_STATE_DIR: `${W}/st`, KSPROXY_CONFIG_DIR: `${W}/cfg`,
};
const audit = () => {
  let text = '';
  try {
    text = fs.readFileSync(`${W}/st/logs/audit.log`, 'utf8');
  } catch {
    return [];
  }
  fs.rmSync(`${W}/st/logs/audit.log`);
  return text.split('\n').filter(Boolean).map((line) => {
    const { ts, ...entry } = JSON.parse(line);
    if (entry.callId !== undefined) entry.callId = 'ID';
    if (entry.durationMs !== undefined) entry.durationMs = 0;
    return JSON.stringify(entry);
  });
};
const origin = () => (some(0.15) ? pick({ from: '192.0.2.1', client: 'c' }, { from: 'a', client: 'x'.repeat(65) }, { from: 5 }, { from: 'é', client: 'b' }) : undefined);

// What a caller of ksproxy expose sees, for some of the calls: none, or entries of the default project.
const entry = () => pick(
  'default', 'default/fake', 'default/fakeb', 'default/fake/one', 'default/fake/two', 'default/fake/three', 'default/fakeb/one',
  'default/fakeb/two', 'default/ssh', 'default/fake/none',
);
const exposed = () => (some(0.45) ? Array.from({ length: pick(1, 1, 2, 3) }, entry) : undefined);

async function callCase() {
  const made = session();
  const one = {
    via: 'call', session: made.text, out: chunks(), err: some(0.6) ? [] : chunks(),
    name: some(0.82) ? 'fake_exec' : pick('list_targets', 'list_targets', 'nope', 'a__b', ''), args: args(made.names), review: review(),
  };
  if (some(0.25)) one.project = pick('shop/', 'default/');
  one.origin = origin();
  one.only = exposed();
  const only = one.only === undefined ? undefined : exposedOf(parseExpose(one.only).entries, null);
  fs.writeFileSync(`${W}/st/session/session.json`, one.session.replace('"@PID"', String(process.pid)));
  fs.writeFileSync(`${W}/st/session/out`, bytes(one.out));
  fs.writeFileSync(`${W}/st/session/err`, bytes(one.err));
  const said = [];
  const view = one.project === undefined ? undefined : { target: (short) => `${one.project}${short}`, noSession: () => 'gone' };
  one.answer = await callTool(one.name, JSON.parse(one.args), env, {
    stderr: { write: (s) => said.push(s) }, review: askOf(one.review), origin: one.origin, only, ...(view === undefined ? {} : { view }),
  });
  return one;
}

async function brokerCase() {
  const t = target('fakeb');
  const secrets = some(0.8) ? { PASSWORD: pick(SECRET, SECRET, SHORT, LONG, ''), USER_NAME: 'user-name' } : {};
  if (some(0.3)) t.shown = ['USER_NAME'];
  if (some(0.3)) t.forms = [pick('Zm9vYmFy', `${SECRET}x`, 'é€', SHORT)];
  t.mark = 'record';
  // The inventory target of the opened entry is another object: nothing of a call may be read from it.
  const inventory = {
    kind: 'fakeb', name: t.name, mark: 'inventory', allow: some(0.5) ? 'any' : [], review: some(0.5), maxOutputKiB: 4096,
    forms: ['line'], shown: ['PASSWORD'], dirs: [W],
  };
  const out = chunks();
  const err = some(0.6) ? [] : chunks();
  const extras = {};
  if (some(0.2)) extras.now = [pick('line of', SHORT, SECRET)];
  if (some(0.03)) extras.refused = 'the server refused the token';
  const flags = {
    exitCode: pick(0, 0, 0, 1, null), timedOut: some(0.08), truncated: some(0.15), cutOff: some(0.08), ownStderr: some(0.1),
    ...(some(0.3) ? { httpStatus: pick(200, 404, 99, 600) } : {}),
  };
  const one = {
    via: 'broker', session: session().text, out, err, secrets, extras, flags, target: JSON.stringify(t), inventory,
    open: some(0.9) ? 'open' : pick('none', 'connecting'),
    request: { kind: some(0.92) ? 'fakeb' : pick('fake', 'zzz'), name: some(0.9) ? t.name : 'none', input: some(0.93) ? command() : ODD(), timeoutSeconds: pick(1, 60) },
    review: review(),
  };
  one.request.origin = origin();
  extras.result = { ...flags, stdout: bytes(out).toString(), stderr: bytes(err).toString() };
  const open = one.open === 'connecting' ? { connecting: true } : { target: t, secrets, opened: { target: inventory, extras } };
  const calls = new Map(one.open === 'none' ? [] : [[`fakeb:${t.name}`, open]]);
  delete extras.result.httpStatus;
  if (flags.httpStatus !== undefined) extras.result.httpStatus = flags.httpStatus;
  const signal = new AbortController().signal;
  one.answer = await answerCall(one.request, {
    calls, session: JSON.parse(one.session.replace('"@PID"', '1')), env, signal, review: askOf(one.review), stderr: { write: () => {} },
  });
  delete extras.result;
  return one;
}

fs.rmSync(W, { recursive: true, force: true });
for (const dir of ['st/session', 'st/logs', 'home', 'cfg', 'dir-one/sub']) fs.mkdirSync(path.join(W, dir), { recursive: true });
const lines = [];
for (let n = 0; n < count; n += 1) {
  const one = some(0.45) ? await brokerCase() : await callCase();
  one.audit = audit();
  lines.push(JSON.stringify(one));
}
fs.writeFileSync(to, zlib.gzipSync(`${lines.join('\n')}\n`, { level: 9 }));
fs.rmSync(W, { recursive: true, force: true });
