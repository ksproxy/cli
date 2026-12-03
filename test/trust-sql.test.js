import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import postgres, { psqlInvocation } from '../src/kinds/postgres/index.js';
import mysql, { mysqlInvocation } from '../src/kinds/mysql/index.js';
import { tlsFailure } from '../src/kinds/engines/sql-service.js';
import { validateInventory } from '../src/inventory.js';
import { withProject } from '../src/paths.js';
import { BUNDLE_FILE, bundleText, removeBundle, writeBundle } from '../src/trust.js';
import { main } from '../src/cli.js';
import { callTool } from '../src/tools.js';
import { testCertificate } from './fixtures/self-signed.js';
import {
  cleanupAll, fakeProcess, launch, makeWorld, ready, stopWith, trackDir, waitFor,
} from './start-helpers.js';
import { TLS_TEXT } from './sql-fixed.js';
import { tempDir } from './temp.js';

// The bundle of the extra CAs for psql and mysql: start and doctor write it before the targets open, only a "verify"
// target without a caFile of its own uses it, and it is gone when start stops and when doctor ends. Every test gives
// its own tls module, so the real list of CAs of this process is never touched; the clients are the stand-ins.

// Every start of a test is stopped at the end, also one whose test failed before it stopped it.
const active = new Set();
after(async () => {
  for (const run of active) run.proc.emit('SIGINT');
  await Promise.allSettled([...active].map((run) => run.done));
  cleanupAll();
});
function track(run) {
  active.add(run);
  run.done.then(() => active.delete(run), () => active.delete(run));
  return run;
}

const key = (...parts) => ['KSPROXY', ...parts].join('_');
const PSQL_KEY = key('PSQL');
const MYSQL_KEY = key('MYSQL');
const STATE_KEY = key('STATE', 'DIR');
const CONFIG_KEY = key('CONFIG', 'DIR');
const PROJECT_KEY = key('PROJECT');
const fakePsql = fileURLToPath(new URL('./fixtures/fake-psql.js', import.meta.url));
const fakeMysql = fileURLToPath(new URL('./fixtures/fake-mysql.js', import.meta.url));
const PG_VAR = 'TRUST_SQL_PG_PASSWORD';
const MY_VAR = 'TRUST_SQL_MY_PASSWORD';
const PG_SECRET = 'pg-S3CR3T-a41c07-unmistakable';
const MY_SECRET = 'my-S3CR3T-5be912-unmistakable';
const BUNDLE = '/nonexistent-ks/st/session/extra-ca-bundle.pem';
const BAD = 'bad-cert.example.com';
const OLD = 'old-libpq.example.com';
const UNTIL = new Date('2049-12-31T00:00:00Z');
const caOf = (name) => testCertificate({ subject: [['CN', name]], notBefore: new Date('2026-01-01T00:00:00Z'), notAfter: UNTIL }).cert;
// Node's own CAs as the tls module gives them: the first one without a newline at the end, as Node gives its own.
const DEFAULTS = [caOf('Default Root One').trimEnd(), caOf('Default Root Two')];
// The CAs of the system's store as the tls module gives them: one of its own, and the first default one again with a
// newline at the end, as macOS lists a root that Node also has under --use-system-ca. That one is in the bundle once.
const SYSTEM_ROOT = caOf('System Root One');
const SYSTEM = [SYSTEM_ROOT, `${DEFAULTS[0]}\n`];
// What the bundle holds with these lists and the extra CA pem: the default CAs, the system's own one, then the extra.
const bundleOf = (pem) => `${DEFAULTS[0]}\n${DEFAULTS[1]}${SYSTEM_ROOT}${pem}`;
const escaped = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

const pgEntry = (extra = {}) => ({
  name: 'shop', host: 'db.internal', port: 5433, database: 'shop', user: 'agent_ro', passwordEnv: PG_VAR, allow: ['select ...'], ...extra,
});
const myEntry = (extra = {}) => ({
  name: 'crm', host: 'db.internal', database: 'crm', user: 'agent_ro', passwordEnv: MY_VAR, allow: ['select ...'], ...extra,
});
const onePg = (extra) => validateInventory({ postgres: [pgEntry(extra)] }).postgres[0];
const oneMy = (extra) => validateInventory({ mysql: [myEntry(extra)] }).mysql[0];

// A tls module of the test's own. After the set it gives the list back in another order, as Node gives it in its own
// order and text: the bundle must hold the CAs of before the set, never the list read after it. The system's list
// differs from the default one, and how often it was read is counted.
function fakeTls(defaults = DEFAULTS) {
  const fake = { sets: [], current: defaults, systemReads: 0 };
  fake.getCACertificates = (type) => {
    if (type === 'system') {
      fake.systemReads += 1;
      return SYSTEM;
    }
    assert.equal(type, 'default');
    return fake.current;
  };
  fake.setDefaultCACertificates = (list) => {
    fake.sets.push(list);
    fake.current = [...list].reverse();
  };
  return fake;
}

