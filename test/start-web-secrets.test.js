import test, { after, afterEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { EventEmitter } from 'node:events';
import { fileURLToPath } from 'node:url';
import { againControl, againKind } from './fixtures/kind-again.js';
import { startService } from './fixtures/kind-tunnelled.js';
import { KINDS } from '../src/kinds/index.js';
import { main } from '../src/cli/cli.js';
import { askControl } from '../src/server/control.js';
import { reconnectCommand } from '../src/cli/reconnect-cli.js';
import { makeTerminal } from '../src/cli/terminal.js';
import { vaultAccess } from '../src/secrets/vault-access.js';
import {
  cleanupAll, fakeProcess, launch, makeWorld, ready, stopWith, waitFor,
} from './start-helpers.js';
import { tempDir } from './temp.js';

// What start tells the web page of its secrets (task 6): the names, sources and dates of a project's secrets, again
// after each reconnect, and the names of the store once. The page is a stand-in that keeps every line it is given; no
// value, file path or user name may be in them, and the page never causes a question.

const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const STATE_KEY = ['KSPROXY', 'STATE', 'DIR'].join('_');
const SECRET_TOOL_KEY = ['KSPROXY', 'SECRET', 'TOOL'].join('_');
const fakeSecretTool = fileURLToPath(new URL('./fixtures/fake-secret-tool.js', import.meta.url));
const fakeSecretCmd = fileURLToPath(new URL('./fixtures/fake-secret-cmd.js', import.meta.url));
const FAST = { N: 1024, r: 8, p: 1 };
const BUS = 'unix:path=/run/user/1000/bus';
const PASSPHRASE = 'pass-phrase-q7w3';
const SECRET_QUESTION = '(hidden, Enter to skip)';
const ADDRESS = `http://127.0.0.1:52144/#k=${'ab'.repeat(32)}`;
const DATE = /^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d+)?Z$/;
const LIMIT = { timeout: 60000 };
// Every value, path and user name below holds MARK; none of the names does.
const MARK = 'ZXQ';
const VALUES = {
  env: `env-${MARK}-1`, command: `command-${MARK}-2`, store: `store-${MARK}-3`, typed: `typed-${MARK}-4`, review: `review-${MARK}-5`,
};
const USER_VALUE = `user-${MARK}-6`;
const FILE_TEXT = `file-${MARK}-7`;

const agn = againKind('agn');
// agu: a target with a user name variable (users) and a key file (files) besides its token.
const agu = {
  ...againKind('agu'),
  validate(entry, where, ctx) {
    const { userEnv, keyFile, ...rest } = entry;
    return { ...againKind('agu').validate(rest, where, ctx), userEnv, keyFile };
  },
  secrets: (t) => ({ env: [t.tokenEnv, t.userEnv], files: [t.keyFile], users: [t.userEnv] }),
};
KINDS.push(agn, agu);

const runs = new Set();
after(() => cleanupAll());
afterEach(async () => {
  againControl.letOpen();
  for (const run of runs) {
    run.proc.emit('SIGINT');
    await run.done.catch(() => {});
  }
  runs.clear();
});

// A page that keeps what it is given, as JSON copies in order.
function fakePage() {
  const page = { sent: [], closed: 0 };
  page.openPage = async () => ({
    address: ADDRESS,
    send: (line) => page.sent.push(JSON.parse(JSON.stringify(line))),
    close: () => { page.closed += 1; },
  });
  page.of = (name) => page.sent.filter((line) => Object.hasOwn(line, name));
  page.last = (name) => page.of(name).at(-1)[name];
  page.json = () => JSON.stringify(page.sent);
  return page;
}

function fakeTty() {
  const input = new EventEmitter();
  input.isTTY = true;
  input.setRawMode = () => {};
  input.resume = () => {};
  input.pause = () => {};
  return input;
}

