// Random calls of the mongodb kind with what Node answers, for tests/mongodb_random.rs:
//   node tests/random/mongodb.mjs OUT.jsonl[.gz] SEED COUNT
// Documents are written as JSON text by hand, so that every spelling of a key reaches both readers. Targets are often
// broken, as in a session file that was edited by hand.
import fs from 'node:fs';
import zlib from 'node:zlib';
import kind from '../../../../../src/kinds/mongodb/index.js';
import {
  boundCommand, passwordParts, readCommand, serviceAddress, throughTunnel, uriPieces,
} from '../../../../../src/kinds/mongodb/document.js';
import { marked } from '../../../../../src/rules/allowlist.js';

const [out, seedText, countText] = process.argv.slice(2);
let state = [...seedText].reduce((h, c) => Math.imul(h ^ c.charCodeAt(0), 16777619) >>> 0, 2166136261) || 1;
function random() {
  state ^= state << 13; state >>>= 0;
  state ^= state >>> 17;
  state ^= state << 5; state >>>= 0;
  return state / 4294967296;
}
const pick = (list) => list[Math.floor(random() * list.length)];
const chance = (p) => random() < p;
const some = (min, max, make) => Array.from({ length: min + Math.floor(random() * (max - min + 1)) }, make);

const COMMANDS = ['find', 'find', 'find', 'aggregate', 'aggregate', 'count', 'distinct', 'listCollections', 'listIndexes',
  'listDatabases', 'collStats', 'dbStats', 'serverStatus', 'ping', 'hello', 'isMaster', 'buildInfo', 'explain', 'explain', 'insert',
  'update', 'delete', 'findAndModify', 'createIndexes', 'dropIndexes', 'create', 'create', 'drop', 'eval', 'mapReduce', 'shutdown',
  'dropDatabase', 'getMore', 'killCursors', 'applyOps', 'collMod', 'replSetGetStatus', 'ReplSetFoo', 'bulkWrite', 'createUser',
  'renameCollection', 'Find', 'FIND', 'Create', 'INSERT', 'getmore', 'GetParameter', 'constructor', 'prototype', '__proto__', '1',
  '', 'a b', 'x_1', 'é', 'findé', `a${'b'.repeat(63)}`, `a${'b'.repeat(64)}`, '$where'];
const KEYS = ['$where', '$function', '$accumulator', '$out', '$merge', '$code', '$scope', '$currentOp', '$listSessions',
  '$listLocalSessions', '$changeStream', '$lookup', '$graphLookup', '$unionWith', '$match', 'viewOn', 'pipeline', 'filter', 'x',
  'limit', 'batchSize', 'singleBatch', 'maxTimeMS', 'cursor', 'lsid', 'txnNumber', 'autocommit', 'startTransaction', '$db',
  '$readPreference', '__proto__', 'a\u0000', '$Where', '$OUT', 'where', '1', '0', '10', 'constructor', 'explain', 'find'];
const COLLECTIONS = ['orders', 'orders', 'users', 'a.b', '$cmd', '*', '...', 'a b', 'a\u00a0b', 'a\u0001', '', 'é', '\u{1f600}',
  'x'.repeat(255), 'x'.repeat(256), '\u{1f600}'.repeat(255), '-x', 'regex(x)', '+key:$out', 'a\u2028b', 'a\ufeffb', 'a\u200bb'];
const NUMBERS = ['0', '1', '5', '100', '101', '-1', '-0', '1.0', '1.5', '1e2', '1E+2', '100000', '58999', '59000', '59001',
  '9007199254740993', '1e21', '0.0000001', '123456789012345678901234567890'];

// A JSON string with some of its characters written as escapes.
const string = (text) => `"${[...text].map((c) => {
  if (chance(0.06)) return [...Array(c.length).keys()].map((i) => `\\u${c.charCodeAt(i).toString(16).padStart(4, '0')}`).join('');
  if (c === '/' && chance(0.3)) return '\\/';
  return JSON.stringify(c).slice(1, -1);
}).join('')}"`;
const space = () => (chance(0.05) ? pick([' ', '\n', '\t', '\r\n  ']) : '');
const object = (pairs) => `{${space()}${pairs.map(([k, v]) => `${string(k)}:${space()}${v}`).join(`,${space()}`)}}`;
const list = (items) => `[${items.join(',')}]`;

