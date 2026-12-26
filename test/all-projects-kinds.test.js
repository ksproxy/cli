import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { KINDS } from '../src/kinds/index.js';
import { handleMessage } from '../src/server/mcp.js';
import { withProject } from '../src/inventory/paths.js';
import { backendOf } from './all-projects-call.js';
import { respServer } from './fixtures/resp-server.js';
import { steering, writeWrapper } from './sqlite-helpers.js';
import {
  cleanupAll, freePorts, killRecordedProxies, launch, makeWorld, ready, stopWith,
} from './start-helpers.js';

// One MCP server for every project against three real starts in this process: the default project, shop and ops. Each has
// one target of every kind, with the same name in all three, rules that allow only its own call, and a program, a server
// or a folder of its own behind it. So an answer, the records of the stand-ins and the logs tell which project a call
// reached.

const key = (...parts) => ['KSPROXY', ...parts].join('_');
const fixture = (name) => fileURLToPath(new URL(`./fixtures/${name}`, import.meta.url));
const WHO = ['default', 'shop', 'ops'];
const LIMIT = { timeout: 120000 };
// What the stand-ins of a project say or are given, and nothing of another project: also a valid database name.
const markOf = (who) => `mark${who}`;
const nameOf = (kind) => `${kind}-1`;

const closing = [];
let w;
after(async () => {
  for (const who of WHO) if (w !== undefined) killRecordedProxies(path.join(stateOf(who), 's'));
  cleanupAll();
  for (const close of closing) await close();
});

const projectOf = (who) => (who === 'default' ? null : who);
const stateOf = (who) => (who === 'default' ? w.env[key('STATE', 'DIR')] : path.join(w.env[key('STATE', 'DIR')], 'p', who));
// The folder of a project as an answer shows it, with the root state folder hidden.
const shownState = (who) => (who === 'default' ? '<ksproxy>' : `<ksproxy>/p/${who}`);
const auditOf = (who) => fs.readFileSync(path.join(stateOf(who), 'logs', 'audit.log'), 'utf8').trim().split('\n').map((line) => JSON.parse(line));
const report = (answer) => JSON.parse(answer.text.split('\n--- stdout ---\n')[1]);
const linesOf = (file) => (fs.existsSync(file) ? fs.readFileSync(file, 'utf8').trim().split('\n').map((line) => JSON.parse(line)) : []);

// An HTTP service that answers every request with the mark of its project, and keeps what it was asked.
async function service(who) {
  const asked = [];
  const server = http.createServer((req, res) => {
    asked.push(`${req.method} ${req.url}`);
    res.writeHead(200, { 'content-type': 'application/json' });
    res.end(JSON.stringify({ said: markOf(who) }));
  });
  await new Promise((resolve) => { server.listen(0, '127.0.0.1', resolve); });
  closing.push(() => {
    server.closeAllConnections();
    return new Promise((resolve) => { server.close(resolve); });
  });
  return { asked, url: `http://127.0.0.1:${server.address().port}` };
}

