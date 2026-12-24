// The driver of group m: the mssql kind against SQL Server 2022 with Microsoft's Go sqlcmd (scripts/e2e.sh runs it in
// the runner). doctor and start on the targets of mssql-inventory.js, calls through ksproxy mcp, then the SERVER texts
// of test/fixtures/sql-tsql.js (test/mssql-server.test.js). Lines that start with SEEN show what only a real server
// can tell; they are read by a person. The exit code is 1 when a check failed.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { doctor } from './doctor.js';
import { Checks, StdioClient, clip } from './lib.js';
import { startPlain } from './session.js';
import { fileURLToPath } from 'node:url';
import { CA_FILE, OTHER_CA_FILE, mssqlInventory } from './mssql-inventory.js';

const HOME = os.homedir();
const CERT = "the server's TLS certificate did not verify";
const SECRETS = process.env.E2E_SECRETS ?? '/secrets';
const inventory = mssqlInventory(process.env);
const TUNNEL = inventory.mssql.some((target) => target.name === 'ms-tunnel');
const tunnelled = (names) => names.filter((name) => TUNNEL || name !== 'ms-tunnel');
const secretFile = (name) => fs.readFileSync(path.join(SECRETS, name), 'utf8').trim();
const env = {
  MSSQL_RO_PASSWORD: secretFile('mssql_ro_password'),
  MSSQL_RW_PASSWORD: secretFile('mssql_rw_password'),
  MSSQL_WRONG_PASSWORD: secretFile('mssql_wrong_password'),
  MSSQL_TEST_PASSWORD: secretFile('mssql_test_password'),
};
const checks = new Checks();
const seen = (name, text) => process.stdout.write(`SEEN ${name}:\n${String(text).split('\n').map((line) => `     | ${line}`).join('\n')}\n`);
const texts = [];

fs.mkdirSync(path.dirname(CA_FILE), { recursive: true, mode: 0o700 });
fs.copyFileSync(path.join(SECRETS, 'ca.crt'), CA_FILE);
fs.copyFileSync(path.join(SECRETS, 'other_ca.crt'), OTHER_CA_FILE);
const config = path.join(HOME, '.config', 'ksproxy');
fs.mkdirSync(config, { recursive: true, mode: 0o700 });
fs.writeFileSync(path.join(config, 'inventory.json'), `${JSON.stringify({ targets: inventory }, null, 2)}\n`, { mode: 0o600 });

checks.begin('mssql: the client');
const version = spawnSync('sqlcmd', ['--version'], { encoding: 'utf8' });
seen('sqlcmd --version', `${version.stdout}${version.stderr}`);

checks.begin('mssql: doctor, each target');
const OK = tunnelled(['ms-verify', 'ms-require', 'ms-none', 'ms-rw', 'ms-owner', 'ms-tunnel', 'ms-forced-require']);
for (const name of OK) {
  const ran = await doctor([name], env);
  texts.push(ran.text);
  checks.check(`${name}: OK`, ran.code === 0 && ran.text.includes('select 1 answered'), ran.text);
}
const badCa = await doctor(['ms-bad-ca'], env);
texts.push(badCa.text);
checks.check(`ms-bad-ca: FAIL, ${CERT}`, badCa.code === 1 && badCa.text.includes(CERT), badCa.text);
seen('ms-bad-ca, a CA that signed nothing', badCa.text);
for (const name of ['ms-wrong-login', 'ms-forced-none']) {
  const ran = await doctor([name], env);
  texts.push(ran.text);
  const why = name === 'ms-forced-none' ? 'the server demands encryption' : 'authentication failed';
  checks.check(`${name}: FAIL, ${why}`, ran.code === 1 && ran.text.includes(why), ran.text);
  seen(name === 'ms-forced-none' ? 'no tls, the server demands encryption' : 'a wrong password', ran.text);
}

