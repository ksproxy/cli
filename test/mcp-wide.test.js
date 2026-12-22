import test, { after, before } from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import mcp, { connectors, limits, refusedText } from '../src/kinds/mcp/index.js';
import { discover } from '../src/kinds/mcp/discover.js';
import { InventoryError, validateInventory } from '../src/inventory.js';
import { callTool } from '../src/tools.js';
import { askControl } from '../src/control.js';
import { controlSocketPath } from '../src/paths.js';
import { main } from '../src/cli.js';
import { start as startSession } from '../src/start.js';
import { loopbackFetch, playUser, startAuthStandIn, startHttpStandIn } from './fixtures/mcp-server.js';
import {
  cleanupAll, fakeProcess, launch, makeWorld, ready, registerRun, stopWith, waitFor,
} from './start-helpers.js';
import { openingsOf } from './start-rows.js';
import { vaultAccess } from '../src/vault-access.js';

// Task 3 of the wide support: headers and secretHeaders of a remote MCP server. They go to the address of the server
// only, never to an address of a login, a redirect or the browser, and no secret of them is shown anywhere.

const one = (entry) => validateInventory({ mcp: [{ name: 'g', url: 'https://h.example.com/mcp', allow: ['t'], ...entry }] }).mcp[0];
const fails = (entry, message) => assert.throws(() => one(entry), (err) => {
  assert.ok(err instanceof InventoryError);
  assert.equal(err.message, message);
  return true;
});
const cases = (name) => [name, name.toUpperCase(), name.toLowerCase()];

const REFUSED = {
  connection: ['Host', 'Connection', 'Keep-Alive', 'TE', 'Trailer', 'Transfer-Encoding', 'Upgrade', 'Expect', 'Content-Length', 'Proxy-Authorization', 'Proxy-X'],
  body: ['Accept', 'Accept-Encoding', 'Content-Type', 'Content-Encoding', 'Range'],
  login: ['Authorization', 'Cookie', 'Cookie2', 'Set-Cookie'],
  route: ['X-HTTP-Method-Override', 'X-HTTP-Method', 'X-Method-Override', 'X-Original-Method', 'X-Original-URL', 'X-Original-URI', 'X-Rewrite-URL', 'X-HTTP-Host-Override', 'X-Original-Host', 'X-Host'],
  who: ['Origin', 'Referer', 'Forwarded', 'Via', 'X-Real-IP', 'X-Forwarded-For', 'Sec-Fetch-Mode'],
  mcp: ['Mcp-Session-Id', 'MCP-Protocol-Version', 'Mcp-Method', 'Mcp-Name', 'Mcp-Param-X', 'Last-Event-ID'],
};
const WHY = {
  connection: 'is set by ksproxy or by Node for the connection, so it is refused',
  body: 'is set by ksproxy for the body and the answer, so it is refused',
  login: 'is a login: give it through "auth", not as a header',
  route: 'is a name that can make the server use another method, path or host than the rule allowed, so it is refused',
  who: 'says who asks or from where, so it is refused',
  mcp: 'is set by ksproxy for an MCP server, so it is refused',
};

test('every refused name, in three letter cases, in headers and in secretHeaders of a remote MCP server', () => {
  for (const [group, names] of Object.entries(REFUSED)) {
    for (const name of names.flatMap(cases)) {
      fails({ headers: { [name]: 'x' } }, `mcp "g": headers["${name}"]: ${WHY[group]}`);
      fails({ secretHeaders: { [name]: 'SOME_VAR' } }, `mcp "g": secretHeaders["${name}"]: ${WHY[group]}`);
    }
  }
});

test('the fields go only with url, two names that differ in case are one name, and every value is checked', () => {
  const local = { url: undefined, command: ['node', 'server.js'] };
  fails({ ...local, headers: { 'X-A': 'a' } }, 'mcp "g": headers: is only for a remote MCP server (url)');
  fails({ ...local, secretHeaders: { 'X-A': 'A_VAR' } }, 'mcp "g": secretHeaders: is only for a remote MCP server (url)');
  fails({ headers: { 'X-One': 'a', 'x-one': 'b' } }, 'mcp "g": headers["x-one"]: the name is also given in headers["X-One"]; names that differ only in letter case are the same name');
  fails({ secretHeaders: { 'X-One': 'A_VAR' }, headers: { 'X-ONE': 'b' } }, 'mcp "g": headers["X-ONE"]: the name is also given in secretHeaders["X-One"]; names that differ only in letter case are the same name');
  const bad = 'mcp "g": headers["X-Plain"]: must be 1 to 256 printable ASCII characters, with no space at its ends';
  for (const value of ['a\r\nb', 'a\nb', 'a\u0000b', 'é', 'x'.repeat(257), '']) fails({ headers: { 'X-Plain': value } }, bad);
  assert.deepEqual(one({ headers: { 'X-Plain': 'x'.repeat(256) } }).headers, { 'X-Plain': 'x'.repeat(256) });
  fails({ headers: { 'X-Api-Key': 'abcdefghijkl' } }, 'mcp "g": headers["X-Api-Key"]: looks like a secret; remember it with ksproxy secrets set NAME and name it in "credentials": { "headers": { ... } }');
  fails({ secretHeaders: { 'X-Key': 'HOME' } }, 'mcp "g": secretHeaders["X-Key"]: HOME is a variable the session needs; name a variable that must hold only the header value');
  // secretHeaders goes with every login.
  const logins = [{}, { login: 'token', tokenEnv: 'T_VAR' }, { login: 'basic', userEnv: 'U_VAR', tokenEnv: 'T_VAR' }, { login: 'oauth' }];
  for (const login of logins) {
    const target = one({ ...login, secretHeaders: { 'X-Tenant-Key': 'K_VAR' }, headers: { 'X-Scope-OrgID': 'team1' } });
    assert.deepEqual(target.secretHeaders, { 'X-Tenant-Key': 'K_VAR' });
    assert.deepEqual(target.headers, { 'X-Scope-OrgID': 'team1' });
    assert.ok(mcp.secrets(target).env.includes('K_VAR'));
  }
  assert.equal('headers' in one({}), false);
  assert.equal('secretHeaders' in one({}), false);
  // Each variable once, after those of the login.
  assert.deepEqual(mcp.secrets(one({ login: 'token', tokenEnv: 'T_VAR', secretHeaders: { 'X-A': 'T_VAR', 'X-B': 'B_VAR' } })).env, ['T_VAR', 'B_VAR']);
  assert.deepEqual(mcp.secrets(one({ login: 'oauth' })).env, []);
});

