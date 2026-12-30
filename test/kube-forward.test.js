import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  FORWARD_CLOSE_MS, FORWARD_REJECT_METHODS, closeForwardProxy, forwardAcceptPaths, forwardHealth, forwardProxyArgs,
  VERSION_PATH, openForwardProxy, probePath,
} from '../src/kinds/kubernetes/forward.js';
import { reapStaleProxies } from '../src/kinds/kubernetes/cluster.js';
import { REASONS, findPod } from '../src/kinds/engines/pod-stream.js';
import { pidGone } from '../src/server/session.js';
import { stillRuns, waitFor } from './start-helpers.js';

// The programs that the proxies of these tests started, for a test that fails before they end.
const programs = new Set();
after(() => {
  for (const pid of programs) {
    try {
      process.kill(pid, 'SIGKILL');
    } catch {
      // gone already
    }
  }
});

const kubectl = fileURLToPath(new URL('./fixtures/fake-kubectl.js', import.meta.url));
const svc = { namespace: 'billing', service: 'db1', port: 5432 };
const pod = {
  namespace: 'billing', service: 'db1', pod: 'db1-0', port: 5432,
};
const other = { namespace: 'web', service: 'web1', port: 80 };

function world(api = {}, extra = {}) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'ks-kfw-'));
  const sessionDir = path.join(dir, 'session');
  fs.mkdirSync(sessionDir);
  const env = {
    ...process.env,
    KSPROXY_STATE_DIR: path.join(dir, 'st'),
    KSPROXY_KUBECTL: kubectl,
    KSPROXY_FAKE_KUBECTL_API: JSON.stringify(api),
    KSPROXY_FAKE_KUBECTL_ENV_LOG: path.join(dir, 'env.log'),
    KUBERC: '/somewhere/kuberc',
    ...extra,
  };
  const cluster = { name: 'k8s-dev', kubeconfig: path.join(dir, 'kube.yaml') };
  fs.writeFileSync(cluster.kubeconfig, 'made-up kubeconfig\n', { mode: 0o600 });
  const logged = () => fs.readFileSync(env.KSPROXY_FAKE_KUBECTL_ENV_LOG, 'utf8').trim().split('\n').map((l) => JSON.parse(l));
  return {
    dir, sessionDir, env, cluster, logged,
  };
}

const service = {
  spec: { selector: { app: 'db1' }, ports: [{ port: 5432, targetPort: 5432 }] },
};

test('forwardAcceptPaths opens only what the streams of the places need, each path once', () => {
  assert.equal(forwardAcceptPaths([svc]), [
    '^/api/v1/namespaces/billing/services/db1$',
    '^/api/v1/namespaces/billing/pods$',
    '^/api/v1/namespaces/billing/pods/[a-z0-9]([-a-z0-9.]*[a-z0-9])?/portforward$',
  ].join(','));
  assert.equal(forwardAcceptPaths([pod]), [
    '^/api/v1/namespaces/billing/pods/db1-0$',
    '^/api/v1/namespaces/billing/pods/db1-0/portforward$',
  ].join(','));
  assert.equal(forwardAcceptPaths([svc, { ...svc, port: 6543 }, other]).split(',').length, 6);
  assert.equal(probePath(svc), '/api/v1/namespaces/billing/services/db1');
  assert.equal(probePath(pod), '/api/v1/namespaces/billing/pods/db1-0');
  assert.deepEqual(forwardProxyArgs('/k.yaml', '/s/kfw-x', [pod]), [
    '--kubeconfig', '/k.yaml', 'proxy', '--unix-socket=/s/kfw-x', `--accept-paths=${forwardAcceptPaths([pod])}`,
    `--reject-methods=${FORWARD_REJECT_METHODS}`,
  ]);
  assert.equal(FORWARD_CLOSE_MS, 5000);
});

