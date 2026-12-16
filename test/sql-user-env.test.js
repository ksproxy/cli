import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import postgres, { psqlInvocation } from '../src/kinds/postgres/index.js';
import mysql, { mysqlInvocation } from '../src/kinds/mysql/index.js';
import { NO_CONNECTION, connectionOf } from '../src/kinds/engines/sql-connection.js';
import { KINDS } from '../src/kinds/index.js';
import { InventoryError, validateInventory } from '../src/inventory.js';
import { readSecrets } from '../src/start.js';
import { callTool } from '../src/tools.js';
import { main } from '../src/cli.js';
import { vaultAccess } from '../src/vault-access.js';
import { makeTerminal } from '../src/terminal.js';
import { checkKind } from './kind-contract.js';
import { TLS_TEXT } from './sql-fixed.js';
import {
  cleanupAll, fakeProcess, launch, makeWorld, ready, stopWith, trackDir,
} from './start-helpers.js';
import { NO_LATE_OPENING, openingsOf, rowRe } from './start-rows.js';
import { tempDir } from './temp.js';

const STAND_IN = fileURLToPath(new URL('./fixtures/mcp-server.js', import.meta.url));

// userEnv on postgres and mysql: the user name of a target from a variable, which a command or the store can fill.

const fakePsql = fileURLToPath(new URL('./fixtures/fake-psql.js', import.meta.url));
const fakeMysql = fileURLToPath(new URL('./fixtures/fake-mysql.js', import.meta.url));
const fakeSecretCmd = fileURLToPath(new URL('./fixtures/fake-secret-cmd.js', import.meta.url));
const fakeSecurity = fileURLToPath(new URL('./fixtures/fake-security.js', import.meta.url));
const fakeSecretTool = fileURLToPath(new URL('./fixtures/fake-secret-tool.js', import.meta.url));
const SECURITY_KEY = ['KSPROXY', 'SECURITY'].join('_');
const SECRET_TOOL_KEY = ['KSPROXY', 'SECRET', 'TOOL'].join('_');
const BUS = 'unix:path=/run/user/1000/bus';
const FAST = { N: 1024, r: 8, p: 1 };
const NAME_TEXT = 'must be 1 to 63 letters, digits, "_", "-" and ".", not starting with "-"';

after(() => cleanupAll());

