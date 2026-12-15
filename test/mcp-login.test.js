import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { MODERN_META, MODERN_VERSION } from '../src/kinds/engines/mcp-client.js';
import { STOPPED } from '../src/kinds/mcp/browser-login.js';
import {
  LOGIN_ENDED, LOGIN_LIMITS, NOT_LOGGED_IN, loginName, openLogin, withLoginLock,
} from '../src/kinds/mcp/login.js';
import { LOCKED, vaultAccess } from '../src/vault-access.js';
import { jsonBodyForms } from '../src/kinds/shared.js';
import {
  loopbackFetch, playUser, startAuthStandIn, startHttpStandIn,
} from './fixtures/mcp-server.js';
import { tempDir } from './temp.js';

// The login object of a browser login against the stand-ins of an MCP server and of its authorization server, both on
// 127.0.0.1. Every request goes through loopbackFetch, which throws for any other host; the browser is played by an
// opener of the test (playUser): no test starts open or xdg-open. The store is a fake vault in memory whose items two
// fake vaults may share (two processes), with its lock files in a temporary folder, or vaultAccess with the keychain
// stand-ins.

const STATE_KEY = ['KSPROXY', 'STATE', 'DIR'].join('_');
const SECURITY_KEY = ['KSPROXY', 'SECURITY'].join('_');
const SECRET_TOOL_KEY = ['KSPROXY', 'SECRET', 'TOOL'].join('_');
const fakeSecurity = fileURLToPath(new URL('./fixtures/fake-security.js', import.meta.url));
const fakeSecretTool = fileURLToPath(new URL('./fixtures/fake-secret-tool.js', import.meta.url));
const BUS = 'unix:path=/run/user/1000/bus';
const NAME = 'shop/cloudflare';
const KEY = `login ${NAME}`;
const T10 = 'the store is locked: no terminal to ask for the passphrase';
const PLAIN = 'the browser login: plain http: its tokens travel without TLS, and anyone on the way to 127.0.0.1 can read them; use https when the server has it';
const SAY_OPEN = 'open this address in a browser to log in:';
const DAMAGED = `the remembered login of ${NAME} cannot be read; the next login replaces it`;
// A pid that no process can have: above the highest pid of Linux and macOS.
const NO_PID = 2147483646;
// Every test that waits for a login, a renewal or a lock fails after 20 seconds instead of hanging the run.
const LIMIT = { timeout: 20000 };
// The limits of the tests: a short wait for a lock, so that a test of a held lock ends soon.
const LIMITS = {
  renewBeforeMs: 60000, lockWaitMs: 5000, lockStaleMs: 120000, loginWaitMs: 10000,
};

const closers = [];
// Every HTTP server that listens in this file, the listeners of the logins included, closed at the end.
const servers = [];
const realListen = http.Server.prototype.listen;
http.Server.prototype.listen = function track(...args) {
  servers.push(this);
  return realListen.apply(this, args);
};
// The stand-ins are closed first, as the tests asked; a server still listening after that is a listener that a login
// left open: the run fails, then the server is closed by force. A test that passes leaves nothing open.
after(async () => {
  for (const close of closers) await close();
  const open = servers.filter((server) => server.listening).map((server) => server.address().port);
  for (const server of servers) {
    server.closeAllConnections();
    server.close(() => {});
  }
  assert.deepEqual(open, [], 'a server of a login was left listening');
});

const inMs = (ms) => new Date(Date.now() + ms).toISOString();

// The fake terminal: every note and question in one list, in order. ask waits until its stop fires (no answer is ever
// typed here: the opener answers through the callback).
function fakeTerminal({ canAsk = true } = {}) {
  const t = {
    canAsk,
    events: [],
    askCount: 0,
    async exclusive(fn) { return fn(); },
    ask(prompt, { stop } = {}) {
      t.events.push(`ask ${prompt}`);
      t.askCount += 1;
      return new Promise((resolve) => {
        if (stop?.aborted) resolve({ cancelled: true });
        stop?.addEventListener('abort', () => resolve({ cancelled: true }), { once: true });
      });
    },
    note(text) { t.events.push(`note ${text}`); },
  };
  return t;
}

// An opener that plays the user with playUser.
function player() {
  const p = { opened: [] };
  p.open = (address) => {
    p.opened.push(address);
    return playUser(address);
  };
  return p;
}

// A fake vault in memory: shared.items holds the items (one map for two vaults is two processes with one store), and
// itemPath points into shared.dir. Each read and write is put in events. more: read (what read gives instead), throws
// (read throws), writeError, pathError, beforeWrite (awaited inside write, before the item changes).
function fakeVault(shared, events, more = {}) {
  const v = {
    writes: [],
    reads: 0,
    exists: () => true,
    async read(type, name) {
      v.reads += 1;
      events.push({ read: `${type} ${name}` });
      if (more.throws) throw new Error('a mistake of the vault');
      if (more.read !== undefined) return more.read;
      const value = shared.items.get(`${type} ${name}`);
      return value === undefined ? { missing: true } : { value: structuredClone(value), written: '2026-12-05T10:00:00.000Z' };
    },
    async write(type, name, value) {
      const text = JSON.stringify(value);
      events.push({ write: `${type} ${name}`, text });
      v.writes.push({ type, name, value });
      if (more.beforeWrite !== undefined) await more.beforeWrite();
      if (more.writeError !== undefined) return { error: more.writeError };
      shared.items.set(`${type} ${name}`, structuredClone(value));
      return { ok: true };
    },
    async itemPath(type, name) {
      events.push({ itemPath: `${type} ${name}` });
      if (more.pathError !== undefined) return { error: more.pathError };
      return { path: path.join(shared.dir, `${type}-${name.replace('/', '-')}.json`) };
    },
  };
  return v;
}

// A fetch that puts each request in events (its address, headers and body as one text), then asks loopbackFetch.
const recorder = (events) => async (url, init = {}) => {
  events.push({ request: String(url), text: `${String(url)} ${JSON.stringify(init.headers ?? {})} ${init.body ?? ''}` });
  return loopbackFetch(url, init);
};

// The stand-ins of one test: an authorization server, an MCP server that takes the tokens it issued and those in
// extra, one events list, one shared store and a state folder.
async function world({ auth: authOptions = {}, mcp: mcpOptions = {} } = {}) {
  const auth = await startAuthStandIn(authOptions);
  closers.push(auth.close);
  const extra = new Set();
  const accept = (token) => (auth.issued().includes(token) || extra.has(token) ? 'ok' : 'refused');
  const mcp = await startHttpStandIn({ ...mcpOptions, oauth: { authServer: auth.issuer, accept, ...mcpOptions.oauth } });
  closers.push(mcp.close);
  const events = [];
  const shared = { items: new Map(), dir: tempDir('ksp-login-') };
  const w = {
    auth,
    mcp,
    extra,
    events,
    shared,
    env: { [STATE_KEY]: tempDir('ksp-login-') },
    fetch: recorder(events),
    target: (more = {}) => ({
      name: 'cloudflare', url: mcp.url, login: 'oauth', scopes: null, callbackPort: null, ...more,
    }),
    vault: (more) => fakeVault(shared, events, more),
    // A remembered item with made-up tokens, put in the shared store.
    remember(more = {}) {
      const value = {
        version: 1,
        url: mcp.url,
        issuer: auth.issuer,
        clientId: 'client-made-up',
        scopes: [],
        accessToken: 'ACCESS1',
        refreshToken: 'REFRESH1',
        expiresAt: inMs(600000),
        revocationAddress: `${auth.base}/revoke`,
        ...more,
      };
      shared.items.set(KEY, value);
      return value;
    },
    tokenRequests: () => auth.log.filter((entry) => entry.path === '/token'),
  };
  w.open = async (more = {}) => {
    const terminal = more.terminal ?? fakeTerminal();
    const opener = more.opener ?? player();
    const said = [];
    const vault = more.vault ?? w.vault();
    const got = await openLogin(more.target ?? w.target(), {
      env: w.env,
      vault,
      terminal,
      label: '',
      project: 'shop',
      browser: more.browser ?? true,
      openBrowser: opener.open,
      showAddress: more.showAddress,
      fetchImpl: w.fetch,
      signal: more.signal,
      say: (text) => said.push(text),
      now: more.now,
      limits: Object.hasOwn(more, 'limits') ? more.limits : LIMITS,
      localHosts: more.localHosts,
      ignoreRemembered: more.ignoreRemembered,
      clientSecret: more.clientSecret,
    });
    return {
      got, terminal, opener, said, vault,
    };
  };
  // A first login in the browser, remembered: its login and the vault of that process.
  w.first = async (more = {}) => {
    const opened = await w.open(more);
    assert.equal(opened.got.error, undefined);
    await opened.got.login.remember();
    return opened;
  };
  // One request of the MCP server with this header, through the recorder: its status.
  w.useMcp = async (authorization) => {
    const answer = await w.fetch(mcp.url, {
      method: 'POST',
      headers: {
        'content-type': 'application/json', accept: 'application/json, text/event-stream', 'mcp-protocol-version': MODERN_VERSION, 'mcp-method': 'server/discover', authorization,
      },
      body: JSON.stringify({
        jsonrpc: '2.0', id: 7, method: 'server/discover', params: { _meta: MODERN_META },
      }),
    });
    await answer.arrayBuffer();
    return answer.status;
  };
  return w;
}

const tokenOf = (header) => header.authorization.slice('Bearer '.length);
// Every text the stand-ins logged, as one text: the requests of the MCP server and of the authorization server.
const logsOf = (w) => JSON.stringify([w.mcp.requests(), w.auth.log]);
const lockFiles = (w) => fs.readdirSync(w.shared.dir).filter((name) => name.endsWith('.lock'));

test('the fixed texts, the limits and the name of a login', () => {
  assert.equal(LOGIN_ENDED, 'the login ended: log in again');
  assert.equal(NOT_LOGGED_IN, 'not logged in: run ksproxy start in a terminal once, or ksproxy reconnect for this target while start runs');
  assert.deepEqual(LOGIN_LIMITS, {
    renewBeforeMs: 60000, lockWaitMs: 30000, lockStaleMs: 120000, loginWaitMs: 300000,
  });
  assert.equal(loginName('shop', 'cloudflare'), 'shop/cloudflare');
  assert.equal(loginName(null, 'cloudflare'), 'default/cloudflare');
  assert.equal(loginName(undefined, 'cloudflare'), 'default/cloudflare');
});

