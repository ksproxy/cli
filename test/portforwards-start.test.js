import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { main } from '../src/cli.js';
import { openForwardProxy } from '../src/kinds/kubernetes/forward.js';
import { reconnectCommand } from '../src/reconnect-cli.js';
import { pidGone } from '../src/session.js';
import { callTool } from '../src/tools.js';
import { startService } from './fixtures/kind-tunnelled.js';
import { respServer, simpleAnswer } from './fixtures/resp-server.js';
import {
  cleanupAll, fakeProcess, freePorts, launch, makeWorld, ready, registerRun, stopWith, waitFor,
} from './start-helpers.js';
import { openingsOf, rowRe } from './start-rows.js';
import { noChildLeft } from './tunnel-helpers.js';

// A real start of the four forms of a port forward, through the fake ssh in stream mode and the fake kubectl with its
// stand-in API: through an existing ssh target, a new ssh server, an existing kubernetes target that is not picked, and
// a new cluster (two entries of one kubeconfig, which share it). Each port answers, the screen and the log show the
// name and the description only, and the agent sees none of them.

const key = (...parts) => ['KSPROXY', ...parts].join('_');
const service = await startService();
const servers = [];
after(async () => {
  cleanupAll();
  await service.close();
  for (const server of servers) await server.close();
});

const NS = (ns) => `/api/v1/namespaces/${ns}`;
const POD = (name) => ({
  metadata: { name },
  status: { phase: 'Running', conditions: [{ type: 'Ready', status: 'True' }] },
});
const SERVICE = (app, port) => ({ spec: { selector: { app }, ports: [{ port, targetPort: port }] } });
const pods = (ns, app) => `${NS(ns)}/pods?labelSelector=${encodeURIComponent(`app=${app}`)}`;
// The stand-in API of both clusters: each service has one ready pod, whose port is the loopback service of the test.
const API = (port) => ({
  objects: {
    [`${NS('billing')}/services/billing-db`]: [200, SERVICE('billing-db', 5432)],
    [pods('billing', 'billing-db')]: [200, { items: [POD('billing-db-0')] }],
    [`${NS('reports')}/services/reports`]: [200, SERVICE('reports', 8080)],
    [pods('reports', 'reports')]: [200, { items: [POD('reports-0')] }],
    [`${NS('reports')}/services/reports-api`]: [200, SERVICE('reports-api', 8080)],
    [pods('reports', 'reports-api')]: [200, { items: [POD('reports-api-0')] }],
  },
  ports: { 5432: port, 8080: port },
});

// What may never show of the four entries: their "to", their servers, the kubeconfig of the new cluster and its tunnel.
const HIDDEN = ['192.0.2.', 'bastion1', 'bastion2', 'web1.example.com', 'reports.yaml', '.svc', 'billing-db', '127.0.0.1:6443'];

async function world({ extra = {}, forwards } = {}) {
  const w = await makeWorld({
    kubernetes: [{ name: 'k8s-dev', allow: ['get pods'] }],
    extraEnv: {
      [key('FAKE', 'SSH', 'STREAM', 'PORT')]: String(service.port), [key('HEALTH', 'MS')]: '200', NO_COLOR: '1', ...extra,
    },
  });
  w.env[key('FAKE', 'SSH', 'PID', 'LOG')] = path.join(w.base, 'pids');
  w.env.KSPROXY_FAKE_KUBECTL_API_FILE = path.join(w.base, 'api.json');
  fs.writeFileSync(w.env.KSPROXY_FAKE_KUBECTL_API_FILE, JSON.stringify(API(service.port)));
  w.reports = path.join(w.base, 'reports.yaml');
  fs.writeFileSync(w.reports, 'apiVersion: v1\n', { mode: 0o600 });
  w.ports = await freePorts(6);
  const file = path.join(w.env[key('CONFIG', 'DIR')], 'inventory.json');
  const raw = JSON.parse(fs.readFileSync(file, 'utf8'));
  const tunnel = { host: 'bastion2.example.com', localPort: w.ports[5], remote: '127.0.0.1:6443' };
  raw.portforwards = forwards?.(w, tunnel) ?? {
    ssh: [
      {
        name: 'cache-route', target: 'web1', to: '192.0.2.30:6379', localPort: w.ports[0], description: 'the cache',
      },
      {
        name: 'orders', host: 'bastion1.example.com', to: '192.0.2.20:5432', localPort: w.ports[1],
      },
    ],
    kubernetes: [
      { name: 'billing', target: 'k8s-dev', to: 'billing-db.billing.svc:5432', localPort: w.ports[2] },
      {
        name: 'reports', kubeconfig: w.reports, tunnel, to: 'reports.reports.svc:8080', localPort: w.ports[3], description: 'the reports page',
      },
      {
        name: 'reports-api', kubeconfig: w.reports, tunnel, to: 'reports-api.reports.svc:8080', localPort: w.ports[4],
      },
    ],
  };
  fs.writeFileSync(file, JSON.stringify(raw));
  w.raw = raw;
  w.file = file;
  w.agentEnv = { ...w.env };
  return w;
}

