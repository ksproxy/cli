import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import os from 'node:os';
import postgres, { postgresFindings, postgresServer, psqlInvocation } from '../src/kinds/postgres/index.js';
import mysql, { clientFamily, mysqlFindings, mysqlInvocation, mysqlServer } from '../src/kinds/mysql/index.js';
import { tlsFailure, writesData } from '../src/kinds/engines/sql-service.js';
import { judgeFindings, readStatement } from '../src/kinds/engines/sql.js';
import {
  KINDS, kindByFlag, kindByKey, kindByTool, secretFilesOf,
} from '../src/kinds/index.js';
import { mysqlBin, psqlBin } from '../src/inventory/paths.js';
import { checkKind } from './kind-contract.js';
import { InventoryError, validateInventory } from '../src/inventory/inventory.js';
import { reviewRoute, toolDefinitions } from '../src/server/tools.js';
import { agentMdText } from '../src/cli/agent-md.js';
import { MY_FIXED, PG_FIXED, TLS_TEXT } from './sql-fixed.js';

// The refusal of the fixed list of a kind when no rule names a word.
const postgresRefusal = (words) => judgeFindings(postgresFindings(words), []).refusal;
const mysqlRefusal = (words) => judgeFindings(mysqlFindings(words), []).refusal;
import { steady } from './steady.js';
import { tempDir } from './temp.js';

const steadyDecide = (kind, ...args) => steady(() => kind.decide(...args));

const fakePsql = fileURLToPath(new URL('./fixtures/fake-psql.js', import.meta.url));
const fakeMysql = fileURLToPath(new URL('./fixtures/fake-mysql.js', import.meta.url));

const pgEntry = (extra = {}) => ({
  name: 'shop', host: 'db.internal', port: 5432, database: 'shop', user: 'agent_ro', passwordEnv: 'SHOP_DB_PASSWORD', allow: ['select ...'], ...extra,
});
const myEntry = (extra = {}) => ({
  name: 'crm', host: 'crm-db.internal', database: 'crm', user: 'agent_ro', passwordEnv: 'CRM_DB_PASSWORD', allow: ['select ...'], ...extra,
});
const onePg = (extra) => validateInventory({ postgres: [pgEntry(extra)] }).postgres[0];
const oneMy = (extra) => validateInventory({ mysql: [myEntry(extra)] }).mysql[0];
function fails(one, extra, message) {
  assert.throws(() => one(extra), (err) => {
    assert.ok(err instanceof InventoryError, err.message);
    assert.equal(err.message, message);
    return true;
  });
}

test('postgres and mysql are brokered kinds appended to the list and meet the contract', () => {
  assert.equal(KINDS[8], postgres);
  assert.equal(KINDS[9], mysql);
  for (const [kind, key, flag, label, tool] of [[postgres, 'postgres', 'pg', 'pg', 'postgres_query'], [mysql, 'mysql', 'mysql', 'my', 'mysql_query']]) {
    checkKind(kind, KINDS);
    assert.equal(kindByKey(key), kind);
    assert.equal(kindByFlag(flag), kind);
    assert.equal(kindByTool(tool), kind);
    assert.deepEqual([kind.brokered, kind.label, kind.word, kind.tool.detailKey, kind.tool.detailIsArray], [true, label, key, 'query', false]);
    assert.deepEqual(Object.keys(kind.tool.definition.inputSchema.properties), ['target', 'query', 'timeout_seconds']);
  }
});

test('psqlBin and mysqlBin: the override for tests, else the client name', () => {
  assert.equal(psqlBin({}), 'psql');
  assert.equal(psqlBin({ KSPROXY_PSQL: '/x/psql' }), '/x/psql');
  assert.equal(mysqlBin({}), 'mysql');
  assert.equal(mysqlBin({}, 'mariadb'), 'mariadb');
  assert.equal(mysqlBin({ KSPROXY_MYSQL: '/x/my' }, 'mariadb'), '/x/my');
  assert.equal(typeof psqlBin(), 'string');
  assert.equal(typeof mysqlBin(), 'string');
});

test('an entry is validated into a target, with read-only on, the default port and the default client', () => {
  assert.deepEqual(onePg({ description: 'd', review: undefined }), {
    kind: 'postgres', name: 'shop', host: 'db.internal', port: 5432, database: 'shop', user: 'agent_ro', passwordEnv: 'SHOP_DB_PASSWORD', readOnly: true, tls: 'prefer', caFile: null, description: 'd', allow: ['select ...'], block: [],
  });
  assert.equal(onePg({ port: undefined }).port, 5432);
  assert.equal(onePg({ readOnly: false }).readOnly, false);
  assert.equal(onePg({ readOnly: true }).readOnly, true);
  assert.deepEqual(onePg({ allow: undefined }).allow, []);
  assert.deepEqual(oneMy({}), {
    kind: 'mysql', name: 'crm', host: 'crm-db.internal', port: 3306, database: 'crm', user: 'agent_ro', passwordEnv: 'CRM_DB_PASSWORD', readOnly: true, tls: 'prefer', caFile: null, client: 'mysql', description: '', allow: ['select ...'], block: [],
  });
  assert.equal(oneMy({ client: 'mariadb' }).client, 'mariadb');
  assert.equal(onePg({ host: 'h'.repeat(253) }).host.length, 253);
  assert.equal(onePg({ host: '10.0.0.5' }).host, '10.0.0.5');
  assert.equal(onePg({ database: 'd'.repeat(63), user: 'u.x_y-z' }).database.length, 63);
  assert.equal(onePg({ port: 1 }).port, 1);
  assert.equal(onePg({ port: 65535 }).port, 65535);
});

test('every mistake in an entry is an inventory error; no value can become an option of the client', () => {
  for (const [one, label] of [[onePg, 'postgres "shop"'], [oneMy, 'mysql "crm"']]) {
    fails(one, { shell: 1 }, `${label}: unknown field "shell"`);
    const host = `${label}: host: must be a host name or address of letters, digits, "." and "-", at most 253 characters, not starting with "-"`;
    for (const value of [undefined, '', '-oProxyCommand=x', '--host=evil', '.x', 'a b', 'a_b', 'a:1', '::1', 'h'.repeat(254), 5, 'a\nb']) fails(one, { host: value }, host);
    for (const value of [0, 65536, '5432', 1.5, -1]) fails(one, { port: value }, `${label}: port: must be an integer from 1 to 65535`);
    for (const field of ['database', 'user']) {
      const message = `${label}: ${field}: must be 1 to 63 letters, digits, "_", "-" and ".", not starting with "-"`;
      for (const value of [undefined, '', '--host=evil', '-x', 'a b', 'a;b', 'a=b', 'd'.repeat(64), 5, 'é']) fails(one, { [field]: value }, message);
    }
    fails(one, { passwordEnv: undefined }, `${label}: needs credentials.password: { from, key }`);
    fails(one, { passwordEnv: 'KSPROXY_PW' }, `${label}: passwordEnv: must be the name of an environment variable (capitals, digits and "_") that does not start with KSPROXY_`);
    fails(one, { passwordEnv: 'HOME' }, `${label}: passwordEnv: HOME is a variable the session needs; name a variable that must hold only the password`);
    fails(one, { readOnly: 'yes' }, `${label}: readOnly: must be true or false`);
    fails(one, { allow: 'any' }, `${label}: allow: "any" is not supported for ${label.split(' ')[0]} targets; list the statements`);
    fails(one, { allow: 'select' }, `${label}: allow: must be a list of rules`);
    fails(one, { allow: ['select ... x'] }, `${label}: allow[0]: "..." must be the last word of the rule: select ... x`);
    fails(one, { allow: ['select 1', 'select count(...)'] }, `${label}: allow[1]: "..." must be the last word of the rule`);
    fails(one, { allow: ['select \\d'] }, `${label}: allow[0]: a backslash is refused outside a quoted string: the database client reads it as its own command`);
    fails(one, { allow: ['select 1 -- x'] }, `${label}: allow[0]: a comment is refused in a ${label.split(' ')[0]} statement`);
    fails(one, { allow: ['regex(a(b)'] }, `${label}: allow[0]: regex does not compile: ${(() => { try { RegExp('a(b'); } catch (err) { return err.message; } return ''; })()}`);
    fails(one, { review: { reviewer: 'r', policy: 'p', programs: ['ls'] } }, `${label}: review.programs: is only for local targets`);
  }
  fails(onePg, { client: 'mysql' }, 'postgres "shop": unknown field "client"');
  for (const value of ['psql', 5, '', null]) fails(oneMy, { client: value }, 'mysql "crm": client: must be "mysql" or "mariadb"');
});

// Rules that name no word that a fixed list tests: the rest, a regex that writes no word, and select.
function decideAll(kind, rows, readOnly) {
  const target = { allow: ['regex(.*)', 'regex(\\S+(?: \\S+)*)', '...', 'select ...'], readOnly };
  for (const [text, short] of rows) {
    const decision = steadyDecide(kind, target, text);
    assert.equal(decision.allowed, false, text);
    assert.equal(decision.short, short, text);
    assert.equal(decision.unmatched, undefined, `${text}: a fixed refusal is never reviewed`);
    assert.equal(typeof decision.reason, 'string');
  }
}

test('the fixed refusals win over rules that name none of their words, in read-only and read-write mode', () => {
  for (const readOnly of [true, false]) {
    decideAll(postgres, PG_FIXED, readOnly);
    decideAll(mysql, MY_FIXED, readOnly);
  }
  assert.equal(postgresRefusal(readStatement("copy orders to 'x'", 'postgres')).reason, 'COPY with a file or a program reads or writes files, or runs a program, on the database server');
  assert.equal(postgresRefusal(readStatement('do x', 'postgres')).reason, '"do" runs code or acts on the server outside one query');
  assert.equal(postgresRefusal(readStatement('drop role x', 'postgres')).reason, '"drop" of this object can run code, change rights or reach outside the database');
  assert.equal(postgresRefusal(readStatement('set role x', 'postgres')).reason, 'changing the role, the transaction or the read-only setting is refused: no rule of this target names it');
  assert.equal(postgresRefusal(readStatement('commit', 'postgres')).reason, '"commit" controls the transaction or a cursor; each statement runs on its own');
  assert.equal(postgresRefusal(readStatement("select pg_ls_dir('.')", 'postgres')).reason, 'the function pg_ls_dir reads or writes server files, runs SQL given as text, or acts on the server');
  assert.equal(mysqlRefusal(readStatement('load data infile x', 'mysql')).reason, 'LOAD DATA and LOAD XML read a file on the database server or on this machine');
  assert.equal(mysqlRefusal(readStatement('select 1 into outfile x', 'mysql')).reason, 'INTO OUTFILE, INTO DUMPFILE and DATA or INDEX DIRECTORY write files on the database server');
  assert.equal(mysqlRefusal(readStatement('flush logs', 'mysql')).reason, '"flush" acts on the server, its rights or its replication');
  assert.equal(mysqlRefusal(readStatement('xa start x', 'mysql')).reason, '"xa" controls the transaction or runs a prepared statement; each statement runs on its own');
  assert.equal(mysqlRefusal(readStatement('set global x = 1', 'mysql')).reason, 'changing a global setting, a password, the transaction or the read-only setting is refused: no rule of this target names it');
  assert.equal(mysqlRefusal(readStatement('create user x', 'mysql')).reason, '"create" of this object can run code, change rights or change the server');
  assert.equal(mysqlRefusal(readStatement("select load_file('x')", 'mysql')).reason, 'the function load_file reads server files or runs a program');
  assert.equal(postgresRefusal(readStatement('select cron.schedule(1)', 'postgres')).reason, 'the function cron.schedule reads or writes server files, runs SQL given as text, or acts on the server');
  assert.equal(postgresRefusal(readStatement('select pg_sleep(1)', 'postgres')).reason, 'the function pg_sleep waits or takes a lock on the server');
  assert.equal(postgresRefusal(readStatement('select (a).pg_sleep', 'postgres')).reason, 'the function pg_sleep waits or takes a lock on the server');
  assert.equal(mysqlRefusal(readStatement('select sleep(1)', 'mysql')).reason, 'the function sleep waits, repeats work or takes a lock on the server, and the time limit does not always stop it there');
});