checks.begin('mssql: start and the calls of the agent');
const started = await startPlain(env, []);
const agent = new StdioClient('ksproxy', ['mcp'], { PATH: process.env.PATH, HOME });
await agent.request('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'e2e-driver', version: '1.0' } });
agent.notify('notifications/initialized');
const query = async (target, statement) => {
  const answer = await agent.call('mssql_query', { target, query: statement });
  texts.push(answer.text);
  return answer;
};
const ran = async (target, statement, expect, name = `${target}: ${statement}`) => {
  const answer = await query(target, statement);
  checks.check(name, !answer.isError && answer.text.startsWith('exit code: 0') && expect(answer.text), clip(answer.text));
  return answer;
};
const refused = async (target, statement, why) => {
  const answer = await query(target, statement);
  checks.check(`${target} refuses: ${statement}`, answer.isError && answer.text.startsWith(`REFUSED (mssql ${target}): `) && answer.text.includes(why), clip(answer.text));
};

const row = (text) => text.includes('7\u001fOrder 7');
const first = await ran('ms-verify', 'select id, name from dbo.orders where id = 7', row);
seen('a row of two columns, -y 0', JSON.stringify(first.text));
checks.check('the marker line is cut', !first.text.includes('ksproxy-end-'), first.text);
await ran('ms-require', 'select id, name from dbo.orders where id = 7', row);
await ran('ms-none', 'select id, name from dbo.orders where id = 7', row);
if (TUNNEL) await ran('ms-tunnel', 'select id, name from dbo.orders where id = 7', row);
// What the server says of its own side of each connection.
const ENCRYPTED = 'select encrypt_option from sys.dm_exec_connections where session_id = @@spid';
for (const [name, option] of [['ms-verify', 'TRUE'], ['ms-require', 'TRUE'], ['ms-none', 'FALSE'], ...(TUNNEL ? [['ms-tunnel', 'TRUE']] : [])]) {
  await ran(name, ENCRYPTED, (text) => text.includes(`\n${option}`), `${name}: encrypt_option is ${option}`);
}
await refused('ms-verify', 'delete from dbo.orders where id = 7', 'this target is read-only');
await refused('ms-verify', 'select next value for dbo.seq', 'this target is read-only');
await refused('ms-verify', ':r /etc/passwd', 'is a command of sqlcmd');
await ran('ms-rw', "update dbo.orders set name = 'Order 7' where id = 7", () => true);
await ran('ms-verify', "select '$(SQLCMDPASSWORD)'", (text) => text.includes('$(SQLCMDPASSWORD)'));
const failed = await query('ms-verify', 'select * from dbo.nothing_here');
checks.check('a failed statement has exit code 1', failed.text.startsWith('exit code: 1'), clip(failed.text));
seen('a failed statement', failed.text);
// Paging and a SELECT in brackets, which the reader takes from the grammar of T-SQL.
for (const statement of [
  'select id from dbo.orders order by id offset 10 rows fetch next 5 rows only',
  'select id from dbo.orders order by id offset 1 row fetch first 1 row only',
  'select id from dbo.orders order by id offset 0 rows fetch next (5) rows only',
  '(select 1) union (select 2)',
  '((select 1))',
]) {
  await ran('ms-verify', statement, () => true);
}
// Forms of a text that only a server can show; no check.
for (const statement of ['(with x as (select 1 as a) select a from x)', "select name from dbo.orders where id < 3 for json auto", "select 'a\tb'"]) {
  seen(statement, (await query('ms-verify', statement)).text);
}

// A second statement: refused under open rules, run by a rule that names its word. The usual writes still run.
const count = async (name) => (await query('ms-owner', `select count(*) from sys.tables where name = '${name}'`)).text;
await refused('ms-owner', 'select 1 drop table dbo.t', '"drop" can start a second statement, and no rule of this target names it');
checks.check('dbo.t is still there', (await count('t')).includes('\n1\n'), await count('t'));
await refused('ms-owner', "insert into dbo.orders exec ('drop table dbo.t')", '"exec" can start a second statement');
await refused('ms-owner', 'insert into dbo.orders exec dbo.sp_two', '"exec" can start a second statement');
for (const statement of [
  'create table dbo.w (a int, b int)',
  'create table dbo.log (a int)',
  'insert into dbo.w values (1, 1)',
  'insert top (1) into dbo.w select a, b from dbo.w',
  'update dbo.w set b = 3 where a = 1',
  'update dbo.w set b = 3 output inserted.a into dbo.log where a = 1',
  'delete from dbo.w output deleted.a into dbo.log where a = 2',
  'merge into dbo.w as t using (select 1 as a) as s on t.a = s.a when matched then update set t.b = 4 when not matched then insert (a, b) values (s.a, 4) output inserted.a into dbo.log;',
  'select a into dbo.copy from dbo.w',
  'with x as (select 1 as a) update dbo.w set b = 5 where a in (select a from x)',
  'alter table dbo.w add c int',
  'alter table dbo.w drop column c',
  'select 1 drop table dbo.copy',
]) {
  await ran('ms-owner', statement, () => true);
}
checks.check('the rule that names drop ran it: dbo.copy is gone', (await count('copy')).includes('\n0\n'), await count('copy'));
for (const statement of ['drop table dbo.w', 'drop table dbo.log']) await ran('ms-owner', statement, () => true);

await agent.close();
const how = await started.stop();
checks.check('SIGINT stops start', how.code === 0, JSON.stringify(how));
const output = started.output();
texts.push(output);
seen('start', output);
checks.check('start: ms-bad-ca is SKIPPED', /ms +SKIPPED +ms-bad-ca/.test(output), output);

checks.begin('mssql: no password in an answer or a line');
for (const [name, value] of Object.entries(env)) {
  checks.check(`${name} is in no answer and no line`, !texts.some((text) => text.includes(value)));
}

checks.begin('mssql: the SERVER texts of the reader');
const server = spawnSync(process.execPath, ['--test', '--test-reporter=spec', fileURLToPath(new URL('../../test/mssql-server.test.js', import.meta.url))], {
  encoding: 'utf8',
  env: {
    PATH: process.env.PATH, HOME, LANG: 'C.UTF-8', KSPROXY_TEST_MSSQL: process.env.E2E_MSSQL ?? 'mssql:1433', KSPROXY_TEST_MSSQL_PASSWORD: secretFile('mssql_test_password'),
  },
});
process.stdout.write(`${server.stdout}${server.stderr}`);
checks.check('test/mssql-server.test.js passes', server.status === 0, `exit ${server.status}`);

const { failed: bad } = checks;
process.stdout.write(`\n${checks.list.length - bad.length} of ${checks.list.length} checks passed\n`);
process.exit(bad.length === 0 ? 0 : 1);