// An entry without the fields that extra sets to undefined, as an inventory file writes it.
const written = (entry) => Object.fromEntries(Object.entries(entry).filter(([, value]) => value !== undefined));
const pgEntry = (extra = {}) => written({
  name: 'shop', host: 'db.internal', port: 5432, database: 'shop', userEnv: 'SHOP_DB_USER', passwordEnv: 'SHOP_DB_PASSWORD', allow: ['select ...'], ...extra,
});
const myEntry = (extra = {}) => written({
  name: 'crm', host: 'crm-db.internal', database: 'crm', userEnv: 'CRM_DB_USER', passwordEnv: 'CRM_DB_PASSWORD', allow: ['select ...'], ...extra,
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

test('validate: userEnv in place of user, never both; one of them is needed; the same variable twice is refused', () => {
  assert.deepEqual(onePg({ description: 'd' }), {
    kind: 'postgres', name: 'shop', host: 'db.internal', port: 5432, database: 'shop', user: null, userEnv: 'SHOP_DB_USER', passwordEnv: 'SHOP_DB_PASSWORD', readOnly: true, tls: 'prefer', caFile: null, description: 'd', allow: ['select ...'], block: [],
  });
  assert.deepEqual(oneMy({}), {
    kind: 'mysql', name: 'crm', host: 'crm-db.internal', port: 3306, database: 'crm', user: null, userEnv: 'CRM_DB_USER', passwordEnv: 'CRM_DB_PASSWORD', readOnly: true, tls: 'prefer', caFile: null, client: 'mysql', description: '', allow: ['select ...'], block: [],
  });
  for (const [one, label] of [[onePg, 'postgres "shop"'], [oneMy, 'mysql "crm"']]) {
    fails(one, { user: 'agent_ro' }, `${label}: give user or userEnv, not both`);
    // Neither: the text of today, of the written field.
    fails(one, { userEnv: undefined }, `${label}: user: ${NAME_TEXT}`);
    for (const value of ['', 'lower', 'KSPROXY_USER', 5, null]) {
      fails(one, { userEnv: value }, `${label}: userEnv: must be the name of an environment variable (capitals, digits and "_") that does not start with KSPROXY_`);
    }
    fails(one, { userEnv: 'HOME' }, `${label}: userEnv: HOME is a variable the session needs; name a variable that must hold only the user name`);
    const same = one({}).passwordEnv;
    fails(one, { userEnv: same }, `${label}: userEnv: names the same variable as passwordEnv; the user name and the password each need a variable of their own`);
    // A userEnv named like a password: PASS, PASSWORD, PWD, SECRET or TOKEN is one of the parts of its name between "_".
    for (const name of ['SHOP_DB_PASSWORD_2', 'PASSWORD', 'DB_PASS', 'PWD_7F3A', 'X_SECRET_USER', 'API_TOKEN', 'DB__PASS']) {
      fails(one, { userEnv: name }, `${label}: userEnv: ${name} is named like a password; a password belongs in passwordEnv, and userEnv names the variable of the user name`);
    }
    // A part that only holds such a word is fine.
    for (const name of ['PASSPORT_USER', 'SECRETARY_USER', 'TOKENS_USER', 'USERPASS', 'DB_PWDX_USER']) assert.equal(one({ userEnv: name }).userEnv, name);
    // The other checks of the entry still run, as for a written user.
    fails(one, { shell: 1 }, `${label}: unknown key "shell"`);
    fails(one, { database: '-x' }, `${label}: database: ${NAME_TEXT}`);
  }
});

test('ksproxy check reports a mistake of userEnv', async () => {
  const configDir = tempDir('ks-userenv-check-');
  trackDir(configDir);
  fs.writeFileSync(path.join(configDir, 'inventory.json'), JSON.stringify({ postgres: [pgEntry({ user: 'agent_ro' })] }));
  const proc = fakeProcess();
  const code = await main(['check', 'pg', 'shop', 'select', '1'], { ...process.env, KSPROXY_CONFIG_DIR: configDir, KSPROXY_STATE_DIR: path.join(configDir, 'st') }, { process: proc });
  assert.notEqual(code, 0);
  assert.match(proc.stderr.text, /postgres "shop": give user or userEnv, not both/);
});

test('the kinds still meet the contract with a userEnv entry; secrets, users and shownSecrets name userEnv', () => {
  checkKind(postgres, KINDS, [pgEntry({ description: 'shop db' })]);
  checkKind(mysql, KINDS, [myEntry({ description: 'crm db' })]);
  assert.deepEqual(postgres.secrets(onePg()), { env: ['SHOP_DB_USER', 'SHOP_DB_PASSWORD'], files: [], users: ['SHOP_DB_USER'] });
  assert.deepEqual(mysql.secrets(oneMy()), { env: ['CRM_DB_USER', 'CRM_DB_PASSWORD'], files: [], users: ['CRM_DB_USER'] });
  assert.deepEqual(postgres.shownSecrets(onePg()), ['SHOP_DB_USER']);
  assert.deepEqual(mysql.shownSecrets(oneMy()), ['CRM_DB_USER']);
  // An entry of today: the same secrets as before, and nothing shown.
  const today = onePg({ userEnv: undefined, user: 'agent_ro' });
  assert.deepEqual(postgres.secrets(today), { env: ['SHOP_DB_PASSWORD'], files: [] });
  assert.deepEqual(postgres.shownSecrets(today), []);
  // Only the two SQL kinds have shownSecrets.
  assert.deepEqual(KINDS.filter((kind) => kind.shownSecrets !== undefined).map((kind) => kind.key), ['postgres', 'mysql']);
});

test('a short user name from a variable gets no warning of a short secret', async () => {
  const lookup = (values) => async (name) => ({ value: values[name] });
  const got = await readSecrets(postgres, onePg(), lookup({ SHOP_DB_USER: 'ro', SHOP_DB_PASSWORD: 'a-long-made-up-password' }));
  assert.deepEqual(got, { secrets: { SHOP_DB_USER: 'ro', SHOP_DB_PASSWORD: 'a-long-made-up-password' }, short: [], shortForms: [], from: { SHOP_DB_USER: undefined, SHOP_DB_PASSWORD: undefined }, missing: {} });
});

test('a short user and an equal short password: only the password is named as short', async () => {
  const lookup = (values) => async (name) => ({ value: values[name] });
  const got = await readSecrets(postgres, onePg(), lookup({ SHOP_DB_USER: 'ro', SHOP_DB_PASSWORD: 'ro' }));
  assert.deepEqual(got, { secrets: { SHOP_DB_USER: 'ro', SHOP_DB_PASSWORD: 'ro' }, short: ['SHOP_DB_PASSWORD'], shortForms: [], from: { SHOP_DB_USER: undefined, SHOP_DB_PASSWORD: undefined }, missing: {} });
});

test('the opening line names the variable, never its value', () => {
  assert.equal(mysql.openingMessage(oneMy()), 'user from CRM_DB_USER at crm-db.internal:3306/crm, read-only, TLS prefer');
  assert.equal(postgres.openingMessage(onePg({ readOnly: false, tls: 'verify' })), 'user from SHOP_DB_USER at db.internal:5432/shop, read-write, TLS verify');
});

test('connectionOf: the user from its variable, checked as a written user; the text never holds the value', () => {
  const secrets = { SHOP_DB_USER: 'agent.ro_1', SHOP_DB_PASSWORD: 'pw-made-up-0000' };
  const target = onePg();
  const made = connectionOf(target, secrets);
  assert.deepEqual(made, { target: { ...target, user: 'agent.ro_1' }, password: 'pw-made-up-0000' });
  assert.equal(target.user, null, 'the target itself is not changed');
  for (const value of ['a b', '-x', '--host=evil', 'a;b', 'u'.repeat(64), 'é', 'x\ny', '']) {
    const refused = connectionOf(target, { ...secrets, SHOP_DB_USER: value });
    assert.deepEqual(refused, { error: `SHOP_DB_USER: user: ${NAME_TEXT}` }, value);
  }
  // A target of today is the same object, with its password.
  const today = onePg({ userEnv: undefined, user: 'agent_ro' });
  assert.equal(connectionOf(today, secrets).target, today);
  assert.equal(connectionOf(today, secrets).password, 'pw-made-up-0000');
});

test('an entry of today gives the client the same arguments, byte for byte', () => {
  const pg = validateInventory({ postgres: [pgEntry({ userEnv: undefined, user: 'agent_ro' })] }).postgres[0];
  const my = validateInventory({ mysql: [myEntry({ userEnv: undefined, user: 'agent_ro' })] }).mysql[0];
  const fromVariable = (one, value) => connectionOf(one(), { SHOP_DB_USER: value, CRM_DB_USER: value }).target;
  // The filled target of a userEnv entry gives what a written user gives.
  const options = { password: 'pw', timeoutMs: 30000 };
  assert.equal(JSON.stringify(psqlInvocation(fromVariable(onePg, 'agent_ro'), 's', options)), JSON.stringify(psqlInvocation(pg, 's', options)));
  assert.equal(JSON.stringify(mysqlInvocation(fromVariable(oneMy, 'agent_ro'), 's', options)), JSON.stringify(mysqlInvocation(my, 's', options)));
});

// A world for open, perform and doctor: the stand-in clients on PATH, a home for their log, and what open says.
function kindWorld() {
  const base = fs.realpathSync(tempDir('ks-userenv-'));
  trackDir(base);
  const bin = path.join(base, 'bin');
  fs.mkdirSync(bin);
  fs.symlinkSync(fakeMysql, path.join(bin, 'mysql'));
  const env = {
    PATH: `${bin}:${process.env.PATH}`, HOME: base, KSPROXY_PSQL: fakePsql, KSPROXY_STATE_DIR: path.join(base, 'st'), KSPROXY_CONFIG_DIR: path.join(base, 'cfg'),
  };
  const said = [];
  return {
    env,
    said,
    starts: () => {
      const log = path.join(base, 'sql-starts.log');
      return fs.existsSync(log) ? fs.readFileSync(log, 'utf8').trim().split('\n').length : 0;
    },
    ctx: (secrets) => ({
      env, secrets, signal: new AbortController().signal, say: (text) => said.push(text), timeoutMs: 10000,
    }),
  };
}

const SECRETS = {
  SHOP_DB_USER: 'agent_from_var', SHOP_DB_PASSWORD: 'pw-pg-made-up-0000', CRM_DB_USER: 'agent_from_var', CRM_DB_PASSWORD: 'pw-my-made-up-0000',
};

test('open: a user that fails its check skips the target before anything runs, and the text holds no value', async () => {
  const w = kindWorld();
  for (const [kind, one, name] of [[postgres, onePg, 'SHOP_DB_USER'], [mysql, oneMy, 'CRM_DB_USER']]) {
    for (const value of ['a b', '-x']) {
      const opened = await kind.open(one({ tls: 'verify' }), w.ctx({ ...SECRETS, [name]: value }));
      assert.deepEqual(opened, { ok: false, error: `${name}: user: ${NAME_TEXT}` });
      assert.ok(!opened.error.includes(value));
    }
  }
  assert.equal(w.starts(), 0, 'no client ran');
  assert.deepEqual(w.said, []);
  // A good user opens, and the check at open runs with it.
  assert.deepEqual(await postgres.open(onePg({ tls: 'verify' }), w.ctx(SECRETS)), { ok: true, extras: { program: fakePsql } });
  assert.equal(w.starts(), 1);
});

test('perform and doctor give the client the user from its variable; perform throws a fixed error when it cannot', async () => {
  const w = kindWorld();
  const signal = new AbortController().signal;
  const call = (kind, target, secrets) => kind.perform(target, {}, {
    env: w.env, secrets, timeoutMs: 10000, maxBytes: 65536, signal, input: 'select 1',
  });
  const pgRecord = postgres.record({ target: onePg(), program: fakePsql }, { reviewed: false });
  assert.deepEqual([pgRecord.user, pgRecord.userEnv], [null, 'SHOP_DB_USER'], 'the record keeps the variable, never the value');
  const pg = JSON.parse((await call(postgres, pgRecord, SECRETS)).stdout);
  assert.deepEqual(pg.argv.slice(pg.argv.indexOf('--username'), pg.argv.indexOf('--username') + 2), ['--username', 'agent_from_var']);
  const myOpened = await mysql.open(oneMy(), w.ctx(SECRETS));
  const myRecord = mysql.record({ target: oneMy(), ...myOpened.extras }, { reviewed: false });
  const my = JSON.parse((await call(mysql, myRecord, SECRETS)).stdout);
  assert.ok(my.argv.includes('--user=agent_from_var'));
  assert.throws(() => call(postgres, pgRecord, { ...SECRETS, SHOP_DB_USER: '-x' }), (err) => err.message === NO_CONNECTION && !err.message.includes('-x'));

  const doctored = await postgres.doctor({ kind: 'postgres', target: onePg(), program: fakePsql }, w.ctx(SECRETS));
  assert.deepEqual(doctored, { ok: true, detail: 'select 1 answered' });
  assert.deepEqual(await postgres.doctor({ kind: 'postgres', target: onePg(), program: fakePsql }, w.ctx({ ...SECRETS, SHOP_DB_USER: 'a b' })), {
    ok: false, detail: `SHOP_DB_USER: user: ${NAME_TEXT}`,
  });
  // The trial of a tunnelled target: start puts the tunnel on the entry as a property that is not enumerable, and the
  // doctor check still sees it, so the MariaDB client gets the way out of a tunnel.
  const trial = Object.defineProperty({ kind: 'mysql', target: oneMy({ client: 'mariadb', tls: 'require' }) }, 'tunnel', {
    value: { host: '127.0.0.1', port: 40001 }, enumerable: false,
  });
  fs.symlinkSync(fakeMysql, path.join(w.env.PATH.split(':')[0], 'mariadb'));
  assert.deepEqual(await mysql.doctor(trial, w.ctx(SECRETS)), { ok: false, detail: TLS_TEXT.MARIADB_REQUIRE, wayOut: TLS_TEXT.MARIADB_TUNNEL_WAY });
});

// ---------- through start: a variable, a command, the store ----------

// The report of the stand-in client in an answer; an answer without one (a target that was skipped, a refusal) fails
// with the text of the answer.
function reportOf(reply) {
  const out = reply.text.split('\n--- stdout ---\n')[1];
  assert.ok(out !== undefined, `no report of the client in: ${reply.text.slice(0, 300)}`);
  return JSON.parse(out);
}

async function sqlWorld(inventory, extraEnv = {}) {
  const home = fs.realpathSync(tempDir('ks-userenv-h-'));
  trackDir(home);
  const bin = path.join(home, 'bin');
  fs.mkdirSync(bin);
  fs.symlinkSync(fakeMysql, path.join(bin, 'mysql'));
  const world = await makeWorld({
    extraEnv: {
      HOME: home, PATH: `${bin}:${process.env.PATH}`, KSPROXY_PSQL: fakePsql, NO_COLOR: '1', ...extraEnv,
    },
  });
  const file = path.join(world.env.KSPROXY_CONFIG_DIR, 'inventory.json');
  fs.writeFileSync(file, JSON.stringify({ ...JSON.parse(fs.readFileSync(file, 'utf8')), ...inventory }));
  world.agentEnv = { ...world.env };
  for (const name of Object.keys(extraEnv)) delete world.agentEnv[name];
  return world;
}

function filesUnder(dir) {
  if (!fs.existsSync(dir)) return [];
  return fs.readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) return filesUnder(full);
    return entry.isFile() ? [full] : [];
  });
}