test('what the fixed refusals leave to the rules', () => {
  const pgOk = [
    'select * from orders', 'copy orders to stdout', "copy (select 'program') to stdout", 'copy t from stdin', 'vacuum t',
    "select current_setting('role')", 'create table role_log (role text)', 'create view v as select user', 'create index i on t (x)',
    'alter table t add column c int', 'drop table t', "set search_path = 'x'", 'set statement_timeout = 5', 'show role',
    'select pg_read_file from t', 'select lo_get(5)',
    // The names of COLUMN_NAMES after a dot.
    'select j.schedule from cron.job j', 'select * from cron.job', 'select cron.job.schedule from cron.job', 'select * from cron.job_run_details',
    'select * from pg_catalog.pg_file_settings', 'select pg_catalog.pg_file_settings.name from pg_catalog.pg_file_settings',
    'select (a.b).c, t.sleep, t.pg_size from t', 'select pg_sleep.a from pg_sleep', "select '(1).pg_sleep' from t",
    'explain select 1', "select 'pg_read_file(' from t", 'values (1)', 'table t',
    'select a from t where b to x',
    // A column or a table called directory, kill, cancel, backup or snapshot, and COPY to stdout around them.
    'select directory from t', 'select * from directory', 'select kill from t', 'select * from kill', 'select * from t where kill = 1',
    'select backup, snapshot, cancel from t', 'select add, remove, assume, exit from t', 'create table service (account int)', 'create domain service account', 'select * from service', 'alter table t add column x int', 'copy directory to stdout', 'copy t (directory) to stdout', 'copy kill from stdin',
    'copy (select * from directory) to stdout', 'copy (select a from t where b in (select 1 from u)) to stdout',
    "copy (select extract(year from d) from t) to stdout with (format csv)", 'COPY T TO STDOUT', 'copy t to stdout (format csv)',
    'copy t to stdout csv header', 'copy t from stdin;', 'copy', 'copy (select cancel from t) to stdout', "select replace(a, 'x', 'y') from t", 'set search_path = global_x',
  ];
  for (const text of pgOk) assert.equal(postgresRefusal(readStatement(text, 'postgres')), null, text);
  const myOk = [
    'select * from t', 'show tables', 'describe t', 'load index into cache t', 'set @x = 1', "set names 'utf8mb4'", 'set sql_mode = x',
    'create table t (user int)', 'create view v as select user from t', 'alter table t add column c int', 'do 1', "select 'into outfile'",
    'select x into @y from t', 'select load_file from t', 'rename table a to b', 'replace into t values (1)', 'select * from data',
    'select * from backup', 'select restore, admin, plan, query from t', 'trace select * from t', 'vexplain plan select 1',
    // A user variable is no setting of the server, whatever its name.
    'set @role = 1', 'set @config = 1', 'SET @ROLE := 1', 'set @`role` = 1', 'set @x = @password', 'set @global = 1, @transaction = 2',
  ];
  for (const text of myOk) assert.equal(mysqlRefusal(readStatement(text, 'mysql')), null, text);
});

test('read-only is on unless the target says readOnly false: the writing first words, and a with or explain that holds one', () => {
  // Reads with these words still pass: REPLACE( is the function, and DESC and DESCRIBE of a table only read.
  assert.equal(writesData(readStatement('copy (select a from t) to stdout', 'postgres')), false);
  for (const text of ['describe t', 'desc t', "explain select replace(a, 'x', 'y') from t", "desc select replace(a, 'x', 'y') from t"]) {
    assert.equal(writesData(readStatement(text, 'mysql')), false, text);
  }
  const writes = [
    'insert into t values (1)', 'update t set a = 1', 'delete from t', 'merge into t using s on true when matched then delete', 'truncate t',
    'create table t (a int)', 'alter table t add b int', 'drop table t', 'comment on table t is \'x\'', 'refresh materialized view v',
    'reindex table t', 'cluster t', 'call p()', 'replace into t values (1)', 'rename table a to b',
    'with x as (delete from t returning *) select * from x', 'explain analyze update t set a = 1', 'grant select on t to u', 'revoke select on t from u',
    'vacuum full orders', 'analyze orders', 'reassign owned by a to b', "security label on table t is 'x'", 'select * into t from orders',
    'select * into temp t from orders', 'select 1 into', 'optimize table orders', 'repair table t', 'checksum table t', 'cache index t in k',
    'load index into cache t', 'restore snapshot repo1.snap1 all', 'RESTORE SNAPSHOT repo1.snap1 TABLE t', 'deny dql on table t to u',
    'batch on id limit 100 delete from t', 'BATCH LIMIT 10 UPDATE t SET a = 1', 'recover table t', 'split table t between (0) and (100) regions 4',
    "distribute table t rule = 'r' engine = 'tikv'", "revert vitess_migration '0a1b'", 'trace delete from t', "trace format = 'row' update t set a = 1",
    'vexplain queries insert into t values (1)', 'vexplain all delete from t', 'trace replace t values (1)', 'vexplain queries replace t values (1)',
    'explain analyze replace t values (1)', "trace set global read_only = off", 'trace analyze table t', "trace plan target = 'x' set password = 'x'",
    'explain analyze update (t) set a = 1', 'explain analyze update(t) set a = 1', 'with x as (select 1) update (t) set a = 1',
    'explain analyze update (t1 join t2 on t1.id = t2.id) set t1.a = 1', 'describe update t set a = 1', "desc format = 'row' delete from t",
    'desc analyze update (t) set a = 1', 'copy (update t set a = 1 returning a) to stdout', 'copy (delete from t returning *) to stdout',
    'explain analyze create table x as select 1', 'explain (analyze) create materialized view v as select 1',
  ];
  const mysqlFirst = ['replace', 'rename', 'optimize', 'repair', 'checksum', 'cache', 'load', 'batch', 'recover', 'split', 'distribute', 'revert', 'trace', 'vexplain', 'desc', 'describe'];
  for (const text of writes) {
    const [kind, dialect] = mysqlFirst.includes(text.split(' ')[0]) ? [mysql, 'mysql'] : [postgres, 'postgres'];
    assert.equal(writesData(readStatement(text, dialect)), true, text);
    const refused = steadyDecide(kind, { allow: ['regex(.*)'], readOnly: true }, text);
    if (refused.short !== 'server command') {
      assert.deepEqual(refused, {
        allowed: false,
        reason: `"${readStatement(text, dialect)[0]}" can change data or the schema, and this target is read-only`,
        short: 'read-only target',
        needs: 'set "readOnly": false on the target',
        argv: readStatement(text, dialect),
      }, text);
      assert.equal(steadyDecide(kind, { allow: ['regex(.*)'], readOnly: false }, text).allowed, true, text);
      assert.equal(steadyDecide(kind, { allow: ['regex(.*)'] }, text).allowed, false, `${text}: read-only when the field is absent`);
    }
  }
  assert.equal(writesData(readStatement('select x into @y from t', 'mysql')), false, 'into a user variable writes no table');
  assert.equal(steadyDecide(mysql, { allow: ['regex(.*)'], readOnly: true }, "load data infile 'x' into table t").short, 'load data', 'the fixed refusal comes first');
  for (const text of ['select 1', 'with x as (select 1) select * from x', 'explain select * from t', 'show tables', 'select update_time from t']) {
    assert.equal(writesData(readStatement(text, 'postgres')), false, text);
    assert.equal(steadyDecide(postgres, { allow: ['regex(.*)'], readOnly: true }, text).allowed, true, text);
  }
  // TRACE of TiDB and VEXPLAIN of Vitess run the statement they hold: a read passes, a write is refused above.
  for (const text of [
    'trace select * from t', 'vexplain plan select 1', 'vexplain queries select a from t where b = 1', "trace format = 'row' select 1",
    "trace plan target = 'x' (select 1)", "explain select replace(a, 'x', 'y') from t", "vexplain select replace(a, 'b', 'c') from t",
    "trace with x as (select 1) select * from x",
  ]) {
    assert.equal(steadyDecide(mysql, { allow: ['regex(.*)'], readOnly: true }, text).allowed, true, text);
  }
});

test('mysql: SET STATEMENT ... FOR runs the statement after FOR, which the fixed refusals and read-only judge as a statement of its own', () => {
  const target = (allow, readOnly) => ({ allow, readOnly });
  // A rule names the words of the statement after FOR where it has them; a rule that names only SET or the settings does not.
  for (const rule of ['set ...', 'set statement ...', 'set statement sql_mode = * for ...', 'regex(set statement sql_mode = \'\' for \\S+ .*)']) {
    assert.equal(steadyDecide(mysql, target([rule], false), "set statement sql_mode = '' for kill 5").short, 'server command', rule);
    assert.equal(steadyDecide(mysql, target([rule], false), "set statement sql_mode = '' for select load_file('x')").short, 'server function', rule);
  }
  assert.equal(steadyDecide(mysql, target(['set statement sql_mode = * for kill *'], false), "set statement sql_mode = '' for kill 5").allowed, true);
  assert.equal(steadyDecide(mysql, target(['set statement max_statement_time = * for ...'], false), 'set statement max_statement_time = 0 for select 1').allowed, true);
  // The words after FOR are not settings, and the settings before it are not the statement.
  for (const text of ["set statement sql_mode = '' for select role, config, password from t", "set statement sql_mode = '' for select * from global",
    "set statement sql_mode = '' for select * from t where a in (1, 2) for update", 'set statement kill = 1 for select 1']) {
    assert.equal(mysqlRefusal(readStatement(text, 'mysql')), null, text);
    assert.equal(steadyDecide(mysql, target(['set ...'], true), text).allowed, true, text);
  }
  // Read-only: the statement after FOR is the one that writes; a read passes.
  for (const [text, word] of [["set statement sql_mode = '' for update t set a = 1", 'update'], ["SET STATEMENT sql_mode='' FOR DROP TABLE t", 'drop'],
    ["set statement sql_mode = '' for insert into t values (1)", 'insert'], ["set statement sql_mode = '' for with x as (select 1) delete from t", 'with'],
    ["set statement sql_mode = '' for create table t (a int)", 'create'], ["set statement a = 1, b = 2 for truncate t", 'truncate']]) {
    assert.deepEqual(steadyDecide(mysql, target(['set ...'], true), text), {
      allowed: false,
      reason: `"${word}" can change data or the schema, and this target is read-only`,
      short: 'read-only target',
      needs: 'set "readOnly": false on the target',
      argv: readStatement(text, 'mysql'),
    }, text);
    assert.equal(steadyDecide(mysql, target(['set ...'], false), text).allowed, true, text);
  }
  // A rule that writes out every word of one whose FOR cannot be found for certain passes the fixed refusal, but a
  // read-only target still refuses it, by its first word, when a word follows a FOR; with none nothing can run.
  const unsure = 'set statement x = ( 1 ) for update t set a = 1';
  assert.equal(steadyDecide(mysql, target(['set ...'], false), unsure).short, 'set statement');
  assert.equal(steadyDecide(mysql, target(['set ...'], false), unsure).reason, 'SET STATEMENT runs the statement after FOR, and its FOR cannot be found for certain here: no rule of this target writes out every word');
  assert.equal(steadyDecide(mysql, target([unsure], false), unsure).allowed, true);
  for (const text of [unsure, 'set statement x = ( 1 ) for select 1', 'set statement x = previous value for s for select 1', 'set statement x = next value for s for select 1']) {
    assert.equal(steadyDecide(mysql, target([text], true), text).reason, '"set" can change data or the schema, and this target is read-only', text);
  }
  assert.equal(steadyDecide(mysql, target(['set statement x = 1 for'], true), 'set statement x = 1 for').allowed, true);
  // A rule that only such statements match gets the warning of the read-only field; one that can still allow a read
  // gets none.
  assert.deepEqual(mysql.ruleWarnings({
    allow: ["set statement sql_mode = '' for delete from t", 'set statement sql_mode = * for select 1', 'set statement ...', "set statement sql_mode = '' for ...", 'set ...'],
    readOnly: true,
  }), ['allow[0]: this rule never allows anything: set "readOnly": false on the target']);
  // postgres has no SET STATEMENT, and its server refuses it; the read-only guard judges it the same way.
  assert.equal(steadyDecide(postgres, target(['set ...'], true), 'set statement x = 1 for delete from t').short, 'read-only target');
  assert.equal(steadyDecide(postgres, target(['set ...'], true), 'set statement_timeout = 5').allowed, true);
  assert.equal(steadyDecide(postgres, target(['set ...'], true), 'set statement.x = 1').allowed, true, 'a setting of its own, statement.x');
  // writesData, which sqlite uses too, is as before.
  assert.equal(writesData(readStatement("set statement sql_mode = '' for delete from t", 'mysql')), false);
});