test('openForwardProxy starts kubectl proxy on a socket file, in a group of its own, with no kuberc; close ends it all', async () => {
  const w = world({ objects: { '/api/v1/namespaces/billing/services/db1': [200, service] } });
  const opened = await openForwardProxy(w.cluster, [svc, other], { sessionDir: w.sessionDir }, w.env);
  try {
    assert.equal(opened.ok, true);
    assert.equal(opened.problem, null);
    const { child, socket, pidFile } = opened.handle;
    assert.equal(socket, path.join(w.env.KSPROXY_STATE_DIR, 's', 'kfw-k8s-dev'));
    assert.equal(pidFile, path.join(w.env.KSPROXY_STATE_DIR, 's', 'fwd-k8s-dev.pid'));
    const record = JSON.parse(fs.readFileSync(pidFile, 'utf8'));
    assert.equal(record.pid, child.pid);
    // A later run that finds the proxy signals its group, as for a proxy in a group.
    assert.equal(record.group, true);
    assert.equal(fs.statSync(path.dirname(socket)).mode & 0o777, 0o700);
    const [{ argv, env }] = w.logged();
    assert.deepEqual(argv, forwardProxyArgs(w.cluster.kubeconfig, socket, [svc, other]));
    assert.equal(env.KUBERC, 'off');
    assert.equal(env.KUBECTL_KUBERC, 'false');
    // Its own process group.
    assert.equal(process.kill(-child.pid, 0), true);
    // What the places need works; anything else is refused by the proxy.
    await assert.rejects(findPod(socket, svc), { message: REASONS.notFound });
    assert.equal(await forwardHealth(opened.handle, svc), null);
    assert.equal(await forwardHealth(opened.handle, other), null);
    assert.equal(await forwardHealth(opened.handle, { namespace: 'kube-system', service: 'x' }), REASONS.forbidden);
    assert.ok(fs.existsSync(path.join(w.sessionDir, 'fwd-k8s-dev.log')));
  } finally {
    await closeForwardProxy(opened.handle);
  }
  assert.equal(pidGone(opened.handle.child.pid, process.kill), true);
  assert.equal(fs.existsSync(opened.handle.socket), false);
  assert.equal(fs.existsSync(opened.handle.pidFile), false);
  assert.equal(await forwardHealth(opened.handle, svc), REASONS.proxyGone);
  // A second close does nothing.
  await closeForwardProxy(opened.handle);
  await closeForwardProxy(undefined);
});

test('openForwardProxy with version: GET /version passes too and is the first answer; an answer that is no version, or a missing kubeconfig, is said without a path', async () => {
  const w = world({ objects: { '/api/v1/namespaces/billing/services/db1': [200, service] } });
  const opened = await openForwardProxy(w.cluster, [svc], { sessionDir: w.sessionDir, version: true }, w.env);
  try {
    assert.equal(opened.ok, true);
    assert.equal(opened.problem, null);
    assert.equal(opened.version, 'v1.31.2');
    assert.deepEqual(w.logged()[0].argv, forwardProxyArgs(w.cluster.kubeconfig, opened.handle.socket, [svc], true));
    assert.ok(forwardAcceptPaths([svc], true).startsWith(`^${VERSION_PATH}$,`));
  } finally {
    await closeForwardProxy(opened.handle);
  }
  // Without version the path is refused by the proxy, and no version is given.
  const plain = await openForwardProxy(w.cluster, [svc], { sessionDir: w.sessionDir }, w.env);
  try {
    assert.equal(plain.version, null);
    assert.equal(forwardAcceptPaths([svc]).includes(VERSION_PATH), false);
  } finally {
    await closeForwardProxy(plain.handle);
  }
  // An answer that has no version, with a control character cut from one that has.
  for (const [body, problem, version] of [[null, REASONS.answer, null], [{ major: '1' }, REASONS.answer, null], [{ gitVersion: '' }, REASONS.answer, null], [{ gitVersion: 'v1\u001b\u0007.31' }, null, 'v1 .31']]) {
    const odd = world({ objects: { '/version': [200, body], '/api/v1/namespaces/billing/services/db1': [200, service] } });
    const r = await openForwardProxy(odd.cluster, [svc], { sessionDir: odd.sessionDir, version: true }, odd.env);
    try {
      assert.equal(r.ok, true);
      assert.equal(r.problem, problem);
      assert.equal(r.version, version);
    } finally {
      await closeForwardProxy(r.handle);
    }
  }
  // A version that the login may not read is the reason of the login.
  const denied = world({ objects: { '/version': [401, { kind: 'Status' }] } });
  const refused = await openForwardProxy(denied.cluster, [svc], { sessionDir: denied.sessionDir, version: true }, denied.env);
  try {
    assert.equal(refused.problem, REASONS.login);
  } finally {
    await closeForwardProxy(refused.handle);
  }
  fs.rmSync(w.cluster.kubeconfig);
  assert.deepEqual(await openForwardProxy(w.cluster, [svc], { sessionDir: w.sessionDir, version: true }, w.env), { ok: false, error: 'its kubeconfig file is not found' });
});