test('first start: the browser login runs, and nothing is written until remember', LIMIT, async () => {
  const w = await world();
  const { got, opener, vault } = await w.open();
  assert.equal(opener.opened.length, 1);
  const { login } = got;
  assert.equal(login.fresh, true);
  assert.equal(login.ended, null);
  const header = await login.header();
  const [access, refresh] = w.auth.issued();
  assert.deepEqual(header, { authorization: `Bearer ${access}` });
  assert.equal(await w.useMcp(header.authorization), 200);
  assert.equal(vault.writes.length, 0, 'nothing is written before remember');
  await login.remember();
  assert.equal(vault.writes.length, 1);
  const [{ type, name, value }] = vault.writes;
  assert.equal(type, 'login');
  assert.equal(name, NAME);
  assert.deepEqual(Object.keys(value).sort(), ['accessToken', 'clientId', 'expiresAt', 'issuer', 'refreshToken', 'revocationAddress', 'scopes', 'url', 'version']);
  assert.equal(value.version, 1);
  assert.equal(value.url, w.mcp.url);
  assert.equal(value.issuer, w.auth.issuer);
  assert.match(value.clientId, /^client-/);
  assert.deepEqual(value.scopes, []);
  assert.equal(value.accessToken, access);
  assert.equal(value.refreshToken, refresh);
  assert.ok(Date.parse(value.expiresAt) > Date.now() + 3000000);
  assert.equal(value.revocationAddress, `${w.auth.base}/revoke`);
  await login.remember();
  assert.equal(vault.writes.length, 1, 'a second remember writes nothing');
  assert.deepEqual(lockFiles(w), []);
});

test('plain http is said once for each host', LIMIT, async () => {
  const w = await world();
  const { got, said } = await w.open({ localHosts: [] });
  assert.equal(said.filter((line) => line === PLAIN).length, 1);
  assert.equal(said[0], PLAIN, 'before any other line of the login');
  assert.ok(said.includes(SAY_OPEN));
  assert.equal(await w.useMcp((await got.login.header()).authorization), 200);
  const plainNot = await w.open();
  assert.equal(plainNot.said.includes(PLAIN), false);
  assert.equal(plainNot.said[0], SAY_OPEN);
});

test('no remembered login and no browser, or a terminal that cannot ask: not logged in, nothing opened or asked', LIMIT, async () => {
  const w = await world();
  const noBrowser = await w.open({ browser: false });
  assert.deepEqual(noBrowser.got, { error: NOT_LOGGED_IN });
  assert.equal(noBrowser.opener.opened.length, 0);
  assert.equal(noBrowser.terminal.askCount, 0);
  const noTerminal = await w.open({ terminal: fakeTerminal({ canAsk: false }) });
  assert.deepEqual(noTerminal.got, { error: NOT_LOGGED_IN });
  assert.equal(noTerminal.opener.opened.length, 0);
  assert.equal(noTerminal.terminal.askCount, 0);
  assert.deepEqual(w.tokenRequests(), []);
});

test('a reconnect gives showAddress: the browser login runs also with a terminal that cannot ask, and the opener is not called', LIMIT, async () => {
  const w = await world({ auth: {}, mcp: {} });
  const shown = [];
  const player2 = player();
  const showAddress = (address) => {
    shown.push(address);
    player2.open(address);
    return true;
  };
  const opened = await w.open({ terminal: fakeTerminal({ canAsk: false }), showAddress });
  assert.equal(opened.got.error, undefined);
  assert.equal(opened.got.login.fresh, true);
  assert.equal(shown.length, 1);
  assert.equal(opened.opener.opened.length, 0, 'the opener of start is not called');
  assert.equal(opened.terminal.askCount, 0, 'no paste question without a terminal that can ask');
  assert.deepEqual(w.tokenRequests().map((entry) => entry.form.grant_type), ['authorization_code']);
  // browser false still logs in nowhere, with or without showAddress.
  assert.deepEqual((await w.open({ browser: false, showAddress })).got, { error: NOT_LOGGED_IN });
  assert.equal(shown.length, 1);
});

test('later start: a login that ends in 10 minutes is used as it is; one that ends in 30 seconds is renewed first', LIMIT, async () => {
  const w = await world();
  w.remember();
  w.extra.add('ACCESS1');
  const { got, terminal, opener } = await w.open();
  assert.equal(got.login.fresh, false);
  assert.deepEqual(await got.login.header(), { authorization: 'Bearer ACCESS1' });
  assert.equal(await w.useMcp('Bearer ACCESS1'), 200);
  assert.deepEqual(w.tokenRequests(), []);
  assert.equal(terminal.askCount, 0);
  assert.equal(opener.opened.length, 0);

  const first = await w.first({ ignoreRemembered: true });
  const before = w.shared.items.get(KEY);
  w.shared.items.set(KEY, { ...before, expiresAt: inMs(30000) });
  const later = await w.open();
  assert.equal(later.got.login.fresh, false);
  assert.equal(later.terminal.askCount, 0);
  assert.equal(later.opener.opened.length, 0);
  const refreshes = w.tokenRequests().filter((entry) => entry.form.grant_type === 'refresh_token');
  assert.equal(refreshes.length, 1);
  assert.deepEqual(refreshes[0].form, {
    grant_type: 'refresh_token', refresh_token: before.refreshToken, client_id: before.clientId, resource: w.mcp.url,
  });
  const header = await later.got.login.header();
  assert.notEqual(header.authorization, (await first.got.login.header()).authorization);
  assert.equal(await w.useMcp(header.authorization), 200);
  assert.equal(w.shared.items.get(KEY).accessToken, tokenOf(header));
});

test('a login is never sent to another server', LIMIT, async () => {
  const w = await world();
  const other = await startAuthStandIn();
  closers.push(other.close);
  w.remember();
  // The MCP server now names another authorization server.
  w.mcp.options.oauth.authServer = other.issuer;
  w.mcp.options.oauth.accept = (token) => (other.issued().includes(token) ? 'ok' : 'refused');
  const moved = await w.open();
  assert.equal(moved.got.login.fresh, true);
  assert.equal(moved.opener.opened.length, 1);
  for (const text of [logsOf(w), JSON.stringify(other.log)]) {
    assert.equal(text.includes('REFRESH1'), false);
    assert.equal(text.includes('ACCESS1'), false);
  }
  // A remembered login of another url.
  const v = await world();
  v.remember({ url: `${v.mcp.base}/other` });
  const changed = await v.open();
  assert.equal(changed.got.login.fresh, true);
  assert.equal(logsOf(v).includes('REFRESH1'), false);
  assert.equal(logsOf(v).includes('ACCESS1'), false);

  // The access token goes only to the MCP server, the refresh token only to the token address of this discovery.
  const u = await world();
  const { got } = await u.first();
  const old = await got.login.header();
  assert.equal(await u.useMcp(old.authorization), 200);
  assert.equal(await got.login.renew(old.authorization), true);
  assert.equal(await u.useMcp((await got.login.header()).authorization), 200);
  const tokens = u.auth.issued();
  assert.equal(tokens.length, 4);
  const [access1, refresh1, access2, refresh2] = tokens;
  for (const entry of u.events.filter((e) => e.request !== undefined)) {
    for (const access of [access1, access2]) if (entry.text.includes(access)) assert.equal(entry.request, u.mcp.url);
    for (const refresh of [refresh1, refresh2]) if (entry.text.includes(refresh)) assert.equal(entry.request, `${u.auth.base}/token`);
  }
  assert.ok(u.events.some((e) => e.request === `${u.auth.base}/token` && e.text.includes(refresh1)));
});

test('the scopes of a remembered login: every name of the target must be in it', LIMIT, async () => {
  const w = await world();
  w.extra.add('ACCESS1');
  w.remember({ scopes: ['user:read'] });
  const lacking = await w.open({ target: w.target({ scopes: ['user:read', 'dns.read'] }) });
  assert.equal(lacking.got.login.fresh, true);
  assert.equal(logsOf(w).includes('ACCESS1'), false);
  assert.equal(logsOf(w).includes('REFRESH1'), false);
  const noTerminal = await w.open({ target: w.target({ scopes: ['user:read', 'dns.read'] }), browser: false });
  assert.deepEqual(noTerminal.got, { error: NOT_LOGGED_IN });

  w.remember({ scopes: ['user:read', 'dns.read'] });
  const more = await w.open({ target: w.target({ scopes: ['dns.read', 'dns.read'] }) });
  assert.equal(more.got.login.fresh, false);
  assert.deepEqual(await more.got.login.header(), { authorization: 'Bearer ACCESS1' });
  const any = await w.open({ target: w.target() });
  assert.equal(any.got.login.fresh, false);
  // The scopes asked at the browser login are the ones kept, and a renewal keeps them.
  const asked = await world();
  const opened = await asked.first({ target: asked.target({ scopes: ['user:read'] }) });
  assert.deepEqual(asked.shared.items.get(KEY).scopes, ['user:read']);
  assert.equal(await opened.got.login.renew((await opened.got.login.header()).authorization), true);
  assert.deepEqual(asked.shared.items.get(KEY).scopes, ['user:read']);
});

test('a remembered value that is not a login of this shape is not used', LIMIT, async () => {
  const w = await world();
  const shapes = [
    { version: 2 }, { clientId: '' }, { clientId: 7 }, { scopes: 'user:read' }, { scopes: [7] }, { accessToken: 'has space' },
    { accessToken: 7 }, { refreshToken: 'has space' }, { refreshToken: 7 }, { expiresAt: 'not a date' }, { expiresAt: 7 },
  ];
  for (const shape of shapes) {
    w.remember(shape);
    const { got } = await w.open({ browser: false });
    assert.deepEqual(got, { error: NOT_LOGGED_IN }, JSON.stringify(shape));
  }
  w.shared.items.set(KEY, 'not an object');
  assert.deepEqual((await w.open({ browser: false })).got, { error: NOT_LOGGED_IN });
  w.shared.items.set(KEY, null);
  assert.deepEqual((await w.open({ browser: false })).got, { error: NOT_LOGGED_IN });
  // A login without a refresh token or an end is used as it is.
  w.remember({ refreshToken: null, expiresAt: null });
  const { got } = await w.open({ browser: false });
  assert.deepEqual(await got.login.header(), { authorization: 'Bearer ACCESS1' });
  assert.deepEqual(w.tokenRequests(), []);
});

test('the new long token is written before the new short one is used', LIMIT, async () => {
  const w = await world();
  const { got } = await w.first();
  w.events.length = 0;
  const old = await got.login.header();
  assert.equal(await got.login.renew(old.authorization), true);
  const header = await got.login.header();
  assert.equal(await w.useMcp(header.authorization), 200);
  const [, , access2, refresh2] = w.auth.issued();
  assert.equal(tokenOf(header), access2);
  const written = w.events.findIndex((e) => e.write === KEY && e.text.includes(refresh2));
  const used = w.events.findIndex((e) => e.request === w.mcp.url && e.text.includes(`Bearer ${access2}`));
  assert.ok(written >= 0 && used >= 0 && written < used, JSON.stringify(w.events.map((e) => e.write ?? e.read ?? e.request)));
  assert.deepEqual(lockFiles(w), []);
});

