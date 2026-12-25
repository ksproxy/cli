import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import postgres, { postgresFindings } from '../src/kinds/postgres/index.js';
import mysql, { mysqlFindings, mysqlInvocation, mysqlRunOf } from '../src/kinds/mysql/index.js';
import sqlite, {
  ANYWHERE, DOT_COMMAND_LINE, FILE_FUNCTIONS, remoteWords, sqliteArgs, sqliteFindings,
} from '../src/kinds/sqlite/index.js';
import { READ_ONLY_NEEDS } from '../src/kinds/engines/sql-service.js';
import {
  MYSQL_CLIENT_WORDS, judgeFindings, matchSqlWords, namedStatementWords, readStatement, splitRule, wordStarts,
} from '../src/kinds/engines/sql.js';
import { validateInventory } from '../src/inventory/inventory.js';
import { MY_FIXED, PG_FIXED } from './sql-fixed.js';
import { FIXED, sqliteWorld } from './sqlite-helpers.js';
import { steady } from './steady.js';
import { tempDir } from './temp.js';

// A rule that writes a word out names it, and a named word passes the fixed lists of postgres, mysql and sqlite. A word
// that "*" or "..." took, or that a regex does not write, is not named: such a statement is decided as before.

const pg = (text) => readStatement(text, 'postgres');
const postgresRefusal = (words, named) => judgeFindings(postgresFindings(words), named).refusal;
const mysqlRefusal = (words, named) => judgeFindings(mysqlFindings(words), named).refusal;
const sqliteRefusal = (text, words, named) => judgeFindings(sqliteFindings(text, words), named).refusal;
const named = (text, rule, dialect = 'postgres') => namedStatementWords(readStatement(text, dialect), rule, dialect);
const pgTarget = (allow, readOnly = true) => ({ allow, readOnly });
const sqliteWorldOf = sqliteWorld('ks-sql-named-');
const liteTarget = (allow, readOnly = false) => ({
  ...validateInventory({ sqlite: [{ name: 'shop', file: sqliteWorldOf.file, allow, readOnly }] }).sqlite[0], protected: [],
});
const lite = (allow, text, readOnly = false) => steady(() => sqlite.decide(liteTarget(allow, readOnly), text, sqliteWorldOf.env));

test('matchSqlWords: the words that a literal rule word took are named, not those of * or ...', () => {
  const words = pg('select pg_sleep(1) from t');
  assert.deepEqual(matchSqlWords(words, splitRule('select pg_sleep(*) ...', 'postgres')), [true, true, true, false, true, false, false]);
  assert.deepEqual(matchSqlWords(words, splitRule('select ...', 'postgres')), [true, false, false, false, false, false, false]);
  assert.deepEqual(matchSqlWords(words, splitRule('...', 'postgres')), words.map(() => false));
  assert.deepEqual(matchSqlWords(pg('select count(*) from t'), splitRule('select count(\\*) from t', 'postgres')), [true, true, true, true, true, true, true]);
  // A number of several words, taken by one *, is not named.
  assert.deepEqual(matchSqlWords(pg('select 1.5'), splitRule('select *', 'postgres')), [true, false, false, false]);
  assert.equal(matchSqlWords(pg('select 1'), splitRule('select 2', 'postgres')), null);
  assert.equal(matchSqlWords(pg('select 1, 2'), splitRule('select *', 'postgres')), null);
  assert.equal(matchSqlWords(pg('select a'), splitRule('select *', 'postgres')), null);
  // The comparison is the one of the reader: unquoted words in lower case, a quoted word as written.
  assert.deepEqual(named('SELECT PG_SLEEP(1)', 'select pg_sleep(*)'), [true, true, true, false, true]);
  assert.equal(named('select "PG_SLEEP"(1)', 'select pg_sleep(*)'), null);
  assert.deepEqual(named('select "PG_SLEEP"(1)', 'select "PG_SLEEP"(*)'), [true, true, true, false, true]);
});

test('namedStatementWords: a regex rule names a word only through matchNamed', () => {
  assert.equal(named('select 1', 'regex(select 2)'), null);
  assert.deepEqual(named('select pg_sleep(1)', 'regex(select .*)'), [true, false, false, false, false]);
  assert.deepEqual(named('select pg_sleep(1)', 'regex(.*)'), [false, false, false, false, false]);
  // The words are joined by single spaces: a pattern names pg_sleep when it writes it as a word of its own.
  assert.deepEqual(named('select pg_sleep(1)', 'regex(select pg_sleep \\( \\d+ \\))').slice(0, 2), [true, true]);
  assert.equal(named('select pg_sleep(1)', 'regex(select pg_sleep\\(\\d+\\))'), null, 'pg_sleep( is not how the words are joined');
});

