import test, { after, afterEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { connectors, limits } from '../src/kinds/mcp/index.js';
import { activityText } from '../src/kinds/mcp/activity.js';
import { askControl } from '../src/server/control.js';
import { controlSocketPath } from '../src/inventory/paths.js';
import { parseLogFormat } from '../src/log/log-format.js';
import { callTool } from '../src/server/tools.js';
import { ERROR_BODY, startHttpStandIn } from './fixtures/mcp-server.js';
import {
  cleanupAll, launch, makeWorld, ready, waitFor,
} from './start-helpers.js';
import { NO_LATE_OPENING } from './start-rows.js';

// start -v: one line for each request that ksproxy makes to an MCP server of an open mcp target, in the start terminal
// only. Without -v nothing is printed or built.

const STAND_IN = fileURLToPath(new URL('./fixtures/mcp-server.js', import.meta.url));
const SECRET = 'S3cr3t-mcp-verbose-value-0099';
const SECRET_VAR = 'MCP_VERBOSE_TOKEN';
const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const saved = { ...limits };
const savedConnectors = { ...connectors };

after(() => cleanupAll());
afterEach(() => {
  Object.assign(limits, saved);
  Object.assign(connectors, savedConnectors);
});

const TOOLS = [{ name: 'get_issue', description: 'Get one issue', inputSchema: { type: 'object', properties: { issue_key: { type: 'string' }, standIn: { type: 'object' } } } }];

async function mcpWorld(targets) {
  const world = await makeWorld({ ssh: [], extraEnv: { NO_COLOR: '1', [SECRET_VAR]: SECRET } });
  const file = path.join(world.env[CONFIG_KEY], 'inventory.json');
  fs.writeFileSync(file, JSON.stringify({ ...JSON.parse(fs.readFileSync(file, 'utf8')), mcp: targets }));
  return world;
}

const remote = (name, server) => ({
  name, url: server.url, login: 'token', tokenEnv: SECRET_VAR, allow: ['get_issue'],
});
const local = (name) => ({
  name, command: [process.execPath, STAND_IN, JSON.stringify({ tools: TOOLS })], allow: ['get_issue'],
});
const begin = (world, options = {}, host = {}) => launch(world, { all: true, ...options }, { limits: { followMs: 50, ...NO_LATE_OPENING }, ...host });
const call = (world, target, args) => callTool('mcp_call', { target, tool: 'get_issue', arguments: args }, world.env);
const linesOf = (run, name) => run.proc.stderr.text.split('\n').filter((line) => new RegExp(`^\\d\\d:\\d\\d:\\d\\d {2}mcp {2}${name} +`).test(line));

const TIME = '\\d\\d:\\d\\d:\\d\\d';
// A line of a request, as a row of the table while it runs or a log line after it; each pattern is matched whole.
const lineRe = (name, step, status, outcome) => new RegExp(
  `(?:^|\\n)(?:${TIME} +)?mcp +${name} +${step} +${status} +\\d+ ms +${outcome}\\n`,
);
const errOf = (run) => run.proc.stderr.text;

async function stopped(run) {
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
}

test('start -v: a line for each request to a remote and to a local server, with the status, the time and the outcome', async () => {
  const server = await startHttpStandIn({ tools: TOOLS, era: 'legacy' });
  try {
    limits.pingEveryMs = 0;
    const world = await mcpWorld([remote('rem', server), local('loc')]);
    const run = begin(world, { verbose: true });
    await ready(run);
    await call(world, 'rem', { issue_key: 'A-1' });
    await call(world, 'rem', { issue_key: 'A-1', standIn: { echoAuth: true } });
    await call(world, 'rem', { issue_key: 'A-1', standIn: { status: 503 } });
    await call(world, 'loc', { issue_key: 'A-1' });
    await waitFor(() => lineRe('rem', 'ping', 'HTTP 200', 'answered').test(errOf(run)), 10000, 'a ping');
    const err = errOf(run);
    assert.match(err, lineRe('rem', 'server/discover', 'HTTP 400', 'HTTP 400'));
    assert.match(err, lineRe('rem', 'initialize', 'HTTP 200', 'answered'));
    assert.match(err, lineRe('rem', 'tools/list', 'HTTP 200', '1 tool'));
    assert.match(err, lineRe('rem', 'tools/call get_issue', 'HTTP 200', 'answered'));
    assert.match(err, lineRe('rem', 'tools/call get_issue', 'HTTP 200', 'JSON-RPC error -32001'));
    assert.match(err, lineRe('rem', 'tools/call get_issue', 'HTTP 503', 'HTTP 503'));
    assert.match(err, lineRe('loc', 'initialize', '-', 'JSON-RPC error -32601'));
    assert.match(err, lineRe('loc', 'server/discover', '-', 'answered'));
    assert.match(err, lineRe('loc', 'tools/list', '-', '1 tool'));
    assert.match(err, lineRe('loc', 'tools/call get_issue', '-', 'answered'));
    // An example of a line, as the default format prints it.
    assert.match(err, new RegExp(`\\n${TIME} {2}mcp +rem +tools/call get_issue {6}HTTP 503 +\\d+ ms {2}HTTP 503\\n`));
    await stopped(run);
    assert.match(errOf(run), lineRe('rem', 'DELETE', 'HTTP 200', 'answered'));
    assert.ok(server.requests().some((request) => request.method === 'DELETE'));
  } finally {
    await server.close();
  }
});

test('start -v, 2026-07-28 server: the health check is server/discover, and a 404 to it is a DOWN row that says the HTTP status', async () => {
  const server = await startHttpStandIn({ tools: TOOLS });
  try {
    limits.pingEveryMs = 0;
    const world = await mcpWorld([remote('rem', server)]);
    const run = begin(world, { verbose: true });
    await ready(run);
    server.options.status = 404;
    const down = new RegExp(`(?:^|\\n)${TIME} {2}mcp +rem +DOWN +the MCP server answered server/discover with HTTP 404\\n`);
    await waitFor(() => down.test(errOf(run)), 10000, 'the DOWN row');
    assert.match(errOf(run), lineRe('rem', 'server/discover', 'HTTP 404', 'HTTP 404'));
    assert.doesNotMatch(errOf(run), / ping /);
    delete server.options.status;
    await waitFor(() => /\n\d\d:\d\d:\d\d {2}mcp +rem +UP +the MCP server answers again\n/.test(errOf(run)), 10000, 'the UP row');
    assert.equal(server.requests().some((request) => request.message?.method === 'ping'), false, 'ping is never sent');
    await stopped(run);
  } finally {
    await server.close();
  }
});

test('start without -v prints no line of a request, and the engine is given no callback', async () => {
  const server = await startHttpStandIn({ tools: TOOLS, era: 'legacy' });
  try {
    limits.pingEveryMs = 0;
    const world = await mcpWorld([remote('rem', server), local('loc')]);
    const run = begin(world);
    await ready(run);
    await call(world, 'rem', { issue_key: 'A-1' });
    await call(world, 'loc', { issue_key: 'A-1' });
    await new Promise((resolve) => { setTimeout(resolve, 600); });
    await stopped(run);
    assert.doesNotMatch(errOf(run), /server\/discover|tools\/list|tools\/call|initialize|ping|DELETE|(?:^| )\d+ ms /m);
    assert.equal(server.requests().filter((request) => request.method === 'POST' && request.message?.method === 'ping').length > 0, true, 'the pings ran');
  } finally {
    await server.close();
  }
});

test('start -v: no URL, header, token, argument, answer or server error text in any line, and no line in a file', async () => {
  const server = await startHttpStandIn({ tools: TOOLS, era: 'legacy' });
  try {
    limits.pingEveryMs = 0;
    const world = await mcpWorld([remote('rem', server), local('loc')]);
    const run = begin(world, { verbose: true });
    await ready(run);
    const asked = { issue_key: 'ISSUE-7731', standIn: { echoAuth: true } };
    const results = [await call(world, 'rem', asked), await call(world, 'rem', { issue_key: 'ISSUE-7731', standIn: { status: 503 } })];
    await call(world, 'loc', { issue_key: 'ISSUE-7731' });
    await waitFor(() => lineRe('rem', 'ping', 'HTTP 200', 'answered').test(errOf(run)), 10000, 'a ping');
    // The files of the session, read while it runs: no line of a request is in any of them.
    const files = [world.auditLog, path.join(world.sessionDir, 'session.json'), path.join(world.sessionDir, 'mcp-tools.json')];
    const texts = files.map((file) => [file, fs.readFileSync(file, 'utf8')]);
    await stopped(run);
    const requestLines = errOf(run).split('\n').filter((line) => / ms /.test(line));
    assert.ok(requestLines.length > 10);
    const forbidden = [
      SECRET, 'Bearer', 'authorization', server.url, new URL(server.url).host, new URL(server.url).pathname, 'ISSUE-7731', 'credential',
      'refused', ERROR_BODY, 'Content-Type', 'mcp-session-id', 'session-1', 'Get one issue',
    ];
    for (const line of requestLines) {
      for (const text of forbidden) assert.ok(!line.includes(text), `${text} in: ${line}`);
    }
    // The agent's result is what it was: nothing of the lines in it.
    assert.ok(results.every((result) => !/ ms |HTTP 200 +\d/.test(result.text)));
    for (const [file, text] of texts) {
      assert.doesNotMatch(text, /server\/discover|JSON-RPC error|answered|(?:^|[^\w])\d+ ms\b/, file);
    }
  } finally {
    await server.close();
  }
});

test('start -v: a reconnect of a target prints its requests in the terminal of start like the others', async () => {
  const server = await startHttpStandIn({ tools: TOOLS, era: 'legacy' });
  try {
    const world = await mcpWorld([remote('rem', server)]);
    const run = begin(world, { verbose: true });
    await ready(run);
    const socket = controlSocketPath(world.env);
    await waitFor(() => fs.existsSync(socket), 20000, 'the control socket');
    const countOf = () => errOf(run).split('\n').filter((line) => /tools\/list +HTTP 200/.test(line)).length;
    assert.equal(countOf(), 1);
    const messages = [];
    assert.deepEqual(await askControl(socket, 'rem', (message) => messages.push(message)), { end: 0 });
    assert.equal(countOf(), 2);
    assert.match(errOf(run), lineRe('rem', 'DELETE', 'HTTP 200', 'answered'));
    await stopped(run);
  } finally {
    await server.close();
  }
});

test('start -v with several projects: the name of a line is PROJECT/TARGET, as every other line of a target', async () => {
  const world = await mcpWorld([local('loc')]);
  const run = begin(world, { verbose: true }, { several: true });
  await ready(run);
  await call(world, 'loc', { issue_key: 'A-1' });
  const err = errOf(run);
  assert.match(err, new RegExp(`\\n${TIME} +mcp +default/loc +tools/call get_issue +- +\\d+ ms +answered\\n`));
  await stopped(run);
});

test('start -v under --log-format: the fields of the pattern, the request in {command}, and a JSON object of the line that json gives', async () => {
  const world = await mcpWorld([local('loc')]);
  const custom = parseLogFormat('[{kind}] {name} :: {command}').format;
  const run = begin(world, { verbose: true, logFormat: custom });
  await ready(run);
  await call(world, 'loc', { issue_key: 'A-1' });
  assert.match(errOf(run), /(?:^|\n)\[mcp \] loc +:: tools\/call get_issue +- +\d+ ms +answered\n/);
  assert.match(errOf(run), /(?:^|\n)\[mcp \] loc +:: initialize +- +\d+ ms +JSON-RPC error -32601\n/);
  await stopped(run);

  const json = begin(world, { verbose: true, logFormat: { json: true } });
  await ready(json);
  await call(world, 'loc', { issue_key: 'A-1' });
  const said = errOf(json).split('\n').filter((line) => line.startsWith('{')).map((line) => JSON.parse(line)).filter((item) => item.event === 'said');
  const called = said.find((item) => item.message.startsWith('tools/call get_issue'));
  assert.deepEqual(Object.keys(called), ['project', 'ts', 'event', 'kind', 'target', 'message']);
  assert.deepEqual([called.kind, called.target], ['mcp', 'loc']);
  assert.match(called.message, /^tools\/call get_issue +- +\d+ ms +answered$/);
  assert.ok(said.some((item) => /^tools\/list +- +\d+ ms +1 tool$/.test(item.message)));
  await stopped(json);

  const quiet = begin(world, { logFormat: { json: true } });
  await ready(quiet);
  assert.ok(!errOf(quiet).includes('tools/list'));
  await stopped(quiet);
});

test('the text of a line: each outcome of the fixed list, each step, and the hiding of every piece', () => {
  const text = (info, hidden = []) => activityText({
    step: 'ping', status: 200, ms: 12, outcome: { kind: 'answered' }, ...info,
  }, hidden);
  const outcome = (kind, extra = {}, info = {}) => text({ outcome: { kind, ...extra }, ...info });
  assert.equal(text({}), 'ping                      HTTP 200     12 ms  answered');
  assert.equal(outcome('tools', { count: 2 }), 'ping                      HTTP 200     12 ms  2 tools');
  assert.match(outcome('tools', { count: 1 }), / {2}1 tool$/);
  assert.match(outcome('rpc', { code: -32601 }), / {2}JSON-RPC error -32601$/);
  assert.match(outcome('rpc', { code: null }), / {2}JSON-RPC error$/);
  assert.match(outcome('http', {}, { status: 502 }), /HTTP 502 +12 ms {2}HTTP 502$/);
  assert.match(outcome('timeout', { limitMs: 10000 }, { status: null }), /^ping +- +12 ms {2}timed out after 10 seconds$/);
  assert.match(outcome('timeout', { limitMs: 1500 }), / {2}timed out after 2 seconds$/);
  assert.match(outcome('cutOff'), / {2}answer cut off$/);
  assert.match(outcome('tooLarge'), / {2}answer too large$/);
  assert.match(outcome('notJson'), / {2}answer not JSON$/);
  assert.match(outcome('unreachable', { reason: 'the connection was refused' }, { status: null }), / {2}the connection was refused$/);
  assert.match(outcome('unreachable', {}, { status: null }), / {2}no answer$/);
  assert.match(outcome('none', {}, { status: null }), / {2}no answer$/);
  assert.match(outcome('unknown'), / {2}no answer$/);
  assert.match(text({ step: 'initialize', again: 'renew' }), /^initialize \(renew\) +HTTP 200/);
  assert.match(text({ step: 'tools/list', again: 'resend' }), /^tools\/list \(resend\) +HTTP 200/);
  assert.match(text({ step: 'DELETE' }), /^DELETE +HTTP 200/);
  // The name of a tool is the server's text: cleaned, clipped, and hidden with the rest of the line.
  const hostile = `evil\u001b[31m_${SECRET}_\n${'x'.repeat(100)}`;
  const shown = text({ step: 'tools/call', tool: hostile }, [SECRET]);
  assert.ok(!shown.includes(SECRET) && !shown.includes('\u001b') && !shown.includes('\n'), shown);
  assert.ok(shown.startsWith('tools/call evil_[hidden]_xxx'), shown);
  assert.match(text({ step: 'tools/call', tool: 7 }), /^tools\/call +HTTP 200/);
  assert.ok(!text({ outcome: { kind: 'unreachable', reason: `the ${SECRET} text` } }, [SECRET]).includes(SECRET));
});

test('the engines get onActivity only with -v: a callback with it, no property at all without it', async () => {
  const server = await startHttpStandIn({ tools: TOOLS });
  try {
    const world = await mcpWorld([remote('rem', server), local('loc')]);
    const given = [];
    for (const kind of ['http', 'stdio']) {
      const real = connectors[kind];
      connectors[kind] = (args) => {
        given.push([kind, Object.hasOwn(args, 'onActivity') ? typeof args.onActivity : 'none']);
        return real(args);
      };
    }
    for (const verbose of [false, true]) {
      const run = begin(world, { verbose });
      await ready(run);
      await stopped(run);
    }
    assert.deepEqual(given, [['http', 'none'], ['stdio', 'none'], ['http', 'function'], ['stdio', 'function']]);
  } finally {
    await server.close();
  }
});