// Every text of the session that is not an answer to the agent: the screen, the audit log and the state files.
const ownTexts = (world, run) => [run.proc.stdout.text, run.proc.stderr.text, ...filesUnder(path.join(world.base, 'st')).map((file) => fs.readFileSync(file, 'utf8'))];

const pgTarget = (extra) => ({
  name: 'orders', host: 'db.internal', port: 5433, database: 'shop', userEnv: 'SHOP_DB_USER', passwordEnv: 'SHOP_DB_PASSWORD', allow: ['regex(.*)'], ...extra,
});

test('start: the user from a variable reaches the client and the agent, never the records; the variable is not passed on', async () => {
  const user = 'agent-from-variable';
  const password = 'pw-S3CR3T-51ab09-unmistakable';
  const world = await sqlWorld({
    postgres: [pgTarget()],
    mysql: [{
      name: 'crm', host: 'db.internal', database: 'crm', userEnv: 'CRM_DB_USER', passwordEnv: 'CRM_DB_PASSWORD', allow: ['regex(.*)'],
    }],
  }, {
    SHOP_DB_USER: user, SHOP_DB_PASSWORD: password, CRM_DB_USER: user, CRM_DB_PASSWORD: password,
  });
  const run = launch(world, { pg: ['orders'], mysql: ['crm'] }, { limits: NO_LATE_OPENING });
  await ready(run);
  // The connection is in the audit log, with the name of the variable; the screen shows none.
  assert.deepEqual(openingsOf(world.auditLog, 'orders'), ['user from SHOP_DB_USER at db.internal:5433/shop, read-only, TLS prefer']);
  assert.deepEqual(openingsOf(world.auditLog, 'crm'), ['user from CRM_DB_USER at db.internal:3306/crm, read-only, TLS prefer']);
  assert.match(run.proc.stderr.text, rowRe('pg', 'UP', 'orders', '1 rule'));
  assert.match(run.proc.stderr.text, rowRe('my', 'UP', 'crm', '1 rule'));
  assert.ok(!run.proc.stderr.text.includes('db.internal'), run.proc.stderr.text);
  const pg = await callTool('postgres_query', { target: 'orders', query: 'select 1' }, world.agentEnv);
  assert.equal(pg.isError, false, pg.text);
  const report = reportOf(pg);
  assert.deepEqual(report.argv.slice(report.argv.indexOf('--username'), report.argv.indexOf('--username') + 2), ['--username', user]);
  assert.equal(report.env.PGPASSWORD, '[hidden]');
  assert.ok(!('SHOP_DB_USER' in report.env) && !('CRM_DB_USER' in report.env), 'the variable of the user is not passed on');
  const my = reportOf(await callTool('mysql_query', { target: 'crm', query: 'select 1' }, world.agentEnv));
  assert.ok(my.argv.includes(`--user=${user}`));
  const recorded = JSON.parse(fs.readFileSync(path.join(world.sessionDir, 'session.json'), 'utf8')).targets.find((t) => t.name === 'orders');
  assert.deepEqual([recorded.user, recorded.userEnv], [null, 'SHOP_DB_USER']);
  assert.equal(await stopWith(run), 0);
  for (const text of ownTexts(world, run)) {
    assert.ok(!text.includes(user), `the user in: ${text.slice(0, 200)}`);
    assert.ok(!text.includes(password), `the password in: ${text.slice(0, 200)}`);
  }
  assert.ok(!pg.text.includes(password));
});

