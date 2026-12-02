import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { FOLDER_HOLDS_PROTECTED as HOLDS } from '../src/kinds/local/folder.js';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import tls from 'node:tls';
import { main } from '../src/cli.js';
import { PROJECT_KEY } from '../src/paths.js';
import { testCertificate } from './fixtures/self-signed.js';
import { cleanupAll, fakeProcess, makeWorld } from './start-helpers.js';

// The extra CA files in ksproxy doctor: trusted once by the process, one line that says so, and no target checked when
// a file is bad. Every test but the last gives its own tls module; the last one sets the real list of CAs of this
// process once, and it is put back after the file.
const originalCAs = tls.getCACertificates('default');
after(() => {
  tls.setDefaultCACertificates(originalCAs);
  cleanupAll();
});

const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const STATE_KEY = ['KSPROXY', 'STATE', 'DIR'].join('_');
const UNTIL = new Date('2049-12-31T00:00:00Z');
const caOf = (name) => testCertificate({ subject: [['CN', name]], notBefore: new Date('2026-01-01T00:00:00Z'), notAfter: UNTIL }).cert;
const trustText = (name, written) => `extra CA: ${name}, until 2049-12-31 (from ${written})`;

// A tls module of the test's own: the default list given, a system list that differs from it, every list set, and how
// often each list was read.
function fakeTls(defaults = ['DEFAULT CA']) {
  const fake = { sets: [], gets: 0, systemGets: 0 };
  fake.getCACertificates = (type) => {
    if (type === 'system') {
      fake.systemGets += 1;
      return ['SYSTEM CA'];
    }
    assert.equal(type, 'default');
    fake.gets += 1;
    return defaults;
  };
  fake.setDefaultCACertificates = (list) => {
    fake.sets.push(list);
  };
  return fake;
}

// The default inventory with the local folder infra, and the projects shop and ops with a folder each, in one world;
// certs is a folder outside them for CA files.
async function world() {
  const w = await makeWorld({ ssh: [], local: [{}], extraEnv: { NO_COLOR: '1' } });
  delete w.env[PROJECT_KEY];
  w.certs = path.join(w.base, 'certs');
  fs.mkdirSync(w.certs);
  fs.mkdirSync(path.join(w.env[CONFIG_KEY], 'projects'));
  for (const who of ['shop', 'ops']) {
    const cwd = path.join(w.base, `proj-${who}`);
    fs.mkdirSync(cwd);
    fs.writeFileSync(path.join(w.env[CONFIG_KEY], 'projects', `${who}.json`), JSON.stringify({
      local: [{ name: 'infra', cwd, allow: ['cat *'] }],
    }));
  }
  return w;
}

function caFile(file, name) {
  const pem = caOf(name);
  fs.writeFileSync(file, pem);
  return pem;
}

async function runDoctor(args, w, host = {}) {
  const proc = fakeProcess();
  const code = await main(['doctor', ...args], w.env, { ...host, process: proc });
  return { code, out: proc.stdout.text, err: proc.stderr.text };
}

const LINE = /^(?:\[([a-z0-9_-]+)\] )?\d\d:\d\d:\d\d (\S+) +(\S+(?: \S+)?) +(OK|FAIL|WARN|SKIPPED) +(.*)$/;

// Each line of the output as [PROJECT] KIND TARGET STATUS DETAIL, without the time and the padding; another line as it is.
function brief(text) {
  return text.split('\n').filter((line) => line !== '').map((line) => {
    const m = LINE.exec(line);
    if (m === null) return line;
    return `${m[1] === undefined ? '' : `[${m[1]}] `}${m[2]} ${m[3]} ${m[4]} ${m[5]}`;
  });
}

const doctorFolders = (w) => (fs.existsSync(w.env[STATE_KEY]) ? fs.readdirSync(w.env[STATE_KEY]).filter((name) => name.startsWith('d-')) : []);

