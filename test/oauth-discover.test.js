import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import http from 'node:http';
import { discover, scopesFor } from '../src/kinds/mcp/discover.js';
import {
  askJson, holdsHidden, LOGIN_REQUEST_MS, loginUrlProblem, MAX_LOGIN_ANSWER_BYTES, MIN_HIDDEN, parseChallenge, plainLoginHosts, resourceOf, SCOPE_RE,
} from '../src/kinds/mcp/oauth-http.js';
import {
  loopbackFetch, MODERN, playUser, RESOURCE_METADATA_PATH, startAuthStandIn, startHttpStandIn,
} from './fixtures/mcp-server.js';

// Steps 1 and 2 of the browser login, and the requests under them, against the stand-ins of an MCP server and of its
// authorization server, both on 127.0.0.1. Every request goes through loopbackFetch, which throws for any other host,
// so that no test reaches another machine.

const NO_METADATA = 'the server names no resource metadata';
const OTHER_RESOURCE = 'the resource metadata is for another address';
const NOT_READ = 'the authorization server metadata cannot be read';
const OTHER_ISSUER = 'the authorization server names another issuer';
const NO_S256 = 'the authorization server does not offer S256';
const NOT_HTTP = 'an address of the login is not an http or https address';
const REDIRECT = 'a server of the login answered with a redirect, which is not followed';
const UNREACHABLE = 'a server of the login could not be reached';
const UNUSABLE = 'a server of the login gave an answer that cannot be used';

const closers = [];
after(async () => {
  for (const close of closers) await close();
});

// A fetch that keeps every address it is asked, then asks it through loopbackFetch.
function recorder() {
  const urls = [];
  return { urls, fetchImpl: (url, init) => { urls.push(String(url)); return loopbackFetch(url, init); } };
}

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

// An authorization server and an MCP server whose metadata names it.
async function pair({ auth: authOptions = {}, oauth = {} } = {}) {
  const auth = await authServer(authOptions);
  const mcp = await mcpServer({ oauth: { authServer: auth.issuer, ...oauth } });
  return { auth, mcp };
}

