import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { main } from '../src/cli.js';
import { testCertificate } from './fixtures/self-signed.js';
import { fakeProcess } from './start-helpers.js';
import { tempDir } from './temp.js';

// --extra-ca-file on the command line: how it is read, which commands take it, and that start gets its files. The
// home folder of this process is a temporary one, so that a path written with ~/ never names the real one.
const savedHome = process.env.HOME;
const home = fs.realpathSync(tempDir('ks-trust-cli-home-'));
process.env.HOME = home;
fs.mkdirSync(path.join(home, 'certs'));
after(() => {
  if (savedHome === undefined) delete process.env.HOME;
  else process.env.HOME = savedHome;
});

const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const STATE_KEY = ['KSPROXY', 'STATE', 'DIR'].join('_');
const UNTIL = new Date('2049-12-31T00:00:00Z');
const caOf = (name) => testCertificate({ subject: [['CN', name]], notBefore: new Date('2026-01-01T00:00:00Z'), notAfter: UNTIL }).cert;
const trustLine = (name, written) => `[trust] extra CA: ${name}, until 2049-12-31 (from ${written})`;

// A tls module of the test's own, so that the real list of CAs is never touched: the default list given, a system list
// that differs from it, every list set, and how often the default list was read.
function fakeTls(defaults = ['DEFAULT CA']) {
  const fake = { sets: [], gets: 0 };
  fake.getCACertificates = (type) => {
    if (type === 'system') return ['SYSTEM CA'];
    assert.equal(type, 'default');
    fake.gets += 1;
    return defaults;
  };
  fake.setDefaultCACertificates = (list) => {
    fake.sets.push(list);
  };
  return fake;
}

// A config folder whose inventory holds the keys given, and no target, and a state folder: start --all then stops at
// nothing selected, after the extra CAs.
function world(inventory = {}) {
  const base = fs.realpathSync(tempDir('ks-trust-cli-'));
  const env = { ...process.env, [CONFIG_KEY]: path.join(base, 'cfg'), [STATE_KEY]: path.join(base, 'st') };
  fs.mkdirSync(env[CONFIG_KEY]);
  fs.writeFileSync(path.join(env[CONFIG_KEY], 'inventory.json'), JSON.stringify(inventory));
  return { base, env };
}

async function cli(args, env, host = {}) {
  const proc = fakeProcess();
  const code = await main(args, env, { ...host, process: proc });
  return { code, out: proc.stdout.text, err: proc.stderr.text };
}

test('--extra-ca-file without a path, or with one that is neither absolute nor after ~/, is a usage error of start and doctor', async () => {
  const { env } = world();
  for (const command of ['start', 'doctor']) {
    for (const [args, message] of [
      [['--extra-ca-file'], '--extra-ca-file needs a path'],
      [['--extra-ca-file='], '--extra-ca-file needs a path'],
      [['--extra-ca-file', ''], '--extra-ca-file needs a path'],
      [['--extra-ca-file', 'certs/proxy-root.pem'], '--extra-ca-file: must be an absolute path or start with "~/"'],
      [['--extra-ca-file=./proxy-root.pem'], '--extra-ca-file: must be an absolute path or start with "~/"'],
      [['--extra-ca-file', '/certs/a.pem', '--extra-ca-file', '~certs/b.pem'], '--extra-ca-file: must be an absolute path or start with "~/"'],
    ]) {
      const r = await cli([command, '--all', ...args], env);
      assert.equal(r.code, 2, `${command} ${args.join(' ')}`);
      assert.ok(r.err.startsWith(`${message}\nUsage: ksproxy <command>\n`), r.err);
      assert.equal(r.out, '');
    }
  }
});

test('log and check still refuse --extra-ca-file, as any flag they do not know', async () => {
  const { env } = world({ ssh: [{ name: 'web1', host: 'web1.example.com', allow: ['uptime'] }] });
  const log = await cli(['log', '--extra-ca-file', '/certs/proxy-root.pem'], env);
  assert.equal(log.code, 2);
  assert.ok(log.err.startsWith('unknown option for log: --extra-ca-file\nUsage:'), log.err);
  const check = await cli(['check', '--extra-ca-file', '/certs/proxy-root.pem', 'ssh', 'web1', 'uptime'], env);
  assert.equal(check.code, 2);
  assert.ok(check.err.startsWith('usage: ksproxy check [--project NAME] <'), check.err);
  assert.equal(check.out, '');
});

test('the usage names --extra-ca-file on the start lines, which doctor and the listener take as start ...', async () => {
  const r = await cli(['--help'], {});
  assert.equal(r.code, 0);
  assert.ok(r.out.includes('[--kafka x,y] [--project NAME]\n        [--extra-ca-file FILE]...\n'), r.out);
});

test('start takes --extra-ca-file once, many times and in the = form, ~/ included, after the files of the inventory', async () => {
  const dir = fs.realpathSync(tempDir('ks-trust-cli-certs-'));
  const files = {
    inventory: path.join(dir, 'proxy-root.pem'), flag: path.join(dir, 'flag-root.pem'), home: path.join(home, 'certs', 'home-root.pem'),
  };
  const pems = { inventory: caOf('Proxy Root CA'), flag: caOf('Flag Root CA'), home: caOf('Home Root CA') };
  for (const [key, file] of Object.entries(files)) fs.writeFileSync(file, pems[key]);
  const { env } = world({ extraCaFiles: [files.inventory] });

  const fake = fakeTls();
  const r = await cli([
    'start', '--all', '--extra-ca-file', files.flag, '--extra-ca-file=~/certs/home-root.pem',
    '--extra-ca-file', `${dir}/./proxy-root.pem`, `--extra-ca-file=${files.flag}`,
  ], env, { tlsModule: fake });
  assert.equal(r.code, 1);
  assert.equal(r.err, [
    trustLine('Proxy Root CA', files.inventory),
    trustLine('Flag Root CA', files.flag),
    trustLine('Home Root CA', '~/certs/home-root.pem'),
    'nothing selected',
    '',
  ].join('\n'));
  assert.equal(r.out, '');
  // One list is set, once: the default ones, then each file once, in the order named.
  assert.deepEqual(fake.sets, [['DEFAULT CA', pems.inventory, pems.flag, pems.home]]);
  assert.equal(fake.gets, 1);

  // The flag alone, once.
  const plain = world();
  const once = fakeTls();
  const r1 = await cli(['start', '--all', `--extra-ca-file=${files.flag}`], plain.env, { tlsModule: once });
  assert.equal(r1.err, `${trustLine('Flag Root CA', files.flag)}\nnothing selected\n`);
  assert.deepEqual(once.sets, [['DEFAULT CA', pems.flag]]);
});

test('without the key and the flag, start never touches the tls module and says nothing of it', async () => {
  const { env } = world();
  const fake = fakeTls();
  const r = await cli(['start', '--all'], env, { tlsModule: fake });
  assert.equal(r.code, 1);
  assert.equal(r.err, 'nothing selected\n');
  assert.deepEqual(fake.sets, []);
  assert.equal(fake.gets, 0);
});
