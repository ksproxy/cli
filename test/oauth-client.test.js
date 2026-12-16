import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { clientIdFor, CLIENTS_FILE, MAX_CLIENTS } from '../src/kinds/mcp/oauth-client.js';
import { loopbackFetch, startAuthStandIn } from './fixtures/mcp-server.js';
import { tempDir } from './temp.js';

// Step 3 of the browser login: the client id, from vault/clients.json or by one registration, against the stand-in of
// an authorization server on 127.0.0.1 (every request goes through loopbackFetch, which throws for any other host).

const STATE_KEY = ['KSPROXY', 'STATE', 'DIR'].join('_');
const NO_REGISTRATION = 'the authorization server offers no registration';
const UNUSABLE = 'a server of the login gave an answer that cannot be used';

const closers = [];
after(async () => {
  for (const close of closers) await close();
});

async function authServer(options) {
  const auth = await startAuthStandIn(options);
  closers.push(auth.close);
  return auth;
}

function setup() {
  const state = tempDir('ksp-login-');
  return { state, env: { [STATE_KEY]: state }, file: path.join(state, 'vault', CLIENTS_FILE) };
}

const input = (auth, redirectUri = 'http://127.0.0.1:40001/callback') => ({
  issuer: auth.issuer, redirectUri, registration: `${auth.base}/register`,
});
const registrations = (auth) => auth.log.filter((entry) => entry.path === '/register');
const stored = (file) => JSON.parse(fs.readFileSync(file, 'utf8'));

test('the first call registers once and remembers the client id', async () => {
  const auth = await authServer();
  const { env, file, state } = setup();
  const result = await clientIdFor(input(auth), { env, fetchImpl: loopbackFetch });
  assert.deepEqual(Object.keys(result), ['clientId']);
  const posts = registrations(auth);
  assert.equal(posts.length, 1);
  assert.equal(posts[0].method, 'POST');
  assert.deepEqual(posts[0].json, {
    client_name: 'ksproxy',
    redirect_uris: ['http://127.0.0.1:40001/callback'],
    grant_types: ['authorization_code', 'refresh_token'],
    response_types: ['code'],
    token_endpoint_auth_method: 'none',
  });
  assert.deepEqual(stored(file), {
    version: 1, clients: [{ issuer: auth.issuer, redirectUri: 'http://127.0.0.1:40001/callback', clientId: result.clientId }],
  });
  assert.equal(fs.statSync(file).mode & 0o777, 0o600);
  assert.equal(fs.statSync(path.dirname(file)).mode & 0o777, 0o700);
  assert.equal(fs.statSync(state).mode & 0o777, 0o700);
});

test('the state folder gets mode 0700 whatever it was', async () => {
  const auth = await authServer();
  const { env, state, file } = setup();
  fs.chmodSync(state, 0o755);
  await clientIdFor(input(auth), { env, fetchImpl: loopbackFetch });
  assert.equal(fs.statSync(state).mode & 0o777, 0o700);
  assert.equal(fs.statSync(path.dirname(file)).mode & 0o777, 0o700);
});

test('registrations at the same time do not overwrite each other', async () => {
  const auth = await authServer();
  const { env, file } = setup();
  const ports = [40011, 40012, 40013];
  const results = await Promise.all(ports.map((port) => clientIdFor(input(auth, `http://127.0.0.1:${port}/callback`), { env, fetchImpl: loopbackFetch })));
  assert.deepEqual(stored(file).clients.map((entry) => entry.clientId).sort(), results.map((r) => r.clientId).sort());
});

test('two logins for the same pair at once leave the pair once', async () => {
  const auth = await authServer();
  const { env, file } = setup();
  const results = await Promise.all([1, 2].map(() => clientIdFor(input(auth), { env, fetchImpl: loopbackFetch })));
  assert.equal(registrations(auth).length, 2);
  assert.notEqual(results[0].clientId, results[1].clientId);
  const { clients } = stored(file);
  assert.equal(clients.length, 1);
  assert.ok(results.some((result) => result.clientId === clients[0].clientId));
  assert.deepEqual(await clientIdFor(input(auth), { env, fetchImpl: loopbackFetch }), { clientId: clients[0].clientId });
});

test('an entry that is not well formed is not written, and the other entries stay', async () => {
  const auth = await authServer();
  const { env, file } = setup();
  const before = await clientIdFor(input(auth), { env, fetchImpl: loopbackFetch });
  const text = fs.readFileSync(file, 'utf8');
  const result = await clientIdFor({ issuer: 'not a url', redirectUri: 'http://127.0.0.1:40002/callback', registration: `${auth.base}/register` }, { env, fetchImpl: loopbackFetch });
  assert.ok(result.clientId);
  assert.equal(fs.readFileSync(file, 'utf8'), text);
  assert.deepEqual(await clientIdFor(input(auth), { env, fetchImpl: loopbackFetch }), before);
});

