import test, { after, afterEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import postgres, { psqlInvocation } from '../src/kinds/postgres/index.js';
import mysql, { batchForms, mysqlInvocation } from '../src/kinds/mysql/index.js';
import { NO_CONNECTION, connectionOf, withConnection } from '../src/kinds/engines/sql-connection.js';
import { tlsFailure } from '../src/kinds/engines/sql-service.js';
import { STRING_TEXTS, optionRefused, otherScheme } from '../src/kinds/engines/connection-string.js';
import { jsonForms } from '../src/kinds/shared.js';
import { KINDS } from '../src/kinds/index.js';
import { InventoryError, validateInventory } from '../src/inventory.js';
import { askControl } from '../src/control.js';
import { callTool } from '../src/tools.js';
import { main } from '../src/cli.js';
import { checkKind } from './kind-contract.js';
import { startService } from './fixtures/kind-tunnelled.js';
import {
  cleanupAll, fakeProcess, launch, makeWorld, ready, stopWith, trackDir, waitFor,
} from './start-helpers.js';
import { NO_LATE_OPENING, openingsOf, rowRe } from './start-rows.js';
import { tempDir } from './temp.js';
import { noChildLeft } from './tunnel-helpers.js';

// uriEnv on postgres and mysql: the whole connection string of a target from a variable, which a command or the store
// can fill. The string is read by src/kinds/engines/connection-string.js; these tests look at what the kinds make of it.

const fakePsql = fileURLToPath(new URL('./fixtures/fake-psql.js', import.meta.url));
const fakeMysql = fileURLToPath(new URL('./fixtures/fake-mysql.js', import.meta.url));
const fakeSecretCmd = fileURLToPath(new URL('./fixtures/fake-secret-cmd.js', import.meta.url));
const NAME_TEXT = 'must be 1 to 63 letters, digits, "_", "-" and ".", not starting with "-"';
const HOST_TEXT = 'host: must be a host name or address of letters, digits, "." and "-", at most 253 characters, not starting with "-"';
const LIMIT = { timeout: 60000 };

after(() => cleanupAll());
const runs = new Set();
afterEach(async () => {
  for (const run of runs) {
    run.proc.emit('SIGINT');
    await run.done.catch(() => {});
  }
  runs.clear();
});

// The parts of the strings of these tests: each is a text that is found nowhere else, so a search for it is sure.
const HOST = 'pg-7f3a.example.test';
const PORT = 59871;
const USER = 'shop_ro_7f3a';
const DB = 'shop_7f3a';
const PASSWORD = 'pw-S3CR3T@a/b:c?d#e%f+g-7f3a';
const ENCODED = encodeURIComponent(PASSWORD);
const URI = `postgres://${USER}:${ENCODED}@${HOST}:${PORT}/${DB}`;
const MY_URI = `mysql://${USER}:${ENCODED}@${HOST}:${PORT}/${DB}`;
const PIECES = [HOST, String(PORT), USER, DB, PASSWORD, ENCODED];

const written = (entry) => Object.fromEntries(Object.entries(entry).filter(([, value]) => value !== undefined));
const pgEntry = (extra = {}) => written({
  name: 'shop', uriEnv: 'SHOP_DB_URI', allow: ['select ...'], ...extra,
});
const myEntry = (extra = {}) => written({
  name: 'crm', uriEnv: 'CRM_DB_URI', allow: ['select ...'], ...extra,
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

test('validate: uriEnv in place of host and port; user and database may be left out; tls is remembered as named or not', () => {
  assert.deepEqual(onePg({ description: 'd' }), {
    kind: 'postgres', name: 'shop', host: null, port: null, database: null, user: null, passwordEnv: null, readOnly: true, tls: 'prefer', caFile: null, description: 'd', allow: ['select ...'], block: [], uriEnv: 'SHOP_DB_URI', tlsNamed: false,
  });
  assert.deepEqual(oneMy({ tls: 'require' }), {
    kind: 'mysql', name: 'crm', host: null, port: null, database: null, user: null, passwordEnv: null, readOnly: true, tls: 'require', caFile: null, client: 'mysql', description: '', allow: ['select ...'], block: [], uriEnv: 'CRM_DB_URI', tlsNamed: true,
  });
  // The parts the entry names are kept as checked; caFile alone makes verify, but tls is not named.
  const named = onePg({
    database: 'orders', user: 'agent_ro', passwordEnv: 'SHOP_DB_PASSWORD', caFile: '/etc/ssl/ca.pem',
  });
  assert.deepEqual([named.database, named.user, named.passwordEnv, named.tls, named.tlsNamed], ['orders', 'agent_ro', 'SHOP_DB_PASSWORD', 'verify', false]);
  const fromVariables = onePg({ userEnv: 'SHOP_DB_USER', passwordEnv: 'SHOP_DB_PASSWORD' });
  assert.deepEqual([fromVariables.user, fromVariables.userEnv, fromVariables.passwordEnv], [null, 'SHOP_DB_USER', 'SHOP_DB_PASSWORD']);
  assert.equal(onePg({ passwordEnv: 'SHOP_DB_PASSWORD' }).user, null, 'passwordEnv alone is fine');
  for (const [one, label, uriEnv] of [[onePg, 'postgres "shop"', 'SHOP_DB_URI'], [oneMy, 'mysql "crm"', 'CRM_DB_URI']]) {
    fails(one, { host: 'db.internal' }, `${label}: give uriEnv or host, not both`);
    fails(one, { port: 5432 }, `${label}: give uriEnv or port, not both`);
    fails(one, { user: 'agent_ro' }, `${label}: user next to uriEnv needs passwordEnv; the password in the string belongs to the user in the string`);
    fails(one, { userEnv: 'X_USER' }, `${label}: userEnv next to uriEnv needs passwordEnv; the password in the string belongs to the user in the string`);
    fails(one, { passwordEnv: uriEnv }, `${label}: uriEnv: names the same variable as passwordEnv; the connection string and the password each need a variable of their own`);
    fails(one, { userEnv: uriEnv, passwordEnv: 'X_PASSWORD' }, `${label}: uriEnv: names the same variable as userEnv; the connection string and the user name each need a variable of their own`);
    fails(one, { user: 'a', userEnv: 'X_USER', passwordEnv: 'X_PASSWORD' }, `${label}: give user or userEnv, not both`);
    for (const value of ['', 'lower', 'KSPROXY_URI', 5, null]) {
      fails(one, { uriEnv: value }, `${label}: uriEnv: must be the name of an environment variable (capitals, digits and "_") that does not start with KSPROXY_`);
    }
    fails(one, { uriEnv: 'HOME' }, `${label}: uriEnv: HOME is a variable the session needs; name a variable that must hold only the connection string`);
    fails(one, { database: 'x host=evil' }, `${label}: database: ${NAME_TEXT}`);
    fails(one, { user: '-x', passwordEnv: 'X_PASSWORD' }, `${label}: user: ${NAME_TEXT}`);
    fails(one, { shell: 1 }, `${label}: unknown key "shell"`);
    fails(one, { tls: 'none' }, `${label}: tls: must be "verify", "require" or "prefer"`);
  }
  // Without uriEnv, host is needed as before.
  fails(onePg, { uriEnv: undefined, user: 'a', passwordEnv: 'P' }, `postgres "shop": ${HOST_TEXT}`);
});

test('ksproxy check reports a mistake of uriEnv', async () => {
  const configDir = tempDir('ks-urienv-check-');
  trackDir(configDir);
  fs.writeFileSync(path.join(configDir, 'inventory.json'), JSON.stringify({ postgres: [pgEntry({ host: 'db.internal' })] }));
  const proc = fakeProcess();
  const code = await main(['check', 'pg', 'shop', 'select', '1'], { ...process.env, KSPROXY_CONFIG_DIR: configDir, KSPROXY_STATE_DIR: path.join(configDir, 'st') }, { process: proc });
  assert.notEqual(code, 0);
  assert.match(proc.stderr.text, /postgres "shop": give uriEnv or host, not both/);
});

test('the kinds meet the contract with a uriEnv entry; secrets names uriEnv first, without nulls; the user is shown only from userEnv', () => {
  checkKind(postgres, KINDS, [pgEntry({ description: 'shop db' })]);
  checkKind(mysql, KINDS, [myEntry({ userEnv: 'CRM_DB_USER', passwordEnv: 'CRM_DB_PASSWORD' })]);
  assert.deepEqual(postgres.secrets(onePg()), { env: ['SHOP_DB_URI'], files: [] });
  assert.deepEqual(postgres.secrets(onePg({ passwordEnv: 'SHOP_DB_PASSWORD' })), { env: ['SHOP_DB_URI', 'SHOP_DB_PASSWORD'], files: [] });
  assert.deepEqual(mysql.secrets(oneMy({ userEnv: 'CRM_DB_USER', passwordEnv: 'CRM_DB_PASSWORD' })), {
    env: ['CRM_DB_URI', 'CRM_DB_USER', 'CRM_DB_PASSWORD'], files: [], users: ['CRM_DB_USER'],
  });
  assert.deepEqual(postgres.shownSecrets(onePg()), []);
  assert.deepEqual(mysql.shownSecrets(oneMy({ userEnv: 'CRM_DB_USER', passwordEnv: 'CRM_DB_PASSWORD' })), ['CRM_DB_USER']);
});

test('the opening line names the variable of the string, never a part of it', () => {
  assert.equal(postgres.openingMessage(onePg({ tls: 'verify' })), 'connection string from SHOP_DB_URI, read-only, TLS verify');
  // With userEnv too, both variables are named.
  assert.equal(mysql.openingMessage(oneMy({ readOnly: false, userEnv: 'CRM_DB_USER', passwordEnv: 'CRM_DB_PASSWORD' })), 'connection string from CRM_DB_URI, user from CRM_DB_USER, read-write, TLS prefer');
});

// ---------- connectionOf ----------

const S = (uri, extra = {}) => ({ SHOP_DB_URI: uri, ...extra });
const M = (uri, extra = {}) => ({ CRM_DB_URI: uri, ...extra });

test('connectionOf: host, port, database, user and password from the string; the target itself is not changed', () => {
  const target = onePg();
  assert.deepEqual(connectionOf(target, S(URI)), {
    target: {
      ...target, host: HOST, port: PORT, database: DB, user: USER, passwordEnv: 'SHOP_DB_URI',
    },
    password: PASSWORD,
  });
  assert.equal(target.host, null);
  // Without a port, the default port of the kind; mysql, mariadb and mysql2 are the schemes of mysql.
  assert.equal(connectionOf(target, S(`postgresql://u:p@${HOST}/d`)).target.port, 5432);
  for (const scheme of ['mysql', 'mariadb', 'mysql2']) {
    const made = connectionOf(oneMy(), M(`${scheme}://u:p@${HOST}/d`));
    assert.deepEqual([made.target.host, made.target.port, made.target.user, made.target.database, made.password], [HOST, 3306, 'u', 'd', 'p'], scheme);
  }
});

test('connectionOf: a driver after a "+" from the list, never another one; jdbc: strings with the login in the options', () => {
  assert.equal(connectionOf(onePg(), S(`postgresql+psycopg2://u:p@${HOST}/d`)).target.host, HOST);
  assert.equal(connectionOf(onePg(), S(`postgres+asyncpg://u:p@${HOST}/d`)).target.host, HOST);
  assert.equal(connectionOf(oneMy(), M(`mysql+pymysql://u:p@${HOST}/d`)).target.host, HOST);
  assert.deepEqual(connectionOf(oneMy(), M(`mysql+srv://u:p@${HOST}/d`)), { error: `CRM_DB_URI${otherScheme(['mysql', 'mariadb', 'mysql2'])}` });
  assert.deepEqual(connectionOf(onePg(), S(`postgres+psycopg9://u:p@${HOST}/d`)), { error: `SHOP_DB_URI${otherScheme(['postgres', 'postgresql'])}` });
  // jdbc:, in any letter case, with user and password as options.
  const jdbc = connectionOf(onePg(), S(`JDBC:postgresql://${HOST}:${PORT}/${DB}?user=${USER}&password=${ENCODED}`));
  assert.deepEqual([jdbc.target.host, jdbc.target.port, jdbc.target.database, jdbc.target.user, jdbc.password], [HOST, PORT, DB, USER, PASSWORD]);
  const myJdbc = connectionOf(oneMy(), M(`jdbc:mysql://${HOST}/${DB}?user=${USER}&password=${ENCODED}`));
  assert.deepEqual([myJdbc.target.user, myJdbc.password], [USER, PASSWORD]);
  // A login in both places, and the same option twice.
  assert.deepEqual(connectionOf(onePg(), S(`jdbc:postgresql://u:p@${HOST}/${DB}?user=${USER}`)), { error: `SHOP_DB_URI${STRING_TEXTS.loginTwice}` });
  assert.deepEqual(connectionOf(onePg(), S(`jdbc:postgresql://${HOST}/${DB}?user=a&user=b&password=x`)), { error: `SHOP_DB_URI${STRING_TEXTS.loginTwice}` });
  // A jdbc: string without a login takes both from the entry.
  const apart = onePg({ userEnv: 'SHOP_DB_USER', passwordEnv: 'SHOP_DB_PASSWORD' });
  const made = connectionOf(apart, S(`jdbc:postgresql://${HOST}/${DB}`, { SHOP_DB_USER: 'agent_ro', SHOP_DB_PASSWORD: 'pw-apart' }));
  assert.deepEqual([made.target.user, made.target.passwordEnv, made.password], ['agent_ro', 'SHOP_DB_PASSWORD', 'pw-apart']);
});

test('connectionOf: a missing part needs the entry; an empty password counts as none', () => {
  const no = (text) => ({ error: `SHOP_DB_URI${text}` });
  assert.deepEqual(connectionOf(onePg(), S(`postgres://${HOST}/${DB}`)), no(STRING_TEXTS.noUser));
  assert.deepEqual(connectionOf(onePg(), S(`postgres://:${ENCODED}@${HOST}/${DB}`)), no(STRING_TEXTS.noUser));
  assert.deepEqual(connectionOf(onePg(), S(`postgres://${USER}@${HOST}/${DB}`)), no(STRING_TEXTS.noPassword));
  assert.deepEqual(connectionOf(onePg(), S(`postgres://${USER}:@${HOST}/${DB}`)), no(STRING_TEXTS.noPassword));
  assert.deepEqual(connectionOf(onePg(), S(`postgres://${USER}:${ENCODED}@${HOST}`)), no(STRING_TEXTS.noDatabase));
  assert.deepEqual(connectionOf(onePg(), S(`postgres://${USER}:${ENCODED}@${HOST}/`)), no(STRING_TEXTS.noDatabase));
  assert.deepEqual(connectionOf(oneMy(), M(`mysql://${HOST}/${DB}`)), { error: `CRM_DB_URI${STRING_TEXTS.noUser}` });
  // The entry fills each: database, user and password.
  const full = onePg({ database: 'orders', user: 'agent_ro', passwordEnv: 'SHOP_DB_PASSWORD' });
  const made = connectionOf(full, S(`postgres://${HOST}`, { SHOP_DB_PASSWORD: 'pw-entry' }));
  assert.deepEqual([made.target.database, made.target.user, made.target.passwordEnv, made.password], ['orders', 'agent_ro', 'SHOP_DB_PASSWORD', 'pw-entry']);
  // passwordEnv alone, for a string with a user and no password.
  const user = connectionOf(onePg({ passwordEnv: 'SHOP_DB_PASSWORD' }), S(`postgres://${USER}@${HOST}/${DB}`, { SHOP_DB_PASSWORD: 'pw-entry' }));
  assert.deepEqual([user.target.user, user.password], [USER, 'pw-entry']);
});

test('connectionOf: the entry wins for a part it names, and the string\'s own part is checked all the same', () => {
  const entry = onePg({ database: 'orders', userEnv: 'SHOP_DB_USER', passwordEnv: 'SHOP_DB_PASSWORD' });
  const secrets = { SHOP_DB_USER: 'agent_from_var', SHOP_DB_PASSWORD: 'pw-entry' };
  const made = connectionOf(entry, S(URI, secrets));
  assert.deepEqual([made.target.host, made.target.port, made.target.database, made.target.user, made.target.passwordEnv, made.password], [HOST, PORT, 'orders', 'agent_from_var', 'SHOP_DB_PASSWORD', 'pw-entry']);
  const written = connectionOf(onePg({ user: 'agent_ro', passwordEnv: 'SHOP_DB_PASSWORD' }), S(URI, secrets));
  assert.equal(written.target.user, 'agent_ro');
  // A bad user or database in the string is refused, though the entry names its own.
  assert.deepEqual(connectionOf(entry, S(`postgres://a%20b:p@${HOST}/${DB}`, secrets)), { error: `SHOP_DB_URI: user: ${NAME_TEXT}` });
  assert.deepEqual(connectionOf(entry, S(`postgres://u:p@${HOST}/x%20host%3Devil`, secrets)), { error: `SHOP_DB_URI: database: ${NAME_TEXT}` });
  // The variable of the user is checked after the string.
  assert.deepEqual(connectionOf(entry, S(URI, { ...secrets, SHOP_DB_USER: '-x' })), { error: `SHOP_DB_USER: user: ${NAME_TEXT}` });
});

// Strings that are refused, with the text each gives after the name of the variable; every piece of them that could be
// a secret or an address is looked for in the text.
const REFUSED = [
  ['another scheme', `mysql://u-7f3a:p4ss-7f3a@${HOST}/${DB}`, otherScheme(['postgres', 'postgresql'])],
  ['two lines', `postgres://u-7f3a:p4ss-7f3a@${HOST}/${DB}\npostgres://u-7f3a:p4ss-7f3a@evil-7f3a.example.test/${DB}`, STRING_TEXTS.cannotRead],
  ['a raw @ in the password', `postgres://u-7f3a:p4ss@7f3a@${HOST}/${DB}`, STRING_TEXTS.cannotRead],
  ['a key=value string', `host=evil-7f3a.example.test dbname=${DB} password=p4ss-7f3a`, STRING_TEXTS.laterForm],
  ['a database that is a key=value string', `postgres://u-7f3a:p4ss-7f3a@${HOST}/host%3Devil-7f3a.example.test%20dbname%3Dx`, `: database: ${NAME_TEXT}`],
  ['a database with a host after it', `postgres://u-7f3a:p4ss-7f3a@${HOST}/x%20host%3Devil-7f3a`, `: database: ${NAME_TEXT}`],
  ['a path with a second slash', `postgres://u-7f3a:p4ss-7f3a@${HOST}/${DB}/evil-7f3a`, `: database: ${NAME_TEXT}`],
  ['several servers', `postgres://u-7f3a:p4ss-7f3a@${HOST},evil-7f3a.example.test/${DB}`, STRING_TEXTS.severalServers],
  ['no server', `postgres://u-7f3a:p4ss-7f3a@/${DB}`, STRING_TEXTS.noServer],
  ['an IPv6 address', `postgres://u-7f3a:p4ss-7f3a@[2001:db8::7f3a]/${DB}`, `: ${HOST_TEXT}`],
  ['a user with a space', `postgres://u%207f3a:p4ss-7f3a@${HOST}/${DB}`, `: user: ${NAME_TEXT}`],
  ['the option host', `postgres://u-7f3a:p4ss-7f3a@${HOST}/${DB}?host=evil-7f3a.example.test`, optionRefused('host')],
  ['TLS asked for, without tls on the target', `postgres://u-7f3a:p4ss-7f3a@${HOST}/${DB}?sslmode=require`, ' asks for TLS; set "tls": "require" on the target, or name "tls" yourself to accept less'],
  ['a TLS value that cannot be read', `postgres://u-7f3a:p4ss-7f3a@${HOST}/${DB}?sslmode=bogus-7f3a`, STRING_TEXTS.tlsUnknown],
  ['a client certificate', `postgres://u-7f3a:p4ss-7f3a@${HOST}/${DB}?sslcert=%2Fhome%2Fc-7f3a.pem`, STRING_TEXTS.tlsUnknown],
  ['a channel binding that is not known', `postgres://u-7f3a:p4ss-7f3a@${HOST}/${DB}?channel_binding=sometimes-7f3a`, ' sets the option channel_binding to a value that ksproxy does not know; use require, prefer or disable'],
  ['no password', `postgres://u-7f3a@${HOST}/${DB}`, STRING_TEXTS.noPassword],
  ['an empty password', `postgres://u-7f3a:@${HOST}/${DB}`, STRING_TEXTS.noPassword],
];
const REFUSED_PIECES = ['u-7f3a', 'p4ss', '7f3a', 'evil', HOST, DB];

test('connectionOf: each refused string gives its text, which holds no piece of the string', () => {
  for (const [why, uri, text] of REFUSED) {
    const made = connectionOf(onePg(), S(uri));
    assert.deepEqual(made, { error: `SHOP_DB_URI${text}` }, why);
    for (const piece of REFUSED_PIECES) assert.ok(!made.error.includes(piece), `${why}: ${piece}`);
  }
});

test('connectionOf: localhost from a string on mysql is refused without a tunnel, since the mysql client would use the local socket; through a tunnel, on postgres and as a written host it is kept', () => {
  for (const host of ['localhost', 'LocalHost', 'localhost.', 'LOCALHOST.']) {
    assert.deepEqual(connectionOf(oneMy(), M(`mysql://u:p@${host}:3307/${DB}`)), { error: `CRM_DB_URI${STRING_TEXTS.noServer}` }, host);
    assert.deepEqual(connectionOf(oneMy(), M(`jdbc:mysql://${host}/${DB}?user=u&password=p`), { tunnel: false }), { error: `CRM_DB_URI${STRING_TEXTS.noServer}` }, host);
    // Through a tunnel the client gets the loopback address of the tunnel, and the server of the route is the host of the string.
    const tunnelled = connectionOf(oneMy(), M(`mysql://u:p@${host}:3307/${DB}`), { tunnel: true }).target;
    assert.deepEqual([tunnelled.host, tunnelled.port], [host, 3307], host);
    assert.equal(connectionOf(onePg(), S(`postgres://u:p@${host}:5433/${DB}`)).target.host, host);
  }
  assert.equal(connectionOf(oneMy(), M(`mysql://u:p@localhost-7f3a.example.test/${DB}`)).target.host, 'localhost-7f3a.example.test');
  const writtenHost = validateInventory({ mysql: [{ name: 'crm', host: 'localhost', port: 3307, user: 'u', passwordEnv: 'CRM_DB_PASSWORD', database: DB, allow: ['select ...'] }] }).mysql[0];
  assert.equal(connectionOf(writtenHost, { CRM_DB_PASSWORD: 'p' }).target.host, 'localhost');
});

// The texts of section 3, after the name of the variable.
const ASKS = {
  require: ' asks for TLS; set "tls": "require" on the target, or name "tls" yourself to accept less',
  verify: ' asks for TLS with a checked certificate; set "tls": "verify" on the target, or name "tls" yourself to accept less',
  caFile: ' asks for TLS with a certificate checked against a CA file; set "tls": "verify" and "caFile" on the target, or name "tls" yourself to accept less',
  myRequire: ' asks for TLS; set "tls": "require" (the MariaDB client needs "verify")',
  myRequireTunnel: ' asks for TLS; set "tls": "require", or "prefer" with the MariaDB client',
  myVerifyTunnel: ' asks for TLS; a checked certificate is not possible through a tunnel; name "tls": "require" or "prefer" to accept less',
  unknown: STRING_TEXTS.tlsUnknown,
};

// [kind, the entry, the string, through a tunnel, what it gives: OK, or a key of ASKS].
const PG_STRING = `postgres://u:p@${HOST}/${DB}`;
const MY_STRING = `mysql://u:p@${HOST}/${DB}`;
const CA = { caFile: '/etc/ssl/ca-7f3a.pem' };
const TLS_ROWS = [
  ['postgres', {}, `${PG_STRING}?sslmode=disable`, false, 'OK'],
  ['postgres', {}, `${PG_STRING}?sslmode=prefer&ssl=false`, false, 'OK'],
  ['postgres', {}, `${PG_STRING}?sslmode=allow`, true, 'OK'],
  ['postgres', {}, `${PG_STRING}?sslmode=require`, false, 'require'],
  ['postgres', {}, `${PG_STRING}?sslmode=true`, false, 'require'],
  ['postgres', {}, `${PG_STRING}?ssl=true`, false, 'verify'],
  ['postgres', {}, `jdbc:postgresql://${HOST}/${DB}?user=u&password=p&ssl=`, false, 'verify'],
  ['postgres', {}, `jdbc:postgresql://${HOST}/${DB}?user=u&password=p&sslmode=`, false, 'unknown'],
  ['postgres', {}, `${PG_STRING}?sslrootcert=System`, false, 'caFile'],
  ['postgres', {}, `${PG_STRING}?sslmode=require`, true, 'require'],
  ['postgres', {}, `${PG_STRING}?sslmode=verify-ca`, false, 'verify'],
  ['postgres', {}, `${PG_STRING}?sslmode=VERIFY_FULL`, true, 'verify'],
  ['postgres', {}, `${PG_STRING}?sslrootcert=system`, false, 'verify'],
  ['postgres', {}, `jdbc:postgresql://${HOST}/${DB}?user=u&password=p&ssl=true`, false, 'verify'],
  ['postgres', {}, `${PG_STRING}?sslrootcert=%2Fca.pem`, false, 'caFile'],
  ['postgres', {}, `${PG_STRING}?sslrootcert=%2Fca.pem`, true, 'caFile'],
  ['postgres', {}, `${PG_STRING}?sslmode=bogus`, false, 'unknown'],
  ['postgres', {}, `${PG_STRING}?sslcert=%2Fc.pem&sslkey=%2Fk.pem`, false, 'unknown'],
  ['postgres', {}, `jdbc:postgresql://${HOST}/${DB}?user=u&password=p&sslfactory=x.Factory`, false, 'unknown'],
  // caFile without tls is verify already: a string asks no more.
  ['postgres', CA, `${PG_STRING}?sslmode=require`, false, 'OK'],
  ['postgres', CA, `${PG_STRING}?sslmode=verify-full&sslrootcert=%2Fca.pem`, true, 'OK', ['SHOP_DB_URI: not used: sslrootcert']],
  ['postgres', CA, `${PG_STRING}?sslrootcert=system`, false, 'OK', ['SHOP_DB_URI: not used: sslrootcert']],
  ['postgres', CA, `${PG_STRING}?sslcert=%2Fc.pem`, false, 'unknown'],
  ['mysql', {}, `${MY_STRING}?ssl-mode=DISABLED`, false, 'OK'],
  ['mysql', {}, `${MY_STRING}?ssl-mode=PREFERRED`, true, 'OK'],
  ['mysql', {}, `${MY_STRING}?ssl-mode=REQUIRED`, false, 'myRequire'],
  ['mysql', {}, `${MY_STRING}?ssl-mode=REQUIRED`, true, 'myRequireTunnel'],
  ['mysql', {}, `jdbc:mysql://${HOST}/${DB}?user=u&password=p&useSSL=true`, false, 'verify'],
  ['mysql', {}, `jdbc:mariadb://${HOST}/${DB}?user=u&password=p&useSsl=true&trustServerCertificate=true`, false, 'myRequire'],
  ['mysql', {}, `jdbc:mariadb://${HOST}/${DB}?user=u&password=p&useSsl=`, true, 'myVerifyTunnel'],
  // The MariaDB client cannot require TLS without a check: a require ask names verify, or prefer through a tunnel.
  ['mysql', { client: 'mariadb' }, `${MY_STRING}?ssl-mode=REQUIRED`, false, 'verify'],
  ['mysql', { client: 'mariadb' }, `${MY_STRING}?ssl-mode=REQUIRED`, true, 'myRequireTunnel'],
  ['mysql', { client: 'mariadb' }, `${MY_STRING}?ssl-mode=DISABLED`, true, 'OK'],
  ['mysql', {}, `jdbc:mariadb://${HOST}/${DB}?user=u&password=p&trustServerCertificate=true`, true, 'myRequireTunnel'],
  ['mysql', {}, `${MY_STRING}?ssl-mode=VERIFY_IDENTITY`, false, 'verify'],
  ['mysql', {}, `${MY_STRING}?ssl-mode=VERIFY_IDENTITY`, true, 'myVerifyTunnel'],
  ['mysql', {}, `jdbc:mariadb://${HOST}/${DB}?user=u&password=p&ssl=true`, false, 'verify'],
  ['mysql', {}, `jdbc:mysql://${HOST}/${DB}?user=u&password=p&verifyServerCertificate=true&useSSL=true`, true, 'myVerifyTunnel'],
  ['mysql', {}, `${MY_STRING}?ssl_ca=%2Fca.pem`, false, 'caFile'],
  ['mysql', {}, `${MY_STRING}?ssl_ca=%2Fca.pem`, true, 'myVerifyTunnel'],
  ['mysql', {}, `jdbc:mysql://${HOST}/${DB}?user=u&password=p&trustCertificateKeyStoreUrl=file:%2Ft.jks`, false, 'unknown'],
  ['mysql', {}, `jdbc:mysql://${HOST}/${DB}?user=u&password=p&clientCertificateKeyStoreUrl=file:%2Fk.p12`, true, 'unknown'],
  ['mysql', CA, `${MY_STRING}?ssl-mode=VERIFY_IDENTITY&ssl_ca=%2Fca.pem`, false, 'OK', ['CRM_DB_URI: not used: ssl_ca']],
  ['mysql', CA, `${MY_STRING}?ssl-mode=VERIFY_IDENTITY&ssl_ca=`, false, 'OK'],
];

test('TLS: what the string asks for against the tls of an entry that does not name it, with and without a tunnel', () => {
  for (const [kind, extra, uri, tunnel, want, notes = []] of TLS_ROWS) {
    const target = kind === 'postgres' ? onePg(extra) : oneMy(extra);
    const made = connectionOf(target, { [target.uriEnv]: uri }, { tunnel });
    const at = `${kind} ${JSON.stringify(extra)} ${uri} tunnel ${tunnel}`;
    if (want === 'OK') {
      assert.equal(made.error, undefined, at);
      // The TLS options were read and met, so the note does not name them; but a CA file that caFile replaces.
      assert.deepEqual(made.notes ?? [], notes, at);
      assert.equal(made.target.tls, target.tls, at);
    } else {
      assert.deepEqual(made, { error: `${target.uriEnv}${ASKS[want]}` }, at);
    }
  }
  // Without the context the text is the one without a tunnel.
  assert.deepEqual(connectionOf(oneMy(), M(`${MY_STRING}?ssl-mode=REQUIRED`)), { error: `CRM_DB_URI${ASKS.myRequire}` });
});

test('TLS: an entry that names tls wins, also a weaker one; every TLS option is then named as not used', () => {
  for (const [kind, , uri] of TLS_ROWS) {
    for (const tls of ['prefer', 'require', 'verify']) {
      const target = kind === 'postgres' ? onePg({ tls }) : oneMy({ tls });
      const made = connectionOf(target, { [target.uriEnv]: uri }, { tunnel: false });
      assert.equal(made.error, undefined, `${uri} ${tls}`);
      assert.equal(made.target.tls, tls);
      assert.match(made.notes[0], new RegExp(`^${target.uriEnv}: not used: `), `${uri} ${tls}`);
    }
  }
  const named = connectionOf(onePg({ tls: 'prefer' }), S(`${URI}?sslmode=verify-full&sslcert=%2Fc.pem&sslkey=%2Fk.pem`));
  assert.deepEqual(named.notes, ['SHOP_DB_URI: not used: sslmode, sslcert and sslkey']);
  // A TLS-like name that is not on the fixed list is counted, never printed.
  assert.deepEqual(connectionOf(onePg({ tls: 'require' }), S(`${URI}?sslfoo=x&ssl_7f3a=1`)).notes, ['SHOP_DB_URI: not used: 2 options']);
});

test('connectionOf: options that are not used give a note; TLS options are not used when the entry names tls', () => {
  const made = connectionOf(onePg(), S(`${URI}?schema=public&connection_limit=5&x-7f3a=1&application_name=shop`));
  assert.deepEqual(made.notes, ['SHOP_DB_URI: not used: schema, connection_limit, application_name and 1 more']);
  assert.equal(made.target.host, HOST);
  const named = connectionOf(onePg({ tls: 'require' }), S(`${URI}?sslmode=verify-full&sslrootcert=%2Fca.pem`));
  assert.deepEqual(named.notes, ['SHOP_DB_URI: not used: sslmode and sslrootcert']);
  assert.equal(named.target.tls, 'require');
  const unknown = connectionOf(oneMy({ tls: 'prefer' }), M(`${MY_URI}?ssl-mode=sometimes&x-7f3a=1`));
  assert.deepEqual(unknown.notes, ['CRM_DB_URI: not used: sslmode and 1 more']);
  assert.deepEqual(connectionOf(oneMy(), M(`${MY_URI}?x-7f3a=1`)).notes, ['CRM_DB_URI: not used: 1 option']);
  // None without unused options.
  assert.equal('notes' in connectionOf(onePg(), S(URI)), false);
});

test('channel_binding: require is kept on postgres as channelBinding; prefer and disable are not used; on mysql it is not used', () => {
  const required = connectionOf(onePg(), S(`${URI}?channel_binding=require`));
  assert.equal(required.target.channelBinding, 'require');
  assert.equal('notes' in required, false);
  for (const value of ['prefer', 'disable']) {
    const made = connectionOf(onePg(), S(`${URI}?channel_binding=${value}`));
    assert.equal('channelBinding' in made.target, false, value);
    assert.deepEqual(made.notes, ['SHOP_DB_URI: not used: channel_binding'], value);
  }
  const my = connectionOf(oneMy(), M(`${MY_URI}?channel_binding=require`));
  assert.equal('channelBinding' in my.target, false);
  assert.deepEqual(my.notes, ['CRM_DB_URI: not used: channel_binding']);
  // psql gets PGCHANNELBINDING only from such a target; the environment of every other target stays as it was.
  const options = { password: 'pw', timeoutMs: 30000 };
  assert.equal(psqlInvocation(required.target, 's', options).childEnv.PGCHANNELBINDING, 'require');
  const plain = psqlInvocation(connectionOf(onePg(), S(URI)).target, 's', options);
  assert.equal('PGCHANNELBINDING' in plain.childEnv, false);
  assert.deepEqual(Object.keys(plain.childEnv), ['PGPASSWORD', 'PGCONNECT_TIMEOUT', 'PGAPPNAME', 'PGOPTIONS', 'PGSSLMODE']);
});

test('require_auth: a list of known methods is kept on postgres as requireAuth and reaches psql as PGREQUIREAUTH; any other value is refused', () => {
  const kept = ['scram-sha-256', 'password', 'md5', 'gss', 'sspi', 'none', 'scram-sha-256,md5', '!password', '!password,!md5', '!none', 'md5%2Cscram-sha-256'];
  for (const value of kept) {
    const made = connectionOf(onePg(), S(`${URI}?require_auth=${value}`));
    assert.equal(made.error, undefined, value);
    assert.equal(made.target.requireAuth, decodeURIComponent(value), value);
    assert.equal('notes' in made, false, value);
  }
  assert.equal(connectionOf(onePg(), S(`${URI}?Require-Auth=gss`)).target.requireAuth, 'gss');
  // An unknown method, another letter case, a space, an empty method, a method twice, "!" mixed with a method without
  // it, or the option twice: refused, with a text that holds no part of the string.
  const REQUIRE_AUTH_UNKNOWN = ' sets the option require_auth to a value that ksproxy does not know; list password, md5, gss, sspi, scram-sha-256 or none, each once, with a "!" in front of all of them or of none';
  for (const query of ['require_auth=scram-sha-7f3a', 'require_auth=SCRAM-SHA-256', 'require_auth=md5%2C%20gss', 'require_auth=md5%2C', 'require_auth=%2C',
    'require_auth=md5%2Cmd5', 'require_auth=!md5%2Cgss', 'require_auth=!!md5', 'require_auth=md5&require_auth=gss', 'require_auth=md5&require_auth=']) {
    const made = connectionOf(onePg(), S(`${URI}?${query}`));
    assert.deepEqual(made, { error: `SHOP_DB_URI${REQUIRE_AUTH_UNKNOWN}` }, query);
    for (const piece of PIECES) assert.ok(!made.error.includes(piece), `${query}: ${piece}`);
  }
  // An empty value asks for nothing, and is named as not used; on mysql the option is not used.
  const empty = connectionOf(onePg(), S(`${URI}?require_auth=`));
  assert.equal('requireAuth' in empty.target, false);
  assert.deepEqual(empty.notes, ['SHOP_DB_URI: not used: require_auth']);
  const my = connectionOf(oneMy(), M(`${MY_URI}?require_auth=scram-sha-256`));
  assert.equal('requireAuth' in my.target, false);
  assert.deepEqual(my.notes, ['CRM_DB_URI: not used: require_auth']);
  // psql gets PGREQUIREAUTH only from such a target, beside PGCHANNELBINDING.
  const options = { password: 'pw', timeoutMs: 30000 };
  const both = connectionOf(onePg(), S(`${URI}?channel_binding=require&require_auth=!password,!md5`)).target;
  const env = psqlInvocation(both, 's', options).childEnv;
  assert.deepEqual([env.PGCHANNELBINDING, env.PGREQUIREAUTH], ['require', '!password,!md5']);
  assert.equal('PGREQUIREAUTH' in psqlInvocation(connectionOf(onePg(), S(URI)).target, 's', options).childEnv, false);
});

test('gssencmode: require is refused on postgres with a text that holds no part of the string; any other value is not used', () => {
  const GSS_REQUIRED = ' sets the option gssencmode to require, which ksproxy does not take from a string; for an encrypted connection set "tls" on the target';
  for (const query of ['gssencmode=require', 'GSSEncMode=REQUIRE', 'gssencmode=prefer&gssencmode=require']) {
    for (const tls of [undefined, 'verify']) {
      const made = connectionOf(onePg({ tls }), S(`${URI}?${query}`));
      assert.deepEqual(made, { error: `SHOP_DB_URI${GSS_REQUIRED}` }, query);
      for (const piece of PIECES) assert.ok(!made.error.includes(piece), `${query}: ${piece}`);
    }
  }
  for (const value of ['prefer', 'disable', '']) {
    assert.deepEqual(connectionOf(onePg(), S(`${URI}?gssencmode=${value}`)).notes, ['SHOP_DB_URI: not used: gssencmode'], value);
  }
  assert.deepEqual(connectionOf(oneMy(), M(`${MY_URI}?gssencmode=require`)).notes, ['CRM_DB_URI: not used: gssencmode']);
});

test('the filled target gives the client what a written entry with the same parts gives, byte for byte', () => {
  const options = { password: 'pw', timeoutMs: 30000 };
  const pg = validateInventory({
    postgres: [{
      name: 'shop', host: HOST, port: PORT, database: DB, user: USER, passwordEnv: 'P', allow: ['select ...'],
    }],
  }).postgres[0];
  const my = validateInventory({
    mysql: [{
      name: 'crm', host: HOST, port: PORT, database: DB, user: USER, passwordEnv: 'P', allow: ['select ...'],
    }],
  }).mysql[0];
  assert.equal(JSON.stringify(psqlInvocation(connectionOf(onePg(), S(URI)).target, 's', options)), JSON.stringify(psqlInvocation(pg, 's', options)));
  assert.equal(JSON.stringify(mysqlInvocation(connectionOf(oneMy(), M(MY_URI)).target, 's', options)), JSON.stringify(mysqlInvocation(my, 's', options)));
});

test('hiddenForms: the password of the string as written and decoded, the whole string and their printed forms, and the forms of passwordEnv', () => {
  const forms = postgres.hiddenForms(onePg(), S(URI));
  for (const text of [PASSWORD, ENCODED, URI, ...jsonForms([PASSWORD])]) assert.ok(forms.includes(text), text);
  assert.ok(!forms.includes(USER) && !forms.includes(HOST), 'the user and the host are not hidden');
  const quoted = 'pw"\\x-7f3a';
  const myForms = mysql.hiddenForms(oneMy(), M(`mysql://u:${encodeURIComponent(quoted)}@${HOST}/${DB}`));
  for (const text of [quoted, encodeURIComponent(quoted), ...batchForms(quoted)]) assert.ok(myForms.includes(text), text);
  const both = postgres.hiddenForms(onePg({ passwordEnv: 'SHOP_DB_PASSWORD' }), S(URI, { SHOP_DB_PASSWORD: 'pw"entry' }));
  assert.ok(both.includes('pw\\"entry') && both.includes(PASSWORD), both.join(' '));
  // A string that cannot be read, or none, never throws.
  assert.ok(postgres.hiddenForms(onePg(), S('postgres://u:pw%zz-7f3a@h/d')).includes('pw%zz-7f3a'));
  assert.deepEqual(postgres.hiddenForms(onePg(), {}), []);
  // A target of today: the forms of its password, as before.
  const today = validateInventory({ postgres: [{ name: 't', host: 'h', database: 'd', user: 'u', passwordEnv: 'P', allow: ['select ...'] }] }).postgres[0];
  assert.deepEqual(postgres.hiddenForms(today, { P: 'a"b' }), jsonForms(['a"b']));
});

test('tunnelTo: the host and port of the string, from the secrets; the text of a broken string; a target of today as before', () => {
  assert.equal(postgres.tunnelTo(onePg(), S(URI)), `${HOST}:${PORT}`);
  assert.equal(mysql.tunnelTo(oneMy(), M(`mysql://u:p@${HOST}/${DB}`)), `${HOST}:3306`);
  assert.deepEqual(postgres.tunnelTo(onePg(), S(`postgres://u:p@${HOST},b/${DB}`)), { error: `SHOP_DB_URI${STRING_TEXTS.severalServers}` });
  const today = validateInventory({ postgres: [{ name: 't', host: 'db.internal', database: 'd', user: 'u', passwordEnv: 'P', allow: ['select ...'] }] }).postgres[0];
  assert.equal(postgres.tunnelTo(today), 'db.internal:5432');
});

test('certificateWayOut names the variable of the string, never its host', () => {
  const target = connectionOf(onePg({ tls: 'verify' }), S(`postgres://u:p@bad-cert-${HOST}/${DB}`)).target;
  const failure = tlsFailure('SSL error: certificate verify failed', target);
  assert.equal(failure.wayOut, 'the certificate was checked against the system\'s CAs and the host in SHOP_DB_URI; name the CA that signed it in "caFile", or set "tls" to "require" or "prefer" to skip the check');
  const bundled = tlsFailure('certificate verify failed', target, '/bundle.pem').wayOut;
  assert.match(bundled, /the extra CAs and the host in SHOP_DB_URI;/);
  const withCa = tlsFailure('certificate verify failed', { ...target, caFile: '/ca.pem' }).wayOut;
  assert.match(withCa, /"caFile" and the host in SHOP_DB_URI;/);
  for (const text of [failure.wayOut, bundled, withCa]) assert.ok(!text.includes(HOST), text);
  // The string names the host also for a target with a portforward.
  assert.equal(tlsFailure('certificate verify failed', target, null, 'shop-way').wayOut, failure.wayOut);
  // A target without a string names the field "host" and shows no host either.
  const plain = tlsFailure('certificate verify failed', { ...target, uriEnv: undefined }).wayOut;
  assert.match(plain, /and the "host" of this target;/);
  assert.ok(!plain.includes(HOST), plain);
});

// ---------- open, perform and doctor ----------

function kindWorld() {
  const base = fs.realpathSync(tempDir('ks-urienv-'));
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

test('open: a refused string skips the target before any client runs; a good one opens with the note of unused options', async () => {
  const w = kindWorld();
  for (const [why, uri, text] of REFUSED) {
    assert.deepEqual(await postgres.open(onePg(), w.ctx(S(uri))), { ok: false, error: `SHOP_DB_URI${text}` }, why);
  }
  assert.equal(w.starts(), 0, 'no client ran');
  assert.deepEqual(await postgres.open(onePg({ tls: 'verify' }), w.ctx(S(URI))), { ok: true, extras: { program: fakePsql } });
  assert.equal(w.starts(), 1, 'the TLS check ran with the string');
  assert.deepEqual(await postgres.open(onePg(), w.ctx(S(`${URI}?schema=public`))), { ok: true, extras: { program: fakePsql }, notes: ['SHOP_DB_URI: not used: schema'] });
  // A failed TLS check names the variable in its way out.
  assert.deepEqual(await postgres.open(onePg({ tls: 'verify' }), w.ctx(S(`postgres://u:p@bad-cert-${HOST}/${DB}?schema=public`))), {
    ok: false, error: 'the server\'s TLS certificate did not verify',
  });
  assert.match(w.said.at(-1), /and the host in SHOP_DB_URI;/);
  assert.ok(!w.said.join('\n').includes(HOST));
});

test('open: TLS of the string with both mysql clients, with and without a tunnel; the text of tunnelTo names the tunnel', async () => {
  const w = kindWorld();
  fs.symlinkSync(fakeMysql, path.join(w.env.PATH.split(':')[0], 'mariadb'));
  const required = M(`${MY_STRING}?ssl-mode=REQUIRED`);
  for (const [client, text] of [['mysql', ASKS.myRequire], ['mariadb', ASKS.verify]]) {
    assert.deepEqual(await mysql.open(oneMy({ client }), w.ctx(required)), { ok: false, error: `CRM_DB_URI${text}` }, client);
    const tunnelled = { ...w.ctx(required), tunnel: { host: '127.0.0.1', port: 40001 } };
    assert.deepEqual(await mysql.open(oneMy({ client }), tunnelled), { ok: false, error: `CRM_DB_URI${ASKS.myRequireTunnel}` }, client);
  }
  assert.equal(w.starts(), 0, 'no client ran');
  assert.deepEqual(mysql.tunnelTo(oneMy(), M(`${MY_STRING}?ssl-mode=VERIFY_IDENTITY`)), { error: `CRM_DB_URI${ASKS.myVerifyTunnel}` });
  assert.deepEqual(postgres.tunnelTo(onePg(), S(`${PG_STRING}?sslmode=verify-full`)), { error: `SHOP_DB_URI${ASKS.verify}` });
  // tls named: the MySQL client requires TLS, and the string's option is named as not used.
  const opened = await mysql.open(oneMy({ tls: 'require' }), w.ctx(required));
  assert.deepEqual([opened.ok, opened.extras.family, opened.notes], [true, 'mysql', ['CRM_DB_URI: not used: sslmode']]);
  // The MariaDB client cannot require TLS without a check: its own refusal, as for a written entry.
  assert.deepEqual(await mysql.open(oneMy({ client: 'mariadb', tls: 'require' }), w.ctx(required)), { ok: false, error: 'the MariaDB client cannot require TLS without a check' });
  const verified = await mysql.open(oneMy({ client: 'mariadb', tls: 'verify' }), w.ctx(M(`${MY_STRING}?ssl-mode=VERIFY_IDENTITY`)));
  assert.deepEqual([verified.ok, verified.extras.family], [true, 'mariadb']);
  // A string that asks for nothing opens a target of today's defaults without a note.
  assert.deepEqual(await postgres.open(onePg(), w.ctx(S(`${URI}?sslmode=disable`))), { ok: true, extras: { program: fakePsql } });
  // The doctor check of an entry with a tunnel gives the tunnel's text.
  const trial = Object.defineProperty({ kind: 'mysql', target: oneMy() }, 'tunnel', { value: { host: '127.0.0.1', port: 40001 }, enumerable: false });
  assert.deepEqual(await mysql.doctor(trial, w.ctx(required)), { ok: false, detail: `CRM_DB_URI${ASKS.myRequireTunnel}` });
});

test('open: the note of unused options comes after the notes of the kind, and a failed open has none', async () => {
  const inner = (result) => ({
    key: 'postgres', open: async () => result, secrets: () => ({ env: [], files: [] }),
  });
  const ctx = { secrets: S(`${URI}?schema=public`) };
  const target = onePg();
  const spec = { printedForms: (value) => jsonForms([value]) };
  assert.deepEqual(await withConnection(inner({ ok: true, notes: ['kind note'] }), spec).open(target, ctx), { ok: true, notes: ['kind note', 'SHOP_DB_URI: not used: schema'] });
  assert.deepEqual(await withConnection(inner({ ok: false, error: 'e' }), spec).open(target, ctx), { ok: false, error: 'e' });
  assert.deepEqual(await withConnection(inner({ ok: true }), spec).open(target, { secrets: S(URI) }), { ok: true });
});

test('perform and doctor: the client gets the parts of the string, the password only in its environment; perform throws a fixed error', async () => {
  const w = kindWorld();
  const signal = new AbortController().signal;
  const call = (kind, target, secrets) => kind.perform(target, {}, {
    env: w.env, secrets, timeoutMs: 10000, maxBytes: 65536, signal, input: 'select 1',
  });
  const pgRecord = postgres.record({ target: onePg(), program: fakePsql }, { reviewed: false });
  assert.deepEqual([pgRecord.host, pgRecord.port, pgRecord.user, pgRecord.database, pgRecord.passwordEnv, pgRecord.uriEnv, pgRecord.tlsNamed], [null, null, null, null, null, 'SHOP_DB_URI', false]);
  const pg = JSON.parse((await call(postgres, pgRecord, S(`${URI}?channel_binding=require`))).stdout);
  const at = (name) => pg.argv[pg.argv.indexOf(name) + 1];
  assert.deepEqual([at('--host'), at('--port'), at('--dbname'), at('--username')], [HOST, String(PORT), DB, USER]);
  assert.deepEqual([pg.env.PGPASSWORD, pg.env.PGCHANNELBINDING], [PASSWORD, 'require']);
  assert.ok(!pg.argv.some((arg) => arg.includes(PASSWORD) || arg.includes(ENCODED)), 'the password is in no argument');
  const myOpened = await mysql.open(oneMy(), w.ctx(M(MY_URI)));
  const myRecord = mysql.record({ target: oneMy(), ...myOpened.extras }, { reviewed: false });
  const my = JSON.parse((await call(mysql, myRecord, M(MY_URI))).stdout);
  assert.ok(my.argv.includes(`--host=${HOST}`) && my.argv.includes(`--port=${PORT}`) && my.argv.includes(`--user=${USER}`) && my.argv.includes(`--database=${DB}`));
  assert.equal(my.env.MYSQL_PWD, PASSWORD);
  assert.throws(() => call(postgres, pgRecord, S(`postgres://u:p@${HOST},x/${DB}`)), (err) => err.message === NO_CONNECTION);
  // require_auth reaches psql in a call too.
  const pgAuth = JSON.parse((await call(postgres, pgRecord, S(`${URI}?require_auth=scram-sha-256`))).stdout);
  assert.equal(pgAuth.env.PGREQUIREAUTH, 'scram-sha-256');
  // localhost on mysql: a call through the tunnel of the opened entry goes to the tunnel over TCP; without a tunnel it
  // cannot be made.
  const local = M(`mysql://${USER}:${ENCODED}@localhost:3307/${DB}`);
  const tunnel = { host: '127.0.0.1', port: 40001 };
  const viaTunnel = JSON.parse((await mysql.perform(myRecord, {}, {
    env: w.env, secrets: local, timeoutMs: 10000, maxBytes: 65536, signal, input: 'select 1', opened: { tunnel },
  })).stdout);
  assert.ok(viaTunnel.argv.includes('--host=127.0.0.1') && viaTunnel.argv.includes('--port=40001') && viaTunnel.argv.includes('--protocol=TCP'), viaTunnel.argv.join(' '));
  assert.throws(() => call(mysql, myRecord, local), (err) => err.message === NO_CONNECTION);
  assert.throws(() => mysql.perform(myRecord, {}, {
    env: w.env, secrets: local, timeoutMs: 10000, maxBytes: 65536, signal, input: 'select 1', opened: {},
  }), (err) => err.message === NO_CONNECTION);

  assert.deepEqual(await postgres.doctor({ kind: 'postgres', target: onePg(), program: fakePsql }, w.ctx(S(URI))), { ok: true, detail: 'select 1 answered' });
  assert.deepEqual(await postgres.doctor({ kind: 'postgres', target: onePg(), program: fakePsql }, w.ctx(S(`postgres://${HOST}/${DB}`))), {
    ok: false, detail: `SHOP_DB_URI${STRING_TEXTS.noUser}`,
  });
});

test('doctor: the check of the kind hides the hidden parts of the string as well as the secrets', async () => {
  let seen;
  const inner = {
    key: 'postgres',
    doctor: async (opened, ctx) => {
      seen = ctx.secrets;
      return { ok: true, detail: 'checked' };
    },
  };
  const kind = withConnection(inner, { printedForms: (value) => jsonForms([value]) });
  assert.deepEqual(await kind.doctor({ target: onePg() }, { secrets: S(URI) }), { ok: true, detail: 'checked' });
  const values = Object.values(seen);
  for (const text of [PASSWORD, ENCODED, URI]) assert.ok(values.includes(text), text);
  assert.equal(seen.SHOP_DB_URI, PASSWORD, 'the password stands under the passwordEnv of the filled target');
});

test('doctor: the check of the kind hides the user of the string too, on postgres and mysql; not a user that the entry names', async () => {
  let seen;
  const inner = (key) => ({
    key,
    doctor: async (opened, ctx) => {
      seen = Object.values(ctx.secrets);
      return { ok: true, detail: 'checked' };
    },
  });
  const pg = withConnection(inner('postgres'), { printedForms: (value) => jsonForms([value]) });
  await pg.doctor({ target: onePg() }, { secrets: S(URI) });
  assert.ok(seen.includes(USER), 'postgres');
  const my = withConnection(inner('mysql'), { printedForms: batchForms });
  await my.doctor({ target: oneMy() }, { secrets: M(MY_URI) });
  assert.ok(seen.includes(USER), 'mysql');
  // A user of the entry wins: the string's own user is not the one that connects, and the entry's is shown as before.
  await pg.doctor({ target: onePg({ user: 'shop_7f3a_other', passwordEnv: 'SHOP_DB_PASSWORD' }) }, { secrets: S(URI, { SHOP_DB_PASSWORD: 'pw-other-7f3a' }) });
  assert.ok(!seen.includes(USER));
  assert.ok(!seen.includes('shop_7f3a_other'));
});

// ---------- through start ----------

const reportOf = (reply) => JSON.parse(reply.text.split('\n--- stdout ---\n')[1]);

async function sqlWorld(inventory, extraEnv = {}) {
  const home = fs.realpathSync(tempDir('ks-urienv-h-'));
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
  world.controlSocket = path.join(world.socketDir, 'ctl-sock');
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

// Every text of the session that is not an answer to the agent: the screen, the audit log, the session files with
// AGENT.md, and every other file of the state folder.
const ownTexts = (world, run) => [run.proc.stdout.text, run.proc.stderr.text, ...filesUnder(path.join(world.base, 'st')).map((file) => fs.readFileSync(file, 'utf8'))];
const notIn = (texts, pieces) => {
  for (const text of texts) {
    for (const piece of pieces) {
      const found = /^\d+$/.test(piece) ? new RegExp(`(^|\\D)${piece}(\\D|$)`).test(text) : text.includes(piece);
      assert.ok(!found, `${piece} in: ${text.slice(0, 300)}`);
    }
  }
};

// Statements that echo the password, plain and encoded: the stand-in clients print their arguments, so the answer
// holds them unless they are hidden.
const STATEMENTS = [`select '${PASSWORD}', '${ENCODED}'`, `select '${ENCODED}'`];

test('start: the string from a variable and from a command reaches the client; no part of it is in a record, and the password in no output', LIMIT, async () => {
  const command = { command: [process.execPath, fakeSecretCmd] };
  const world = await sqlWorld({
    postgres: [{
      name: 'orders', uriEnv: 'SHOP_DB_URI', allow: ['regex(.*)'], description: 'orders db',
    }],
    mysql: [{ name: 'crm', uriEnv: 'CRM_DB_URI', allow: ['regex(.*)'] }],
    secrets: { CRM_DB_URI: command },
  }, {
    SHOP_DB_URI: `${URI}?channel_binding=require&schema=public`,
    FAKE_SECRET_OUT: Buffer.from(`${MY_URI}\n`).toString('base64'),
  });
  const run = launch(world, { pg: ['orders'], mysql: ['crm'] }, { limits: NO_LATE_OPENING });
  runs.add(run);
  await ready(run);
  const err = run.proc.stderr.text;
  // The opening line is in the audit log; the screen names the variable only in the line on what is not used.
  assert.deepEqual(openingsOf(world.auditLog, 'orders'), ['connection string from SHOP_DB_URI, read-only, TLS prefer']);
  assert.deepEqual(openingsOf(world.auditLog, 'crm'), ['connection string from CRM_DB_URI, read-only, TLS prefer']);
  assert.match(err, /\npg +UP +orders +orders db +1 rule\npg +WARN +orders +SHOP_DB_URI: not used: schema\n/);
  assert.match(err, rowRe('my', 'UP', 'crm', '1 rule'));
  const replies = [];
  const pgReply = await callTool('postgres_query', { target: 'orders', query: STATEMENTS[0] }, world.agentEnv);
  replies.push(pgReply);
  assert.equal(pgReply.isError, false, pgReply.text);
  const pg = reportOf(pgReply);
  const at = (name) => pg.argv[pg.argv.indexOf(name) + 1];
  assert.deepEqual([at('--host'), at('--port'), at('--dbname'), at('--username')], [HOST, String(PORT), DB, USER]);
  assert.deepEqual([pg.env.PGPASSWORD, pg.env.PGCHANNELBINDING], ['[hidden]', 'require']);
  assert.ok(!('SHOP_DB_URI' in pg.env) && !('CRM_DB_URI' in pg.env), 'the variable of the string is not passed on');
  const myReply = await callTool('mysql_query', { target: 'crm', query: STATEMENTS[1] }, world.agentEnv);
  replies.push(myReply);
  const my = reportOf(myReply);
  assert.ok(my.argv.includes(`--host=${HOST}`) && my.argv.includes(`--user=${USER}`), my.argv.join(' '));
  assert.equal(my.env.MYSQL_PWD, '[hidden]');
  replies.push(await callTool('list_targets', {}, world.agentEnv));
  replies.push(await callTool('postgres_query', { target: 'orders', query: 'select fail' }, world.agentEnv));
  const recorded = JSON.parse(fs.readFileSync(path.join(world.sessionDir, 'session.json'), 'utf8')).targets;
  const orders = recorded.find((t) => t.name === 'orders');
  assert.deepEqual([orders.host, orders.port, orders.user, orders.database, orders.uriEnv, orders.tlsNamed], [null, null, null, null, 'SHOP_DB_URI', false]);
  assert.equal('channelBinding' in orders, false);
  assert.equal(await stopWith(run), 0);
  // The statements of the agent are its own text, which the screen and the audit log show as it sent them.
  const own = ownTexts(world, run).map((text) => STATEMENTS.reduce((rest, statement) => rest.split(statement).join(''), text));
  notIn(own, PIECES);
  notIn(replies.map((reply) => reply.text), [PASSWORD, ENCODED]);
});

const NEON_SECRET = 'npgS3cr3tNeon7f3a';
const NEON_PASSWORD = `endpoint=ep-quiet-7f3a;${NEON_SECRET}`;
const JDBC_PASSWORD = 'jdbcS3cr3t+7f3a';
const SHORT = 'q7z';
const MORE_STATEMENTS = [`select '${NEON_PASSWORD}', '${NEON_SECRET}'`, `select '${JDBC_PASSWORD}', '${encodeURIComponent(JDBC_PASSWORD)}'`, `select '${SHORT}'`];

test('start: the Neon form, a jdbc password option and a short password: hidden in every answer and in no record; the short one is warned of', LIMIT, async () => {
  const world = await sqlWorld({
    postgres: [
      { name: 'neon', uriEnv: 'NEON_DB_URI', tls: 'require', allow: ['regex(.*)'] },
      { name: 'jdbc', uriEnv: 'JDBC_DB_URI', allow: ['regex(.*)'] },
      { name: 'short', uriEnv: 'SHORT_DB_URI', allow: ['regex(.*)'] },
    ],
  }, {
    NEON_DB_URI: `postgresql://neon_7f3a:${NEON_PASSWORD}@ep-quiet-7f3a.example.test/neondb?sslmode=require&channel_binding=require`,
    JDBC_DB_URI: `jdbc:postgresql://jdbc-7f3a.example.test:6543/jdbcdb?user=jdbc_7f3a&password=${encodeURIComponent(JDBC_PASSWORD)}`,
    SHORT_DB_URI: `postgres://short_7f3a:${SHORT}@short-7f3a.example.test/shortdb`,
  });
  const run = launch(world, { pg: ['neon', 'jdbc', 'short'] });
  runs.add(run);
  await ready(run);
  const err = run.proc.stderr.text;
  assert.match(err, rowRe('pg', 'WARN', 'neon', 'NEON_DB_URI: not used: sslmode'));
  assert.match(err, rowRe('pg', 'WARN', 'short', 'SHORT_DB_URI holds a secret with a part shorter than 8 characters: hiding it in output can give it away'));
  assert.ok(!/pg +WARN +(neon|jdbc) +[A-Z_]+ holds a secret/.test(err), err);
  const replies = [];
  for (const [target, statement] of [['neon', MORE_STATEMENTS[0]], ['jdbc', MORE_STATEMENTS[1]], ['short', MORE_STATEMENTS[2]]]) {
    const reply = await callTool('postgres_query', { target, query: statement }, world.agentEnv);
    assert.equal(reply.isError, false, reply.text);
    replies.push(reply);
  }
  const neon = reportOf(replies[0]);
  assert.deepEqual([neon.argv[neon.argv.indexOf('--username') + 1], neon.env.PGPASSWORD, neon.env.PGCHANNELBINDING, neon.env.PGSSLMODE], ['neon_7f3a', '[hidden]', 'require', 'require']);
  const jdbc = reportOf(replies[1]);
  assert.deepEqual([jdbc.argv[jdbc.argv.indexOf('--username') + 1], jdbc.argv[jdbc.argv.indexOf('--port') + 1], jdbc.env.PGPASSWORD], ['jdbc_7f3a', '6543', '[hidden]']);
  assert.equal(await stopWith(run), 0);
  const secrets = [NEON_PASSWORD, NEON_SECRET, JDBC_PASSWORD, encodeURIComponent(JDBC_PASSWORD)];
  notIn(replies.map((reply) => reply.text), [...secrets, SHORT]);
  const own = ownTexts(world, run).map((text) => MORE_STATEMENTS.reduce((rest, statement) => rest.split(statement).join(''), text));
  notIn(own, [...secrets, `:${SHORT}@`, 'ep-quiet-7f3a', 'neon_7f3a', 'jdbc-7f3a', 'jdbc_7f3a', 'short-7f3a', 'short_7f3a', 'neondb', 'jdbcdb', 'shortdb']);
});

test('start: each refused string skips its target with its text, and no piece of it is in any text', LIMIT, async () => {
  const pick = REFUSED.filter(([why]) => ['two lines', 'a key=value string', 'a database that is a key=value string', 'several servers', 'no password', 'an empty password', 'the option host', 'TLS asked for, without tls on the target', 'a client certificate'].includes(why));
  const variable = (i) => `BAD_${i}_URI`;
  const world = await sqlWorld({
    postgres: pick.map((_, i) => ({ name: `bad${i}`, uriEnv: variable(i), allow: ['regex(.*)'] })),
  }, Object.fromEntries(pick.map(([, uri], i) => [variable(i), uri])));
  const run = launch(world, { pg: pick.map((_, i) => `bad${i}`) });
  runs.add(run);
  assert.equal(await run.done, 1);
  const err = run.proc.stderr.text;
  pick.forEach(([why, , text], i) => {
    assert.match(err, rowRe('pg', 'SKIPPED', `bad${i}`, `${variable(i)}${text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}`), why);
  });
  notIn(ownTexts(world, run), REFUSED_PIECES);
});

const MOVED = 'now connects to another server';
const movedLines = (text) => text.split('\n').filter((line) => line.includes(MOVED));
const auditMoved = (world) => fs.readFileSync(world.auditLog, 'utf8').trim().split('\n').map((line) => JSON.parse(line))
  .filter((entry) => entry.message?.includes(MOVED));

test('start: a reconnect reads the string again, and the new server is used from then on; another server is said once, compared with the last one used', LIMIT, async () => {
  const valueFile = path.join(tempDir('ks-urienv-again-'), 'value');
  trackDir(path.dirname(valueFile));
  fs.writeFileSync(valueFile, URI);
  const world = await sqlWorld({
    postgres: [
      { name: 'orders', uriEnv: 'SHOP_DB_URI', allow: ['regex(.*)'] },
      {
        name: 'plain', host: 'db1.example.test', database: 'shop', user: 'agent_ro', passwordEnv: 'PLAIN_DB_PASSWORD', allow: ['regex(.*)'],
      },
    ],
    secrets: { SHOP_DB_URI: { command: [process.execPath, fakeSecretCmd] } },
  }, { FAKE_SECRET_OUT_FILE: valueFile, PLAIN_DB_PASSWORD: 'pw-plain-long-enough-7f3a' });
  const run = launch(world, { pg: ['orders', 'plain'] }, { limits: { followMs: 50 } });
  runs.add(run);
  await ready(run);
  await waitFor(() => fs.existsSync(world.controlSocket), 20000, 'the control socket');
  const hostOf = async () => {
    const pg = reportOf(await callTool('postgres_query', { target: 'orders', query: 'select 1' }, world.agentEnv));
    return [pg.argv[pg.argv.indexOf('--host') + 1], pg.argv[pg.argv.indexOf('--username') + 1]];
  };
  const again = async (name, end) => {
    const messages = [];
    assert.deepEqual(await askControl(world.controlSocket, name, (message) => messages.push(message)), { end }, JSON.stringify(messages));
    return messages;
  };
  assert.deepEqual(await hostOf(), [HOST, USER]);
  // The same string again: no line.
  assert.ok(!JSON.stringify(await again('orders', 0)).includes(MOVED));
  // A reconnect that fails with another server in its string, then one with the first string again: the server last
  // used is the first one, so no line.
  fs.writeFileSync(valueFile, 'postgres://other_7f3a:pw-other-7f3a@failed-7f3a.example.test/');
  await again('orders', 1);
  fs.writeFileSync(valueFile, URI);
  assert.ok(!JSON.stringify(await again('orders', 0)).includes(MOVED));
  assert.deepEqual(movedLines(run.proc.stderr.text), []);
  // Another server: the line, once, to the command, on the screen of start and in the audit log.
  const other = 'other-7f3a.example.test';
  fs.writeFileSync(valueFile, `postgres://other_7f3a:pw-other-7f3a@${other}/${DB}`);
  const messages = await again('orders', 0);
  assert.deepEqual(messages.filter((message) => JSON.stringify(message).includes(MOVED)), [{ error: `pg orders WARN ${MOVED} (SHOP_DB_URI changed)` }]);
  assert.deepEqual(await hostOf(), [other, 'other_7f3a']);
  // A target without uriEnv: no line.
  assert.ok(!JSON.stringify(await again('plain', 0)).includes(MOVED));
  assert.equal(await stopWith(run), 0);
  assert.equal(movedLines(run.proc.stderr.text).length, 1, run.proc.stderr.text);
  assert.match(movedLines(run.proc.stderr.text)[0], /pg +orders +WARN +now connects to another server \(SHOP_DB_URI changed\)$/);
  assert.deepEqual(auditMoved(world).map(({ event, target, message }) => ({ event, target, message })), [{
    event: 'target_warn', target: 'orders', message: `${MOVED} (SHOP_DB_URI changed)`,
  }]);
  notIn(ownTexts(world, run), [...PIECES, other, 'other_7f3a', 'pw-other-7f3a', 'failed-7f3a', 'pw-plain-long-enough-7f3a']);
});

test('start: a mysql target whose string names another server at a reconnect gets the line once', LIMIT, async () => {
  const valueFile = path.join(tempDir('ks-urienv-my-again-'), 'value');
  trackDir(path.dirname(valueFile));
  fs.writeFileSync(valueFile, MY_URI);
  const world = await sqlWorld({
    mysql: [{ name: 'crm', uriEnv: 'CRM_DB_URI', allow: ['regex(.*)'] }],
    secrets: { CRM_DB_URI: { command: [process.execPath, fakeSecretCmd] } },
  }, { FAKE_SECRET_OUT_FILE: valueFile });
  const run = launch(world, { mysql: ['crm'] }, { limits: { followMs: 50 } });
  runs.add(run);
  await ready(run);
  await waitFor(() => fs.existsSync(world.controlSocket), 20000, 'the control socket');
  const other = 'my-other-7f3a.example.test';
  fs.writeFileSync(valueFile, `mysql://other_7f3a:pw-other-7f3a@${other}/${DB}`);
  const messages = [];
  assert.deepEqual(await askControl(world.controlSocket, 'crm', (message) => messages.push(message)), { end: 0 }, JSON.stringify(messages));
  assert.deepEqual(messages.filter((message) => JSON.stringify(message).includes(MOVED)), [{ error: `my crm WARN ${MOVED} (CRM_DB_URI changed)` }]);
  assert.equal(await stopWith(run), 0);
  assert.equal(movedLines(run.proc.stderr.text).length, 1, run.proc.stderr.text);
  assert.match(movedLines(run.proc.stderr.text)[0], /my +crm +WARN +now connects to another server \(CRM_DB_URI changed\)$/);
  assert.deepEqual(auditMoved(world).map(({ event, target, message }) => ({ event, target, message })), [{
    event: 'target_warn', target: 'crm', message: `${MOVED} (CRM_DB_URI changed)`,
  }]);
  notIn(ownTexts(world, run), [...PIECES, other, 'other_7f3a', 'pw-other-7f3a']);
});

test('ksproxy doctor: a target with a string passes, and nothing of the string is on the screen', async () => {
  const world = await sqlWorld({ postgres: [{ name: 'orders', uriEnv: 'SHOP_DB_URI', allow: ['regex(.*)'] }] }, { SHOP_DB_URI: `${URI}?schema=public` });
  const proc = fakeProcess();
  const code = await main(['doctor', '--pg', 'orders'], world.env, { process: proc });
  assert.equal(code, 0, proc.stdout.text);
  assert.match(proc.stdout.text, /pg +orders +OK +select 1 answered\n/);
  assert.match(proc.stdout.text, /pg +orders +WARN +SHOP_DB_URI: not used: schema\n/);
  notIn([proc.stdout.text, proc.stderr.text], PIECES);
});

// ---------- through a tunnel ----------

const key = (name) => ['KSPROXY', name].join('_');
const service = await startService();
after(async () => {
  cleanupAll();
  await service.close();
});

// A call of the target, then a connection to the listener of its tunnel while a slow call holds it, until ssh was asked
// for address; gives the report of the first call.
async function streamTo(world, target, address, tool = 'postgres_query') {
  const report = reportOf(await callTool(tool, { target, query: 'select 1' }, world.agentEnv));
  const written = report.argv.find((arg) => arg.startsWith('--port='));
  const port = Number(written === undefined ? report.argv[report.argv.indexOf('--port') + 1] : written.slice('--port='.length));
  assert.ok(port > 0, JSON.stringify(report.argv));
  const slow = callTool(tool, { target, query: 'select slow', timeout_seconds: 2 }, world.agentEnv);
  const sshLog = world.env[key('FAKE_SSH_LOG')];
  let socket;
  await waitFor(() => {
    socket?.destroy();
    socket = net.connect({ host: '127.0.0.1', port });
    socket.on('error', () => {});
    return fs.readFileSync(sshLog, 'utf8').includes(`"-W","${address}"`);
  }, 20000, `the stream to ${address}`);
  socket.destroy();
  await slow;
  return report;
}

test('start: a target with a string behind a tunnel: the tunnel goes to the host and port of the string, and the client gets the tunnel', LIMIT, async () => {
  const movingFile = path.join(tempDir('ks-urienv-moving-'), 'value');
  trackDir(path.dirname(movingFile));
  fs.writeFileSync(movingFile, `postgres://u_moving:pw-moving-7f3a@${HOST}/${DB}`);
  const world = await sqlWorld({
    postgres: [
      { name: 'far', uriEnv: 'SHOP_DB_URI', allow: ['regex(.*)'], tunnel: { host: 'bastion1' } },
      { name: 'broken', uriEnv: 'BROKEN_DB_URI', allow: ['regex(.*)'], tunnel: { host: 'bastion1' } },
      {
        name: 'moving', uriEnv: 'MOVING_DB_URI', allow: ['regex(.*)'], tunnel: { host: 'bastion1' },
      },
    ],
    mysql: [
      { name: 'strict', uriEnv: 'STRICT_DB_URI', allow: ['regex(.*)'], tunnel: { host: 'bastion1' } },
      { name: 'local', uriEnv: 'LOCAL_DB_URI', allow: ['regex(.*)'], tunnel: { host: 'bastion1' } },
    ],
    secrets: { MOVING_DB_URI: { command: [process.execPath, fakeSecretCmd] } },
  }, {
    SHOP_DB_URI: URI,
    BROKEN_DB_URI: `postgres://u-7f3a:p4ss-7f3a@${HOST},evil-7f3a.example.test/${DB}`,
    STRICT_DB_URI: `mysql://u-7f3a:p4ss-7f3a@${HOST}/${DB}?ssl-mode=VERIFY_IDENTITY`,
    LOCAL_DB_URI: `mysql://${USER}:${ENCODED}@localhost:3307/${DB}`,
    FAKE_SECRET_OUT_FILE: movingFile,
    [key('FAKE_SSH_STREAM_PORT')]: String(service.port),
    [key('HEALTH_MS')]: '600000',
  });
  world.env[key('FAKE_SSH_LOG')] = path.join(world.base, 'ssh.log');
  world.env[key('FAKE_SSH_PID_LOG')] = path.join(world.base, 'pids');
  const run = launch(world, { pg: ['far', 'broken', 'moving'], mysql: ['strict', 'local'] });
  runs.add(run);
  await ready(run);
  await waitFor(() => fs.existsSync(world.controlSocket), 20000, 'the control socket');
  try {
    const err = run.proc.stderr.text;
    // The OPENING row (at once, for a route) has no connection; the audit log keeps the opening line.
    assert.match(err, rowRe('pg', 'OPENING', 'far'));
    assert.deepEqual(openingsOf(world.auditLog, 'far'), ['connection string from SHOP_DB_URI, read-only, TLS prefer, through bastion1']);
    assert.match(err, rowRe('pg', 'SKIPPED', 'broken', `BROKEN_DB_URI${STRING_TEXTS.severalServers}`));
    assert.ok(err.includes(`STRICT_DB_URI${ASKS.myVerifyTunnel}\n`), err);
    assert.match(err, rowRe('my', 'SKIPPED', 'strict', 'STRICT_DB_URI asks for TLS.*'));
    const pg = reportOf(await callTool('postgres_query', { target: 'far', query: 'select 1' }, world.agentEnv));
    assert.equal(pg.argv[pg.argv.indexOf('--host') + 1], HOST);
    const port = Number(pg.argv[pg.argv.indexOf('--port') + 1]);
    assert.notEqual(port, PORT);
    assert.equal(pg.env.PGHOSTADDR, '127.0.0.1');
    await streamTo(world, 'far', `${HOST}:${PORT}`);
    // localhost on mysql through a tunnel: the route goes to localhost of the far side, the client to the tunnel over TCP.
    assert.deepEqual(openingsOf(world.auditLog, 'local'), ['connection string from LOCAL_DB_URI, read-only, TLS prefer, through bastion1']);
    const local = await streamTo(world, 'local', 'localhost:3307', 'mysql_query');
    assert.ok(local.argv.includes('--host=127.0.0.1') && local.argv.includes('--protocol=TCP') && local.argv.includes(`--user=${USER}`), JSON.stringify(local.argv));
    // A reconnect after the command gives a string with another server: the tunnel goes there from then on.
    await streamTo(world, 'moving', `${HOST}:5432`);
    fs.writeFileSync(movingFile, `postgres://other_7f3a:pw-other-7f3a@other-7f3a.example.test:6544/${DB}`);
    const messages = [];
    assert.deepEqual(await askControl(world.controlSocket, 'moving', (message) => messages.push(message)), { end: 0 }, JSON.stringify(messages));
    assert.ok(JSON.stringify(messages).includes(`pg moving WARN ${MOVED} (MOVING_DB_URI changed)`), JSON.stringify(messages));
    const moved = await streamTo(world, 'moving', 'other-7f3a.example.test:6544');
    assert.equal(moved.argv[moved.argv.indexOf('--host') + 1], 'other-7f3a.example.test');
  } finally {
    await stopWith(run);
  }
  assert.equal(movedLines(run.proc.stderr.text).length, 1, run.proc.stderr.text);
  assert.match(movedLines(run.proc.stderr.text)[0], /pg +moving +WARN +now connects to another server \(MOVING_DB_URI changed\)$/);
  assert.deepEqual(auditMoved(world).map(({ event, target, message }) => ({ event, target, message })), [{
    event: 'target_warn', target: 'moving', message: `${MOVED} (MOVING_DB_URI changed)`,
  }]);
  notIn(ownTexts(world, run), [...PIECES, ...REFUSED_PIECES, 'other-7f3a', 'other_7f3a', 'pw-other-7f3a', '6544', 'u_moving', 'pw-moving-7f3a']);
  await noChildLeft(world.env[key('FAKE_SSH_PID_LOG')], 'every ssh to end');
});

test('start, a reconnect and doctor: a target with a string and a portforward opens when the string names the server of "to", and no text shows another one', LIMIT, async () => {
  const movingFile = path.join(tempDir('ks-urienv-pf-'), 'value');
  trackDir(path.dirname(movingFile));
  fs.writeFileSync(movingFile, MY_URI);
  const OTHER = 'its address is not the one of portforward shop-way';
  const world = await sqlWorld({
    portforwards: { ssh: [{ name: 'shop-way', to: `${HOST.toUpperCase()}:${PORT}`, host: 'bastion1' }] },
    postgres: [
      {
        name: 'far', uriEnv: 'SHOP_DB_URI', allow: ['regex(.*)'], portforward: 'shop-way',
      },
      {
        name: 'wrong', uriEnv: 'WRONG_DB_URI', allow: ['regex(.*)'], portforward: 'shop-way',
      },
    ],
    mysql: [{
      name: 'moving', uriEnv: 'MOVING_DB_URI', allow: ['regex(.*)'], portforward: 'shop-way',
    }],
    secrets: { MOVING_DB_URI: { command: [process.execPath, fakeSecretCmd] } },
  }, {
    SHOP_DB_URI: URI,
    WRONG_DB_URI: `postgres://u-7f3a:p4ss-7f3a@wrong-7f3a.example.test:${PORT}/${DB}`,
    FAKE_SECRET_OUT_FILE: movingFile,
    [key('FAKE_SSH_STREAM_PORT')]: String(service.port),
    [key('HEALTH_MS')]: '600000',
  });
  world.env[key('FAKE_SSH_LOG')] = path.join(world.base, 'ssh.log');
  world.env[key('FAKE_SSH_PID_LOG')] = path.join(world.base, 'pids');
  const run = launch(world, { pg: ['far', 'wrong'], mysql: ['moving'] });
  runs.add(run);
  await ready(run);
  await waitFor(() => fs.existsSync(world.controlSocket), 20000, 'the control socket');
  const proc = fakeProcess();
  try {
    const err = run.proc.stderr.text;
    assert.match(err, rowRe('pg', 'UP', 'far', '1 rule'));
    assert.match(err, rowRe('pg', 'SKIPPED', 'wrong', OTHER));
    assert.deepEqual(openingsOf(world.auditLog, 'wrong'), ['connection string from WRONG_DB_URI, read-only, TLS prefer, through portforward shop-way']);
    const pg = await streamTo(world, 'far', `${HOST}:${PORT}`);
    assert.equal(pg.argv[pg.argv.indexOf('--host') + 1], HOST);
    assert.equal(pg.env.PGHOSTADDR, '127.0.0.1');
    // A string that names another server at a reconnect, then the first one again.
    const again = async (end) => {
      const messages = [];
      assert.deepEqual(await askControl(world.controlSocket, 'moving', (message) => messages.push(message)), { end }, JSON.stringify(messages));
      return JSON.stringify(messages);
    };
    fs.writeFileSync(movingFile, `mysql://other_7f3a:pw-other-7f3a@other-7f3a.example.test:6544/${DB}`);
    assert.ok((await again(1)).includes(`my moving SKIPPED ${OTHER}`));
    fs.writeFileSync(movingFile, MY_URI);
    assert.ok(!(await again(0)).includes(MOVED));
  } finally {
    await stopWith(run);
  }
  assert.equal(await main(['doctor', '--pg', 'far,wrong'], world.env, { process: proc }), 1, proc.stdout.text);
  assert.match(proc.stdout.text, /pg +far +OK +select 1 answered\n/);
  assert.ok(proc.stdout.text.includes(OTHER), proc.stdout.text);
  notIn([...ownTexts(world, run), proc.stdout.text, proc.stderr.text], [...PIECES, HOST.toUpperCase(), 'u-7f3a', 'p4ss-7f3a', 'wrong-7f3a', 'other-7f3a', 'other_7f3a', 'pw-other-7f3a', '6544']);
  await noChildLeft(world.env[key('FAKE_SSH_PID_LOG')], 'every ssh to end');
});
