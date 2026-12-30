import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { callTool } from '../src/server/tools.js';
import { ruleTextAt } from '../src/rules/rules-history.js';
import { main } from '../src/cli/cli.js';
import { FOLDER_HOLDS_PROTECTED as HOLDS } from '../src/kinds/local/folder.js';
import { MY_FIXED, PG_FIXED, TLS_TEXT } from './sql-fixed.js';
import {
  cleanupAll, fakeProcess, launch, makeWorld, ready, stopWith, trackDir, waitFor,
} from './start-helpers.js';
import { NO_LATE_OPENING, openingsOf, rowRe } from './start-rows.js';
import { tempDir } from './temp.js';

const fakePsql = fileURLToPath(new URL('./fixtures/fake-psql.js', import.meta.url));
const fakeMysql = fileURLToPath(new URL('./fixtures/fake-mysql.js', import.meta.url));
const PG_SECRET = 'pg-S3CR3T-71c3aa-unmistakable';
const MY_SECRET = 'my-S3CR3T-0d94f2-unmistakable';
const PG_VAR = 'SQL_TEST_PG_PASSWORD';
const MY_VAR = 'SQL_TEST_MY_PASSWORD';
const STAR = '"*" matches one value here (a number or a quoted string); write \\* for the SQL star';
const WIDE = 'this pattern can match more than one word: a part that can match a quote, or a space and other characters (".", "\\S", "\\W", "[\\s\\S]", "[a-z ]" or a group holding one), repeated with no upper bound ("*", "+", "{n,}"), and a "[^...]" class that does not leave out \', also match spaces and quotes, so \'.*\' can match a string and the SQL after it; write \'[^\']*\' for one quoted string';
const PSQL_FIXED = (port, database, serverMs, readOnly = true) => [
  '--no-psqlrc', '--quiet', '--no-align', '--set', 'ON_ERROR_STOP=1', '--set', 'FETCH_COUNT=1000', '--pset', 'footer=off', '--single-transaction',
  '--host', 'db.internal', '--port', String(port), '--dbname', database, '--username', 'agent_ro', '--no-password',
  ...(readOnly ? ['--command', 'SET TRANSACTION READ ONLY'] : []), '--command', `SET LOCAL statement_timeout = ${serverMs}`,
  '--command', 'SET LOCAL standard_conforming_strings = on', '--command',
];

const providers = [];
after(async () => {
  cleanupAll();
  for (const server of providers) {
    server.closeAllConnections();
    await new Promise((resolve) => { server.close(resolve); });
  }
});

async function provider() {
  const asked = [];
  const server = http.createServer((req, res) => {
    let body = '';
    req.setEncoding('utf8');
    req.on('data', (chunk) => { body += chunk; });
    req.on('end', () => {
      asked.push(JSON.parse(body));
      const content = JSON.stringify({ verdict: 'allow', certainty: 'sure', reason: 'fine' });
      res.writeHead(200, { 'content-type': 'application/json' });
      res.end(JSON.stringify({ choices: [{ message: { content } }] }));
    });
  });
  await new Promise((resolve) => { server.listen(0, '127.0.0.1', resolve); });
  providers.push(server);
  return { asked, baseUrl: `http://127.0.0.1:${server.address().port}/v1` };
}

const pgTarget = (extra) => ({
  name: 'shop', host: 'db.internal', port: 5433, database: 'shop', user: 'agent_ro', passwordEnv: PG_VAR, description: 'shop stand-in',
  allow: ['select \\* from orders where id = *', 'select * from orders', 'regex(.*)'], ...extra,
});
const myTarget = (extra) => ({
  name: 'crm', host: 'db.internal', database: 'crm', user: 'agent_ro', passwordEnv: MY_VAR, allow: ['regex(.*)'], ...extra,
});

