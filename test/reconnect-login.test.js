import test, { after, afterEach } from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import fs from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import path from 'node:path';
import { PassThrough } from 'node:stream';
import { fileURLToPath } from 'node:url';
import { connectors, limits } from '../src/kinds/mcp/index.js';
import { main } from '../src/cli.js';
import { startControlServer } from '../src/control.js';
import { controlSocketPath, withProject } from '../src/paths.js';
import { start } from '../src/start.js';
import { makeTerminal } from '../src/terminal.js';
import { callTool } from '../src/tools.js';
import { vaultAccess } from '../src/vault-access.js';
import {
  loopbackFetch, startAuthStandIn, startHttpStandIn, playUser,
} from './fixtures/mcp-server.js';
import {
  fakeProcess, freePorts, registerRun, waitFor,
} from './start-helpers.js';
import { tempDir } from './temp.js';

// The browser login of an mcp target at a reconnect: when the remembered login has ended, the running start does the
// login again. It listens for the answer of the browser and gives only the login address to ksproxy reconnect, which
// prints it and opens the browser; start trades the code, writes the new login to the store and opens the target.
// start runs in-process with the stand-ins of test/fixtures/mcp-server.js on 127.0.0.1 (every request through
// loopbackFetch), a terminal of makeTerminal on a fake terminal input, and the store of vaultAccess with the keychain
// stand-in or a passphrase. ksproxy reconnect runs in-process too, with an opener of the test that plays the user: no
// test starts open or xdg-open.

const STATE_KEY = ['KSPROXY', 'STATE', 'DIR'].join('_');
const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const HEALTH_KEY = ['KSPROXY', 'HEALTH', 'MS'].join('_');
const SECURITY_KEY = ['KSPROXY', 'SECURITY'].join('_');
const SECRET_TOOL_KEY = ['KSPROXY', 'SECRET', 'TOOL'].join('_');
const fakeSecurity = fileURLToPath(new URL('./fixtures/fake-security.js', import.meta.url));
const fakeSecretTool = fileURLToPath(new URL('./fixtures/fake-secret-tool.js', import.meta.url));
const STAND_IN = fileURLToPath(new URL('./fixtures/mcp-server.js', import.meta.url));
const BUS = 'unix:path=/run/user/1000/bus';
const SAY_OPEN = 'open this address in a browser to log in:';
const SAY_WAIT = 'waiting for the login in the browser';
const PASTE = 'or paste here the address the browser ended on (hidden): ';
const ENDED = 'the login ended: log in again';
const C8 = 'the running start stopped before the reconnect ended';
const C9 = 'waiting for the passphrase of the store in the terminal of start';
const C10 = 'the store is locked in the running start: stop start and start it again';
const NEW_PASS = 'new passphrase for the ksproxy store (hidden): ';
const AGAIN = 'the same passphrase again (hidden): ';
const ASK_PASS = 'passphrase of the ksproxy store (hidden): ';
const PASSPHRASE = 'pass-phrase-q7w3';
const SHOP_TOKEN = 'shop-token-made-up-0123';
const FAST = { N: 1024, r: 8, p: 1 };
const LIMIT = { timeout: 60000 };
const TOOLS = [{ name: 'get_issue', description: 'Get one issue', inputSchema: { type: 'object', properties: { issue_key: { type: 'string' } } } }];
const WAIT = { wait: 'passphrase' };

const savedLimits = { ...limits };
const savedConnectors = { ...connectors };
const closers = [];
const runs = new Set();
// Every HTTP server that listens in this file, the listeners of the logins included: a test that passes leaves none.
const servers = [];
const realListen = http.Server.prototype.listen;
http.Server.prototype.listen = function track(...args) {
  servers.push(this);
  return realListen.apply(this, args);
};

afterEach(async () => {
  for (const run of runs) run.proc.emit('SIGINT');
  await Promise.all([...runs].map((run) => run.done.catch(() => {})));
  runs.clear();
  Object.assign(limits, savedLimits);
  Object.assign(connectors, savedConnectors);
  for (const close of closers.splice(0)) await close();
});
after(() => {
  http.Server.prototype.listen = realListen;
  const open = servers.filter((server) => server.listening).map((server) => server.address().port);
  for (const server of servers) {
    server.closeAllConnections();
    server.close(() => {});
  }
  assert.deepEqual(open, [], 'a server of a login was left listening');
});

// A terminal input that is a TTY: a key is typed with emit('data').
function fakeTty() {
  const input = new EventEmitter();
  input.isTTY = true;
  input.raw = [];
  input.setRawMode = (on) => { input.raw.push(on); };
  input.resume = () => {};
  input.pause = () => {};
  return input;
}

// An opener of the browser: it keeps each address and its options, and plays the user when play is true.
function opener({ play = true } = {}) {
  const o = { opened: [], options: [], played: [] };
  o.open = (address, options) => {
    o.opened.push(address);
    o.options.push(options);
    if (!play) return undefined;
    const played = playUser(address);
    o.played.push(played);
    return played;
  };
  return o;
}

const write = (file, value) => {
  fs.mkdirSync(path.dirname(file), { recursive: true, mode: 0o700 });
  fs.writeFileSync(file, JSON.stringify(value));
};