test('openForwardProxy replaces a socket file left by an earlier run, and gives the reason of a bad first answer', async () => {
  const w = world({ objects: { '/api/v1/namespaces/billing/pods/db1-0': [401, { kind: 'Status' }] } });
  const socket = path.join(w.env.KSPROXY_STATE_DIR, 's', 'kfw-k8s-dev');
  fs.mkdirSync(path.dirname(socket), { recursive: true, mode: 0o700 });
  fs.writeFileSync(socket, 'left');
  const opened = await openForwardProxy(w.cluster, [pod], { sessionDir: w.sessionDir }, w.env);
  try {
    assert.equal(opened.ok, true);
    assert.equal(opened.problem, REASONS.login);
    assert.equal(await forwardHealth(opened.handle, pod), REASONS.login);
  } finally {
    await closeForwardProxy(opened.handle);
  }
});

test('openForwardProxy fails, and leaves nothing, when kubectl exits, is missing, or does not listen in time', async () => {
  const exits = world({}, { KSPROXY_FAKE_KUBECTL_EXIT: '1' });
  assert.deepEqual(await openForwardProxy(exits.cluster, [svc], { sessionDir: exits.sessionDir }, exits.env), {
    ok: false, error: 'the kubectl proxy of the forwards did not start; see "fwd-k8s-dev.log"',
  });
  assert.deepEqual(fs.readdirSync(path.join(exits.env.KSPROXY_STATE_DIR, 's')), []);
  const missing = world({}, { KSPROXY_KUBECTL: path.join(os.tmpdir(), 'no-such-kubectl') });
  assert.equal((await openForwardProxy(missing.cluster, [svc], { sessionDir: missing.sessionDir }, missing.env)).ok, false);
  assert.deepEqual(fs.readdirSync(path.join(missing.env.KSPROXY_STATE_DIR, 's')), []);
  const slow = world({}, { KSPROXY_FAKE_KUBECTL_SLOW: '3000' });
  const started = Date.now();
  const late = await openForwardProxy(slow.cluster, [svc], { sessionDir: slow.sessionDir, startMs: 300 }, slow.env);
  assert.equal(late.ok, false);
  assert.ok(Date.now() - started < 5000);
  assert.deepEqual(fs.readdirSync(path.join(slow.env.KSPROXY_STATE_DIR, 's')), []);
});

test('openForwardProxy: a stop while the proxy starts ends the start at once and leaves nothing; one before it starts nothing', { timeout: 20000 }, async () => {
  const w = world({}, { KSPROXY_FAKE_KUBECTL_SLOW: '60000' });
  const stop = new AbortController();
  const pidFile = path.join(w.env.KSPROXY_STATE_DIR, 's', 'fwd-k8s-dev.pid');
  const opening = openForwardProxy(w.cluster, [svc], { sessionDir: w.sessionDir, startMs: 60000, signal: stop.signal }, w.env);
  const deadline = Date.now() + 10000;
  while (!fs.existsSync(pidFile) && Date.now() < deadline) await new Promise((resolve) => { setTimeout(resolve, 10); });
  const { pid } = JSON.parse(fs.readFileSync(pidFile, 'utf8'));
  stop.abort();
  const opened = await opening;
  assert.equal(opened.ok, false);
  assert.equal(pidGone(pid, process.kill), true);
  assert.deepEqual(fs.readdirSync(path.join(w.env.KSPROXY_STATE_DIR, 's')), []);

  const early = world();
  const stopped = await openForwardProxy(early.cluster, [svc], { sessionDir: early.sessionDir, signal: AbortSignal.abort() }, early.env);
  assert.equal(stopped.ok, false);
  assert.equal(fs.existsSync(early.env.KSPROXY_FAKE_KUBECTL_ENV_LOG), false, 'kubectl never ran');
});

