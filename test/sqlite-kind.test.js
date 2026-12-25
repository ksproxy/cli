import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { sessionProtected } from '../src/kinds/local/folder.js';
import sqlite, {
  ANYWHERE, DOT_COMMAND_LINE, FILE_FUNCTIONS, NOT_ON_SERVER, OWN_FILES, READ_WRITE_TUNNEL, fileProblem, guardOf, remoteWords, sqliteArgs,
  sqliteFindings, versionProblem,
} from '../src/kinds/sqlite/index.js';
import mysql from '../src/kinds/mysql/index.js';
import { RUN_FAILED } from '../src/kinds/engines/tunnel.js';
import {
  SQLITE_NAME_TEXT, SQLITE_RULE_NAME_WARNING, judgeFindings, readStatement,
} from '../src/kinds/engines/sql.js';
import {
  KINDS, cliName, kindByCliName, kindByFlag, kindByKey, kindByTool,
} from '../src/kinds/index.js';
import {
  InventoryError, sampleInventory, tunnelRoute, validateInventory,
} from '../src/inventory/inventory.js';
import { sqlite3Bin } from '../src/inventory/paths.js';
import { REVIEWED } from '../src/kinds/shared.js';
import { alive, waitFor } from './start-helpers.js';
import {
  FIXED, SQLITE3_KEY, STATE_KEY, CONFIG_KEY, VERSION_ARGS, sqliteWorld,
} from './sqlite-helpers.js';
import { checkKind } from './kind-contract.js';
import { steady } from './steady.js';

// The sqlite kind on its own: the inventory, the decision, the arguments and the input of a run on this machine and on
// a server, the version check, the guard of a file on this machine, the doctor check and the probe. The stand-in
// sqlite3 records its arguments and every byte of its standard input.

const ENTRY = {
  name: 'shop', file: '/srv/shop/shop.db', description: 'shop data', allow: ['select count(\\*) from orders'],
};
const REVIEWERS = { rv: { baseUrl: 'https://review.example.com/v1', model: 'm' } };
const one = (extra = {}) => validateInventory({ sqlite: [{ ...ENTRY, ...extra }] }).sqlite[0];
const withTunnel = (entry, tunnel) => Object.defineProperty(entry, 'tunnel', { value: tunnel, enumerable: false });
const fails = (raw, message) => assert.throws(() => validateInventory(raw), (err) => {
  assert.ok(err instanceof InventoryError, err.message);
  assert.equal(err.message, message);
  return true;
});

test('sqlite is a brokered kind without a flag, right after mysql, that meets the contract with an entry of the test', () => {
  assert.equal(KINDS[KINDS.indexOf(mysql) + 1], sqlite);
  checkKind(sqlite, KINDS, [ENTRY]);
  assert.equal(kindByKey('sqlite'), sqlite);
  assert.equal(kindByTool('sqlite_query'), sqlite);
  assert.equal(kindByFlag('sqlite'), undefined);
  assert.equal(sqlite.flag, undefined);
  assert.equal(cliName(sqlite), 'sqlite');
  assert.equal(kindByCliName('sqlite'), sqlite);
  assert.deepEqual([sqlite.brokered, sqlite.label, sqlite.word, sqlite.noun, sqlite.countNoun], [true, 'sqlt', 'sqlite', 'sqlite target', 'sqlite target(s)']);
  assert.deepEqual([sqlite.tunnelRuns, sqlite.tunnelTo, sqlite.tunnelListener], [true, undefined, undefined]);
  assert.deepEqual([sqlite.secrets, sqlite.hiddenForms, sqlite.secretFiles], [undefined, undefined, undefined]);
  assert.deepEqual([sqlite.tool.name, sqlite.tool.detailKey, sqlite.tool.detailIsArray], ['sqlite_query', 'query', false]);
  assert.deepEqual(Object.keys(sqlite.tool.definition.inputSchema.properties), ['target', 'query', 'timeout_seconds']);
  assert.equal(sqlite3Bin({}), 'sqlite3');
  assert.equal(sqlite3Bin({ [SQLITE3_KEY]: '/x/sqlite3' }), '/x/sqlite3');
  assert.equal(typeof sqlite3Bin(), 'string');
});

test('sqlite has no sample: ksproxy init writes nothing for it, and the contract asks a test for an entry', () => {
  assert.deepEqual(sqlite.sample, []);
  assert.equal(Object.hasOwn(sampleInventory().targets, 'sqlite'), false);
  assert.ok(Object.hasOwn(sampleInventory().targets, 'mysql'));
  assert.throws(() => checkKind(sqlite, KINDS), /sqlite: entries to validate/);
});

test('inventory: a valid entry is normalised, and every refusal has its text', () => {
  assert.deepEqual(one(), {
    kind: 'sqlite', name: 'shop', file: '/srv/shop/shop.db', readOnly: true, description: 'shop data', allow: ['select count(\\*) from orders'], block: [],
  });
  const bare = validateInventory({ sqlite: [{ name: 'bare', file: '/srv/a_b/c-d.db' }] }).sqlite[0];
  assert.deepEqual(bare, {
    kind: 'sqlite', name: 'bare', file: '/srv/a_b/c-d.db', readOnly: true, description: '', allow: [], block: [],
  });
  assert.equal(one({ readOnly: false }).readOnly, false);
  assert.equal(one({ readOnly: true }).readOnly, true);
  const reviewed = validateInventory({ reviewers: REVIEWERS, sqlite: [{ ...ENTRY, review: { reviewer: 'rv', policy: 'read only' } }] }).sqlite[0];
  assert.deepEqual(reviewed.review, { reviewer: 'rv', policy: 'read only', accept: ['sure'] });
  const where = 'sqlite "shop"';
  const shape = `${where}: file: must be an absolute path of letters, digits, "_", ".", "/" and "-"`;
  for (const file of [undefined, '', 'shop.db', '~/shop.db', '/srv/my shop.db', '/srv/shop$.db', '/srv/шоп.db', 5, null, ['/a']]) {
    fails({ sqlite: [{ ...ENTRY, file }] }, shape);
  }
  for (const file of ['/srv/../etc/shop.db', '/..', '/srv/shop/..']) fails({ sqlite: [{ ...ENTRY, file }] }, `${where}: file: must not have a ".." part`);
  // Dots that are not a ".." part are plain characters.
  assert.equal(one({ file: '/srv/.shop/a..b.db' }).file, '/srv/.shop/a..b.db');
  fails({ sqlite: [{ ...ENTRY, host: 'db1.example.com' }] }, `${where}: unknown key "host"`);
  fails({ sqlite: [{ ...ENTRY, passwordEnv: 'X' }] }, `${where}: unknown key "passwordEnv"`);
  fails({ sqlite: [{ ...ENTRY, readOnly: 'yes' }] }, `${where}: readOnly: must be true or false`);
  fails({ sqlite: [{ ...ENTRY, allow: 'any' }] }, `${where}: allow: "any" is not supported for sqlite targets; list the statements`);
  fails({ sqlite: [{ ...ENTRY, allow: ['select @x'] }] }, `${where}: allow[0]: character "@" is not allowed outside a quoted text`);
  fails({ sqlite: [{ ...ENTRY, allow: 'select 1' }] }, `${where}: allow: must be an array of rule strings`);
  fails({ sqlite: [{ ...ENTRY, review: { reviewer: 'nobody', policy: 'p' } }] }, `${where}: review.reviewer: must name an entry of "reviewers"`);
  fails({ reviewers: REVIEWERS, sqlite: [{ ...ENTRY, review: { reviewer: 'rv', policy: 'p', programs: ['x'] } }] }, `${where}: review.programs: is only for local targets`);
});

