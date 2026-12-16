import test from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import {
  STOP_ELSEWHERE, ScreenStream, quitQuestion, readyGate, runDoctor, runReconnect, screenStore, standIn, startProject,
  talkers,
} from '../src/interactive/actions.js';
import { makeShared } from '../src/interactive/terminals.js';
import { QUESTIONS_STOPPED } from '../src/terminal.js';
import { LOCKED, WRONG_PASSPHRASE, vaultAccess } from '../src/vault-access.js';
import {
  controlSocketPath, sessionDir, vaultDir, withProject,
} from '../src/paths.js';
import { reconnectCommand } from '../src/reconnect-cli.js';
import { makeStream } from './start-helpers.js';
import { tempDir } from './temp.js';

// The pieces of src/interactive/actions.js on their own: the streams of a start in the screen, the one store of the
// screen, the gate of everyReady, the texts, doctor and reconnect with stand-ins. The main loop that joins them is
// tested in test/interactive-loop.test.js.

const FAST = { N: 1024, r: 8, p: 1 };
const PASSPHRASE = 'pass-phrase-k2m9';
const SECRET = 'shop-secret-made-up-41';

test('the texts: the question of quit names the projects of the screen in order, and a project of another terminal', () => {
  assert.equal(quitQuestion(['shop']), 'This stops shop. Quit? y/n');
  assert.equal(quitQuestion(['billing', 'shop']), 'This stops billing and shop. Quit? y/n');
  assert.equal(quitQuestion(['billing', 'default', 'shop']), 'This stops billing, default and shop. Quit? y/n');
  assert.equal(STOP_ELSEWHERE, 'Stop it with Ctrl-C in its terminal.');
});

test('a stream of a start writes its lines while the screen is not full, with the prefix, and a log line as it is', () => {
  const real = makeStream();
  real.isTTY = true;
  real.columns = 77;
  const kept = [];
  let full = false;
  const stream = new ScreenStream(real, '[shop] ', { shown: () => !full, keep: (line) => kept.push(line) });
  assert.equal(stream.isTTY, true);
  assert.equal(stream.columns, 77);
  assert.equal(stream.write('one\ntw'), true);
  assert.equal(real.text, '[shop] one\n');
  stream.write('o\n');
  assert.equal(stream.writeWhole('14:02:11 ssh web1 UP\n'), true);
  assert.equal(real.text, '[shop] one\n[shop] two\n14:02:11 ssh web1 UP\n');
  // While the screen is full nothing is written: a log line is dropped, as it is in the log file; a line of the start
  // itself is kept without its prefix, and a blank line is not kept.
  full = true;
  stream.write('could not write audit log\n\n  \nhalf');
  stream.writeWhole('14:02:12 ssh web1 DOWN\n');
  assert.equal(real.text, '[shop] one\n[shop] two\n14:02:11 ssh web1 UP\n');
  assert.deepEqual(kept, ['could not write audit log']);
  stream.flush();
  assert.deepEqual(kept, ['could not write audit log', 'half']);
  stream.flush();
  assert.deepEqual(kept, ['could not write audit log', 'half']);
  // The rest of a line is written with an end once the session is over, when the screen is not full.
  full = false;
  stream.write('last');
  stream.flush();
  assert.ok(real.text.endsWith('[shop] last\n'));
});

test('an error of the real stream reaches the listeners of the stream of a start, when it has any', () => {
  const stream = new ScreenStream(makeStream(), '', { shown: () => true, keep: () => {} });
  stream.fail(new Error('nobody listens'));
  const seen = [];
  stream.on('error', (err) => seen.push(err.message));
  stream.fail(new Error('EIO'));
  assert.deepEqual(seen, ['EIO']);
});

test('the stand-in process of a start: two streams of its own, the real input, pid and program', () => {
  const real = {
    stdout: makeStream(), stderr: makeStream(), stdin: { isTTY: true }, pid: 4242, execPath: '/usr/bin/node',
  };
  const proc = standIn(real, '[billing] ', { shown: () => true, keep: () => {} });
  assert.ok(proc instanceof EventEmitter);
  assert.equal(proc.stdin, real.stdin);
  assert.equal(proc.pid, 4242);
  assert.equal(proc.execPath, '/usr/bin/node');
  proc.stdout.write('out\n');
  proc.stderr.write('err\n');
  assert.equal(real.stdout.text, '[billing] out\n');
  assert.equal(real.stderr.text, '[billing] err\n');
});

