import test, { after, afterEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { liveKind } from './fixtures/kind-live.js';
import { startHttpStandIn } from './fixtures/mcp-server.js';
import { KINDS } from '../src/kinds/index.js';
import { LOGIN_ENDED } from '../src/kinds/mcp/login.js';
import { REFUSED_REASONS, limits } from '../src/kinds/mcp/index.js';
import { startFollower } from '../src/log-follow.js';
import { callTool } from '../src/tools.js';
import {
  cleanupAll, launch, makeWorld, ready, waitFor,
} from './start-helpers.js';
import { rowRe } from './start-rows.js';

// A credential refused while start runs, in the core: start writes one DOWN line with the reason, the health loop passes
// over the target, session.json gets state down and the reason, and every later call is refused at once. The servers are
// the HTTP stand-ins on 127.0.0.1 with a token or basic login; the browser login has its cases in
// test/mcp-oauth-start.test.js. The cases of the core that the mcp kind cannot steer (a refusal before the session is
// written, a reason outside the list, a refusal after the stop) use a test kind, rfs.

const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const fakeSecretCmd = fileURLToPath(new URL('./fixtures/fake-secret-cmd.js', import.meta.url));
const GOOD = 'good-value';
const CF = 'CF_API_TOKEN';
const JIRA = 'JIRA_TOKEN';
const TYPED = 'TYPED_TOKEN';
const STORED = 'STORED_TOKEN';
const USER = 'CF_USER';
const TOKEN_REFUSED = 'the server refused the token';
const notAvailable = (name) => `the target ${name} is not available: its login must be renewed by the owner`;
const LIMIT = { timeout: 60000 };
const TOOLS = [{ name: 'tool_1', inputSchema: { type: 'object', properties: { key: { type: 'string' }, standIn: { type: 'object' } } } }];
const saved = { ...limits };
const servers = [];

after(() => cleanupAll());
afterEach(async () => {
  Object.assign(limits, saved);
  for (const server of servers.splice(0)) await server.close();
});

// The test kind: open keeps the onRefused of each target in told, so that the test can call it; early is refused
// during its open, odd is told a reason outside the list, and a target whose name starts with gone fails its open.
// probe records each target it is asked about, and refuses the target named in steer.refuseAtProbe while it answers up.
// sessionFiles refuses a target named atfiles, after the records are made and before session.json is written.
const told = {};
const steer = { probes: [], refuseAtProbe: null };
const rfs = {
  ...liveKind('rfs'),
  async open(target, ctx) {
    const live = { refused: null };
    const tell = (reason) => {
      if (REFUSED_REASONS.includes(reason)) live.refused ??= reason;
      ctx.onRefused(reason);
    };
    told[target.name] = tell;
    if (target.name === 'early') tell(TOKEN_REFUSED);
    if (target.name === 'odd') tell('the server is tired');
    if (target.name.startsWith('gone')) return { ok: false, error: 'it went away' };
    return { ok: true, extras: { live } };
  },
  async probe(target) {
    steer.probes.push(target.name);
    if (steer.refuseAtProbe === target.name) told[target.name](TOKEN_REFUSED);
    return 'up';
  },
  refusedReason(opened) {
    return opened.live.refused;
  },
  sessionFiles(entries) {
    if (entries.some((entry) => entry.target.name === 'atfiles')) told.atfiles(TOKEN_REFUSED);
    return [];
  },
};
KINDS.push(rfs);

// A stand-in that takes the bearer token good-value until refusing is set.
async function serve() {
  const state = { refusing: false };
  const accept = (token) => (token === GOOD && !state.refusing ? 'ok' : 'refused');
  const server = await startHttpStandIn({ tools: TOOLS, oauth: { authServer: 'http://127.0.0.1:9', accept } });
  servers.push(server);
  return { server, state };
}

// A stand-in without the login mode: options.status answers every request.
async function servePlain() {
  const server = await startHttpStandIn({ tools: TOOLS });
  servers.push(server);
  return server;
}

const remote = (name, server, more = {}) => ({
  name, url: server.url, login: 'token', tokenEnv: CF, allow: ['tool_1'], ...more,
});

async function world(inventory, extraEnv = {}) {
  const w = await makeWorld({ ssh: [], extraEnv: { NO_COLOR: '1', ...extraEnv } });
  fs.writeFileSync(path.join(w.env[CONFIG_KEY], 'inventory.json'), JSON.stringify(inventory));
  return w;
}

const begin = (w, host = {}) => launch(w, { all: true }, { limits: { followMs: 50 }, ...host });
const call = (w, target, args = {}) => callTool('mcp_call', { target, tool: 'tool_1', arguments: args }, w.env);
const auditOf = (w) => fs.readFileSync(w.auditLog, 'utf8').trim().split('\n').map((line) => JSON.parse(line));
const downs = (w, name) => auditOf(w).filter((entry) => entry.event === 'target_down' && entry.target === name);
const backs = (w, name) => auditOf(w).filter((entry) => entry.event === 'target_recovered' && entry.target === name);
const lineCount = (text, pattern) => text.split('\n').filter((line) => pattern.test(line)).length;
const sessionOf = (w) => JSON.parse(fs.readFileSync(path.join(w.sessionDir, 'session.json'), 'utf8'));
const pings = (server) => server.requests().filter((request) => request.message?.method === 'server/discover').length;
const ok = (args = {}) => ({ text: `exit code: 0\n--- stdout ---\ncalled tool_1 with ${JSON.stringify(args)}`, isError: false });
const metRefusal = (name) => ({ text: `exit code: 1\n--- stderr ---\n${notAvailable(name)}`, isError: true });
const refusedAtOnce = (name, word = 'mcp') => ({ text: `REFUSED (${word} ${name}): ${notAvailable(name)}`, isError: true });

// Waits for count more health rounds: the server/discover requests that the target of server answers, one each round.
async function rounds(server, count) {
  limits.pingEveryMs = 0;
  const from = pings(server);
  await waitFor(() => pings(server) >= from + count, 20000, `${count} more health rounds`);
}

// The terminal and the store of a start, recording what is asked, read and written.
function recorders() {
  const seen = { asked: [], read: [], written: [] };
  const terminal = {
    canAsk: true,
    exclusive: (fn) => fn(),
    ask: async (prompt) => {
      seen.asked.push(prompt);
      return { value: GOOD };
    },
    note() {},
    stop() {},
  };
  const vault = {
    read: async (type, name) => {
      seen.read.push(name);
      return name === STORED ? { value: GOOD } : { missing: true };
    },
    write: async (type, name) => {
      seen.written.push(name);
      return { ok: true };
    },
  };
  return { seen, terminal, vault };
}

test('one DOWN line with a fixed reason: the call that meets the refusal, then health rounds and calls add none, and no UP', LIMIT, async () => {
  const { server, state } = await serve();
  const other = await serve();
  const w = await world({ mcp: [remote('cloudflare', server), remote('jira', other.server, { tokenEnv: JIRA })] }, { [CF]: GOOD, [JIRA]: GOOD });
  const run = begin(w);
  await ready(run);
  assert.deepEqual(await call(w, 'cloudflare'), ok());
  state.refusing = true;
  assert.deepEqual(await call(w, 'cloudflare'), metRefusal('cloudflare'));
  // The line is there when the answer comes, not at the next health round.
  const line = /mcp +cloudflare +DOWN +the server refused the token$/;
  assert.equal(lineCount(run.proc.stderr.text, line), 1);
  assert.deepEqual(downs(w, 'cloudflare').map((entry) => [entry.kind, entry.message]), [['mcp', TOKEN_REFUSED]]);
  await rounds(other.server, 3);
  for (let i = 0; i < 2; i += 1) assert.deepEqual(await call(w, 'cloudflare'), refusedAtOnce('cloudflare'));
  assert.equal(lineCount(run.proc.stderr.text, line), 1);
  assert.equal(lineCount(run.proc.stderr.text, /^mcp +UP +/), 2, 'the two UP rows of the open');
  assert.equal(lineCount(run.proc.stderr.text, /DOWN/), 1, 'the one DOWN');
  assert.equal(lineCount(run.proc.stderr.text, /^\d\d:\d\d:\d\d +\S+ +\S+ +UP\b/), 0, 'no UP after it');
  assert.equal(downs(w, 'cloudflare').length, 1);
  assert.deepEqual(backs(w, 'cloudflare'), []);
  // The other target of the session stays up and its calls run.
  assert.deepEqual(await call(w, 'jira', { key: 'SHOP-1' }), ok({ key: 'SHOP-1' }));
  assert.deepEqual(downs(w, 'jira'), []);
  assert.equal(sessionOf(w).targets[1].state, 'up');
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

test('later calls are refused at once: the fixed text, audited as target down with the reason, no call_start, nothing sent', LIMIT, async () => {
  const { server, state } = await serve();
  const w = await world({ mcp: [remote('cloudflare', server)] }, { [CF]: GOOD });
  const run = begin(w);
  await ready(run);
  state.refusing = true;
  assert.deepEqual(await call(w, 'cloudflare'), metRefusal('cloudflare'));
  const sent = server.requests().length;
  const before = auditOf(w).length;
  assert.deepEqual(await call(w, 'cloudflare', { key: 'SHOP-2' }), refusedAtOnce('cloudflare'));
  assert.equal(server.requests().length, sent);
  const added = auditOf(w).slice(before);
  assert.deepEqual(added.map((entry) => [entry.event, entry.decision, entry.short, entry.reason]), [['call', 'refused', 'target down', TOKEN_REFUSED]]);
  assert.equal(added[0].target, 'cloudflare');
  // A call that no rule allows is still refused by its rule first.
  const ruled = await callTool('mcp_call', { target: 'cloudflare', tool: 'tool_2', arguments: {} }, w.env);
  assert.match(ruled.text, /^REFUSED \(mcp cloudflare\): no rule allows tool_2/);
  assert.equal(server.requests().length, sent);
  assert.ok(!auditOf(w).some((entry) => entry.event === 'call_start' && entry.request.arguments.key === 'SHOP-2'));
  await waitFor(() => /mcp +cloudflare +DENIED/.test(run.proc.stdout.text), 10000, 'the refused call in the live lines');
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

test('session.json after the refusal: state down and the reason, everything else as before, and mcp-tools.json still read', LIMIT, async () => {
  const { server, state } = await serve();
  const other = await serve();
  const w = await world({ mcp: [remote('cloudflare', server), remote('jira', other.server, { tokenEnv: JIRA })] }, { [CF]: GOOD, [JIRA]: GOOD });
  const run = begin(w);
  await ready(run);
  const before = sessionOf(w);
  assert.equal(before.targets[0].state, 'up');
  assert.equal(Object.hasOwn(before.targets[0], 'reason'), false);
  const tools = fs.readFileSync(path.join(w.sessionDir, 'mcp-tools.json'), 'utf8');
  state.refusing = true;
  await call(w, 'cloudflare');
  const now = sessionOf(w);
  const expected = structuredClone(before);
  expected.targets[0].state = 'down';
  expected.targets[0].reason = TOKEN_REFUSED;
  assert.deepEqual(now, expected);
  assert.deepEqual([now.pid, now.processStartedAt, now.startedAt], [before.pid, before.processStartedAt, before.startedAt]);
  assert.equal(fs.readFileSync(path.join(w.sessionDir, 'mcp-tools.json'), 'utf8'), tools);
  // ksproxy mcp still matches mcp-tools.json to the session: the tool of the other target is called by its own name.
  assert.deepEqual(await callTool('jira__tool_1', { key: 'SHOP-3' }, w.env), ok({ key: 'SHOP-3' }));
  const listed = JSON.parse((await callTool('list_targets', {}, w.env)).text);
  assert.deepEqual(listed.targets.map((t) => [t.name, t.state]), [['cloudflare', 'down'], ['jira', 'up']]);
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

test('a ping that meets the refusal: one DOWN line, also when the target was already down for another reason', LIMIT, async () => {
  const { server, state } = await serve();
  const other = await serve();
  const w = await world({ mcp: [remote('cloudflare', server), remote('jira', other.server, { tokenEnv: JIRA })] }, { [CF]: GOOD, [JIRA]: GOOD });
  const run = begin(w);
  await ready(run);
  limits.pingEveryMs = 0;
  // First the server fails: a ping that is not answered makes the target down for that reason.
  server.options.status = 503;
  await waitFor(() => downs(w, 'cloudflare').length === 1, 20000, 'the DOWN line of the failed ping');
  assert.equal(downs(w, 'cloudflare')[0].message, 'the MCP server answered server/discover with HTTP 503');
  // Then the server refuses the token: the reason changed, so one more DOWN line says it.
  delete server.options.status;
  state.refusing = true;
  await waitFor(() => downs(w, 'cloudflare').length === 2, 20000, 'the DOWN line of the refusal');
  assert.equal(downs(w, 'cloudflare')[1].message, TOKEN_REFUSED);
  const sent = server.requests().length;
  await rounds(other.server, 3);
  assert.equal(server.requests().length, sent, 'no ping after the refusal');
  assert.equal(downs(w, 'cloudflare').length, 2);
  assert.deepEqual(backs(w, 'cloudflare'), []);
  assert.equal(lineCount(run.proc.stderr.text, /mcp +cloudflare +DOWN +the server refused the token$/), 1);
  assert.deepEqual(await call(w, 'cloudflare'), refusedAtOnce('cloudflare'));
  assert.equal(sessionOf(w).targets[0].reason, TOKEN_REFUSED);
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

test('a basic login answered 401 after the open is refused with the same reason', LIMIT, async () => {
  const server = await servePlain();
  const w = await world({ mcp: [remote('cloudflare', server, { login: 'basic', userEnv: USER })] }, { [CF]: GOOD, [USER]: 'someone@example.com' });
  const run = begin(w);
  await ready(run);
  server.options.status = 401;
  assert.deepEqual(await call(w, 'cloudflare'), metRefusal('cloudflare'));
  assert.deepEqual(downs(w, 'cloudflare').map((entry) => entry.message), [TOKEN_REFUSED]);
  assert.deepEqual(await call(w, 'cloudflare'), refusedAtOnce('cloudflare'));
  assert.equal(sessionOf(w).targets[0].state, 'down');
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

test('nothing is renewed, asked or run again: a token from a command, from a typed answer and from the store', LIMIT, async () => {
  const { server, state } = await serve();
  const other = await serve();
  const w = await world({
    mcp: [
      remote('cloudflare', server),
      remote('typed1', server, { tokenEnv: TYPED }),
      remote('stored1', server, { tokenEnv: STORED }),
      remote('jira', other.server, { tokenEnv: JIRA }),
    ],
    secrets: { [CF]: { command: [process.execPath, fakeSecretCmd] } },
  }, { [JIRA]: GOOD, FAKE_SECRET_OUT: Buffer.from(GOOD).toString('base64') });
  const pidFile = path.join(w.base, 'command.pid');
  w.env.FAKE_SECRET_PID_FILE = pidFile;
  const { seen, terminal, vault } = recorders();
  const run = begin(w, { terminal, vault });
  await ready(run);
  // The command ran once, the question was asked once and its answer remembered, and the store was read for both.
  assert.ok(fs.existsSync(pidFile));
  fs.rmSync(pidFile);
  assert.deepEqual(seen, {
    asked: ['TYPED_TOKEN for typed1 (hidden, Enter to skip): '], read: [TYPED, STORED], written: [TYPED],
  });
  state.refusing = true;
  for (const name of ['cloudflare', 'typed1', 'stored1']) assert.deepEqual(await call(w, name), metRefusal(name));
  const sent = server.requests().length;
  await rounds(other.server, 3);
  for (const name of ['cloudflare', 'typed1', 'stored1']) {
    assert.deepEqual(await call(w, name), refusedAtOnce(name));
    assert.deepEqual(downs(w, name).map((entry) => entry.message), [TOKEN_REFUSED]);
  }
  assert.equal(server.requests().length, sent);
  assert.equal(fs.existsSync(pidFile), false, 'the command did not run again');
  assert.deepEqual(seen, {
    asked: ['TYPED_TOKEN for typed1 (hidden, Enter to skip): '], read: [TYPED, STORED], written: [TYPED],
  });
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  // Nothing was sent at close either: no request of a refused target leaves the process.
  assert.equal(server.requests().length, sent);
});

test('no line, record or answer holds the token or the name of its variable', LIMIT, async () => {
  const { server, state } = await serve();
  const w = await world({ mcp: [remote('cloudflare', server)] }, { [CF]: GOOD });
  const run = begin(w);
  await ready(run);
  state.refusing = true;
  const answers = [await call(w, 'cloudflare'), await call(w, 'cloudflare')];
  const session = fs.readFileSync(path.join(w.sessionDir, 'session.json'), 'utf8');
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  const downLines = run.proc.stderr.text.split('\n').filter((line) => line.includes('DOWN'));
  // The record names the variable in tokenEnv, as it always did; its state and reason name nothing of it.
  const record = JSON.parse(session).targets[0];
  const texts = [JSON.stringify(answers), downLines.join('\n'), JSON.stringify(downs(w, 'cloudflare')),
    JSON.stringify(auditOf(w).filter((entry) => entry.event === 'call')), JSON.stringify([record.state, record.reason])];
  for (const text of texts) {
    assert.ok(!text.includes(GOOD), text);
    assert.ok(!text.includes(CF), text);
  }
  assert.ok(!session.includes(GOOD));
  assert.ok(!run.proc.stderr.text.includes(GOOD));
  assert.ok(!run.proc.stdout.text.includes(GOOD));
  assert.ok(!fs.readFileSync(w.auditLog, 'utf8').includes(GOOD));
});

test('the core: a refusal before the session is written is kept, a reason outside the list and a target not open do nothing, and a refusal comes once', LIMIT, async () => {
  steer.probes.length = 0;
  steer.refuseAtProbe = null;
  const w = await world({ rfs: ['early', 'odd', 'gone', 'plain'].map((name) => ({ name, allow: ['ping'] })) });
  const run = begin(w);
  await ready(run);
  const session = sessionOf(w);
  assert.deepEqual(session.targets.map((t) => [t.name, t.state, t.reason]), [
    ['early', 'down', TOKEN_REFUSED], ['odd', 'up', undefined], ['plain', 'up', undefined],
  ]);
  const audit = auditOf(w);
  const started = audit.findIndex((entry) => entry.event === 'session_start');
  assert.deepEqual(audit[started].targets.map((t) => [t.name, t.state]), [['early', 'down'], ['odd', 'up'], ['plain', 'up']]);
  assert.deepEqual(downs(w, 'early').map((entry) => entry.message), [TOKEN_REFUSED]);
  const downAt = audit.findIndex((entry) => entry.event === 'target_down' && entry.target === 'early');
  assert.ok(downAt > started, 'the DOWN line of a refusal kept before the session comes after its start');
  assert.match(run.proc.stderr.text, rowRe('rfs', 'SKIPPED', 'gone', 'it went away'));
  // A target whose open failed, a reason outside the list, and a second refusal change nothing.
  told.gone(TOKEN_REFUSED);
  told.odd('the server is tired');
  told.early(LOGIN_ENDED);
  assert.deepEqual(sessionOf(w), session);
  assert.deepEqual(downs(w, 'gone'), []);
  assert.deepEqual(downs(w, 'odd'), []);
  assert.equal(downs(w, 'early').length, 1);
  assert.deepEqual(await callTool('rfs_call', { target: 'early', command: 'ping' }, w.env), refusedAtOnce('early', 'rfs'));
  assert.deepEqual(auditOf(w).filter((entry) => entry.event === 'call').map((entry) => [entry.short, entry.reason]), [['target down', TOKEN_REFUSED]]);
  assert.equal((await callTool('rfs_call', { target: 'odd', command: 'ping' }, w.env)).isError, false);
  // A refusal told while the probe answers up: one DOWN line, and no UP for the answer of that probe or of any later round.
  steer.refuseAtProbe = 'plain';
  await waitFor(() => downs(w, 'plain').length === 1, 20000, 'the DOWN line of plain');
  const probed = (name) => steer.probes.filter((each) => each === name).length;
  const plainProbes = probed('plain');
  const from = probed('odd');
  await waitFor(() => probed('odd') >= from + 3, 20000, 'three more health rounds');
  assert.deepEqual(downs(w, 'plain').map((entry) => entry.message), [TOKEN_REFUSED]);
  assert.deepEqual([...backs(w, 'plain'), ...backs(w, 'early')], []);
  assert.equal(probed('plain'), plainProbes, 'a refused target is passed over by the health loop');
  assert.ok(!steer.probes.includes('early'), 'a target refused before the health loop is never probed');
  assert.equal(sessionOf(w).targets[2].reason, TOKEN_REFUSED);
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

test('the core: a refusal after the stop writes no line and no file', LIMIT, async () => {
  steer.refuseAtProbe = null;
  const w = await world({ rfs: [{ name: 'late', allow: ['ping'] }] });
  const run = begin(w);
  await ready(run);
  run.proc.emit('SIGINT');
  told.late(TOKEN_REFUSED);
  assert.equal(await run.done, 0);
  assert.deepEqual(downs(w, 'late'), []);
  assert.doesNotMatch(run.proc.stderr.text, /DOWN/);
  assert.equal(fs.existsSync(path.join(w.sessionDir, 'session.json')), false);
});

test('the core: a refusal while the session is written, before or after session.json, makes the record, the file, the item and one DOWN line agree', LIMIT, async () => {
  steer.probes.length = 0;
  steer.refuseAtProbe = null;
  const w = await world({ rfs: ['atfiles', 'atfollow', 'plain'].map((name) => ({ name, allow: ['ping'] })) });
  // The follower starts after session.json is written and before the health loop: its start refuses atfollow.
  const run = begin(w, {
    startFollower: (...args) => {
      told.atfollow(TOKEN_REFUSED);
      return startFollower(...args);
    },
  });
  await ready(run);
  assert.deepEqual(sessionOf(w).targets.map((t) => [t.name, t.state, t.reason]), [
    ['atfiles', 'down', TOKEN_REFUSED], ['atfollow', 'down', TOKEN_REFUSED], ['plain', 'up', undefined],
  ]);
  const audit = auditOf(w);
  const started = audit.findIndex((entry) => entry.event === 'session_start');
  for (const name of ['atfiles', 'atfollow']) {
    assert.deepEqual(downs(w, name).map((entry) => entry.message), [TOKEN_REFUSED]);
    const downAt = audit.findIndex((entry) => entry.event === 'target_down' && entry.target === name);
    assert.ok(downAt > started, 'the DOWN line comes after session_start');
    assert.equal(lineCount(run.proc.stderr.text, new RegExp(`rfs +${name} +DOWN +the server refused the token$`)), 1);
    assert.deepEqual(await callTool('rfs_call', { target: name, command: 'ping' }, w.env), refusedAtOnce(name, 'rfs'));
  }
  // The health loop passes over both items: three rounds probe plain only, and no UP comes.
  const probed = (name) => steer.probes.filter((each) => each === name).length;
  await waitFor(() => probed('plain') >= 3, 20000, 'three health rounds');
  assert.equal(probed('atfiles') + probed('atfollow'), 0);
  assert.deepEqual([...backs(w, 'atfiles'), ...backs(w, 'atfollow')], []);
  assert.equal(downs(w, 'atfiles').length + downs(w, 'atfollow').length, 2);
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});
