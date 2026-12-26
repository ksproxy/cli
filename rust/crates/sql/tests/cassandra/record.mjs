// Random entries, targets, statements and runs of the client for the kind cassandra, with what the Node version answers
// and what it gives the client (stand-in.sh), byte for byte.
//
//   node record.mjs SEED CALLS RUNS | gzip -9n > random.jsonl.gz
//
// A line of a call is [function, arguments as JSON texts, answer as a JSON text], as random/kinds.mjs writes it. A line
// of a run is ["run", case, what the client got and what the kind answered].
import { once } from 'node:events';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import tls from 'node:tls';
import { marked } from '../../../../../src/rules/allowlist.js';
import { splitRule } from '../../../../../src/kinds/engines/sql.js';

const HERE = path.dirname(new URL(import.meta.url).pathname);
const [seed = 'seed', callsText = '1000', runsText = '100'] = process.argv.slice(2);
const { default: kind } = await import('../../../../../src/kinds/cassandra/index.js');

let state = [...seed].reduce((h, c) => Math.imul(h ^ c.charCodeAt(0), 16777619) >>> 0, 2166136261);
const random = () => {
  state = (state + 0x6d2b79f5) >>> 0;
  let t = state;
  t = Math.imul(t ^ (t >>> 15), t | 1);
  t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};
const chance = (p) => random() < p;
const pick = (list) => list[Math.floor(random() * list.length)];
const many = (max) => 1 + Math.floor(random() * max);

const HEADS = ('select list describe desc insert update delete truncate create alter drop grant revoke begin apply add '
  + 'capture clear cls copy debug elapsed exit quit expand help history login paging serial consistency show source tracing '
  + 'unicode use with explain call selects usage').split(' ').concat(['?', 'SELECT', 'Use', '(', '@', '1', '"use"', "'x'", '_x', '.', '!', '-', '$$a$$', 'é', 'İ']);
const WORDS = ('* from t where id = 1 ( ) , . tables keyspaces roles batch into values if not exists copy use source to '
  + "'a' 'it''s' $$x$$ \"T\" events.clicks ; -- /* // # \\ $ ? : [ ] { }").split(' ');

function statement() {
  const words = [pick(HEADS)];
  for (let i = many(7); i > 0; i -= 1) words.push(pick(chance(0.8) ? WORDS : HEADS));
  if (chance(0.05)) words.splice(many(words.length), 0, pick(['\n', '\r', '\t', '\u0001', '\u00a0', '\ufeff', "'", '"', '$$']));
  const text = words.join(chance(0.95) ? ' ' : pick(['', '\n', '\t', '  ']));
  return chance(0.1) ? text.toUpperCase() : text;
}

const PATTERNS = ['.*', 'select .*', 'copy .*', 'use [a-z]+', 'select \\* from [a-z]+', '.* into .*', 'describe (tables|keyspaces)'];
function ruleFor(words) {
  if (chance(0.12)) return `regex(${pick(PATTERNS)})`;
  if (chance(0.1)) return pick(['...', 'select ...', 'copy ...', 'use ...', '* ...', '* from t', '\\$', '', 'select -- x', 'a ... b', 'regex([)', '1 ...', 'begin batch ...']);
  const out = words.map((w) => (w === '*' ? (chance(0.7) ? '\\*' : '*') : (chance(0.12) ? '*' : w)));
  if (chance(0.3)) out.splice(many(out.length), out.length, '...');
  return out.join(' ');
}

const JUNK = [null, 5, true, 'x', '', {}, [], [5], ['select ...', 5]];
function broken(target) {
  for (const key of ['allow', 'block', 'readOnly', 'name', 'description', 'host', 'port', 'keyspace', 'user', 'passwordEnv', 'tls', 'caFile']) {
    if (chance(0.03)) delete target[key];
    else if (chance(0.03)) target[key] = pick(JUNK);
  }
  return target;
}

// Damaged by hand for a decision only: what just shows things to the owner need not say the same of such a target.
function targetFor(words, damage = false) {
  const rules = () => [ruleFor(words), ...(chance(0.4) ? [ruleFor(words), ruleFor(statement().toLowerCase().split(' '))] : [])];
  const target = {
    kind: 'cassandra',
    name: 'events-db',
    host: pick(['db1.example.com', 'certificate-db.internal', '2001:db8::5', '192.0.2.4']),
    port: pick([9042, 1, 19042]),
    keyspace: chance(0.7) ? pick(['events', 's.h-o_p']) : null,
    user: 'agent_ro',
    passwordEnv: 'DB_PASSWORD',
    readOnly: chance(0.7),
    tls: pick(['off', 'require', 'verify']),
    caFile: chance(0.85) ? null : '/ca.pem',
    description: pick(['', 'the events']),
    allow: chance(0.95) ? rules() : [],
    block: chance(0.25) ? [ruleFor(words)] : [],
  };
  if (damage) return broken(target);
  // Only rules that the inventory takes: the warnings of a rule that the reader refuses throw in the JavaScript.
  return { ...target, allow: target.allow.filter(taken), block: target.block.filter(taken) };
}

