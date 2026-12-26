import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import http from 'node:http';
import net from 'node:net';
import {
  authorizeAddress, browserLogin, challengeOf, listenForAnswer, newState, openBrowser, pkcePair, readTokens, STOPPED, WAIT_MS,
} from '../src/kinds/mcp/browser-login.js';
import { discover, MAX_SCOPES } from '../src/kinds/mcp/discover.js';
import { makeTerminal } from '../src/cli/terminal.js';
import {
  loopbackFetch, playUser, startAuthStandIn, startHttpStandIn,
} from './fixtures/mcp-server.js';
import { tempDir } from './temp.js';

// Steps 3 to 7 of the browser login against the stand-ins of an MCP server and of its authorization server, both on
// 127.0.0.1. Every request goes through loopbackFetch, which throws for any other host. The browser is played by an
// opener of the test (playUser, or one that only keeps the address): no test starts open or xdg-open, and none opens a
// browser.

const STATE_KEY = ['KSPROXY', 'STATE', 'DIR'].join('_');
const NO_ANSWER = 'no answer from the browser within 5 minutes';
const OTHER_ISSUER = 'the answer of the browser names another issuer';
const UNUSABLE = 'a server of the login gave an answer that cannot be used';
const NOT_THE_ANSWER = 'that address is not the answer of this login';
const DONE_PAGE = "ksproxy: the browser's part of the login is done; you can close this tab.";
const FAILED_PAGE = 'ksproxy: the login did not succeed; see the terminal.';
const WRONG_PAGE = 'ksproxy: this is not the answer this login waits for.';
const PROMPT = 'or paste here the address the browser ended on (hidden): ';
const SAY_OPEN = 'open this address in a browser to log in:';
const SAY_WAIT = 'waiting for the login in the browser';
const B64URL_43 = /^[A-Za-z0-9_-]{43}$/;
// Every test that waits for a login, a callback or a question fails after 20 seconds instead of hanging the run.
const LIMIT = { timeout: 20000 };

const closers = [];
// Every HTTP server that listens in this file, the listeners of the logins included. They are all closed at the end,
// also when a test failed in the middle of a login, so that a mistake fails the run and never holds it open.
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

async function authServer(options) {
  const auth = await startAuthStandIn(options);
  closers.push(auth.close);
  return auth;
}

async function mcpServer(options) {
  const server = await startHttpStandIn(options);
  closers.push(server.close);
  return server;
}

const envOf = () => ({ [STATE_KEY]: tempDir('ksp-login-') });

// What discover gives for the stand-in auth, made by hand.
const foundOf = (auth, more = {}) => ({
  resource: 'http://127.0.0.1:9/mcp',
  issuer: auth.issuer,
  endpoints: {
    authorization: `${auth.base}/authorize`, token: `${auth.base}/token`, registration: `${auth.base}/register`, revocation: `${auth.base}/revoke`,
  },
  issInAnswer: true,
  askedScopes: null,
  listedScopes: null,
  serverScopes: null,
  ...more,
});

const target = (more = {}) => ({
  name: 'cloudflare', url: 'http://127.0.0.1:9/mcp', login: 'oauth', scopes: null, callbackPort: null, ...more,
});

// The fake terminal: every say, note and question in one list, in order. ask waits until an answer is typed (type) or
// its stop fires; an Error typed makes it throw. asks(n) waits until n questions were asked.
function fakeTerminal({ canAsk = true } = {}) {
  const t = {
    canAsk,
    events: [],
    queue: [],
    waiting: null,
    entered: 0,
    left: 0,
    stoppedAsks: 0,
    askCount: 0,
    askWaiters: [],
    async exclusive(fn) {
      t.entered += 1;
      try {
        return await fn();
      } finally {
        t.left += 1;
      }
    },
    ask(prompt, { stop } = {}) {
      t.events.push(`ask ${prompt}`);
      t.askCount += 1;
      for (const waiter of t.askWaiters.filter((w) => w.n <= t.askCount)) waiter.resolve();
      return new Promise((resolve, reject) => {
        const take = () => {
          t.waiting = null;
          if (stop?.aborted) {
            t.stoppedAsks += 1;
            resolve({ cancelled: true });
            return;
          }
          if (t.queue.length === 0) {
            t.waiting = take;
            return;
          }
          const answer = t.queue.shift();
          if (answer instanceof Error) reject(answer);
          else resolve(answer);
        };
        stop?.addEventListener('abort', () => {
          if (t.waiting === take) take();
        }, { once: true });
        take();
      });
    },
    type(answer) {
      t.queue.push(answer);
      t.waiting?.();
    },
    asks(n) {
      if (t.askCount >= n) return Promise.resolve();
      return new Promise((resolve) => { t.askWaiters.push({ n, resolve }); });
    },
    note(text) { t.events.push(`note ${text}`); },
    say(text) { t.events.push(`say ${text}`); },
  };
  return t;
}

// An opener that plays the user with playUser; results holds what each call gave.
function player(change) {
  const p = { opened: [], results: [] };
  p.open = (address) => {
    p.opened.push(address);
    const result = playUser(address, { change });
    p.results.push(result);
    return result;
  };
  return p;
}