test('everyReady of the gate settles at once when nothing holds it, else once the last holder lets go', async () => {
  const gate = readyGate();
  await gate.wait();
  const first = gate.hold();
  const second = gate.hold();
  let settled = false;
  const waiting = gate.wait().then(() => { settled = true; });
  first();
  first();
  await new Promise((resolve) => { setImmediate(resolve); });
  assert.equal(settled, false);
  second();
  await waiting;
  assert.equal(settled, true);
  await gate.wait();
});

// A thin terminal of a start, as terminalFor gives one, played by the test: each question waits until the test
// answers it; a stop ends a block of hidden questions at once, and its question.
function thin(name) {
  const t = {
    name, canAsk: true, own: false, asked: [], waiting: [],
  };
  const stopped = new AbortController();
  t.stop = () => stopped.abort();
  Object.defineProperty(t, 'stopped', { get: () => stopped.signal.aborted });
  t.exclusive = async (fn, { hidden = false } = {}) => {
    if (!hidden) return fn();
    if (t.stopped) throw new Error(QUESTIONS_STOPPED);
    const ended = new Promise((resolve, reject) => {
      stopped.signal.addEventListener('abort', () => reject(new Error(QUESTIONS_STOPPED)), { once: true });
    });
    ended.catch(() => {});
    return Promise.race([fn(), ended]);
  };
  t.ask = (prompt) => {
    t.asked.push(prompt);
    return new Promise((resolve) => {
      t.waiting.push(resolve);
      stopped.signal.addEventListener('abort', () => resolve({ cancelled: true }), { once: true });
    });
  };
  t.answer = (value) => t.waiting.shift()(value === null ? { cancelled: true } : { value });
  t.notes = [];
  t.note = (text) => t.notes.push(text);
  return t;
}

const until = async (predicate, what) => {
  const deadline = Date.now() + 10000;
  while (!predicate()) {
    if (Date.now() > deadline) throw new Error(`timed out waiting for ${what}`);
    // eslint-disable-next-line no-await-in-loop
    await new Promise((resolve) => { setTimeout(resolve, 5); });
  }
};

// A store with a passphrase, made with the small numbers of scrypt, holding SECRET under the name SHOP_KEY; and the
// store of the screen on it, its env given lazily, so that a test sees when it is read.
async function passphraseStore() {
  const base = fs.realpathSync(tempDir('ksp-store-'));
  const env = { KSPROXY_STATE_DIR: path.join(base, 'st'), HOME: base };
  const maker = vaultAccess({
    env,
    terminal: {
      canAsk: true, exclusive: (fn) => fn(), ask: async () => ({ value: PASSPHRASE }), note() {}, stopped: false,
    },
    platform: 'linux',
    scrypt: FAST,
  });
  assert.deepEqual(await maker.write('secret', 'SHOP_KEY', SECRET), { ok: true });
  let read = 0;
  const store = screenStore(() => {
    read += 1;
    return env;
  }, { access: (options) => vaultAccess({ ...options, platform: 'linux', scrypt: FAST }) });
  return { store, envReads: () => read, env };
}