// A world whose PATH finds the fake mysql and mariadb, whose KSPROXY_PSQL names the fake psql, and whose HOME holds
// the log of client starts.
async function sqlWorld({ postgres, mysql, reviewer }) {
  const home = fs.realpathSync(tempDir('ks-sqlh-'));
  trackDir(home);
  const bin = path.join(home, 'bin');
  fs.mkdirSync(bin);
  fs.symlinkSync(fakeMysql, path.join(bin, 'mysql'));
  fs.symlinkSync(fakeMysql, path.join(bin, 'mariadb'));
  const world = await makeWorld({
    extraEnv: {
      [PG_VAR]: PG_SECRET, [MY_VAR]: MY_SECRET, HOME: home, PATH: `${bin}:${process.env.PATH}`, KSPROXY_PSQL: fakePsql,
    },
  });
  const file = path.join(world.env.KSPROXY_CONFIG_DIR, 'inventory.json');
  const inventory = JSON.parse(fs.readFileSync(file, 'utf8'));
  Object.assign(inventory, { postgres, mysql });
  if (reviewer) inventory.reviewers = { r1: { baseUrl: reviewer.baseUrl, model: 'm' } };
  fs.writeFileSync(file, JSON.stringify(inventory));
  world.starts = () => {
    const log = path.join(home, 'sql-starts.log');
    return fs.existsSync(log) ? fs.readFileSync(log, 'utf8').trim().split('\n') : [];
  };
  world.agentEnv = { ...world.env };
  delete world.agentEnv[PG_VAR];
  delete world.agentEnv[MY_VAR];
  return world;
}

function filesUnder(dir) {
  const out = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) out.push(...filesUnder(full));
    else if (entry.isFile()) out.push(full);
  }
  return out;
}

const auditOf = (world) => fs.readFileSync(world.auditLog, 'utf8').trim().split('\n').map((line) => JSON.parse(line));
const reportOf = (reply) => JSON.parse(reply.text.split('\n--- stdout ---\n')[1]);

async function cli(args, env) {
  const proc = fakeProcess();
  const code = await main(args, env, { process: proc });
  return { code, stdout: proc.stdout.text, stderr: proc.stderr.text };
}