// The world: the agn targets, the agu ones, reviewers, and the commands for these names. The real environment gives no
// variable of the test and no session bus.
async function world({
  agn: agnTargets = [], agu: aguTargets = [], commands = [], reviewers, ssh = [], local = [], env = {},
} = {}) {
  const w = await makeWorld({ ssh, local, extraEnv: { NO_COLOR: '1', ...env } });
  delete w.env.DBUS_SESSION_BUS_ADDRESS;
  const file = path.join(w.env[CONFIG_KEY], 'inventory.json');
  const inventory = JSON.parse(fs.readFileSync(file, 'utf8'));
  if (agnTargets.length > 0) inventory.agn = agnTargets;
  if (aguTargets.length > 0) inventory.agu = aguTargets;
  if (reviewers !== undefined) inventory.reviewers = reviewers;
  if (commands.length > 0) {
    inventory.secrets = Object.fromEntries(commands.map((name) => [name, { command: [process.execPath, fakeSecretCmd] }]));
  }
  fs.writeFileSync(file, JSON.stringify(inventory));
  w.controlSocket = path.join(w.socketDir, 'ctl-sock');
  w.callSocket = path.join(w.socketDir, 'call-sock');
  return w;
}

function storeEnv(w, keychain) {
  return {
    PATH: process.env.PATH,
    [STATE_KEY]: w.env[STATE_KEY],
    [SECRET_TOOL_KEY]: fakeSecretTool,
    FAKE_KEYCHAIN_FILE: path.join(w.base, 'keychain-items.json'),
    FAKE_KEYCHAIN_LOG: path.join(w.base, 'keychain-log'),
    ...(keychain ? { DBUS_SESSION_BUS_ADDRESS: BUS } : {}),
  };
}

// A second object of the store, as ksproxy secrets set uses one.
function ownerStore(w, keychain = true) {
  const terminal = {
    canAsk: true, exclusive: (fn) => fn(), ask: async () => ({ value: PASSPHRASE }), note() {},
  };
  return vaultAccess({
    env: storeEnv(w, keychain), terminal, platform: 'linux', scrypt: FAST,
  });
}

// start with a page, a terminal on a fake TTY (or none), the store of storeEnv and a control server. answers maps a
// name to what is typed at its question; any other question is answered with Enter. asked collects every question of
// the terminal, whatever it is for.
function begin(w, {
  page, tty = true, keychain = true, answers = {}, select = { all: true, web: true }, more = {},
} = {}) {
  const input = tty ? fakeTty() : { isTTY: false };
  const proc = fakeProcess({ stdin: input });
  const inner = makeTerminal({ input, output: proc.stderr, signals: proc });
  const asked = [];
  const terminal = new Proxy(inner, {
    get(target, key) {
      if (key !== 'ask') return Reflect.get(target, key);
      return (...args) => {
        asked.push(args[0]);
        return target.ask(...args);
      };
    },
  });
  const state = { ready: false };
  proc.stderr.onWrite = (text) => {
    if (!tty || !text.includes(SECRET_QUESTION) || state.ready) return;
    const name = Object.keys(answers).find((one) => text.includes(`${one} for `));
    setImmediate(() => input.emit('data', `${name === undefined ? '' : answers[name]}\r`));
  };
  const vault = vaultAccess({
    env: storeEnv(w, keychain), terminal, platform: 'linux', scrypt: FAST,
  });
  const run = launch(w, select, {
    process: proc, terminal, vault, openPage: page.openPage, limits: { followMs: 50 }, ...more,
  });
  runs.add(run);
  return Object.assign(run, { asked, state, vault });
}

async function readyAll(run, w) {
  await ready(run);
  run.state.ready = true;
  await waitFor(() => fs.existsSync(w.controlSocket), 20000, 'the control socket');
}
async function reconnect(w, name) {
  const messages = [];
  const result = await askControl(w.controlSocket, name, (message) => messages.push(message));
  return { messages, result };
}
const target = (name, more = {}) => ({ name, description: `the ${name} box`, allow: ['ping'], ...more });
const byName = (items) => Object.fromEntries(items.map(({ name, source, since }) => [name, { source, since }]));

