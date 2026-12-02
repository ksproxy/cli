import test, { after, beforeEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  NO_CERTIFICATE_WHY, closeTarget, openTarget, openTunnel,
} from '../src/start.js';
import { RUN_FAILED, sharedMasters } from '../src/kinds/engines/tunnel.js';
import { KINDS } from '../src/kinds/index.js';
import { ensureDir, socketDir } from '../src/paths.js';
import { holdTunnel, tunnelControl } from '../src/tools.js';
import { checkKind } from './kind-contract.js';
import {
  HOLD_WORDS, RUN_WORDS, echoed, resetSteer, runsKind, steer,
} from './fixtures/kind-tunnelled.js';
import { tempDir } from './temp.js';

// openTunnel and openTarget of a kind whose client runs on the last server of its route (tunnelRuns: true), with a
// stand-in kind and the fake ssh in run mode, which runs the fake client in place of the first word.

const fakeSsh = fileURLToPath(new URL('./fixtures/fake-ssh.js', import.meta.url));
const fakeClient = fileURLToPath(new URL('./fixtures/fake-client.js', import.meta.url));
const key = (name) => ['KSPROXY', name].join('_');
const SSH_KEY = key('SSH');
const STATE_KEY = key('STATE_DIR');
const PID_KEY = key('FAKE_SSH_PID_LOG');
const LOG_KEY = key('FAKE_SSH_LOG');
const PROGRAM_KEY = key('FAKE_SSH_RUN_PROGRAM');
const RUN_FAIL_KEY = key('FAKE_SSH_RUN_FAIL');
const HOST_FAIL_KEY = key('FAKE_SSH_FAIL_HOST');

const runKind = runsKind('tvr', 'tvr');
KINDS.push(runKind);
after(() => {
  KINDS.splice(KINDS.indexOf(runKind), 1);
});
beforeEach(() => {
  resetSteer();
});

const ROUTE = Object.freeze({ host: 'bastion1', jumps: Object.freeze([]) });
const JUMPED = Object.freeze({ host: 'bastion1', jumps: Object.freeze(['ssh -i .ssh/app_key opsuser@192.0.2.10']) });
const TARGET = (name = 'a', extra = {}) => ({
  kind: 'tvr', name, tokenEnv: 'TVS_TOKEN', description: '', allow: ['read *'], ...extra,
});
const SECRETS = { TVS_TOKEN: 'tok-unit-value' };
const LIMITS = { timeoutMs: 10000, maxBytes: 65536 };

async function until(check, what, ms = 10000) {
  const end = Date.now() + ms;
  while (!(await check())) {
    if (Date.now() > end) throw new Error(`timed out waiting for ${what}`);
    await new Promise((resolve) => { setTimeout(resolve, 10); });
  }
}

const alive = (pid) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};

function setup(extra = {}) {
  const dir = tempDir('ksproxy-tnlro-');
  const env = {
    ...process.env,
    [SSH_KEY]: fakeSsh,
    [STATE_KEY]: dir,
    [PROGRAM_KEY]: fakeClient,
    [PID_KEY]: path.join(dir, 'pids'),
    [LOG_KEY]: path.join(dir, 'ssh.log'),
    ...extra,
  };
  ensureDir(socketDir(env));
  return { dir, env, masters: sharedMasters(env) };
}

const pids = (env) => (fs.existsSync(env[PID_KEY]) ? fs.readFileSync(env[PID_KEY], 'utf8').trim().split('\n').filter(Boolean).map(Number) : []);
const noChildLeft = (env) => until(() => pids(env).every((pid) => !alive(pid)), 'every run to end');

const opening = (t, route, setupOf, extra = {}) => openTunnel(runKind, t, SECRETS, {
  route, masters: setupOf.masters, env: setupOf.env, signal: new AbortController().signal, ...extra,
});

test('the stand-in runs kind meets the contract', () => {
  checkKind(runKind, KINDS);
});

test('a runs kind: the tunnel is { run }, the trial runs through it, and its result has no reason', async () => {
  const s = setup();
  const t = TARGET();
  const made = await opening(t, JUMPED, s);
  assert.deepEqual(Object.keys(made), ['tunnel']);
  assert.deepEqual(Object.keys(made.tunnel), ['run']);
  assert.ok(Object.isFrozen(made.tunnel));
  // The trial saw the entry without the extras of open, its tunnel not enumerable.
  const [trial] = steer.trials;
  assert.deepEqual(trial, { kind: 'tvr', target: t });
  assert.equal(trial.tunnel, made.tunnel);
  assert.equal(JSON.stringify(trial).includes('tunnel'), false);
  const result = await made.tunnel.run(RUN_WORDS, { ...LIMITS, input: 'select 1' });
  assert.equal(echoed(result), 'select 1');
  assert.deepEqual(Object.keys(result).sort(), ['cutOff', 'exitCode', 'stderr', 'stdout', 'timedOut', 'truncated']);
  const control = tunnelControl({ tunnel: made.tunnel });
  assert.equal(control.host, 'bastion1');
  assert.equal(control.down, false);
  // A runs kind has no gate: holding gives a release that does nothing.
  assert.equal(holdTunnel({ tunnel: made.tunnel })(), undefined);
  // The fixed refusals of the runner reach the kind as they are.
  assert.throws(() => made.tunnel.run(['client', 'a b'], LIMITS), /must be plain/);
  await closeTarget(runKind, { kind: 'tvr', target: t, tunnel: made.tunnel }, s.env, {});
  assert.equal(control.down, true);
  await noChildLeft(s.env);
  await s.masters.closeAll();
});

