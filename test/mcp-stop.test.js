import test, { afterEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { EventEmitter } from 'node:events';
import { PassThrough, Writable } from 'node:stream';
import { fileURLToPath } from 'node:url';
import { serveAll } from '../src/server/mcp-all.js';
import { serve } from '../src/server/mcp.js';
import { PROJECT_KEY } from '../src/inventory/paths.js';
import {
  SESSION_FILE, clearSession, processStartTime, writeSession,
} from '../src/server/session.js';
import { callTool } from '../src/server/tools.js';
import { alive, waitFor } from './start-helpers.js';
import { tempDir } from './temp.js';

// What ends a program that runs in ksproxy mcp: a signal, a client that is gone, and the end of its session. The
// sessions are written by hand, live with the pid of this process. Each program writes its pid once it runs.

const BIN = fileURLToPath(new URL('../bin/ksproxy.js', import.meta.url));
const fixture = (name) => fileURLToPath(new URL(`./fixtures/${name}`, import.meta.url));
const key = (...words) => ['KSPROXY', ...words].join('_');
const OWN_START = processStartTime(process.pid);
const SIGNALS = { SIGTERM: 143, SIGINT: 130, SIGHUP: 129 };
const DEADLINE = 20000;
const STOPPED = 'the session stopped during the call';

// The pid files and the real processes of the running test: what still runs afterwards is ended.
const worlds = [];
const children = [];
afterEach(async () => {
  for (const { child, exit } of children.splice(0)) {
    child.kill('SIGKILL');
    await exit;
  }
  for (const w of worlds.splice(0)) {
    for (const pid of w.pids()) if (alive(pid)) process.kill(pid, 'SIGKILL');
  }
});

// The call of each kind that runs in ksproxy mcp: its tool, its arguments, and the command as the log keeps it.
const CALLS = {
  local: {
    tool: 'local_exec', args: { target: 'infra', command: 'stall' }, detail: { command: 'stall' }, word: 'local infra',
  },
  ssh: {
    tool: 'ssh_exec', args: { server: 'web1', command: 'slow' }, detail: { command: 'slow' }, word: 'ssh web1',
  },
  kubectl: {
    tool: 'kubectl', args: { cluster: 'db1', args: ['get', 'pods'] }, detail: { args: ['get', 'pods'] }, word: 'kube db1',
  },
};

function world() {
  const base = fs.realpathSync(tempDir('ks-stop-'));
  const bin = path.join(base, 'bin');
  const folder = path.join(base, 'folder');
  const state = path.join(base, 'st');
  for (const made of [bin, folder, path.join(base, 'cfg'), path.join(state, 'logs'), path.join(state, 's')]) fs.mkdirSync(made, { recursive: true });
  const pidFile = path.join(base, 'pids');
  fs.writeFileSync(path.join(bin, 'stall'), `#!/bin/sh\necho $$ >> "${pidFile}"\nexec sleep 600\n`, { mode: 0o755 });
  const env = {
    ...process.env,
    HOME: path.join(base, 'home'),
    [key('STATE', 'DIR')]: state,
    [key('CONFIG', 'DIR')]: path.join(base, 'cfg'),
    [key('SSH')]: fixture('fake-ssh.js'),
    [key('KUBECTL')]: fixture('fake-kubectl.js'),
    [key('FAKE', 'SSH', 'PID', 'LOG')]: pidFile,
    [key('FAKE', 'KUBECTL', 'PID', 'LOG')]: pidFile,
  };
  delete env[PROJECT_KEY];
  const dir = path.join(state, 'session');
  const session = {
    version: 1,
    pid: process.pid,
    startedAt: '2026-12-22T08:00:00.000Z',
    callGo: true,
    ...(OWN_START === null ? {} : { processStartedAt: OWN_START }),
    targets: [
      {
        kind: 'local', name: 'infra', description: '', allow: ['stall', 'sleep *'], cwd: folder, path: `${bin}:/usr/bin:/bin`, protected: [], state: 'up',
      },
      {
        kind: 'ssh', name: 'web1', description: '', allow: ['slow'], host: 'web1.example.com', socket: path.join(base, 'sock'), state: 'up',
      },
      {
        kind: 'kubernetes', name: 'db1', description: '', allow: ['get pods'], proxyPort: 1, state: 'up',
      },
    ],
  };
  const w = {
    base,
    env,
    dir,
    state,
    session,
    live: (changes = {}) => writeSession(dir, { ...session, ...changes }),
    stop: () => clearSession(dir),
    pids: () => (fs.existsSync(pidFile) ? fs.readFileSync(pidFile, 'utf8').split('\n').filter(Boolean).map(Number) : []),
    async started(count = 1) {
      await waitFor(() => w.pids().length >= count, DEADLINE, 'the program to start');
      return w.pids()[count - 1];
    },
    log() {
      const file = path.join(state, 'logs', 'audit.log');
      return fs.existsSync(file) ? fs.readFileSync(file, 'utf8').trim().split('\n').map((line) => JSON.parse(line)) : [];
    },
    ends: () => w.log().filter((e) => e.event === 'call'),
  };
  w.live();
  worlds.push(w);
  return w;
}

const request = (id, method, params) => ({
  jsonrpc: '2.0', id, method, params,
});
const callOf = (id, kind) => request(id, 'tools/call', { name: CALLS[kind].tool, arguments: CALLS[kind].args });
const sleep = (id, seconds) => request(id, 'tools/call', { name: 'local_exec', arguments: { target: 'infra', command: `sleep ${seconds}` } });
const textOf = (answer) => answer.result.content[0].text;
const linesOf = (messages) => messages.map((message) => `${JSON.stringify(message)}\n`).join('');

// The command as an agent starts it, with pipes.
function agent(w) {
  const child = spawn(process.execPath, ['--disable-sigusr1', BIN, 'mcp'], { env: w.env, stdio: ['pipe', 'pipe', 'pipe'] });
  child.stdin.on('error', () => {});
  const a = {
    child,
    stdout: '',
    stderr: '',
    exit: new Promise((resolve) => { child.on('exit', (code, signal) => resolve([code, signal])); }),
    send: (...messages) => child.stdin.write(linesOf(messages)),
    answers: () => a.stdout.split('\n').slice(0, -1).map((line) => JSON.parse(line)),
    async answer(id) {
      await waitFor(() => a.answers().some((answer) => answer.id === id), DEADLINE, `the answer ${id}: ${a.stderr}`);
      return a.answers().find((answer) => answer.id === id);
    },
  };
  child.stdout.setEncoding('utf8');
  child.stdout.on('data', (chunk) => { a.stdout += chunk; });
  child.stderr.on('data', (chunk) => { a.stderr += chunk; });
  children.push(a);
  return a;
}

// serve on streams and signals of the test. No listener may be left once it is done.
function served(w, serving = serve) {
  const input = new PassThrough();
  const output = new PassThrough();
  const signals = new EventEmitter();
  let written = '';
  output.on('data', (chunk) => { written += chunk; });
  const count = () => [...Object.keys(SIGNALS).map((name) => signals.listenerCount(name)), output.listenerCount('error')];
  const before = count();
  const s = {
    input,
    output,
    signals,
    code: undefined,
    send: (...messages) => input.write(linesOf(messages)),
    answers: () => written.split('\n').slice(0, -1).map((line) => JSON.parse(line)),
    async answer(id) {
      await waitFor(() => s.answers().some((answer) => answer.id === id), DEADLINE, `the answer ${id}`);
      return s.answers().find((answer) => answer.id === id);
    },
  };
  s.done = serving({
    input, output, env: w.env, signals,
  }).then((code) => {
    s.code = code;
    assert.deepEqual(count(), before, 'no listener is left');
    return code;
  });
  return s;
}
const turn = () => new Promise((resolve) => { setImmediate(resolve); });

for (const [signal, code] of Object.entries(SIGNALS)) {
  for (const kind of Object.keys(CALLS)) {
    test(`ksproxy mcp that gets ${signal} during a ${kind} call ends the program, logs the end and exits with ${code}`, async () => {
      const w = world();
      const a = agent(w);
      a.send(callOf(1, kind), callOf(2, kind));
      const pid = await w.started();
      a.child.kill(signal);
      assert.deepEqual(await a.exit, [code, null], a.stderr);
      assert.equal(alive(pid), false);
      assert.equal(w.pids().length, 1, 'the call behind it never started');
      const [end, ...more] = w.ends();
      assert.deepEqual(more, []);
      assert.deepEqual({ ...end, ...CALLS[kind].detail }, end);
      assert.equal(end.decision, 'allowed');
      assert.equal(end.exitCode, null);
      assert.equal(a.stdout, '');
      assert.equal(a.stderr, '');
    });
  }
}

test('a signal while no call runs ends ksproxy mcp with its code, with the input still open', async () => {
  const w = world();
  const a = agent(w);
  a.send(request(1, 'ping'));
  await a.answer(1);
  a.child.kill('SIGTERM');
  assert.deepEqual(await a.exit, [143, null], a.stderr);
});

test('a second signal does not wait for the call to end, and the code is that of the first', async () => {
  const w = world();
  const s = served(w);
  s.send(callOf(1, 'local'));
  const pid = await w.started();
  s.signals.emit('SIGHUP');
  s.signals.emit('SIGTERM');
  await turn();
  assert.equal(s.code, 129);
  assert.deepEqual(w.ends(), [], 'it did not wait for the end');
  await waitFor(() => w.ends().length === 1, DEADLINE, 'the end in the log');
  assert.equal(alive(pid), false);
});

test('serve takes the signals of its process when it is given none, and leaves no listener', async () => {
  const w = world();
  const count = () => Object.keys(SIGNALS).map((name) => process.listenerCount(name));
  const before = count();
  const input = new PassThrough();
  const done = serve({ input, output: new PassThrough(), env: w.env });
  assert.deepEqual(count(), before.map((n) => n + 1));
  input.end();
  assert.equal(await done, 0);
  assert.deepEqual(count(), before);
});

test('a client whose output fails ends the program of the running call, and no waiting call starts', async () => {
  const w = world();
  const s = served(w);
  s.send(callOf(1, 'local'), callOf(2, 'local'));
  const pid = await w.started();
  s.output.destroy(new Error('write EPIPE'));
  assert.equal(await s.done, 0);
  assert.equal(alive(pid), false);
  assert.equal(w.pids().length, 1);
  assert.equal(w.ends().length, 1);
});

test('a client whose input fails ends the program of the running call', async () => {
  const w = world();
  const s = served(w);
  s.send(callOf(1, 'local'));
  const pid = await w.started();
  s.input.destroy(new Error('read EIO'));
  assert.equal(await s.done, 0);
  assert.equal(alive(pid), false);
  assert.equal(w.ends().length, 1);
});

test('a real ksproxy mcp whose client is gone at an answer starts no further call and ends with 0', async () => {
  const w = world();
  const a = agent(w);
  a.child.stdout.destroy();
  a.send(request(1, 'ping'), callOf(2, 'local'));
  assert.deepEqual(await a.exit, [0, null], a.stderr);
  assert.deepEqual(w.pids(), []);
  assert.equal(a.stderr, '');
});

test('at the end of the input every call that was read is answered, and the exit code is 0', async () => {
  const w = world();
  const a = agent(w);
  a.child.stdin.end(linesOf([sleep(1, '0.2'), sleep(2, '0.1')]));
  assert.deepEqual(await a.exit, [0, null], a.stderr);
  assert.deepEqual(a.answers().map((answer) => [answer.id, textOf(answer)]), [[1, 'exit code: 0'], [2, 'exit code: 0']]);
  assert.deepEqual(w.ends().map((end) => end.exitCode), [0, 0]);
});

test('a signal ends the wait for the reviewer of ksproxy start', async (t) => {
  const w = world();
  w.live({ targets: [{ ...w.session.targets[0], review: true, programs: ['touch'] }] });
  // A stand-in for the review socket of start, which reads and never answers.
  const held = [];
  const silent = net.createServer((conn) => conn.once('data', () => held.push(conn))).listen(path.join(w.state, 's', 'review-sock'));
  await new Promise((resolve) => { silent.on('listening', resolve); });
  t.after(() => {
    for (const conn of held) conn.destroy();
    silent.close();
  });
  const s = served(w);
  s.send(request(1, 'tools/call', { name: 'local_exec', arguments: { target: 'infra', command: 'touch made.txt' } }));
  await waitFor(() => held.length === 1, DEADLINE, 'the review');
  s.signals.emit('SIGINT');
  assert.equal(await s.done, 130);
  assert.deepEqual(w.ends().map((end) => [end.decision, end.short]), [['refused', 'review not available']]);
});

// Each way that the session of a call stops running, and the kind of the call.
const ENDS = [
  ['is stopped', 'local', (w) => w.stop()],
  ['is stopped', 'ssh', (w) => w.stop()],
  ['is stopped', 'kubectl', (w) => w.stop()],
  ['gives way to one that began later', 'local', (w) => w.live({ startedAt: '2026-12-22T09:00:00.000Z' })],
  ['gives way to one of a process with another start time', 'local', (w) => w.live({ processStartedAt: 1 })],
  ['gives way to one of another process', 'local', (w) => w.live({ pid: process.ppid })],
];

for (const [how, kind, end] of ENDS) {
  test(`a ${kind} call whose session ${how} ends within about 2 seconds, and the agent is told`, async () => {
    const w = world();
    const s = served(w);
    s.send(callOf(1, kind));
    const pid = await w.started();
    const from = Date.now();
    end(w);
    const answer = await s.answer(1);
    assert.ok(Date.now() - from < 5000, `${Date.now() - from} ms`);
    assert.equal(textOf(answer), `REFUSED (${CALLS[kind].word}): ${STOPPED}`);
    assert.equal(answer.result.isError, true);
    assert.equal(alive(pid), false);
    const [logged, ...more] = w.ends();
    assert.deepEqual(more, []);
    assert.deepEqual([logged.decision, logged.short, logged.reason, logged.callId.length], ['refused', 'session stopped', STOPPED, 16]);
    s.input.end();
    assert.equal(await s.done, 0);
  });
}

test('a call of ksproxy mcp --all-projects ends with its session too', async () => {
  const w = world();
  const s = served(w, serveAll);
  s.send(request(1, 'tools/call', { name: 'local_exec', arguments: { target: 'default/infra', command: 'stall' } }));
  const pid = await w.started();
  w.stop();
  assert.equal(textOf(await s.answer(1)), `REFUSED (local default/infra): ${STOPPED}`);
  assert.equal(alive(pid), false);
  s.input.end();
  assert.equal(await s.done, 0);
});

test('a session file that is written again for the same session ends no call', async () => {
  const w = world();
  const s = served(w);
  s.send(sleep(1, '1.5'));
  await waitFor(() => w.log().some((e) => e.event === 'call_start'), DEADLINE, 'the call to start');
  w.live({ targets: [w.session.targets[0]] });
  assert.equal(textOf(await s.answer(1)), 'exit code: 0');
  s.input.end();
  assert.equal(await s.done, 0);
});

// Each way that session.json cannot be read for a while, though the start of the session runs.
const UNREADABLE = [
  ['cannot be read', (file) => fs.mkdirSync(file)],
  ['is no JSON', (file) => fs.writeFileSync(file, '{"pid":')],
];

for (const [how, spoil] of UNREADABLE) {
  test(`a session file that ${how} ends no call while the start of the session runs`, async () => {
    const w = world();
    const done = callTool('local_exec', { target: 'infra', command: 'sleep 2.5' }, w.env, { watchSession: true });
    await waitFor(() => w.log().length === 1, DEADLINE, 'the call to start');
    w.stop();
    spoil(path.join(w.dir, SESSION_FILE));
    assert.deepEqual(await done, { text: 'exit code: 0', isError: false });
  });
}

// A start that was killed with SIGKILL leaves its session file behind.
for (const [how, spoil] of [['is left as it was', () => {}], ...UNREADABLE]) {
  test(`a call ends when the process of its session is killed and the session file ${how}`, async (t) => {
    const w = world();
    const start = spawn('sleep', ['600']);
    const gone = new Promise((resolve) => { start.on('exit', resolve); });
    t.after(() => start.kill('SIGKILL'));
    w.live({ pid: start.pid, processStartedAt: undefined });
    const s = served(w);
    s.send(callOf(1, 'local'));
    const pid = await w.started();
    if (how !== 'is left as it was') {
      w.stop();
      spoil(path.join(w.dir, SESSION_FILE));
    }
    start.kill('SIGKILL');
    await gone;
    assert.equal(textOf(await s.answer(1)), `REFUSED (local infra): ${STOPPED}`);
    assert.equal(alive(pid), false);
    s.input.end();
    assert.equal(await s.done, 0);
  });
}

test('at the end of the input serve ends only once the output has taken every answer', async () => {
  const w = world();
  const input = new PassThrough();
  // An output that takes a write only when the test says so.
  const taken = [];
  const held = [];
  const output = new Writable({
    write(chunk, encoding, done) {
      held.push(() => {
        taken.push(JSON.parse(String(chunk)).id);
        done();
      });
    },
  });
  let ended = false;
  const done = serve({
    input, output, env: w.env, signals: new EventEmitter(),
  }).then((code) => {
    ended = true;
    return code;
  });
  input.end(linesOf([request(1, 'ping'), request(2, 'ping')]));
  for (const count of [1, 2]) {
    await waitFor(() => held.length === count, DEADLINE, `write ${count}`);
    for (let i = 0; i < 20; i += 1) await turn();
    assert.equal(ended, false, `serve ended before write ${count} was taken`);
    held[count - 1]();
  }
  assert.equal(await done, 0);
  assert.deepEqual(taken, [1, 2]);
});

test('a call that is not one of ksproxy mcp, as one of the network listener, goes on when the session ends', async () => {
  const w = world();
  const done = callTool('local_exec', { target: 'infra', command: 'sleep 1.5' }, w.env);
  await waitFor(() => w.log().length === 1, DEADLINE, 'the call to start');
  w.stop();
  assert.deepEqual(await done, { text: 'exit code: 0', isError: false });
});

test('the look at the session never keeps the process alive and is gone after the call', async (t) => {
  const w = world();
  const made = t.mock.method(globalThis, 'setInterval');
  const cleared = t.mock.method(globalThis, 'clearInterval');
  const answer = await callTool('local_exec', { target: 'infra', command: 'sleep 0.1' }, w.env, { watchSession: true });
  assert.equal(answer.text, 'exit code: 0');
  const [timer, ...more] = made.mock.calls.filter((call) => call.arguments[1] === 1000).map((call) => call.result);
  assert.deepEqual(more, []);
  assert.equal(timer.hasRef(), false);
  assert.ok(cleared.mock.calls.some((call) => call.arguments[0] === timer));
});
