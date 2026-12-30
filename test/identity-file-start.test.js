import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { main } from '../src/cli/cli.js';
import { callTool } from '../src/server/tools.js';
import {
  cleanupAll, fakeProcess, launch, makeWorld, ready, stopWith,
} from './start-helpers.js';
import { openingsOf, rowRe } from './start-rows.js';

after(() => cleanupAll());

// start and doctor of an ssh target and a Kubernetes tunnel with identityFile and options, through the fake ssh: the
// words reach the ssh that opens the connection, a missing file skips that target with the reason, and nothing of
// either field reaches the agent.

const LOG_KEY = ['KSPROXY', 'FAKE', 'SSH', 'LOG'].join('_');
const PROJECT_KEY = ['KSPROXY', 'PROJECT'].join('_');
const KEY_NAME = 'shop_key';
const OPTION = 'Port=2299';
const WARN = 'WarnWeakCrypto=no-pq-kex';
const LEAKS = [KEY_NAME, 'gone_key', OPTION, 'IdentitiesOnly=yes', 'identityFile', WARN];

// A world with the given targets, its fake ssh logging its arguments, a key file and the path of a missing one.
async function keyWorld(targets) {
  const w = await makeWorld(targets());
  w.key = path.join(w.base, KEY_NAME);
  w.gone = path.join(w.base, 'gone_key');
  fs.writeFileSync(w.key, 'not a key\n');
  // The inventory again, now with the paths of this world.
  const file = path.join(w.env[['KSPROXY', 'CONFIG', 'DIR'].join('_')], 'inventory.json');
  const text = fs.readFileSync(file, 'utf8').replaceAll('"/placeholder-key"', JSON.stringify(w.key))
    .replaceAll('"/placeholder-gone"', JSON.stringify(w.gone));
  fs.writeFileSync(file, text);
  w.log = path.join(w.base, 'ssh.log');
  w.env[LOG_KEY] = w.log;
  delete w.env[PROJECT_KEY];
  return w;
}
const masters = (w) => fs.readFileSync(w.log, 'utf8').trim().split('\n').map((l) => JSON.parse(l))
  .filter((argv) => argv.includes('-M'));
const KEY = '/placeholder-key';
const GONE = '/placeholder-gone';

const sshTargets = () => ({
  ssh: [
    {
      name: 'web1', host: 'deploy@192.0.2.10', identityFile: KEY, options: [OPTION, WARN], allow: ['uptime'],
    },
    {
      name: 'web2', host: 'web2.example.com', identityFile: GONE, allow: ['uptime'],
    },
    { name: 'web3', host: 'web3.example.com', allow: ['uptime'] },
  ],
});

const kubeTargets = () => ({
  ssh: [],
  kubernetes: [
    { name: 'lab', tunnel: { identityFile: KEY, options: [OPTION, WARN] } },
    { name: 'gone', tunnel: { identityFile: GONE } },
  ],
});

// Every file of the session folder, and the answer of list_targets: what the agent can read.
async function agentTexts(w) {
  const files = fs.readdirSync(w.sessionDir, { withFileTypes: true }).filter((item) => item.isFile())
    .map((item) => fs.readFileSync(path.join(w.sessionDir, item.name), 'utf8'));
  assert.ok(files.some((text) => text.includes('"targets"')));
  return [...files, (await callTool('list_targets', {}, w.env)).text];
}

function assertNoLeak(texts) {
  for (const text of texts) {
    for (const part of LEAKS) assert.equal(text.includes(part), false, `${part} in ${text}`);
  }
}

test('start: an ssh target opens with the key and the settings, a missing key skips its target, nothing reaches the agent', async () => {
  const w = await keyWorld(sshTargets);
  const run = launch(w, { all: true });
  await ready(run);
  try {
    const stderr = run.proc.stderr.text;
    assert.match(stderr, rowRe('ssh', 'SKIPPED', 'web2', `identity file not found: "${w.gone.replaceAll('/', '\\/')}"`));
    const session = JSON.parse(fs.readFileSync(path.join(w.sessionDir, 'session.json'), 'utf8'));
    assert.deepEqual(session.targets.map((t) => t.name), ['web1', 'web3']);
    const [one, three] = masters(w);
    assert.deepEqual(one.slice(9, 17), ['-o', OPTION, '-o', WARN, '-i', w.key, '-o', 'IdentitiesOnly=yes']);
    assert.deepEqual(one.slice(-2), ['--', 'deploy@192.0.2.10']);
    assert.equal(three.includes('-i') || three.includes(OPTION) || three.includes(WARN), false);
    assertNoLeak(await agentTexts(w));
  } finally {
    assert.equal(await stopWith(run), 0);
  }
});

test('start: a Kubernetes tunnel opens with the key and the settings, a missing key skips its cluster', async () => {
  const w = await keyWorld(kubeTargets);
  const run = launch(w, { all: true });
  await ready(run);
  try {
    assert.match(run.proc.stderr.text, rowRe('kube', 'SKIPPED', 'gone', `lab cluster +ssh tunnel: identity file not found: "${w.gone.replaceAll('/', '\\/')}"`));
    const session = JSON.parse(fs.readFileSync(path.join(w.sessionDir, 'session.json'), 'utf8'));
    assert.deepEqual(session.targets.map((t) => t.name), ['lab']);
    assert.deepEqual(Object.keys(session.targets[0].tunnel), ['host', 'socket', 'pid']);
    const [lab] = masters(w);
    assert.deepEqual(lab.slice(9, 17), ['-o', OPTION, '-o', WARN, '-i', w.key, '-o', 'IdentitiesOnly=yes']);
    assert.equal(lab.at(-1), 'tunhost');
    assertNoLeak(await agentTexts(w));
  } finally {
    assert.equal(await stopWith(run), 0);
  }
});

test('doctor: the target with a missing key is SKIPPED, then FAIL with the reason, and the others are checked', async () => {
  for (const [targets, lines] of [
    [sshTargets, (w) => [
      `ssh web2 SKIPPED identity file not found: "${w.gone}"`, `ssh web2 FAIL identity file not found: "${w.gone}"`,
    ]],
    [kubeTargets, (w) => [
      `kube gone SKIPPED ssh tunnel: identity file not found: "${w.gone}"`, `kube gone FAIL ssh tunnel: identity file not found: "${w.gone}"`,
    ]],
  ]) {
    const w = await keyWorld(targets);
    const proc = fakeProcess();
    const code = await main(['doctor'], w.env, { process: proc });
    assert.equal(code, 1, proc.stdout.text);
    const out = proc.stdout.text.split('\n').map((line) => line.trim().split(/\s+/).slice(1).join(' '));
    for (const line of lines(w)) assert.ok(out.includes(line), `${line} in ${proc.stdout.text}`);
    const opened = masters(w);
    assert.equal(opened.length, targets === sshTargets ? 2 : 1);
    assert.deepEqual(opened[0].slice(9, 17), ['-o', OPTION, '-o', WARN, '-i', w.key, '-o', 'IdentitiesOnly=yes']);
  }
});
