import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { askCall } from '../src/server/broker.js';
import { main } from '../src/cli/cli.js';
import { askControl } from '../src/server/control.js';
import { callSocketPath, controlSocketPath } from '../src/inventory/paths.js';
import { callTool } from '../src/server/tools.js';
import {
  cleanupAll, fakeProcess, freePorts, launch, makeWorld, ready, stopWith,
} from './start-helpers.js';

// A kubeconfig, an ssh key and a client file of Kafka from a source: written to a private file for the program while
// the target is open, again at a reconnect, removed when it closes and at the end of start, and never shown to the agent.

after(() => cleanupAll());

const KEY = 'made-up-key-line-one\nmade-up-key-line-two';
const CLIENT = 'security.protocol=SASL_SSL\nsasl.password=made-up-client-password';
const kubeconfig = (user = {}) => JSON.stringify({
  'current-context': 'lab',
  contexts: [{ name: 'lab', context: { cluster: 'lab', user: 'lab' } }],
  clusters: [{ name: 'lab', cluster: { server: 'https://192.0.2.1:6443' } }],
  users: [{ name: 'lab', user: { token: 'made-up-kube-token', ...user } }],
});
const env = (key) => ({ from: 'env', key });

async function world(targets, extraEnv = {}) {
  const w = await makeWorld({ extraEnv: { NO_COLOR: '1', ...extraEnv } });
  delete w.env.KSPROXY_PROJECT;
  fs.writeFileSync(path.join(w.env.KSPROXY_CONFIG_DIR, 'inventory.json'), JSON.stringify({ targets }));
  w.private = path.join(w.sessionDir, 'private');
  w.sshKeys = path.join(w.base, 'ssh-keys.log');
  w.kubeKeys = path.join(w.base, 'kube-keys.log');
  Object.assign(w.env, {
    KSPROXY_FAKE_SSH_KEY_LOG: w.sshKeys, KSPROXY_FAKE_KUBECTL_KEY_LOG: w.kubeKeys, KSPROXY_FAKE_KUBECTL_VIEW: '1',
  });
  return w;
}
const lines = (file) => fs.readFileSync(file, 'utf8').trim().split('\n').map((line) => JSON.parse(line));
// The private folder as a text would name it: a temp folder of macOS is under /private, so that word alone says nothing.
const PRIVATE = path.join('session', 'private');
const privateNames = (w) => (fs.existsSync(w.private) ? fs.readdirSync(w.private).sort() : []);

// Everything the agent can read, but the private folder itself: the files of the session folder and list_targets.
async function agentTexts(w) {
  const files = fs.readdirSync(w.sessionDir, { withFileTypes: true }).filter((item) => item.isFile())
    .map((item) => fs.readFileSync(path.join(w.sessionDir, item.name), 'utf8'));
  return [...files, (await callTool('list_targets', {}, w.env)).text];
}
const shown = (run, w) => `${run.proc.stdout.text}${run.proc.stderr.text}${fs.readFileSync(w.auditLog, 'utf8')}`;
const reconnect = async (w, name) => {
  const messages = [];
  await askControl(controlSocketPath(w.env), name, (message) => messages.push(message));
  return JSON.stringify(messages);
};

test('ssh: a key from env is a 0600 file while open, written again at a reconnect, removed at the end', async () => {
  const w = await world({
    ssh: [{
      name: 'web1', host: 'web1.example.com', allow: ['uptime'], credentials: { identityFile: env('SHOP_KEY') },
    }],
  }, { SHOP_KEY: KEY });
  // What a killed start left goes at the next one.
  fs.mkdirSync(w.private, { recursive: true });
  fs.writeFileSync(path.join(w.private, 'left.identityFile'), 'old');
  const run = launch(w, { all: true });
  await ready(run);
  const [first] = lines(w.sshKeys);
  assert.deepEqual([first.mode, first.content], [0o600, `${KEY}\n`]);
  assert.equal(first.file, path.join(w.private, 'web1.identityFile'));
  assert.equal(fs.statSync(w.private).mode & 0o777, 0o700);
  assert.deepEqual(privateNames(w), ['web1.identityFile']);
  for (const text of await agentTexts(w)) {
    for (const part of ['made-up-key', 'web1.identityFile', w.private, PRIVATE]) assert.ok(!text.includes(part), `${part} in ${text}`);
  }
  assert.match(await reconnect(w, 'web1'), /web1 UP/);
  assert.equal(lines(w.sshKeys).length >= 2, true);
  assert.equal(lines(w.sshKeys).at(-1).content, `${KEY}\n`);
  assert.equal(await stopWith(run), 0);
  assert.equal(fs.existsSync(w.private), false);
  assert.ok(!shown(run, w).includes('made-up-key'));
});

test('ssh: a key that cannot be given to ssh skips the target without the path, and leaves no file', async () => {
  const w = await world({
    ssh: [
      {
        name: 'web1', host: 'web1.example.com', allow: ['uptime'], credentials: { identityFile: env('NOT_SET_HERE') },
      },
      { name: 'web2', host: 'web2.example.com', allow: ['uptime'] },
    ],
  });
  const run = launch(w, { all: true });
  await ready(run);
  assert.match(run.proc.stderr.text, /SKIPPED +web1 +credentials\.identityFile: env NOT_SET_HERE is not set/);
  assert.deepEqual(privateNames(w), []);
  assert.equal(await stopWith(run), 0);
});

