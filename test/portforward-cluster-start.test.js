import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { main } from '../src/cli.js';
import { reconnectCommand } from '../src/reconnect-cli.js';
import { callTool } from '../src/tools.js';
import { pidGone } from '../src/session.js';
import { respServer, simpleAnswer } from './fixtures/resp-server.js';
import {
  cleanupAll, fakeProcess, freePorts, launch, makeWorld, ready, stopWith, waitFor,
} from './start-helpers.js';
import { NO_LATE_OPENING, openingsOf, rowRe } from './start-rows.js';

// A real start of a redis target whose portforward entry goes through a kubernetes target: the fake kubectl serves the
// proxy of the agent on its port and the proxy of the forwards on its socket file, whose pod streams reach a stand-in
// Redis server. Nothing of the entry reaches the agent; the cluster's health and its reconnect carry the target.

const key = (name) => ['KSPROXY', name].join('_');
const PASSWORD_VAR = 'PF_CLUSTER_REDIS_PASSWORD';
const PASSWORD = 'pw-CLU5TER-7f2e-unmistakable';
const NS = '/api/v1/namespaces/billing';
const SERVICE = { spec: { selector: { app: 'cache' }, ports: [{ port: 6379, targetPort: 6379 }] } };
const POD = {
  metadata: { name: 'cache-0' },
  status: { phase: 'Running', conditions: [{ type: 'Ready', status: 'True' }] },
};
const FORWARD = { name: 'cache-k8s', to: 'cache.billing.svc:6379', target: 'k8s-dev' };
// The host of the target comes from "to", as it does through ssh; the entry, its socket file and its log never show.
const PARTS = ['cache-k8s', 'kfw-', 'fwd-'];

const servers = [];
after(async () => {
  for (const server of servers) await server.close();
  cleanupAll();
});

async function world({ allow = ['get pods'], objects = {}, tunnel } = {}) {
  const s = await respServer(simpleAnswer);
  servers.push(s);
  const api = {
    objects: {
      [`${NS}/services/cache`]: [200, SERVICE],
      [`${NS}/pods?labelSelector=${encodeURIComponent('app=cache')}`]: [200, { items: [POD] }],
      ...objects,
    },
    ports: { 6379: s.port },
  };
  const w = await makeWorld({
    ssh: [],
    kubernetes: [{ name: 'k8s-dev', allow, ...(tunnel === undefined ? {} : { tunnel }) }],
    extraEnv: {
      [PASSWORD_VAR]: PASSWORD, [key('HEALTH_MS')]: '200', NO_COLOR: '1', KSPROXY_FAKE_KUBECTL_API: JSON.stringify(api),
    },
  });
  const file = path.join(w.env[key('CONFIG_DIR')], 'inventory.json');
  const raw = JSON.parse(fs.readFileSync(file, 'utf8'));
  fs.writeFileSync(file, JSON.stringify({
    ...raw,
    portforwards: { kubernetes: [FORWARD] },
    redis: [{
      name: 'cache', portforward: 'cache-k8s', passwordEnv: PASSWORD_VAR, allow: ['GET *', 'PING'],
    }],
  }));
  w.agentEnv = { ...w.env };
  delete w.agentEnv[PASSWORD_VAR];
  w.service = s;
  w.api = api;
  return w;
}

const forwardPid = (w) => JSON.parse(fs.readFileSync(path.join(w.socketDir, 'fwd-k8s-dev.pid'), 'utf8')).pid;
const writeApi = (w, objects = {}) => fs.writeFileSync(w.env.KSPROXY_FAKE_KUBECTL_API_FILE, JSON.stringify({
  ...w.api, objects: { ...w.api.objects, ...objects },
}));
const reconnect = async (w, name) => {
  const proc = fakeProcess();
  const ctx = { proc, out: (text) => proc.stdout.write(`${text}\n`), err: (text) => proc.stderr.write(`${text}\n`) };
  const code = await reconnectCommand({ project: null, named: false, rest: [name] }, w.env, ctx);
  return { code, out: proc.stdout.text, err: proc.stderr.text };
};
const leftovers = (w) => (fs.existsSync(w.socketDir) ? fs.readdirSync(w.socketDir).filter((n) => n.startsWith('fwd-') || n.startsWith('kfw-')) : []);