test('a session with postgres and mysql targets: the exact call, every fixed refusal before any start, limits, notes, no secret anywhere', async () => {
  // shop has no tls, so it is prefer; the others write verify.
  const world = await sqlWorld({
    postgres: [pgTarget(), pgTarget({
      name: 'rw', database: 'shop2', readOnly: false, tls: 'verify', allow: ['regex(.*)'],
    })],
    mysql: [myTarget({ tls: 'verify' }), myTarget({
      name: 'maria', client: 'mariadb', readOnly: false, tls: 'verify', allow: ['select ...'],
    })],
  });
  const run = launch(world, { pg: ['shop', 'rw'], mysql: ['crm', 'maria'] }, { limits: NO_LATE_OPENING });
  await ready(run);
  const err = run.proc.stderr.text;
  assert.match(err, rowRe('pg', 'WARN', 'shop', 'allow\\[1\\]: "\\*" matches one value here \\(a number or a quoted string\\); write \\\\\\* for the SQL star'));
  assert.equal(err.match(/matches one value here/g).length, 1);
  // The connection is in the audit log; the screen shows no OPENING row for these fast opens.
  assert.deepEqual(openingsOf(world.auditLog, 'shop'), ['agent_ro@db.internal:5433/shop, read-only, TLS prefer']);
  assert.deepEqual(openingsOf(world.auditLog, 'rw'), ['agent_ro@db.internal:5433/shop2, read-write, TLS verify']);
  assert.deepEqual(openingsOf(world.auditLog, 'crm'), ['agent_ro@db.internal:3306/crm, read-only, TLS verify']);
  assert.doesNotMatch(err, /OPENING/);
  assert.match(err, rowRe('pg', 'UP', 'shop', 'shop stand-in +3 rules'));
  assert.match(err, rowRe('my', 'UP', 'maria', '1 rule'));
  // Opening asked each server its version, which is the TLS check of a verify target, after --version for each mysql
  // target.
  const atOpen = world.starts().length;
  assert.equal(atOpen, 6);
  const replies = [];
  const ask = async (tool, args) => {
    const reply = await callTool(tool, args, world.agentEnv);
    replies.push(reply.text);
    return reply;
  };

  const statement = "SELECT * FROM orders WHERE id = 5;";
  const shop = await ask('postgres_query', { target: 'shop', query: statement });
  assert.equal(shop.isError, false, shop.text);
  const pgReport = reportOf(shop);
  assert.equal(pgReport.client, 'psql');
  assert.deepEqual(pgReport.argv, [...PSQL_FIXED(5433, 'shop', 59000), statement]);
  const pgKeys = ['PATH', 'HOME', 'LANG', 'LC_ALL', 'TMPDIR', 'PGPASSWORD', 'PGCONNECT_TIMEOUT', 'PGAPPNAME', 'PGOPTIONS', 'PGSSLMODE', 'PGSSLROOTCERT'];
  // macOS adds __CF_USER_TEXT_ENCODING to the environment of every process it starts, and the coverage run of node
  // adds NODE_V8_COVERAGE to every node process; neither comes from ksproxy.
  const childKeys = (env) => Object.keys(env).filter((key) => !['__CF_USER_TEXT_ENCODING', 'NODE_V8_COVERAGE'].includes(key));
  assert.ok(childKeys(pgReport.env).every((key) => pgKeys.includes(key)), Object.keys(pgReport.env).join(' '));
  assert.deepEqual([pgReport.env.PGPASSWORD, pgReport.env.PGCONNECT_TIMEOUT, pgReport.env.PGAPPNAME, pgReport.env.PGOPTIONS],
    ['[hidden]', '10', 'ksproxy', '-c default_transaction_read_only=on -c standard_conforming_strings=on']);
  assert.deepEqual([pgReport.env.PGSSLMODE, pgReport.env.PGSSLROOTCERT], ['prefer', undefined]);
  assert.ok(Object.keys(pgReport.env).every((key) => !key.startsWith('KSPROXY_') && key !== PG_VAR && key !== MY_VAR));

  const rw = reportOf(await ask('postgres_query', { target: 'rw', query: 'delete from t', timeout_seconds: 7 }));
  assert.equal(rw.env.PGOPTIONS, '-c standard_conforming_strings=on');
  assert.deepEqual([rw.env.PGSSLMODE, rw.env.PGSSLROOTCERT], ['verify-full', 'system']);
  assert.deepEqual(rw.argv, [...PSQL_FIXED(5433, 'shop2', 6000, false), 'delete from t']);

  const crm = reportOf(await ask('mysql_query', { target: 'crm', query: "select `Name` from people where note = 'a -- b'" }));
  assert.equal(crm.client, 'mysql');
  assert.deepEqual(crm.argv, [
    '--no-defaults', '--batch', '--quick', '--default-character-set=utf8mb4', '--local-infile=0', '--connect-timeout=10', '--host=db.internal',
    '--port=3306', '--database=crm', '--user=agent_ro', '--ssl-mode=VERIFY_IDENTITY',
    '--init-command=SET SESSION sql_select_limit=1000; SET SESSION TRANSACTION READ ONLY', "--execute=select `Name` from people where note = 'a -- b'",
  ]);
  assert.equal(crm.env.MYSQL_PWD, '[hidden]');
  // The reply shows the state folder as <ksproxy>: the login file is named inside the call's working folder.
  assert.match(crm.env.MYSQL_TEST_LOGIN_FILE, /^<ksproxy>\/run\/cmd-[A-Za-z0-9]+\/no-login-file\.cnf$/);
  assert.deepEqual(fs.readdirSync(path.join(world.base, 'st', 'run')), [], 'the working folder is gone');
  assert.ok(childKeys(crm.env).every((key) => ['PATH', 'HOME', 'LANG', 'LC_ALL', 'TMPDIR', 'MYSQL_PWD', 'MYSQL_TEST_LOGIN_FILE'].includes(key)));
  const maria = reportOf(await ask('mysql_query', { target: 'maria', query: 'select 1' }));
  assert.equal(maria.client, 'mariadb');
  assert.equal(maria.argv.at(-2), '--init-command=SET SESSION sql_select_limit=1000');
  assert.deepEqual(maria.argv.slice(-4, -2), ['--ssl', '--ssl-verify-server-cert']);
  assert.equal(world.starts().length, atOpen + 4);

  for (const [query, short] of PG_FIXED) {
    const reply = await ask('postgres_query', { target: 'shop', query });
    assert.equal(reply.isError, true, query);
    assert.match(reply.text, /^REFUSED \(postgres shop\): /, query);
    assert.equal((await ask('postgres_query', { target: 'rw', query })).isError, true, `${query} ${short}`);
  }
  for (const [query] of MY_FIXED) {
    assert.match((await ask('mysql_query', { target: 'crm', query })).text, /^REFUSED \(mysql crm\): /, query);
  }
  for (const [tool, target, query, text] of [
    ['postgres_query', 'shop', 'select 1; drop table t', 'only one statement is allowed: ";" can only be at the end'],
    ['postgres_query', 'shop', '\\! id', 'a backslash is refused outside a quoted string: the database client reads it as its own command'],
    ['postgres_query', 'shop', "select E'\\x41'", "an escape string (E'...') is refused; write a plain quoted string"],
    ['postgres_query', 'shop', 'delete from orders', '"delete" can change data or the schema, and this target is read-only'],
    ['mysql_query', 'crm', 'system id', '"system" is a command of the mysql client, not SQL'],
    ['mysql_query', 'crm', "select 'a\\' or 1 -- '", 'a backslash inside a quoted text is refused: mysql reads it as an escape'],
    ['postgres_query', 'shop', "select '\\''; delete from orders; -- '", 'a backslash inside a quoted text is refused: postgres reads it as an escape when standard_conforming_strings is off'],
    ['mysql_query', 'maria', 'show tables', 'not on the allowlist for this target. Allowed: select ...'],
  ]) {
    assert.equal((await ask(tool, { target, query })).text, `REFUSED (${tool.split('_')[0]} ${target}): ${text}`);
  }
  assert.equal(world.starts().length, atOpen + 4, 'no refused statement started a client');

  const started = Date.now();
  const flood = await ask('postgres_query', { target: 'shop', query: 'select flood from t', timeout_seconds: 60 });
  assert.ok(Date.now() - started < 30000, 'the client is stopped at the output limit, not at the time limit');
  assert.ok(flood.text.startsWith([
    'exit code: null',
    '[stdout cut at 256 KiB: the rest is not shown]',
    'narrow it: fewer columns, a WHERE and a LIMIT, or count(*) first',
    '--- stdout ---',
    'yyyy',
  ].join('\n')));
  assert.equal((await ask('postgres_query', { target: 'shop', query: 'select slow from t', timeout_seconds: 1 })).text, 'timed out after 1 second');
  assert.equal((await ask('mysql_query', { target: 'crm', query: 'select slow from t', timeout_seconds: 1 })).text, 'timed out after 1 second');
  assert.deepEqual(await ask('postgres_query', { target: 'shop', query: 'select * from fail' }), {
    text: 'exit code: 1\n--- stderr ---\nERROR:  relation "fail" does not exist', isError: true,
  });
  assert.equal((await ask('postgres_query', { target: 'shop', query: ['select 1'] })).text, 'invalid arguments: command must be a string');

  const notes = fs.readFileSync(path.join(world.sessionDir, 'AGENT.md'), 'utf8');
  assert.ok(notes.includes('- `postgres_query { target, query, timeout_seconds? }`'));
  assert.ok(notes.includes('### PostgreSQL target `shop` - shop stand-in'));
  assert.ok(notes.includes('### MySQL target `maria`'));
  const recorded = JSON.parse(fs.readFileSync(path.join(world.sessionDir, 'session.json'), 'utf8')).targets;
  assert.deepEqual(recorded.find((t) => t.name === 'shop'), {
    kind: 'postgres', name: 'shop', host: 'db.internal', port: 5433, database: 'shop', user: 'agent_ro', passwordEnv: PG_VAR, readOnly: true,
    tls: 'prefer', caFile: null, description: 'shop stand-in', allow: pgTarget().allow, program: fakePsql, state: 'up',
  });
  assert.equal(recorded.find((t) => t.name === 'maria').family, 'mariadb');
  await waitFor(() => /my +crm +DENIED/.test(run.proc.stdout.text), 10000, 'the live lines');
  assert.equal(await stopWith(run), 0);

  const calls = auditOf(world).filter((e) => e.event === 'call' && (e.tool === 'postgres_query' || e.tool === 'mysql_query'));
  assert.equal(calls[0].query, statement);
  assert.equal(calls[0].ruleAt, 'allow[0]');
  assert.equal(ruleTextAt(world.env, 'postgres', calls[0].target, calls[0].rulesVersion, calls[0].ruleAt), 'select \\* from orders where id = *');
  assert.deepEqual(calls.filter((e) => e.decision === 'refused' && e.tool === 'mysql_query' && e.target === 'crm').map((e) => e.short).slice(0, MY_FIXED.length), MY_FIXED.map(([, short]) => short));
  const everything = [run.proc.stdout.text, run.proc.stderr.text, ...replies, fs.readFileSync(world.auditLog, 'utf8')];
  for (const file of filesUnder(path.join(world.base, 'st'))) everything.push(fs.readFileSync(file, 'utf8'));
  for (const text of everything) {
    for (const secret of [PG_SECRET, MY_SECRET]) assert.ok(!text.includes(secret), `the secret in: ${text.slice(0, 200)}`);
  }
});

