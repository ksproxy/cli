// Random inventory entries, targets (whole and broken) and statements for one SQL kind, with what the Node version
// answers. A line is [function, arguments as JSON texts, answer as a JSON text]; where Node throws, the answer is
// {"e": message}.
//
//   node kinds.mjs postgres|mysql|sqlite SEED COUNT > OUT.jsonl
import { once } from 'node:events';
import { marked } from '../../../../../src/rules/allowlist.js';

const [kindName, seedText = 'seed', countText = '1000'] = process.argv.slice(2);
// "~/" in an entry gives a folder that no machine has, which random_kinds.rs reads as its own home folder.
process.env.HOME = '/nonexistent-ks/home';
const { default: kind } = await import(`../../../../../src/kinds/${kindName}/index.js`);

let state = [...`${kindName} ${seedText}`].reduce((h, c) => Math.imul(h ^ c.charCodeAt(0), 16777619) >>> 0, 2166136261);
const random = () => {
  state = (state + 0x6d2b79f5) >>> 0;
  let t = state;
  t = Math.imul(t ^ (t >>> 15), t | 1);
  t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};
const chance = (p) => random() < p;
const pick = (list) => list[Math.floor(random() * list.length)];
const some = (list, max) => Array.from({ length: Math.floor(random() * (max + 1)) }, () => pick(list));
const many = (max) => 1 + Math.floor(random() * max);

// Statements of the words that the fixed lists and read-only look for.
const HEADS = ('select insert update delete merge truncate create alter drop grant revoke comment refresh replace rename '
  + 'vacuum analyze load restore deny batch with explain desc describe trace vexplain copy set reset do show kill call '
  + 'values table begin start commit end rollback lock unlock prepare execute use system source help handler install '
  + 'shutdown purge change stop flush xa listen notify checkpoint import cancel backup snapshot add remove assume exit '
  + 'admin plan query recommend binlog clone flashback traffic').split(' ');
const WORDS = ('extension language function procedure routine aggregate role user group database tablespace server '
  + 'subscription publication event foreign operator cast conversion transform access system trigger logfile instance '
  + 'resource service account authorization session_authorization default_transaction_read_only transaction_read_only '
  + 'characteristics transaction global persist persist_only password tx_read_only config binding max_execution_time '
  + 'max_statement_time statement for value next values data xml local infile low_priority outfile dumpfile into index '
  + 'directory program from to stdin stdout cancel or definer current_user current_role as view table temporary set '
  + 'analyze verbose format nothing if not exists on all shop orders id t').split(' ');
const CALLS = ['pg_sleep', 'pg_read_file', 'dblink', 'dblink_exec', 'set_config', 'lo_import', 'nextval', 'setval', 'sleep',
  'benchmark', 'load_file', 'sys_exec', 'get_lock', 'pg_advisory_lock', 'count', 'coalesce', 'cron.schedule', 'replace',
  '"pg_sleep"', '`sleep`', 'PG_LS_DIR', 'schedule', 'crosstab2'];
const MARKS = ['(', ')', '(', ')', ',', '.', '=', '*', '@', '@', '+', '-', ';', '?', '!', '<'];
const VALUES = ["'a'", "'file'", '1', '2.5', '"T"', '"program"', '`set`', "'x y'"];

// Shapes that the lists and read-only read with care; a slot takes any word.
const SHAPES = [
  'set statement $ = $ for $ $ $', 'set statement $ = next value for $ for select $', 'set statement $ = 1 for set statement $ = 2 for $ $',
  'set statement $ = ( $ ) for $ $', 'load data local infile $ into table $', 'load xml low_priority $ infile $', 'load data $ $ $ $',
  'set @ $ = $ , @ @ $ . $ = $', 'set @ @ $ = $', 'select next value for $', 'select next $ values from $', 'select next 1 $ $ values $',
  'select $ . nextval', 'select nextval ( $ )', 'select $ . setval ( $ , 1 )', 'select 1 into @ $', 'select 1 into $', 'create table $ data directory = $',
  'trace format = $ $ $', 'explain $ $ $', 'with $ as ( $ $ ) $ $', 'create definer = current_user ( ) $ $', 'copy ( $ ) to $', 'copy $ from $ $',
];

const SQLITE_HEADS = ('select insert update delete pragma attach detach vacuum create drop alter explain with values replace '
  + 'reindex analyze begin').split(' ');