test('kubernetes: a kubeconfig and a tunnel key from a source, checked first; a relative path is refused', async () => {
  const [proxyPort, badPort, localPort] = await freePorts(3);
  const w = await world({
    kubernetes: [
      {
        name: 'lab', proxyPort, allow: ['get ...'], credentials: { kubeconfig: env('LAB_KUBECONFIG') },
        tunnel: {
          host: 'tunhost', localPort, remote: '127.0.0.1:6443', credentials: { identityFile: { from: 'bash', args: 'printf made-up-tunnel-key' } },
        },
      },
      {
        name: 'bad', proxyPort: badPort, allow: ['get ...'], credentials: { kubeconfig: env('BAD_KUBECONFIG') },
      },
    ],
  }, { LAB_KUBECONFIG: kubeconfig(), BAD_KUBECONFIG: kubeconfig({ 'client-key': 'key.pem' }) });
  const run = launch(w, { all: true });
  await ready(run);
  const [proxy] = lines(w.kubeKeys);
  assert.deepEqual([proxy.mode, proxy.content], [0o600, `${kubeconfig()}\n`]);
  assert.equal(proxy.file, path.join(w.private, 'lab.kubeconfig'));
  assert.equal(lines(w.sshKeys)[0].content, 'made-up-tunnel-key\n');
  assert.match(run.proc.stderr.text, /SKIPPED +bad +BAD_KUBECONFIG: users\[0\]\.user\.client-key is a relative path/);
  assert.deepEqual(privateNames(w), ['lab.kubeconfig', 'lab.tunnel.identityFile']);
  for (const text of await agentTexts(w)) {
    for (const part of ['made-up-kube-token', 'made-up-tunnel-key', w.private, PRIVATE]) assert.ok(!text.includes(part), `${part} in ${text}`);
  }
  assert.match(await reconnect(w, 'lab'), /lab UP/);
  assert.equal(lines(w.kubeKeys).at(-1).content, `${kubeconfig()}\n`);
  assert.deepEqual(privateNames(w), ['lab.kubeconfig', 'lab.tunnel.identityFile']);
  assert.equal(await stopWith(run), 0);
  assert.equal(fs.existsSync(w.private), false);
  assert.ok(!shown(run, w).includes('made-up-kube-token'));
});

test('kafka: a client file from env; its path and content are hidden in the answers', async () => {
  const w = await world({}, { CLIENT_FILE: CLIENT });
  const bin = path.join(w.base, 'kafka-bin');
  fs.mkdirSync(bin);
  // Prints its arguments, then the file of --command-config, as a client that names both in an error would.
  fs.writeFileSync(path.join(bin, 'kafka-topics'), '#!/bin/sh\necho "$@"\ncat "$4"\necho "$4" >&2\necho "Invalid value made-up-client-password for sasl.password"\n', { mode: 0o755 });
  fs.writeFileSync(path.join(w.env.KSPROXY_CONFIG_DIR, 'inventory.json'), JSON.stringify({
    targets: {
      kafka: [{
        name: 'logs', bootstrap: 'kafka1:9092', binDir: bin, allow: ['topics --list'], credentials: { clientConfig: env('CLIENT_FILE') },
      }],
    },
  }));
  const run = launch(w, { all: true });
  await ready(run);
  assert.deepEqual(privateNames(w), ['logs.clientConfig']);
  const call = () => askCall(callSocketPath(w.env), {
    kind: 'kafka', name: 'logs', input: 'topics --list', timeoutSeconds: 20,
  }, 30000, 'kafka');
  const answer = await call();
  assert.equal(answer.isError, false, answer.text);
  for (const part of ['made-up-client-password', 'logs.clientConfig', w.private, PRIVATE]) assert.ok(!answer.text.includes(part), answer.text);
  assert.match(answer.text, /--command-config \[hidden\]/);
  assert.match(await reconnect(w, 'logs'), /logs UP/);
  assert.match((await call()).text, /--command-config \[hidden\]/);
  assert.equal(await stopWith(run), 0);
  assert.equal(fs.existsSync(w.private), false);
});