test('a redis target through a cluster: the trial and the calls go over pod streams; nothing of the entry reaches the agent', async () => {
  const w = await world();
  const run = launch(w, { kube: ['k8s-dev'], redis: ['cache'] }, { limits: NO_LATE_OPENING });
  await ready(run);
  try {
    const err = run.proc.stderr.text;
    assert.equal(/SKIPPED/.test(err), false, err);
    // The log names the port forward of the route, never the cluster. Nothing can ask on a way through a cluster, so a
    // quick open has no OPENING row, and the table never shows the address or the route.
    assert.match(openingsOf(w.auditLog, 'cache').join('\n'), /^.*cache\.billing\.svc:6379.*, through portforward cache-k8s$/);
    assert.doesNotMatch(err, /rds +OPENING|through|billing\.svc|6379/);
    assert.match(err, rowRe('rds', 'WARN', 'cache', 'the servers on the route can read and change the traffic.*'));
    assert.match(err, rowRe('rds', 'UP', 'cache', '2 rules'));
    assert.doesNotMatch(err, /move the service/);
    assert.deepEqual(w.service.commands, [['AUTH', PASSWORD], ['PING']]);
    const answer = await callTool('redis_command', { target: 'cache', command: 'get k1' }, w.agentEnv);
    assert.deepEqual(answer, { text: 'exit code: 0\n--- stdout ---\n"value-of-k1"', isError: false });
    const texts = [answer.text, (await callTool('list_targets', {}, w.agentEnv)).text];
    for (const name of ['session.json', 'AGENT.md']) texts.push(fs.readFileSync(path.join(w.sessionDir, name), 'utf8'));
    texts.push(JSON.stringify(fs.readFileSync(w.auditLog, 'utf8').trim().split('\n').map((l) => JSON.parse(l)).filter((e) => e.event === 'call')));
    for (const text of texts) {
      for (const part of [...PARTS, PASSWORD]) assert.ok(!text.includes(part), `${part} in ${text}`);
    }
    assert.ok(fs.existsSync(path.join(w.sessionDir, 'fwd-k8s-dev.log')));
    assert.equal(leftovers(w).length, 2, 'the socket file and the pid file of the proxy of the forwards');
  } finally {
    assert.equal(await stopWith(run), 0);
  }
  assert.deepEqual(leftovers(w), []);
});

test('a way through a cluster that opens slowly: the OPENING row of its target shows the description alone; one that fails ends with SKIPPED', async () => {
  const w = await world();
  const [port] = await freePorts(1);
  const file = path.join(w.env[key('CONFIG_DIR')], 'inventory.json');
  const raw = JSON.parse(fs.readFileSync(file, 'utf8'));
  raw.redis[0].description = 'the cache';
  raw.portforwards.kubernetes.push({
    name: 'cache-ui', to: 'cache.billing.svc:6379', target: 'k8s-dev', localPort: port, description: 'the cache page',
  });
  fs.writeFileSync(file, JSON.stringify(raw));
  // The proxy of the forwards listens after a moment: its start is the slow part of the open of the target.
  w.env.KSPROXY_FAKE_KUBECTL_SLOW = '300';
  const run = launch(w, { all: true }, { limits: { openingMs: 20 } });
  await ready(run);
  const err = run.proc.stderr.text;
  assert.equal(await stopWith(run), 0);
  assert.match(err, rowRe('rds', 'OPENING', 'cache', 'the cache'));
  assert.match(err, rowRe('rds', 'UP', 'cache', 'the cache +2 rules'));
  assert.ok(err.indexOf('rds   OPENING') < err.indexOf('rds   UP'), err);
  assert.match(err, rowRe('fwd', 'UP', 'cache-ui', `the cache page +127\\.0\\.0\\.1:${port}`));
  assert.doesNotMatch(err, /through|billing\.svc|6379/);

  // A way that does not open: the timer ends with it, and SKIPPED is the last row of the target.
  w.env.KSPROXY_FAKE_KUBECTL_EXIT = '1';
  const failed = launch(w, { all: true }, { limits: { openingMs: 1000 } });
  await ready(failed);
  await new Promise((resolve) => { setTimeout(resolve, 1200); });
  const rows = failed.proc.stderr.text.split('\n').filter((line) => line.startsWith('rds '));
  assert.match(rows.at(-1), /^rds +SKIPPED +cache +the cache +the forwards of k8s-dev: the kubectl proxy of the forwards did not start/);
  assert.equal(failed.proc.stderr.text.includes('OPENING  cache'), false, failed.proc.stderr.text);
  assert.equal(await stopWith(failed), 0);
  assert.deepEqual(leftovers(w), []);
});