// The stand-ins and the folders of one test. The MCP server takes a token the authorization server issued unless it
// is in refused. reachable false makes every request of the kind fail as a server out of reach. The stores of the test
// take the platform of this machine, as the store that main makes does, so that they read one another; keychain false
// makes a passphrase store, of Linux without a session bus. The inventory has cloudflare (a browser login), keep (a
// token login whose variable SHOP_TOKEN is set, which the server refuses: it is skipped) and notes, a local MCP server
// that always opens.
async function world({ keychain = true, project = null, more = {} } = {}) {
  const w = {
    refused: new Set(), reachable: true, keychain, platform: keychain ? process.platform : 'linux',
  };
  connectors.fetch = (address, init) => (w.reachable ? loopbackFetch(address, init)
    : Promise.reject(Object.assign(new TypeError('fetch failed'), { cause: Object.assign(new Error('refused'), { code: 'ECONNREFUSED' }) })));
  // authOptions is read by the stand-in at each request: a test sets delayMs to hold the token address.
  w.authOptions = {};
  const auth = await startAuthStandIn(w.authOptions);
  closers.push(auth.close);
  w.auth = auth;
  const accept = (token) => (auth.issued().includes(token) && !w.refused.has(token) ? 'ok' : 'refused');
  w.mcp = await startHttpStandIn({ tools: TOOLS, oauth: { authServer: auth.issuer, accept } });
  closers.push(w.mcp.close);
  const base = fs.realpathSync(tempDir('ksp-relogin-'));
  w.base = base;
  w.configDir = path.join(base, 'cfg');
  w.stateDir = path.join(base, 'st');
  fs.mkdirSync(path.join(base, 'home'));
  w.inventoryOf = () => ({
    mcp: [
      { name: 'cloudflare', url: w.mcp.url, login: 'oauth', allow: ['get_issue'] },
      {
        name: 'keep', url: w.mcp.url, login: 'token', tokenEnv: 'SHOP_TOKEN', allow: ['get_issue'],
      },
      { name: 'notes', command: [process.execPath, STAND_IN, JSON.stringify({ tools: TOOLS })], allow: ['get_issue'] },
    ],
  });
  w.inventory = (value, name = null) => write(name === null ? path.join(w.configDir, 'inventory.json') : path.join(w.configDir, 'projects', `${name}.json`), value);
  if (project === null) w.inventory(w.inventoryOf());
  w.env = {
    PATH: process.env.PATH,
    HOME: path.join(base, 'home'),
    NO_COLOR: '1',
    [CONFIG_KEY]: w.configDir,
    [STATE_KEY]: w.stateDir,
    [HEALTH_KEY]: '200',
    [SECURITY_KEY]: fakeSecurity,
    [SECRET_TOOL_KEY]: fakeSecretTool,
    FAKE_KEYCHAIN_FILE: path.join(base, 'items.json'),
    FAKE_KEYCHAIN_LOG: path.join(base, 'keychain.log'),
    SHOP_TOKEN,
    ...(keychain ? { DBUS_SESSION_BUS_ADDRESS: BUS } : {}),
    ...more,
  };
  // A second object of the store, as ksproxy secrets uses one: it types PASSPHRASE when it is asked.
  w.store = () => vaultAccess({
    env: w.env,
    terminal: {
      canAsk: true, exclusive: (fn) => fn(), ask: async () => ({ value: PASSPHRASE }), note() {},
    },
    platform: w.platform,
    scrypt: FAST,
  });
  w.item = async (name = 'default/cloudflare') => (await w.store().read('login', name)).value;
  // The login of name ends: the MCP server refuses its short token, and the authorization server its long one.
  w.end = async (name = 'default/cloudflare') => {
    const item = await w.item(name);
    w.refused.add(item.accessToken);
    const answer = await loopbackFetch(`${auth.base}/revoke`, { method: 'POST', body: new URLSearchParams({ token: item.refreshToken }) });
    await answer.arrayBuffer();
    return item;
  };
  w.calls = () => w.mcp.requests().filter((request) => request.message?.method === 'tools/call');
  w.tokenForms = () => auth.log.filter((entry) => entry.path === '/token').map((entry) => entry.form);
  return w;
}

// An in-process start of w: with a terminal on a fake TTY (or none, with tty false), the store of the world with the
// small scrypt numbers, the opener of start, and a control server that records each message it sends, in order with
// each write to stderr. argv runs main (startMany) instead, with its own terminal and store.
function launch(w, {
  tty = true, startOpener = opener(), more = {}, argv,
} = {}) {
  const input = argv !== undefined ? more.stdin : (tty ? fakeTty() : { isTTY: false });
  const proc = fakeProcess({ stdin: input });
  if (more.stdoutTty === true) {
    proc.stdout.isTTY = true;
    proc.stdout.columns = 240;
  }
  const order = [];
  proc.stderr.onWrite = (text) => order.push(['stderr', text]);
  const host = {
    process: proc,
    openBrowser: startOpener.open,
    limits: { followMs: 50, ...more.limits },
    startControlServer: (options) => startControlServer({
      ...options,
      handle: (name, send, signal) => options.handle(name, (message) => {
        order.push(['send', message]);
        return send(message);
      }, signal),
    }),
  };
  let done;
  if (argv === undefined) {
    const terminal = makeTerminal({ input, output: proc.stderr, signals: proc });
    const vault = vaultAccess({
      env: w.env, terminal, platform: w.platform, scrypt: FAST,
    });
    done = start({ all: true }, w.env, { ...host, terminal, vault });
  } else {
    done = main(argv, w.env, host);
  }
  const run = {
    proc, input, order, startOpener, done,
  };
  registerRun(run);
  runs.add(run);
  run.sent = () => order.filter(([what]) => what === 'send').map(([, message]) => message);
  return run;
}

async function ready(run, env, projects = [null]) {
  const lead = projects.length === 1 && projects[0] === null ? [''] : projects.map((name) => `[${name}] `);
  await waitFor(() => lead.every((prefix) => run.proc.stdout.text.includes(`${prefix}Leave this running`)), 30000, 'the session to be ready');
  for (const name of projects) {
    const own = name === null ? env : withProject(env, name);
    await waitFor(() => fs.existsSync(controlSocketPath(own)), 20000, 'the control socket');
  }
}

// ksproxy reconnect, in-process, with the opener of the test.
async function reconnect(w, name, theOpener, args = []) {
  const proc = fakeProcess();
  const code = await main(['reconnect', ...args, name], w.env, { process: proc, openBrowser: theOpener.open });
  return { code, stdout: proc.stdout.text, stderr: proc.stderr.text };
}