test('an unlisted statement goes to the reviewer; a fixed refusal never does; a client that is missing skips the target', async () => {
  const reviewer = await provider();
  const world = await sqlWorld({
    reviewer,
    postgres: [
      pgTarget({ allow: ['select 1'], tls: 'verify', review: { reviewer: 'r1', policy: 'reads only' } }),
      pgTarget({ name: 'unset', passwordEnv: 'SQL_TEST_NOT_SET' }),
    ],
    mysql: [myTarget({ name: 'gone', client: 'mariadb' })],
  });
  fs.rmSync(path.join(world.env.HOME, 'bin', 'mariadb'));
  const run = launch(world, { pg: ['shop', 'unset'], mysql: ['gone'] });
  await ready(run);
  assert.match(run.proc.stderr.text, rowRe('pg', 'SKIPPED', 'unset', 'shop stand-in +SQL_TEST_NOT_SET is not set'));
  assert.match(run.proc.stderr.text, rowRe('my', 'SKIPPED', 'gone', 'program "mariadb" was not found on PATH'));
  const reviewed = await callTool('postgres_query', { target: 'shop', query: 'select 2 from t' }, world.agentEnv);
  assert.equal(reviewed.isError, false, reviewed.text);
  assert.deepEqual(JSON.parse(reviewer.asked[0].messages[1].content).command, ['select', '2', 'from', 't']);
  assert.equal(reportOf(reviewed).argv.at(-1), 'select 2 from t');
  const spaced = await callTool('postgres_query', { target: 'shop', query: "select 'a b'" }, world.agentEnv);
  assert.equal(spaced.text, 'REFUSED (postgres shop): not on the allowlist for this target. Allowed: select 1. It was not sent to the reviewer: a word contains a space, a control character or a double quote.');
  const fixed = await callTool('postgres_query', { target: 'shop', query: "select pg_ls_dir('.')" }, world.agentEnv);
  assert.match(fixed.text, /^REFUSED \(postgres shop\): the function pg_ls_dir /);
  assert.equal(reviewer.asked.length, 1);
  assert.equal(world.starts().length, 2, 'the TLS check of shop at open, and the reviewed call');
  assert.equal(await stopWith(run), 0);
  assert.equal(auditOf(world).find((e) => e.tool === 'postgres_query' && e.ruleAt === 'review').query, 'select 2 from t');
});