const SQLITE_WORDS = ['fsdir', 'zipfile', 'sqlite_dbpage', 'bytecode', 'tables_used', 'sha3_query', 'pragma_optimize', "'fsdir'", '"zipfile"',
  '[sqlite_dbdata]', '`sqlite_dbptr`', "'SHA1_QUERY'", 'load_extension', 'readfile', 'writefile', 'edit', 'realpath', 'optimize', 'pragma',
  '=', '(', ')', 'into', 'from', 'where', 'as', 'name', 'main', 'table_info', 'journal_mode', "'x'", "'a''b'", '1', 't', '.', ',', 'query',
  'plan', 'attach', 'database', 'select', '*', '\n', '\n.', '.', 'tables', 'trace', 'x', "';'", 'go', '/', 'virtual', 'table', 'using'];

function sqliteStatement() {
  const words = [chance(0.12) ? '.' : pick(SQLITE_HEADS)];
  for (let i = many(8); i > 0; i -= 1) {
    if (chance(0.12)) words.push(pick(CALLS), '(');
    else words.push(pick(chance(0.7) ? SQLITE_WORDS : [...WORDS, ...VALUES, ...MARKS]));
  }
  if (chance(0.05)) words.unshift(pick(['.tables', ' .', '\n.', "select 'a\n.b'"]));
  const text = words.join(chance(0.95) ? ' ' : pick(['', '\n', '\r\n', '\t']));
  return chance(0.1) ? text.toUpperCase() : text;
}

// The forms of main 0.26.0: a name of the lists after a dot, with comments, quotes, line ends and dots around it.
const DOTTED = ['pg_sleep', 'pg_sleep_for', 'pg_read_file', 'PG_READ_FILE', 'pg_stat_file', 'dblink', 'dblink_hosts', 'crosstab_x',
  'lo_import', 'pg_advisory_lock', 'pg_try_advisory_x', 'schedule', 'SCHEDULE', 'unschedule', 'pg_file_settings', 'pg_read_x',
  'sleep', 'load_file', 'size', 'a', 'set_config', 'query_to_xml', 'ts_stat'];
const BEFORE_DOT = ['a', 't', '( a )', '(a)', '((a))', 'a[1]', 'x.y', 'cron.job', 'pg_catalog', '"T"', '`t`', "'x'", '1', '', ')', 'u&"a"'];
const AROUND = ['', '', ' ', ' ', '\n', '\r\n', '\r', '\t', '/* c */', '/*\n*/', '-- c\n', '#c\n', '/*!*/', '..', '"', '`', "'", '$$'];

function dottedName() {
  let name = pick(DOTTED);
  if (chance(0.2)) name = `"${name}"`;
  else if (chance(0.05)) name = `\`${name}\``;
  return `${pick(BEFORE_DOT)}${pick(AROUND)}.${pick(AROUND)}${name}`;
}

function dottedStatement() {
  const head = pick(['select', 'select', 'select', 'update t set x =', 'delete from', 'insert into t values (', 'explain select', 'show', 'select * from t where']);
  const names = Array.from({ length: many(3) }, () => dottedName() + pick(AROUND) + (chance(0.1) ? '(' : ''));
  return `${head} ${names.join(pick([', ', ' ', ' from ', ' = ', ' as ']))}${chance(0.3) ? ' from t' : ''}`;
}

// A line that the mysql client may take as its delimiter command.
function lineStatement() {
  const words = [];
  for (let i = many(7); i > 0; i -= 1) {
    words.push(chance(0.35) ? pick(['delimiter', 'Delimiter', 'delimiters', 'delimiter_x', 'delimite', 'costs', 'sandbox']) : pick(['select', '1', ',', 'from', 't', '//', "'", '"', '`', 'a']));
    words.push(pick(['', ' ', ' ', '\n', '\n', '\r\n', '\r', '\t', '\n ', ' \n', '; ', '-- x\n', '#\n', '/*\n*/']));
  }
  return (chance(0.3) ? pick([' ', '\n', '\t', '\r\n']) : '') + words.join(chance(0.7) ? '' : ' ');
}

function statement() {
  if (kindName === 'sqlite') return sqliteStatement();
  if (chance(0.12)) return dottedStatement();
  if (chance(kindName === 'mysql' ? 0.1 : 0.01)) return lineStatement();
  if (chance(0.25)) {
    const pool = () => pick([...HEADS, ...WORDS, ...VALUES, ...MARKS]);
    const words = pick(SHAPES).split(' ').map((w) => (w === '$' ? pool() : w));
    if (chance(0.2)) words.splice(many(words.length), 1);
    return words.join(' ');
  }
  const words = [pick(HEADS)];
  const length = many(9);
  for (let i = 1; i < length; i += 1) {
    const at = random();
    if (at < 0.45) words.push(pick(WORDS));
    else if (at < 0.55) words.push(pick(HEADS));
    else if (at < 0.67) words.push(pick(CALLS), '(');
    else if (at < 0.85) words.push(pick(MARKS));
    else words.push(pick(VALUES));
  }
  if (chance(0.03)) words.splice(Math.floor(random() * words.length), 0, pick(['--', '$$', '\\', "'", '/*', '#', 'é', '\n', '\u0001']));
  const text = words.join(' ');
  return chance(0.1) ? text.toUpperCase() : text;
}