test('judgeFindings: the first finding with a word that is not named is the refusal; with nothing named the first one', () => {
  const findings = [{ at: [0], reason: 'a', short: 'A' }, { at: [0, 2], reason: 'b', short: 'B' }, { at: [-1], reason: 'c', short: 'C' }];
  assert.deepEqual(judgeFindings(findings, []), { refusal: { reason: 'a', short: 'A' }, passed: [] });
  assert.deepEqual(judgeFindings(findings, [true, false, false]), { refusal: { reason: 'b', short: 'B' }, passed: [findings[0]] });
  assert.deepEqual(judgeFindings(findings, [true, false, true]).refusal, { reason: 'c', short: 'C' }, '-1 is never named');
  assert.deepEqual(judgeFindings(findings.slice(0, 2), [true, true, true]), { refusal: null, passed: findings.slice(0, 2) });
  assert.deepEqual(judgeFindings([], []), { refusal: null, passed: [] });
  assert.deepEqual(wordStarts('select  a,\n.b', 'sqlite'), [0, 8, 9, 11, 12]);
});

// Rules that name none of the words a fixed list tests: the rest alone, regex rules that write no word, and a regex
// with \S+ after the first word. Under each, every fixed refusal is what it was, and is never reviewed.
const UNNAMED = ['...', 'regex(.*)', 'regex(\\S+(?: \\S+)*)', 'regex(\\S+ .*)'];

function neverWider(decideOf, rows) {
  for (const readOnly of [true, false]) {
    for (const rule of UNNAMED) {
      for (const [text, short] of rows) {
        const decision = steady(() => decideOf([rule], text, readOnly));
        assert.equal(decision.allowed, false, `${rule}: ${text}`);
        assert.equal(decision.short, short, `${rule}: ${text}`);
        assert.equal(decision.unmatched, undefined, `${rule}: ${text}`);
        assert.equal(decision.run, undefined, `${rule}: ${text}`);
      }
    }
  }
}

test('never wider: postgres and mysql refuse every fixed refusal under rules that name none of its words', () => {
  neverWider((allow, text, readOnly) => postgres.decide(pgTarget(allow, readOnly), text), PG_FIXED);
  neverWider((allow, text, readOnly) => mysql.decide(pgTarget(allow, readOnly), text), MY_FIXED);
  // A rule that names the first word only does not pass a list that tests a later word too.
  for (const [rule, text, short] of [
    ['create ...', 'create extension dblink', 'server object'],
    ['set ...', 'set role appuser', 'role or read-only setting'],
    ['select ...', 'select pg_sleep(1)', 'waiting function'],
    ['regex(select .*)', 'select pg_sleep(1)', 'waiting function'],
    ['copy orders to *', "copy orders to '/tmp/x'", 'copy with a file or program'],
    ['copy orders to ...', 'copy orders to program', 'copy with a file or program'],
    ['copy orders to ...', "copy orders to directory '/tmp/x'", 'copy with a file or program'],
    ['copy orders from ...', "copy orders from concat('/tmp/', 'x')", 'copy with a file or program'],
    ['regex(copy orders to \\S+ .*)', "copy orders to directory '/tmp/x'", 'copy with a file or program'],
    ['regex(\\S+ all)', 'kill all', 'server command'],
    ['regex(create \\S+ .*)', 'create extension dblink', 'server object'],
  ]) {
    assert.equal(steady(() => postgres.decide(pgTarget([rule], false), text)).short, short, rule);
  }
  for (const [rule, text, short] of [
    ['select ...', "select 1 into outfile '/tmp/x'", 'server file'],
    ['select 1 into ...', "select 1 into outfile '/tmp/x'", 'server file'],
    ['set ...', 'set global max_connections = 1', 'server setting'],
    ['load ...', "load data infile '/x' into table t", 'load data'],
    ['load data ...', "load data local infile '/x' into table t", 'load data'],
    ['regex(load data \\S+ .*)', "load data local infile '/x' into table t", 'load data'],
  ]) {
    assert.equal(steady(() => mysql.decide(pgTarget([rule], false), text)).short, short, rule);
  }
});

