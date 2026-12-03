import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { spawn, spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import sshKind from '../src/kinds/ssh/index.js';
import {
  closeMaster, masterPid, openMaster, stopMaster,
} from '../src/kinds/ssh/master.js';
import { commandLine, pidAlive } from '../src/session.js';
import { tempDir } from './temp.js';

const fakeSsh = fileURLToPath(new URL('./fixtures/fake-ssh.js', import.meta.url));
// The names of the fake's settings, built from parts.
const key = (name) => ['KSPROXY', name].join('_');
const SSH_KEY = key('SSH');
const PROCESS_KEY = key('FAKE_SSH_MASTER_PROCESS');
const HANG_KEY = key('FAKE_SSH_EXIT_HANG');

const plainEnv = { ...process.env, [SSH_KEY]: fakeSsh };
// The fake leaves a process for the shared connection, as ssh -f does.
const masterEnv = { ...plainEnv, [PROCESS_KEY]: '1' };
// ... and its -O exit never ends by itself, as on a machine so busy that the exit does not get through.
const hangEnv = { ...masterEnv, [HANG_KEY]: '1' };

function tmp() {
  return tempDir('ks-smp-');
}

// Waits for a real condition, with a deadline.
async function until(check, what, ms = 10000) {
  const end = Date.now() + ms;
  while (!(await check())) {
    if (Date.now() > end) throw new Error(`timed out waiting for ${what}`);
    await new Promise((resolve) => { setTimeout(resolve, 20); });
  }
}

// The masters the fake started, and the processes of the test: none may be left behind, and a pid is only killed
// while its command line still names the socket it was started for.
const masters = new Map();
const children = new Set();
after(() => {
  for (const [pid, socket] of masters) {
    if (pidAlive(pid) && (commandLine(pid) ?? '').includes(socket)) process.kill(pid, 'SIGKILL');
  }
  for (const child of children) child.kill('SIGKILL');
});

function remember(pid, socket) {
  if (Number.isInteger(pid)) masters.set(pid, socket);
  return pid;
}

// A process of the test whose command line holds the given word; it says ready once script has run.
function holder(word, script = '') {
  const child = spawn(process.execPath, ['-e', `${script}; process.stdout.write('ready'); setInterval(() => {}, 1000)`, word], {
    stdio: ['ignore', 'pipe', 'ignore'],
  });
  children.add(child);
  return new Promise((resolve) => { child.stdout.once('data', () => resolve(child)); });
}

const exited = (child) => new Promise((resolve) => {
  if (child.exitCode !== null || child.signalCode !== null) resolve();
  else child.once('exit', resolve);
});

function deadPid() {
  const r = spawnSync(process.execPath, ['-e', 'process.stdout.write(String(process.pid))']);
  return Number(r.stdout.toString());
}

test('masterPid reads the pid that ssh -O check writes, and is null without it', () => {
  assert.equal(masterPid('Master running (pid=4242)\r\n'), 4242);
  assert.equal(masterPid('note\r\nMaster running (pid=7)\r\n'), 7);
  assert.equal(masterPid(''), null);
  assert.equal(masterPid('Master running\r\n'), null);
  assert.equal(masterPid('Master running (pid=0)\r\n'), null);
  assert.equal(masterPid(`Master running (pid=${'9'.repeat(30)})\r\n`), null);
});

test('openMaster gives the pid of the shared connection from its check, and null when ssh does not say it', async () => {
  const dir = tmp();
  const socket = path.join(dir, 'ssh-web1');
  const opened = await openMaster({ socket, host: 'web1.example.com' }, masterEnv);
  const pid = remember(opened.pid, socket);
  assert.equal(opened.ok, true);
  assert.ok(Number.isInteger(pid) && pid > 0, `a pid: ${pid}`);
  assert.equal(pidAlive(pid), true);
  assert.ok(commandLine(pid).includes(`ControlPath=${socket}`));
  await closeMaster({ socket, host: 'web1.example.com', pid }, masterEnv);
  await until(() => !pidAlive(pid), 'the master to end');

  const plain = path.join(dir, 'ssh-web2');
  assert.deepEqual(await openMaster({ socket: plain, host: 'web2.example.com' }, plainEnv), { ok: true, pid: null });
  await closeMaster({ socket: plain, host: 'web2.example.com' }, plainEnv);
  assert.equal(fs.existsSync(plain), false);
});

test('closeMaster with a working exit leaves no master process and no socket', async () => {
  const socket = path.join(tmp(), 'ssh-web1');
  const { pid } = await openMaster({ socket, host: 'web1.example.com' }, masterEnv);
  remember(pid, socket);
  await closeMaster({ socket, host: 'web1.example.com', pid }, masterEnv);
  await until(() => !pidAlive(pid), 'the master to end');
  assert.equal(fs.existsSync(socket), false);
});

test('closeMaster stops the master by its pid when the exit hangs past exitMs, and removes the socket', async () => {
  const socket = path.join(tmp(), 'ssh-web1');
  const { pid } = await openMaster({ socket, host: 'web1.example.com' }, masterEnv);
  remember(pid, socket);
  assert.equal(pidAlive(pid), true);
  await closeMaster({ socket, host: 'web1.example.com', pid }, hangEnv, { exitMs: 300, waitMs: 200, termMs: 2000 });
  await until(() => !pidAlive(pid), 'the master to end');
  assert.equal(fs.existsSync(socket), false);
});

test('closeMaster without a pid does as before: a hanging exit leaves the master, and the socket is removed', async () => {
  const socket = path.join(tmp(), 'ssh-web1');
  const { pid } = await openMaster({ socket, host: 'web1.example.com' }, masterEnv);
  remember(pid, socket);
  await closeMaster({ socket, host: 'web1.example.com' }, hangEnv, { exitMs: 300, waitMs: 200, termMs: 200 });
  assert.equal(fs.existsSync(socket), false);
  assert.equal(pidAlive(pid), true);
  process.kill(pid, 'SIGTERM');
  await until(() => !pidAlive(pid), 'the master to end');
});

test('closeMaster never signals a live process whose command line does not hold the socket path whole', async () => {
  const dir = tmp();
  const socket = path.join(dir, 'ssh-web1');
  const others = [
    await holder('nothing-here'),
    await holder(`ControlPath=${socket}0`),
    await holder(`ControlPath=/elsewhere${socket}`),
  ];
  for (const child of others) {
    fs.writeFileSync(socket, '');
    await closeMaster({ socket, host: 'web1.example.com', pid: child.pid }, plainEnv, { exitMs: 2000, waitMs: 100, termMs: 100 });
    assert.equal(fs.existsSync(socket), false);
    assert.equal(child.exitCode, null);
    assert.equal(child.signalCode, null);
    assert.equal(pidAlive(child.pid), true);
  }
  for (const child of others) {
    child.kill('SIGTERM');
    await exited(child);
  }
});

test('closeMaster sends SIGKILL to a master that outlives SIGTERM and still holds the socket path', async () => {
  const socket = path.join(tmp(), 'ssh-web1');
  const stubborn = await holder(`ControlPath=${socket}`, 'process.on("SIGTERM", () => {})');
  const gone = exited(stubborn);
  await closeMaster({ socket, host: 'web1.example.com', pid: stubborn.pid }, plainEnv, { exitMs: 2000, waitMs: 100, termMs: 300 });
  await gone;
  assert.equal(stubborn.signalCode, 'SIGKILL');
});

test('closeMaster uses only a pid that is a positive integer', async () => {
  const socket = path.join(tmp(), 'ssh-web1');
  const child = await holder(`ControlPath=${socket}`);
  for (const pid of [0, -1, 1.5, String(child.pid), undefined]) {
    await closeMaster({ socket, host: 'web1.example.com', pid }, plainEnv, { exitMs: 2000, waitMs: 50, termMs: 50 });
    assert.equal(child.signalCode, null);
    assert.equal(pidAlive(child.pid), true);
  }
  child.kill('SIGTERM');
  await exited(child);
});

test('stopMaster sends nothing but signal 0 to a process that does not hold the socket path', async () => {
  const socket = path.join(tmp(), 'ssh-web1');
  const other = await holder(`ControlPath=${socket}.old`);
  const sent = [];
  const kill = (pid, signal) => {
    sent.push(signal);
    return process.kill(pid, signal);
  };
  await stopMaster(other.pid, socket, { waitMs: 100, termMs: 100, kill });
  assert.ok(sent.length > 0);
  assert.deepEqual([...new Set(sent)], [0]);
  assert.equal(pidAlive(other.pid), true);
  other.kill('SIGTERM');
  await exited(other);
});

test('stopMaster stops at a signal that cannot be sent, and at a process whose command line cannot be read', async () => {
  const socket = path.join(tmp(), 'ssh-web1');
  const child = await holder(`ControlPath=${socket}`);
  const sent = [];
  const refusing = (pid, signal) => {
    sent.push(signal);
    if (signal === 0) return process.kill(pid, 0);
    throw Object.assign(new Error('operation not permitted'), { code: 'EPERM' });
  };
  await stopMaster(child.pid, socket, { waitMs: 50, termMs: 50, kill: refusing });
  assert.deepEqual(sent.filter((s) => s !== 0), ['SIGTERM']);
  assert.equal(pidAlive(child.pid), true);
  child.kill('SIGTERM');
  await exited(child);

  // A kill that always says the process is there, for a pid that is gone: ps has no command line for it.
  const signals = [];
  const blind = (pid, signal) => { signals.push(signal); };
  await stopMaster(deadPid(), socket, { waitMs: 50, termMs: 50, kill: blind });
  assert.deepEqual([...new Set(signals)], [0]);
});

test('the ssh kind keeps the pid of its connection, and its close stops the master while the exit hangs', async () => {
  const socket = path.join(tmp(), 'ssh-web1');
  const target = { kind: 'ssh', name: 'web1', host: 'web1.example.com' };
  const r = await sshKind.open(target, { env: masterEnv, prepared: socket });
  assert.equal(r.ok, true);
  const pid = remember(r.extras.pid, socket);
  assert.ok(Number.isInteger(pid) && pid > 0);
  assert.deepEqual(r.extras, { socket, pid });
  await sshKind.close({ kind: 'ssh', target, ...r.extras }, { env: hangEnv });
  await until(() => !pidAlive(pid), 'the master to end');
  assert.equal(fs.existsSync(socket), false);
});