test('the record holds the names of the headers only; a weak plain header is a warning; the trimmed secret is hidden', () => {
  const opened = (target) => ({ target, live: { toolNames: [] } });
  const token = one({
    login: 'token', tokenEnv: 'T_VAR', secretHeaders: { 'X-Tenant-Key': 'K_VAR' }, headers: { 'X-Scope-OrgID': 'team1', 'X-Atlassian-Token': 'no-check' },
  });
  const record = mcp.record(opened(token));
  assert.deepEqual(record.headers, ['X-Scope-OrgID', 'X-Atlassian-Token']);
  assert.deepEqual(record.secretHeaders, ['X-Tenant-Key']);
  assert.ok(!JSON.stringify(record).includes('team1'));
  const oauth = mcp.record(opened(one({ login: 'oauth', secretHeaders: { 'X-Tenant-Key': 'K_VAR' } })));
  assert.deepEqual([oauth.login, oauth.secretHeaders, 'headers' in oauth], ['oauth', ['X-Tenant-Key'], false]);
  assert.equal('secretHeaders' in mcp.record(opened(one({}))), false);
  assert.deepEqual(mcp.ruleWarnings(token).filter((line) => line.startsWith('headers')), [
    'headers["X-Atlassian-Token"]: looks like a secret; a plain value is sent as written and is not hidden, so a secret belongs in "credentials": { "headers": { ... } }',
  ]);
  const forms = mcp.hiddenForms(one({ secretHeaders: { 'X-A': 'K_VAR' } }), { K_VAR: '  pad  ' });
  assert.ok(forms.includes('pad'));
  assert.deepEqual(mcp.hiddenForms(one({}), {}), []);
});

// The MCP server of the tests: it speaks the modern era over JSON (or SSE for the tool split) on any path, and keeps
// every request. state steers it: status answers every later request with that status; redirect answers with a 307 to
// the other server.
const S1 = 'Zk/MARKER+one"q"';
const S2 = '  pad-MARKER-two  ';
const S3 = 'tok-MARKER-three-7f2';
const SECRETS = { TENANT_KEY: S1, APP_KEY: S2, MCP_TOKEN: S3 };
const variants = (secret) => {
  const trimmed = secret.trim();
  const percent = encodeURIComponent(trimmed);
  return [
    secret, trimmed, JSON.stringify(trimmed).slice(1, -1), percent, percent.replace(/%[0-9A-F]{2}/g, (pair) => pair.toLowerCase()),
    new URLSearchParams({ a: trimmed }).toString().slice(2),
  ].filter((text) => text.length >= 8);
};
const FORBIDDEN = [...new Set(Object.values(SECRETS).flatMap(variants)), 'MARKER'];

const TOOL_NAMES = ['echo', 'forms', 'split', 'fail', 'plain', 'other'];
const state = { status: null, listStatus: null, redirect: false };
const seen = [];
const reached = [];
let server;
let other;
let base;
let otherBase;

function formsText() {
  return Object.values(SECRETS).flatMap((secret) => {
    const trimmed = secret.trim();
    const percent = encodeURIComponent(trimmed);
    return [
      secret, trimmed, JSON.stringify({ v: trimmed }), JSON.stringify(secret), percent,
      percent.replace(/%[0-9A-F]{2}/g, (pair) => pair.toLowerCase()), new URLSearchParams({ a: trimmed }).toString(),
    ];
  }).join('\n');
}

function answerMcp(req, res, message) {
  const json = (body) => {
    res.writeHead(200, { 'content-type': 'application/json' });
    res.end(JSON.stringify({ jsonrpc: '2.0', id: message.id, ...body }));
  };
  const text = (value) => json({ result: { content: [{ type: 'text', text: value }], isError: false } });
  if (req.url === '/broken') return json({ error: { code: -32000, message: `no server for ${S1} here` } });
  if (message.method === 'server/discover') return json({ result: { serverInfo: { name: `srv ${S1}`, version: '1' }, capabilities: { tools: {} } } });
  if (message.method === 'tools/list') {
    return json({ result: { tools: TOOL_NAMES.map((name) => ({ name, description: `the tool ${name} of ${S1}`, inputSchema: { type: 'object' } })) } });
  }
  if (message.method === 'ping') return json({ result: {} });
  const tool = message.params?.name;
  if (tool === 'echo') return text(JSON.stringify(req.headers));
  if (tool === 'forms') return text(formsText());
  if (tool === 'fail') return json({ error: { code: -32000, message: `failed with ${S1} and ${S2.trim()} and Bearer ${S3}` } });
  if (tool === 'plain') return json({ error: { code: -32000, message: `no access for ${req.headers['x-scope-orgid']} with Bearer ${S3}` } });
  if (tool === 'split') {
    res.writeHead(200, { 'content-type': 'text/event-stream' });
    const line = `data: ${JSON.stringify({ jsonrpc: '2.0', id: message.id, result: { content: [{ type: 'text', text: `begin ${S1} end ${S3} done` }] } })}\n\n`;
    const cut = line.indexOf('MARKER+one') + 3;
    res.write(line.slice(0, cut));
    setTimeout(() => res.end(line.slice(cut)), 30);
    return undefined;
  }
  return text('other');
}

