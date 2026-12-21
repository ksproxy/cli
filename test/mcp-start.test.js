import test, { after, afterEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { limits } from '../src/kinds/mcp/index.js';
import { startHttpStandIn } from './fixtures/mcp-server.js';
import { main } from '../src/cli.js';
import { clip } from '../src/text.js';
import { PROJECT_KEY, withProject } from '../src/paths.js';
import { callTool, toolDefinitions } from '../src/tools.js';
import {
  cleanupAll, fakeProcess, launch, makeWorld, ready, registerRun, waitFor,
} from './start-helpers.js';
import { tempDir } from './temp.js';
import { NO_LATE_OPENING, openingsOf, rowRe } from './start-rows.js';
import { makeStartTable } from '../src/start-table.js';
import { ruleTextAt } from '../src/rules-history.js';

const STAND_IN = fileURLToPath(new URL('./fixtures/mcp-server.js', import.meta.url));
const SECRET = 'S3cr3t-mcp-start-value-0077';
const SECRET_VAR = 'MCP_TEST_TOKEN';
const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const saved = { ...limits };

after(() => cleanupAll());
afterEach(() => Object.assign(limits, saved));

const issueSchema = (extra = {}) => ({
  type: 'object', properties: { issue_key: { type: 'string' }, standIn: { type: 'object' }, ...extra }, required: ['issue_key'],
});
const TOOLS = [
  { name: 'get_issue', description: 'Get one issue', inputSchema: issueSchema() },
  { name: 'add_comment', description: 'Add a comment', inputSchema: issueSchema({ body: { type: 'string' } }) },
  { name: 'delete_issue', description: 'Delete an issue', inputSchema: issueSchema() },
];

const optionFiles = fs.realpathSync(tempDir('ks-mcp-start-options-'));
let optionCount = 0;
// The command of a stand-in with these options, given in a file of their own; its record file is returned too.
function standIn(options = {}) {
  optionCount += 1;
  const record = path.join(optionFiles, `${optionCount}.record`);
  const file = path.join(optionFiles, `${optionCount}.json`);
  fs.writeFileSync(file, JSON.stringify({ tools: TOOLS, record, ...options }));
  return { command: [process.execPath, STAND_IN, `@${file}`], record };
}

// The command of a stand-in as the OPENING line (max 120) and the picker (max 80) show it: the base name of the program,
// then its words, clipped. The temporary paths differ from one system to another, so the text is computed, not guessed.
const shownCommand = (server, max) => clip([path.basename(server.command[0]), ...server.command.slice(1)].join(' '), max);

const received = (record, method) => fs.readFileSync(record, 'utf8').trim().split('\n').map((line) => JSON.parse(line))
  .filter((entry) => entry.got?.method === method);

const mcpTarget = (name, server, extra = {}) => ({
  name,
  command: server.command,
  env: { TOKEN_OF_SERVER: { fromEnv: SECRET_VAR } },
  description: `${name} server`,
  allow: ['get_issue', { tool: 'add_comment', arguments: { issue_key: 'regex(SHOP-[0-9]+)' } }],
  ...extra,
});

async function mcpWorld(targets, extraEnv = {}) {
  const world = await makeWorld({ ssh: [], extraEnv: { NO_COLOR: '1', [SECRET_VAR]: SECRET, ...extraEnv } });
  const file = path.join(world.env[CONFIG_KEY], 'inventory.json');
  fs.writeFileSync(file, JSON.stringify({ ...JSON.parse(fs.readFileSync(file, 'utf8')), mcp: targets }));
  return world;
}

// No OPENING row for a slow open on a busy machine: the tests check that a fast open shows none.
const start = (world, host = {}) => launch(world, { all: true }, { limits: { followMs: 50, ...NO_LATE_OPENING }, ...host });
const call = (world, target, tool, args) => callTool('mcp_call', { target, tool, ...(args === undefined ? {} : { arguments: args }) }, world.env);
const sessionFile = (world, name) => fs.readFileSync(path.join(world.sessionDir, name), 'utf8');

function filesUnder(dir) {
  return fs.readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) return filesUnder(full);
    return entry.isFile() ? [full] : [];
  });
}