const ping = (port) => new Promise((resolve, reject) => {
  const socket = net.connect(port, '127.0.0.1');
  socket.setTimeout(5000, () => socket.destroy(new Error(`port ${port}: no answer within 5000 ms`)));
  socket.once('data', (chunk) => {
    resolve(String(chunk));
    socket.destroy();
  });
  socket.once('error', reject);
  socket.write('PING\n');
});
const leftovers = (w) => (fs.existsSync(w.socketDir)
  ? fs.readdirSync(w.socketDir).filter((n) => ['fwd-', 'kfw-', 'tun-'].some((start) => n.startsWith(start))) : []);
const auditText = (w) => fs.readFileSync(w.auditLog, 'utf8');
const reconnect = async (w, name) => {
  const proc = fakeProcess();
  const ctx = { proc, out: (text) => proc.stdout.write(`${text}\n`), err: (text) => proc.stderr.write(`${text}\n`) };
  const code = await reconnectCommand({ project: null, named: false, rest: [name] }, w.env, ctx);
  return { code, out: proc.stdout.text, err: proc.stderr.text };
};
const viaMain = (w, argv) => {
  const proc = fakeProcess({ stdin: { isTTY: true } });
  const run = { proc, done: main(argv, w.env, { process: proc }) };
  registerRun(run);
  return run;
};

