import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import postgres from '../src/kinds/postgres/index.js';
import mysql from '../src/kinds/mysql/index.js';
import { NOT_HELD } from '../src/kinds/engines/sql-service.js';
import { validateInventory } from '../src/inventory/inventory.js';
import { callTool } from '../src/server/tools.js';
import { main } from '../src/cli/cli.js';
import {
  cleanupAll, fakeProcess, launch, makeWorld, ready, stopWith, trackDir,
} from './start-helpers.js';
import { rowRe } from './start-rows.js';
import { tempDir } from './temp.js';

// What postgres and mysql learn at open (a pooler that refuses the startup options, the server, a server that does not
// hold read-only) holds for a target whose connection comes from variables, uriEnv or userEnv, as for a written one:
// at open, in a call and in the doctor check. Each run of psql gets what the string asks of the login.

const fakePsql = fileURLToPath(new URL('./fixtures/fake-psql.js', import.meta.url));
const fakeMysql = fileURLToPath(new URL('./fixtures/fake-mysql.js', import.meta.url));
const LIMIT = { timeout: 60000 };
const HOST = 'pool-4d1e.example.test';
const USER = 'shop_ro_4d1e';
const PASSWORD = 'pw-S3CR3T-4d1e';
const LOGIN = '?channel_binding=require&require_auth=scram-sha-256';
const REFUSES_OPTIONS = `psql: error: connection to server at "${HOST}" (192.0.2.10), port 6432 failed: FATAL:  unsupported startup parameter: options`;

after(() => cleanupAll());

const pgTarget = (extra) => validateInventory({ postgres: [{ name: 'shop', allow: ['select ...'], ...extra }] }).postgres[0];
const myTarget = (extra) => validateInventory({ mysql: [{ name: 'crm', allow: ['select ...'], ...extra }] }).mysql[0];
// The same connection from the two variables: the whole string, and only the user.
const uri = (host, rest = '') => ({ SHOP_DB_URI: `postgres://${USER}:${PASSWORD}@${host}:6432/shop${rest}` });
const FROM_USER = { SHOP_DB_USER: USER, SHOP_DB_PASSWORD: PASSWORD };
const byUser = (host) => ({
  host, port: 6432, database: 'shop', userEnv: 'SHOP_DB_USER', passwordEnv: 'SHOP_DB_PASSWORD',
});

// A folder with the stand-in mysql, and a psql in front of a pooler that refuses the startup options: each start adds
// a line to its log, with PGOPTIONS, or none, the login options that psql reads, the host and the statement.
async function clients() {
  const base = fs.realpathSync(tempDir('ks-sqlenv-'));
  trackDir(base);
  const bin = path.join(base, 'bin');
  fs.mkdirSync(bin);
  fs.symlinkSync(fakeMysql, path.join(bin, 'mysql'));
  const log = path.join(base, 'pooler.log');
  const pooler = path.join(bin, 'psql-pooler');
  fs.writeFileSync(pooler, `#!/bin/sh
for word in "$@"; do last="$word"; done
host=none; before=
for word in "$@"; do [ "$before" = --host ] && host="$word"; before="$word"; done
echo "options=\${PGOPTIONS-none} binding=\${PGCHANNELBINDING-none} auth=\${PGREQUIREAUTH-none} host=$host $last" >> '${log}'
if [ -n "\${PGOPTIONS+set}" ]; then echo '${REFUSES_OPTIONS}' >&2; exit 2; fi
case "$last" in 'select version()') printf 'version\\nPostgreSQL 17.2 on x86_64-pc-linux-gnu\\n';; *) printf '?column?\\n1\\n';; esac
`, { mode: 0o755 });
  // A world has folders of its own for the state and the settings.
  const world = await makeWorld({ extraEnv: { PATH: `${bin}:${process.env.PATH}`, HOME: base, NO_COLOR: '1' } });
  return {
    world,
    pooler,
    lines: () => fs.readFileSync(log, 'utf8').trim().split('\n'),
    reset: () => fs.rmSync(log, { force: true }),
  };
}