test('a full call through start in each era: the tools exported, the call audited, a refused call never sent', async () => {
  const modern = standIn();
  const legacy = standIn({ era: 'legacy' });
  const world = await mcpWorld([mcpTarget('jm', modern), mcpTarget('jl', legacy, { allow: ['get_issue', 'missing'] })]);
  const run = start(world);
  await ready(run);
  const err = run.proc.stderr.text;
  // The connection is not on the screen any more: the audit log keeps it, and the OPENING row is not shown for a fast open.
  // The command is cut at 120 signs, and the count of variables stays after it.
  assert.deepEqual(openingsOf(world.auditLog, 'jm'), [`${shownCommand(modern, 120)}, 1 variable`]);
  assert.doesNotMatch(err, /mcp +jm +OPENING/);
  assert.match(err, rowRe('mcp', 'UP', 'jm', 'jm server +2 of 3 tools'));
  assert.match(err, rowRe('mcp', 'WARN', 'jl', ' *allow\\[1\\]: the MCP server does not list the tool missing'));
  assert.match(err, rowRe('mcp', 'UP', 'jl', 'jl server +1 of 3 tools'));

  assert.deepEqual(await call(world, 'jm', 'get_issue', { issue_key: 'SHOP-1' }), {
    text: 'exit code: 0\n--- stdout ---\ncalled get_issue with {"issue_key":"SHOP-1"}', isError: false,
  });
  assert.deepEqual(await call(world, 'jl', 'get_issue', { issue_key: 'HR-2' }), {
    text: 'exit code: 0\n--- stdout ---\ncalled get_issue with {"issue_key":"HR-2"}', isError: false,
  });
  const refusals = [
    ['delete_issue', { issue_key: 'SHOP-1' }, 'no rule allows delete_issue. Allowed: get_issue; add_comment {"issue_key":"regex(SHOP-[0-9]+)"}'],
    ['add_comment', { issue_key: 'HR-1', body: 'x' }, 'no rule allows add_comment with these arguments. Allowed: get_issue; add_comment {"issue_key":"regex(SHOP-[0-9]+)"}'],
  ];
  for (const [tool, args, reason] of refusals) {
    assert.deepEqual(await call(world, 'jm', tool, args), { text: `REFUSED (mcp jm): ${reason}`, isError: true });
  }
  assert.deepEqual(await call(world, 'jm', 'add_comment', { issue_key: 'SHOP-7', body: 'ok' }), {
    text: 'exit code: 0\n--- stdout ---\ncalled add_comment with {"issue_key":"SHOP-7","body":"ok"}', isError: false,
  });
  assert.deepEqual(await call(world, 'jm', 'get_issue', { issue_key: 'SHOP-1', other: 1 }), {
    text: 'exit code: 1\n--- stderr ---\nthe tool get_issue declares no argument "other"; the call was not sent', isError: true,
  });
  assert.deepEqual(await call(world, 'jm', 'get_issue', []), {
    text: 'REFUSED (mcp jm): arguments must be a JSON object', isError: true,
  });
  // No call that a rule refused, or that the schema refused, reached the server.
  assert.deepEqual(received(modern.record, 'tools/call').map((entry) => entry.got.params), [
    { name: 'get_issue', arguments: { issue_key: 'SHOP-1' }, _meta: received(modern.record, 'tools/list')[0].got.params._meta },
    { name: 'add_comment', arguments: { issue_key: 'SHOP-7', body: 'ok' }, _meta: received(modern.record, 'tools/list')[0].got.params._meta },
  ]);
  assert.deepEqual(received(legacy.record, 'tools/call').map((entry) => entry.got.params), [{ name: 'get_issue', arguments: { issue_key: 'HR-2' } }]);

  const tools = JSON.parse(sessionFile(world, 'mcp-tools.json'));
  const session = JSON.parse(sessionFile(world, 'session.json'));
  assert.equal(tools.pid, session.pid);
  assert.equal(tools.processStartedAt, session.processStartedAt);
  assert.deepEqual(tools.tools.map((t) => [t.target, t.tool, t.timeoutSeconds, t.definition.name]), [
    ['jm', 'get_issue', 60, 'jm__get_issue'], ['jm', 'add_comment', 60, 'jm__add_comment'], ['jl', 'get_issue', 60, 'jl__get_issue'],
  ]);
  assert.deepEqual(tools.tools[0].definition, { name: 'jm__get_issue', description: '[from the MCP server "jm"] Get one issue', inputSchema: issueSchema() });
  assert.deepEqual(session.targets.map((t) => [t.kind, t.name, t.tools, t.command[1]]), [['mcp', 'jm', ['get_issue', 'add_comment'], STAND_IN], ['mcp', 'jl', ['get_issue'], STAND_IN]]);
  const agent = sessionFile(world, 'AGENT.md');
  assert.ok(agent.includes('- `TARGET__TOOL` - the allowed tools of each MCP server'));
  assert.ok(agent.includes('### MCP server `jm` - jm server\n\n- Its allowed tools are in your tool list as `jm__TOOL`: `jm__get_issue`, `jm__add_comment`.'));
  assert.ok(!toolDefinitions(null).some((tool) => tool.name === 'mcp_call'));
  const listed = JSON.parse((await callTool('list_targets', {}, world.env)).text);
  assert.deepEqual(listed.targets.map((t) => [t.kind, t.name, t.state]), [['mcp', 'jm', 'up'], ['mcp', 'jl', 'up']]);

  await waitFor(() => /mcp +jm +DENIED .*delete_issue/.test(run.proc.stdout.text), 10000, 'the refused call in the log');
  assert.match(run.proc.stdout.text, /mcp +jm +ok +\S+ +get_issue \{"issue_key":"SHOP-1"\}\n/);
  const audit = fs.readFileSync(world.auditLog, 'utf8').trim().split('\n').map((line) => JSON.parse(line)).filter((e) => e.event === 'call');
  assert.deepEqual(audit[0].request, { tool: 'get_issue', arguments: { issue_key: 'SHOP-1' } });
  assert.deepEqual([audit[0].tool, audit[0].kind, audit[0].decision, audit[0].ruleAt], ['mcp_call', 'mcp', 'allowed', 'allow[0]']);
  // An MCP rule is shown as describeRule writes it, as the rule field of 0.19.1 had it.
  assert.equal(ruleTextAt(world.env, 'mcp', 'jm', audit[0].rulesVersion, audit[0].ruleAt), 'get_issue');
  assert.deepEqual(audit.filter((e) => e.decision === 'refused').map((e) => e.short), ['not on allowlist', 'not on allowlist', 'invalid arguments']);

  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  assert.deepEqual(fs.readdirSync(path.join(world.base, 'st', 'run')), [], 'the private folders are gone');
});

