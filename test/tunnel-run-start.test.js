import test, { after, beforeEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { main } from '../src/cli.js';
import { tunnelRoute, validateInventory } from '../src/inventory.js';
import { KINDS } from '../src/kinds/index.js';
import { RUN_FAILED } from '../src/kinds/engines/tunnel.js';
import { NO_CERTIFICATE_WHY, tunnelGoneText } from '../src/start.js';
import { callTool } from '../src/tools.js';
import { checkKind } from './kind-contract.js';
import { resetSteer, runsKind, steer } from './fixtures/kind-tunnelled.js';
import {
  alive, cleanupAll, fakeProcess, launch, makeWorld, ready, stopWith, waitFor,
} from './start-helpers.js';

// A real start, and a real doctor, of targets whose client runs on the last server of their route, through the fake
// ssh in run mode, with a stand-in kind (tunnelRuns: true). The fake runs the fake client in place of the first word.

const fakeClient = fileURLToPath(new URL('./fixtures/fake-client.js', import.meta.url));
const key = (name) => ['KSPROXY', name].join('_');
const PID_KEY = key('FAKE_SSH_PID_LOG');
const LOG_KEY = key('FAKE_SSH_LOG');
const PROGRAM_KEY = key('FAKE_SSH_RUN_PROGRAM');
const RUN_FAIL_KEY = key('FAKE_SSH_RUN_FAIL');
const HOST_FAIL_KEY = key('FAKE_SSH_FAIL_HOST');
const HEALTH_KEY = key('HEALTH_MS');
const CONFIG_KEY = key('CONFIG_DIR');
const PROJECT_KEY = key('PROJECT');
const STATE_KEY = key('STATE_DIR');
const TOKEN = 'tok-start-S3CR3T-value';

const runKind = runsKind('tvr', 'tvr');
KINDS.push(runKind);
after(() => {
  KINDS.splice(KINDS.indexOf(runKind), 1);
  cleanupAll();
});
beforeEach(() => {
  resetSteer();
});

const JUMP = 'ssh -i .ssh/app_key opsuser@192.0.2.10';
// The parts of a route that must never reach the agent.
const ROUTE_PARTS = ['bastion1', 'bastion2', 'app_key', 'opsuser', '192.0.2.10'];
const entry = (name, tunnel, extra = {}) => ({
  name, tokenEnv: 'TVS_TOKEN', allow: ['read *', 'hold'], tunnel, ...extra,
});
const A = entry('a', { host: 'bastion1' });
const B = entry('b', { host: 'bastion1', jumps: [JUMP] });
const C = entry('c', { host: 'bastion2' });

test('the stand-in runs kind meets the contract', () => {
  checkKind(runKind, KINDS);
});

test('a kind with tunnelRuns takes a route: the target is the same as without it, and the route is kept beside it', () => {
  const withRoute = validateInventory({ tvr: [B] });
  const { tunnel, ...plain } = B;
  const without = validateInventory({ tvr: [plain] });
  assert.deepEqual(withRoute, without);
  assert.deepEqual(tunnelRoute(withRoute, 'tvr', 'b'), { host: 'bastion1', jumps: [JUMP] });
  assert.equal(tunnelRoute(without, 'tvr', 'b'), null);
  assert.equal(JSON.stringify(withRoute).includes('bastion1'), false);
  // A broken route is refused as on any kind that takes one.
  assert.throws(() => validateInventory({ tvr: [{ ...B, tunnel: 'x' }] }), { message: 'tvr "b": tunnel: must be an object with "host" and optional "jumps"' });
  assert.throws(() => validateInventory({ tvr: [{ ...B, tunnel: { host: 'bastion1', jumps: ['ssh h;id'] } }] }), /tunnel\.jumps\[0\]: .*is not allowed/);
  // Without tunnelRuns and tunnelTo, the same kind cannot use one.
  const bare = { ...runKind };
  delete bare.tunnelRuns;
  KINDS.splice(KINDS.indexOf(runKind), 1, bare);
  try {
    assert.throws(() => validateInventory({ tvr: [B] }), { message: 'tvr "b": this kind cannot use a tunnel' });
  } finally {
    KINDS.splice(KINDS.indexOf(bare), 1, runKind);
  }
});

// A world whose inventory holds the given runs targets, and no ssh target. The fake ssh runs the fake client and logs
// its arguments to the same file the stand-in logs its hooks to.
async function runsWorld({ tvr = [], extraEnv = {} } = {}) {
  const w = await makeWorld({
    ssh: [],
    extraEnv: {
      TVS_TOKEN: TOKEN, [PROGRAM_KEY]: fakeClient, [HEALTH_KEY]: '600000', NO_COLOR: '1', ...extraEnv,
    },
  });
  w.log = path.join(w.base, 'ssh.log');
  w.env[LOG_KEY] = w.log;
  w.env[PID_KEY] = path.join(w.base, 'pids');
  steer.log = w.log;
  const file = path.join(w.env[CONFIG_KEY], 'inventory.json');
  const raw = JSON.parse(fs.readFileSync(file, 'utf8'));
  fs.writeFileSync(file, JSON.stringify({ ...raw, tvr }));
  return w;
}

const logged = (w) => (fs.existsSync(w.log) ? fs.readFileSync(w.log, 'utf8').trim().split('\n').map((l) => JSON.parse(l)) : []);
const runLines = (w) => logged(w).filter((argv) => argv[0] === '-F' && argv[1] === '/dev/null');
const auditEntries = (w) => fs.readFileSync(w.auditLog, 'utf8').trim().split('\n').map((l) => JSON.parse(l));
const said = (w, event) => auditEntries(w).filter((e) => e.event === event).map((e) => `${e.target} ${e.message ?? ''}`.trim());
const pids = (w) => (fs.existsSync(w.env[PID_KEY]) ? fs.readFileSync(w.env[PID_KEY], 'utf8').trim().split('\n').filter(Boolean).map(Number) : []);
const noChildLeft = (w) => waitFor(() => pids(w).every((pid) => !alive(pid)), 10000, 'every run to end');
const tnlSockets = (dir) => (fs.existsSync(dir) ? fs.readdirSync(dir).filter((name) => name.startsWith('tnl-')) : []);

function filesUnder(dir) {
  return fs.readdirSync(dir, { withFileTypes: true }).flatMap((item) => {
    const full = path.join(dir, item.name);
    if (item.isDirectory()) return filesUnder(full);
    return item.isFile() ? [full] : [];
  });
}

test('start opens runs targets through their routes, a call runs the client on the server, and Ctrl-C closes all', async () => {
  const w = await runsWorld({ tvr: [A, B, C] });
  const run = launch(w, { all: true });
  await ready(run);
  try {
    const lines = run.proc.stderr.text;
    assert.match(lines, /tvr +a +OPENING +token from TVS_TOKEN, through bastion1$/m);
    assert.match(lines, /tvr +b +OPENING +token from TVS_TOKEN, through bastion1, then 1 jump$/m);
    assert.equal(lines.includes(NO_CERTIFICATE_WHY), false);
    assert.equal(tnlSockets(w.socketDir).length, 2);
    // Each trial was one run with PING on its standard input.
    assert.equal(runLines(w).length, 3);
    const answer = await callTool('tvr_read', { target: 'b', command: 'read k1' }, w.env);
    assert.equal(answer.isError, false, answer.text);
    assert.match(answer.text, /"stdin":"read k1"/);
    // The call's words never reach a command line: every run has the fixed words only.
    const last = runLines(w).at(-1);
    assert.equal(last.at(-1), 'ssh -T -e none -o BatchMode=yes -o LogLevel=ERROR -i .ssh/app_key -o ConnectTimeout=10 opsuser@192.0.2.10 -- client -init /dev/null stdin');
    assert.equal(JSON.stringify(runLines(w)).includes('k1'), false);
  } finally {
    await stopWith(run);
  }
  await noChildLeft(w);
  assert.deepEqual(tnlSockets(w.socketDir), []);
});

test('nothing of the route reaches the agent: session files, list_targets, answers, refusals, call entries', async () => {
  const w = await runsWorld({ tvr: [A, B] });
  const run = launch(w, { all: true });
  await ready(run);
  try {
    const answers = [
      await callTool('list_targets', {}, w.env),
      await callTool('tvr_read', { target: 'b', command: 'read k1' }, w.env),
      await callTool('tvr_read', { target: 'a', command: 'read k2' }, w.env),
      await callTool('tvr_read', { target: 'a', command: 'write k1' }, w.env),
    ];
    assert.match(answers[3].text, /^REFUSED/);
    // A shared connection whose socket went, before a health check saw it: the ssh of the run fails, and the agent
    // gets the fixed text, not the text of ssh.
    const [socket] = tnlSockets(w.socketDir);
    fs.rmSync(path.join(w.socketDir, socket));
    const failed = await callTool('tvr_read', { target: 'b', command: 'read k3' }, w.env);
    assert.equal(failed.isError, true);
    assert.ok(failed.text.includes(RUN_FAILED), failed.text);
    assert.equal(failed.text.includes('Control socket'), false);
    answers.push(failed);
    const files = filesUnder(w.sessionDir).map((name) => fs.readFileSync(name, 'utf8'));
    assert.ok(files.length >= 3);
    const calls = auditEntries(w).filter((e) => e.event === 'call' || e.event === 'list').map((e) => JSON.stringify(e));
    assert.equal(calls.length, 5);
    for (const text of [...files, ...answers.map((a) => a.text), ...calls]) {
      for (const part of [...ROUTE_PARTS, 'tunnel']) assert.ok(!text.includes(part), `${part} in ${text}`);
    }
    // The lines of start and the audit log may name the first server, never the jumps.
    for (const text of [fs.readFileSync(w.auditLog, 'utf8'), run.proc.stdout.text, run.proc.stderr.text]) {
      for (const part of ['app_key', 'opsuser', '192.0.2.10']) assert.ok(!text.includes(part), `${part} in ${text}`);
    }
  } finally {
    await stopWith(run);
  }
  await noChildLeft(w);
});

test('a trial that fails skips the target and its open never runs: the first server, the route, the client', async () => {
  const route = await runsWorld({ tvr: [A, B], extraEnv: { [RUN_FAIL_KEY]: 'ssh: connect to host 192.0.2.10 port 22: Connection refused' } });
  // Nothing else is in the inventory, so start ends once every target was skipped.
  const first = launch(route, { all: true });
  assert.equal(await first.done, 1);
  assert.match(first.proc.stderr.text, /nothing could be opened/);
  const why = 'the route failed: ssh: connect to host 192.0.2.10 port 22: Connection refused';
  assert.deepEqual(said(route, 'target_skipped'), [`a ${why}`, `b ${why}`]);
  assert.deepEqual(logged(route).filter((item) => !Array.isArray(item)).map((item) => `${item.event} ${item.name}`), ['doctor a', 'doctor b']);
  await noChildLeft(route);

  // The server has no such client: the reason of the kind, as it is. A first server that fails: the text of ssh.
  const missing = await runsWorld({ tvr: [A, C], extraEnv: { [HOST_FAIL_KEY]: 'bastion2' } });
  delete missing.env[PROGRAM_KEY];
  const second = launch(missing, { all: true });
  assert.equal(await second.done, 1);
  assert.deepEqual(said(missing, 'target_skipped'), ['a bash: line 1: client: command not found', 'c ssh exited with code 255']);
  assert.deepEqual(logged(missing).filter((item) => !Array.isArray(item)).map((item) => `${item.event} ${item.name}`), ['doctor a']);
  await noChildLeft(missing);
});

test('a dead shared connection makes a runs target DOWN, and a call on it is refused with the fixed text', async () => {
  const w = await runsWorld({ tvr: [A], extraEnv: { [HEALTH_KEY]: '200' } });
  const run = launch(w, { all: true });
  await ready(run);
  try {
    const ok = await callTool('tvr_read', { target: 'a', command: 'read k1' }, w.env);
    assert.equal(ok.isError, false, ok.text);
    const [socket] = tnlSockets(w.socketDir);
    fs.rmSync(path.join(w.socketDir, socket));
    await waitFor(() => said(w, 'target_down').length === 1, 10000, 'the DOWN line');
    assert.ok([`a ${tunnelGoneText('bastion1')}`, 'a tvr is not answering'].includes(said(w, 'target_down')[0]));
    const refusal = 'the connection to this target is down';
    let answer;
    await waitFor(async () => {
      answer = await callTool('tvr_read', { target: 'a', command: 'read k1' }, w.env);
      return answer.text === `REFUSED (tvr a): ${refusal}`;
    }, 10000, 'the refusal of a call');
    assert.equal(answer.isError, true);
  } finally {
    await stopWith(run);
  }
  await noChildLeft(w);
});

// doctor of one project, from the command line.
async function doctorOf(w, args) {
  const proc = fakeProcess();
  const code = await main(['doctor', ...args], w.env, { process: proc });
  return { code, out: proc.stdout.text };
}

function writeProject(w, project, inventory) {
  const dir = path.join(w.env[CONFIG_KEY], 'projects');
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  fs.writeFileSync(path.join(dir, `${project}.json`), JSON.stringify(inventory));
}

test('doctor opens a runs target as start does, checks it through a run, and names the layer that failed', async () => {
  const w = await runsWorld();
  delete w.env[PROJECT_KEY];
  writeProject(w, 'shop', { tvr: [A, B] });
  const good = await doctorOf(w, ['--project', 'shop']);
  assert.equal(good.code, 0, good.out);
  assert.match(good.out, /tvr +a +OK +PONG$/m);
  assert.match(good.out, /tvr +b +OK +PONG$/m);
  assert.match(good.out, /2 of 2 targets OK/);
  assert.equal(good.out.includes(NO_CERTIFICATE_WHY), false);
  // The trial and the check of each target are two runs.
  assert.equal(runLines(w).length, 4);
  await noChildLeft(w);
  assert.deepEqual(fs.readdirSync(w.env[STATE_KEY]).filter((name) => name.startsWith('d-')), []);

  w.env[HOST_FAIL_KEY] = 'bastion2';
  writeProject(w, 'shop', { tvr: [A, C] });
  w.env[RUN_FAIL_KEY] = 'ssh: connect to host 192.0.2.10 port 22: Connection refused';
  const failed = await doctorOf(w, ['--project', 'shop']);
  assert.equal(failed.code, 1);
  assert.match(failed.out, /tvr +a +FAIL +the route failed: ssh: connect to host 192\.0\.2\.10 port 22: Connection refused$/m);
  assert.match(failed.out, /tvr +c +FAIL +the first server bastion2 failed: ssh exited with code 255$/m);
  delete w.env[RUN_FAIL_KEY];
  delete w.env[PROGRAM_KEY];
  const missing = await doctorOf(w, ['--project', 'shop', 'a']);
  assert.match(missing.out, /tvr +a +FAIL +bash: line 1: client: command not found$/m);
  await noChildLeft(w);
});
