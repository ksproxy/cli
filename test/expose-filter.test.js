// What a caller with `only` gets: the filter of ksproxy expose in the tool list, list_targets and the calls.
import test, { before } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { handleMessage, listedTools, oneProject } from '../src/server/mcp.js';
import { exposedOf, parseExpose } from '../src/server/expose.js';
import { processStartTime, writeSession } from '../src/server/session.js';
import {
  callTool, directTools, listedTargets, toolDefinitions,
} from '../src/server/tools.js';
import { tempDir } from './temp.js';

const fakeSsh = fileURLToPath(new URL('./fixtures/fake-ssh.js', import.meta.url));
const only = exposedOf(parseExpose(['default/ssh/dev,default/local/work,default/redis/cache,default/mcp/jira']).entries, null);
const origin = { from: '192.0.2.30', client: 'agent' };

let env;
let base;
let session;
let server;
let inventory;
let hiddenFolder;

const directTool = (target) => ({
  target,
  tool: 'get_issue',
  timeoutSeconds: 60,
  definition: { name: `${target}__get_issue`, description: `[from the MCP server "${target}"] Get one issue`, inputSchema: { type: 'object' } },
});

before(async () => {
  base = fs.realpathSync(tempDir('ks-only-'));
  const state = path.join(base, 'st');
  const dir = path.join(state, 'session');
  const work = path.join(base, 'work');
  hiddenFolder = path.join(base, 'hidden-repo');
  for (const folder of [dir, path.join(state, 'logs'), path.join(base, 'cfg'), work, path.join(hiddenFolder, 'bin')]) {
    fs.mkdirSync(folder, { recursive: true });
  }
  fs.writeFileSync(path.join(dir, 'ssh_config'), '');
  const socket = path.join(base, 'ssh-socket');
  fs.writeFileSync(socket, '');
  server = net.createServer();
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  env = {
    ...process.env, KSPROXY_STATE_DIR: state, KSPROXY_CONFIG_DIR: path.join(base, 'cfg'), KSPROXY_SSH: fakeSsh,
  };
  delete env.KSPROXY_PROJECT;
  const ssh = (name, extra = {}) => ({
    kind: 'ssh', name, description: `${name} box`, allow: 'any', host: `${name}.example.com`, socket, state: 'up', ...extra,
  });
  const local = (name, cwd) => ({
    kind: 'local', name, description: name, allow: ['env'], cwd, path: `${path.join(hiddenFolder, 'bin')}:/usr/bin:/bin`, protected: [], state: 'up',
  });
  const brokered = (kind, name) => ({
    kind, name, description: name, allow: ['get *'], state: 'up',
  });
  session = {
    version: 1,
    pid: process.pid,
    startedAt: '2026-11-20T00:00:00.000Z',
    processStartedAt: processStartTime(process.pid),
    targets: [
      ssh('dev'), ssh('web1'), ssh('slow1', { state: 'connecting' }), local('work', work), local('secret', hiddenFolder),
      brokered('redis', 'cache'), { ...brokered('redis', 'sessions'), state: 'down' }, brokered('postgres', 'db1'),
      brokered('mcp', 'jira'), brokered('mcp', 'vault'),
    ],
  };
  writeSession(dir, session);
  fs.writeFileSync(path.join(dir, 'mcp-tools.json'), JSON.stringify({
    version: 1, pid: session.pid, processStartedAt: session.processStartedAt, tools: [directTool('jira'), directTool('vault')],
  }));
  inventory = {};
  for (const target of session.targets) (inventory[target.kind] ??= []).push({ name: target.name });
});

test.after(() => new Promise((r) => server.close(r)));

const names = (tools) => tools.map((tool) => tool.name);
const logLines = () => {
  const file = path.join(env.KSPROXY_STATE_DIR, 'logs', 'audit.log');
  return fs.existsSync(file) ? fs.readFileSync(file, 'utf8').trim().split('\n').map((line) => JSON.parse(line)) : [];
};
const lastLog = () => logLines().at(-1);
const call = (name, args, options = {}) => callTool(name, args, env, { only, origin, ...options });

test('a tool of a kind is listed only when a target of that kind is exposed, also for the kinds always listed', () => {
  assert.deepEqual(names(toolDefinitions(inventory, [], only)), ['list_targets', 'ssh_exec', 'local_exec', 'redis_command']);
  const redis = exposedOf(parseExpose(['default/redis']).entries, null);
  assert.deepEqual(names(toolDefinitions(inventory, [], redis)), ['list_targets', 'redis_command']);
  assert.deepEqual(names(toolDefinitions({}, [], only)), ['list_targets']);
  assert.deepEqual(names(toolDefinitions(null, [], only)), ['list_targets']);
});

test('directTools gives the tools of the exposed mcp targets only', () => {
  assert.deepEqual(names(directTools(env, only).map((item) => item.definition)), ['jira__get_issue']);
  assert.deepEqual(names(directTools(env).map((item) => item.definition)), ['jira__get_issue', 'vault__get_issue']);
});

const writeInventory = (text) => fs.writeFileSync(path.join(env.KSPROXY_CONFIG_DIR, 'inventory.json'), text);

test('an inventory that cannot be read lists what is certain and nothing of a hidden target', () => {
  writeInventory('not JSON');
  assert.deepEqual(names(listedTools(env, only)), ['list_targets', 'jira__get_issue']);
  assert.deepEqual(names(oneProject(env, { only }).tools()), ['list_targets', 'jira__get_issue']);
  assert.ok(names(listedTools(env)).includes('vault__get_issue'));
});