test('a remote server through start in each era: the token sent in a header only, and hidden in every answer', async () => {
  const modern = await startHttpStandIn({ tools: TOOLS });
  const legacy = await startHttpStandIn({ tools: TOOLS, era: 'legacy', sse: true });
  const remote = (name, server) => ({
    name, url: server.url, login: 'token', tokenEnv: SECRET_VAR, allow: ['get_issue'],
  });
  try {
    const world = await mcpWorld([remote('rm', modern), remote('rl', legacy)]);
    const run = start(world);
    await ready(run);
    assert.deepEqual(openingsOf(world.auditLog, 'rm'), [`${modern.url}, token from MCP_TEST_TOKEN`]);
    assert.doesNotMatch(run.proc.stderr.text, /mcp +rm +OPENING/);
    assert.match(run.proc.stderr.text, rowRe('mcp', 'UP', 'rm', '1 of 3 tools'));
    assert.match(run.proc.stderr.text, rowRe('mcp', 'UP', 'rl', '1 of 3 tools'));
    for (const name of ['rm', 'rl']) {
      assert.deepEqual(await call(world, name, 'get_issue', { issue_key: 'SHOP-1' }), {
        text: 'exit code: 0\n--- stdout ---\ncalled get_issue with {"issue_key":"SHOP-1"}', isError: false,
      });
      assert.deepEqual(await call(world, name, 'delete_issue', { issue_key: 'SHOP-1' }), {
        text: `REFUSED (mcp ${name}): no rule allows delete_issue. Allowed: get_issue`, isError: true,
      });
      // The whole header value is hidden, the word Bearer with the token.
      assert.deepEqual(await call(world, name, 'get_issue', { issue_key: 'SHOP-1', standIn: { echoAuth: true } }), {
        text: 'exit code: 1\n--- stderr ---\nthe MCP server answered with an error: the credential [hidden] is refused', isError: true,
      });
      assert.deepEqual(await call(world, name, 'get_issue', { issue_key: 'SHOP-1', standIn: { status: 503, retryAfter: '7' } }), {
        text: 'exit code: 1\n--- stderr ---\nthe MCP server answered HTTP 503, retry after 7 seconds', isError: true,
      });
    }
    for (const server of [modern, legacy]) {
      const posts = server.requests().filter((request) => request.method === 'POST');
      assert.ok(posts.length > 0);
      for (const request of posts) assert.equal(request.headers.authorization, `Bearer ${SECRET}`);
      const calls = posts.filter((request) => request.message?.method === 'tools/call').map((request) => request.message.params.name);
      assert.ok(!calls.includes('delete_issue'), 'a refused call never reaches the server');
    }
    assert.equal(legacy.requests().some((request) => request.headers['mcp-session-id'] === 'session-1'), true);

    run.proc.emit('SIGINT');
    assert.equal(await run.done, 0);
    assert.ok(legacy.requests().some((request) => request.method === 'DELETE'), 'the legacy session is ended at close');
    const shown = run.proc.stdout.text + run.proc.stderr.text;
    assert.ok(!shown.includes(SECRET), 'not in the terminal');
    assert.ok(!fs.readFileSync(world.auditLog, 'utf8').includes(SECRET), 'not in the log');
    for (const file of filesUnder(path.join(world.base, 'st'))) assert.ok(!fs.readFileSync(file, 'utf8').includes(SECRET), file);
  } finally {
    await modern.close();
    await legacy.close();
  }
});

// The stand-in listens on 127.0.0.1; [::ffff:127.0.0.1] reaches it through a name that is not one of the loopback names,
// as a server on another host would be named, so that nothing leaves this machine.
test('a remote server over plain http to another host: start says a WARN line before it opens, and check says it too', async () => {
  const server = await startHttpStandIn({ tools: TOOLS });
  try {
    const url = server.url.replace('//127.0.0.1:', '//[::ffff:127.0.0.1]:');
    const world = await mcpWorld([
      { name: 'far', url, allow: ['get_issue', { tool: 'add_comment', arguments: { body: 'regex((a+)+)' } }] },
      { name: 'near', url: server.url, allow: ['get_issue'] },
    ]);
    const plain = 'url: plain http: any credential, every request and every answer travel without TLS, and anyone on the way to the server can read them; use https when the server has it';
    const slow = 'allow[1].arguments.body: this pattern can be very slow on some inputs';
    const run = start(world);
    await ready(run);
    const lines = run.proc.stderr.text.split('\n'); console.error('DBG', JSON.stringify(lines));
    const at = (pattern) => lines.findIndex((line) => pattern.test(line));
    const warned = lines.findIndex((line) => /^mcp +WARN +far +/.test(line) && line.endsWith(plain));
    assert.ok(warned >= 0, run.proc.stderr.text);
    const ruled = at(new RegExp(`^mcp +WARN +far +${slow.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}$`));
    assert.ok(ruled >= 0 && ruled < warned, 'the warnings of the rules come first');
    const opened = openingsOf(world.auditLog, 'far');
    assert.equal(opened.length, 1);
    assert.match(opened[0], /^http:\/\/\[::ffff:7f00:1\]:\d+\/mcp, no login$/);
    assert.equal(at(/^mcp +UP +far +2 of 3 tools$/), warned + 1, 'the warning comes just before the target opens');
    assert.ok(at(/^mcp +UP +near +1 of 3 tools$/) > warned);
    assert.equal(run.proc.stderr.text.match(/plain http/g).length, 1, 'plain http to this machine has no warning');
    assert.deepEqual(await call(world, 'far', 'get_issue', { issue_key: 'SHOP-1' }), {
      text: 'exit code: 0\n--- stdout ---\ncalled get_issue with {"issue_key":"SHOP-1"}', isError: false,
    });
    run.proc.emit('SIGINT');
    assert.equal(await run.done, 0);

    const proc = fakeProcess();
    const code = await main(['check', 'mcp', 'far', 'get_issue'], world.env, { process: proc });
    assert.deepEqual({ code, out: proc.stdout.text, err: proc.stderr.text }, {
      code: 0, out: 'ALLOWED by rule: get_issue\n', err: `WARNING: mcp "far": ${slow}\nWARNING: mcp "far": ${plain}\n`,
    });
  } finally {
    await server.close();
  }
});

