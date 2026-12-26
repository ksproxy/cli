// Random calls of the redis kind with what Node answers, for tests/redis_random.rs:
//   node tests/random/redis.mjs OUT.jsonl[.gz] SEED COUNT
// The targets are often broken: each field missing or of a wrong type, as in a session file that was edited by hand.
import fs from 'node:fs';
import zlib from 'node:zlib';
import kind from '../../../../../src/kinds/redis/index.js';
import { marked } from '../../../../../src/rules/allowlist.js';

// The committed redis-kind.jsonl.gz is made with the seed and count given here: node redis.mjs redis-kind.jsonl.gz
const [out, seedText = 'seed-1', countText = '5000'] = process.argv.slice(2);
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

const NAMES = ['GET', 'get', 'Get', 'SET', 'CONFIG', 'config', 'ACL', 'CLIENT', 'CLUSTER', 'XREAD', 'EVAL', 'FLUSHALL', 'flushdb', 'SYNC',
  'PSYNC', 'REPLCONF', 'BLPOP', 'AUTH', 'KEYS', 'PING', 'ﬂushall', 'ſet'];
const ARGS = ['k', 'user:1', 'GET', 'get', 'SET', 'REPLY', 'OFF', 'ACK', 'BLOCK', 'block', '0', 'STREAMS', 'requirepass', 'maxmemory',
  '*', 'd*', '-x', '--force', '"a"', 'é', 'İ', 'a b', '\\', 'x\u0001', ' ', '[a]', 'WHOAMI', 'INFO', 'ID'];
const command = () => {
  if (chance(0.03)) return pick([1, null, true, ['GET'], {}, '', '  ', `GET ${'a'.repeat(4094)}`, some(65, 65, () => 'a').join(' ')]);
  return [pick(NAMES), ...some(0, 4, () => pick(ARGS))].join(chance(0.9) ? ' ' : '\t ');
};

const REGEX = ['regex(.*)', 'regex(GET .*)', 'regex(get .*)', 'regex((?:FLUSHDB )?.*)', 'regex(.*|FLUSHDB)', 'regex(CONFIG GET requirepass)',
  'regex(CONFIG \\S+ \\S+)', 'regex(SET \\S+ "a")', 'regex(XREAD BLOCK \\S+ .*)', 'regex(SYNC)', 'regex(PSYNC .*)', 'regex([A-Z]+ k)',
  'regex(^GET k$)', 'regex(ACL (WHOAMI|LIST))', 'regex(flush.*)', 'regex(', 'regex()', 'regex(a{2)', 'regex((?=GET).*)'];
function rule(words) {
  if (chance(0.25)) return pick(REGEX);
  const picked = words.map((w) => (chance(0.3) ? pick(['*', '\\*', 'other']) : chance(0.3) ? w.toLowerCase() : w));
  if (chance(0.3)) picked.push('...');
  if (chance(0.1)) picked.pop();
  if (chance(0.04)) return pick(['', '...', '*', '* ...', 'a*b']);
  return picked.join(' ');
}

const JUNK = [null, true, false, 0, 1, -1, 1.5, 70000, '', 'x', 'any', '6379', '0', [], [1], ['a'], [null], {}, { length: 1 }];
const junk = () => structuredClone(pick(JUNK));
const HOSTS = ['cache', 'cache.example.com', '192.0.2.7', '::1', '2001:db8::5', 'fe80::1%eth0', '-x', 'a b', 'u@h', 'h_x', '999.1.1.1'];
const ENVS = ['U', 'P', 'REDIS_PASSWORD', 'PATH', 'lower', 'KSPROXY_X', ''];
function uri() {
  const scheme = pick(['redis', 'redis', 'rediss', 'http', 'REDIS', 'redis+tls']);
  const login = pick(['', '', ':pw@', 'u:pw@', 'u@', 'default:p%40ss@', 'u:p w@', '%zz:pw@', 'a:b@c@']);
  const host = pick(['redis1', 'cache.example.com', '[::1]', '192.0.2.7', '', 'a,b', 'h_x', '-h']);
  const port = pick(['', '', ':6380', ':0', ':70000', ':x']);
  const path = pick(['', '', '/', '/3', '/65536', '/1e2', '/x']);
  const query = pick(['', '', '', '?tls=true', '?ssl=false', '?ssl=maybe', '?connect_timeout=5&x=1', '?db=2', '#x']);
  return `${scheme}://${login}${host}${port}${path}${query}`;
}

// A field of an entry or a target: what it should be, something else, or nothing.
function fill(object, key, good, wrong = 0.08, missing = 0.08) {
  const r = random();
  if (r < missing) return;
  object[key] = r < missing + wrong ? junk() : good();
}

