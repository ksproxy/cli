import test, { after, afterEach } from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import fs from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import mcp, { connectors, limits } from '../src/kinds/mcp/index.js';
import { main } from '../src/cli.js';
import { start } from '../src/start.js';
import { callTool } from '../src/tools.js';
import { vaultAccess } from '../src/vault-access.js';
import {
  loopbackFetch, playUser, startAuthStandIn, startHttpStandIn,
} from './fixtures/mcp-server.js';
import { fakeProcess, registerRun, waitFor } from './start-helpers.js';
import { tempDir } from './temp.js';

// The browser login of an oauth target through ksproxy start, startMany and doctor, in this process: the MCP server
// and its authorization server are the stand-ins of test/fixtures/mcp-server.js on 127.0.0.1, every request of the
// kind goes through loopbackFetch (connectors.fetch), which throws for any other host, and the browser is played by an
// opener of the test given as host.openBrowser: no test starts open or xdg-open. The terminal is a real one on a fake
// terminal input, the store is vaultAccess with the keychain stand-ins, and every folder is a temporary one.

const STATE_KEY = ['KSPROXY', 'STATE', 'DIR'].join('_');
const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const HEALTH_KEY = ['KSPROXY', 'HEALTH', 'MS'].join('_');
const SECURITY_KEY = ['KSPROXY', 'SECURITY'].join('_');
const SECRET_TOOL_KEY = ['KSPROXY', 'SECRET', 'TOOL'].join('_');
const fakeSecurity = fileURLToPath(new URL('./fixtures/fake-security.js', import.meta.url));
const fakeSecretTool = fileURLToPath(new URL('./fixtures/fake-secret-tool.js', import.meta.url));
const BUS = 'unix:path=/run/user/1000/bus';
const NOT_LOGGED_IN = 'not logged in: run ksproxy start in a terminal once, or ksproxy reconnect for this target while start runs';
const ENDED = 'the login ended: log in again';
// The one text for the agent of a refused target.
const REFUSED = 'the target cloudflare is not available: its login must be renewed by the owner';
const SAY_OPEN = 'open this address in a browser to log in:';
const SAY_WAIT = 'waiting for the login in the browser';
const PASTE = 'or paste here the address the browser ended on (hidden): ';
// Every test fails after a minute instead of hanging the run.
const LIMIT = { timeout: 60000 };
const TOOLS = [{
  name: 'get_issue',
  description: 'Get one issue',
  inputSchema: { type: 'object', properties: { issue_key: { type: 'string' }, standIn: { type: 'object' } } },
}];

const saved = { ...limits };
const savedConnectors = { ...connectors };
const closers = [];
// Every HTTP server that listens in this file, the listeners of the logins included: a test that passes leaves none.
const servers = [];
const realListen = http.Server.prototype.listen;
http.Server.prototype.listen = function track(...args) {
  servers.push(this);
  return realListen.apply(this, args);
};
const runs = new Set();