// For each kind: the entry of a project without its name, the call that only the rules of that project allow, as the
// arguments without the target, and what shows that the call reached the stand-in of that project.
const SETUP = {
  ssh: {
    entry: (who) => ({ host: `${markOf(who)}.example`, allow: [`cat ${who}`] }),
    call: (who) => ({ command: `cat ${who}` }),
    reached(who, answer) {
      assert.equal(answer.text, `exit code: 0\n--- stdout ---\nran ssh-1 cat ${who}`);
      const argv = linesOf(w.sshLog).at(-1);
      assert.equal(argv[argv.indexOf('-F') + 1], path.join(stateOf(who), 'session', 'ssh_config'));
    },
  },
  kubernetes: {
    entry: (who) => ({ kubeconfig: w.kubeconfig, proxyPort: w.ports[who], allow: [`get pods -n ${who}`] }),
    call: (who) => ({ args: ['get', 'pods', '-n', who] }),
    reached: (who, answer) => assert.ok(answer.text.includes(`${shownState(who)}/session/kubeconfig`), answer.text),
  },
  local: {
    entry: (who) => ({ cwd: w.folders[who], allow: [`cat ${who}.txt`] }),
    call: (who) => ({ command: `cat ${who}.txt` }),
    reached: (who, answer) => assert.equal(answer.text, `exit code: 0\n--- stdout ---\n${markOf(who)}`),
  },
  http: {
    entry: (who) => ({ baseUrl: w.services[who].url, allow: [`GET /http/${who}`] }),
    call: (who) => ({ method: 'GET', path: `/http/${who}` }),
    reached(who, answer) {
      assert.ok(answer.text.includes(markOf(who)), answer.text);
      assert.equal(w.services[who].asked.at(-1), `GET /http/${who}`);
    },
  },
  command: {
    entry: (who) => ({ program: fixture('fake-client.js'), args: [markOf(who)], allow: [`summary ${who}`] }),
    call: (who) => ({ command: `summary ${who}` }),
    reached(who, answer) {
      assert.deepEqual(report(answer).argv, [markOf(who), 'summary', who]);
      assert.ok(report(answer).cwd.startsWith(`${shownState(who)}/run/`), report(answer).cwd);
    },
  },
  elasticsearch: {
    entry: (who) => ({ url: w.services[who].url, allow: [`GET /${who}/_search`] }),
    call: (who) => ({ method: 'GET', path: `/${who}/_search` }),
    reached(who, answer) {
      assert.ok(answer.text.includes(markOf(who)), answer.text);
      assert.equal(w.services[who].asked.at(-1), `GET /${who}/_search`);
    },
  },
  rabbitmq: {
    entry: (who) => ({
      url: w.services[who].url, userEnv: 'ALL_TEST_USER', passwordEnv: 'ALL_TEST_PASSWORD', allow: [`GET /api/nodes/${who}`],
    }),
    call: (who) => ({ method: 'GET', path: `/api/nodes/${who}` }),
    reached(who, answer) {
      assert.ok(answer.text.includes(markOf(who)), answer.text);
      assert.equal(w.services[who].asked.at(-1), `GET /api/nodes/${who}`);
    },
  },
  redis: {
    entry: (who) => ({ host: '127.0.0.1', port: w.redis[who].port, allow: [`GET ${who}`] }),
    call: (who) => ({ command: `GET ${who}` }),
    reached(who, answer) {
      assert.ok(answer.text.includes(markOf(who)), answer.text);
      assert.deepEqual(w.redis[who].commands.at(-1), ['GET', who]);
    },
  },
  postgres: {
    entry: (who) => ({
      host: 'db.example', database: markOf(who), user: 'agent_ro', passwordEnv: 'ALL_TEST_PASSWORD', tls: 'prefer', allow: [`select id from ${who}_orders`],
    }),
    call: (who) => ({ query: `select id from ${who}_orders` }),
    reached(who, answer) {
      const { argv } = report(answer);
      assert.equal(argv[argv.indexOf('--dbname') + 1], markOf(who));
    },
  },
  mysql: {
    entry: (who) => ({
      host: `${markOf(who)}.example`, database: markOf(who), user: 'agent_ro', passwordEnv: 'ALL_TEST_PASSWORD', tls: 'prefer', allow: [`select id from ${who}_orders`],
    }),
    call: (who) => ({ query: `select id from ${who}_orders` }),
    reached: (who, answer) => assert.ok(report(answer).argv.includes(`--host=${markOf(who)}.example`), answer.text),
  },
  sqlite: {
    entry: (who) => ({ file: w.databases[who], allow: [`select id from ${who}_orders`] }),
    call: (who) => ({ query: `select id from ${who}_orders` }),
    reached(who) {
      const { argv, stdin } = w.sqlite.calls().at(-1);
      assert.deepEqual([argv.at(-1), stdin], [w.databases[who], `select id from ${who}_orders`]);
    },
  },
  oracle: {
    entry: (who) => ({
      host: `${markOf(who)}.example`, service: markOf(who), user: 'agent_ro', passwordEnv: 'ALL_TEST_PASSWORD', allow: [`select id from ${who}_orders`],
    }),
    call: (who) => ({ query: `select id from ${who}_orders` }),
    reached: (who, answer) => assert.ok(report(answer).input.includes(`@//${markOf(who)}.example:1521/${markOf(who)}:dedicated`), answer.text),
  },
  mongodb: {
    entry: (who) => ({ uriEnv: `ALL_TEST_URI_${who.toUpperCase()}`, database: markOf(who), allow: [`find ${who}_orders`] }),
    call: (who) => ({ command: { find: `${who}_orders` } }),
    reached(who) {
      const last = linesOf(w.mongoLog).at(-1);
      assert.equal(last.db, markOf(who));
      assert.ok(last.uri.includes(`${markOf(who)}.example`), last.uri);
    },
  },
  kafka: {
    entry: (who) => ({ bootstrap: `${markOf(who)}.example:9092`, binDir: w.kafkaBin, allow: [`topics --describe --topic ${who}`] }),
    call: (who) => ({ command: `topics --describe --topic ${who}` }),
    reached: (who, answer) => assert.deepEqual(report(answer).argv.slice(0, 2), ['--bootstrap-server', `${markOf(who)}.example:9092`]),
  },
  cassandra: {
    entry: (who) => ({
      host: `${markOf(who)}.example`, keyspace: markOf(who), user: 'agent_ro', passwordEnv: 'ALL_TEST_PASSWORD', allow: [`select id from ${who}_orders`],
    }),
    call: (who) => ({ query: `select id from ${who}_orders` }),
    reached: (who, answer) => assert.ok(report(answer).argv.includes(`${markOf(who)}.example`), answer.text),
  },
  mcp: {
    entry: (who) => ({ command: [process.execPath, fixture('mcp-server.js'), `@${w.mcpOptions[who]}`], allow: [`get_${who}`] }),
    call: (who) => ({ tool: `get_${who}`, arguments: { id: who } }),
    reached: (who, answer) => assert.equal(answer.text, `exit code: 0\n--- stdout ---\n${markOf(who)}`),
  },
  mssql: {
    entry: (who) => ({
      host: `${markOf(who)}.example`, database: markOf(who), user: 'agent_ro', passwordEnv: 'ALL_TEST_PASSWORD', allow: [`select id from ${who}_orders`],
    }),
    call: (who) => ({ query: `select id from ${who}_orders` }),
    reached: (who, answer) => assert.ok(report(answer).argv.includes(`tcp:${markOf(who)}.example,1433`), answer.text),
  },
};

