// Random inventory entries and targets of the kinds on the http engine, from raw JSON texts, with what the Node version
// answers for `validate`, `record` and the other functions of the kind that take them.
//
//   node entries.mjs KIND OUT.jsonl SEED COUNT        KIND: http, elasticsearch or rabbitmq
//
// Every line is {"f": the function, "a": [argument texts], "r": the answer as text} or "x", the message of a throw.
// "b" marks a target that was edited by hand after validate.
import fs from 'node:fs';
import { validateRule } from '../../../../../src/allowlist.js';

const [kindName, out, seedText = 'seed', countText = '4000'] = process.argv.slice(2);
const { default: kind } = await import(`../../../../../src/kinds/${kindName}/index.js`);

let state = [...`entries-${kindName}-${seedText}`].reduce((h, c) => Math.imul(h ^ c.charCodeAt(0), 16777619) >>> 0, 2166136261);
const random = () => {
  state = (state + 0x6d2b79f5) >>> 0;
  let t = state;
  t = Math.imul(t ^ (t >>> 15), t | 1);
  t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};
const chance = (p) => random() < p;
const below = (n) => Math.floor(random() * n);
const pick = (list) => list[below(list.length)];
const some = (make, max) => Array.from({ length: below(max + 1) }, make);

const JUNK = [null, true, false, 0, 1, -1, 1.5, 1e21, '', 'x', ' ', 'any', [], ['x'], [null], [5], [['x']], {}, { a: 1 }, { '1': 'x', '0': 'y' }, 'é😀', 'a\nb', 'x'.repeat(300)];
const junk = () => pick(JUNK);
const or = (p, make) => (chance(p) ? junk() : make());

const HOSTS = ['web1.example.com', 'WEB1.Example.COM', 'localhost', '127.0.0.1', '[::1]', '192.0.2.7', '0x7f.1', 'xn--nxasmq6b.example.com',
  'é.example.com', 'web1.example.com.', 'a_b.example.com', '%77eb1.example.com', 'web1.example.com%2F', '[::ffff:192.0.2.1]', '0', ''];
const PATH_PIECES = ['api', 'base', 'ghp_MARKERbase1234567', 'sk-live-0123456789abcdef', 'T0123ABCD', 'B0123ABCD', 'abcdefghijklmnopqrstuvwx',
  'hooks', 'services', 'bot123456:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA', '..', '.', '%2e', 'a b', 'é', '{x}', 'a%2Fb', 'token', ''];
function url() {
  const r = random();
  if (r < 0.04) return pick(['', 'web1.example.com', '/x', 'ftp://web1.example.com/', 'http://', 'https://user@web1.example.com/',
    'https://:pw@web1.example.com/', 'https://web1.example.com/?a=1', 'https://web1.example.com/#f', 'https://web1.example.com/?',
    'mailto:x@example.com', 'https://web1.example.com:65536/', 'https://exa mple.com/', 'file:///etc/x']);
  const scheme = pick(['https://', 'https://', 'https://', 'http://', 'HTTP://', ' https://', 'https:', 'https:\\\\', 'http:/']);
  const port = chance(0.25) ? `:${pick(['1', '80', '443', '8080', '9200', '15671', '65535', '00080', ''])}` : '';
  const path = some(() => pick(PATH_PIECES), 3).map((p) => `/${p}`).join('');
  return `${scheme}${pick(HOSTS)}${port}${path}${chance(0.3) ? '/' : ''}${chance(0.02) ? pick(['\n', ' ', '\t']) : ''}`;
}

const VARS = ['API_TOKEN', 'A', 'B_2', 'MQ_PASSWORD', 'KSPROXY_X', 'PATH', 'HOME', 'lower', '1A', 'A-B', '', 'X'.repeat(70), 'SSH_AUTH_SOCK'];
const variable = () => or(0.06, () => (chance(0.8) ? pick(VARS.slice(0, 4)) : pick(VARS)));
const HEADER_NAMES = ['X-Key', 'x-key', 'Accept', 'accept', 'Host', 'Authorization', 'Cookie', 'Content-Type', 'X-Forwarded-For', 'Origin', 'Referer',
  'mcp-session-id', 'X-HTTP-Method-Override', 'Range', 'TE', 'Proxy-Authorization', 'Sec-Fetch-Mode', 'DD-API-KEY', 'X-Scope-OrgID', 'bad name',
  'é', '', 'a'.repeat(65), '__proto__', 'constructor', '1', 'User-Agent', 'Expect', 'Content-Length', 'Connection', 'Upgrade', 'Trailer'];