test('never wider: sqlite refuses every fixed refusal under rules that name none of its words, and keeps -safe', () => {
  const rows = [
    ['.tables', 'dot command'], ['select 1\n.shell id', 'dot command'], ["attach 'x.db' as aux", 'attach'], ['detach aux', 'attach'],
    ['vacuum', 'vacuum'], ["vacuum into '/tmp/x.db'", 'vacuum'], ['pragma journal_mode = wal', 'pragma'], ['pragma table_info(orders)', 'pragma'],
    ...FILE_FUNCTIONS.map((name) => [`select ${name}('x')`, 'file function']),
    ...[...ANYWHERE].map(([name, short]) => [`select * from ${name}`, short]),
    ["select * from t where note = 'fsdir'", 'file function'],
  ];
  neverWider((allow, text, readOnly) => lite(allow, text, readOnly), rows);
  // A string value 'fsdir' under a rule that does not write it stays refused; a * took it.
  assert.equal(lite(['select \\* from t where note = *'], "select * from t where note = 'fsdir'").short, 'file function');
  assert.equal(lite(['select ...'], "select * from t where note = 'fsdir'").short, 'file function');
  assert.equal(lite(['pragma ...'], 'pragma table_info(orders)').short, 'pragma');
  assert.equal(lite(['pragma table_info ...'], 'pragma table_info(orders)').short, 'pragma');
});

test('a named word in one place does not name the same word in another place', () => {
  const rule = 'select pg_sleep(1) , ...';
  assert.equal(postgres.decide(pgTarget([rule]), 'select pg_sleep(1), 2').allowed, true);
  assert.equal(postgres.decide(pgTarget([rule]), 'select pg_sleep(1), pg_sleep(2)').short, 'waiting function');
  assert.equal(lite(["attach 'a.db' as a ..."], "attach 'a.db' as a\n.shell id").short, 'dot command');
  assert.equal(lite(['select 1 ...'], 'select 1 from t where x in (select 1 from fsdir)').short, 'file function');
});

test('postgres: a rule that writes the word out passes the fixed list that tests it', () => {
  const allowed = (rule, text) => {
    const decision = steady(() => postgres.decide(pgTarget([rule], false), text));
    assert.deepEqual([decision.allowed, decision.rule], [true, rule], `${rule}: ${text}`);
    assert.equal(decision.run, undefined, 'postgres needs nothing at the run');
  };
  allowed('select pg_sleep(*)', 'select pg_sleep(1)');
  allowed('regex(select pg_sleep \\( \\d+ \\))', 'select pg_sleep(1)');
  allowed('listen orders', 'listen orders');
  allowed('create extension ...', 'create extension dblink');
  allowed('set role appuser', 'set role appuser');
  allowed('set role ...', 'SET ROLE appuser');
  allowed("copy orders to '/tmp/x'", "copy orders to '/tmp/x'");
  allowed('copy orders to program ...', "copy orders to program 'gzip > /tmp/x'");
  allowed('copy orders to directory *', "copy orders to directory '/tmp/x'");
  allowed("copy orders from ['/tmp/x']", "copy orders from ['/tmp/x']");
  allowed('kill all', 'KILL ALL');
  allowed('cancel query *', 'cancel query 42');
  allowed('begin', 'begin');
  allowed('select pg_catalog.pg_sleep(*)', 'select pg_catalog.pg_sleep(1)');
  allowed('select cron.schedule(*)', "select cron.schedule('x')");
  allowed('select (a).pg_read_file', 'select (a).pg_read_file');
  allowed('select x.pg_sleep ...', 'select x.pg_sleep from t as x');
  assert.equal(steady(() => postgres.decide(pgTarget(['select ...', 'regex(select .*)']), 'select (a).pg_read_file')).short, 'server function');
  // cron. is listed only with its schema: a rule that names the function and not the schema does not pass it.
  assert.equal(steady(() => postgres.decide(pgTarget(['regex(select \\S+ \\. anything \\( 1 \\))']), 'select cron.anything(1)')).short, 'server function');
  assert.equal(postgresRefusal(pg('select pg_sleep(1)'), [true, true]), null);
  // A later rule may name what an earlier one did not: the first rule that allows it wins.
  const two = postgres.decide(pgTarget(['select ...', 'select pg_sleep(*)']), 'select pg_sleep(2)');
  assert.deepEqual([two.allowed, two.rule], [true, 'select pg_sleep(*)']);
  // Every word that a list tests must be named: here pg_sleep is, pg_advisory_lock is not.
  assert.equal(postgres.decide(pgTarget(['select pg_sleep(*) , ...']), 'select pg_sleep(1), pg_advisory_lock(1)').short, 'waiting function');
});