function taken(rule) {
  if (rule.startsWith('regex(')) return true;
  try {
    splitRule(rule, 'cql');
    return true;
  } catch {
    return false;
  }
}

const ENTRY_VALUES = {
  name: ['events-db'],
  host: ['db1.example.com', '192.0.2.4', '-h', 'a b', '', 'h'.repeat(254), '[::1]'],
  port: [9042, 1, 65535, 0, 65536, 1.5, '9042'],
  keyspace: ['events', 's.h-o_p', '-x', '', 'x'.repeat(64), 'a b', 'é', null, 5],
  database: ['events'],
  user: ['agent_ro', '-u', 'a b', ''],
  userEnv: ['CASS_USER', 'PATH'],
  uriEnv: ['CASS_URI'],
  passwordEnv: ['DB_PASSWORD', 'PATH', 'lower', ''],
  readOnly: [true, false, 'no'],
  tls: ['verify', 'require', 'prefer', 'off', ''],
  caFile: ['/etc/ca.pem', 'ca.pem', '/a//b/../c/', '', 5],
  description: ['', 'd', null],
  allow: [['select ...'], 'any', [], ['select -- x'], ['regex(select .*)', 'a ... b'], [5], 'x'],
  block: [['drop ...'], ['a ... b'], 'x'],
};
function entryFor() {
  const entry = { name: 'events-db', host: 'db1.example.com', user: 'agent_ro', passwordEnv: 'DB_PASSWORD', allow: ['select ...'] };
  if (chance(0.6)) entry.keyspace = 'events';
  for (let i = many(4); i > 0; i -= 1) {
    const key = pick(Object.keys(ENTRY_VALUES));
    if (chance(0.15)) delete entry[key];
    else entry[key] = pick(ENTRY_VALUES[key]);
  }
  return entry;
}

const PASSWORD_PARTS = ['a', 'B', '7', ' ', '"', "'", '\\', '%', '#', ';', '=', '$', '[', ']', 'é', '€', '𐐷', '\t', '\n', '\r', '\u0001', '\u001f', '\u007f', '\u0085', '\u00a0', '\u2028', '\ufeff', '\u3000', '/', '<', '&'];
const password = () => Array.from({ length: many(8) }, () => pick(PASSWORD_PARTS)).join('');

function call() {
  const text = statement();
  const words = text.toLowerCase().split(' ');
  const at = random();
  if (at < 0.5) return [chance(0.3) ? 'markedDecide' : 'decide', targetFor(words, true), text];
  if (at < 0.6) return ['ruleWarnings', targetFor(words)];
  if (at < 0.65) return ['agentSection', targetFor(words)];
  if (at < 0.7) return ['openingMessage', targetFor(words)];
  if (at < 0.8) return ['hiddenForms', targetFor(words), { DB_PASSWORD: password() }];
  return ['validate', entryFor(), 'entry "events-db"', { reviewers: {} }];
}

function answer([name, ...args]) {
  const [a, b] = structuredClone(args);
  try {
    let value;
    if (name === 'decide') value = kind.decide(a, b, {});
    else if (name === 'markedDecide') value = marked(() => kind.decide(a, b, {}));
    else if (name === 'ruleWarnings') value = kind.ruleWarnings(a);
    else if (name === 'agentSection') value = kind.agentSection(a);
    else if (name === 'openingMessage') value = kind.openingMessage(a);
    else if (name === 'hiddenForms') value = kind.hiddenForms(a, b);
    else {
      const target = kind.validate(a, b, { reviewers: [], seenPorts: new Set() });
      return { r: target };
    }
    return { r: value };
  } catch (error) {
    return { e: error.message };
  }
}

for (let i = 0; i < Number(callsText); i += 1) {
  const [name, ...args] = call();
  process.stdout.write(`${JSON.stringify([name, args.map((a) => JSON.stringify(a)), JSON.stringify(answer([name, ...args]))])}\n`);
}

// The runs. The server of a case with TLS has the certificate "address" of the tests of base, for 127.0.0.1.
const { certificates } = JSON.parse(fs.readFileSync(path.join(HERE, '../../../base/tests/data/tls-cases.json'), 'utf8'));
const server = tls.createServer({ cert: certificates.address.pem, key: certificates.address.key }, (socket) => socket.end());
server.on('tlsClientError', () => {});
server.listen(0, '127.0.0.1');
await once(server, 'listening');
const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'ks-cass-record-'));
const program = path.join(dir, 'cqlsh');
fs.copyFileSync(path.join(HERE, 'stand-in.sh'), program);
fs.chmodSync(program, 0o755);
fs.writeFileSync(path.join(dir, 'root.pem'), certificates.root.pem);