// What the stand-ins that keep records were asked so far, over every project: a refused call adds nothing.
const records = () => ({
  ssh: linesOf(w.sshLog).filter((argv) => argv.includes('-F')).length,
  http: WHO.map((who) => w.services[who].asked.length),
  redis: WHO.map((who) => w.redis[who].commands.length),
  sqlite: w.sqlite.calls().length,
  mongodb: linesOf(w.mongoLog).length,
  mcp: WHO.map((who) => linesOf(w.mcpRecord[who]).filter((entry) => entry.got?.method === 'tools/call').length),
});

const runs = [];
async function startEveryProject() {
  w = await makeWorld({
    extraEnv: {
      // No health check runs during the tests, and a proxy is always running when it is killed at its close limit.
      [key('HEALTH', 'MS')]: '600000',
      [key('FAKE', 'KUBECTL', 'IGNORE', 'TERM')]: '1',
      ALL_TEST_USER: 'agent',
      ALL_TEST_PASSWORD: 'made-up-password-0042',
    },
  });
  const under = (...parts) => path.join(w.base, ...parts);
  const write = (file, text, mode) => {
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, text, { mode });
    return file;
  };
  const each = (make) => Object.fromEntries(WHO.map((who, i) => [who, make(who, i)]));
  w.sshLog = under('ssh.log');
  w.env[key('FAKE', 'SSH', 'LOG')] = w.sshLog;
  const ports = await freePorts(WHO.length);
  w.ports = each((who, i) => ports[i]);
  w.folders = each((who) => {
    // Each folder has the file of every project, so that only the rules keep a call from one.
    for (const other of WHO) write(under('folders', who, `${other}.txt`), `${markOf(who)}\n`);
    return under('folders', who);
  });
  w.services = {};
  w.redis = {};
  for (const who of WHO) {
    w.services[who] = await service(who);
    w.redis[who] = await respServer(() => `$${markOf(who).length}\r\n${markOf(who)}\r\n`);
    closing.push(() => w.redis[who].close());
  }
  w.env[key('PSQL')] = fixture('fake-psql.js');
  w.env[key('MYSQL')] = fixture('fake-mysql.js');
  w.env[key('SQLPLUS')] = fixture('fake-sqlplus.js');
  w.env[key('CQLSH')] = fixture('fake-cqlsh.js');
  w.env[key('SQLCMD')] = fixture('fake-sqlcmd.js');
  w.databases = each((who) => write(under('data', `${who}.db`), 'made-up database bytes\n'));
  w.sqlite = steering(under('sqlite-ctl'));
  w.env[key('SQLITE3')] = writeWrapper(under('bin', 'sqlite3'), w.sqlite.ctl);
  w.mongoLog = under('mongosh.log');
  w.env[key('MONGOSH')] = write(under('bin', 'mongosh'), `#!/bin/sh\nexport FAKE_MONGOSH_LOG='${w.mongoLog}'\nexec '${process.execPath}' '${fixture('fake-mongosh.js')}' "$@"\n`, 0o755);
  for (const who of WHO) w.env[`ALL_TEST_URI_${who.toUpperCase()}`] = `mongodb://${markOf(who)}.example/${markOf(who)}`;
  w.kafkaBin = under('kafka');
  write(path.join(w.kafkaBin, 'kafka-topics'), `#!/bin/sh\nexec '${process.execPath}' '${fixture('fake-kafka.js')}' kafka-topics "$@"\n`, 0o755);
  w.mcpRecord = each((who) => under('mcp', `${who}.record`));
  // Every MCP server has the tool of every project.
  w.mcpOptions = each((who) => write(under('mcp', `${who}.json`), JSON.stringify({
    era: 'legacy',
    record: w.mcpRecord[who],
    tools: WHO.map((other) => ({ name: `get_${other}`, description: `Get one of ${other}`, inputSchema: { type: 'object', properties: { id: { type: 'string' } } } })),
    callAnswer: { result: { content: [{ type: 'text', text: markOf(who) }] } },
  })));

  for (const who of WHO) {
    const inventory = Object.fromEntries(KINDS.map(({ key: kind }) => [kind, [{
      name: nameOf(kind), description: `${kind} of ${who}`, ...SETUP[kind].entry(who),
    }]]));
    const config = w.env[key('CONFIG', 'DIR')];
    write(who === 'default' ? path.join(config, 'inventory.json') : path.join(config, 'projects', `${who}.json`), JSON.stringify(inventory));
  }
  for (const who of WHO) {
    const run = launch({ env: withProject(w.env, projectOf(who)) }, { all: true }, { limits: { kubeCloseMs: 1 } });
    runs.push(run);
    await ready(run);
    const session = JSON.parse(fs.readFileSync(path.join(stateOf(who), 'session', 'session.json'), 'utf8'));
    assert.deepEqual(session.targets.map((t) => t.kind), KINDS.map((kind) => kind.key), run.proc.stderr.text);
  }
}