test('ksproxy start --portforward with one entry of each of the four forms: each port answers; the rows and the log show name and description only; the agent sees none', async () => {
  const w = await world();
  const names = ['cache-route', 'orders', 'billing', 'reports', 'reports-api'];
  const run = viaMain(w, ['start', '--portforward', names.join(',')]);
  await ready(run);
  try {
    const err = run.proc.stderr.text;
    assert.doesNotMatch(err, /SKIPPED|not picked/, err);
    assert.match(err, rowRe('fwd', 'UP', 'cache-route', `the cache +127\\.0\\.0\\.1:${w.ports[0]}`));
    assert.match(err, rowRe('fwd', 'UP', 'orders', `127\\.0\\.0\\.1:${w.ports[1]}`));
    assert.match(err, rowRe('fwd', 'UP', 'billing', `127\\.0\\.0\\.1:${w.ports[2]}`));
    assert.match(err, rowRe('fwd', 'UP', 'reports', `the reports page +127\\.0\\.0\\.1:${w.ports[3]}`));
    assert.match(err, rowRe('fwd', 'UP', 'reports-api', `127\\.0\\.0\\.1:${w.ports[4]}`));
    // No row of a target: neither the ssh target nor the cluster that the port forwards go through was picked.
    assert.doesNotMatch(err, /^(ssh|kube) /m);
    for (const port of w.ports.slice(0, 5)) assert.equal(await ping(port), 'PONG\n', `port ${port}`);

    // The two entries of one kubeconfig share one cluster: one proxy of the forwards, one tunnel.
    assert.deepEqual(leftovers(w).sort(), ['fwd-k8s-dev.pid', 'fwd-reports.pid', 'kfw-k8s-dev', 'kfw-reports', 'tun-reports']);

    // Nothing of where they lead on the screen or in the log; no OPENING of a target, the agent proxy is not open.
    for (const part of HIDDEN) {
      assert.ok(!err.includes(part), `${part} on the screen`);
      assert.ok(!auditText(w).includes(part), `${part} in the log`);
    }
    assert.deepEqual(openingsOf(w.auditLog, 'k8s-dev'), []);
    assert.deepEqual(openingsOf(w.auditLog, 'web1'), []);
    await assert.rejects(ping(w.kube[0].proxyPort), { code: 'ECONNREFUSED' });

    // The agent: no target, no line of AGENT.md, no entry of list_targets, no kubeconfig of its own.
    const session = JSON.parse(fs.readFileSync(path.join(w.sessionDir, 'session.json'), 'utf8'));
    assert.deepEqual(session.targets, []);
    assert.deepEqual(session.forwards.map((f) => f.name), names);
    assert.deepEqual([...session.forwardPorts].sort(), [...w.ports].sort());
    const texts = [
      fs.readFileSync(path.join(w.sessionDir, 'kubeconfig'), 'utf8'),
      fs.readFileSync(path.join(w.sessionDir, 'AGENT.md'), 'utf8'),
      (await callTool('list_targets', {}, w.agentEnv)).text,
      JSON.stringify(session),
    ];
    for (const text of texts.slice(0, 3)) {
      for (const name of [...names, 'k8s-dev', 'web1']) assert.ok(!text.includes(name), `${name} in ${text}`);
    }
    for (const text of texts) {
      for (const part of HIDDEN) assert.ok(!text.includes(part), `${part} in ${text}`);
    }
  } finally {
    assert.equal(await stopWith(run), 0);
  }
  assert.deepEqual(leftovers(w), []);
  await noChildLeft(w.env[key('FAKE', 'SSH', 'PID', 'LOG')]);
});

test('a new cluster: what a killed run left of it is closed by the next start; it goes and comes back with the reconnect of its port', async () => {
  const w = await world();
  const sshLog = path.join(w.base, 'ssh.log');
  w.env[key('FAKE', 'SSH', 'LOG')] = sshLog;
  // The -M of the tunnel of the new cluster, each as whether it may ask a question.
  const tunnelOpens = () => fs.readFileSync(sshLog, 'utf8').trim().split('\n').map((line) => JSON.parse(line))
    .filter((argv) => argv.includes('-M') && argv.includes('bastion2.example.com')).map((argv) => argv.includes('BatchMode=yes'));
  // A killed run left the proxy of the forwards of the new cluster.
  const left = await openForwardProxy({ name: 'reports', kubeconfig: w.reports }, [{ namespace: 'reports', service: 'reports' }], { sessionDir: w.base }, w.env);
  assert.equal(left.ok, true);
  const run = launch(w, { portforward: ['reports'] });
  await ready(run);
  try {
    assert.match(run.proc.stdout.text + run.proc.stderr.text, /closed 1 proxy process\(es\) left by an earlier run/);
    assert.equal(pidGone(left.handle.child.pid, process.kill), true);
    assert.equal(await ping(w.ports[3]), 'PONG\n');
    const pid = JSON.parse(fs.readFileSync(path.join(w.socketDir, 'fwd-reports.pid'), 'utf8')).pid;
    process.kill(pid, 'SIGKILL');
    const down = /fwd +reports +DOWN +its cluster does not answer: if it stays down, run ksproxy reconnect reports or ksproxy start again$/m;
    await waitFor(() => down.test(run.proc.stderr.text), 10000, 'the DOWN line');
    const forwards = () => JSON.parse(fs.readFileSync(path.join(w.sessionDir, 'session.json'), 'utf8')).forwards;
    assert.deepEqual(forwards(), [{ name: 'reports', description: 'the reports page', state: 'down' }]);
    assert.deepEqual(tunnelOpens(), [false], 'the first open may ask, as start shows its line first');
    const again = await reconnect(w, 'reports');
    assert.equal(again.code, 0, again.err);
    assert.equal(again.out, `fwd reports UP on 127.0.0.1:${w.ports[3]}\n`);
    assert.deepEqual(tunnelOpens(), [false, true], 'at a reconnect the ssh of its tunnel cannot ask');
    assert.equal(await ping(w.ports[3]), 'PONG\n');
    assert.deepEqual(forwards(), [{ name: 'reports', description: 'the reports page', state: 'up' }]);
    for (const part of HIDDEN) assert.ok(!run.proc.stderr.text.includes(part), part);
  } finally {
    assert.equal(await stopWith(run), 0);
  }
  assert.deepEqual(leftovers(w), []);
});