test('one store for the screen: the passphrase is asked once, through the terminal of the start that reads first', async () => {
  const { store, envReads, env } = await passphraseStore();
  assert.equal(envReads(), 0, 'the env of the store is read at its first use');
  const shop = thin('shop');
  const billing = thin('billing');
  const shopStore = store.forStart(shop);
  const billingStore = store.forStart(billing);
  assert.equal(shopStore.exists(), true);
  assert.equal(shopStore.needsPassphrase(), true);
  const reading = shopStore.read('secret', 'SHOP_KEY');
  await until(() => shop.asked.length === 1, 'the question of shop');
  assert.equal(envReads(), 1);
  shop.answer(PASSPHRASE);
  assert.equal((await reading).value, SECRET);
  assert.equal(billingStore.needsPassphrase(), false);
  assert.equal((await billingStore.read('secret', 'SHOP_KEY')).value, SECRET);
  assert.deepEqual(billing.asked, []);
  assert.equal(envReads(), 1);
  // The other uses of the store go through as they are.
  assert.deepEqual(await billingStore.write('secret', 'BILLING_KEY', 'made-up-7'), { ok: true });
  assert.deepEqual((await billingStore.list()).items.map((item) => item.name).sort(), ['BILLING_KEY', 'SHOP_KEY']);
  assert.ok((await billingStore.itemPath('secret', 'BILLING_KEY')).path.startsWith(vaultDir(env)));
  assert.deepEqual(await billingStore.remove('secret', 'BILLING_KEY'), { removed: true });
  billingStore.forgetLock();
  assert.equal(shopStore.exists(), true);
  assert.equal((await shopStore.read('secret', 'SHOP_KEY')).value, SECRET, 'the key is kept: forgetLock drops a lock only');
});

test('forgetLock before any use reads nothing', async () => {
  const { store, envReads } = await passphraseStore();
  store.forStart(thin('shop')).forgetLock();
  assert.equal(envReads(), 0);
});

test('the stop of the start that asks ends only its own question: a start that waited for the same unlock asks its own', async () => {
  const { store } = await passphraseStore();
  const shop = thin('shop');
  const billing = thin('billing');
  const shopStore = store.forStart(shop);
  const billingStore = store.forStart(billing);
  const fromShop = shopStore.read('secret', 'SHOP_KEY');
  await until(() => shop.asked.length === 1, 'the question of shop');
  const fromBilling = billingStore.read('secret', 'SHOP_KEY');
  shop.stop();
  assert.deepEqual(await fromShop, { error: LOCKED });
  await until(() => billing.asked.length === 1, 'the question of billing');
  billing.answer(PASSPHRASE);
  assert.equal((await fromBilling).value, SECRET);
  assert.deepEqual(shop.asked.length, 1);
  // A write of a start that stopped is refused, and tried no second time.
  assert.deepEqual(await shopStore.write('secret', 'X', 'y'), { error: LOCKED });
});

test('a lock of its own stays for that start, as in ksproxy start; another start that never asked asks its own', async () => {
  const { store } = await passphraseStore();
  const shop = thin('shop');
  const billing = thin('billing');
  const shopStore = store.forStart(shop);
  const billingStore = store.forStart(billing);
  const first = shopStore.read('secret', 'SHOP_KEY');
  await until(() => shop.asked.length === 1, 'the question of shop');
  shop.answer(null);
  assert.deepEqual(await first, { error: LOCKED });
  assert.deepEqual(await shopStore.read('secret', 'SHOP_KEY'), { error: LOCKED });
  assert.equal(shop.asked.length, 1, 'no second question for shop');
  const fromBilling = billingStore.read('secret', 'SHOP_KEY');
  await until(() => billing.asked.length === 1, 'the question of billing');
  billing.answer(null);
  assert.deepEqual(await fromBilling, { error: LOCKED });
  assert.equal(billing.asked.length, 1, 'billing is not asked twice either');
  assert.deepEqual(await shopStore.read('secret', 'SHOP_KEY'), { error: LOCKED });
  assert.equal(shop.asked.length, 1, 'nor shop, after billing gave up');
  // forgetLock, as a reconnect of shop calls it, asks shop again.
  shopStore.forgetLock();
  const again = shopStore.read('secret', 'SHOP_KEY');
  await until(() => shop.asked.length === 2, 'the second question of shop');
  shop.answer(PASSPHRASE);
  assert.equal((await again).value, SECRET);
  assert.equal((await billingStore.read('secret', 'SHOP_KEY')).value, SECRET, 'billing uses the key that shop unlocked');
});