afterEach(async () => {
  for (const run of runs) run.proc.emit('SIGINT');
  await Promise.all([...runs].map((run) => run.done.catch(() => {})));
  runs.clear();
  Object.assign(limits, saved);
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

// A terminal input: start asks on it (the paste of the login), and nothing is ever typed.
function ttyStdin() {
  const input = new EventEmitter();
  input.isTTY = true;
  input.setRawMode = () => {};
  input.resume = () => {};
  input.pause = () => {};
  return input;
}

// The opener of the browser: it keeps each address and what came with it, then plays the user (or does nothing).
function player({ play = true } = {}) {
  const p = { opened: [], options: [] };
  p.open = (address, options) => {
    p.opened.push(address);
    p.options.push(options);
    return play ? playUser(address) : undefined;
  };
  return p;
}

const write = (file, value) => {
  fs.mkdirSync(path.dirname(file), { recursive: true, mode: 0o700 });
  fs.writeFileSync(file, JSON.stringify(value));
};

// The stand-ins and the folders of one test. The MCP server takes a token the authorization server issued, unless it
// is in refused or accepting(token) says no; with lacking set, it answers 403 insufficient_scope.
async function world({ targets = ['cloudflare'] } = {}) {
  connectors.fetch = loopbackFetch;
  const auth = await startAuthStandIn();
  closers.push(auth.close);
  const w = {
    auth, refused: new Set(), accepting: () => true, lacking: false,
  };
  const accept = (token) => {
    if (!auth.issued().includes(token) || w.refused.has(token) || !w.accepting(token)) return 'refused';
    return w.lacking ? 'insufficient_scope' : 'ok';
  };
  w.mcp = await startHttpStandIn({ tools: TOOLS, oauth: { authServer: auth.issuer, accept } });
  closers.push(w.mcp.close);
  const base = fs.realpathSync(tempDir('ksp-login-'));
  w.base = base;
  w.configDir = path.join(base, 'cfg');
  w.stateDir = path.join(base, 'st');
  fs.mkdirSync(path.join(base, 'home'));
  w.target = (name, more = {}) => ({
    name, url: w.mcp.url, login: 'oauth', allow: ['get_issue'], ...more,
  });
  w.inventory = (inventory, project = null) => write(
    project === null ? path.join(w.configDir, 'inventory.json') : path.join(w.configDir, 'projects', `${project}.json`),
    inventory,
  );
  w.inventory({ mcp: targets.map((name) => w.target(name)) });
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
    DBUS_SESSION_BUS_ADDRESS: BUS,
  };
  w.vault = () => vaultAccess({
    env: w.env, terminal: { canAsk: false, exclusive: (fn) => fn(), note() {} },
  });
  w.item = async (name = 'default/cloudflare') => (await w.vault().read('login', name)).value;
  w.tokens = () => auth.log.filter((entry) => entry.path === '/token').map((entry) => entry.form.grant_type);
  w.calls = () => w.mcp.requests().filter((request) => request.message?.method === 'tools/call');
  // The refresh token is taken back at the authorization server, as an owner does in its settings.
  w.revoke = async (token) => {
    const answer = await loopbackFetch(`${auth.base}/revoke`, { method: 'POST', body: new URLSearchParams({ token }) });
    await answer.arrayBuffer();
  };
  return w;
}

// An in-process start of w with the opener; terminal false gives a process without a terminal.
function launch(w, opener, { terminal = true, argv, more = {} } = {}) {
  assert.equal(typeof opener.open, 'function', 'every start of an oauth target gives host.openBrowser');
  const proc = fakeProcess(terminal ? { stdin: ttyStdin() } : {});
  const host = {
    process: proc, openBrowser: opener.open, limits: { followMs: 50 }, ...more,
  };
  const run = { proc, done: argv === undefined ? start({ all: true }, w.env, host) : main(argv, w.env, host) };
  registerRun(run);
  runs.add(run);
  return run;
}

const ready = (run, prefixes = ['']) => waitFor(
  () => prefixes.every((prefix) => run.proc.stdout.text.includes(`${prefix}Leave this running`)),
  30000,
  'the session to be ready',
);

async function stop(run) {
  run.proc.emit('SIGINT');
  const code = await run.done;
  runs.delete(run);
  return code;
}

const lines = (text) => text.split('\n');
const call = (w, args = { issue_key: 'SHOP-1' }) => callTool('mcp_call', { target: 'cloudflare', tool: 'get_issue', arguments: args }, w.env);
const isAddress = (w) => (line) => line.startsWith(`${w.auth.base}/authorize?`);

// A first start that logs in, then stops: the login is remembered.
async function loggedIn(w) {
  const run = launch(w, player());
  await ready(run);
  assert.equal(await stop(run), 0);
  assert.equal(typeof (await w.item()).accessToken, 'string');
}

test('the first start logs in through the browser and remembers the login; a second start only uses it', LIMIT, async () => {
  const w = await world();
  const first = player();
  const run = launch(w, first);
  await ready(run);
  const err = lines(run.proc.stderr.text);
  const at = (pattern) => err.findIndex((line) => pattern.test(line));
  const order = [
    at(/mcp +cloudflare +OPENING +http:\/\/127\.0\.0\.1:\d+\/mcp, browser login$/),
    at(new RegExp(`mcp +cloudflare +${SAY_OPEN}$`)),
    err.findIndex(isAddress(w)),
    at(new RegExp(`mcp +cloudflare +${SAY_WAIT}$`)),
    at(/mcp +cloudflare +logged in$/),
    at(/mcp +cloudflare +UP/),
  ];
  assert.ok(order.every((index, i) => index >= 0 && (i === 0 || index > order[i - 1])), JSON.stringify(order));
  assert.equal(err.find((line) => line.includes('OPENING')).replace(/^.*OPENING +/, ''), `${w.mcp.url}, browser login`);
  assert.deepEqual(first.opened, [err.find(isAddress(w))]);
  assert.ok(run.proc.stderr.text.includes(PASTE));
  const item = await w.item();
  const [access, refresh] = w.auth.issued();
  assert.deepEqual([item.url, item.issuer, item.accessToken, item.refreshToken], [w.mcp.url, w.auth.issuer, access, refresh]);
  assert.deepEqual(await call(w), { text: 'exit code: 0\n--- stdout ---\ncalled get_issue with {"issue_key":"SHOP-1"}', isError: false });
  assert.equal(w.calls().at(-1).headers.authorization, `Bearer ${access}`);
  assert.equal(await stop(run), 0);

  const second = player();
  const again = launch(w, second);
  await ready(again);
  const text = again.proc.stderr.text;
  assert.match(text, /mcp +cloudflare +OPENING .*\n.*mcp +cloudflare +1 tools listed, 1 exported\n.*mcp +cloudflare +UP/);
  for (const said of [SAY_OPEN, SAY_WAIT, 'logged in', PASTE]) assert.ok(!text.includes(said), said);
  assert.deepEqual(second.opened, []);
  assert.deepEqual(w.tokens(), ['authorization_code']);
  assert.deepEqual(await call(w), { text: 'exit code: 0\n--- stdout ---\ncalled get_issue with {"issue_key":"SHOP-1"}', isError: false });
  assert.equal(w.calls().at(-1).headers.authorization, `Bearer ${access}`);
  assert.equal(await stop(again), 0);
});

test('--log-format without {command}: the lines that the login says come in the default format, so that none is lost', LIMIT, async () => {
  const w = await world();
  const first = player();
  const run = launch(w, first, { argv: ['start', '--all', '--log-format', '{time} {status} {name}'] });
  await ready(run);
  const err = lines(run.proc.stderr.text);
  // A said line in the default format: the name column 10 wide, cloudflare, then no status and no duration.
  for (const said of [SAY_OPEN, SAY_WAIT, 'logged in']) {
    assert.ok(err.some((line) => new RegExp(`^\\d\\d:\\d\\d:\\d\\d  mcp   cloudflare {20}${said}$`).test(line)), said);
  }
  assert.deepEqual(first.opened, [err.find(isAddress(w))]);
  // The lines of the log in the pattern, which has no command: the time, the status padded to 8, the name.
  assert.ok(err.some((line) => /^\d\d:\d\d:\d\d OPENING {2}cloudflare$/.test(line)), run.proc.stderr.text);
  assert.ok(err.some((line) => /^\d\d:\d\d:\d\d UP {7}cloudflare$/.test(line)), run.proc.stderr.text);
  assert.match(run.proc.stdout.text, /^\d\d:\d\d:\d\d READY {4}session$/m);
  assert.equal(await stop(run), 0);
  assert.match(run.proc.stderr.text, /^\d\d:\d\d:\d\d CLOSED {3}session$/m);
});

test('without a terminal a target that needs a login is skipped, and nothing is opened or registered', LIMIT, async () => {
  const w = await world();
  const opener = player();
  const run = launch(w, opener, { terminal: false });
  assert.equal(await run.done, 1);
  runs.delete(run);
  assert.match(run.proc.stderr.text, new RegExp(`mcp +cloudflare +SKIPPED +${NOT_LOGGED_IN}\\n`));
  assert.deepEqual(opener.opened, []);
  assert.deepEqual(w.auth.log.filter((entry) => !entry.path.startsWith('/.well-known/')), []);
});

test('the opener gets the address alone and the environment of a credential command: no credential variable', LIMIT, async () => {
  const w = await world();
  w.inventory({ mcp: [w.target('cloudflare'), { ...w.target('keep'), login: 'token', tokenEnv: 'SHOP_TOKEN' }] });
  Object.assign(w.env, {
    SHOP_TOKEN: 'shop-token-made-up-0123', DISPLAY: ':0', WAYLAND_DISPLAY: 'wayland-0', XDG_RUNTIME_DIR: '/run/user/1000', XDG_DATA_DIRS: '/usr/share',
  });
  const opener = player();
  const run = launch(w, opener);
  await ready(run);
  assert.equal(opener.opened.length, 1);
  const { env } = opener.options[0];
  for (const name of ['PATH', 'HOME', 'DISPLAY', 'WAYLAND_DISPLAY', 'DBUS_SESSION_BUS_ADDRESS', 'XDG_RUNTIME_DIR', 'XDG_DATA_DIRS']) {
    assert.equal(env[name], w.env[name], name);
  }
  assert.equal(env.SHOP_TOKEN, undefined);
  assert.ok(!JSON.stringify(env).includes('shop-token-made-up-0123'));
  assert.equal(await stop(run), 0);
});

test('the opener gets no credential variable of another project or of another inventory file', LIMIT, async () => {
  const w = await world({ targets: [] });
  const keep = (name, variable) => ({ ...w.target(name), login: 'token', tokenEnv: variable });
  w.inventory({ mcp: [w.target('cloudflare'), keep('shopkeep', 'SHOP_KEY')] }, 'shop');
  w.inventory({ mcp: [w.target('cloudflare'), keep('opskeep', 'OPS_KEY')] }, 'ops');
  // A project that this start does not run: its variable is a credential of a valid inventory file all the same.
  w.inventory({ mcp: [keep('lone', 'LONE_KEY')] }, 'lone');
  const values = { SHOP_KEY: 'shop-key-made-up-0123', OPS_KEY: 'ops-key-made-up-45678', LONE_KEY: 'lone-key-made-up-9012' };
  Object.assign(w.env, values, {
    DISPLAY: ':0', WAYLAND_DISPLAY: 'wayland-0', XDG_RUNTIME_DIR: '/run/user/1000',
  });
  const opener = player();
  const run = launch(w, opener, { argv: ['start', '--project', 'shop,ops', '--all'] });
  await ready(run, ['[shop] ', '[ops] ']);
  assert.equal(opener.options.length, 2);
  for (const { env } of opener.options) {
    for (const name of ['PATH', 'HOME', 'DISPLAY', 'WAYLAND_DISPLAY', 'DBUS_SESSION_BUS_ADDRESS', 'XDG_RUNTIME_DIR']) assert.equal(env[name], w.env[name], name);
    for (const [name, value] of Object.entries(values)) {
      assert.equal(env[name], undefined, name);
      assert.ok(!JSON.stringify(env).includes(value), name);
    }
  }
  assert.equal(await stop(run), 0);
});

test('every request of the login and of its server goes through the fetch of the kind', LIMIT, async () => {
  const w = await world();
  const asked = [];
  const methods = [];
  connectors.fetch = (address, init) => {
    asked.push(`${init?.method ?? 'GET'} ${new URL(address).pathname}`);
    // The requests of the connect carry the login: their JSON-RPC method, when they hold an Authorization header.
    if (new Headers(init?.headers).get('authorization') !== null) methods.push(JSON.parse(init.body).method);
    return loopbackFetch(address, init);
  };
  const run = launch(w, player());
  await ready(run);
  assert.equal(await stop(run), 0);
  const metadata = new URL(w.auth.metadataPath, w.auth.base).pathname;
  for (const wanted of ['POST /mcp', `GET ${metadata}`, 'POST /register', 'POST /token']) assert.ok(asked.includes(wanted), wanted);
  assert.ok(asked.indexOf('POST /register') < asked.indexOf('POST /token'));
  assert.ok(methods.includes('server/discover'), JSON.stringify(methods));
  assert.ok(methods.includes('tools/list'), JSON.stringify(methods));
});

test('the question for the pasted address starts with the label of the terminal', LIMIT, async () => {
  const w = await world();
  const run = launch(w, player(), { more: { terminalLabel: 'LABEL-OF-SHOP ' } });
  await ready(run);
  assert.ok(run.proc.stderr.text.includes(`LABEL-OF-SHOP ${PASTE}`), run.proc.stderr.text);
  assert.equal(await stop(run), 0);
});

// Every file under a folder, its path relative to it.
const filesUnder = (dir) => (fs.existsSync(dir) ? fs.readdirSync(dir, { recursive: true }).map(String) : []);

test('a stop while the login waits for the browser ends the start: the port is free, no lock is left, nothing is remembered', LIMIT, async () => {
  const w = await world();
  // Far longer than the 5 seconds the start has to end after the stop: only the stop can end this wait in time.
  limits.loginWaitMs = 20000;
  const opener = player({ play: false });
  const run = launch(w, opener);
  await waitFor(() => run.proc.stderr.text.includes(SAY_WAIT), 30000, 'the wait for the browser');
  const port = Number(new URL(new URL(opener.opened[0]).searchParams.get('redirect_uri')).port);
  run.proc.emit('SIGINT');
  // Ctrl-C ends a start with 0, as when the session ran, and within 5 seconds of it.
  let timer;
  const late = new Promise((resolve) => { timer = setTimeout(() => resolve('still running 5 seconds after the stop'), 5000); });
  const over = await Promise.race([run.done, late]);
  clearTimeout(timer);
  if (over !== 0) {
    // The stop did not end the wait: the test plays the browser so that the run ends now, then fails.
    await Promise.resolve().then(() => playUser(opener.opened[0])).catch(() => {});
    await run.done.catch(() => {});
    runs.delete(run);
  }
  assert.equal(over, 0);
  runs.delete(run);
  assert.equal(await w.item(), undefined);
  assert.deepEqual(filesUnder(w.stateDir).filter((name) => name.endsWith('.lock')), []);
  // The port of the answer of the browser is free again: this test can listen on it.
  const probe = net.createServer();
  await new Promise((resolve, reject) => {
    probe.once('error', reject);
    probe.listen(port, '127.0.0.1', resolve);
  });
  await new Promise((resolve) => { probe.close(resolve); });
});

test('a login that cannot be remembered is said on the terminal, and the target is still up', LIMIT, async () => {
  const w = await world();
  // The store is made; while the browser plays the user, a folder takes the place of the file of the login, after the
  // store was read and before the login is written.
  assert.deepEqual(await w.vault().write('secret', 'OTHER_KEY', 'other-value-made-up-01'), { ok: true });
  const place = (await w.vault().itemPath('login', 'default/cloudflare')).path;
  const opener = player();
  const play = opener.open;
  opener.open = (address, options) => {
    fs.mkdirSync(place);
    return play(address, options);
  };
  const run = launch(w, opener);
  await ready(run);
  const err = run.proc.stderr.text;
  assert.match(err, /mcp +cloudflare +the login was not remembered: the file is not a regular file\n/);
  assert.match(err, /mcp +cloudflare +UP\n/);
  assert.ok(!fs.readFileSync(path.join(w.stateDir, 'logs', 'audit.log'), 'utf8').includes('not remembered'));
  assert.equal((await call(w)).isError, false);
  assert.equal(await stop(run), 0);
});

test('while open: a call renews first when the short token is due, a 401 renews once and sends again, a refused renewal ends the login', LIMIT, async () => {
  const w = await world();
  await loggedIn(w);
  const opener = player();
  const run = launch(w, opener);
  await ready(run);
  const [access1] = w.auth.issued();
  // The remembered token ends within renewBeforeMs: the call renews first, and the new login is written before use.
  limits.renewBeforeMs = 2 * 3600 * 1000;
  assert.equal((await call(w)).isError, false);
  const access2 = w.auth.issued()[2];
  assert.deepEqual(w.tokens(), ['authorization_code', 'refresh_token']);
  assert.equal(w.calls().at(-1).headers.authorization, `Bearer ${access2}`);
  assert.equal((await w.item()).accessToken, access2);
  assert.ok(!w.calls().some((request) => request.headers.authorization === `Bearer ${access1}`));

  // A 401 on a call: one renewal, and the call is sent once more with the new token.
  w.refused.add(access2);
  const before = w.calls().length;
  assert.equal((await call(w)).isError, false);
  const access3 = w.auth.issued()[4];
  assert.deepEqual(w.tokens(), ['authorization_code', 'refresh_token', 'refresh_token']);
  assert.deepEqual(w.calls().slice(before).map((request) => request.headers.authorization), [`Bearer ${access2}`, `Bearer ${access3}`]);

  // A refused renewal ends the login: the call gets the fixed text, and one DOWN line says so at once.
  w.refused.add(access3);
  await w.revoke(w.auth.issued()[5]);
  const refused = await call(w);
  assert.equal(refused.isError, true);
  assert.deepEqual(refused, { text: `exit code: 1\n--- stderr ---\n${REFUSED}`, isError: true });
  assert.equal(lines(run.proc.stderr.text).filter((line) => new RegExp(`mcp +cloudflare +DOWN +${ENDED}$`).test(line)).length, 1);
  assert.deepEqual(opener.opened, []);
  assert.ok(!run.proc.stderr.text.includes(PASTE));
  assert.equal(await stop(run), 0);
});

test('a renewal refused at a header ends the login: the request is not sent, and the next call is refused at once; both get the fixed text', LIMIT, async () => {
  const w = await world();
  await loggedIn(w);
  const run = launch(w, player());
  await ready(run);
  await w.revoke(w.auth.issued()[1]);
  limits.renewBeforeMs = 2 * 3600 * 1000;
  const before = w.calls().length;
  // The call that ends the login gets the fixed text too: its request was not sent.
  assert.deepEqual(await call(w), { text: `exit code: 1\n--- stderr ---\n${REFUSED}`, isError: true });
  assert.deepEqual(await call(w), { text: `REFUSED (mcp cloudflare): ${REFUSED}`, isError: true });
  assert.equal(w.calls().length, before);
  assert.equal(await stop(run), 0);
});

test('403 insufficient_scope names the scopes the server asks for, and the target stays up', LIMIT, async () => {
  const w = await world();
  const run = launch(w, player());
  await ready(run);
  w.lacking = true;
  w.mcp.options.oauth.challenge = { scope: 'dns.read dns.write' };
  assert.deepEqual(await call(w), {
    text: 'exit code: 1\n--- stderr ---\nthe login does not allow this: the server asks for dns.read dns.write; add them to "scopes" and start again',
    isError: true,
  });
  const listed = JSON.parse((await callTool('list_targets', {}, w.env)).text);
  assert.deepEqual(listed.targets.map((t) => [t.name, t.state]), [['cloudflare', 'up']]);
  assert.equal(await stop(run), 0);
});

test('a renewed token is hidden in what the agent sees', LIMIT, async () => {
  const w = await world();
  await loggedIn(w);
  const run = launch(w, player());
  await ready(run);
  limits.renewBeforeMs = 2 * 3600 * 1000;
  const answer = await call(w, { issue_key: 'SHOP-1', standIn: { echoAuth: true } });
  const [access1, , access2] = w.auth.issued();
  assert.equal(typeof access2, 'string');
  assert.equal(answer.text, 'exit code: 1\n--- stderr ---\nthe MCP server answered with an error: the credential [hidden] is refused');
  for (const token of [access1, access2]) assert.ok(!answer.text.includes(token));
  assert.equal(await stop(run), 0);
});

// The forms in which a result can show a token: as it is, as JSON writes it inside a string, that with each slash
// escaped, and that with the signs less-than, greater-than and ampersand escaped.
const formsOf = (token) => {
  const json = JSON.stringify(token).slice(1, -1);
  return [token, json, json.replaceAll('/', '\\/'), json.replaceAll('<', '\\u003c').replaceAll('>', '\\u003e').replaceAll('&', '\\u0026')];
};

test('a token renewed for a call is hidden in the result of that call, in every form, and never reaches the log', LIMIT, async () => {
  const w = await world();
  // Tokens with characters that JSON and HTML-safe JSON escape.
  w.auth.options.accessPrefix = 'at"\\/<&';
  await loggedIn(w);
  const run = launch(w, player());
  await ready(run);
  const echo = { issue_key: 'SHOP-1', standIn: { echoAuthResult: true } };
  const hiddenLines = 'exit code: 0\n--- stdout ---\nBearer [hidden]\nBearer [hidden]\nBearer [hidden]\nBearer [hidden]';
  // The token is due: the call renews before its request.
  limits.renewBeforeMs = 2 * 3600 * 1000;
  const first = await call(w, echo);
  assert.deepEqual(w.tokens(), ['authorization_code', 'refresh_token']);
  limits.renewBeforeMs = saved.renewBeforeMs;
  // The server refuses the new token: the call renews on the 401 and sends again.
  w.refused.add(w.auth.issued()[2]);
  const second = await call(w, echo);
  assert.deepEqual(w.tokens(), ['authorization_code', 'refresh_token', 'refresh_token']);
  const sent = w.calls().map((request) => request.headers.authorization);
  assert.deepEqual(sent.slice(-3), [`Bearer ${w.auth.issued()[2]}`, `Bearer ${w.auth.issued()[2]}`, `Bearer ${w.auth.issued()[4]}`]);
  assert.deepEqual([first, second], [{ text: hiddenLines, isError: false }, { text: hiddenLines, isError: false }]);
  assert.equal(await stop(run), 0);
  const access = w.auth.issued().filter((token) => token.startsWith('at'));
  assert.equal(access.length, 3);
  const places = [
    ['answers', `${first.text}\n${second.text}`],
    ['audit.log', fs.readFileSync(path.join(w.stateDir, 'logs', 'audit.log'), 'utf8')],
    ['stdout', run.proc.stdout.text],
    ['stderr', run.proc.stderr.text],
  ];
  for (const [name, text] of places) {
    for (const token of access) for (const form of formsOf(token)) assert.ok(!text.includes(form), `${name} holds ${JSON.stringify(form)}`);
  }
});

test('no part of a login is shown or written in the clear', LIMIT, async () => {
  const w = await world();
  const opener = player();
  const run = launch(w, opener);
  await ready(run);
  w.refused.add(w.auth.issued()[0]);
  assert.equal((await call(w)).isError, false);
  assert.equal(w.auth.issued().length, 4, 'a renewal on a 401');
  const sessionDir = path.join(w.stateDir, 'session');
  const sessionTexts = ['session.json', 'mcp.json', 'mcp-tools.json', 'AGENT.md'].map((name) => [name, fs.readFileSync(path.join(sessionDir, name), 'latin1')]);
  assert.equal(await stop(run), 0);
  const tokenAsks = w.auth.log.filter((entry) => entry.path === '/token');
  const code = tokenAsks[0].form.code;
  const verifier = tokenAsks[0].form.code_verifier;
  const { state } = w.auth.log.find((entry) => entry.path === '/authorize').query;
  const never = [...w.auth.issued(), code, verifier];
  const err = lines(run.proc.stderr.text);
  const address = err.filter(isAddress(w));
  assert.equal(address.length, 1);
  assert.deepEqual(opener.opened, address);
  for (const value of never) assert.ok(!address[0].includes(value));
  assert.ok(address[0].includes(state));
  const vaultDir = path.join(w.stateDir, 'vault');
  const vaultFiles = fs.readdirSync(vaultDir).map((name) => [`vault/${name}`, fs.readFileSync(path.join(vaultDir, name), 'latin1')]);
  assert.ok(vaultFiles.some(([name]) => name === 'vault/clients.json'));
  const places = [
    ['stdout', run.proc.stdout.text],
    ['stderr', err.filter((line) => !isAddress(w)(line)).join('\n')],
    ['audit.log', fs.readFileSync(path.join(w.stateDir, 'logs', 'audit.log'), 'latin1')],
    ...sessionTexts,
    ...vaultFiles,
  ];
  for (const [name, text] of places) {
    for (const value of [...never, state]) assert.ok(!text.includes(value), `${name} holds a part of the login`);
  }
});

test('two targets with the same url are two logins, and a changed url makes a new login', LIMIT, async () => {
  const w = await world({ targets: ['cloudflare', 'cloudflare2'] });
  const opener = player();
  const run = launch(w, opener);
  await ready(run);
  assert.equal(opener.opened.length, 2);
  assert.equal(await stop(run), 0);
  const one = await w.item('default/cloudflare');
  const two = await w.item('default/cloudflare2');
  assert.notEqual(one.accessToken, two.accessToken);
  assert.equal(one.url, two.url);

  // The same name with the url of another MCP server of the same authorization server.
  const moved = await startHttpStandIn({ tools: TOOLS, oauth: { authServer: w.auth.issuer, accept: () => 'ok' } });
  closers.push(moved.close);
  w.inventory({ mcp: [w.target('cloudflare', { url: moved.url }), w.target('cloudflare2')] });
  const changed = player();
  const again = launch(w, changed);
  await ready(again);
  assert.equal(changed.opened.length, 1);
  assert.equal((await w.item('default/cloudflare')).url, moved.url);
  assert.ok(!moved.requests().some((request) => request.headers.authorization === `Bearer ${one.accessToken}`));
  assert.deepEqual(await w.item('default/cloudflare2'), two);
  assert.equal(await stop(again), 0);
});

test('startMany: one login at a time, each named PROJECT/TARGET, and the opener reaches each project', LIMIT, async () => {
  const w = await world({ targets: [] });
  w.inventory({ mcp: [w.target('cloudflare')] }, 'shop');
  w.inventory({ mcp: [w.target('cloudflare')] }, 'ops');
  const opener = player();
  const run = launch(w, opener, { argv: ['start', '--project', 'shop,ops', '--all'] });
  const writes = [];
  run.proc.stderr.onWrite = (text) => writes.push(text);
  await ready(run, ['[shop] ', '[ops] ']);
  assert.equal(opener.opened.length, 2);
  const addressAt = writes.map((text, i) => (isAddress(w)(text) ? i : -1)).filter((i) => i >= 0);
  const loggedAt = writes.map((text, i) => (/logged in\n$/.test(text) ? i : -1)).filter((i) => i >= 0);
  assert.equal(addressAt.length, 2);
  assert.ok(addressAt[1] > loggedAt[0], 'the second address is written after the first login ended');
  // Each line that a login says is one write, without the prefix of its project, which its name column names: 15 wide,
  // shop/cloudflare, then no status and no duration.
  for (const name of ['shop/cloudflare', 'ops/cloudflare ']) {
    for (const said of [SAY_OPEN, SAY_WAIT, 'logged in']) {
      const whole = new RegExp(`^\\d\\d:\\d\\d:\\d\\d  mcp   ${name} {20}${said}\\n$`);
      assert.equal(writes.filter((text) => whole.test(text)).length, 1, `${name} ${said}`);
    }
  }
  assert.equal((await w.item('shop/cloudflare')).url, w.mcp.url);
  assert.equal((await w.item('ops/cloudflare')).url, w.mcp.url);
  assert.equal(await w.item('default/cloudflare'), undefined);
  assert.equal(await stop(run), 0);
});

test('doctor: a remembered login is OK, a due one is renewed and written, none is a FAIL; never a browser or a question', LIMIT, async () => {
  const w = await world();
  const opener = player();
  const doctor = async () => {
    const proc = fakeProcess({ stdin: ttyStdin() });
    const code = await main(['doctor'], w.env, { process: proc, openBrowser: opener.open });
    return { code, out: proc.stdout.text, err: proc.stderr.text };
  };
  const none = await doctor();
  assert.equal(none.code, 1);
  assert.match(none.out, new RegExp(`mcp +cloudflare +FAIL +${NOT_LOGGED_IN}\\n`));
  assert.ok(!none.err.includes(PASTE));
  assert.deepEqual(opener.opened, []);
  assert.deepEqual(w.auth.log.filter((entry) => !entry.path.startsWith('/.well-known/')), []);

  await loggedIn(w);
  const good = await doctor();
  assert.equal(good.code, 0);
  assert.match(good.out, /mcp +cloudflare +OK +1 tools listed, 1 exported\n/);
  assert.deepEqual(w.tokens(), ['authorization_code']);

  limits.renewBeforeMs = 2 * 3600 * 1000;
  const renewed = await doctor();
  assert.equal(renewed.code, 0);
  assert.deepEqual(w.tokens(), ['authorization_code', 'refresh_token']);
  assert.equal((await w.item()).accessToken, w.auth.issued()[2]);
  assert.deepEqual(fs.readdirSync(path.join(w.stateDir, 'vault')).filter((name) => name.endsWith('.lock')), []);
  assert.deepEqual(opener.opened, []);
  for (const run of [good, renewed]) assert.ok(!run.err.includes(PASTE));
});

test('a remembered login the server refuses at the connect leads to a new login in the browser, or to not logged in', LIMIT, async () => {
  const w = await world();
  await loggedIn(w);
  // The renewal is refused: the long token was taken back.
  await w.revoke(w.auth.issued()[1]);
  w.refused.add(w.auth.issued()[0]);
  const blind = player();
  const skipped = launch(w, blind, { terminal: false });
  assert.equal(await skipped.done, 1);
  runs.delete(skipped);
  assert.match(skipped.proc.stderr.text, new RegExp(`mcp +cloudflare +SKIPPED +${NOT_LOGGED_IN}\\n`));
  assert.deepEqual(blind.opened, []);

  const opener = player();
  const run = launch(w, opener);
  await ready(run);
  assert.equal(opener.opened.length, 1);
  assert.match(run.proc.stderr.text, /mcp +cloudflare +logged in\n/);
  // The texts of the refused login stay hidden after the new one: a result that names its tokens shows none.
  const [oldAccess, oldRefresh] = w.auth.issued();
  assert.deepEqual(await call(w, { issue_key: `${oldAccess} ${oldRefresh}` }), {
    text: 'exit code: 0\n--- stdout ---\ncalled get_issue with {"issue_key":"[hidden] [hidden]"}', isError: false,
  });
  assert.equal(await stop(run), 0);
  const fresh = w.auth.issued().at(-2);
  assert.equal((await w.item()).accessToken, fresh);

  // A renewal that works but whose token the server still refuses: also a new login in the browser.
  const refusing = player();
  w.accepting = () => refusing.opened.length > 0;
  const healed = launch(w, refusing);
  await ready(healed);
  assert.equal(refusing.opened.length, 1);
  assert.ok(w.tokens().includes('refresh_token'));
  assert.equal(await stop(healed), 0);
});

// The open of the kind itself, with ctx.login as start gives it, for the paths a start rarely takes.
async function openKind(w, { login = {}, signal = new AbortController().signal, onRefused } = {}) {
  const said = [];
  const target = mcp.validate(w.target('cloudflare'), 'mcp "cloudflare"');
  const terminal = {
    canAsk: true, stopped: false, exclusive: (fn) => fn(), ask: (prompt, { stop: end }) => new Promise((resolve) => { end.addEventListener('abort', () => resolve({ cancelled: true })); }), note() {}, stop() {},
  };
  const result = await mcp.open(target, {
    env: w.env,
    secrets: {},
    signal,
    say: (text) => said.push(text),
    login: {
      vault: w.vault(), terminal, label: '', project: null, browser: true, openBrowser: player().open, ...login,
    },
    onRefused,
  });
  const opened = result.ok ? { kind: 'mcp', target, ...result.extras } : null;
  if (opened !== null) closers.push(() => mcp.close(opened));
  return {
    result, said, target, opened,
  };
}

test('a line the kind says hides the texts of the login: a server that names an old token as a host gets [hidden]', LIMIT, async () => {
  const w = await world();
  await loggedIn(w);
  const [oldAccess] = w.auth.issued();
  // The server refuses every token. Once it is asked with one, the authorization server names a token address on a
  // plain http host that is the first access token, so the new login says the warning of plain http with that host.
  w.accepting = () => {
    w.auth.options.metadata = { token_endpoint: `http://${oldAccess}/token` };
    return false;
  };
  const { result, said } = await openKind(w);
  assert.equal(result.ok, false);
  const warning = said.filter((line) => line.startsWith('the browser login: plain http'));
  assert.deepEqual(warning, ['the browser login: plain http: its tokens travel without TLS, and anyone on the way to [hidden] can read them; use https when the server has it']);
  for (const line of said) assert.ok(!line.includes(oldAccess), line);
});

test('the open of the kind: a server out of reach, a refused connect, a failed list and a second refusal skip the target', LIMIT, async () => {
  const w = await world();
  // The authorization server cannot be reached: the reason goes to the terminal, the SKIPPED text is fixed. The fetch
  // of the kind refuses every request to its address as a closed port does, so no port of this machine is relied on.
  const dead = 'http://127.0.0.1:9/';
  connectors.fetch = (address, init) => {
    if (String(address).startsWith(dead)) {
      return Promise.reject(Object.assign(new TypeError('fetch failed'), { cause: Object.assign(new Error('refused'), { code: 'ECONNREFUSED' }) }));
    }
    return loopbackFetch(address, init);
  };
  w.mcp.options.oauth.authServer = dead.slice(0, -1);
  const unreached = await openKind(w);
  assert.deepEqual(unreached.result, { ok: false, error: 'the browser login failed: a server of the login could not be reached' });
  assert.deepEqual(unreached.said, ['the browser login failed: a server of the login could not be reached: the connection was refused']);
  w.mcp.options.oauth.authServer = w.auth.issuer;
  connectors.fetch = loopbackFetch;

  // A fresh login that the server refuses: no second login.
  w.accepting = () => false;
  const refused = await openKind(w);
  assert.deepEqual(refused.result, { ok: false, error: 'the MCP server could not be reached; the reason is in the start terminal' });
  assert.equal(refused.said.at(-1), 'the MCP server failed: the MCP server answered initialize with HTTP 401');
  assert.equal(refused.said.filter((text) => text === SAY_OPEN).length, 1);

  // A remembered login, then a server that fails otherwise: no new login either.
  w.accepting = () => true;
  const made = await openKind(w);
  assert.equal(made.result.ok, true);
  w.mcp.options.status = 500;
  const failing = await openKind(w);
  assert.deepEqual(failing.result, { ok: false, error: 'the MCP server could not be reached; the reason is in the start terminal' });
  assert.ok(!failing.said.includes(SAY_OPEN));
  delete w.mcp.options.status;

  // A remembered login refused, and the new one refused too.
  w.accepting = () => false;
  const twice = await openKind(w);
  assert.deepEqual(twice.result, { ok: false, error: 'the MCP server could not be reached; the reason is in the start terminal' });
  assert.equal(twice.said.filter((text) => text === SAY_OPEN).length, 1);

  // The list of tools fails after the connect of a new login: the target is skipped, and the login is not remembered.
  w.accepting = () => true;
  const elsewhere = vaultAccess({
    env: { ...w.env, [STATE_KEY]: path.join(w.base, 'other') }, terminal: { canAsk: false, exclusive: (fn) => fn(), note() {} },
  });
  connectors.http = async (options) => {
    const client = await savedConnectors.http(options);
    return { ...client, listTools: async () => { throw new Error('the MCP server refused tools/list: no'); } };
  };
  const unlisted = await openKind(w, { login: { vault: elsewhere } });
  assert.deepEqual(unlisted.result, { ok: false, error: 'the MCP server could not be reached; the reason is in the start terminal' });
  assert.equal(unlisted.said.at(-1), 'the MCP server failed: the MCP server refused tools/list: no');
  assert.deepEqual(await elsewhere.read('login', 'default/cloudflare'), { missing: true });
});

const NOT_RENEWED = 'the login could not be renewed:';

// The bytes of the stored item of the login, as the file holds them.
async function itemBytes(w) {
  const place = await w.vault().itemPath('login', 'default/cloudflare');
  return fs.readFileSync(place.path);
}

const loginPaths = (w) => w.auth.log.map((entry) => entry.path).filter((at) => at === '/register' || at === '/authorize');

test('a renewal that fails without a refusal at start skips the target with its reason: no browser, the login kept', LIMIT, async () => {
  const w = await world();
  await loggedIn(w);
  const before = await itemBytes(w);
  const asked = loginPaths(w).length;
  // The short token is due, the token address answers 503, and the MCP server refuses the old token.
  limits.renewBeforeMs = 2 * 3600 * 1000;
  w.auth.options.tokenStatus = 503;
  w.refused.add(w.auth.issued()[0]);
  const skippedLine = new RegExp(`mcp +cloudflare +SKIPPED +${NOT_RENEWED} the token address answered HTTP 503\\n`);
  for (const terminal of [false, true]) {
    const opener = player();
    const run = launch(w, opener, { terminal });
    assert.equal(await run.done, 1);
    runs.delete(run);
    const err = run.proc.stderr.text;
    assert.match(err, skippedLine, err);
    assert.ok(!err.includes(NOT_LOGGED_IN));
    assert.ok(!err.includes(SAY_OPEN));
    assert.ok(!err.includes(PASTE));
    assert.ok(!lines(err).some(isAddress(w)));
    assert.deepEqual(opener.opened, []);
    assert.deepEqual(await itemBytes(w), before);
    assert.equal(loginPaths(w).length, asked);
  }
  // The token address works again: the next start renews, the target is UP, and no browser opens.
  delete w.auth.options.tokenStatus;
  const opener = player();
  const run = launch(w, opener);
  await ready(run);
  assert.match(run.proc.stderr.text, /mcp +cloudflare +UP/);
  assert.deepEqual(opener.opened, []);
  assert.equal(w.tokens().at(-1), 'refresh_token');
  assert.equal(await stop(run), 0);
});

test('a token address out of reach at start: the reason says it could not be reached', LIMIT, async () => {
  const w = await world();
  await loggedIn(w);
  limits.renewBeforeMs = 2 * 3600 * 1000;
  w.refused.add(w.auth.issued()[0]);
  const token = `${w.auth.base}/token`;
  connectors.fetch = (address, init) => {
    if (String(address) === token) return Promise.reject(new TypeError('fetch failed'));
    return loopbackFetch(address, init);
  };
  const opener = player();
  const run = launch(w, opener, { terminal: false });
  assert.equal(await run.done, 1);
  runs.delete(run);
  assert.match(run.proc.stderr.text, new RegExp(`mcp +cloudflare +SKIPPED +${NOT_RENEWED} a server of the login could not be reached\\n`));
  assert.deepEqual(opener.opened, []);
});

test('doctor: a renewal that fails without a refusal is a FAIL with its reason, and no browser', LIMIT, async () => {
  const w = await world();
  await loggedIn(w);
  limits.renewBeforeMs = 2 * 3600 * 1000;
  w.auth.options.tokenStatus = 503;
  w.refused.add(w.auth.issued()[0]);
  const opener = player();
  const proc = fakeProcess({ stdin: ttyStdin() });
  const code = await main(['doctor'], w.env, { process: proc, openBrowser: opener.open });
  assert.equal(code, 1);
  const text = `${proc.stdout.text}${proc.stderr.text}`;
  assert.match(text, new RegExp(`mcp +cloudflare +SKIPPED +${NOT_RENEWED} the token address answered HTTP 503\\n`));
  assert.match(text, new RegExp(`mcp +cloudflare +FAIL +${NOT_RENEWED} the token address answered HTTP 503\\n`));
  assert.deepEqual(opener.opened, []);
  assert.ok(!proc.stderr.text.includes(PASTE));
});

test('a renewal that works and a 401 that stays: without a terminal, not logged in', LIMIT, async () => {
  const w = await world();
  await loggedIn(w);
  limits.renewBeforeMs = 2 * 3600 * 1000;
  w.accepting = () => false;
  const opener = player();
  const run = launch(w, opener, { terminal: false });
  assert.equal(await run.done, 1);
  runs.delete(run);
  assert.match(run.proc.stderr.text, new RegExp(`mcp +cloudflare +SKIPPED +${NOT_LOGGED_IN}\\n`));
  assert.ok(w.tokens().includes('refresh_token'));
  assert.deepEqual(opener.opened, []);
});

test('the open of the kind: a 401 after a failed renewal while the start is stopped says the stop, not the renewal', LIMIT, async () => {
  const w = await world();
  await loggedIn(w);
  limits.renewBeforeMs = 2 * 3600 * 1000;
  w.auth.options.tokenStatus = 503;
  const stopping = new AbortController();
  connectors.http = async () => {
    stopping.abort();
    throw Object.assign(new Error('the MCP server answered initialize with HTTP 401'), { status: 401 });
  };
  const { result, said } = await openKind(w, { signal: stopping.signal });
  assert.deepEqual(result, { ok: false, error: 'the start of the MCP server was stopped' });
  assert.ok(!said.includes(SAY_OPEN));
  // Not stopped: the reason of the renewal.
  connectors.http = async () => {
    throw Object.assign(new Error('the MCP server answered initialize with HTTP 401'), { status: 401 });
  };
  const again = await openKind(w);
  assert.deepEqual(again.result, { ok: false, error: `${NOT_RENEWED} the token address answered HTTP 503` });
  // Any other failure of the connect keeps its own text, also after a renewal that failed.
  connectors.http = async () => {
    throw Object.assign(new Error('the MCP server answered initialize with HTTP 500'), { status: 500 });
  };
  const other = await openKind(w);
  assert.deepEqual(other.result, { ok: false, error: 'the MCP server could not be reached; the reason is in the start terminal' });
  assert.equal(other.said.at(-1), 'the MCP server failed: the MCP server answered initialize with HTTP 500');
});

test('a lock of another live process at start: the connect runs out of time, and the target is skipped with the reason of the renewal', LIMIT, async () => {
  const w = await world();
  await loggedIn(w);
  limits.renewBeforeMs = 2 * 3600 * 1000;
  // The lock is waited for longer than the connect may take: the header of the connect is never ready.
  limits.lockWaitMs = 1500;
  limits.connectMs = 500;
  const place = await w.vault().itemPath('login', 'default/cloudflare');
  const lock = `${place.path}.lock`;
  const held = `${process.pid} ${new Date().toISOString()}\n`;
  fs.writeFileSync(lock, held);
  const before = w.mcp.requests().length;
  const opener = player();
  const run = launch(w, opener, { terminal: false });
  assert.equal(await run.done, 1);
  runs.delete(run);
  assert.match(run.proc.stderr.text, new RegExp(`mcp +cloudflare +SKIPPED +${NOT_RENEWED} the lock of the login cannot be taken\\n`), run.proc.stderr.text);
  assert.ok(!run.proc.stderr.text.includes('did not answer'));
  // The renewal still waiting in the header ends too; nothing with a login reached the MCP server.
  await new Promise((resolve) => { setTimeout(resolve, 2000); });
  assert.deepEqual(w.mcp.requests().slice(before).filter((request) => request.headers.authorization !== undefined), []);
  assert.equal(fs.readFileSync(lock, 'utf8'), held);
  assert.deepEqual(opener.opened, []);
  fs.rmSync(lock);
});

test('a renewal that failed, then a refused one: the login ended, so a new login, or not logged in without a terminal', LIMIT, async () => {
  const w = await world();
  await loggedIn(w);
  limits.renewBeforeMs = 2 * 3600 * 1000;
  w.refused.add(w.auth.issued()[0]);
  // Each start: the first renewal gets 503, the next one is refused; every other request goes as before.
  let renewals = 0;
  connectors.fetch = (address, init) => {
    if (String(init?.body ?? '').includes('grant_type=refresh_token')) {
      renewals += 1;
      const [status, error] = renewals === 1 ? [503, 'server_error'] : [400, 'invalid_grant'];
      return Promise.resolve(new Response(JSON.stringify({ error }), { status, headers: { 'content-type': 'application/json' } }));
    }
    return loopbackFetch(address, init);
  };
  const blind = player();
  const skipped = launch(w, blind, { terminal: false });
  assert.equal(await skipped.done, 1);
  runs.delete(skipped);
  assert.equal(renewals, 2);
  assert.match(skipped.proc.stderr.text, new RegExp(`mcp +cloudflare +SKIPPED +${NOT_LOGGED_IN}\\n`));
  assert.deepEqual(blind.opened, []);
  renewals = 0;
  const opener = player();
  const run = launch(w, opener);
  await ready(run);
  assert.equal(opener.opened.length, 1);
  assert.ok(!run.proc.stderr.text.includes(NOT_RENEWED));
  assert.equal(await stop(run), 0);
});

// A browser login refused while the target is open, in the kind itself (plan 3): the reason is LOGIN_ENDED, onRefused
// is told once, the call that meets the refusal and every later one get the fixed text, and nothing more is sent to the
// MCP server or to the token address. A renewal that fails without a refusal, and a stop, refuse nothing.
const perform = (opened, args = { issue_key: 'SHOP-1' }) => mcp.perform(opened.target, {}, {
  timeoutMs: 10000, maxBytes: 100000, signal: new AbortController().signal, input: { tool: 'get_issue', arguments: args }, opened,
});
const failedWith = (stderr) => ({ exitCode: 1, stdout: '', stderr });
const UNANSWERED_401 = 'the MCP server answered HTTP 401';

// What reaches the two stand-ins from now on: a function that gives the requests made since.
function sentSince(w) {
  const mcpBefore = w.mcp.requests().length;
  const authBefore = w.auth.log.length;
  return () => [...w.mcp.requests().slice(mcpBefore), ...w.auth.log.slice(authBefore)];
}

test('a refused renewal while open refuses the browser login: onRefused once with the end of the login, the fixed text, nothing sent after', LIMIT, async () => {
  const w = await world();
  await loggedIn(w);
  const reasons = [];
  const { result, opened } = await openKind(w, { onRefused: (reason) => reasons.push(reason) });
  assert.equal(result.ok, true);
  assert.equal(mcp.refusedReason(opened), null);
  assert.equal((await perform(opened)).exitCode, 0);
  // The server refuses the short token and the authorization server the long one: the renewal on the 401 is refused.
  const [access, refresh] = w.auth.issued();
  w.refused.add(access);
  await w.revoke(refresh);
  assert.deepEqual(await perform(opened), failedWith(REFUSED));
  assert.equal(opened.live.login.ended, ENDED);
  assert.equal(mcp.refusedReason(opened), ENDED);
  assert.deepEqual(reasons, [ENDED]);
  const sent = sentSince(w);
  limits.pingEveryMs = 0;
  limits.renewBeforeMs = 2 * 3600 * 1000;
  assert.deepEqual(await perform(opened), failedWith(REFUSED));
  assert.equal(await mcp.probe(opened.target, { opened }), 'down');
  assert.equal(mcp.downMessage(opened.target, 'down', opened), ENDED);
  assert.deepEqual(sent(), []);
  assert.deepEqual(reasons, [ENDED]);
  for (const token of w.auth.issued()) assert.ok(!JSON.stringify(reasons).includes(token));
});

test('a 401 on the call sent again after a good renewal refuses the browser login, which has not ended', LIMIT, async () => {
  const w = await world();
  await loggedIn(w);
  const reasons = [];
  const { opened } = await openKind(w, { onRefused: (reason) => reasons.push(reason) });
  w.accepting = () => false;
  const before = w.tokens().length;
  assert.deepEqual(await perform(opened), failedWith(REFUSED));
  assert.deepEqual(w.tokens().slice(before), ['refresh_token']);
  assert.equal(opened.live.login.ended, null);
  assert.equal(opened.live.refused, ENDED);
  assert.deepEqual(reasons, [ENDED]);
  // The login could still renew, but nothing is sent: no call, no ping, no renewal.
  const sent = sentSince(w);
  limits.pingEveryMs = 0;
  limits.renewBeforeMs = 2 * 3600 * 1000;
  assert.deepEqual(await perform(opened), failedWith(REFUSED));
  assert.equal(await mcp.probe(opened.target, { opened }), 'down');
  assert.deepEqual(sent(), []);
});

test('requests on their way when the browser login is refused: no header after a late renewal, and no renewal on a late 401', LIMIT, async () => {
  const w = await world();
  await loggedIn(w);
  const { opened } = await openKind(w);
  // A renewal at the header that answers late: the target is refused meanwhile, so the call is not sent.
  limits.renewBeforeMs = 2 * 3600 * 1000;
  w.auth.options.delayMs = 400;
  const calls = w.calls().length;
  const renewing = perform(opened);
  await waitFor(() => w.tokens().length === 2, 5000, 'the renewal to arrive');
  opened.live.refused = ENDED;
  assert.deepEqual(await renewing, failedWith(REFUSED));
  assert.equal(w.calls().length, calls);
  delete w.auth.options.delayMs;

  // A call whose 401 comes after the refusal: the login is not renewed.
  opened.live.refused = null;
  limits.renewBeforeMs = saved.renewBeforeMs;
  w.refused.add(w.auth.issued().at(-2));
  const tokens = w.tokens().length;
  const late = perform(opened, { issue_key: 'SHOP-1', standIn: { delayMs: 300 } });
  await waitFor(() => w.calls().length === calls + 1, 5000, 'the call to arrive');
  opened.live.refused = ENDED;
  assert.deepEqual(await late, failedWith(REFUSED));
  assert.equal(w.tokens().length, tokens);
});

test('a renewal that fails without a refusal refuses nothing: the 401 keeps its answer, and a later call renews and works', LIMIT, async () => {
  const w = await world();
  await loggedIn(w);
  const reasons = [];
  const { opened } = await openKind(w, { onRefused: (reason) => reasons.push(reason) });
  w.auth.options.tokenStatus = 503;
  w.refused.add(w.auth.issued()[0]);
  assert.deepEqual(await perform(opened), failedWith(UNANSWERED_401));
  assert.equal(opened.live.login.renewalError, 'the token address answered HTTP 503');
  // A ping answered 401 is down, not refused.
  limits.pingEveryMs = 0;
  assert.equal(await mcp.probe(opened.target, { opened }), 'down');
  assert.equal(mcp.downMessage(opened.target, 'down', opened), 'the MCP server did not answer a ping');
  assert.equal(opened.live.refused, null);
  assert.deepEqual(reasons, []);
  // The token address works again: the next call renews and works, and the ping is up.
  delete w.auth.options.tokenStatus;
  assert.equal((await perform(opened)).exitCode, 0);
  assert.equal(await mcp.probe(opened.target, { opened }), 'up');
  assert.equal(opened.live.refused, null);
  assert.deepEqual(reasons, []);
});

test('a stop refuses nothing: a 401 after the stop, and a 401 whose renewal the stop ended', LIMIT, async () => {
  const w = await world();
  await loggedIn(w);
  const reasons = [];
  w.refused.add(w.auth.issued()[0]);
  // A stop before the call: the renewal on its 401 is not even tried.
  const stopped = new AbortController();
  const first = await openKind(w, { signal: stopped.signal, onRefused: (reason) => reasons.push(reason) });
  w.refused.clear();
  assert.equal(first.result.ok, true);
  w.refused.add(w.auth.issued().at(-2));
  stopped.abort();
  const tokens = w.tokens().length;
  assert.deepEqual(await perform(first.opened), failedWith(UNANSWERED_401));
  assert.equal(w.tokens().length, tokens);
  assert.equal(first.opened.live.login.renewalError, null);
  assert.equal(first.opened.live.refused, null);
  // A stop while the renewal waits for the token address.
  const stopping = new AbortController();
  const second = await openKind(w, { signal: stopping.signal, onRefused: (reason) => reasons.push(reason) });
  assert.equal(second.result.ok, true);
  w.refused.add(w.auth.issued().at(-2));
  w.auth.options.delayMs = 2000;
  const pending = perform(second.opened);
  await waitFor(() => w.tokens().length === tokens + 1, 5000, 'the renewal to arrive');
  stopping.abort();
  assert.deepEqual(await pending, failedWith(UNANSWERED_401));
  assert.equal(second.opened.live.refused, null);
  assert.deepEqual(reasons, []);
});

test('a ping answered 401 after a good renewal refuses the browser login, and probe gives down', LIMIT, async () => {
  const w = await world();
  await loggedIn(w);
  const reasons = [];
  const { opened } = await openKind(w, { onRefused: (reason) => reasons.push(reason) });
  limits.pingEveryMs = 0;
  assert.equal(await mcp.probe(opened.target, { opened }), 'up');
  w.accepting = () => false;
  assert.equal(await mcp.probe(opened.target, { opened }), 'down');
  assert.equal(opened.live.refused, ENDED);
  assert.deepEqual(reasons, [ENDED]);
  const sent = sentSince(w);
  assert.equal(await mcp.probe(opened.target, { opened }), 'down');
  assert.deepEqual(sent(), []);
});

test('the end of a first login that the open replaced refuses nothing: the target keeps the new login', LIMIT, async () => {
  const w = await world();
  await loggedIn(w);
  await w.revoke(w.auth.issued()[1]);
  w.refused.add(w.auth.issued()[0]);
  const reasons = [];
  const { result, said, opened } = await openKind(w, { onRefused: (reason) => reasons.push(reason) });
  assert.equal(result.ok, true);
  assert.equal(said.filter((text) => text === SAY_OPEN).length, 1);
  assert.equal(opened.live.refused, null);
  assert.equal((await perform(opened)).exitCode, 0);
  assert.deepEqual(reasons, []);
});

test('a refused browser login is not renewed at close: a renewed token that is due sends nothing, not even the DELETE', LIMIT, async () => {
  const w = await world();
  // A legacy server keeps a session, so the close has a DELETE to make, whose header would renew a due login.
  const legacy = await startHttpStandIn({ era: 'legacy', tools: TOOLS, oauth: { ...w.mcp.options.oauth } });
  closers.push(legacy.close);
  w.mcp = legacy;
  w.inventory({ mcp: [w.target('cloudflare')] });
  await loggedIn(w);
  const { opened } = await openKind(w);
  // The renewal on the 401 gives a token of 2 seconds; the server refuses it too, so the target is refused.
  w.auth.options.expiresIn = 2;
  w.accepting = () => false;
  const before = w.tokens().length;
  assert.deepEqual(await perform(opened), failedWith(REFUSED));
  const renewedAt = Date.now();
  assert.deepEqual(w.tokens().slice(before), ['refresh_token']);
  assert.equal(opened.live.login.ended, null);
  assert.equal(opened.live.refused, ENDED);
  // The renewed token is due once less than half of its life is left: about 1 second after it was given.
  await waitFor(() => Date.now() - renewedAt > 1300, 5000, 'the renewed token to be due');
  const sent = sentSince(w);
  await mcp.close(opened);
  assert.deepEqual(sent(), []);
});

// A browser login refused while start runs, in the core (plan 3): one DOWN line with the end of the login, the record
// in session.json down with that reason, every later call refused at once, and nothing renewed, asked, opened or read.
// jira, a second target of the same server, answers a ping at each health round once pingEveryMs is 0.
async function refusedWhileOpen() {
  const w = await world({ targets: ['cloudflare', 'jira'] });
  await loggedIn(w);
  const real = w.vault();
  const used = [];
  const vault = Object.fromEntries(Object.entries(real).map(([key, value]) => [key, typeof value !== 'function' ? value : (...args) => {
    used.push(key);
    return value(...args);
  }]));
  const opener = player();
  const run = launch(w, opener, { more: { vault } });
  await ready(run);
  const cloudflare = await w.item('default/cloudflare');
  const jira = await w.item('default/jira');
  const session = JSON.parse(fs.readFileSync(path.join(w.stateDir, 'session', 'session.json'), 'utf8'));
  // The MCP server refuses the short token, and the authorization server the long one: the renewal on the 401 is refused.
  w.refused.add(cloudflare.accessToken);
  await w.revoke(cloudflare.refreshToken);
  assert.deepEqual(await call(w), { text: `exit code: 1\n--- stderr ---\n${REFUSED}`, isError: true });
  return {
    w, run, opener, used, session, cloudflare, jira,
  };
}

const ofToken = (token) => (request) => request.headers.authorization === `Bearer ${token}`;
const auditEntries = (w) => fs.readFileSync(path.join(w.stateDir, 'logs', 'audit.log'), 'utf8').trim().split('\n').map((line) => JSON.parse(line));

test('start: a browser login refused while open gives one DOWN line with the end of the login, a down record, and later calls refused at once', LIMIT, async () => {
  const {
    w, run, session, cloudflare,
  } = await refusedWhileOpen();
  const downLine = new RegExp(`mcp +cloudflare +DOWN +${ENDED}$`);
  assert.equal(lines(run.proc.stderr.text).filter((line) => downLine.test(line)).length, 1);
  const now = JSON.parse(fs.readFileSync(path.join(w.stateDir, 'session', 'session.json'), 'utf8'));
  const expected = structuredClone(session);
  expected.targets[0].state = 'down';
  expected.targets[0].reason = ENDED;
  assert.deepEqual(now, expected);
  const sent = w.mcp.requests().filter(ofToken(cloudflare.accessToken)).length;
  const answers = [];
  for (let i = 0; i < 2; i += 1) answers.push(await call(w));
  assert.deepEqual(answers, [0, 1].map(() => ({ text: `REFUSED (mcp cloudflare): ${REFUSED}`, isError: true })));
  assert.equal(w.mcp.requests().filter(ofToken(cloudflare.accessToken)).length, sent);
  const refusedCalls = auditEntries(w).filter((entry) => entry.event === 'call' && entry.short === 'target down');
  assert.deepEqual(refusedCalls.map((entry) => entry.reason), [ENDED, ENDED]);
  assert.equal(auditEntries(w).filter((entry) => entry.event === 'target_down' && entry.target === 'cloudflare').length, 1);
  assert.equal(await stop(run), 0);
  // No line, record or answer holds a token of the login.
  const texts = [run.proc.stderr.text, run.proc.stdout.text, JSON.stringify(now), JSON.stringify(answers),
    fs.readFileSync(path.join(w.stateDir, 'logs', 'audit.log'), 'utf8')];
  for (const token of w.auth.issued()) for (const text of texts) assert.ok(!text.includes(token));
});

test('start: after a browser login is refused nothing is renewed, asked, opened or read, through three health rounds', LIMIT, async () => {
  const {
    w, run, opener, used, cloudflare, jira,
  } = await refusedWhileOpen();
  const tokens = w.tokens().length;
  const readsBefore = used.length;
  const fromCloudflare = () => w.mcp.requests().filter(ofToken(cloudflare.accessToken)).length;
  const sent = fromCloudflare();
  limits.pingEveryMs = 0;
  const jiraPings = () => w.mcp.requests().filter((request) => ofToken(jira.accessToken)(request) && request.message?.method === 'ping').length;
  const from = jiraPings();
  await waitFor(() => jiraPings() >= from + 3, 20000, 'three more health rounds');
  assert.equal(fromCloudflare(), sent, 'nothing more reached the MCP server for cloudflare');
  assert.deepEqual(w.tokens().slice(tokens), [], 'the token address saw no new request');
  assert.equal(used.length, readsBefore, 'the store was not read or written');
  assert.deepEqual(opener.opened, []);
  assert.ok(!run.proc.stderr.text.includes(PASTE));
  assert.equal(lines(run.proc.stderr.text).filter((line) => / DOWN | UP$/.test(line) && line.includes('cloudflare')).length, 2, 'its UP, then its one DOWN');
  assert.equal(await stop(run), 0);
  assert.deepEqual(w.tokens().slice(tokens), []);
});

// A client secret with signs that JSON and a form write in another way.
const OWN_SECRET = 'SHOP-"CLIENT"/S3CRET&0123';
const SECRET_FORMS = [...new Set([...formsOf(OWN_SECRET), new URLSearchParams({ s: OWN_SECRET }).toString().slice(2)])];

// The world with an app of the owner at the authorization server, which registers nobody, and cloudflare using it.
async function ownWorld(more = {}) {
  const w = await world();
  Object.assign(w.auth.options, {
    metadata: { registration_endpoint: undefined },
    ownClients: { 'shop-app': { secret: OWN_SECRET, redirect: 'http://127.0.0.1/callback' } },
  });
  w.inventory({
    mcp: [w.target('cloudflare', {
      clientId: 'shop-app', issuer: w.auth.issuer, clientSecretEnv: 'SHOP_CLIENT_SECRET', ...more,
    })],
  });
  w.env.SHOP_CLIENT_SECRET = OWN_SECRET;
  return w;
}

test('an own app: its secret goes to the token address only, and is shown and written nowhere', LIMIT, async () => {
  const w = await ownWorld();
  const opener = player();
  const run = launch(w, opener);
  await ready(run);
  w.refused.add(w.auth.issued()[0]);
  assert.equal((await call(w)).isError, false);
  assert.deepEqual(w.tokens(), ['authorization_code', 'refresh_token']);
  const read = (dir) => fs.readdirSync(dir, { recursive: true, withFileTypes: true }).filter((entry) => entry.isFile())
    .map((entry) => [entry.name, fs.readFileSync(path.join(entry.parentPath, entry.name), 'latin1')]);
  const open = read(w.stateDir);
  for (const name of ['session.json', 'mcp-tools.json', 'audit.log']) assert.ok(open.some(([file]) => file === name), name);
  assert.equal(await stop(run), 0);
  const closed = read(w.stateDir);
  assert.equal(closed.some(([name]) => name === 'clients.json'), false);
  const places = [
    ...open,
    ...closed,
    ['stdout', run.proc.stdout.text],
    ['stderr', run.proc.stderr.text],
    ['the stored login', JSON.stringify(await w.item())],
    ['the opener', JSON.stringify([opener.opened, opener.options])],
    ['the MCP server', JSON.stringify(w.mcp.requests())],
    ['the authorization server', JSON.stringify(w.auth.log.filter((entry) => entry.path !== '/token'))],
  ];
  for (const [name, text] of places) for (const form of SECRET_FORMS) assert.ok(!text.includes(form), `${name} holds the client secret`);
  for (const entry of w.auth.log.filter((asked) => asked.path === '/token')) assert.equal(entry.form.client_secret, OWN_SECRET);
});

test('an own app: an answer that names its secret shows it hidden', LIMIT, async () => {
  const w = await ownWorld();
  const run = launch(w, player());
  await ready(run);
  // The MCP server never gets the secret: the call itself brings it, so it is in the request that the audit log keeps.
  const { text } = await call(w, { issue_key: OWN_SECRET });
  assert.equal(text, 'exit code: 0\n--- stdout ---\ncalled get_issue with {"issue_key":"[hidden]"}');
  assert.equal(await stop(run), 0);
});

test('an own app: its secret is trimmed and checked as a token is', LIMIT, async () => {
  // The spaces at its ends are not sent, and the form without them is hidden too.
  const w = await ownWorld();
  w.env.SHOP_CLIENT_SECRET = `  ${OWN_SECRET} `;
  const run = launch(w, player());
  await ready(run);
  assert.equal(w.auth.log.findLast((entry) => entry.path === '/token').form.client_secret, OWN_SECRET);
  const { text } = await call(w, { issue_key: OWN_SECRET });
  assert.equal(text, 'exit code: 0\n--- stdout ---\ncalled get_issue with {"issue_key":"[hidden]"}');
  assert.equal(await stop(run), 0);
  // What a token may not hold skips the target before any request: a line end, a tab, a letter that is not ASCII.
  // A value of spaces only would be sent empty: it is refused as one that is not set.
  const spaces = await ownWorld();
  spaces.env.SHOP_CLIENT_SECRET = '   ';
  const empty = launch(spaces, player(), { terminal: false });
  assert.equal(await empty.done, 1);
  runs.delete(empty);
  assert.match(empty.proc.stderr.text, /mcp +cloudflare +SKIPPED +SHOP_CLIENT_SECRET holds only spaces\n/);
  assert.deepEqual([spaces.auth.log, spaces.mcp.requests()], [[], []]);
  for (const bad of [`${OWN_SECRET}\n`, 'SHOP-CLIENT\tS3CRET', 'SHOP-CLIENT-S3CRÉT']) {
    const other = await ownWorld();
    other.env.SHOP_CLIENT_SECRET = bad;
    const skipped = launch(other, player(), { terminal: false });
    assert.equal(await skipped.done, 1);
    runs.delete(skipped);
    assert.match(skipped.proc.stderr.text, /mcp +cloudflare +SKIPPED +SHOP_CLIENT_SECRET holds a character that is not allowed\n/);
    assert.deepEqual([other.auth.log, other.mcp.requests()], [[], []]);
  }
});

test('an own app: without the variable and without a terminal the target is skipped; doctor says the same', LIMIT, async () => {
  const w = await ownWorld();
  delete w.env.SHOP_CLIENT_SECRET;
  const run = launch(w, player(), { terminal: false });
  assert.equal(await run.done, 1);
  runs.delete(run);
  assert.match(run.proc.stderr.text, /mcp +cloudflare +SKIPPED +SHOP_CLIENT_SECRET is not set\n/);
  assert.deepEqual(w.auth.log, []);
  const proc = fakeProcess({ stdin: ttyStdin() });
  assert.equal(await main(['doctor'], w.env, { process: proc }), 1);
  assert.match(proc.stdout.text, /mcp +cloudflare +FAIL +SHOP_CLIENT_SECRET is not set\n/);
});

test('an own app: doctor renews a due login with the secret, and refuses another issuer', LIMIT, async () => {
  const w = await ownWorld();
  await loggedIn(w);
  limits.renewBeforeMs = 2 * 3600 * 1000;
  const doctor = async () => {
    const proc = fakeProcess({ stdin: ttyStdin() });
    const code = await main(['doctor'], w.env, { process: proc });
    return { code, text: proc.stdout.text };
  };
  assert.equal((await doctor()).code, 0);
  assert.deepEqual(w.tokens(), ['authorization_code', 'refresh_token']);
  assert.equal(w.auth.log.findLast((entry) => entry.path === '/token').form.client_secret, OWN_SECRET);
  w.inventory({
    mcp: [w.target('cloudflare', { clientId: 'shop-app', issuer: 'https://auth.example.com', clientSecretEnv: 'SHOP_CLIENT_SECRET' })],
  });
  const other = await doctor();
  assert.equal(other.code, 1);
  assert.ok(other.text.includes('the browser login failed: the server uses another authorization server than "issuer" names'), other.text);
  assert.equal(w.tokens().length, 2, 'nothing is sent to the token address');
});

test('an own app: a secret refused while start runs is sent once, then the target is DOWN with that reason', LIMIT, async () => {
  const w = await ownWorld();
  const run = launch(w, player());
  await ready(run);
  w.auth.options.ownClients['shop-app'].secret = 'changed at the authorization server';
  w.refused.add(w.auth.issued()[0]);
  assert.equal((await call(w)).text, `exit code: 1\n--- stderr ---\n${REFUSED}`);
  await waitFor(() => /mcp +cloudflare +DOWN +the authorization server refused the client id or its secret\n/.test(run.proc.stderr.text), 20000, 'the DOWN line');
  assert.equal((await call(w)).text, `REFUSED (mcp cloudflare): ${REFUSED}`);
  assert.deepEqual(w.tokens(), ['authorization_code', 'refresh_token']);
  assert.equal(await stop(run), 0);
  assert.equal(w.tokens().length, 2);
});