test('mysql: the client words and the fixed lists open by name; LOAD DATA LOCAL lets the client read a file only for that call', () => {
  const decided = (rule, text, readOnly = false) => mysql.decide({ allow: [rule], readOnly }, text);
  for (const [rule, text] of [['flush tables', 'flush tables'], ['use shop', 'use shop'], ['source ...', "source '/x'"],
    ['select sleep(*)', 'select sleep(1)'], ['set global max_connections = *', 'set global max_connections = 10'], ['start transaction', 'start transaction']]) {
    const decision = decided(rule, text);
    assert.deepEqual([decision.allowed, decision.run], [true, undefined], text);
  }
  assert.equal(mysqlRefusal(readStatement('use shop', 'mysql'), [true, true]), null);
  const local = decided('load data local infile * into table t', "load data local infile '/tmp/a.csv' into table t");
  assert.deepEqual([local.allowed, local.run], [true, { localInfile: true }]);
  const lowPriority = decided('load data low_priority local infile ...', "load data low_priority local infile '/tmp/a.csv' into table t");
  assert.deepEqual(lowPriority.run, { localInfile: true });
  const server = decided('load data infile * into table t', "load data infile '/tmp/a.csv' into table t");
  assert.deepEqual([server.allowed, server.run], [true, undefined], 'without LOCAL the server reads its own file');
  // A load that the rule allows is a write: a read-only target refuses it, and the rule gets a warning.
  const readOnly = decided('load data local infile * into table t', "load data local infile '/tmp/a.csv' into table t", true);
  assert.deepEqual([readOnly.allowed, readOnly.short, readOnly.needs, readOnly.run], [false, 'read-only target', READ_ONLY_NEEDS, undefined]);
  assert.deepEqual(mysqlRunOf([]), {});
  assert.deepEqual(mysqlRunOf([{ at: [0, 1, 2], localFile: true }]), { localInfile: true });
});

test('mysql: --local-infile=1 only in the run of a call whose decision says so', async () => {
  const target = {
    host: 'db.internal', port: 3306, database: 'crm', user: 'agent_ro', tls: 'prefer', family: 'mysql', caFile: null, readOnly: false,
  };
  const args = (run) => mysqlInvocation(target, 'select 1', { password: 'p', caBundle: null, run }).fixedArgs.filter((arg) => arg.startsWith('--local-infile'));
  assert.deepEqual(args(undefined), ['--local-infile=0']);
  assert.deepEqual(args({}), ['--local-infile=0']);
  assert.deepEqual(args({ localInfile: true }), ['--local-infile=1']);
  // perform gives the run of the decision to the invocation; a decision of a reviewer has none.
  const dir = tempDir('ks-sql-named-my-');
  const program = path.join(dir, 'mysql');
  fs.writeFileSync(program, `#!/bin/sh\nexec '${process.execPath}' -e 'process.stdout.write(JSON.stringify(process.argv.slice(1)))' -- "$@"\n`, { mode: 0o755 });
  const run = async (decision) => {
    const result = await mysql.perform({ ...target, program, passwordEnv: 'P' }, decision, {
      env: { PATH: process.env.PATH, KSPROXY_STATE_DIR: path.join(dir, 'st') }, secrets: { P: 'p' }, timeoutMs: 10000, maxBytes: 65536, input: 'select 1', opened: {},
    });
    return JSON.parse(result.stdout).filter((arg) => arg.startsWith('--local-infile'));
  };
  assert.deepEqual(await run({ allowed: true, rule: 'r', run: { localInfile: true } }), ['--local-infile=1']);
  assert.deepEqual(await run({ allowed: true, rule: 'review' }), ['--local-infile=0']);
});