test('renewals never overlap, also between two processes', LIMIT, async () => {
  const w = await world();
  const { got } = await w.first();
  const old = await got.login.header();
  assert.deepEqual(await Promise.all([got.login.renew(old.authorization), got.login.renew(old.authorization)]), [true, true]);
  assert.equal(w.tokenRequests().filter((e) => e.form.grant_type === 'refresh_token').length, 1);

  // Two processes: two logins opened from one item, each with its own vault, renewing at once.
  const one = await w.open();
  const two = await w.open();
  const header = await one.got.login.header();
  assert.deepEqual(await two.got.login.header(), header);
  const before = w.tokenRequests().length;
  assert.deepEqual(await Promise.all([one.got.login.renew(header.authorization), two.got.login.renew(header.authorization)]), [true, true]);
  assert.equal(w.tokenRequests().length, before + 1);
  const newest = w.shared.items.get(KEY).accessToken;
  assert.deepEqual(await one.got.login.header(), { authorization: `Bearer ${newest}` });
  assert.deepEqual(await two.got.login.header(), { authorization: `Bearer ${newest}` });
  assert.ok(two.got.login.hidden.includes(newest) && one.got.login.hidden.includes(newest));
  assert.deepEqual(lockFiles(w), []);
});

test('a lock of a pid that is gone, or older than lockStaleMs, is taken over; one held too long keeps the login', LIMIT, async () => {
  const w = await world();
  const { got } = await w.first();
  const lock = path.join(w.shared.dir, 'login-shop-cloudflare.json.lock');
  fs.writeFileSync(lock, `${NO_PID} ${new Date().toISOString()}\n`);
  assert.equal(await got.login.renew((await got.login.header()).authorization), true);
  assert.equal(fs.existsSync(lock), false);

  fs.writeFileSync(lock, `${process.pid} ${new Date().toISOString()}\n`);
  const old = new Date(Date.now() - 200000);
  fs.utimesSync(lock, old, old);
  assert.equal(await got.login.renew((await got.login.header()).authorization), true);
  assert.equal(fs.existsSync(lock), false);

  // A lock of this live process, fresh, held past lockWaitMs.
  fs.writeFileSync(lock, `${process.pid} ${new Date().toISOString()}\n`);
  const held = await w.open({ limits: { ...LIMITS, lockWaitMs: 300 } });
  const header = await held.got.login.header();
  const count = w.tokenRequests().length;
  assert.equal(await held.got.login.renew(header.authorization), false);
  assert.equal(held.got.login.ended, null);
  assert.deepEqual(await held.got.login.header(), header);
  assert.equal(w.tokenRequests().length, count);
  assert.equal(fs.existsSync(lock), true, 'a lock of another is not removed');
  fs.rmSync(lock);
});

test('withLoginLock: the lock file, its release, a stop, and a lock that cannot be made', LIMIT, async () => {
  const dir = tempDir('ksp-login-');
  const lock = path.join(dir, 'item.json.lock');
  let inside = null;
  assert.equal(await withLoginLock(lock, async () => {
    inside = fs.readFileSync(lock, 'utf8');
    assert.equal(fs.statSync(lock).mode & 0o777, 0o600);
    return 'done';
  }, { waitMs: 1000, staleMs: 120000 }), 'done');
  assert.match(inside, new RegExp(`^${process.pid} \\d{4}-\\d{2}-\\d{2}T`));
  assert.equal(fs.existsSync(lock), false);
  // A lock that is no longer this one's when fn ends is left in place.
  assert.equal(await withLoginLock(lock, async () => {
    fs.writeFileSync(lock, 'another');
    return 1;
  }, { waitMs: 1000, staleMs: 120000 }), 1);
  assert.equal(fs.readFileSync(lock, 'utf8'), 'another');
  fs.rmSync(lock);
  // fn that throws: the lock is still removed.
  await assert.rejects(withLoginLock(lock, async () => { throw new Error('inside'); }, { waitMs: 1000, staleMs: 120000 }), /inside/);
  assert.equal(fs.existsSync(lock), false);
  // A stop before or while it waits.
  const stop = new AbortController();
  stop.abort();
  assert.deepEqual(await withLoginLock(lock, async () => 1, { waitMs: 1000, staleMs: 120000, signal: stop.signal }), { error: STOPPED });
  fs.writeFileSync(lock, `${process.pid} now\n`);
  const later = new AbortController();
  const waiting = withLoginLock(lock, async () => 1, { waitMs: 10000, staleMs: 120000, signal: later.signal });
  later.abort();
  assert.deepEqual(await waiting, { error: STOPPED });
  fs.rmSync(lock);
  // A folder that is not there, and a folder at the place of the lock that cannot be read.
  const missing = await withLoginLock(path.join(dir, 'gone', 'x.lock'), async () => 1, { waitMs: 1000, staleMs: 120000 });
  assert.equal(typeof missing.error, 'string');
  fs.mkdirSync(lock);
  const folder = await withLoginLock(lock, async () => 1, { waitMs: 200, staleMs: 120000 });
  assert.equal(typeof folder.error, 'string');
  assert.equal(folder.error, missing.error);
  fs.rmdirSync(lock);
  // A text that names no pid, of a lock that is not old, is waited for.
  fs.writeFileSync(lock, '');
  assert.equal(typeof (await withLoginLock(lock, async () => 1, { waitMs: 200, staleMs: 120000 })).error, 'string');
  fs.rmSync(lock);
});

test('renew of a header that is no longer the current one sends nothing and gives true', LIMIT, async () => {
  const w = await world();
  const { got } = await w.first();
  const old = await got.login.header();
  assert.equal(await got.login.renew(old.authorization), true);
  const count = w.tokenRequests().length;
  assert.equal(await got.login.renew(old.authorization), true);
  assert.equal(await got.login.renew('Bearer something-else'), true);
  assert.equal(w.tokenRequests().length, count);
});

test('a refused renewal ends the login: false, onEnded once, no browser and no question; later nothing is sent', LIMIT, async () => {
  const w = await world();
  const { got, terminal, opener } = await w.first();
  const { login } = got;
  const calls = [];
  login.onEnded((reason) => {
    calls.push(['a', reason]);
    throw new Error('a mistake of the first');
  });
  login.onEnded((reason) => calls.push(['b', reason]));
  w.auth.options.refuse = true;
  const header = await login.header();
  const asks = terminal.askCount;
  assert.equal(await login.renew(header.authorization), false);
  assert.equal(login.ended, LOGIN_ENDED);
  assert.deepEqual(calls, [['a', LOGIN_ENDED], ['b', LOGIN_ENDED]]);
  assert.equal(opener.opened.length, 1);
  assert.equal(terminal.askCount, asks);
  const count = w.tokenRequests().length;
  assert.deepEqual(await login.header(), header);
  assert.equal(await login.renew(header.authorization), false);
  assert.equal(w.tokenRequests().length, count);
  assert.deepEqual(calls.length, 2);
  // A function given after the end is called at once.
  login.onEnded((reason) => calls.push(['c', reason]));
  assert.deepEqual(calls[2], ['c', LOGIN_ENDED]);
  // A login without a refresh token cannot be renewed: it ends too, and sends nothing.
  const v = await world();
  v.remember({ refreshToken: null });
  v.extra.add('ACCESS1');
  const lone = await v.open();
  assert.equal(await lone.got.login.renew('Bearer ACCESS1'), false);
  assert.equal(lone.got.login.ended, LOGIN_ENDED);
  assert.deepEqual(v.tokenRequests(), []);
});

test('each refusal of the token address ends the login; any other failure keeps it', LIMIT, async () => {
  for (const [status, error, ends] of [
    [400, 'invalid_grant', true], [401, 'invalid_client', true], [400, 'unauthorized_client', true],
    [400, 'invalid_request', false], [500, 'invalid_grant', false], [200, null, false],
  ]) {
    const w = await world();
    const { got } = await w.first();
    // A token address of this discovery that answers as given: a fetch that answers it itself.
    const token = `${w.auth.base}/token`;
    const inner = w.fetch;
    w.fetch = async (url, init) => (String(url) === token
      ? new Response(JSON.stringify(error === null ? { token_type: 'Bearer' } : { error }), { status, headers: { 'content-type': 'application/json' } })
      : inner(url, init));
    const opened = await w.open();
    const header = await opened.got.login.header();
    assert.equal(await opened.got.login.renew(header.authorization), false, `${status} ${error}`);
    assert.equal(opened.got.login.ended, ends ? LOGIN_ENDED : null, `${status} ${error}`);
    assert.ok(got.login);
  }
  // A token address that cannot be reached keeps the login.
  const w = await world();
  const { got } = await w.first();
  await w.auth.close();
  const header = await got.login.header();
  assert.equal(await got.login.renew(header.authorization), false);
  assert.equal(got.login.ended, null);
  assert.deepEqual(await got.login.header(), header);
});

test('at open, a refused renewal of a remembered login is a login that is not there', LIMIT, async () => {
  const w = await world();
  w.remember({ expiresAt: inMs(1000) });
  const opened = await w.open();
  assert.equal(opened.got.login.fresh, true);
  assert.equal(opened.opener.opened.length, 1);
  assert.equal(w.tokenRequests()[0].form.refresh_token, 'REFRESH1', 'to the token address of this discovery');
  w.remember({ expiresAt: inMs(1000) });
  assert.deepEqual((await w.open({ browser: false })).got, { error: NOT_LOGGED_IN });
  // ignoreRemembered: the item is not read.
  w.remember();
  const ignored = await w.open({ ignoreRemembered: true, browser: false });
  assert.deepEqual(ignored.got, { error: NOT_LOGGED_IN });
  assert.equal(ignored.vault.reads, 0);
  const fresh = await w.open({ ignoreRemembered: true });
  assert.equal(fresh.got.login.fresh, true);
  assert.equal(fresh.vault.reads, 0);
});

test('a damaged item is a login that is not there; an error of the store skips the target and asks nothing', LIMIT, async () => {
  const w = await world();
  const damaged = await w.open({ vault: w.vault({ read: { error: DAMAGED, damaged: true } }) });
  assert.equal(damaged.got.login.fresh, true);
  for (const error of [T10, 'the store cannot be read']) {
    const locked = await w.open({ vault: w.vault({ read: { error } }) });
    assert.deepEqual(locked.got, { error });
    assert.equal(locked.opener.opened.length, 0);
    assert.equal(locked.terminal.askCount, 0);
  }
});