test('ksproxy check: the warning for a bare star, the verdict, the fixed refusals and the reviewer note', async () => {
  const reviewer = await provider();
  const world = await sqlWorld({
    reviewer,
    postgres: [pgTarget(), pgTarget({ name: 'rev', allow: ['select count(*) from t', 'regex((a+)+)'], review: { reviewer: 'r1', policy: 'p' } })],
    mysql: [myTarget({ allow: ['select ...'] })],
  });
  const check = (...words) => cli(['check', ...words], world.env);
  assert.deepEqual(await check('pg', 'shop', 'select', '*', 'from', 'orders', 'where', 'id', '=', '5'), {
    code: 0, stdout: 'ALLOWED by rule: select \\* from orders where id = *\n', stderr: `WARN postgres "shop": allow[1]: ${STAR}\nWARN postgres "shop": allow[2]: ${WIDE}\n`,
  });
  assert.equal((await check('pg', 'shop', 'copy', 't', 'to', 'program', "'id'")).stdout, 'DENIED: COPY with a file or a program reads or writes files, or runs a program, on the database server\n');
  assert.equal((await check('pg', 'shop', 'delete', 'from', 't')).stdout, 'DENIED: "delete" can change data or the schema, and this target is read-only\n');
  const rev = await check('pg', 'rev', 'select', 'x');
  assert.deepEqual(rev, {
    code: 1,
    stdout: 'NOT ON THE ALLOWLIST: a running session asks reviewer "r1"\n',
    stderr: `WARN postgres "rev": allow[0]: ${STAR}\nWARN postgres "rev": allow[1]: this pattern can be very slow on some inputs\n`,
  });
  assert.deepEqual(await check('mysql', 'crm', 'system', 'id'), { code: 1, stdout: 'DENIED: "system" is a command of the mysql client, not SQL\n', stderr: '' });
  assert.equal((await check('mysql', 'crm', 'select', '1')).stdout, 'ALLOWED by rule: select ...\n');
  assert.deepEqual(world.starts(), []);
  assert.equal(reviewer.asked.length, 0);
});

const escaped = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