function value(depth) {
  const r = random();
  if (depth > 3 || r < 0.35) return pick([() => pick(NUMBERS), () => pick(['true', 'false', 'null']), () => string(pick(COLLECTIONS))])();
  if (r < 0.55) return list(some(0, 3, () => value(depth + 1)));
  return object(some(0, 3, () => [pick(KEYS), value(depth + 1)]));
}
const deep = (n) => `${'{"a":'.repeat(n)}1${'}'.repeat(n)}`;

// Values with the keys of Extended JSON, which make no name of a collection: nested, in lists and twice.
const TYPE_KEYS = ['$numberLong', '$numberInt', '$numberDouble', '$numberDecimal', '$uuid', '$oid', '$symbol', '$binary', '$type',
  '$date', '$code', '$other', '$', '_bsontype', '_bsonType', '_BSONTYPE', ' $uuid', 'a$', '\uff04uuid', '$numberlong', '$numberLong ',
  '$NumberInt', 'a', 'user', '__proto__', '1'];
function typed(depth = 0) {
  if (depth < 2 && chance(0.12)) return list(some(0, 2, () => typed(depth + 1)));
  const pairs = some(chance(0.05) ? 0 : 1, chance(0.7) ? 1 : 3, () => [pick(TYPE_KEYS),
    depth < 2 && chance(0.2) ? typed(depth + 1) : value(2)]);
  if (chance(0.15) && pairs.length > 0) pairs.push([pick([pairs[0][0], pick(TYPE_KEYS)]), value(2)]);
  return object(pairs);
}

const stage = () => (chance(0.9) ? object([[pick(KEYS), value(1)]]) : pick([object([]), object([['a', '1'], ['b', '2']]), '1', '[]']));

function document(level = 0) {
  const name = pick(COMMANDS);
  const pairs = [];
  if (name === 'explain' && level < 2) pairs.push([name, chance(0.9) ? document(level + 1) : value(1)]);
  else pairs.push([name, chance(0.3) ? typed() : chance(0.75) ? string(pick(COLLECTIONS)) : value(1)]);
  if (name === 'aggregate' && chance(0.85)) pairs.push(['pipeline', chance(0.95) ? list(some(0, 3, stage)) : value(1)]);
  pairs.push(...some(0, chance(0.2) ? 4 : 1, () => [pick(KEYS), chance(0.1) ? deep(pick([17, 18, 19, 20, 21, 40])) : value(1)]));
  // A key of digits comes first in JavaScript, also written last; a second equal key replaces the value.
  if (chance(0.04)) pairs.push([pick(['1', '0', name]), chance(0.5) ? typed() : value(1)]);
  if (chance(0.05)) pairs.reverse();
  return object(pairs);
}

function call() {
  if (chance(0.02)) return pick(['null', '1', '"find"', '""', '[]', '[1]', '{}', '{"command":null}', '{"command":"find"}', '{"command":[]}',
    '{"command":{}}', '{"command":{"ping":1},"x":1}', '{"x":1}', '{"1":1,"command":{"ping":1}}', 'true',
    `{"command":{"find":"a","f":"${'x'.repeat(65536)}"}}`]);
  return `{${space()}"command":${space()}${document()}${chance(0.02) ? ',"timeout_seconds":1' : ''}}`;
}

const ENDINGS = ['$where', '$function', '$accumulator', '$out', '$merge', '$code', '$scope', '$currentOp', '$listSessions',
  '$listLocalSessions', '$changeStream', '$lookup', '$OUT', 'x', ''];
const ending = () => `${pick(['+key:', '+key:', '+key:', '+Key:', '+KEY:', 'key:'])}${pick(ENDINGS)}`;
const REGEX = ['regex(.*)', 'regex(find .*)', 'regex(find orders)', 'regex(aggregate (orders|users))', 'regex(\\S+ orders)',
  'regex(explain find .*)', 'regex(eval.*)', 'regex(create \\S+)', 'regex(getMore.*)', 'regex((?:drop )?orders)', 'regex(.*\\+key:.*)',
  'regex(find [+]KEY:x)', 'regex(', 'regex()'];