test('names, sources and dates: a variable, a command, a remembered value, a typed one and the key of a reviewer', LIMIT, async () => {
  const valueFile = path.join(tempDir('ksp-web-'), 'value');
  fs.writeFileSync(valueFile, VALUES.command);
  const w = await world({
    agn: [
      target('a1', { tokenEnv: 'VAR_TOK' }),
      target('a2', { tokenEnv: 'CMD_TOK' }),
      target('a3', { tokenEnv: 'STORE_TOK' }),
      target('a4', { tokenEnv: 'TYPED_TOK' }),
      target('a5', { review: { reviewer: 'r1', policy: 'only reads' } }),
    ],
    commands: ['CMD_TOK'],
    reviewers: { r1: { baseUrl: 'http://127.0.0.1:9', model: 'test-model', keyEnv: 'REV_KEY' } },
    env: { VAR_TOK: VALUES.env, REV_KEY: VALUES.review, FAKE_SECRET_OUT_FILE: valueFile },
  });
  assert.deepEqual(await ownerStore(w).write('secret', 'STORE_TOK', VALUES.store), { ok: true });
  const page = fakePage();
  const run = begin(w, { page, answers: { TYPED_TOK: VALUES.typed } });
  await readyAll(run, w);
  // The line is told once, after the project line, with the names of this project only and no value.
  assert.equal(page.of('secrets').length, 1);
  assert.deepEqual(page.sent.map((line) => Object.keys(line)[0]).slice(0, 3), ['project', 'secrets', 'remembered']);
  const { project, items } = page.last('secrets');
  assert.equal(project, null);
  for (const item of items) assert.deepEqual(Object.keys(item).sort(), ['name', 'since', 'source']);
  const got = byName(items);
  assert.deepEqual(Object.keys(got).sort(), ['CMD_TOK', 'REV_KEY', 'STORE_TOK', 'TYPED_TOK', 'VAR_TOK']);
  assert.deepEqual([got.VAR_TOK, got.CMD_TOK, got.REV_KEY], [
    { source: 'env', since: null }, { source: 'command', since: null }, { source: 'env', since: null },
  ]);
  assert.equal(got.STORE_TOK.source, 'store');
  assert.match(got.STORE_TOK.since, DATE);
  assert.equal(got.TYPED_TOK.source, 'typed');
  assert.match(got.TYPED_TOK.since, DATE, 'a typed value that was remembered afterwards has its date');
  // The store: its names once, with the date of each, the typed one included.
  assert.equal(page.of('remembered').length, 1);
  assert.deepEqual(page.last('remembered').map((item) => item.name), ['STORE_TOK', 'TYPED_TOK']);
  for (const item of page.last('remembered')) assert.deepEqual([Object.keys(item).sort(), DATE.test(item.since)], [['name', 'since'], true]);
  // No value, anywhere.
  for (const value of Object.values(VALUES)) assert.ok(!page.json().includes(value), value);
  assert.ok(!page.json().includes(MARK));
  assert.equal(await stopWith(run), 0);
  assert.equal(page.of('remembered').length, 1, 'once, not again at the stop');
});

test('a user name variable and a key file stay off the pipe, and so does every value of every source', LIMIT, async () => {
  const dir = tempDir(`ksp-web-${MARK}-`);
  const keyFile = path.join(dir, `key-${MARK}.pem`);
  fs.writeFileSync(keyFile, FILE_TEXT);
  const w = await world({
    agu: [target('u1', {
      tokenEnv: 'PASS_TOK', userEnv: 'THE_USER', keyFile,
    })],
    local: [{}],
    env: { PASS_TOK: VALUES.env, THE_USER: USER_VALUE },
  });
  const page = fakePage();
  const run = begin(w, { page });
  await readyAll(run, w);
  assert.deepEqual(page.last('secrets').items, [{ name: 'PASS_TOK', source: 'env', since: null }]);
  // A reconnect looks the user name up again: it stays off the pipe.
  assert.deepEqual((await reconnect(w, 'u1')).result, { end: 0 });
  assert.equal(page.of('secrets').length, 2);
  assert.deepEqual(page.last('secrets').items, [{ name: 'PASS_TOK', source: 'env', since: null }]);
  for (const text of [USER_VALUE, FILE_TEXT, keyFile, dir, 'THE_USER', VALUES.env, MARK]) assert.ok(!page.json().includes(text), text);
  assert.equal(await stopWith(run), 0);
});

