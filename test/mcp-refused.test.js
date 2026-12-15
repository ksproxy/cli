import test, { afterEach } from 'node:test';
import assert from 'node:assert/strict';
import mcp, {
  REFUSED_REASONS, limits, refusedText,
} from '../src/kinds/mcp/index.js';
import { LOGIN_ENDED } from '../src/kinds/mcp/login.js';
import { validateInventory } from '../src/inventory.js';
import { checkKind } from './kind-contract.js';
import { KINDS } from '../src/kinds/index.js';
import { startHttpStandIn } from './fixtures/mcp-server.js';
import { waitFor } from './start-helpers.js';

// A credential refused while start runs, in the mcp kind itself: a remote server with a token or basic login that
// answers 401 after the open. The server is the HTTP stand-in on 127.0.0.1; the target is named cloudflare, as in the
// design. The browser login (oauth) has its cases in test/mcp-oauth-start.test.js, with the helpers of its logins.

const GOOD = 'good-value';
const TOKEN_VARIABLE = 'CF_API_TOKEN';
const USER_VARIABLE = 'CF_USER';
const TOKEN_REFUSED = 'the server refused the token';
const REFUSED = 'the target cloudflare is not available: its login must be renewed by the owner';
const UNREACHED = 'the MCP server could not be reached; the reason is in the start terminal';
const LIMIT = { timeout: 30000 };

// tool_1 declares standIn, so that a call can steer the answer of the stand-in.
const TOOLS = [{ name: 'tool_1', inputSchema: { type: 'object', properties: { key: { type: 'string' }, standIn: { type: 'object' } } } }];
const saved = { ...limits };
const opens = [];
const servers = [];

afterEach(async () => {
  Object.assign(limits, saved);
  for (const opened of opens.splice(0)) await mcp.close(opened);
  for (const server of servers.splice(0)) await server.close();
});

// A stand-in that takes the bearer token good-value until refusing is set, and answers 403 insufficient_scope while
// lacking is set. Any other options go to the stand-in.
async function serve(options = {}) {
  const state = { refusing: false, lacking: false };
  const accept = (token) => {
    if (token !== GOOD || state.refusing) return 'refused';
    return state.lacking ? 'insufficient_scope' : 'ok';
  };
  const server = await startHttpStandIn({ tools: TOOLS, oauth: { authServer: 'http://127.0.0.1:9', accept }, ...options });
  servers.push(server);
  return { server, state };
}

// A stand-in without the login mode: it takes any request, and options.status answers every later one.
async function servePlain(options = {}) {
  const server = await startHttpStandIn({ tools: TOOLS, ...options });
  servers.push(server);
  return server;
}

function remote(url, login = { login: 'token', tokenEnv: TOKEN_VARIABLE }) {
  return validateInventory({ mcp: [{ name: 'cloudflare', url, allow: ['tool_1'], ...login }] }).mcp[0];
}

const BASIC = { login: 'basic', userEnv: USER_VARIABLE, tokenEnv: TOKEN_VARIABLE };
const SECRETS = { [TOKEN_VARIABLE]: GOOD, [USER_VARIABLE]: 'someone@example.com' };

// The open of the kind as start gives it, with an onRefused that keeps each reason it is told.
async function openTarget(target, { onRefused } = {}) {
  const said = [];
  const refused = [];
  const result = await mcp.open(target, {
    env: {},
    secrets: SECRETS,
    signal: new AbortController().signal,
    say: (text) => said.push(text),
    onRefused: onRefused ?? ((reason) => refused.push(reason)),
  });
  const opened = result.ok ? { kind: 'mcp', target, ...result.extras } : null;
  if (opened !== null) opens.push(opened);
  return {
    result, said, refused, opened,
  };
}

const call = (opened, { timeoutMs = 10000, args = {} } = {}) => mcp.perform(opened.target, {}, {
  timeoutMs, maxBytes: 100000, signal: new AbortController().signal, input: { tool: 'tool_1', arguments: args }, opened,
});

const failed = (stderr) => ({ exitCode: 1, stdout: '', stderr });
const calls = (server) => server.requests().filter((request) => request.message?.method === 'tools/call');