test('start: a user name that is part of other words stays visible; a password equal to the user stays hidden', async () => {
  const world = await sqlWorld({
    postgres: [pgTarget({ database: 'shop_orders' }), pgTarget({ name: 'same', userEnv: 'SAME_USER', passwordEnv: 'SAME_PASSWORD' })],
  }, { SHOP_DB_USER: 'shop', SHOP_DB_PASSWORD: 'pw-S3CR3T-71c3aa-unmistakable', SAME_USER: 'same-made-up-value', SAME_PASSWORD: 'same-made-up-value' });
  const run = launch(world, { pg: ['orders', 'same'] });
  await ready(run);
  const shown = await callTool('postgres_query', { target: 'orders', query: 'select 1' }, world.agentEnv);
  assert.ok(!shown.text.includes('[hidden]_orders'), shown.text.slice(0, 300));
  const report = reportOf(shown);
  assert.deepEqual(report.argv.slice(report.argv.indexOf('--dbname'), report.argv.indexOf('--dbname') + 4), ['--dbname', 'shop_orders', '--username', 'shop']);
  assert.equal(report.env.PGPASSWORD, '[hidden]');
  const same = await callTool('postgres_query', { target: 'same', query: 'select 1' }, world.agentEnv);
  assert.ok(!same.text.includes('same-made-up-value'), same.text.slice(0, 300));
  const sameReport = reportOf(same);
  assert.deepEqual(sameReport.argv.slice(sameReport.argv.indexOf('--username'), sameReport.argv.indexOf('--username') + 2), ['--username', '[hidden]']);
  assert.equal(await stopWith(run), 0);
});

