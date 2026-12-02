import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { main } from '../src/cli.js';
import { validateInventory } from '../src/inventory.js';
import { everySecretFile } from '../src/projects.js';
import { sessionProtected } from '../src/kinds/local/folder.js';
import sqliteKind, { OWN_FILES, fileProblem, guardOf } from '../src/kinds/sqlite/index.js';
import { callTool } from '../src/tools.js';
import { testCertificate } from './fixtures/self-signed.js';
import {
  cleanupAll, fakeProcess, makeWorld, ready, stopWith,
} from './start-helpers.js';
import {
  SQLITE3_KEY, CONFIG_KEY, steering, writeWrapper,
} from './sqlite-helpers.js';

// A sqlite file may not be, link to or hold an extra CA file, of the inventory or of --extra-ca-file, as it may not
// reach a kubeconfig or a caFile: a local target that could replace one could read the traffic of every TLS target.
// The guard of the kind sees them at open, in doctor, on every call, and again when a file is swapped for a link.

after(() => cleanupAll());

const PROJECT_KEY = ['KSPROXY', 'PROJECT'].join('_');
const HEALTH_KEY = ['KSPROXY', 'HEALTH_MS'].join('_');
const caPem = () => testCertificate({
  subject: [['CN', 'Proxy Root CA']], notBefore: new Date('2026-01-01T00:00:00Z'), notAfter: new Date('2049-12-31T00:00:00Z'),
}).cert;

function fakeTls() {
  return {
    getCACertificates: (type) => (type === 'system' ? ['SYSTEM CA'] : ['DEFAULT CA']),
    setDefaultCACertificates: () => {},
  };
}

async function world() {
  const w = await makeWorld({ ssh: [], extraEnv: { [HEALTH_KEY]: '600000', NO_COLOR: '1' } });
  delete w.env[PROJECT_KEY];
  w.here = steering(path.join(w.base, 'here-ctl'));
  w.env[SQLITE3_KEY] = writeWrapper(path.join(w.base, 'bin', 'sqlite3'), w.here.ctl);
  w.certs = path.join(w.base, 'certs');
  fs.mkdirSync(w.certs);
  w.invCa = path.join(w.certs, 'inv-root.pem');
  w.flagCa = path.join(w.certs, 'flag-root.pem');
  fs.writeFileSync(w.invCa, caPem());
  fs.writeFileSync(w.flagCa, caPem());
  w.data = path.join(w.base, 'data');
  fs.mkdirSync(w.data);
  w.plain = path.join(w.data, 'plain.db');
  fs.writeFileSync(w.plain, 'made-up database bytes\n');
  w.linkInv = path.join(w.data, 'link-inv.db');
  fs.symlinkSync(w.invCa, w.linkInv);
  w.linkFlag = path.join(w.data, 'link-flag.db');
  fs.symlinkSync(w.flagCa, w.linkFlag);
  w.later = path.join(w.data, 'later.db');
  fs.writeFileSync(w.later, 'made-up database bytes\n');
  return w;
}

function writeInventory(w, extra) {
  const file = path.join(w.env[CONFIG_KEY], 'inventory.json');
  const raw = JSON.parse(fs.readFileSync(file, 'utf8'));
  fs.writeFileSync(file, JSON.stringify({ ...raw, ...extra }));
}

const ALLOW = ['select 1'];
const targets = (w) => [
  { name: 'plain', file: w.plain, allow: ALLOW },
  { name: 'later', file: w.later, allow: ALLOW },
  { name: 'invca', file: w.invCa, allow: ALLOW },
  { name: 'invlink', file: w.linkInv, allow: ALLOW },
  { name: 'flagca', file: w.flagCa, allow: ALLOW },
  { name: 'flaglink', file: w.linkFlag, allow: ALLOW },
  { name: 'certs', file: w.certs, allow: ALLOW },
];

const skippedLine = (name) => new RegExp(`sqlt +${name} +SKIPPED +ksproxy's own files are off limits$`, 'm');

test('start: a sqlite file that is, links to or holds an extra CA file of the inventory or of --extra-ca-file is refused; a later swap too', async () => {
  const w = await world();
  writeInventory(w, { sqlite: targets(w), extraCaFiles: [w.invCa] });
  const proc = fakeProcess();
  const run = {
    proc,
    done: main(['start', '--all', `--extra-ca-file=${w.flagCa}`], w.env, { limits: { followMs: 50 }, process: proc, tlsModule: fakeTls() }),
  };
  await ready(run);
  try {
    const lines = proc.stderr.text;
    for (const name of ['invca', 'invlink', 'flagca', 'flaglink', 'certs']) assert.match(lines, skippedLine(name), name);
    assert.match(lines, /sqlt +plain +UP/);
    assert.match(lines, /sqlt +later +UP/);
    fs.unlinkSync(w.later);
    fs.symlinkSync(w.flagCa, w.later);
    const refused = await callTool('sqlite_query', { target: 'later', query: 'select 1' }, w.env);
    assert.equal(refused.text, `REFUSED (sqlite later): ${OWN_FILES}`);
    fs.unlinkSync(w.later);
    fs.symlinkSync(w.invCa, w.later);
    const refused2 = await callTool('sqlite_query', { target: 'later', query: 'select 1' }, w.env);
    assert.equal(refused2.text, `REFUSED (sqlite later): ${OWN_FILES}`);
    const ok = await callTool('sqlite_query', { target: 'plain', query: 'select 1' }, w.env);
    assert.equal(ok.text, 'exit code: 0\n--- stdout ---\n1');
  } finally {
    await stopWith(run);
  }
});