test('the closed list of reasons, the text for the agent, and refusedReason in the kind contract', () => {
  assert.deepEqual(REFUSED_REASONS, [TOKEN_REFUSED, LOGIN_ENDED, 'the authorization server refused the client id or its secret']);
  assert.equal(LOGIN_ENDED, 'the login ended: log in again');
  assert.ok(Object.isFrozen(REFUSED_REASONS));
  assert.equal(refusedText('cloudflare'), REFUSED);
  assert.equal(typeof mcp.refusedReason, 'function');
  assert.doesNotThrow(() => checkKind(mcp, KINDS));
});

test('the call that meets the refusal gets the fixed text: a token login', LIMIT, async () => {
  const { server, state } = await serve();
  const { result, said, refused, opened } = await openTarget(remote(server.url));
  assert.equal(result.ok, true);
  assert.equal(mcp.refusedReason(opened), null);
  assert.equal((await call(opened)).exitCode, 0);
  state.refusing = true;
  const answer = await call(opened);
  assert.deepEqual(answer, failed(REFUSED));
  assert.equal(opened.live.refused, TOKEN_REFUSED);
  assert.equal(mcp.refusedReason(opened), TOKEN_REFUSED);
  assert.equal(mcp.downMessage(opened.target, 'down', opened), TOKEN_REFUSED);
  assert.deepEqual(refused, [TOKEN_REFUSED]);
  // Every later call gets the same text without a request, and onRefused is not told again.
  const before = server.requests().length;
  assert.deepEqual(await call(opened), failed(REFUSED));
  assert.equal(server.requests().length, before);
  assert.deepEqual(refused, [TOKEN_REFUSED]);
  // No reason, line or answer holds the token or the name of its variable.
  const texts = JSON.stringify([answer, said, refused, mcp.refusedReason(opened), mcp.downMessage(opened.target, 'down', opened)]);
  for (const never of [GOOD, TOKEN_VARIABLE]) assert.ok(!texts.includes(never), never);
});

test('the call that meets the refusal gets the fixed text: a basic login', LIMIT, async () => {
  const server = await servePlain();
  const { refused, opened } = await openTarget(remote(server.url, BASIC));
  assert.equal((await call(opened)).exitCode, 0);
  server.options.status = 401;
  assert.deepEqual(await call(opened), failed(REFUSED));
  assert.equal(opened.live.refused, TOKEN_REFUSED);
  assert.deepEqual(refused, [TOKEN_REFUSED]);
});

test('only a 401 after the open is a refusal: a 401 at the open is skipped as today, and onRefused is not told', LIMIT, async () => {
  const { server, state } = await serve();
  state.refusing = true;
  for (const login of [undefined, BASIC]) {
    const target = login === undefined ? remote(server.url) : remote(server.url, login);
    const { result, said, refused } = await openTarget(target);
    assert.deepEqual(result, { ok: false, error: UNREACHED });
    assert.match(said.at(-1), /^the MCP server failed: the MCP server answered (server\/discover|initialize) with HTTP 401/);
    assert.deepEqual(refused, []);
  }
});

test('only a 401 after the open is a refusal: 500, 429, 403 and no answer keep their answers, and nothing is refused', LIMIT, async () => {
  const { server, state } = await serve();
  const { refused, opened } = await openTarget(remote(server.url));
  server.options.status = 500;
  assert.deepEqual(await call(opened), failed('the MCP server answered HTTP 500'));
  server.options.status = 429;
  server.options.retryAfter = '30';
  assert.deepEqual(await call(opened), failed('the MCP server answered HTTP 429, retry after 30 seconds'));
  delete server.options.status;
  delete server.options.retryAfter;
  // A 403 with insufficient_scope names the scopes only for a browser login: a token login gets the status.
  state.lacking = true;
  server.options.oauth.challenge = { scope: 'dns.read' };
  assert.deepEqual(await call(opened), failed('the MCP server answered HTTP 403'));
  state.lacking = false;
  server.options.hang = ['tools/call'];
  const late = await call(opened, { timeoutMs: 300 });
  assert.equal(late.timedOut, true);
  assert.equal(late.stderr, 'the MCP server did not answer within 0.3 seconds');
  delete server.options.hang;
  assert.equal((await call(opened)).exitCode, 0);
  assert.equal(opened.live.refused, null);
  await server.close();
  const unreached = await call(opened);
  assert.equal(unreached.exitCode, 1);
  assert.match(unreached.stderr, /^the MCP server could not be reached: the connection was (refused|closed by the other side)$/);
  assert.equal(opened.live.refused, null);
  assert.equal(mcp.refusedReason(opened), null);
  assert.deepEqual(refused, []);
});