test('block: a blocked statement stops in a call of a session and in ksproxy check, never starts a client and never reaches the reviewer', async () => {
  const reviewer = await provider();
  const block = ['delete ...', 'regex(.*secret.*)'];
  const world = await sqlWorld({
    reviewer,
    postgres: [pgTarget({
      readOnly: false, allow: ['regex(.*)'], block, review: { reviewer: 'r1', policy: 'reads only' },
    })],
    mysql: [myTarget({ readOnly: false, allow: ['select ...', 'delete ...'], block })],
  });
  const check = (...words) => cli(['check', ...words], world.env);
  const blockedText = (n) => `refused for this target by the rule block[${n}]: ${block[n]}`;
  assert.deepEqual(await check('pg', 'shop', 'delete', 'from', 'orders'), {
    code: 1, stdout: `DENIED: ${blockedText(0)}\n`, stderr: `WARN postgres "shop": allow[0]: ${WIDE}\n`,
  });
  assert.deepEqual(await check('mysql', 'crm', 'select', 'secret', 'from', 't'), { code: 1, stdout: `DENIED: ${blockedText(1)}\n`, stderr: 'WARN mysql "crm": allow[1]: this rule never allows anything: block[0] refuses every command it matches\n' });
  assert.equal((await check('mysql', 'crm', 'select', '1')).stdout, 'ALLOWED by rule: select ...\n');

  const run = launch(world, { pg: ['shop'], mysql: ['crm'] });
  await ready(run);
  assert.match(run.proc.stderr.text, rowRe('my', 'WARN', 'crm', 'allow\\[1\\]: this rule never allows anything: block\\[0\\] refuses every command it matches'));
  const atOpen = world.starts().length;
  for (const [tool, name, query, n] of [
    ['postgres_query', 'shop', 'DELETE FROM orders', 0], ['postgres_query', 'shop', "select 'top secret'", 1],
    ['mysql_query', 'crm', 'delete from t', 0], ['mysql_query', 'crm', 'select secret from t', 1],
  ]) {
    const reply = await callTool(tool, { target: name, query }, world.agentEnv);
    assert.deepEqual(reply, { text: `REFUSED (${tool.split('_')[0]} ${name}): ${blockedText(n)}`, isError: true }, query);
  }
  assert.equal(world.starts().length, atOpen, 'no blocked statement started a client');
  assert.equal(reviewer.asked.length, 0);
  // A statement that no block rule matches runs as before.
  assert.equal((await callTool('postgres_query', { target: 'shop', query: 'select 1' }, world.agentEnv)).isError, false);
  const listed = JSON.parse((await callTool('list_targets', {}, world.agentEnv)).text);
  assert.deepEqual(JSON.stringify(listed).includes('"block":["delete ...","regex(.*secret.*)"]'), true);
  const notes = fs.readFileSync(path.join(world.sessionDir, 'AGENT.md'), 'utf8');
  assert.equal(notes.match(/- Block rules: delete \.\.\.; regex\(\.\*secret\.\*\) \(a statement that matches one is refused whatever is allowed, and is never sent to a reviewer\)/g).length, 2);
  assert.equal(await stopWith(run), 0);
  const refused = auditOf(world).filter((e) => e.event === 'call' && e.decision === 'refused');
  assert.deepEqual(refused.map((e) => e.short), ['blocked', 'blocked', 'blocked', 'blocked']);
});