test('inventory: a file on a server is read-only; the route is kept beside the target, never in it', () => {
  const route = { host: 'bastion1', jumps: ['ssh ops@192.0.2.10'] };
  assert.equal(READ_WRITE_TUNNEL, '"readOnly": false cannot be used through a tunnel: a statement cut short on its way to the server would still run, so a file on a server is read-only');
  fails({ sqlite: [{ ...ENTRY, readOnly: false, tunnel: route }] }, `sqlite "shop": tunnel: ${READ_WRITE_TUNNEL}`);
  for (const extra of [{}, { readOnly: true }]) {
    const inventory = validateInventory({ sqlite: [{ ...ENTRY, ...extra, tunnel: route }] });
    assert.deepEqual(inventory.sqlite[0], one());
    assert.deepEqual(tunnelRoute(inventory, 'sqlite', 'shop'), route);
  }
  // A file on this machine may be read and written.
  assert.equal(tunnelRoute(validateInventory({ sqlite: [{ ...ENTRY, readOnly: false }] }), 'sqlite', 'shop'), null);
  assert.equal(sqlite.tunnelProblem(one()), null);
  assert.equal(sqlite.tunnelProblem(one({ readOnly: false })), READ_WRITE_TUNNEL);
  fails({ sqlite: [{ ...ENTRY, tunnel: 'bastion1' }] }, 'sqlite "shop": tunnel: must be an object with "host" and optional "jumps"');
});

// A target whose one rule allows every statement the reader accepts, so that only the fixed refusals stop one. decide
// guards the file of every target not recorded on a server, against the folders of a world of the test.
const open = (readOnly = true) => one({ allow: ['regex(.*)'], readOnly });
const decideWorld = sqliteWorld('ks-sqlite-decide-');
const steadyDecide = (kind, ...args) => steady(() => kind.decide(...args));
const decided = (target, text) => steadyDecide(sqlite, target, text, decideWorld.env);
function refused(text, short, target = open(false)) {
  const decision = decided(target, text);
  assert.equal(decision.allowed, false, text);
  assert.equal(decision.short, short, text);
  assert.equal(decision.unmatched, undefined, `${text}: never reviewed`);
  return decision;
}

test('decide: the rule allows a plain statement, and the reader refuses what it cannot judge', () => {
  assert.deepEqual(decided(open(), 'select a from t'), { allowed: true, rule: 'regex(.*)', argv: ['select', 'a', 'from', 't'] });
  assert.deepEqual(decided(one(), 'select count(*) from orders;'), {
    allowed: true, rule: 'select count(\\*) from orders', argv: ['select', 'count', '(', '*', ')', 'from', 'orders'],
  });
  const unmatched = decided(one(), 'select * from orders');
  assert.equal(unmatched.allowed, false);
  assert.equal(unmatched.unmatched, true);
  assert.deepEqual(unmatched.argv, ['select', '*', 'from', 'orders']);
  for (const [text, short] of [['select @x', 'character not allowed'], ['select 1 -- c', 'comment'], ['select 1; select 2', 'more than one statement'],
    ['select 1\ngo', 'more than one statement'], [5, 'invalid statement'], ['', 'empty statement']]) {
    refused(text, short);
  }
});

test('decide: a line that starts with a dot is refused, on any line, after blanks too', () => {
  for (const text of ['select 1\n.shell id', '.shell id', '.tables', '  .print hi', 'select 1\n\t.read x', 'select 1\r.shell id',
    "select 'a\n.b'", 'select 1\n \t .once x']) {
    const decision = refused(text, 'dot command');
    // A dot command with another line is refused by its form, before the rules; alone by the fixed list.
    const form = /[\r\n]/.test(text);
    assert.equal(decision.reason, form ? DOT_COMMAND_LINE : 'a line that starts with "." is a command of the sqlite3 client, not SQL', text);
  }
  // The rule would allow each of these words.
  assert.equal(decided(open(false), 'select 1\nshell id').allowed, true);
  // A dot inside a line is SQL.
  assert.equal(decided(open(), 'select t.a from t').allowed, true);
  assert.equal(decided(open(), 'select 1.5').allowed, true);
  assert.equal(judgeFindings(sqliteFindings('select 1', ['select', '1']), []).refusal, null);
});

test('decide: ATTACH, DETACH, VACUUM, a PRAGMA with a value and the file functions are refused before the rules', () => {
  for (const text of ["attach database 'x.db' as aux", "ATTACH 'x.db' AS aux", 'detach database aux', 'DETACH aux', "explain attach 'x' as y"]) {
    assert.match(refused(text, 'attach').reason, /^"(attach|detach)" opens or closes another database file$/);
  }
  for (const text of ['vacuum', 'VACUUM main', "vacuum into '/tmp/copy.db'", "vacuum main into 'copy.db'"]) {
    assert.equal(refused(text, 'vacuum').reason, '"vacuum" rewrites the database file, and VACUUM INTO writes a new file');
  }
  for (const text of ['pragma journal_mode = wal', 'PRAGMA main.journal_mode=WAL', 'pragma table_info(orders)', 'pragma writable_schema = 1',
    'explain pragma user_version = 3', 'pragma main.table_info("orders")']) {
    assert.equal(refused(text, 'pragma').reason, 'a PRAGMA with a value, after "=" or in brackets, can change the database or how sqlite3 reads it; PRAGMA NAME alone is left to the rules');
  }
  // A PRAGMA that only reads, and a pragma function, are left to the rules.
  for (const text of ['pragma journal_mode', 'pragma main.user_version', "select * from pragma_table_info('orders')"]) {
    assert.equal(decided(open(), text).allowed, true, text);
  }
  assert.equal(decided(one({ allow: ['pragma table_list'] }), 'PRAGMA table_list').allowed, true);
  // Quoted, the word is a name.
  assert.equal(decided(open(), 'select "attach", "vacuum", "pragma" from t').allowed, true);
  // The functions without a table form are refused when called.
  assert.deepEqual(FILE_FUNCTIONS, ['load_extension', 'readfile', 'writefile', 'edit', 'fts3_tokenizer', 'zipfile_cds', 'realpath']);
  for (const name of FILE_FUNCTIONS) {
    assert.equal(refused(`select ${name}('x')`, 'file function').reason, `the function ${name} reads or writes files, or loads code, on the machine where sqlite3 runs`);
  }
  for (const [text, name] of [['select "readfile"(\'x\')', 'readfile'], ["select main.writefile('x', 'y')", 'main.writefile'],
    ["select [load_extension]('x')", 'load_extension'], ["select `EDIT`('x')", 'edit'], ["select zipfile_cds(x'00')", 'zipfile_cds']]) {
    assert.equal(refused(text, 'file function').reason, `the function ${name} reads or writes files, or loads code, on the machine where sqlite3 runs`);
  }
  // A column of the same name is not a call.
  assert.equal(decided(open(), 'select edit, readfile from t').allowed, true);
});