// A stand-in client that writes what it got to log, one JSON line per start: the CA file it was given (PGSSLROOTCERT,
// or the value of --ssl-ca), and, when that is a file, its mode and its text as they were while the client ran. Then
// it runs the stand-in fake as it is, which answers as before.
function recorder(dir, name, fake, log) {
  const file = path.join(dir, `${name}.mjs`);
  fs.writeFileSync(file, `#!/usr/bin/env node
import fs from 'node:fs';
const ca = process.argv.find((arg) => arg.startsWith('--ssl-ca='));
const file = process.env.PGSSLROOTCERT ?? (ca === undefined ? null : ca.slice('--ssl-ca='.length));
let seen = null;
if (file !== null && file !== 'system') {
  try {
    seen = { mode: fs.statSync(file).mode & 0o777, text: fs.readFileSync(file, 'utf8') };
  } catch {
    seen = 'missing';
  }
}
fs.appendFileSync(${JSON.stringify(log)}, JSON.stringify({ file, seen, version: process.argv.includes('--version') }) + '\\n');
await import(${JSON.stringify(pathToFileURL(fake).href)});
`, { mode: 0o755 });
  return file;
}

const readLog = (log) => (fs.existsSync(log) ? fs.readFileSync(log, 'utf8').trim().split('\n').map((line) => JSON.parse(line)) : []);

test('writeBundle writes the CAs of before, the system ones, then the extra ones, mode 0600; without a result nothing; removeBundle never throws', () => {
  const dir = tempDir('ks-bundle-');
  const extra = { pem: new crypto.X509Certificate(caOf('Proxy Root CA')).toString() };
  for (const none of [null, undefined]) {
    assert.equal(writeBundle(dir, none), null);
    assert.deepEqual(fs.readdirSync(dir), []);
  }
  const result = { before: DEFAULTS, system: SYSTEM, certificates: [extra] };
  const file = writeBundle(dir, result);
  assert.equal(BUNDLE_FILE, 'extra-ca-bundle.pem');
  assert.equal(file, path.join(dir, BUNDLE_FILE));
  assert.equal(fs.readFileSync(file, 'utf8'), bundleOf(extra.pem));
  assert.equal(fs.readFileSync(file, 'utf8'), bundleText(result));
  assert.equal(fs.statSync(file).mode & 0o777, 0o600);
  // A second write replaces the file as a whole: a reader never sees a part.
  assert.equal(writeBundle(dir, { before: [], system: [], certificates: [extra] }), file);
  assert.equal(fs.readFileSync(file, 'utf8'), extra.pem);
  assert.deepEqual(fs.readdirSync(dir), [BUNDLE_FILE]);
  removeBundle(dir);
  assert.deepEqual(fs.readdirSync(dir), []);
  removeBundle(dir);
  removeBundle(path.join(dir, 'gone'));
  // A folder in its place cannot be removed as a file: it is left, and nothing is thrown.
  fs.mkdirSync(path.join(file, 'inside'), { recursive: true });
  removeBundle(dir);
  assert.equal(fs.statSync(file).isDirectory(), true);
});

test('psqlInvocation and mysqlInvocation take the bundle only where no caFile is named; nothing else changes', () => {
  const base = {
    host: 'db.internal', port: 5432, database: 'shop', user: 'agent_ro', readOnly: true,
  };
  const pgSsl = (target, caBundle) => {
    const { childEnv } = psqlInvocation({ ...base, ...target }, 's', { password: 'pw', timeoutMs: 1000, caBundle });
    return Object.fromEntries(Object.entries(childEnv).filter(([name]) => name.startsWith('PGSSL')));
  };
  assert.deepEqual(pgSsl({ tls: 'verify', caFile: null }, BUNDLE), { PGSSLMODE: 'verify-full', PGSSLROOTCERT: BUNDLE });
  assert.deepEqual(pgSsl({ tls: 'verify', caFile: '/ca/db.pem' }, BUNDLE), { PGSSLMODE: 'verify-full', PGSSLROOTCERT: '/ca/db.pem' });
  for (const none of [null, undefined]) {
    assert.deepEqual(pgSsl({ tls: 'verify', caFile: null }, none), { PGSSLMODE: 'verify-full', PGSSLROOTCERT: 'system' });
  }
  assert.deepEqual(pgSsl({ tls: 'require', caFile: null }, BUNDLE), { PGSSLMODE: 'require' });
  assert.deepEqual(pgSsl({ tls: 'prefer', caFile: null }, BUNDLE), { PGSSLMODE: 'prefer' });
  // With the bundle only PGSSLROOTCERT differs; the arguments, the statement and every other variable stay.
  const verify = { ...base, tls: 'verify', caFile: null };
  const bundled = psqlInvocation(verify, 'select 1', { password: 'pw', timeoutMs: 1000, caBundle: BUNDLE });
  const plain = psqlInvocation(verify, 'select 1', { password: 'pw', timeoutMs: 1000 });
  assert.deepEqual({ ...bundled, childEnv: { ...bundled.childEnv, PGSSLROOTCERT: 'system' } }, plain);

  const myTls = (target, caBundle) => {
    const { fixedArgs } = mysqlInvocation({ ...base, port: 3306, ...target }, 's', { password: 'pw', caBundle });
    assert.ok(fixedArgs.at(-1).startsWith('--init-command='));
    return fixedArgs.slice(fixedArgs.indexOf('--user=agent_ro') + 1, -1);
  };
  assert.deepEqual(myTls({ tls: 'verify', caFile: null, family: 'mysql' }, BUNDLE), ['--ssl-mode=VERIFY_IDENTITY', `--ssl-ca=${BUNDLE}`]);
  assert.deepEqual(myTls({ tls: 'verify', caFile: null, family: 'mariadb' }, BUNDLE), ['--ssl', '--ssl-verify-server-cert', `--ssl-ca=${BUNDLE}`]);
  assert.deepEqual(myTls({ tls: 'verify', caFile: '/ca/db.pem', family: 'mysql' }, BUNDLE), ['--ssl-mode=VERIFY_IDENTITY', '--ssl-ca=/ca/db.pem']);
  assert.deepEqual(myTls({ tls: 'verify', caFile: '/ca/db.pem', family: 'mariadb' }, BUNDLE), ['--ssl', '--ssl-verify-server-cert', '--ssl-ca=/ca/db.pem']);
  for (const none of [null, undefined]) {
    assert.deepEqual(myTls({ tls: 'verify', caFile: null, family: 'mysql' }, none), ['--ssl-mode=VERIFY_IDENTITY']);
  }
  assert.deepEqual(myTls({ tls: 'prefer', caFile: null }, BUNDLE), []);
});