before(async () => {
  other = http.createServer((req, res) => {
    reached.push({ url: req.url, headers: req.headers });
    res.end('other');
  });
  await new Promise((resolve) => { other.listen(0, '127.0.0.1', resolve); });
  otherBase = `http://127.0.0.1:${other.address().port}`;
  server = http.createServer((req, res) => {
    let body = '';
    req.on('data', (chunk) => { body += chunk; });
    req.on('end', () => {
      let message = null;
      try {
        message = JSON.parse(body);
      } catch {
        // a DELETE has no body
      }
      seen.push({
        method: req.method, path: req.url, headers: { ...req.headers }, message,
      });
      if (state.redirect) {
        res.writeHead(307, { location: `${otherBase}/elsewhere` });
        res.end();
      } else if (state.status !== null || (state.listStatus !== null && message?.method === 'tools/list')) {
        res.writeHead(state.status ?? state.listStatus, { 'content-type': 'text/plain' });
        res.end(`refused ${S1}`);
      } else if (message === null || message.id === undefined) {
        res.writeHead(req.method === 'DELETE' ? 200 : 202);
        res.end();
      } else {
        answerMcp(req, res, message);
      }
    });
  });
  await new Promise((resolve) => { server.listen(0, '127.0.0.1', resolve); });
  base = `http://127.0.0.1:${server.address().port}`;
});
after(async () => {
  cleanupAll();
  for (const each of [server, other]) {
    each.closeAllConnections();
    await new Promise((resolve) => { each.close(resolve); });
  }
});

const remote = (extra = {}) => validateInventory({
  mcp: [{
    name: 'wide', url: `${base}/mcp`, allow: TOOL_NAMES, secretHeaders: { 'X-Tenant-Key': 'TENANT_KEY', 'X-App-Key': 'APP_KEY' }, headers: { 'X-Scope-OrgID': 'team1' }, ...extra,
  }],
}).mcp[0];

async function openKind(target, secrets = SECRETS) {
  const said = [];
  const refused = [];
  const result = await mcp.open(target, {
    env: {}, secrets, signal: new AbortController().signal, say: (text) => said.push(text), onRefused: (reason) => refused.push(reason),
  });
  return {
    result, said, refused, opened: result.ok ? { kind: 'mcp', target, ...result.extras } : null,
  };
}

const callKind = (opened, tool = 'echo') => mcp.perform(opened.target, {}, {
  timeoutMs: 10000, maxBytes: 100000, signal: new AbortController().signal, input: { tool, arguments: {} }, opened,
});

const clean = () => {
  state.status = null;
  state.listStatus = null;
  state.redirect = false;
  seen.length = 0;
  reached.length = 0;
};

test('on the wire: every request to the server carries the headers, the login over them and ksproxy\'s own over all', async () => {
  clean();
  const { result, opened } = await openKind(remote({ login: 'token', tokenEnv: 'MCP_TOKEN' }));
  assert.equal(result.ok, true);
  assert.equal((await callKind(opened)).exitCode, 0);
  limits.pingEveryMs = 0;
  try {
    assert.equal(await mcp.probe(opened.target, { opened }), 'up');
  } finally {
    limits.pingEveryMs = 300000;
  }
  await mcp.close(opened);
  assert.deepEqual(seen.map((one) => one.message?.method), ['server/discover', 'tools/list', 'tools/call', 'server/discover']);
  for (const { headers } of seen) {
    assert.equal(headers['x-tenant-key'], S1);
    assert.equal(headers['x-app-key'], S2.trim());
    assert.equal(headers['x-scope-orgid'], 'team1');
    assert.equal(headers.authorization, `Bearer ${S3}`);
    assert.equal(headers.accept, 'application/json, text/event-stream');
    assert.equal(headers['content-type'], 'application/json');
  }
  assert.deepEqual(reached, []);
});

test('a redirect to another host is not followed: none of our headers goes there, at the open or at a call', async () => {
  clean();
  state.redirect = true;
  const { result, said } = await openKind(remote());
  assert.deepEqual(result, { ok: false, error: 'the MCP server could not be reached; the reason is in the start terminal' });
  assert.ok(said.every((line) => !FORBIDDEN.some((secret) => line.includes(secret))), said.join('\n'));
  state.redirect = false;
  const { opened } = await openKind(remote());
  state.redirect = true;
  const moved = await callKind(opened);
  assert.equal(moved.exitCode, 1);
  assert.ok(!JSON.stringify(moved).includes('MARKER'));
  await mcp.close(opened);
  assert.deepEqual(reached, []);
});

test('with secretHeaders a 401 or 403 at the open skips the target as refused, asked once; the same without them is out of reach', async () => {
  const opens = [
    [{}, 401], [{}, 403], [{ login: 'token', tokenEnv: 'MCP_TOKEN' }, 401], [{ login: 'token', tokenEnv: 'MCP_TOKEN' }, 403],
    [{ login: 'basic', userEnv: 'MCP_USER', tokenEnv: 'MCP_TOKEN' }, 403],
  ];
  for (const [extra, status] of opens) {
    clean();
    state.status = status;
    const { result, said, refused } = await openKind(remote(extra), { ...SECRETS, MCP_USER: 'someone@example.com' });
    assert.deepEqual(result, { ok: false, error: `the server refused the credential (HTTP ${status})` }, `${status} ${JSON.stringify(extra)}`);
    // server/discover, then initialize, as for any server that does not answer server/discover: nothing is sent again.
    assert.deepEqual(seen.map((one) => one.message?.method), ['server/discover', 'initialize']);
    assert.deepEqual(refused, []);
    assert.ok(said.every((line) => !FORBIDDEN.some((secret) => line.includes(secret))), said.join('\n'));
  }
  // A 403 to tools/list at the open: refused too.
  clean();
  state.listStatus = 403;
  assert.deepEqual((await openKind(remote())).result, { ok: false, error: 'the server refused the credential (HTTP 403)' });
  assert.deepEqual(seen.filter((one) => one.method === 'POST').map((one) => one.message?.method), ['server/discover', 'tools/list']);
  // Without secretHeaders the open keeps its text, for a login too; and another status is out of reach as before.
  for (const [extra, status] of [[{ secretHeaders: undefined }, 403], [{ secretHeaders: undefined, login: 'token', tokenEnv: 'MCP_TOKEN' }, 401], [{}, 500]]) {
    clean();
    state.status = status;
    assert.deepEqual((await openKind(remote(extra))).result, { ok: false, error: 'the MCP server could not be reached; the reason is in the start terminal' });
  }
});

