import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { main } from '../src/cli/cli.js';
import { routeKeyFiles, validateInventory } from '../src/inventory/inventory.js';
import { knownHostsFiles } from '../src/kinds/ssh/master.js';
import { withProject } from '../src/inventory/paths.js';
import { everySecretFile, otherInventories, otherSecretFiles } from '../src/inventory/projects.js';
import kubeKind from '../src/kinds/kubernetes/index.js';
import sshKind from '../src/kinds/ssh/index.js';
import { FOLDER_HOLDS_PROTECTED as HOLDS } from '../src/kinds/local/folder.js';
import { rowRe } from './start-rows.js';
import {
  cleanupAll, fakeProcess, launch, makeWorld, ready, stopWith,
} from './start-helpers.js';

// The key that identityFile names gets the protection a kubeconfig has: no local target may reach it, whether it is
// named by an ssh target, a Kubernetes tunnel or the tunnel of a service target, in this inventory or in another file.

after(() => cleanupAll());

const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const PROJECT_KEY = ['KSPROXY', 'PROJECT'].join('_');

// A world whose repo folder holds a key file.
async function world() {
  const w = await makeWorld({ extraEnv: { [['KSPROXY', 'HEALTH', 'MS'].join('_')]: '60000' } });
  delete w.env[PROJECT_KEY];
  w.cfg = w.env[CONFIG_KEY];
  w.repo = path.join(w.base, 'repo');
  fs.mkdirSync(path.join(w.repo, 'keys'), { recursive: true });
  w.key = path.join(w.repo, 'keys', 'shop_key');
  fs.writeFileSync(w.key, 'a made-up key\n');
  fs.writeFileSync(path.join(w.repo, 'a.txt'), 'a\n');
  return w;
}

function writeInventory(w, project, inventory) {
  const file = project === null ? path.join(w.cfg, 'inventory.json') : path.join(w.cfg, 'projects', `${project}.json`);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, JSON.stringify(inventory));
}

const local = (cwd) => ({ name: 'infra', cwd, allow: ['cat *'] });
const sshWithKey = (key) => ({
  name: 'web1', host: 'deploy@192.0.2.10', identityFile: key, allow: ['uptime'],
});
const kubeWithKey = (key) => ({
  name: 'lab', kubeconfig: '/k/lab.yaml', proxyPort: 18001, allow: ['get ...'],
  tunnel: {
    host: 'bastion1', localPort: 18443, remote: '127.0.0.1:6443', identityFile: key,
  },
});
const redisWithKey = (key) => ({
  name: 'cache', host: 'cache.example.com', port: 6379, allow: ['GET *'], tunnel: { host: 'bastion1', identityFile: key },
});

async function check(w, args) {
  const proc = fakeProcess();
  const code = await main(['check', ...args], w.env, { process: proc });
  return { code, out: proc.stdout.text, err: proc.stderr.text };
}

test('secretFiles of the ssh and Kubernetes kinds give the key files; routeKeyFiles gives those of the service tunnels', () => {
  const inventory = validateInventory({
    ssh: [sshWithKey('/keys/ssh_key'), { name: 'web2', host: 'web2.example.com', allow: ['uptime'] }],
    kubernetes: [kubeWithKey('~/keys/kube_key'), {
      name: 'plain', kubeconfig: '/k/plain.yaml', proxyPort: 18002, allow: ['get ...'],
    }],
    redis: [redisWithKey('/keys/redis_key'), { ...redisWithKey('/keys/redis_key'), name: 'cache2' }],
  });
  assert.deepEqual(sshKind.secretFiles(inventory.ssh), ['/keys/ssh_key']);
  assert.deepEqual(kubeKind.secretFiles(inventory.kubernetes), ['/k/lab.yaml', path.join(os.homedir(), 'keys/kube_key'), '/k/plain.yaml']);
  assert.deepEqual(routeKeyFiles(inventory), ['/keys/redis_key', '/keys/redis_key']);
  // An object that validateInventory did not give, a copy included, throws: a lost route must never look like none,
  // which would leave the key open to local targets.
  const lost = 'routeKeyFiles: not an inventory that validateInventory gave';
  assert.throws(() => routeKeyFiles({ ...inventory }), { message: lost });
  assert.throws(() => everySecretFile({ ...inventory }, { others: [], unreadable: null, reason: null }), { message: lost });
  const { files } = everySecretFile(inventory, { others: [], unreadable: null, reason: null });
  for (const file of ['/keys/ssh_key', path.join(os.homedir(), 'keys/kube_key'), '/keys/redis_key']) assert.ok(files.includes(file), file);
});