test('a redis target through a new cluster opens it for the port forwards only; the cluster goes and comes back with a reconnect of the target', async () => {
  const redis = await respServer(simpleAnswer);
  servers.push(redis);
  const PASSWORD_VAR = 'PFS_REDIS_PASSWORD';
  const PASSWORD = 'pw-N3W-CLU5TER-unmistakable';
  const w = await world({
    extra: { [PASSWORD_VAR]: PASSWORD },
    forwards: (one) => ({ kubernetes: [{ name: 'cache-new', kubeconfig: one.reports, to: 'cache.billing.svc:6379' }] }),
  });
  const api = API(service.port);
  api.objects[`${NS('billing')}/services/cache`] = [200, SERVICE('cache', 6379)];
  api.objects[pods('billing', 'cache')] = [200, { items: [POD('cache-0')] }];
  api.ports[6379] = redis.port;
  fs.writeFileSync(w.env.KSPROXY_FAKE_KUBECTL_API_FILE, JSON.stringify(api));
  w.raw.redis = [{
    name: 'cache', portforward: 'cache-new', passwordEnv: PASSWORD_VAR, allow: ['GET *', 'PING'],
  }];
  fs.writeFileSync(w.file, JSON.stringify(w.raw));
  w.agentEnv = { ...w.env };
  delete w.agentEnv[PASSWORD_VAR];
  const run = launch(w, { redis: ['cache'] });
  await ready(run);
  try {
    const err = () => run.proc.stderr.text;
    assert.match(err(), rowRe('rds', 'UP', 'cache', '2 rules'));
    assert.doesNotMatch(err(), /SKIPPED|kube +|move the service/);
    assert.deepEqual(openingsOf(w.auditLog, 'cache').map((text) => text.split(', ').at(-1)), ['through portforward cache-new']);
    const answer = await callTool('redis_command', { target: 'cache', command: 'get k1' }, w.agentEnv);
    assert.deepEqual(answer, { text: 'exit code: 0\n--- stdout ---\n"value-of-k1"', isError: false });
    const texts = [
      fs.readFileSync(path.join(w.sessionDir, 'session.json'), 'utf8'), fs.readFileSync(path.join(w.sessionDir, 'AGENT.md'), 'utf8'),
      (await callTool('list_targets', {}, w.agentEnv)).text, answer.text, err(),
    ];
    for (const text of texts) {
      for (const part of ['cache-new', 'reports.yaml', 'kfw-', PASSWORD]) assert.ok(!text.includes(part), `${part} in ${text}`);
    }

    // The cluster goes: the target is down with the reconnect of the target, which opens the cluster again.
    const pid = JSON.parse(fs.readFileSync(path.join(w.socketDir, 'fwd-cache-new.pid'), 'utf8')).pid;
    process.kill(pid, 'SIGKILL');
    const down = /rds +cache +DOWN +its cluster does not answer: if it stays down, run ksproxy reconnect cache or ksproxy start again$/m;
    await waitFor(() => down.test(err()), 10000, 'the DOWN line');
    const again = await reconnect(w, 'cache');
    assert.equal(again.code, 0, again.err);
    assert.match(again.out, /^rds cache UP/);
    const back = await callTool('redis_command', { target: 'cache', command: 'get k2' }, w.agentEnv);
    assert.equal(back.isError, false, back.text);
  } finally {
    assert.equal(await stopWith(run), 0);
  }
  assert.deepEqual(leftovers(w), []);
});