// The names refused wherever they stand, and the reason of each.
const FILE_NAMES = ['fsdir', 'zipfile', 'sqlite_dbpage', 'sqlite_dbdata', 'sqlite_dbptr'];
const QUERY_NAMES = ['bytecode', 'tables_used', 'sha3_query', 'sha1_query'];
const PRAGMA_NAMES = ['pragma_optimize'];
const WHY = {
  'file function': (name) => `${name} reads or writes files, or the raw pages of the database file`,
  'query function': (name) => `${name} runs or prepares SQL given as text, which these checks and the rules never see`,
  pragma: (name) => `${name} runs a PRAGMA that can write to the database`,
};
const shortOf = (name) => {
  if (FILE_NAMES.includes(name)) return 'file function';
  return QUERY_NAMES.includes(name) ? 'query function' : 'pragma';
};
const anywhere = (text, name, target = open(false)) => {
  const short = shortOf(name);
  assert.equal(refused(text, short, target).reason, WHY[short](name), text);
};

test('decide: the list of names refused wherever they stand, with their short texts', () => {
  assert.deepEqual([...ANYWHERE], [...FILE_NAMES, ...QUERY_NAMES, ...PRAGMA_NAMES].map((name) => [name, shortOf(name)]));
  // Each name in each form: a call, a table, after a schema, in each kind of quotes, in any letter case. In single
  // quotes after FROM the reader refuses it first, as sqlite reads a single-quoted text there as a name.
  for (const name of ANYWHERE.keys()) {
    const forms = [`select * from ${name}('x')`, `select * from ${name}`, `select * from main.${name}`, `select * from "${name}"`,
      `select * from [${name}]`, `select * from \`${name}\``, `SELECT * FROM ${name.toUpperCase()}`,
      `select * from "Main"."${name.toUpperCase()}"`, `select ${name}('x')`];
    for (const text of forms) anywhere(text, name);
    assert.equal(refused(`select * from '${name}'`, 'string as name').reason, SQLITE_NAME_TEXT);
  }
  // Another name is not one of them, but a string that is exactly one of them is refused: sqlite reads it as a name.
  for (const text of ['select * from fsdirs', 'select bytecodes from t', "select 'zipfile_x'", 'select * from dbpage', 'select sha3(1)']) {
    assert.equal(decided(open(), text).allowed, true, text);
  }
  anywhere("select * from t where note = 'fsdir'", 'fsdir');
});

test('decide: fsdir and zipfile read files through their hidden columns, with no brackets, and are refused in every form', () => {
  for (const text of ["select name, data from fsdir where path = '/x'", "select name, data from main.fsdir where path = '/x'",
    "select data from \"fsdir\" where path = '/x'", "select data from [fsdir] where path = '/x'",
    "select name from fsdir where dir = '/' and path = 'x'", "select * from fsdir('/etc')"]) {
    anywhere(text, 'fsdir');
  }
  assert.equal(refused("select data from 'fsdir' where path = '/x'", 'string as name').short, 'string as name');
  for (const text of ["select name, data from zipfile where z = '/x.zip'", "select * from zipfile('a.zip')", "select * from `zipfile`('a.zip')",
    "select zipfile('n.txt', 'data')", "create virtual table t using zipfile('/x.zip')", "create virtual table temp.t using zipfile('/x.zip')"]) {
    anywhere(text, 'zipfile');
  }
  // A view that names one of them, a write through one, and one inside a subquery: refused before the rules and read-only.
  anywhere("create view v as select data from fsdir where path = '/x'", 'fsdir');
  anywhere("create view v as select * from zipfile where z = '/x.zip'", 'zipfile', open(true));
  anywhere("insert into zipfile (name, data) values ('a', 'b')", 'zipfile');
  anywhere("select (select data from fsdir where path = '/x') as a", 'fsdir');
});

test('decide: bytecode and tables_used prepare SQL given as text, as calls and as tables, and are refused', () => {
  for (const text of ["select * from bytecode('pragma writable_schema = 1')", "select count(*) from bytecode where stmt = 'select 1'",
    "select (select count(*) from bytecode('pragma writable_schema = 1')) as a, (select * from pragma_writable_schema) as b",
    "select * from main.bytecode where stmt = 'select 1'", "select * from \"BYTECODE\" where stmt = 'select 1'"]) {
    anywhere(text, 'bytecode');
  }
  for (const text of ["select * from tables_used('select * from t')", "select * from tables_used where stmt = 'select * from sqlite_master'",
    "select * from [tables_used] where stmt = 'select 1'"]) {
    anywhere(text, 'tables_used');
  }
});

test('decide: pragma_optimize, which ran ANALYZE from a select, is refused on read-only and read-write targets', () => {
  for (const target of [open(true), open(false)]) {
    for (const text of ['select count(*) from pragma_optimize(65538)', 'select * from pragma_optimize', 'select * from pragma_optimize where arg = 65538',
      'select * from main.pragma_optimize', 'select * from "PRAGMA_OPTIMIZE"', 'select * from [pragma_optimize](2)']) {
      anywhere(text, 'pragma_optimize', target);
    }
    assert.equal(refused("select * from 'pragma_optimize'", 'string as name', target).reason, SQLITE_NAME_TEXT);
  }
  // The other pragma tables only read, also with their argument: as a table, a setter such as journal_mode takes only a schema.
  for (const text of ["select * from pragma_table_info('t')", "select * from pragma_table_info where arg = 't'", 'select * from pragma_integrity_check',
    "select * from pragma_index_list('t')", 'select * from pragma_journal_mode', 'select * from pragma_foreign_key_check']) {
    assert.equal(decided(open(true), text).allowed, true, text);
  }
});

test('decide: a call of optimize writes a full-text index from a select, so a read-only target refuses it', () => {
  for (const [text, word] of [['select optimize(ft) from ft limit 1', 'optimize'], ['select main.optimize(ft) from ft', 'main.optimize'],
    ['select "OPTIMIZE"(ft) from ft', 'optimize'], ['select [optimize](ft) from ft', 'optimize']]) {
    assert.equal(refused(text, 'read-only target', open(true)).reason, `"${word}" can change data or the schema, and this target is read-only`, text);
    // A read-write target leaves it to the rules.
    assert.equal(decided(open(false), text).allowed, true, text);
  }
  // A column of that name is no call; the first word names a write that writesData finds.
  assert.equal(decided(open(true), 'select optimize from t').allowed, true);
  assert.equal(refused('delete from ft where optimize(ft) = 1', 'read-only target', open(true)).reason, '"delete" can change data or the schema, and this target is read-only');
});

test('decide: the names judged on the sqlite3 clients of this machine, one test each', () => {
  // The raw pages of the database file (sqlite_dbdata and sqlite_dbptr come with 3.39.4 here).
  anywhere("select * from sqlite_dbdata where schema = 'main'", 'sqlite_dbdata');
  anywhere('select * from sqlite_dbptr', 'sqlite_dbptr');
  anywhere('select * from sqlite_dbpage', 'sqlite_dbpage');
  anywhere("update sqlite_dbpage set data = x'00' where pgno = 1", 'sqlite_dbpage', open(true));
  // SQL given as text.
  anywhere("select sha3_query('select * from fsdir(''/tmp'')')", 'sha3_query');
  anywhere("select sha1_query('select 1')", 'sha1_query');
  // A call of the one zip function that has no table form.
  assert.equal(refused("select zipfile_cds(x'00')", 'file function').short, 'file function');
  // Left to the rules: no file, no SQL given as text, no write outside the database, no code.
  for (const text of ["select * from json_each('[1]')", 'select value from generate_series(1, 3)', "select * from pragma_table_info('t')",
    'select * from dbstat', "select * from completion('sel')", 'select * from sqlite_stmt', 'select lsmode(16877)',
    "select sqlar_uncompress(sqlar_compress('x'), 1)", "select sha3('x')", "select usleep(1)", "select base64('x')"]) {
    assert.equal(decided(open(), text).allowed, true, text);
  }
});