// An opener that only keeps the address; first gives the first one.
function keeper() {
  let got;
  const k = { opened: [], first: new Promise((resolve) => { got = resolve; }) };
  k.open = (address) => {
    k.opened.push(address);
    got(address);
  };
  return k;
}

// What the browser does at the authorization address, without going on to the callback: the address it is sent to.
async function authorizeOnly(address) {
  const asked = await loopbackFetch(address, { redirect: 'manual' });
  await asked.arrayBuffer();
  return new URL(asked.headers.get('location'));
}

async function call(url, init) {
  const answer = await loopbackFetch(String(url), init);
  return [answer.status, await answer.text()];
}

// True when a server can listen on 127.0.0.1 at port: the port is free.
const portFree = (port) => new Promise((resolve) => {
  const probe = net.createServer();
  probe.once('error', () => resolve(false));
  probe.listen(port, '127.0.0.1', () => probe.close(() => resolve(true)));
});

// A port that was free a moment ago.
const freePort = () => new Promise((resolve) => {
  const probe = net.createServer();
  probe.listen(0, '127.0.0.1', () => {
    const { port } = probe.address();
    probe.close(() => resolve(port));
  });
});

const run = (t, found, more = {}) => browserLogin(more.target ?? target(), found, {
  env: envOf(), terminal: t, say: (text) => t.say(text), fetchImpl: loopbackFetch, ...more,
});

// Waits until check() is true, for at most 10 seconds.
async function until(check) {
  const end = Date.now() + 10000;
  while (!check()) {
    if (Date.now() > end) throw new Error('the condition was not met within 10 seconds');
    await new Promise((resolve) => { setImmediate(resolve); });
  }
}

const requestsTo = (auth, path) => auth.log.filter((entry) => entry.path === path);
const portOf = (address) => Number(new URL(new URL(address).searchParams.get('redirect_uri')).port);

test('challengeOf is the S256 of RFC 7636, and pkcePair and newState are new random texts', () => {
  assert.equal(challengeOf('dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk'), 'E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM');
  const [a, b] = [pkcePair(), pkcePair()];
  assert.notEqual(a.verifier, b.verifier);
  for (const pair of [a, b]) {
    assert.match(pair.verifier, B64URL_43);
    assert.equal(pair.challenge, challengeOf(pair.verifier));
  }
  const [s, r] = [newState(), newState()];
  assert.notEqual(s, r);
  assert.match(s, B64URL_43);
  assert.match(r, B64URL_43);
  assert.equal(WAIT_MS, 300000);
});

test('PKCE with S256 and the exact redirect address', LIMIT, async () => {
  const auth = await authServer({ scopes: ['user:read', 'offline_access'] });
  const mcp = await mcpServer({ oauth: { authServer: auth.issuer } });
  const found = await discover(mcp.url, { fetchImpl: loopbackFetch });
  const t = fakeTerminal();
  const p = player();
  const result = await run(t, found, { target: target({ url: mcp.url, scopes: ['user:read'] }), openBrowser: p.open });
  assert.deepEqual(Object.keys(result), ['tokens', 'clientId', 'scopes']);
  assert.deepEqual(result.scopes, ['user:read', 'offline_access']);
  const [authorize] = requestsTo(auth, '/authorize');
  const { query } = authorize;
  assert.match(query.redirect_uri, /^http:\/\/127\.0\.0\.1:\d+\/callback$/);
  assert.deepEqual(Object.keys(query).sort(), ['client_id', 'code_challenge', 'code_challenge_method', 'redirect_uri', 'resource', 'response_type', 'scope', 'state']);
  assert.equal(query.response_type, 'code');
  assert.equal(query.client_id, result.clientId);
  assert.equal(query.code_challenge_method, 'S256');
  assert.match(query.state, B64URL_43);
  assert.equal(query.resource, found.resource);
  assert.equal(query.scope, 'user:read offline_access');
  const [token] = requestsTo(auth, '/token');
  assert.equal(token.method, 'POST');
  assert.deepEqual(Object.keys(token.form).sort(), ['client_id', 'code', 'code_verifier', 'grant_type', 'redirect_uri', 'resource']);
  assert.equal(token.form.grant_type, 'authorization_code');
  assert.equal(token.form.redirect_uri, query.redirect_uri);
  assert.equal(token.form.client_id, result.clientId);
  assert.equal(token.form.resource, found.resource);
  assert.equal(challengeOf(token.form.code_verifier), query.code_challenge);
  assert.match(token.form.code_verifier, B64URL_43);
  const issued = auth.issued();
  assert.deepEqual([result.tokens.accessToken, result.tokens.refreshToken], issued);
  const played = await p.results[0];
  assert.deepEqual([played.authorizeStatus, played.status, played.body], [302, 200, DONE_PAGE]);
  // The order of the terminal, and the opener got the very address shown, once.
  assert.equal(p.opened.length, 1);
  assert.equal(await portFree(portOf(p.opened[0])), true, 'a login that ended well through the callback closed its listener');
  assert.deepEqual(t.events.filter((e) => !e.startsWith('ask ')), [`say ${SAY_OPEN}`, `note ${p.opened[0]}`, `say ${SAY_WAIT}`, 'say logged in']);
  assert.deepEqual([t.entered, t.left], [1, 1]);
  // Nothing the terminal got holds the code, the verifier or a token.
  const shown = t.events.join('\n');
  for (const secret of [token.form.code, token.form.code_verifier, ...issued]) assert.ok(!shown.includes(secret));
});