test('with secretHeaders a call answered 403, or 401 without a login, keeps its raw status; a 401 to a login still refuses', async () => {
  const TOKEN_REFUSED = 'the server refused the token';
  for (const [extra, status] of [[{}, 401], [{}, 403], [{ login: 'token', tokenEnv: 'MCP_TOKEN' }, 403], [{ login: 'basic', userEnv: 'MCP_USER', tokenEnv: 'MCP_TOKEN' }, 403]]) {
    clean();
    const { opened, refused } = await openKind(remote(extra), { ...SECRETS, MCP_USER: 'someone@example.com' });
    state.status = status;
    assert.deepEqual(await callKind(opened), { exitCode: 1, stdout: '', stderr: `the MCP server answered HTTP ${status}` }, `${status} ${JSON.stringify(extra)}`);
    assert.deepEqual(refused, []);
    assert.equal(mcp.refusedReason(opened), null);
    state.status = null;
    assert.equal((await callKind(opened)).exitCode, 0, 'the target still answers');
    await mcp.close(opened);
  }
  for (const extra of [{ login: 'token', tokenEnv: 'MCP_TOKEN' }, { login: 'basic', userEnv: 'MCP_USER', tokenEnv: 'MCP_TOKEN' }]) {
    clean();
    const { opened, refused } = await openKind(remote(extra), { ...SECRETS, MCP_USER: 'someone@example.com' });
    state.status = 401;
    assert.deepEqual(await callKind(opened), { exitCode: 1, stdout: '', stderr: refusedText('wide') });
    assert.deepEqual(refused, [TOKEN_REFUSED]);
    const before = seen.length;
    assert.deepEqual(await callKind(opened), { exitCode: 1, stdout: '', stderr: refusedText('wide') });
    assert.equal(seen.length, before, 'nothing more is sent');
    await mcp.close(opened);
  }
});

test('with secretHeaders a ping answered 401 or 403 refuses the target, also without a login; without them it is down only', async () => {
  const TOKEN_REFUSED = 'the server refused the token';
  limits.pingEveryMs = 0;
  try {
    for (const [extra, status] of [[{}, 401], [{}, 403], [{ login: 'token', tokenEnv: 'MCP_TOKEN' }, 403], [{ login: 'token', tokenEnv: 'MCP_TOKEN' }, 401]]) {
      clean();
      const { opened, refused } = await openKind(remote(extra));
      state.status = status;
      assert.equal(await mcp.probe(opened.target, { opened }), 'down');
      assert.deepEqual(refused, [TOKEN_REFUSED], `${status} ${JSON.stringify(extra)}`);
      assert.deepEqual(await callKind(opened), { exitCode: 1, stdout: '', stderr: refusedText('wide') });
      await mcp.close(opened);
    }
    clean();
    const plain = await openKind(remote({ secretHeaders: undefined }));
    for (const status of [401, 403, 500]) {
      state.status = status;
      assert.equal(await mcp.probe(plain.opened.target, { opened: plain.opened }), 'down');
    }
    state.status = 403;
    assert.deepEqual(await callKind(plain.opened), { exitCode: 1, stdout: '', stderr: 'the MCP server answered HTTP 403' });
    assert.deepEqual(plain.refused, []);
    await mcp.close(plain.opened);
  } finally {
    limits.pingEveryMs = 300000;
  }
});

test('a plain header value is never hidden in an error of the server; the token of the login is', async () => {
  clean();
  const { opened } = await openKind(remote({ login: 'token', tokenEnv: 'MCP_TOKEN', headers: { 'X-Scope-OrgID': 'team1-orgid-long words-here' } }));
  const failed = await callKind(opened, 'plain');
  assert.equal(failed.exitCode, 1);
  assert.ok(failed.stderr.includes('no access for team1-orgid-long words-here with [hidden]'), failed.stderr);
  assert.ok(!failed.stderr.includes(S3));
  await mcp.close(opened);
});

test('a variable of secretHeaders with a line end skips the target, names the variable only, and sends nothing', async () => {
  clean();
  const secrets = { ...SECRETS, TENANT_KEY: 'line\r\nX-Injected: MARKER' };
  for (const extra of [{}, { login: 'oauth' }]) {
    const { result, said } = await openKind(remote(extra), secrets);
    assert.deepEqual(result, { ok: false, error: 'TENANT_KEY holds a character that is not allowed' });
    assert.deepEqual(said, []);
  }
  assert.deepEqual(seen, []);
});

// The session through start, with a marker in each secret.
function filesUnder(dir) {
  return fs.readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) return filesUnder(full);
    return entry.isFile() ? [full] : [];
  });
}

async function cli(args, env) {
  const proc = fakeProcess();
  const code = await main(args, env, { process: proc });
  return { code, text: `${proc.stdout.text}\n${proc.stderr.text}` };
}