test('doctor: the same files FAIL with the guard text, the plain file is OK', async () => {
  const w = await world();
  writeInventory(w, { sqlite: targets(w), extraCaFiles: [w.invCa] });
  const proc = fakeProcess();
  const code = await main(['doctor', `--extra-ca-file=${w.flagCa}`], w.env, { process: proc, tlsModule: fakeTls() });
  const out = proc.stdout.text;
  assert.equal(code, 1, out);
  for (const name of ['invca', 'invlink', 'flagca', 'flaglink', 'certs']) {
    assert.match(out, new RegExp(`sqlt +${name} +FAIL +ksproxy's own files are off limits$`, 'm'), name);
  }
  assert.match(out, /sqlt +plain +OK +select 1 answered$/m);
});

test('check: a file here gets the guard of start, a file on a server none, as start runs it there', async () => {
  const w = await world();
  const dangling = path.join(w.data, 'gone.db');
  fs.symlinkSync(path.join(w.data, 'nowhere', 'x.db'), dangling);
  const far = (name, file) => ({ name, file, allow: ALLOW, tunnel: { host: 'bastion1' } });
  writeInventory(w, {
    sqlite: [...targets(w), far('far-gone', dangling), far('far-ca', w.invCa), { name: 'gone', file: dangling, allow: ALLOW }],
    extraCaFiles: [w.invCa],
  });
  const check = async (name) => {
    const proc = fakeProcess();
    const code = await main(['check', 'sqlite', name, 'select 1'], w.env, { process: proc });
    return [code, proc.stdout.text.trim()];
  };
  // A file here: the files of the inventory are off limits, as at start; ksproxy check has no --extra-ca-file.
  for (const name of ['invca', 'invlink', 'certs']) assert.deepEqual(await check(name), [1, `REFUSED: ${OWN_FILES}`], name);
  assert.deepEqual(await check('gone'), [1, `REFUSED: file cannot be resolved: ${dangling}`]);
  assert.deepEqual(await check('plain'), [0, 'ALLOWED by rule: select 1']);
  // A file on a server: its path names a file of the server, so no guard of this machine applies.
  assert.deepEqual(await check('far-gone'), [0, 'ALLOWED by rule: select 1']);
  assert.deepEqual(await check('far-ca'), [0, 'ALLOWED by rule: select 1']);
  assert.deepEqual(w.here.calls(), [], 'check runs nothing');
});

test('the guard list holds kubeconfig, caFile and extra CA paths alike, and fileProblem refuses each', async () => {
  const w = await world();
  const kube = path.join(w.certs, 'kube.yaml');
  const ca = path.join(w.certs, 'db-ca.pem');
  const inventory = validateInventory({
    kubernetes: [{ name: 'lab', kubeconfig: kube, proxyPort: 8001, allow: ['get ...'] }],
    postgres: [{
      name: 'db', host: 'db.example.com', database: 'shop', user: 'ops', passwordEnv: 'PG_PASSWORD', tls: 'verify', caFile: ca, allow: ['select 1'],
    }],
    extraCaFiles: [w.invCa],
  });
  const { files } = everySecretFile(inventory, { others: [], unreadable: null });
  const secretFiles = [...files, w.flagCa];
  for (const file of [kube, ca, w.invCa, w.flagCa]) assert.ok(secretFiles.includes(file), file);
  const guarded = guardOf(sessionProtected(secretFiles, w.env), w.env);
  for (const file of [kube, ca, w.invCa, w.flagCa, w.linkInv, w.linkFlag, w.certs]) {
    assert.deepEqual(fileProblem(file, guarded), { reason: OWN_FILES, short: 'ksproxy files' }, file);
  }
  assert.equal(fileProblem(w.plain, guarded), null);
  // The open of the kind with the context start gives, and the record that decide reads.
  const ctx = {
    env: w.env, secretFiles, secretFilesProblem: null, signal: new AbortController().signal, say: () => {}, extraCaBundle: '/made/up/bundle.pem',
  };
  for (const file of [w.invCa, w.flagCa, w.linkInv]) {
    const target = sqliteKind.validate({ name: 'x', file, allow: ['select 1'] }, 'sqlite "x"', { reviewers: {} });
    assert.deepEqual(await sqliteKind.open(target, ctx), { ok: false, error: OWN_FILES }, file);
  }
  const plain = sqliteKind.validate({ name: 'p', file: w.plain, allow: ['select 1'] }, 'sqlite "p"', { reviewers: {} });
  const opened = await sqliteKind.open(plain, ctx);
  assert.equal(opened.ok, true);
  assert.deepEqual(Object.keys(opened.extras), ['program']);
  assert.equal(sqliteKind.openingMessage(plain, ctx), `${w.plain}, read-only`);
});