function rule(words) {
  if (chance(0.2)) return pick(REGEX);
  const picked = words.map((w) => (chance(0.25) ? pick(['*', 'other', '\\*']) : w));
  if (chance(0.2)) picked.push('...');
  if (chance(0.1)) picked.pop();
  if (chance(0.3)) picked.push(...some(1, 3, ending));
  if (chance(0.03)) return pick(['', '...', '*', '* ...', '+key:$out', 'find +key:$out x']);
  return picked.join(chance(0.05) ? '\u00a0' : ' ');
}

// The words that a rule would see in the call, so that rules often match it.
function wordsOf(input) {
  try {
    const d = input.command;
    const name = Object.keys(d)[0];
    if (name === 'explain') return ['explain', ...wordsOf({ command: d.explain })];
    return typeof d[name] === 'string' ? [name, d[name]] : [name];
  } catch {
    return ['find'];
  }
}

const JUNK = [null, true, false, 0, 1, 1.5, '', 'x', 'any', 'true', [], [1], {}, { length: 1 }];
const junk = () => structuredClone(pick(JUNK));
function fill(o, key, good, wrong = 0.08, missing = 0.08) {
  const r = random();
  if (r < missing) return;
  o[key] = r < missing + wrong ? junk() : good();
}
function target(words) {
  const t = {};
  const broken = chance(0.25);
  const wrong = broken ? 0.12 : 0;
  const missing = broken ? 0.1 : 0;
  fill(t, 'kind', () => 'mongodb', wrong, missing);
  fill(t, 'name', () => 'm', wrong, missing);
  fill(t, 'uriEnv', () => 'U', wrong, missing);
  fill(t, 'database', () => 'shop', wrong, missing);
  fill(t, 'writes', () => chance(0.5), wrong, missing);
  fill(t, 'joins', () => chance(0.4), wrong, missing);
  fill(t, 'description', () => pick(['', 'd']), wrong, missing);
  fill(t, 'allow', () => some(0, 4, () => rule(words)), wrong, missing);
  fill(t, 'block', () => (chance(0.8) ? [] : some(1, 2, () => rule(words))), wrong, missing);
  return t;
}

function entry() {
  const e = { name: 'm' };
  fill(e, 'uriEnv', () => pick(['U', 'MONGO_URI', 'PATH', 'x', 'KSPROXY_U']), 0.05, 0.05);
  fill(e, 'database', () => pick(['shop', 'a.b', 'a b', 'a/b', '', 'é', 'x'.repeat(63), 'x'.repeat(64), '\u{1f600}'.repeat(63),
    'a\u0001', 'a\u00a0b', 'a$b', 'a\\b', 'a"b', 'a|b', 'a?b', '*']), 0.05, 0.05);
  fill(e, 'writes', () => chance(0.5), 0.05, 0.5);
  fill(e, 'joins', () => chance(0.5), 0.05, 0.5);
  fill(e, 'allow', () => (chance(0.05) ? 'any' : some(0, 3, () => (chance(0.05) ? junk() : rule(pick([['find', 'orders'], ['find']]))))), 0.05, 0.1);
  fill(e, 'block', () => some(0, 3, () => (chance(0.05) ? junk() : rule(['find', 'orders']))), 0.04, 0.5);
  fill(e, 'description', () => 'd', 0, 0.6);
  if (chance(0.03)) e[pick(['host', 'uri', 'tunnel', 'program'])] = 'x';
  if (chance(0.04)) e.review = pick(['r1', 'none', true, {}]);
  return e;
}