test('a read-only target refuses what takes or sets a value of a sequence, which TiDB and Vitess write all the same; reading one passes', () => {
  const refused = (kind, text, readOnly = true) => steadyDecide(kind, { allow: ['select ...', 'set ...'], readOnly }, text);
  const rows = [
    [postgres, "select nextval('s')", 'nextval'], [postgres, "SELECT NEXTVAL('s')", 'nextval'], [postgres, "select nextval ('s')", 'nextval'],
    [postgres, "select \"nextval\"('s')", 'nextval'], [postgres, "select pg_catalog.nextval('s')", 'pg_catalog.nextval'],
    [postgres, "select setval('s', 1000)", 'setval'], [postgres, "select * from t where id = nextval('s')", 'nextval'],
    [mysql, 'select nextval(s)', 'nextval'], [mysql, 'select `NEXTVAL` (s)', 'nextval'], [mysql, 'select setval(s, 1000)', 'setval'],
    [mysql, 'select setval(`s`, 1000, 0)', 'setval'], [mysql, 'select next value for s', 'next'], [mysql, 'SELECT NEXT VALUE FOR s', 'next'],
    [mysql, 'select next  value\n for `s`', 'next'], [mysql, 'select next value from s', 'next'], [mysql, 'select next 1000 values from s', 'next'],
    [mysql, 'SELECT NEXT 1000 VALUES FROM s', 'next'], [mysql, 'select next :n values from s', 'next'], [mysql, 'select s.nextval from dual', 'nextval'],
    [mysql, 'select a, (select next value for s) from t', 'next'], [mysql, "set statement sql_mode = '' for select nextval(s)", 'nextval'],
    [mysql, 'select s.`nextval` from dual', 'nextval'], [mysql, 'select `s`.`NEXTVAL` from dual', 'nextval'],
    [mysql, 'set statement x = s.nextval for select 1', 'nextval'], [mysql, 'set statement x = `s` . `nextval` for select 1', 'nextval'],
  ];
  for (const [kind, text, word] of rows) {
    const decision = refused(kind, text);
    assert.equal(decision.short, 'read-only target', text);
    assert.equal(decision.reason, `"${word}" can change data or the schema, and this target is read-only`, text);
    assert.equal(refused(kind, text, false).allowed, true, `${text}: a target that may write runs it`);
  }
  // A comment between the words is refused by the reader, before any rule.
  for (const [kind, text] of [[postgres, "select nextval/**/('s')"], [mysql, 'select next /* x */ value for s'], [mysql, 'select next 1 -- x\nvalues from s']]) {
    assert.equal(refused(kind, text, false).allowed, false, text);
    assert.notEqual(refused(kind, text, false).short, 'read-only target', text);
  }
  // Reading the last value, and names that only look like these, pass.
  for (const [kind, text] of [
    [mysql, 'select previous value for s'], [mysql, 'select lastval(s)'], [postgres, "select currval('s')"], [postgres, 'select lastval()'],
    [postgres, 'select nextval from t'], [mysql, 'select next from t'], [mysql, 'select next_value, setval_at from t'],
    [mysql, 'select a.next, b.values from a, b'], [mysql, 'select * from t where next = 1 and value = 2'], [postgres, "select 'nextval(' from t"],
    [mysql, 'select next value as v from t'], [mysql, 'select next from t union values (1)'], [mysql, 'select next from t where a in (select 1) union values (1)'],
    [mysql, 'select * from t where next in (values row(1))'],
    // PostgreSQL has no NEXT VALUE, NEXT n VALUES or .nextval: there they are a column, an alias and a VALUES list.
    [postgres, 'select next value from t'], [postgres, 'select t.nextval from t'], [postgres, 'select * from t where next in (values (1), (2))'],
  ]) {
    assert.equal(refused(kind, text).allowed, true, text);
  }
  // writesData, which sqlite uses too, is as before.
  assert.equal(writesData(readStatement("select nextval('s')", 'postgres')), false);
});

test('decide: the reader first, then the rules; an unlisted statement carries its words for the reviewer', () => {
  const target = { allow: ['select \\* from orders where id = *', 'select count(\\*) from t', 'show server_version', 'select ...'], readOnly: true };
  assert.deepEqual(steadyDecide(postgres, target, 'SELECT * FROM orders WHERE id = 5;'), {
    allowed: true, rule: 'select \\* from orders where id = *', argv: ['select', '*', 'from', 'orders', 'where', 'id', '=', '5'],
  });
  assert.equal(steadyDecide(postgres, target, 'select count(*) from t').rule, 'select count(\\*) from t');
  assert.equal(steadyDecide(postgres, target, 'show server_version').rule, 'show server_version');
  for (const dialect of [postgres, mysql]) {
    const valued = { allow: ['select \\* from orders where id = *'], readOnly: true };
    assert.equal(steadyDecide(dialect, valued, 'select * from orders where id = -1').rule, 'select \\* from orders where id = *');
    assert.deepEqual(steadyDecide(dialect, valued, 'select * from orders where id = id'), {
      allowed: false,
      reason: `not on the allowlist for this target. Allowed: ${valued.allow.join('; ')}`,
      short: 'not on allowlist',
      unmatched: true,
      argv: ['select', '*', 'from', 'orders', 'where', 'id', '=', 'id'],
    }, 'a name in a value hole goes the way of every unmatched statement, to the reviewer when there is one');
    const unmatched = steadyDecide(dialect, valued, 'select * from orders where id = id');
    assert.deepEqual(reviewRoute(dialect.key, unmatched, true), { argv: ['select', '*', 'from', 'orders', 'where', 'id', '=', 'id'] });
  }
  assert.equal(steadyDecide(postgres, target, 'select id from t').rule, 'select ...');
  assert.deepEqual(steadyDecide(postgres, target, 'values (1)'), {
    allowed: false, reason: `not on the allowlist for this target. Allowed: ${target.allow.join('; ')}`, short: 'not on allowlist', unmatched: true, argv: ['values', '(', '1', ')'],
  });
  assert.deepEqual(steadyDecide(postgres, target, 'select 1; select 2'), {
    allowed: false, reason: 'only one statement is allowed: ";" can only be at the end', short: 'more than one statement',
  });
  assert.equal(steadyDecide(postgres, target, 42).short, 'invalid statement');
  assert.equal(steadyDecide(mysql, { allow: ['select ...'] }, 'system id').short, 'client command');
  assert.equal(steadyDecide(mysql, { allow: [] }, 'select 1').short, 'allowlist is empty');
});

test('the client is called with fixed options, the statement as one argument and the password only in its environment', () => {
  const target = {
    host: 'db.internal', port: 5433, database: 'shop', user: 'agent_ro', tls: 'prefer', caFile: null,
  };
  const statement = "select * from t where a = 'x -- y' ";
  assert.deepEqual(psqlInvocation(target, statement, { password: 'pw', timeoutMs: 30000 }), {
    fixedArgs: [
      '--no-psqlrc', '--quiet', '--no-align', '--set', 'ON_ERROR_STOP=1', '--set', 'FETCH_COUNT=1000', '--pset', 'footer=off', '--single-transaction',
      '--host', 'db.internal', '--port', '5433', '--dbname', 'shop', '--username', 'agent_ro', '--no-password',
      '--command', 'SET TRANSACTION READ ONLY', '--command', 'SET LOCAL statement_timeout = 29000',
      '--command', 'SET LOCAL standard_conforming_strings = on', '--command',
    ],
    words: [statement],
    childEnv: {
      PGPASSWORD: 'pw', PGCONNECT_TIMEOUT: '10', PGAPPNAME: 'ksproxy',
      PGOPTIONS: '-c default_transaction_read_only=on -c standard_conforming_strings=on',
      PGSSLMODE: 'prefer',
    },
  });
  const writable = psqlInvocation({ ...target, readOnly: false }, 's', { password: 'pw', timeoutMs: 5000 });
  assert.equal(writable.childEnv.PGOPTIONS, '-c standard_conforming_strings=on', 'PgBouncer refuses statement_timeout as a startup option');
  assert.deepEqual(writable.fixedArgs.slice(-6), [
    '--no-password', '--command', 'SET LOCAL statement_timeout = 4000', '--command', 'SET LOCAL standard_conforming_strings = on', '--command',
  ]);
  // The server's limit is 1 s below ours, or half of ours when that is more, so the server stops first and says why and
  // a short limit still leaves the statement time to run; it is never 0, which means no limit.
  const serverLimitOf = (timeoutMs) => psqlInvocation(target, 's', { password: 'pw', timeoutMs }).fixedArgs.find((arg) => arg.startsWith('SET LOCAL statement_timeout'));
  for (const [ours, server] of [[600000, 599000], [3000, 2000], [2000, 1000], [1500, 750], [1001, 500], [1000, 500], [999, 499], [3, 1], [1, 1]]) {
    assert.equal(serverLimitOf(ours), `SET LOCAL statement_timeout = ${server}`, String(ours));
  }
  // The agent's statement is the one word after the last --command: no fixed --command follows it.
  for (const invocation of [writable, psqlInvocation(target, 's', { password: 'pw', timeoutMs: 5000 })]) {
    const argv = [...invocation.fixedArgs, ...invocation.words];
    assert.equal(argv.lastIndexOf('--command'), argv.length - 2);
    assert.deepEqual(invocation.words, ['s']);
  }
  assert.equal(psqlInvocation({ ...target, readOnly: true }, 's', { password: 'pw', timeoutMs: 5000 }).childEnv.PGOPTIONS.startsWith('-c default_transaction_read_only=on'), true);
  // QuestDB takes the time limit only as a startup option: when open found it, PGOPTIONS holds it too, with the same
  // value as SET LOCAL. Without the startup options there is none.
  const quest = psqlInvocation({ ...target, server: 'questdb' }, 's', { password: 'pw', timeoutMs: 30000 });
  assert.equal(quest.childEnv.PGOPTIONS, '-c default_transaction_read_only=on -c statement_timeout=29000 -c standard_conforming_strings=on');
  assert.ok(quest.fixedArgs.includes('SET LOCAL statement_timeout = 29000'));
  assert.equal(psqlInvocation({ ...target, server: 'questdb', readOnly: false }, 's', { password: 'pw', timeoutMs: 1000 }).childEnv.PGOPTIONS,
    '-c statement_timeout=500 -c standard_conforming_strings=on');
  for (const server of ['postgres', 'cratedb', undefined]) {
    assert.ok(!psqlInvocation({ ...target, server }, 's', { password: 'pw', timeoutMs: 30000 }).childEnv.PGOPTIONS.includes('statement_timeout'), String(server));
  }
  assert.equal(Object.hasOwn(psqlInvocation({ ...target, server: 'questdb' }, 's', { password: 'pw', timeoutMs: 30000, startupOptions: false }).childEnv, 'PGOPTIONS'), false);
  assert.deepEqual(mysqlInvocation({ ...target, port: 3306, readOnly: true }, statement, { password: 'pw', timeoutMs: 1000 }), {
    fixedArgs: [
      '--no-defaults', '--batch', '--quick', '--default-character-set=utf8mb4', '--local-infile=0', '--connect-timeout=10', '--host=db.internal',
      '--port=3306', '--database=shop', '--user=agent_ro', '--init-command=SET SESSION sql_select_limit=1000; SET SESSION TRANSACTION READ ONLY',
    ],
    words: [`--execute=${statement}`],
    childEnv: { MYSQL_PWD: 'pw' },
    folderPaths: { MYSQL_TEST_LOGIN_FILE: 'no-login-file.cnf' },
  });
  assert.equal(mysqlInvocation({ ...target, readOnly: false }, 's', { password: 'pw' }).fixedArgs.at(-1), '--init-command=SET SESSION sql_select_limit=1000');
});