const call = (w, env = w.env) => callTool('mcp_call', { target: 'cloudflare', tool: 'get_issue', arguments: { issue_key: 'SHOP-1' } }, env);
const countOf = (text, part) => text.split(part).length - 1;
const sessionOf = (w) => JSON.parse(fs.readFileSync(path.join(w.stateDir, 'session', 'session.json'), 'utf8'));
const recordOf = (w) => sessionOf(w).targets.find((t) => t.name === 'cloudflare');
const type = (run, keys) => setImmediate(() => run.input.emit('data', keys));
const portOf = (address) => Number(new URL(new URL(address).searchParams.get('redirect_uri')).port);
// What the browser does at the authorization address, without going on to the callback: the address it is sent to.
async function authorizeOnly(address) {
  const asked = await loopbackFetch(address, { redirect: 'manual' });
  await asked.arrayBuffer();
  return new URL(asked.headers.get('location'));
}
const portFree = (port) => new Promise((resolve) => {
  const probe = net.createServer();
  probe.once('error', () => resolve(false));
  probe.listen(port, '127.0.0.1', () => probe.close(() => resolve(true)));
});
// The lines of the terminal of start about cloudflare after the stop began (CLOSING).
const afterClosing = (run) => {
  const err = run.proc.stderr.text;
  return err.slice(err.indexOf('CLOSING')).split('\n').filter((line) => line.includes(' cloudflare '));
};

// A start whose login of cloudflare was made at its begin, in its terminal, and has ended since: a call refused it,
// and start wrote its DOWN line (plan 3).
async function endedInRun(w, options = {}) {
  const run = launch(w, options);
  await ready(run, w.env);
  assert.match(run.proc.stderr.text, /mcp +cloudflare +UP/);
  const old = await w.end();
  assert.equal((await call(w)).isError, true);
  await waitFor(() => new RegExp(`mcp +cloudflare +DOWN +${ENDED}`).test(run.proc.stderr.text), 20000, 'the DOWN line');
  return { run, old };
}

test('a remembered login still good: UP, no login message, no opener', LIMIT, async () => {
  const w = await world();
  const run = launch(w);
  await ready(run, w.env);
  const before = await w.item();
  const theOpener = opener();
  const r = await reconnect(w, 'cloudflare', theOpener);
  assert.deepEqual(r, { code: 0, stdout: 'mcp cloudflare UP\n', stderr: '' });
  assert.deepEqual(run.sent(), [{ line: 'mcp cloudflare UP' }, { end: 0 }]);
  assert.deepEqual(theOpener.opened, []);
  assert.equal(run.startOpener.opened.length, 1, 'only the login of the begin');
  assert.deepEqual(await w.item(), before);
});

test('a login whose renewal was refused: start logs in again through the address that ksproxy reconnect shows and opens', LIMIT, async () => {
  const w = await world();
  const { run, old } = await endedInRun(w);
  const theOpener = opener();
  const r = await reconnect(w, 'cloudflare', theOpener);
  assert.equal(theOpener.opened.length, 1);
  const [address] = theOpener.opened;
  assert.ok(address.startsWith(`${w.auth.base}/authorize?`), address);
  assert.deepEqual(r, { code: 0, stdout: 'mcp cloudflare UP\n', stderr: `${SAY_OPEN}\n${address}\n${SAY_WAIT}\n` });
  assert.deepEqual(run.sent(), [{ login: address }, { line: 'mcp cloudflare UP' }, { end: 0 }]);
  // The opener of start is not used at a reconnect; the opener of the command gets no credential variable.
  assert.equal(run.startOpener.opened.length, 1);
  const { env } = theOpener.options[0];
  assert.equal(env.SHOP_TOKEN, undefined);
  assert.equal(env.PATH, w.env.PATH);
  assert.ok(!JSON.stringify(env).includes(SHOP_TOKEN));
  // The paste question is asked in the terminal of start, at the begin and at the reconnect.
  assert.equal(countOf(run.proc.stderr.text, PASTE), 2);
  // The new login is in the store, the record has no reason, and the next call carries the new token.
  const item = await w.item();
  assert.notEqual(item.accessToken, old.accessToken);
  assert.deepEqual(w.tokenForms().map((form) => form.grant_type), ['authorization_code', 'refresh_token', 'refresh_token', 'authorization_code']);
  const record = recordOf(w);
  assert.equal(record.state, 'up');
  assert.equal(Object.hasOwn(record, 'reason'), false);
  assert.deepEqual(await call(w), { text: 'exit code: 0\n--- stdout ---\ncalled get_issue with {"issue_key":"SHOP-1"}', isError: false });
  assert.equal(w.calls().at(-1).headers.authorization, `Bearer ${item.accessToken}`);
  assert.doesNotMatch(run.proc.stderr.text, /CLOSING/);
});

test('start without a terminal: the address of ksproxy reconnect is the way, and no paste question is asked', LIMIT, async () => {
  const w = await world();
  const first = launch(w);
  await ready(first, w.env);
  first.proc.emit('SIGINT');
  assert.equal(await first.done, 0);
  const { run } = await endedInRun(w, { tty: false });
  const theOpener = opener();
  const r = await reconnect(w, 'cloudflare', theOpener);
  assert.equal(r.code, 0);
  assert.equal(r.stdout, 'mcp cloudflare UP\n');
  assert.deepEqual(run.sent(), [{ login: theOpener.opened[0] }, { line: 'mcp cloudflare UP' }, { end: 0 }]);
  assert.equal(countOf(run.proc.stderr.text, PASTE), 0);
  assert.deepEqual(run.startOpener.opened, []);
  assert.equal((await call(w)).isError, false);
});