test('a cluster whose rules write: the warning of a moved service, for a target and a port of the owner, only while the cluster is picked; a login that fails skips the target', async () => {
  const w = await world({ allow: ['get pods', 'delete pod *'] });
  const [port] = await freePorts(1);
  const file = path.join(w.env[key('CONFIG_DIR')], 'inventory.json');
  const raw = JSON.parse(fs.readFileSync(file, 'utf8'));
  raw.portforwards.kubernetes.push({
    name: 'cache-ui', to: 'cache.billing.svc:6379', target: 'k8s-dev', localPort: port,
  });
  fs.writeFileSync(file, JSON.stringify(raw));
  const moved = (forward) => `the rules of k8s-dev let an agent move the service of portforward ${forward} to a pod of its own, which then gets the password`;
  const run = launch(w, { kube: ['k8s-dev'], redis: ['cache'], portforward: ['cache-ui'] });
  await ready(run);
  assert.match(run.proc.stderr.text, rowRe('rds', 'WARN', 'cache', moved('cache-k8s')));
  assert.match(run.proc.stderr.text, rowRe('fwd', 'WARN', 'cache-ui', moved('cache-ui')));
  assert.equal(await stopWith(run), 0);
  // Not picked, the cluster is open for the port forwards only: no agent reaches it, so there is no such warning.
  const alone = launch(w, { redis: ['cache'], portforward: ['cache-ui'] });
  await ready(alone);
  assert.match(alone.proc.stderr.text, rowRe('rds', 'UP', 'cache', '.*'));
  assert.doesNotMatch(alone.proc.stderr.text, /let an agent move/);
  assert.equal(await stopWith(alone), 0);

  const login = await world({ objects: { [`${NS}/services/cache`]: [401, { kind: 'Status' }] } });
  const denied = launch(login, { kube: ['k8s-dev'], redis: ['cache'] });
  await ready(denied);
  assert.match(denied.proc.stderr.text, rowRe('rds', 'SKIPPED', 'cache', 'the forwards of k8s-dev: the login of the cluster was refused or failed'));
  assert.equal(await stopWith(denied), 0);
  assert.deepEqual(leftovers(login), []);
});

test('a picked target on the same kubeconfig as a cluster that reads only: the warning of a moved service names it', async () => {
  const w = await world();
  const [port, proxyPort] = await freePorts(2);
  const file = path.join(w.env[key('CONFIG_DIR')], 'inventory.json');
  const raw = JSON.parse(fs.readFileSync(file, 'utf8'));
  const [dev] = raw.kubernetes;
  raw.kubernetes.push({
    ...dev, name: 'k8s-admin', proxyPort, allow: ['get pods', 'delete pod *'],
  });
  raw.portforwards.kubernetes.push({
    name: 'cache-ui', to: 'cache.billing.svc:6379', target: 'k8s-dev', localPort: port,
  });
  fs.writeFileSync(file, JSON.stringify(raw));
  const moved = (forward) => `the rules of k8s-admin let an agent move the service of portforward ${forward} to a pod of its own, which then gets the password`;
  // k8s-dev is open for the port forwards only, and an agent reaches its cluster through k8s-admin.
  const run = launch(w, { kube: ['k8s-admin'], redis: ['cache'], portforward: ['cache-ui'] });
  await ready(run);
  assert.match(run.proc.stderr.text, rowRe('rds', 'WARN', 'cache', moved('cache-k8s')));
  assert.match(run.proc.stderr.text, rowRe('fwd', 'WARN', 'cache-ui', moved('cache-ui')));
  assert.equal(await stopWith(run), 0);
  // k8s-dev reads only, and k8s-admin is not picked: no warning.
  const reads = launch(w, { kube: ['k8s-dev'], redis: ['cache'], portforward: ['cache-ui'] });
  await ready(reads);
  assert.match(reads.proc.stderr.text, rowRe('rds', 'UP', 'cache', '.*'));
  assert.doesNotMatch(reads.proc.stderr.text, /let an agent move/);
  assert.equal(await stopWith(reads), 0);
});

