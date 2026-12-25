import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { main } from '../src/cli/cli.js';
import { ensureDir, socketDir } from '../src/inventory/paths.js';
import { openStream, sharedMasters, streamArgs } from '../src/kinds/engines/tunnel.js';
import { openTarget, openTunnel } from '../src/start/start.js';
import { alive, fakeProcess, fakeSsh } from './start-helpers.js';
import { tempDir } from './temp.js';

// Helpers of the tunnel tests: the fake ssh and its pid log, the waits for the children it leaves, the folder and the
// env of a test, and the calls of openTunnel and openTarget that many files make the same way.

const key = (name) => ['KSPROXY', name].join('_');
const SSH_KEY = key('SSH');
const STATE_KEY = key('STATE_DIR');
const PORT_KEY = key('FAKE_SSH_STREAM_PORT');
const PID_KEY = key('FAKE_SSH_PID_LOG');
const LOG_KEY = key('FAKE_SSH_LOG');
const CONFIG_KEY = key('CONFIG_DIR');

export const ROUTE = Object.freeze({ host: 'bastion1', jumps: Object.freeze([]) });
export const JUMP = 'ssh -i .ssh/app_key opsuser@192.0.2.10';
export const JUMPED = Object.freeze({ host: 'bastion1', jumps: Object.freeze([JUMP]) });
export const SECRETS = { TVS_TOKEN: 'tok-unit-value' };

// Waits for a real condition, with a deadline; pollMs is the gap between two looks.
export async function until(check, what, ms = 10000, pollMs = 10) {
  const end = Date.now() + ms;
  while (!(await check())) {
    if (Date.now() > end) throw new Error(`timed out waiting for ${what}`);
    await new Promise((resolve) => { setTimeout(resolve, pollMs); });
  }
}

export const pidsOf = (file) => (fs.existsSync(file) ? fs.readFileSync(file, 'utf8').trim().split('\n').filter(Boolean).map(Number) : []);
export const noChildLeft = (file, what = 'every stream ssh to end', pollMs = 25) => until(() => pidsOf(file).every((pid) => !alive(pid)), what, 10000, pollMs);

// A folder for the state of one test and the env of the fake ssh: the pid log and the log are in the folder, and base
// is what the mode of the fake needs (the port of the service, the client program).
export function sshWorld(prefix, base, extra = {}) {
  const dir = tempDir(prefix);
  const env = {
    ...process.env, [SSH_KEY]: fakeSsh, [STATE_KEY]: dir, ...base, [PID_KEY]: path.join(dir, 'pids'), [LOG_KEY]: path.join(dir, 'ssh.log'), ...extra,
  };
  ensureDir(socketDir(env));
  // goneText as routeMasters gives it for the host of an ssh connection: none, so that the caller says its own text.
  return { dir, env, masters: { ...sharedMasters(env), goneText: () => null } };
}

export const opening = (kind, t, route, setupOf, extra = {}) => openTunnel(kind, t, SECRETS, {
  route, masters: setupOf.masters, env: setupOf.env, signal: new AbortController().signal, ...extra,
});

// openTarget with a tunnel, as start and doctor call it.
export function openOf(kind, t, s, extra = {}) {
  const lines = [];
  const opened = [];
  const secretsSeen = [];
  const run = openTarget(kind, t, {
    lookup: async (name) => (name === 'TVS_TOKEN' ? { value: SECRETS.TVS_TOKEN } : { error: `${name} is not set` }),
    ports: { used: new Map(), unreadable: null },
    context: { env: s.env, signal: extra.signal ?? new AbortController().signal, say: () => {} },
    lifecycle: (entry) => lines.push(`${entry.event} ${entry.message ?? ''}`.trim()),
    open: extra.open ?? ((call) => call()),
    onOpened: (o) => opened.push(o),
    onSecrets: (secrets) => secretsSeen.push(secrets),
    tunnel: { route: extra.route ?? JUMPED, masters: s.masters },
  });
  return {
    run, lines, opened, secretsSeen,
  };
}

export function refused(port) {
  return new Promise((resolve) => {
    const s = net.connect({ port, host: '127.0.0.1' });
    s.on('error', () => resolve(true));
    s.on('connect', () => {
      s.destroy();
      resolve(false);
    });
  });
}

export const closed = (stream) => new Promise((resolve) => {
  if (stream.closed) resolve();
  else stream.once('close', resolve);
});

export function filesUnder(dir) {
  return fs.readdirSync(dir, { withFileTypes: true }).flatMap((item) => {
    const full = path.join(dir, item.name);
    if (item.isDirectory()) return filesUnder(full);
    return item.isFile() ? [full] : [];
  });
}

export const auditEntries = (w) => fs.readFileSync(w.auditLog, 'utf8').trim().split('\n').map((l) => JSON.parse(l));
export const said = (w, event) => auditEntries(w).filter((e) => e.event === event).map((e) => `${e.target} ${e.message ?? ''}`.trim());
export const tnlSockets = (dir) => (fs.existsSync(dir) ? fs.readdirSync(dir).filter((name) => name.startsWith('tnl-')) : []);

// doctor of one project, from the command line.
export async function doctorOf(w, args) {
  const proc = fakeProcess();
  const code = await main(['doctor', ...args], w.env, { process: proc });
  return { code, out: proc.stdout.text };
}

export function writeProject(w, project, inventory) {
  const dir = path.join(w.env[CONFIG_KEY], 'projects');
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  fs.writeFileSync(path.join(dir, `${project}.json`), JSON.stringify(inventory));
}

// A folder with a socket file, as a shared connection that the fake opened, and the env of the fake in stream mode.
export function streamWorld(prefix, port, extra = {}) {
  const dir = tempDir(prefix);
  const env = {
    ...process.env, [SSH_KEY]: fakeSsh, [STATE_KEY]: dir, [PORT_KEY]: String(port), [PID_KEY]: path.join(dir, 'pids'), ...extra,
  };
  ensureDir(socketDir(env));
  const socket = path.join(socketDir(env), 'tnl-test');
  fs.writeFileSync(socket, '');
  return { dir, env, socket };
}

// The env of the fake ssh with a socket file that stands for the shared connection, and a tunnel of the shape the core
// gives a kind: { connect }, which makes one stream to the server at port, and keeps them.
export function tunnelTo(prefix, port, to, extra = {}) {
  const { env, socket } = streamWorld(prefix, port, extra);
  const args = streamArgs({ socket, jumps: [], to });
  const made = [];
  const tunnel = Object.freeze({
    connect() {
      const stream = openStream(args, env);
      made.push(stream);
      return stream;
    },
  });
  return { tunnel, made, pids: env[PID_KEY] };
}

// An inventory entry of a stand-in kind that is reached through the route of its tunnel.
export const entry = (name, tunnel, extra = {}) => ({
  name, tokenEnv: 'TVS_TOKEN', allow: ['read *', 'hold'], tunnel, ...extra,
});