test('the writes of a renewal: none for a login not yet remembered; a failed one is said and the new token used', LIMIT, async () => {
  const w = await world();
  const vault = w.vault();
  const { got } = await w.open({ vault });
  assert.equal(await got.login.renew((await got.login.header()).authorization), true);
  assert.equal(vault.writes.length, 0);
  assert.equal(lockFiles(w).length, 0);
  await got.login.remember();
  assert.equal(vault.writes[0].value.accessToken, w.auth.issued()[2]);

  // The remembered login whose write fails.
  const failing = w.vault({ writeError: T10 });
  const said = await w.open({ vault: failing });
  const header = await said.got.login.header();
  assert.equal(await said.got.login.renew(header.authorization), true);
  assert.deepEqual(said.said.slice(-1), [`the renewed login was not remembered: ${T10}; the next start logs in again`]);
  const now = await said.got.login.header();
  assert.notDeepEqual(now, header);
  assert.equal(await w.useMcp(now.authorization), 200);

  // A first login whose remember fails is said, and later renewals write nothing.
  const lost = w.vault({ writeError: LOCKED });
  const fresh = await w.open({ vault: lost, ignoreRemembered: true });
  await fresh.got.login.remember();
  assert.deepEqual(fresh.said.slice(-1), [`the login was not remembered: ${LOCKED}`]);
  assert.equal(await fresh.got.login.renew((await fresh.got.login.header()).authorization), true);
  assert.equal(lost.writes.length, 1);
  // An ended login is not remembered.
  const ended = w.vault();
  const gone = await w.open({ vault: ended, ignoreRemembered: true });
  w.auth.options.refuse = true;
  assert.equal(await gone.got.login.renew((await gone.got.login.header()).authorization), false);
  await gone.got.login.remember();
  assert.equal(ended.writes.length, 0);
});

// A fake vault whose first read is the shared item and whose later reads (those under the lock) give answer, or throw.
function laterReads(w, answer) {
  const plain = w.vault();
  let count = 0;
  return {
    ...plain,
    async read(type, name) {
      count += 1;
      if (count === 1) return plain.read(type, name);
      if (answer === 'throw') throw new Error('a mistake of the vault');
      return answer;
    },
  };
}

test('a renewal whose store fails gives false and keeps the login; a missing or damaged item uses its own long token', LIMIT, async () => {
  const w = await world();
  await w.first();
  for (const vault of [w.vault({ pathError: T10 }), laterReads(w, 'throw'), laterReads(w, { error: T10 })]) {
    const opened = await w.open({ vault });
    const header = await opened.got.login.header();
    const count = w.tokenRequests().length;
    assert.equal(await opened.got.login.renew(header.authorization), false);
    assert.equal(opened.got.login.ended, null);
    assert.deepEqual(await opened.got.login.header(), header);
    assert.equal(w.tokenRequests().length, count);
  }
  assert.deepEqual(lockFiles(w), []);
});

test('under the lock, a damaged item or one of a wrong shape is renewed with the own long token of this login and replaced', LIMIT, async () => {
  const w = await world();
  await w.first();
  for (const answer of [{ error: DAMAGED, damaged: true }, { value: { version: 2 } }, { value: 'not an object' }]) {
    const vault = laterReads(w, answer);
    const opened = await w.open({ vault });
    const own = w.shared.items.get(KEY);
    assert.equal(await opened.got.login.renew((await opened.got.login.header()).authorization), true);
    assert.equal(w.tokenRequests().at(-1).form.refresh_token, own.refreshToken);
    assert.equal(vault.writes.length, 1, JSON.stringify(answer));
    assert.equal(w.shared.items.get(KEY).accessToken, tokenOf(await opened.got.login.header()));
  }
});

test('under the lock, an item that is gone or is another login is not written over, and the login is no longer remembered', LIMIT, async () => {
  const scoped = { scopes: ['user:read'] };
  for (const change of ['gone', { url: 'http://127.0.0.1:9/mcp' }, { issuer: 'http://127.0.0.1:9' }, { scopes: [] }]) {
    const w = await world();
    await w.first({ target: w.target(scoped) });
    const vault = w.vault();
    const opened = await w.open({ vault, target: w.target(scoped) });
    const own = w.shared.items.get(KEY);
    if (change === 'gone') w.shared.items.delete(KEY);
    else w.shared.items.set(KEY, { ...own, ...change, accessToken: 'ACCESS9', refreshToken: 'REFRESH9' });
    const item = w.shared.items.get(KEY);
    assert.equal(await opened.got.login.renew((await opened.got.login.header()).authorization), true);
    assert.equal(w.tokenRequests().at(-1).form.refresh_token, own.refreshToken, JSON.stringify(change));
    assert.equal(logsOf(w).includes('REFRESH9'), false);
    assert.deepEqual(vault.writes, []);
    assert.deepEqual(w.shared.items.get(KEY), item);
    // From now on: no lock, no store.
    const paths = w.events.filter((e) => e.itemPath !== undefined).length;
    assert.equal(await opened.got.login.renew((await opened.got.login.header()).authorization), true);
    assert.equal(w.events.filter((e) => e.itemPath !== undefined).length, paths);
    await opened.got.login.remember();
    assert.deepEqual(vault.writes, []);
    assert.deepEqual(w.shared.items.get(KEY), item);
  }
});

test('after a failed write the login keeps its own long token: the stored one is never taken back', LIMIT, async () => {
  const w = await world();
  await w.first();
  const stored = w.shared.items.get(KEY);
  const { got, said } = await w.open({ vault: w.vault({ writeError: T10 }) });
  for (let i = 0; i < 3; i += 1) assert.equal(await got.login.renew((await got.login.header()).authorization), true);
  const sent = w.tokenRequests().filter((e) => e.form.grant_type === 'refresh_token').map((e) => e.form.refresh_token);
  const issued = w.auth.issued();
  assert.deepEqual(sent, [issued[1], issued[3], issued[5]]);
  assert.equal(got.login.ended, null);
  assert.equal(said.filter((line) => line.startsWith('the renewed login was not remembered: ')).length, 3);
  assert.deepEqual(w.shared.items.get(KEY), stored);
});

test('remember waits for a renewal under way and writes the new tokens; a renewal asked during remember waits for it', LIMIT, async () => {
  const w = await world({ auth: { delayMs: 200 } });
  const vault = w.vault();
  const { got } = await w.open({ vault });
  const renewing = got.login.renew((await got.login.header()).authorization);
  const remembering = got.login.remember();
  assert.equal(await renewing, true);
  await remembering;
  const [, , access2, refresh2] = w.auth.issued();
  assert.equal(vault.writes.length, 1);
  assert.equal(vault.writes[0].value.accessToken, access2);
  assert.equal(vault.writes[0].value.refreshToken, refresh2);

  const v = await world();
  const second = v.vault();
  const opened = await v.open({ vault: second });
  const header = await opened.got.login.header();
  const writing = opened.got.login.remember();
  assert.equal(await opened.got.login.renew(header.authorization), true);
  await writing;
  assert.deepEqual(second.writes.map((entry) => entry.value.accessToken), [tokenOf(header), v.auth.issued()[2]]);
});

test('the new short token is used only after its write: header asked during a slow write gives the old one', LIMIT, async () => {
  const w = await world();
  await w.first();
  let release;
  const gate = new Promise((resolve) => { release = resolve; });
  let writing;
  const started = new Promise((resolve) => { writing = resolve; });
  const vault = w.vault({
    beforeWrite: async () => {
      writing();
      await gate;
    },
  });
  const { got } = await w.open({ vault });
  const old = await got.login.header();
  const renewing = got.login.renew(old.authorization);
  await started;
  assert.deepEqual(await got.login.header(), old);
  release();
  assert.equal(await renewing, true);
  assert.notDeepEqual(await got.login.header(), old);
});

test('a remembered login about to end without a refresh token is a login that is not there', LIMIT, async () => {
  const w = await world();
  w.remember({ refreshToken: null, expiresAt: inMs(1000) });
  const opened = await w.open();
  assert.equal(opened.got.login.fresh, true);
  assert.equal(opened.opener.opened.length, 1);
  assert.deepEqual((await w.open({ browser: false })).got, { error: NOT_LOGGED_IN });
  w.remember({ refreshToken: null });
  w.extra.add('ACCESS1');
  const used = await w.open({ browser: false });
  assert.deepEqual(await used.got.login.header(), { authorization: 'Bearer ACCESS1' });
});

test('a short-lived token got by this login is renewed at half of its lifetime, not before every request', LIMIT, async () => {
  const w = await world({ auth: { expiresIn: 30 } });
  let clock = Date.now();
  const now = () => new Date(clock);
  const { got } = await w.open({ now });
  const renewals = () => w.tokenRequests().filter((e) => e.form.grant_type === 'refresh_token').length;
  for (let i = 0; i < 10; i += 1) await got.login.header();
  assert.equal(renewals(), 0);
  clock += 20000;
  await got.login.header();
  assert.equal(renewals(), 1);
  for (let i = 0; i < 9; i += 1) await got.login.header();
  assert.equal(renewals(), 1);
});

// fs.openSync of the lock file for a read, with act run before the read whose number is at: so that a test can change
// the lock between two reads of withLoginLock. The function is put back at the end of the test.
const READ_FLAGS = fs.constants.O_RDONLY | fs.constants.O_NONBLOCK;
async function withReadHook(lock, at, act, fn) {
  const realOpen = fs.openSync;
  let reads = 0;
  fs.openSync = function hooked(file, flags, ...rest) {
    if (file === lock && flags === READ_FLAGS) {
      reads += 1;
      if (reads === at) act();
    }
    return realOpen.call(this, file, flags, ...rest);
  };
  try {
    return await fn();
  } finally {
    fs.openSync = realOpen;
  }
}

test('a stale lock that changes between its two reads is not removed', LIMIT, async () => {
  const lock = path.join(tempDir('ksp-login-'), 'item.json.lock');
  fs.writeFileSync(lock, `${NO_PID} ${new Date().toISOString()}\n`);
  const other = `${process.pid} the lock of another process\n`;
  const got = await withReadHook(lock, 2, () => fs.writeFileSync(lock, other), () => withLoginLock(lock, async () => 'ran', { waitMs: 300, staleMs: 120000 }));
  assert.equal(typeof got.error, 'string');
  assert.equal(fs.readFileSync(lock, 'utf8'), other);
  fs.rmSync(lock);
});

test('a lock that is gone by the time it is read is waited for like any other', LIMIT, async () => {
  const lock = path.join(tempDir('ksp-login-'), 'item.json.lock');
  const write = () => fs.writeFileSync(lock, `${process.pid} ${new Date().toISOString()}\n`);
  write();
  const none = await withReadHook(lock, 1, () => fs.rmSync(lock), () => withLoginLock(lock, async () => 'ran', { waitMs: 0, staleMs: 120000 }));
  assert.equal(typeof none.error, 'string', 'not tried again at once');
  write();
  const later = await withReadHook(lock, 1, () => fs.rmSync(lock), () => withLoginLock(lock, async () => 'ran', { waitMs: 1000, staleMs: 120000 }));
  assert.equal(later, 'ran');
  assert.equal(fs.existsSync(lock), false);
});

test('withLoginLock gives fn held: true while the lock is its own, false once it holds another text or is gone', LIMIT, async () => {
  const lock = path.join(tempDir('ksp-login-'), 'item.json.lock');
  const seen = await withLoginLock(lock, async (held) => {
    const states = [held()];
    const own = fs.readFileSync(lock, 'utf8');
    fs.writeFileSync(lock, 'another');
    states.push(held());
    fs.rmSync(lock);
    states.push(held());
    fs.writeFileSync(lock, own);
    states.push(held());
    return states;
  }, { waitMs: 1000, staleMs: 120000 });
  assert.deepEqual(seen, [true, false, false, true]);
  assert.equal(fs.existsSync(lock), false);
});