test('a second call with the same issuer and redirect address registers nothing', async () => {
  const auth = await authServer();
  const { env } = setup();
  const first = await clientIdFor(input(auth), { env, fetchImpl: loopbackFetch });
  const second = await clientIdFor(input(auth), { env, fetchImpl: loopbackFetch });
  assert.deepEqual(second, first);
  assert.equal(registrations(auth).length, 1);
});

test('another port or another issuer registers again', async () => {
  const auth = await authServer();
  const other = await authServer();
  const { env, file } = setup();
  const a = await clientIdFor(input(auth), { env, fetchImpl: loopbackFetch });
  const b = await clientIdFor(input(auth, 'http://127.0.0.1:40002/callback'), { env, fetchImpl: loopbackFetch });
  const c = await clientIdFor(input(other), { env, fetchImpl: loopbackFetch });
  assert.equal(new Set([a.clientId, b.clientId, c.clientId]).size, 3);
  assert.equal(registrations(auth).length + registrations(other).length, 3);
  assert.equal(stored(file).clients.length, 3);
});

test('a client secret is never kept, returned or sent', async () => {
  const auth = await authServer({ clientSecret: true });
  const { env, file } = setup();
  const result = await clientIdFor(input(auth), { env, fetchImpl: loopbackFetch });
  const secret = auth.issued().find((value) => value.startsWith('cs-'));
  assert.ok(secret);
  assert.deepEqual(Object.keys(result), ['clientId']);
  assert.equal(JSON.stringify(result).includes(secret), false);
  assert.equal(fs.readFileSync(file, 'utf8').includes(secret), false);
  await clientIdFor(input(auth, 'http://127.0.0.1:40002/callback'), { env, fetchImpl: loopbackFetch });
  assert.equal(JSON.stringify(auth.log).includes(secret), false);
});

test('no registration address, a refusal and an unusable answer give the fixed texts', async () => {
  const auth = await authServer();
  const { env, file } = setup();
  assert.deepEqual(await clientIdFor({ ...input(auth), registration: null }, { env, fetchImpl: loopbackFetch }), { error: NO_REGISTRATION });
  assert.equal(fs.existsSync(file), false);
  auth.options.registerStatus = 400;
  assert.deepEqual(await clientIdFor(input(auth), { env, fetchImpl: loopbackFetch }), { error: 'the registration was refused (HTTP 400)' });
  auth.options.registerStatus = 503;
  assert.deepEqual(await clientIdFor(input(auth), { env, fetchImpl: loopbackFetch }), { error: 'the registration was refused (HTTP 503)' });
  assert.equal(fs.existsSync(file), false);
});

test('an answer without a usable client_id is refused, and nothing is remembered', async () => {
  const { env, file } = setup();
  const bad = ['none', 7, '', 'a'.repeat(1025), 'two words\n', 'café', null];
  for (const value of bad) {
    const server = await authServerReturning(value);
    const result = await clientIdFor({ issuer: server.issuer, redirectUri: 'http://127.0.0.1:40001/callback', registration: `${server.base}/register` }, { env, fetchImpl: loopbackFetch });
    assert.deepEqual(result, { error: UNUSABLE }, String(value));
  }
  assert.equal(fs.existsSync(file), false);
});

test('an answer that is not JSON is refused as unusable', async () => {
  const { env } = setup();
  const server = await authServerReturning('x', { raw: true });
  const result = await clientIdFor({ issuer: server.issuer, redirectUri: 'http://127.0.0.1:40001/callback', registration: `${server.base}/register` }, { env, fetchImpl: loopbackFetch });
  assert.deepEqual(result, { error: UNUSABLE });
});

test('a registration address that cannot be reached gives the error of the request', async () => {
  const { env } = setup();
  const refusing = async () => { throw new TypeError('fetch failed'); };
  const result = await clientIdFor({ issuer: 'http://127.0.0.1:9', redirectUri: 'http://127.0.0.1:40001/callback', registration: 'http://127.0.0.1:9/register' }, { env, fetchImpl: refusing });
  assert.equal(result.error, 'a server of the login could not be reached');
});

test('the stop signal reaches the request', async () => {
  const auth = await authServer();
  const { env } = setup();
  const stop = new AbortController();
  const pending = clientIdFor(input(auth), { env, fetchImpl: loopbackFetch, signal: stop.signal });
  stop.abort();
  assert.equal((await pending).error, 'a server of the login could not be reached');
});