test('what the store says goes to the terminal of the start that asked: a wrong passphrase, to shop only', async () => {
  const { store } = await passphraseStore();
  const shop = thin('shop');
  const billing = thin('billing');
  const reading = store.forStart(shop).read('secret', 'SHOP_KEY');
  await until(() => shop.asked.length === 1, 'the question of shop');
  shop.answer('made-up-wrong');
  await until(() => shop.asked.length === 2, 'the second try of shop');
  shop.answer(PASSPHRASE);
  assert.equal((await reading).value, SECRET);
  assert.deepEqual(shop.notes, [WRONG_PASSPHRASE]);
  assert.equal((await store.forStart(billing).read('secret', 'SHOP_KEY')).value, SECRET);
  assert.deepEqual(billing.notes, []);
});

test('doctor runs as its own program with the project, and gives its exit code; Ctrl-C reaches it as SIGINT', async () => {
  const runs = [];
  const fake = (command, args, options) => {
    const child = new EventEmitter();
    child.killed = [];
    child.kill = (signal) => child.killed.push(signal);
    runs.push({
      command, args, options, child,
    });
    return child;
  };
  const env = { KSPROXY_PROJECT: 'other', PATH: '/bin' };
  const said = [];
  const shop = runDoctor('shop', {
    env, execPath: '/usr/bin/node', spawn: fake, say: (text) => said.push(text),
  });
  assert.equal(runs[0].command, '/usr/bin/node');
  // The flag of the shebang of the bin comes first: SIGUSR1 never opens the inspector, not even before the bin listens.
  assert.equal(runs[0].args[0], '--disable-sigusr1');
  assert.deepEqual(runs[0].args.slice(2), ['doctor', '--project', 'shop']);
  assert.ok(runs[0].args[1].endsWith(path.join('bin', 'ksproxy.js')));
  assert.equal(runs[0].options.stdio, 'inherit');
  assert.deepEqual(runs[0].options.env, { PATH: '/bin' });
  shop.interrupt();
  assert.deepEqual(runs[0].child.killed, ['SIGINT']);
  runs[0].child.emit('exit', 1, null);
  assert.equal(await shop.done, 1);
  const byDefault = runDoctor(null, {
    env, execPath: '/usr/bin/node', spawn: fake, say: (text) => said.push(text),
  });
  assert.deepEqual(runs[1].args.slice(2), ['doctor']);
  runs[1].child.emit('exit', null, 'SIGINT');
  assert.equal(await byDefault.done, 1);
  const fine = runDoctor(null, { env, execPath: '/usr/bin/node', spawn: fake, say: () => {} });
  runs[2].child.emit('exit', 0, null);
  assert.equal(await fine.done, 0);
  const broken = runDoctor(null, {
    env, execPath: '/usr/bin/node', spawn: fake, say: (text) => said.push(text),
  });
  runs[3].child.emit('error', new Error('spawn EACCES'));
  assert.equal(await broken.done, 1);
  assert.deepEqual(said, ['cannot run ksproxy doctor: spawn EACCES']);
});

test('reconnect as ksproxy reconnect does: its lines and errors, and a Ctrl-C ends its wait and silences it', async () => {
  const base = fs.realpathSync(tempDir('ksp-reconnect-'));
  const env = { KSPROXY_CONFIG_DIR: path.join(base, 'cfg'), KSPROXY_STATE_DIR: path.join(base, 'st'), HOME: base };
  const out = [];
  const err = [];
  const none = runReconnect({ project: 'shop', target: 'web1' }, {
    env, out: (text) => out.push(text), err: (text) => err.push(text),
  });
  assert.equal(await none.done, 1);
  assert.deepEqual(err, ['no session — run: ksproxy start --project shop']);
  const odd = runReconnect({ project: null, target: 'web 1' }, {
    env, out: (text) => out.push(text), err: (text) => err.push(text),
  });
  assert.equal(await odd.done, 2);
  assert.equal(err.at(-1), 'usage: ksproxy reconnect [--project NAME] TARGET');
  assert.deepEqual(out, []);
});