const PATTERNS = ['.*', 'select .*', 'set .*', 'copy .*', 'select \\* from [a-z]+', 'drop table orders', 'create [a-z]+ .*',
  "select '[^']*'", '.* into .*', 'load data .*', 'show (tables|databases)', 'call [a-z_]+ \\( \\)', 'alter .* role .*'];

function ruleFor(words) {
  if (chance(0.12)) return `regex(${pick(PATTERNS)})`;
  if (chance(0.08)) return pick(['...', 'select ...', 'set ...', '* ...', 'select * from t', '\\$', '', 'select -- x', 'a ... b', 'regex([)']);
  const out = words.map((w) => {
    if (w === '*') return chance(0.7) ? '\\*' : '*';
    return chance(0.12) ? '*' : w;
  });
  if (chance(0.3)) out.splice(many(out.length), out.length, '...');
  return out.join(' ');
}

const JUNK = [null, 5, true, false, 'x', '', {}, [], [5], [null], { a: 1 }, ['select ...', 5]];
const broken = (target) => {
  for (const key of ['allow', 'block', 'readOnly', 'name', 'description', 'host', 'port', 'database', 'user', 'passwordEnv', 'tls',
    'caFile', 'client', 'family', 'server', 'program', 'review', 'kind', 'file', 'protected', 'onServer']) {
    if (chance(0.03)) delete target[key];
    else if (chance(0.03)) target[key] = pick(JUNK);
  }
  return target;
};

function targetFor(words) {
  const rules = () => [ruleFor(words), ...(chance(0.4) ? [ruleFor(words), ruleFor(statement().toLowerCase().split(' '))] : [])];
  if (kindName === 'sqlite') {
    const s = {
      kind: 'sqlite',
      name: 'shop',
      file: pick(['/srv/shop.db', '/srv/shop/data.db', '/nonexistent-ks/st/x.db', '/nonexistent-ks/cfg', '/srv', '/a.db']),
      readOnly: chance(0.7),
      description: pick(['', 'the shop']),
      allow: chance(0.95) ? rules() : [],
      block: chance(0.25) ? [ruleFor(words)] : [],
    };
    if (chance(0.5)) s.onServer = true;
    else if (chance(0.7)) s.protected = chance(0.5) ? ['/nonexistent-ks/st'] : [pick(['/srv/shop.db', '/srv/shop', '/srv/other', '/a.db/x'])];
    return s;
  }
  const t = {
    kind: kindName,
    name: 'shop',
    host: pick(['db1.example.com', 'certificate-db.internal', '2001:db8::5', '192.0.2.4']),
    port: pick([5432, 3306, 6432]),
    database: 'shop',
    user: 'agent_ro',
    passwordEnv: 'DB_PASSWORD',
    readOnly: chance(0.7),
    tls: pick(['prefer', 'require', 'verify']),
    caFile: chance(0.85) ? null : '/ca.pem',
    description: pick(['', 'the shop']),
    allow: chance(0.95) ? rules() : [],
    block: chance(0.25) ? [ruleFor(words)] : [],
  };
  if (kindName === 'mysql') t.client = pick(['mysql', 'mariadb']);
  if (chance(0.2)) t.server = pick(['questdb', 'cratedb', 'mysql', 'mariadb', 'tidb', 'vitess', 'postgres']);
  if (chance(0.2)) t.family = pick(['mysql', 'mariadb']);
  return t;
}

