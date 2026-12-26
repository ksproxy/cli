import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { EventEmitter } from 'node:events';
import { fileURLToPath } from 'node:url';
import { start } from '../src/start/start.js';
import './guard.js';

export const fakeSsh = fileURLToPath(new URL('./fixtures/fake-ssh.js', import.meta.url));
export const fakeKubectl = fileURLToPath(new URL('./fixtures/fake-kubectl.js', import.meta.url));

// The output without the warnings for old fields, for a test that says which other lines a run of an old inventory has.
export const withoutOldFields = (text) => text.split('\n').filter((line) => !line.includes(' is old; write ')).join('\n');

export const escaped = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

export function alive(pid) {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

// Whether a process runs: it answers signal 0, and ps does not show it as a zombie, one that ended and that its parent
// has not reaped yet.
export function stillRuns(pid) {
  if (!alive(pid)) return false;
  try {
    return !execFileSync('ps', ['-o', 'stat=', '-p', String(pid)], { encoding: 'utf8' }).trim().startsWith('Z');
  } catch {
    return false;
  }
}

export async function waitFor(predicate, timeoutMs, what) {
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    if (await predicate()) return;
    if (Date.now() > deadline) throw new Error(`timed out waiting for ${what}`);
    await new Promise((resolve) => setTimeout(resolve, 25));
  }
}

// Ports that are free now, for a test that must name a port before something binds it. They are taken below the
// range from which the system gives a port to a listener that asks for any (port 0): the other test files run at the
// same time and bind many such ports, and one of them could take a port between this check and its use. Each file that
// runs at the same time has its own number from node --test, and with it a part of the range that no other one picks from.
// It goes through its part in order, from a random place: a world and a test that ask one after the other get no port
// twice, though nothing holds the first ones yet. After PORT_SPAN ports, more than any file asks for, it begins again.
const PORT_FLOOR = 15000;
const PORT_PARTS = 32;
const PORT_SPAN = Math.floor(15000 / PORT_PARTS);
let nextPort = Math.floor(Math.random() * PORT_SPAN);

function isFree(port) {
  return new Promise((resolve) => {
    const server = net.createServer();
    server.once('error', () => resolve(false));
    server.listen(port, '127.0.0.1', () => server.close(() => resolve(true)));
  });
}

export async function freePorts(count, worker = process.env.NODE_TEST_WORKER_ID) {
  const floor = PORT_FLOOR + ((Number(worker) || 0) % PORT_PARTS) * PORT_SPAN;
  const ports = [];
  while (ports.length < count) {
    const port = floor + nextPort;
    nextPort = (nextPort + 1) % PORT_SPAN;
    if (await isFree(port)) ports.push(port);
  }
  return ports;
}

export function makeStream() {
  const stream = new EventEmitter();
  stream.text = '';
  stream.isTTY = false;
  stream.onWrite = null;
  stream.write = (text) => {
    stream.text += text;
    if (stream.onWrite) stream.onWrite(text);
    return true;
  };
  return stream;
}

export function fakeProcess(extra = {}) {
  const proc = new EventEmitter();
  proc.stdout = makeStream();
  proc.stderr = makeStream();
  proc.stdin = { isTTY: false };
  proc.pid = process.pid;
  proc.execPath = process.execPath;
  return Object.assign(proc, extra);
}

export function listenerTotal(proc) {
  return ['SIGINT', 'SIGTERM', 'SIGHUP', 'uncaughtException', 'unhandledRejection']
    .reduce((n, name) => n + proc.listenerCount(name), 0)
    + proc.stdout.listenerCount('error') + proc.stderr.listenerCount('error');
}

const dirs = new Set();
const running = new Set();

export function trackDir(dir) {
  dirs.add(dir);
}