function object(make, max) {
  const made = {};
  for (let i = below(max + 1); i > 0; i -= 1) {
    const [name, value] = make();
    Object.defineProperty(made, name, { value, enumerable: true, configurable: true, writable: true });
  }
  return made;
}
const HEADER_VALUES = ['team1', 'a b', ' a', 'a ', '', 'é', 'a\nb', 'ghp_MARKER0123456789abcdefghij', 'Bearer abc', '0123456789abcdef0123456789abcdef', 'x'.repeat(257)];
const headers = () => or(0.1, () => object(() => [chance(0.7) ? pick(HEADER_NAMES.slice(0, 3).concat('X-Scope-OrgID', 'DD-API-KEY')) : pick(HEADER_NAMES), or(0.08, () => pick(HEADER_VALUES))], chance(0.02) ? 20 : 2));
const secretHeaders = () => or(0.1, () => object(() => [chance(0.7) ? pick(['X-Key', 'DD-API-KEY', 'x-key']) : pick(HEADER_NAMES), variable()], 2));

const SCHEMES = ['', 'GenieKey', 'Token token=', 'ApiKey', 'Bearer', 'bearer', 'BASIC', 'Basic x=', 'constructor', '__proto__', 'toString', 'a b', 'a  b=', 'a=', 'a b=c', '-', 'a'.repeat(32), 'a'.repeat(33), 'é', 'Key1', 'hasOwnProperty', 'valueOf'];
function auth() {
  return or(0.08, () => {
    const made = {};
    const form = below(4);
    if (form === 0) made.bearerEnv = variable();
    if (form === 1) {
      made.basicUserEnv = variable();
      made.basicPasswordEnv = variable();
    }
    if (form === 2) {
      made.headerName = or(0.05, () => pick(HEADER_NAMES));
      made.headerEnv = variable();
    }
    if (form === 3) {
      made.scheme = or(0.05, () => pick(SCHEMES));
      made.tokenEnv = variable();
    }
    if (chance(0.03)) made[pick(['bearerEnv', 'extra', 'scheme', 'headerName', 'tokenEnv'])] = variable();
    if (chance(0.02)) delete made[Object.keys(made)[0]];
    return made;
  });
}

const RULES = ['GET /api', 'GET /api/*', 'POST /x +body', 'GET /...', 'GET /x +query:_method', 'POST /x +body +key:script', 'GET /x +key:y',
  'DELETE /api/queues/%2F/*', 'regex(GET .*)', 'regex((a+)+)', 'regex(', 'regex(get /x)', 'GET  /x', 'get /x', 'GET x', 'CONNECT /x', 'GET /a;b', 'GET /a/../b', '* /...',
  'regex(GET /api  /x)', 'regex(GET /api/x)', 'regex(POST /x +body)', 'regex(GET /x +key:y)', 'regex(GET /a%2fb)', '', 'GET /x +query:source'];
const rule = () => or(0.04, () => pick(RULES));
const rules = () => or(0.08, () => (chance(0.1) ? 'any' : some(rule, 3)));
const REVIEWERS = { main: { baseUrl: 'https://api.example.com/v1', model: 'm', keyEnv: 'K' } };
const review = () => or(0.15, () => ({
  reviewer: or(0.1, () => pick(['main', 'other'])),
  ...(chance(0.7) ? { policy: or(0.1, () => 'read only') } : {}),
  ...(chance(0.3) ? { accept: or(0.2, () => pick(['sure', 'likely'])) } : {}),
  ...(chance(0.05) ? { programs: ['ls'] } : {}),
}));

const address = () => or(0.04, url);
const description = () => or(0.3, () => pick(['dashboards', '', 'token ghp_MARKERbase1234567x', 'password=hunter2hunter2']));
const own = kindName === 'http'
  ? [['baseUrl', address], ['auth', auth], ['headers', headers], ['secretHeaders', secretHeaders]]
  : [['url', address], ['userEnv', variable], ['passwordEnv', variable], ['apiKeyEnv', variable]];
const RARE = new Set(['headers', 'secretHeaders', 'apiKeyEnv', 'block', 'review', 'description']);
const FIELDS = [['name', () => or(0.05, () => 'one')], ...own, ['description', description], ['allow', rules], ['block', rules], ['review', review]];

function entry() {
  const made = {};
  for (const [field, make] of FIELDS) {
    let p = RARE.has(field) ? 0.25 : 0.9;
    if (field === 'userEnv' || field === 'passwordEnv') p = 0.55;
    if (chance(p)) made[field] = make();
  }
  if (made.userEnv !== undefined && made.passwordEnv === undefined && chance(0.7)) made.passwordEnv = variable();
  if (chance(0.02)) made[pick(['kind', 'baseUrl', 'url', 'extra', 'tunnel', '__proto__'])] = junk();
  return made;
}

const SECRET_VALUES = ['abc', 'pw-MARKER-91c4', ' pad-MARKER-three ', 'a\r\nb', '', '   ', 'é', 'a:b', 'GenieKey abc', 'bearer abc', 'Token token=abc', 'a"b\\c/d', '\t', 'x'];
// Every variable has a value, as the core gives it.
const secretsFor = (names) => Object.fromEntries(names.map((n) => [n, pick(SECRET_VALUES)]));

