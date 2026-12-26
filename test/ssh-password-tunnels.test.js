import test, { after, afterEach, beforeEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { main } from '../src/cli/cli.js';
import { askControl } from '../src/server/control.js';
import { KINDS } from '../src/kinds/index.js';
import { openAskpass } from '../src/start/start.js';
import {
  resetSteer, startService, steer, tunnelledKind,
} from './fixtures/kind-tunnelled.js';
import {
  cleanupAll, fakeProcess, launch, makeWorld, ready, waitFor,
} from './start-helpers.js';
import { rowRe } from './start-rows.js';
import { tempDir } from './temp.js';
import { entry } from './tunnel-helpers.js';

// The saved password (passwordEnv) of the tunnels, through test/fixtures/fake-ssh.js, which asks every -M through
// SSH_ASKPASS as OpenSSH does: the first server of a service tunnel, the tunnel of a kubernetes target and an ssh target
// to one server, and a new server of a port forward, in start, a reconnect, doctor and ksproxy portforward.

const key = (...parts) => ['KSPROXY', ...parts].join('_');
const NAME = 'B1_PASSWORD';
const VALUE = 'correct horse 42';
const WRONG = 'wrong horse 17';
const LIMIT = { timeout: 60000 };

const streamKind = tunnelledKind('tvs', 'tvs');
KINDS.push(streamKind);
const service = await startService();
after(async () => {
  KINDS.splice(KINDS.indexOf(streamKind), 1);
  cleanupAll();
  await service.close();
});
beforeEach(() => resetSteer());

const runs = new Set();
afterEach(async () => {
  for (const run of runs) {
    run.proc.emit('SIGINT');
    await run.done.catch(() => {});
  }
  runs.clear();
});

// A target of the stand-in kind behind bastion1 with the saved password, and an ssh target to the same server.
const tvs = (name, more = {}) => entry(name, { host: 'bastion1', passwordEnv: NAME, ...more });
const web = { name: 'web1', host: 'bastion1', passwordEnv: NAME, allow: ['uptime'] };

// A world with these entries: ssh targets, kubernetes targets (whose tunnel goes to bastion1 with the field unless
// given), stand-in targets, port forwards and a local target, so that start runs on when nothing else opens. The value
// is in the variable unless value is null.
async function world({
  ssh = [], kubernetes = [], targets = [], portforwards, value = VALUE, local = true, extraEnv = {},
} = {}) {
  const w = await makeWorld({
    ssh,
    kubernetes: kubernetes.map((k) => ({ tunnel: { host: 'bastion1', passwordEnv: NAME }, ...k })),
    local: local ? [{}] : [],
    extraEnv: {
      TVS_TOKEN: 'tok-tunnels-value', [key('FAKE_SSH_STREAM_PORT')]: String(service.port), [key('HEALTH_MS')]: '600000', NO_COLOR: '1', ...extraEnv,
    },
  });
  delete w.env[key('PROJECT')];
  w.logs = {
    argv: path.join(w.base, 'argv.log'), env: path.join(w.base, 'env.log'), ask: path.join(w.base, 'ask.log'), kubectl: path.join(w.base, 'kubectl.log'),
  };
  Object.assign(w.env, {
    [key('FAKE', 'SSH', 'LOG')]: w.logs.argv,
    [key('FAKE', 'SSH', 'ENV', 'LOG')]: w.logs.env,
    [key('FAKE', 'SSH', 'ASK', 'LOG')]: w.logs.ask,
    [key('FAKE', 'SSH', 'ASK', 'PASSWORD')]: VALUE,
    [key('FAKE', 'SSH', 'ASK')]: 'password',
    [key('FAKE', 'KUBECTL', 'ENV', 'LOG')]: w.logs.kubectl,
  });
  if (value !== null) w.env[NAME] = value;
  const file = path.join(w.env[key('CONFIG_DIR')], 'inventory.json');
  const raw = JSON.parse(fs.readFileSync(file, 'utf8'));
  fs.writeFileSync(file, JSON.stringify({ ...raw, tvs: targets, ...(portforwards === undefined ? {} : { portforwards }) }));
  w.inventory = JSON.parse(fs.readFileSync(file, 'utf8'));
  w.controlSocket = path.join(w.socketDir, 'ctl-sock');
  return w;
}

// The full message of the line of a target in the access log of start (the table may cut a row), or undefined.
const said = (w, event, target) => lines(w.auditLog).filter((one) => one.event === event && one.target === target).map((one) => one.message).at(-1);
const lines = (file) => (fs.existsSync(file) ? fs.readFileSync(file, 'utf8').trim().split('\n').map((one) => JSON.parse(one)) : []);
const masters = (w) => lines(w.logs.argv).filter((argv) => argv.includes('-M'));
const asked = (w) => lines(w.logs.ask);

// A terminal that answers each question with the next answer and records every question.
function fakeTerminal(answers = []) {
  const questions = [];
  return {
    questions,
    stops: 0,
    canAsk: true,
    stop() {
      this.stops += 1;
    },
    exclusive: (fn) => fn(),
    ctrlCCancels: (fn) => fn(),
    async ask(prompt) {
      questions.push(prompt);
      const answer = answers.shift();
      return answer === undefined ? { cancelled: true } : { value: answer };
    },
  };
}

// A store that holds value for NAME (null: none), which a test may change, and counts its reads of NAME.
function storeVault(value) {
  const store = { value, reads: 0, written: [] };
  return {
    store,
    read: async (type, name) => {
      if (name !== NAME) return { missing: true };
      store.reads += 1;
      return store.value === null ? { missing: true } : { value: store.value };
    },
    write: async (type, name) => {
      store.written.push(`${type} ${name}`);
      return { ok: true };
    },
    needsPassphrase: () => false,
    forgetLock() {},
  };
}

// The name and the value are in no environment of a program that ksproxy started (ssh, kubectl), and the value is in
// no argument, on no screen and in no file of the state folder. The fake ssh's own setting holds the right value so
// that it can judge an answer; it is left out.
function assertNoLeak(w, texts = []) {
  const programs = [...lines(w.logs.env), ...lines(w.logs.kubectl)];
  for (const { env } of programs) {
    const { [key('FAKE', 'SSH', 'ASK', 'PASSWORD')]: own, ...rest } = env;
    assert.equal(NAME in rest, false, 'the variable reached a program');
    for (const value of Object.values(rest)) assert.equal(String(value).includes(VALUE) || String(value).includes(WRONG), false);
  }
  const files = [];
  const walk = (dir) => {
    for (const item of fs.existsSync(dir) ? fs.readdirSync(dir, { withFileTypes: true }) : []) {
      const full = path.join(dir, item.name);
      if (item.isDirectory()) walk(full);
      else if (item.isFile()) files.push(fs.readFileSync(full, 'utf8'));
    }
  };
  walk(path.join(w.base, 'st'));
  for (const text of [...files, fs.existsSync(w.logs.argv) ? fs.readFileSync(w.logs.argv, 'utf8') : '', ...texts]) {
    for (const value of [VALUE, WRONG]) assert.equal(text.includes(value), false, `${value} in ${text.slice(0, 200)}`);
  }
}

async function begin(w, host = {}) {
  const run = launch(w, { all: true }, { limits: { followMs: 50 }, ...host });
  runs.add(run);
  await ready(run);
  return run;
}

test('start: two targets behind one first server with passwordEnv: one question, one login, the value remembered once', LIMIT, async () => {
  const w = await world({ targets: [tvs('a'), tvs('b')], value: null });
  const terminal = fakeTerminal([VALUE]);
  const vault = storeVault(null);
  const envs = [];
  steer.onOpen = (t, ctx) => envs.push(ctx.env);
  const run = await begin(w, { terminal, vault });
  const err = run.proc.stderr.text;
  assert.match(err, rowRe('tvs', 'UP', 'a', '.*'));
  assert.match(err, rowRe('tvs', 'UP', 'b', '.*'));
  assert.deepEqual(terminal.questions, [`${NAME} for the tunnel of a (hidden, Enter to skip): `]);
  assert.equal(masters(w).length, 1);
  const master = masters(w)[0].join(' ');
  assert.match(master, /-o BatchMode=no -o NumberOfPasswordPrompts=1 /);
  assert.match(master, /PreferredAuthentications=keyboard-interactive,password/);
  assert.deepEqual(asked(w).map((one) => [one.prompt, one.right]), [["alice@bastion1's password: ", true]]);
  assert.deepEqual(vault.store.written, [`secret ${NAME}`]);
  assert.equal(err.match(new RegExp(`remembered ${NAME}`, 'g')).length, 1);
  // The client of the kind gets an environment without the variable.
  assert.equal(envs.length, 2);
  for (const env of envs) assert.equal(NAME in env, false);
  assertNoLeak(w, [err, run.proc.stdout.text]);
});

test('start: a target behind a first server whose value is missing is skipped with the reason, and nothing logs in', LIMIT, async () => {
  const w = await world({ targets: [tvs('a'), tvs('b')], value: null });
  const run = await begin(w, { terminal: fakeTerminal([]), vault: storeVault(null) });
  const err = run.proc.stderr.text;
  assert.equal(said(w, 'target_skipped', 'a'), `${NAME} is not set`);
  assert.equal(said(w, 'target_skipped', 'b'), `${NAME} is not set`);
  assert.equal(masters(w).length, 0);
});

// An identityFile that these entries name: a file that the fake ssh never reads, put where the placeholder stood.
const KEY = '/placeholder-key';
function putKey(w) {
  const keyFile = path.join(w.base, 'id_bastion1');
  fs.writeFileSync(keyFile, 'not a key\n');
  const file = path.join(w.env[key('CONFIG_DIR')], 'inventory.json');
  fs.writeFileSync(file, fs.readFileSync(file, 'utf8').split(KEY).join(keyFile));
  return keyFile;
}
// The first ssh -M of the run was the key alone: BatchMode=yes, no helper, no question to the helper.
function assertKeyAlone(w) {
  assert.ok(masters(w).length > 0);
  for (const words of masters(w)) {
    assert.ok(words.includes('BatchMode=yes'));
    assert.equal(words.includes('BatchMode=no') || words.includes('NumberOfPasswordPrompts=1'), false);
  }
  for (const one of lines(w.logs.env).filter((item) => item.argv.includes('-M'))) {
    assert.equal(one.env.SSH_ASKPASS, '/usr/bin/false');
    assert.equal('KSPROXY_ASK_TOKEN' in one.env, false);
  }
  assert.equal(asked(w).length, 0);
}

test('start: the first server of a service tunnel with an identityFile and no value, and no terminal, is tried with the key alone', LIMIT, async () => {
  const w = await world({ targets: [tvs('a', { identityFile: KEY }), tvs('b', { identityFile: KEY })], value: null });
  delete w.env[key('FAKE', 'SSH', 'ASK')];
  putKey(w);
  const run = await begin(w);
  const err = run.proc.stderr.text;
  assert.match(err, rowRe('tvs', 'UP', 'a', '.*'));
  assert.match(err, rowRe('tvs', 'UP', 'b', '.*'));
  assert.doesNotMatch(err, /is not set|was not needed/);
  assert.equal(masters(w).length, 1);
  assertKeyAlone(w);
  assertNoLeak(w, [err]);
});

test('start: the first server of a service tunnel whose key is refused says the key alone was tried and the variable', LIMIT, async () => {
  const w = await world({ targets: [tvs('a', { identityFile: KEY })], value: null });
  putKey(w);
  const run = await begin(w);
  assert.equal(said(w, 'target_skipped', 'a'), `ssh exited with code 255; the key alone was tried: ${NAME} is not set`);
  assert.match(run.proc.stderr.text, rowRe('loc', 'UP', 'infra', '.*'));
  assertKeyAlone(w);
  assertNoLeak(w, [run.proc.stderr.text]);
});

test('start: the first server of a service tunnel without an identityFile and no value is skipped, and a terminal that can ask still asks', LIMIT, async () => {
  const w = await world({ targets: [tvs('a')], value: null });
  const run = await begin(w);
  assert.equal(said(w, 'target_skipped', 'a'), `${NAME} is not set`);
  assert.equal(masters(w).length, 0);
  run.proc.emit('SIGINT');
  await run.done;
  runs.delete(run);
  const keyed = await world({ targets: [tvs('a', { identityFile: KEY })], value: null });
  putKey(keyed);
  const terminal = fakeTerminal([]);
  await begin(keyed, { terminal, vault: storeVault(null) });
  assert.deepEqual(terminal.questions, [`${NAME} for the tunnel of a (hidden, Enter to skip): `]);
  assert.equal(said(keyed, 'target_skipped', 'a'), `${NAME} is not set`);
  assert.equal(masters(keyed).length, 0);
});

test('start: the tunnel of a cluster with an identityFile and no value, and no terminal, opens with the key alone; a refused key says why', LIMIT, async () => {
  const tunnel = { host: 'bastion1', passwordEnv: NAME, identityFile: KEY };
  const w = await world({ kubernetes: [{ name: 'lab', tunnel }], value: null });
  delete w.env[key('FAKE', 'SSH', 'ASK')];
  putKey(w);
  const run = await begin(w);
  assert.match(run.proc.stderr.text, rowRe('kube', 'UP', 'lab', '.*'));
  assert.doesNotMatch(run.proc.stderr.text, /is not set|was not needed/);
  assertKeyAlone(w);
  assertNoLeak(w, [run.proc.stderr.text]);
  const v = await world({ kubernetes: [{ name: 'lab', tunnel }], value: null });
  putKey(v);
  const refused = await begin(v);
  assert.equal(said(v, 'target_skipped', 'lab'), `ssh tunnel: ssh exited with code 255; the key alone was tried: ${NAME} is not set`);
  assertKeyAlone(v);
  assertNoLeak(v, [refused.proc.stderr.text]);
});

test('start: a port forward through a new server with an identityFile and no value, and no terminal, opens with the key alone', LIMIT, async () => {
  const free = async () => (await new Promise((resolve) => {
    const probe = net.createServer().listen(0, '127.0.0.1', () => {
      const { port } = probe.address();
      probe.close(() => resolve([port]));
    });
  }))[0];
  const forward = (port) => ({
    name: 'orders', to: 'db1.example.com:5432', host: 'bastion1', passwordEnv: NAME, identityFile: KEY, localPort: port,
  });
  const w = await world({ portforwards: { ssh: [forward(await free())] }, value: null });
  delete w.env[key('FAKE', 'SSH', 'ASK')];
  putKey(w);
  const run = await begin(w);
  assert.match(run.proc.stderr.text, rowRe('fwd', 'UP', 'orders', '.*'));
  assert.doesNotMatch(run.proc.stderr.text, /is not set/);
  assertKeyAlone(w);
  const v = await world({ portforwards: { ssh: [forward(await free())] }, value: null });
  putKey(v);
  const refused = await begin(v);
  assert.equal(said(v, 'target_skipped', 'orders'), `ssh exited with code 255; the key alone was tried: ${NAME} is not set`);
  assertKeyAlone(v);
  assertNoLeak(v, [refused.proc.stderr.text]);
});

test('ksproxy portforward: a new server with an identityFile and no value opens with the key alone, never asks, and a refused key says why', LIMIT, async () => {
  const free = () => new Promise((resolve) => {
    const probe = net.createServer().listen(0, '127.0.0.1', () => {
      const { port } = probe.address();
      probe.close(() => resolve(port));
    });
  });
  const forward = async () => ({
    ssh: [{
      name: 'orders', to: 'db1.example.com:5432', host: 'bastion1', passwordEnv: NAME, identityFile: KEY, localPort: await free(),
    }],
  });
  const w = await world({ portforwards: await forward(), local: false, value: null });
  delete w.env[key('FAKE', 'SSH', 'ASK')];
  putKey(w);
  const proc = fakeProcess({ stdin: { isTTY: true } });
  const terminal = fakeTerminal([VALUE]);
  const done = main(['portforward', '--all'], w.env, { process: proc, terminal, vault: storeVault(null) });
  try {
    await waitFor(() => proc.stdout.text.includes('Leave this running'), 20000, 'the ports to be open');
    assert.match(proc.stderr.text, rowRe('fwd', 'UP', 'orders', '.*'));
    assert.deepEqual(terminal.questions, []);
    assertKeyAlone(w);
  } finally {
    proc.emit('SIGTERM');
  }
  assert.equal(await done, 0);
  const v = await world({ portforwards: await forward(), local: false, value: null });
  putKey(v);
  const refused = fakeProcess({ stdin: { isTTY: true } });
  assert.equal(await main(['portforward', '--all'], v.env, { process: refused, terminal: fakeTerminal([VALUE]), vault: storeVault(null) }), 1);
  assert.match(refused.stderr.text, new RegExp(`SKIPPED +orders +ssh exited with code 255; the key alone was tried: ${NAME} is not set`));
  assertKeyAlone(v);
  assertNoLeak(v, [refused.stderr.text]);
});

test('doctor: a target behind a first server with an identityFile and no value is checked with the key alone; a refused key says why', LIMIT, async () => {
  const w = await world({ targets: [tvs('a', { identityFile: KEY })], value: null, local: false });
  delete w.env[key('FAKE', 'SSH', 'ASK')];
  putKey(w);
  const proc = fakeProcess();
  assert.equal(await main(['doctor'], w.env, { process: proc, vault: storeVault(null) }), 0, proc.stdout.text);
  assert.match(proc.stdout.text, /tvs +a +OK/);
  assertKeyAlone(w);
  const v = await world({ targets: [tvs('a', { identityFile: KEY })], value: null, local: false });
  putKey(v);
  const second = fakeProcess();
  assert.equal(await main(['doctor'], v.env, { process: second, vault: storeVault(null) }), 1);
  assert.match(second.stdout.text, new RegExp(`its first server failed: ssh exited with code 255; the key alone was tried: ${NAME} is not set`));
  assertKeyAlone(v);
  assertNoLeak(v, [second.stdout.text]);
});

test('start: a wrong value goes to one server once, whether an ssh target, the tunnel of a cluster or a service tunnel uses it', LIMIT, async () => {
  const w = await world({
    ssh: [web], kubernetes: [{ name: 'lab' }], targets: [tvs('a')], value: WRONG,
  });
  const run = await begin(w, { terminal: fakeTerminal([]), vault: storeVault(null) });
  const err = run.proc.stderr.text;
  const after = `ssh exited with code 255 after it got ${NAME}; if the server refused it, replace it`;
  const notTried = `not tried: an earlier login of web1 failed after it got ${NAME}`;
  assert.equal(said(w, 'target_skipped', 'web1'), after);
  assert.equal(said(w, 'target_skipped', 'lab'), notTried);
  assert.equal(said(w, 'target_skipped', 'a'), notTried);
  assert.equal(asked(w).length, 1, 'the server got the value once');
  assert.equal(masters(w).length, 1);
  assert.equal(err.match(new RegExp(`${NAME} came from the variable ${NAME}`, 'g')).length, 1);
  assertNoLeak(w, [err]);
});

test('start: another account on the same host is another server: each is tried once with the value', LIMIT, async () => {
  // The ssh target and the cluster are to another account: User in options, so the first server is another one.
  const w = await world({
    ssh: [{ ...web, options: ['User=ops'] }], kubernetes: [{ name: 'lab', tunnel: { host: 'bastion1', passwordEnv: NAME, options: ['User=ops'] } }], targets: [tvs('a')], value: WRONG,
  });
  const run = await begin(w, { terminal: fakeTerminal([]), vault: storeVault(null) });
  const err = run.proc.stderr.text;
  const after = `ssh exited with code 255 after it got ${NAME}; if the server refused it, replace it`;
  assert.equal(said(w, 'target_skipped', 'web1'), after);
  assert.equal(said(w, 'target_skipped', 'lab'), `not tried: an earlier login of web1 failed after it got ${NAME}`);
  assert.equal(said(w, 'target_skipped', 'a'), after);
  assert.equal(asked(w).length, 2);
  // The way out of the first server is said once, as a line of start.
  assert.equal(err.match(new RegExp(`${NAME} came from the variable ${NAME}`, 'g')).length, 2);
});

test('start: a right value logs in to each of the three, and never reaches kubectl', LIMIT, async () => {
  const w = await world({ ssh: [web], kubernetes: [{ name: 'lab' }], targets: [tvs('a')] });
  const run = await begin(w, { terminal: fakeTerminal([]), vault: storeVault(null) });
  const err = run.proc.stderr.text;
  assert.match(err, rowRe('ssh', 'UP', 'web1', '.*'));
  assert.match(err, rowRe('kube', 'UP', 'lab', '.*'));
  assert.match(err, rowRe('tvs', 'UP', 'a', '.*'));
  assert.equal(asked(w).length, 3);
  assert.ok(asked(w).every((one) => one.right));
  assert.ok(lines(w.logs.kubectl).length > 0, 'kubectl ran');
  assertNoLeak(w, [err]);
});

test('start: a tunnel port of a cluster that something holds is said before any ssh, with the text of ksproxy portforward', LIMIT, async () => {
  const w = await world({ kubernetes: [{ name: 'lab' }] });
  const { localPort } = w.inventory.kubernetes[0].tunnel;
  const holder = net.createServer();
  await new Promise((resolve) => { holder.listen(localPort, '127.0.0.1', resolve); });
  try {
    const run = await begin(w, { terminal: fakeTerminal([]), vault: storeVault(null) });
    assert.equal(said(w, 'target_skipped', 'lab'), `port ${localPort} of its tunnel is already in use`);
    assert.equal(masters(w).length, 0);
  } finally {
    await new Promise((resolve) => { holder.close(resolve); });
  }
});

test('start: a key that was enough for the first server: the value is said not needed and not remembered', LIMIT, async () => {
  const w = await world({ targets: [tvs('a')], value: null });
  w.env[key('FAKE', 'SSH', 'ASK')] = 'hostkey';
  const terminal = fakeTerminal([VALUE, 'yes']);
  const vault = storeVault(null);
  const run = await begin(w, { terminal, vault });
  const err = run.proc.stderr.text;
  assert.match(err, rowRe('tvs', 'UP', 'a', '.*'));
  assert.match(err, new RegExp(`the tunnel of a: ${NAME} was not needed: ssh logged in without it`));
  assert.deepEqual(vault.store.written, []);
  assert.equal(terminal.questions.length, 2);
  assert.match(terminal.questions[1], /^ssh of the tunnel of a: The authenticity of host/);
});

test('start and reconnect: the tunnel of a cluster that never asked for the value opens with a note; a reconnect logs in again', LIMIT, async () => {
  const w = await world({ kubernetes: [{ name: 'lab' }], value: null });
  delete w.env[key('FAKE', 'SSH', 'ASK')];
  const steps = path.join(w.base, 'steps');
  w.env[key('FAKE', 'SSH', 'ASK', 'FILE')] = steps;
  const vault = storeVault(VALUE);
  const run = await begin(w, { terminal: fakeTerminal([]), vault });
  await waitFor(() => fs.existsSync(w.controlSocket), 20000, 'the control socket');
  assert.equal(said(w, 'target_warn', 'lab'), `${NAME} was not needed: ssh logged in without it`);
  assert.deepEqual(vault.store.written, []);
  // The reconnect: the value is looked up again and the ssh of the tunnel asks through the helper, once.
  fs.writeFileSync(steps, 'password');
  const reads = vault.store.reads;
  const messages = [];
  assert.deepEqual(await askControl(w.controlSocket, 'lab', (message) => messages.push(message)), { end: 0 });
  assert.equal(vault.store.reads, reads + 1);
  assert.equal(asked(w).length, 1);
  assert.doesNotMatch(masters(w).at(-1).join(' '), /BatchMode=yes/);
  assertNoLeak(w, [run.proc.stderr.text]);
});

test('reconnect: a shared connection that answers is kept without a lookup; one that is gone is opened with the value looked up again', LIMIT, async () => {
  const w = await world({ targets: [tvs('a')], value: null });
  const vault = storeVault(VALUE);
  const run = await begin(w, { terminal: fakeTerminal([]), vault });
  await waitFor(() => fs.existsSync(w.controlSocket), 20000, 'the control socket');
  assert.match(run.proc.stderr.text, rowRe('tvs', 'UP', 'a', '.*'));
  const reads = vault.store.reads;
  const reconnect = async () => {
    const messages = [];
    const result = await askControl(w.controlSocket, 'a', (message) => messages.push(message));
    return { messages, result };
  };
  assert.deepEqual((await reconnect()).result, { end: 0 });
  assert.equal(masters(w).length, 1);
  assert.equal(vault.store.reads, reads, 'no lookup while the connection answers');
  // The connection is gone: the reconnect looks the value up again, once, and logs in with it, without BatchMode=yes.
  for (const name of fs.readdirSync(w.socketDir).filter((one) => one.startsWith('tnl-'))) fs.rmSync(path.join(w.socketDir, name));
  const again = await reconnect();
  assert.deepEqual(again.result, { end: 0 });
  assert.equal(masters(w).length, 2);
  assert.equal(vault.store.reads, reads + 1);
  assert.doesNotMatch(masters(w)[1].join(' '), /BatchMode=yes/);
  assert.equal(asked(w).length, 2);
  // A changed password: the reconnect ends with the text of the first server and its way out comes first.
  vault.store.value = WRONG;
  for (const name of fs.readdirSync(w.socketDir).filter((one) => one.startsWith('tnl-'))) fs.rmSync(path.join(w.socketDir, name));
  const refused = await reconnect();
  assert.deepEqual(refused.result, { end: 1 });
  assert.deepEqual(refused.messages.at(-1), { line: `tvs a SKIPPED ssh exited with code 255 after it got ${NAME}; if the server refused it, replace it` });
  assert.match(run.proc.stderr.text, new RegExp(`to replace ${NAME}, run: ksproxy secrets set ${NAME}`));
  assertNoLeak(w, [run.proc.stderr.text]);
});

test('start and reconnect: a port forward through a new server with passwordEnv opens with the value, and a reconnect looks it up again', LIMIT, async () => {
  const forward = {
    name: 'orders', to: 'db1.example.com:5432', host: 'bastion1', passwordEnv: NAME, localPort: 0,
  };
  const [port] = await new Promise((resolve) => {
    const probe = net.createServer().listen(0, '127.0.0.1', () => {
      const { port: free } = probe.address();
      probe.close(() => resolve([free]));
    });
  });
  const w = await world({ portforwards: { ssh: [{ ...forward, localPort: port }] }, value: null });
  const vault = storeVault(VALUE);
  const run = await begin(w, { terminal: fakeTerminal([]), vault });
  await waitFor(() => fs.existsSync(w.controlSocket), 20000, 'the control socket');
  assert.match(run.proc.stderr.text, rowRe('fwd', 'UP', 'orders', '.*'));
  assert.equal(asked(w).length, 1);
  for (const name of fs.readdirSync(w.socketDir).filter((one) => one.startsWith('tnl-'))) fs.rmSync(path.join(w.socketDir, name));
  const reads = vault.store.reads;
  const messages = [];
  const result = await askControl(w.controlSocket, 'orders', (message) => messages.push(message));
  assert.deepEqual(result, { end: 0 });
  assert.equal(vault.store.reads, reads + 1);
  assert.equal(asked(w).length, 2);
  // Refused at the next reconnect: the way out goes to the command first.
  vault.store.value = WRONG;
  for (const name of fs.readdirSync(w.socketDir).filter((one) => one.startsWith('tnl-'))) fs.rmSync(path.join(w.socketDir, name));
  const refused = [];
  assert.deepEqual(await askControl(w.controlSocket, 'orders', (message) => refused.push(message)), { end: 1 });
  assert.deepEqual(refused[0], { error: `to replace ${NAME}, run: ksproxy secrets set ${NAME}` });
  assertNoLeak(w, [run.proc.stderr.text]);
});

test('doctor: a target behind a first server with passwordEnv is checked with the value and nothing is saved; a wrong one says its way out', LIMIT, async () => {
  for (const [value, ok] of [[VALUE, true], [WRONG, false]]) {
    const w = await world({ targets: [tvs('a')], value, local: false });
    const vault = storeVault(null);
    const proc = fakeProcess();
    const code = await main(['doctor'], w.env, { process: proc, vault });
    const out = proc.stdout.text;
    assert.equal(code, ok ? 0 : 1, out);
    if (ok) assert.match(out, /tvs +a +OK/);
    else {
      assert.match(out, new RegExp(`its first server failed: ssh exited with code 255 after it got ${NAME}`));
      assert.match(out, new RegExp(`${NAME} came from the variable ${NAME}: change it and start again`));
    }
    assert.equal(asked(w).length, 1);
    assert.deepEqual(vault.store.written, []);
    assertNoLeak(w, [out]);
  }
});

test('ksproxy portforward: a new server with passwordEnv logs in with the value of the variable, and the variable reaches no program', LIMIT, async () => {
  const [port] = await new Promise((resolve) => {
    const probe = net.createServer().listen(0, '127.0.0.1', () => {
      const { port: free } = probe.address();
      probe.close(() => resolve([free]));
    });
  });
  const w = await world({
    portforwards: {
      ssh: [{
        name: 'orders', to: 'db1.example.com:5432', host: 'bastion1', passwordEnv: NAME, localPort: port,
      }],
    },
    local: false,
  });
  const proc = fakeProcess({ stdin: { isTTY: true } });
  const terminal = fakeTerminal([]);
  const done = main(['portforward', '--all'], w.env, { process: proc, terminal, vault: storeVault(null) });
  try {
    await waitFor(() => proc.stdout.text.includes('Leave this running'), 20000, 'the ports to be open');
    assert.match(proc.stderr.text, rowRe('fwd', 'UP', 'orders', '.*'));
    assert.deepEqual(asked(w).map((one) => one.right), [true]);
    assert.equal(terminal.stops, 0);
  } finally {
    proc.emit('SIGTERM');
  }
  assert.equal(await done, 0);
  // The stop ends a question in the terminal too, such as the passphrase of the store.
  assert.equal(terminal.stops, 1);
  assertNoLeak(w, [proc.stderr.text, proc.stdout.text]);
});

test('ksproxy portforward: a value that is not found is the reason, never a question; a helper that cannot start ends the run', LIMIT, async () => {
  const forwards = {
    ssh: [{
      name: 'orders', to: 'db1.example.com:5432', host: 'bastion1', passwordEnv: NAME, localPort: 0,
    }],
  };
  const [port] = await new Promise((resolve) => {
    const probe = net.createServer().listen(0, '127.0.0.1', () => {
      const { port: free } = probe.address();
      probe.close(() => resolve([free]));
    });
  });
  forwards.ssh[0].localPort = port;
  const w = await world({ portforwards: forwards, local: false, value: null });
  const terminal = fakeTerminal([VALUE]);
  const proc = fakeProcess({ stdin: { isTTY: true } });
  const code = await main(['portforward', '--all'], w.env, { process: proc, terminal, vault: storeVault(null) });
  assert.equal(code, 1);
  assert.match(proc.stderr.text, new RegExp(`SKIPPED +orders +${NAME} is not set`));
  assert.deepEqual(terminal.questions, []);
  assert.equal(masters(w).length, 0);
  const broken = fakeProcess({ stdin: { isTTY: true } });
  const failed = await main(['portforward', '--all'], w.env, {
    process: broken, terminal, vault: storeVault(null), openAskpass: async () => { throw new Error('no helper today'); },
  });
  assert.equal(failed, 1);
  assert.match(broken.stderr.text, /the ssh helper could not start: no helper today/);
});

test('without the helper a route with passwordEnv opens nothing: start, doctor and ksproxy portforward say it was not looked up', LIMIT, async () => {
  const none = async () => null;
  const notLooked = `${NAME} was not looked up for this connection`;
  const w = await world({ targets: [tvs('a')] });
  const run = await begin(w, { terminal: fakeTerminal([]), vault: storeVault(null), openAskpass: none });
  assert.equal(said(w, 'target_skipped', 'a'), notLooked);
  // doctor checks a project without a running session.
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  runs.delete(run);
  const proc = fakeProcess();
  assert.equal(await main(['doctor'], w.env, { process: proc, openAskpass: none }), 1);
  assert.match(proc.stdout.text, new RegExp(`its first server failed: ${notLooked}`));
  const [port] = await new Promise((resolve) => {
    const probe = net.createServer().listen(0, '127.0.0.1', () => {
      const { port: free } = probe.address();
      probe.close(() => resolve([free]));
    });
  });
  const pf = await world({
    portforwards: {
      ssh: [{
        name: 'orders', to: 'db1.example.com:5432', host: 'bastion1', passwordEnv: NAME, localPort: port,
      }],
    },
    local: false,
  });
  const forward = fakeProcess({ stdin: { isTTY: true } });
  assert.equal(await main(['portforward', '--all'], pf.env, {
    process: forward, terminal: fakeTerminal([]), vault: storeVault(null), openAskpass: none,
  }), 1);
  assert.match(forward.stderr.text, new RegExp(`SKIPPED +orders +${NAME} was not looked up`));
  assert.equal(masters(w).length + masters(pf).length, 0);
  // A refused value in ksproxy portforward: the way out is a line of the run.
  pf.env[NAME] = WRONG;
  const refused = fakeProcess({ stdin: { isTTY: true } });
  assert.equal(await main(['portforward', '--all'], pf.env, { process: refused, terminal: fakeTerminal([]), vault: storeVault(null) }), 1);
  assert.match(refused.stderr.text, new RegExp(`${NAME} came from the variable ${NAME}: change it and start again`));
  assert.equal(asked(pf).length, 1);
  assertNoLeak(pf, [refused.stderr.text, run.proc.stderr.text]);
});

// A secret that two places of the file name under two field names: each line says the field of its own place. The
// reviewer comes first in the file, so a lookup under a name that matches no place gives the reviewer's field.
test('a secret shared by a reviewer and a port forward: start and doctor name the field of the port forward', LIMIT, async () => {
  const localPort = await new Promise((resolve) => {
    const probe = net.createServer().listen(0, '127.0.0.1', () => {
      const { port } = probe.address();
      probe.close(() => resolve(port));
    });
  });
  // The target behind another server makes start open the first servers, the one of the port forward among them.
  const w = await world({
    targets: [entry('a', { host: 'bastion2' })],
    portforwards: {
      ssh: [{
        name: 'orders', to: 'db1.example.com:5432', host: 'bastion1', localPort, credentials: { password: { from: 'secret', key: 'PW' } },
      }],
    },
    value: null,
  });
  const file = path.join(w.env[key('CONFIG_DIR')], 'inventory.json');
  const reviewers = { main: { baseUrl: 'https://api.example.com/v1', model: 'm', credentials: { apiKey: { from: 'secret', key: 'PW' } } } };
  fs.writeFileSync(file, JSON.stringify({ ...JSON.parse(fs.readFileSync(file, 'utf8')), reviewers }));
  const run = await begin(w, { vault: storeVault(null) });
  assert.match(said(w, 'target_skipped', 'orders'), /^credentials\.password: secrets PW is not set; run ksproxy secrets set PW$/);
  run.proc.emit('SIGINT');
  await run.done;
  const proc = fakeProcess();
  await main(['doctor'], w.env, { process: proc, vault: storeVault(null) });
  assert.match(proc.stdout.text, /fwd +orders +FAIL +credentials\.password: secrets PW is not set/);
  assert.doesNotMatch(proc.stdout.text, /apiKey: secrets PW is not set[^\n]*orders|orders +FAIL +credentials\.apiKey/);
});

// A secret that a reviewer shares with a port forward or its cluster: start, reconnect and doctor each name the field of
// the place that the line is about.
const freePort = () => new Promise((resolve) => {
  const probe = net.createServer().listen(0, '127.0.0.1', () => {
    const { port } = probe.address();
    probe.close(() => resolve(port));
  });
});
const SHARED = { from: 'secret', key: 'PW' };

async function namedByAll(portforwards, name, field) {
  const w = await world({ targets: [entry('a', { host: 'bastion2' })], portforwards, value: null });
  const file = path.join(w.env[key('CONFIG_DIR')], 'inventory.json');
  const reviewers = { main: { baseUrl: 'https://api.example.com/v1', model: 'm', credentials: { apiKey: SHARED } } };
  fs.writeFileSync(file, JSON.stringify({ ...JSON.parse(fs.readFileSync(file, 'utf8')), reviewers }));
  const row = new RegExp(`(^|: )${field.replaceAll('.', '\\.')}: secrets PW is not set; run ksproxy secrets set PW`);
  const run = await begin(w, { vault: storeVault(null) });
  assert.match(said(w, 'target_skipped', name), row, 'start');
  await waitFor(() => fs.existsSync(w.controlSocket), 20000, 'the control socket');
  const messages = [];
  await askControl(w.controlSocket, name, (message) => messages.push(message));
  assert.match(messages.map((one) => one.line ?? one.error ?? '').join('\n'), new RegExp(`SKIPPED .*${field.replaceAll('.', '\\.')}: secrets PW`), 'reconnect');
  run.proc.emit('SIGINT');
  await run.done;
  const proc = fakeProcess();
  await main(['doctor'], w.env, { process: proc, vault: storeVault(null) });
  assert.match(proc.stdout.text, new RegExp(`fwd +${name} +FAIL .*${field.replaceAll('.', '\\.')}: secrets PW`), 'doctor');
}

test('a shared secret of a port forward: its reconnect names the field of the port forward', LIMIT, async () => {
  await namedByAll({
    ssh: [{
      name: 'orders', to: 'db1.example.com:5432', host: 'bastion1', localPort: await freePort(), credentials: { password: SHARED },
    }],
  }, 'orders', 'credentials.password');
});

test('a shared secret of the kubeconfig of a port forward cluster: each line names its field', LIMIT, async () => {
  await namedByAll({
    kubernetes: [{
      name: 'cache', to: 'cache.billing.svc:6379', localPort: await freePort(), credentials: { kubeconfig: SHARED },
    }],
  }, 'cache', 'credentials.kubeconfig');
});

test('a shared secret of the tunnel of a port forward cluster: each line names its field', LIMIT, async () => {
  const kubeconfig = path.join(tempDir('ks-sf-'), 'cache.yaml');
  fs.writeFileSync(kubeconfig, 'apiVersion: v1\n', { mode: 0o600 });
  await namedByAll({
    kubernetes: [{
      name: 'cache', to: 'cache.billing.svc:6379', localPort: await freePort(), kubeconfig,
      tunnel: {
        host: 'bastion1', localPort: await freePort(), remote: '127.0.0.1:6443', credentials: { password: SHARED },
      },
    }],
  }, 'cache', 'tunnel.credentials.password');
});

test('start: a port forward that logs in without its password is named as it is printed, to the login and in the line', LIMIT, async () => {
  const w = await world({
    portforwards: {
      ssh: [{
        name: 'orders', to: 'db1.example.com:5432', host: 'bastion1', passwordEnv: NAME, localPort: await freePort(),
      }],
    },
  });
  delete w.env[key('FAKE', 'SSH', 'ASK')];
  const targets = [];
  const run = await begin(w, {
    openAskpass: async (options) => {
      const opened = await openAskpass(options);
      const login = (args) => {
        targets.push(args.target);
        return opened.askpass.login(args);
      };
      return { ...opened, askpass: { ...opened.askpass, login } };
    },
  });
  assert.match(run.proc.stderr.text, /^port forward orders: B1_PASSWORD was not needed: ssh logged in without it$/m);
  assert.deepEqual(targets, ['port forward orders']);
});

test('one shared secret for the kubeconfig and the tunnel of a port forward cluster: each line names the kubeconfig', LIMIT, async () => {
  await namedByAll({
    kubernetes: [{
      name: 'cache', to: 'cache.billing.svc:6379', localPort: await freePort(), credentials: { kubeconfig: SHARED },
      tunnel: {
        host: 'bastion1', localPort: await freePort(), remote: '127.0.0.1:6443', credentials: { password: SHARED },
      },
    }],
  }, 'cache', 'credentials.kubeconfig');
});