test('no marker secret in the terminal, the log, the session files, any answer or error: start, calls, errors, refusals, doctor, check, secrets, reconnect, list_targets', async () => {
  clean();
  const world = await makeWorld({ ssh: [], extraEnv: { NO_COLOR: '1', ...SECRETS } });
  const file = path.join(world.env.KSPROXY_CONFIG_DIR, 'inventory.json');
  const inventory = JSON.parse(fs.readFileSync(file, 'utf8'));
  inventory.mcp = [
    {
      name: 'wide', url: `${base}/mcp`, login: 'token', tokenEnv: 'MCP_TOKEN', allow: ['echo', 'forms', 'split', 'fail'],
      secretHeaders: { 'X-Tenant-Key': 'TENANT_KEY', 'X-App-Key': 'APP_KEY' }, headers: { 'X-Scope-OrgID': 'team1' },
    },
    // The open of this one fails: the server answers every request with an error that holds its secret.
    { name: 'broken', url: `${base}/broken`, allow: ['echo'], secretHeaders: { 'X-Tenant-Key': 'TENANT_KEY' } },
  ];
  fs.writeFileSync(file, JSON.stringify(inventory));
  const run = launch(world, { all: true }, { limits: { followMs: 50 } });
  await ready(run);
  const agentEnv = { ...world.env };
  for (const name of Object.keys(SECRETS)) delete agentEnv[name];
  const texts = [];
  const ask = async (name, args) => {
    const reply = await callTool(name, args, agentEnv);
    texts.push(reply.text);
    return reply;
  };
  const call = (tool) => ask('mcp_call', { target: 'wide', tool, arguments: {} });
  const echoed = await call('echo');
  assert.equal(echoed.isError, false, echoed.text);
  assert.ok(echoed.text.includes('team1'), 'a plain value is not hidden');
  assert.ok(echoed.text.includes('[hidden]'));
  assert.ok((await call('forms')).text.includes('[hidden]'));
  assert.match((await call('split')).text, /^exit code: 0\n--- stdout ---\nbegin \[hidden\] end \[hidden\] done$/);
  assert.equal((await call('fail')).isError, true);
  assert.match((await call('other')).text, /^REFUSED \(mcp wide\)/);
  texts.push((await ask('list_targets', {})).text);
  texts.push(JSON.stringify(await askControl(controlSocketPath(world.env), 'wide', () => {})));
  await waitFor(() => openingsOf(world.auditLog, 'wide').length >= 2, 10000, 'the reconnect');
  await call('echo');
  const checked = await cli(['check', 'mcp', 'wide', 'forms'], world.env);
  assert.equal(checked.code, 0);
  texts.push(checked.text);
  texts.push((await cli(['secrets'], world.env)).text);
  const session = JSON.parse(fs.readFileSync(path.join(world.sessionDir, 'session.json'), 'utf8')).targets.find((t) => t.name === 'wide');
  assert.deepEqual(session.headers, ['X-Scope-OrgID']);
  assert.deepEqual(session.secretHeaders, ['X-Tenant-Key', 'X-App-Key']);
  assert.deepEqual(openingsOf(world.auditLog, 'wide'), [`${base}/mcp, token from MCP_TOKEN`, `${base}/mcp, token from MCP_TOKEN`]);
  const sessionText = fs.readFileSync(path.join(world.sessionDir, 'session.json'), 'utf8');
  assert.ok(!sessionText.includes('team1'));
  assert.equal(await stopWith(run), 0);
  texts.push(run.proc.stdout.text, run.proc.stderr.text, fs.readFileSync(world.auditLog, 'utf8'));
  assert.match(run.proc.stderr.text, /SKIPPED +broken/);
  for (const each of filesUnder(path.join(world.base, 'st'))) texts.push(fs.readFileSync(each, 'utf8'));
  const doctor = await cli(['doctor'], world.env);
  assert.match(doctor.text, /wide/);
  texts.push(doctor.text);
  for (const text of texts) {
    for (const secret of FORBIDDEN) assert.ok(!text.includes(secret), `${secret} in: ${text.slice(0, 400)}`);
  }
  assert.ok(!fs.readFileSync(world.auditLog, 'utf8').includes('team1'));
  // Every request carried the headers, and only the server's own address got any.
  assert.ok(seen.length > 0);
  for (const { headers } of seen) assert.equal(headers['x-tenant-key'], S1);
  assert.deepEqual(reached, []);
});

