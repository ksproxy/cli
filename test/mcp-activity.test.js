import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { connectHttp, connectStdio } from '../src/kinds/engines/mcp-client.js';
import { startHttpStandIn } from './fixtures/mcp-server.js';
import { tempDir } from './temp.js';

// onActivity of the MCP client engine: one report { step, tool?, again?, status, ms, outcome } for each request that
// ksproxy sends, never a text of the server. Without the callback nothing is built; one that throws changes nothing.

const STAND_IN = fileURLToPath(new URL('./fixtures/mcp-server.js', import.meta.url));
const ENV = { PATH: process.env.PATH, LANG: 'C' };
const SECRET = 'mcp-S3CR3T-activity-5d1e-unmistakable';

const recorder = () => {
  const seen = [];
  return { seen, onActivity: (info) => seen.push(info) };
};
// The reports without the time, which varies.
const shape = (seen) => seen.map(({ ms, ...rest }) => {
  assert.ok(Number.isInteger(ms) && ms >= 0, `ms is a whole number: ${ms}`);
  return rest;
});

async function http(t, options = {}, extra = {}) {
  const server = await startHttpStandIn(options);
  const log = recorder();
  const client = await connectHttp({
    url: server.url, headers: () => ({ authorization: `Bearer ${SECRET}` }), limitMs: 10000, onActivity: log.onActivity, ...extra,
  });
  t.after(() => server.close());
  t.after(() => client.close());
  return { server, client, log };
}

async function stdio(t, options = {}, extra = {}) {
  const dir = fs.realpathSync(tempDir('ks-mcpa-'));
  const log = recorder();
  const client = await connectStdio({
    argv: [process.execPath, STAND_IN, JSON.stringify(options)], env: ENV, cwd: dir, limitMs: 20000, onActivity: log.onActivity, ...extra,
  });
  t.after(() => client.close());
  return { client, log };
}

const answered = { kind: 'answered' };
const call = (client, standIn, extra = {}) => client.callTool('tool_1', { standIn }, { timeoutMs: 10000, ...extra });

test('http, modern: discover, each page of tools/list, a call and a ping, with the status and the kind of the outcome', async (t) => {
  const { client, log } = await http(t, { tools: 5, pageSize: 2 });
  assert.equal((await client.listTools()).tools.length, 5);
  await client.callTool('tool_1', {}, { timeoutMs: 10000 });
  assert.equal(await client.ping(), 'up');
  assert.deepEqual(shape(log.seen), [
    { step: 'server/discover', status: 200, outcome: answered },
    { step: 'tools/list', status: 200, outcome: { kind: 'tools', count: 2 } },
    { step: 'tools/list', status: 200, outcome: { kind: 'tools', count: 2 } },
    { step: 'tools/list', status: 200, outcome: { kind: 'tools', count: 1 } },
    { step: 'tools/call', tool: 'tool_1', status: 200, outcome: answered },
    { step: 'server/discover', status: 200, outcome: answered },
  ]);
});

test('http, older era: initialize, the DELETE that ends the session, and a DELETE the server refuses', async (t) => {
  const { client, log, server } = await http(t, { era: 'legacy' });
  assert.deepEqual(shape(log.seen), [
    { step: 'server/discover', status: 400, outcome: { kind: 'http' } },
    { step: 'initialize', status: 200, outcome: answered },
  ]);
  await client.close();
  assert.deepEqual(shape(log.seen).at(-1), { step: 'DELETE', status: 200, outcome: answered });
  assert.equal(server.requests().at(-1).method, 'DELETE');

  const refused = await http(t, { era: 'legacy', deleteAnswer: 500 });
  await refused.client.close();
  assert.deepEqual(shape(refused.log.seen).at(-1), { step: 'DELETE', status: 500, outcome: { kind: 'http' } });
});

test('http: a session that expires is renewed (initialize, renew) and the request sent once more (resend)', async (t) => {
  const { client, log } = await http(t, { era: 'legacy', expireAt: [1] });
  await client.listTools();
  const steps = shape(log.seen).map((entry) => `${entry.step}${entry.again === undefined ? '' : ` ${entry.again}`} ${entry.status}`);
  assert.deepEqual(steps.slice(-3), ['tools/list 404', 'initialize renew 200', 'tools/list resend 200']);
});