const found = (mcp, auth, more = {}) => ({
  resource: mcp.url,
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

// A loopback server whose every answer is made by answer(req, res).
async function rawServer(answer) {
  const server = http.createServer(answer);
  await new Promise((resolve) => {
    server.listen(0, '127.0.0.1', resolve);
  });
  closers.push(() => new Promise((resolve) => {
    server.closeAllConnections();
    server.close(resolve);
  }));
  return `http://127.0.0.1:${server.address().port}`;
}

test('holdsHidden: a text of 8 characters or more anywhere; a shorter one only as a whole query value, path part or word', () => {
  assert.equal(MIN_HIDDEN, 8);
  const long = ['authoriz'];
  assert.equal(holdsHidden('https://a.example.com/authorize', long), true);
  assert.equal(holdsHidden('read', long), false);
  const short = ['Qz7-kW1'];
  // A whole query value or name, path part or host label, as written or decoded, or the whole text.
  for (const text of [
    'https://a.example.com/authorize?t=Qz7-kW1', 'https://a.example.com/authorize?x=1&t=Qz7-kW1&y=2', 'https://a.example.com/authorize?Qz7-kW1',
    'https://a.example.com/a?Qz7-kW1=1', 'https://a.example.com/authorize?t=Qz7%2DkW1', 'https://a.example.com/Qz7-kW1/authorize',
    'https://a.example.com/t/Qz7%2dkW1', 'Qz7-kW1',
  ]) assert.equal(holdsHidden(text, short), true, text);
  assert.equal(holdsHidden('https://qz7-kw1.example.com/a', ['qz7-kw1']), true);
  // Never as a part of a longer piece or word.
  for (const text of [
    'https://a.example.com/authorize?t=xQz7-kW1', 'https://a.example.com/Qz7-kW1x', 'https://a.example.com/a?Qz7-kW1x=1', 'xQz7-kW1', 'read',
    'https://a.example.com/a?t=%E0%A4%A',
  ]) assert.equal(holdsHidden(text, short), false, text);
  // A value with a space: a form value writes it as "+".
  assert.equal(holdsHidden('https://a.example.com/a?t=a+b', ['a b']), true);
  // A short value that is also a common word blocks only an address that has it as a whole piece.
  assert.equal(holdsHidden('https://a.example.com/to/authorize', ['to']), true);
  assert.equal(holdsHidden('https://a.example.com/token', ['to']), false);
});

test('holdsHidden: a short text with a separator anywhere, a host label in any case, as written and decoded, and the port', () => {
  // A short value that holds a separator (. / = & ? :) cannot be one piece: it counts anywhere, as written or decoded.
  for (const [text, value] of [
    ['https://auth.example/authorize?tenant=YWI=', 'YWI='], ['https://ab.cd.auth.example/authorize', 'ab.cd'],
    ['https://AB.cd.auth.example/authorize', 'ab.cd'], ['https://auth.example/t/a/b/authorize', 'a/b'],
    ['https://auth.example/t/a%2Fb/authorize', 'a/b'], ['https://auth.example/authorize?k=v&x=1', 'k=v'],
    ['https://auth.example/authorize?q=a+b%3Fc', 'a b?c'], ['read:x', 'd:x'], ['mcp.read', 'p.r'],
  ]) assert.equal(holdsHidden(text, [value]), true, `${value} in ${text}`);
  assert.equal(holdsHidden('https://auth.example/authorize?k=v', ['k=w']), false);
  // A host label, as written, decoded or as URL reads it, in any letter case; elsewhere the letter case counts.
  for (const text of [
    'https://XK9.auth.example/authorize', 'https://%58K9.auth.example/authorize', 'https://xk9.auth.example/authorize',
    'https://u@XK9.auth.example:8443/a', 'https://auth.example/authorize?t=XK9', 'https://auth.example/XK9',
  ]) assert.equal(holdsHidden(text, ['XK9']), true, text);
  for (const text of ['https://auth.example/xk9', 'https://auth.example/a?t=xk9', 'https://xk9a.auth.example/a', 'https://%58K9a.auth.example/a']) {
    assert.equal(holdsHidden(text, ['XK9']), false, text);
  }
  // The port, as written and as URL reads it; a default port that URL drops still counts as written.
  assert.equal(holdsHidden('https://auth.example:4711/authorize', ['4711']), true);
  assert.equal(holdsHidden('https://auth.example:443/authorize', ['443']), true);
  assert.equal(holdsHidden('http://[::1]:4711/a', ['4711']), true);
  assert.equal(holdsHidden('https://auth.example:47110/authorize', ['4711']), false);
  // A text that URL reads but that has no host, such as a client id: the text and the parts of its path only.
  assert.equal(holdsHidden('urn:a-XK9', ['XK9']), false);
  assert.equal(holdsHidden('urn:XK9', ['XK9']), true);
  // A normal login with a short secret still works: no piece of its addresses, scope words, client id or token is it.
  for (const text of ['https://auth.example/authorize', 'https://auth.example/token', 'https://auth.example/register', 'read', 'client-ab-1', 'tok-ab-2']) {
    assert.equal(holdsHidden(text, ['ab', 'to', 'au']), false, text);
  }
});

test('the limits of a request of the login', () => {
  assert.equal(LOGIN_REQUEST_MS, 30000);
  assert.equal(MAX_LOGIN_ANSWER_BYTES, 1048576);
});

test('discover follows the pointer of the 401, reads the metadata of the issuer and gives its four addresses', async () => {
  const { auth, mcp } = await pair();
  const { urls, fetchImpl } = recorder();
  assert.deepEqual(await discover(mcp.url, { fetchImpl }), found(mcp, auth));
  assert.deepEqual(urls, [mcp.url, `${mcp.base}${RESOURCE_METADATA_PATH}`, `${auth.base}/.well-known/oauth-authorization-server`]);
  // Step 1 is one POST of server/discover with the headers of the engine and no login.
  const [first] = mcp.requests();
  assert.equal(first.method, 'POST');
  assert.equal(first.path, '/mcp');
  assert.equal(first.headers.accept, 'application/json, text/event-stream');
  assert.equal(first.headers['content-type'], 'application/json');
  assert.equal(first.headers['mcp-protocol-version'], MODERN);
  assert.equal(first.headers['mcp-method'], 'server/discover');
  assert.equal(first.headers.authorization, undefined);
  assert.equal(first.message.method, 'server/discover');
  assert.equal(first.message.params._meta['io.modelcontextprotocol/protocolVersion'], MODERN);
  // The metadata is asked with GET.
  assert.deepEqual(auth.log.map((entry) => `${entry.method} ${entry.path}`), ['GET /.well-known/oauth-authorization-server']);
});

test('without a pointer, the two well-known places of the resource are tried in order', async () => {
  for (const challenge of [{ resourceMetadata: null }, { raw: null }, { raw: 'Basic realm="x"' }]) {
    const { auth, mcp } = await pair({ oauth: { challenge, metadataPaths: ['/.well-known/oauth-protected-resource'] } });
    const { urls, fetchImpl } = recorder();
    assert.deepEqual(await discover(mcp.url, { fetchImpl }), found(mcp, auth));
    assert.deepEqual(urls.slice(0, 3), [mcp.url, `${mcp.base}/.well-known/oauth-protected-resource/mcp`, `${mcp.base}/.well-known/oauth-protected-resource`]);
  }
  // A url without a path has one place only.
  const { auth, mcp } = await pair({ oauth: { metadataPaths: ['/.well-known/oauth-protected-resource'], resourceMetadata: {} } });
  mcp.options.oauth.resourceMetadata.resource = `${mcp.base}/`;
  const { urls, fetchImpl } = recorder();
  assert.deepEqual(await discover(`${mcp.base}/`, { fetchImpl }), found(mcp, auth, { resource: `${mcp.base}/` }));
  assert.deepEqual(urls.slice(0, 2), [`${mcp.base}/`, `${mcp.base}/.well-known/oauth-protected-resource`]);
});

test('a server that asks for no login names no resource metadata', async () => {
  const mcp = await mcpServer();
  const { urls, fetchImpl } = recorder();
  assert.deepEqual(await discover(mcp.url, { fetchImpl }), { error: NO_METADATA });
  assert.deepEqual(urls, [mcp.url, `${mcp.base}/.well-known/oauth-protected-resource/mcp`, `${mcp.base}/.well-known/oauth-protected-resource`]);
});

test('a pointer to another origin, or to an address that is not http or holds a user name, is not followed', async () => {
  const { auth, mcp } = await pair();
  for (const pointer of [`${auth.base}${RESOURCE_METADATA_PATH}`, `http://localhost:${new URL(mcp.base).port}${RESOURCE_METADATA_PATH}`, 'ftp://127.0.0.1/x',
    `http://user:pw@${new URL(mcp.base).host}${RESOURCE_METADATA_PATH}`, ` ${mcp.base}${RESOURCE_METADATA_PATH}`]) {
    mcp.options.oauth.challenge = { resourceMetadata: pointer };
    const { urls, fetchImpl } = recorder();
    assert.deepEqual(await discover(mcp.url, { fetchImpl }), found(mcp, auth));
    assert.deepEqual(urls.slice(0, 2), [mcp.url, `${mcp.base}${RESOURCE_METADATA_PATH}`]);
  }
  // A pointer of the same origin is followed, whatever its path, and only it is asked.
  mcp.options.oauth.challenge = { resourceMetadata: `${mcp.base}/meta/here` };
  mcp.options.oauth.metadataPaths = ['/meta/here'];
  const { urls, fetchImpl } = recorder();
  assert.deepEqual(await discover(mcp.url, { fetchImpl }), found(mcp, auth));
  assert.deepEqual(urls.slice(0, 2), [mcp.url, `${mcp.base}/meta/here`]);
  // A pointer that finds nothing is the end: the well-known places are not tried after it.
  mcp.options.oauth.metadataPaths = [];
  const second = recorder();
  assert.deepEqual(await discover(mcp.url, { fetchImpl: second.fetchImpl }), { error: NO_METADATA });
  assert.deepEqual(second.urls, [mcp.url, `${mcp.base}/meta/here`]);
});

test('the resource and the issuer must match exactly', async () => {
  for (const resource of ['/mcp/', '/other']) {
    const auth = await authServer();
    const mcp = await mcpServer({ oauth: { authServer: auth.issuer, resourceMetadata: {} } });
    mcp.options.oauth.resourceMetadata.resource = `${mcp.base}${resource}`;
    assert.deepEqual(await discover(mcp.url, { fetchImpl: loopbackFetch }), { error: OTHER_RESOURCE });
    assert.deepEqual(auth.log, [], 'the authorization server was asked');
  }
  // A missing resource cannot be used; one that is not a clean address is refused as such.
  const lone = await pair({ oauth: { resourceMetadata: { resource: undefined } } });
  assert.deepEqual(await discover(lone.mcp.url, { fetchImpl: loopbackFetch }), { error: UNUSABLE });
  lone.mcp.options.oauth.resourceMetadata = { resource: `${lone.mcp.url}\u001b[2J` };
  assert.deepEqual(await discover(lone.mcp.url, { fetchImpl: loopbackFetch }), { error: NOT_HTTP });
  lone.mcp.options.oauth.resourceMetadata = { resource: ` ${lone.mcp.url}` };
  assert.deepEqual(await discover(lone.mcp.url, { fetchImpl: loopbackFetch }), { error: NOT_HTTP });
  // The query and the fragment of the url are not part of the resource.
  const { auth, mcp } = await pair();
  assert.equal(resourceOf(`${mcp.url}?team=1#top`), mcp.url);
  assert.equal(resourceOf('https://mcp.example.com'), 'https://mcp.example.com/');
  assert.deepEqual(await discover(`${mcp.url}?team=1`, { fetchImpl: loopbackFetch }), found(mcp, auth));
  // The issuer of the document must be the one named, to the last character.
  auth.options.metadata = { issuer: `${auth.issuer}/` };
  assert.deepEqual(await discover(mcp.url, { fetchImpl: loopbackFetch }), { error: OTHER_ISSUER });
  auth.options.metadata = { issuer: `${auth.issuer} ` };
  assert.deepEqual(await discover(mcp.url, { fetchImpl: loopbackFetch }), { error: NOT_HTTP });
  auth.options.metadata = { issuer: undefined };
  assert.deepEqual(await discover(mcp.url, { fetchImpl: loopbackFetch }), { error: UNUSABLE });
  for (const methods of [['plain'], undefined, 'S256']) {
    auth.options.metadata = { code_challenge_methods_supported: methods };
    assert.deepEqual(await discover(mcp.url, { fetchImpl: loopbackFetch }), { error: NO_S256 });
  }
});

test('a root address matches its resource with or without the last /, and the resource is given as the metadata wrote it', async () => {
  for (const target of ['', '/']) {
    for (const written of ['', '/']) {
      const { auth, mcp } = await pair({ oauth: { metadataPaths: ['/.well-known/oauth-protected-resource'], resourceMetadata: {} } });
      mcp.options.oauth.resourceMetadata.resource = `${mcp.base}${written}`;
      const { urls, fetchImpl } = recorder();
      assert.deepEqual(await discover(`${mcp.base}${target}`, { fetchImpl }), found(mcp, auth, { resource: `${mcp.base}${written}` }), `${target} ${written}`);
      assert.equal(urls[1], `${mcp.base}/.well-known/oauth-protected-resource`);
    }
  }
  // A longer path with and without a last / are two addresses, both ways.
  const { mcp } = await pair({ oauth: { metadataPaths: ['/.well-known/oauth-protected-resource'], resourceMetadata: {} } });
  mcp.options.oauth.resourceMetadata.resource = `${mcp.base}/mcp`;
  assert.deepEqual(await discover(`${mcp.base}/mcp/`, { fetchImpl: loopbackFetch }), { error: OTHER_RESOURCE });
});

test('any other way of writing the same address is another address', async () => {
  // The target is named mcp.example.com; this fetch sends every request for it to the stand-in, on loopback.
  const { mcp } = await pair({ oauth: { metadataPaths: ['/.well-known/oauth-protected-resource'], resourceMetadata: {} } });
  const named = (url, init) => loopbackFetch(String(url).replace(/^https:\/\/mcp\.example\.com/, mcp.base), init);
  for (const [target, written] of [
    ['https://mcp.example.com/mcp', 'https://MCP.example.com/mcp'],
    ['https://mcp.example.com/mcp', 'https://mcp.example.com:443/mcp'],
    ['https://mcp.example.com/~shop/mcp', 'https://mcp.example.com/%7eshop/mcp'],
    ['https://mcp.example.com/mcp', 'https://mcp.example.com./mcp'],
    ['https://mcp.example.com/', 'https://mcp.example.com./'],
  ]) {
    mcp.options.oauth.resourceMetadata.resource = written;
    assert.deepEqual(await discover(target, { fetchImpl: named }), { error: OTHER_RESOURCE }, written);
  }
  // The same fetch with the same text is accepted, so it is the text that differs.
  mcp.options.oauth.resourceMetadata.resource = 'https://mcp.example.com/~shop/mcp';
  assert.equal((await discover('https://mcp.example.com/~shop/mcp', { fetchImpl: named })).resource, 'https://mcp.example.com/~shop/mcp');
});

test('an address with a space, a control character or a character outside ASCII is refused, wherever a server gives it', async () => {
  for (const bad of ['\t', '\n', '\u007f', '\u001b', '\u00e9', '\u200f', ' ']) {
    assert.equal(loginUrlProblem(`https://auth${bad}.example.com/token`), NOT_HTTP, JSON.stringify(bad));
    assert.equal(loginUrlProblem(`https://auth.example.com/to${bad}ken`), NOT_HTTP, JSON.stringify(bad));
  }
  assert.equal(loginUrlProblem(' https://auth.example.com/token'), NOT_HTTP);
  assert.equal(loginUrlProblem('https://auth.example.com/token\n'), NOT_HTTP);
  const { auth, mcp } = await pair();
  auth.options.metadata = { authorization_endpoint: ` http://127.0.0.1:${new URL(auth.base).port}/auth\u001b[2Jorize\n ` };
  assert.deepEqual(await discover(mcp.url, { fetchImpl: loopbackFetch }), { error: NOT_HTTP });
  for (const key of ['token_endpoint', 'registration_endpoint', 'revocation_endpoint']) {
    auth.options.metadata = { [key]: `${auth.base}/x\u200f` };
    assert.deepEqual(await discover(mcp.url, { fetchImpl: loopbackFetch }), { error: NOT_HTTP }, key);
  }
  auth.options.metadata = {};
  mcp.options.oauth.resourceMetadata = { authorization_servers: [` ${auth.issuer}`] };
  const { urls, fetchImpl } = recorder();
  assert.deepEqual(await discover(mcp.url, { fetchImpl }), { error: NOT_HTTP });
  assert.equal(urls.length, 2);
});

test('the metadata of an issuer with a path, and without one, is asked at the places of the rules, in order', async () => {
  const places = async (authOptions) => {
    const { auth, mcp } = await pair({ auth: authOptions });
    return { auth, mcp, result: await discover(mcp.url, { fetchImpl: loopbackFetch }) };
  };
  const tenant = ['/.well-known/oauth-authorization-server/tenant1', '/.well-known/openid-configuration/tenant1', '/tenant1/.well-known/openid-configuration'];
  let { auth, mcp, result } = await places({ path: '/tenant1', metadataPaths: [] });
  assert.deepEqual(result, { error: NOT_READ });
  assert.deepEqual(auth.log.map((entry) => entry.path), tenant);
  for (const [at, place] of tenant.entries()) {
    ({ auth, mcp, result } = await places({ path: '/tenant1', metadataPaths: [place] }));
    assert.deepEqual(result, found(mcp, auth));
    assert.deepEqual(auth.log.map((entry) => entry.path), tenant.slice(0, at + 1));
  }
  // The / at the end of an issuer's path is left out of the places.
  ({ auth, mcp, result } = await places({ path: '/tenant1/', metadataPaths: [tenant[1]] }));
  assert.deepEqual(result, found(mcp, auth));
  assert.equal(result.issuer, `${auth.base}/tenant1/`);
  const root = ['/.well-known/oauth-authorization-server', '/.well-known/openid-configuration'];
  ({ auth, mcp, result } = await places({ metadataPaths: [] }));
  assert.deepEqual(result, { error: NOT_READ });
  assert.deepEqual(auth.log.map((entry) => entry.path), root);
  ({ auth, mcp, result } = await places({ metadataPaths: [root[1]] }));
  assert.deepEqual(result, found(mcp, auth));
});

test('no request of the login follows a redirect', async () => {
  for (const status of [307, 304]) {
    const { auth, mcp } = await pair({ oauth: { metadataStatus: status } });
    assert.deepEqual(await discover(mcp.url, { fetchImpl: loopbackFetch }), { error: REDIRECT });
    assert.ok(!mcp.requests().some((request) => request.path === '/elsewhere'));
    assert.deepEqual(auth.log, []);
  }
  const { auth, mcp } = await pair({ auth: { metadataStatus: 307 } });
  assert.deepEqual(await discover(mcp.url, { fetchImpl: loopbackFetch }), { error: REDIRECT });
  assert.deepEqual(auth.log.map((entry) => entry.path), ['/.well-known/oauth-authorization-server']);
  // A redirect of step 1, and of a POST.
  const moving = await mcpServer({ redirect: true });
  assert.deepEqual(await discover(moving.url, { fetchImpl: loopbackFetch }), { error: REDIRECT });
  assert.deepEqual(await askJson(moving.url, { method: 'POST', json: { jsonrpc: '2.0', id: 1, method: 'tools/list' }, fetchImpl: loopbackFetch }), { error: REDIRECT });
  assert.deepEqual(moving.requests().map((request) => `${request.method} ${request.path}`), ['POST /mcp', 'POST /mcp']);
});

test('plain http is found, not refused', async () => {
  for (const text of ['https://auth.example.com', 'http://auth.example.com/token', 'http://127.0.0.1:9', 'http://[::1]:9', 'https://auth.example.com/authorize?team=1']) {
    assert.equal(loginUrlProblem(text), null, text);
  }
  for (const text of ['ftp://auth.example.com', 'https://user@auth.example.com', 'https://:pw@auth.example.com', 'https://auth.example.com/#x', 'https://auth.example.com/#', 'not a url', '/token', undefined, 42]) {
    assert.equal(loginUrlProblem(text), NOT_HTTP, String(text));
  }
  // An address the metadata names is checked before it is asked or kept.
  const { auth, mcp } = await pair({ auth: { metadata: { token_endpoint: 'ftp://auth.example.com/token' } } });
  const { urls, fetchImpl } = recorder();
  assert.deepEqual(await discover(mcp.url, { fetchImpl }), { error: NOT_HTTP });
  assert.ok(!urls.some((url) => url.includes('auth.example.com')));
  for (const metadata of [{ authorization_endpoint: 'not a url' }, { registration_endpoint: 'https://user@auth.example.com/register' }, { revocation_endpoint: 42 }]) {
    auth.options.metadata = metadata;
    assert.deepEqual(await discover(mcp.url, { fetchImpl: loopbackFetch }), { error: NOT_HTTP });
  }
  // The authorization server named must be an address too, and it is not asked.
  mcp.options.oauth.resourceMetadata = { authorization_servers: ['ftp://auth.example.com'] };
  const second = recorder();
  assert.deepEqual(await discover(mcp.url, { fetchImpl: second.fetchImpl }), { error: NOT_HTTP });
  assert.equal(second.urls.length, 2);
  // The plain http hosts, each once and in order; this machine is not one of them unless localHosts says so.
  const addresses = ['http://auth.example.com/token', 'http://auth.example.com/authorize', 'https://mcp.example.com/mcp', 'http://127.0.0.1:9/x', 'http://localhost:9', null];
  assert.deepEqual(plainLoginHosts(addresses), ['auth.example.com']);
  assert.deepEqual(plainLoginHosts(addresses, []), ['auth.example.com', '127.0.0.1', 'localhost']);
  assert.deepEqual(plainLoginHosts(['http://[::1]:9/token', 'not a url', undefined, 'http://192.0.2.7/token']), ['192.0.2.7']);
});

test('a registration and a revocation address may be left out; the two others may not', async () => {
  const { auth, mcp } = await pair({ auth: { metadata: { registration_endpoint: undefined, revocation_endpoint: null } } });
  const result = await discover(mcp.url, { fetchImpl: loopbackFetch });
  assert.deepEqual(result.endpoints, {
    authorization: `${auth.base}/authorize`, token: `${auth.base}/token`, registration: null, revocation: null,
  });
  for (const metadata of [{ authorization_endpoint: undefined }, { token_endpoint: null }]) {
    auth.options.metadata = metadata;
    assert.deepEqual(await discover(mcp.url, { fetchImpl: loopbackFetch }), { error: UNUSABLE });
  }
});

test('an address of the metadata is at most 2,048 characters long, required or optional', async () => {
  const { auth, mcp } = await pair();
  // An address of exactly length characters on the authorization server.
  const sized = (at, length) => {
    const start = `${auth.base}/${at}?pad=`;
    return `${start}${'a'.repeat(length - start.length)}`;
  };
  for (const [key, name, at] of [['authorization_endpoint', 'authorization', 'authorize'], ['revocation_endpoint', 'revocation', 'revoke']]) {
    const longest = sized(at, 2048);
    assert.equal(longest.length, 2048);
    auth.options.metadata = { [key]: longest };
    assert.equal((await discover(mcp.url, { fetchImpl: loopbackFetch })).endpoints[name], longest, key);
    auth.options.metadata = { [key]: sized(at, 2049) };
    assert.deepEqual(await discover(mcp.url, { fetchImpl: loopbackFetch }), { error: UNUSABLE }, key);
  }
});

test('the list of authorization servers must be a list of texts that is not empty; the first is the issuer', async () => {
  const { auth, mcp } = await pair();
  for (const servers of [[], [42], [auth.issuer, 42], 'one', undefined]) {
    mcp.options.oauth.resourceMetadata = { authorization_servers: servers };
    assert.deepEqual(await discover(mcp.url, { fetchImpl: loopbackFetch }), { error: UNUSABLE });
  }
  mcp.options.oauth.resourceMetadata = { authorization_servers: [auth.issuer, 'https://auth.example.com'] };
  const { urls, fetchImpl } = recorder();
  assert.deepEqual(await discover(mcp.url, { fetchImpl }), found(mcp, auth));
  assert.ok(!urls.some((url) => url.includes('auth.example.com')));
});

test('the scopes: from the 401, from the two documents, and issInAnswer', async () => {
  const { auth, mcp } = await pair({
    auth: { scopes: ['user:read', 'offline_access'], iss: false },
    oauth: { challenge: { scope: 'dns.read  dns.write' }, resourceMetadata: { scopes_supported: ['user:read', 'dns.read'] } },
  });
  const result = await discover(mcp.url, { fetchImpl: loopbackFetch });
  assert.deepEqual(result, found(mcp, auth, {
    issInAnswer: false, askedScopes: ['dns.read', 'dns.write'], listedScopes: ['user:read', 'dns.read'], serverScopes: ['user:read', 'offline_access'],
  }));
  // A scope of only spaces, a list that is not a list, and names that break the rule are none.
  mcp.options.oauth.challenge = { scope: '  ' };
  mcp.options.oauth.resourceMetadata = { scopes_supported: 'user:read' };
  auth.options.metadata = { scopes_supported: ['', 'x y', 7, 'a\\b', 'q"q', 'a'.repeat(129)], authorization_response_iss_parameter_supported: 'yes' };
  const none = await discover(mcp.url, { fetchImpl: loopbackFetch });
  assert.deepEqual([none.askedScopes, none.listedScopes, none.serverScopes, none.issInAnswer], [null, null, null, false]);
  // Only names of the rule are kept, each once and in order, at most 64.
  const pointer = `${mcp.base}${RESOURCE_METADATA_PATH}`;
  mcp.options.oauth.challenge = { raw: `Bearer resource_metadata="${pointer}", scope="a\tb c\\"d dns.read  user:read dns.read"` };
  const many = Array.from({ length: 70 }, (_, n) => `s${n}`);
  mcp.options.oauth.resourceMetadata = { scopes_supported: ['', 'x y', 'user:read', 'user:read', 7, 'a'.repeat(128), 'a'.repeat(129)] };
  auth.options.metadata = { scopes_supported: many };
  const kept = await discover(mcp.url, { fetchImpl: loopbackFetch });
  assert.deepEqual(kept.askedScopes, ['dns.read', 'user:read']);
  assert.deepEqual(kept.listedScopes, ['user:read', 'a'.repeat(128)]);
  assert.deepEqual(kept.serverScopes, many.slice(0, 64));
});

test('scopesFor: the target first, then the 401, then the metadata, then none; offline_access once when the issuer lists it', () => {
  const all = { askedScopes: ['dns.read'], listedScopes: ['user:read'], serverScopes: null };
  assert.deepEqual(scopesFor({ scopes: ['account:read'] }, all), ['account:read']);
  assert.deepEqual(scopesFor({}, all), ['dns.read']);
  assert.deepEqual(scopesFor({}, { ...all, askedScopes: null }), ['user:read']);
  assert.deepEqual(scopesFor({}, { askedScopes: null, listedScopes: null, serverScopes: null }), []);
  const offline = { askedScopes: null, listedScopes: null, serverScopes: ['user:read', 'offline_access'] };
  assert.deepEqual(scopesFor({}, offline), ['offline_access']);
  assert.deepEqual(scopesFor({ scopes: ['user:read'] }, offline), ['user:read', 'offline_access']);
  assert.deepEqual(scopesFor({ scopes: ['offline_access', 'user:read'] }, offline), ['offline_access', 'user:read']);
  assert.deepEqual(scopesFor({}, { ...offline, serverScopes: ['user:read'] }), []);
  // Each name once, also when the target's list repeats one.
  assert.deepEqual(scopesFor({ scopes: ['user:read', 'user:read'] }, offline), ['user:read', 'offline_access']);
  // The rule of a scope name: printable ASCII but the space, the double quote and the backslash; 1 to 128 characters.
  for (const name of ['user:read', 'offline_access', '!', '~'.repeat(128)]) assert.ok(SCOPE_RE.test(name), name);
  for (const name of ['', 'a b', 'a"b', 'a\\b', 'a\tb', 'caf\u00e9', 'x'.repeat(129)]) assert.ok(!SCOPE_RE.test(name), name);
  // The target's list is never changed.
  const target = { scopes: ['user:read'] };
  scopesFor(target, offline);
  assert.deepEqual(target.scopes, ['user:read']);
});

test('parseChallenge reads a Bearer challenge', () => {
  assert.deepEqual(parseChallenge('Bearer error="insufficient_scope", scope="dns.read dns.write"'), { error: 'insufficient_scope', scope: 'dns.read dns.write', resourceMetadata: null });
  assert.equal(parseChallenge('Basic realm="x"'), null);
  assert.equal(parseChallenge('Bearerish x="1"'), null);
  assert.equal(parseChallenge(null), null);
  assert.deepEqual(parseChallenge('Bearer'), { error: null, scope: null, resourceMetadata: null });
  assert.deepEqual(parseChallenge('bearer error=invalid_token,resource_metadata="https://mcp.example.com/.well-known/oauth-protected-resource"'), {
    error: 'invalid_token', scope: null, resourceMetadata: 'https://mcp.example.com/.well-known/oauth-protected-resource',
  });
  assert.deepEqual(parseChallenge('Bearer realm="say \\"hi\\" \\\\ there" , scope="user:read"'), { error: null, scope: 'user:read', resourceMetadata: null });
  assert.deepEqual(parseChallenge('Bearer scope="a\\"b", Basic realm="x"'), { error: null, scope: 'a"b', resourceMetadata: null });
});

test('parseChallenge reads the header as a list of challenges and takes the first Bearer one', () => {
  const pointer = 'https://mcp.example.com/.well-known/oauth-protected-resource/mcp';
  const want = { error: null, scope: 'a b', resourceMetadata: pointer };
  assert.deepEqual(parseChallenge(`Basic realm="x", Bearer scope="a b", resource_metadata="${pointer}"`), want);
  assert.deepEqual(parseChallenge(`Bearer scope="a b", resource_metadata="${pointer}", Basic realm="x"`), want);
  assert.deepEqual(parseChallenge(`Basic dXNlcjpwYXNz==, Bearer scope="a b", resource_metadata="${pointer}"`), want);
  // Two headers, which fetch joins with a comma: the first Bearer challenge only.
  assert.deepEqual(parseChallenge(`Bearer resource_metadata="${pointer}", scope="a b", Bearer scope="other", error="invalid_token"`), want);
  // An empty item of the list is passed over.
  assert.deepEqual(parseChallenge('Bearer error="x",, scope="y" ,,'), { error: 'x', scope: 'y', resourceMetadata: null });
  // A quoted value may hold a comma and an escaped quote.
  assert.deepEqual(parseChallenge('Bearer scope="a,b", error="say \\"no\\", now"'), { error: 'say "no", now', scope: 'a,b', resourceMetadata: null });
  // A parameter given twice: the first value wins.
  assert.deepEqual(parseChallenge('Bearer scope="first", SCOPE="second"'), { error: null, scope: 'first', resourceMetadata: null });
  // A quote that is never closed ends the reading; what came before it is kept.
  assert.deepEqual(parseChallenge('Bearer error="x", scope="a b'), { error: 'x', scope: null, resourceMetadata: null });
  // A part that is neither a parameter nor a scheme is passed over up to the next comma.
  assert.deepEqual(parseChallenge('Basic ===, Bearer @@ x, error="y"'), { error: 'y', scope: null, resourceMetadata: null });
});

test('parseChallenge stays fast on a header of 200,000 characters', () => {
  const size = 200000;
  for (const header of [
    `Basic realm="x", ${'a=b, '.repeat(size / 5)}Bearer scope="s"`,
    `Bearer scope="${'x'.repeat(size)}"`,
    `Bearer scope="${'\\"'.repeat(size / 2)}`,
    `Bearer x=${'"a'.repeat(size / 2)}`,
    `${'Basic '.repeat(size / 6)}Bearer scope="s"`,
    ',,'.repeat(size / 2),
    `Bearer ${'="'.repeat(size / 2)}`,
    `Bearer ${'a'.repeat(size)}`,
  ]) {
    const started = process.hrtime.bigint();
    parseChallenge(header);
    const ms = Number(process.hrtime.bigint() - started) / 1e6;
    assert.ok(ms < 1000, `${header.slice(0, 20)}: ${ms} ms`);
  }
  assert.deepEqual(parseChallenge(`Basic realm="x", ${'a=b, '.repeat(size / 5)}Bearer scope="s"`), { error: null, scope: 's', resourceMetadata: null });
});

test('an answer that is too large, one that is not a JSON object, and a server out of reach each give their text', async () => {
  // Through discover.
  const big = JSON.stringify({ issuer: 'x', pad: 'x'.repeat(2 * 1024 * 1024) });
  for (const metadataRaw of [big, 'not json', '[1, 2]', '']) {
    const { mcp } = await pair({ auth: { metadataRaw } });
    assert.deepEqual(await discover(mcp.url, { fetchImpl: loopbackFetch }), { error: UNUSABLE });
    const resource = await pair({ oauth: { metadataRaw } });
    assert.deepEqual(await discover(resource.mcp.url, { fetchImpl: loopbackFetch }), { error: UNUSABLE });
  }
  // A server that closes every connection at once.
  const closing = await rawServer((req) => req.socket.destroy());
  const closed = { error: UNREACHABLE, reason: 'the connection was closed by the other side' };
  assert.deepEqual(await discover(`${closing}/mcp`, { fetchImpl: loopbackFetch }), closed);
  assert.deepEqual(await askJson(`${closing}/token`, { method: 'POST', form: { a: '1' }, fetchImpl: loopbackFetch }), closed);
  // A refused connection, as fetch reports it.
  const refusing = async () => {
    throw new TypeError('fetch failed', { cause: Object.assign(new Error('connect ECONNREFUSED 192.0.2.1:443'), { code: 'ECONNREFUSED' }) });
  };
  assert.deepEqual(await discover('https://mcp.example.com/mcp', { fetchImpl: refusing }), { error: UNREACHABLE, reason: 'the connection was refused' });
  // Through askJson: too large or not an object is body null, the status kept.
  const at = await rawServer((req, res) => {
    const sizes = { '/big': MAX_LOGIN_ANSWER_BYTES + 1, '/edge': MAX_LOGIN_ANSWER_BYTES };
    if (req.url === '/empty') {
      res.writeHead(204);
      res.end();
    } else if (req.url === '/cut') {
      res.writeHead(200, { 'content-type': 'application/json', 'content-length': '100' });
      res.write('{"a": ');
      setTimeout(() => res.destroy(), 20);
    } else {
      const pad = sizes[req.url] - '{"p":""}'.length;
      res.writeHead(500, { 'content-type': 'application/json' });
      res.end(`{"p":"${'x'.repeat(pad)}"}`);
    }
  });
  const large = await askJson(`${at}/big`, { fetchImpl: loopbackFetch });
  assert.deepEqual([large.status, large.body], [500, null]);
  const edge = await askJson(`${at}/edge`, { fetchImpl: loopbackFetch });
  assert.deepEqual([edge.status, edge.body.p.length], [500, MAX_LOGIN_ANSWER_BYTES - 8]);
  const empty = await askJson(`${at}/empty`, { fetchImpl: loopbackFetch });
  assert.deepEqual([empty.status, empty.body], [204, null]);
  const cut = await askJson(`${at}/cut`, { fetchImpl: loopbackFetch });
  assert.equal(cut.error, UNREACHABLE);
  assert.ok(Object.keys(cut).every((name) => ['error', 'reason'].includes(name)));
});

test('askJson sends a form or JSON, never follows, stops with the signal, and gives the headers', async () => {
  const auth = await authServer();
  const form = await askJson(`${auth.base}/token`, { method: 'POST', form: { grant_type: 'refresh_token', refresh_token: 'rt-made-up' }, fetchImpl: loopbackFetch });
  assert.deepEqual([form.status, form.body], [400, { error: 'invalid_grant' }]);
  assert.equal(form.headers.get('cache-control'), 'no-store');
  const sent = auth.log.at(-1);
  assert.equal(sent.headers['content-type'], 'application/x-www-form-urlencoded');
  assert.equal(sent.headers.accept, 'application/json');
  assert.deepEqual(sent.form, { grant_type: 'refresh_token', refresh_token: 'rt-made-up' });
  const json = await askJson(`${auth.base}/register`, {
    method: 'POST', json: { redirect_uris: ['http://127.0.0.1:9/callback'] }, headers: { 'x-made-up': 'yes' }, fetchImpl: loopbackFetch,
  });
  assert.equal(json.status, 201);
  assert.match(json.body.client_id, /^client-/);
  assert.equal(auth.log.at(-1).headers['content-type'], 'application/json');
  assert.equal(auth.log.at(-1).headers['x-made-up'], 'yes');
  // A stop of the caller ends the wait, and a fetch that throws is out of reach without a reason.
  const hanging = await rawServer(() => {});
  const stop = new AbortController();
  const waiting = askJson(`${hanging}/x`, { fetchImpl: loopbackFetch, signal: stop.signal });
  stop.abort();
  assert.deepEqual(await waiting, { error: UNREACHABLE });
  assert.deepEqual(await askJson('https://auth.example.com/token', { fetchImpl: loopbackFetch }), { error: UNREACHABLE });
  await assert.rejects(loopbackFetch('https://auth.example.com/token'), /loopbackFetch asks 127\.0\.0\.1 only, not auth\.example\.com/);
});

test('the time limit of a request ends a server that sends nothing, stops after the head, or sends a byte now and then', async () => {
  const trickles = new Set();
  closers.push(() => trickles.forEach(clearInterval));
  const base = await rawServer((req, res) => {
    if (req.url === '/head') {
      res.writeHead(200, { 'content-type': 'application/json' });
      res.flushHeaders();
    } else if (req.url === '/trickle') {
      res.writeHead(200, { 'content-type': 'application/json' });
      res.write('{');
      const timer = setInterval(() => res.write(' '), 20);
      trickles.add(timer);
      res.on('close', () => clearInterval(timer));
    }
  });
  for (const path of ['/nothing', '/head', '/trickle']) {
    const started = Date.now();
    assert.deepEqual(await askJson(`${base}${path}`, { fetchImpl: loopbackFetch, timeoutMs: 200 }), { error: UNREACHABLE }, path);
    const took = Date.now() - started;
    assert.ok(took >= 150 && took < 5000, `${path}: ${took} ms`);
  }
});

test('loopbackFetch never follows a redirect past its guard', async () => {
  // /landed answers, so a fetch that followed the redirect to localhost would get there.
  const seen = [];
  const base = await rawServer((req, res) => {
    seen.push(req.url);
    if (req.url === '/landed') res.writeHead(200);
    else res.writeHead(302, { location: `http://localhost:${req.socket.localPort}/landed` });
    res.end();
  });
  await assert.rejects(loopbackFetch(`${base}/away`));
  await assert.rejects(loopbackFetch(`${base}/away`, { redirect: 'follow' }));
  assert.deepEqual(seen, ['/away', '/away']);
  const manual = await loopbackFetch(`${base}/away`, { redirect: 'manual' });
  assert.equal(manual.status, 302);
  assert.equal(manual.headers.get('location'), `http://localhost:${new URL(base).port}/landed`);
});

// The stand-ins themselves: what the later tasks of the login build on.

// A loopback callback that keeps each address it is called at and answers 200.
async function callback() {
  const calls = [];
  const base = await rawServer((req, res) => {
    calls.push(req.url);
    res.writeHead(200, { 'content-type': 'text/plain' });
    res.end('done');
  });
  return { redirect: `${base}/callback`, calls };
}

const pkce = () => {
  const verifier = crypto.randomBytes(32).toString('base64url');
  return { verifier, challenge: crypto.createHash('sha256').update(verifier).digest('base64url') };
};

async function register(auth, redirect) {
  const answer = await askJson(`${auth.base}/register`, { method: 'POST', json: { redirect_uris: [redirect] }, fetchImpl: loopbackFetch });
  return answer.body;
}

function authorizeAddress(auth, client, redirect, challenge, more = {}) {
  const address = new URL(`${auth.base}/authorize`);
  const query = {
    response_type: 'code', client_id: client, redirect_uri: redirect, code_challenge: challenge, code_challenge_method: 'S256', state: 'st-made-up', resource: 'https://mcp.example.com/mcp', scope: 'user:read', ...more,
  };
  for (const [name, value] of Object.entries(query)) address.searchParams.set(name, value);
  return address.href;
}

test('the stand-in of the authorization server: register, authorize, the code, the renewals, the refusals and the revocation', async () => {
  const auth = await authServer({ clientSecret: true });
  const back = await callback();
  const client = await register(auth, back.redirect);
  assert.match(client.client_secret, /^cs-/);
  const { verifier, challenge } = pkce();
  const played = await playUser(authorizeAddress(auth, client.client_id, back.redirect, challenge));
  assert.deepEqual([played.authorizeStatus, played.status, played.body], [302, 200, 'done']);
  const answer = new URL(played.location);
  assert.equal(`${answer.origin}${answer.pathname}`, back.redirect);
  assert.equal(answer.searchParams.get('state'), 'st-made-up');
  assert.equal(answer.searchParams.get('iss'), auth.issuer);
  assert.deepEqual(back.calls, [`/callback${answer.search}`]);
  const code = answer.searchParams.get('code');
  const trade = (more) => askJson(`${auth.base}/token`, {
    method: 'POST',
    form: {
      grant_type: 'authorization_code', code, client_id: client.client_id, redirect_uri: back.redirect, code_verifier: verifier, resource: 'https://mcp.example.com/mcp', ...more,
    },
    fetchImpl: loopbackFetch,
  });
  // A wrong proof spends the code.
  assert.deepEqual((await trade({ code_verifier: 'wrong' })).body, { error: 'invalid_grant' });
  assert.deepEqual((await trade()).body, { error: 'invalid_grant' });
  // A new code, traded once, with its proof.
  const again = new URL((await playUser(authorizeAddress(auth, client.client_id, back.redirect, challenge))).location);
  const tokens = await askJson(`${auth.base}/token`, {
    method: 'POST',
    form: {
      grant_type: 'authorization_code', code: again.searchParams.get('code'), client_id: client.client_id, redirect_uri: back.redirect, code_verifier: verifier, resource: 'https://mcp.example.com/mcp',
    },
    fetchImpl: loopbackFetch,
  });
  assert.equal(tokens.status, 200);
  assert.deepEqual(Object.keys(tokens.body).sort(), ['access_token', 'expires_in', 'refresh_token', 'scope', 'token_type']);
  assert.deepEqual([tokens.body.token_type, tokens.body.expires_in, tokens.body.scope], ['Bearer', 3600, 'user:read']);
  // A renewal gives a new refresh token, and the old one is no longer taken.
  const renew = (refreshToken) => askJson(`${auth.base}/token`, {
    method: 'POST', form: { grant_type: 'refresh_token', refresh_token: refreshToken, client_id: client.client_id }, fetchImpl: loopbackFetch,
  });
  const renewed = await renew(tokens.body.refresh_token);
  assert.equal(renewed.status, 200);
  assert.notEqual(renewed.body.refresh_token, tokens.body.refresh_token);
  assert.equal((await renew(tokens.body.refresh_token)).status, 400);
  assert.deepEqual(auth.issued(), [client.client_secret, tokens.body.access_token, tokens.body.refresh_token, renewed.body.access_token, renewed.body.refresh_token]);
  // refuse, tokenStatus, expiresIn null.
  auth.options.refuse = true;
  assert.deepEqual((await renew(renewed.body.refresh_token)).body, { error: 'invalid_grant' });
  auth.options.refuse = false;
  auth.options.tokenStatus = 503;
  assert.equal((await renew(renewed.body.refresh_token)).status, 503);
  delete auth.options.tokenStatus;
  auth.options.expiresIn = null;
  const lasting = await renew(renewed.body.refresh_token);
  assert.equal(lasting.body.expires_in, undefined);
  // The revocation: the refresh token named is no longer taken.
  const revoked = await askJson(`${auth.base}/revoke`, { method: 'POST', form: { token: lasting.body.refresh_token }, fetchImpl: loopbackFetch });
  assert.equal(revoked.status, 200);
  assert.equal((await renew(lasting.body.refresh_token)).status, 400);
  assert.deepEqual(auth.log.filter((entry) => entry.path === '/revoke').map((entry) => entry.form), [{ token: lasting.body.refresh_token }]);
  assert.equal((await askJson(`${auth.base}/token`, { method: 'POST', form: { grant_type: 'password' }, fetchImpl: loopbackFetch })).status, 400);
});

test('the stand-in of the authorization server: an unknown client, an error, no iss, a refused registration and a change of the answer', async () => {
  const auth = await authServer({ iss: false });
  const back = await callback();
  const client = await register(auth, back.redirect);
  assert.equal(client.client_secret, undefined);
  const { challenge } = pkce();
  const unknown = await playUser(authorizeAddress(auth, 'client-made-up', back.redirect, challenge));
  assert.deepEqual([unknown.authorizeStatus, unknown.status, unknown.body], [400, null, null]);
  const otherRedirect = await playUser(authorizeAddress(auth, client.client_id, 'http://127.0.0.1:9/other', challenge));
  assert.equal(otherRedirect.authorizeStatus, 400);
  const plain = new URL((await playUser(authorizeAddress(auth, client.client_id, back.redirect, challenge))).location);
  assert.equal(plain.searchParams.get('iss'), null);
  auth.options.authorizeError = 'access_denied';
  const denied = new URL((await playUser(authorizeAddress(auth, client.client_id, back.redirect, challenge))).location);
  assert.deepEqual([denied.searchParams.get('error'), denied.searchParams.get('code'), denied.searchParams.get('state')], ['access_denied', null, 'st-made-up']);
  // change alters the address the user is sent back to, in place or by giving another.
  await playUser(authorizeAddress(auth, client.client_id, back.redirect, challenge), {
    change: (url) => {
      url.searchParams.set('state', 'other');
    },
  });
  await playUser(authorizeAddress(auth, client.client_id, back.redirect, challenge), { change: (url) => `${url.origin}/wrong${url.search}` });
  assert.match(back.calls.at(-2), /[?&]state=other(&|$)/);
  assert.match(back.calls.at(-1), /^\/wrong\?/);
  auth.options.registerStatus = 403;
  const refused = await askJson(`${auth.base}/register`, { method: 'POST', json: { redirect_uris: [back.redirect] }, fetchImpl: loopbackFetch });
  assert.deepEqual([refused.status, refused.body], [403, { error: 'invalid_client_metadata' }]);
  const nothing = await askJson(`${auth.base}/nothing`, { fetchImpl: loopbackFetch });
  assert.deepEqual([nothing.status, nothing.body], [404, null]);
  // delayMs holds the answer of /token.
  auth.options.delayMs = 50;
  const started = Date.now();
  await askJson(`${auth.base}/token`, { method: 'POST', form: { grant_type: 'password' }, fetchImpl: loopbackFetch });
  assert.ok(Date.now() - started >= 40);
});

test('the OAuth mode of the MCP stand-in: a token that accept takes goes through; others get 401 or 403', async () => {
  const mcp = await mcpServer({ oauth: { authServer: 'https://auth.example.com', accept: (token) => ({ 'at-good': 'ok', 'at-narrow': 'insufficient_scope' })[token] ?? 'refused', challenge: { scope: 'dns.read' } } });
  const ask = (token) => askJson(mcp.url, {
    method: 'POST',
    json: { jsonrpc: '2.0', id: 1, method: 'server/discover', params: { _meta: { 'io.modelcontextprotocol/protocolVersion': MODERN } } },
    headers: {
      accept: 'application/json, text/event-stream', 'mcp-protocol-version': MODERN, 'mcp-method': 'server/discover', ...(token ? { authorization: `Bearer ${token}` } : {}),
    },
    fetchImpl: loopbackFetch,
  });
  const good = await ask('at-good');
  assert.equal(good.status, 200);
  assert.deepEqual(good.body.result.supportedVersions, [MODERN]);
  const pointer = `${mcp.base}${RESOURCE_METADATA_PATH}`;
  const none = await ask(null);
  assert.equal(none.status, 401);
  assert.equal(none.headers.get('www-authenticate'), `Bearer resource_metadata="${pointer}", scope="dns.read"`);
  const wrong = await ask('at-wrong');
  assert.equal(wrong.status, 401);
  assert.equal(wrong.headers.get('www-authenticate'), `Bearer error="invalid_token", resource_metadata="${pointer}", scope="dns.read"`);
  const narrow = await ask('at-narrow');
  assert.equal(narrow.status, 403);
  assert.deepEqual(parseChallenge(narrow.headers.get('www-authenticate')), { error: 'insufficient_scope', scope: 'dns.read', resourceMetadata: pointer });
  mcp.options.oauth.challenge = { resourceMetadata: null };
  assert.equal((await ask(null)).headers.get('www-authenticate'), 'Bearer');
  const metadata = await askJson(pointer, { fetchImpl: loopbackFetch });
  assert.deepEqual(metadata.body, { resource: mcp.url, authorization_servers: ['https://auth.example.com'] });
  const missing = await askJson(`${mcp.base}/other`, { fetchImpl: loopbackFetch });
  assert.deepEqual([missing.status, missing.body], [404, null]);
});