test('the proxy of the forwards goes: the target is down; a reconnect of the cluster opens it again, and the target comes back', async () => {
  const w = await world();
  const run = launch(w, { kube: ['k8s-dev'], redis: ['cache'] });
  await ready(run);
  try {
    process.kill(forwardPid(w), 'SIGKILL');
    await waitFor(() => /rds +cache +DOWN +its cluster k8s-dev is down: run ksproxy reconnect k8s-dev$/m.test(run.proc.stderr.text), 10000, 'the DOWN line');
    const proc = fakeProcess();
    const ctx = { proc, out: (text) => proc.stdout.write(`${text}\n`), err: (text) => proc.stderr.write(`${text}\n`) };
    assert.equal(await reconnectCommand({ project: null, named: false, rest: ['k8s-dev'] }, w.env, ctx), 0, proc.stderr.text);
    await waitFor(() => /rds +cache +UP/m.test(run.proc.stderr.text.split('DOWN').at(-1)), 10000, 'the target to come back');
    const answer = await callTool('redis_command', { target: 'cache', command: 'get k2' }, w.agentEnv);
    assert.equal(answer.isError, false, answer.text);
  } finally {
    assert.equal(await stopWith(run), 0);
  }
  assert.deepEqual(leftovers(w), []);
});

test('Ctrl-C while the proxy of the forwards starts: the stop ends that start at once, and the proxy is gone', { timeout: 60000 }, async () => {
  const w = await world();
  // The proxy of the forwards would listen after a minute, and its start may take 10 minutes here: a stop that waited
  // for that start would not end within the time of this test.
  w.env.KSPROXY_FAKE_KUBECTL_SLOW = '60000';
  const run = launch(w, { kube: ['k8s-dev'], redis: ['cache'] }, { limits: { forwardStartMs: 600000 } });
  await waitFor(() => fs.existsSync(path.join(w.socketDir, 'fwd-k8s-dev.pid')), 20000, 'the start of the proxy of the forwards');
  const pid = forwardPid(w);
  await stopWith(run);
  assert.equal(pidGone(pid, process.kill), true);
});

test('ksproxy doctor of a target through a cluster opens only the proxy of the forwards, and passes', async () => {
  const w = await world();
  const proc = fakeProcess();
  const code = await main(['doctor', '--redis', 'cache'], w.env, { process: proc });
  assert.equal(code, 0, proc.stdout.text);
  assert.match(proc.stdout.text, /rds +cache +OK/m);
  assert.deepEqual(w.service.commands.at(-1), ['PING']);
});

test('ksproxy doctor of a target through a cluster with an ssh tunnel opens that tunnel too, and says when it cannot', async () => {
  const w = await world({ tunnel: {} });
  w.env[key('FAKE_SSH_LOG')] = path.join(w.base, 'ssh.log');
  const proc = fakeProcess();
  assert.equal(await main(['doctor', '--redis', 'cache'], w.env, { process: proc }), 0, proc.stdout.text);
  const masters = fs.readFileSync(w.env[key('FAKE_SSH_LOG')], 'utf8').trim().split('\n').map((l) => JSON.parse(l))
    .filter((argv) => argv.includes('-M'));
  assert.equal(masters.length, 1);
  assert.ok(masters[0].includes('-L'));

  const gone = await world({ tunnel: { identityFile: path.join(w.base, 'no-such-key') } });
  const bad = fakeProcess();
  assert.equal(await main(['doctor', '--redis', 'cache'], gone.env, { process: bad }), 1);
  assert.match(bad.stdout.text, /rds +cache +FAIL +the forwards of k8s-dev: ssh tunnel: identity file not found: /m);
});