const fd = fs.openSync(out, 'w');
let lines = [];
let made = 0;
const count = Number(countText);
function write(f, args, run, edited = false) {
  const line = { f, a: args.map((a) => JSON.stringify(a)), ...(edited ? { b: true } : {}) };
  // The arguments as both sides read them from the texts.
  const read = () => line.a.map((a) => JSON.parse(a));
  try {
    const result = run(...read());
    line.r = JSON.stringify(result === undefined ? null : result);
  } catch (err) {
    line.x = String(err.message);
  }
  lines.push(JSON.stringify(line));
  made += 1;
  if (lines.length >= 1000) {
    fs.writeSync(fd, `${lines.join('\n')}\n`);
    lines = [];
  }
}

// A target as validate gives it, or one that was edited.
function broken(target) {
  if (chance(0.5)) return target;
  const made_ = { ...target };
  const fields = ['name', 'baseUrl', 'auth', 'description', 'allow', 'block', 'headers', 'secretHeaders', 'review', 'kind'];
  for (let i = below(3); i >= 0; i -= 1) {
    const field = pick(fields);
    if (chance(0.4)) delete made_[field];
    else if (field === 'auth') made_.auth = auth();
    else if (field === 'baseUrl') made_.baseUrl = address();
    else made_[field] = junk();
  }
  return made_;
}

// Block rules of random patterns, for the warnings of a pattern that never matches where it writes something.
const TOKENS = ['(', ')', '(?:', '(?=', '(?!', '(?<=', '(?<n>', '(?i:', '(?-i:', '(?i-i:', '|', '^', '$', '.', '[a-z]', '[^/]', '[\\]]',
  '\\x41', '\\u0041', '\\cA', '\\k<n>', '\\d', '\\/', '\\+', '\\ ', '\\b', '{2}', '{0,}', '{00}', '{,2}', '{}', '{x', '*', '+', '?', '*?', 'a', 'b', 'body',
  'key:', 'query:', 'GET', 'get', 'Get', ' ', '  ', '/', '%2f', '%2F', '%', '2', 'f', 'F', '-', '_', '\ud83d\ude00', 'x/y'];
const START = ['', '', 'GET ', 'GET /api', 'POST /x', ' ', 'get /', '^', '(GET|PUT) ', 'DELETE /%', '(?:GET )', 'G'];
function pattern() {
  return `${pick(START)}${some(() => pick(TOKENS), 8).join('')}`;
}
let patterns = 0;
while (patterns < Number(countText) / 4) {
  const source = pattern();
  try {
    validateRule(`regex(${source})`);
  } catch {
    continue;
  }
  write('ruleWarnings', [{ kind: kindName, name: 'p', allow: [], block: [`regex(${source})`], baseUrl: 'https://web1.example.com/', auth: null }], (a) => kind.ruleWarnings(a));
  patterns += 1;
}

while (made < count) {
  const raw = entry();
  if (chance(0.01)) raw.description = 1e300;
  write('validate', [raw], (e) => kind.validate(e, `${kindName} "one"`, { reviewers: REVIEWERS, seenPorts: new Set() }));
  let target;
  try {
    target = kind.validate(JSON.parse(JSON.stringify(raw)), `${kindName} "one"`, { reviewers: REVIEWERS, seenPorts: new Set() });
  } catch {
    continue;
  }
  const t = broken(target);
  const edited = t !== target;
  const names = [t.auth?.bearerEnv, t.auth?.tokenEnv, t.auth?.headerEnv, t.auth?.basicUserEnv, t.auth?.basicPasswordEnv, t.auth?.apiKeyEnv,
    ...Object.values(t.secretHeaders ?? {})].filter((n) => typeof n === 'string');
  const secrets = secretsFor([...new Set(names)]);
  write('secrets', [t], (a) => kind.secrets(a), edited);
  write('ruleWarnings', [t], (a) => kind.ruleWarnings(a), edited);
  write('openingMessage', [t], (a) => kind.openingMessage(a), edited);
  write('record', [t, chance(0.5)], (a, reviewed) => kind.record({ kind: kindName, target: a }, { reviewed }), edited);
  write('tunnelTo', [t], (a) => kind.tunnelTo(a), edited);
  write('tunnelChecksCertificate', [t], (a) => kind.tunnelChecksCertificate(a), edited);
  write('hiddenNow', [t], (a) => kind.hiddenNow({ kind: kindName, target: a }), edited);
  write('valueProblem', [t, secrets], (a, s) => kind.valueProblem(a, s), edited);
  write('hiddenForms', [t, secrets], (a, s) => kind.hiddenForms(a, s), edited);
  let record;
  try {
    record = kind.record({ kind: kindName, target: t }, { reviewed: chance(0.5) });
  } catch {
    continue;
  }
  const section = broken(record);
  write('agentSection', [section], (a) => kind.agentSection(a), edited || section !== record);
  const listed = broken(record);
  write('decide', [listed, { method: pick(['GET', 'POST']), path: pick(['/x', '/api', '/api/x']), ...(chance(0.2) ? { body: {} } : {}) }], (a, i) => kind.decide(a, i), edited || listed !== record);
}
if (lines.length > 0) fs.writeSync(fd, `${lines.join('\n')}\n`);
fs.closeSync(fd);
