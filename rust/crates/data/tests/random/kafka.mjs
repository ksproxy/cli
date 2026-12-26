// Random calls of the kafka kind with what Node answers, for tests/kafka_random.rs:
//   node tests/random/kafka.mjs OUT.jsonl[.gz] SEED COUNT
// The targets are often broken: each field missing or of a wrong type, as in a session file that was edited by hand.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';
import kind from '../../../../../src/kinds/kafka/index.js';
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

// The clients that stand in the bin folder of the run.
const CLIENTS = ['kafka-topics', 'kafka-consumer-groups.sh', 'kafka-configs', 'kafka-acls.sh', 'kafka-console-consumer',
  'kafka-reassign-partitions.sh', 'kafka-x', 'kafka-123', 'kafka-constructor'];
const FOLDER = { bins: CLIENTS.map((name) => `bin/${name}`) };
const base = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'ksp-kafka-random-of-the-data-part-')));
fs.mkdirSync(path.join(base, 'bin'));
for (const file of FOLDER.bins) fs.writeFileSync(path.join(base, file), '#!/bin/sh\n', { mode: 0o755 });
process.env.HOME = `${base}/home`;
const here = (text) => text.replaceAll('@B', base);
const back = (text) => text.replaceAll(base, '@B');
const env = { KSPROXY_STATE_DIR: '@B/st', KSPROXY_CONFIG_DIR: '@B/cfg', HOME: '@B', PATH: '@B/bin' };

const FIRST = ['topics', 'groups', 'configs', 'acls', 'log-dirs', 'broker-api-versions', 'console-consumer', 'reassign-partitions', 'x',
  '123', 'constructor', '__proto__', 'Topics', 'kafka-topics', 'none', 'console-producer', '-x', 'a_b'];
const OPTIONS = ['bootstrap-server', 'bootstrap-controller', 'broker-list', 'command-config', 'config', 'config-file', 'zookeeper',
  'admin.config', 'consumer.config', 'consumer-property', 'producer-props', 'property', 'command-property', 'add-config-file',
  'offsets-file', 'from-file', 'files', 'truststore', 'keystore', 'path-to-json-file', 'topics-to-move-json-file', 'topic', 'group',
  'partition', 'partitions', 'max-messages', 'from-beginning', 'timeout-ms', 'replication-factor', 'entity-name', 'entity-type',
  'formatter', 'consumer', 'producer', 'authorizer', 'broker', 'offsets', 'principal', 'create', 'delete', 'alter', 'add', 'remove',
  'add-config', 'delete-config', 'reset-offsets', 'execute', 'force', 'to-latest', 'by-duration', 'describe', 'all', 'list',
  'entity-default', 'x-file', 'myprops', 'xconfigx'];
function option() {
  let name = pick(OPTIONS);
  if (chance(0.3)) name = name.slice(0, Math.floor(random() * name.length));
  if (chance(0.05)) name += pick(['x', '-', '.a', 'file']);
  if (chance(0.08)) name = name.toUpperCase();
  if (chance(0.01)) name = name.replace('k', '\u212a').replace('i', '\u0130');
  const dashes = pick(['--', '--', '--', '-', '---', '']);
  return `${dashes}${name}${chance(0.1) ? `=${value()}` : ''}`;
}
const VALUES = ['a', 'x=y', '/etc/x', './x', '~/x', 'a/b', 'a/../b', '..', '@f', 'k=/x', 'k=../x', '-1', '*', 'h:9092', '1', 'é', 'a"b',
  'x.sh', 'a=b=/c'];
const value = () => pick(VALUES);
const command = () => {
  if (chance(0.02)) return pick([1, null, true, ['topics'], {}, '', '  ', 'a'.repeat(4097), 'a\nb']);
  const words = [chance(0.92) ? pick(FIRST) : option(), ...some(0, 5, () => (chance(0.62) ? option() : value()))];
  return words.join(chance(0.95) ? ' ' : ' \t ');
};