test('list_targets shows the exposed targets only', async () => {
  const answer = await call('list_targets', {});
  const shown = JSON.parse(answer.text).targets.map((target) => `${target.kind}/${target.name}`);
  assert.deepEqual(shown, ['ssh/dev', 'local/work', 'redis/cache', 'mcp/jira']);
  assert.equal((await listedTargets(session, env)).length, session.targets.length);
  const none = await listedTargets(session, env, { only: () => false });
  assert.deepEqual(none, []);
});

test('oneProject passes only to every call, and handleMessage answers with it', async () => {
  const backend = oneProject(env, { only });
  const message = { jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name: 'ssh_exec', arguments: { server: 'web1', command: 'uptime' } } };
  const response = await handleMessage(message, env, { backend, origin });
  assert.equal(response.result.content[0].text, 'unknown ssh server: "web1"; targets that are open: dev');
});

const HIDDEN = [
  ['a target of the machine', 'ssh_exec', { server: 'web1', command: 'uptime' }, 'unknown ssh server: "web1"; targets that are open: dev'],
  ['a target that is connecting', 'ssh_exec', { server: 'slow1', command: 'uptime' }, 'unknown ssh server: "slow1"; targets that are open: dev'],
  ['a target of a kind with none exposed', 'postgres_query', { target: 'db1', query: 'select 1' }, 'unknown postgres target: "db1"; targets that are open: none'],
  ['a brokered target that is down', 'redis_command', { target: 'sessions', command: 'get a' }, 'unknown redis target: "sessions"; targets that are open: cache'],
  ['an mcp target', 'mcp_call', { target: 'vault', tool: 'get_issue', arguments: {} }, 'unknown MCP server: "vault"; targets that are open: jira'],
];

for (const [what, tool, args, text] of HIDDEN) {
  test(`${what} that is not exposed gets the answer of an unknown name`, async () => {
    const target = args.server ?? args.target;
    const answer = await call(tool, args);
    assert.deepEqual(answer, { text, isError: true });
    const entry = lastLog();
    assert.deepEqual(
      [entry.decision, entry.short, entry.reason, entry.target, entry.from, entry.client],
      ['refused', 'not exposed', 'this target is not exposed', target, origin.from, origin.client],
    );
  });

  test(`${what} that is not exposed and a name that no target has get the same answer to wrong arguments`, async () => {
    const nameKey = args.server === undefined ? 'target' : 'server';
    const detailKey = ['command', 'query', 'tool'].find((key) => args[key] !== undefined);
    const target = args[nameKey];
    for (const wrong of [{ timeout_seconds: 0 }, { [detailKey]: 5 }]) {
      const hidden = await call(tool, { ...args, ...wrong });
      const unknown = await call(tool, { ...args, ...wrong, [nameKey]: 'nope' });
      assert.deepEqual(hidden, { ...unknown, text: unknown.text.replaceAll('nope', target) });
    }
  });
}

test('a hidden target is answered with the view of the caller', async () => {
  const view = { target: (short) => `default/${short}`, noSession: () => 'not running' };
  const answer = await call('ssh_exec', { server: 'web1', command: 'uptime' }, { view });
  assert.equal(answer.text, 'unknown ssh server: "default/web1"; targets that are open: default/dev');
});

test('a name that no target has keeps the short reason of an unknown target', async () => {
  const answer = await call('ssh_exec', { server: 'nope', command: 'uptime' });
  assert.equal(answer.text, 'unknown ssh server: "nope"; targets that are open: dev');
  assert.equal(lastLog().short, 'unknown target');
});

test('without only, every target answers as before', async () => {
  const answer = await callTool('ssh_exec', { server: 'web1', command: 'uptime' }, env);
  assert.match(answer.text, /ran web1 uptime/);
  assert.equal((await callTool('ssh_exec', { server: 'nope', command: 'uptime' }, env)).text, 'unknown ssh server: "nope"; targets that are open: dev, web1, slow1');
});

test('a direct tool of an mcp target that is not exposed is an unknown tool, and the log says why', async () => {
  for (const args of [{}, 'not an object']) {
    assert.deepEqual(await call('vault__get_issue', args), { text: 'unknown tool: vault__get_issue', isError: true });
    const entry = lastLog();
    assert.deepEqual([entry.decision, entry.short, entry.target, entry.from], ['refused', 'not exposed', 'vault', origin.from]);
  }
});

test('a direct tool of an exposed mcp target goes to start as before', async () => {
  const answer = await call('jira__get_issue', {});
  assert.doesNotMatch(answer.text, /unknown/);
  assert.equal(lastLog().target, 'jira');
});

test('the paths of a target that is not exposed are still scrubbed from an answer', async () => {
  const answer = await call('ssh_exec', { server: 'dev', command: `cat ${hiddenFolder}/notes` });
  assert.match(answer.text, /ran dev cat <folder>\/notes/);
  assert.doesNotMatch(answer.text, /hidden-repo/);
});

test('the folder of a local target that is not exposed is still out of PATH', async () => {
  const answer = await call('local_exec', { target: 'work', command: 'env' });
  assert.match(answer.text, /^PATH=\/usr\/bin:\/bin$/m);
});