// A tiny server whose /register answers 201 with the given client_id (or, with raw, the given text).
async function authServerReturning(value, { raw = false } = {}) {
  const { default: http } = await import('node:http');
  const server = http.createServer((req, res) => {
    req.resume();
    req.on('end', () => {
      res.writeHead(201, { 'content-type': 'application/json' });
      res.end(raw ? value : JSON.stringify(value === 'none' ? {} : { client_id: value }));
    });
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  closers.push(() => new Promise((resolve) => { server.close(resolve); server.closeAllConnections(); }));
  const base = `http://127.0.0.1:${server.address().port}`;
  return { base, issuer: base };
}

test('a clients.json that cannot be used counts as empty and is written again whole', async () => {
  const auth = await authServer();
  const good = { issuer: auth.issuer, redirectUri: 'http://127.0.0.1:40009/callback', clientId: 'old' };
  const cases = [
    'not json',
    JSON.stringify({ version: 2, clients: [good] }),
    JSON.stringify({ version: 1, clients: 'x' }),
    JSON.stringify([good]),
    JSON.stringify({ version: 1, clients: [good, { ...good, clientId: 5 }] }),
    JSON.stringify({ version: 1, clients: [{ ...good, clientId: '' }] }),
    JSON.stringify({ version: 1, clients: [{ ...good, issuer: 'ftp://x' }] }),
    JSON.stringify({ version: 1, clients: [{ ...good, redirectUri: 'a b' }] }),
    JSON.stringify({ version: 1, clients: [null] }),
    JSON.stringify({ version: 1, clients: [{ ...good, extra: 1 }] }),
    JSON.stringify({ version: 1, clients: Array(MAX_CLIENTS + 1).fill(good) }),
  ];
  for (const text of cases) {
    const { env, file } = setup();
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, text);
    const result = await clientIdFor(input(auth), { env, fetchImpl: loopbackFetch });
    assert.ok(result.clientId, text);
    assert.deepEqual(stored(file).clients.map((entry) => entry.clientId), [result.clientId], text);
  }
});

test('a clients.json that cannot be read counts as empty', async () => {
  const auth = await authServer();
  const { env, file } = setup();
  fs.mkdirSync(file, { recursive: true });
  const result = await clientIdFor(input(auth), { env, fetchImpl: loopbackFetch });
  assert.ok(result.clientId);
  assert.equal(registrations(auth).length, 1);
});

test('an entry of the file is found, and a write that fails still gives the client id', async () => {
  const auth = await authServer();
  const { env, file } = setup();
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, JSON.stringify({ version: 1, clients: [{ issuer: auth.issuer, redirectUri: 'http://127.0.0.1:40001/callback', clientId: 'kept-1' }] }));
  assert.deepEqual(await clientIdFor(input(auth), { env, fetchImpl: loopbackFetch }), { clientId: 'kept-1' });
  assert.equal(registrations(auth).length, 0);
  // the state folder is a file: nothing can be written, the registration still counts
  const blocked = setup();
  fs.rmSync(blocked.state, { recursive: true });
  fs.writeFileSync(blocked.state, 'x');
  const result = await clientIdFor(input(auth), { env: blocked.env, fetchImpl: loopbackFetch });
  assert.ok(result.clientId);
});

test('after 101 registrations the file holds the newest 100', async () => {
  const auth = await authServer();
  const { env, file } = setup();
  const ids = [];
  for (let port = 41000; port <= 41000 + MAX_CLIENTS; port += 1) {
    ids.push((await clientIdFor(input(auth, `http://127.0.0.1:${port}/callback`), { env, fetchImpl: loopbackFetch })).clientId);
  }
  assert.equal(ids.length, 101);
  assert.deepEqual(stored(file).clients.map((entry) => entry.clientId), ids.slice(1));
});

test('the constants', () => {
  assert.equal(CLIENTS_FILE, 'clients.json');
  assert.equal(MAX_CLIENTS, 100);
});

test('a client id that holds a hidden text is not used: from a registration, or remembered, and nothing is remembered', async () => {
  const { env, file } = setup();
  const server = await authServerReturning('client-tnt-MARKER-1');
  const pair = { issuer: server.issuer, redirectUri: 'http://127.0.0.1:40001/callback', registration: `${server.base}/register` };
  assert.deepEqual(await clientIdFor(pair, { env, fetchImpl: loopbackFetch, hidden: ['tnt-MARKER'] }), { error: UNUSABLE });
  assert.equal(fs.existsSync(file), false);
  // Remembered when the target had no secret header: not used for one that has.
  assert.deepEqual(await clientIdFor(pair, { env, fetchImpl: loopbackFetch }), { clientId: 'client-tnt-MARKER-1' });
  assert.deepEqual(await clientIdFor(pair, { env, fetchImpl: loopbackFetch, hidden: ['tnt-MARKER'] }), { error: UNUSABLE });
  assert.deepEqual(await clientIdFor(pair, { env, fetchImpl: loopbackFetch, hidden: ['other'] }), { clientId: 'client-tnt-MARKER-1' });
});