test('a renewal whose lock is replaced before the token request sends nothing and keeps the login', LIMIT, async () => {
  const w = await world();
  await w.first();
  const { got } = await w.open();
  const lock = path.join(w.shared.dir, 'login-shop-cloudflare.json.lock');
  const count = w.tokenRequests().length;
  const header = await got.login.header();
  // The first read of the lock is the one of held: the lock of another process is put there just before it.
  const renewed = await withReadHook(lock, 1, () => fs.writeFileSync(lock, `${process.pid} another\n`), () => got.login.renew(header.authorization));
  assert.equal(renewed, false);
  assert.equal(got.login.ended, null);
  assert.equal(w.tokenRequests().length, count);
  assert.deepEqual(await got.login.header(), header);
  assert.equal(fs.readFileSync(lock, 'utf8'), `${process.pid} another\n`, 'the lock of another is left');
  fs.rmSync(lock);
});

// The module of the lock, for the child process of the pipe test.
const LOGIN_MODULE = new URL('../src/kinds/mcp/login.js', import.meta.url).href;

test('a named pipe at the place of the lock is waited for, never read, and does not hang', LIMIT, async (t) => {
  // In a child process with a time limit: an open that waits on the pipe would hold the whole event loop of this one.
  const dir = fs.mkdtempSync(path.join('/tmp', 'ksp-login-'));
  try {
    const lock = path.join(dir, 'item.json.lock');
    const made = spawnSync('mkfifo', [lock]);
    if (made.error !== undefined || made.status !== 0) {
      t.skip('mkfifo is not there');
      return;
    }
    const script = `import { withLoginLock } from ${JSON.stringify(LOGIN_MODULE)};
const got = await withLoginLock(${JSON.stringify(lock)}, async () => 'ran', { waitMs: 300, staleMs: 0 });
process.stdout.write(JSON.stringify(got));`;
    const child = spawnSync(process.execPath, ['--input-type=module', '-e', script], { encoding: 'utf8', timeout: 5000 });
    assert.equal(child.signal, null, 'the child did not hang');
    assert.equal(child.status, 0);
    assert.equal(typeof JSON.parse(child.stdout).error, 'string');
    assert.equal(fs.lstatSync(lock).isFIFO(), true, 'never taken over');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('a read error at the release gives the result of fn back and leaves the lock to become stale', LIMIT, async () => {
  const lock = path.join(tempDir('ksp-login-'), 'item.json.lock');
  const realRead = fs.readSync;
  let started = false;
  fs.readSync = function failing(...args) {
    if (started) throw Object.assign(new Error('a read error of the test'), { code: 'EIO' });
    return realRead.apply(this, args);
  };
  let got;
  try {
    got = await withLoginLock(lock, async () => {
      started = true;
      return 'ran';
    }, { waitMs: 1000, staleMs: 120000 });
  } finally {
    fs.readSync = realRead;
  }
  assert.equal(got, 'ran');
  assert.equal(fs.existsSync(lock), true, 'left to become stale');
  fs.rmSync(lock);
});

// The lock of another process put at the place of the lock just before held reads it, during a renewal.
async function replacedBeforeSend(w, login) {
  const lock = path.join(w.shared.dir, 'login-shop-cloudflare.json.lock');
  const count = w.tokenRequests().length;
  const header = await login.header();
  const renewed = await withReadHook(lock, 1, () => fs.writeFileSync(lock, `${process.pid} another\n`), () => login.renew(header.authorization));
  assert.equal(renewed, false);
  assert.equal(login.ended, null);
  assert.equal(w.tokenRequests().length, count, 'no token request');
  fs.rmSync(lock);
}

test('held is asked before the long token of an item of another process that is about to end is sent', LIMIT, async () => {
  const w = await world();
  const { got } = await w.first();
  const one = await w.open();
  assert.equal(await got.login.renew((await got.login.header()).authorization), true);
  w.shared.items.set(KEY, { ...w.shared.items.get(KEY), expiresAt: inMs(1000) });
  await replacedBeforeSend(w, one.got.login);
});

test('held is asked before the renewal that replaces a damaged or wrong-shaped item', LIMIT, async () => {
  const w = await world();
  await w.first();
  for (const answer of [{ error: DAMAGED, damaged: true }, { value: { version: 2 } }]) {
    const { got } = await w.open({ vault: laterReads(w, answer) });
    await replacedBeforeSend(w, got.login);
  }
});

test('held is asked before the renewal of a login whose item is gone or is another login', LIMIT, async () => {
  const w = await world();
  await w.first();
  const gone = await w.open();
  w.shared.items.delete(KEY);
  await replacedBeforeSend(w, gone.got.login);
  const v = await world();
  await v.first();
  const other = await v.open();
  v.shared.items.set(KEY, { ...v.shared.items.get(KEY), issuer: 'http://127.0.0.1:9' });
  await replacedBeforeSend(v, other.got.login);
});

// A fake vault whose writes fail while fail.now is true.
function switchedVault(w) {
  const fail = { now: false };
  const vault = w.vault({ beforeWrite: async () => {} });
  const write = vault.write;
  vault.write = async (type, name, value) => {
    const result = await write(type, name, fail.now ? structuredClone(w.shared.items.get(`${type} ${name}`)) : value);
    return fail.now ? { error: T10 } : result;
  };
  return { vault, fail };
}

test('storedAccess follows a good write of a renewal, remember and a take: a failed write never sends the login back', LIMIT, async () => {
  const refreshes = (w) => w.tokenRequests().filter((e) => e.form.grant_type === 'refresh_token').length;
  // A good write of a renewal, then a failed one, then a renewal.
  const a = await world();
  await a.first();
  const one = switchedVault(a);
  const { got } = await a.open({ vault: one.vault });
  assert.equal(await got.login.renew((await got.login.header()).authorization), true);
  one.fail.now = true;
  assert.equal(await got.login.renew((await got.login.header()).authorization), true);
  const last = await got.login.header();
  assert.equal(await got.login.renew(last.authorization), true);
  assert.equal(refreshes(a), 3);
  assert.equal(tokenOf(await got.login.header()), a.auth.issued().at(-2), 'the newest, not an older one');
  assert.equal(got.login.ended, null);

  // remember, then a failed write, then a renewal.
  const b = await world();
  const two = switchedVault(b);
  const fresh = await b.open({ vault: two.vault });
  await fresh.got.login.remember();
  two.fail.now = true;
  assert.equal(await fresh.got.login.renew((await fresh.got.login.header()).authorization), true);
  assert.equal(await fresh.got.login.renew((await fresh.got.login.header()).authorization), true);
  assert.equal(refreshes(b), 2);
  assert.equal(tokenOf(await fresh.got.login.header()), b.auth.issued().at(-2));

  // A take of the item another process wrote, then a failed write, then a renewal.
  const c = await world();
  const other = await c.first();
  const three = switchedVault(c);
  const taker = await c.open({ vault: three.vault });
  const before = await taker.got.login.header();
  assert.equal(await other.got.login.renew((await other.got.login.header()).authorization), true);
  assert.equal(await taker.got.login.renew(before.authorization), true);
  assert.equal(refreshes(c), 1, 'taken, nothing sent');
  three.fail.now = true;
  assert.equal(await taker.got.login.renew((await taker.got.login.header()).authorization), true);
  assert.equal(await taker.got.login.renew((await taker.got.login.header()).authorization), true);
  assert.equal(refreshes(c), 3);
  assert.equal(tokenOf(await taker.got.login.header()), c.auth.issued().at(-2));
  assert.equal(taker.got.login.ended, null);
});

test('the early renewal of a token got by this login is at most renewBeforeMs before its end', LIMIT, async () => {
  const w = await world();
  let clock = Date.now();
  const { got } = await w.open({ now: () => new Date(clock) });
  const renewals = () => w.tokenRequests().filter((e) => e.form.grant_type === 'refresh_token').length;
  clock += (3600 - 600) * 1000;
  await got.login.header();
  assert.equal(renewals(), 0, 'with 10 minutes left');
  clock += (600 - 30) * 1000;
  await got.login.header();
  assert.equal(renewals(), 1, 'with 30 seconds left');
});

test('a remembered client id must follow the rule of a client id', LIMIT, async () => {
  const w = await world();
  for (const clientId of ['client\u0001made-up', 'c'.repeat(1025)]) {
    w.remember({ clientId, expiresAt: inMs(1000) });
    assert.deepEqual((await w.open({ browser: false })).got, { error: NOT_LOGGED_IN });
  }
  assert.equal(logsOf(w).includes('REFRESH1'), false);
  assert.equal(logsOf(w).includes('ACCESS1'), false);
  w.remember({ clientId: 'c'.repeat(1024) });
  w.extra.add('ACCESS1');
  assert.deepEqual(await (await w.open({ browser: false })).got.login.header(), { authorization: 'Bearer ACCESS1' });
});

test('the item read again under the lock: taken when it is newer and good, else renewed with its long token', LIMIT, async () => {
  const w = await world();
  const { got } = await w.first();
  const one = await w.open();
  // Another process renews: the item changes under this login.
  assert.equal(await got.login.renew((await got.login.header()).authorization), true);
  const newer = w.shared.items.get(KEY);
  // Newer but about to end: renewed with the item's long token.
  w.shared.items.set(KEY, { ...newer, expiresAt: inMs(1000) });
  const count = w.tokenRequests().length;
  assert.equal(await one.got.login.renew((await one.got.login.header()).authorization), true);
  assert.equal(w.tokenRequests().length, count + 1);
  assert.equal(w.tokenRequests().at(-1).form.refresh_token, newer.refreshToken);
  // An item of another issuer under the lock is not used: the login's own long token goes.
  const two = await w.open();
  const own = w.shared.items.get(KEY);
  w.shared.items.set(KEY, { ...own, issuer: 'http://127.0.0.1:9', accessToken: 'ACCESS9', refreshToken: 'REFRESH9' });
  assert.equal(await two.got.login.renew((await two.got.login.header()).authorization), true);
  assert.equal(w.tokenRequests().at(-1).form.refresh_token, own.refreshToken);
  assert.equal(logsOf(w).includes('REFRESH9'), false);
  assert.equal(w.shared.items.get(KEY).refreshToken, 'REFRESH9', 'another login is not written over');
  w.shared.items.set(KEY, own);
  // A newer item without an end is taken as it is.
  const three = await w.open();
  w.shared.items.set(KEY, { ...w.shared.items.get(KEY), accessToken: 'ACCESS8', expiresAt: null });
  const before = w.tokenRequests().length;
  assert.equal(await three.got.login.renew((await three.got.login.header()).authorization), true);
  assert.equal(w.tokenRequests().length, before);
  assert.deepEqual(await three.got.login.header(), { authorization: 'Bearer ACCESS8' });
});

test('a token answer without a refresh token keeps the old one', LIMIT, async () => {
  const w = await world();
  const { got } = await w.first();
  const { refreshToken } = w.shared.items.get(KEY);
  const token = `${w.auth.base}/token`;
  const inner = w.fetch;
  w.fetch = async (url, init) => (String(url) === token
    ? new Response(JSON.stringify({ access_token: 'ACCESS2', token_type: 'Bearer' }), { status: 200, headers: { 'content-type': 'application/json' } })
    : inner(url, init));
  const opened = await w.open();
  assert.equal(await opened.got.login.renew((await opened.got.login.header()).authorization), true);
  assert.deepEqual(await opened.got.login.header(), { authorization: 'Bearer ACCESS2' });
  assert.equal(w.shared.items.get(KEY).refreshToken, refreshToken);
  assert.equal(w.shared.items.get(KEY).expiresAt, null);
  assert.ok(got.login);
});

test('hidden holds every token the login held, as it is and in its JSON forms, in one array', LIMIT, async () => {
  const w = await world();
  const { got } = await w.first();
  const { hidden } = got.login;
  const [access1, refresh1] = w.auth.issued();
  assert.deepEqual(hidden, [access1, ...jsonBodyForms([access1]), refresh1, ...jsonBodyForms([refresh1])]);
  assert.equal(await got.login.renew((await got.login.header()).authorization), true);
  const [, , access2, refresh2] = w.auth.issued();
  assert.equal(got.login.hidden, hidden, 'the same array');
  for (const token of [access1, refresh1, access2, refresh2]) assert.ok(hidden.includes(token));
  // The JSON forms of a token that has them.
  const v = await world();
  v.remember({ accessToken: 'ACC/ESS<1>', refreshToken: 'REF"RESH' });
  const odd = await v.open();
  for (const form of jsonBodyForms(['ACC/ESS<1>', 'REF"RESH'])) assert.ok(odd.got.login.hidden.includes(form), form);
});

test('no renewal after a stop: header gives the current one, renew gives false', LIMIT, async () => {
  const w = await world();
  await w.first();
  const stop = new AbortController();
  const opened = await w.open({ signal: stop.signal });
  stop.abort();
  const count = w.tokenRequests().length;
  const events = w.events.length;
  const header = await opened.got.login.header();
  assert.equal(await opened.got.login.renew(header.authorization), false);
  assert.equal(opened.got.login.ended, null);
  assert.equal(w.events.length, events, 'no request and no call of the vault');
  // A login that is due is not renewed by header after the stop.
  const due = await world();
  due.remember({ expiresAt: inMs(1000) });
  due.extra.add('ACCESS1');
  const late = new AbortController();
  // The clock of the open is 10 minutes behind, so that the login is not due at the open; then it is due.
  let shift = -600000;
  const dueOpen = await due.open({ signal: late.signal, now: () => new Date(Date.now() + shift) });
  assert.deepEqual(due.tokenRequests(), []);
  shift = 0;
  late.abort();
  const dueEvents = due.events.length;
  assert.deepEqual(await dueOpen.got.login.header(), { authorization: 'Bearer ACCESS1' });
  assert.equal(await dueOpen.got.login.renew('Bearer ACCESS1'), false);
  assert.deepEqual(due.tokenRequests(), []);
  assert.equal(due.events.length, dueEvents, 'no request and no call of the vault: itemPath, read, write');
  assert.equal(w.tokenRequests().length, count);
});

test('no renewal once the entry of the login is closed: header gives the current one, renew gives false', LIMIT, async () => {
  const w = await world();
  w.remember({ expiresAt: inMs(1000) });
  w.extra.add('ACCESS1');
  // The clock of the open is 10 minutes behind, so that the login is not due at the open; then it is due.
  let shift = -600000;
  const opened = await w.open({ now: () => new Date(Date.now() + shift) });
  assert.deepEqual(w.tokenRequests(), []);
  shift = 0;
  opened.got.login.closed = true;
  const events = w.events.length;
  assert.deepEqual(await opened.got.login.header(), { authorization: 'Bearer ACCESS1' });
  assert.equal(await opened.got.login.renew('Bearer ACCESS1'), false);
  assert.equal(opened.got.login.ended, null);
  assert.deepEqual(w.tokenRequests(), []);
  assert.equal(w.events.length, events, 'no request and no call of the vault: itemPath, read, write');
});

test('the reasons of a failed login are wrapped; the stopped text passes through', LIMIT, async () => {
  const bare = await startHttpStandIn();
  closers.push(bare.close);
  const w = await world();
  const noMetadata = await w.open({ target: w.target({ url: bare.url }) });
  assert.deepEqual(noMetadata.got, { error: 'the browser login failed: the server names no resource metadata' });
  const refused = await world({ auth: { registerStatus: 400 } });
  assert.deepEqual((await refused.open()).got, { error: 'the browser login failed: the registration was refused (HTTP 400)' });
  // A server out of reach: the reason of askJson stays beside the wrapped text.
  const gone = await world();
  const { url } = gone.mcp;
  await gone.mcp.close();
  const unreached = await gone.open({ target: gone.target({ url }) });
  assert.deepEqual(unreached.got, { error: 'the browser login failed: a server of the login could not be reached', reason: 'the connection was refused' });
  // A stop: before the open, and during the browser login.
  const stop = new AbortController();
  stop.abort();
  assert.deepEqual((await w.open({ signal: stop.signal })).got, { error: STOPPED });
  const later = new AbortController();
  const waiting = w.open({ signal: later.signal, opener: { opened: [], open: () => later.abort() } });
  assert.deepEqual((await waiting).got, { error: STOPPED });
});

test('the limits of the kind are the default', LIMIT, async () => {
  const w = await world();
  w.remember();
  w.extra.add('ACCESS1');
  const { got } = await w.open({ limits: undefined });
  assert.deepEqual(await got.login.header(), { authorization: 'Bearer ACCESS1' });
});

test('with vaultAccess: no file of the store holds a token, and a damaged login is said', LIMIT, async () => {
  const w = await world();
  const dir = tempDir('ksp-login-');
  const env = {
    PATH: process.env.PATH,
    [STATE_KEY]: path.join(dir, 'state'),
    [SECURITY_KEY]: fakeSecurity,
    [SECRET_TOOL_KEY]: fakeSecretTool,
    FAKE_KEYCHAIN_FILE: path.join(dir, 'items.json'),
    FAKE_KEYCHAIN_LOG: path.join(dir, 'log'),
    DBUS_SESSION_BUS_ADDRESS: BUS,
  };
  w.env = env;
  const vault = vaultAccess({ env, terminal: fakeTerminal(), platform: 'linux' });
  const { got } = await w.open({ vault });
  await got.login.remember();
  assert.equal(await got.login.renew((await got.login.header()).authorization), true);
  const vaultFolder = path.join(env[STATE_KEY], 'vault');
  const files = fs.readdirSync(vaultFolder, { recursive: true }).map((name) => path.join(vaultFolder, name)).filter((file) => fs.statSync(file).isFile());
  assert.ok(files.some((file) => path.basename(file) === 'clients.json'));
  for (const file of files) {
    const bytes = fs.readFileSync(file).toString('latin1');
    for (const token of w.auth.issued()) assert.equal(bytes.includes(token), false, path.basename(file));
    if (!['clients.json', 'key.json'].includes(path.basename(file))) {
      assert.equal(bytes.includes(w.mcp.url), false);
      assert.equal(bytes.includes(w.auth.issuer), false);
    }
  }
  const later = await w.open({ vault: vaultAccess({ env, terminal: fakeTerminal(), platform: 'linux' }) });
  assert.equal(later.got.login.fresh, false);
  assert.deepEqual(await later.got.login.header(), await got.login.header());
  const { path: file } = await vault.itemPath('login', NAME);
  fs.writeFileSync(file, 'damaged');
  assert.deepEqual(await vault.read('login', NAME), { error: DAMAGED, damaged: true });
  assert.equal(fs.existsSync(`${file}.lock`), false);
});

test('a lock that cannot be opened for its read is waited for, not taken over', LIMIT, async () => {
  const lock = path.join(tempDir('ksp-login-'), 'item.json.lock');
  const held = `${NO_PID} ${new Date().toISOString()}\n`;
  fs.writeFileSync(lock, held);
  const refuse = () => {
    throw Object.assign(new Error('refused by the test'), { code: 'EACCES' });
  };
  const got = await withReadHook(lock, 1, refuse, () => withLoginLock(lock, async () => 'ran', { waitMs: 0, staleMs: 120000 }));
  assert.equal(typeof got.error, 'string');
  assert.equal(fs.readFileSync(lock, 'utf8'), held);
});

// A fetch of the world w that answers the token address itself with answer() while w.tokenFails is true, and asks the
// others, and the token address once tokenFails is false, as before.
function tokenAnswers(w, answer) {
  const token = `${w.auth.base}/token`;
  const inner = w.fetch;
  w.tokenFails = true;
  w.fetch = async (url, init) => (w.tokenFails && String(url) === token ? answer() : inner(url, init));
}

const jsonAnswer = (status, body) => new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } });

test('renewalError: null until a renewal fails without a refusal, then its reason, and null again after one that works', LIMIT, async () => {
  const cases = [
    ['a server of the login could not be reached', () => Promise.reject(new TypeError('fetch failed'))],
    ['a server of the login answered with a redirect, which is not followed', () => new Response(null, { status: 302, headers: { location: 'http://127.0.0.1:9/' } })],
    ['the token address answered HTTP 503', () => jsonAnswer(503, { error: 'server_error' })],
    ['the token address answered HTTP 400', () => jsonAnswer(400, { error: 'invalid_request' })],
    ['a server of the login gave an answer that cannot be used', () => jsonAnswer(200, { token_type: 'Bearer' })],
  ];
  for (const [reason, answer] of cases) {
    const w = await world();
    await w.first();
    tokenAnswers(w, answer);
    const again = await w.open();
    const header = await again.got.login.header();
    assert.equal(again.got.login.renewalError, null, 'no renewal tried yet');
    assert.equal(await again.got.login.renew(header.authorization), false, reason);
    assert.equal(again.got.login.renewalError, reason);
    assert.equal(again.got.login.ended, null);
    for (const text of again.got.login.hidden) assert.ok(!reason.includes(text));
    // The token address works again: the next renewal of the same login works and sets renewalError back to null.
    w.tokenFails = false;
    assert.equal(await again.got.login.renew(header.authorization), true);
    assert.equal(again.got.login.renewalError, null);
  }
});

const OWN = { clientId: 'shop-app', clientSecret: 'SHOP-CLIENT-S3CRET' };
const ownWorld = (more = {}) => world({
  auth: {
    metadata: { registration_endpoint: undefined },
    ownClients: { [OWN.clientId]: { secret: OWN.clientSecret, redirect: 'http://127.0.0.1/callback' } },
    ...more,
  },
});
const ownTarget = (w, more = {}) => w.target({ clientId: OWN.clientId, issuer: w.auth.issuer, ...more });