test('a Ctrl-C ends the wait of a reconnect at once, and silences it: no line, no error and no browser after it', async () => {
  const out = [];
  const err = [];
  const opened = [];
  let told;
  let end;
  const command = (taken, env, ctx, { openBrowser, quietLogin }) => {
    told = {
      taken, env, ctx, quietLogin,
    };
    ctx.out('reconnecting web1');
    ctx.err('waiting for the login in the browser');
    openBrowser('http://127.0.0.1:9/login', { env });
    return new Promise((resolve) => { end = resolve; });
  };
  const env = { HOME: '/nowhere' };
  const cut = runReconnect({ project: 'shop', target: 'web1' }, {
    env, out: (text) => out.push(text), err: (text) => err.push(text), openBrowser: (href) => opened.push(href), command,
  });
  assert.deepEqual(told.taken, { project: 'shop', named: true, rest: ['web1'] });
  assert.equal(told.env, env);
  assert.equal(told.quietLogin, false);
  assert.deepEqual(out, ['reconnecting web1']);
  assert.deepEqual(err, ['waiting for the login in the browser']);
  assert.deepEqual(opened, ['http://127.0.0.1:9/login']);
  cut.interrupt();
  assert.equal(await cut.done, 1);
  told.ctx.out('web1 UP');
  told.ctx.err('late');
  assert.equal(told.ctx.usage('usage'), 2);
  end(0);
  assert.deepEqual(out, ['reconnecting web1']);
  assert.deepEqual(err, ['waiting for the login in the browser']);
  assert.deepEqual(opened, ['http://127.0.0.1:9/login']);
  const byDefault = runReconnect({ project: null, target: 'web1' }, {
    env, out: () => {}, err: () => {}, openBrowser: () => {}, quietLogin: true, command,
  });
  assert.equal(told.quietLogin, true);
  assert.deepEqual(told.taken, { project: null, named: true, rest: ['web1'] }, 'the default project, not any project');
  end(0);
  assert.equal(await byDefault.done, 0);
});

// A made-up running session of billing in env, with web1 selected, and its control socket, served by a made-up server
// that answers each request with answer. processStartedAt is set: isLive of ksproxy reconnect asks ps for it.
async function billingSession(env, answer) {
  const own = withProject(env, 'billing');
  const dir = sessionDir(own);
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, 'session.json'), JSON.stringify({
    version: 1, pid: process.pid, processStartedAt: Date.now() - 1000, targets: [{ kind: 'ssh', name: 'web1' }],
    selected: [{ kind: 'ssh', name: 'web1' }],
  }));
  const socket = controlSocketPath(own);
  fs.mkdirSync(path.dirname(socket), { recursive: true });
  const seen = { asked: 0, closed: 0 };
  const server = net.createServer((conn) => {
    conn.setEncoding('utf8');
    conn.on('error', () => {});
    conn.on('data', () => {
      seen.asked += 1;
      conn.write(answer);
    });
    conn.on('close', () => { seen.closed += 1; });
  });
  await new Promise((resolve) => { server.listen(socket, resolve); });
  return { seen, close: () => server.close() };
}

test('a Ctrl-C on a reconnect drops its connection: a start that waits without limit does not keep the screen alive', async () => {
  const base = fs.realpathSync(tempDir('ksp-reconnect-'));
  const env = { KSPROXY_CONFIG_DIR: path.join(base, 'cfg'), KSPROXY_STATE_DIR: path.join(base, 'st'), HOME: base };
  // As a start whose store waits for the passphrase typed in its own terminal.
  const billing = await billingSession(env, '{"wait":"passphrase"}\n');
  try {
    const err = [];
    const going = runReconnect({ project: 'billing', target: 'web1' }, { env, out: () => {}, err: (text) => err.push(text) });
    await until(() => err.length === 1, 'the wait of the reconnect');
    assert.deepEqual(err, ['waiting for the passphrase of the store in the terminal of start']);
    going.interrupt();
    assert.equal(await going.done, 1);
    await until(() => billing.seen.closed === 1, 'the server to see the connection close');
    assert.deepEqual(err, ['waiting for the passphrase of the store in the terminal of start'], 'nothing more is said');
  } finally {
    billing.close();
  }
});