test('start: a user from a command and a user from the store', async () => {
  const command = { command: [process.execPath, fakeSecretCmd] };
  const world = await sqlWorld({
    postgres: [pgTarget({ name: 'cmd', userEnv: 'CMD_DB_USER' }), pgTarget({ name: 'kept', userEnv: 'KEPT_DB_USER' })],
    secrets: { CMD_DB_USER: command },
  }, {
    SHOP_DB_PASSWORD: 'pw-S3CR3T-0d94f2-unmistakable',
    FAKE_SECRET_OUT: Buffer.from('agent-from-command\n').toString('base64'),
  });
  Object.assign(world.env, {
    [SECURITY_KEY]: fakeSecurity,
    [SECRET_TOOL_KEY]: fakeSecretTool,
    FAKE_KEYCHAIN_FILE: path.join(world.base, 'items.json'),
    FAKE_KEYCHAIN_LOG: path.join(world.base, 'keychain.log'),
    DBUS_SESSION_BUS_ADDRESS: BUS,
  });
  const terminal = {
    canAsk: true, exclusive: (fn) => fn(), ask: async () => ({ value: 'a-made-up-passphrase' }), note() {},
  };
  const vault = vaultAccess({
    env: world.env, terminal, platform: 'linux', scrypt: FAST,
  });
  assert.deepEqual(await vault.write('secret', 'KEPT_DB_USER', 'agent-from-store'), { ok: true });
  // The start reads the store of the test: a store of its own for Linux (else it would look for the key in the
  // keychain of the machine's platform), a second object, so the read from the store is really tested.
  const proc = fakeProcess();
  const startTerminal = makeTerminal({ input: proc.stdin, output: proc.stderr, signals: proc });
  const startVault = vaultAccess({
    env: world.env, terminal: startTerminal, platform: 'linux', scrypt: FAST,
  });
  const run = launch(world, { pg: ['cmd', 'kept'] }, { process: proc, terminal: startTerminal, vault: startVault });
  await ready(run);
  for (const target of ['cmd', 'kept']) assert.match(run.proc.stderr.text, rowRe('pg', 'UP', target, '1 rule'), run.proc.stderr.text);
  for (const [target, user] of [['cmd', 'agent-from-command'], ['kept', 'agent-from-store']]) {
    const report = reportOf(await callTool('postgres_query', { target, query: 'select 1' }, world.agentEnv));
    assert.deepEqual(report.argv.slice(report.argv.indexOf('--username'), report.argv.indexOf('--username') + 2), ['--username', user], target);
  }
  assert.equal(await stopWith(run), 0);
  for (const text of ownTexts(world, run)) {
    assert.ok(!text.includes('agent-from-command') && !text.includes('agent-from-store'), text.slice(0, 200));
  }
});