test('the opening line and the way out of a certificate that did not verify name the extra CAs only for a target that uses them', () => {
  const ctx = { extraCaBundle: BUNDLE };
  assert.equal(postgres.openingMessage(onePg({ tls: 'verify' }), ctx), 'agent_ro@db.internal:5433/shop, read-only, TLS verify with the extra CAs');
  assert.equal(mysql.openingMessage(oneMy({ tls: 'verify', readOnly: false }), ctx), 'agent_ro@db.internal:3306/crm, read-write, TLS verify with the extra CAs');
  assert.equal(postgres.openingMessage(onePg({ caFile: '/ca/db.pem' }), ctx), 'agent_ro@db.internal:5433/shop, read-only, TLS verify with caFile');
  assert.equal(postgres.openingMessage(onePg({ tls: 'require' }), ctx), 'agent_ro@db.internal:5433/shop, read-only, TLS require');
  assert.equal(mysql.openingMessage(oneMy(), ctx), 'agent_ro@db.internal:3306/crm, read-only, TLS prefer');
  // Without the extra CAs the line is what it was.
  for (const none of [{ extraCaBundle: null }, {}, undefined]) {
    assert.equal(postgres.openingMessage(onePg({ tls: 'verify' }), none), 'agent_ro@db.internal:5433/shop, read-only, TLS verify');
  }

  const cert = 'psql: error: connection to server at "db" (192.0.2.4), port 5432 failed: SSL error: certificate verify failed';
  const verify = { host: BAD, tls: 'verify', caFile: null };
  assert.deepEqual(tlsFailure(cert, verify, BUNDLE), { error: TLS_TEXT.CERT, wayOut: TLS_TEXT.BUNDLE_WAY(BAD) });
  assert.deepEqual(tlsFailure(cert, verify, null), { error: TLS_TEXT.CERT, wayOut: TLS_TEXT.SYSTEM_WAY(BAD) });
  assert.deepEqual(tlsFailure(cert, verify), { error: TLS_TEXT.CERT, wayOut: TLS_TEXT.SYSTEM_WAY(BAD) });
  assert.deepEqual(tlsFailure(cert, { ...verify, caFile: '/ca/db.pem' }, BUNDLE), { error: TLS_TEXT.CERT, wayOut: TLS_TEXT.CA_WAY(BAD) });
  // The other failures and the texts that are not about TLS do not change.
  assert.deepEqual(tlsFailure('server does not support SSL, but SSL was required', verify, BUNDLE), { error: TLS_TEXT.NO_TLS, wayOut: TLS_TEXT.NONE_WAY('verify') });
  assert.equal(tlsFailure('FATAL:  password authentication failed for user "agent_ro"', verify, BUNDLE), null);
});