const contextOf = (env, secrets) => ({
  env, secrets, signal: new AbortController().signal, say: (text) => assert.fail(text), timeoutMs: 10000,
});
// The call of an opened target, as start makes it: the recorded target, and the opened entry with what open learned.
const callOf = (kind, target, opened, env, secrets) => kind.perform(kind.record({ target, ...opened.extras }, { reviewed: false }), {}, {
  env, secrets, timeoutMs: 30000, maxBytes: 65536, signal: new AbortController().signal, input: 'select 1', opened: { kind: target.kind, target, ...opened.extras },
});

test('a pooler that refuses the startup options: a target from uriEnv or userEnv is asked again at open, and its calls and doctor go without them; every run gets the login options of the string', LIMIT, async () => {
  const w = await clients();
  const env = { ...w.world.env, KSPROXY_PSQL: w.pooler };
  for (const [target, secrets, login] of [
    [pgTarget({ uriEnv: 'SHOP_DB_URI' }), uri(HOST, LOGIN), 'binding=require auth=scram-sha-256'],
    [pgTarget(byUser(HOST)), FROM_USER, 'binding=none auth=none'],
  ]) {
    w.reset();
    const opened = await postgres.open(target, contextOf(env, secrets));
    assert.deepEqual(opened, { ok: true, extras: { program: w.pooler, server: 'postgres', startupOptions: false } });
    const READ_ONLY = '-c default_transaction_read_only=on -c standard_conforming_strings=on';
    assert.deepEqual(w.lines(), [
      `options=${READ_ONLY} ${login} host=${HOST} select version()`,
      `options=none ${login} host=${HOST} select version()`,
    ]);
    // The call, once and without the options.
    assert.equal((await callOf(postgres, target, opened, env, secrets)).exitCode, 0);
    assert.deepEqual(w.lines().slice(2), [`options=none ${login} host=${HOST} select 1`]);
    // The doctor check of the opened entry goes without them at once; the one of an entry that open has not seen, the
    // trial of a tunnel, asks once more without them.
    w.reset();
    const good = { ok: true, detail: 'select 1 answered' };
    assert.deepEqual(await postgres.doctor({ kind: 'postgres', target, ...opened.extras }, contextOf(env, secrets)), good);
    assert.deepEqual(await postgres.doctor({ kind: 'postgres', target }, contextOf(env, secrets)), good);
    assert.deepEqual(w.lines(), [
      `options=none ${login} host=${HOST} select 1`,
      `options=${READ_ONLY} ${login} host=${HOST} select 1`,
      `options=none ${login} host=${HOST} select 1`,
    ]);
  }
});