test('a cluster that does not open skips its targets; a reconnect of a cluster that fails leaves them down; a failed reopen of the forwards is a WARN', async () => {
  const shut = await world();
  fs.rmSync(shut.kubeconfig);
  const run = launch(shut, { kube: ['k8s-dev'], redis: ['cache'] });
  assert.equal(await run.done, 1);
  assert.match(run.proc.stderr.text, rowRe('rds', 'SKIPPED', 'cache', 'its cluster k8s-dev is not open'));

  const w = await world();
  w.env.KSPROXY_FAKE_KUBECTL_API_FILE = path.join(w.base, 'api.json');
  writeApi(w);
  const live = launch(w, { kube: ['k8s-dev'], redis: ['cache'] });
  await ready(live);
  try {
    // The forwards do not open again: the login of the second proxy fails now.
    writeApi(w, { [`${NS}/services/cache`]: [401, { kind: 'Status' }] });
    const again = await reconnect(w, 'k8s-dev');
    assert.equal(again.out, 'kube k8s-dev WARN the forwards of k8s-dev: the login of the cluster was refused or failed\n');
    await waitFor(() => /rds +cache +DOWN +its cluster k8s-dev is down: run ksproxy reconnect k8s-dev$/m.test(live.proc.stderr.text), 10000, 'the DOWN line');
    writeApi(w);
    assert.match((await reconnect(w, 'cache')).out, /^rds cache UP/);
    // Now the cluster itself cannot open again: its target stays down, and no proxy of the forwards is left.
    fs.rmSync(w.kubeconfig);
    assert.match((await reconnect(w, 'k8s-dev')).out, /^kube k8s-dev SKIPPED kubeconfig not found/);
    assert.deepEqual(leftovers(w), []);
  } finally {
    assert.equal(await stopWith(live), 0);
  }
});

test('ksproxy check warns at a target through a cluster on which an agent may move its service, not at one that checks the certificate', async () => {
  const w = await world({ allow: ['get pods', 'label pods *'] });
  const proc = fakeProcess();
  await main(['check', 'redis', 'cache', 'GET', 'k1'], w.env, { process: proc });
  assert.match(proc.stderr.text, /^WARNING: redis "cache": the rules of k8s-dev let an agent move the service of portforward cache-k8s to a pod of its own, which then gets the password$/m);
  const file = path.join(w.env[key('CONFIG_DIR')], 'inventory.json');
  const raw = JSON.parse(fs.readFileSync(file, 'utf8'));
  raw.redis[0].tls = true;
  fs.writeFileSync(file, JSON.stringify(raw));
  const checked = fakeProcess();
  await main(['check', 'redis', 'cache', 'GET', 'k1'], w.env, { process: checked });
  assert.doesNotMatch(checked.stderr.text, /move the service/);
});