// A temporary home and PATH for open, perform and doctor: psql and mysql are recorders in front of the stand-ins.
function unitWorld() {
  const base = fs.realpathSync(tempDir('ks-trustsql-'));
  const bin = path.join(base, 'bin');
  fs.mkdirSync(bin);
  const log = path.join(base, 'seen.log');
  const psql = recorder(bin, 'psql-seen', fakePsql, log);
  const my = recorder(bin, 'mysql-seen', fakeMysql, log);
  const ca = path.join(base, 'db-ca.pem');
  fs.writeFileSync(ca, 'a made-up CA\n');
  const bundle = path.join(base, BUNDLE_FILE);
  fs.writeFileSync(bundle, 'a made-up bundle\n', { mode: 0o600 });
  const env = {
    PATH: `${bin}:${process.env.PATH}`, HOME: base, [PSQL_KEY]: psql, [MYSQL_KEY]: my, [STATE_KEY]: path.join(base, 'st'), [CONFIG_KEY]: path.join(base, 'cfg'),
  };
  const said = [];
  const secrets = { [PG_VAR]: PG_SECRET, [MY_VAR]: MY_SECRET };
  return {
    psql,
    my,
    ca,
    bundle,
    env,
    said,
    secrets,
    // The CA files the clients got, each start once, then forgotten.
    files() {
      const lines = readLog(log).filter((line) => !line.version).map((line) => line.file);
      fs.rmSync(log, { force: true });
      return lines;
    },
    ctx: (extra = {}) => ({
      env, secrets, signal: new AbortController().signal, say: (text) => said.push(text), timeoutMs: 10000, ...extra,
    }),
  };
}

test('open: only a verify target without a caFile checks TLS with the bundle and keeps it; the others are what they were', async () => {
  const w = unitWorld();
  const ctx = w.ctx({ extraCaBundle: w.bundle });
  assert.deepEqual(await postgres.open(onePg({ tls: 'verify' }), ctx), { ok: true, extras: { program: w.psql, caBundle: w.bundle } });
  assert.deepEqual(w.files(), [w.bundle]);
  assert.deepEqual(await postgres.open(onePg({ caFile: w.ca }), ctx), { ok: true, extras: { program: w.psql } });
  assert.deepEqual(w.files(), [w.ca]);
  assert.deepEqual(await postgres.open(onePg({ tls: 'require' }), ctx), { ok: true, extras: { program: w.psql } });
  assert.deepEqual(w.files(), [null]);
  assert.deepEqual(await postgres.open(onePg(), ctx), { ok: true, extras: { program: w.psql } });
  assert.deepEqual(w.files(), [], 'prefer runs nothing, as before');
  assert.deepEqual(await mysql.open(oneMy({ tls: 'verify' }), ctx), { ok: true, extras: { program: w.my, family: 'mysql', caBundle: w.bundle } });
  assert.deepEqual(w.files(), [w.bundle]);
  assert.deepEqual(await mysql.open(oneMy({ caFile: w.ca }), ctx), { ok: true, extras: { program: w.my, family: 'mysql' } });
  assert.deepEqual(w.files(), [w.ca]);
  assert.deepEqual(await mysql.open(oneMy({ tls: 'require' }), ctx), { ok: true, extras: { program: w.my, family: 'mysql' } });
  assert.deepEqual(w.files(), [null]);
  // Without the extra CAs, null or not given, verify checks against the system's CAs and keeps nothing more.
  for (const none of [w.ctx({ extraCaBundle: null }), w.ctx()]) {
    assert.deepEqual(await postgres.open(onePg({ tls: 'verify' }), none), { ok: true, extras: { program: w.psql } });
    assert.deepEqual(w.files(), ['system']);
    assert.deepEqual(await mysql.open(oneMy({ tls: 'verify' }), none), { ok: true, extras: { program: w.my, family: 'mysql' } });
    assert.deepEqual(w.files(), [null]);
  }

  // A libpq older than 16 fails only on PGSSLROOTCERT=system: with the bundle that psql is enough.
  assert.deepEqual(await postgres.open(onePg({ host: OLD, tls: 'verify' }), ctx), { ok: true, extras: { program: w.psql, caBundle: w.bundle } });
  assert.deepEqual(await postgres.open(onePg({ host: OLD, tls: 'verify' }), w.ctx()), { ok: false, error: TLS_TEXT.OLD_PSQL });
  // A certificate that does not verify against the bundle: the way out names the extra CAs.
  w.said.length = 0;
  assert.deepEqual(await postgres.open(onePg({ host: BAD, tls: 'verify' }), ctx), { ok: false, error: TLS_TEXT.CERT });
  assert.deepEqual(await mysql.open(oneMy({ host: BAD, tls: 'verify' }), ctx), { ok: false, error: TLS_TEXT.CERT });
  assert.deepEqual(await postgres.open(onePg({ host: BAD, caFile: w.ca }), ctx), { ok: false, error: TLS_TEXT.CERT });
  assert.deepEqual(await postgres.open(onePg({ host: BAD, tls: 'verify' }), w.ctx()), { ok: false, error: TLS_TEXT.CERT });
  assert.deepEqual(w.said, [TLS_TEXT.BUNDLE_WAY(BAD), TLS_TEXT.BUNDLE_WAY(BAD), TLS_TEXT.CA_WAY(BAD), TLS_TEXT.SYSTEM_WAY(BAD)]);
});