test('every kind: a call reaches only the project that its target names, by the rules of that project, and is in its log only', LIMIT, async (t) => {
  assert.deepEqual(Object.keys(SETUP), KINDS.map((kind) => kind.key));
  await startEveryProject();
  const backend = backendOf(w.env);
  const before = Object.fromEntries(WHO.map((who) => [who, auditOf(who).length]));
  const reasons = Object.fromEntries(WHO.map((who) => [who, []]));

  for (const { key: kind, word, tool } of KINDS) {
    await t.test(kind, async () => {
      for (const who of WHO) {
        const target = `${who}/${nameOf(kind)}`;
        const own = await backend.call(tool.name, { [tool.nameKey]: target, ...SETUP[kind].call(who) });
        assert.equal(own.isError, false, own.text);
        SETUP[kind].reached(who, own);
        // The same call to the same name in another project is refused by the rules of that one, and runs nothing.
        for (const other of WHO.filter((item) => item !== who)) {
          const asked = records();
          const refused = await backend.call(tool.name, { [tool.nameKey]: target, ...SETUP[kind].call(other) });
          assert.equal(refused.isError, true, refused.text);
          const start = `REFUSED (${word} ${target}): `;
          assert.ok(refused.text.startsWith(start), refused.text);
          reasons[who].push(refused.text.slice(start.length));
          assert.deepEqual(records(), asked);
        }
      }
    });
  }

  // Each log has the three calls of each kind that named its project, with the short name, and nothing of another one.
  for (const who of WHO) {
    const entries = auditOf(who).slice(before[who]);
    assert.deepEqual(entries.map((e) => [e.event, e.tool, e.target, e.decision]), KINDS.flatMap(({ key: kind, tool }) => [
      ['call_start', tool.name, nameOf(kind), 'allowed'], ['call', tool.name, nameOf(kind), 'allowed'],
      ['call', tool.name, nameOf(kind), 'refused'], ['call', tool.name, nameOf(kind), 'refused'],
    ]), who);
    assert.deepEqual(entries.filter((e) => e.decision === 'refused').map((e) => e.reason), reasons[who]);
  }
});