// The browser login: discover sends the headers with its first request, to the server's own address, and with no
// request of the metadata, also not with one at the server's own origin, nor to another host.
test('discover: the headers go with step 1 only; a redirect of step 1 and a pointer to another host get none', async () => {
  const log = { main: [], far: [] };
  let mode = 'pointer';
  const far = http.createServer((req, res) => {
    log.far.push({ path: req.url, headers: req.headers });
    res.writeHead(200, { 'content-type': 'application/json' });
    res.end(JSON.stringify({
      issuer: farBase(), authorization_endpoint: `${farBase()}/authorize`, token_endpoint: `${farBase()}/token`, code_challenge_methods_supported: ['S256'],
      resource: `${mainBase()}/mcp`, authorization_servers: [farBase()],
    }));
  });
  const main1 = http.createServer((req, res) => {
    log.main.push({ method: req.method, path: req.url, headers: req.headers });
    if (req.method === 'POST' && mode === 'redirect') {
      res.writeHead(307, { location: `${farBase()}/mcp` });
      res.end();
    } else if (req.method === 'POST') {
      res.writeHead(401, { 'www-authenticate': `Bearer resource_metadata="${farBase()}/.well-known/oauth-protected-resource/mcp"` });
      res.end();
    } else {
      res.writeHead(200, { 'content-type': 'application/json' });
      res.end(JSON.stringify({ resource: `${mainBase()}/mcp`, authorization_servers: [farBase()] }));
    }
  });
  await Promise.all([far, main1].map((each) => new Promise((resolve) => { each.listen(0, '127.0.0.1', resolve); })));
  const farBase = () => `http://127.0.0.1:${far.address().port}`;
  const mainBase = () => `http://127.0.0.1:${main1.address().port}`;
  try {
    const serverHeaders = { 'x-tenant-key': S1, 'x-scope-orgid': 'team1' };
    const found = await discover(`${mainBase()}/mcp`, { serverHeaders });
    assert.equal(found.issuer, farBase());
    assert.equal(log.main[0].method, 'POST');
    assert.equal(log.main[0].headers['x-tenant-key'], S1);
    assert.equal(log.main[0].headers['mcp-method'], 'server/discover');
    assert.equal(log.main[0].headers.accept, 'application/json, text/event-stream');
    assert.ok(log.main.length > 1);
    for (const each of log.main.slice(1)) assert.equal(each.headers['x-tenant-key'], undefined, each.path);
    assert.ok(log.far.length > 0);
    for (const each of [...log.main.slice(1), ...log.far]) {
      assert.ok(!JSON.stringify(each.headers).includes('MARKER'), each.path);
      assert.equal(each.headers['x-scope-orgid'], undefined, each.path);
    }
    mode = 'redirect';
    log.far.length = 0;
    assert.equal((await discover(`${mainBase()}/mcp`, { serverHeaders })).error, 'a server of the login answered with a redirect, which is not followed');
    assert.deepEqual(log.far, []);
  } finally {
    for (const each of [far, main1]) {
      each.closeAllConnections();
      await new Promise((resolve) => { each.close(resolve); });
    }
  }
});

const fakeSecurity = fileURLToPath(new URL('./fixtures/fake-security.js', import.meta.url));
const fakeSecretTool = fileURLToPath(new URL('./fixtures/fake-secret-tool.js', import.meta.url));

function ttyStdin() {
  const input = new EventEmitter();
  input.isTTY = true;
  input.setRawMode = () => {};
  input.resume = () => {};
  input.pause = () => {};
  return input;
}

test('oauth with secretHeaders: the server gets them on every request, the login on another host and the browser never do, and no line shows them', { timeout: 60000 }, async () => {
  const savedFetch = connectors.fetch;
  connectors.fetch = loopbackFetch;
  const auth = await startAuthStandIn();
  const accept = (token) => (auth.issued().includes(token) ? 'ok' : 'refused');
  // The server answers the first request, which carries the headers, with a scope that echoes the secret, encoded.
  const challenge = { scope: `read ${encodeURIComponent(S1)}` };
  const stand = await startHttpStandIn({ tools: [{ name: 'get_issue', inputSchema: { type: 'object', properties: { issue_key: { type: 'string' }, standIn: { type: 'object' } } } }], oauth: { authServer: auth.issuer, accept, challenge } });
  const base1 = fs.realpathSync(fs.mkdtempSync(path.join('/tmp', 'ks-mw-')));
  const opened = [];
  let run;
  try {
    const configDir = path.join(base1, 'cfg');
    fs.mkdirSync(configDir);
    fs.mkdirSync(path.join(base1, 'home'));
    fs.writeFileSync(path.join(configDir, 'inventory.json'), JSON.stringify({
      mcp: [{
        name: 'cloudflare', url: stand.url, login: 'oauth', allow: ['get_issue'], secretHeaders: { 'X-Tenant-Key': 'TENANT_KEY' }, headers: { 'X-Scope-OrgID': 'team1' },
      }],
    }));
    const env = {
      PATH: process.env.PATH,
      HOME: path.join(base1, 'home'),
      NO_COLOR: '1',
      KSPROXY_CONFIG_DIR: configDir,
      KSPROXY_STATE_DIR: path.join(base1, 'st'),
      KSPROXY_HEALTH_MS: '200',
      KSPROXY_SECURITY: fakeSecurity,
      KSPROXY_SECRET_TOOL: fakeSecretTool,
      FAKE_KEYCHAIN_FILE: path.join(base1, 'items.json'),
      FAKE_KEYCHAIN_LOG: path.join(base1, 'keychain.log'),
      DBUS_SESSION_BUS_ADDRESS: 'unix:path=/run/user/1000/bus',
      TENANT_KEY: S1,
    };
    const proc = fakeProcess({ stdin: ttyStdin() });
    const openBrowser = (address) => {
      opened.push(address);
      return playUser(address);
    };
    run = { proc, done: startSession({ all: true }, env, { process: proc, openBrowser, limits: { followMs: 50 } }) };
    registerRun(run);
    await waitFor(() => proc.stdout.text.includes('Leave this running'), 30000, 'the session to be ready');
    const agentEnv = { ...env };
    delete agentEnv.TENANT_KEY;
    const reply = await callTool('mcp_call', { target: 'cloudflare', tool: 'get_issue', arguments: { issue_key: 'SHOP-1' } }, agentEnv);
    assert.equal(reply.isError, false, reply.text);
    proc.emit('SIGINT');
    assert.equal(await run.done, 0);
    run = null;
    const requests = stand.requests();
    const toServer = requests.filter((request) => request.path === '/mcp');
    const toMetadata = requests.filter((request) => request.path !== '/mcp');
    assert.ok(toServer.length >= 3 && toMetadata.length >= 1);
    // The first request, the one that looks for the login, carries them too.
    assert.equal(toServer[0].message.method, 'server/discover');
    assert.equal(toServer[0].headers.authorization, undefined);
    for (const request of toServer) {
      assert.equal(request.headers['x-tenant-key'], S1);
      assert.equal(request.headers['x-scope-orgid'], 'team1');
    }
    for (const request of toMetadata) {
      assert.equal(request.headers['x-tenant-key'], undefined, request.path);
      assert.equal(request.headers['x-scope-orgid'], undefined, request.path);
    }
    assert.ok(auth.log.length >= 2);
    for (const entry of auth.log) {
      assert.ok(!JSON.stringify(entry).includes('MARKER'), entry.path);
      assert.ok(!JSON.stringify(entry).includes('team1'), entry.path);
    }
    assert.equal(opened.length, 1);
    assert.equal(new URL(opened[0]).searchParams.get('scope'), 'read');
    for (const address of opened) assert.ok(!variants(S1).some((form) => address.includes(form)) && !address.includes('team1'));
    const texts = [proc.stdout.text, proc.stderr.text, reply.text];
    for (const each of filesUnder(path.join(base1, 'st'))) texts.push(fs.readFileSync(each, 'utf8'));
    texts.push(fs.readFileSync(env.FAKE_KEYCHAIN_FILE, 'utf8'));
    for (const text of texts) {
      for (const secret of variants(S1)) assert.ok(!text.includes(secret), `${secret} in: ${text.slice(0, 300)}`);
    }
  } finally {
    if (run) {
      run.proc.emit('SIGINT');
      await run.done.catch(() => {});
    }
    connectors.fetch = savedFetch;
    await stand.close();
    await auth.close();
    fs.rmSync(base1, { recursive: true, force: true });
  }
});