const REGEX = ['regex(.*)', 'regex(topics .*)', 'regex(topics --delete --topic \\S+)', 'regex(topics --config \\S+)',
  'regex(topics --config=a \\S+)', 'regex(groups --offsets-file \\S+)', 'regex(configs --add-config \\S+ \\S+)',
  'regex(\\S+ --config \\S+)', 'regex(topics --bootstrap-server \\S+)', 'regex(console-consumer .*)', 'regex([a-z-]+ --topic \\S+)',
  'regex(topics (--list|--describe))', 'regex(topics( --create)? .*)', 'regex(x --force)', 'regex(topics --zoo\\.x \\S+)',
  'regex(acls --command-property \\S+)', 'regex(', 'regex()'];
function rule(words) {
  if (chance(0.3)) return pick(REGEX);
  const picked = words.map((w) => (chance(0.25) ? pick(['*', 'other', '\\*']) : w));
  if (chance(0.3)) picked.push('...');
  if (chance(0.1)) picked.pop();
  if (chance(0.04)) return pick(['', '...', '*', '* ...', 'kafka-topics --list', 'Topics x', '-x']);
  return picked.join(' ');
}

const JUNK = [null, true, false, 0, 1, 1.5, '', 'x', 'any', 'topics', [], [1], {}, { length: 1 }, { topics: 1 }];
const junk = () => structuredClone(pick(JUNK));
function fill(object, key, good, wrong = 0.08, missing = 0.08) {
  const r = random();
  if (r < missing) return;
  object[key] = r < missing + wrong ? junk() : good();
}

const PROGRAMS = { topics: '@B/bin/kafka-topics', groups: '@B/bin/kafka-consumer-groups.sh', configs: '@B/bin/kafka-configs' };
function target(words) {
  const t = {};
  const broken = chance(0.3);
  const wrong = broken ? 0.12 : 0;
  const missing = broken ? 0.1 : 0;
  fill(t, 'kind', () => 'kafka', wrong, missing);
  fill(t, 'name', () => 'k', wrong, missing);
  fill(t, 'bootstrap', () => 'kafka1:9092', wrong, missing);
  fill(t, 'clientConfig', () => pick([null, null, '@B/c.properties', 'env CLIENT_FILE']), wrong, missing);
  fill(t, 'binDir', () => pick([null, '@B/bin', '@B/none']), wrong, missing);
  fill(t, 'writes', () => chance(0.5), wrong, missing);
  fill(t, 'description', () => pick(['', 'd']), wrong, missing);
  fill(t, 'allow', () => some(0, 4, () => rule(words)), wrong, missing);
  fill(t, 'block', () => (chance(0.75) ? [] : some(1, 2, () => rule(words))), wrong, missing);
  fill(t, 'programs', () => (chance(0.7) ? PROGRAMS : { topics: '@B/bin/kafka-topics', 'console-consumer': '@B/bin/kafka-console-consumer' }),
    wrong, missing);
  return t;
}

const HOSTS = ['kafka1:9092', 'a:1,b:65535', 'a:65536', 'a:0', 'a:01', '-a:1', 'a_b:1', 'a:1,', ',a:1', '[::1]:9092', '192.0.2.7:9092',
  '.a:1', 'a.:1', 'a:1 ', `${'a'.repeat(253)}:1`, `${'a'.repeat(254)}:1`, 'é:1', 'a:123456', 'a:1:2'];
const PATHS = ['/opt/kafka/bin', '~/x', '/a//b/../c/', 'rel/x', '', '/', '~', '/x\u0001'];
function entry() {
  const e = { name: 'k' };
  fill(e, 'bootstrap', () => pick(HOSTS), 0.05, 0.05);
  fill(e, 'clientConfig', () => pick(PATHS), 0.05, 0.5);
  fill(e, 'binDir', () => pick(PATHS), 0.05, 0.5);
  fill(e, 'writes', () => chance(0.5), 0.05, 0.5);
  fill(e, 'allow', () => (chance(0.05) ? 'any' : some(0, 3, () => (chance(0.05) ? junk() : chance(0.1)
    ? pick(['regex((?=a)b)', 'regex([(?=]b)', 'regex((?<!a)b)', 'regex((?<n>a))']) : rule(['topics', '--list'])))), 0.04, 0.2);
  fill(e, 'block', () => some(0, 3, () => (chance(0.05) ? junk() : chance(0.2) ? pick(['cat x', 'a | b', 'regex(a|b)', 'Kafka-Topics x',
    'kafka-x y', '* x', '... x']) : rule(['topics', '--list']))), 0.04, 0.6);
  fill(e, 'description', () => 'd', 0, 0.6);
  if (chance(0.03)) e[pick(['program', 'programs', 'tunnel'])] = 'x';
  if (chance(0.04)) e.review = pick(['r1', 'none', true, {}]);
  return e;
}