test('perform and doctor: the bundle that open kept, or for the trial before open the bundle of the context', async () => {
  const w = unitWorld();
  const call = (kind, opened) => kind.perform({ ...opened.target, program: opened.program ?? w.psql }, { allowed: true, argv: ['select', '1'] }, {
    env: w.env, secrets: w.secrets, timeoutMs: 5000, maxBytes: 100000, signal: new AbortController().signal, input: 'select 1', opened,
  });
  const pgOpened = { kind: 'postgres', target: onePg({ tls: 'verify' }), program: w.psql };
  assert.equal((await call(postgres, { ...pgOpened, caBundle: w.bundle })).exitCode, 0);
  assert.deepEqual(w.files(), [w.bundle]);
  assert.equal((await call(postgres, pgOpened)).exitCode, 0);
  assert.deepEqual(w.files(), ['system']);
  const noEntry = await postgres.perform({ ...pgOpened.target, program: w.psql }, { allowed: true, argv: ['select', '1'] }, {
    env: w.env, secrets: w.secrets, timeoutMs: 5000, maxBytes: 100000, signal: new AbortController().signal, input: 'select 1',
  });
  assert.equal(noEntry.exitCode, 0);
  assert.deepEqual(w.files(), ['system']);
  const myOpened = {
    kind: 'mysql', target: oneMy({ tls: 'verify' }), program: w.my, family: 'mysql', caBundle: w.bundle,
  };
  assert.equal((await call(mysql, myOpened)).exitCode, 0);
  assert.deepEqual(w.files(), [w.bundle]);

  const OK = { ok: true, detail: 'select 1 answered' };
  // The check of doctor after open: the entry has the bundle, and the context is not asked.
  assert.deepEqual(await postgres.doctor({ ...pgOpened, caBundle: w.bundle }, w.ctx()), OK);
  assert.deepEqual(w.files(), [w.bundle]);
  assert.deepEqual(await mysql.doctor(myOpened, w.ctx()), OK);
  assert.deepEqual(w.files(), [w.bundle]);
  // An entry that open made without the bundle keeps checking as it did, whatever the context holds.
  assert.deepEqual(await postgres.doctor({ kind: 'postgres', target: onePg({ caFile: w.ca }), program: w.psql }, w.ctx({ extraCaBundle: w.bundle })), OK);
  assert.deepEqual(w.files(), [w.ca]);
  // The trial before open: the entry has no program and no bundle, so the bundle comes from the context.
  const trial = (target) => ({ kind: target.kind, target });
  assert.deepEqual(await postgres.doctor(trial(onePg({ host: OLD, tls: 'verify' })), w.ctx({ extraCaBundle: w.bundle })), OK);
  assert.deepEqual(w.files(), [w.bundle]);
  assert.deepEqual(await mysql.doctor(trial(oneMy({ tls: 'verify' })), w.ctx({ extraCaBundle: w.bundle })), OK);
  assert.deepEqual(w.files(), [w.bundle]);
  assert.deepEqual(await postgres.doctor(trial(onePg({ tls: 'require' })), w.ctx({ extraCaBundle: w.bundle })), OK);
  assert.deepEqual(w.files(), [null]);
  assert.deepEqual(await postgres.doctor(trial(onePg({ tls: 'verify' })), w.ctx()), OK);
  assert.deepEqual(w.files(), ['system']);
  // A certificate that does not verify against the bundle: the reason and the way out of open.
  assert.deepEqual(
    await postgres.doctor(trial(onePg({ host: BAD, tls: 'verify' })), w.ctx({ extraCaBundle: w.bundle })),
    { ok: false, detail: TLS_TEXT.CERT, wayOut: TLS_TEXT.BUNDLE_WAY(BAD) },
  );
  assert.deepEqual(
    await postgres.doctor({ ...pgOpened, target: onePg({ host: BAD, tls: 'verify' }), caBundle: w.bundle }, w.ctx()),
    { ok: false, detail: TLS_TEXT.CERT, wayOut: TLS_TEXT.BUNDLE_WAY(BAD) },
  );
});

// ---- A real start and a real doctor, with the stand-in clients behind recorders ----

const POSTGRES = [
  pgEntry({ name: 'bundled', tls: 'verify' }),
  pgEntry({ name: 'oldpq', host: OLD, tls: 'verify' }),
  pgEntry({ name: 'req', tls: 'require' }),
  pgEntry({ name: 'pref' }),
];
const MYSQL = [myEntry({ name: 'myver', tls: 'verify' }), myEntry({ name: 'myreq', tls: 'require' })];