test('the server that open learned sets the time limit of a call, and one that does not hold read-only is warned of before the note on the string', LIMIT, async () => {
  const w = await clients();
  const env = { ...w.world.env, KSPROXY_PSQL: fakePsql };
  const quest = 'questdb-4d1e.example.test';
  for (const [target, secrets, notes] of [
    [pgTarget({ uriEnv: 'SHOP_DB_URI' }), uri(quest, '?schema=public'), [NOT_HELD, 'SHOP_DB_URI: not used: schema']],
    [pgTarget(byUser(quest)), FROM_USER, [NOT_HELD]],
  ]) {
    const opened = await postgres.open(target, contextOf(env, secrets));
    assert.deepEqual(opened, { ok: true, extras: { program: fakePsql, server: 'questdb' }, notes });
    const report = JSON.parse((await callOf(postgres, target, opened, env, secrets)).stdout);
    // QuestDB takes the time limit only as a startup option.
    assert.equal(report.env.PGOPTIONS, '-c default_transaction_read_only=on -c statement_timeout=29000 -c standard_conforming_strings=on');
    assert.ok(report.argv.includes('SET LOCAL statement_timeout = 29000') && report.argv.includes(quest), report.argv.join(' '));
  }
  const limit = (name, value) => (name === 'max_execution_time'
    ? `SET SESSION ${name}=CAST(IF(@@${name}=0,${value},LEAST(@@${name},${value})) AS UNSIGNED);`
    : `SET SESSION ${name}=IF(@@${name}=0,${value},LEAST(@@${name},${value}));`);
  for (const [host, server, text, warned] of [
    ['tidb-4d1e.example.test', 'tidb', limit('max_execution_time', 30000), true],
    ['mariadb-srv-4d1e.example.test', 'mariadb', limit('max_statement_time', 30), false],
  ]) {
    for (const [target, secrets, notes] of [
      [myTarget({ uriEnv: 'CRM_DB_URI' }), { CRM_DB_URI: `mysql://${USER}:${PASSWORD}@${host}/crm?charset=utf8mb4` }, ['CRM_DB_URI: not used: charset']],
      [myTarget({
        host, database: 'crm', userEnv: 'CRM_DB_USER', passwordEnv: 'CRM_DB_PASSWORD',
      }), { CRM_DB_USER: USER, CRM_DB_PASSWORD: PASSWORD }, []],
    ]) {
      const opened = await mysql.open(target, contextOf(env, secrets));
      assert.deepEqual([opened.ok, opened.extras.server, opened.notes ?? []], [true, server, [...(warned ? [NOT_HELD] : []), ...notes]]);
      const { argv } = JSON.parse((await callOf(mysql, target, opened, env, secrets)).stdout);
      assert.ok(argv.includes(`--host=${host}`) && argv.includes(`--user=${USER}`), argv.join(' '));
      assert.ok(argv.some((arg) => arg.startsWith('--init-command=') && arg.includes(text)), argv.join(' '));
    }
  }
});

test('start and doctor: a target from uriEnv and one from userEnv open through the pooler and answer; the screen names no server, user or database', LIMIT, async () => {
  const w = await clients();
  const { world } = w;
  Object.assign(world.env, { KSPROXY_PSQL: w.pooler, ...uri(HOST, LOGIN), ...FROM_USER });
  const file = path.join(world.env.KSPROXY_CONFIG_DIR, 'inventory.json');
  fs.writeFileSync(file, JSON.stringify({
    ...JSON.parse(fs.readFileSync(file, 'utf8')),
    postgres: [
      { name: 'whole', uriEnv: 'SHOP_DB_URI', allow: ['select ...'] },
      { name: 'user', ...byUser(HOST), allow: ['select ...'] },
    ],
  }));
  const agentEnv = { ...world.env };
  for (const name of ['SHOP_DB_URI', ...Object.keys(FROM_USER)]) delete agentEnv[name];
  const run = launch(world, { pg: ['whole', 'user'] });
  await ready(run);
  assert.equal(w.lines().length, 4, 'each target was asked twice');
  for (const [target, login] of [['whole', 'binding=require auth=scram-sha-256'], ['user', 'binding=none auth=none']]) {
    assert.match(run.proc.stderr.text, rowRe('pg', 'UP', target, '1 rule'));
    w.reset();
    assert.deepEqual(await callTool('postgres_query', { target, query: 'select 1' }, agentEnv), { text: 'exit code: 0\n--- stdout ---\n?column?\n1', isError: false });
    assert.deepEqual(w.lines(), [`options=none ${login} host=${HOST} select 1`], target);
  }
  assert.equal(await stopWith(run), 0);
  const proc = fakeProcess();
  assert.equal(await main(['doctor', '--pg', 'whole,user'], world.env, { process: proc }), 0, proc.stdout.text);
  for (const text of [run.proc.stderr.text, run.proc.stdout.text, proc.stdout.text, proc.stderr.text]) {
    for (const part of [HOST, '6432', USER, PASSWORD]) assert.ok(!text.includes(part), `${part} in:\n${text}`);
  }
});
