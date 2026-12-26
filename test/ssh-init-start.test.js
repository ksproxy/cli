import test, { after, afterEach } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { main } from '../src/cli/cli.js';
import { askControl } from '../src/server/control.js';
import sshKind from '../src/kinds/ssh/index.js';
import { writeSession } from '../src/server/session.js';
import { callTool } from '../src/server/tools.js';
import {
  alive, cleanupAll, fakeProcess, launch, makeWorld, ready, stopWith, waitFor,
} from './start-helpers.js';
import { rowRe } from './start-rows.js';
import { tempDir } from './temp.js';

// The field init with the stand-in ssh: a reviewed call through the tools, then a real start, doctor and a reconnect,
// each with the check of init when a connection opens. Made-up values only.

const fakeSsh = fileURLToPath(new URL('./fixtures/fake-ssh.js', import.meta.url));
const LIMIT = { timeout: 60000 };
const JUMP = 'ssh deploy@192.0.2.20';
const PREFIX = 'ssh -T -e none -o BatchMode=yes -o ConnectTimeout=10 deploy@192.0.2.20 --';
const REFUSED_WHY = 'init failed with code 1: sudo: a password is required';

const readLines = (file) => (fs.existsSync(file) ? fs.readFileSync(file, 'utf8').trim().split('\n').filter(Boolean).map((l) => JSON.parse(l)) : []);
// The inputs that the check of init of host got.
const checksOf = (file, host) => readLines(file).filter((e) => e.argv[0] === '-F' && e.argv[1] === '/dev/null' && e.argv.at(-2) === host);
// The inputs of the calls (-F ssh_config).
const callsOf = (file) => readLines(file).filter((e) => e.argv[1] !== '/dev/null');

// The pids of the processes whose command line has a part that fits, as ps lists them on Linux and on macOS. -ww: the ps
// of macOS cuts each line when no stream is a terminal.
const pidsWith = (fits) => execFileSync('ps', ['-A', '-ww', '-o', 'pid=', '-o', 'command='], { encoding: 'utf8', maxBuffer: 2 ** 26 })
  .split('\n').map((line) => line.trim().split(' ')).filter((parts) => parts.some(fits)).map(([pid]) => Number(pid));
// The shared connection of the stand-in: its command line holds ControlPath=SOCKET.
const mastersOf = (socket) => pidsWith((part) => part === `ControlPath=${socket}`);
// The same for every socket under the folder base, as doctor opens its targets in a temporary folder of its own.
const mastersUnder = (base) => pidsWith((part) => part.startsWith(`ControlPath=${base}/`));

// A reviewed call through the tools.

test('a reviewed call sends the first entry on the command line and the reviewed command on standard input', LIMIT, async () => {
  const base = fs.realpathSync(tempDir('ks-it-'));
  const sessionDir = path.join(base, 'session');
  fs.mkdirSync(path.join(base, 's'));
  fs.mkdirSync(path.join(base, 'logs'));
  fs.mkdirSync(sessionDir, { recursive: true });
  fs.writeFileSync(path.join(sessionDir, 'ssh_config'), '');
  fs.writeFileSync(path.join(base, 's', 'ssh-x'), '');
  const inputLog = path.join(base, 'input.log');
  const env = {
    ...process.env, KSPROXY_STATE_DIR: base, KSPROXY_SSH: fakeSsh, KSPROXY_FAKE_SSH_INPUT_LOG: inputLog,
  };
  const target = (name, extra) => ({
    kind: 'ssh', name, description: '', allow: ['uptime'], host: `h-${name}`, socket: path.join(base, 's', 'ssh-x'), state: 'up', review: true, ...extra,
  });
  writeSession(sessionDir, {
    version: 1,
    pid: process.pid,
    startedAt: '2026-12-07T00:00:00.000Z',
    targets: [target('rev', { init: ['sudo su', 'cd /var/log'] }), target('revj', { jumps: [JUMP], init: ['sudo su'] })],
  });
  const asked = [];
  const review = async (socket, subject) => {
    asked.push(subject);
    return { allowed: true, certainty: 'sure', reason: 'disk usage' };
  };
  const r = await callTool('ssh_exec', { server: 'rev', command: 'df  -h' }, env, { review });
  assert.equal(r.isError, false, r.text);
  assert.equal(r.text, 'exit code: 0\n--- stdout ---\nran rev sudo su');
  assert.deepEqual(asked[0].argv, ['df', '-h']);
  const sent = callsOf(inputLog).pop();
  assert.deepEqual(sent.argv.slice(-3), ['rev', '--', 'sudo su']);
  assert.equal(sent.stdin, 'cd /var/log && df -h\n');

  const j = await callTool('ssh_exec', { server: 'revj', command: 'df -h' }, env, { review });
  assert.equal(j.isError, false, j.text);
  const jumped = callsOf(inputLog).pop();
  assert.deepEqual(jumped.argv.slice(-3), ['revj', '--', `${PREFIX} sudo su`]);
  assert.equal(jumped.stdin, 'df -h\n');
  fs.rmSync(base, { recursive: true, force: true });
});