test('decide: a file here is checked again on every call, so a file swapped for a link to a protected path is refused', () => {
  const w = sqliteWorld();
  fs.mkdirSync(w.env[STATE_KEY], { recursive: true });
  const inState = path.join(w.env[STATE_KEY], 'audit.db');
  fs.writeFileSync(inState, 'x');
  const kube = path.join(w.base, 'kube.yaml');
  fs.writeFileSync(kube, 'apiVersion: v1\n');
  const target = sqlite.record(local(w, { allow: ['regex(.*)'] }), { env: w.env, secretFiles: [kube], reviewed: false });
  const call = (text = 'select 1') => steadyDecide(sqlite, target, text, w.env);
  const own = { allowed: false, reason: OWN_FILES, short: 'ksproxy files' };
  assert.equal(call().allowed, true);
  const swap = (to) => {
    fs.rmSync(w.file);
    fs.symlinkSync(to, w.file);
  };
  // After open, the file becomes a link into the state folder, or to a secret file of an inventory.
  swap(inState);
  assert.deepEqual(call(), own);
  // The guard comes first, before the reader.
  assert.deepEqual(call('select 1; select 2'), own);
  swap(kube);
  assert.deepEqual(call(), own);
  swap(path.join(w.base, 'nowhere.db'));
  assert.deepEqual(call(), { allowed: false, reason: `file cannot be resolved: ${w.file}`, short: 'unresolvable file' });
  // A plain file again is allowed again.
  fs.rmSync(w.file);
  fs.writeFileSync(w.file, 'made-up database bytes\n');
  assert.equal(call().allowed, true);
  // A file on a server is the one target without a guard here: its record says onServer and holds no list.
  const remote = sqlite.record(withTunnel({ kind: 'sqlite', target: one({ file: inState, allow: ['regex(.*)'] }) }, stubTunnel(() => ran())), {
    env: w.env, secretFiles: [], reviewed: false,
  });
  assert.deepEqual([remote.onServer, remote.protected], [true, undefined]);
  assert.equal(steadyDecide(sqlite, remote, 'select 1', w.env).allowed, true);
  // A target without a list is guarded with an empty list, as the local kind does: ksproxy's own folders are refused,
  // a secret file that no list names is not. ksproxy check gives its target a list through forCheck.
  assert.deepEqual(steadyDecide(sqlite, one({ file: inState, allow: ['regex(.*)'] }), 'select 1', w.env), own);
  assert.equal(steadyDecide(sqlite, one({ file: kube, allow: ['regex(.*)'] }), 'select 1', w.env).allowed, true);
});

test('forCheck: ksproxy check marks a file on a server onServer, and gives a file here the protected list that start gives', () => {
  const w = sqliteWorld();
  const kube = path.join(w.base, 'kube.yaml');
  const target = one({ file: kube, allow: ['regex(.*)'] });
  const route = { host: 'bastion1', jumps: [] };
  const problem = `cannot read ${path.join(w.env[CONFIG_KEY], 'projects', 'ops.json')} to protect the files it names`;
  const ctx = (extra) => ({
    env: w.env, secretFiles: [kube], secretFilesProblem: null, route: null, ...extra,
  });
  // A file on a server: no guard of this machine applies, also when another inventory cannot be read, as at start.
  for (const secretFilesProblem of [null, problem]) {
    const prepared = sqlite.forCheck(target, ctx({ route, secretFilesProblem }));
    assert.deepEqual(prepared, { target: { ...target, onServer: true } });
    assert.equal(steadyDecide(sqlite, prepared.target, 'select 1', w.env).allowed, true);
  }
  // A file here: the list of start, so a secret file of another kind is refused as at start.
  const here = sqlite.forCheck(target, ctx());
  assert.deepEqual(here, { target: { ...target, protected: sessionProtected([kube], w.env) } });
  assert.deepEqual(steadyDecide(sqlite, here.target, 'select 1', w.env), { allowed: false, reason: OWN_FILES, short: 'ksproxy files' });
  assert.deepEqual(sqlite.forCheck(target, ctx({ secretFilesProblem: problem })), { refusal: problem });
});

test('perform and probe on this machine guard the file once more, right before sqlite3 runs', async () => {
  const w = sqliteWorld();
  fs.mkdirSync(w.env[STATE_KEY], { recursive: true });
  const inState = path.join(w.env[STATE_KEY], 'audit.db');
  fs.writeFileSync(inState, 'x');
  const opened = local(w, { readOnly: false });
  const target = recorded(opened);
  const ctx = {
    env: w.env, timeoutMs: 10000, maxBytes: 65536, input: 'select 1', opened,
  };
  assert.equal((await sqlite.perform(target, { allowed: true }, ctx)).exitCode, 0);
  assert.equal(await sqlite.probe(target, { env: w.env, secrets: {}, opened }), 'up');
  const ran = w.calls().length;
  // Swapped after decide, while a review waits: sqlite3 does not run, and the guard's text is the answer.
  fs.rmSync(w.file);
  fs.symlinkSync(inState, w.file);
  assert.deepEqual(await sqlite.perform(target, { allowed: true }, ctx), {
    exitCode: 1, stdout: '', stderr: "ksproxy's own files are off limits; sqlite3 did not run",
  });
  // The probe gives the guard's reason as its state, and the DOWN line says it.
  const state = await sqlite.probe(target, { env: w.env, secrets: {}, opened });
  assert.equal(state, OWN_FILES);
  assert.equal(sqlite.downMessage(target, state, opened), OWN_FILES);
  // A record without a list still guards ksproxy's own folders.
  const { protected: list, ...bare } = target;
  assert.ok(list.length > 0);
  assert.deepEqual(await sqlite.perform(bare, { allowed: true }, ctx), {
    exitCode: 1, stdout: '', stderr: "ksproxy's own files are off limits; sqlite3 did not run",
  });
  fs.rmSync(w.file);
  fs.symlinkSync(path.join(w.base, 'nowhere.db'), w.file);
  assert.deepEqual(await sqlite.perform(target, { allowed: true }, ctx), {
    exitCode: 1, stdout: '', stderr: `file cannot be resolved: ${w.file}; sqlite3 did not run`,
  });
  assert.equal(await sqlite.probe(target, { env: w.env, secrets: {}, opened }), `file cannot be resolved: ${w.file}`);
  assert.equal(w.calls().length, ran, 'sqlite3 did not run');
  assert.equal(fs.existsSync(path.join(w.base, 'nowhere.db')), false, 'nothing was created through the link');
});