test('close stops every run that is still going, and waits until each ssh is gone', async () => {
  const s = setup();
  const t = TARGET();
  const made = await opening(t, ROUTE, s);
  const own = new AbortController();
  const going = [
    made.tunnel.run(HOLD_WORDS, { ...LIMITS, timeoutMs: 60000 }),
    made.tunnel.run(HOLD_WORDS, { ...LIMITS, timeoutMs: 60000, signal: own.signal }),
  ];
  await until(() => pids(s.env).length === 3, 'the trial and two runs');
  const control = tunnelControl({ tunnel: made.tunnel });
  await control.close();
  for (const result of await Promise.all(going)) assert.equal(result.timedOut, true);
  assert.equal(pids(s.env).some(alive), false);
  assert.equal(own.signal.aborted, false);
  // A run with its own signal: the signal still stops it.
  const again = await opening(TARGET('b'), ROUTE, s);
  const stop = new AbortController();
  const held = again.tunnel.run(HOLD_WORDS, { ...LIMITS, signal: stop.signal });
  await until(() => pids(s.env).length === 5, 'the second trial and its run');
  stop.abort();
  assert.equal((await held).timedOut, true);
  await tunnelControl({ tunnel: again.tunnel }).close();
  await noChildLeft(s.env);
  await s.masters.closeAll();
});

test('a trial whose ssh fails on the route is a failure of the route, with the text of ssh on one line', async () => {
  const text = 'ssh: connect to host 192.0.2.10 port 22: Connection refused';
  const s = setup({ [RUN_FAIL_KEY]: text });
  assert.deepEqual(await opening(TARGET(), JUMPED, s), { skipped: `the route failed: ${text}` });
  await noChildLeft(s.env);
  await s.masters.closeAll();
  // The socket is gone, but no check said so yet: the ssh of the run fails as ssh does.
  const gone = setup();
  steer.onDoctor = () => fs.rmSync(gone.masters.socketFor('bastion1'));
  const made = await opening(TARGET(), ROUTE, gone);
  assert.match(made.skipped, /^the route failed: Control socket connect\(.*\): No such file or directory; kex_exchange_identification: Connection closed by remote host$/);
  await gone.masters.closeAll();
});

test('a trial whose run could not start is a failure of the route, with the fixed text', async () => {
  const s = setup();
  steer.onDoctor = async () => {
    fs.rmSync(s.masters.socketFor('bastion1'));
    assert.equal(await s.masters.check('bastion1'), false);
  };
  assert.deepEqual(await opening(TARGET(), ROUTE, s), { skipped: 'the route failed: the shared connection is not open' });
  // A word that is not plain is refused before anything starts, and said as the reason.
  const words = setup();
  steer.onDoctor = null;
  steer.words = ['client', 'a;b'];
  assert.deepEqual(await opening(TARGET(), ROUTE, words), {
    skipped: 'the route failed: every word of a command on a server must be plain: letters, digits and _ . / : @ % + = , -',
  });
  assert.deepEqual(pids(words.env), []);
  await s.masters.closeAll();
  await words.masters.closeAll();
});

test('a route whose jump uses -J or ProxyJump skips a runs target with the fixed text, and runs nothing', async () => {
  for (const jump of ['ssh -J bastion9 opsuser@192.0.2.10', 'ssh -o ProxyJump=bastion9 opsuser@192.0.2.10']) {
    const s = setup();
    const made = await opening(TARGET(), { host: 'bastion1', jumps: [jump] }, s);
    assert.deepEqual(made, { skipped: 'the route failed: a jump of a run cannot use -J or ProxyJump; list each server in jumps instead' });
    assert.deepEqual(pids(s.env), []);
    await s.masters.closeAll();
  }
});

test('a run whose working folder cannot be made rejects: in the trial the check failed, after it the kind gets the error', async () => {
  const s = setup();
  const root = path.join(s.dir, 'run');
  fs.writeFileSync(root, 'not a folder');
  assert.deepEqual(await opening(TARGET(), ROUTE, s), { skipped: 'the check failed' });
  fs.rmSync(root);
  const made = await opening(TARGET(), ROUTE, s);
  fs.rmSync(root, { recursive: true });
  fs.writeFileSync(root, 'not a folder');
  await assert.rejects(made.tunnel.run(RUN_WORDS, LIMITS));
  fs.rmSync(root);
  assert.equal(echoed(await made.tunnel.run(RUN_WORDS, { ...LIMITS, input: 'again' })), 'again');
  await tunnelControl({ tunnel: made.tunnel }).close();
  await noChildLeft(s.env);
  await s.masters.closeAll();
});