// A real start, doctor and a reconnect.

after(() => cleanupAll());
const runs = new Set();
afterEach(async () => {
  for (const run of runs) {
    run.proc.emit('SIGINT');
    await run.done.catch(() => {});
  }
  runs.clear();
});

async function initWorld() {
  const w = await makeWorld({
    ssh: [
      {
        name: 'web1', host: 'web1.example.com', init: ['sudo su', 'cd /var/log'], allow: ['grep ...', 'uptime'],
      },
      {
        name: 'web2', host: 'web2.example.com', init: ['sudo su'], allow: ['uptime'],
      },
      {
        name: 'web3', host: 'web3.example.com', jumps: [JUMP], init: ['sudo su'], allow: ['uptime'],
      },
    ],
    extraEnv: { NO_COLOR: '1', KSPROXY_FAKE_SSH_MASTER_PROCESS: '1' },
  });
  w.inputLog = path.join(w.base, 'input.log');
  w.failFile = path.join(w.base, 'init-fail');
  fs.writeFileSync(w.failFile, 'web2.example.com');
  w.env.KSPROXY_FAKE_SSH_INPUT_LOG = w.inputLog;
  w.env.KSPROXY_FAKE_SSH_INIT_FAIL_FILE = w.failFile;
  w.controlSocket = path.join(w.socketDir, 'ctl-sock');
  return w;
}

const sessionOf = (w) => JSON.parse(fs.readFileSync(path.join(w.sessionDir, 'session.json'), 'utf8'));