test('http: a 401 that the login renews is sent once more, as a resend', async (t) => {
  const log = recorder();
  const server = await startHttpStandIn({});
  t.after(() => server.close());
  let refused = false;
  const fetchImpl = (url, init) => {
    if (!refused && typeof init.body === 'string' && JSON.parse(init.body).method === 'tools/list') {
      refused = true;
      return Promise.resolve(new Response('', { status: 401 }));
    }
    return fetch(url, init);
  };
  const client = await connectHttp({
    url: server.url, fetchImpl, onUnauthorized: async () => true, limitMs: 10000, onActivity: log.onActivity,
  });
  t.after(() => client.close());
  await client.listTools();
  assert.deepEqual(shape(log.seen).slice(-2), [
    { step: 'tools/list', status: 401, outcome: { kind: 'http' } },
    { step: 'tools/list', again: 'resend', status: 200, outcome: { kind: 'tools', count: 3 } },
  ]);
});

test('http: an HTTP error, a JSON-RPC error, an answer cut off, not JSON or too large', async (t) => {
  const { client, log } = await http(t, {}, { maxMessageBytes: 200000 });
  await client.callTool('tool_1', { standIn: { status: 503 } }, { timeoutMs: 10000 });
  await client.callTool('tool_1', { standIn: { echoAuth: true } }, { timeoutMs: 10000 });
  await call(client, { status: 202 });
  await call(client, { html: true });
  await call(client, { callLine: 'endless' });
  assert.deepEqual(shape(log.seen).slice(1), [
    { step: 'tools/call', tool: 'tool_1', status: 503, outcome: { kind: 'http' } },
    { step: 'tools/call', tool: 'tool_1', status: 200, outcome: { kind: 'rpc', code: -32001 } },
    { step: 'tools/call', tool: 'tool_1', status: 202, outcome: { kind: 'cutOff' } },
    { step: 'tools/call', tool: 'tool_1', status: 200, outcome: { kind: 'notJson' } },
    { step: 'tools/call', tool: 'tool_1', status: 200, outcome: { kind: 'tooLarge' } },
  ]);
  assert.ok(!JSON.stringify(log.seen).includes(SECRET), 'the text of a server error never reaches a report');
});

test('http: a request that got no response gives the fixed reason when there is one, else none', async (t) => {
  const server = await startHttpStandIn({});
  t.after(() => server.close());
  const log = recorder();
  let fail = null;
  const fetchImpl = (url, init) => (fail === null ? fetch(url, init) : Promise.reject(fail));
  const client = await connectHttp({ url: server.url, fetchImpl, onActivity: log.onActivity });
  t.after(() => client.close());
  fail = Object.assign(new Error('connect ECONNREFUSED 192.0.2.1:1'), { cause: { code: 'ECONNREFUSED' } });
  assert.deepEqual(await client.callTool('tool_1', {}, { timeoutMs: 10000 }), { unreachable: true, reason: 'the connection was refused' });
  fail = new Error('something no list knows');
  await client.callTool('tool_1', {}, { timeoutMs: 10000 });
  assert.deepEqual(shape(log.seen).slice(1), [
    { step: 'tools/call', tool: 'tool_1', status: null, outcome: { kind: 'unreachable', reason: 'the connection was refused' } },
    { step: 'tools/call', tool: 'tool_1', status: null, outcome: { kind: 'unreachable' } },
  ]);
});