test('the scope is left out when there is none, and the resource is the one discover gave, as it is written', LIMIT, async () => {
  const auth = await authServer({ iss: false });
  const resource = 'https://mcp.example.com';
  const t = fakeTerminal();
  const result = await run(t, foundOf(auth, { resource, issInAnswer: false }), { target: target({ url: `${resource}/` }), openBrowser: player().open });
  assert.deepEqual(result.scopes, []);
  const [authorize] = requestsTo(auth, '/authorize');
  assert.equal('scope' in authorize.query, false);
  assert.equal(authorize.query.resource, resource);
  assert.equal(requestsTo(auth, '/token')[0].form.resource, resource);
});

test('the listener is on 127.0.0.1 only, on a free port or on callbackPort; a taken port is said', LIMIT, async () => {
  const seen = [];
  const { listen } = http.Server.prototype;
  http.Server.prototype.listen = function spy(...args) {
    seen.push(args.slice(0, 2));
    return listen.apply(this, args);
  };
  let listener;
  try {
    listener = await listenForAnswer({ port: 0 });
  } finally {
    http.Server.prototype.listen = listen;
  }
  assert.deepEqual(seen, [[0, '127.0.0.1']]);
  assert.match(listener.redirectUri, /^http:\/\/127\.0\.0\.1:\d+\/callback$/);
  const port = Number(new URL(listener.redirectUri).port);
  assert.equal(await portFree(port), false);
  await listener.close();
  assert.equal(await portFree(port), true);

  const auth = await authServer();
  // A port found free may be taken by another program before the login listens on it: then another is tried.
  let fixed;
  let result;
  for (let tries = 0; tries < 5; tries += 1) {
    fixed = await freePort();
    result = await run(fakeTerminal(), foundOf(auth), { target: target({ callbackPort: fixed }), openBrowser: player().open });
    if (result.error !== `the port ${fixed} for the answer of the browser cannot be used`) break;
  }
  assert.ok(result.tokens);
  assert.equal(requestsTo(auth, '/authorize')[0].query.redirect_uri, `http://127.0.0.1:${fixed}/callback`);

  const blocker = net.createServer();
  await new Promise((resolve) => { blocker.listen(0, '127.0.0.1', resolve); });
  const taken = blocker.address().port;
  try {
    assert.deepEqual(await listenForAnswer({ port: taken }), { error: `the port ${taken} for the answer of the browser cannot be used` });
    const u = fakeTerminal();
    const before = auth.log.length;
    assert.deepEqual(await run(u, foundOf(auth), { target: target({ callbackPort: taken }), openBrowser: player().open }), {
      error: `the port ${taken} for the answer of the browser cannot be used`,
    });
    assert.equal(auth.log.length, before, 'no request after a port that cannot be used');
    assert.deepEqual([u.entered, u.left], [1, 1]);
  } finally {
    await new Promise((resolve) => { blocker.close(resolve); });
  }
});

test('the answer of the browser is checked: a wrong state, path or method gets 400 and the wait goes on', LIMIT, async () => {
  const auth = await authServer();
  const t = fakeTerminal();
  const k = keeper();
  const pending = run(t, foundOf(auth), { openBrowser: k.open });
  const back = await authorizeOnly(await k.first);
  const wrongState = new URL(back);
  wrongState.searchParams.set('state', newState());
  assert.deepEqual(await call(wrongState), [400, WRONG_PAGE]);
  const noState = new URL(back);
  noState.searchParams.delete('state');
  assert.deepEqual(await call(noState), [400, WRONG_PAGE]);
  for (const path of ['/other', '/callback/x', '/']) {
    const other = new URL(back);
    other.pathname = path;
    assert.deepEqual(await call(other), [400, WRONG_PAGE]);
  }
  assert.deepEqual(await call(back, { method: 'POST' }), [400, WRONG_PAGE]);
  const noCode = new URL(back);
  noCode.searchParams.delete('code');
  assert.deepEqual(await call(noCode), [400, WRONG_PAGE]);
  noCode.searchParams.set('code', '');
  assert.deepEqual(await call(noCode), [400, WRONG_PAGE]);
  assert.equal(requestsTo(auth, '/token').length, 0);
  assert.deepEqual(await call(back), [200, DONE_PAGE]);
  const result = await pending;
  assert.ok(result.tokens);
  assert.equal(t.stoppedAsks, 1, 'the question of the paste was ended through its stop');
});