test('a marker value in every source (variable, command, store, typed, reviewer) never stands on the pipe, with a reconnect too', LIMIT, async () => {
  const valueFile = path.join(tempDir('ksp-web-'), 'value');
  fs.writeFileSync(valueFile, VALUES.command);
  const w = await world({
    agn: [
      target('a1', { tokenEnv: 'VAR_TOK' }),
      target('a2', { tokenEnv: 'CMD_TOK' }),
      target('a3', { tokenEnv: 'STORE_TOK' }),
      target('a4', { tokenEnv: 'TYPED_TOK' }),
      target('a5', { review: { reviewer: 'r1', policy: 'only reads' } }),
    ],
    commands: ['CMD_TOK'],
    reviewers: { r1: { baseUrl: 'http://127.0.0.1:9', model: 'test-model', keyEnv: 'REV_KEY' } },
    env: { VAR_TOK: VALUES.env, REV_KEY: VALUES.review, FAKE_SECRET_OUT_FILE: valueFile },
  });
  await ownerStore(w).write('secret', 'STORE_TOK', VALUES.store);
  const page = fakePage();
  const run = begin(w, { page, answers: { TYPED_TOK: VALUES.typed } });
  await readyAll(run, w);
  for (const name of ['a1', 'a2', 'a3', 'a4']) assert.deepEqual((await reconnect(w, name)).result, { end: 0 });
  assert.equal(page.of('secrets').length, 5);
  for (const line of page.of('secrets')) assert.equal(line.secrets.items.length, 5, 'every name stays in each line');
  for (const value of Object.values(VALUES)) assert.ok(!page.json().includes(value), value);
  assert.ok(!page.json().includes(MARK));
  assert.equal(await stopWith(run), 0);
});

test('a locked store gives null, asks nothing and sends no question to the terminal', LIMIT, async () => {
  const w = await world({ agn: [target('a1', { tokenEnv: 'VAR_TOK' })], env: { VAR_TOK: VALUES.env } });
  // A passphrase store that holds an item and is locked in start: the key is never read.
  assert.deepEqual(await ownerStore(w, false).write('secret', 'OLD_TOK', VALUES.store), { ok: true });
  const page = fakePage();
  const run = begin(w, { page, keychain: false });
  await readyAll(run, w);
  assert.deepEqual(page.of('remembered'), [{ remembered: null }]);
  assert.deepEqual(run.asked, [], 'no question of any kind');
  assert.ok(!run.proc.stderr.text.includes('passphrase of the ksproxy store'));
  assert.ok(!page.json().includes('OLD_TOK'));
  assert.equal(await stopWith(run), 0);
});

test('no store at all gives an empty list, and the names of an open store come without a question', LIMIT, async () => {
  const w = await world({ agn: [target('a1', { tokenEnv: 'VAR_TOK' })], env: { VAR_TOK: VALUES.env } });
  const page = fakePage();
  const run = begin(w, { page, tty: false });
  await readyAll(run, w);
  assert.deepEqual(page.of('remembered'), [{ remembered: [] }]);
  assert.equal(await stopWith(run), 0);
});

test('after a reconnect the new source shows: a name that was missing is now the store, and the others stay', LIMIT, async () => {
  const w = await world({
    agn: [
      target('a1', { tokenEnv: 'FIRST_TOK', needs: true }),
      target('a2', { tokenEnv: 'SECOND_TOK', needs: true }),
    ],
    env: { FIRST_TOK: 'good-value' },
  });
  const page = fakePage();
  const run = begin(w, { page });
  await readyAll(run, w);
  assert.deepEqual(page.last('secrets').items, [{ name: 'FIRST_TOK', source: 'env', since: null }]);
  await ownerStore(w).write('secret', 'SECOND_TOK', 'good-value');
  assert.deepEqual((await reconnect(w, 'a2')).result, { end: 0 });
  assert.equal(page.of('secrets').length, 2);
  const { items } = page.last('secrets');
  assert.deepEqual(items.map((item) => [item.name, item.source]), [['FIRST_TOK', 'env'], ['SECOND_TOK', 'store']]);
  assert.match(items[1].since, DATE);
  // The same name read again from the store with a newer date replaces the older one.
  await new Promise((resolve) => { setTimeout(resolve, 20); });
  await ownerStore(w).write('secret', 'SECOND_TOK', 'good-value');
  assert.deepEqual((await reconnect(w, 'a2')).result, { end: 0 });
  const again = byName(page.last('secrets').items);
  assert.ok(again.SECOND_TOK.since > items[1].since);
  assert.equal(page.of('remembered').length, 1, 'the store is told once, not at a reconnect');
  assert.equal(await stopWith(run), 0);
});