// Two ports of the owner through one cluster, each in a namespace of its own: the login may not read the second one.
async function portsWorld() {
  const [cachePort, webPort] = await freePorts(2);
  const w = await world({
    objects: {
      [`${NS}/pods?labelSelector=${encodeURIComponent('app=cache')}`]: [200, { items: [] }],
      '/api/v1/namespaces/web/services/web1': [403, { kind: 'Status', message: 'forbidden: User "ops@example.com"' }],
    },
  });
  const file = path.join(w.env[key('CONFIG_DIR')], 'inventory.json');
  const raw = JSON.parse(fs.readFileSync(file, 'utf8'));
  raw.portforwards.kubernetes.push(
    { name: 'cache-ui', to: 'cache.billing.svc:6379', target: 'k8s-dev', localPort: cachePort },
    { name: 'web-ui', to: 'web1.web.svc:80', target: 'k8s-dev', localPort: webPort },
  );
  fs.writeFileSync(file, JSON.stringify(raw));
  return { w, cachePort, webPort };
}
const FORBIDDEN = 'the login of the cluster may not do this; see the role in docs/kinds/kubernetes.md';
const pingOf = (port) => new Promise((resolve, reject) => {
  const socket = net.connect(port, '127.0.0.1');
  socket.setTimeout(5000, () => socket.destroy(new Error(`port ${port}: no answer within 5000 ms`)));
  socket.once('data', (chunk) => {
    resolve(String(chunk));
    socket.destroy();
  });
  socket.once('error', reject);
  socket.once('close', () => reject(new Error(`port ${port}: closed with no answer`)));
  socket.write('*1\r\n$4\r\nPING\r\n');
});
const shortly = (port) => new Promise((resolve, reject) => {
  const socket = net.connect(port, '127.0.0.1');
  const timer = setTimeout(() => {
    socket.destroy();
    reject(new Error(`port ${port}: no close within 5000 ms`));
  }, 5000);
  socket.once('error', () => {});
  socket.once('close', () => {
    clearTimeout(timer);
    resolve();
  });
});

test('a port whose namespace the login may not read is skipped with the reason; a failed stream of an open port says one WARN', async () => {
  const { w, cachePort, webPort } = await portsWorld();
  const run = launch(w, { kube: ['k8s-dev'], portforward: ['cache-ui', 'web-ui'] });
  await ready(run);
  try {
    const err = () => run.proc.stderr.text;
    assert.match(err(), rowRe('fwd', 'UP', 'cache-ui', `127\\.0\\.0\\.1:${cachePort}`));
    assert.match(err(), rowRe('fwd', 'SKIPPED', 'web-ui', `the forwards of k8s-dev: ${FORBIDDEN.replace(/\./g, '\\.')}`));
    assert.doesNotMatch(err(), /ops@example\.com|forbidden:/);
    await assert.rejects(new Promise((resolve, reject) => {
      const socket = net.connect(webPort, '127.0.0.1');
      socket.once('connect', () => {
        socket.destroy();
        resolve();
      });
      socket.once('error', reject);
    }), { code: 'ECONNREFUSED' });
    // The service has no ready pod: each connection is closed, and the reason is said once.
    await shortly(cachePort);
    const warned = () => err().split('\n').filter((line) => / fwd +cache-ui +WARN +a connection failed: /.test(line));
    await waitFor(() => warned().length === 1, 10000, 'the WARN of the failed stream');
    assert.match(warned()[0], /a connection failed: the service has no ready pod$/);
    await shortly(cachePort);
    await waitFor(() => fs.readFileSync(w.auditLog, 'utf8').split('\n').filter((l) => l.includes('"forward_connection"')).length === 2, 10000, 'the second connection in the log');
    assert.equal(warned().length, 1, 'the same reason is not said again within a minute');
    const session = JSON.parse(fs.readFileSync(path.join(w.sessionDir, 'session.json'), 'utf8'));
    assert.deepEqual(session.forwards, [{ name: 'cache-ui', description: '', state: 'up' }, { name: 'web-ui', description: '', state: 'skipped' }]);
  } finally {
    assert.equal(await stopWith(run), 0);
  }
  assert.deepEqual(leftovers(w), []);
});