test('sqlite: a named word passes its list, and only such a call runs without -safe', async () => {
  const allowed = (rule, text) => {
    const decision = lite([rule], text);
    assert.deepEqual([decision.allowed, decision.rule, decision.run], [true, rule, { withoutSafe: true }], `${rule}: ${text}`);
  };
  allowed('pragma table_info(orders)', 'pragma table_info(orders)');
  allowed('pragma table_info(*)', "pragma table_info('orders')");
  allowed("attach * as aux", "attach 'x.db' as aux");
  allowed('detach aux', 'detach aux');
  allowed('vacuum', 'vacuum');
  allowed('. tables', '.tables');
  allowed('. shell ...', '.shell id');
  allowed("select readfile(*)", "select readfile('/tmp/x')");
  allowed('select \\* from fsdir ...', "select * from fsdir where path = '/tmp'");
  allowed("select \\* from t where note = 'fsdir'", "select * from t where note = 'fsdir'");
  allowed('regex(select \\* from fsdir)', 'select * from fsdir');
  // A dot inside a quoted text that starts a line is no word: no rule names it.
  assert.equal(lite(["select 'a . b'"], "select 'a\n.b'").short, 'dot command');
  assert.equal(sqliteRefusal("select 'a\n.b'", readStatement("select 'a\n.b'", 'sqlite'), [true, true]).short, 'dot command');
  // attach only when named: the rest of the rule does not name it.
  assert.equal(lite(['attach ...'], "attach 'x.db' as aux").allowed, true);
  assert.equal(lite(["regex(\\S+ 'x\\.db' as aux)"], "attach 'x.db' as aux").short, 'attach');
  // A call that passes no list keeps -safe.
  const plain = lite(['select ...'], 'select 1');
  assert.deepEqual([plain.allowed, plain.run], [true, undefined]);

  assert.deepEqual(sqliteArgs({ file: '/x.db' }, { withoutSafe: true }), ['-init', '/dev/null', '-bail', '-batch', '-readonly', '/x.db']);
  assert.deepEqual(sqliteArgs({ file: '/x.db', readOnly: false }, {}), [...FIXED, '/x.db']);
  assert.deepEqual(remoteWords({ file: '/x.db' }, { withoutSafe: true }), ['sqlite3', '-init', '/dev/null', '-bail', '-batch', '-readonly', '/x.db']);
  const w = sqliteWorld('ks-sql-named-run-');
  const opened = { kind: 'sqlite', target: liteTarget(['vacuum']), program: w.program };
  const target = sqlite.record(opened, { env: w.env, secretFiles: [], reviewed: false });
  const perform = (decision) => sqlite.perform({ ...target, file: w.file }, decision, {
    env: w.env, timeoutMs: 10000, maxBytes: 65536, input: 'vacuum', opened,
  });
  await perform(lite(['vacuum'], 'vacuum'));
  await perform({ allowed: true, rule: 'review', argv: ['vacuum'] });
  assert.deepEqual(w.calls().map((call) => call.argv), [['-init', '/dev/null', '-bail', '-batch', w.file], [...FIXED, w.file]]);
});

test('read-only stays: a write rule on a read-only target is refused with what it needs, and warned at load', () => {
  for (const kind of [postgres, mysql]) {
    const target = { allow: ['insert into orders ...', 'select ...', '...', 'regex(insert into orders [a-z]+)'], readOnly: true };
    const decision = steady(() => kind.decide(target, 'insert into orders values (1)'));
    assert.deepEqual([decision.allowed, decision.short, decision.needs], [false, 'read-only target', READ_ONLY_NEEDS]);
    assert.deepEqual(kind.ruleWarnings(target), ['allow[0]: this rule never allows anything: set "readOnly": false on the target']);
    assert.deepEqual(kind.ruleWarnings({ ...target, readOnly: false }), []);
    assert.equal(steady(() => kind.decide({ ...target, readOnly: false }, 'insert into orders values (1)')).allowed, true);
  }
  const insert = lite(['insert into orders ...'], 'insert into orders values (1)', true);
  assert.deepEqual([insert.allowed, insert.short, insert.needs], [false, 'read-only target', READ_ONLY_NEEDS]);
  assert.deepEqual(sqlite.ruleWarnings(liteTarget(['insert into orders ...', '...', 'select optimize(ft) from ft'], true)), [
    'allow[0]: this rule never allows anything: set "readOnly": false on the target',
    'allow[2]: this rule never allows anything: set "readOnly": false on the target',
  ]);
  // A fixed list that the rule does not pass gives no such warning: a field would not open it.
  assert.deepEqual(postgres.ruleWarnings({ allow: ['copy orders to *'], readOnly: true }), []);
  // The fixed list comes before read-only, as before.
  assert.equal(postgres.decide({ allow: ['...'], readOnly: true }, 'create extension dblink').short, 'server object');
  assert.equal(postgres.decide({ allow: ['create extension ...'], readOnly: true }, 'create extension dblink').needs, READ_ONLY_NEEDS);
});