// A world with the postgres and mysql targets given, a CA file of the owner's own (caFile) for the targets that name
// one, a CA file for extraCaFiles, and recorders in front of the stand-in clients.
async function sqlWorld({ postgres: pgs = POSTGRES, mysql: mys = MYSQL, own = true } = {}) {
  const home = fs.realpathSync(tempDir('ks-trustsqlh-'));
  trackDir(home);
  const bin = path.join(home, 'bin');
  fs.mkdirSync(bin);
  const log = path.join(home, 'seen.log');
  const w = await makeWorld({
    ssh: [],
    extraEnv: {
      [PG_VAR]: PG_SECRET,
      [MY_VAR]: MY_SECRET,
      HOME: home,
      PATH: `${bin}:${process.env.PATH}`,
      [PSQL_KEY]: recorder(bin, 'psql-seen', fakePsql, log),
      [MYSQL_KEY]: recorder(bin, 'mysql-seen', fakeMysql, log),
      NO_COLOR: '1',
    },
  });
  delete w.env[PROJECT_KEY];
  w.ca = path.join(w.base, 'db-ca.pem');
  fs.writeFileSync(w.ca, 'a made-up CA\n');
  w.extra = path.join(w.base, 'proxy-root.pem');
  fs.writeFileSync(w.extra, caOf('Proxy Root CA'));
  w.pem = new crypto.X509Certificate(fs.readFileSync(w.extra)).toString();
  w.bundle = path.join(w.sessionDir, BUNDLE_FILE);
  // A path as an answer shows it to the agent: the state folder is hidden as <ksproxy>.
  w.shown = (file) => file.replace(w.env[STATE_KEY], '<ksproxy>');
  w.seen = () => readLog(log).filter((line) => !line.version);
  w.agentEnv = { ...w.env };
  delete w.agentEnv[PG_VAR];
  delete w.agentEnv[MY_VAR];
  const owned = own ? {
    postgres: [...pgs, pgEntry({ name: 'own', caFile: w.ca })], mysql: [...mys, myEntry({ name: 'myown', caFile: w.ca })],
  } : { postgres: pgs, mysql: mys };
  w.write = (extraCaFiles) => {
    const file = path.join(w.env[CONFIG_KEY], 'inventory.json');
    const inventory = { ...JSON.parse(fs.readFileSync(file, 'utf8')), ...owned };
    if (extraCaFiles === undefined) delete inventory.extraCaFiles;
    else inventory.extraCaFiles = extraCaFiles;
    fs.writeFileSync(file, JSON.stringify(inventory));
  };
  w.write([w.extra]);
  return w;
}

// A call that must work: a failed one stops the test with its own error text.
const reportOf = (reply) => {
  assert.equal(reply.isError, false, reply.text);
  return JSON.parse(reply.text.split('\n--- stdout ---\n')[1]);
};

// What each target's call got: its arguments, and the variables of the client that are about the server and TLS.
async function callsOf(w, env = w.agentEnv) {
  const got = {};
  for (const [tool, names] of [['postgres_query', ['bundled', 'oldpq', 'req', 'pref', 'own']], ['mysql_query', ['myver', 'myreq', 'myown']]]) {
    for (const name of names) {
      const reply = await callTool(tool, { target: name, query: 'select 1' }, env);
      if (reply.isError) {
        got[name] = { error: reply.text };
        continue;
      }
      const { argv, env: childEnv } = reportOf(reply);
      got[name] = { argv, env: Object.fromEntries(Object.entries(childEnv).filter(([n]) => n.startsWith('PG') || n.startsWith('MYSQL_PWD'))) };
    }
  }
  return got;
}

// Fails with the name and the error text of every call that gave an error, except the names that must give one.
function assertCallsWorked(got, except = []) {
  const failed = Object.entries(got).filter(([name, call]) => call.error !== undefined && !except.includes(name));
  assert.deepEqual(failed.map(([name, call]) => `${name}: ${call.error}`), []);
}