test('start: a target with init opens after its check, a failed check skips its target and closes its connection, and a call goes through init', LIMIT, async () => {
  const w = await initWorld();
  const run = launch(w, { all: true });
  runs.add(run);
  await ready(run);
  const stderr = run.proc.stderr.text;
  assert.match(stderr, rowRe('ssh', 'UP', 'web1', '2 rules'));
  assert.match(stderr, rowRe('ssh', 'UP', 'web3', '1 rule'));
  assert.match(stderr, rowRe('ssh', 'SKIPPED', 'web2', REFUSED_WHY));

  const [check] = checksOf(w.inputLog, 'web1.example.com');
  assert.deepEqual(check.argv.slice(-4), ['-T', '--', 'web1.example.com', 'sudo su']);
  assert.equal(check.stdin, 'cd /var/log && echo ksproxy-init-ok\n');
  const [jumped] = checksOf(w.inputLog, 'web3.example.com');
  assert.deepEqual(jumped.argv.slice(-4), ['-T', '--', 'web3.example.com', `${PREFIX} sudo su`]);
  assert.equal(jumped.stdin, 'echo ksproxy-init-ok\n');
  assert.equal(checksOf(w.inputLog, 'web2.example.com').length, 1);

  // web2 is closed again: no socket file and no process of its connection.
  const socket2 = path.join(w.socketDir, 'ssh-web2');
  assert.equal(fs.existsSync(socket2), false);
  await waitFor(() => mastersOf(socket2).length === 0, 10000, 'the connection of web2 to end');
  assert.equal(mastersOf(path.join(w.socketDir, 'ssh-web1')).length, 1);

  const targets = sessionOf(w).targets;
  assert.deepEqual(targets.map((t) => t.name), ['web1', 'web3']);
  assert.deepEqual(targets[0].init, ['sudo su', 'cd /var/log']);
  assert.ok(fs.readFileSync(path.join(w.sessionDir, 'AGENT.md'), 'utf8').includes('- Your command runs in a shell that the user set up for this server'));

  const r = await callTool('ssh_exec', { server: 'web1', command: 'grep -c error app.log' }, w.env);
  assert.equal(r.isError, false, r.text);
  assert.equal(r.text, 'exit code: 0\n--- stdout ---\nran web1 sudo su');
  const call = callsOf(w.inputLog).pop();
  assert.deepEqual(call.argv.slice(-3), ['web1', '--', 'sudo su']);
  assert.equal(call.stdin, 'cd /var/log && grep -c error app.log\n');

  // The agent sees neither the entries nor the reason of the failed check: not in list_targets, AGENT.md or a refusal.
  const listed = await callTool('list_targets', {}, w.env);
  const refused = await callTool('ssh_exec', { server: 'web2', command: 'uptime' }, w.env);
  assert.equal(refused.isError, true);
  const md = fs.readFileSync(path.join(w.sessionDir, 'AGENT.md'), 'utf8');
  for (const text of [listed.text, refused.text, md]) {
    for (const word of ['sudo', '/var/log', 'password', 'init failed']) assert.equal(text.includes(word), false, `${word} in ${text}`);
  }

  const pid1 = mastersOf(path.join(w.socketDir, 'ssh-web1'))[0];
  await stopWith(run);
  assert.equal(alive(pid1), false);
});

test('a reconnect runs the check again: ok gives UP, a failure SKIPPED with the reason', LIMIT, async () => {
  const w = await initWorld();
  const run = launch(w, { all: true }, { limits: { followMs: 50 } });
  runs.add(run);
  await ready(run);
  await waitFor(() => fs.existsSync(w.controlSocket), 20000, 'the control socket');
  const ask = async (name) => {
    const messages = [];
    const result = await askControl(w.controlSocket, name, (message) => messages.push(message));
    return { messages, result };
  };
  assert.equal(checksOf(w.inputLog, 'web1.example.com').length, 1);
  assert.deepEqual(await ask('web1'), { messages: [{ line: 'ssh web1 UP' }], result: { end: 0 } });
  assert.equal(checksOf(w.inputLog, 'web1.example.com').length, 2);

  assert.deepEqual(await ask('web2'), { messages: [{ line: `ssh web2 SKIPPED ${REFUSED_WHY}` }], result: { end: 1 } });
  assert.equal(checksOf(w.inputLog, 'web2.example.com').length, 2);
  const socket2 = path.join(w.socketDir, 'ssh-web2');
  assert.equal(fs.existsSync(socket2), false);
  await waitFor(() => mastersOf(socket2).length === 0, 10000, 'the connection of web2 to end');

  fs.writeFileSync(w.failFile, 'web1.example.com');
  assert.deepEqual(await ask('web1'), { messages: [{ line: `ssh web1 SKIPPED ${REFUSED_WHY}` }], result: { end: 1 } });
  fs.rmSync(w.failFile);
  assert.deepEqual(await ask('web2'), { messages: [{ line: 'ssh web2 UP' }], result: { end: 0 } });
  assert.equal(checksOf(w.inputLog, 'web2.example.com').length, 3);
  assert.deepEqual(sessionOf(w).targets.map((t) => t.name).sort(), ['web2', 'web3']);
  await stopWith(run);
});