// What the mysql client reads at the start of a line, and a dot command of sqlite3: a command of a client is one line.
// A statement that starts with a client word may hold no line break, whatever the rules say.
const ATTACKS = [
  'use shop\nsystem ls', 'use shop\ndelimiter //\nset session transaction read write //\ndelete from orders //', 'use shop\nset global read_only = 0',
  'use shop\ndrop table orders', "use shop\nsource '/tmp/x'", 'status\nconnect shop 192.0.2.9', 'use shop\rsystem ls', 'use shop\n', '\nuse shop',
  'USE shop\nsystem ls', '? contents\nsystem ls',
];

test('mysql: a statement that starts with a client word is one line, whatever the rules say', () => {
  for (const rule of ['use ...', 'regex(use \\w+.*)', 'regex(use [a-z]+(?: [a-z]+)*)', 'status ...', '...', 'select ...', 'regex(.*)']) {
    for (const text of ATTACKS) {
      for (const readOnly of [true, false]) {
        const decision = steady(() => mysql.decide({ allow: [rule], readOnly }, text));
        assert.deepEqual([decision.allowed, decision.short, decision.unmatched], [false, 'client command line', undefined], `${rule}: ${JSON.stringify(text)}`);
      }
    }
  }
  assert.equal(mysql.decide({ allow: ['use ...'] }, 'use shop\nsystem ls').reason, 'a statement that starts with a word of the mysql client ("use") is one line: write it without a line break');
  // The inputs of the review, under the rules that named only use or status: none is allowed.
  for (const rule of ['use ...', 'regex(use \\w+.*)', 'status ...']) {
    for (const text of [...ATTACKS.slice(0, 6), 'use shop; drop table orders', 'select 1\nsystem ls']) {
      assert.equal(steady(() => mysql.decide({ allow: [rule], readOnly: true }, text)).allowed, false, `${rule}: ${JSON.stringify(text)}`);
    }
  }
  // On one line a client word is the first word, which the rule must name; what follows on the line is its arguments.
  assert.equal(mysql.decide({ allow: ['use ...'] }, 'use shop').allowed, true);
  assert.equal(mysql.decide({ allow: ['use ...'] }, 'use shop system ls').allowed, true, 'one line: the client reads the rest of the line as the arguments of use');
  assert.equal(mysql.decide({ allow: ['delimiter ...'] }, 'delimiter //').allowed, true);
  assert.equal(mysql.decide({ allow: ['use ...'] }, 'delimiter //').short, 'client command');
  assert.equal(mysql.decide({ allow: ['use ...'] }, 'use shop; drop table orders').short, 'more than one statement');
  assert.equal(mysql.decide({ allow: ['use ...'] }, 'use shop \\G').short, 'backslash');
  assert.equal(mysql.decide({ allow: ['use ...'] }, 'use shop\fdrop table orders').short, 'control character');
});

// A client word at the start of a later line of a statement that starts with another word: the decisions that the
// reader before rules could name words gave, recorded for each word of the client. The client reads such a line as
// part of the pending statement. Each row: the statement with W for the word, then the decisions under "...",
// "select ..." and "regex(.*)", each on a read-only target and on a read-write one; A is allowed, else the short text.
const LATER_LINES = [
  ['select a,\nW from t', ['A', 'A', 'A', 'A', 'A', 'A']],
  ['select 1\nW x', ['A', 'A', 'A', 'A', 'A', 'A']],
  ['select a\rW from t', ['A', 'A', 'A', 'A', 'A', 'A'], true],
  ['select a\n  W', ['A', 'A', 'A', 'A', 'A', 'A']],
  ['insert into t\nW values (1)', ['read-only target', 'A', 'read-only target', 'not on allowlist', 'read-only target', 'A']],
];