test('http: the wait ends at its limit (timeoutMs, a signal that times out, the limit of the connect) or at a stop', async (t) => {
  const { client, log, server } = await http(t, { slowCallMs: 60000 });
  server.options.hang = ['server/discover'];
  await client.callTool('tool_1', {}, { timeoutMs: 150 });
  assert.equal(await client.ping({ signal: AbortSignal.timeout(150), limitMs: 150 }), 'down');
  assert.equal(await client.ping({ signal: AbortSignal.timeout(150) }), 'down');
  const stop = new AbortController();
  const pending = client.callTool('tool_1', {}, { timeoutMs: 60000, signal: stop.signal });
  while (server.requests().filter((r) => r.message?.method === 'tools/call').length < 2) await new Promise((r) => { setTimeout(r, 10); });
  stop.abort();
  await pending;
  assert.deepEqual(shape(log.seen).slice(1), [
    { step: 'tools/call', tool: 'tool_1', status: null, outcome: { kind: 'timeout', limitMs: 150 } },
    { step: 'server/discover', status: null, outcome: { kind: 'timeout', limitMs: 150 } },
    { step: 'server/discover', status: null, outcome: { kind: 'none' } },
    { step: 'tools/call', tool: 'tool_1', status: null, outcome: { kind: 'none' } },
  ]);

  const hung = await startHttpStandIn({ hang: ['server/discover'] });
  t.after(() => hung.close());
  const early = recorder();
  await assert.rejects(connectHttp({ url: hung.url, limitMs: 200, onActivity: early.onActivity }), /did not answer: timed out after 0.2 seconds/);
  assert.deepEqual(shape(early.seen), [{ step: 'server/discover', status: null, outcome: { kind: 'timeout', limitMs: 200 } }]);
  const stopped = new AbortController();
  const later = recorder();
  const connecting = connectHttp({ url: hung.url, signal: stopped.signal, onActivity: later.onActivity });
  while (hung.requests().length < 2) await new Promise((r) => { setTimeout(r, 10); });
  stopped.abort();
  await assert.rejects(connecting);
  assert.deepEqual(shape(later.seen), [{ step: 'server/discover', status: null, outcome: { kind: 'none' } }]);
});

test('http: the DELETE that is not answered in time is a timeout; a request that is not made reports nothing', async (t) => {
  const { client, log } = await http(t, { era: 'legacy', hang: ['DELETE'] });
  await client.close();
  assert.deepEqual(shape(log.seen).at(-1), { step: 'DELETE', status: null, outcome: { kind: 'timeout', limitMs: 2000 } });

  const server = await startHttpStandIn({ era: 'legacy' });
  t.after(() => server.close());
  const quiet = recorder();
  let broken = false;
  const unmade = await connectHttp({
    url: server.url,
    headers: () => {
      if (broken) throw new Error('no header');
      return {};
    },
    onActivity: quiet.onActivity,
  });
  const before = quiet.seen.length;
  broken = true;
  await unmade.callTool('tool_1', {}, { timeoutMs: 10000 });
  await unmade.close();
  assert.equal(quiet.seen.length, before, 'nothing was sent, so nothing is reported');

  const marked = recorder();
  const modern = await startHttpStandIn({ tools: [{ name: 'tool_1', inputSchema: { type: 'object', properties: { a: { type: 'string', 'x-mcp-header': 'A' } } } }] });
  t.after(() => modern.close());
  const header = await connectHttp({ url: modern.url, onActivity: marked.onActivity });
  t.after(() => header.close());
  await header.listTools();
  const reports = marked.seen.length;
  await header.callTool('tool_1', { a: 'two\nlines' }, { timeoutMs: 10000 });
  assert.equal(marked.seen.length, reports, 'a call that cannot be sent as it is reports nothing');
});

test('a callback that throws changes nothing, and without one nothing is built', async (t) => {
  const server = await startHttpStandIn({});
  t.after(() => server.close());
  const client = await connectHttp({ url: server.url, onActivity: () => { throw new Error('the caller broke'); } });
  t.after(() => client.close());
  assert.equal((await client.listTools()).tools.length, 3);
  const plain = await connectHttp({ url: server.url });
  t.after(() => plain.close());
  assert.equal((await plain.listTools()).tools.length, 3);
});

test('stdio: initialize or discover, tools/list, a call and a ping, with no HTTP status', async (t) => {
  const { client, log } = await stdio(t);
  await client.listTools();
  await client.callTool('tool_1', {}, { timeoutMs: 10000 });
  await client.ping();
  assert.deepEqual(shape(log.seen), [
    { step: 'initialize', status: null, outcome: { kind: 'rpc', code: -32601 } },
    { step: 'server/discover', status: null, outcome: answered },
    { step: 'tools/list', status: null, outcome: { kind: 'tools', count: 3 } },
    { step: 'tools/call', tool: 'tool_1', status: null, outcome: answered },
    { step: 'server/discover', status: null, outcome: answered },
  ]);
  const older = await stdio(t, { era: 'legacy' });
  assert.deepEqual(shape(older.log.seen), [{ step: 'initialize', status: null, outcome: answered }]);
});