test('openForwardProxy writes the pid file of the proxy before it asks ps for its start time', async (t) => {
  const w = world({ objects: { '/api/v1/namespaces/billing/services/db1': [200, service] } });
  const pidFile = path.join(w.env.KSPROXY_STATE_DIR, 's', 'fwd-k8s-dev.pid');
  // A ps that says whether the pid file was there when it was asked, and fails, as a ps that is missing would.
  const bin = path.join(w.dir, 'bin');
  const seen = path.join(w.dir, 'seen');
  fs.mkdirSync(bin);
  fs.writeFileSync(path.join(bin, 'ps'), `#!/bin/sh\nif [ -e '${pidFile}' ]; then echo yes >> '${seen}'; else echo no >> '${seen}'; fi\nexit 1\n`, { mode: 0o755 });
  const { PATH } = process.env;
  t.after(() => { process.env.PATH = PATH; });
  process.env.PATH = bin;
  const before = Date.now();
  const opened = await openForwardProxy(w.cluster, [svc], { sessionDir: w.sessionDir }, w.env);
  process.env.PATH = PATH;
  try {
    assert.equal(opened.ok, true);
    assert.equal(fs.readFileSync(seen, 'utf8'), 'yes\n');
    // Without an answer of ps, the time of the spawn stays as its start time, so that a later run can stop it.
    const record = JSON.parse(fs.readFileSync(pidFile, 'utf8'));
    assert.equal(record.pid, opened.handle.child.pid);
    assert.ok(record.startedAt >= before && record.startedAt <= Date.now());
  } finally {
    await closeForwardProxy(opened.handle);
  }
});