test('start writes the bundle before the targets open, mode 0600, uses it only for verify without a caFile, and removes it when it stops', async () => {
  const w = await sqlWorld();
  const fake = fakeTls();
  const options = { pg: ['bundled', 'oldpq', 'req', 'pref', 'own'], mysql: ['myver', 'myreq', 'myown'] };
  const run = track(launch(w, options, { tlsModule: fake }));
  await ready(run);
  const err = run.proc.stderr.text;
  assert.equal(fake.sets.length, 1);
  assert.equal(fake.systemReads, 1);
  // The bundle: the default CAs as they were before the set, then the system's own one, then the extra one; the list
  // read after the set is not it, and the system's copy of a default CA is not there twice.
  const text = bundleOf(w.pem);
  assert.equal(fs.readFileSync(w.bundle, 'utf8'), text);
  assert.equal(fs.statSync(w.bundle).mode & 0o777, 0o600);
  // The TLS check of each target that uses it ran with the file in place, already whole.
  const checks = w.seen();
  assert.deepEqual(checks.filter((line) => line.file === w.bundle).map((line) => line.seen), [
    { mode: 0o600, text }, { mode: 0o600, text }, { mode: 0o600, text },
  ]);
  for (const [label, name, tls] of [
    ['pg', 'bundled', 'TLS verify with the extra CAs'], ['pg', 'oldpq', 'TLS verify with the extra CAs'], ['pg', 'req', 'TLS require'],
    ['pg', 'pref', 'TLS prefer'], ['pg', 'own', 'TLS verify with caFile'],
  ]) assert.match(err, new RegExp(`${label} +${name} +OPENING +agent_ro@[a-z.-]+:5433/shop, read-only, ${tls}\\n`), err);
  for (const [name, tls] of [['myver', 'TLS verify with the extra CAs'], ['myreq', 'TLS require'], ['myown', 'TLS verify with caFile']]) {
    assert.match(err, new RegExp(`my +${name} +OPENING +agent_ro@db\\.internal:3306/crm, read-only, ${tls}\\n`), err);
  }
  // A libpq older than 16 is enough with the bundle: the target opens.
  assert.match(err, /pg +oldpq +UP\n/);
  assert.equal(/SKIPPED/.test(err), false, err);

  const calls = await callsOf(w);
  assertCallsWorked(calls);
  assert.equal(calls.bundled.env.PGSSLROOTCERT, w.shown(w.bundle));
  assert.equal(calls.oldpq.env.PGSSLROOTCERT, w.shown(w.bundle));
  assert.equal(calls.own.env.PGSSLROOTCERT, w.ca);
  assert.equal(calls.req.env.PGSSLROOTCERT, undefined);
  assert.equal(calls.pref.env.PGSSLROOTCERT, undefined);
  assert.ok(calls.myver.argv.includes(`--ssl-ca=${w.shown(w.bundle)}`));
  assert.ok(calls.myown.argv.includes(`--ssl-ca=${w.ca}`) && !calls.myown.argv.includes(`--ssl-ca=${w.shown(w.bundle)}`));
  assert.ok(!calls.myreq.argv.some((arg) => arg.startsWith('--ssl-ca')));
  // The session file and the agent file never name the bundle.
  for (const file of ['session.json', 'AGENT.md']) {
    assert.ok(!fs.readFileSync(path.join(w.sessionDir, file), 'utf8').includes(BUNDLE_FILE), file);
  }
  assert.equal(await stopWith(run), 0);
  assert.equal(fs.existsSync(w.bundle), false, 'the bundle is gone after the stop');
  assert.equal(fake.sets.length, 1);

  // The same targets without any extra CA: no bundle, and every target that did not use it gets exactly what it got.
  w.write(undefined);
  const plain = track(launch(w, options, { tlsModule: fakeTls() }));
  await ready(plain);
  assert.match(plain.proc.stderr.text, /pg +bundled +OPENING +agent_ro@db\.internal:5433\/shop, read-only, TLS verify\n/);
  assert.match(plain.proc.stderr.text, /my +myver +OPENING +agent_ro@db\.internal:3306\/crm, read-only, TLS verify\n/);
  assert.match(plain.proc.stderr.text, new RegExp(`pg +oldpq +SKIPPED +${escaped(TLS_TEXT.OLD_PSQL)}\\n`));
  assert.equal(fs.existsSync(w.bundle), false);
  const before = await callsOf(w);
  assertCallsWorked(before, ['oldpq']);
  for (const name of ['req', 'pref', 'own', 'myreq', 'myown']) assert.deepEqual(before[name], calls[name], name);
  assert.equal(before.bundled.env.PGSSLROOTCERT, 'system');
  assert.deepEqual({ ...calls.bundled, env: { ...calls.bundled.env, PGSSLROOTCERT: 'system' } }, before.bundled);
  assert.deepEqual(before.myver.argv, calls.myver.argv.filter((arg) => arg !== `--ssl-ca=${w.shown(w.bundle)}`));
  assert.equal(before.oldpq.error, 'unknown postgres target "oldpq". Open targets: bundled, req, pref, own');
  assert.equal(await stopWith(plain), 0);
});

test('a start that ends before READY removes the bundle too; a certificate that does not verify says the way out with the extra CAs', async () => {
  const w = await sqlWorld({ postgres: [pgEntry({ name: 'badcert', host: BAD, tls: 'verify' })], mysql: [], own: false });
  const run = track(launch(w, { pg: ['badcert'] }, { tlsModule: fakeTls() }));
  assert.equal(await run.done, 1);
  const err = run.proc.stderr.text;
  assert.match(err, new RegExp(`pg +badcert +${escaped(TLS_TEXT.BUNDLE_WAY(BAD))}\\n`), err);
  assert.match(err, new RegExp(`pg +badcert +SKIPPED +${escaped(TLS_TEXT.CERT)}\\n`), err);
  assert.match(err, /nothing could be opened\n/);
  assert.deepEqual(w.seen().map((line) => line.file), [w.bundle]);
  assert.equal(w.seen()[0].seen.mode, 0o600);
  assert.equal(fs.existsSync(w.bundle), false);
});