test('knownHostsFiles: the absolute UserKnownHostsFile of options, ~/ expanded, never one with % or a relative one', () => {
  assert.deepEqual(knownHostsFiles(undefined), []);
  assert.deepEqual(knownHostsFiles('UserKnownHostsFile=/k/x'), []);
  assert.deepEqual(knownHostsFiles([
    'Port=2222', 'UserKnownHostsFile=/k/a', 'userknownhostsfile=~/k/b', 'UserKnownHostsFile=/k/%h', 'UserKnownHostsFile=rel/c',
    'UserKnownHostsFile=/dev/null', 7, null, 'UserKnownHostsFile', 'UserKnownHostsFile=',
  ]), ['/k/a', path.join(os.homedir(), 'k/b'), '/dev/null']);
});

test('the UserKnownHostsFile of options is kept from local targets in the four places', async () => {
  const kh = (file) => [`UserKnownHostsFile=${file}`];
  const inventory = validateInventory({
    ssh: [{ ...sshWithKey('/keys/ssh_key'), options: kh('/kh/ssh') }],
    kubernetes: [{ ...kubeWithKey('/keys/kube_key'), tunnel: { ...kubeWithKey('/keys/kube_key').tunnel, options: kh('/kh/kube') } }],
    redis: [{ ...redisWithKey('/keys/redis_key'), tunnel: { host: 'bastion1', identityFile: '/keys/redis_key', options: kh('/kh/redis') } }],
  });
  assert.deepEqual(sshKind.secretFiles(inventory.ssh), ['/keys/ssh_key', '/kh/ssh']);
  assert.deepEqual(kubeKind.secretFiles(inventory.kubernetes), ['/k/lab.yaml', '/keys/kube_key', '/kh/kube']);
  assert.deepEqual(routeKeyFiles(inventory), ['/keys/redis_key', '/kh/redis']);
  // In another file, as written.
  const w = await world();
  writeInventory(w, null, {
    ssh: [{ options: kh('/kh/a') }, { options: 'odd' }],
    kubernetes: [{ kubeconfig: '/k/b.yaml', tunnel: { options: kh('~/kh/b') } }],
    postgres: [{ tunnel: { options: kh('/kh/c') } }, { tunnel: { options: kh('/kh/%h') } }],
  });
  writeInventory(w, 'shop', {});
  assert.deepEqual(otherSecretFiles(otherInventories(withProject(w.env, 'shop'))), ['/kh/a', '/k/b.yaml', path.join(os.homedir(), 'kh/b'), '/kh/c']);
  // A known hosts file in a local folder keeps the folder closed.
  const known = path.join(w.repo, 'keys', 'known_hosts');
  fs.writeFileSync(known, '');
  writeInventory(w, null, {});
  writeInventory(w, 'shop', { ssh: [{ name: 'web1', host: 'web1.example.com', options: kh(known), allow: ['uptime'] }], local: [local(w.repo)] });
  assert.deepEqual(await check(w, ['--project', 'shop', 'local', 'infra', 'cat', 'a.txt']), { code: 1, out: `DENIED: ${HOLDS}\n`, err: '' });
});