test('an ssh login with a saved password: its name and source, never the password', LIMIT, async () => {
  const key = (...parts) => ['KSPROXY', ...parts].join('_');
  const w = await world({
    ssh: [{
      name: 'web1', host: 'web1.example.com', passwordEnv: 'WEB1_PASSWORD', allow: ['uptime'],
    }],
    env: {
      WEB1_PASSWORD: VALUES.env,
      [key('FAKE', 'SSH', 'ASK')]: 'password',
      [key('FAKE', 'SSH', 'ASK', 'PASSWORD')]: VALUES.env,
      [key('FAKE', 'SSH', 'LOG')]: path.join(tempDir('ksp-web-'), 'argv.log'),
    },
  });
  const page = fakePage();
  const run = begin(w, { page, tty: false });
  await readyAll(run, w);
  assert.deepEqual(page.last('secrets').items, [{ name: 'WEB1_PASSWORD', source: 'env', since: null }]);
  assert.ok(!page.json().includes(VALUES.env));
  assert.equal(await stopWith(run), 0);
});

test('without --view nothing is computed: the store is not asked for its names and the page is never opened', LIMIT, async () => {
  const w = await world({ agn: [target('a1', { tokenEnv: 'VAR_TOK' })], env: { VAR_TOK: VALUES.env } });
  const page = fakePage();
  let calls = 0;
  const run = begin(w, { page, select: { all: true } });
  const names = run.vault.namesIfOpen;
  run.vault.namesIfOpen = (...args) => {
    calls += 1;
    return names(...args);
  };
  await readyAll(run, w);
  assert.equal(await stopWith(run), 0);
  assert.equal(calls, 0);
  assert.deepEqual(page.sent, []);
});

test('--all-projects: each project tells its secrets, the one store is told once, after every project is open', LIMIT, async () => {
  const w = await makeWorld({ ssh: [], extraEnv: { NO_COLOR: '1', SHOP_TOK: VALUES.env, OPS_TOK: VALUES.env } });
  const dir = path.join(w.env[CONFIG_KEY], 'projects');
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  for (const [project, name, token] of [['shop', 'a1', 'SHOP_TOK'], ['ops', 'a2', 'OPS_TOK']]) {
    fs.writeFileSync(path.join(dir, `${project}.json`), JSON.stringify({ agn: [target(name, { tokenEnv: token })] }));
  }
  const page = fakePage();
  const proc = fakeProcess();
  proc.stderr.isTTY = true;
  const done = main(['start', '--all-projects', '--all', '--view'], w.env, { process: proc, openPage: page.openPage, limits: { followMs: 50 } });
  await waitFor(() => (proc.stdout.text.match(/Leave this running/g) ?? []).length >= 2, 20000, 'every project to be ready');
  const told = page.sent.filter((line) => line.secrets !== undefined).map((line) => [line.secrets.project, line.secrets.items.map((i) => i.name)]);
  assert.deepEqual(told.sort(), [['ops', ['OPS_TOK']], ['shop', ['SHOP_TOK']]]);
  assert.equal(page.of('remembered').length, 1);
  const at = page.sent.findIndex((line) => line.remembered !== undefined);
  assert.ok(at > page.sent.findLastIndex((line) => line.secrets !== undefined), 'after every project');
  assert.ok(!page.json().includes(VALUES.env));
  proc.emit('SIGINT');
  assert.equal(await done, 0);
  assert.equal(page.of('remembered').length, 1);
});

// A port of the owner through the fake ssh in stream mode, as test/owner-ports-start.test.js has it.
const service = await startService();
after(() => service.close());
const freePort = () => new Promise((resolve) => {
  const s = net.createServer();
  s.listen(0, '127.0.0.1', () => {
    const { port } = s.address();
    s.close(() => resolve(port));
  });
});

