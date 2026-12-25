import test, { after, afterEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import childProcess, { execFileSync, spawn, spawnSync } from 'node:child_process';
import { EventEmitter } from 'node:events';
import { syncBuiltinESMExports } from 'node:module';
import { PassThrough, Writable } from 'node:stream';
import { fileURLToPath } from 'node:url';
import { allProjects } from '../src/inventory/all-projects.js';
import { startCallServer } from '../src/server/broker.js';
import { serveAll } from '../src/server/mcp-all.js';
import { PROJECT_KEY } from '../src/inventory/paths.js';
import { clearSession, processStartTime, writeSession } from '../src/server/session.js';
import {
  alive, cleanupAll, launch, makeWorld, ready, stopWith, waitFor,
} from './start-helpers.js';
import { tempDir } from './temp.js';

// The loop of ksproxy mcp --all-projects, with sessions written by hand: every one is live with the pid of this process.
// The programs of the calls are gate NAME, which says that it runs and then waits until the test opens its gate, so a test
// always knows which programs run. Nothing here waits for a fixed time.

const BIN = fileURLToPath(new URL('../bin/ksproxy.js', import.meta.url));
const STATE_KEY = ['KSPROXY', 'STATE', 'DIR'].join('_');
const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const SSH_KEY = ['KSPROXY', 'SSH'].join('_');
const OWN_START = processStartTime(process.pid);
const SIGNALS = { SIGTERM: 143, SIGINT: 130, SIGHUP: 129 };
const DEADLINE = 20000;
const FIXED = ['list_targets', 'ssh_exec', 'kubectl', 'local_exec'];

const closing = [];
after(async () => {
  for (const close of closing) await close();
  cleanupAll();
});

// The stand-in programs that the running test made, by the path of their file, and the real processes it started.
const standIns = [];
const agents = [];
function makeStandIn(file, text) {
  fs.writeFileSync(file, `#!/bin/sh\n${text}`, { mode: 0o755 });
  standIns.push(file);
  return file;
}
// The pids of the programs that run from these files. ps finds one too that its test never saw start.
const pidsOf = (files) => execFileSync('ps', ['-ww', '-axo', 'pid=,args='], { encoding: 'utf8' }).split('\n')
  .filter((line) => files.some((file) => line.includes(file))).map((line) => Number.parseInt(line, 10));

// A test that fails or times out can leave programs that wait for a gate which nobody opens any more: they are ended
// here. First nothing can start another one: the real processes are stopped, and the files are removed, as a server of
// the failed test may still run the call that waits behind a program. This comes after the checks of the test itself, and
// a test that passed and still left a program fails here.
afterEach(async (t) => {
  for (const { child, exit } of agents.splice(0)) {
    child.kill('SIGKILL');
    await exit;
  }
  const files = standIns.splice(0);
  for (const file of files) fs.rmSync(file, { force: true });
  const left = pidsOf(files);
  for (const pid of left) {
    try {
      process.kill(pid, 'SIGKILL');
    } catch {
      // it has ended meanwhile
    }
  }
  await waitFor(() => pidsOf(files).length === 0, DEADLINE, 'the stand-in programs to end');
  if (t.passed) assert.deepEqual(left, [], 'the test passed, but left programs running');
});

// A gate is a named pipe: the program reads a line from it, and is held until the test writes one.
function makeGate(dir, name) {
  const file = path.join(dir, name);
  assert.equal(spawnSync('mkfifo', [`${file}.gate`]).status, 0);
  return {
    ran: () => fs.existsSync(`${file}.pid`),
    started: () => waitFor(() => fs.existsSync(`${file}.pid`), DEADLINE, `the program of gate ${name}`),
    pid: () => Number(fs.readFileSync(`${file}.pid`, 'utf8')),
    open: () => fs.promises.writeFile(`${file}.gate`, 'is open\n'),
  };
}
const GATE = (file) => `echo $$ > "${file}.new"\nmv "${file}.new" "${file}.pid"\nread -r line < "${file}.gate"\n`;

// A state and a config folder of their own, with the projects given running. Each has a local target infra, whose folder
// holds its gates and who.txt. Two programs of one folder at the same time would say overlap.
function world(projects = ['shop', 'ops']) {
  const base = fs.realpathSync(tempDir('ks-loop-'));
  const bin = path.join(base, 'bin');
  for (const folder of [bin, path.join(base, 'cfg', 'projects')]) fs.mkdirSync(folder, { recursive: true });
  makeStandIn(path.join(bin, 'gate'), `mkdir busy || echo overlap\n${GATE('$1')}rmdir busy\necho "$1 $line"\n`);
  const env = {
    ...process.env, HOME: path.join(base, 'home'), [STATE_KEY]: path.join(base, 'st'), [CONFIG_KEY]: path.join(base, 'cfg'),
  };
  delete env[PROJECT_KEY];
  const stateOf = (project) => (project === 'default' ? path.join(base, 'st') : path.join(base, 'st', 'p', project));
  const folderOf = (project) => path.join(base, `folder-${project}`);
  const w = {
    base,
    env,
    stateOf,
    folderOf,
    inventory(project, inventory) {
      const file = project === 'default' ? path.join(base, 'cfg', 'inventory.json') : path.join(base, 'cfg', 'projects', `${project}.json`);
      fs.writeFileSync(file, JSON.stringify(inventory));
    },
    live(project, extra = []) {
      for (const folder of [folderOf(project), path.join(stateOf(project), 'logs'), path.join(stateOf(project), 's')]) fs.mkdirSync(folder, { recursive: true });
      fs.writeFileSync(path.join(folderOf(project), 'who.txt'), `files of ${project}\n`);
      writeSession(path.join(stateOf(project), 'session'), {
        version: 1,
        pid: process.pid,
        startedAt: '2026-12-13T08:00:00.000Z',
        callGo: true,
        ...(OWN_START === null ? {} : { processStartedAt: OWN_START }),
        targets: [{
          kind: 'local', name: 'infra', description: '', allow: ['gate *', 'cat *'], cwd: folderOf(project), path: `${bin}:/usr/bin:/bin`, protected: [], state: 'up',
        }, ...extra],
      });
    },
    stop: (project) => clearSession(path.join(stateOf(project), 'session')),
    gate: (project, name) => makeGate(folderOf(project), name),
    log(project) {
      const file = path.join(stateOf(project), 'logs', 'audit.log');
      return fs.existsSync(file) ? fs.readFileSync(file, 'utf8').trim().split('\n').map((line) => JSON.parse(line)) : [];
    },
    // Each entry of a call in the log: the event, the command, and how it ended.
    calls: (project) => w.log(project).filter((e) => e.event !== 'list').map((e) => [e.event, e.command, ...(e.event === 'call' ? [e.decision, e.exitCode] : [])]),
  };
  for (const project of projects) w.live(project);
  return w;
}

// An output that keeps what each write gave it. broken: the next write fails, as one to a pipe that nobody reads.
// holding: a write is kept waiting until release. onWrite is called while a line is written.
function makeOutput() {
  const writes = [];
  let held = null;
  const output = new Writable({
    write(chunk, encoding, done) {
      writes.push(String(chunk));
      output.onWrite();
      if (output.broken) done(new Error('write EPIPE'));
      else if (output.holding) held = done;
      else done();
    },
  });
  return Object.assign(output, {
    broken: false, holding: false, onWrite: () => {}, writes, release: () => held(),
  });
}

const request = (id, method, params) => ({
  jsonrpc: '2.0', id, method, params,
});
const toolCall = (id, name, args) => request(id, 'tools/call', { name, arguments: args });
const run = (id, target, command) => toolCall(id, 'local_exec', { target, command });
const cancel = (requestId) => ({ jsonrpc: '2.0', method: 'notifications/cancelled', params: { requestId, reason: 'not needed' } });
const textOf = (answer) => answer.result.content[0].text;
const said = (text) => `exit code: 0\n--- stdout ---\n${text}`;

// One server on streams of the test.
function serve(w, { output = makeOutput(), ...options } = {}) {
  const input = new PassThrough();
  const signals = new EventEmitter();
  const s = {
    input,
    output,
    signals,
    code: undefined,
    send: (...messages) => input.write(messages.map((message) => `${typeof message === 'string' ? message : JSON.stringify(message)}\n`).join('')),
    // Every write must be one whole line.
    answers: () => output.writes.map((text) => {
      assert.equal(text.indexOf('\n'), text.length - 1, text);
      return JSON.parse(text);
    }),
    ids: () => s.answers().map((answer) => answer.id),
    async answer(id) {
      await waitFor(() => s.ids().includes(id), DEADLINE, `the answer ${id}`);
      return s.answers().find((answer) => answer.id === id);
    },
    listeners: () => [
      ...Object.keys(SIGNALS).map((name) => signals.listenerCount(name)), output.listenerCount('error'),
      ...['data', 'end', 'error', 'keypress'].map((name) => input.listenerCount(name)),
    ],
  };
  const before = s.listeners();
  s.done = serveAll({
    input, output, env: w.env, signals, ...options,
  }).then((code) => {
    s.code = code;
    assert.deepEqual(s.listeners(), before, 'no listener is left');
    return code;
  });
  return s;
}
// A turn of the event loop, in which anything that is ready happens.
const turn = () => new Promise((resolve) => { setImmediate(resolve); });

test('a call that has not ended delays neither a call of another project, nor ping, tools/list and list_targets', async () => {
  const w = world(['shop', 'ops', 'default']);
  const [slow, other] = [w.gate('shop', 'a'), w.gate('ops', 'b')];
  const s = serve(w);
  s.send(run(1, 'shop/infra', 'gate a'));
  await slow.started();
  s.send(run(2, 'ops/infra', 'gate b'));
  await other.started();
  s.send(request(3, 'ping'), request(4, 'tools/list'), toolCall(5, 'list_targets'), run(6, 'default/infra', 'cat who.txt'), run(7, 'infra', 'gate a'));
  assert.deepEqual((await s.answer(3)).result, {});
  assert.deepEqual((await s.answer(4)).result.tools.map((tool) => tool.name), FIXED);
  assert.deepEqual(JSON.parse(textOf(await s.answer(5))).targets.map((target) => target.name), ['default/infra', 'ops/infra', 'shop/infra']);
  assert.equal(textOf(await s.answer(6)), said('files of default'));
  // A call that reaches no project does not wait for one either.
  assert.match(textOf(await s.answer(7)), /^invalid target: /);
  assert.deepEqual([1, 2].filter((id) => s.ids().includes(id)), [], 'both programs still run');
  await other.open();
  assert.equal(textOf(await s.answer(2)), said('b is open'));
  assert.ok(!s.ids().includes(1));
  await slow.open();
  assert.equal(textOf(await s.answer(1)), said('a is open'));
  s.input.end();
  assert.equal(await s.done, 0);
});

test('the calls of one project run one after the other, and are answered in the order they came', async () => {
  const w = world();
  const gates = ['a', 'b', 'c'].map((name) => w.gate('shop', name));
  const s = serve(w);
  // The third one is refused, which takes no time: it still waits for its turn.
  s.send(run(1, 'shop/infra', 'gate a'), run(2, 'shop/infra', 'gate b'), run(3, 'shop/infra', 'ls'), run('4', 'shop/infra', 'gate c'), run(5, 'ops/infra', 'cat who.txt'));
  await gates[0].started();
  await s.answer(5);
  assert.deepEqual(gates.map((gate) => gate.ran()), [true, false, false]);
  assert.deepEqual(w.calls('shop'), [['call_start', 'gate a']], 'a call that waits is not in the log');
  await gates[0].open();
  await gates[1].started();
  // The next program starts only once the answer before it is written.
  assert.deepEqual(s.ids(), [5, 1]);
  assert.equal(gates[2].ran(), false);
  await gates[1].open();
  await gates[2].started();
  assert.deepEqual(s.ids(), [5, 1, 2, 3]);
  await gates[2].open();
  await s.answer('4');
  assert.deepEqual(s.answers().filter((answer) => answer.id !== 5).map((answer) => textOf(answer).split('\n').at(-1).split(':')[0]), [
    'a is open', 'b is open', 'REFUSED (local shop/infra)', 'c is open',
  ]);
  assert.ok(!s.output.writes.join('').includes('overlap'));
  // The project has no call any more: the next one starts at once.
  s.send(run(6, 'shop/infra', 'cat who.txt'));
  assert.equal(textOf(await s.answer(6)), said('files of shop'));
  s.input.end();
  assert.equal(await s.done, 0);
});

// Two projects, shop with an ssh target. Its state is asked of a program that waits for its gate, so list_targets is
// held. runs is how many of these programs were started.
function heldList() {
  const w = world();
  w.live('shop', [{
    kind: 'ssh', name: 'web1', description: '', allow: ['uptime'], host: 'web1.example.com', socket: path.join(w.base, 'sock'), state: 'up',
  }]);
  const file = path.join(w.base, 'check');
  w.env[SSH_KEY] = makeStandIn(path.join(w.base, 'bin', 'check'), `echo run >> "${file}.runs"\n${GATE(file)}`);
  return { w, gate: makeGate(w.base, 'check'), runs: () => fs.readFileSync(`${file}.runs`, 'utf8').trim().split('\n').length };
}

test('one list_targets runs at a time: another one waits for it, and nothing else does', async () => {
  const { w, gate, runs } = heldList();
  const s = serve(w);
  s.send(...[{}, { project: 'shop' }, {}, { project: 'No' }].map((args, i) => toolCall(i + 1, 'list_targets', args)));
  await gate.started();
  s.send(run(5, 'shop/infra', 'cat who.txt'), request(6, 'ping'), request(7, 'tools/list'), cancel(3));
  // A wrong argument is answered at once, and so are the messages that have nothing to do with the list.
  for (const id of [4, 5, 6, 7]) await s.answer(id);
  assert.equal(textOf(await s.answer(5)), said('files of shop'));
  assert.deepEqual([1, 2, 3].filter((id) => s.ids().includes(id)), []);
  assert.equal(runs(), 1, 'only the first one asks for the states');
  await gate.open();
  assert.deepEqual(JSON.parse(textOf(await s.answer(1))).targets.map((target) => target.name), ['ops/infra', 'shop/infra', 'shop/web1']);
  await gate.open();
  assert.deepEqual(JSON.parse(textOf(await s.answer(2))).targets.map((target) => target.name), ['shop/infra', 'shop/web1']);
  s.input.end();
  assert.equal(await s.done, 0);
  assert.ok(!s.ids().includes(3), 'the one that was cancelled while it waited');
  assert.equal(runs(), 2);
  assert.deepEqual(['shop', 'ops'].map((project) => w.log(project).filter((e) => e.event === 'list').length), [2, 1]);
});

test('a stop drops each list_targets that waits, and waits for the one that runs', async () => {
  const { w, gate, runs } = heldList();
  const s = serve(w);
  s.send(toolCall(1, 'list_targets'), toolCall(2, 'list_targets'), toolCall(3, 'list_targets'));
  await gate.started();
  s.signals.emit('SIGTERM');
  await turn();
  assert.equal(s.code, undefined);
  await gate.open();
  assert.equal(await s.done, 143);
  assert.equal(runs(), 1);
  assert.deepEqual(s.output.writes, []);
});

test('many list_targets at once do not make a real start refuse a call', async () => {
  const w = await makeWorld({ ssh: [] });
  const program = makeStandIn(path.join(w.base, 'report'), 'echo "report $1"\n');
  // start takes 64 connections at once, and the state of each of these targets is asked with one.
  fs.writeFileSync(path.join(w.env[CONFIG_KEY], 'inventory.json'), JSON.stringify({
    command: Array.from({ length: 24 }, (_, i) => ({ name: `r${i}`, program, allow: ['*'] })),
  }));
  const started = launch(w, { all: true });
  await ready(started);
  const a = agent(w);
  a.read();
  for (let round = 0; round < 3; round += 1) {
    const id = round * 10;
    const lists = [1, 2, 3, 4, 5, 6, 7, 8].map((n) => id + n);
    a.send(...lists.map((n) => toolCall(n, 'list_targets')), toolCall(id, 'command_exec', { target: 'default/r0', command: 'daily' }));
    assert.equal(textOf(await a.answer(id)), said('report daily'));
    for (const n of lists) {
      assert.deepEqual([...new Set(JSON.parse(textOf(await a.answer(n))).targets.map((target) => target.state))], ['up']);
    }
  }
  a.child.stdin.end();
  assert.deepEqual(await a.exit, [0, null]);
  assert.equal(await stopWith(started), 0);
});

test('a waiting call that is cancelled never starts and gets no answer; nothing else is cancelled', async () => {
  const w = world();
  const gates = Object.fromEntries(['a', 'b', 'c'].map((name) => [name, w.gate('shop', name)]));
  const s = serve(w);
  s.send(run(1, 'shop/infra', 'gate a'), run(2, 'shop/infra', 'gate b'), run('2', 'shop/infra', 'gate c'));
  await gates.a.started();
  // The running call, an id that nobody has, a request, which is no notification, another version and no id at all: each
  // cancels nothing. Then the number 2, which is another id than the text 2.
  s.send(cancel(1), cancel(9), { ...cancel('2'), id: 3 }, { ...cancel('2'), jsonrpc: '1.0' }, { ...cancel('2'), params: undefined }, cancel(2));
  assert.equal((await s.answer(3)).error.code, -32601);
  await gates.a.open();
  // The running call goes on and is answered.
  assert.equal(textOf(await s.answer(1)), said('a is open'));
  await gates.c.started();
  await gates.c.open();
  assert.equal(textOf(await s.answer('2')), said('c is open'));
  s.input.end();
  assert.equal(await s.done, 0);
  assert.equal(gates.b.ran(), false);
  assert.deepEqual(s.ids(), [3, null, 1, '2']);
  assert.deepEqual(w.calls('shop').map((entry) => entry[1]), ['gate a', 'gate a', 'gate c', 'gate c']);
});

test('a cancel reaches only the calls that came before it', async () => {
  const w = world();
  const gate = w.gate('shop', 'a');
  const s = serve(w);
  s.send(run(1, 'shop/infra', 'gate a'), cancel(2), run(2, 'shop/infra', 'cat who.txt'));
  await gate.started();
  await gate.open();
  assert.equal(textOf(await s.answer(2)), said('files of shop'));
  s.input.end();
  assert.equal(await s.done, 0);
});

test('the end of the input: the running call and the waiting one are answered, then it ends with 0', async () => {
  const w = world();
  const [first, second] = [w.gate('shop', 'a'), w.gate('shop', 'b')];
  const s = serve(w);
  // The last line has no newline.
  s.send(run(1, 'shop/infra', 'gate a'));
  s.input.end(JSON.stringify(run(2, 'shop/infra', 'gate b')));
  await first.started();
  await turn();
  assert.equal(s.code, undefined);
  await first.open();
  await second.started();
  assert.equal(s.code, undefined);
  await second.open();
  assert.equal(await s.done, 0);
  assert.deepEqual(s.answers().map((answer) => [answer.id, textOf(answer)]), [[1, said('a is open')], [2, said('b is open')]]);
});

test('at the end of the input it ends only when the output has taken every answer', async () => {
  const w = world();
  const s = serve(w);
  s.output.holding = true;
  s.send(request(1, 'ping'));
  s.input.end();
  await s.answer(1);
  await turn();
  assert.equal(s.code, undefined);
  s.output.release();
  assert.equal(await s.done, 0);
});

// Two programs run, of shop and of ops, and each project has one more call that waits.
async function busy(w, options) {
  const gates = ['shop', 'ops'].map((project) => [w.gate(project, 'a'), w.gate(project, 'b')]);
  const s = serve(w, options);
  s.send(run(1, 'shop/infra', 'gate a'), run(2, 'ops/infra', 'gate a'), run(3, 'shop/infra', 'gate b'), run(4, 'ops/infra', 'gate b'));
  for (const [running] of gates) await running.started();
  const pids = gates.map(([running]) => running.pid());
  assert.deepEqual(pids.map(alive), [true, true]);
  return { s, gates, pids };
}

// After the end: both programs are gone, each log has the end of its call, and nothing of the calls that waited.
function assertStopped(w, { s, gates, pids }) {
  assert.deepEqual(pids.map(alive), [false, false]);
  for (const project of ['shop', 'ops']) assert.deepEqual(w.calls(project), [['call_start', 'gate a'], ['call', 'gate a', 'allowed', null]]);
  assert.deepEqual(gates.map(([, waiting]) => waiting.ran()), [false, false]);
  assert.deepEqual(s.output.writes, []);
}

test('the output fails, so the client is gone: the programs are stopped, the waiting calls dropped, and it ends with 0', async () => {
  const w = world();
  const state = await busy(w);
  state.s.output.destroy(new Error('read ECONNRESET'));
  assert.equal(await state.s.done, 0);
  assertStopped(w, state);
});

test('an input that fails is a client that is gone too', async () => {
  const w = world();
  const state = await busy(w);
  state.s.input.destroy(new Error('read ECONNRESET'));
  assert.equal(await state.s.done, 0);
  assertStopped(w, state);
});

test('an answer that cannot be written is the last write, and stops the calls of every project', async () => {
  for (const break_ of [(output) => { output.broken = true; }, (output) => output.destroy()]) {
    const w = world(['shop', 'ops', 'default']);
    const { s, gates, pids } = await busy(w);
    break_(s.output);
    s.send(request(5, 'ping'), request(6, 'ping'), run(7, 'default/infra', 'gate never'));
    assert.equal(await s.done, 0);
    assert.deepEqual(pids.map(alive), [false, false]);
    for (const project of ['shop', 'ops']) assert.deepEqual(w.calls(project).at(-1), ['call', 'gate a', 'allowed', null]);
    assert.deepEqual(gates.map(([, waiting]) => waiting.ran()), [false, false]);
    assert.ok(s.output.writes.length <= 1, 'nothing is written after the failure');
  }
});

test('a call that waits behind an answer that cannot be written never starts', async () => {
  const w = world();
  const { s, gates, pids } = await busy(w);
  s.output.broken = true;
  // The call of shop ends on its own, and its answer is the first thing that the client does not get.
  await gates[0][0].open();
  assert.equal(await s.done, 0);
  assert.deepEqual(w.calls('shop'), [['call_start', 'gate a'], ['call', 'gate a', 'allowed', 0]]);
  assert.deepEqual(w.calls('ops'), [['call_start', 'gate a'], ['call', 'gate a', 'allowed', null]]);
  assert.deepEqual(gates.map(([, waiting]) => waiting.ran()), [false, false]);
  assert.deepEqual(pids.map(alive), [false, false]);
});

test('the same when the output still holds data that the client never read, and the client goes just before the answer', async () => {
  const w = world();
  const gate = w.gate('shop', 'b');
  const file = path.join(w.base, 'out');
  let connected;
  const client = new Promise((resolve) => { connected = resolve; });
  // The end of the client: it reads nothing.
  const listener = net.createServer({ pauseOnConnect: true }, connected).listen(file);
  closing.push(() => new Promise((resolve) => { listener.close(resolve); }));
  await new Promise((resolve) => { listener.on('listening', resolve); });
  const output = net.connect(file);
  const conn = await client;
  await waitFor(() => !output.connecting, DEADLINE, 'the output');
  output.write('x'.repeat(4 * 1024 * 1024));
  // The failure of the data that waits is only seen when the event loop looks at the output again. The client closes
  // right before the answer is written, and that is done while the loop handles a file system call: the first
  // setImmediate comes before the loop looks again.
  const { write } = output;
  output.write = (...args) => {
    conn.destroy();
    return write.apply(output, args);
  };
  const s = serve(w, { output });
  await fs.promises.stat(file);
  s.send(run(1, 'shop/infra', 'ls'), run(2, 'shop/infra', 'gate b'));
  assert.equal(await s.done, 0);
  assert.deepEqual(w.calls('shop'), [['call', 'ls', 'refused', undefined]]);
  assert.equal(gate.ran(), false);
});

test('an answer that cannot be written ends a server that has nothing else to do', async () => {
  // The output gives its error event after the callback of the write: it must still find its listener.
  const s = serve(world());
  s.output.broken = true;
  s.send(request(1, 'ping'));
  assert.equal(await s.done, 0);
  await turn();
  assert.deepEqual(s.ids(), [1]);
});

for (const [name, code] of Object.entries(SIGNALS)) {
  test(`${name}: the programs of two projects are stopped, their ends are in the logs, and it ends with ${code}`, async () => {
    const w = world();
    const state = await busy(w);
    state.s.signals.emit(name);
    // Lines that come after the signal are not read any more.
    state.s.send(request(5, 'ping'), '{ not json');
    assert.equal(await state.s.done, code);
    assertStopped(w, state);
  });
}

test('after a stop nothing new starts: a line of a piece of input that was read before it is not looked at', async () => {
  const w = world();
  const gate = w.gate('shop', 'a');
  const s = serve(w);
  // The signal comes while the first line of one piece is answered, so the loop still gets the other lines.
  s.output.onWrite = () => s.signals.emit('SIGTERM');
  s.send('{ not json', run(1, 'shop/infra', 'gate a'), run(2, 'shop/infra', 'cat who.txt'), toolCall(3, 'list_targets'), request(4, 'ping'));
  assert.equal(await s.done, 143);
  await turn();
  assert.deepEqual(s.ids(), [null], 'the answer that was being written, and no other');
  assert.equal(gate.ran(), false);
  for (const project of ['shop', 'ops']) assert.deepEqual(w.log(project), [], 'no log has an entry, not of a call and not of list_targets');
});

test('a signal while nothing runs, and after the end of the input, ends it with the code of the signal', async () => {
  const w = world();
  const idle = serve(w);
  idle.signals.emit('SIGTERM');
  assert.equal(await idle.done, 143);

  const gate = w.gate('shop', 'a');
  const s = serve(w);
  s.send(run(1, 'shop/infra', 'gate a'));
  s.input.end();
  await gate.started();
  s.signals.emit('SIGINT');
  assert.equal(await s.done, 130);
  assert.equal(alive(gate.pid()), false);
  assert.deepEqual(w.calls('shop').at(-1), ['call', 'gate a', 'allowed', null]);
});

test('a first signal after the client is gone still waits for the log, and gives its code; only a second one does not wait', async () => {
  // The state of an ssh target is asked of a program that the stop does not end: the test ends it.
  const w = world(['shop']);
  w.live('shop', [{
    kind: 'ssh', name: 'web1', description: '', allow: ['uptime'], host: 'web1.example.com', socket: path.join(w.base, 'sock'), state: 'up',
  }]);
  const asked = async () => {
    for (const end of ['pid', 'gate']) fs.rmSync(path.join(w.base, `check.${end}`), { force: true });
    const gate = makeGate(w.base, 'check');
    const s = serve(w);
    s.send(toolCall(1, 'list_targets'));
    await gate.started();
    return { gate, s };
  };
  w.env[SSH_KEY] = makeStandIn(path.join(w.base, 'bin', 'check'), GATE(path.join(w.base, 'check')));

  const waits = await asked();
  waits.s.output.destroy(new Error('write EPIPE'));
  await turn();
  waits.s.signals.emit('SIGTERM');
  await turn();
  assert.equal(waits.s.code, undefined, 'the program of list_targets still runs');
  await waits.gate.open();
  assert.equal(await waits.s.done, 143);

  const left = await asked();
  left.s.signals.emit('SIGHUP');
  // A client that closes its end after the signal changes nothing.
  left.s.output.destroy(new Error('write EPIPE'));
  await turn();
  assert.equal(left.s.code, undefined);
  left.s.signals.emit('SIGTERM');
  assert.equal(await left.s.done, 129, 'the code of the first signal');
  assert.equal(alive(left.gate.pid()), true);
  await left.gate.open();
  await waitFor(() => !alive(left.gate.pid()), DEADLINE, 'the program to end');
});

test('a stop waits neither for a call that start carries out nor for the reviewer', async () => {
  const w = world(['shop', 'ops']);
  w.live('shop', [{
    kind: 'http', name: 'grafana', description: '', allow: ['GET /...'], state: 'up',
  }]);
  w.live('ops', [{
    kind: 'local', name: 'docs', description: '', allow: [], cwd: w.folderOf('ops'), path: '/usr/bin:/bin', protected: [], state: 'up', review: true, programs: ['touch'],
  }]);
  let began;
  const running = new Promise((resolve) => { began = resolve; });
  let release;
  const held = new Promise((resolve) => { release = resolve; });
  let finished = false;
  const start = await startCallServer({
    socket: path.join(w.stateOf('shop'), 's', 'call-sock'),
    handle: async () => {
      began();
      await held;
      finished = true;
      return { text: 'exit code: 0', isError: false };
    },
  });
  closing.push(() => start.close());
  let reviewed;
  const asked = new Promise((resolve) => { reviewed = resolve; });
  const reviewer = net.createServer((conn) => conn.once('data', reviewed)).listen(path.join(w.stateOf('ops'), 's', 'review-sock'));
  closing.push(() => new Promise((resolve) => { reviewer.close(resolve); }));
  const s = serve(w);
  s.send(
    toolCall(1, 'http_request', { target: 'shop/grafana', method: 'GET', path: '/api', timeout_seconds: 5 }),
    toolCall(2, 'local_exec', { target: 'ops/docs', command: 'touch made.txt' }),
  );
  await Promise.all([running, asked]);
  s.signals.emit('SIGTERM');
  assert.equal(await s.done, 143);
  assert.equal(finished, false, 'start goes on with its call');
  // start writes the end of the call it was told to run, so this side writes nothing for it.
  assert.deepEqual(w.log('shop'), []);
  assert.deepEqual(w.log('ops').map((e) => [e.event, e.target, e.decision, e.short]), [['call', 'docs', 'refused', 'review not available']]);
  assert.equal(fs.existsSync(path.join(w.folderOf('ops'), 'made.txt')), false);
  release();
});

test('a call that start carries out goes on there when the server stops: its program ends as it would have, or at its time limit, and start writes its end', async () => {
  const w = await makeWorld({ ssh: [] });
  const program = makeStandIn(path.join(w.base, 'report'), GATE('$1'));
  const inventory = path.join(w.env[CONFIG_KEY], 'inventory.json');
  fs.writeFileSync(inventory, JSON.stringify({ command: [{ name: 'report', program, allow: ['*'] }] }));
  const started = launch(w, { all: true });
  await ready(started);
  const log = () => fs.readFileSync(w.auditLog, 'utf8').trim().split('\n').map((line) => JSON.parse(line)).filter((e) => e.tool === 'command_exec');
  // The program of one call, left to start by a server that stops while it runs.
  const leave = async (name, timeout) => {
    const gate = makeGate(w.base, name);
    const s = serve(w);
    s.send(toolCall(1, 'command_exec', { target: 'default/report', command: path.join(w.base, name), timeout_seconds: timeout }));
    await gate.started();
    s.signals.emit('SIGTERM');
    assert.equal(await s.done, 143);
    return gate;
  };
  const ended = (count) => waitFor(() => log().length === count, DEADLINE, 'the end in the log');

  const first = await leave('first', 600);
  assert.equal(alive(first.pid()), true, 'the program goes on after the server has ended');
  assert.deepEqual(log().map((e) => [e.event, e.decision]), [['call_start', 'allowed']]);
  await first.open();
  await ended(2);
  assert.deepEqual(log().map((e) => [e.event, e.decision, e.exitCode, e.timedOut]).at(-1), ['call', 'allowed', 0, false]);

  // Nothing opens this gate: the time limit of the call ends the program.
  const second = await leave('second', 1);
  await ended(4);
  assert.deepEqual(log().map((e) => [e.event, e.decision, e.timedOut]).at(-1), ['call', 'allowed', true]);
  await waitFor(() => !alive(second.pid()), DEADLINE, 'the program to end');
  const ids = log().map((e) => e.callId);
  assert.deepEqual([ids[0] === ids[1], ids[2] === ids[3], ids[0] === ids[2]], [true, true, false], 'each end is the one of its start');
  assert.equal(await stopWith(started), 0);
});

test('what is no request is answered as today: no JSON, a wrong shape, wrong parameters, a blank line and a notification', async () => {
  const w = world();
  const s = serve(w);
  s.send(
    '', '   ', '{ not json', '[]', 'null', { jsonrpc: '2.0', id: 1, result: {} }, { jsonrpc: '2.0', method: 'tools/list' }, request({}, 'ping'),
    request(2, 'tools/call', { name: 5 }), request(3, 'tools/call', { name: 'local_exec', arguments: null }), request(4, 'tools/call'),
    request(5, 'nope'), toolCall(6, 'local_exec'), toolCall(7, 'nope', {}),
  );
  s.input.end();
  assert.equal(await s.done, 0);
  assert.deepEqual(s.answers().filter((answer) => answer.id === null).map((answer) => answer.error), [
    { code: -32700, message: 'Parse error' }, ...Array(3).fill({ code: -32600, message: 'Invalid Request' }),
  ]);
  const own = s.answers().filter((answer) => answer.id !== null).sort((a, b) => a.id - b.id);
  assert.deepEqual(own.map((answer) => [answer.id, answer.error?.code ?? textOf(answer)]), [
    [2, -32602], [3, -32602], [4, -32602], [5, -32601], [6, 'invalid arguments: target must be a string'], [7, 'unknown tool: nope'],
  ]);
  for (const project of ['shop', 'ops']) assert.deepEqual(w.log(project), []);
});

test('a project that the environment names chooses nothing, and the process is the default for the signals', async () => {
  const w = world();
  w.env[PROJECT_KEY] = 'Not A Project';
  const count = () => Object.keys(SIGNALS).map((name) => process.listenerCount(name));
  const before = count();
  const s = serve(w, { signals: undefined });
  assert.deepEqual(count(), before.map((n) => n + 1));
  s.send(request(1, 'initialize'), run(2, 'shop/infra', 'cat who.txt'));
  assert.equal(textOf(await s.answer(2)), said('files of shop'));
  const { instructions, capabilities } = (await s.answer(1)).result;
  assert.equal(instructions, allProjects(w.env).instructions());
  assert.deepEqual(capabilities, { tools: { listChanged: true } });
  s.input.end();
  assert.equal(await s.done, 0);
  assert.deepEqual(count(), before);
});

test('the client is told when a project is made, started or stopped, and a check costs no ps and no inventory', async (t) => {
  const w = world([]);
  const s = serve(w, { pollMs: 2 });
  const told = () => s.answers().filter((answer) => answer.method === 'notifications/tools/list_changed').length;
  const list = async (id) => {
    s.send(request(id, 'tools/list'));
    return (await s.answer(id)).result.tools.map((tool) => tool.name);
  };
  s.send(request(1, 'initialize'), { jsonrpc: '2.0', method: 'notifications/initialized' });
  assert.deepEqual(await list(2), FIXED);

  // Once nothing changes: the checks go on, and none of them reads an inventory or starts a program.
  const looked = t.mock.method(fs, 'statSync');
  const opened = t.mock.method(fs, 'openSync');
  const started = t.mock.method(childProcess, 'spawnSync');
  syncBuiltinESMExports();
  const checks = async (count) => {
    const from = looked.mock.callCount();
    // Each check looks at inventory.json, the projects folder and the two files of the default session, at least.
    await waitFor(() => looked.mock.callCount() >= from + 4 * count, DEADLINE, 'the checks');
  };
  try {
    await checks(3);
    const before = [opened.mock.callCount(), started.mock.callCount()];
    await checks(10);
    assert.deepEqual([opened.mock.callCount(), started.mock.callCount()], before);
  } finally {
    for (const mocked of [looked, opened, started]) mocked.mock.restore();
    syncBuiltinESMExports();
  }
  assert.equal(told(), 0);

  w.inventory('shop', { mcp: [{ name: 'jira', command: ['/opt/mcp/jira'], allow: ['get_issue'] }], redis: [{ name: 'cache', host: 'cache.example', allow: ['GET *'] }] });
  await waitFor(() => told() === 1, DEADLINE, 'the project to be made');
  assert.deepEqual(await list(3), [...FIXED, 'redis_command']);

  // Its tools are there before its session is, so one change is seen.
  fs.mkdirSync(path.join(w.stateOf('shop'), 'session'), { recursive: true });
  fs.writeFileSync(path.join(w.stateOf('shop'), 'session', 'mcp-tools.json'), JSON.stringify({
    version: 1,
    pid: process.pid,
    processStartedAt: OWN_START,
    tools: [{
      target: 'jira', tool: 'get_issue', timeoutSeconds: 30, definition: { name: 'jira__get_issue', description: 'x', inputSchema: { type: 'object' } },
    }],
  }));
  w.live('shop');
  await waitFor(() => told() === 2, DEADLINE, 'the project to start');
  assert.deepEqual(await list(4), [...FIXED, 'redis_command', 'shop__jira__get_issue']);
  w.stop('shop');
  await waitFor(() => told() === 3, DEADLINE, 'the project to stop');
  assert.deepEqual(await list(5), [...FIXED, 'redis_command']);
  s.input.end();
  assert.equal(await s.done, 0);

  // After the end nothing is checked any more: a change that another server tells its client of is not written here.
  const { length } = s.output.writes;
  const other = serve(w, { pollMs: 2 });
  other.send(request(1, 'initialize'), { jsonrpc: '2.0', method: 'notifications/initialized' }, request(2, 'tools/list'));
  await other.answer(2);
  w.live('shop');
  await waitFor(() => other.ids().length === 3, DEADLINE, 'the other server to tell its client');
  other.input.end();
  assert.equal(await other.done, 0);
  assert.equal(s.output.writes.length, length);
});

// The command as an agent starts it, with pipes.
function agent(w) {
  const child = spawn(process.execPath, ['--disable-sigusr1', BIN, 'mcp', '--all-projects'], { env: w.env, stdio: ['pipe', 'pipe', 'pipe'] });
  child.stdin.on('error', () => {});
  const a = {
    child,
    stdout: '',
    stderr: '',
    exit: new Promise((resolve) => { child.on('exit', (code, signal) => resolve([code, signal])); }),
    read: () => child.stdout.on('data', (chunk) => { a.stdout += chunk; }),
    send: (...messages) => child.stdin.write(messages.map((message) => `${JSON.stringify(message)}\n`).join('')),
    answers: () => a.stdout.split('\n').slice(0, -1).map((line) => JSON.parse(line)),
    async answer(id) {
      await waitFor(() => a.answers().some((answer) => answer.id === id), DEADLINE, `the answer ${id}: ${a.stderr}`);
      return a.answers().find((answer) => answer.id === id);
    },
  };
  child.stdout.setEncoding('utf8');
  child.stderr.on('data', (chunk) => { a.stderr += chunk; });
  agents.push(a);
  return a;
}

test('a real process serves two projects, and ends with 0 at the end of its input', async () => {
  const w = world();
  const gate = w.gate('shop', 'a');
  const a = agent(w);
  a.read();
  a.send(request(1, 'initialize', { protocolVersion: '2025-06-18' }), { jsonrpc: '2.0', method: 'notifications/initialized' }, toolCall(2, 'list_targets'));
  assert.deepEqual((await a.answer(1)).result.capabilities, { tools: { listChanged: true } });
  assert.deepEqual(JSON.parse(textOf(await a.answer(2))).targets.map((target) => target.name), ['ops/infra', 'shop/infra']);
  a.send(run(3, 'shop/infra', 'gate a'), run(4, 'ops/infra', 'cat who.txt'));
  assert.equal(textOf(await a.answer(4)), said('files of ops'));
  a.child.stdin.end();
  await gate.started();
  await gate.open();
  assert.deepEqual(await a.exit, [0, null]);
  assert.deepEqual(a.answers().map((answer) => answer.id), [1, 2, 4, 3]);
  assert.equal(a.stderr, '');
});

test('a real process that gets SIGTERM, or whose client is gone, leaves no program behind and ends, with its input still open', async () => {
  for (const [stop, expected] of [
    [async (a) => a.child.kill('SIGTERM'), [143, null]],
    // The client closes its end. The server finds out at its next answer.
    [async (a) => {
      a.child.stdout.destroy();
      a.send(request(9, 'ping'));
    }, [0, null]],
  ]) {
    const w = world();
    const gates = ['shop', 'ops'].map((project) => w.gate(project, 'a'));
    const a = agent(w);
    a.read();
    a.send(run(1, 'shop/infra', 'gate a'), run(2, 'ops/infra', 'gate a'));
    for (const gate of gates) await gate.started();
    await stop(a);
    assert.deepEqual(await a.exit, expected, a.stderr);
    assert.deepEqual(gates.map((gate) => alive(gate.pid())), [false, false]);
    for (const project of ['shop', 'ops']) assert.deepEqual(w.calls(project).at(-1), ['call', 'gate a', 'allowed', null]);
    assert.equal(a.stderr, '');
  }
});

test('a real process whose client closes both pipes does not start the call that waits behind the running one', async () => {
  const w = world();
  const [running, waiting] = [w.gate('shop', 'a'), w.gate('shop', 'b')];
  const a = agent(w);
  a.read();
  a.send(run(1, 'shop/infra', 'gate a'), run(2, 'shop/infra', 'gate b'));
  await running.started();
  a.child.stdin.destroy();
  a.child.stdout.destroy();
  await running.open();
  assert.deepEqual(await a.exit, [0, null], a.stderr);
  assert.deepEqual(w.calls('shop'), [['call_start', 'gate a'], ['call', 'gate a', 'allowed', 0]]);
  assert.equal(waiting.ran(), false);
  assert.equal(a.stderr, '');
});

test('a real process gives a client that reads late every byte of its answers, and ends at a signal when nobody reads them', async () => {
  const size = 250000;
  for (const signal of [null, 'SIGTERM']) {
    const w = world();
    for (const project of ['shop', 'ops']) fs.writeFileSync(path.join(w.folderOf(project), 'big.txt'), 'x'.repeat(size));
    const a = agent(w);
    const ids = [1, 2, 3, 4, 5, 6];
    a.send(...ids.map((id) => run(id, id % 2 === 0 ? 'shop/infra' : 'ops/infra', 'cat big.txt')));
    // Far more than a pipe takes, and nobody reads yet.
    await waitFor(() => ['shop', 'ops'].every((project) => w.calls(project).filter((entry) => entry[0] === 'call').length === 3), DEADLINE, 'the calls to end');
    if (signal === null) {
      a.child.stdin.end();
      a.read();
      assert.deepEqual(await a.exit, [0, null]);
      await waitFor(() => a.child.stdout.readableEnded, DEADLINE, 'the end of the output');
      assert.deepEqual(a.answers().map((answer) => answer.id).sort(), ids);
      for (const answer of a.answers()) assert.equal(textOf(answer), said('x'.repeat(size)));
    } else {
      a.child.kill(signal);
      assert.deepEqual(await a.exit, [143, null]);
    }
  }
});