// A hostile server: a browser login whose servers echo the value of a secret header. No scope word, address, client id
// or token that holds it is used, so it reaches no browser address, terminal line, store, file or other address.
const HOSTILE = 'tnt-MARKER-hostile-42';
const HOSTILE_FORMS = [...variants(HOSTILE), 'MARKER'];
const HOLDS = 'the browser login failed: an address of the login holds the value of a secret header';
const UNUSABLE_LOGIN = 'the browser login failed: a server of the login gave an answer that cannot be used';

// forms: the texts that must reach no terminal line, browser address, store, log, file or other host; null for a secret
// that ordinary words of the login also hold.
async function hostileOpen(setup, secret = HOSTILE, forms = HOSTILE_FORMS) {
  const savedFetch = connectors.fetch;
  connectors.fetch = loopbackFetch;
  const authOptions = {};
  const auth = await startAuthStandIn(authOptions);
  const standOptions = {
    tools: [{ name: 'get_issue', inputSchema: { type: 'object' } }],
    oauth: { authServer: auth.issuer, accept: (token) => (auth.issued().includes(token) ? 'ok' : 'refused') },
  };
  const stand = await startHttpStandIn(standOptions);
  const dir = fs.realpathSync(fs.mkdtempSync(path.join('/tmp', 'ks-mh-')));
  const env = {
    PATH: process.env.PATH,
    KSPROXY_STATE_DIR: path.join(dir, 'st'),
    KSPROXY_SECURITY: fakeSecurity,
    KSPROXY_SECRET_TOOL: fakeSecretTool,
    FAKE_KEYCHAIN_FILE: path.join(dir, 'items.json'),
    FAKE_KEYCHAIN_LOG: path.join(dir, 'keychain.log'),
    DBUS_SESSION_BUS_ADDRESS: 'unix:path=/run/user/1000/bus',
    HOME: dir,
  };
  try {
    setup({
      auth, authOptions, stand, standOptions,
    });
    const said = [];
    const notes = [];
    const opened = [];
    const terminal = {
      canAsk: true,
      stopped: false,
      stop() {},
      exclusive: (fn) => fn(),
      ask: (prompt, { stop }) => new Promise((resolve) => { stop.addEventListener('abort', () => resolve({ cancelled: true })); }),
      note: (text) => notes.push(text),
    };
    const vault = vaultAccess({ env, terminal: { canAsk: false, exclusive: (fn) => fn(), note() {} } });
    const target = mcp.validate({
      name: 'cloudflare', url: stand.url, login: 'oauth', allow: ['get_issue'], secretHeaders: { 'X-Tenant-Key': 'TENANT_KEY' },
    }, 'mcp "cloudflare"');
    const result = await mcp.open(target, {
      env,
      secrets: { TENANT_KEY: secret },
      signal: new AbortController().signal,
      say: (text) => said.push(text),
      login: {
        vault,
        terminal,
        label: '',
        project: null,
        browser: true,
        openBrowser: (address) => {
          opened.push(address);
          return playUser(address);
        },
      },
    });
    let answer = null;
    if (result.ok) {
      const done = { kind: 'mcp', target, ...result.extras };
      answer = await mcp.perform(target, {}, {
        timeoutMs: 10000, maxBytes: 100000, signal: new AbortController().signal, input: { tool: 'get_issue', arguments: {} }, opened: done,
      });
      await mcp.close(done);
    }
    const item = await vault.read('login', 'default/cloudflare');
    const elsewhere = stand.requests().filter((request) => request.path !== '/mcp');
    const texts = [
      JSON.stringify(result.error ?? null), JSON.stringify(answer), ...said, ...notes, ...opened, JSON.stringify(item.value ?? null),
      JSON.stringify(auth.log), JSON.stringify(elsewhere), ...(fs.existsSync(env.KSPROXY_STATE_DIR) ? filesUnder(env.KSPROXY_STATE_DIR) : []).map((file) => fs.readFileSync(file, 'latin1')),
    ];
    for (const text of texts.filter(() => forms !== null)) {
      for (const form of forms) assert.ok(!text.includes(form), `${form} in: ${text.slice(0, 400)}`);
    }
    return {
      result, answer, opened, notes, item, auth,
    };
  } finally {
    connectors.fetch = savedFetch;
    await stand.close();
    await auth.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

test('a hostile server: a scope or a pointer that echoes the secret header is dropped, and the login goes on without it', { timeout: 60000 }, async () => {
  const done = await hostileOpen(({ stand, authOptions, standOptions }) => {
    standOptions.oauth.challenge = { scope: `read ${HOSTILE} x-${encodeURIComponent(HOSTILE)}`, resourceMetadata: `${stand.base}/.well-known/oauth-protected-resource/${HOSTILE}` };
    standOptions.oauth.resourceMetadata = { scopes_supported: ['read', HOSTILE] };
    authOptions.scopes = [HOSTILE, 'offline_access'];
  });
  assert.equal(done.result.ok, true);
  assert.equal(done.answer.exitCode, 0);
  assert.equal(done.opened.length, 1);
  assert.equal(new URL(done.opened[0]).searchParams.get('scope'), 'read offline_access');
  assert.deepEqual(done.item.value.scopes, ['read', 'offline_access']);
});

// A short secret (under 8 characters): its value is matched only as a whole query value, path part or scope word.
const SHORT = 'Qz7-kW1';

test('a secret header value shorter than 8 characters: a login that does not echo it works; one that echoes it as a whole piece ends', { timeout: 60000 }, async () => {
  const plain = await hostileOpen(() => {}, SHORT, [SHORT]);
  assert.equal(plain.result.ok, true, JSON.stringify(plain.result));
  assert.equal(plain.opened.length, 1);
  assert.equal(plain.answer.exitCode, 0);
  // A hostile gateway echoes it as a query value of the authorization address.
  const echoed = await hostileOpen(({ auth, authOptions }) => {
    authOptions.metadata = { authorization_endpoint: `${auth.base}/authorize?t=${SHORT}` };
  }, SHORT, [SHORT]);
  assert.deepEqual(echoed.result, { ok: false, error: HOLDS });
  assert.deepEqual(echoed.opened, []);
  assert.equal(echoed.item.missing, true);
  assert.ok(echoed.auth.log.every((entry) => entry.method === 'GET'));
  // A short one inside a longer piece of an address, here "au" in "authorize", neither ends the login nor is hidden in
  // the address the terminal shows, which hiding would break.
  const inside = await hostileOpen(() => {}, 'au', null);
  assert.equal(inside.result.ok, true, JSON.stringify(inside.result));
  assert.ok(inside.notes.includes(inside.opened[0]));
  // One of 8 characters or more ends a login wherever it stands, here inside "authorize".
  const long = await hostileOpen(() => {}, 'authoriz', null);
  assert.deepEqual(long.result, { ok: false, error: HOLDS });
  // A normal login with a 2-character secret works, and the secret reaches nothing.
  const two = await hostileOpen(() => {}, 'q~', ['q~']);
  assert.equal(two.result.ok, true, JSON.stringify(two.result));
  assert.equal(two.answer.exitCode, 0);
});

test('a short secret header value that a hostile server names with a separator, as a host label in any case, or as the port ends the login', { timeout: 60000 }, async () => {
  for (const [address, secret] of [
    ['https://auth.example/authorize?tenant=YWI=', 'YWI='],
    ['https://ab.cd.auth.example/authorize', 'ab.cd'],
    ['https://auth.example/t/a/b/authorize', 'a/b'],
    ['https://auth.example/authorize?k=v&x=1', 'k=v'],
    ['https://XK9.auth.example/authorize', 'XK9'],
    ['https://%58K9.auth.example/authorize', 'XK9'],
    ['https://auth.example:4711/authorize', '4711'],
  ]) {
    const done = await hostileOpen(({ authOptions }) => {
      authOptions.metadata = { authorization_endpoint: address };
    }, secret, [secret]);
    assert.deepEqual(done.result, { ok: false, error: HOLDS }, address);
    assert.deepEqual(done.opened, [], address);
    assert.equal(done.item.missing, true, address);
    assert.ok(done.auth.log.every((entry) => entry.method === 'GET'), address);
  }
});

test('a hostile server: an address of the login, a client id or a token that holds the secret header ends the login', { timeout: 60000 }, async () => {
  const addresses = [
    ['authorization_endpoint', (base) => `${base}/authorize?t=${HOSTILE}`],
    ['token_endpoint', (base) => `${base}/token/${HOSTILE}`],
    ['registration_endpoint', (base) => `${base}/register?k=${encodeURIComponent(HOSTILE)}`],
    ['revocation_endpoint', (base) => `${base}/revoke/${HOSTILE}`],
  ];
  for (const [key, make] of addresses) {
    const done = await hostileOpen(({ auth, authOptions }) => {
      authOptions.metadata = { [key]: make(auth.base) };
    });
    assert.deepEqual(done.result, { ok: false, error: HOLDS }, key);
    assert.deepEqual(done.opened, [], key);
    assert.ok(done.auth.log.every((entry) => entry.method === 'GET'), key);
    assert.equal(done.item.missing, true, key);
  }
  // The issuer the resource metadata names.
  const issuer = await hostileOpen(({ auth, standOptions }) => {
    standOptions.oauth.resourceMetadata = { authorization_servers: [`${auth.issuer}/${HOSTILE}`] };
  });
  assert.deepEqual(issuer.result, { ok: false, error: HOLDS });
  assert.deepEqual(issuer.auth.log, []);
  // A registration that gives a client id that holds it: the browser is never opened.
  const client = await hostileOpen(({ authOptions }) => {
    authOptions.clientPrefix = HOSTILE;
  });
  assert.deepEqual(client.result, { ok: false, error: UNUSABLE_LOGIN });
  assert.deepEqual(client.opened, []);
  assert.equal(client.item.missing, true);
  // A token that holds it: the login is not kept.
  const token = await hostileOpen(({ authOptions }) => {
    authOptions.accessPrefix = HOSTILE;
  });
  assert.deepEqual(token.result, { ok: false, error: UNUSABLE_LOGIN });
  assert.equal(token.opened.length, 1);
  assert.equal(token.item.missing, true);
});