test('a reconnect of the screen finds the session with signal 0 and runs no ps; ksproxy reconnect still asks ps', async () => {
  const base = fs.realpathSync(tempDir('ksp-reconnect-'));
  const env = { KSPROXY_CONFIG_DIR: path.join(base, 'cfg'), KSPROXY_STATE_DIR: path.join(base, 'st'), HOME: base };
  const billing = await billingSession(env, '{"line":"ssh web1 UP"}\n{"end":0}\n');
  // A ps of the test, first on PATH, that notes each run and knows no process.
  const bin = path.join(base, 'bin');
  const ran = path.join(base, 'ps-ran');
  fs.mkdirSync(bin);
  fs.writeFileSync(path.join(bin, 'ps'), `#!/bin/sh\necho ran >> '${ran}'\nexit 1\n`, { mode: 0o755 });
  const before = process.env.PATH;
  process.env.PATH = `${bin}:${before}`;
  try {
    const out = [];
    const screen = runReconnect({ project: 'billing', target: 'web1' }, { env, out: (text) => out.push(text), err: () => {} });
    assert.equal(await screen.done, 0);
    assert.deepEqual(out, ['ssh web1 UP']);
    assert.equal(fs.existsSync(ran), false, 'the screen runs no ps');
    const ctx = { out: () => {}, err: () => {}, usage: () => 2 };
    assert.equal(await reconnectCommand({ project: 'billing', named: true, rest: ['web1'] }, env, ctx), 0);
    assert.equal(fs.existsSync(ran), true, 'ksproxy reconnect checks the start time of the process with ps, as before');
  } finally {
    process.env.PATH = before;
    billing.close();
  }
});

test('talkers: a project talks while one of its asides runs, and not after the last one ended', async () => {
  const talking = talkers();
  assert.equal(talking.has('shop'), false);
  let endFirst;
  const first = talking.during('shop', () => new Promise((resolve) => { endFirst = resolve; }));
  const second = talking.during('shop', () => 'quick');
  assert.equal(talking.has('shop'), true);
  assert.equal(talking.has(null), false, 'the default is another project');
  assert.equal(await second, 'quick');
  assert.equal(talking.has('shop'), true, 'the first still runs');
  endFirst('done');
  assert.equal(await first, 'done');
  assert.equal(talking.has('shop'), false);
  await assert.rejects(talking.during(null, () => { throw new Error('a made-up failure'); }), /a made-up failure/);
  assert.equal(talking.has(null), false);
});

// The context of startProject without a screen: a screen that is full or aside as the test says, and the one real
// terminal of makeShared on a fake terminal input.
function startContext(kept) {
  const screen = {
    state: 'full', aside: async (fn) => fn(), reader: { stop() {}, again() {} },
  };
  const input = new EventEmitter();
  input.isTTY = true;
  input.setRawMode = () => input;
  const real = {
    stdout: makeStream(), stderr: makeStream(), stdin: input, pid: 4242, execPath: '/usr/bin/node',
  };
  const shared = makeShared({
    screen, input, output: real.stderr, process: new EventEmitter(),
  });
  return {
    env: { KSPROXY_PROJECT: 'other', HOME: '/nowhere' },
    real,
    screen,
    shared,
    store: screenStore(() => ({})),
    gate: readyGate(),
    credentials: () => ['SHOP_TOKEN'],
    keep: (item) => kept.push(item),
    talking: talkers(),
  };
}

test('a start shows its lines only while the screen stepped aside for its project: aside for another they are kept', async () => {
  const kept = [];
  const ctx = startContext(kept);
  let host;
  let finish;
  const shop = startProject('shop', {
    ...ctx,
    run: (options, env, given) => {
      host = given;
      return new Promise((resolve) => { finish = resolve; });
    },
  });
  await until(() => host !== undefined, 'the start');
  ctx.screen.state = 'aside';
  // Aside for billing, as its picker or its question: a line of shop is kept for the Log screen, a log line dropped.
  await ctx.talking.during('billing', () => {
    host.process.stderr.write('a line of shop\n');
    host.process.stderr.writeWhole('shop  ssh  web1  UP\n');
  });
  assert.equal(ctx.real.stderr.text, '');
  assert.deepEqual(kept.map((item) => [item.project, item.text]), [['shop', 'a line of shop']]);
  // Aside for shop, by a block of its own terminal: shown, a line with the label of its project.
  await shop.thin.exclusive(() => {
    host.process.stderr.write('asked by shop\n');
    host.process.stderr.writeWhole('shop  ssh  web1  UP\n');
  });
  assert.equal(ctx.real.stderr.text, '[shop] asked by shop\nshop  ssh  web1  UP\n');
  // Once the screen closed, every line shows.
  ctx.screen.state = 'closed';
  host.process.stderr.write('closing\n');
  assert.ok(ctx.real.stderr.text.endsWith('[shop] closing\n'));
  finish(0);
  assert.equal(await shop.done, 0);
});