// A path secret (http and mcp) and a query secret (mcp) in the address of a target: start, list_targets and a call show
// them nowhere: not in session.json, the log, the terminal, AGENT.md or any other file of the state folder.
test('a secret in the path or the query of an address reaches no file, log, terminal or answer, for http and mcp', async () => {
  const pathMarker = 'ghp_MARKERpath123456';
  const queryMarker = 'MARKERquery1234567';
  const stand = await startHttpStandIn({ tools: TOOLS });
  const seenUrls = [];
  // The stand-in serves /mcp only: this server hands /m/... to it as /mcp, and answers any other path itself.
  const front = http.createServer((req, res) => {
    seenUrls.push(req.url);
    if (!req.url.startsWith('/m/')) {
      res.writeHead(200, { 'content-type': 'text/plain' });
      res.end(`you asked ${req.url}`);
      return;
    }
    const onward = http.request(stand.url, { method: req.method, headers: { ...req.headers, host: new URL(stand.url).host } }, (back) => {
      res.writeHead(back.statusCode, back.headers);
      back.pipe(res);
    });
    req.pipe(onward);
  });
  await new Promise((resolve) => { front.listen(0, '127.0.0.1', resolve); });
  const origin = `http://127.0.0.1:${front.address().port}`;
  try {
    const world = await mcpWorld([{
      name: 'rm', url: `${origin}/m/${pathMarker}/mcp?code=${queryMarker}&tools=all`, allow: ['get_issue'],
    }]);
    const file = path.join(world.env[CONFIG_KEY], 'inventory.json');
    fs.writeFileSync(file, JSON.stringify({
      ...JSON.parse(fs.readFileSync(file, 'utf8')),
      http: [{
        name: 'hh', baseUrl: `${origin}/h/${pathMarker}`, description: 'an http service', allow: ['GET /ping'],
      }],
    }));
    const run = start(world);
    await ready(run);
    const listed = (await callTool('list_targets', {}, world.env)).text;
    const answers = [listed];
    answers.push((await call(world, 'rm', 'get_issue', { issue_key: 'SHOP-1' })).text);
    const reply = await callTool('http_request', { target: 'hh', method: 'GET', path: '/ping' }, world.env);
    assert.equal(reply.isError, false, reply.text);
    answers.push(reply.text);
    assert.ok(seenUrls.includes(`/h/${pathMarker}/ping`), 'the http call is sent as written');
    assert.ok(seenUrls.some((url) => url.includes(queryMarker)), 'the mcp query is sent as written');
    // The files while the session runs, and again after the stop.
    const shown = [...answers];
    const files = filesUnder(path.join(world.base, 'st'));
    assert.ok(files.some((name) => name.endsWith('AGENT.md')) && files.some((name) => name.endsWith('mcp.json')), files.join(', '));
    for (const name of files) shown.push(fs.readFileSync(name, 'utf8'));
    shown.push(sessionFile(world, 'session.json'));
    run.proc.emit('SIGINT');
    assert.equal(await run.done, 0);
    shown.push(run.proc.stdout.text, run.proc.stderr.text, fs.readFileSync(world.auditLog, 'utf8'));
    for (const name of filesUnder(path.join(world.base, 'st'))) shown.push(fs.readFileSync(name, 'utf8'));
    for (const text of shown) {
      for (const marker of [pathMarker, queryMarker]) assert.ok(!text.includes(marker), `${marker} in: ${text.slice(0, 200)}`);
    }
    assert.ok(shown.some((text) => text.includes('/[hidden]')), 'the path is shown hidden');
  } finally {
    await new Promise((resolve) => { front.close(resolve); });
    await stand.close();
  }
});

test('a secret, its JSON form and the base64 of basic auth that cross a clip edge reach no answer and no description', async () => {
  // A quote and a backslash, so that JSON writes the secret otherwise.
  const quoted = 'Qu0t3d"mcp\\start-value-0123';
  const escaped = JSON.stringify(quoted).slice(1, -1);
  const user = 'someone@example.com';
  const basic = Buffer.from(`${user}:${quoted}`).toString('base64');
  const forms = [quoted, escaped, basic];
  const QUOTED_VAR = 'MCP_TEST_QUOTED';
  const USER_VAR = 'MCP_TEST_USER';
  // A clip keeps 999 characters and adds an ellipsis: `before` characters of a form fall before the cut.
  const pad = (before) => 'x'.repeat(999 - before);
  const link = (before, form) => ({ callAnswer: { result: { content: [{ type: 'resource_link', uri: `https://shop.example.com/?q=${pad(before).slice(28)}${form}` }] } } });
  const described = (form) => `${'d'.repeat(995)}${form} end`;
  const local = standIn({
    secretVar: 'TOKEN_OF_SERVER',
    tools: [
      { name: 'get_issue', description: described('@SECRET@'), inputSchema: issueSchema() },
      { name: 'add_comment', description: described('@SECRET_JSON@'), inputSchema: issueSchema({ body: { type: 'string' } }) },
    ],
  });
  const remote = await startHttpStandIn({ tools: [{ name: 'get_issue', description: described(basic), inputSchema: issueSchema() }] });
  try {
    const world = await mcpWorld([
      mcpTarget('loc', local, { env: { TOKEN_OF_SERVER: { fromEnv: QUOTED_VAR } } }),
      {
        name: 'rem', url: remote.url, login: 'basic', userEnv: USER_VAR, tokenEnv: QUOTED_VAR, allow: ['get_issue'],
      },
    ], { [QUOTED_VAR]: quoted, [USER_VAR]: user });
    const run = start(world);
    await ready(run);
    const answers = [];
    // The local server writes each form where the call asks, so the agent moves the cut along the secret.
    for (const placeholder of ['@SECRET@', '@SECRET_JSON@']) {
      for (const before of [4, 12]) {
        answers.push(await call(world, 'loc', 'get_issue', { issue_key: 'A-1', standIn: { rpcError: `${pad(before)}${placeholder} end` } }));
        answers.push(await call(world, 'loc', 'get_issue', { issue_key: 'A-1', standIn: link(before, placeholder) }));
      }
    }
    // The remote server, which the test steers itself, does the same with each of the three forms.
    for (const form of forms) {
      for (const before of [4, 12]) {
        remote.options.rpcError = `${pad(before)}${form} end`;
        answers.push(await call(world, 'rem', 'get_issue', { issue_key: 'A-1' }));
        delete remote.options.rpcError;
        Object.assign(remote.options, link(before, form));
        answers.push(await call(world, 'rem', 'get_issue', { issue_key: 'A-1' }));
        delete remote.options.callAnswer;
      }
    }
    assert.equal(answers.length, 20);
    for (const answer of answers) {
      for (const form of forms) assert.ok(!answer.text.includes(form.slice(0, 4)), answer.text.slice(-50));
      assert.ok(answer.text.includes('[hid'), answer.text.slice(-50));
    }
    const { tools } = JSON.parse(sessionFile(world, 'mcp-tools.json'));
    assert.deepEqual(tools.map((tool) => tool.definition.description), ['loc', 'loc', 'rem'].map((name) => `[from the MCP server "${name}"] ${'d'.repeat(995)}[hid…`));
    run.proc.emit('SIGINT');
    assert.equal(await run.done, 0);
    const shown = run.proc.stdout.text + run.proc.stderr.text;
    for (const form of forms) {
      assert.ok(!shown.includes(form.slice(0, 4)), 'not in the terminal');
      assert.ok(!fs.readFileSync(world.auditLog, 'utf8').includes(form.slice(0, 4)), 'not in the log');
    }
  } finally {
    await remote.close();
  }
});