test('the answer of the browser is checked: error, iss', LIMIT, async () => {
  let auth = await authServer({ authorizeError: 'access_denied' });
  const denied = player();
  assert.deepEqual(await run(fakeTerminal(), foundOf(auth), { openBrowser: denied.open }), { error: 'the browser answered with the error access_denied' });
  assert.equal(await portFree(portOf(denied.opened[0])), true, 'an error answer closed the listener');
  assert.equal(requestsTo(auth, '/token').length, 0);
  // Only [A-Za-z0-9_.-] of an error is shown, at most 64 characters.
  const p = player((url) => { url.searchParams.set('error', `bad<script>\u001b[2Jx${'y'.repeat(100)}`); });
  assert.deepEqual(await run(fakeTerminal(), foundOf(auth), { openBrowser: p.open }), { error: `the browser answered with the error badscript2Jx${'y'.repeat(52)}` });
  const page = async (opener) => {
    const played = await opener.results[0];
    return [played.status, played.body];
  };
  assert.deepEqual(await page(p), [200, FAILED_PAGE]);
  // An error with no allowed character is said without it.
  for (const value of ['<>', '']) {
    const q = player((url) => { url.searchParams.set('error', value); });
    assert.deepEqual(await run(fakeTerminal(), foundOf(auth), { openBrowser: q.open }), { error: 'the browser answered with an error' });
    assert.deepEqual(await page(q), [200, FAILED_PAGE]);
  }

  auth = await authServer();
  const otherIss = player((url) => { url.searchParams.set('iss', 'http://127.0.0.1:1/other'); });
  assert.deepEqual(await run(fakeTerminal(), foundOf(auth), { openBrowser: otherIss.open }), { error: OTHER_ISSUER });
  const noIss = player((url) => { url.searchParams.delete('iss'); });
  assert.deepEqual(await run(fakeTerminal(), foundOf(auth), { openBrowser: noIss.open }), { error: OTHER_ISSUER });
  assert.deepEqual(await page(otherIss), [200, FAILED_PAGE]);
  assert.deepEqual(await page(noIss), [200, FAILED_PAGE]);
  assert.equal(requestsTo(auth, '/token').length, 0);
  // Without iss in the answer and without the promise of the server to send it, the answer is taken.
  const notPromised = player((url) => { url.searchParams.delete('iss'); });
  const result = await run(fakeTerminal(), foundOf(auth, { issInAnswer: false }), { openBrowser: notPromised.open });
  assert.ok(result.tokens);
  assert.deepEqual(await page(notPromised), [200, DONE_PAGE]);
  // An iss given is compared also when the server does not promise it.
  const otherAnyway = player((url) => { url.searchParams.set('iss', `${auth.issuer}/`); });
  assert.deepEqual(await run(fakeTerminal(), foundOf(auth, { issInAnswer: false }), { openBrowser: otherAnyway.open }), { error: OTHER_ISSUER });
});

test('the paste: the address the browser ended on gives the code; any other address is said and asked again', LIMIT, async () => {
  const auth = await authServer();
  const t = fakeTerminal();
  const k = keeper();
  const pending = run(t, foundOf(auth), { openBrowser: k.open, label: '[shop] ' });
  const back = await authorizeOnly(await k.first);
  await t.asks(1);
  const otherPort = new URL(back);
  otherPort.port = String(Number(back.port) === 65535 ? 65534 : Number(back.port) + 1);
  const otherPath = new URL(back);
  otherPath.pathname = '/other';
  const otherState = new URL(back);
  otherState.searchParams.set('state', newState());
  const wrong = [{ value: otherPort.href }, { value: otherPath.href }, { value: otherState.href }, { value: 'not an address' }, { value: '', tooLong: true }];
  for (const answer of wrong) t.type(answer);
  await t.asks(wrong.length + 1);
  t.type({ value: `  ${back.href}  ` });
  const result = await pending;
  assert.ok(result.tokens);
  assert.equal(requestsTo(auth, '/token')[0].form.code, back.searchParams.get('code'));
  const asked = t.events.filter((e) => e.startsWith('ask '));
  assert.deepEqual(asked, Array(wrong.length + 1).fill(`ask [shop] ${PROMPT}`));
  assert.equal(t.events.filter((e) => e === `note ${NOT_THE_ANSWER}`).length, wrong.length);
  assert.equal(t.events.at(-1), 'say logged in');
  assert.equal(await portFree(portOf(k.opened[0])), true, 'a login that ended well through a paste closed its listener');
  // The callback after the paste is no longer the answer.
  assert.equal(t.stoppedAsks, 0);
});

test('a question that fails leaves the callback, and a terminal that cannot ask opens nothing and asks nothing', LIMIT, async () => {
  const auth = await authServer();
  const t = fakeTerminal();
  t.queue.push(new Error('the input broke'));
  // An opener that throws is passed over too.
  const p = player();
  const throwing = (address) => {
    p.open(address);
    throw new Error('no browser here');
  };
  assert.ok((await run(t, foundOf(auth), { openBrowser: throwing })).tokens);
  assert.equal(t.askCount, 1);
  assert.equal(p.opened.length, 1);

  const u = fakeTerminal({ canAsk: false });
  const k = keeper();
  const pending = run(u, foundOf(auth), { openBrowser: k.open });
  // The address is on the terminal: the owner opens it by hand.
  await until(() => u.events.some((e) => e.startsWith('note ')));
  const back = await authorizeOnly(u.events.find((e) => e.startsWith('note ')).slice('note '.length));
  assert.deepEqual(await call(back), [200, DONE_PAGE]);
  assert.ok((await pending).tokens);
  assert.deepEqual(k.opened, []);
  assert.equal(u.askCount, 0);
});