test('UserKnownHostsFile=/dev/null breaks nothing: the ssh target and a local target both open', async () => {
  const w = await world();
  writeInventory(w, 'shop', {
    ssh: [{
      name: 'web1', host: 'web1.example.com', options: ['UserKnownHostsFile=/dev/null'], allow: ['uptime'],
    }],
    local: [local(w.repo)],
  });
  const run = launch({ env: withProject(w.env, 'shop') }, { all: true });
  await ready(run);
  try {
    assert.match(run.proc.stderr.text, rowRe('ssh', 'UP', 'web1', '1 rule'));
    assert.match(run.proc.stderr.text, rowRe('loc', 'UP', 'infra', '1 rule'));
  } finally {
    assert.equal(await stopWith(run), 0);
  }
});

test('otherSecretFiles takes identityFile of ssh entries and tunnel.identityFile of every kind in the other files', async () => {
  const w = await world();
  writeInventory(w, null, {
    ssh: [{ identityFile: '/keys/./a' }, { identityFile: '~/keys/b' }, { identityFile: 'relative' }, { identityFile: 5 }, {}],
    kubernetes: [{ kubeconfig: '/k/c.yaml', tunnel: { identityFile: '/keys/c' } }, { kubeconfig: '/k/d.yaml', tunnel: 'odd' }],
    redis: [{ tunnel: { identityFile: '/keys/e' } }, { tunnel: null }],
    postgres: [{ tunnel: { identityFile: '/keys/f' } }],
  });
  writeInventory(w, 'shop', {});
  const files = otherSecretFiles(otherInventories(withProject(w.env, 'shop')));
  assert.deepEqual(files, ['/keys/a', path.join(os.homedir(), 'keys/b'), '/k/c.yaml', '/keys/c', '/k/d.yaml', '/keys/e', '/keys/f']);
});

test('ksproxy check refuses a local folder that holds the key of an ssh target, a Kubernetes tunnel, a service tunnel, or another file', async () => {
  const w = await world();
  const call = ['--project', 'shop', 'local', 'infra', 'cat', 'keys/shop_key'];
  const refused = { code: 1, out: `DENIED: ${HOLDS}\n`, err: '' };
  for (const named of [{ ssh: [sshWithKey(w.key)] }, { kubernetes: [kubeWithKey(w.key)] }, { redis: [redisWithKey(w.key)] }]) {
    writeInventory(w, 'shop', { ...named, local: [local(w.repo)] });
    assert.deepEqual(await check(w, call), refused, JSON.stringify(named));
  }
  // Named only in another project's file, by each of the three.
  for (const named of [{ ssh: [sshWithKey(w.key)] }, { kubernetes: [kubeWithKey(w.key)] }, { redis: [redisWithKey(w.key)] }]) {
    writeInventory(w, 'shop', { local: [local(w.repo)] });
    writeInventory(w, 'ops', named);
    assert.deepEqual(await check(w, call), refused, JSON.stringify(named));
  }
  // A key outside the folder leaves it open.
  writeInventory(w, 'ops', { ssh: [sshWithKey(path.join(w.base, 'elsewhere_key'))] });
  assert.equal((await check(w, call)).out, 'ALLOWED by rule: cat *\n');
});

test('start skips and doctor fails a local target whose folder holds the key, with the text of a kubeconfig', async () => {
  const w = await world();
  writeInventory(w, 'shop', { ssh: [sshWithKey(w.key)], local: [local(w.repo)] });
  const env = withProject(w.env, 'shop');
  const run = launch({ env }, { all: true });
  await ready(run);
  try {
    assert.match(run.proc.stderr.text, rowRe('loc', 'SKIPPED', 'infra', HOLDS.replace(/[()]/g, '\\$&')));
    assert.match(run.proc.stderr.text, rowRe('ssh', 'UP', 'web1', '1 rule'));
  } finally {
    assert.equal(await stopWith(run), 0);
  }
  const proc = fakeProcess();
  assert.equal(await main(['doctor', '--project', 'shop'], w.env, { process: proc }), 1);
  assert.match(proc.stdout.text, new RegExp(`loc +infra +FAIL +${HOLDS.replace(/[()]/g, '\\$&')}$`, 'm'));
});