test('with ownTunnel (doctor, whose folder goes) a proxy that did not start is told by the last lines of its log, with nothing to hide', async () => {
  const said = [
    'I1216 starting',
    'E1216 proxy.go:42] error: Get "https://api.k8s.example.com:6443/api?timeout=32s": dial tcp 192.0.2.10:6443: connect: refused',
    'E1216 dial tcp [2001:db8::10]:6443 and k8s-api.internal.example.com: no route',
    '\u001b[31mtoken=s3cr3t-value Authorization: Bearer abc.def\u202e\u0085 eyJhbGciOiJSUzI1NiIsImtpZCI6IkFCQyJ9 end\u0007',
    '',
  ].join('\n');
  const w = world({}, { KSPROXY_FAKE_KUBECTL_EXIT: '1', KSPROXY_FAKE_KUBECTL_SAY: said });
  const opened = await openForwardProxy(w.cluster, [svc], { sessionDir: w.sessionDir, ownTunnel: true }, w.env);
  assert.deepEqual(opened, {
    ok: false,
    error: 'the kubectl proxy of the forwards did not start: '
      + '<hidden> error: Get <hidden> dial tcp <hidden> connect: refused'
      + ' | <hidden> dial tcp <hidden> and <hidden> no route'
      + ' | <hidden> end?',
  });
  for (const part of ['example.com', '192.0.2', '2001:db8', 's3cr3t', 'abc.def', 'eyJ', '\u001b', '\u202e']) {
    assert.equal(opened.error.includes(part), false, part);
  }
  // Only plain words are said: a host without a dot, a name, a secret in another form and a long word are hidden too,
  // and so is the word after a word that leads to a name or to a secret.
  const names = [
    'E1216 dial tcp: lookup kube-api: no such host',
    'server: kube-api-server-01:6443, certificate is valid for kubemaster, kubemasterlocal, not prodapi',
    'user=ops-admin context "prod-us-east-1" password hunter "token":"abc123def456ghi789" secret_value=hunter2 lookup apiserver',
    'kubectl said Abcdefghijklmnopqrstuvwxyz ok',
  ].join('\n');
  const named = world({}, { KSPROXY_FAKE_KUBECTL_EXIT: '1', KSPROXY_FAKE_KUBECTL_SAY: names });
  const hidden = await openForwardProxy(named.cluster, [svc], { sessionDir: named.sessionDir, ownTunnel: true }, named.env);
  assert.deepEqual(hidden, {
    ok: false,
    error: 'the kubectl proxy of the forwards did not start: '
      + 'server: <hidden> is valid for <hidden>'
      + ' | <hidden> context <hidden> password <hidden>'
      + ' | kubectl said <hidden> ok',
  });
  for (const part of ['kube-api', 'kubemaster', 'prodapi', 'ops-admin', 'prod-us', 'hunter', 'abc123', 'apiserver', 'Abcdefghij']) {
    assert.equal(hidden.error.includes(part), false, part);
  }
  // A word of NAMED or SECRET counts with punctuation around it or as a part of a word, and a word of punctuation alone
  // between it and the name keeps it.
  const shapes = [
    'error: context was not found for specified context: prodctx',
    'server: kubemaster host = kubehost user: alice password = hunter apikey: hunter client-secret hunter',
    'but wanted to match kubemaster via proxyhost at gatewayhost; Get apihost',
  ].join('\n');
  const shaped = world({}, { KSPROXY_FAKE_KUBECTL_EXIT: '1', KSPROXY_FAKE_KUBECTL_SAY: shapes });
  const shown = await openForwardProxy(shaped.cluster, [svc], { sessionDir: shaped.sessionDir, ownTunnel: true }, shaped.env);
  assert.deepEqual(shown, {
    ok: false,
    error: 'the kubectl proxy of the forwards did not start: '
      + 'error: context <hidden> not <hidden> for <hidden> context: <hidden>'
      + ' | server: <hidden> host <hidden> user: <hidden> password <hidden> apikey: <hidden>'
      + ' | but wanted to match <hidden> via <hidden> at <hidden> Get <hidden>',
  });
  for (const part of ['prodctx', 'kubemaster', 'kubehost', 'alice', 'hunter', 'proxyhost', 'gatewayhost', 'apihost']) {
    assert.equal(shown.error.includes(part), false, part);
  }
  // A long line is cut, and only the last lines are said.
  const long = world({}, { KSPROXY_FAKE_KUBECTL_EXIT: '1', KSPROXY_FAKE_KUBECTL_SAY: `${'x '.repeat(3000)}\na\nb\nc\n${'y '.repeat(150)}\n` });
  const cut = await openForwardProxy(long.cluster, [svc], { sessionDir: long.sessionDir, ownTunnel: true }, long.env);
  assert.equal(cut.error, `the kubectl proxy of the forwards did not start: b | c | ${'y '.repeat(100).trim()}`);
  const quiet = world({}, { KSPROXY_FAKE_KUBECTL_EXIT: '1' });
  assert.deepEqual(await openForwardProxy(quiet.cluster, [svc], { sessionDir: quiet.sessionDir, ownTunnel: true }, quiet.env), {
    ok: false, error: 'the kubectl proxy of the forwards did not start, and printed nothing',
  });
});

test('closeForwardProxy kills a proxy that ignores SIGTERM within its limit', async () => {
  const w = world({}, { KSPROXY_FAKE_KUBECTL_IGNORE_TERM: '1' });
  const opened = await openForwardProxy(w.cluster, [svc], { sessionDir: w.sessionDir }, w.env);
  assert.equal(opened.ok, true);
  const started = Date.now();
  await closeForwardProxy(opened.handle, { closeMs: 1500 });
  assert.ok(Date.now() - started < 3000);
  assert.equal(opened.handle.child.signalCode, 'SIGKILL');
  assert.equal(fs.existsSync(opened.handle.socket), false);
});

test('closeForwardProxy signals the proxy alone when its group is gone', async () => {
  const signals = [];
  const child = {
    pid: 2 ** 22 + 12345,
    exitCode: null,
    signalCode: null,
    kill(signal) {
      signals.push(signal);
      this.signalCode = signal;
    },
    once() {},
  };
  await closeForwardProxy({ child, socket: null, pidFile: null }, { closeMs: 1100 });
  assert.deepEqual(signals, ['SIGTERM']);
});