test('a callback that comes before wait is kept, and one after the answer gets 400', LIMIT, async () => {
  let server;
  const { listen } = http.Server.prototype;
  http.Server.prototype.listen = function spy(...args) {
    server = this;
    return listen.apply(this, args);
  };
  let listener;
  try {
    listener = await listenForAnswer({ port: 0 });
  } finally {
    http.Server.prototype.listen = listen;
  }
  const state = newState();
  let arrivedCount = 0;
  server.on('request', () => { arrivedCount += 1; });
  // 15 wrong answers and the right one reach the listener before wait is called: they are held until then.
  const held = Array.from({ length: 15 }, (_, i) => call(`${listener.redirectUri}?code=w${i}&state=wrong`));
  held.push(call(`${listener.redirectUri}?code=c1&state=${state}`));
  await until(() => arrivedCount === 16);
  // The 17th is not held: 400 at once, before wait.
  assert.deepEqual(await call(`${listener.redirectUri}?code=c3&state=${state}`), [400, WRONG_PAGE]);
  const waiting = listener.wait({ state, issuer: 'http://127.0.0.1:1', issRequired: false });
  const answers = await Promise.all(held);
  assert.deepEqual(answers.slice(0, 15), Array(15).fill([400, WRONG_PAGE]));
  assert.deepEqual(answers[15], [200, DONE_PAGE]);
  assert.deepEqual(await waiting, { code: 'c1' });
  assert.deepEqual(await call(`${listener.redirectUri}?code=c2&state=${state}`), [400, WRONG_PAGE]);
  // An error of the server after it started stops nothing.
  server.emit('error', new Error('accept failed'));
  await listener.close();

  const stopped = await listenForAnswer({ port: 0 });
  const signal = AbortSignal.abort();
  assert.deepEqual(await stopped.wait({ state, issuer: 'x', issRequired: false, signal }), { error: STOPPED });
  await stopped.close();
});

test('Ctrl-C at the paste question emits SIGINT once; the stop signal then ends the login', LIMIT, async () => {
  const auth = await authServer();
  const input = new EventEmitter();
  input.isTTY = true;
  input.rawCalls = [];
  input.setRawMode = (on) => { input.rawCalls.push(on); };
  input.resume = () => {};
  input.pause = () => {};
  let prompted;
  const promptSeen = new Promise((resolve) => { prompted = resolve; });
  const output = {
    text: '',
    write(s) {
      this.text += s;
      if (this.text.includes(PROMPT)) prompted();
      return true;
    },
  };
  const signals = new EventEmitter();
  const seen = [];
  signals.on('SIGINT', () => seen.push('SIGINT'));
  const terminal = makeTerminal({ input, output, signals });
  const stop = new AbortController();
  const said = [];
  const k = keeper();
  const pending = browserLogin(target(), foundOf(auth), {
    env: envOf(), terminal, say: (text) => said.push(text), openBrowser: k.open, fetchImpl: loopbackFetch, signal: stop.signal,
    // A short wait of the login, so that a stop that does not reach the wait fails this test in seconds.
    waitMs: 3000,
  });
  await promptSeen;
  input.emit('data', '\u0003');
  // The question ended: raw mode is off again.
  await until(() => input.rawCalls.length === 2);
  assert.deepEqual(seen, ['SIGINT']);
  stop.abort();
  assert.deepEqual(await pending, { error: STOPPED });
  assert.deepEqual(seen, ['SIGINT']);
  assert.equal(output.text.split(PROMPT).length - 1, 1, 'asked once, not again after Ctrl-C');
  assert.deepEqual(input.rawCalls, [true, false]);
  assert.equal(input.listenerCount('data'), 0);
  assert.deepEqual(said, [SAY_OPEN, SAY_WAIT]);
  assert.equal(await portFree(portOf(k.opened[0])), true);
});

test('the wait: the time limit and the stop signal end it, close the listener and end the question', LIMIT, async () => {
  const auth = await authServer();
  let t = fakeTerminal();
  let k = keeper();
  assert.deepEqual(await run(t, foundOf(auth), { openBrowser: k.open, waitMs: 200 }), { error: NO_ANSWER });
  assert.equal(await portFree(portOf(k.opened[0])), true);
  assert.equal(t.stoppedAsks, 1);
  assert.deepEqual([t.entered, t.left], [1, 1]);

  t = fakeTerminal();
  k = keeper();
  const stop = new AbortController();
  // A short wait of the login, so that a stop that does not reach the wait fails this test in seconds.
  const pending = run(t, foundOf(auth), { openBrowser: k.open, signal: stop.signal, waitMs: 3000 });
  await t.asks(1);
  stop.abort();
  assert.deepEqual(await pending, { error: STOPPED });
  assert.equal(await portFree(portOf(k.opened[0])), true);
  assert.equal(t.stoppedAsks, 1);
  assert.deepEqual([t.entered, t.left], [1, 1]);
  assert.equal(t.events.includes('say logged in'), false);

  // A signal that fired already: nothing starts.
  t = fakeTerminal();
  const before = auth.log.length;
  assert.deepEqual(await run(t, foundOf(auth), { openBrowser: k.open, signal: AbortSignal.abort() }), { error: STOPPED });
  assert.deepEqual(t.events, []);
  assert.equal(auth.log.length, before);
  assert.deepEqual([t.entered, t.left], [1, 1]);
});

test('a stop during the registration or the trade ends the login with the stopped text', LIMIT, async () => {
  const auth = await authServer();
  for (const path of ['/register', '/token']) {
    const stop = new AbortController();
    const fetchImpl = (url, init) => {
      if (new URL(url).pathname === path) stop.abort();
      return loopbackFetch(url, init);
    };
    const t = fakeTerminal();
    assert.deepEqual(await run(t, foundOf(auth), { openBrowser: player().open, signal: stop.signal, fetchImpl }), { error: STOPPED }, path);
    assert.equal(t.events.includes('say logged in'), false);
  }
});