const LINE = /^\d\d:\d\d:\d\d {2}(\S+) +(\S+) +(OK|FAIL|WARN|SKIPPED) +(.*)$/;
const brief = (text) => text.split('\n').filter((line) => line !== '').map((line) => {
  const m = LINE.exec(line);
  return m === null ? line : `${m[1]} ${m[2]} ${m[3]} ${m[4]}`;
});

test('doctor runs the check of init when it opens a target: FAIL with the reason, OK when it passes', LIMIT, async () => {
  const w = await initWorld();
  const proc = fakeProcess();
  const code = await main(['doctor'], w.env, { process: proc });
  assert.equal(code, 1);
  const lines = brief(proc.stdout.text);
  assert.ok(lines.includes('ssh web1 OK connected'), lines.join('\n'));
  assert.ok(lines.includes('ssh web3 OK connected'), lines.join('\n'));
  assert.ok(lines.includes(`ssh web2 SKIPPED ${REFUSED_WHY}`), lines.join('\n'));
  assert.ok(lines.includes(`ssh web2 FAIL ${REFUSED_WHY}`), lines.join('\n'));
  assert.equal(checksOf(w.inputLog, 'web1.example.com').length, 1);
  assert.equal(checksOf(w.inputLog, 'web2.example.com').length, 1);
  // Nothing of a connection is left.
  await waitFor(() => mastersUnder(w.base).length === 0, 10000, 'every connection to end');
});

// The text of a server in the reason of a failed check: init.js gives it as it is, and every place that prints the
// reason cleans it. The check of web2 writes an escape character and a right-to-left override to standard error.
const RAW = '\u001b[31msudo: no‮';
const SHOWN = '\\u001b[31msudo: no\\u202e';
function assertCleaned(line, what) {
  assert.ok(line !== undefined, `no line of ${what}`);
  assert.ok(line.includes(`init failed with code 1: ${SHOWN}`), `${what}: ${JSON.stringify(line)}`);
  assert.equal(line.includes('\u001b'), false, `${what}: a real escape character in ${JSON.stringify(line)}`);
  assert.equal(line.includes('‮'), false, `${what}: a real right-to-left override in ${JSON.stringify(line)}`);
}
async function rawWorld() {
  const w = await initWorld();
  fs.writeFileSync(w.failFile, 'no host');
  w.env.KSPROXY_FAKE_SSH_INIT_REPLY = JSON.stringify({ host: 'web2.example.com', stderr: `${RAW}\n`, code: 1 });
  return w;
}
const lineOf = (text, re) => text.split('\n').find((line) => re.test(line));

test('the text of the server in a failed check is cleaned in the SKIPPED line of start', LIMIT, async () => {
  const w = await rawWorld();
  const run = launch(w, { all: true });
  runs.add(run);
  await ready(run);
  assert.match(run.proc.stderr.text, rowRe('ssh', 'UP', 'web1', '2 rules'));
  assertCleaned(lineOf(run.proc.stderr.text, /ssh +SKIPPED +web2/), 'start');
  await stopWith(run);
});

test('the text of the server in a failed check is cleaned in the FAIL line of doctor', LIMIT, async () => {
  const w = await rawWorld();
  const proc = fakeProcess();
  assert.equal(await main(['doctor'], w.env, { process: proc }), 1);
  assertCleaned(lineOf(proc.stdout.text, /ssh +web2 +FAIL/), 'doctor FAIL');
  assertCleaned(lineOf(proc.stdout.text, /ssh +web2 +SKIPPED/), 'doctor SKIPPED');
  await waitFor(() => mastersUnder(w.base).length === 0, 10000, 'every connection to end');
});

test('the text of the server in a failed check is cleaned in the lines of a reconnect', LIMIT, async () => {
  const w = await rawWorld();
  const run = launch(w, { all: true }, { limits: { followMs: 50 } });
  runs.add(run);
  await ready(run);
  await waitFor(() => fs.existsSync(w.controlSocket), 20000, 'the control socket');
  const errBefore = run.proc.stderr.text.length;
  const proc = fakeProcess();
  assert.equal(await main(['reconnect', 'web2'], w.env, { process: proc }), 1);
  assertCleaned(lineOf(proc.stdout.text, /web2 SKIPPED/), 'ksproxy reconnect');
  assertCleaned(lineOf(run.proc.stderr.text.slice(errBefore), /ssh +web2 +SKIPPED/), 'start at the reconnect');
  await stopWith(run);
});

