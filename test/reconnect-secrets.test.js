import test, { after, afterEach, beforeEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { EventEmitter } from 'node:events';
import { PassThrough } from 'node:stream';
import { fileURLToPath } from 'node:url';
import { againControl, againKind } from './fixtures/kind-again.js';
import { KINDS } from '../src/kinds/index.js';
import { connectors } from '../src/kinds/mcp/index.js';
import { askCall } from '../src/broker.js';
import { main } from '../src/cli.js';
import { askControl, startControlServer } from '../src/control.js';
import { storeOfReconnect } from '../src/start.js';
import { makeTerminal } from '../src/terminal.js';
import { LOCKED_NO_TERMINAL, vaultAccess } from '../src/vault-access.js';
import {
  auditLogPath, callSocketPath, controlSocketPath, sessionDir, withProject,
} from '../src/paths.js';
import {
  cleanupAll, fakeProcess, freePorts, launch, makeWorld, ready, waitFor,
} from './start-helpers.js';
import { rowRe } from './start-rows.js';
import { tempDir } from './temp.js';
import { loopbackFetch, startAuthStandIn, startHttpStandIn } from './fixtures/mcp-server.js';

// At a reconnect the credential is looked up fresh: the value a variable gave when start began, then the command of
// the inventory run again without the terminal, then the store read again; no question for a secret. When the store
// needs its passphrase, start asks for it in its own terminal, where Ctrl-C cancels only the question. These cases run
// start in-process with the test kind agn, a terminal of makeTerminal on fake streams, and a store of vaultAccess with
// the small scrypt numbers and the keychain stand-ins.

const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const STATE_KEY = ['KSPROXY', 'STATE', 'DIR'].join('_');
const SECRET_TOOL_KEY = ['KSPROXY', 'SECRET', 'TOOL'].join('_');
const fakeSecretTool = fileURLToPath(new URL('./fixtures/fake-secret-tool.js', import.meta.url));
const fakeSecretCmd = fileURLToPath(new URL('./fixtures/fake-secret-cmd.js', import.meta.url));
const NAME = 'CLOUDFLARE_API_TOKEN';
const FAST = { N: 1024, r: 8, p: 1 };
const BUS = 'unix:path=/run/user/1000/bus';
const T16 = 'passphrase of the ksproxy store (hidden): ';
const C10 = 'the store is locked in the running start: stop start and start it again';
const C9 = 'waiting for the passphrase of the store in the terminal of start';
const WAIT = { wait: 'passphrase' };
const PASSPHRASE = 'pass-phrase-q7w3';
const SECRET_QUESTION = '(hidden, Enter to skip)';
const LIMIT = { timeout: 60000 };

const agn = againKind('agn');
// agt: the same kind with a second secret name, AGN_OTHER_TOKEN, besides tokenEnv.
const agt = { ...againKind('agt'), secrets: (t) => ({ env: [t.tokenEnv, 'AGN_OTHER_TOKEN'], files: [] }) };
KINDS.push(agn, agt);

after(() => cleanupAll());
// Every start of a test is stopped when the test ends, also when it failed.
const runs = new Set();
afterEach(async () => {
  againControl.letOpen();
  for (const run of runs) {
    run.proc.emit('SIGINT');
    await run.done.catch(() => {});
  }
  runs.clear();
});
beforeEach(() => againControl.reset());

// A terminal input that is a TTY: it records each raw mode it is given; a key is typed with emit('data').
function fakeTty() {
  const input = new EventEmitter();
  input.isTTY = true;
  input.raw = [];
  input.setRawMode = (on) => { input.raw.push(on); };
  input.resume = () => {};
  input.pause = () => {};
  return input;
}

// The world of makeWorld with the agn targets given and, with commands, the inventory's secrets: each name of commands
// runs fake-secret-cmd.js. The real environment gives no credential variable of the test and no session bus.
async function world(targets, { env = {}, commands = [], agt: twoNames = [] } = {}) {
  const w = await makeWorld({ extraEnv: { NO_COLOR: '1' } });
  for (const name of [NAME, 'AGN_VAR_TOKEN', 'AGN_CMD_TOKEN', 'AGN_OTHER_TOKEN', 'DBUS_SESSION_BUS_ADDRESS']) delete w.env[name];
  Object.assign(w.env, env);
  const file = path.join(w.env[CONFIG_KEY], 'inventory.json');
  const inventory = JSON.parse(fs.readFileSync(file, 'utf8'));
  inventory.agn = targets;
  if (twoNames.length > 0) inventory.agt = twoNames;
  if (commands.length > 0) {
    inventory.secrets = Object.fromEntries(commands.map((name) => [name, { command: [process.execPath, fakeSecretCmd] }]));
  }
  fs.writeFileSync(file, JSON.stringify(inventory));
  w.controlSocket = path.join(w.socketDir, 'ctl-sock');
  w.callSocket = path.join(w.socketDir, 'call-sock');
  w.vaultDir = path.join(w.env[STATE_KEY], 'vault');
  return w;
}

// The environment of a store: the state folder of the world, the stand-in of secret-tool, and with keychain the session
// bus that makes secret-tool the keychain; without it the store is a passphrase store.
function storeEnv(w, keychain = false) {
  return {
    PATH: process.env.PATH,
    [STATE_KEY]: w.env[STATE_KEY],
    [SECRET_TOOL_KEY]: fakeSecretTool,
    FAKE_KEYCHAIN_FILE: path.join(w.base, 'keychain-items.json'),
    FAKE_KEYCHAIN_LOG: path.join(w.base, 'keychain-log'),
    ...(keychain ? { DBUS_SESSION_BUS_ADDRESS: BUS } : {}),
  };
}

// A second object of the store, as ksproxy secrets set uses one: it types the passphrase PASSPHRASE when it is asked.
function ownerStore(w, keychain = false) {
  const terminal = {
    canAsk: true,
    exclusive: (fn) => fn(),
    ask: async () => ({ value: PASSPHRASE }),
    note() {},
  };
  return vaultAccess({
    env: storeEnv(w, keychain), terminal, platform: 'linux', scrypt: FAST,
  });
}

// start with a terminal on a fake TTY (or none, with tty false), the store of storeEnv, and a control server that
// records each message it sends in order, beside each write to stderr. entered counts the uses of terminal.exclusive.
// A question for a secret at the begin of start is answered with Enter.
function begin(w, {
  tty = true, keychain = false, limits = {}, select = { all: true }, more = {},
} = {}) {
  const input = tty ? fakeTty() : { isTTY: false };
  const proc = fakeProcess({ stdin: input });
  const order = [];
  const inner = makeTerminal({ input, output: proc.stderr, signals: proc });
  const entered = [];
  const terminal = new Proxy(inner, {
    get(target, key) {
      if (key !== 'exclusive') return Reflect.get(target, key);
      return (fn, options) => {
        entered.push(options?.hidden === true ? 'block' : 'lock');
        return target.exclusive(fn, options);
      };
    },
  });
  proc.stderr.onWrite = (text) => {
    order.push(['stderr', text]);
    if (tty && text.includes(SECRET_QUESTION) && !runInfo.ready) setImmediate(() => input.emit('data', '\r'));
  };
  const runInfo = { ready: false };
  const vault = vaultAccess({
    env: storeEnv(w, keychain), terminal, platform: 'linux', scrypt: FAST,
  });
  const run = launch(w, select, {
    ...more,
    process: proc,
    terminal,
    vault,
    limits: { followMs: 50, ...limits },
    startControlServer: (options) => startControlServer({
      ...options,
      handle: (name, send, signal) => options.handle(name, (message) => {
        order.push(['send', message]);
        return send(message);
      }, signal),
    }),
  });
  runs.add(run);
  Object.assign(run, {
    input, order, entered, runInfo,
  });
  return run;
}

async function readyAll(run, w) {
  await ready(run);
  run.runInfo.ready = true;
  await waitFor(() => fs.existsSync(w.controlSocket), 20000, 'the control socket');
}
// One request on the control socket: the messages before the end, and how it ended.
async function reconnect(w, name) {
  const messages = [];
  const result = await askControl(w.controlSocket, name, (message) => messages.push(message));
  return { messages, result };
}
// One request on a plain connection: every byte the socket carried back, as a text.
function rawReconnect(w, name) {
  return new Promise((resolve) => {
    const conn = net.connect(w.controlSocket);
    let text = '';
    conn.setEncoding('utf8');
    conn.on('data', (chunk) => { text += chunk; });
    conn.on('error', () => {});
    conn.on('close', () => resolve(text));
    conn.write(`${JSON.stringify({ reconnect: name })}\n`);
  });
}
const countOf = (text, part) => text.split(part).length - 1;
const prompts = (run) => countOf(run.proc.stderr.text, T16);
const promptWaits = (run, count) => waitFor(() => prompts(run) >= count, 20000, `passphrase question ${count}`);
// Types keys once the question listens: a question takes its keys only after its prompt was written.
const type = (run, keys) => setImmediate(() => run.input.emit('data', keys));
const target = (name, more = {}) => ({ name, description: `the ${name} box`, allow: ['ping'], ...more });
const needing = (name, tokenEnv = NAME) => target(name, { tokenEnv, needs: true });
const lengthsOf = (name) => againControl.secretLengths.filter((s) => s.name === name).map((s) => s.length);
const ask = (w, name) => askCall(w.callSocket, {
  kind: 'agn', name, input: 'ping', timeoutSeconds: 5,
}, 10000, 'agn');
const up = (name) => ({ messages: [{ line: `agn ${name} UP` }], result: { end: 0 } });
const skipped = (name, reason, messages = []) => ({ messages: [...messages, { line: `agn ${name} SKIPPED ${reason}` }], result: { end: 1 } });
// The raw modes of the terminal end with off: it is never left raw.
const rawOff = (run) => assert.equal(run.input.raw.at(-1) ?? false, false, 'raw mode is off');

test('storeOfReconnect: each use tells first, the text of a store without a terminal becomes C10, the rest is the store', async () => {
  const told = [];
  const calls = [];
  const vault = {
    exists: () => 'exists',
    needsPassphrase: () => 'needs',
    forgetLock: () => 'forgot',
  };
  for (const method of ['read', 'write', 'remove', 'list', 'itemPath']) {
    vault[method] = async (...args) => {
      calls.push([method, ...args]);
      return args[0] === 'locked' ? { error: LOCKED_NO_TERMINAL } : { ok: method };
    };
  }
  const store = storeOfReconnect(vault, () => told.push(calls.length));
  assert.deepEqual(await store.read('secret', NAME), { ok: 'read' });
  assert.deepEqual(await store.write('locked', NAME, 'x'), { error: C10 });
  assert.deepEqual(await store.remove('secret', NAME), { ok: 'remove' });
  assert.deepEqual(await store.list(), { ok: 'list' });
  assert.deepEqual(await store.itemPath('locked', NAME), { error: C10 });
  assert.deepEqual(told, [0, 1, 2, 3, 4], 'told once before each use, before the store is called');
  assert.deepEqual([store.exists(), store.needsPassphrase(), store.forgetLock()], ['exists', 'needs', 'forgot']);
  assert.equal(calls.length, 5);
});

test('storeOfReconnect: the store has the five methods it wraps and the four it passes through, and no other', () => {
  const store = vaultAccess({
    env: { PATH: process.env.PATH, [STATE_KEY]: tempDir('ksp-keys-') }, terminal: { canAsk: false }, platform: 'linux',
  });
  const wrapped = ['read', 'write', 'remove', 'list', 'itemPath'];
  const passed = ['exists', 'needsPassphrase', 'forgetLock', 'namesIfOpen'];
  assert.deepEqual(Object.keys(store).sort(), [...wrapped, ...passed].sort());
  const calls = [];
  const own = storeOfReconnect(store, () => calls.push('told'));
  for (const name of wrapped) assert.notEqual(own[name], store[name], `${name} is wrapped`);
  for (const name of passed) assert.equal(own[name], store[name], `${name} is the store's own`);
  assert.deepEqual(Object.keys(own).sort(), Object.keys(store).sort());
  assert.deepEqual(calls, []);
});

test('the variable: a reconnect opens with the value it had when start began, also after the environment changed', LIMIT, async () => {
  const w = await world([needing('a1'), needing('a2', 'AGN_OTHER_TOKEN')], { env: { [NAME]: 'good-value', AGN_OTHER_TOKEN: 'good-value' } });
  // Only a1 is selected: a2 and its variable are not part of the session.
  const run = begin(w, { tty: false, select: { named: { agn: ['a1'] } } });
  await readyAll(run, w);
  w.env[NAME] = 'bad-value';
  process.env[NAME] = 'bad-value';
  try {
    assert.deepEqual(await reconnect(w, 'a1'), up('a1'));
  } finally {
    delete process.env[NAME];
  }
  assert.deepEqual(lengthsOf('a1'), ['good-value'.length, 'good-value'.length]);
  assert.deepEqual(await reconnect(w, 'a2'), { messages: [{ error: 'a2 is not part of the running session' }], result: { end: 1 } });
  assert.deepEqual(lengthsOf('a2'), []);
});

test('the command: run again at a reconnect, without the terminal and outside its lock; its new value opens the target', LIMIT, async () => {
  const valueFile = path.join(tempDir('ksp-again-'), 'value');
  const stdinFile = path.join(path.dirname(valueFile), 'stdin.json');
  fs.writeFileSync(valueFile, 'bad-value');
  const w = await world([needing('a1')], { env: { FAKE_SECRET_OUT_FILE: valueFile, FAKE_SECRET_STDIN_FILE: stdinFile }, commands: [NAME] });
  const run = begin(w);
  await readyAll(run, w);
  assert.match(run.proc.stderr.text, rowRe('agn', 'SKIPPED', 'a1', 'the a1 box +the token was refused'));
  assert.ok(fs.existsSync(stdinFile), 'the command ran at start');
  fs.rmSync(stdinFile);
  fs.writeFileSync(valueFile, 'good-value');
  const lockUses = run.entered.length;
  assert.deepEqual(await reconnect(w, 'a1'), up('a1'));
  const input = JSON.parse(fs.readFileSync(stdinFile, 'utf8'));
  const devNull = fs.statSync('/dev/null');
  assert.deepEqual([input.rdev, input.ino, input.characterDevice], [devNull.rdev, devNull.ino, true], 'its input is /dev/null');
  assert.deepEqual(run.entered.slice(lockUses), [], 'terminal.exclusive was not entered at the reconnect');
  assert.equal(countOf(run.proc.stderr.text, SECRET_QUESTION), 0, 'no question for a secret');
  assert.deepEqual(lengthsOf('a1'), ['bad-value'.length, 'good-value'.length]);
  rawOff(run);
});

test('the command: a command that exits 3 at a reconnect gives its text, and it ran again', LIMIT, async () => {
  const stdinFile = path.join(tempDir('ksp-again-'), 'stdin.json');
  const w = await world([needing('a1')], { env: { FAKE_SECRET_EXIT: '3', FAKE_SECRET_STDIN_FILE: stdinFile }, commands: [NAME] });
  const run = begin(w);
  await readyAll(run, w);
  const why = `${NAME}: the command failed (exit code 3)`;
  assert.ok(run.proc.stderr.text.includes(why));
  fs.rmSync(stdinFile);
  assert.deepEqual(await reconnect(w, 'a1'), skipped('a1', why));
  assert.ok(fs.existsSync(stdinFile), 'the command ran again');
});

test('the store: a value remembered after start began opens the target at a reconnect; a keychain store asks nothing and sends no wait', LIMIT, async () => {
  const w = await world([needing('a1'), target('a2')]);
  const owner = ownerStore(w, true);
  assert.deepEqual(await owner.write('secret', NAME, 'bad-value'), { ok: true });
  const run = begin(w, { keychain: true });
  await readyAll(run, w);
  assert.match(run.proc.stderr.text, rowRe('agn', 'SKIPPED', 'a1', 'the a1 box +the token was refused'));
  assert.deepEqual(await owner.write('secret', NAME, 'good-value'), { ok: true });
  assert.deepEqual(await reconnect(w, 'a1'), up('a1'));
  assert.equal(prompts(run), 0);
  assert.equal(countOf(run.proc.stderr.text, SECRET_QUESTION), 0);
  assert.deepEqual(run.order.filter(([what]) => what === 'send').map(([, m]) => m), [{ line: 'agn a1 UP' }, { end: 0 }]);
  rawOff(run);
});

test('no question: a name that nothing gives is not set at a reconnect, and nothing is asked', LIMIT, async () => {
  const w = await world([needing('a1'), target('a2')]);
  const run = begin(w);
  await readyAll(run, w);
  assert.equal(countOf(run.proc.stderr.text, SECRET_QUESTION), 1, 'start asked once, at its begin');
  const rawBefore = run.input.raw.length;
  assert.deepEqual(await reconnect(w, 'a1'), skipped('a1', `${NAME} is not set`));
  assert.equal(countOf(run.proc.stderr.text, SECRET_QUESTION), 1, 'no question at the reconnect');
  assert.equal(run.input.raw.length, rawBefore, 'the terminal was not touched');
});

test('the passphrase: the wait comes before the prompt, the question is asked in the terminal of start, then UP', LIMIT, async () => {
  const w = await world([needing('a1'), target('a2')]);
  const run = begin(w);
  await readyAll(run, w);
  // The passphrase store is made after start began, with the value.
  assert.deepEqual(await ownerStore(w).write('secret', NAME, 'good-value'), { ok: true });
  const going = reconnect(w, 'a1');
  await promptWaits(run, 1);
  type(run, `${PASSPHRASE}\r`);
  assert.deepEqual(await going, { messages: [WAIT, { line: 'agn a1 UP' }], result: { end: 0 } });
  const waitAt = run.order.findIndex(([what, m]) => what === 'send' && m.wait === 'passphrase');
  const promptAt = run.order.findIndex(([what, text]) => what === 'stderr' && text.includes(T16));
  assert.ok(waitAt >= 0 && waitAt < promptAt, 'the wait is sent before the prompt is written');
  assert.deepEqual(run.entered.at(-1), 'block');
  rawOff(run);
  // The store stays unlocked for this start: the next reconnect asks nothing and sends no wait.
  assert.deepEqual(await reconnect(w, 'a1'), up('a1'));
  assert.equal(prompts(run), 1);
});

test('the passphrase: without a terminal the reconnect is C10, with no wait message', LIMIT, async () => {
  const w = await world([needing('a1'), target('a2')]);
  const run = begin(w, { tty: false });
  await readyAll(run, w);
  assert.deepEqual(await ownerStore(w).write('secret', NAME, 'good-value'), { ok: true });
  assert.deepEqual(await reconnect(w, 'a1'), skipped('a1', C10));
  assert.deepEqual(await reconnect(w, 'a1'), skipped('a1', C10));
  assert.equal(prompts(run), 0);
});

test('the passphrase: three wrong answers at one reconnect lock the store, and the next reconnect asks again', LIMIT, async () => {
  const w = await world([needing('a1'), target('a2')]);
  const run = begin(w);
  await readyAll(run, w);
  assert.deepEqual(await ownerStore(w).write('secret', NAME, 'good-value'), { ok: true });
  const going = reconnect(w, 'a1');
  for (let i = 1; i <= 3; i += 1) {
    await promptWaits(run, i);
    type(run, `wrong-${i}\r`);
  }
  assert.deepEqual(await going, skipped('a1', 'the store is locked', [WAIT]));
  assert.equal(countOf(run.proc.stderr.text, 'wrong passphrase'), 3);
  rawOff(run);
  const again = reconnect(w, 'a1');
  await promptWaits(run, 4);
  type(run, `${PASSPHRASE}\r`);
  assert.deepEqual(await again, { messages: [WAIT, { line: 'agn a1 UP' }], result: { end: 0 } });
  rawOff(run);
});

test('Ctrl-C at the passphrase of a reconnect cancels only the question: start runs on, raw mode is off', LIMIT, async () => {
  const w = await world([needing('a1'), target('a2')]);
  const run = begin(w);
  await readyAll(run, w);
  let sigints = 0;
  run.proc.on('SIGINT', () => { sigints += 1; });
  assert.deepEqual(await ownerStore(w).write('secret', NAME, 'good-value'), { ok: true });
  const going = reconnect(w, 'a1');
  await promptWaits(run, 1);
  type(run, '\u0003');
  assert.deepEqual(await going, skipped('a1', 'the store is locked', [WAIT]));
  assert.equal(sigints, 0, 'no SIGINT');
  assert.doesNotMatch(run.proc.stderr.text, /CLOSING/);
  rawOff(run);
  const nonce = againControl.opened.find((o) => o.name === 'a2').nonce;
  assert.deepEqual(await ask(w, 'a2'), { text: `exit code: 0\n--- stdout ---\na2 reached ${nonce}`, isError: false });
  // The cancelled question is forgotten at the next reconnect, which asks again.
  const again = reconnect(w, 'a1');
  await promptWaits(run, 2);
  type(run, `${PASSPHRASE}\r`);
  assert.deepEqual(await again, { messages: [WAIT, { line: 'agn a1 UP' }], result: { end: 0 } });
});

test('a stop ends a passphrase question of a reconnect at once, and start closes as usual', LIMIT, async () => {
  const w = await world([needing('a1'), target('a2')]);
  const run = begin(w, { limits: { reconnectStopMs: 20000 } });
  await readyAll(run, w);
  assert.deepEqual(await ownerStore(w).write('secret', NAME, 'good-value'), { ok: true });
  const going = reconnect(w, 'a1');
  await promptWaits(run, 1);
  const from = Date.now();
  run.proc.emit('SIGTERM');
  assert.equal(await run.done, 0);
  assert.ok(Date.now() - from < 5000, `start ended in ${Date.now() - from} ms, not after reconnectStopMs`);
  const { messages, result } = await going;
  assert.deepEqual(messages, [WAIT]);
  assert.equal(result.end, undefined, 'the command got no end: start stopped');
  rawOff(run);
  assert.match(run.proc.stderr.text, /CLOSED +[^\n]*\n$/);
  const sorted = (list) => list.map((o) => o.nonce).sort();
  assert.deepEqual(sorted(againControl.closed), sorted(againControl.opened), 'every entry opened was closed');
  assert.deepEqual(fs.readdirSync(w.socketDir), [], 'no socket file is left');
});

test('the passphrase: a target that needs two names from the store gets one wait and one question', LIMIT, async () => {
  const w = await world([target('a2')], { agt: [needing('t1')] });
  const run = begin(w);
  await readyAll(run, w);
  const owner = ownerStore(w);
  assert.deepEqual(await owner.write('secret', NAME, 'good-value'), { ok: true });
  assert.deepEqual(await owner.write('secret', 'AGN_OTHER_TOKEN', 'other-value'), { ok: true });
  const going = reconnect(w, 't1');
  await promptWaits(run, 1);
  type(run, `${PASSPHRASE}\r`);
  assert.deepEqual(await going, { messages: [WAIT, { line: 'agt t1 UP' }], result: { end: 0 } });
  assert.equal(prompts(run), 1);
});

for (const how of ['the right passphrase', 'Ctrl-C']) {
  test(`two reconnects of two targets at the same moment, both from a locked store: one question, ${how} answers it for both`, LIMIT, async () => {
    const w = await world([needing('a1'), needing('a3', 'AGN_OTHER_TOKEN'), target('a2')]);
    const run = begin(w);
    await readyAll(run, w);
    let sigints = 0;
    run.proc.on('SIGINT', () => { sigints += 1; });
    const owner = ownerStore(w);
    assert.deepEqual(await owner.write('secret', NAME, 'good-value'), { ok: true });
    assert.deepEqual(await owner.write('secret', 'AGN_OTHER_TOKEN', 'good-value'), { ok: true });
    const both = [reconnect(w, 'a1'), reconnect(w, 'a3')];
    await promptWaits(run, 1);
    await waitFor(() => run.order.filter(([what, m]) => what === 'send' && m.wait !== undefined).length === 2, 20000, 'two waits');
    type(run, how === 'Ctrl-C' ? '\u0003' : `${PASSPHRASE}\r`);
    const answers = await Promise.all(both);
    assert.equal(prompts(run), 1, 'one question');
    if (how === 'Ctrl-C') {
      assert.deepEqual(answers, [skipped('a1', 'the store is locked', [WAIT]), skipped('a3', 'the store is locked', [WAIT])]);
    } else {
      assert.deepEqual(answers, ['a1', 'a3'].map((name) => ({ messages: [WAIT, { line: `agn ${name} UP` }], result: { end: 0 } })));
    }
    assert.equal(sigints, 0);
    assert.doesNotMatch(run.proc.stderr.text, /CLOSING/);
    rawOff(run);
  });
}

test('a reconnect of one target runs no command of another target and asks nothing for it', LIMIT, async () => {
  const stdinFile = path.join(tempDir('ksp-again-'), 'stdin.json');
  const w = await world([needing('a1'), target('a2', { tokenEnv: 'AGN_CMD_TOKEN' })], {
    env: { [NAME]: 'good-value', FAKE_SECRET_OUT: Buffer.from('cmd-value-k4').toString('base64'), FAKE_SECRET_STDIN_FILE: stdinFile },
    commands: ['AGN_CMD_TOKEN'],
  });
  const run = begin(w);
  await readyAll(run, w);
  fs.rmSync(stdinFile);
  assert.deepEqual(await reconnect(w, 'a1'), up('a1'));
  assert.equal(fs.existsSync(stdinFile), false, 'the command of a2 did not run');
  assert.deepEqual(lengthsOf('a2'), ['cmd-value-k4'.length]);
});

test('no secret on the control socket, in an output or in a log: a variable, a command, the store and the passphrase', LIMIT, async () => {
  const VAR = 'var-value-Hq2m8Zr';
  const CMD = 'cmd-value-Wd5t1Lp';
  const STORED = 'store-value-Nb6y3Kc';
  const w = await world([
    target('a1', { tokenEnv: 'AGN_VAR_TOKEN' }), target('a2', { tokenEnv: 'AGN_CMD_TOKEN' }), target('a3', { tokenEnv: NAME }),
  ], {
    env: { AGN_VAR_TOKEN: VAR, FAKE_SECRET_OUT: Buffer.from(CMD).toString('base64') },
    commands: ['AGN_CMD_TOKEN'],
  });
  const run = begin(w);
  await readyAll(run, w);
  assert.match(run.proc.stderr.text, rowRe('agn', 'SKIPPED', 'a3', 'the a3 box +CLOUDFLARE_API_TOKEN is not set'));
  assert.deepEqual(await ownerStore(w).write('secret', NAME, STORED), { ok: true });
  const raw = [await rawReconnect(w, 'a1'), await rawReconnect(w, 'a2')];
  // The store and its passphrase through the command ksproxy reconnect itself.
  const proc = fakeProcess();
  const command = main(['reconnect', 'a3'], w.env, { process: proc });
  await promptWaits(run, 1);
  type(run, `${PASSPHRASE}\r`);
  assert.equal(await command, 0);
  assert.equal(proc.stdout.text, 'agn a3 UP\n');
  assert.equal(proc.stderr.text, `${C9}\n`);
  raw.push(await rawReconnect(w, 'a3'));
  assert.deepEqual(raw.map((text) => text.trim().split('\n').map((line) => JSON.parse(line))), ['a1', 'a2', 'a3'].map((name) => [{ line: `agn ${name} UP` }, { end: 0 }]));
  assert.deepEqual(lengthsOf('a3'), [STORED.length, STORED.length]);
  // The session files while start runs: session.json, AGENT.md and, when there is one, mcp-tools.json.
  const sessionTexts = ['session.json', 'AGENT.md', 'mcp-tools.json'].map((name) => path.join(w.sessionDir, name))
    .filter((file) => fs.existsSync(file)).map((file) => fs.readFileSync(file, 'latin1'));
  assert.equal(sessionTexts.length, 2);
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  const files = (dir) => fs.readdirSync(dir, { recursive: true }).map((name) => path.join(dir, name)).filter((file) => fs.statSync(file).isFile());
  const seen = [
    ...raw, JSON.stringify(run.order.filter(([what]) => what === 'send')), run.proc.stdout.text, run.proc.stderr.text,
    proc.stdout.text, proc.stderr.text, fs.readFileSync(w.auditLog, 'latin1'),
    ...files(w.vaultDir).map((file) => fs.readFileSync(file, 'latin1')),
  ];
  seen.push(...sessionTexts);
  for (const secret of [VAR, CMD, STORED, PASSPHRASE]) {
    for (const part of [secret, secret.slice(0, 9), secret.slice(-7)]) {
      for (const text of seen) assert.ok(!text.includes(part), `${part} is nowhere`);
    }
  }
});

// startMany with --listen: the reader of new-token is a readline on the input of the terminal. While a reconnect asks
// the passphrase, the reader is closed, so no byte of the answer reaches it, and it reads again afterwards.
const NEW_TOKEN_SHOWN = '[listen] a new token was made; it is shown only now';
async function listeningMany(w, { trapResume = false } = {}) {
  const projects = path.join(w.env[CONFIG_KEY], 'projects');
  fs.mkdirSync(projects, { recursive: true, mode: 0o700 });
  fs.writeFileSync(path.join(projects, 'shop.json'), JSON.stringify({ agn: [needing('a1'), target('a2')] }));
  const stdin = new PassThrough();
  stdin.isTTY = true;
  stdin.raw = [];
  stdin.setRawMode = (on) => { stdin.raw.push(on); };
  const proc = fakeProcess({ stdin });
  proc.stdout.isTTY = true;
  proc.stdout.columns = 240;
  const [port] = await freePorts(1);
  const run = { proc, input: stdin };
  run.done = main(['start', '--project', 'shop', '--all', '--listen', `127.0.0.1:${port}`], w.env, { process: proc, limits: { followMs: 50 } });
  runs.add(run);
  // The question for the token of a1 at the begin of start is answered with Enter.
  await waitFor(() => proc.stderr.text.includes(SECRET_QUESTION), 20000, 'the question of start');
  stdin.write('\r');
  await waitFor(() => proc.stdout.text.includes(NEW_TOKEN_SHOWN), 20000, 'the listener and its token');
  assert.deepEqual(await ownerStore(w).write('secret', NAME, 'good-value'), { ok: true });
  const socket = controlSocketPath(withProject(w.env, 'shop'));
  await waitFor(() => fs.existsSync(socket), 20000, 'the control socket of shop');
  const messages = [];
  const going = askControl(socket, 'a1', (message) => messages.push(message));
  await promptWaits(run, 1);
  const { resume } = stdin;
  if (trapResume) {
    // A paused input can no longer be resumed: the reader cannot be made again when the question gives the input back,
    // and only then, as the block keeps the input flowing until its end.
    stdin.resume = function resumeOrFail() {
      if (stdin.readableFlowing === false) throw new Error('the input is gone');
      return resume.call(this);
    };
  }
  return {
    run, stdin, going, messages, resume,
  };
}

test('startMany: new-token typed as the passphrase makes no new token, and after the question the reader takes new-token again', LIMIT, async () => {
  const w = await world([]);
  const {
    run, stdin, going, messages,
  } = await listeningMany(w);
  stdin.write('new-token\r');
  await promptWaits(run, 2);
  stdin.write(`${PASSPHRASE}\r`);
  assert.deepEqual(await going, { end: 0 });
  assert.deepEqual(messages, [WAIT, { line: 'agn a1 UP' }]);
  assert.equal(countOf(run.proc.stdout.text, NEW_TOKEN_SHOWN), 1, 'no new token');
  assert.equal(countOf(run.proc.stdout.text, '[listen] type new-token'), 0, 'the reader said nothing');
  assert.equal(countOf(run.proc.stderr.text, '[listen]'), 0);
  assert.equal(run.input.raw.at(-1), false);
  stdin.write('new-token\n');
  await waitFor(() => countOf(run.proc.stdout.text, NEW_TOKEN_SHOWN) === 2, 20000, 'a new token');
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  assert.equal(stdin.listenerCount('data'), 0, 'the typed lines are no longer read');
});

test('startMany: a reader that cannot be made again loses no answer of the passphrase', LIMIT, async () => {
  const w = await world([]);
  const {
    run, stdin, going, messages, resume,
  } = await listeningMany(w, { trapResume: true });
  stdin.write(`${PASSPHRASE}\r`);
  assert.deepEqual(await going, { end: 0 });
  assert.deepEqual(messages, [WAIT, { line: 'agn a1 UP' }]);
  assert.doesNotMatch(run.proc.stderr.text, /CLOSING/);
  stdin.resume = resume;
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

// startMany with two projects: shop is ready while ops is still in its begin, at the passphrase question for o2. The
// open of o1 waits (againControl.slow) until the store holds the values, so that the question comes once shop is ready.
// In shop, a1 takes its value from a command and is up; a3 finds nothing at its begin (the store does not exist yet,
// and its question is answered with Enter), so it is skipped, and its value is in the store at the reconnect.
const callOf = (env, name) => askCall(callSocketPath(env), {
  kind: 'agn', name, input: 'ping', timeoutSeconds: 5,
}, 10000, 'agn');
async function manyInBegin(w) {
  const projects = path.join(w.env[CONFIG_KEY], 'projects');
  fs.mkdirSync(projects, { recursive: true, mode: 0o700 });
  fs.writeFileSync(path.join(projects, 'shop.json'), JSON.stringify({
    agn: [needing('a1'), needing('a3', 'AGN_VAR_TOKEN')],
    secrets: { [NAME]: { command: [process.execPath, fakeSecretCmd] } },
  }));
  fs.writeFileSync(path.join(projects, 'ops.json'), JSON.stringify({ agn: [target('o1'), needing('o2', 'AGN_OTHER_TOKEN')] }));
  againControl.slow.add('o1');
  const stdin = new PassThrough();
  stdin.isTTY = true;
  stdin.raw = [];
  stdin.setRawMode = (on) => { stdin.raw.push(on); };
  const proc = fakeProcess({ stdin });
  const run = { proc, input: stdin };
  run.done = main(['start', '--project', 'shop,ops', '--all'], w.env, {
    process: proc, limits: { followMs: 50, reconnectStopMs: 20000 },
  });
  runs.add(run);
  await waitFor(() => proc.stderr.text.includes(SECRET_QUESTION), 20000, 'the question of shop');
  stdin.write('\r');
  const shop = withProject(w.env, 'shop');
  await waitFor(() => fs.existsSync(controlSocketPath(shop)), 20000, 'the control socket of shop');
  const owner = ownerStore(w);
  assert.deepEqual(await owner.write('secret', 'AGN_VAR_TOKEN', 'good-value'), { ok: true });
  assert.deepEqual(await owner.write('secret', 'AGN_OTHER_TOKEN', 'good-value'), { ok: true });
  againControl.letOpen();
  await promptWaits(run, 1);
  const asked = (name) => {
    const messages = [];
    return { messages, going: askControl(controlSocketPath(shop), name, (message) => messages.push(message)) };
  };
  const a1 = asked('a1');
  const a3 = asked('a3');
  // A request that would begin has begun well within this time: it would be audited, connecting and waiting.
  await new Promise((resolve) => { setTimeout(resolve, 500); });
  return {
    run, stdin, shop, a1, a3,
  };
}
const reconnectsIn = (env) => {
  const file = auditLogPath(env);
  return fs.existsSync(file) ? countOf(fs.readFileSync(file, 'utf8'), 'target_reconnect') : 0;
};
const statesIn = (env) => JSON.parse(fs.readFileSync(path.join(sessionDir(env), 'session.json'), 'utf8')).targets.map((t) => [t.name, t.state]);

test('startMany: a reconnect asked while another project is in its begin waits untouched, then runs once all are ready', LIMIT, async () => {
  const w = await world([], { env: { FAKE_SECRET_OUT: Buffer.from('good-value').toString('base64') } });
  const {
    run, stdin, shop, a1, a3,
  } = await manyInBegin(w);
  assert.deepEqual(a1.messages, [], 'no message');
  assert.deepEqual(a3.messages, [], 'no wait message');
  assert.equal(reconnectsIn(shop), 0, 'no target_reconnect entry');
  assert.deepEqual(statesIn(shop), [['a1', 'up']]);
  const nonce = againControl.opened.find((o) => o.name === 'a1').nonce;
  assert.deepEqual(await callOf(shop, 'a1'), { text: `exit code: 0\n--- stdout ---\na1 reached ${nonce}`, isError: false });
  // The right passphrase ends the begin of ops; then both reconnects run, a3 from the store now open, with no question.
  stdin.write(`${PASSPHRASE}\r`);
  assert.deepEqual(await a1.going, { end: 0 });
  assert.deepEqual(await a3.going, { end: 0 });
  assert.deepEqual(a1.messages, [{ line: 'agn a1 UP' }]);
  assert.deepEqual(a3.messages, [{ line: 'agn a3 UP' }]);
  assert.equal(prompts(run), 1);
  assert.equal(reconnectsIn(shop), 2);
  assert.deepEqual(statesIn(shop), [['a1', 'up'], ['a3', 'up']]);
  assert.doesNotMatch(run.proc.stderr.text, /CLOSING/);
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

for (const how of ['Ctrl-C at the question of the begin', 'SIGTERM']) {
  test(`startMany: ${how} while a reconnect waits for the begin of another project ends everything at once`, LIMIT, async () => {
    const w = await world([], { env: { FAKE_SECRET_OUT: Buffer.from('good-value').toString('base64') } });
    const {
      run, stdin, shop, a1, a3,
    } = await manyInBegin(w);
    let sigints = 0;
    run.proc.on('SIGINT', () => { sigints += 1; });
    const from = Date.now();
    // Ctrl-C at a question of a begin stops start, as before: SIGINT, and every project closes.
    if (how === 'SIGTERM') run.proc.emit('SIGTERM');
    else stdin.write('\u0003');
    assert.equal(await run.done, 0);
    assert.ok(Date.now() - from < 5000, `start ended in ${Date.now() - from} ms, not after reconnectStopMs`);
    assert.equal(sigints, how === 'SIGTERM' ? 0 : 1);
    for (const project of ['shop', 'ops']) {
      assert.match(run.proc.stderr.text, new RegExp(`^\\d\\d:\\d\\d:\\d\\d  --    ${project} +CLOSING +${how === 'SIGTERM' ? 'terminated' : 'Ctrl-C'}$`, 'm'));
    }
    // The commands got no end, which they show as C8; nothing of the reconnects began.
    for (const asked of [a1, a3]) {
      assert.deepEqual(await asked.going, { gone: 'closed' });
      assert.deepEqual(asked.messages, []);
    }
    assert.equal(reconnectsIn(shop), 0);
    assert.equal(stdin.raw.at(-1), false);
  });
}

// An mcp target with a browser login whose login is remembered in a passphrase store, with the stand-ins of
// test/fixtures/mcp-server.js on 127.0.0.1 and every request through loopbackFetch. At the begin of start no server of
// the login can be reached, so the target is skipped before the store is used; then the login is written to the store,
// and the reconnect reads it through the store of the reconnect.
test('a browser login remembered in a locked store: Ctrl-C at the passphrase cancels only it, the right one opens, no terminal is C10', LIMIT, async () => {
  const auth = await startAuthStandIn();
  const server = await startHttpStandIn({
    tools: [{ name: 'get_issue', description: 'Get one issue', inputSchema: { type: 'object' } }],
    oauth: { authServer: auth.issuer, accept: () => 'ok' },
  });
  const saved = connectors.fetch;
  let reachable = false;
  connectors.fetch = (address, init) => (reachable ? loopbackFetch(address, init)
    : Promise.reject(Object.assign(new TypeError('fetch failed'), { cause: Object.assign(new Error('refused'), { code: 'ECONNREFUSED' }) })));
  const opened = [];
  const more = { openBrowser: (address) => { opened.push(address); } };
  try {
    const w = await world([]);
    const file = path.join(w.env[CONFIG_KEY], 'inventory.json');
    const inventory = JSON.parse(fs.readFileSync(file, 'utf8'));
    inventory.mcp = [{
      name: 'cloudflare', url: server.url, login: 'oauth', allow: ['get_issue'],
    }];
    fs.writeFileSync(file, JSON.stringify(inventory));
    const login = {
      version: 1, url: server.url, issuer: auth.issuer, clientId: 'client-q7w3', scopes: [], accessToken: 'access-q7w3', refreshToken: null, expiresAt: null,
    };
    const mcpUp = { messages: [WAIT, { line: 'mcp cloudflare UP' }], result: { end: 0 } };
    const run = begin(w, { more });
    await readyAll(run, w);
    assert.match(run.proc.stderr.text, rowRe('mcp', 'SKIPPED', 'cloudflare', 'the browser login failed.*'));
    assert.deepEqual(await ownerStore(w).write('login', 'default/cloudflare', login), { ok: true });
    reachable = true;
    let sigints = 0;
    run.proc.on('SIGINT', () => { sigints += 1; });
    const going = reconnect(w, 'cloudflare');
    await promptWaits(run, 1);
    type(run, '\u0003');
    assert.deepEqual(await going, { messages: [WAIT, { line: 'mcp cloudflare SKIPPED the store is locked' }], result: { end: 1 } });
    assert.equal(sigints, 0, 'no SIGINT');
    assert.doesNotMatch(run.proc.stderr.text, /CLOSING/);
    rawOff(run);
    const again = reconnect(w, 'cloudflare');
    await promptWaits(run, 2);
    type(run, `${PASSPHRASE}\r`);
    assert.deepEqual(await again, mcpUp);
    rawOff(run);
    // Without a terminal: C10, and no wait.
    run.proc.emit('SIGINT');
    assert.equal(await run.done, 0);
    reachable = false;
    const alone = begin(w, { tty: false, more });
    await readyAll(alone, w);
    reachable = true;
    assert.deepEqual(await reconnect(w, 'cloudflare'), {
      messages: [{ line: `mcp cloudflare SKIPPED ${C10}` }], result: { end: 1 },
    });
    assert.equal(prompts(alone), 0);
    assert.deepEqual(opened, [], 'no browser');
  } finally {
    connectors.fetch = saved;
    await server.close();
    await auth.close();
  }
});

// A value shorter than 8 characters, which start warns about once the target opened with it.
const SHORT = 'sv-4kq';
const SHORT_WARN = `agn a1 WARN ${NAME} holds a secret shorter than 8 characters: hiding it in output can give it away`;

test('a reconnect whose new value is short: the command prints the warning of start on stderr, UP on stdout, and exits 0', LIMIT, async () => {
  const valueFile = path.join(tempDir('ksp-again-'), 'value');
  fs.writeFileSync(valueFile, 'bad-value');
  const w = await world([needing('a1')], { env: { FAKE_SECRET_OUT_FILE: valueFile }, commands: [NAME] });
  const run = begin(w, { tty: false });
  await readyAll(run, w);
  assert.match(run.proc.stderr.text, rowRe('agn', 'SKIPPED', 'a1', 'the a1 box +the token was refused'));
  assert.doesNotMatch(run.proc.stderr.text, /shorter than 8/);
  fs.writeFileSync(valueFile, SHORT);
  againControl.good = SHORT;
  const offset = run.proc.stderr.text.length;
  let sent = run.order.length;
  const proc = fakeProcess();
  assert.equal(await main(['reconnect', 'a1'], w.env, { process: proc }), 0);
  assert.equal(proc.stdout.text, 'agn a1 UP\n');
  assert.equal(proc.stderr.text, `${SHORT_WARN}\n`);
  assert.deepEqual(run.order.slice(sent).filter(([what]) => what === 'send').map(([, m]) => m), [
    { error: SHORT_WARN }, { line: 'agn a1 UP' }, { end: 0 },
  ]);
  // The terminal of start is as before: UP, then the warning.
  const lines = run.proc.stderr.text.slice(offset).split('\n').filter(Boolean).map((line) => line.replace(/^\d\d:\d\d:\d\d +/, '').replace(/ +/g, ' '));
  assert.deepEqual(lines.slice(-2), ['agn a1 UP the a1 box, 1 rule', SHORT_WARN]);
  assert.deepEqual(lengthsOf('a1'), ['bad-value'.length, SHORT.length]);
  // The next reconnect with a value that is not short sends nothing more than its result.
  fs.writeFileSync(valueFile, 'good-value');
  againControl.good = 'good-value';
  sent = run.order.length;
  assert.deepEqual(await reconnect(w, 'a1'), up('a1'));
  assert.deepEqual(run.order.slice(sent).filter(([what]) => what === 'send').map(([, m]) => m), [{ line: 'agn a1 UP' }, { end: 0 }]);
  // The value is in no output of the command and in no message of the control socket.
  for (const text of [proc.stdout.text, proc.stderr.text, JSON.stringify(run.order.filter(([what]) => what === 'send'))]) {
    assert.ok(!text.includes(SHORT), 'the short value is nowhere');
  }
});

test('a reconnect whose short value is refused sends no warning: the open failed, so start wrote none', LIMIT, async () => {
  const valueFile = path.join(tempDir('ksp-again-'), 'value');
  fs.writeFileSync(valueFile, SHORT);
  const w = await world([needing('a1')], { env: { FAKE_SECRET_OUT_FILE: valueFile }, commands: [NAME] });
  const run = begin(w, { tty: false });
  await readyAll(run, w);
  assert.deepEqual(await reconnect(w, 'a1'), skipped('a1', 'the token was refused'));
  assert.doesNotMatch(run.proc.stderr.text, /shorter than 8/);
});