test('a port of a port forward that another project holds, and the tunnel port of a new cluster that another file names, are SKIPPED with the reason', async () => {
  const w = await world();
  const projects = path.join(w.env[key('CONFIG', 'DIR')], 'projects');
  fs.mkdirSync(projects, { recursive: true });
  // Another file names the tunnel port of the new cluster, and the localPort of orders.
  fs.writeFileSync(path.join(projects, 'ops.json'), JSON.stringify({
    portforwards: { kubernetes: [{ tunnel: { localPort: w.ports[5] } }], ssh: [{ localPort: w.ports[1] }] },
  }));
  const run = launch(w, { portforward: ['orders', 'reports', 'cache-route'] });
  await ready(run);
  try {
    const err = run.proc.stderr.text;
    assert.match(err, rowRe('fwd', 'SKIPPED', 'orders', `port ${w.ports[1]} is also used by project ops; give each project its own port`));
    assert.match(err, rowRe('fwd', 'SKIPPED', 'reports', `the reports page +the forwards of reports: port ${w.ports[5]} is also used by project ops; give each project its own port`));
    assert.match(err, rowRe('fwd', 'UP', 'cache-route', '.*'));
    assert.deepEqual(leftovers(w).filter((n) => n.includes('reports')), []);
  } finally {
    assert.equal(await stopWith(run), 0);
  }
});

test('Ctrl-C while doctor opens a new cluster of a port forward: it gets no line, nothing more is checked, and nothing is left', async () => {
  const w = await world({
    forwards: (one, tunnel) => ({
      kubernetes: [{
        name: 'reports', kubeconfig: one.reports, tunnel, to: 'reports.reports.svc:8080', localPort: one.ports[3],
      }],
    }),
  });
  // A project with port forwards only: the -M of the tunnel of the new cluster is the only ssh that doctor starts.
  fs.writeFileSync(w.file, JSON.stringify({ portforwards: w.raw.portforwards }));
  const wait = path.join(w.base, 'master-wait');
  fs.writeFileSync(wait, '');
  w.env[key('FAKE', 'SSH', 'MASTER', 'WAIT')] = wait;
  const pids = w.env[key('FAKE', 'SSH', 'PID', 'LOG')];
  const proc = fakeProcess();
  const done = main(['doctor'], w.env, { process: proc });
  await waitFor(() => fs.existsSync(pids) && fs.readFileSync(pids, 'utf8').trim() !== '', 20000, 'the ssh of the tunnel to wait');
  proc.emit('SIGINT');
  fs.rmSync(wait);
  assert.equal(await done, 1);
  const out = proc.stdout.text;
  assert.doesNotMatch(out, / fwd +reports /);
  assert.match(out, /doctor +FAIL +stopped: Ctrl-C$/m);
  assert.ok(out.endsWith('\n0 of 0 targets OK; 0 of 1 port forwards OK\n'), out);
  for (const part of HIDDEN) assert.ok(!out.includes(part), part);
  await noChildLeft(pids);
});

test('a reconnect of a port reads the ports of the other projects again: one that another file names since the start is SKIPPED', async () => {
  const w = await world();
  const run = launch(w, { portforward: ['orders'] });
  await ready(run);
  try {
    assert.match(run.proc.stderr.text, rowRe('fwd', 'UP', 'orders', '.*'));
    const projects = path.join(w.env[key('CONFIG', 'DIR')], 'projects');
    fs.mkdirSync(projects, { recursive: true });
    fs.writeFileSync(path.join(projects, 'ops.json'), JSON.stringify({ portforwards: { ssh: [{ localPort: w.ports[1] }] } }));
    const again = await reconnect(w, 'orders');
    assert.equal(again.code, 1, again.out);
    assert.equal(again.out, `fwd orders SKIPPED port ${w.ports[1]} is also used by project ops; give each project its own port\n`);
  } finally {
    assert.equal(await stopWith(run), 0);
  }
});