test('decide: a rule with a star where a name stands never lets a single-quoted name through', () => {
  const target = one({
    readOnly: false, allow: ['select \\* from * where id = *', 'update * set done = 1 where id = *', 'insert into * values (*)', 'select \\* from notes where id = *'],
  });
  assert.deepEqual(sqlite.ruleWarnings(target).map((warning) => warning.slice(0, 8)), ['allow[0]', 'allow[1]', 'allow[2]', 'allow[2]']);
  for (const text of ["select * from 'users' where id = 1", "update 'users' set done = 1 where id = 1", "insert into 'audit' values (1)",
    "select * from notes, 'users' where id = 1", "select * from main.'users' where id = 1"]) {
    assert.deepEqual(decided(target, text), { allowed: false, reason: SQLITE_NAME_TEXT, short: 'string as name' }, text);
  }
  assert.equal(decided(target, "select * from notes where id = 'a'").allowed, true);
  assert.equal(decided(target, 'select * from notes where id = 1').allowed, true);
  // A table in brackets is a name too: the rule with a star in brackets after FROM takes no table.
  const bracket = one({ allow: ['select \\* from ( * ) where id = *'] });
  for (const text of ["select * from ('users') where id = 1", "select * from (('users')) where id = 1"]) {
    assert.deepEqual(decided(bracket, text), { allowed: false, reason: SQLITE_NAME_TEXT, short: 'string as name' }, text);
  }
  assert.equal(decided(bracket, 'select * from (1) where id = 1').allowed, true);
  // A rule that holds a single-quoted name is warned, as no statement can match it.
  assert.deepEqual(sqlite.ruleWarnings(one({ allow: ["select \\* from 'orders' where id = *"] })), [`allow[0]: ${SQLITE_RULE_NAME_WARNING}`]);
});

test('decide: the fixed refusals come in their order, and before read-only', () => {
  const readOnly = open(true);
  assert.equal(refused('vacuum', 'vacuum', readOnly).short, 'vacuum');
  assert.equal(refused('pragma user_version = 1', 'pragma', readOnly).short, 'pragma');
  assert.equal(refused("attach 'x' as y\n.shell id", 'dot command').short, 'dot command');
  assert.equal(refused("attach 'x' as y", 'attach').short, 'attach');
  assert.equal(refused("vacuum into 'x'", 'vacuum').short, 'vacuum');
  assert.equal(refused("detach x", 'attach').short, 'attach');
  assert.equal(refused("pragma x = readfile('y')", 'pragma').short, 'pragma');
});

test('decide: a read-only target refuses every write, REPLACE and UPSERT included; a read-write one leaves it to the rules', () => {
  const writes = [
    'insert into orders values (1)', 'replace into orders values (1)', 'insert or replace into orders values (1)',
    'insert into orders (id) values (1) on conflict (id) do update set n = 2', 'with x as (select 1) replace into orders select * from x',
    'with x as (select 1) insert into orders select * from x', 'update orders set n = 1', 'delete from orders', 'create table x (a)',
    'create temp view v as select 1', 'drop table orders', 'alter table orders add column z', 'reindex', 'analyze',
    'explain delete from orders', 'with x as (select 1) delete from orders',
  ];
  for (const text of writes) {
    const decision = refused(text, 'read-only target', open(true));
    assert.equal(decision.reason, `"${readStatement(text, 'sqlite')[0]}" can change data or the schema, and this target is read-only`);
    assert.equal(decided(open(false), text).allowed, true, text);
  }
});

test('the arguments: fixed words, -readonly for a read-only target, then the file; on a server sqlite3 first', () => {
  assert.deepEqual(sqliteArgs(one()), [...FIXED, '-readonly', '/srv/shop/shop.db']);
  assert.deepEqual(sqliteArgs(one({ readOnly: false })), [...FIXED, '/srv/shop/shop.db']);
  assert.deepEqual(remoteWords(one()), ['sqlite3', ...FIXED, '-readonly', '/srv/shop/shop.db']);
});

// The opened entry of a target on this machine, as open makes it, and the record start makes of an opened entry: for
// a file here, with the protected list of the world's folders (no secret file).
const worlds = new WeakMap();
function local(w, extra = {}) {
  const opened = { kind: 'sqlite', target: one({ file: w.file, ...extra }), program: w.program };
  worlds.set(opened, w);
  return opened;
}
const recorded = (opened) => sqlite.record(opened, { env: worlds.get(opened)?.env, secretFiles: [], reviewed: false });

test('perform on this machine: the statement goes on standard input only, exactly as written, in an empty folder with HOME in it', async () => {
  const w = sqliteWorld();
  const statement = "select 'a;b', \"c\" from t\nwhere x = 'it''s'";
  const opened = local(w);
  const result = await sqlite.perform(recorded(opened), { allowed: true, rule: 'regex(.*)' }, {
    env: w.env, timeoutMs: 10000, maxBytes: 65536, input: statement, opened,
  });
  assert.deepEqual(result, {
    exitCode: 0, stdout: '1\n', stderr: '', timedOut: false, truncated: false, cutOff: false,
  });
  const [call] = w.calls();
  assert.deepEqual(call.argv, [...FIXED, '-readonly', w.file]);
  assert.equal(call.stdin, statement);
  assert.equal(call.stdinKind, 'pipe');
  assert.equal(call.home, call.cwd);
  assert.ok(call.cwd.startsWith(path.join(w.env[STATE_KEY], 'run')), call.cwd);
  assert.equal(fs.existsSync(call.cwd), false, 'the folder is removed');
  for (const word of call.argv) assert.equal(statement.includes(word), false, word);

  const write = local(w, { readOnly: false });
  await sqlite.perform(recorded(write), { allowed: true }, {
    env: w.env, timeoutMs: 10000, maxBytes: 65536, input: 'insert into t values (1)', opened: write,
  });
  assert.deepEqual(w.calls()[1].argv, [...FIXED, w.file]);
  assert.equal(w.calls()[1].stdin, 'insert into t values (1)');
});

test('perform on this machine: the exit code, both streams, the output limit and the time limit', async () => {
  const w = sqliteWorld();
  const opened = local(w);
  const ctx = (extra) => ({
    env: w.env, timeoutMs: 10000, maxBytes: 65536, input: 'select a from t', opened, ...extra,
  });
  w.reply({ run: { stdout: 'x\n', stderr: 'Parse error near line 1: no such table: t\n', code: 1 } });
  assert.deepEqual(await sqlite.perform(recorded(opened), { allowed: true }, ctx()), {
    exitCode: 1, stdout: 'x\n', stderr: 'Parse error near line 1: no such table: t\n', timedOut: false, truncated: false, cutOff: false,
  });
  // It keeps running after its output, so the stop at the read limit never meets it while it ends.
  w.reply({ run: { stdout: 'y'.repeat(200000), hold: true } });
  const cut = await sqlite.perform(recorded(opened), { allowed: true }, ctx({ maxBytes: 1000 }));
  assert.equal(cut.truncated, true);
  assert.ok(cut.stdout.length <= 1000);
  await waitFor(() => w.pid() !== null, 10000, 'the pid of the cut sqlite3');
  const cutPid = w.pid();
  await waitFor(() => !alive(cutPid), 10000, 'the cut sqlite3 to end');
  fs.rmSync(path.join(w.ctl, 'pid'));
  w.reply({ run: { hold: true } });
  const slow = await sqlite.perform(recorded(opened), { allowed: true }, ctx({ timeoutMs: 400 }));
  assert.equal(slow.timedOut, true);
  const pid = w.pid();
  await waitFor(() => !alive(pid), 10000, 'the stopped sqlite3 to end');
});