test('start: a user with a space or a leading dash skips the target, and its value is in no text', async () => {
  const world = await sqlWorld({
    postgres: [pgTarget({ name: 'spaced' }), pgTarget({ name: 'dashed', userEnv: 'DASH_DB_USER' })],
  }, { SHOP_DB_USER: 'agent ro-made-up', DASH_DB_USER: '-agent-made-up', SHOP_DB_PASSWORD: 'pw-S3CR3T-0d94f2-unmistakable' });
  const run = launch(world, { pg: ['spaced', 'dashed'] });
  assert.equal(await run.done, 1);
  const text = NAME_TEXT.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  assert.match(run.proc.stderr.text, rowRe('pg', 'SKIPPED', 'spaced', `SHOP_DB_USER: user: ${text}`));
  assert.match(run.proc.stderr.text, rowRe('pg', 'SKIPPED', 'dashed', `DASH_DB_USER: user: ${text}`));
  for (const text of ownTexts(world, run)) {
    assert.ok(!text.includes('agent ro-made-up') && !text.includes('-agent-made-up'), text.slice(0, 200));
  }
});

test('ksproxy doctor hides the user from its variable on the owner\'s screen', async () => {
  // A user that is a word of the detail of a good check: the detail shows it hidden, so doctor hides the user.
  const world = await sqlWorld({ postgres: [pgTarget()] }, { SHOP_DB_USER: 'answered', SHOP_DB_PASSWORD: 'pw-S3CR3T-0d94f2-unmistakable' });
  const proc = fakeProcess();
  const code = await main(['doctor', '--pg', 'orders'], world.env, { process: proc });
  assert.equal(code, 0, proc.stdout.text);
  assert.match(proc.stdout.text, /pg +orders +OK +select 1 \[hidden\]\n/);
  assert.ok(!proc.stdout.text.includes('answered') && !proc.stderr.text.includes('answered'), proc.stdout.text);
});