test('a trial that fails on a route that works gives the reason of the kind as it is', async () => {
  const missing = setup();
  delete missing.env[PROGRAM_KEY];
  assert.deepEqual(await opening(TARGET(), JUMPED, missing), { skipped: 'bash: line 1: client: command not found' });
  await missing.masters.closeAll();
  // A client that fails, with its text on more than one line.
  const s = setup();
  steer.words = ['client', 'fail'];
  assert.deepEqual(await opening(TARGET(), ROUTE, s), { skipped: 'it failed' });
  const kind = { ...runKind, doctor: async () => ({ ok: false, detail: 'line one\n  line two' }) };
  assert.deepEqual(await openTunnel(kind, TARGET(), SECRETS, {
    route: ROUTE, masters: s.masters, env: s.env, signal: new AbortController().signal,
  }), { skipped: 'line one; line two' });
  // A way out is said as for any other kind.
  const out = { ...runKind, doctor: async () => ({ ok: false, detail: 'reason-1', wayOut: 'way-out-1' }) };
  assert.deepEqual(await openTunnel(out, TARGET(), SECRETS, {
    route: ROUTE, masters: s.masters, env: s.env, signal: new AbortController().signal,
  }), { skipped: 'reason-1', wayOut: 'way-out-1' });
  await noChildLeft(s.env);
  await s.masters.closeAll();
});

test('the trial of a runs kind has a step for the first server and each jump, and one more; the run is stopped at the end', async () => {
  const s = setup();
  steer.words = HOLD_WORDS;
  assert.deepEqual(await opening(TARGET(), JUMPED, s, { stepMs: 700 }), { skipped: 'the check did not finish within 2.1 seconds' });
  assert.equal(pids(s.env).length, 1);
  await noChildLeft(s.env);
  await s.masters.closeAll();
});

test('a first server that failed skips a runs target with the text of ssh and its name, and runs nothing', async () => {
  const s = setup({ [HOST_FAIL_KEY]: 'bastion2' });
  assert.deepEqual(await opening(TARGET(), { host: 'bastion2', jumps: [] }, s), { skipped: 'ssh exited with code 255', firstServer: 'bastion2' });
  assert.deepEqual(steer.trials, []);
  assert.deepEqual(pids(s.env), []);
  await s.masters.closeAll();
});

test('a stop during the trial stops its run and gives late', async () => {
  const s = setup();
  const controller = new AbortController();
  steer.words = HOLD_WORDS;
  // The stop comes once the run of the trial is going.
  steer.onDoctor = () => {
    until(() => pids(s.env).length === 1, 'the run of the trial').then(() => controller.abort());
  };
  assert.deepEqual(await opening(TARGET(), ROUTE, s, { signal: controller.signal }), { late: true });
  await noChildLeft(s.env);
  await s.masters.closeAll();
});

// openTarget with a route, as start and doctor call it.
function openOf(t, s, route) {
  const lines = [];
  const opened = [];
  const run = openTarget(runKind, t, {
    held: new Map([['TVS_TOKEN', SECRETS.TVS_TOKEN]]),
    ports: { used: new Map(), unreadable: null },
    context: { env: s.env, signal: new AbortController().signal, say: () => {} },
    lifecycle: (entry) => lines.push(`${entry.event} ${entry.message ?? ''}`.trim()),
    open: (call) => call(),
    onOpened: (o) => opened.push(o),
    tunnel: { route, masters: s.masters },
  });
  return { run, lines, opened };
}

test('openTarget of a runs kind: OPENING names the route, no WARN about a certificate, open and the entry get the tunnel', async () => {
  const s = setup();
  for (const [route, text] of [[ROUTE, 'through bastion1'], [JUMPED, 'through bastion1, then 1 jump']]) {
    const t = TARGET();
    const { run, lines, opened } = openOf(t, s, route);
    const result = await run;
    assert.deepEqual(lines, [`target_opening token from TVS_TOKEN, ${text}`, 'target_up']);
    assert.ok(!lines.join('\n').includes(NO_CERTIFICATE_WHY));
    const [entry] = opened;
    assert.equal(result.opened, entry);
    assert.deepEqual(Object.keys(entry), ['kind', 'target', 'opener']);
    assert.equal(entry.tunnel, steer.tunnels.get('a'));
    assert.deepEqual(Object.keys(entry.tunnel), ['run']);
    await closeTarget(runKind, entry, s.env, {});
  }
  await noChildLeft(s.env);
  await s.masters.closeAll();
});