test('the paste in the terminal of start ends the login as at the begin; the pasted address is shown nowhere', LIMIT, async () => {
  const w = await world();
  const { run } = await endedInRun(w);
  const keeper = opener({ play: false });
  const pending = reconnect(w, 'cloudflare', keeper);
  await waitFor(() => countOf(run.proc.stderr.text, PASTE) === 2 && keeper.opened.length === 1, 20000, 'the paste question');
  const back = await authorizeOnly(keeper.opened[0]);
  type(run, `${back.href}\r`);
  const r = await pending;
  assert.equal(r.code, 0);
  assert.equal(r.stdout, 'mcp cloudflare UP\n');
  const code = back.searchParams.get('code');
  for (const text of [r.stdout, r.stderr, run.proc.stdout.text, run.proc.stderr.text]) assert.ok(!text.includes(code));
  assert.equal(run.input.raw.at(-1), false);
});

test('Ctrl-C at the paste question cancels only it: start runs on, and the answer of the browser still ends the login', LIMIT, async () => {
  const w = await world();
  const { run } = await endedInRun(w);
  let sigints = 0;
  run.proc.on('SIGINT', () => { sigints += 1; });
  const keeper = opener({ play: false });
  const pending = reconnect(w, 'cloudflare', keeper);
  await waitFor(() => countOf(run.proc.stderr.text, PASTE) === 2 && keeper.opened.length === 1, 20000, 'the paste question');
  type(run, '\u0003');
  await waitFor(() => run.input.raw.at(-1) === false, 20000, 'the question to end');
  const back = await authorizeOnly(keeper.opened[0]);
  const answer = await loopbackFetch(back.href);
  assert.equal(answer.status, 200);
  await answer.arrayBuffer();
  const r = await pending;
  assert.equal(r.code, 0);
  assert.equal(r.stdout, 'mcp cloudflare UP\n');
  assert.equal(sigints, 0, 'no SIGINT');
  assert.doesNotMatch(run.proc.stderr.text, /CLOSING/);
  assert.equal(countOf(run.proc.stderr.text, PASTE), 2, 'not asked again');
});

test('no answer within the wait of the login: SKIPPED with the reason of the browser login, and start runs on', LIMIT, async () => {
  const w = await world();
  const { run } = await endedInRun(w);
  limits.loginWaitMs = 200;
  const keeper = opener({ play: false });
  const r = await reconnect(w, 'cloudflare', keeper);
  assert.equal(r.code, 1);
  assert.equal(r.stdout, 'mcp cloudflare SKIPPED the browser login failed: no answer from the browser within 5 minutes\n');
  assert.equal(await portFree(portOf(keeper.opened[0])), true);
  assert.doesNotMatch(run.proc.stderr.text, /CLOSING/);
  assert.equal(recordOf(w), undefined, 'out of the session record, as a target skipped at start');
});

test('a stop during the login of a reconnect ends it at once: no line of the target after CLOSING, the port is free', LIMIT, async () => {
  const w = await world();
  const { run } = await endedInRun(w, { more: { limits: { reconnectStopMs: 20000 } } });
  limits.loginWaitMs = 20000;
  const keeper = opener({ play: false });
  const pending = reconnect(w, 'cloudflare', keeper);
  await waitFor(() => keeper.opened.length === 1, 20000, 'the address');
  const from = Date.now();
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  runs.delete(run);
  assert.ok(Date.now() - from < 5000, `start ended in ${Date.now() - from} ms`);
  const r = await pending;
  assert.equal(r.code, 1);
  assert.ok(r.stderr.endsWith(`${SAY_WAIT}\n${C8}\n`), r.stderr);
  assert.deepEqual(afterClosing(run), []);
  assert.match(run.proc.stderr.text, /CLOSED[^\n]*\n$/);
  assert.equal(await portFree(portOf(keeper.opened[0])), true);
});

// A start that began while no server of the login could be reached: cloudflare is skipped before the store is used,
// so no store exists yet when the reconnect logs in and must remember the login.
async function noStoreYet(w, options = {}) {
  w.reachable = false;
  const run = launch(w, options);
  await ready(run, w.env);
  assert.match(run.proc.stderr.text, /mcp +cloudflare +SKIPPED/);
  assert.equal(fs.existsSync(path.join(w.stateDir, 'vault', 'key.json')), false);
  w.reachable = true;
  return run;
}

test('a store that must be made, with a passphrase: one wait before the first prompt, two prompts, then UP and the login remembered', LIMIT, async () => {
  const w = await world({ keychain: false });
  const run = await noStoreYet(w);
  const theOpener = opener();
  const pending = reconnect(w, 'cloudflare', theOpener);
  await waitFor(() => run.proc.stderr.text.includes(NEW_PASS), 20000, 'the new passphrase');
  type(run, `${PASSPHRASE}\r`);
  await waitFor(() => run.proc.stderr.text.includes(AGAIN), 20000, 'the second question');
  type(run, `${PASSPHRASE}\r`);
  const r = await pending;
  assert.deepEqual(r, { code: 0, stdout: 'mcp cloudflare UP\n', stderr: `${SAY_OPEN}\n${theOpener.opened[0]}\n${SAY_WAIT}\n${C9}\n` });
  assert.deepEqual(run.sent(), [{ login: theOpener.opened[0] }, WAIT, { line: 'mcp cloudflare UP' }, { end: 0 }]);
  const waitAt = run.order.findIndex(([what, m]) => what === 'send' && m.wait === 'passphrase');
  const promptAt = run.order.findIndex(([what, text]) => what === 'stderr' && text.includes(NEW_PASS));
  assert.ok(waitAt >= 0 && waitAt < promptAt, 'the wait is sent before the first prompt');
  assert.equal(typeof (await w.item()).accessToken, 'string');
  assert.equal(run.input.raw.at(-1), false);
});

test('a store that must be made with the keychain stand-in: no wait and no question', LIMIT, async () => {
  const w = await world();
  const run = await noStoreYet(w);
  const theOpener = opener();
  const r = await reconnect(w, 'cloudflare', theOpener);
  assert.equal(r.code, 0);
  assert.deepEqual(run.sent(), [{ login: theOpener.opened[0] }, { line: 'mcp cloudflare UP' }, { end: 0 }]);
  assert.ok(!run.proc.stderr.text.includes(NEW_PASS));
  assert.equal(typeof (await w.item()).accessToken, 'string');
});