test('the client id: a refused registration ends the login and closes the listener', LIMIT, async () => {
  const auth = await authServer({ registerStatus: 500 });
  const t = fakeTerminal();
  const k = keeper();
  const seen = [];
  const fetchImpl = (url, init) => {
    seen.push(String(url));
    return loopbackFetch(url, init);
  };
  assert.deepEqual(await run(t, foundOf(auth), { openBrowser: k.open, fetchImpl }), { error: 'the registration was refused (HTTP 500)' });
  assert.deepEqual(t.events, []);
  assert.deepEqual(k.opened, []);
  assert.equal(seen.length, 1);
});

test('the token answer: refused, unreachable, or one that cannot be used', LIMIT, async () => {
  let auth = await authServer({ tokenStatus: 400 });
  assert.deepEqual(await run(fakeTerminal(), foundOf(auth), { openBrowser: player().open }), { error: 'the token address refused the code (HTTP 400)' });
  auth = await authServer();
  const answering = (make) => (url, init) => (new URL(url).pathname === '/token' ? Promise.resolve(make()) : loopbackFetch(url, init));
  const redirect = answering(() => new Response(null, { status: 302, headers: { location: 'http://127.0.0.1:1/' } }));
  assert.deepEqual(await run(fakeTerminal(), foundOf(auth), { openBrowser: player().open, fetchImpl: redirect }), {
    error: 'a server of the login answered with a redirect, which is not followed',
  });
  const mac = answering(() => Response.json({ access_token: 'at-1', token_type: 'mac' }));
  const t = fakeTerminal();
  assert.deepEqual(await run(t, foundOf(auth), { openBrowser: player().open, fetchImpl: mac }), { error: UNUSABLE });
  assert.equal(t.events.includes('say logged in'), false);
});

test('without an opener nothing is opened, and the login still ends through the callback or the paste', LIMIT, async () => {
  const auth = await authServer();
  const t = fakeTerminal();
  const pending = run(t, foundOf(auth));
  await until(() => t.events.some((e) => e.startsWith('note ')));
  const back = await authorizeOnly(t.events.find((e) => e.startsWith('note ')).slice('note '.length));
  assert.deepEqual(await call(back), [200, DONE_PAGE]);
  assert.ok((await pending).tokens);

  const u = fakeTerminal();
  const pasted = run(u, foundOf(auth));
  await u.asks(1);
  const again = await authorizeOnly(u.events.find((e) => e.startsWith('note ')).slice('note '.length));
  u.type({ value: again.href });
  assert.ok((await pasted).tokens);
});

// showAddress, given by a reconnect: it gets the address in place of the opener, also when the terminal cannot ask,
// and a paste question is asked only when the terminal can ask. When it cannot give the address, the login ends.
test('showAddress gets the address in place of the opener, with or without a terminal that can ask', LIMIT, async () => {
  const auth = await authServer();
  for (const canAsk of [false, true]) {
    const t = fakeTerminal({ canAsk });
    const shown = [];
    const k = keeper();
    const p = player();
    const showAddress = (address) => {
      shown.push(address);
      t.events.push('shown');
      p.open(address);
      return true;
    };
    const result = await run(t, foundOf(auth), { openBrowser: k.open, showAddress, waitMs: 3000 });
    assert.ok(result.tokens, `canAsk ${canAsk}`);
    assert.deepEqual(k.opened, [], 'the opener is not called');
    const note = t.events.find((e) => e.startsWith('note ')).slice('note '.length);
    assert.deepEqual(shown, [note], 'the address shown on the terminal, once');
    const order = t.events.filter((e) => !e.startsWith('ask '));
    assert.deepEqual(order.slice(0, 4), [`say ${SAY_OPEN}`, `note ${note}`, 'shown', `say ${SAY_WAIT}`]);
    assert.equal(t.askCount, canAsk ? 1 : 0, 'the paste question only with a terminal that can ask');
  }
});

test('showAddress that cannot give the address ends the login at once with a fixed reason, and frees the port', LIMIT, async () => {
  const auth = await authServer();
  const t = fakeTerminal();
  let port = null;
  const result = await run(t, foundOf(auth), {
    waitMs: 3000,
    showAddress: (address) => {
      port = portOf(address);
      return false;
    },
  });
  assert.deepEqual(result, { error: 'the login address could not be given to ksproxy reconnect' });
  assert.equal(t.askCount, 0);
  assert.ok(!t.events.includes(`say ${SAY_WAIT}`));
  assert.equal(await portFree(port), true);
  assert.deepEqual(requestsTo(auth, '/token'), []);
});

test('close ends a connection that sent half a request head', { timeout: 5000 }, async () => {
  let server;
  const { listen } = http.Server.prototype;
  http.Server.prototype.listen = function spy(...args) {
    server = this;
    return listen.apply(this, args);
  };
  let listener;
  try {
    listener = await listenForAnswer({ port: 0 });
  } finally {
    http.Server.prototype.listen = listen;
  }
  // The listener got the half head: the request is in progress, not idle.
  const connected = new Promise((resolve) => {
    server.once('connection', (conn) => { conn.once('data', resolve); });
  });
  const socket = net.connect(Number(new URL(listener.redirectUri).port), '127.0.0.1');
  socket.on('error', () => {});
  socket.write('GET /callback?state=x HTTP/1.1\r\nHost: 127.0.0.1\r\n');
  await connected;
  await listener.close();
  socket.destroy();
});