function entry() {
  const e = {};
  const uriForm = chance(0.25);
  fill(e, 'name', () => 'c', 0, 0);
  if (uriForm) {
    fill(e, 'uriEnv', () => pick(['SHOP_CACHE_URI', 'SHOP_CACHE_URI', 'P', 'U', 'PATH', 'x']), 0.05, 0);
    if (chance(0.05)) e.host = pick(HOSTS);
    if (chance(0.05)) e.port = 6379;
  } else {
    fill(e, 'host', () => pick(HOSTS));
    fill(e, 'port', () => pick([1, 6379, 65535, 0, 65536, 6379.0, 1.5, '6379']), 0.08, 0.5);
  }
  fill(e, 'tls', () => chance(0.5), 0.05, 0.6);
  fill(e, 'db', () => pick([0, 2, 65535, 65536, -1, -0]), 0.08, 0.6);
  fill(e, 'userEnv', () => pick(ENVS), 0.05, 0.7);
  fill(e, 'passwordEnv', () => pick(ENVS), 0.05, 0.5);
  fill(e, 'description', () => 'd', 0, 0.6);
  fill(e, 'allow', () => (chance(0.2) ? 'any' : some(0, 3, () => (chance(0.05) ? junk() : rule(['GET', 'k'])))), 0.04, 0.3);
  fill(e, 'block', () => some(0, 2, () => (chance(0.05) ? junk() : rule(['GET', 'k']))), 0.04, 0.7);
  if (chance(0.03)) e[pick(['password', 'url', 'tunnel', 'kind', 'tlsNamed'])] = 'x';
  if (chance(0.03)) e.review = pick(['r1', 'none', true, {}]);
  return e;
}

// A target as a session file may hold it.
function target(words) {
  const t = {};
  const broken = chance(0.5);
  const wrong = broken ? 0.12 : 0;
  const missing = broken ? 0.1 : 0;
  fill(t, 'kind', () => 'redis', wrong, missing);
  fill(t, 'name', () => 'cache', wrong, missing);
  fill(t, 'host', () => pick(HOSTS), wrong, missing);
  fill(t, 'port', () => pick([6379, 1]), wrong, missing);
  fill(t, 'tls', () => chance(0.5), wrong, missing);
  fill(t, 'db', () => pick([0, 0, 2]), wrong, missing);
  fill(t, 'userEnv', () => pick(['U', null, null]), wrong, missing);
  fill(t, 'passwordEnv', () => pick(['P', null]), wrong, missing);
  fill(t, 'description', () => pick(['', 'd']), wrong, missing);
  fill(t, 'allow', () => (chance(0.15) ? 'any' : some(0, 4, () => rule(words))), wrong, missing);
  fill(t, 'block', () => (chance(0.7) ? [] : some(1, 2, () => rule(words))), wrong, missing);
  fill(t, 'review', () => chance(0.5), wrong, 0.6);
  if (chance(0.12)) {
    fill(t, 'uriEnv', () => 'SHOP_CACHE_URI', wrong, 0);
    fill(t, 'tlsNamed', () => chance(0.3), wrong, missing);
    if (chance(0.8)) Object.assign(t, { host: null, port: null, userEnv: null, passwordEnv: null, db: pick([null, 1]) });
  }
  return t;
}

const reviewers = { r1: { baseUrl: 'http://127.0.0.1:1/v1', model: 'm' } };
const answer = (f) => {
  try {
    const value = f();
    return { want: value === undefined ? null : value };
  } catch (err) {
    return { threw: String(err.message) };
  }
};

const lines = [];
for (let i = 0; i < Number(countText); i += 1) {
  const which = random();
  let line;
  if (which < 0.72) {
    const input = command();
    const words = typeof input === 'string' ? input.split(/[ \t]+/).filter(Boolean) : [];
    const raw = [JSON.stringify(target(words.length > 0 ? words : ['GET', 'k'])), JSON.stringify(input)];
    const [t, c] = raw.map((text) => JSON.parse(text));
    const marking = chance(0.3);
    const run = () => kind.decide(t, c);
    line = { f: 'decide', raw, marked: marking, ...answer(marking ? () => marked(run) : run) };
  } else if (which < 0.86) {
    const raw = [JSON.stringify(entry())];
    line = { f: 'validate', raw, ...answer(() => kind.validate(JSON.parse(raw[0]), 'redis "c"', { reviewers, seenPorts: new Set() })) };
  } else {
    const t = target(['GET', 'k']);
    const secrets = {};
    if (chance(0.8)) secrets.SHOP_CACHE_URI = uri();
    if (chance(0.7)) secrets.U = pick(['default', 'u"\n', '']);
    if (chance(0.7)) secrets.P = pick(['pw', 'p"w\u0001', '']);
    const raw = [JSON.stringify(t), JSON.stringify(secrets), JSON.stringify(chance(0.5))];
    const [a, b, c] = raw.map((text) => JSON.parse(text));
    const f = pick(['record', 'openingMessage', 'agentSection', 'secrets', 'tunnelTo', 'valueProblem', 'ruleWarnings']);
    const calls = {
      record: () => kind.record({ target: a }, { reviewed: c }),
      openingMessage: () => kind.openingMessage(a),
      agentSection: () => kind.agentSection(a),
      secrets: () => kind.secrets(a),
      tunnelTo: () => kind.tunnelTo(a, b),
      valueProblem: () => kind.valueProblem(a, b),
      ruleWarnings: () => kind.ruleWarnings(a),
    };
    line = { f, raw, ...answer(calls[f]) };
  }
  lines.push(JSON.stringify(line));
}
const data = `${lines.join('\n')}\n`;
fs.writeFileSync(out, out.endsWith('.gz') ? zlib.gzipSync(data, { level: 9 }) : data);