const ENTRY_VALUES = {
  name: ['shop'],
  host: ['db1.example.com', '192.0.2.4', '-h', 'a b', '', 'h'.repeat(254), 'DB1', '[::1]'],
  port: [5432, 1, 65535, 0, 65536, 5432.5, '5432', -1],
  database: ['shop', 's.h-o_p', '-x', '', 'x'.repeat(64), 'a b', 'é'],
  user: ['agent_ro', '-u', 'a b', ''],
  passwordEnv: ['DB_PASSWORD', 'PATH', 'lower', 'KSPROXY_X', ''],
  readOnly: [true, false, 'no', 0],
  tls: ['prefer', 'require', 'verify', 'off', ''],
  caFile: ['/etc/ca.pem', '~/ca.pem', 'ca.pem', '/a//b/../c/', '', 5],
  description: ['', 'd', null],
  allow: [['select ...'], 'any', [], ['select * from t'], ['select -- x'], ['regex(select .*)', 'a ... b'], [5], 'x'],
  block: [['delete ...'], [], ['$'], 'x'],
  client: ['mysql', 'mariadb', 'maria'],
  review: [{ reviewer: 'r1' }, {}],
  extra: [1],
  uriEnv: ['DB_URL', 'PATH', 'DB_PASSWORD'],
  userEnv: ['DB_USER', 'DB_PASSWORD', 'DB_PWD', 'lower'],
};

function entry() {
  if (kindName === 'sqlite') {
    const s = { name: 'shop', file: '/srv/shop.db', allow: ['select ...'] };
    for (const key of some(['file', 'readOnly', 'allow', 'block', 'description', 'review', 'extra', 'host', 'name'], 3)) {
      if (chance(0.3)) delete s[key];
      else s[key] = key === 'file' ? pick(['/srv/a.db', 'a.db', '/a/../b', '/a b', '~/x.db', '/a;b', '/é', 5, '/', '/srv/.hidden/x-y_z.db'])
        : pick(ENTRY_VALUES[key]);
    }
    return s;
  }
  const e = {
    name: 'shop', host: 'db1.example.com', database: 'shop', user: 'agent_ro', passwordEnv: 'DB_PASSWORD', allow: ['select ...'],
  };
  if (chance(0.25)) {
    e.uriEnv = 'DB_URL';
    delete e.host;
    if (chance(0.6)) delete e.user;
    if (chance(0.5)) delete e.passwordEnv;
    if (chance(0.6)) delete e.database;
  } else if (chance(0.2)) {
    e.userEnv = 'DB_USER';
    delete e.user;
  }
  for (const key of some(Object.keys(ENTRY_VALUES), 3)) {
    if (chance(0.3)) delete e[key];
    else e[key] = pick(ENTRY_VALUES[key]);
  }
  return e;
}

const reviewers = { r1: { name: 'r1', baseUrl: 'https://review.example.com/v1/', model: 'm', keyEnv: null, timeoutSeconds: 10, maxCalls: 200 } };

let pending = [];
function add(f, args, run) {
  let answer;
  try {
    const value = run();
    answer = value === undefined ? {} : { r: value };
  } catch (err) {
    answer = { e: err.message };
  }
  pending.push(JSON.stringify([f, args.map((a) => JSON.stringify(a)), JSON.stringify(answer)]));
}

const env = { KSPROXY_STATE_DIR: '/nonexistent-ks/st', KSPROXY_CONFIG_DIR: '/nonexistent-ks/cfg' };
const sqlite = kindName === 'sqlite';
for (let n = 0; n < Number(countText); n += 1) {
  const input = statement();
  const words = input.toLowerCase().split(' ');
  const whole = targetFor(words);
  const target = JSON.parse(JSON.stringify(chance(0.15) ? broken({ ...whole }) : whole));
  const given = sqlite ? [target, input, env] : [target, input];
  add('decide', given, () => kind.decide(target, input, env));
  if (chance(0.1)) add('markedDecide', given, () => marked(() => kind.decide(target, input, env)));
  if (chance(0.05)) add('ruleWarnings', [target], () => kind.ruleWarnings(target));
  if (chance(0.05)) add('agentSection', [target], () => kind.agentSection(target));
  if (chance(0.05)) add('record', [target, chance(0.5)], () => kind.record({ target, program: '/bin/client' }, { reviewed: false }));
  if (chance(0.05)) add('openingMessage', [target], () => kind.openingMessage(target));
  if (!sqlite && chance(0.05)) add('secrets', [target], () => kind.secrets(target));
  if (!sqlite && chance(0.05)) add('tunnelTo', [target], () => kind.tunnelTo(target, {}));
  if (chance(0.02)) add('wordPlaces', [input], () => kind.wordPlaces(input));
  if (chance(0.2)) {
    const e = entry();
    add('validate', [e, `${kindName} "shop"`, { reviewers }], () => kind.validate(e, `${kindName} "shop"`, { reviewers, seenPorts: new Set() }));
  }
  if (pending.length > 500) {
    if (!process.stdout.write(`${pending.join('\n')}\n`)) await once(process.stdout, 'drain');
    pending = [];
  }
}
process.stdout.write(`${pending.join('\n')}\n`);