test('an own app logs in without a registration, and sends its secret to the token address only', async () => {
  const w = await ownWorld();
  const opened = await w.first({ target: ownTarget(w), clientSecret: OWN.clientSecret });
  assert.equal(w.auth.log.some((entry) => entry.path === '/register'), false);
  const [trade] = w.tokenRequests();
  assert.equal(trade.form.client_id, OWN.clientId);
  assert.equal(trade.form.client_secret, OWN.clientSecret);
  const others = w.events.filter((event) => event.request !== undefined && new URL(event.request).pathname !== '/token');
  assert.equal(JSON.stringify(others).includes(OWN.clientSecret), false, 'the secret went to another address');
  assert.equal(JSON.stringify([...w.shared.items.values()]).includes(OWN.clientSecret), false, 'the secret is in the stored login');
  assert.equal(JSON.stringify([opened.said, opened.terminal.events]).includes(OWN.clientSecret), false, 'the secret was shown');
  assert.equal(fs.existsSync(path.join(w.env[STATE_KEY], 'vault', 'clients.json')), false);
  // A renewal sends both again.
  assert.equal(await opened.got.login.renew((await opened.got.login.header()).authorization), true);
  assert.equal(w.tokenRequests().at(-1).form.grant_type, 'refresh_token');
  assert.equal(w.tokenRequests().at(-1).form.client_secret, OWN.clientSecret);
});

test('an own app is used only with the authorization server that the target names', async () => {
  const w = await ownWorld();
  w.remember({ clientId: OWN.clientId });
  const { got, said } = await w.open({ target: ownTarget(w, { issuer: 'https://auth.example.com' }), clientSecret: OWN.clientSecret });
  assert.deepEqual(got, { error: 'the browser login failed: the server uses another authorization server than "issuer" names' });
  // No line names the server found: start shows no address of a target.
  assert.deepEqual(said, []);
  assert.deepEqual(w.tokenRequests(), []);
  // The / at the end of an origin makes no difference.
  const same = await w.open({ target: ownTarget(w, { issuer: `${w.auth.issuer}/` }), clientSecret: OWN.clientSecret });
  assert.equal(same.got.error, undefined);
});

test('a remembered login belongs to its app: another clientId logs in again, the same one does not', async () => {
  const w = await ownWorld();
  w.remember({ clientId: OWN.clientId });
  const kept = await w.open({ target: ownTarget(w), clientSecret: OWN.clientSecret });
  assert.equal(kept.got.login.fresh, false);
  w.remember({ clientId: 'old-app' });
  const again = await w.open({ target: ownTarget(w), clientSecret: OWN.clientSecret });
  assert.equal(again.got.login.fresh, true);
});

test('plain http with an own app: the warning names the client secret too, when the app has one', async () => {
  const w = await ownWorld();
  const withSecret = await w.open({ target: ownTarget(w), clientSecret: OWN.clientSecret, localHosts: [] });
  assert.equal(withSecret.said[0], PLAIN.replace('its tokens travel', 'its tokens and the client secret travel'));
  const without = await ownWorld({ ownClients: { [OWN.clientId]: { redirect: 'http://127.0.0.1/callback' } } });
  assert.equal((await without.open({ target: ownTarget(without), localHosts: [] })).said[0], PLAIN);
});

test('an own app without a secret sends none, and an answer to the code that holds a token is no refusal', async () => {
  const w = await ownWorld({ ownClients: { [OWN.clientId]: { redirect: 'http://127.0.0.1/callback' } } });
  await w.first({ target: ownTarget(w) });
  assert.equal(Object.hasOwn(w.tokenRequests()[0].form, 'client_secret'), false);
  const other = await ownWorld();
  tokenAnswers(other, () => jsonAnswer(200, { access_token: 'ACCESS2', token_type: 'bearer', error: 'invalid_client' }));
  assert.equal((await other.open({ target: ownTarget(other), clientSecret: OWN.clientSecret })).got.login.fresh, true);
});

test('a login of an own app is not used once clientId is gone from the target', async () => {
  const w = await ownWorld();
  await w.first({ target: ownTarget(w), clientSecret: OWN.clientSecret });
  assert.equal(w.shared.items.get(KEY).ownClient, true);
  assert.deepEqual((await w.open()).got, { error: 'the browser login failed: the authorization server offers no registration' });
  assert.equal(w.tokenRequests().length, 1, 'nothing of the old login is sent');
});

test('a wrong client secret is named: it fails a first login, and a renewal without ending the login', async () => {
  for (const clientError of [undefined, { status: 400, error: 'invalid_client' }, { status: 200, error: 'incorrect_client_credentials' }]) {
    const w = await ownWorld({ clientError });
    const first = await w.open({ target: ownTarget(w), clientSecret: 'wrong' });
    assert.deepEqual(first.got, { error: 'the browser login failed: the authorization server refused the client id or its secret' });
    w.remember({ clientId: OWN.clientId });
    const { got } = await w.open({ target: ownTarget(w), clientSecret: 'wrong' });
    assert.equal(await got.login.renew((await got.login.header()).authorization), false);
    assert.equal(got.login.ended, null);
    assert.equal(got.login.renewalError, 'the authorization server refused the client id or its secret');
    // The same id and secret are not sent a second time, whatever asks.
    const count = w.tokenRequests().length;
    assert.equal(await got.login.renew((await got.login.header()).authorization), false);
    assert.equal(w.tokenRequests().length, count);
  }
});

test('an own app with a secret: a token address in plain http under an https issuer gets no secret', async () => {
  // The issuer is https, but its metadata names a token address in plain http: the secret would travel without TLS.
  const w = await ownWorld();
  const issuer = 'https://auth.example.com';
  w.mcp.options.oauth.resourceMetadata = { authorization_servers: [issuer] };
  w.auth.options.metadata = { issuer, token_endpoint: `${w.auth.base}/token` };
  const inner = w.fetch;
  w.fetch = (url, init) => inner(String(url).startsWith(`${issuer}/`) ? `${w.auth.base}${String(url).slice(issuer.length)}` : url, init);
  w.remember({ clientId: OWN.clientId, issuer, ownClient: true });
  const { got } = await w.open({ target: ownTarget(w, { issuer }), clientSecret: OWN.clientSecret });
  assert.deepEqual(got, { error: 'the browser login failed: the token address is not https, so the client secret is not sent' });
  assert.deepEqual(w.tokenRequests(), []);
  // Without a secret nothing is sent that needs TLS more than a token does: the remembered login is used.
  const plain = await w.open({ target: ownTarget(w, { issuer }) });
  assert.equal(plain.got.error, undefined);
});

test('the trade of the code: invalid_client with a status that refuses nothing is no refusal of the client', async () => {
  const w = await ownWorld({ clientError: { status: 500, error: 'invalid_client' } });
  const { got } = await w.open({ target: ownTarget(w), clientSecret: 'wrong' });
  assert.deepEqual(got, { error: 'the browser login failed: the token address refused the code (HTTP 500)' });
});

test('a renewal refused with the status 200, as GitHub does, ends the login; an answer with a token is never a refusal', async () => {
  for (const error of ['bad_refresh_token', 'invalid_grant', 'incorrect_client_credentials']) {
    const w = await world();
    w.remember();
    tokenAnswers(w, () => jsonAnswer(200, { error }));
    const { got } = await w.open();
    assert.equal(await got.login.renew((await got.login.header()).authorization), false);
    assert.equal(got.login.ended, LOGIN_ENDED);
  }
  const w = await world();
  w.remember();
  tokenAnswers(w, () => jsonAnswer(200, { access_token: 'ACCESS2', token_type: 'bearer', error: 'invalid_grant' }));
  const { got } = await w.open();
  assert.equal(await got.login.renew((await got.login.header()).authorization), true);
});

test('renewalError after the lock was not free, was replaced before the request, the store failed, or a throw', LIMIT, async () => {
  const w = await world();
  await w.first();
  const lock = path.join(w.shared.dir, 'login-shop-cloudflare.json.lock');
  // Not free in time.
  fs.writeFileSync(lock, `${process.pid} ${new Date().toISOString()}\n`);
  const held = await w.open({ limits: { ...LIMITS, lockWaitMs: 200 } });
  assert.equal(await held.got.login.renew((await held.got.login.header()).authorization), false);
  assert.equal(held.got.login.renewalError, 'the lock of the login cannot be taken');
  fs.rmSync(lock);
  // Replaced just before the request.
  const replaced = await w.open();
  const header = await replaced.got.login.header();
  await withReadHook(lock, 1, () => fs.writeFileSync(lock, `${process.pid} another\n`), () => replaced.got.login.renew(header.authorization));
  assert.equal(replaced.got.login.renewalError, 'the lock of the login cannot be taken');
  fs.rmSync(lock);
  // A lock that cannot be made for another reason than a missing folder: a folder at its place that is never stale.
  fs.mkdirSync(lock);
  const blocked = await w.open({ limits: { ...LIMITS, lockWaitMs: 200 } });
  assert.equal(await blocked.got.login.renew((await blocked.got.login.header()).authorization), false);
  assert.equal(blocked.got.login.renewalError, 'the lock of the login cannot be taken');
  fs.rmdirSync(lock);
  // The store: its path, its read under the lock, and a throw.
  for (const [vault, reason] of [
    [w.vault({ pathError: T10 }), T10], [laterReads(w, { error: T10 }), T10], [laterReads(w, 'throw'), 'the renewal failed'],
  ]) {
    const opened = await w.open({ vault });
    assert.equal(await opened.got.login.renew((await opened.got.login.header()).authorization), false);
    assert.equal(opened.got.login.renewalError, reason);
    assert.equal(opened.got.login.ended, null);
  }
});

test('renewalError is left as it was by a refusal, which ends the login', LIMIT, async () => {
  const w = await world();
  await w.first();
  const opened = await w.open();
  const { login } = opened.got;
  w.auth.options.tokenStatus = 503;
  assert.equal(await login.renew((await login.header()).authorization), false);
  assert.equal(login.renewalError, 'the token address answered HTTP 503');
  delete w.auth.options.tokenStatus;
  w.auth.options.refuse = true;
  assert.equal(await login.renew((await login.header()).authorization), false);
  assert.equal(login.ended, LOGIN_ENDED);
  assert.equal(login.renewalError, 'the token address answered HTTP 503');
  // A refusal after a renewal that worked leaves null.
  delete w.auth.options.refuse;
  const fresh = await w.open();
  assert.equal(await fresh.got.login.renew((await fresh.got.login.header()).authorization), true);
  w.auth.options.refuse = true;
  assert.equal(await fresh.got.login.renew((await fresh.got.login.header()).authorization), false);
  assert.equal(fresh.got.login.ended, LOGIN_ENDED);
  assert.equal(fresh.got.login.renewalError, null);
});