function runCase() {
  const relayed = chance(0.15);
  const tunnelled = chance(0.3);
  const target = {
    kind: 'cassandra',
    name: 'events-db',
    host: relayed ? '127.0.0.1' : pick(['db1.example.com', 'a.b-c.example.com', '192.0.2.4']),
    port: relayed && !tunnelled ? 'SERVER' : many(65535),
    keyspace: chance(0.7) ? pick(['events', 's.h-o_p', 'K_9']) : null,
    user: pick(['agent_ro', 'u.1', 'A-b_c']),
    passwordEnv: 'DB_PASSWORD',
    readOnly: chance(0.7),
    tls: relayed ? pick(['require', 'verify']) : 'off',
    caFile: null,
    description: '',
    allow: ['select ...'],
    block: [],
  };
  if (target.tls === 'verify') target.caFile = 'ROOT';
  const env = { KSPROXY_JUNK: 'x', OTHER_SECRET: 'not for the client', HOME: '/nonexistent-ks/home' };
  if (chance(0.5)) env.LANG = pick(['C', 'C.UTF-8']);
  if (chance(0.3)) env.LC_ALL = 'C';
  if (chance(0.3)) env.TMPDIR = '/tmp';
  let text = statement();
  if (chance(0.4)) text += pick([';', ' ;', ';  ', ';\n', ';\t', ';\u00a0', ';\ufeff', ';\u0085', ';\u2028', '; x', "';'"]);
  return {
    how: pick(['perform', 'perform', 'perform', 'open', 'doctor']),
    target,
    statement: text,
    password: chance(0.5) ? 'pa"ss% #;word' : password(),
    timeoutMs: pick([2000, 2001, 2999, 20000, 59999, 60000, 600000, 4321]),
    tunnel: tunnelled ? (relayed ? 'SERVER' : many(65535)) : null,
    env,
  };
}

// What the client got in each run of one case, with what differs from run to run taken out.
function runsOf(relayed) {
  const runs = [];
  for (let n = 1; fs.existsSync(path.join(dir, `run-${n}`)); n += 1) {
    const r = path.join(dir, `run-${n}`);
    const read = (name) => (fs.existsSync(path.join(r, name)) ? fs.readFileSync(path.join(r, name)) : Buffer.alloc(0));
    const cwd = read('cwd').toString().trimEnd();
    const argv = read('argv').toString().split('\0').slice(0, -1);
    if (relayed && argv[0] !== '--help') argv[argv.length - 1] = 'RELAY';
    const homeIsCwd = fs.existsSync(path.join(r, 'home-is-cwd'));
    const env = read('env').toString().split('\0').filter((line) => line !== '' && !/^(PWD|SHLVL|OLDPWD|_)=/.test(line))
      .map((line) => (line.startsWith('HOME=') && homeIsCwd ? 'HOME=CWD' : line)).sort();
    const modes = read('modes').toString().split('\n').filter((line) => line !== '').sort();
    runs.push({
      argv,
      stdin: read('stdin').toString('base64'),
      env,
      homeIsCwd,
      files: modes.map((line) => {
        const [mode, name] = line.split(' ');
        return { name, mode, text: read(`file-${name}`).toString('base64') };
      }),
      removed: !fs.existsSync(cwd),
    });
    fs.rmSync(r, { recursive: true });
  }
  return runs;
}

for (let i = 0; i < Number(runsText); i += 1) {
  const made = runCase();
  const { how, statement: input, password: secret, timeoutMs, tunnel } = made;
  const target = structuredClone(made.target);
  const serverPort = server.address().port;
  if (target.port === 'SERVER') target.port = serverPort;
  if (target.caFile === 'ROOT') target.caFile = path.join(dir, 'root.pem');
  const env = { ...made.env, PATH: '/usr/bin:/bin', KSPROXY_STATE_DIR: path.join(dir, 'st'), KSPROXY_CQLSH: program };
  const through = tunnel === null ? undefined : { host: '127.0.0.1', port: tunnel === 'SERVER' ? serverPort : tunnel };
  const said = [];
  const ctx = {
    env, secrets: { DB_PASSWORD: secret }, signal: new AbortController().signal, say: (line) => said.push(line), timeoutMs, maxBytes: 65536, tunnel: through,
  };
  let result;
  if (how === 'perform') {
    const out = await kind.perform({ ...target, program }, { allowed: true }, { ...ctx, input, opened: { tunnel: through } });
    result = { exitCode: out.exitCode, stdout: out.stdout, stderr: out.stderr };
  } else if (how === 'open') {
    const out = await kind.open(target, ctx);
    result = { ok: out.ok, error: out.error ?? null, said };
  } else {
    const out = await kind.doctor({ target, tunnel: through }, ctx);
    result = { ok: out.ok, detail: out.detail, wayOut: out.wayOut ?? null };
  }
  const got = runsOf(target.tls !== 'off');
  const text = JSON.stringify({ result, runs: got }).replaceAll(dir, 'DIR');
  process.stdout.write(`${JSON.stringify(['run', made, JSON.parse(text)])}\n`);
}
server.close();
fs.rmSync(dir, { recursive: true, force: true });