test('Ctrl-C at the new passphrase cancels only the question: start runs on, the target is up, the login is not remembered', LIMIT, async () => {
  const w = await world({ keychain: false });
  const run = await noStoreYet(w);
  let sigints = 0;
  run.proc.on('SIGINT', () => { sigints += 1; });
  const theOpener = opener();
  const pending = reconnect(w, 'cloudflare', theOpener);
  await waitFor(() => run.proc.stderr.text.includes(NEW_PASS), 20000, 'the new passphrase');
  type(run, '\u0003');
  const r = await pending;
  assert.equal(r.code, 0);
  assert.equal(r.stdout, 'mcp cloudflare UP\n');
  assert.ok(r.stderr.endsWith(`${C9}\n`));
  assert.equal(sigints, 0);
  assert.match(run.proc.stderr.text, /mcp +cloudflare +the login was not remembered: the store is locked\n/);
  assert.doesNotMatch(run.proc.stderr.text, /CLOSING/);
  assert.equal(fs.existsSync(path.join(w.stateDir, 'vault', 'key.json')), false);
  assert.equal(run.input.raw.at(-1), false);
});

test('a store that must be made without a terminal: nothing is asked, no wait, the target is up, and the login is not remembered with C10', LIMIT, async () => {
  const w = await world({ keychain: false });
  const run = await noStoreYet(w, { tty: false });
  const theOpener = opener();
  const r = await reconnect(w, 'cloudflare', theOpener);
  assert.equal(r.code, 0);
  assert.deepEqual(run.sent(), [{ login: theOpener.opened[0] }, { line: 'mcp cloudflare UP' }, { end: 0 }]);
  assert.match(run.proc.stderr.text, new RegExp(`mcp +cloudflare +the login was not remembered: ${C10}\\n`));
  assert.ok(!run.proc.stderr.text.includes(NEW_PASS));
  assert.equal(fs.existsSync(path.join(w.stateDir, 'vault', 'key.json')), false);
});

test('a locked passphrase store that holds the ended login: one wait, the passphrase, then the login address, then UP', LIMIT, async () => {
  const w = await world({ keychain: false });
  // The first start makes the passphrase store and remembers the login; a second start runs with it locked.
  const first = launch(w);
  await waitFor(() => first.proc.stderr.text.includes(NEW_PASS), 20000, 'the new passphrase');
  type(first, `${PASSPHRASE}\r`);
  await waitFor(() => first.proc.stderr.text.includes(AGAIN), 20000, 'the second question');
  type(first, `${PASSPHRASE}\r`);
  await ready(first, w.env);
  first.proc.emit('SIGINT');
  assert.equal(await first.done, 0);
  await w.end();
  w.reachable = false;
  const run = launch(w);
  await ready(run, w.env);
  w.reachable = true;
  const theOpener = opener();
  const pending = reconnect(w, 'cloudflare', theOpener);
  await waitFor(() => run.proc.stderr.text.includes(ASK_PASS), 20000, 'the passphrase');
  type(run, `${PASSPHRASE}\r`);
  const r = await pending;
  assert.equal(r.code, 0);
  assert.equal(r.stderr, `${C9}\n${SAY_OPEN}\n${theOpener.opened[0]}\n${SAY_WAIT}\n`);
  assert.deepEqual(run.sent(), [WAIT, { login: theOpener.opened[0] }, { line: 'mcp cloudflare UP' }, { end: 0 }]);
  assert.equal(countOf(run.proc.stderr.text, ASK_PASS), 1);
});

test('a login is per project and target: a reconnect in shop renews shop/cloudflare only', LIMIT, async () => {
  const w = await world({ project: 'shop' });
  const inventory = w.inventoryOf();
  inventory.mcp = inventory.mcp.filter((t) => t.name !== 'keep');
  w.inventory(inventory, 'shop');
  w.inventory(inventory, 'ops');
  const stdin = fakeTty();
  const run = launch(w, { argv: ['start', '--project', 'shop,ops', '--all'], more: { stdin } });
  await ready(run, w.env, ['shop', 'ops']);
  const ops = await w.item('ops/cloudflare');
  await w.end('shop/cloudflare');
  const shopEnv = withProject(w.env, 'shop');
  const theOpener = opener();
  const r = await reconnect(w, 'cloudflare', theOpener, ['--project', 'shop']);
  assert.equal(r.code, 0);
  assert.equal(r.stdout, 'mcp cloudflare UP\n');
  assert.equal(theOpener.opened.length, 1);
  assert.deepEqual(await w.item('ops/cloudflare'), ops);
  assert.equal((await call(w, shopEnv)).isError, false);
  assert.equal(w.calls().at(-1).headers.authorization, `Bearer ${(await w.item('shop/cloudflare')).accessToken}`);
});