const URI_PARTS = ['mongodb://', 'mongodb://', 'mongodb+srv://', 'MongoDB://', 'http://', '//', ':', '/', '/', '@', '@', '?', '?', '&',
  '&', '=', '=', '#', ',', 'u', 'p', 'pw', 'h', 'db1', 'db2', '27017', '[::1]', '[', ']', '.sock', '.SOCK', '%40', '%2F', '%2C', '%3A',
  '%', '%zz', '%C3%A9', '%C3', '%ED%A0%80', '%00', '+', ' ', 'é', 'password', 'PassWord', 'tlsCertificateKeyFilePassword', 'tls',
  'TLS', 'ssl', 't%6Cs', '%74ls', 'loadBalanced', 'proxyHost', 'directConnection', 'directconnection', 'direct%43onnection',
  'serverSelectionTimeoutMS', 'authMechanismProperties', 'AUTHMECHANISMPROPERTIES', 'AWS_SESSION_TOKEN:', 'x_password:', 'token',
  'SERVICE_NAME:', '\ufeff', '%EF%BB%BF', '\u0130', '\u212a', '"', '\\', '\n'];
const uri = () => (chance(0.8) ? pick(['mongodb://', 'mongodb://', 'mongodb+srv://']) : '') + some(0, 14, () => pick(URI_PARTS)).join('');

const reviewers = { r1: { baseUrl: 'http://127.0.0.1:1/v1', model: 'm' } };
const answer = (f) => {
  try {
    const got = f();
    return { want: got === undefined ? null : got };
  } catch (err) {
    return { threw: String(err.message) };
  }
};

const lines = [];
for (let i = 0; i < Number(countText); i += 1) {
  const which = random();
  let line;
  if (which < 0.72) {
    const text = call();
    const input = JSON.parse(text);
    const t = target(wordsOf(input));
    const raw = [JSON.stringify(t), text];
    const marking = chance(0.25);
    const run = () => kind.decide(JSON.parse(raw[0]), JSON.parse(text));
    line = { f: 'decide', raw, marked: marking, ...answer(marking ? () => marked(run) : run) };
    // What is sent to mongosh for a call that is allowed.
    if (line.want?.allowed === true) {
      line.timeout = pick([60000, 1000, 1001, 2000, 500, 600000]);
      line.sent = JSON.stringify(boundCommand(readCommand(JSON.parse(text)), line.timeout));
    }
  } else if (which < 0.82) {
    const raw = [JSON.stringify(entry())];
    line = { f: 'validate', raw, ...answer(() => kind.validate(JSON.parse(raw[0]), 'mongodb "m"', { reviewers, seenPorts: new Set() })) };
  } else if (which < 0.92) {
    const raw = [JSON.stringify(uri())];
    const text = JSON.parse(raw[0]);
    const target_ = { kind: 'mongodb', name: 'm', uriEnv: 'U' };
    const secrets = { U: text };
    const got = {
      parts: passwordParts(text),
      pieces: uriPieces(text),
      hidden: kind.hiddenForms(target_, secrets),
      problem: kind.valueProblem(target_, secrets),
      to: kind.tunnelTo(target_, secrets),
    };
    if (got.to.error === undefined) got.through = throughTunnel(text, '127.0.0.1:50001');
    if (got.pieces !== null) got.address = serviceAddress(text);
    line = { f: 'uri', raw, want: got };
  } else {
    const t = target(pick([['find', 'orders'], ['aggregate', 'x'], ['ping'], ['explain', 'find', 'a']]));
    const raw = [JSON.stringify(t), JSON.stringify(chance(0.5))];
    const [a, c] = raw.map((text) => JSON.parse(text));
    const f = pick(['record', 'openingMessage', 'agentSection', 'secrets', 'ruleWarnings', 'ruleWarnings']);
    const calls = {
      record: () => kind.record({ target: a, program: '/usr/bin/mongosh' }, { reviewed: c }),
      openingMessage: () => kind.openingMessage(a),
      agentSection: () => kind.agentSection(a),
      secrets: () => kind.secrets(a),
      ruleWarnings: () => kind.ruleWarnings(a),
    };
    line = { f, raw, ...answer(calls[f]) };
  }
  lines.push(JSON.stringify(line));
}
const data = `${lines.join('\n')}\n`;
fs.writeFileSync(out, out.endsWith('.gz') ? zlib.gzipSync(data, { level: 9 }) : data);