test('the environment a server gets through start: no other variable of start reaches it', async () => {
  const server = standIn();
  const extraEnv = {
    XDG_CACHE_HOME: '/c/xdg', UV_CACHE_DIR: '/c/uv', npm_config_cache: '/c/npm', SOME_OTHER: 'never', GITHUB_TOKEN: 'never-either',
  };
  const world = await mcpWorld([mcpTarget('env', server, { env: { JIRA_URL: 'https://jira.example.com', JIRA_API_TOKEN: { fromEnv: SECRET_VAR } } })], extraEnv);
  const run = start(world);
  await ready(run);
  const [first] = fs.readFileSync(server.record, 'utf8').trim().split('\n').map((line) => JSON.parse(line));
  const system = ['__CF_USER_TEXT_ENCODING', 'NODE_V8_COVERAGE'];
  const env = Object.fromEntries(Object.entries(first.env).filter(([name]) => !system.includes(name)));
  const expected = Object.fromEntries(['PATH', 'HOME', 'LANG', 'LC_ALL', 'TMPDIR'].filter((name) => world.env[name] !== undefined).map((name) => [name, world.env[name]]));
  assert.deepEqual(env, {
    ...expected, XDG_CACHE_HOME: '/c/xdg', UV_CACHE_DIR: '/c/uv', npm_config_cache: '/c/npm', JIRA_URL: 'https://jira.example.com', JIRA_API_TOKEN: SECRET,
  });
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

test('mcp-tools.json with 500 tools: at most 200 a target, the rule order, safe definitions and the warnings', async () => {
  const many = Array.from({ length: 500 }, (_, i) => ({
    name: `tool_${i}`,
    description: `Tool ${i}\u202e with @SECRET@`,
    inputSchema: { type: 'object', properties: { key: { type: 'string', description: 'k\u0007' } } },
    outputSchema: { type: 'object' },
    annotations: { readOnlyHint: true },
  }));
  const server = standIn({ tools: many, pageSize: 120, secretVar: 'TOKEN_OF_SERVER' });
  const allow = [...Array.from({ length: 260 }, (_, i) => `tool_${i}`), 'tool_9'];
  const world = await mcpWorld([mcpTarget('big', server, { allow })]);
  const run = start(world);
  await ready(run);
  const file = sessionFile(world, 'mcp-tools.json');
  const { tools } = JSON.parse(file);
  assert.equal(tools.length, 200);
  assert.equal(tools[0].definition.name, 'big__tool_0');
  assert.equal(tools[199].definition.name, 'big__tool_199');
  for (const { definition } of tools) {
    assert.deepEqual(Object.keys(definition), ['name', 'description', 'inputSchema']);
    assert.ok(/^\[from the MCP server "big"\] Tool \d+ with \[hidden\]$/.test(definition.description), definition.description);
    assert.equal(definition.inputSchema.properties.key.description, 'k');
  }
  assert.ok(!file.includes(SECRET));
  assert.match(run.proc.stderr.text, rowRe('mcp', 'UP', 'big', 'big server +200 of 500 tools'));
  assert.match(run.proc.stderr.text, rowRe('mcp', 'WARN', 'big', '60 more tools that the rules name are not exported: a target exports at most 200'));
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

test('a hostile server never stops start or another target, and its secret reaches no log, file, terminal or answer', async () => {
  limits.maxMessageBytes = 256 * 1024;
  const noisy = `${'noise '.repeat(2000)}\n@SECRET@\n`;
  const bad = standIn({
    secretVar: 'TOKEN_OF_SERVER', stderrText: noisy, stderrRepeat: 50, notify: true, pingClient: true, exitAt: 9, exitCode: 5,
  });
  const asking = standIn({ era: 'legacy', askInput: true });
  const good = standIn();
  const world = await mcpWorld([
    mcpTarget('bad', bad, { allow: ['get_issue', 'add_comment'] }),
    mcpTarget('ask', asking),
    mcpTarget('good', good),
  ]);
  const run = start(world);
  await ready(run);
  const fine = { text: 'exit code: 0\n--- stdout ---\ncalled get_issue with {"issue_key":"A-1"}', isError: false };
  // 4: a huge line; 5: an endless line; 6: a secret echoed; 7: a normal call through notifications and a ping.
  assert.deepEqual(await call(world, 'bad', 'get_issue', { issue_key: 'A-1', standIn: { bigAnswer: 300000 } }), {
    text: 'exit code: 1\n--- stderr ---\nthe answer of the MCP server was too large to read', isError: true,
  });
  assert.deepEqual(await call(world, 'bad', 'get_issue', { issue_key: 'A-1', standIn: { callLine: 'endless' } }), {
    text: 'exit code: 1\n--- stderr ---\nthe answer of the MCP server was too large to read', isError: true,
  });
  const echo = { callAnswer: { result: { content: [{ type: 'text', text: 'the token is @SECRET@' }], isError: false } } };
  assert.deepEqual(await call(world, 'bad', 'add_comment', { issue_key: 'A-1', standIn: echo }), {
    text: 'exit code: 0\n--- stdout ---\nthe token is [hidden]', isError: false,
  });
  assert.deepEqual(await call(world, 'good', 'get_issue', { issue_key: 'A-1' }), fine);
  assert.deepEqual(await call(world, 'bad', 'get_issue', { issue_key: 'A-1' }), {
    text: 'exit code: 0\n--- stdout ---\ncalled get_issue with {"issue_key":"A-1"}', isError: false,
  });
  // A server's request to the client is refused and the call goes on, in both eras.
  assert.deepEqual(await call(world, 'ask', 'get_issue', { issue_key: 'A-1' }), {
    text: 'exit code: 0\n--- stdout ---\nanswered after asking', isError: false,
  });
  // 8: one more call, then 9: the server exits during the call.
  await call(world, 'bad', 'get_issue', { issue_key: 'A-1' });
  assert.deepEqual(await call(world, 'bad', 'get_issue', { issue_key: 'A-1' }), {
    text: 'exit code: 1\n--- stderr ---\nthe MCP server stopped (exit 5)', isError: true,
  });
  await waitFor(() => /mcp +bad +DOWN +the MCP server stopped \(exit 5\)\n/.test(run.proc.stderr.text), 10000, 'the DOWN line');
  assert.match(run.proc.stderr.text, /mcp +bad {27}the MCP server stopped \(exit 5\); the target is down\n/);
  assert.match(run.proc.stderr.text, /mcp +bad {27}stderr: noise noise .*\n/);
  assert.match(run.proc.stderr.text, /stderr: \[hidden\]\n/);
  assert.deepEqual(await call(world, 'good', 'get_issue', { issue_key: 'A-1' }), fine);
  assert.deepEqual(await call(world, 'bad', 'get_issue', { issue_key: 'A-1' }), {
    text: 'exit code: 1\n--- stderr ---\nthe MCP server stopped (exit 5)', isError: true,
  });
  assert.ok(!run.proc.stderr.text.includes('CLOSING'));

  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  const shown = run.proc.stdout.text + run.proc.stderr.text;
  assert.ok(!shown.includes(SECRET), 'not in the terminal');
  const audit = fs.readFileSync(world.auditLog, 'utf8');
  assert.ok(!audit.includes(SECRET), 'not in the log');
  assert.ok(!audit.includes('noise noise'), 'stderr never reaches the log');
  for (const file of filesUnder(path.join(world.base, 'st'))) assert.ok(!fs.readFileSync(file, 'utf8').includes(SECRET), file);
});

test('several projects: the picker offers mcp targets, and each project reaches its own server', async () => {
  const world = await makeWorld({ ssh: [], extraEnv: { NO_COLOR: '1', [SECRET_VAR]: SECRET } });
  delete world.env[PROJECT_KEY];
  const servers = { shop: standIn(), ops: standIn() };
  const dir = path.join(world.env[CONFIG_KEY], 'projects');
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  for (const [project, server] of Object.entries(servers)) {
    fs.writeFileSync(path.join(dir, `${project}.json`), JSON.stringify({ mcp: [mcpTarget('jira', server, { description: project })] }));
  }
  const asked = [];
  const proc = fakeProcess({ stdin: { isTTY: true } });
  const run = { proc, done: main(['start', '--project', 'shop,ops'], world.env, { limits: { followMs: 50 }, process: proc, checkbox: async (request) => {
    asked.push([request.title, request.items.map((item) => `${item.label} ${item.hint}`)]);
    return [0];
  } }) };
  registerRun(run);
  await waitFor(() => ['shop', 'ops'].every((p) => proc.stdout.text.includes(`[${p}] Leave this running`)), 20000, 'both sessions');
  assert.deepEqual(asked.map(([title]) => title), ['[shop] Which mcp targets?', '[ops] Which mcp targets?']);
  assert.deepEqual(asked.map(([, items]) => items), [['jira shop'], ['jira ops']]);
  for (const project of ['shop', 'ops']) {
    const answer = await callTool('mcp_call', { target: 'jira', tool: 'get_issue', arguments: { issue_key: `${project}-1` } }, withProject(world.env, project));
    assert.equal(answer.text, `exit code: 0\n--- stdout ---\ncalled get_issue with {"issue_key":"${project}-1"}`);
    assert.deepEqual(received(servers[project].record, 'tools/call').map((entry) => entry.got.params.arguments.issue_key), [`${project}-1`]);
    const tools = JSON.parse(fs.readFileSync(path.join(world.base, 'st', 'p', project, 'session', 'mcp-tools.json'), 'utf8'));
    assert.deepEqual(tools.tools.map((t) => t.definition.name), ['jira__get_issue', 'jira__add_comment']);
  }
  proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

test('check: the kind word mcp, a tool and its arguments, from the rules alone', async () => {
  const server = standIn();
  const world = await mcpWorld([mcpTarget('jira', server, {
    allow: ['get_issue', { tool: 'add_comment', arguments: { issue_key: 'regex(SHOP-[0-9]+)', body: 'regex((a+)+)' } }],
    arguments: { cloudId: 'c1' },
  })]);
  const check = async (args) => {
    const proc = fakeProcess();
    const code = await main(['check', ...args], world.env, { process: proc });
    return { code, out: proc.stdout.text, err: proc.stderr.text };
  };
  const slow = 'WARNING: mcp "jira": allow[1].arguments.body: this pattern can be very slow on some inputs\n';
  assert.deepEqual(await check(['mcp', 'jira', 'get_issue']), { code: 0, out: 'ALLOWED by rule: get_issue\n', err: slow });
  assert.deepEqual(await check(['mcp', 'jira', 'add_comment', '{"issue_key":', '"SHOP-3",', '"body":', '"aa"}']), {
    code: 0, out: 'ALLOWED by rule: add_comment {"issue_key":"regex(SHOP-[0-9]+)","body":"regex((a+)+)"}\n', err: slow,
  });
  const refused = await check(['mcp', 'jira', 'delete_issue']);
  assert.equal(refused.code, 1);
  assert.match(refused.out, /^DENIED: no rule allows delete_issue\. Allowed: /);
  assert.equal((await check(['mcp', 'jira', 'get_issue', 'not', 'json'])).out, 'DENIED: arguments must be a JSON object\n');
  assert.equal((await check(['mcp', 'jira', 'get_issue', '{"cloudId":"c2"}'])).out, 'DENIED: the argument cloudId is fixed to "c1" for this target; leave it out\n');
  assert.equal((await check(['mcp', 'nope', 'get_issue'])).err, 'unknown mcp target "nope"; known: jira\n');
  const usage = await check(['mcp', 'jira']);
  assert.equal(usage.code, 2);
  assert.ok(usage.err.startsWith('usage: ksproxy check [--project NAME] <ssh|kube|local|http|command|es|mq|redis|pg|mysql|sqlite|mongo|kafka|mcp> <name> <command...>\n'));
  assert.equal(fs.existsSync(server.record), false, 'check starts no server');
});

test('block through start and check: a blocked call is refused and never sent, a blocked tool is not exported, the agent is told', async () => {
  const server = standIn();
  const block = ['delete_issue', { tool: 'add_comment', arguments: { issue_key: 'SHOP-9' } }];
  const world = await mcpWorld([mcpTarget('jm', server, {
    allow: ['get_issue', 'delete_issue', { tool: 'add_comment', arguments: { issue_key: 'regex(SHOP-[0-9]+)' } }], block,
  })]);
  const check = async (args) => {
    const proc = fakeProcess();
    const code = await main(['check', ...args], world.env, { process: proc });
    return { code, out: proc.stdout.text, err: proc.stderr.text };
  };
  const dead = 'WARNING: mcp "jm": allow[1]: this rule never allows anything: block[0] blocks every call it matches\n';
  assert.deepEqual(await check(['mcp', 'jm', 'delete_issue']), { code: 1, out: 'DENIED: blocked for this target by the rule block[0]: delete_issue\n', err: dead });
  assert.deepEqual(await check(['mcp', 'jm', 'add_comment', '{"issue_key":"SHOP-9"}']), {
    code: 1, out: 'DENIED: blocked for this target by the rule block[1]: add_comment {"issue_key":"SHOP-9"}\n', err: dead,
  });
  assert.equal((await check(['mcp', 'jm', 'get_issue'])).out, 'ALLOWED by rule: get_issue\n');
  // A number that JSON cannot hold, such as 1e999, reaches the session as null, which counts as matching: check judges the
  // arguments after the same JSON round trip, so it says what the session says.
  assert.deepEqual(await check(['mcp', 'jm', 'add_comment', '{"issue_key":1e999}']), {
    code: 1, out: 'DENIED: blocked for this target by the rule block[1]: add_comment {"issue_key":"SHOP-9"}\n', err: dead,
  });

  const run = start(world);
  await ready(run);
  assert.match(run.proc.stderr.text, rowRe('mcp', 'WARN', 'jm', 'allow\\[1\\]: this rule never allows anything: block\\[0\\] blocks every call it matches'));
  assert.match(run.proc.stderr.text, rowRe('mcp', 'UP', 'jm', 'jm server +2 of 3 tools'));
  assert.deepEqual(await call(world, 'jm', 'delete_issue', { issue_key: 'SHOP-1' }), {
    text: 'REFUSED (mcp jm): blocked for this target by the rule block[0]: delete_issue', isError: true,
  });
  assert.deepEqual(await call(world, 'jm', 'add_comment', { issue_key: 'SHOP-9', body: 'x' }), {
    text: 'REFUSED (mcp jm): blocked for this target by the rule block[1]: add_comment {"issue_key":"SHOP-9"}', isError: true,
  });
  assert.deepEqual(await call(world, 'jm', 'add_comment', { issue_key: 'SHOP-7', body: 'ok' }), {
    text: 'exit code: 0\n--- stdout ---\ncalled add_comment with {"issue_key":"SHOP-7","body":"ok"}', isError: false,
  });
  assert.deepEqual(await call(world, 'jm', 'add_comment', { issue_key: Infinity, body: 'x' }), {
    text: 'REFUSED (mcp jm): blocked for this target by the rule block[1]: add_comment {"issue_key":"SHOP-9"}', isError: true,
  });
  assert.deepEqual(received(server.record, 'tools/call').map((entry) => entry.got.params.name), ['add_comment']);
  const tools = JSON.parse(sessionFile(world, 'mcp-tools.json'));
  assert.deepEqual(tools.tools.map((t) => t.tool), ['get_issue', 'add_comment']);
  const agent = sessionFile(world, 'AGENT.md');
  assert.ok(agent.includes('- Allowed tools: get_issue; delete_issue; add_comment {"issue_key":"regex(SHOP-[0-9]+)"}\n- Blocked tools: delete_issue; add_comment {"issue_key":"SHOP-9"} (refused whatever is allowed, and never sent to a reviewer)\n'));
  const listed = JSON.parse((await callTool('list_targets', {}, world.env)).text);
  assert.deepEqual(listed.targets[0].block, block);
  await waitFor(() => (run.proc.stdout.text.match(/DENIED/g) ?? []).length === 3, 10000, 'the blocked calls in the log');
  const audit = fs.readFileSync(world.auditLog, 'utf8').trim().split('\n').map((line) => JSON.parse(line)).filter((e) => e.event === 'call');
  assert.deepEqual(audit.filter((e) => e.decision === 'refused').map((e) => e.short), ['blocked', 'blocked', 'blocked']);
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

test('the count of an MCP row is the number of tools that the agent gets, after the cut at 1 MiB of the session', async () => {
  // Ten tools of about 60 KB each a server: the first target fits whole, the second gets what is left of 1 MiB.
  const heavy = Array.from({ length: 10 }, (_, i) => ({
    name: `heavy_${i}`,
    description: `Heavy ${i}`,
    inputSchema: { type: 'object', properties: { key: { type: 'string', examples: ['x'.repeat(60000)] } } },
  }));
  const allow = heavy.map((tool) => tool.name);
  const world = await mcpWorld([mcpTarget('ha', standIn({ tools: heavy }), { allow }), mcpTarget('hb', standIn({ tools: heavy }), { allow })]);
  const run = start(world);
  await ready(run);
  const { tools } = JSON.parse(sessionFile(world, 'mcp-tools.json'));
  const given = (name) => tools.filter((t) => t.target === name).length;
  assert.equal(given('ha'), 10);
  assert.ok(given('hb') > 0 && given('hb') < 10, String(given('hb')));
  const err = run.proc.stderr.text;
  assert.match(err, rowRe('mcp', 'UP', 'ha', 'ha server +10 of 10 tools'));
  assert.match(err, rowRe('mcp', 'UP', 'hb', `hb server +${given('hb')} of 10 tools`));
  // The audit log keeps the same count.
  const up = fs.readFileSync(world.auditLog, 'utf8').trim().split('\n').map((line) => JSON.parse(line))
    .filter((e) => e.event === 'target_up').map((e) => [e.target, e.count]);
  assert.deepEqual(up, [['ha', '10 of 10 tools'], ['hb', `${given('hb')} of 10 tools`]]);
  assert.match(err, new RegExp(`${10 - given('hb')} more tools are not exported: the tools of a session take at most 1 MiB`));
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

test('while the table runs, a stderr line of a server is cut at the width of the terminal; its reason is never cut', async () => {
  const server = standIn();
  const failing = standIn({ stderrText: `bad ${'x'.repeat(200)}\n`, exitAt: 1 });
  const world = await mcpWorld([mcpTarget('jira', server), mcpTarget('broken', failing)]);
  const proc = fakeProcess();
  // 60 columns: the line of the reason is longer, and stays whole.
  Object.assign(proc.stderr, { isTTY: true, columns: 60 });
  const run = start(world, { process: proc });
  await ready(run);
  const lines = proc.stderr.text.split('\n');
  const head = 'mcp            broken  ';
  assert.ok(lines.includes(`${head}stderr: bad ${'x'.repeat(60 - head.length - 13)}…`), proc.stderr.text);
  const reason = `${head}the MCP server failed: the MCP server stopped (exit 3)`;
  assert.ok(reason.length > 60 && lines.includes(reason), proc.stderr.text);
  // A row is cut at the width, as it always was.
  const skipped = lines.find((line) => /^mcp +SKIPPED +broken/.test(line));
  assert.ok(skipped.length === 60 && skipped.endsWith('…'), skipped);
  for (const line of lines) assert.ok(line.length <= 60 || !line.includes('xxxxxxxx'), line);
  proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

test('with several projects, a stderr line of a server is cut at the width while the table still runs for another one', async () => {
  // The server stops at the first request after its open: a ping of the health check or the call below.
  const dying = standIn({ stderrText: `late ${'y'.repeat(200)}\n`, exitAt: 4 });
  const world = await mcpWorld([mcpTarget('jx', dying)]);
  // The table of startMany: the project ops has not finished its part, so the table runs on after the rows of this one.
  const table = makeStartTable({
    targets: [{ project: null, target: 'jx', kind: 'mcp' }, { project: 'ops', target: 'o1', kind: 'mcp' }], projects: [null, 'ops'],
  });
  const proc = fakeProcess();
  Object.assign(proc.stderr, { isTTY: true, columns: 80 });
  const run = start(world, { process: proc, table });
  await waitFor(() => fs.existsSync(path.join(world.sessionDir, 'session.json')), 20000, 'the session record');
  await call(world, 'jx', 'get_issue', { issue_key: 'SHOP-1' });
  await waitFor(() => proc.stderr.text.includes('stderr: late'), 5000, 'the stderr line of the end');
  assert.equal(table.running, true);
  const line = proc.stderr.text.split('\n').find((text) => text.includes('stderr: late'));
  assert.ok(line.length === 80 && line.endsWith('…'), line);
  table.close();
  proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

test('doctor: a local server lists its tools and reports what is exported, never calling a tool', async () => {
  const server = standIn({ secretVar: 'TOKEN_OF_SERVER', stderrText: 'starting with @SECRET@\n' });
  const failing = standIn({ secretVar: 'TOKEN_OF_SERVER', stderrText: 'bad @SECRET@\n', exitAt: 1 });
  const world = await mcpWorld([mcpTarget('jira', server), mcpTarget('broken', failing)]);
  const proc = fakeProcess();
  const code = await main(['doctor', '--all'], world.env, { process: proc });
  const out = proc.stdout.text;
  assert.equal(code, 1, out);
  assert.doesNotMatch(out, /^\d\d:\d\d:\d\d {2}mcp {3}jira {26}3 tools listed, 2 exported$/m, 'the count is in the OK line only');
  assert.match(out, /^\d\d:\d\d:\d\d {2}mcp {3}jira {8}OK {16}3 tools listed, 2 exported; the credential is checked only by a call$/m);
  assert.match(out, /^\d\d:\d\d:\d\d {2}mcp {3}broken {24}the MCP server failed: the MCP server stopped \(exit 3\)$/m);
  assert.match(out, /^\d\d:\d\d:\d\d {2}mcp {3}broken {24}stderr: bad \[hidden\]$/m);
  assert.match(out, /^\d\d:\d\d:\d\d {2}mcp {3}broken {6}FAIL {14}the MCP server failed; its last lines are in the start terminal$/m);
  assert.ok(!proc.stdout.text.includes(SECRET));
  assert.deepEqual(received(server.record, 'tools/call'), []);
});