test('the list and the tools of the MCP servers of the same starts, through handleMessage', LIMIT, async () => {
  const backend = backendOf(w.env);
  const send = async (method, params) => (await handleMessage({
    jsonrpc: '2.0', id: 1, method, params,
  }, w.env, { backend })).result;
  const { targets, projects } = JSON.parse((await send('tools/call', { name: 'list_targets' })).content[0].text);
  const order = ['default', 'ops', 'shop'];
  assert.deepEqual(projects.map((p) => p.name), order);
  assert.deepEqual(targets.map((t) => [t.name, t.state]), order.flatMap((who) => KINDS.map((kind) => [`${who}/${nameOf(kind.key)}`, 'up'])));
  assert.deepEqual(targets.filter((t) => t.kind === 'mcp').map((t) => t.tools), order.map((who) => [`${who}__mcp-1__get_${who}`]));

  const { tools } = await send('tools/list');
  const listed = KINDS.filter((kind) => kind.tool.listed !== false).map((kind) => kind.tool.name);
  assert.deepEqual(tools.map((tool) => tool.name), ['list_targets', ...listed, ...order.map((who) => `${who}__mcp-1__get_${who}`)]);
  assert.deepEqual(tools.slice(-3).map((tool) => tool.description), order.map((who) => `[from the MCP server "${who}/mcp-1", tool "get_${who}"] Get one of ${who}`));
  for (const who of order) {
    const calls = auditOf(who).length;
    const answer = await send('tools/call', { name: `${who}__mcp-1__get_${who}`, arguments: { id: 'x' } });
    assert.deepEqual(answer, { content: [{ type: 'text', text: `exit code: 0\n--- stdout ---\n${markOf(who)}` }], isError: false });
    assert.deepEqual(auditOf(who).slice(calls).map((e) => [e.event, e.tool, e.target]), [['call_start', 'mcp_call', 'mcp-1'], ['call', 'mcp_call', 'mcp-1']]);
  }
});

test('a project that stops takes its targets and tools with it, and the others go on', LIMIT, async () => {
  const backend = backendOf(w.env);
  const [, shop] = runs;
  assert.equal(await stopWith(shop), 0);
  const stopped = { text: 'project "shop" is not running. Ask the user to run `ksproxy start --project shop` in their terminal.', isError: true };
  for (const { key: kind, tool } of KINDS) {
    assert.deepEqual(await backend.call(tool.name, { [tool.nameKey]: `shop/${nameOf(kind)}`, ...SETUP[kind].call('shop') }), stopped, kind);
  }
  assert.deepEqual(backend.tools().slice(-2).map((tool) => tool.name), ['default__mcp-1__get_default', 'ops__mcp-1__get_ops']);
  for (const who of ['default', 'ops']) {
    for (const { key: kind, tool } of KINDS) {
      const answer = await backend.call(tool.name, { [tool.nameKey]: `${who}/${nameOf(kind)}`, ...SETUP[kind].call(who) });
      assert.equal(answer.isError, false, answer.text);
      SETUP[kind].reached(who, answer);
    }
  }
  for (const run of runs.filter((item) => item !== shop)) assert.equal(await stopWith(run), 0);
});
