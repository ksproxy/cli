import test, { after, afterEach, beforeEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { askControl } from '../src/server/control.js';
import { KINDS } from '../src/kinds/index.js';
import { tunnelGoneText } from '../src/start/start.js';
import {
  resetSteer, startService, steer, tunnelledKind,
} from './fixtures/kind-tunnelled.js';
import {
  alive, cleanupAll, launch, makeWorld, ready, stopWith, waitFor,
} from './start-helpers.js';
import { entry, pidsOf, said, tnlSockets } from './tunnel-helpers.js';
import { openingsOf } from './start-rows.js';
import { tempDir } from './temp.js';
import { checkSshOptions, masterArgs } from '../src/kinds/ssh/master.js';

// The shared ssh connection to a first server at a reconnect: two service targets, s1 and s2, of the stand-in kind tvs
// sit behind bastion1 and share one connection to it. A reconnect of one of them never closes that connection while
// it answers, and opens it again, once, when it does not; the other target comes back through its health check.
// start runs in-process with the fake ssh, whose shared connections are processes of their own
// (FAKE_SSH_MASTER_PROCESS), so that a test sees which one runs; the reconnect is one request on the control socket.

const key = (name) => ['KSPROXY', name].join('_');
const CONFIG_KEY = key('CONFIG_DIR');
const LIMIT = { timeout: 60000 };
const fakeSecretCmd = fileURLToPath(new URL('./fixtures/fake-secret-cmd.js', import.meta.url));

const tvs = tunnelledKind('tvs', 'tvs');
KINDS.push(tvs);
const service = await startService();
after(async () => {
  KINDS.splice(KINDS.indexOf(tvs), 1);
  cleanupAll();
  await service.close();
});
beforeEach(() => {
  resetSteer();
  service.silent = false;
  service.lines.length = 0;
});

// Every start of a test is stopped when the test ends, also when it failed, and every process of a shared connection
// that a test saw is ended, so that one failure stays one failure.
const runs = new Set();
const masterPids = new Set();
const waitFiles = new Set();
afterEach(async () => {
  for (const file of waitFiles) fs.rmSync(file, { force: true });
  waitFiles.clear();
  for (const run of runs) {
    run.proc.emit('SIGINT');
    await run.done.catch(() => {});
  }
  runs.clear();
  for (const pid of masterPids) {
    try {
      process.kill(pid, 'SIGKILL');
    } catch {
      // gone already
    }
  }
  masterPids.clear();
});

const S1 = entry('s1', { host: 'bastion1' });
const S2 = entry('s2', { host: 'bastion1' });

// A world with the tvs targets s1 and s2 behind bastion1, and ssh web1 when ssh is true. Its switches of the fake ssh
// are files of its folder: fail (a -M to the host it holds fails), exit (an exit request waits while it is there) and
// master (a -M waits while it is there).
// route adds fields to the tunnel of s1 and s2, and target to ssh web1.
async function world({
  ssh = false, limits = {}, route = {}, target = {},
} = {}) {
  const w = await makeWorld({
    ssh: ssh ? [{
      name: 'web1', host: 'web1.example.com', description: 'web box', allow: ['uptime', 'fail', 'cat *'], ...target,
    }] : [],
    extraEnv: {
      NO_COLOR: '1', TVS_TOKEN: 'tok-again-S3CR3T-value', [key('FAKE_SSH_STREAM_PORT')]: String(service.port), [key('FAKE_SSH_MASTER_PROCESS')]: '1',
    },
  });
  w.files = {
    fail: path.join(w.base, 'fail-host'), exit: path.join(w.base, 'exit-wait'), master: path.join(w.base, 'master-wait'),
  };
  for (const file of Object.values(w.files)) waitFiles.add(file);
  Object.assign(w.env, {
    [key('FAKE_SSH_LOG')]: path.join(w.base, 'ssh.log'),
    [key('FAKE_SSH_PID_LOG')]: path.join(w.base, 'pids'),
    [key('FAKE_SSH_FAIL_HOST_FILE')]: w.files.fail,
    [key('FAKE_SSH_EXIT_WAIT')]: w.files.exit,
    [key('FAKE_SSH_MASTER_WAIT')]: w.files.master,
  });
  steer.log = w.env[key('FAKE_SSH_LOG')];
  const file = path.join(w.env[CONFIG_KEY], 'inventory.json');
  const tvs = [S1, S2].map((item) => ({ ...item, tunnel: { ...item.tunnel, ...route } }));
  fs.writeFileSync(file, JSON.stringify({ ...JSON.parse(fs.readFileSync(file, 'utf8')), tvs }));
  w.controlSocket = path.join(w.socketDir, 'ctl-sock');
  w.limits = { followMs: 50, ...limits };
  return w;
}

const begin = (w) => {
  const run = launch(w, { all: true }, { limits: w.limits });
  runs.add(run);
  return run;
};
async function readyAll(run, w) {
  await ready(run);
  await waitFor(() => fs.existsSync(w.controlSocket), 20000, 'the control socket');
}
// One request on the control socket: the messages before the end, and how it ended.
async function reconnect(w, name) {
  const messages = [];
  const result = await askControl(w.controlSocket, name, (message) => messages.push(message));
  return { messages, result };
}
const up = (name) => ({ messages: [{ line: `tvs ${name} UP` }], result: { end: 0 } });

// The log of the fake ssh and of the stand-in kind, as short texts, from count on: master, check or exit and the host
// for a shared connection, stream for a stream ssh, and KIND EVENT NAME for a hook of the kind.
function events(w, count = 0) {
  const file = w.env[key('FAKE_SSH_LOG')];
  if (!fs.existsSync(file)) return [];
  return fs.readFileSync(file, 'utf8').trim().split('\n').filter(Boolean).map((line) => JSON.parse(line)).map((item) => {
    if (!Array.isArray(item)) return `${item.kind} ${item.event} ${item.name}`;
    if (item[0] === '-F' && item[1] === '/dev/null') return 'stream';
    if (item.includes('-M')) return `master ${item.at(-1)}`;
    return item.includes('-O') ? `${item[item.indexOf('-O') + 1]} ${item.at(-1)}` : 'exec';
  }).slice(count);
}
// The commands of the shared connection to bastion1, from count on; opens: the same without the checks, which the
// health loop also runs.
const bastion = (w, count = 0) => events(w, count).filter((e) => e.endsWith(' bastion1'));
const opens = (w, count = 0) => bastion(w, count).filter((e) => e !== 'check bastion1');

test('the log reader gives nothing for a log that is made but still empty', () => {
  const w = { env: { [key('FAKE_SSH_LOG')]: path.join(tempDir('ksp-logread-'), 'ssh.log') } };
  fs.writeFileSync(w.env[key('FAKE_SSH_LOG')], '');
  assert.deepEqual(events(w), []);
  fs.appendFileSync(w.env[key('FAKE_SSH_LOG')], `${JSON.stringify(['-M', 'bastion1'])}\n`);
  assert.deepEqual(events(w), ['master bastion1']);
});

// The pid of the process of the shared connection to bastion1, from its socket file, or null; each one seen is kept for
// the afterEach.
function masterPid(w) {
  const [name] = tnlSockets(w.socketDir);
  if (name === undefined) return null;
  const pid = Number(fs.readFileSync(path.join(w.socketDir, name), 'utf8')) || null;
  if (pid !== null) masterPids.add(pid);
  return pid;
}
// The shared connection dies: its process is killed and its socket is gone.
function killMaster(w) {
  const pid = masterPid(w);
  process.kill(pid, 'SIGKILL');
  for (const name of tnlSockets(w.socketDir)) fs.rmSync(path.join(w.socketDir, name), { force: true });
  return pid;
}
const sessionOf = (w) => JSON.parse(fs.readFileSync(path.join(w.sessionDir, 'session.json'), 'utf8'));
const recordNames = (w) => sessionOf(w).targets.map((t) => t.name);
// What every stop must leave: no process of a shared connection, no stream ssh and no socket file.
async function nothingLeft(w, pids) {
  await waitFor(() => [...pids, ...pidsOf(w.env[key('FAKE_SSH_PID_LOG')])].every((pid) => !alive(pid)), 10000, 'every ssh process to end');
  assert.deepEqual(tnlSockets(w.socketDir), [], 'no socket file of a shared connection is left');
}
// The lines of the terminal and the audit entries about the target name after the stop began (CLOSING).
function afterClosing(w, run, name) {
  const err = run.proc.stderr.text;
  const audit = fs.readFileSync(w.auditLog, 'utf8').trim().split('\n').map((line) => JSON.parse(line));
  return {
    lines: err.slice(err.indexOf('CLOSING')).split('\n').filter((line) => line.includes(` ${name} `)),
    entries: audit.slice(audit.findIndex((e) => e.event === 'session_closing')).filter((e) => e.target === name),
  };
}
const stop = (run) => {
  run.proc.emit('SIGINT');
  return run.done;
};

test('the shared connection is opened again only when it is down', LIMIT, async () => {
  const w = await world();
  const run = begin(w);
  await readyAll(run, w);
  const first = masterPid(w);
  assert.ok(first !== null && alive(first));

  // Up: a reconnect of s1 only checks the connection. No new master, no exit, and s2 is not touched.
  let count = events(w).length;
  assert.deepEqual(await reconnect(w, 's1'), up('s1'));
  assert.deepEqual(opens(w, count), []);
  assert.ok(bastion(w, count).includes('check bastion1'));
  assert.equal(events(w, count).some((e) => e.endsWith(' s2')), false, 's2 was not touched');
  assert.equal(masterPid(w), first);
  assert.ok(alive(first));

  // Down: the health check says DOWN for both, and nothing opens the connection again by itself.
  killMaster(w);
  await waitFor(() => said(w, 'target_down').length === 2, 20000, 'the DOWN lines of s1 and s2');
  const downs = said(w, 'target_down');
  // The target that was between its check and its probe when the connection went gets the text of its kind.
  for (const name of ['s1', 's2']) {
    const line = downs.find((d) => d.startsWith(`${name} `));
    assert.ok(line === `${name} ${tunnelGoneText(name)}` || line === `${name} tvs is not answering`, String(line));
  }
  const checks = () => bastion(w).filter((e) => e === 'check bastion1').length;
  const now = checks();
  await waitFor(() => checks() >= now + 6, 20000, 'three more health rounds');
  assert.equal(bastion(w).filter((e) => e === 'master bastion1').length, 1, 'ksproxy opened nothing by itself');

  // A reconnect of s1 opens one new connection, and s1 is UP.
  count = events(w).length;
  assert.deepEqual(await reconnect(w, 's1'), up('s1'));
  assert.deepEqual(opens(w, count), ['exit bastion1', 'exit bastion1', 'master bastion1']);
  const second = masterPid(w);
  assert.ok(second !== first && alive(second));
  // s2 comes back through its health check, with no reconnect of its own.
  await waitFor(() => said(w, 'target_recovered').length === 1, 20000, 'the UP line of s2');
  assert.deepEqual(said(w, 'target_recovered'), [`s2 ${tvs.backMessage}`]);
  assert.deepEqual(said(w, 'target_reconnect').map((line) => line.split(' ')[0]), ['s1', 's1']);
  assert.equal(events(w, count).some((e) => / (open|close|tunnelTo) s2$/.test(e)), false, 's2 was not opened or closed');
  assert.deepEqual(recordNames(w), ['s1', 's2']);
  assert.equal(bastion(w).filter((e) => e === 'master bastion1').length, 2);

  assert.equal(await stop(run), 0);
  await nothingLeft(w, [first, second]);
});

test('two reconnects at the same time while the shared connection is down open one new connection', LIMIT, async () => {
  const w = await world();
  const run = begin(w);
  await readyAll(run, w);
  const first = killMaster(w);
  const count = events(w).length;
  const both = await Promise.all([reconnect(w, 's1'), reconnect(w, 's2')]);
  assert.deepEqual(both, [up('s1'), up('s2')]);
  assert.deepEqual(bastion(w, count).filter((e) => e.startsWith('master')), ['master bastion1']);
  const second = masterPid(w);
  assert.ok(alive(second));
  assert.equal(await stop(run), 0);
  await nothingLeft(w, [first, second]);
});

test('a first server that failed at start: a reconnect opens it once it lets ksproxy in, and the other target stays skipped until its own reconnect', LIMIT, async () => {
  const w = await world({ ssh: true });
  fs.writeFileSync(w.files.fail, 'bastion1');
  const run = begin(w);
  await readyAll(run, w);
  assert.deepEqual(said(w, 'target_skipped'), ['s1 ssh exited with code 255', 's2 ssh exited with code 255']);
  assert.deepEqual(recordNames(w), ['web1']);

  // While the server still refuses: a failed open, SKIPPED with the text of ssh, and the target stays skipped.
  let count = events(w).length;
  const errBefore = run.proc.stderr.text.length;
  assert.deepEqual(await reconnect(w, 's1'), { messages: [{ line: 'tvs s1 SKIPPED ssh exited with code 255' }], result: { end: 1 } });
  assert.deepEqual(bastion(w, count), ['exit bastion1', 'master bastion1']);
  // The lines of start: REOPEN for the request, then OPENING (a target with a tunnel route shows it at once: no
  // description here, and never the connection, which the audit log keeps), then SKIPPED with the error, once.
  const lines = run.proc.stderr.text.slice(errBefore).split('\n').filter((line) => / s1 /.test(line));
  assert.match(lines[0], /tvs +s1 +REOPEN +the owner asked to connect this target again$/);
  assert.match(lines[1], /tvs +s1 +OPENING$/);
  assert.equal(openingsOf(w.auditLog, 's1').at(-1), 'token from TVS_TOKEN, through bastion1');
  assert.match(lines.at(-1), /tvs +s1 +SKIPPED +ssh exited with code 255$/);
  assert.equal(lines.filter((line) => / SKIPPED /.test(line)).length, 1);
  assert.deepEqual(recordNames(w), ['web1']);

  fs.rmSync(w.files.fail);
  count = events(w).length;
  assert.deepEqual(await reconnect(w, 's1'), up('s1'));
  assert.deepEqual(opens(w, count), ['exit bastion1', 'master bastion1']);
  const pid = masterPid(w);
  assert.deepEqual(recordNames(w), ['web1', 's1']);
  // s2 is not opened by the reconnect of s1, nor by the health check.
  const checks = () => bastion(w).filter((e) => e === 'check bastion1').length;
  const now = checks();
  await waitFor(() => checks() >= now + 4, 20000, 'more health rounds');
  assert.equal(events(w).some((e) => / (open|tunnelTo) s2$/.test(e)), false);
  assert.deepEqual(recordNames(w), ['web1', 's1']);
  // Its own reconnect opens it over the connection that answers.
  count = events(w).length;
  assert.deepEqual(await reconnect(w, 's2'), up('s2'));
  assert.deepEqual(opens(w, count), []);
  assert.deepEqual(recordNames(w), ['web1', 's1', 's2']);
  assert.equal(await stop(run), 0);
  await nothingLeft(w, [pid]);
});

test('a reconnect during a stop opens no shared connection, also when it outlives the wait of the stop, and nothing is left', LIMIT, async () => {
  const w = await world({ limits: { reconnectStopMs: 300 } });
  const run = begin(w);
  await readyAll(run, w);
  const first = killMaster(w);
  // The exit request that closes the old connection for the reconnect waits.
  fs.writeFileSync(w.files.exit, '');
  const count = events(w).length;
  const pending = reconnect(w, 's1');
  await waitFor(() => bastion(w, count).includes('exit bastion1'), 20000, 'the exit request of the reconnect');
  run.proc.emit('SIGINT');
  // The stop waited reconnectStopMs for the reconnect, closed s2, and closes the shared connections now.
  await waitFor(() => events(w, count).includes('tvs close s2'), 20000, 'the close of s2');
  fs.rmSync(w.files.exit);
  assert.equal(await run.done, 0);
  assert.deepEqual(await pending, { messages: [], result: { gone: 'closed' } });
  assert.deepEqual(bastion(w, count).filter((e) => e.startsWith('master')), [], 'no connection was opened after the stop');
  await nothingLeft(w, [first]);
});

// A stop during an ssh -M that a reconnect started ends that ssh at once: start returns well inside reconnectStopMs,
// which is set large so that its wait never ends the test, and the -M process is gone when start returns.
async function stopDuringMaster(w, name, host, t) {
  const run = begin(w);
  await readyAll(run, w);
  const first = host === 'bastion1' ? killMaster(w) : null;
  fs.writeFileSync(w.files.master, '');
  const count = events(w).length;
  const before = pidsOf(w.env[key('FAKE_SSH_PID_LOG')]).length;
  const pending = reconnect(w, name);
  await waitFor(() => events(w, count).includes(`master ${host}`), 20000, 'the -M of the reconnect');
  await waitFor(() => pidsOf(w.env[key('FAKE_SSH_PID_LOG')]).length > before, 20000, 'the pid of the -M');
  const held = pidsOf(w.env[key('FAKE_SSH_PID_LOG')]).at(-1);
  const from = Date.now();
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  const ms = Date.now() - from;
  t.diagnostic(`a stop during the -M of a reconnect of ${name} took ${ms} ms, with reconnectStopMs 20000`);
  assert.ok(ms < 8000, `the stop took ${ms} ms`);
  assert.equal(alive(held), false, 'the -M is gone when start returns');
  assert.deepEqual(fs.readdirSync(w.socketDir), [], 'no socket file and no pid file');
  assert.deepEqual(await pending, { messages: [], result: { gone: 'closed' } });
  assert.deepEqual(events(w, count).filter((e) => e.startsWith('master ')), [`master ${host}`], 'no other ssh connection was started');
  return { run, first };
}

test('a stop during the reconnect of an ssh target ends its ssh at once, and nothing is left', LIMIT, async (t) => {
  const w = await world({ ssh: true, limits: { reconnectStopMs: 20000 } });
  const { run } = await stopDuringMaster(w, 'web1', 'web1.example.com', t);
  // The open that the stop ended failed: it counts as a late open, with no line and no audit entry after CLOSING.
  assert.deepEqual(afterClosing(w, run, 'web1'), { lines: [], entries: [] });
  assert.match(run.proc.stderr.text, /CLOSED[^\n]*\n$/);
});

test('a stop during the -M of a shared connection that a reconnect opens ends that ssh at once, and nothing is left', LIMIT, async (t) => {
  const w = await world({ limits: { reconnectStopMs: 20000 } });
  const { run, first } = await stopDuringMaster(w, 's1', 'bastion1', t);
  assert.deepEqual(afterClosing(w, run, 's1'), { lines: [], entries: [] });
  await nothingLeft(w, [first]);
});

// Two reconnects meet at the shared connection: s1 takes its value from a credential command that is held, while the
// shared connection is killed and a reconnect of s2 starts a new -M that is held too. Once the command of s1 ends,
// its open asks for the shared connection and gets the -M of s2. A stop then ends that -M: the open of s1 fails with
// stopped in its tunnel step, which is a late open as well, with no line and no audit entry after CLOSING.
test('a stop while a reconnect waits in its tunnel step for the -M that another reconnect started: no line of it after CLOSING', LIMIT, async () => {
  const w = await world({ limits: { reconnectStopMs: 20000 } });
  const file = path.join(w.env[CONFIG_KEY], 'inventory.json');
  const inventory = JSON.parse(fs.readFileSync(file, 'utf8'));
  inventory.tvs[0].tokenEnv = 'TVS_CMD_TOKEN';
  inventory.secrets = { TVS_CMD_TOKEN: { command: [process.execPath, fakeSecretCmd] } };
  fs.writeFileSync(file, JSON.stringify(inventory));
  const held = path.join(w.base, 'command-wait');
  const pidFile = path.join(w.base, 'command-pid');
  waitFiles.add(held);
  Object.assign(w.env, {
    FAKE_SECRET_OUT: Buffer.from('cmd-value-Tq8').toString('base64'), FAKE_SECRET_WAIT_FILE: held, FAKE_SECRET_PID_FILE: pidFile,
  });
  const run = begin(w);
  await readyAll(run, w);
  fs.rmSync(pidFile);
  fs.writeFileSync(held, '');
  const first = reconnect(w, 's1');
  await waitFor(() => fs.existsSync(pidFile), 20000, 'the command of s1 at the reconnect');
  const command = Number(fs.readFileSync(pidFile, 'utf8'));
  const old = killMaster(w);
  fs.writeFileSync(w.files.master, '');
  const count = events(w).length;
  const second = reconnect(w, 's2');
  await waitFor(() => bastion(w, count).includes('master bastion1'), 20000, 'the -M of the reconnect of s2');
  fs.rmSync(held);
  await waitFor(() => !alive(command), 20000, 'the command of s1 to end');
  // The open of s1 goes on from the value to the shared connection within this time.
  await new Promise((resolve) => { setTimeout(resolve, 300); });
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  for (const pending of [first, second]) assert.deepEqual(await pending, { messages: [], result: { gone: 'closed' } });
  for (const name of ['s1', 's2']) assert.deepEqual(afterClosing(w, run, name), { lines: [], entries: [] }, name);
  assert.match(run.proc.stderr.text, /CLOSED[^\n]*\n$/);
  await nothingLeft(w, [old, ...pidsOf(w.env[key('FAKE_SSH_PID_LOG')])]);
});

// The begin of start is as before: a stop while an ssh -M connects waits for it.
for (const [what, ssh, host] of [['an ssh target', true, 'web1.example.com'], ['a shared connection', false, 'bastion1']]) {
  test(`at the begin of start, a stop during the -M of ${what} waits for that ssh, as before`, LIMIT, async () => {
    const w = await world({ ssh });
    fs.writeFileSync(w.files.master, '');
    const run = begin(w);
    await waitFor(() => events(w).includes(`master ${host}`), 20000, 'the -M at the begin');
    await waitFor(() => pidsOf(w.env[key('FAKE_SSH_PID_LOG')]).length > 0, 20000, 'the pid of the -M');
    const [held] = pidsOf(w.env[key('FAKE_SSH_PID_LOG')]);
    run.proc.emit('SIGINT');
    let ended = false;
    run.done.then(() => { ended = true; });
    await new Promise((resolve) => { setTimeout(resolve, 500); });
    assert.equal(ended, false, 'the stop waits for the ssh');
    assert.ok(alive(held), 'the ssh was not ended');
    fs.rmSync(w.files.master);
    await run.done;
    const masters = events(w).filter((e) => e.startsWith('master '));
    assert.deepEqual(masters, [`master ${host}`]);
    await waitFor(() => !alive(held), 10000, 'the -M to end');
    await waitFor(() => fs.readdirSync(w.socketDir).length === 0, 10000, 'the socket folder to be empty');
  });
}

test('a stop during the route step of a reconnect: the target is not opened, and no line or audit entry of it comes after CLOSING', LIMIT, async () => {
  const w = await world({ limits: { reconnectStopMs: 20000 } });
  const run = begin(w);
  await readyAll(run, w);
  const first = killMaster(w);
  fs.writeFileSync(w.files.master, '');
  const count = events(w).length;
  const pending = reconnect(w, 's1');
  await waitFor(() => bastion(w, count).includes('master bastion1'), 20000, 'the -M of the reconnect');
  run.proc.emit('SIGINT');
  await waitFor(() => fs.readFileSync(w.auditLog, 'utf8').includes('"session_closing"'), 20000, 'the stop to begin');
  fs.rmSync(w.files.master);
  assert.equal(await run.done, 0);
  assert.deepEqual(await pending, { messages: [], result: { gone: 'closed' } });
  const audit = fs.readFileSync(w.auditLog, 'utf8').trim().split('\n').map((line) => JSON.parse(line));
  const closing = audit.findIndex((e) => e.event === 'session_closing');
  assert.deepEqual(audit.slice(closing).filter((e) => e.target === 's1').map((e) => e.event), []);
  const err = run.proc.stderr.text;
  assert.equal(/s1 +OPENING/.test(err.slice(err.indexOf('CLOSING'))), false, String(err.slice(err.indexOf('CLOSING'))));
  assert.equal(events(w, count).includes('tvs tunnelTo s1'), false);
  await nothingLeft(w, [first, ...pidsOf(w.env[key('FAKE_SSH_PID_LOG')])]);
});

// The words of every -M, and the two variables that say how ssh may ask a question, as the fake saw them.
function mastersSeen(w) {
  return fs.readFileSync(w.env[key('FAKE_SSH_ENV_LOG')], 'utf8').trim().split('\n').map((line) => JSON.parse(line))
    .filter(({ argv }) => argv.includes('-M'))
    .map(({ argv, env }) => ({ argv, askpass: env.SSH_ASKPASS ?? null, require: env.SSH_ASKPASS_REQUIRE ?? null }));
}

const OPTIONS = ['Port=2222', 'ProxyJump=hop1.example.com'];
const JUMPS = ['ssh inner1.example.com'];
for (const [what, ssh, extra] of [
  ['a shared connection', false, {}],
  ['a shared connection with options and jumps', false, { options: OPTIONS, jumps: JUMPS }],
  ['an ssh target', true, {}],
  ['an ssh target with options and jumps', true, { options: OPTIONS, jumps: JUMPS }],
]) {
  test(`the -M of a reconnect of ${what} cannot ask a question, and the -M at the begin of start is as before`, LIMIT, async () => {
    const w = await world({ ssh, ...(ssh ? { target: extra } : { route: extra }) });
    w.env[key('FAKE_SSH_ENV_LOG')] = path.join(w.base, 'env.log');
    const host = ssh ? 'web1.example.com' : 'bastion1';
    const name = ssh ? 'web1' : 's1';
    const run = begin(w);
    await readyAll(run, w);
    const [first] = mastersSeen(w).filter(({ argv }) => argv.at(-1) === host);
    const socket = first.argv[first.argv.indexOf('-o') + 1].slice('ControlPath='.length);
    // At the begin: the words of masterArgs as before, and the environment of start.
    assert.deepEqual(first.argv, masterArgs(socket, host, [], { options: extra.options }));
    assert.equal(first.argv.includes('BatchMode=yes'), false);
    assert.deepEqual([first.askpass, first.require], [w.env.SSH_ASKPASS ?? null, w.env.SSH_ASKPASS_REQUIRE ?? null]);
    if (!ssh) killMaster(w);
    const count = mastersSeen(w).length;
    assert.equal((await reconnect(w, name)).result.end, 0);
    const again = mastersSeen(w).slice(count);
    assert.equal(again.length, 1);
    // At the reconnect: -o BatchMode=yes first, before every -o of options, and every other word as at the begin.
    assert.deepEqual(again[0].argv, [...first.argv.slice(0, 3), '-o', 'BatchMode=yes', ...first.argv.slice(3)]);
    assert.equal(again[0].argv.indexOf('-o'), again[0].argv.indexOf('BatchMode=yes') - 1);
    for (const option of extra.options ?? []) assert.ok(again[0].argv.indexOf(option) > again[0].argv.indexOf('BatchMode=yes'));
    assert.deepEqual([again[0].askpass, again[0].require], ['/usr/bin/false', 'force']);
    assert.equal(await stopWith(run), 0);
  });
}

test('options cannot switch BatchMode off: the setting is refused in the inventory', () => {
  for (const where of ['ssh web1: options', 'tvs s1: tunnel.options']) {
    assert.throws(() => checkSshOptions(['BatchMode=no'], where), /BatchMode/i);
  }
});