test('no token, code, verifier or secret on the socket but the one login message, in an output, the log or the session files', LIMIT, async () => {
  const w = await world();
  const { run } = await endedInRun(w);
  const theOpener = opener();
  const r = await reconnect(w, 'cloudflare', theOpener);
  assert.equal(r.code, 0);
  const sessionTexts = fs.readdirSync(path.join(w.stateDir, 'session')).map((name) => path.join(w.stateDir, 'session', name))
    .filter((file) => fs.statSync(file).isFile()).map((file) => fs.readFileSync(file, 'latin1'));
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  const [address] = theOpener.opened;
  const state = new URL(address).searchParams.get('state');
  const forms = w.tokenForms();
  const secrets = [
    ...w.auth.issued(), SHOP_TOKEN,
    ...forms.map((form) => form.code).filter(Boolean), ...forms.map((form) => form.code_verifier).filter(Boolean),
  ];
  const sent = run.sent();
  assert.deepEqual(sent.filter((m) => Object.hasOwn(m, 'login')), [{ login: address }]);
  const audit = fs.readFileSync(path.join(w.stateDir, 'logs', 'audit.log'), 'latin1');
  const seen = [JSON.stringify(sent), r.stdout, r.stderr, run.proc.stdout.text, run.proc.stderr.text, audit, ...sessionTexts];
  for (const secret of secrets) {
    for (const part of [secret, secret.slice(0, 10), secret.slice(-10)]) {
      for (const text of seen) assert.ok(!text.includes(part), 'a part of a secret is nowhere');
    }
  }
  // The state is only in the login message and in the address lines, which are the address itself.
  const others = [JSON.stringify(sent.filter((m) => !Object.hasOwn(m, 'login'))), audit, ...sessionTexts, r.stdout, run.proc.stdout.text];
  for (const text of others) assert.ok(!text.includes(state));
  for (const text of [r.stderr, run.proc.stderr.text]) {
    for (const line of text.split('\n').filter((l) => l.includes(state))) assert.equal(line, address);
  }
});