test('a call to a local mcp server still works beside a target with a shown user', async () => {
  const dir = fs.realpathSync(tempDir('ks-userenv-mcp-'));
  trackDir(dir);
  const options = path.join(dir, 'server.json');
  fs.writeFileSync(options, JSON.stringify({
    tools: [{ name: 'get_issue', description: 'Get one issue', inputSchema: { type: 'object', properties: { issue_key: { type: 'string' } } } }],
    record: path.join(dir, 'server.record'),
  }));
  const token = 'tok-S3CR3T-9e01b7-unmistakable';
  const world = await sqlWorld({
    postgres: [pgTarget()],
    mcp: [{
      name: 'jm', command: [process.execPath, STAND_IN, `@${options}`], env: { TOKEN_OF_SERVER: { fromEnv: 'MCP_TEST_TOKEN' } }, allow: ['get_issue'],
    }],
  }, { SHOP_DB_USER: 'agent-from-variable', SHOP_DB_PASSWORD: 'pw-S3CR3T-51ab09-unmistakable', MCP_TEST_TOKEN: token });
  const run = launch(world, { all: true });
  await ready(run);
  assert.deepEqual(await callTool('mcp_call', { target: 'jm', tool: 'get_issue', arguments: { issue_key: `SHOP-1 ${token}` } }, world.agentEnv), {
    text: 'exit code: 0\n--- stdout ---\ncalled get_issue with {"issue_key":"SHOP-1 [hidden]"}', isError: false,
  });
  const pg = reportOf(await callTool('postgres_query', { target: 'orders', query: 'select 1' }, world.agentEnv));
  assert.ok(pg.argv.includes('agent-from-variable'));
  assert.equal(await stopWith(run), 0);
});