test('a reconnect of a port through a new cluster: one that answers keeps its tunnel; one whose proxy is gone reads the ports again, and a tunnel port that another file names since the start is SKIPPED', async () => {
  const w = await world();
  const run = launch(w, { portforward: ['reports'] });
  await ready(run);
  try {
    assert.match(run.proc.stderr.text, rowRe('fwd', 'UP', 'reports', '.*'));
    const projects = path.join(w.env[key('CONFIG', 'DIR')], 'projects');
    fs.mkdirSync(projects, { recursive: true });
    fs.writeFileSync(path.join(projects, 'ops.json'), JSON.stringify({ kubernetes: [{ tunnel: { localPort: w.ports[5] } }] }));
    const kept = await reconnect(w, 'reports');
    assert.equal(kept.code, 0, kept.out);
    assert.equal(kept.out, `fwd reports UP on 127.0.0.1:${w.ports[3]}\n`);
    const { pid } = JSON.parse(fs.readFileSync(path.join(w.socketDir, 'fwd-reports.pid'), 'utf8'));
    process.kill(pid, 'SIGKILL');
    await waitFor(() => / fwd +reports +DOWN /.test(run.proc.stderr.text), 10000, 'the DOWN line of reports');
    const again = await reconnect(w, 'reports');
    assert.equal(again.code, 1, again.out);
    assert.equal(again.out, `fwd reports SKIPPED the forwards of reports: port ${w.ports[5]} is also used by project ops; give each project its own port\n`);
  } finally {
    assert.equal(await stopWith(run), 0);
  }
});

test('ksproxy doctor tests each new server and cluster of the port forwards, without a host or a path; list names them with their description', async () => {
  const w = await world();
  const proc = fakeProcess();
  const code = await main(['doctor'], w.env, { process: proc });
  const out = proc.stdout.text;
  assert.equal(code, 0, out);
  assert.match(out, / fwd +orders +OK +connected$/m);
  assert.match(out, / fwd +reports +OK +server v1\.31\.2$/m);
  assert.match(out, / fwd +reports-api +OK +server v1\.31\.2$/m);
  assert.ok(out.endsWith('\n2 of 2 targets OK; 3 of 3 port forwards OK\n'), out);
  // One that goes through a target is tested with that target.
  assert.doesNotMatch(out, /fwd +(cache-route|billing) /);
  for (const part of HIDDEN) assert.ok(!out.includes(part), part);
  // A new cluster that does not answer: FAIL with the reason, never the kubeconfig.
  fs.rmSync(w.reports);
  const failed = fakeProcess();
  assert.equal(await main(['doctor'], w.env, { process: failed }), 1);
  assert.match(failed.stdout.text, / fwd +reports +FAIL +the forwards of reports: its kubeconfig file is not found$/m);
  assert.ok(failed.stdout.text.endsWith('\n2 of 2 targets OK; 1 of 3 port forwards OK\n'), failed.stdout.text);
  for (const part of HIDDEN) assert.ok(!failed.stdout.text.includes(part), part);
  // A kind flag tests the targets only.
  const flagged = fakeProcess();
  await main(['doctor', '--ssh', 'web1'], w.env, { process: flagged });
  assert.doesNotMatch(flagged.stdout.text, / fwd /);
  assert.ok(flagged.stdout.text.endsWith('\n1 of 1 targets OK\n'), flagged.stdout.text);

  const listed = fakeProcess();
  assert.equal(await main(['list'], w.env, { process: listed }), 0);
  assert.match(listed.stdout.text, /^ {2}portforwards\n {4}cache-route - the cache\n {4}orders\n {4}billing\n {4}reports - the reports page\n {4}reports-api$/m);
  for (const part of HIDDEN) assert.ok(!listed.stdout.text.includes(part), part);
  await noChildLeft(w.env[key('FAKE', 'SSH', 'PID', 'LOG')]);
});