// A stand-in for the tunnel of a target on a server: it records each run and gives what answer gives.
function stubTunnel(answer) {
  const runs = [];
  return {
    runs,
    run(words, options) {
      runs.push({ words, options });
      return Promise.resolve(answer(words, options, runs.length));
    },
  };
}
const ran = (extra = {}) => ({
  exitCode: 0, stdout: '1\n', stderr: '', timedOut: false, truncated: false, cutOff: false, ...extra,
});
const VERSION_OUT = '3.45.1 2024-01-30 16:01:20 0123 (64-bit)\n';

test('perform on a server: the kind\'s words through tunnel.run, the statement as its input only', async () => {
  const tunnel = stubTunnel(() => ran());
  const target = one();
  const opened = withTunnel({ kind: 'sqlite', target }, tunnel);
  const signal = new AbortController().signal;
  const hostile = [
    "select 1\n'; id; '", 'select "$(id)" from t', "select '`id`' from t", "select x from t where a = ';reboot'", 'select 1 ; ',
  ];
  for (const statement of hostile) {
    const result = await sqlite.perform(recorded(opened), { allowed: true }, {
      env: {}, timeoutMs: 5000, maxBytes: 4096, input: statement, opened, signal,
    });
    assert.deepEqual(result, ran());
  }
  assert.equal(tunnel.runs.length, hostile.length);
  tunnel.runs.forEach(({ words, options }, i) => {
    // Every word comes from the kind (sqlite3 and its fixed flags) or from the inventory (the file), never from the agent.
    assert.deepEqual(words, ['sqlite3', ...FIXED, '-readonly', target.file]);
    assert.deepEqual(options, {
      input: hostile[i], timeoutMs: 5000, maxBytes: 4096, signal,
    });
  });
});

test('perform on a server: a run that the time limit stopped reports the time limit and no stderr', async () => {
  const tunnel = stubTunnel(() => ran({
    exitCode: 255, stdout: 'partial', stderr: RUN_FAILED, timedOut: true,
  }));
  const opened = withTunnel({ kind: 'sqlite', target: one() }, tunnel);
  const result = await sqlite.perform(recorded(opened), { allowed: true }, {
    env: {}, timeoutMs: 100, maxBytes: 4096, input: 'select 1', opened,
  });
  assert.deepEqual(result, ran({
    exitCode: 255, stdout: 'partial', stderr: '', timedOut: true,
  }));
  // A run that failed on its own keeps the stderr it was given: the fixed text of a route that failed.
  const failed = stubTunnel(() => ran({ exitCode: 255, stdout: '', stderr: RUN_FAILED }));
  const other = withTunnel({ kind: 'sqlite', target: one() }, failed);
  assert.equal((await sqlite.perform(recorded(other), { allowed: true }, {
    env: {}, timeoutMs: 100, maxBytes: 4096, input: 'select 1', opened: other,
  })).stderr, RUN_FAILED);
});

test('versionProblem: 3.37 or later, else the text with the version found', () => {
  const signal = new AbortController().signal;
  const check = (result, remote = false) => versionProblem(ran(result), { remote, signal });
  for (const stdout of ['3.37.0 2021-11-27 x (64-bit)\n', '3.45.1 x\n', '3.50.4 2025-07-30 x (64-bit)', '4.0.0\n', '3.100.2 x\n']) {
    assert.equal(check({ stdout }), null, stdout);
  }
  assert.equal(check({ stdout: '3.36.0 2021-06-18 x\n' }), 'sqlite3 3.37 or later is needed for -safe (found 3.36.0)');
  assert.equal(check({ stdout: '3.31.1 2020-01-27 x\n' }), 'sqlite3 3.37 or later is needed for -safe (found 3.31.1)');
  assert.equal(check({ stdout: '2.8.17\n' }), 'sqlite3 3.37 or later is needed for -safe (found 2.8.17)');
  for (const stdout of ['', 'hello', 'SQLite version 3.45.1', '3\n', 'x3.45.1']) {
    assert.equal(check({ stdout }), 'sqlite3 3.37 or later is needed for -safe (found no version)', stdout);
  }
  assert.equal(check({ exitCode: 127, stderr: 'bash: line 1: sqlite3: command not found\n' }, true), NOT_ON_SERVER);
  assert.equal(check({ exitCode: 127, stderr: 'sh: 1: sqlite3: not found\n' }, true), NOT_ON_SERVER);
  assert.equal(NOT_ON_SERVER, 'sqlite3 was not found on the server');
  // On a route, a code 127 that does not name sqlite3 is another program's: a jump server without ssh, say. Its first
  // line is shown, as for any other failure.
  assert.equal(check({ exitCode: 127, stderr: 'bash: line 1: ssh: command not found\nmore\n' }, true), 'bash: line 1: ssh: command not found');
  // A sqlite3 that is there but cannot start names sqlite3 without "not found": its own line is shown.
  const lib = 'sqlite3: error while loading shared libraries: libsqlite3.so.0: cannot open shared object file: No such file or directory';
  assert.equal(check({ exitCode: 127, stderr: `${lib}\n` }, true), lib);
  assert.equal(check({ exitCode: 127, stderr: 'zsh:1: command not found: sqlite3\n' }, true), NOT_ON_SERVER);
  assert.equal(check({ exitCode: 127, stderr: '' }, true), 'sqlite3 --version exited with code 127');
  // On this machine a code 127 is the program's own.
  assert.equal(check({ exitCode: 127, stderr: '' }), 'sqlite3 --version exited with code 127');
  assert.equal(check({ exitCode: 1, stderr: 'Error: in prepare\nmore\n' }, true), 'Error: in prepare');
  assert.equal(check({ exitCode: null, stderr: 'could not start the program: EACCES\n' }), 'could not start the program: EACCES');
  assert.equal(check({ exitCode: 255, stderr: RUN_FAILED }, true), RUN_FAILED);
  assert.equal(check({ exitCode: null, timedOut: true }), 'the version check of sqlite3 timed out');
  const stop = new AbortController();
  stop.abort();
  assert.equal(versionProblem(ran({ exitCode: null, timedOut: true }), { remote: true, signal: stop.signal }), 'the version check of sqlite3 stopped');
});

const openCtx = (w, extra = {}) => ({
  env: w.env, secretFiles: [], secretFilesProblem: null, signal: new AbortController().signal, say: () => {}, ...extra,
});