test('reapStaleProxies stops a proxy of the forwards that a killed run left, by its pid file', async () => {
  const w = world();
  const opened = await openForwardProxy(w.cluster, [svc], { sessionDir: w.sessionDir }, w.env);
  assert.equal(opened.ok, true);
  const exited = new Promise((resolve) => { opened.handle.child.once('exit', resolve); });
  assert.equal(await reapStaleProxies(path.join(w.env.KSPROXY_STATE_DIR, 's')), 1);
  await exited;
  assert.equal(fs.existsSync(opened.handle.pidFile), false);
  await closeForwardProxy(opened.handle);
});

// The pid of the program that the proxy of a world started, as a login of a kubeconfig starts one, once it wrote it.
async function programOf(w) {
  const file = w.env.KSPROXY_FAKE_KUBECTL_BROWSER;
  await waitFor(() => fs.existsSync(file) && fs.readFileSync(file, 'utf8').endsWith('\n'), 10000, 'the program of the proxy');
  const pid = Number(fs.readFileSync(file, 'utf8'));
  programs.add(pid);
  return pid;
}

test('a proxy of the forwards that a killed run left and that stays up after SIGTERM gets the SIGKILL with its whole group', async () => {
  const w = world({}, { KSPROXY_FAKE_KUBECTL_IGNORE_TERM: '1' });
  w.env.KSPROXY_FAKE_KUBECTL_BROWSER = path.join(w.dir, 'browser');
  const opened = await openForwardProxy(w.cluster, [svc], { sessionDir: w.sessionDir }, w.env);
  assert.equal(opened.ok, true);
  const program = await programOf(w);
  assert.equal(await reapStaleProxies(path.dirname(opened.handle.pidFile), { deadlineMs: 200 }), 1);
  await waitFor(() => !stillRuns(program), 10000, 'the program of the proxy to be gone');
  await closeForwardProxy(opened.handle);
});

test('openForwardProxy gives a failure, and leaves nothing, when a step throws; closeForwardProxy never throws', async () => {
  const gone = world();
  fs.rmSync(gone.sessionDir, { recursive: true });
  const r = await openForwardProxy(gone.cluster, [svc], { sessionDir: gone.sessionDir }, gone.env);
  assert.equal(r.ok, false);
  assert.match(r.error, /ENOENT/);
  assert.deepEqual(fs.readdirSync(path.join(gone.env.KSPROXY_STATE_DIR, 's')), []);
  const long = world({}, { KSPROXY_STATE_DIR: path.join(os.tmpdir(), 'x'.repeat(120)) });
  const t = await openForwardProxy(long.cluster, [svc], { sessionDir: long.sessionDir }, long.env);
  assert.equal(t.ok, false);
  assert.match(t.error, /^the socket path is too long/);
  // A socket path that is a folder with a file in it cannot be removed: the close goes on.
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'ks-kfw-dir-'));
  fs.writeFileSync(path.join(folder, 'f'), '');
  const pidFile = path.join(folder, 'p.pid');
  fs.writeFileSync(pidFile, '{}');
  await closeForwardProxy({ child: null, socket: folder, pidFile });
  assert.equal(fs.existsSync(pidFile), false);
});

test('with its own tunnel, a port of the tunnel that something holds already stops the open before ssh runs, and gets no connection', async () => {
  let asked = 0;
  const held = net.createServer((socket) => {
    asked += 1;
    socket.destroy();
  });
  await new Promise((resolve) => { held.listen(0, '127.0.0.1', resolve); });
  const { port } = held.address();
  try {
    const w = world();
    const ssh = path.join(w.dir, 'ssh-ran');
    // An ssh that leaves a file when it runs: it must not.
    const fake = path.join(w.dir, 'fake-ssh.sh');
    fs.writeFileSync(fake, `#!/bin/sh\ntouch '${ssh}'\nexit 1\n`, { mode: 0o700 });
    const cluster = {
      ...w.cluster, tunnel: { host: 'bastion.example.com', localPort: port, remote: '127.0.0.1:6443' },
    };
    const opened = await openForwardProxy(cluster, [svc], { sessionDir: w.sessionDir, ownTunnel: true }, { ...w.env, KSPROXY_SSH: fake });
    assert.deepEqual(opened, { ok: false, error: `port ${port} of its tunnel is already in use` });
    assert.equal(fs.existsSync(ssh), false);
    assert.equal(asked, 0);
  } finally {
    await new Promise((resolve) => { held.close(resolve); });
  }
});