test('readTokens: what a token answer must hold', () => {
  const now = new Date('2026-12-04T10:00:00Z');
  const good = {
    access_token: 'at-1', token_type: 'Bearer', refresh_token: 'rt-1', expires_in: 3600, scope: 'user:read dns.read user:read bad"name',
  };
  assert.deepEqual(readTokens(good, now), {
    tokens: {
      accessToken: 'at-1', refreshToken: 'rt-1', expiresAt: '2026-12-04T11:00:00.000Z', scope: ['user:read', 'dns.read'],
    },
  });
  assert.deepEqual(readTokens({ access_token: 'at-1', token_type: 'bearer' }, now), {
    tokens: {
      accessToken: 'at-1', refreshToken: null, expiresAt: null, scope: null,
    },
  });
  assert.equal(readTokens({ ...good, scope: ['user:read'] }, now).tokens.scope, null);
  assert.equal(readTokens({ ...good, expires_in: null, refresh_token: null }, now).tokens.expiresAt, null);
  // expires_in as a text of 1 to 10 digits that does not begin with 0, as some servers send it.
  assert.equal(readTokens({ ...good, expires_in: '3600' }, now).tokens.expiresAt, '2026-12-04T11:00:00.000Z');
  assert.equal(readTokens({ ...good, expires_in: '9999999999' }, now).tokens.expiresAt, new Date(now.getTime() + 9999999999000).toISOString());
  // At most MAX_SCOPES names are kept, the first ones; the rest of a long scope is not walked.
  const names = (count) => Array.from({ length: count }, (_, i) => `s${i}`);
  assert.deepEqual(readTokens({ ...good, scope: names(65).join(' ') }, now).tokens.scope, names(MAX_SCOPES));
  assert.deepEqual(readTokens({ ...good, scope: names(100000).join(' ') }, now).tokens.scope, names(MAX_SCOPES));
  assert.equal(MAX_SCOPES, 64);
  for (const bad of [
    null, 'text', {}, { ...good, access_token: undefined }, { ...good, access_token: 7 }, { ...good, access_token: '' },
    { ...good, access_token: 'at\u0000x' }, { ...good, access_token: 'at x' }, { ...good, token_type: 'mac' },
    { ...good, token_type: undefined }, { ...good, refresh_token: 5 }, { ...good, refresh_token: 'rt\nx' },
    { ...good, expires_in: -1 }, { ...good, expires_in: 0 }, { ...good, expires_in: 1.5 },
    { ...good, expires_in: Number.MAX_SAFE_INTEGER }, { ...good, expires_in: 1e13 }, { ...good, expires_in: 1e300 },
    ...['0', '-1', '3600.5', ' 3600', '3600 ', '1e3', '03600', '', '12345678901', true, [3600], { n: 3600 }].map((expiresIn) => ({ ...good, expires_in: expiresIn })),
  ]) {
    assert.deepEqual(readTokens(bad, now), { error: UNUSABLE }, JSON.stringify(bad));
  }
});

test('authorizeAddress: every parameter through searchParams, and the href of the address of the server', () => {
  const clientId = 'a client "id" & #1 %20';
  const href = authorizeAddress({
    authorization: 'https://auth.example.com\\@192.0.2.1/authorize?x=1',
    clientId,
    redirectUri: 'http://127.0.0.1:40001/callback',
    challenge: 'E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM',
    state: 'state-1',
    resource: 'https://mcp.example.com/mcp',
    scopes: ['user:read', 'dns.read'],
  });
  const url = new URL(href);
  assert.equal(url.host, 'auth.example.com');
  assert.equal(href.includes('\\'), false);
  assert.equal(url.searchParams.get('x'), '1');
  assert.equal(url.searchParams.get('client_id'), clientId);
  assert.equal(url.searchParams.get('scope'), 'user:read dns.read');
  assert.equal(url.searchParams.get('resource'), 'https://mcp.example.com/mcp');
  assert.equal(href, url.href);
});

test('the address shown and opened is the href of the server address, given whole and without a shell', LIMIT, async () => {
  const auth = await authServer();
  const odd = 'http://127.0.0.1:1/a$(id)`b\'c;d/authorize';
  for (const authorization of ['https://auth.example.com\\@192.0.2.1/authorize', odd]) {
    const t = fakeTerminal();
    const k = keeper();
    assert.deepEqual(await run(t, foundOf(auth, { endpoints: { ...foundOf(auth).endpoints, authorization } }), { openBrowser: k.open, waitMs: 50 }), { error: NO_ANSWER });
    const shown = t.events.find((e) => e.startsWith('note ')).slice('note '.length);
    assert.equal(k.opened[0], shown);
    assert.equal(shown, new URL(shown).href);
    assert.ok(shown.startsWith(new URL(authorization).href.split('?')[0]));
    assert.equal(shown.includes('\\'), false);
    assert.equal(shown.includes('`'), false);
    const spawned = [];
    const child = new EventEmitter();
    child.unref = () => {};
    assert.equal(openBrowser(shown, { platform: 'darwin', spawnImpl: (...args) => { spawned.push(args); return child; } }), true);
    assert.deepEqual(spawned[0].slice(0, 2), ['open', [shown]]);
    assert.equal(spawned[0][2].shell, undefined);
  }
});

