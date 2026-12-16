// Point 6: the answers of the helper next to those of the programs mysql and mariadb, run with the options of the mysql
// kind, on MySQL 8.4 and on MariaDB 11.4; and the collation of the session on a MariaDB with its defaults. One line for
// each case: same, or what differs. Every answer is in compare.json in the folder of the trial.
import fs from 'node:fs';
import path from 'node:path';
import {
  helper, program, request, rootSql, secretsIn, SERVERS, TRIAL_DIR,
} from './lib.mjs';

const CASES = [
  ['all types', 'select * from types order by id'],
  ['json only', 'select id, j from types order by id'],
  ['bit and binary as hex', 'select id, hex(bits), hex(bin), hex(blb) from types order by id'],
  ['text escapes', "select 'a\tb' as tab, 'line\nend' as nl, 'back\\\\slash' as bs, '' as emptytext, NULL as n, 'NULL' as nulltext, 'cr\rret' as cr, concat('nul', char(0), 'x') as nul"],
  ['emoji and non-ASCII', "select '😀🎉 日本語 Ünïcödé' as `näme`, 'it''s' as `q``uote`, \"dq\" as x"],
  ['numbers', 'select 1.5, -0.0, 0.1 + 0.2, 1e100, 18446744073709551615, -9223372036854775808, cast(1.50 as decimal(10,2)), 1/3, pi()'],
  ['dates', "select date '2024-02-29', timestamp '2024-02-29 23:59:59.123456', time '-838:59:59', cast('2024-01-01' as datetime(3))"],
  ['binary literal', "select x'00ff5c0a09', _binary 'abc', unhex('E282AC') as euro_bytes"],
  ['long text', 'select length(v), v from longtext_t'],
  ['no rows', 'select * from seq where n < 0'],
  ['many rows (row limit)', 'select n from seq order by n'],
  ['several results', 'call two_results()'],
  ['error in second result', 'call then_error()'],
  ['empty procedure', 'call empty_proc()'],
  ['warnings', "select 1/0, cast('abc' as signed)"],
  ['error with code and text', 'select * from no_such_table'],
  ['error with non-ASCII', 'select * from `ñoño_表`'],
  ['syntax error', 'selec 1'],
  ['empty statement', ''],
  ['only a comment', '-- nothing'],
  ['do', 'do 1'],
  ['set variable', 'set @a = 1'],
  ['show tables', 'show tables'],
  ['describe', 'describe w'],
  ['explain', 'explain select * from w where id = 1'],
  ['duplicate names', 'select 1 as a, 2 as a'],
  ['name with tab and newline', "select 1 as `tab\there`, 2 as `new\nline`, 3 as `back\\slash`"],
  ['character sets of the session', 'select @@character_set_client, @@character_set_connection, @@character_set_results, @@collation_connection'],
  ['session settings', 'select @@sql_select_limit, @@transaction_read_only, @@autocommit'],
  ['trailing semicolon', 'select 1;'],
  ['backslash G', 'select 1\\G'],
  ['sql_select_limit in a subquery', 'select count(*) from (select n from seq) s'],
  ['limit above 1000', 'select n from seq order by n limit 1500'],
  ['union', 'select n from seq where n <= 600 union all select n from seq where n <= 600'],
  ['show warnings in same call', 'show warnings'],
  ['null in json', "select json_object('a', null, 'b', 'c\\\\d', 'e', 'tab\there')"],
];
// The writes, each with what root runs before each of the three runs, so that each finds the same rows.
const WRITE_CASES = [
  ['update with count', 'update w set v = v where id <= 3'],
  ['update that changes rows', "update w set v = concat(v, '') where id <= 2"],
  ['insert', "insert into w values (50, 'fifty')", 'delete from trial.w where id = 50'],
  ['delete', 'delete from w where id = 50', "replace into trial.w values (50, 'fifty')"],
];

const results = [];
async function compare(server, label, statement, readOnly, before) {
  if (before) await rootSql(server, before);
  const h = await helper(request(server, { statement, readOnly }));
  const entry = {
    server, label, statement, helper: { exit: h.exitCode, out: h.stdout, err: h.stderr },
  };
  for (const family of ['mysql', 'mariadb']) {
    if (before) await rootSql(server, before);
    const p = await program(family, server, statement, { readOnly });
    entry[family] = { exit: p.exitCode, out: p.stdout, err: p.stderr };
  }
  results.push(entry);
}
for (const server of ['tr-my', 'tr-ma']) {
  for (const [readOnly, list] of [[true, CASES], [false, WRITE_CASES]]) {
    for (const [label, statement, before] of list) await compare(server, label, statement, readOnly, before);
  }
  await rootSql(server, 'delete from trial.w where id = 50');
}
// The collation of the session on a server with its defaults is the one the programs get.
if (SERVERS['tr-ma-plain']) {
  await compare('tr-ma-plain', 'collation on a default server', "select @@collation_connection, 'ß' = 'ss' as eszett, 'a' = 'ä' as umlaut", true);
}

const json = JSON.stringify(results, null, 1);
fs.writeFileSync(path.join(TRIAL_DIR, 'compare.json'), json);
for (const e of results) {
  const differs = (f) => ['out', 'err', 'exit'].filter((k) => e[f][k] !== e.helper[k]);
  const tag = (f) => (differs(f).length === 0 ? 'same' : `differs: ${differs(f).join(',')}`);
  console.log(`${e.server.padEnd(11)} ${e.label.padEnd(34)} mysql: ${tag('mysql').padEnd(20)} mariadb: ${tag('mariadb')}`);
}
console.log(`point 9: passwords of this run in compare.json and this output: ${secretsIn(json).length}`);