export function killRecordedProxies(socketDir) {
  let names;
  try {
    names = fs.readdirSync(socketDir);
  } catch {
    return;
  }
  for (const name of names.filter((n) => n.startsWith('kube-') && n.endsWith('.pid'))) {
    try {
      const { pid } = JSON.parse(fs.readFileSync(path.join(socketDir, name), 'utf8'));
      if (Number.isInteger(pid) && pid > 0) process.kill(pid, 'SIGKILL');
    } catch {
      // gone already or unreadable
    }
  }
}

export function cleanupAll() {
  for (const run of running) run.proc.emit('SIGINT');
  for (const dir of dirs) {
    killRecordedProxies(path.join(dir, 'st', 's'));
    try {
      fs.chmodSync(path.join(dir, 'st', 's', 'trap'), 0o700);
    } catch {
      // not created
    }
    try {
      fs.chmodSync(path.join(dir, 'st', 'session'), 0o700);
    } catch {
      // not created
    }
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

export function registerRun(run) {
  running.add(run);
  run.done.then(() => running.delete(run), () => running.delete(run));
}

export function launch(world, options, host = {}) {
  const proc = host.process ?? fakeProcess();
  const run = { proc, done: start(options, world.env, { ...host, process: proc }) };
  registerRun(run);
  return run;
}

export async function ready(run) {
  await waitFor(() => run.proc.stdout.text.includes('Leave this running'), 20000, 'the session to be ready');
}

export function stopWith(run, signal = 'SIGINT') {
  run.proc.emit(signal);
  return run.done;
}

export async function makeWorld({
  ssh = [{
    name: 'web1', host: 'web1.example.com', description: 'web box', allow: ['uptime', 'fail', 'cat *'],
  }],
  kubernetes = [],
  local = [],
  extraEnv = {},
} = {}) {
  const base = fs.realpathSync(fs.mkdtempSync(path.join('/tmp', 'ks-sp-')));
  trackDir(base);
  const proj = path.join(base, 'proj');
  fs.mkdirSync(proj);
  fs.writeFileSync(path.join(proj, 'a.txt'), 'hello a\n');
  const localEntries = local.map((l) => ({
    name: 'infra', cwd: proj, description: 'a repo', allow: ['ls ...', 'cat *'], ...l,
  }));
  const kubeconfig = path.join(base, 'kube.yaml');
  fs.writeFileSync(kubeconfig, 'apiVersion: v1\n');
  const configDir = path.join(base, 'cfg');
  fs.mkdirSync(configDir);
  const kube = [];
  for (const k of kubernetes) {
    const [proxyPort, localPort] = await freePorts(2);
    kube.push({
      name: 'lab', kubeconfig, proxyPort, description: 'lab cluster', allow: ['get ...'], ...k,
      // A tunnel given as an object adds its fields, such as identityFile, to the tunnel of the world.
      ...(k.tunnel ? { tunnel: { host: 'tunhost', localPort, remote: '127.0.0.1:6443', ...k.tunnel } } : {}),
    });
  }
  fs.writeFileSync(path.join(configDir, 'inventory.json'), JSON.stringify({ ssh, kubernetes: kube, local: localEntries }));
  // HOME is a folder of the world, so that a fake client that writes under its home folder never writes in the real one.
  const home = path.join(base, 'home');
  fs.mkdirSync(home);
  const env = {
    ...process.env,
    HOME: home,
    KSPROXY_CONFIG_DIR: configDir,
    KSPROXY_STATE_DIR: path.join(base, 'st'),
    KSPROXY_SSH: fakeSsh,
    KSPROXY_KUBECTL: fakeKubectl,
    KSPROXY_HEALTH_MS: '200',
    ...extraEnv,
  };
  // Node warns on stderr when a process has NO_COLOR and FORCE_COLOR, which the test runner sets in a terminal.
  delete env.FORCE_COLOR;
  return {
    base,
    env,
    kubeconfig,
    proj,
    sessionDir: path.join(base, 'st', 'session'),
    logDir: path.join(base, 'st', 'logs'),
    auditLog: path.join(base, 'st', 'logs', 'audit.log'),
    socketDir: path.join(base, 'st', 's'),
    kube,
  };
}