test('openBrowser: open on macOS, xdg-open on a Linux desktop, else nothing', () => {
  const address = 'https://auth.example.com/authorize?state=s1';
  const record = () => {
    const r = { calls: [], unrefs: 0 };
    r.spawnImpl = (...args) => {
      r.calls.push(args);
      const child = new EventEmitter();
      child.unref = () => { r.unrefs += 1; };
      r.child = child;
      return child;
    };
    return r;
  };
  const env = { DISPLAY: ':0', PATH: '/usr/bin' };
  let r = record();
  assert.equal(openBrowser(address, { platform: 'darwin', env, spawnImpl: r.spawnImpl }), true);
  assert.deepEqual(r.calls, [['open', [address], { env, detached: true, stdio: 'ignore' }]]);
  assert.equal(r.unrefs, 1);
  r.child.emit('error', new Error('spawn open ENOENT'));
  for (const display of [{ DISPLAY: ':0' }, { WAYLAND_DISPLAY: 'wayland-0' }, { DISPLAY: '', WAYLAND_DISPLAY: 'wayland-0' }]) {
    r = record();
    assert.equal(openBrowser(address, { platform: 'linux', env: display, spawnImpl: r.spawnImpl }), true);
    assert.deepEqual(r.calls.map((c) => c.slice(0, 2)), [['xdg-open', [address]]]);
  }
  for (const [platform, given] of [['linux', {}], ['linux', { DISPLAY: '', WAYLAND_DISPLAY: '' }], ['linux', undefined], ['win32', env]]) {
    r = record();
    assert.equal(openBrowser(address, { platform, env: given, spawnImpl: r.spawnImpl }), false);
    assert.deepEqual(r.calls, []);
  }
  // Not an http or https address: never started, so no program can read it as an option.
  for (const bad of ['-a Calculator', 'file:///etc/hosts', 'https://auth.example.com/a b']) {
    r = record();
    assert.equal(openBrowser(bad, { platform: 'darwin', spawnImpl: r.spawnImpl }), false);
    assert.deepEqual(r.calls, []);
  }
  assert.equal(openBrowser(address, { platform: 'darwin', spawnImpl: () => { throw new Error('EAGAIN'); } }), false);
  assert.equal(openBrowser('-x'), false);
});

test('hidden: every note hides it, also the address shown, and a token that holds it is not used', LIMIT, async () => {
  const auth = await authServer();
  const secret = 'tnt-MARKER-browser-77';
  // An address that holds it (discover never gives one): the note hides it, the opener gets the address as it is.
  const found = foundOf(auth, { endpoints: { ...foundOf(auth).endpoints, authorization: `${auth.base}/authorize?t=${secret}` } });
  const t = fakeTerminal();
  const p = player();
  const result = await run(t, found, { openBrowser: p.open, hidden: [secret] });
  assert.equal(result.tokens.accessToken, auth.issued()[0]);
  assert.ok(p.opened[0].includes(secret));
  const notes = t.events.filter((event) => event.startsWith('note '));
  assert.equal(notes.length, 1);
  assert.ok(notes[0].includes('t=[hidden]'), notes[0]);
  assert.ok(!t.events.join('\n').includes('MARKER'));
  // A pasted address that is not the answer: its note goes through the same list.
  const pasted = fakeTerminal();
  const k = keeper();
  // A text of 8 characters or more is hidden there; a shorter one, which the login matches only as a whole piece, is not.
  const waiting = run(pasted, foundOf(auth), { openBrowser: k.open, hidden: ['the answer', 'that'], waitMs: 2000 });
  await pasted.asks(1);
  pasted.type({ value: 'http://127.0.0.1:1/other' });
  await pasted.asks(2);
  assert.ok(pasted.events.includes('note that address is not [hidden] of this login'), pasted.events.join('\n'));
  assert.deepEqual(await waiting, { error: NO_ANSWER });
});

test('readTokens: an access or a refresh token that holds a hidden text cannot be used', () => {
  const now = new Date('2026-12-04T10:00:00Z');
  const good = { access_token: 'at-1-x', token_type: 'Bearer', refresh_token: 'rt-1-x' };
  assert.equal(readTokens(good, now, ['tnt-MARKER']).tokens.accessToken, 'at-1-x');
  assert.deepEqual(readTokens({ ...good, access_token: 'at-tnt-MARKER' }, now, ['tnt-MARKER']), { error: UNUSABLE });
  assert.deepEqual(readTokens({ ...good, refresh_token: 'rt-tnt-MARKER' }, now, ['tnt-MARKER']), { error: UNUSABLE });
  // A text shorter than 8 characters: only a token that is that whole text.
  assert.equal(readTokens({ ...good, access_token: 'at-MARKER' }, now, ['MARKER']).tokens.accessToken, 'at-MARKER');
  assert.deepEqual(readTokens({ ...good, access_token: 'MARKER' }, now, ['MARKER']), { error: UNUSABLE });
});