test('open on this machine: the program, then sqlite3 -init /dev/null --version, which must give 3.37 or later', async () => {
  const w = sqliteWorld();
  const target = one({ file: w.file });
  assert.deepEqual(await sqlite.open(target, openCtx(w)), { ok: true, extras: { program: w.program } });
  const [call] = w.calls();
  assert.deepEqual(call.argv, VERSION_ARGS);
  assert.equal(call.stdin, '');
  assert.equal(call.stdinKind, 'character device');
  assert.equal(call.home, call.cwd);
  // The override names the program; a missing one, or none on PATH, skips the target.
  assert.deepEqual(await sqlite.open(target, openCtx(w, { env: { ...w.env, [SQLITE3_KEY]: w.program, PATH: '/nonexistent-ks' } })), { ok: true, extras: { program: w.program } });
  assert.deepEqual(await sqlite.open(target, openCtx(w, { env: { ...w.env, [SQLITE3_KEY]: '/nonexistent-ks/sqlite3' } })), { ok: false, error: 'program /nonexistent-ks/sqlite3 is not an executable file' });
  assert.deepEqual(await sqlite.open(target, openCtx(w, { env: { ...w.env, PATH: '/nonexistent-ks' } })), { ok: false, error: 'program sqlite3 was not found on PATH' });
  w.reply({ version: { stdout: '3.36.0 2021-06-18 x\n' } });
  assert.deepEqual(await sqlite.open(target, openCtx(w)), { ok: false, error: 'sqlite3 3.37 or later is needed for -safe (found 3.36.0)' });
  w.reply({ version: { stdout: 'not a version\n' } });
  assert.deepEqual(await sqlite.open(target, openCtx(w)), { ok: false, error: 'sqlite3 3.37 or later is needed for -safe (found no version)' });
  w.reply({ version: { stdout: '', stderr: '', code: 2 } });
  assert.deepEqual(await sqlite.open(target, openCtx(w)), { ok: false, error: 'sqlite3 --version exited with code 2' });
  // A stop during the check ends it.
  w.reply({ version: { hold: true } });
  const stop = new AbortController();
  const pending = sqlite.open(target, openCtx(w, { signal: stop.signal }));
  await waitFor(() => w.pid() !== null, 10000, 'the version check to start');
  stop.abort();
  assert.deepEqual(await pending, { ok: false, error: 'the version check of sqlite3 stopped' });
});

test('open on this machine: a file that is, or lies inside, a protected path is refused with the local guard\'s text, and nothing runs', async () => {
  const w = sqliteWorld();
  assert.equal(OWN_FILES, "ksproxy's own files are off limits");
  const state = w.env[STATE_KEY];
  const config = w.env[CONFIG_KEY];
  fs.mkdirSync(state, { recursive: true });
  fs.mkdirSync(config, { recursive: true });
  const inState = path.join(state, 'audit.db');
  fs.writeFileSync(inState, 'x');
  const kube = path.join(w.base, 'kube', 'other.yaml');
  fs.mkdirSync(path.dirname(kube));
  fs.writeFileSync(kube, 'apiVersion: v1\n');
  const link = path.join(w.data, 'link.db');
  fs.symlinkSync(inState, link);
  const dangling = path.join(w.data, 'gone.db');
  fs.symlinkSync(path.join(w.base, 'nowhere', 'x.db'), dangling);
  const cases = [
    [inState, [], OWN_FILES],
    [path.join(state, 'p', 'shop', 'not-yet.db'), [], OWN_FILES],
    [path.join(config, 'inventory.db'), [], OWN_FILES],
    [link, [], OWN_FILES],
    [kube, [kube], OWN_FILES],
    [path.join(path.dirname(kube), 'inside.db'), [path.dirname(kube)], OWN_FILES],
    [w.base, [], OWN_FILES],
    [dangling, [], `file cannot be resolved: ${dangling}`],
  ];
  const guard = (secretFiles) => guardOf(sessionProtected(secretFiles, w.env), w.env);
  for (const [file, secretFiles, error] of cases) {
    const short = error === OWN_FILES ? 'ksproxy files' : 'unresolvable file';
    assert.deepEqual(fileProblem(file, guard(secretFiles)), { reason: error, short }, file);
    assert.deepEqual(await sqlite.open(one({ file }), openCtx(w, { secretFiles })), { ok: false, error }, file);
  }
  assert.equal(fileProblem(w.file, guard([kube])), null);
  assert.equal(fileProblem(path.join(w.data, 'new.db'), guard([])), null);
  const problem = `cannot read ${path.join(config, 'projects', 'ops.json')} to protect the files it names`;
  assert.deepEqual(await sqlite.open(one({ file: w.file }), openCtx(w, { secretFilesProblem: problem })), { ok: false, error: problem });
  assert.deepEqual(w.calls(), [], 'nothing ran');
});

test('open on a server: nothing runs here and no guard of this machine applies: the trial checked the server', async () => {
  const w = sqliteWorld();
  const tunnel = stubTunnel(() => ran());
  const inState = path.join(w.env[STATE_KEY], 'x.db');
  assert.deepEqual(await sqlite.open(one({ file: inState }), openCtx(w, { tunnel, env: { ...w.env, PATH: '/nonexistent-ks' } })), { ok: true, extras: {} });
  assert.deepEqual(tunnel.runs, []);
  assert.deepEqual(w.calls(), []);
});

test('doctor on this machine: select 1 through the program open found', async () => {
  const w = sqliteWorld();
  const signal = new AbortController().signal;
  const ctx = (extra) => ({
    env: w.env, secrets: {}, timeoutMs: 10000, signal, ...extra,
  });
  assert.deepEqual(await sqlite.doctor(local(w), ctx()), { ok: true, detail: 'select 1 answered' });
  assert.deepEqual(w.calls().map((c) => [c.argv, c.stdin]), [[[...FIXED, '-readonly', w.file], 'select 1']]);
  for (const [run, detail] of [
    [{ stderr: 'Error: unable to open database "/srv/x.db": unable to open database file\n', code: 1 }, 'Error: unable to open database "/srv/x.db": unable to open database file'],
    [{ stderr: 'Parse error near line 1: file is not a database (26)\n\u001b[1mmore\n', code: 1 }, 'Parse error near line 1: file is not a database (26)'],
    [{ code: 3 }, 'sqlite3 exited with code 3'],
    [{ stdout: '2\n' }, 'sqlite3 gave an answer that was not as expected'],
    [{ stdout: '' }, 'sqlite3 gave an answer that was not as expected'],
  ]) {
    w.reply({ run: { stdout: '', ...run } });
    assert.deepEqual(await sqlite.doctor(local(w), ctx()), { ok: false, detail }, detail);
  }
  w.reply({ run: { hold: true } });
  assert.deepEqual(await sqlite.doctor(local(w), ctx({ timeoutMs: 400 })), { ok: false, detail: 'timed out' });
  const pid = w.pid();
  await waitFor(() => !alive(pid), 10000, 'the stopped sqlite3 to end');
});