test('start --all writes one bundle in the session folder of each project, and removes each when it stops', async () => {
  const w = await sqlWorld({ postgres: [], mysql: [], own: false });
  const fake = fakeTls();
  for (const [project, extraCaFiles] of [['shop', [w.extra]], ['ops', undefined]]) {
    const file = path.join(w.env[CONFIG_KEY], 'projects', `${project}.json`);
    fs.mkdirSync(path.dirname(file), { recursive: true, mode: 0o700 });
    fs.writeFileSync(file, JSON.stringify({
      postgres: [pgEntry({ name: 'db', tls: 'verify' }), pgEntry({ name: 'loose' })], ...(extraCaFiles === undefined ? {} : { extraCaFiles }),
    }));
  }
  const proc = fakeProcess();
  const { done } = track({ proc, done: main(['start', '--project', 'shop,ops', '--all'], w.env, { process: proc, tlsModule: fake, limits: { followMs: 50 } }) });
  await waitFor(() => ['shop', 'ops'].every((name) => proc.stdout.text.includes(`[${name}] Leave this running`)), 20000, 'both sessions');
  assert.equal(fake.sets.length, 1);
  // The system's CAs are read once for every project, with the default list.
  assert.equal(fake.systemReads, 1);
  const bundles = {};
  for (const project of ['shop', 'ops']) {
    bundles[project] = path.join(w.env[STATE_KEY], 'p', project, 'session', BUNDLE_FILE);
    assert.equal(fs.readFileSync(bundles[project], 'utf8'), bundleOf(w.pem), project);
    assert.equal(fs.statSync(bundles[project]).mode & 0o777, 0o600);
    const env = withProject(w.agentEnv, project);
    const db = reportOf(await callTool('postgres_query', { target: 'db', query: 'select 1' }, env));
    assert.equal(db.env.PGSSLROOTCERT, w.shown(bundles[project]), project);
    const loose = reportOf(await callTool('postgres_query', { target: 'loose', query: 'select 1' }, env));
    assert.equal(loose.env.PGSSLROOTCERT, undefined, project);
  }
  assert.notEqual(bundles.shop, bundles.ops);
  proc.emit('SIGINT');
  assert.equal(await done, 0);
  for (const project of ['shop', 'ops']) assert.equal(fs.existsSync(bundles[project]), false, project);
});

test('doctor writes the bundle in its temporary folder before the targets open, uses it as start does, and removes it at the end', async () => {
  const w = await sqlWorld({
    postgres: [...POSTGRES, pgEntry({ name: 'badcert', host: BAD, tls: 'verify' })],
  });
  const proc = fakeProcess();
  const fake = fakeTls();
  const code = await main(['doctor', '--pg', 'bundled,oldpq,req,own,badcert', '--mysql', 'myver,myown'], w.env, { process: proc, tlsModule: fake });
  assert.equal(fake.systemReads, 1);
  const out = proc.stdout.text;
  assert.equal(code, 1, out);
  assert.match(out, /-- +extra CAs +OK +extra CA: Proxy Root CA, until 2049-12-31 \(from /);
  for (const [label, name] of [['pg', 'bundled'], ['pg', 'oldpq'], ['pg', 'req'], ['pg', 'own'], ['my', 'myver'], ['my', 'myown']]) {
    assert.match(out, new RegExp(`${label} +${name} +OK +select 1 answered\\n`), out);
  }
  const lines = out.split('\n');
  const way = lines.findIndex((line) => new RegExp(`pg +badcert +${escaped(TLS_TEXT.BUNDLE_WAY(BAD))}$`).test(line));
  const failed = lines.findIndex((line) => new RegExp(`pg +badcert +FAIL +${escaped(TLS_TEXT.CERT)}$`).test(line));
  assert.ok(way !== -1 && way < failed, out);
  assert.match(out, /\n6 of 7 targets OK\n$/);
  // Every client that used the bundle found it whole and private, in the temporary folder of doctor, not in the
  // session folder of start; and it is gone with that folder. It holds the default CAs, the system's and the extra one.
  const text = bundleOf(w.pem);
  const used = w.seen().filter((line) => line.file !== null && line.file.endsWith(BUNDLE_FILE));
  // Two runs, the TLS check of open and then the check of doctor, for each of bundled, oldpq and myver, and one for
  // badcert, whose TLS check fails.
  assert.equal(used.length, 7, JSON.stringify(used));
  const [file] = new Set(used.map((line) => line.file));
  assert.equal(new Set(used.map((line) => line.file)).size, 1);
  assert.match(file, new RegExp(`^${escaped(w.env[STATE_KEY])}/d-[^/]+/session/${escaped(BUNDLE_FILE)}$`));
  for (const line of used) assert.deepEqual(line.seen, { mode: 0o600, text });
  assert.ok(w.seen().some((line) => line.file === w.ca));
  assert.equal(fs.existsSync(file), false);
  assert.equal(fs.existsSync(path.dirname(path.dirname(file))), false);
  assert.equal(fs.existsSync(w.bundle), false);
});