test('a port of the owner with a saved password: its name is a secret, and its reconnect tells the line again', LIMIT, async () => {
  const key = (name) => ['KSPROXY', name].join('_');
  const [port, other] = [await freePort(), await freePort()];
  const w = await makeWorld({
    ssh: [],
    extraEnv: {
      NO_COLOR: '1',
      PF_PASSWORD: VALUES.env,
      [key('FAKE_SSH_STREAM_PORT')]: String(service.port),
      [key('FAKE_SSH_ASK')]: 'password',
      [key('FAKE_SSH_ASK_PASSWORD')]: VALUES.env,
      [key('HEALTH_MS')]: '600000',
    },
  });
  fs.writeFileSync(path.join(w.env[CONFIG_KEY], 'inventory.json'), JSON.stringify({
    portforwards: {
      ssh: [
        {
          name: 'admin-ui', to: 'db1.example.com:5433', host: 'bastion1', localPort: port, passwordEnv: 'PF_PASSWORD',
        },
        { name: 'other-ui', to: 'db1.example.com:5434', host: 'bastion1', localPort: other, passwordEnv: 'PF_PASSWORD' },
      ],
    },
  }));
  const page = fakePage();
  const run = launch(w, { all: true, web: true }, { openPage: page.openPage, limits: { followMs: 50 } });
  runs.add(run);
  await ready(run);
  assert.deepEqual(page.last('secrets').items, [{ name: 'PF_PASSWORD', source: 'env', since: null }]);
  const proc = fakeProcess();
  const code = await reconnectCommand({ project: null, named: false, rest: ['admin-ui'] }, w.env, {
    proc, out: (text) => proc.stdout.write(`${text}\n`), err: (text) => proc.stderr.write(`${text}\n`),
  });
  assert.equal(code, 0, proc.stderr.text);
  assert.equal(page.of('secrets').length, 2);
  assert.deepEqual(page.last('secrets').items, [{ name: 'PF_PASSWORD', source: 'env', since: null }]);
  assert.ok(!page.json().includes(VALUES.env));
  assert.equal(await stopWith(run), 0);
});

test('a page whose send throws changes nothing: start opens, reconnects and the sources are still cleared', LIMIT, async () => {
  const w = await world({ agn: [target('a1', { tokenEnv: 'VAR_TOK', needs: true })], env: { VAR_TOK: 'good-value' } });
  const page = fakePage();
  const sends = [];
  const openPage = async () => ({
    address: ADDRESS,
    send: (line) => {
      sends.push(Object.keys(line)[0]);
      if (line.secrets !== undefined || line.remembered !== undefined) throw new Error('the page is gone');
    },
    close() {},
  });
  const run = begin(w, { page: { ...page, openPage } });
  await readyAll(run, w);
  assert.deepEqual((await reconnect(w, 'a1')).result, { end: 0 });
  assert.deepEqual(sends.filter((name) => name !== 'project'), ['secrets', 'remembered', 'secrets']);
  assert.equal(await stopWith(run), 0);
});

test('--all-projects: a page whose send throws at the store line changes nothing', LIMIT, async () => {
  const w = await makeWorld({ ssh: [], extraEnv: { NO_COLOR: '1', SHOP_TOK: VALUES.env } });
  const dir = path.join(w.env[CONFIG_KEY], 'projects');
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  fs.writeFileSync(path.join(dir, 'shop.json'), JSON.stringify({ agn: [target('a1', { tokenEnv: 'SHOP_TOK' })] }));
  const proc = fakeProcess();
  proc.stderr.isTTY = true;
  const openPage = async () => ({
    address: ADDRESS,
    send: (line) => {
      if (line.remembered !== undefined) throw new Error('the page is gone');
    },
    close() {},
  });
  const done = main(['start', '--all-projects', '--all', '--view'], w.env, { process: proc, openPage, limits: { followMs: 50 } });
  await waitFor(() => proc.stdout.text.includes('Leave this running'), 20000, 'the project to be ready');
  proc.emit('SIGINT');
  assert.equal(await done, 0);
});