test('a target without a login is never refused: its 401 keeps the HTTP status, and its ping is down', LIMIT, async () => {
  const server = await servePlain();
  const { refused, opened } = await openTarget(remote(server.url, {}));
  server.options.status = 401;
  assert.deepEqual(await call(opened), failed('the MCP server answered HTTP 401'));
  limits.pingEveryMs = 0;
  assert.equal(await mcp.probe(opened.target, { opened }), 'down');
  assert.equal(mcp.downMessage(opened.target, 'down', opened), 'the MCP server did not answer a ping');
  assert.equal(opened.live.refused, null);
  assert.deepEqual(refused, []);
});

test('the ping: a 401 refuses the target and gives down; then no request is sent, by probe, perform or close', LIMIT, async () => {
  // A legacy server has a session, which close would end with a DELETE.
  const { server, state } = await serve({ era: 'legacy' });
  const { refused, opened } = await openTarget(remote(server.url));
  limits.pingEveryMs = 0;
  assert.equal(await mcp.probe(opened.target, { opened }), 'up');
  state.refusing = true;
  assert.equal(await mcp.probe(opened.target, { opened }), 'down');
  assert.equal(opened.live.refused, TOKEN_REFUSED);
  assert.deepEqual(refused, [TOKEN_REFUSED]);
  const before = server.requests().length;
  assert.equal(await mcp.probe(opened.target, { opened }), 'down');
  assert.deepEqual(await call(opened), failed(REFUSED));
  await mcp.close(opened);
  opens.splice(opens.indexOf(opened), 1);
  assert.deepEqual(server.requests().slice(before), []);
  assert.deepEqual(refused, [TOKEN_REFUSED]);
});

test('close of a target that is not refused still ends its session with a DELETE', LIMIT, async () => {
  const { server } = await serve({ era: 'legacy' });
  const { opened } = await openTarget(remote(server.url));
  await mcp.close(opened);
  opens.splice(opens.indexOf(opened), 1);
  assert.equal(server.requests().at(-1).method, 'DELETE');
});

test('a request on its way when another call meets the refusal is not sent again after it, and its own answer stays', LIMIT, async () => {
  const { server, state } = await serve();
  const { refused, opened } = await openTarget(remote(server.url));
  // A slow call is on its way; another call meets the refusal; the slow one then gets its own answer.
  const slow = call(opened, { args: { standIn: { delayMs: 300, status: 500 } } });
  await waitFor(() => calls(server).length === 1, 5000, 'the slow call to arrive');
  state.refusing = true;
  assert.deepEqual(await call(opened), failed(REFUSED));
  assert.deepEqual(await slow, failed('the MCP server answered HTTP 500'));
  assert.equal(calls(server).length, 2);
  assert.deepEqual(refused, [TOKEN_REFUSED]);
});

test('an onRefused that throws does not change the answer, and the refusal is kept', LIMIT, async () => {
  const { server, state } = await serve();
  let told = 0;
  const { opened } = await openTarget(remote(server.url), {
    onRefused: () => {
      told += 1;
      throw new Error('the core failed');
    },
  });
  state.refusing = true;
  assert.deepEqual(await call(opened), failed(REFUSED));
  assert.equal(opened.live.refused, TOKEN_REFUSED);
  assert.deepEqual(await call(opened), failed(REFUSED));
  assert.equal(told, 1);
});

test('an open without onRefused, as doctor gives it, keeps the refusal all the same', LIMIT, async () => {
  const { server, state } = await serve();
  const target = remote(server.url);
  const result = await mcp.open(target, {
    env: {}, secrets: SECRETS, signal: new AbortController().signal, say: () => {},
  });
  const opened = { kind: 'mcp', target, ...result.extras };
  opens.push(opened);
  state.refusing = true;
  assert.deepEqual(await call(opened), failed(REFUSED));
  assert.equal(opened.live.refused, TOKEN_REFUSED);
});