// A stop while the check of init waits: open gives the stop signal of start to the check, so start and doctor end at
// once and close the shared connection again, where the check would else wait for its 30 seconds. The time limit of
// these tests is far below that.
const FAST = { timeout: 10000 };
async function stallWorld() {
  const w = await initWorld();
  fs.writeFileSync(w.failFile, 'no host');
  w.env.KSPROXY_FAKE_SSH_INIT_REPLY = JSON.stringify({ host: 'web1.example.com', stall: true });
  return w;
}

test('a stop of start while the check of init waits ends start at once and closes the connection', FAST, async () => {
  const w = await stallWorld();
  const run = launch(w, { all: true });
  runs.add(run);
  await waitFor(() => checksOf(w.inputLog, 'web1.example.com').length === 1, 5000, 'the check of web1 to wait');
  const stopped = Date.now();
  await stopWith(run);
  const took = Date.now() - stopped;
  assert.ok(took < 5000, `start took ${took} ms to end`);
  assert.equal(fs.existsSync(path.join(w.socketDir, 'ssh-web1')), false);
  await waitFor(() => mastersUnder(w.base).length === 0, 3000, 'every ssh of the test to end');
  assert.match(run.proc.stderr.text, /ssh +web1 +SKIPPED +stopped\n/);
  assert.equal(checksOf(w.inputLog, 'web2.example.com').length, 0, 'nothing more opens after the stop');
});

test('a stop of doctor while the check of init waits ends doctor at once and closes the connection', FAST, async () => {
  const w = await stallWorld();
  const proc = fakeProcess();
  const done = main(['doctor'], w.env, { process: proc });
  await waitFor(() => checksOf(w.inputLog, 'web1.example.com').length === 1, 5000, 'the check of web1 to wait');
  const stopped = Date.now();
  proc.emit('SIGINT');
  assert.equal(await done, 1);
  const took = Date.now() - stopped;
  assert.ok(took < 5000, `doctor took ${took} ms to end`);
  await waitFor(() => mastersUnder(w.base).length === 0, 3000, 'every ssh of the test to end');
  const lines = brief(proc.stdout.text);
  assert.ok(lines.includes('ssh web1 SKIPPED stopped'), lines.join('\n'));
  assert.ok(lines.includes('-- doctor FAIL stopped: Ctrl-C'), lines.join('\n'));
});

// After a failed check, open closes the connection with its pid: here the exit request never gets through, so only
// the pid ends the process of the connection.
test('a failed check closes the connection by its pid when the exit request does not end it', { timeout: 30000 }, async (t) => {
  const base = fs.realpathSync(tempDir('ks-ip-'));
  const socket = path.join(base, 'ssh-web1');
  t.after(() => {
    for (const pid of mastersOf(socket)) process.kill(pid, 'SIGKILL');
  });
  const env = {
    ...process.env,
    KSPROXY_SSH: fakeSsh,
    KSPROXY_FAKE_SSH_MASTER_PROCESS: '1',
    KSPROXY_FAKE_SSH_EXIT_HANG: '1',
    KSPROXY_FAKE_SSH_INIT_REPLY: JSON.stringify({ stderr: 'sudo: a password is required\n', code: 1 }),
  };
  const target = {
    kind: 'ssh', name: 'web1', host: 'web1.example.com', init: ['sudo su'], allow: ['uptime'],
  };
  const r = await sshKind.open(target, { env, prepared: socket, signal: new AbortController().signal });
  assert.deepEqual(r, { ok: false, error: REFUSED_WHY });
  assert.equal(fs.existsSync(socket), false);
  await waitFor(() => mastersOf(socket).length === 0, 8000, 'the connection to end by its pid');
});