test('a TLS check that fails skips the target at start and fails it in doctor, with the reason and the way out; local targets cannot reach caFile', async () => {
  const caDir = fs.realpathSync(tempDir('ks-sqlca-'));
  const ca = path.join(caDir, 'db-ca.pem');
  fs.writeFileSync(ca, 'a made-up CA\n');
  const gone = path.join(caDir, 'gone.pem');
  const bad = 'bad-cert.example.com';
  const world = await sqlWorld({
    postgres: [
      pgTarget({ name: 'good', caFile: ca }),
      pgTarget({ name: 'badcert', host: bad, tls: 'verify' }),
      pgTarget({ name: 'notls', host: 'no-tls.example.com', tls: 'require' }),
      pgTarget({ name: 'oldpq', host: 'old-libpq.example.com', tls: 'verify' }),
      pgTarget({ name: 'noca', caFile: gone }),
      pgTarget({ name: 'loose', host: bad }),
    ],
    mysql: [
      myTarget({ name: 'mariareq', client: 'mariadb', tls: 'require' }),
      myTarget({ name: 'mybad', host: bad, caFile: ca }),
      myTarget({ name: 'here', host: 'localhost' }),
      myTarget({ name: 'myloose', host: bad }),
    ],
  });
  const failures = [
    ['pg', 'badcert', TLS_TEXT.CERT, TLS_TEXT.SYSTEM_WAY],
    ['pg', 'notls', TLS_TEXT.NO_TLS, TLS_TEXT.NONE_WAY('require')],
    ['pg', 'oldpq', TLS_TEXT.OLD_PSQL, TLS_TEXT.OLD_WAY],
    ['pg', 'noca', `"caFile" is not a file that can be read: "${gone}"`, null],
    ['my', 'mariareq', TLS_TEXT.MARIADB_REQUIRE, TLS_TEXT.MARIADB_WAY],
    ['my', 'mybad', TLS_TEXT.CERT, TLS_TEXT.CA_WAY],
  ];
  // The way out is said on a line of its own, before the SKIPPED or FAIL line, and is never cut.
  // At start these are rows of the table (a said row for the way out); in doctor they are lines as before.
  const shows = (text, status) => {
    for (const [label, name, reason, wayOut] of failures) {
      if (status === 'SKIPPED') {
        assert.match(text, rowRe(label, status, name, `(?:.*  )?${escaped(reason)}`), `${name}:\n${text}`);
        if (wayOut !== null) assert.match(text, rowRe(label, '', name, escaped(wayOut)), `${name}:\n${text}`);
        continue;
      }
      assert.match(text, new RegExp(`${label} +${name} +${status} +${escaped(reason)}\\n`), `${name}:\n${text}`);
      if (wayOut !== null) assert.match(text, new RegExp(`${label} +${name} +${escaped(wayOut)}\\n`), `${name}:\n${text}`);
    }
  };

  const run = launch(world, { pg: ['good', 'badcert', 'notls', 'oldpq', 'noca', 'loose'], mysql: ['mariareq', 'mybad', 'here', 'myloose'] });
  await ready(run);
  const err = run.proc.stderr.text;
  assert.deepEqual(openingsOf(world.auditLog, 'good'), ['agent_ro@db.internal:5433/shop, read-only, TLS verify with caFile']);
  assert.match(err, rowRe('pg', 'UP', 'good', 'shop stand-in +3 rules'));
  assert.deepEqual(openingsOf(world.auditLog, 'here'), ['agent_ro@localhost:3306/crm, read-only, TLS prefer']);
  assert.match(err, rowRe('my', 'UP', 'here', '1 rule'));
  // A remote host without tls and without caFile is prefer: no TLS check at open, so the certificate that verify
  // refuses on badcert does not stop it.
  assert.deepEqual(openingsOf(world.auditLog, 'loose'), [`agent_ro@${bad}:5433/shop, read-only, TLS prefer`]);
  assert.match(err, rowRe('pg', 'UP', 'loose', 'shop stand-in +3 rules'));
  assert.deepEqual(openingsOf(world.auditLog, 'myloose'), [`agent_ro@${bad}:3306/crm, read-only, TLS prefer`]);
  assert.match(err, rowRe('my', 'UP', 'myloose', '1 rule'));
  shows(err, 'SKIPPED');
  const good = reportOf(await callTool('postgres_query', { target: 'good', query: 'select 1' }, world.agentEnv));
  assert.deepEqual([good.env.PGSSLMODE, good.env.PGSSLROOTCERT], ['verify-full', ca]);
  const here = reportOf(await callTool('mysql_query', { target: 'here', query: 'select 1' }, world.agentEnv));
  assert.ok(!here.argv.some((arg) => arg.startsWith('--ssl')), 'prefer gives no TLS option, as before');
  const loose = reportOf(await callTool('postgres_query', { target: 'loose', query: 'select 1' }, world.agentEnv));
  assert.deepEqual([loose.env.PGSSLMODE, loose.env.PGSSLROOTCERT], ['prefer', undefined]);
  const myloose = reportOf(await callTool('mysql_query', { target: 'myloose', query: 'select 1' }, world.agentEnv));
  assert.ok(!myloose.argv.some((arg) => arg.startsWith('--ssl')), 'prefer gives no TLS option on a remote host too');
  const skipped = await callTool('postgres_query', { target: 'badcert', query: 'select 1' }, world.agentEnv);
  assert.equal(skipped.isError, true);
  assert.equal(await stopWith(run), 0);

  const doctor = await cli(['doctor', '--pg', 'good,badcert,notls,oldpq,noca,loose', '--mysql', 'mariareq,mybad,here,myloose'], world.env);
  assert.equal(doctor.code, 1, doctor.stdout);
  shows(doctor.stdout, 'FAIL');
  assert.match(doctor.stdout, /pg +good +OK +select 1 answered\n/);
  assert.match(doctor.stdout, /my +here +OK +select 1 answered\n/);
  assert.match(doctor.stdout, /pg +loose +OK +select 1 answered\n/);
  assert.match(doctor.stdout, /my +myloose +OK +select 1 answered\n/);
  assert.match(doctor.stdout, /\n4 of 10 targets OK\n$/);
  for (const text of [err, doctor.stdout]) {
    for (const secret of [PG_SECRET, MY_SECRET]) assert.ok(!text.includes(secret));
  }

  // The CA file is out of reach of local targets, as a kubeconfig is, so that no agent can replace it.
  const file = path.join(world.env.KSPROXY_CONFIG_DIR, 'inventory.json');
  const raw = JSON.parse(fs.readFileSync(file, 'utf8'));
  raw.local = [{ name: 'beside', cwd: caDir, description: 'the folder with the CA file', allow: ['ls ...'] }];
  fs.writeFileSync(file, JSON.stringify(raw));
  assert.deepEqual(await cli(['check', 'local', 'beside', 'ls'], world.env), {
    code: 1, stdout: `DENIED: ${HOLDS}\n`, stderr: '',
  });
});