test('stdio: a call too large, not JSON, out of time or stopped by the end of the server', async (t) => {
  const big = await stdio(t, {}, { maxMessageBytes: 200000 });
  await call(big.client, { callLine: 'endless' });
  const slow = await stdio(t, { slowCallMs: 60000 });
  await slow.client.callTool('tool_1', {}, { timeoutMs: 150 });
  const stop = new AbortController();
  const pending = slow.client.callTool('tool_1', {}, { timeoutMs: 60000, signal: stop.signal });
  stop.abort();
  await pending;
  const ends = await stdio(t, { exitAt: 3 });
  await ends.client.callTool('tool_1', {}, { timeoutMs: 10000 });
  assert.deepEqual(shape(big.log.seen).at(-1), { step: 'tools/call', tool: 'tool_1', status: null, outcome: { kind: 'tooLarge' } });
  assert.deepEqual(shape(slow.log.seen).slice(-2), [
    { step: 'tools/call', tool: 'tool_1', status: null, outcome: { kind: 'timeout', limitMs: 150 } },
    { step: 'tools/call', tool: 'tool_1', status: null, outcome: { kind: 'none' } },
  ]);
  assert.deepEqual(shape(ends.log.seen).at(-1), { step: 'tools/call', tool: 'tool_1', status: null, outcome: { kind: 'none' } });
  const garbage = await stdio(t, { initializeError: 'not-json' }, { onActivity: undefined }).catch((err) => err);
  assert.match(garbage.message, /not JSON/);
});

test('stdio: the start that is not ready in time reports a timeout, and a queued request that was never sent reports nothing', async (t) => {
  const dir = fs.realpathSync(tempDir('ks-mcpa-'));
  const log = recorder();
  await assert.rejects(connectStdio({
    argv: [process.execPath, '-e', 'setTimeout(() => {}, 5000)'], env: ENV, cwd: dir, limitMs: 200, onActivity: log.onActivity,
  }), /not ready: timed out after 0.2 seconds/);
  assert.deepEqual(shape(log.seen), [{ step: 'initialize', status: null, outcome: { kind: 'timeout', limitMs: 200 } }]);

  const server = await stdio(t, { slowCallMs: 60000 });
  const first = server.client.callTool('tool_1', {}, { timeoutMs: 60000 });
  const queued = server.client.callTool('tool_2', {}, { timeoutMs: 100 });
  await queued;
  const count = server.log.seen.length;
  await server.client.close();
  await first;
  assert.deepEqual(server.log.seen.length, count + 1, 'the queued call, never sent, reports nothing; the one in flight reports its end');
  assert.equal(path.basename(STAND_IN), 'mcp-server.js');
});

test('http: a wait that ends while the login renews reports no resend, and a close ends the request in flight as none', async (t) => {
  const log = recorder();
  const server = await startHttpStandIn({ slowCallMs: 60000 });
  t.after(() => server.close());
  let refuse = false;
  const fetchImpl = (url, init) => {
    if (refuse && typeof init.body === 'string' && JSON.parse(init.body).method === 'tools/call') return Promise.resolve(new Response('', { status: 401 }));
    return fetch(url, init);
  };
  const client = await connectHttp({
    url: server.url,
    fetchImpl,
    onUnauthorized: () => new Promise((resolve) => { setTimeout(() => resolve(true), 400); }),
    onActivity: log.onActivity,
  });
  refuse = true;
  await client.callTool('tool_1', {}, { timeoutMs: 100 });
  await new Promise((resolve) => { setTimeout(resolve, 600); });
  assert.deepEqual(shape(log.seen).slice(-1), [{ step: 'tools/call', tool: 'tool_1', status: 401, outcome: { kind: 'http' } }]);

  refuse = false;
  const hanging = client.callTool('tool_1', {}, { timeoutMs: 60000 });
  while (server.requests().filter((r) => r.message?.method === 'tools/call').length < 1) await new Promise((r) => { setTimeout(r, 10); });
  await client.close();
  await hanging;
  await new Promise((resolve) => { setTimeout(resolve, 100); });
  assert.deepEqual(shape(log.seen).slice(-1), [{ step: 'tools/call', tool: 'tool_1', status: null, outcome: { kind: 'none' } }]);
});