test('a tunnel key and a port forward kubeconfig from a source are written for their ssh and proxy, and removed', async () => {
  const [localPort, forwardPort] = await freePorts(2);
  const w = await world({}, { HOP_KEY: KEY, LAB_KUBECONFIG: kubeconfig(), KSPROXY_FAKE_KUBECTL_API: '{}' });
  fs.writeFileSync(path.join(w.env.KSPROXY_CONFIG_DIR, 'inventory.json'), JSON.stringify({
    targets: {
      redis: [{
        name: 'cache', host: 'redis1.example.com', allow: ['ping'], tunnel: { host: 'bastion1', credentials: { identityFile: env('HOP_KEY') } },
      }],
    },
    portforwards: {
      kubernetes: [{
        name: 'api', to: 'web.shop.svc:80', localPort: forwardPort, credentials: { kubeconfig: env('LAB_KUBECONFIG') },
      }],
    },
  }));
  assert.ok(localPort > 0);
  const run = launch(w, { all: true });
  await ready(run);
  const [hop] = lines(w.sshKeys);
  assert.equal(hop.content, `${KEY}\n`);
  assert.equal(hop.mode, 0o600);
  assert.ok(hop.file.startsWith(`${w.private}${path.sep}`), hop.file);
  assert.ok(privateNames(w).some((name) => name.endsWith('.kubeconfig')), privateNames(w).join(' '));
  for (const text of await agentTexts(w)) {
    for (const part of ['made-up-key', 'made-up-kube-token', w.private, PRIVATE]) assert.ok(!text.includes(part), `${part} in ${text}`);
  }
  assert.equal(await stopWith(run), 0);
  assert.equal(fs.existsSync(w.private), false);
});

test('doctor: writes its private files in its own folder, removes them, and says when a start left some', async () => {
  const [proxyPort] = await freePorts(1);
  const w = await world({
    ssh: [{
      name: 'web1', host: 'web1.example.com', allow: ['uptime'], credentials: { identityFile: env('SHOP_KEY') },
    }],
    kubernetes: [{
      name: 'lab', proxyPort, allow: ['get ...'], credentials: { kubeconfig: env('LAB_KUBECONFIG') },
    }],
  }, { SHOP_KEY: KEY, LAB_KUBECONFIG: kubeconfig() });
  fs.mkdirSync(w.private, { recursive: true });
  fs.writeFileSync(path.join(w.private, 'web1.identityFile'), 'left');
  const proc = fakeProcess();
  const code = await main(['doctor'], w.env, { process: proc });
  const out = proc.stdout.text;
  assert.equal(code, 0, out);
  assert.match(out, /private files of an earlier ksproxy start are left in its session folder/);
  const [ssh] = lines(w.sshKeys);
  assert.equal(ssh.content, `${KEY}\n`);
  assert.ok(!ssh.file.startsWith(w.private), ssh.file);
  assert.equal(fs.existsSync(ssh.file), false);
  assert.equal(fs.existsSync(lines(w.kubeKeys)[0].file), false);
  for (const part of ['made-up-key', 'made-up-kube-token', ssh.file]) assert.ok(!out.includes(part), out);
  // What was left stays for the next start.
  assert.deepEqual(privateNames(w), ['web1.identityFile']);
});

test('reconnect of a cluster opens its forwards again with a kubeconfig from a source', async () => {
  const [proxyPort, localPort] = await freePorts(2);
  const w = await world({}, { LAB_KUBECONFIG: kubeconfig(), KSPROXY_FAKE_KUBECTL_API: '{}' });
  fs.writeFileSync(path.join(w.env.KSPROXY_CONFIG_DIR, 'inventory.json'), JSON.stringify({
    targets: {
      kubernetes: [{
        name: 'lab', proxyPort, allow: ['get ...'], credentials: { kubeconfig: env('LAB_KUBECONFIG') },
      }],
    },
    portforwards: { kubernetes: [{ name: 'api', to: 'web.shop.svc:80', localPort, target: 'lab' }] },
  }));
  const run = launch(w, { all: true });
  await ready(run);
  const said = await reconnect(w, 'lab');
  assert.doesNotMatch(said, /was not looked up/);
  assert.match(said, /lab UP/);
  assert.ok(privateNames(w).some((name) => name.startsWith('forward_lab')), privateNames(w).join(' '));
  assert.equal(await stopWith(run), 0);
  assert.equal(fs.existsSync(w.private), false);
});

test('the password values of a kafka client file given as a path are hidden in the answers', async () => {
  const w = await world({});
  const bin = path.join(w.base, 'kafka-bin');
  fs.mkdirSync(bin);
  fs.writeFileSync(path.join(bin, 'kafka-topics'), '#!/bin/sh\necho "Invalid value made-up-client-password for sasl.password"\n', { mode: 0o755 });
  const file = path.join(w.base, 'client.properties');
  fs.writeFileSync(file, `${CLIENT}\n`);
  const target = (name, more) => ({
    name, bootstrap: 'kafka1:9092', binDir: bin, allow: ['topics --list'], ...more,
  });
  fs.writeFileSync(path.join(w.env.KSPROXY_CONFIG_DIR, 'inventory.json'), JSON.stringify({
    targets: { kafka: [target('new', { credentials: { clientConfig: { from: 'file', key: file } } }), target('old', { clientConfig: file })] },
  }));
  const run = launch(w, { all: true });
  await ready(run);
  for (const name of ['new', 'old']) {
    const answer = await askCall(callSocketPath(w.env), {
      kind: 'kafka', name, input: 'topics --list', timeoutSeconds: 20,
    }, 30000, 'kafka');
    assert.match(answer.text, /Invalid value \[hidden\] for sasl\.password/, `${name}: ${answer.text}`);
  }
  assert.equal(await stopWith(run), 0);
});