test('mysql: the server stops a statement at the time limit too, by the name its version takes; an unknown server gets none', () => {
  const target = oneMy();
  const init = (server, timeoutMs, readOnly = true) => mysqlInvocation({ ...target, readOnly, ...(server === undefined ? {} : { server }) }, 'select 1', {
    password: 'pw', timeoutMs,
  }).fixedArgs.at(-1);
  const RO = 'SET SESSION TRANSACTION READ ONLY';
  const ms = (n) => `SET SESSION max_execution_time=CAST(IF(@@max_execution_time=0,${n},LEAST(@@max_execution_time,${n})) AS UNSIGNED)`;
  const s = (n) => `SET SESSION max_statement_time=IF(@@max_statement_time=0,${n},LEAST(@@max_statement_time,${n}))`;
  for (const server of ['mysql', 'tidb']) {
    assert.equal(init(server, 60000), `--init-command=SET SESSION sql_select_limit=1000; ${ms(60000)}; ${RO}`, server);
    assert.equal(init(server, 1000, false), `--init-command=SET SESSION sql_select_limit=1000; ${ms(1000)}`, server);
  }
  assert.equal(init('mariadb', 60000), `--init-command=SET SESSION sql_select_limit=1000; ${s(60)}; ${RO}`);
  assert.equal(init('mariadb', 1500, false), `--init-command=SET SESSION sql_select_limit=1000; ${s(1.5)}`);
  // Vitess takes the name and does not pass it on, and no time limit given: no setting.
  assert.equal(init('vitess', 60000), `--init-command=SET SESSION sql_select_limit=1000; ${RO}`);
  assert.equal(init('mysql', undefined), `--init-command=SET SESSION sql_select_limit=1000; ${RO}`);
  // Not known (the question at open failed, or the target opened before this version): no setting, as before.
  assert.equal(init(undefined, 60000), `--init-command=SET SESSION sql_select_limit=1000; ${RO}`);
  // The statement is never changed or wrapped: it is still the one argument --execute.
  assert.deepEqual(mysqlInvocation({ ...target, server: 'mariadb' }, 'select sleep(5)', { password: 'pw', timeoutMs: 1000 }).words, ['--execute=select sleep(5)']);
  // The agent cannot lift the limit for its own statement unless a rule names the setting.
  for (const text of ['set statement max_statement_time = 0 for select benchmark(1, 1)', 'set session max_execution_time = 0',
    'set @@session.`MAX_STATEMENT_TIME` = 0']) {
    assert.equal(steadyDecide(mysql, { allow: ['regex(.*)'], readOnly: false }, text).short, 'server setting', text);
  }
  assert.equal(steadyDecide(mysql, { allow: ['set session max_execution_time = *'], readOnly: false }, 'set session max_execution_time = 0').allowed, true);
});