test('a start of the screen gets the hooks of the screen, is ready once host.ready is called, and keeps what it says', async () => {
  const kept = [];
  const ctx = startContext(kept);
  let given;
  let finish;
  const run = (options, env, host) => {
    given = { options, env, host };
    return new Promise((resolve) => { finish = resolve; });
  };
  const shop = startProject('shop', { ...ctx, run, hooks: { openBrowser: 'opener of a test' } });
  assert.equal(shop.name, 'shop');
  let readyFirst = false;
  ctx.gate.wait().then(() => { readyFirst = true; });
  await until(() => given !== undefined, 'the start');
  assert.deepEqual(given.options, {});
  assert.equal(given.env.KSPROXY_PROJECT, 'shop');
  const { host } = given;
  assert.equal(host.process, shop.wrapper);
  assert.equal(host.process.stdin, ctx.real.stdin);
  assert.equal(host.terminal, shop.thin);
  assert.equal(host.terminalLabel, '[shop] ');
  assert.equal(host.several, true);
  assert.equal(host.extraCasMore, true);
  assert.equal(host.inScreen, true);
  assert.deepEqual(host.allCredentials, ['SHOP_TOKEN']);
  assert.equal(host.openBrowser, 'opener of a test');
  assert.equal(typeof host.vault.read, 'function');
  host.said({
    ts: '2026-12-15T14:00:05.000Z', kind: 'mcp', target: 'jira', text: 'login was not remembered',
  });
  host.process.stderr.write('could not write audit log\n');
  assert.deepEqual(kept.map(({ time, ...rest }) => rest), [
    {
      project: 'shop', kind: 'mcp', target: 'jira', text: 'login was not remembered',
    },
    {
      project: 'shop', kind: '', target: '', text: 'could not write audit log',
    },
  ]);
  assert.equal(kept[0].time, Date.parse('2026-12-15T14:00:05.000Z'));
  assert.equal(readyFirst, false, 'everyReady waits for this start');
  host.ready();
  assert.equal(await shop.opened, true);
  await host.everyReady;
  assert.equal(readyFirst, true);
  // host.stop gives the reason of a stop on the screen; host.ended stops its own terminal only.
  shop.stop('stopped on the screen');
  assert.equal(await host.stop, 'stopped on the screen');
  host.ended(true);
  assert.equal(shop.thin.stopped, true);
  assert.equal(ctx.shared.terminal.stopped, false);
  finish(0);
  assert.equal(await shop.done, 0);
});

test('a start of the screen whose run throws says why and gives 1; a picker asked after its stop opens nothing', async () => {
  const kept = [];
  const ctx = startContext(kept);
  const failing = startProject(null, {
    ...ctx,
    run: async () => {
      throw new Error('a made-up failure');
    },
  });
  assert.equal(failing.name, 'default');
  assert.equal(await failing.done, 1);
  assert.equal(await failing.opened, false);
  assert.deepEqual(kept.map((item) => [item.project, item.text]), [[null, 'ksproxy: a made-up failure']]);
  let picked;
  const stopped = startProject('billing', {
    ...ctx,
    run: async (options, env, host) => {
      host.terminal.stop();
      picked = await host.checkbox({ title: 'Which ssh targets?', items: [{ label: 'web1' }] });
      return 1;
    },
  });
  assert.equal(await stopped.done, 1);
  assert.equal(picked, null);
  assert.equal(ctx.real.stderr.text, '', 'no picker was drawn');
  await ctx.gate.wait();
});