test('doctor on a server, also the trial: sqlite3 -init /dev/null --version, then select 1, both through tunnel.run', async () => {
  const signal = new AbortController().signal;
  const target = one();
  const check = async (answer) => {
    const tunnel = stubTunnel(answer);
    // The trial's entry has no extras: open has not run.
    const entry = withTunnel({ kind: 'sqlite', target }, tunnel);
    return { verdict: await sqlite.doctor(entry, { env: {}, secrets: {}, timeoutMs: 7000, signal }), runs: tunnel.runs };
  };
  const good = await check((words) => (words.includes('--version') ? ran({ stdout: VERSION_OUT }) : ran()));
  assert.deepEqual(good.verdict, { ok: true, detail: 'select 1 answered' });
  assert.deepEqual(good.runs, [
    { words: ['sqlite3', ...VERSION_ARGS], options: { timeoutMs: 7000, maxBytes: 16384, signal } },
    {
      words: ['sqlite3', ...FIXED, '-readonly', target.file],
      options: {
        input: 'select 1', timeoutMs: 7000, maxBytes: 16384, signal,
      },
    },
  ]);
  const missing = await check(() => ran({ exitCode: 127, stdout: '', stderr: 'bash: line 1: sqlite3: command not found\n' }));
  assert.deepEqual(missing.verdict, { ok: false, detail: 'sqlite3 was not found on the server' });
  assert.equal(missing.runs.length, 1);
  const noSsh = await check(() => ran({ exitCode: 127, stdout: '', stderr: 'bash: line 1: ssh: command not found\n' }));
  assert.deepEqual(noSsh.verdict, { ok: false, detail: 'bash: line 1: ssh: command not found' });
  assert.equal(noSsh.runs.length, 1);
  const old = await check(() => ran({ stdout: '3.31.1 2020-01-27 x\n' }));
  assert.deepEqual(old.verdict, { ok: false, detail: 'sqlite3 3.37 or later is needed for -safe (found 3.31.1)' });
  const route = await check(() => ran({ exitCode: 255, stdout: '', stderr: RUN_FAILED }));
  assert.deepEqual(route.verdict, { ok: false, detail: RUN_FAILED });
  const late = await check((words) => (words.includes('--version') ? ran({ stdout: VERSION_OUT }) : ran({
    exitCode: 255, stdout: '', stderr: RUN_FAILED, timedOut: true,
  })));
  assert.deepEqual(late.verdict, { ok: false, detail: 'timed out' });
});

test('probe: select 1 on this machine or on the server; anything but exit code 0 is down', async () => {
  const w = sqliteWorld();
  const opened = local(w);
  assert.equal(await sqlite.probe(recorded(opened), { env: w.env, secrets: {}, opened }), 'up');
  assert.deepEqual(w.calls().map((c) => [c.argv, c.stdin]), [[[...FIXED, '-readonly', w.file], 'select 1']]);
  w.reply({ run: { code: 1, stderr: 'Error: unable to open database file\n' } });
  assert.equal(await sqlite.probe(recorded(opened), { env: w.env, secrets: {}, opened }), 'down');
  const tunnel = stubTunnel((words, options, n) => (n === 1 ? ran() : ran({ exitCode: 255, stderr: RUN_FAILED })));
  const remote = withTunnel({ kind: 'sqlite', target: one() }, tunnel);
  assert.equal(await sqlite.probe(recorded(remote), { env: {}, secrets: {}, opened: remote }), 'up');
  assert.equal(await sqlite.probe(recorded(remote), { env: {}, secrets: {}, opened: remote }), 'down');
  assert.equal(tunnel.runs[0].options.input, 'select 1');
  assert.equal(tunnel.runs[0].options.timeoutMs, 10000);
  assert.equal(sqlite.downMessage(recorded(opened), 'down', opened), 'select 1 did not answer');
  assert.equal(sqlite.downMessage(recorded(remote), 'down', remote), 'select 1 did not answer');
  assert.equal(sqlite.backMessage, 'select 1 answers again');
});

test('the session: record, opening line, rule warnings, the tool and the agent notes', () => {
  const target = one();
  const w = sqliteWorld();
  const secretFiles = [path.join(w.base, 'kube.yaml')];
  // An empty block list is left out of the record, as before the field existed; a list with rules is kept.
  const { block: empty, ...bare } = target;
  assert.deepEqual(empty, []);
  const blocking = one({ block: ['delete ...'] });
  assert.deepEqual(sqlite.record({ kind: 'sqlite', target: blocking, program: '/usr/bin/sqlite3' }, { env: w.env, secretFiles, reviewed: false }).block, ['delete ...']);
  // A file here keeps the protected list, as a local target does: decide checks the file with it on every call.
  assert.deepEqual(sqlite.record({ kind: 'sqlite', target, program: '/usr/bin/sqlite3' }, { env: w.env, secretFiles, reviewed: false }), {
    ...bare, program: '/usr/bin/sqlite3', protected: sessionProtected(secretFiles, w.env), state: 'up',
  });
  assert.ok(sessionProtected(secretFiles, w.env).includes(secretFiles[0]));
  // On a server nothing runs here, so there is no program and no protected list, and nothing of the route.
  const reviewedTarget = validateInventory({ reviewers: REVIEWERS, sqlite: [{ ...ENTRY, review: { reviewer: 'rv', policy: 'p' } }] }).sqlite[0];
  const remote = withTunnel({ kind: 'sqlite', target: reviewedTarget }, stubTunnel(() => ran()));
  assert.deepEqual(sqlite.record(remote, { env: w.env, secretFiles, reviewed: true }), {
    ...bare, onServer: true, state: 'up', review: true,
  });
  assert.equal(sqlite.openingMessage(target), '/srv/shop/shop.db, read-only');
  assert.equal(sqlite.openingMessage(one({ readOnly: false })), '/srv/shop/shop.db, read-write');
  assert.deepEqual(sqlite.ruleWarnings(one({ allow: ['select * from t', 'select 1'] })), [
    'allow[0]: "*" matches one value here (a number or a quoted string); write \\* for the SQL star',
  ]);
  assert.equal(sqlite.toolBullet, '- `sqlite_query { target, query, timeout_seconds? }` - run one allowlisted SQL statement on a SQLite target.');
  assert.equal(sqlite.cutHint, 'fewer columns, a WHERE and a LIMIT, or count(*) first');
  const notes = sqlite.agentSection({ ...target, state: 'up' });
  assert.ok(notes.startsWith('### SQLite target `shop` - shop data\n\n- Tool: `sqlite_query` with `target: "shop"` and one SQL statement in `query`.'), notes);
  assert.ok(notes.includes('- Allowed statements: select count(\\*) from orders'));
  assert.ok(notes.includes('no line that starts with `.`'));
  assert.ok(notes.includes("A single-quoted text is a value only: where sqlite would read it as a name (`from 'users'`, `insert into t('a')`, an alias such as `select 1 'n'`) it is refused."), notes);
  // PRAGMA NAME alone is not said to only read: some such pragmas act.
  assert.ok(notes.includes('a PRAGMA with a value (after `=` or in brackets; `PRAGMA name` alone is left to the rules: most such pragmas read a setting, but `optimize`, `wal_checkpoint` and `incremental_vacuum` act)'), notes);
  assert.equal(notes.includes('alone reads a setting'), false);
  assert.ok(notes.includes('- Read-only: sqlite3 opens the file read-only, and a statement that changes data or the schema is refused.'));
  assert.ok(notes.includes('zipfile_cds, realpath, and the names fsdir, zipfile, sqlite_dbpage, sqlite_dbdata, sqlite_dbptr, bytecode, tables_used, sha3_query, sha1_query, pragma_optimize wherever they stand: refused unless a rule of this target writes out the word that does it; a word that `*` or `...` matched, or a part of a regex that is not written out, does not count.'), notes);
  assert.equal(notes.includes('Never allowed'), false);
  assert.equal(notes.includes(REVIEWED), false);
  const writable = sqlite.agentSection({ ...one({ readOnly: false }), description: '', review: true });
  assert.ok(writable.startsWith('### SQLite target `shop`\n'), writable);
  assert.ok(writable.includes('- The user allowed changes on this target.'));
  assert.ok(writable.endsWith(REVIEWED));
  assert.match(sqlite.tool.definition.description, /^Run one SQL statement on a SQLite database file the user opened\./);
});