test('a server that takes read-only and writes all the same: start and doctor warn the owner, the agent never sees it', async () => {
  const NOT_HELD = 'this server does not hold read-only; use an account that can only read';
  const world = await sqlWorld({
    postgres: [pgTarget({ name: 'crate', host: 'cratedb.internal' }), pgTarget({ name: 'plain', host: 'postgres.internal' }),
      pgTarget({ name: 'quest', host: 'questdb.internal', readOnly: false })],
    mysql: [myTarget({ name: 'ti', host: 'tidb.internal' }), myTarget({ name: 'maria', host: 'mariadb-srv.internal' })],
  });
  const run = launch(world, { pg: ['crate', 'plain', 'quest'], mysql: ['ti', 'maria'] });
  await ready(run);
  const err = run.proc.stderr.text;
  assert.match(err, rowRe('pg', 'WARN', 'crate', escaped(NOT_HELD)));
  assert.match(err, rowRe('my', 'WARN', 'ti', escaped(NOT_HELD)));
  assert.equal(err.match(/does not hold read-only/g).length, 2, 'only the read-only targets on such a server');
  for (const line of err.split('\n').filter((text) => text.includes(NOT_HELD))) assert.ok(!/internal|agent_ro|5433|3306/.test(line), line);
  const listed = (await callTool('list_targets', {}, world.agentEnv)).text;
  const notes = fs.readFileSync(path.join(world.sessionDir, 'AGENT.md'), 'utf8');
  const answer = (await callTool('mysql_query', { target: 'ti', query: 'select 1' }, world.agentEnv)).text;
  for (const text of [listed, notes]) assert.ok(!/hold read-only|cratedb|tidb/i.test(text), text);
  // The stand-in echoes its arguments, so the answer holds the host; it holds no warning.
  assert.ok(answer.startsWith('exit code: 0') && !answer.includes('hold read-only'), answer);
  // The server gets the time limit of the call by the name that its version takes.
  assert.equal(reportOf(await callTool('mysql_query', { target: 'ti', query: 'select 1', timeout_seconds: 30 }, world.agentEnv)).argv.at(-2),
    '--init-command=SET SESSION sql_select_limit=1000; SET SESSION max_execution_time=CAST(IF(@@max_execution_time=0,30000,LEAST(@@max_execution_time,30000)) AS UNSIGNED); SET SESSION TRANSACTION READ ONLY');
  assert.equal(reportOf(await callTool('mysql_query', { target: 'maria', query: 'select 1' }, world.agentEnv)).argv.at(-2),
    '--init-command=SET SESSION sql_select_limit=1000; SET SESSION max_statement_time=IF(@@max_statement_time=0,60,LEAST(@@max_statement_time,60)); SET SESSION TRANSACTION READ ONLY');
  assert.equal(await stopWith(run), 0);

  const doctor = await cli(['doctor', '--pg', 'crate,plain,quest', '--mysql', 'ti,maria'], world.env);
  assert.equal(doctor.code, 0, doctor.stdout);
  assert.match(doctor.stdout, new RegExp(`pg +crate +WARN +${escaped(NOT_HELD)}\\n`));
  assert.match(doctor.stdout, new RegExp(`my +ti +WARN +${escaped(NOT_HELD)}\\n`));
  assert.equal(doctor.stdout.match(/does not hold read-only/g).length, 2);
});