test('withLoginLock tells a lock whose folder is gone from one that cannot be made', LIMIT, async () => {
  const dir = tempDir('ksp-login-');
  assert.deepEqual(await withLoginLock(path.join(dir, 'gone', 'x.lock'), async () => 1, { waitMs: 1000, staleMs: 120000 }), {
    error: 'the lock of the login cannot be taken', gone: true,
  });
  assert.equal(fs.existsSync(path.join(dir, 'gone')), false);
  const lock = path.join(dir, 'item.json.lock');
  fs.mkdirSync(lock);
  assert.deepEqual(await withLoginLock(lock, async () => 1, { waitMs: 200, staleMs: 120000 }), { error: 'the lock of the login cannot be taken' });
  // A file at the place of the folder: not ENOENT, so not gone.
  const file = path.join(dir, 'file');
  fs.writeFileSync(file, '');
  assert.deepEqual(await withLoginLock(path.join(file, 'x.lock'), async () => 1, { waitMs: 200, staleMs: 120000 }), { error: 'the lock of the login cannot be taken' });
});

test('the folder of the store removed while the login is open: the login is renewed in memory with its own long token', LIMIT, async () => {
  const w = await world();
  const dir = tempDir('ksp-login-');
  const env = {
    PATH: process.env.PATH,
    [STATE_KEY]: path.join(dir, 'state'),
    [SECURITY_KEY]: fakeSecurity,
    [SECRET_TOOL_KEY]: fakeSecretTool,
    FAKE_KEYCHAIN_FILE: path.join(dir, 'items.json'),
    FAKE_KEYCHAIN_LOG: path.join(dir, 'log'),
    DBUS_SESSION_BUS_ADDRESS: BUS,
  };
  w.env = env;
  const first = vaultAccess({ env, terminal: fakeTerminal(), platform: 'linux' });
  await (await w.open({ vault: first })).got.login.remember();
  const vault = vaultAccess({ env, terminal: fakeTerminal(), platform: 'linux' });
  const paths = [];
  const itemPath = vault.itemPath.bind(vault);
  vault.itemPath = async (...args) => {
    paths.push(args);
    return itemPath(...args);
  };
  const { got } = await w.open({ vault });
  const { login } = got;
  assert.equal(login.fresh, false);
  const own = (await vault.read('login', NAME)).value.refreshToken;
  const vaultFolder = path.join(env[STATE_KEY], 'vault');
  fs.rmSync(vaultFolder, { recursive: true });
  const before = fs.readdirSync(env[STATE_KEY], { recursive: true });
  const count = w.tokenRequests().length;
  const header = await login.header();
  assert.equal(await login.renew(header.authorization), true);
  assert.equal(w.tokenRequests().length, count + 1, 'one token request');
  assert.equal(w.tokenRequests().at(-1).form.refresh_token, own);
  assert.equal(login.renewalError, null);
  const now = await login.header();
  assert.notDeepEqual(now, header);
  assert.equal(await w.useMcp(now.authorization), 200);
  assert.equal(fs.existsSync(vaultFolder), false, 'no folder is made');
  assert.deepEqual(fs.readdirSync(env[STATE_KEY], { recursive: true }), before, 'no file is made');
  // The next renewal uses no lock and no store.
  const asked = paths.length;
  assert.equal(await login.renew(now.authorization), true);
  assert.equal(paths.length, asked);
  assert.equal(w.tokenRequests().length, count + 2);
  assert.equal(fs.existsSync(vaultFolder), false);
});

// A remembered login whose entry is closed while its renewal's token request is out. The request is held until the
// login is closed and change has changed the store; answer, when given, is the answer of the token address instead of
// the server's. Gives the login, its header before, the item before, what renew gave, what was said and the writes
// of the store from the close on.
async function closedWhileOut(w, { change = () => {}, vault: own, answer } = {}) {
  await w.first();
  let release;
  const letGo = new Promise((resolve) => { release = resolve; });
  let out = false;
  const through = w.fetch;
  w.fetch = async (url, init) => {
    if (!String(init?.body).includes('grant_type=refresh_token')) return through(url, init);
    out = true;
    await letGo;
    return answer === undefined ? through(url, init) : answer();
  };
  const vault = own ?? w.vault();
  const opened = await w.open({ vault });
  const { login } = opened.got;
  const before = structuredClone(w.shared.items.get(KEY));
  const header = await login.header();
  const renewing = login.renew(header.authorization);
  const until = Date.now() + 10000;
  while (!out) {
    assert.ok(Date.now() < until, 'the token request was sent');
    await new Promise((resolve) => { setTimeout(resolve, 10); });
  }
  login.closed = true;
  const writes = vault.writes.length;
  await change(before);
  release();
  const renewed = await renewing;
  return {
    login, header, before, renewed, said: opened.said, writes: vault.writes.slice(writes),
  };
}

// What every closed renewal gives: false, the login as it was, nothing said, no reason and no lock left.
async function nothingTaken(w, got) {
  assert.equal(got.renewed, false);
  assert.deepEqual(await got.login.header(), got.header);
  assert.equal(got.login.ended, null);
  assert.equal(got.login.renewalError, null);
  assert.deepEqual(got.said, []);
  assert.deepEqual(lockFiles(w), []);
}

test('a closed renewal whose item still holds the long token it sent writes the renewed tokens, and takes none', LIMIT, async () => {
  const w = await world();
  const got = await closedWhileOut(w);
  await nothingTaken(w, got);
  const item = w.shared.items.get(KEY);
  assert.equal(got.writes.length, 1);
  assert.equal(item.refreshToken !== got.before.refreshToken && item.accessToken !== got.before.accessToken, true, 'new tokens');
  assert.equal(w.auth.issued().includes(item.refreshToken) && w.auth.issued().includes(item.accessToken), true);
  assert.deepEqual({ ...item, accessToken: null, refreshToken: null, expiresAt: null }, {
    ...got.before, accessToken: null, refreshToken: null, expiresAt: null,
  });
  // The old long token is used up: the server refuses it now, and the item holds the one that works.
  assert.equal(got.login.hidden.includes(item.refreshToken), false, 'the closed login took nothing');
});

test('a closed renewal writes nothing when the item holds other tokens, is gone, is damaged, cannot be read or its read throws', LIMIT, async () => {
  const other = await world();
  const changed = await closedWhileOut(other, {
    change: (before) => other.shared.items.set(KEY, { ...before, accessToken: 'ACCESS9', refreshToken: 'REFRESH9' }),
  });
  await nothingTaken(other, changed);
  assert.deepEqual(changed.writes, []);
  assert.deepEqual(other.shared.items.get(KEY), { ...changed.before, accessToken: 'ACCESS9', refreshToken: 'REFRESH9' });

  const gone = await world();
  const left = await closedWhileOut(gone, { change: () => gone.shared.items.delete(KEY) });
  await nothingTaken(gone, left);
  assert.deepEqual(left.writes, []);
  assert.equal(gone.shared.items.has(KEY), false);

  for (const read of [{ error: DAMAGED, damaged: true }, { error: T10 }, 'throws']) {
    const w = await world();
    const vault = w.vault();
    const realRead = vault.read;
    let broken = false;
    vault.read = async (...args) => {
      if (!broken) return realRead(...args);
      if (read === 'throws') throw new Error('a mistake of the vault');
      return read;
    };
    const got = await closedWhileOut(w, { vault, change: () => { broken = true; } });
    await nothingTaken(w, got);
    assert.deepEqual(got.writes, [], JSON.stringify(read));
    assert.deepEqual(w.shared.items.get(KEY), got.before);
  }
});

test('a closed renewal writes nothing when the answer gives no new tokens, and a write that fails is not said', LIMIT, async () => {
  const json = (status, body) => () => new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } });
  const answers = [
    json(400, { error: 'invalid_grant' }),
    json(503, { error: 'server_error' }),
    json(200, { token_type: 'Bearer' }),
    () => Promise.reject(new TypeError('fetch failed')),
  ];
  for (const answer of answers) {
    const w = await world();
    const got = await closedWhileOut(w, { answer });
    await nothingTaken(w, got);
    assert.deepEqual(got.writes, []);
    assert.deepEqual(w.shared.items.get(KEY), got.before);
  }
  const w = await world();
  const vault = w.vault();
  const realWrite = vault.write;
  let failing = false;
  vault.write = async (...args) => (failing ? { error: 'the store cannot be written' } : realWrite(...args));
  const got = await closedWhileOut(w, { vault, change: () => { failing = true; } });
  await nothingTaken(w, got);
  assert.deepEqual(w.shared.items.get(KEY), got.before);
});

test('a closed renewal of a login that is not remembered reads and writes nothing', LIMIT, async () => {
  const w = await world();
  let release;
  const letGo = new Promise((resolve) => { release = resolve; });
  let out = false;
  const through = w.fetch;
  w.fetch = async (url, init) => {
    if (String(init?.body).includes('grant_type=refresh_token')) {
      out = true;
      await letGo;
    }
    return through(url, init);
  };
  const vault = w.vault();
  const opened = await w.open({ vault });
  const { login } = opened.got;
  assert.equal(login.fresh, true);
  const header = await login.header();
  const renewing = login.renew(header.authorization);
  const until = Date.now() + 10000;
  while (!out) {
    assert.ok(Date.now() < until, 'the token request was sent');
    await new Promise((resolve) => { setTimeout(resolve, 10); });
  }
  login.closed = true;
  const reads = vault.reads;
  release();
  assert.equal(await renewing, false);
  assert.equal(vault.reads, reads);
  assert.deepEqual(vault.writes, []);
  assert.deepEqual(await login.header(), header);
  assert.equal(w.shared.items.has(KEY), false);
});

test('a closed renewal whose answer gives no new long token writes the new short token with the long token it sent', LIMIT, async () => {
  const w = await world();
  const answer = () => new Response(JSON.stringify({ access_token: 'ACCESS7', token_type: 'Bearer', expires_in: 3600 }), {
    status: 200, headers: { 'content-type': 'application/json' },
  });
  const got = await closedWhileOut(w, { answer });
  await nothingTaken(w, got);
  assert.equal(got.writes.length, 1);
  const item = w.shared.items.get(KEY);
  assert.equal(item.accessToken, 'ACCESS7');
  assert.equal(item.refreshToken === got.before.refreshToken, true, 'the long token it sent');
});

test('a closed renewal compares the long token: a new short token with the same long token is written over, the same short token with another long token is not', LIMIT, async () => {
  const kept = await world();
  const sameLong = await closedWhileOut(kept, {
    change: (before) => kept.shared.items.set(KEY, { ...before, accessToken: 'ACCESS9' }),
  });
  await nothingTaken(kept, sameLong);
  assert.equal(sameLong.writes.length, 1);
  const item = kept.shared.items.get(KEY);
  assert.equal(item.refreshToken !== sameLong.before.refreshToken && kept.auth.issued().includes(item.refreshToken), true, 'the renewed tokens');

  const other = await world();
  const otherLong = await closedWhileOut(other, {
    change: (before) => other.shared.items.set(KEY, { ...before, refreshToken: 'REFRESH9' }),
  });
  await nothingTaken(other, otherLong);
  assert.deepEqual(otherLong.writes, []);
  assert.deepEqual(other.shared.items.get(KEY), { ...otherLong.before, refreshToken: 'REFRESH9' });
});