test('a kubernetes target that is not picked opens for the port forwards only: no row, proxy or line of it for the agent; its health and reconnect are those of the port', async () => {
  const { w, cachePort } = await portsWorld();
  w.api.objects[`${NS}/pods?labelSelector=${encodeURIComponent('app=cache')}`] = [200, { items: [POD] }];
  w.env.KSPROXY_FAKE_KUBECTL_API_FILE = path.join(w.base, 'api.json');
  writeApi(w);
  const run = launch(w, { portforward: ['cache-ui'] });
  await ready(run);
  try {
    const err = () => run.proc.stderr.text;
    assert.match(err(), rowRe('fwd', 'UP', 'cache-ui', `127\\.0\\.0\\.1:${cachePort}`));
    // No line of the cluster, no opening of it in the log, no proxy of the agent, and nothing for the agent.
    assert.doesNotMatch(err(), /kube +[A-Z]+ +k8s-dev|not picked/);
    assert.deepEqual(openingsOf(w.auditLog, 'k8s-dev'), []);
    assert.doesNotMatch(fs.readFileSync(path.join(w.sessionDir, 'kubeconfig'), 'utf8'), /k8s-dev|cache-ui/);
    const { proxyPort } = JSON.parse(fs.readFileSync(path.join(w.env[key('CONFIG_DIR')], 'inventory.json'), 'utf8')).kubernetes[0];
    await assert.rejects(pingOf(proxyPort), { code: 'ECONNREFUSED' });
    const session = JSON.parse(fs.readFileSync(path.join(w.sessionDir, 'session.json'), 'utf8'));
    assert.deepEqual(session.targets, []);
    for (const text of [fs.readFileSync(path.join(w.sessionDir, 'AGENT.md'), 'utf8'), (await callTool('list_targets', {}, w.agentEnv)).text]) {
      assert.doesNotMatch(text, /k8s-dev|cache-ui/);
    }
    assert.equal(await pingOf(cachePort), '+PONG\r\n');
    // The proxy goes: the port is down with the reconnect of the port itself, which opens the cluster again.
    process.kill(forwardPid(w), 'SIGKILL');
    await waitFor(() => /fwd +cache-ui +DOWN +its cluster does not answer: if it stays down, run ksproxy reconnect cache-ui or ksproxy start again$/m.test(err()), 10000, 'the DOWN line');
    const again = await reconnect(w, 'cache-ui');
    assert.equal(again.code, 0, again.err);
    assert.equal(again.out, `fwd cache-ui UP on 127.0.0.1:${cachePort}\n`);
    assert.equal(await pingOf(cachePort), '+PONG\r\n');
    // ksproxy reconnect of the cluster, which is not a target of this start, is refused.
    const cluster = await reconnect(w, 'k8s-dev');
    assert.notEqual(cluster.code, 0);
  } finally {
    assert.equal(await stopWith(run), 0);
  }
  assert.deepEqual(leftovers(w), []);
});

test('session.json follows the state of a port of the owner: down when its cluster goes, up again after a reconnect of the cluster', async () => {
  const w = await world();
  const [port] = await freePorts(1);
  const file = path.join(w.env[key('CONFIG_DIR')], 'inventory.json');
  const raw = JSON.parse(fs.readFileSync(file, 'utf8'));
  raw.portforwards.kubernetes.push({ name: 'cache-ui', to: 'cache.billing.svc:6379', target: 'k8s-dev', localPort: port });
  fs.writeFileSync(file, JSON.stringify(raw));
  const forwards = () => JSON.parse(fs.readFileSync(path.join(w.sessionDir, 'session.json'), 'utf8')).forwards;
  const run = launch(w, { kube: ['k8s-dev'], portforward: ['cache-ui'] });
  await ready(run);
  try {
    assert.deepEqual(forwards(), [{ name: 'cache-ui', description: '', state: 'up' }]);
    process.kill(forwardPid(w), 'SIGKILL');
    await waitFor(() => /fwd +cache-ui +DOWN +its cluster k8s-dev is down: run ksproxy reconnect k8s-dev$/m.test(run.proc.stderr.text), 10000, 'the DOWN line');
    assert.deepEqual(forwards(), [{ name: 'cache-ui', description: '', state: 'down' }]);
    const again = await reconnect(w, 'k8s-dev');
    assert.equal(again.code, 0, again.err);
    await waitFor(() => /fwd +cache-ui +UP +its route answers again$/m.test(run.proc.stderr.text), 10000, 'the port to come back');
    assert.deepEqual(forwards(), [{ name: 'cache-ui', description: '', state: 'up' }]);
  } finally {
    assert.equal(await stopWith(run), 0);
  }
  assert.deepEqual(leftovers(w), []);
});