test('doctor trusts the files of every project and of the flag once, says so in one line, then checks the targets', async () => {
  const w = await world();
  const files = Object.fromEntries(['shared', 'shop', 'flag'].map((name) => [name, path.join(w.certs, `${name}-root.pem`)]));
  const pems = Object.fromEntries(Object.entries(files).map(([name, file]) => [name, caFile(file, `${name} CA`)]));
  const shop = path.join(w.env[CONFIG_KEY], 'projects', 'shop.json');
  const ops = path.join(w.env[CONFIG_KEY], 'projects', 'ops.json');
  for (const [file, cas] of [[shop, [files.shared, files.shop]], [ops, [files.shared]]]) {
    fs.writeFileSync(file, JSON.stringify({ ...JSON.parse(fs.readFileSync(file, 'utf8')), extraCaFiles: cas }));
  }
  const fake = fakeTls();
  const r = await runDoctor(['--project', 'shop,ops', `--extra-ca-file=${files.flag}`], w, { tlsModule: fake });
  assert.equal(r.code, 0, r.out + r.err);
  assert.equal(r.err, '');
  assert.deepEqual(brief(r.out), [
    `[shop] -- inventory OK loaded ${shop}`,
    `[ops] -- inventory OK loaded ${ops}`,
    '[shop] -- session OK no session is running',
    '[ops] -- session OK no session is running',
    `-- extra CAs OK ${[trustText('shared CA', files.shared), trustText('shop CA', files.shop), trustText('flag CA', files.flag)].join('; ')}`,
    '[shop] loc infra OK folder checks passed',
    '[ops] loc infra OK folder checks passed',
    '2 of 2 targets OK',
  ]);
  assert.deepEqual(fake.sets, [['DEFAULT CA', pems.shared, pems.shop, pems.flag]]);
  assert.equal(fake.gets, 1);
  assert.equal(fake.systemGets, 1);
});

test('a system store that cannot be read is the FAIL line of the extra CAs, and then no target is checked', async () => {
  const w = await world();
  const file = path.join(w.certs, 'proxy-root.pem');
  caFile(file, 'Proxy Root CA');
  const fake = fakeTls();
  const read = fake.getCACertificates;
  fake.getCACertificates = (type) => {
    if (type === 'system') throw new Error('the trust store could not be opened');
    return read(type);
  };
  const r = await runDoctor(['--extra-ca-file', file], w, { tlsModule: fake });
  assert.equal(r.code, 1);
  assert.deepEqual(brief(r.out), [
    `-- inventory OK loaded ${path.join(w.env[CONFIG_KEY], 'inventory.json')}`,
    '-- session OK no session is running',
    "-- extra CAs FAIL the system's CAs could not be read for the bundle of psql and mysql: the trust store could not be opened",
    '0 of 0 targets OK',
  ]);
  assert.deepEqual(doctorFolders(w), []);
});

test('a bad extra CA file is a FAIL line of doctor, and then no target is checked', async () => {
  const w = await world();
  const missing = path.join(w.certs, 'missing.pem');
  const fake = fakeTls();
  const r = await runDoctor(['--extra-ca-file', missing], w, { tlsModule: fake });
  assert.equal(r.code, 1);
  assert.deepEqual(brief(r.out), [
    `-- inventory OK loaded ${path.join(w.env[CONFIG_KEY], 'inventory.json')}`,
    '-- session OK no session is running',
    `-- extra CAs FAIL extra CA file ${missing}: cannot be read`,
    '0 of 0 targets OK',
  ]);
  assert.deepEqual(fake.sets, []);
  assert.deepEqual(doctorFolders(w), []);

  // A file of an inventory that holds no certificate, the same.
  const empty = path.join(w.certs, 'empty.pem');
  fs.writeFileSync(empty, 'not a certificate\n');
  const shopFile = path.join(w.env[CONFIG_KEY], 'projects', 'shop.json');
  fs.writeFileSync(shopFile, JSON.stringify({ ...JSON.parse(fs.readFileSync(shopFile, 'utf8')), extraCaFiles: [empty] }));
  const second = await runDoctor(['--project', 'shop'], w, { tlsModule: fake });
  assert.equal(second.code, 1);
  assert.ok(brief(second.out).includes(`-- extra CAs FAIL extra CA file ${empty}: holds no certificate`), second.out);
  assert.ok(!second.out.includes('loc  infra'), second.out);
  assert.deepEqual(fake.sets, []);
});