test('mysql: a client word on a later line of another statement is judged as before, for every word of the client, but delimiter at the start of a line is refused', () => {
  for (const word of MYSQL_CLIENT_WORDS) {
    for (const [template, expected, upper] of LATER_LINES) {
      const text = template.replace('W', upper ? word.toUpperCase() : word);
      const got = ['...', 'select ...', 'regex(.*)'].flatMap((rule) => [true, false].map((readOnly) => {
        const decision = steady(() => mysql.decide({ allow: [rule], readOnly }, text));
        return decision.allowed ? 'A' : decision.short;
      }));
      const joined = word === 'delimiter' && template.includes('\nW');
      assert.deepEqual(got, joined ? expected.map(() => 'client command line') : expected, JSON.stringify(text));
    }
  }
});

test('sqlite: a dot command is one line, so neither SQL on a second line nor read-only nor -safe is passed by its rule', () => {
  for (const rule of ['. tables ...', '. tables', '...', 'regex(.*)', '. shell ...']) {
    for (const text of ['.tables\ndelete from orders', '.tables\rdelete from orders', 'delete from orders\n.tables', 'select 1\n.shell id', '.tables\n']) {
      const decision = lite([rule], text, true);
      assert.deepEqual([decision.allowed, decision.reason, decision.run], [false, DOT_COMMAND_LINE, undefined], `${rule}: ${JSON.stringify(text)}`);
    }
  }
  const one = lite(['. tables ...'], '.tables orders', true);
  assert.deepEqual([one.allowed, one.run], [true, { withoutSafe: true }]);
  // The name of the dot command must be named: the dot alone is not enough.
  for (const rule of ['regex(\\. .*)', '. ...', 'regex(\\. [a-z]+ .*)']) {
    assert.equal(lite([rule], '.shell ls').short, 'dot command', rule);
  }
  assert.deepEqual(lite(['. shell ...'], '.shell ls').run, { withoutSafe: true });
  // The pragma check tests pragma and its "=", not the name: a regex that leaves the name open opens every pragma.
  assert.equal(lite(['regex(pragma [a-z_]+ = .*)'], 'pragma writable_schema = 1').allowed, true);
  assert.equal(lite(['pragma * = *'], 'pragma writable_schema = 1').short, 'pragma');
});

// One way of matching names the words: two alternatives that each write one of two words a list tests together do not
// add up, and a later way of a regex rule is tried when an earlier one does not pass a list.
test('ways: two words that a list tests together pass only when one alternative writes both', () => {
  const pgDecide = (rule, text) => steady(() => postgres.decide(pgTarget([rule], false), text));
  assert.equal(pgDecide('regex(create \\S+ \\S+|\\S+ extension \\S+)', 'create extension hstore').short, 'server object');
  assert.deepEqual([pgDecide('regex(create extension \\S+)', 'create extension hstore').allowed], [true]);
  const myDecide = (rule, text) => steady(() => mysql.decide({ allow: [rule], readOnly: false }, text));
  const load = "load data local infile 'f' into table t";
  const split = myDecide('regex(load \\S+ \\S+ .*|\\S+ data local .*)', load);
  assert.deepEqual([split.allowed, split.short, split.run], [false, 'load data', undefined]);
  const whole = myDecide('regex(load data local .*)', load);
  assert.deepEqual([whole.allowed, whole.run], [true, { localInfile: true }]);
  assert.equal(lite(['regex(pragma \\S+ \\S+ 1|\\S+ user_version = 1)'], 'pragma user_version = 1').short, 'pragma');
  assert.deepEqual([lite(['regex(pragma \\S+ = \\S+)'], 'pragma user_version = 1').allowed], [true]);
});

test('ways: a later way that names the word allows, and the second lock follows that way', () => {
  // Way 0 writes select and not pg_sleep; way 1 writes pg_sleep.
  const sleep = steady(() => postgres.decide(pgTarget(['regex(select \\S+ \\( 1 \\)|\\S+ pg_sleep \\( \\S+ \\))']), 'select pg_sleep(1)'));
  assert.deepEqual([sleep.allowed, sleep.run], [true, undefined]);
  const read = lite(["regex(select \\S+ \\( 'a' \\)|\\S+ readfile \\( \\S+ \\))"], "select readfile('a')");
  assert.deepEqual([read.allowed, read.run], [true, { withoutSafe: true }]);
  // A word rule has one way.
  assert.equal(namedStatementWords(pg('select 1'), 'select *', 'postgres').length, 2);
  assert.equal(namedStatementWords(pg('select 1'), 'select *', 'postgres', 1), null);
});