// startMany with --listen: the reader of new-token is a readline on the input of the terminal. While the paste
// question of a reconnect's login takes the input, that reader is closed, so the pasted address never reaches it.
const NEW_TOKEN_SHOWN = '[listen] a new token was made; it is shown only now';
test('startMany --listen: the pasted address never reaches the new-token reader, is shown nowhere, and new-token works afterwards', LIMIT, async () => {
  const w = await world({ project: 'shop' });
  const inventory = w.inventoryOf();
  inventory.mcp = inventory.mcp.filter((t) => t.name !== 'keep');
  w.inventory(inventory, 'shop');
  const stdin = new PassThrough();
  stdin.isTTY = true;
  stdin.raw = [];
  stdin.setRawMode = (on) => { stdin.raw.push(on); };
  const [port] = await freePorts(1);
  const run = launch(w, { argv: ['start', '--project', 'shop', '--all', '--listen', `127.0.0.1:${port}`], more: { stdin, stdoutTty: true } });
  await waitFor(() => run.proc.stdout.text.includes(NEW_TOKEN_SHOWN), 30000, 'the listener and its token');
  const shopEnv = withProject(w.env, 'shop');
  await waitFor(() => fs.existsSync(controlSocketPath(shopEnv)), 20000, 'the control socket of shop');
  await w.end('shop/cloudflare');
  const keeper = opener({ play: false });
  const pending = reconnect(w, 'cloudflare', keeper, ['--project', 'shop']);
  await waitFor(() => countOf(run.proc.stderr.text, PASTE) === 2 && keeper.opened.length === 1, 20000, 'the paste question');
  const back = await authorizeOnly(keeper.opened[0]);
  stdin.write(`${back.href}\r`);
  const r = await pending;
  assert.equal(r.code, 0);
  assert.equal(r.stdout, 'mcp cloudflare UP\n');
  const code = back.searchParams.get('code');
  for (const text of [run.proc.stdout.text, run.proc.stderr.text, r.stdout, r.stderr]) assert.ok(!text.includes(code));
  assert.equal(countOf(run.proc.stdout.text, NEW_TOKEN_SHOWN), 1, 'no new token');
  assert.equal(countOf(run.proc.stdout.text, '[listen] type new-token'), 0, 'the reader said nothing');
  stdin.write('new-token\n');
  await waitFor(() => countOf(run.proc.stdout.text, NEW_TOKEN_SHOWN) === 2, 20000, 'a new token');
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

// A stop of start at a question or a wait of the login of a reconnect: the command gets C8, start ends at once, no
// line of the target is written after CLOSING, CLOSED is the last line, raw mode is off and the port of the login free.
async function stoppedAt(run, pending, signal, address) {
  const from = Date.now();
  run.proc.emit(signal);
  assert.equal(await run.done, 0);
  runs.delete(run);
  assert.ok(Date.now() - from < 5000, `start ended in ${Date.now() - from} ms`);
  const r = await pending;
  assert.equal(r.code, 1);
  assert.ok(r.stderr.endsWith(`${C8}\n`), r.stderr);
  assert.deepEqual(afterClosing(run), []);
  assert.match(run.proc.stderr.text, /CLOSED[^\n]*\n$/);
  if (run.input.raw?.length > 0) assert.equal(run.input.raw.at(-1), false);
  if (address !== undefined) assert.equal(await portFree(portOf(address)), true);
  return r;
}

for (const signal of ['SIGINT', 'SIGTERM']) {
  test(`a stop (${signal}) at the new passphrase of a store that a login makes: no line of the target after CLOSING, no store`, LIMIT, async () => {
    const w = await world({ keychain: false });
    const run = await noStoreYet(w);
    const theOpener = opener();
    const pending = reconnect(w, 'cloudflare', theOpener);
    await waitFor(() => run.proc.stderr.text.includes(NEW_PASS), 20000, 'the new passphrase');
    await stoppedAt(run, pending, signal, theOpener.opened[0]);
    assert.equal(fs.existsSync(path.join(w.stateDir, 'vault', 'key.json')), false);
  });
}

test('a stop at the paste question of a login (no answer of the browser yet): no line of the target after CLOSING', LIMIT, async () => {
  const w = await world();
  const { run } = await endedInRun(w);
  limits.loginWaitMs = 20000;
  const keeper = opener({ play: false });
  const pending = reconnect(w, 'cloudflare', keeper);
  await waitFor(() => countOf(run.proc.stderr.text, PASTE) === 2 && keeper.opened.length === 1, 20000, 'the paste question');
  await stoppedAt(run, pending, 'SIGTERM', keeper.opened[0]);
});

test('a stop while a login waits for the browser in a start without a terminal: no line of the target after CLOSING', LIMIT, async () => {
  const w = await world();
  const first = launch(w);
  await ready(first, w.env);
  first.proc.emit('SIGINT');
  assert.equal(await first.done, 0);
  const { run } = await endedInRun(w, { tty: false });
  limits.loginWaitMs = 20000;
  const keeper = opener({ play: false });
  const pending = reconnect(w, 'cloudflare', keeper);
  await waitFor(() => keeper.opened.length === 1, 20000, 'the address');
  await stoppedAt(run, pending, 'SIGINT', keeper.opened[0]);
});

test('a stop at the passphrase of a locked store that holds the ended login: no line of the target after CLOSING', LIMIT, async () => {
  const w = await world({ keychain: false });
  const first = launch(w);
  await waitFor(() => first.proc.stderr.text.includes(NEW_PASS), 20000, 'the new passphrase');
  type(first, `${PASSPHRASE}\r`);
  await waitFor(() => first.proc.stderr.text.includes(AGAIN), 20000, 'the second question');
  type(first, `${PASSPHRASE}\r`);
  await ready(first, w.env);
  first.proc.emit('SIGINT');
  assert.equal(await first.done, 0);
  await w.end();
  w.reachable = false;
  const run = launch(w);
  await ready(run, w.env);
  w.reachable = true;
  const theOpener = opener();
  const pending = reconnect(w, 'cloudflare', theOpener);
  await waitFor(() => run.proc.stderr.text.includes(ASK_PASS), 20000, 'the passphrase');
  await stoppedAt(run, pending, 'SIGINT');
  assert.deepEqual(theOpener.opened, []);
});

test('a stop while start trades the code of a login: no line of the target after CLOSING, and no login is written', LIMIT, async () => {
  const w = await world();
  const { run, old } = await endedInRun(w);
  // The token address is held from the moment the browser is opened: the renewals before it are answered at once.
  const theOpener = opener();
  const play = theOpener.open;
  theOpener.open = (address, options) => {
    w.authOptions.delayMs = 20000;
    return play(address, options);
  };
  const pending = reconnect(w, 'cloudflare', theOpener);
  await waitFor(() => w.tokenForms().filter((form) => form.grant_type === 'authorization_code').length === 2, 20000, 'the trade of the code');
  await stoppedAt(run, pending, 'SIGINT', theOpener.opened[0]);
  assert.equal((await w.item()).accessToken, old.accessToken);
});

test('a renewal of the old entry under way at a reconnect after a damaged item writes nothing: the store keeps the new login', LIMIT, async () => {
  const w = await world();
  // The first renewal by its long token is held before it is sent, until the test lets it go.
  let release;
  const letGo = new Promise((resolve) => { release = resolve; });
  let heldAt = null;
  const through = connectors.fetch;
  connectors.fetch = async (address, init) => {
    if (heldAt === null && String(init?.body).includes('grant_type=refresh_token')) {
      heldAt = Date.now();
      await letGo;
    }
    return through(address, init);
  };
  const run = launch(w, { more: { limits: { callWaitMs: 300 } } });
  await ready(run, w.env);
  // The item is damaged, so that the old entry renews it under the lock and the reconnect needs the browser; the
  // server refuses the old short token, so that a call starts the renewal.
  const old = await w.item();
  const { path: file } = await w.store().itemPath('login', 'default/cloudflare');
  fs.writeFileSync(file, 'damaged');
  w.refused.add(old.accessToken);
  const waiting = call(w);
  await waitFor(() => heldAt !== null, 20000, 'the renewal of the old entry');
  assert.equal(fs.existsSync(`${file}.lock`), true, 'the renewal holds the lock');
  const r = await reconnect(w, 'cloudflare', opener());
  assert.equal(r.code, 0);
  assert.equal(r.stdout, 'mcp cloudflare UP\n');
  const fresh = await w.item();
  assert.equal(fresh.accessToken !== old.accessToken, true, 'a new login');
  const printed = run.proc.stderr.text;
  release();
  await waitFor(() => !fs.existsSync(`${file}.lock`), 20000, 'the end of the renewal of the old entry');
  assert.equal(w.tokenForms().filter((form) => form.grant_type === 'refresh_token').length, 1, 'the held renewal was sent');
  // The waiting call of the old entry was ended by the reconnect, as before.
  assert.deepEqual(await waiting, { text: 'REFUSED (mcp cloudflare): the call failed inside the session', isError: true });
  // Compared without showing the tokens when it fails.
  assert.equal(JSON.stringify(await w.item()) === JSON.stringify(fresh), true, 'the store holds the new login');
  assert.equal(run.proc.stderr.text, printed, 'nothing is said for the old entry');
  assert.equal((await call(w)).isError, false);
  assert.equal(w.calls().at(-1).headers.authorization === `Bearer ${fresh.accessToken}`, true, 'the new token');
  for (const token of w.auth.issued()) {
    for (const text of [r.stdout, r.stderr, run.proc.stdout.text, run.proc.stderr.text]) assert.ok(!text.includes(token));
  }
});

test('a renewal of the old entry under way at a reconnect, with a login still good: the rotated tokens reach the store and the new entry', LIMIT, async () => {
  const w = await world();
  // The first renewal by a long token is held before it is sent, until the test lets it go. The status of every answer
  // of the token address is kept: the server refuses a long token with 400.
  let release;
  const letGo = new Promise((resolve) => { release = resolve; });
  let heldAt = null;
  const tokenStatuses = [];
  const through = connectors.fetch;
  connectors.fetch = async (address, init) => {
    const renewal = String(init?.body).includes('grant_type=refresh_token');
    if (heldAt === null && renewal) {
      heldAt = Date.now();
      await letGo;
    }
    const answer = await through(address, init);
    if (renewal) tokenStatuses.push(answer.status);
    return answer;
  };
  const run = launch(w, { more: { limits: { callWaitMs: 300 } } });
  await ready(run, w.env);
  const old = await w.item();
  // The server refuses the short token once, so that a call of the old entry starts its renewal under the lock.
  w.refused.add(old.accessToken);
  const { path: file } = await w.store().itemPath('login', 'default/cloudflare');
  const waiting = call(w);
  await waitFor(() => heldAt !== null, 20000, 'the renewal of the old entry');
  assert.equal(fs.existsSync(`${file}.lock`), true, 'the renewal holds the lock');
  w.refused.delete(old.accessToken);
  // The reconnect opens the new entry with the remembered login, which is still good: no browser.
  const theOpener = opener();
  const r = await reconnect(w, 'cloudflare', theOpener);
  assert.deepEqual(r, { code: 0, stdout: 'mcp cloudflare UP\n', stderr: '' });
  assert.deepEqual(theOpener.opened, []);
  assert.equal(run.startOpener.opened.length, 1, 'only the login of the begin');
  assert.deepEqual(await waiting, { text: 'REFUSED (mcp cloudflare): the call failed inside the session', isError: true });
  const printed = run.proc.stderr.text;
  // The server takes the old long token, gives new tokens and refuses that long token from now on (it rotates).
  release();
  await waitFor(() => !fs.existsSync(`${file}.lock`), 20000, 'the end of the renewal of the old entry');
  assert.equal(run.proc.stderr.text, printed, 'nothing is said for the old entry');
  const renewed = await w.item();
  assert.equal(renewed.refreshToken !== old.refreshToken && renewed.accessToken !== old.accessToken, true, 'the store holds the renewed tokens');
  assert.equal(w.auth.issued().includes(renewed.refreshToken), true);
  // The server now refuses the old short token too: the new entry takes the renewed tokens from the store.
  w.refused.add(old.accessToken);
  assert.equal((await call(w)).isError, false);
  assert.equal(w.calls().at(-1).headers.authorization === `Bearer ${renewed.accessToken}`, true, 'the renewed token');
  // The used long token was sent once, and no renewal was ever refused: the old one and the one of the new entry worked.
  const forms = w.tokenForms().filter((form) => form.grant_type === 'refresh_token');
  assert.equal(forms.filter((form) => form.refresh_token === old.refreshToken).length, 1);
  assert.equal(tokenStatuses.length, forms.length);
  assert.ok(tokenStatuses.length >= 1);
  assert.deepEqual(tokenStatuses.filter((status) => status !== 200), [], 'no renewal was refused');
  assert.doesNotMatch(run.proc.stderr.text, /cloudflare +DOWN/);
  assert.equal(recordOf(w).state, 'up');
  for (const token of w.auth.issued()) {
    for (const text of [r.stdout, r.stderr, run.proc.stdout.text, run.proc.stderr.text]) assert.ok(!text.includes(token));
  }
});

// cloudflare with an app of the owner at the authorization server, which registers nobody; its secret is in no variable.
async function ownWorld(options = {}) {
  const w = await world(options);
  Object.assign(w.authOptions, {
    metadata: { registration_endpoint: undefined },
    ownClients: { 'shop-app': { secret: 'shop-client-made-up-0123', redirect: 'http://127.0.0.1/callback' } },
  });
  const inventory = w.inventoryOf();
  Object.assign(inventory.mcp[0], { clientId: 'shop-app', issuer: w.auth.issuer, clientSecretEnv: 'SHOP_CLIENT_SECRET' });
  w.inventory(inventory);
  return w;
}
const ASK_SECRET = 'SHOP_CLIENT_SECRET for cloudflare (hidden, Enter to skip): ';
// Types value at the question for the client secret, each time it is asked.
function typeSecret(run, value) {
  const before = run.proc.stderr.onWrite;
  run.proc.stderr.onWrite = (text) => {
    before(text);
    if (text.includes(ASK_SECRET)) type(run, `${value}\r`);
  };
}

test('an own app: a client secret typed at start is remembered, and a reconnect takes it from the store and asks nothing', LIMIT, async () => {
  const w = await ownWorld();
  const run = launch(w);
  typeSecret(run, 'shop-client-made-up-0123');
  await ready(run, w.env);
  assert.match(run.proc.stderr.text, /mcp +cloudflare +UP/);
  assert.match(run.proc.stderr.text, /\nremembered SHOP_CLIENT_SECRET\n/);
  // The login is due at the reconnect: it is renewed with the secret.
  limits.renewBeforeMs = 2 * 3600 * 1000;
  const theOpener = opener();
  const r = await reconnect(w, 'cloudflare', theOpener);
  assert.deepEqual(r, { code: 0, stdout: 'mcp cloudflare UP\n', stderr: '' });
  assert.equal(countOf(run.proc.stderr.text, ASK_SECRET), 1, 'asked at the begin only');
  assert.deepEqual(theOpener.opened, []);
  assert.deepEqual(w.tokenForms().map((form) => form.grant_type), ['authorization_code', 'refresh_token']);
  for (const form of w.tokenForms()) assert.equal(form.client_secret, 'shop-client-made-up-0123');
  for (const text of [run.proc.stdout.text, run.proc.stderr.text, JSON.stringify(run.sent())]) assert.ok(!text.includes('shop-client-made-up-0123'));
});

test('an own app: a client secret typed at start and not remembered is not there at a reconnect', LIMIT, async () => {
  const w = await ownWorld({ keychain: false });
  const run = launch(w);
  typeSecret(run, 'shop-client-made-up-0123');
  const before = run.proc.stderr.onWrite;
  run.proc.stderr.onWrite = (text) => {
    before(text);
    if (text.includes(NEW_PASS)) type(run, '\r');
  };
  await ready(run, w.env);
  assert.match(run.proc.stderr.text, /SHOP_CLIENT_SECRET was not remembered: the store is locked/);
  const r = await reconnect(w, 'cloudflare', opener());
  assert.deepEqual(r, { code: 1, stdout: 'mcp cloudflare SKIPPED SHOP_CLIENT_SECRET is not set\n', stderr: '' });
});