test('an expired extra CA makes the extra CAs line FAIL, still named expired, while the CAs are set and every target is still checked', async () => {
  const w = await world();
  const at = new Date('2030-01-01T00:00:00Z');
  const until = (name, notAfter) => testCertificate({ subject: [['CN', name]], notBefore: new Date('2026-01-01T00:00:00Z'), notAfter }).cert;
  const old = path.join(w.certs, 'old-root.pem');
  const soon = path.join(w.certs, 'soon-root.pem');
  fs.writeFileSync(old, until('Old Root CA', new Date('2029-12-01T00:00:00Z')));
  fs.writeFileSync(soon, until('Soon Root CA', new Date('2030-01-15T00:00:00Z')));
  const soonText = `extra CA: Soon Root CA, until 2030-01-15 (from ${soon}), expires within 30 days`;
  const fake = fakeTls();
  const r = await runDoctor(['--extra-ca-file', old, '--extra-ca-file', soon], w, { tlsModule: fake, now: () => at });
  assert.equal(r.code, 1, r.out);
  assert.deepEqual(brief(r.out).slice(2), [
    `-- extra CAs FAIL extra CA: Old Root CA, until 2029-12-01 (from ${old}), expired; ${soonText}`,
    'loc infra OK folder checks passed',
    '1 of 1 targets OK',
  ]);
  assert.equal(fake.sets.length, 1);

  // A CA that only expires within 30 days is OK, with its warning.
  const second = await runDoctor(['--extra-ca-file', soon], w, { tlsModule: fakeTls(), now: () => at });
  assert.equal(second.code, 0, second.out);
  assert.deepEqual(brief(second.out).slice(2), [`-- extra CAs OK ${soonText}`, 'loc infra OK folder checks passed', '1 of 1 targets OK']);
});

test('doctor protects a file of --extra-ca-file from local targets, as start does', async () => {
  const w = await world();
  const inside = path.join(w.proj, 'flag-root.pem');
  caFile(inside, 'Flag Root CA');
  const r = await runDoctor([`--extra-ca-file=${inside}`], w, { tlsModule: fakeTls() });
  assert.equal(r.code, 1);
  assert.deepEqual(brief(r.out).slice(2), [
    `-- extra CAs OK ${trustText('Flag Root CA', inside)}`,
    `loc infra SKIPPED ${HOLDS}`,
    `loc infra FAIL ${HOLDS}`,
    '0 of 1 targets OK',
  ]);
});

test('without the key and the flag, doctor prints no extra CAs line and never touches the tls module', async () => {
  const w = await world();
  const fake = fakeTls();
  const r = await runDoctor([], w, { tlsModule: fake });
  assert.equal(r.code, 0, r.out);
  assert.ok(!r.out.includes('extra CA'), r.out);
  assert.deepEqual(fake.sets, []);
  assert.equal(fake.gets, 0);
});

test('doctor with the real tls module adds the certificates to the default CAs of the process', async () => {
  const w = await world();
  const file = path.join(w.certs, 'proxy-root.pem');
  const pem = caFile(file, 'Proxy Root CA');
  const fingerprint = (text) => new crypto.X509Certificate(text).fingerprint256;
  assert.ok(!tls.getCACertificates('default').map(fingerprint).includes(fingerprint(pem)));
  const r = await runDoctor(['--extra-ca-file', file], w);
  assert.equal(r.code, 0, r.out);
  assert.ok(brief(r.out).includes(`-- extra CAs OK ${trustText('Proxy Root CA', file)}`), r.out);
  const now = tls.getCACertificates('default').map(fingerprint);
  assert.ok(now.includes(fingerprint(pem)));
  assert.equal(now.length, originalCAs.length + 1);
});