test('the opening line, the secrets, open, the record and the notes', async () => {
  const target = onePg({ description: 'shop db', allow: ['select ...'] });
  assert.equal(postgres.openingMessage(target), 'agent_ro@db.internal:5432/shop, read-only, TLS prefer');
  assert.equal(postgres.openingMessage(onePg({ tls: 'verify' })), 'agent_ro@db.internal:5432/shop, read-only, TLS verify');
  assert.equal(postgres.openingMessage(onePg({ caFile: '/ca/db.pem' })), 'agent_ro@db.internal:5432/shop, read-only, TLS verify with caFile');
  assert.equal(mysql.openingMessage(oneMy({ readOnly: false })), 'agent_ro@crm-db.internal:3306/crm, read-write, TLS prefer');
  assert.equal(mysql.openingMessage(oneMy({ readOnly: false, tls: 'verify' })), 'agent_ro@crm-db.internal:3306/crm, read-write, TLS verify');
  assert.equal(mysql.openingMessage(oneMy({ host: 'localhost' })), 'agent_ro@localhost:3306/crm, read-only, TLS prefer');
  assert.equal(postgres.openingMessage(onePg({ tls: 'require' })), 'agent_ro@db.internal:5432/shop, read-only, TLS require');
  assert.deepEqual(postgres.secrets(target), { env: ['SHOP_DB_PASSWORD'], files: [] });
  assert.deepEqual(postgres.ruleWarnings({ allow: ['select * from t', 'select 1'] }), ['allow[0]: "*" matches one value here (a number or a quoted string); write \\* for the SQL star']);
  assert.deepEqual(mysql.ruleWarnings({ allow: ['select count(*) from t'] }), ['allow[0]: "*" matches one value here (a number or a quoted string); write \\* for the SQL star']);
  // A prefer target opens when the question at open cannot run at all: here its state folder cannot be made.
  const env = { PATH: path.dirname(fakePsql), KSPROXY_PSQL: fakePsql, KSPROXY_STATE_DIR: '/nonexistent-ks/st', KSPROXY_CONFIG_DIR: '/nonexistent-ks/cfg' };
  const local = onePg({ host: 'localhost', description: 'shop db' });
  assert.deepEqual(await postgres.open(local, { env, secrets: {} }), { ok: true, extras: { program: fakePsql } });
  assert.deepEqual(await postgres.open(target, { env: { ...env, KSPROXY_PSQL: undefined, PATH: '/nonexistent-ks' }, secrets: {} }), { ok: false, error: 'program "psql" was not found on PATH' });
  assert.deepEqual(await mysql.open(oneMy({ client: 'mariadb' }), { env: { ...env, PATH: '/nonexistent-ks' }, secrets: {} }), { ok: false, error: 'program "mariadb" was not found on PATH' });
  const reviewed = { ...target, review: { reviewer: 'r1', policy: 'p', accept: ['sure'] } };
  assert.deepEqual(postgres.record({ target: reviewed, program: fakePsql }, { reviewed: true }), {
    kind: 'postgres', name: 'shop', host: 'db.internal', port: 5432, database: 'shop', user: 'agent_ro', passwordEnv: 'SHOP_DB_PASSWORD', readOnly: true, tls: 'prefer', caFile: null, description: 'shop db', allow: ['select ...'], program: fakePsql, state: 'up', review: true,
  });
  assert.equal(postgres.record({ target, program: fakePsql }, { reviewed: false }).review, undefined);
  // The client family that open learned is kept in the record, for each call.
  assert.equal(mysql.record({ target: oneMy({}), program: '/b/mysql', family: 'mariadb' }, { reviewed: false }).family, 'mariadb');
  assert.ok(!('family' in postgres.record({ target, program: fakePsql }, { reviewed: false })));
  assert.equal(postgres.downMessage(), 'the call service does not answer');
  assert.equal(mysql.backMessage, 'the call service is back');

  const notes = postgres.agentSection({ ...target, review: true });
  assert.match(notes, /^### PostgreSQL target `shop` - shop db\n\n- Tool: `postgres_query` with `target: "shop"` and one SQL statement in `query`\./);
  for (const part of ['- Allowed statements: select ...', 'no comments, no backslash', '`\\*` is the SQL star', 'In a rule, `*` is one value: a number such as `42`, `-1` or `1.5`, or one string in single quotes; never a name', 'Read-only:', 'COPY with a file, a folder or a program', 'KILL, CANCEL, BACKUP and SNAPSHOT', 'the real limit']) {
    assert.ok(notes.includes(part), part);
  }
  assert.ok(notes.endsWith('- A command that is not on this list is reviewed before it runs and may be refused.'));
  assert.ok(!notes.includes('db.internal') && !notes.includes('SHOP_DB_PASSWORD'), 'the address and the variable are not in the notes');
  const open = mysql.agentSection({ ...oneMy({ readOnly: false }), description: '' });
  assert.ok(open.includes('another statement may go on at the server until the server finishes it.'));
  assert.ok(open.startsWith('### MySQL target `crm`\n'));
  assert.ok(open.includes('- The user allowed changes on this target.'));
  assert.ok(open.includes('At most 1000 rows per result'));
  assert.ok(open.includes('quote a name with backticks'));
  assert.ok(!open.includes('reviewed before'));
  assert.equal(postgres.toolBullet, '- `postgres_query { target, query, timeout_seconds? }` - run one allowlisted SQL statement on a PostgreSQL target.');
  assert.equal(mysql.toolBullet, '- `mysql_query { target, query, timeout_seconds? }` - run one allowlisted SQL statement on a MySQL target.');
});

test('the tools are listed when the inventory holds a target of their kind, and AGENT.md lists them for a session', () => {
  const names = (tools) => tools.map((t) => t.name);
  assert.ok(!names(toolDefinitions({ ssh: [{}] })).includes('postgres_query'));
  assert.deepEqual(names(toolDefinitions({ postgres: [{}], mysql: [{}] })).slice(-2), ['postgres_query', 'mysql_query']);
  assert.deepEqual(names(toolDefinitions(null)).slice(-8, -6), ['postgres_query', 'mysql_query']);
  const text = agentMdText({ targets: [{ ...onePg({}), program: fakePsql, state: 'up' }, { ...oneMy({}), program: fakeMysql, state: 'up' }] });
  assert.ok(text.includes('- `postgres_query { target, query, timeout_seconds? }`'));
  assert.ok(text.includes('### MySQL target `crm`'));
});


// ---------- TLS: the fields tls and caFile ----------

const {
  CERT, NO_TLS, OLD_PSQL, MARIADB_REQUIRE, SYSTEM_WAY, CA_WAY, NONE_WAY, OLD_WAY, MARIADB_WAY, VERSION_WAY, PREFER_VERSION_WAY,
} = TLS_TEXT;

test('tls: prefer by default for every host, verify when the entry names a caFile; caFile: a path that only verify uses', () => {
  for (const host of ['localhost', 'LocalHost', '127.0.0.1', '127.10.0.2', 'db.internal', 'web1.example.com', '192.0.2.10', '127.0.0.1.example.com']) {
    assert.equal(onePg({ host }).tls, 'prefer', host);
    assert.equal(oneMy({ host }).tls, 'prefer', host);
    assert.equal(onePg({ host }).caFile, null, host);
  }
  for (const host of ['localhost', '127.0.0.1', 'db.internal', 'web1.example.com']) {
    assert.equal(onePg({ host, caFile: '/ca.pem' }).tls, 'verify', host);
    assert.equal(oneMy({ host, caFile: '/ca.pem' }).tls, 'verify', host);
    assert.equal(onePg({ host, caFile: '/ca.pem' }).caFile, '/ca.pem', host);
  }
  for (const tls of ['verify', 'require', 'prefer']) {
    for (const host of ['db.internal', 'localhost']) {
      assert.equal(onePg({ host, tls }).tls, tls, `${host} ${tls}`);
      assert.equal(oneMy({ host, tls }).tls, tls, `${host} ${tls}`);
    }
  }
  assert.equal(onePg({ caFile: '/etc/ssl/../ssl//db-ca.pem' }).caFile, '/etc/ssl/db-ca.pem');
  assert.equal(oneMy({ caFile: '~/certs/db-ca.pem' }).caFile, path.join(os.homedir(), 'certs', 'db-ca.pem'));
  assert.equal(onePg({ host: 'localhost', tls: 'verify', caFile: '/ca.pem' }).caFile, '/ca.pem');
  for (const [one, label] of [[onePg, 'postgres "shop"'], [oneMy, 'mysql "crm"']]) {
    for (const tls of ['', 'VERIFY', 'disable', 'verify-full', true, 1, null]) fails(one, { tls }, `${label}: tls: must be "verify", "require" or "prefer"`);
    fails(one, { caFile: '' }, `${label}: caFile: must be a non-empty path`);
    fails(one, { caFile: 5 }, `${label}: caFile: must be a non-empty path`);
    fails(one, { caFile: 'certs/ca.pem' }, `${label}: caFile: must be an absolute path or start with "~/"`);
    fails(one, { caFile: '/ca.pem', tls: 'prefer' }, `${label}: caFile: is used only with "tls": "verify"; this target has "tls": "prefer"`);
    fails(one, { caFile: '/ca.pem', tls: 'require' }, `${label}: caFile: is used only with "tls": "verify"; this target has "tls": "require"`);
    fails(one, { caFile: '/ca.pem', tls: 'prefer', host: '127.0.0.1' }, `${label}: caFile: is used only with "tls": "verify"; this target has "tls": "prefer"`);
  }
});

test('the TLS settings of each client and mode; the statement stays the one argument the agent gives', () => {
  const base = {
    host: 'db.internal', port: 5432, database: 'shop', user: 'agent_ro', readOnly: true,
  };
  const pgTls = (tls, caFile = null) => {
    const { childEnv } = psqlInvocation({ ...base, tls, caFile }, 's', { password: 'pw', timeoutMs: 1000 });
    return Object.fromEntries(Object.entries(childEnv).filter(([key]) => key.startsWith('PGSSL')));
  };
  assert.deepEqual(pgTls('verify'), { PGSSLMODE: 'verify-full', PGSSLROOTCERT: 'system' });
  assert.deepEqual(pgTls('verify', '/ca/db.pem'), { PGSSLMODE: 'verify-full', PGSSLROOTCERT: '/ca/db.pem' });
  assert.deepEqual(pgTls('require'), { PGSSLMODE: 'require' });
  assert.deepEqual(pgTls('prefer'), { PGSSLMODE: 'prefer' });
  const myTls = (target) => {
    const { fixedArgs } = mysqlInvocation({ ...base, port: 3306, ...target }, 's', { password: 'pw' });
    assert.ok(fixedArgs.at(-1).startsWith('--init-command='));
    return fixedArgs.slice(fixedArgs.indexOf('--user=agent_ro') + 1, -1);
  };
  assert.deepEqual(myTls({ tls: 'verify', caFile: null, family: 'mysql' }), ['--ssl-mode=VERIFY_IDENTITY']);
  assert.deepEqual(myTls({ tls: 'verify', caFile: '/ca/db.pem', family: 'mysql' }), ['--ssl-mode=VERIFY_IDENTITY', '--ssl-ca=/ca/db.pem']);
  assert.deepEqual(myTls({ tls: 'require', caFile: null, family: 'mysql' }), ['--ssl-mode=REQUIRED']);
  assert.deepEqual(myTls({ tls: 'verify', caFile: null, family: 'mariadb' }), ['--ssl', '--ssl-verify-server-cert']);
  assert.deepEqual(myTls({ tls: 'verify', caFile: '/ca/db.pem', family: 'mariadb' }), ['--ssl', '--ssl-verify-server-cert', '--ssl-ca=/ca/db.pem']);
  // open never lets require reach the MariaDB client; if it did, the certificate would still be checked.
  assert.deepEqual(myTls({ tls: 'require', caFile: null, family: 'mariadb' }), ['--ssl', '--ssl-verify-server-cert']);
  // prefer gives the MySQL client no TLS option: it uses TLS when the server offers it. The MariaDB client gets TLS
  // without a check, which goes on in plain text when the server offers no TLS: from 11.4 that client requires TLS
  // and checks the certificate when it gets no TLS option.
  assert.deepEqual(myTls({ tls: 'prefer', caFile: null, family: 'mysql' }), []);
  assert.deepEqual(myTls({ tls: 'prefer', caFile: null, family: 'mariadb' }), ['--ssl', '--skip-ssl-verify-server-cert']);
  assert.deepEqual(myTls({ tls: 'prefer', caFile: null }), []);
  // A statement that looks like an option is the value of the last --command, or glued to --execute=.
  const pg = psqlInvocation({ ...base, tls: 'verify', caFile: null }, '--set=sslmode=disable', { password: 'pw', timeoutMs: 1000 });
  assert.deepEqual([pg.fixedArgs.at(-1), pg.words], ['--command', ['--set=sslmode=disable']]);
  assert.deepEqual(mysqlInvocation({ ...base, tls: 'verify', caFile: null, family: 'mysql' }, '--skip-ssl', { password: 'pw' }).words, ['--execute=--skip-ssl']);
});

test('tlsFailure: the fixed reason and way out for each TLS failure of the real clients, and null for any other', () => {
  const host = 'db.example.com';
  const verify = { host, tls: 'verify', caFile: null };
  const withCa = { host, tls: 'verify', caFile: '/ca/db.pem' };
  const required = { host, tls: 'require', caFile: null };
  // What psql 17, the MariaDB client 10.11 and the MySQL client print.
  const certificates = [
    'psql: error: connection to server at "db" (192.0.2.4), port 5432 failed: SSL error: certificate verify failed',
    'psql: error: connection to server at "db" (192.0.2.4), port 5432 failed: server certificate for "other" does not match host name "db"',
    'ERROR 2026 (HY000): TLS/SSL error: unable to get local issuer certificate',
    'ERROR 2026 (HY000): TLS/SSL error: self-signed certificate',
    'ERROR 2026 (HY000): TLS/SSL error: Validation of SSL server certificate failed',
    'ERROR 2026 (HY000): SSL connection error: error:0A000086:SSL routines::certificate verify failed',
  ];
  for (const text of certificates) {
    assert.deepEqual(tlsFailure(text, verify), { error: CERT, wayOut: SYSTEM_WAY }, text);
    assert.deepEqual(tlsFailure(text, withCa), { error: CERT, wayOut: CA_WAY }, text);
  }
  for (const text of [
    'psql: error: connection to server at "db" (192.0.2.4), port 5432 failed: server does not support SSL, but SSL was required',
    'ERROR 2026 (HY000): TLS/SSL error: SSL is required, but the server does not support it',
    "ERROR 2026 (HY000): SSL connection error: SSL is required but the server doesn't support it",
  ]) {
    assert.deepEqual(tlsFailure(text, verify), { error: NO_TLS, wayOut: NONE_WAY('verify') }, text);
    assert.deepEqual(tlsFailure(text, required), { error: NO_TLS, wayOut: NONE_WAY('require') }, text);
  }
  // With require nothing checks a certificate: a text that names one is not a TLS failure there.
  for (const text of [
    ...certificates,
    'psql: error: connection to server at "db" (192.0.2.4), port 5432 failed: FATAL:  connection requires a valid client certificate',
    "ERROR 1045 (28000): Access denied for user 'agent_ro'@'192.0.2.9' (using password: YES); this account requires X509 certificate",
  ]) assert.equal(tlsFailure(text, required), null, text);
  const old = 'psql: error: connection to server at "db" (192.0.2.4), port 5432 failed: root certificate file "system" does not exist\nEither provide the file or change sslmode to disable server certificate verification.';
  assert.deepEqual(tlsFailure(old, verify), { error: OLD_PSQL, wayOut: OLD_WAY });
  for (const text of [
    '',
    'psql: error: connection to server at "db" (192.0.2.4), port 5432 failed: FATAL:  password authentication failed for user "agent_ro"',
    "ERROR 1045 (28000): Access denied for user 'agent_ro'@'192.0.2.9' (using password: YES)",
    'psql: error: connection to server at "db" (192.0.2.4), port 5432 failed: Connection refused',
    "ERROR 2002 (HY000): Can't connect to server on 'db' (115)",
  ]) assert.equal(tlsFailure(text, verify), null, text);
});

test('tlsFailure: the names of the target are taken out of the text first, so only the client\'s own words can match', () => {
  const host = 'certificate-db.internal';
  const target = {
    host, user: 'certificate_ro', database: 'certificate.main', tls: 'verify', caFile: null,
  };
  // Another failure that only repeats the names of the target: not a TLS failure.
  assert.equal(tlsFailure(`psql: error: connection to server at "${host}" (192.0.2.4), port 5432 failed: FATAL:  password authentication failed for user "certificate_ro"`, target), null);
  assert.equal(tlsFailure('psql: error: connection to server at "CERTIFICATE-DB.INTERNAL" (192.0.2.4), port 5432 failed: FATAL:  database "Certificate.Main" does not exist', target), null);
  // A real certificate text that also names the host still gives the certificate reason.
  assert.deepEqual(tlsFailure(`psql: error: connection to server at "${host}" (192.0.2.4), port 5432 failed: server certificate for "other" does not match host name "${host}"`, target), { error: CERT, wayOut: SYSTEM_WAY });
  // A name with characters that mean something in a regular expression is taken out as plain text.
  const odd = { ...target, host: 'a+b.example.com', user: '', database: undefined };
  assert.equal(tlsFailure('failed for a+b.example.com', odd), null);
  assert.deepEqual(tlsFailure('certificate verify failed for a+b.example.com', odd), { error: CERT, wayOut: SYSTEM_WAY });
  // A short name that does not hold the word stays in the text: a real certificate failure is still named.
  const real = 'psql: error: connection to server failed: SSL error: certificate verify failed';
  for (const names of [{ user: 'a' }, { host: 'cert' }, { database: 'c' }, { user: 'ate', database: 'cert' }]) {
    assert.deepEqual(tlsFailure(real, { ...target, host: 'db.example.com', user: 'agent', database: 'main', ...names }), { error: CERT, wayOut: SYSTEM_WAY }, JSON.stringify(names));
  }
  // A name that is exactly the word is not taken out: it would take the client's own word away.
  const exact = 'psql: error: connection to server at "db1.example.com", port 5432 failed: SSL error: certificate verify failed';
  for (const names of [{ host: 'certificate' }, { database: 'certificate' }, { user: 'CERTIFICATE' }]) {
    assert.deepEqual(tlsFailure(exact, { ...target, host: 'db1.example.com', user: 'agent', database: 'main', ...names }), { error: CERT, wayOut: SYSTEM_WAY }, JSON.stringify(names));
  }
  // The other tests do not change.
  assert.deepEqual(tlsFailure('server does not support SSL', { ...target, host: 'does not support SSL' }), { error: NO_TLS, wayOut: NONE_WAY('verify') });
});

// A temporary home, state folder and PATH for open: mysql and mariadb are the stand-in, and mysql-from-mariadb is a
// mysql program whose version says MariaDB, as the mysql of Debian does. said keeps what open says.
function openWorld() {
  const base = fs.realpathSync(tempDir('ks-sqltls-'));
  const bin = path.join(base, 'bin');
  fs.mkdirSync(bin);
  for (const name of ['mysql', 'mariadb', 'mysql-from-mariadb']) fs.symlinkSync(fakeMysql, path.join(bin, name));
  const env = {
    PATH: `${bin}:${process.env.PATH}`, HOME: base, KSPROXY_PSQL: fakePsql, KSPROXY_STATE_DIR: path.join(base, 'st'), KSPROXY_CONFIG_DIR: path.join(base, 'cfg'),
  };
  const log = path.join(base, 'sql-starts.log');
  const ca = path.join(base, 'ca.pem');
  fs.writeFileSync(ca, 'a made-up CA\n');
  const said = [];
  const secrets = { SHOP_DB_PASSWORD: 'pw-pg-made-up-0000', CRM_DB_PASSWORD: 'pw-my-made-up-0000' };
  return {
    base,
    bin,
    env,
    ca,
    said,
    secrets,
    ctx: (extra = {}, signal = new AbortController().signal) => ({
      env: { ...env, ...extra }, secrets, signal, say: (text) => said.push(text),
    }),
    starts: () => (fs.existsSync(log) ? fs.readFileSync(log, 'utf8').trim().split('\n').length : 0),
    script(name, body) {
      const file = path.join(bin, name);
      fs.writeFileSync(file, `#!/bin/sh\n${body}\n`, { mode: 0o755 });
      return file;
    },
  };
}

test('open: prefer checks no TLS, and mysql only learns its client family; verify and require learn it and connect once with select 1', async () => {
  const w = openWorld();
  const [mysqlProgram, mariadbProgram, fromMaria] = ['mysql', 'mariadb', 'mysql-from-mariadb'].map((name) => path.join(w.bin, name));
  assert.deepEqual(await postgres.open(onePg({ tls: 'prefer' }), w.ctx()), { ok: true, extras: { program: fakePsql } });
  assert.deepEqual(await mysql.open(oneMy({ host: '127.0.0.1' }), w.ctx()), { ok: true, extras: { program: mysqlProgram, family: 'mysql' } });
  // A remote host without tls is prefer too.
  assert.deepEqual(await postgres.open(onePg(), w.ctx()), { ok: true, extras: { program: fakePsql } });
  assert.deepEqual(await mysql.open(oneMy(), w.ctx()), { ok: true, extras: { program: mysqlProgram, family: 'mysql' } });
  assert.deepEqual(await mysql.open(oneMy({ client: 'mariadb' }), w.ctx()), { ok: true, extras: { program: mariadbProgram, family: 'mariadb' } });
  assert.deepEqual(await mysql.open(oneMy(), w.ctx({ KSPROXY_MYSQL: fromMaria })), { ok: true, extras: { program: fromMaria, family: 'mariadb' } });
  assert.equal(w.starts(), 4 + 6, 'prefer checks no TLS: --version for each mysql target, and the version question for each');
  assert.deepEqual(await postgres.open(onePg({ tls: 'verify' }), w.ctx()), { ok: true, extras: { program: fakePsql } });
  assert.deepEqual(await postgres.open(onePg({ tls: 'require' }), w.ctx()), { ok: true, extras: { program: fakePsql } });
  assert.deepEqual(await postgres.open(onePg({ caFile: w.ca }), w.ctx()), { ok: true, extras: { program: fakePsql } });
  assert.equal(w.starts(), 10 + 3, 'one select version() for each, which is the TLS check too');
  assert.deepEqual(await mysql.open(oneMy({ tls: 'verify' }), w.ctx()), { ok: true, extras: { program: mysqlProgram, family: 'mysql' } });
  assert.deepEqual(await mysql.open(oneMy({ tls: 'require' }), w.ctx()), { ok: true, extras: { program: mysqlProgram, family: 'mysql' } });
  assert.deepEqual(await mysql.open(oneMy({ client: 'mariadb', caFile: w.ca }), w.ctx()), { ok: true, extras: { program: mariadbProgram, family: 'mariadb' } });
  // The family comes from the version, not from the name: here the program mysql is the MariaDB client.
  assert.deepEqual(await mysql.open(oneMy({ tls: 'verify' }), w.ctx({ KSPROXY_MYSQL: fromMaria })), { ok: true, extras: { program: fromMaria, family: 'mariadb' } });
  assert.equal(w.starts(), 10 + 3 + 8, '--version, then select version(), for each');
  assert.deepEqual(await clientFamily(oneMy(), mysqlProgram, w.ctx()), { family: 'mysql' });
  assert.deepEqual(w.said, [], 'nothing is said when the check passes');

  assert.deepEqual(await mysql.open(oneMy({ client: 'mariadb', tls: 'require' }), w.ctx()), { ok: false, error: MARIADB_REQUIRE });
  assert.deepEqual(await mysql.open(oneMy({ tls: 'require' }), w.ctx({ KSPROXY_MYSQL: fromMaria })), { ok: false, error: MARIADB_REQUIRE });
  const broken = w.script('mysql-broken', 'exit 1');
  assert.deepEqual(await mysql.open(oneMy({ tls: 'verify' }), w.ctx({ KSPROXY_MYSQL: broken })), { ok: false, error: `could not run ${broken} --version` });
  // A prefer target whose client cannot say its version is skipped too, and its way out does not name prefer.
  assert.deepEqual(await mysql.open(oneMy(), w.ctx({ KSPROXY_MYSQL: broken })), { ok: false, error: `could not run ${broken} --version` });
  assert.deepEqual(await clientFamily(oneMy({ tls: 'require' }), broken, w.ctx()), { error: `could not run ${broken} --version`, wayOut: VERSION_WAY(broken) });
  assert.deepEqual(w.said, [MARIADB_WAY, MARIADB_WAY, VERSION_WAY(broken), PREFER_VERSION_WAY(broken)]);
});

const NOT_HELD = 'this server does not hold read-only; use an account that can only read';

test('open asks the server for its version once; a read-only target on a server that does not hold read-only gets a warning', async () => {
  const w = openWorld();
  const mysqlProgram = path.join(w.bin, 'mysql');
  const pgServers = [['cratedb.example.com', 'cratedb', true], ['questdb.example.com', 'questdb', true], ['postgres.example.com', 'postgres', false]];
  for (const [host, server, warned] of pgServers) {
    for (const tls of ['prefer', 'require']) {
      assert.deepEqual(await postgres.open(onePg({ host, tls }), w.ctx()), {
        ok: true, extras: { program: fakePsql, server }, ...(warned ? { notes: [NOT_HELD] } : {}),
      }, `${host} ${tls}`);
    }
    assert.deepEqual(await postgres.open(onePg({ host, readOnly: false }), w.ctx()), { ok: true, extras: { program: fakePsql, server } }, host);
  }
  assert.equal(w.starts(), 9, 'one start each');
  const myServers = [['tidb.example.com', 'tidb', true], ['vitess.example.com', 'vitess', true], ['mariadb-srv.example.com', 'mariadb', false],
    ['mysql-srv.example.com', 'mysql', false]];
  for (const [host, server, warned] of myServers) {
    assert.deepEqual(await mysql.open(oneMy({ host }), w.ctx()), {
      ok: true, extras: { program: mysqlProgram, family: 'mysql', server }, ...(warned ? { notes: [NOT_HELD] } : {}),
    }, host);
    assert.deepEqual(await mysql.open(oneMy({ host, readOnly: false }), w.ctx()), { ok: true, extras: { program: mysqlProgram, family: 'mysql', server } }, host);
  }
  assert.equal(w.starts(), 9 + 16, '--version and the version question for each');
  // An answer that is not a version, a failure and a stop open the target as before, with no server and no warning.
  assert.deepEqual(await postgres.open(onePg(), w.ctx()), { ok: true, extras: { program: fakePsql } });
  assert.deepEqual(await mysql.open(oneMy(), w.ctx()), { ok: true, extras: { program: mysqlProgram, family: 'mysql' } });
  const failing = w.script('psql-failing', "echo 'ERROR:  cannot run' >&2\nexit 1");
  assert.deepEqual(await postgres.open(onePg({ host: 'cratedb.example.com' }), w.ctx({ KSPROXY_PSQL: failing })), { ok: true, extras: { program: failing } });
  const odd = w.script('psql-odd', "printf 'version\\nCrateDB\\n'");
  assert.deepEqual(await postgres.open(onePg(), w.ctx({ KSPROXY_PSQL: odd })), { ok: true, extras: { program: odd, server: 'cratedb' }, notes: [NOT_HELD] });
  // A prefer target checks no TLS: a failure whose text names a certificate opens it.
  const certText = w.script('psql-cert-text', "echo 'SSL error: certificate verify failed' >&2\nexit 2");
  assert.deepEqual(await postgres.open(onePg({ tls: 'prefer' }), w.ctx({ KSPROXY_PSQL: certText })), { ok: true, extras: { program: certText } });
  // Odd answers: MariaDB behind the old 5.5.5- prefix, Aurora and Percona read as their families; CockroachDB as none.
  assert.equal(mysqlServer('5.5.5-10.11.6-MariaDB-log'), 'mariadb');
  assert.equal(mysqlServer('8.0.36-28'), 'mysql');
  assert.equal(mysqlServer('8.0.39-0ubuntu0.22.04.1'), 'mysql');
  assert.equal(mysqlServer('8.4.6-log'), 'mysql');
  assert.equal(mysqlServer('5.7.8'), 'mysql');
  assert.equal(mysqlServer('10.1.0-MariaDB'), 'mariadb');
  // Servers that do not know the time limit, or that write another name, name none, so they get no setting.
  for (const value of ['5.7.7', '5.6.51-log', '5.5.68-MariaDB', '10.0.38-MariaDB', '24.8.1-ClickHouse', '8.0.mysql_aurora.3.05.2', 'version()']) {
    assert.equal(mysqlServer(value), undefined, value);
  }
  assert.equal(postgresServer('CockroachDB CCL v26.4.0 (x86_64-pc-linux-gnu)'), undefined);
  assert.equal(postgresServer('PostgreSQL 11.2-YB-2026.1.0.0-b0 on x86_64-pc-linux-gnu'), 'postgres');
  const empty = w.script('psql-empty', 'exit 0');
  assert.deepEqual(await postgres.open(onePg(), w.ctx({ KSPROXY_PSQL: empty })), { ok: true, extras: { program: empty } });
  const started = path.join(w.base, 'started');
  const slow = w.script('psql-slow', `echo up > '${started}'\nexec sleep 60`);
  const controller = new AbortController();
  const opening = postgres.open(onePg(), w.ctx({ KSPROXY_PSQL: slow }, controller.signal));
  await waitUntil(() => fs.existsSync(started));
  controller.abort();
  assert.deepEqual(await opening, { ok: true, extras: { program: slow } });
  assert.deepEqual(w.said, [], 'the warning is a WARN line of start and doctor, never said on its own');
  // The record keeps the server, for the calls; the agent's section never names it.
  const entry = { kind: 'mysql', target: oneMy({ host: 'tidb.example.com' }), program: mysqlProgram, family: 'mysql', server: 'tidb' };
  assert.equal(mysql.record(entry, { reviewed: false }).server, 'tidb');
  assert.ok(!mysql.agentSection(mysql.record(entry, { reviewed: false })).includes('hold read-only'));
});

test('prefer: a call and the session record keep the family that open learned, and the MariaDB client gets TLS without a check', async () => {
  const w = openWorld();
  const mariadbProgram = path.join(w.bin, 'mariadb');
  const target = oneMy({ client: 'mariadb' });
  const opened = await mysql.open(target, w.ctx());
  assert.deepEqual(opened, { ok: true, extras: { program: mariadbProgram, family: 'mariadb' } });
  const entry = { kind: 'mysql', target, ...opened.extras };
  const record = mysql.record(entry, { reviewed: false });
  assert.deepEqual([record.tls, record.program, record.family, record.state], ['prefer', mariadbProgram, 'mariadb', 'up']);
  // A server without TLS: the stand-in, as the real client, goes on in plain text with these options.
  for (const host of ['crm-db.internal', 'no-tls.example.com', 'bad-cert.example.com']) {
    const result = await mysql.perform({ ...record, host }, {}, {
      env: w.env, secrets: w.secrets, timeoutMs: 10000, maxBytes: 65536, signal: new AbortController().signal, input: 'select 1', opened: entry,
    });
    assert.equal(result.exitCode, 0, host);
    const { argv } = JSON.parse(result.stdout);
    assert.deepEqual(argv.slice(-4, -2), ['--ssl', '--skip-ssl-verify-server-cert'], host);
  }
  assert.equal(w.starts(), 2 + 3, '--version and the version question at open, then one start for each call');
});

test('open: a TLS failure skips the target with a fixed reason and says the way out; any other failure, or a stop, opens it', async () => {
  const w = openWorld();
  const mariaOne = (extra) => oneMy({ client: 'mariadb', ...extra });
  const bad = 'bad-cert.example.com';
  const none = 'no-tls.example.com';
  for (const [kind, one] of [[postgres, onePg], [mysql, oneMy], [mysql, mariaOne]]) {
    const at = `${kind.key} ${one({}).client ?? ''}`;
    w.said.length = 0;
    assert.deepEqual(await kind.open(one({ host: bad, tls: 'verify' }), w.ctx()), { ok: false, error: CERT }, at);
    assert.deepEqual(await kind.open(one({ host: bad, caFile: w.ca }), w.ctx()), { ok: false, error: CERT }, at);
    assert.deepEqual(await kind.open(one({ host: none, tls: 'verify' }), w.ctx()), { ok: false, error: NO_TLS }, at);
    assert.deepEqual(w.said, [SYSTEM_WAY, CA_WAY, NONE_WAY('verify')], at);
    assert.equal((await kind.open(one({ host: bad, tls: 'prefer' }), w.ctx())).ok, true, at);
    assert.equal((await kind.open(one({ host: none, tls: 'prefer' }), w.ctx())).ok, true, at);
    // Without tls and without caFile it is prefer: the same hosts open.
    assert.equal((await kind.open(one({ host: bad }), w.ctx())).ok, true, at);
    assert.equal((await kind.open(one({ host: none }), w.ctx())).ok, true, at);
  }
  w.said.length = 0;
  for (const [kind, one] of [[postgres, onePg], [mysql, oneMy]]) {
    assert.deepEqual(await kind.open(one({ host: none, tls: 'require' }), w.ctx()), { ok: false, error: NO_TLS });
    assert.equal((await kind.open(one({ host: bad, tls: 'require' }), w.ctx())).ok, true, 'require does not check the certificate');
  }
  assert.deepEqual(await postgres.open(onePg({ host: 'old-libpq.example.com', tls: 'verify' }), w.ctx()), { ok: false, error: OLD_PSQL });
  assert.equal((await postgres.open(onePg({ host: 'old-libpq.example.com', caFile: w.ca }), w.ctx())).ok, true);
  assert.deepEqual(w.said, [NONE_WAY('require'), NONE_WAY('require'), OLD_WAY]);

  // The CA file must be a file this user can read when the target opens; nothing runs before that is known.
  const before = w.starts();
  const missing = path.join(w.base, 'gone.pem');
  const folder = path.join(w.base, 'ca-folder');
  fs.mkdirSync(folder);
  for (const file of [missing, folder]) {
    assert.deepEqual(await postgres.open(onePg({ caFile: file }), w.ctx()), { ok: false, error: `"caFile" is not a file that can be read: "${file}"` });
    assert.deepEqual(await mysql.open(oneMy({ caFile: file }), w.ctx()), { ok: false, error: `"caFile" is not a file that can be read: "${file}"` });
  }
  if (process.getuid() !== 0) {
    const locked = path.join(w.base, 'locked.pem');
    fs.writeFileSync(locked, 'x', { mode: 0o000 });
    assert.deepEqual(await postgres.open(onePg({ caFile: locked }), w.ctx()), { ok: false, error: `"caFile" is not a file that can be read: "${locked}"` });
  }
  assert.equal(w.starts(), before);

  // A failure that is not about TLS (a wrong password, a server that is down) opens the target: a call shows it.
  const refused = w.script('psql-refused', 'echo \'psql: error: connection to server at "db" (192.0.2.4), port 5432 failed: FATAL:  password authentication failed\' >&2\nexit 2');
  assert.deepEqual(await postgres.open(onePg({ tls: 'verify' }), w.ctx({ KSPROXY_PSQL: refused })), { ok: true, extras: { program: refused } });
  // With require, a client that names a certificate in its error has not failed a check of one: the target opens.
  const clientCert = w.script('psql-client-cert', 'echo \'psql: error: connection to server at "db" (192.0.2.4), port 5432 failed: FATAL:  connection requires a valid client certificate\' >&2\nexit 2');
  assert.deepEqual(await postgres.open(onePg({ tls: 'require' }), w.ctx({ KSPROXY_PSQL: clientCert })), { ok: true, extras: { program: clientCert } });
  // A stop while the check runs ends it at once, and the target opens; start then closes what opened during a stop.
  const started = path.join(w.base, 'started');
  const slow = w.script('psql-slow', `echo up > '${started}'\nexec sleep 60`);
  const controller = new AbortController();
  const opening = postgres.open(onePg({ tls: 'verify' }), w.ctx({ KSPROXY_PSQL: slow }, controller.signal));
  await waitUntil(() => fs.existsSync(started));
  const began = Date.now();
  controller.abort();
  assert.deepEqual(await opening, { ok: true, extras: { program: slow } });
  assert.ok(Date.now() - began < 3000, 'the stop ends the check at once');
  // A client that printed a certificate failure before it was stopped: its text is not read, and the target opens.
  const startedCert = path.join(w.base, 'started-cert');
  const slowCert = w.script('psql-slow-cert', `echo 'SSL error: certificate verify failed' >&2\necho up > '${startedCert}'\nexec sleep 60`);
  const stopCert = new AbortController();
  const openingCert = postgres.open(onePg({ tls: 'verify' }), w.ctx({ KSPROXY_PSQL: slowCert }, stopCert.signal));
  await waitUntil(() => fs.existsSync(startedCert));
  stopCert.abort();
  assert.deepEqual(await openingCert, { ok: true, extras: { program: slowCert } });
});

test('the check at open runs select version() with the settings of a call, and the password only in the environment', async () => {
  const w = openWorld();
  const log = path.join(w.base, 'args.log');
  const pgEcho = w.script('psql-echo', `printf '%s\\n' "$@" "PGSSLMODE=$PGSSLMODE" "PGSSLROOTCERT=$PGSSLROOTCERT" "PGOPTIONS=$PGOPTIONS" > '${log}'`);
  assert.equal((await postgres.open(onePg({ caFile: w.ca }), w.ctx({ KSPROXY_PSQL: pgEcho }))).ok, true);
  const pg = fs.readFileSync(log, 'utf8').trim().split('\n');
  assert.deepEqual(pg.slice(-5), ['--command', 'select version()', 'PGSSLMODE=verify-full', `PGSSLROOTCERT=${w.ca}`,
    'PGOPTIONS=-c default_transaction_read_only=on -c standard_conforming_strings=on']);
  assert.ok(pg.includes('SET TRANSACTION READ ONLY') && pg.includes('--no-password'));
  // psql 16 reads a select through a cursor with FETCH_COUNT, which QuestDB refuses: the question at open has none.
  assert.ok(!pg.includes('FETCH_COUNT=1000'), pg.join(' '));
  // The time limit of the question is set inside its transaction: PGOPTIONS no longer holds it.
  assert.ok(pg.includes('SET LOCAL statement_timeout = 4000'), pg.join(' '));
  const version = "if [ \"$1\" = --version ]; then echo 'mysql  Ver 15.1 Distrib 10.11.19-MariaDB, for debian-linux-gnu (x86_64)'; exit 0; fi";
  const myEcho = w.script('mysql-echo', `${version}\nprintf '%s\\n' "$@" > '${log}'`);
  assert.deepEqual(await mysql.open(oneMy({ caFile: w.ca }), w.ctx({ KSPROXY_MYSQL: myEcho })), { ok: true, extras: { program: myEcho, family: 'mariadb' } });
  const my = fs.readFileSync(log, 'utf8').trim().split('\n');
  assert.deepEqual(my.slice(-5), ['--ssl', '--ssl-verify-server-cert', `--ssl-ca=${w.ca}`, '--init-command=SET SESSION sql_select_limit=1000; SET SESSION TRANSACTION READ ONLY', '--execute=select version()']);
  for (const text of [...pg, ...my]) assert.ok(!Object.values(w.secrets).some((secret) => text.includes(secret)), text);
  // doctor runs select 1 the same way, with the family that open learned.
  const opened = { kind: 'mysql', target: oneMy({ caFile: w.ca }), program: myEcho, family: 'mariadb' };
  const answer = await mysql.doctor(opened, {
    env: w.env, secrets: w.secrets, timeoutMs: 10000, signal: new AbortController().signal,
  });
  assert.deepEqual(answer, { ok: true, detail: 'select 1 answered' });
  assert.deepEqual(fs.readFileSync(log, 'utf8').trim().split('\n').slice(-5, -2), ['--ssl', '--ssl-verify-server-cert', `--ssl-ca=${w.ca}`]);
});

// PgBouncer before 1.20 refuses the startup parameter options; 1.20 and later read it and refuse a setting in it that
// they do not track, by its name.
const BOUNCER_TEXTS = [
  'psql: error: connection to server at "db.internal" (192.0.2.10), port 6432 failed: FATAL:  unsupported startup parameter: options',
  'psql: error: connection to server at "db.internal" (192.0.2.10), port 6432 failed: FATAL:  unsupported startup parameter in options: default_transaction_read_only',
];

// A psql that fails with text while PGOPTIONS is set; without it, it answers, or fails with after when after is given.
// Each start adds a line to log: options and PGOPTIONS, or none and the arguments.
function bouncer(w, name, log, text, after) {
  return w.script(name, [
    `if [ -n "\${PGOPTIONS+set}" ]; then echo "options $PGOPTIONS" >> '${log}'; echo '${text}' >&2; exit 2; fi`,
    `echo "none $*" >> '${log}'`,
    ...(after === undefined ? [] : [`echo '${after}' >&2`, 'exit 2']),
    "case \"$*\" in *'select version()'*) printf 'version\\nPostgreSQL 17.2 on x86_64-pc-linux-gnu\\n';; *) printf '?column?\\n1\\n';; esac",
  ].join('\n'));
}

test('postgres: a pooler that refuses the startup options gets the question again without them, and every call of the open target goes without them', async () => {
  const w = openWorld();
  const log = path.join(w.base, 'bouncer.log');
  const lines = () => fs.readFileSync(log, 'utf8').trim().split('\n');
  const IN_TRANSACTION = ['SET TRANSACTION READ ONLY', 'SET LOCAL statement_timeout = 4000', 'SET LOCAL standard_conforming_strings = on'];
  for (const [i, text] of BOUNCER_TEXTS.entries()) {
    fs.rmSync(log, { force: true });
    const program = bouncer(w, `psql-bouncer-${i}`, log, text);
    const target = onePg();
    const opened = await postgres.open(target, w.ctx({ KSPROXY_PSQL: program }));
    assert.deepEqual(opened, { ok: true, extras: { program, server: 'postgres', startupOptions: false } }, text);
    assert.equal(lines().length, 2, 'asked once more, and only once');
    assert.equal(lines()[0], 'options -c default_transaction_read_only=on -c standard_conforming_strings=on');
    // The settings inside the transaction stay on the second try.
    assert.ok(lines()[1].startsWith('none ') && lines()[1].endsWith(' select version()'), lines()[1]);
    for (const setting of IN_TRANSACTION) assert.ok(lines()[1].includes(` --command ${setting} `), setting);
    // A call of the target goes without PGOPTIONS, with every setting inside the transaction; the session record does
    // not carry it.
    const entry = { kind: 'postgres', target, ...opened.extras };
    const record = postgres.record(entry, { reviewed: false });
    assert.equal(Object.hasOwn(record, 'startupOptions'), false);
    const call = (input, openedEntry) => postgres.perform(record, {}, {
      env: w.env, secrets: w.secrets, timeoutMs: 30000, maxBytes: 65536, signal: new AbortController().signal, input, opened: openedEntry,
    });
    assert.equal((await call('select 1', entry)).exitCode, 0);
    assert.equal(lines().length, 3);
    assert.ok(lines()[2].startsWith('none ') && lines()[2].endsWith(' --command select 1'), lines()[2]);
    for (const setting of ['SET TRANSACTION READ ONLY', 'SET LOCAL statement_timeout = 29000', 'SET LOCAL standard_conforming_strings = on']) {
      assert.ok(lines()[2].includes(` --command ${setting} `), setting);
    }
    // An entry that did not learn it, as after a reconnect that found a server which takes the options, sends them; a call
    // never asks again.
    const { startupOptions, ...fresh } = entry;
    assert.equal(startupOptions, false);
    const refused = await call('select 1', fresh);
    assert.equal(refused.exitCode, 2);
    assert.equal(lines().length, 4);
    assert.ok(lines()[3].startsWith('options '), lines()[3]);
    // doctor: the open entry goes without them at once; the entry of the trial of a tunnel, which open has not seen,
    // asks once more without them.
    const doctorCtx = { env: w.env, secrets: w.secrets, timeoutMs: 10000, signal: new AbortController().signal };
    assert.deepEqual(await postgres.doctor(entry, doctorCtx), { ok: true, detail: 'select 1 answered' });
    assert.equal(lines().length, 5);
    assert.ok(lines()[4].startsWith('none ') && lines()[4].includes(' --command SET TRANSACTION READ ONLY '), lines()[4]);
    assert.deepEqual(await postgres.doctor({ kind: 'postgres', target }, { ...doctorCtx, env: { ...w.env, KSPROXY_PSQL: program } }), { ok: true, detail: 'select 1 answered' });
    assert.deepEqual(lines().slice(5).map((line) => line.split(' ')[0]), ['options', 'none']);
    assert.ok(lines()[6].endsWith(' --command select 1'), lines()[6]);
    // A target that may write sends fewer options, and gets the same second try.
    fs.rmSync(log, { force: true });
    assert.deepEqual(await postgres.open(onePg({ readOnly: false }), w.ctx({ KSPROXY_PSQL: program })), {
      ok: true, extras: { program, server: 'postgres', startupOptions: false },
    });
    assert.equal(lines()[0], 'options -c standard_conforming_strings=on');
    assert.ok(!lines()[1].includes('SET TRANSACTION READ ONLY') && lines()[1].includes(' --command SET LOCAL statement_timeout = 4000 '), lines()[1]);
  }
  assert.deepEqual(w.said, []);
});

test('postgres: no other failure leads to a second try, and the second try is the TLS check when it is the one that answers', async () => {
  const w = openWorld();
  const log = path.join(w.base, 'bouncer.log');
  const lines = () => fs.readFileSync(log, 'utf8').trim().split('\n');
  const others = [
    'psql: error: connection to server at "db.internal" (192.0.2.10), port 6432 failed: FATAL:  password authentication failed for user "agent_ro"',
    'psql: error: connection to server at "db.internal" (192.0.2.10), port 6432 failed: FATAL:  unsupported options startup parameter: only \'-c config=val\' is allowed',
    'psql: error: connection to server at "db.internal" (192.0.2.10), port 6432 failed: FATAL:  unsupported frontend protocol 3.2: server supports 3.0 to 3.0',
    'ERROR:  unrecognized configuration parameter "default_transaction_read_only"',
  ];
  for (const [i, text] of others.entries()) {
    fs.rmSync(log, { force: true });
    const program = bouncer(w, `psql-other-${i}`, log, text);
    assert.deepEqual(await postgres.open(onePg(), w.ctx({ KSPROXY_PSQL: program })), { ok: true, extras: { program } }, text);
    assert.equal(lines().length, 1, text);
    const doctor = await postgres.doctor({ kind: 'postgres', target: onePg(), program }, {
      env: w.env, secrets: w.secrets, timeoutMs: 10000, signal: new AbortController().signal,
    });
    assert.equal(doctor.ok, false, text);
    assert.equal(lines().length, 2, text);
  }
  // The second try fails at TLS: the target is skipped as by the first, with the way out said once.
  fs.rmSync(log, { force: true });
  const certOnly = bouncer(w, 'psql-bouncer-cert', log, BOUNCER_TEXTS[0], 'SSL error: certificate verify failed');
  assert.deepEqual(await postgres.open(onePg({ tls: 'verify', caFile: w.ca }), w.ctx({ KSPROXY_PSQL: certOnly })), { ok: false, error: TLS_TEXT.CERT });
  assert.deepEqual(w.said, [TLS_TEXT.CA_WAY]);
  assert.equal(lines().length, 2);
  // It fails in another way: the target opens as before a failure, and its calls go without the options.
  const otherAfter = bouncer(w, 'psql-bouncer-down', log, BOUNCER_TEXTS[1], 'FATAL:  database "shop" does not exist');
  assert.deepEqual(await postgres.open(onePg(), w.ctx({ KSPROXY_PSQL: otherAfter })), { ok: true, extras: { program: otherAfter, startupOptions: false } });
  assert.equal(lines().length, 4);
  // A client that fails with the text while PGOPTIONS is not set is never asked a third time, by open or by doctor.
  const always = w.script('psql-always', `echo start >> '${log}'\necho '${BOUNCER_TEXTS[0]}' >&2\nexit 2`);
  assert.deepEqual(await postgres.open(onePg(), w.ctx({ KSPROXY_PSQL: always })), { ok: true, extras: { program: always, startupOptions: false } });
  assert.equal(lines().length, 6);
  const learned = { kind: 'postgres', target: onePg(), program: always, startupOptions: false };
  assert.equal((await postgres.doctor(learned, { env: w.env, secrets: w.secrets, timeoutMs: 10000, signal: new AbortController().signal })).ok, false);
  assert.equal(lines().length, 7);
  // A question that is stopped is never read, so it is not asked again either.
  const started = path.join(w.base, 'started');
  const slow = w.script('psql-bouncer-slow', `echo start >> '${log}'\necho '${BOUNCER_TEXTS[0]}' >&2\necho up > '${started}'\nexec sleep 60`);
  const controller = new AbortController();
  const opening = postgres.open(onePg(), w.ctx({ KSPROXY_PSQL: slow }, controller.signal));
  await waitUntil(() => fs.existsSync(started));
  controller.abort();
  assert.deepEqual(await opening, { ok: true, extras: { program: slow } });
  assert.equal(lines().length, 8);
  // mysql has no such text: its client is never asked again.
  const myLog = path.join(w.base, 'my.log');
  const myProgram = w.script('mysql-bouncer', [
    "if [ \"$1\" = --version ]; then echo 'mysql  Ver 8.4.3 for Linux on x86_64 (MySQL Community Server - GPL)'; exit 0; fi",
    `echo start >> '${myLog}'`, `echo 'ERROR 1105 (HY000): unsupported startup parameter: options' >&2`, 'exit 1',
  ].join('\n'));
  assert.deepEqual(await mysql.open(oneMy(), w.ctx({ KSPROXY_MYSQL: myProgram })), { ok: true, extras: { program: myProgram, family: 'mysql' } });
  assert.equal(fs.readFileSync(myLog, 'utf8').trim().split('\n').length, 1);
});

test('secretFiles: the CA file of each target, so that no local target can reach it; raw entries of another file too', () => {
  const inventory = validateInventory({
    postgres: [pgEntry({ caFile: '/ca/pg.pem' }), pgEntry({ name: 'two' })],
    mysql: [myEntry({ caFile: '~/ca/my.pem' })],
  });
  assert.deepEqual(postgres.secretFiles(inventory.postgres), ['/ca/pg.pem']);
  assert.deepEqual(mysql.secretFiles(inventory.mysql), [path.join(os.homedir(), 'ca', 'my.pem')]);
  assert.deepEqual(secretFilesOf(inventory), ['/ca/pg.pem', path.join(os.homedir(), 'ca', 'my.pem')]);
  assert.deepEqual(postgres.secretFiles([{ caFile: '~/raw.pem' }, { caFile: 5 }, {}]), ['~/raw.pem']);
});

async function waitUntil(done, ms = 5000) {
  const deadline = Date.now() + ms;
  while (!done()) {
    if (Date.now() > deadline) throw new Error('timed out waiting');
    await new Promise((resolve) => { setTimeout(resolve, 20); });
  }
}