// The lines of a .properties file with everything that Java reads in one way of its own.
const PIECES = ['password', 'ssl.key.password', 'Secret', 'TOKEN', 'user', 'sasl.jaas.config', '=', ':', ' ', '\t', '\f', '\\', '\\\\',
  '"', '\n', '\r', '\r\n', '#', '!', 'pw', 'p\u00e4ss', '\\u0041', '\\u00', '\\uD83D', '\\uDE00', '\\t', '\\n', '\\=', '\\"', ' = ',
  'password="', '" ;', 'Password = "a\\"b"', '\u2028', '\u00a0', '\ufeff', 'x', ''];
const propertiesText = () => some(0, 24, () => pick(PIECES)).join('');

const reviewers = { r1: { baseUrl: 'http://127.0.0.1:1/v1', model: 'm' } };
const answer = (f) => {
  try {
    const value = f();
    return { want: JSON.parse(back(JSON.stringify(value === undefined ? null : value))) };
  } catch (err) {
    return { threw: back(String(err.message)) };
  }
};

const lines = [JSON.stringify({ folder: FOLDER, length: Buffer.byteLength(base) })];
for (let i = 0; i < Number(countText); i += 1) {
  const which = random();
  let line;
  if (which < 0.74) {
    const input = command();
    const words = typeof input === 'string' ? input.split(/[ \t]+/).filter(Boolean) : [];
    const raw = [JSON.stringify(target(words.length > 0 ? words : ['topics'])), JSON.stringify(input), JSON.stringify(env)];
    const [t, c, e] = raw.map((text) => JSON.parse(here(text)));
    const marking = chance(0.25);
    const run = () => kind.decide(t, c, e);
    line = { f: 'decide', raw, marked: marking, ...answer(marking ? () => marked(run) : run) };
  } else if (which < 0.87) {
    const raw = [JSON.stringify(entry())];
    line = { f: 'validate', raw, ...answer(() => kind.validate(JSON.parse(raw[0]), 'kafka "k"', { reviewers, seenPorts: new Set() })) };
  } else if (which < 0.93) {
    const text = propertiesText();
    const file = path.join(base, 'c.properties');
    fs.writeFileSync(file, text);
    line = { f: 'hiddenNow', raw: [JSON.stringify(text)], ...answer(() => kind.hiddenNow({ target: { clientConfig: file } })) };
  } else {
    const t = target(['topics', '--list']);
    const raw = [JSON.stringify(t), JSON.stringify(chance(0.5))];
    const [a, c] = raw.map((text) => JSON.parse(here(text)));
    const f = pick(['record', 'openingMessage', 'agentSection', 'secrets', 'ruleWarnings', 'ruleWarnings', 'forCheck']);
    const calls = {
      record: () => kind.record({ target: a, programs: a.programs }, { reviewed: c }),
      openingMessage: () => kind.openingMessage(a),
      agentSection: () => kind.agentSection(a),
      secrets: () => kind.secrets(a),
      ruleWarnings: () => kind.ruleWarnings(a),
      forCheck: () => kind.forCheck(a, { env: JSON.parse(here(JSON.stringify(env))) }),
    };
    line = { f, raw, ...answer(calls[f]) };
  }
  lines.push(JSON.stringify(line));
}
fs.rmSync(base, { recursive: true, force: true });
const data = `${lines.join('\n')}\n`;
fs.writeFileSync(out, out.endsWith('.gz') ? zlib.gzipSync(data, { level: 9 }) : data);
