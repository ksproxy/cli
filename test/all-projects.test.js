import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import childProcess, { spawnSync } from 'node:child_process';
import { syncBuiltinESMExports } from 'node:module';
import { directName } from '../src/inventory/all-projects.js';
import { startCallServer } from '../src/server/broker.js';
import { KINDS } from '../src/kinds/index.js';
import { MAX_NAME } from '../src/kinds/mcp/export.js';
import {
  handleMessage, instructionsFor, inventoryForTools, listWatch, listedTools, mayHaveMcp, oneProject,
} from '../src/server/mcp.js';
import { PROJECT_KEY, withProject } from '../src/inventory/paths.js';
import { clearSession, processStartTime, writeSession } from '../src/server/session.js';
import { callTool, toolDefinitions } from '../src/server/tools.js';
import { backendOf } from './all-projects-call.js';
import { waitFor } from './start-helpers.js';
import { tempDir } from './temp.js';

// The backend of one MCP server for every project, with sessions written by hand: every one is live with the pid of this
// process. A brokered target is answered by a call server of the test on the call socket of its project, which records
// what it was asked. test/all-projects-kinds.test.js has the calls of every kind with real starts.

const STATE_KEY = ['KSPROXY', 'STATE', 'DIR'].join('_');
const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const OWN_START = processStartTime(process.pid);
const STARTED = { default: '2026-12-13T08:00:00.000Z', ops: '2026-12-13T09:00:00.000Z', shop: '2026-12-13T10:00:00.000Z' };

const INVALID_TARGET = 'invalid target: this server names a target PROJECT/TARGET, for example "shop/web1"; call list_targets for the names';
const INVALID_PROJECT = 'invalid arguments: project must be the name of a project, as list_targets gives it';
const NONE_RUNNING = 'no project is running; ask the user to run "ksproxy start --all-projects" in their terminal, or "ksproxy start --project NAME" for one project';
const TARGET_ARGUMENT = 'Target as PROJECT/TARGET, as list_targets names it';
const PROJECT_ARGUMENT = { type: 'string', description: 'Show only this project, by the name list_targets gives it' };
const DEFAULT_STOPPED = 'the default project is not running; ask the user to run "ksproxy start" in their terminal';
const stopped = (project) => `project "${project}" is not running; ask the user to run "ksproxy start --project ${project}" in their terminal`;
const failure = (text) => ({ text, isError: true });

const servers = [];
after(async () => {
  for (const server of servers) await server.close();
});

// A state and a config folder of their own. A project is null for the default, or its name.
function world() {
  const base = fs.realpathSync(tempDir('ks-all-'));
  const env = {
    ...process.env, HOME: path.join(base, 'home'), [STATE_KEY]: path.join(base, 'st'), [CONFIG_KEY]: path.join(base, 'cfg'),
  };
  delete env[PROJECT_KEY];
  const stateOf = (project) => (project === null ? path.join(base, 'st') : path.join(base, 'st', 'p', project));
  const sessionOf = (project) => path.join(stateOf(project), 'session');
  const w = {
    base,
    env,
    stateOf,
    // The inventory file of a project, from an object, or a text as it is.
    inventory(project, inventory) {
      const file = project === null ? path.join(base, 'cfg', 'inventory.json') : path.join(base, 'cfg', 'projects', `${project}.json`);
      fs.mkdirSync(path.dirname(file), { recursive: true });
      fs.writeFileSync(file, typeof inventory === 'string' ? inventory : JSON.stringify(inventory));
    },
    live(project, targets) {
      fs.mkdirSync(path.join(stateOf(project), 'logs'), { recursive: true });
      writeSession(sessionOf(project), {
        version: 1,
        pid: process.pid,
        startedAt: STARTED[project ?? 'default'] ?? STARTED.shop,
        ...(OWN_START === null ? {} : { processStartedAt: OWN_START }),
        targets,
      });
    },
    stop: (project) => clearSession(sessionOf(project)),
    // mcp-tools.json of a live session: [target, tool] each.
    tools(project, list, change = (entry) => entry) {
      const tools = list.map(([target, tool]) => change({
        target,
        tool,
        timeoutSeconds: 30,
        definition: {
          name: `${target}__${tool}`, description: `[from the MCP server "${target}"] about ${tool}`, inputSchema: { type: 'object', properties: { id: { type: 'string' } } },
        },
      }));
      fs.writeFileSync(path.join(sessionOf(project), 'mcp-tools.json'), JSON.stringify({
        version: 1, pid: process.pid, processStartedAt: OWN_START, tools,
      }));
    },
    log(project) {
      const file = path.join(stateOf(project), 'logs', 'audit.log');
      return fs.existsSync(file) ? fs.readFileSync(file, 'utf8').trim().split('\n').map((line) => JSON.parse(line)) : [];
    },
    // The call server of a project: what it was asked, and the answer text(request).
    async serve(project, text) {
      const asked = [];
      fs.mkdirSync(path.join(stateOf(project), 's'), { recursive: true });
      servers.push(await startCallServer({
        socket: path.join(stateOf(project), 's', 'call-sock'),
        handle: async (request) => {
          asked.push(request);
          return { text: text(request), isError: false };
        },
      }));
      return asked;
    },
  };
  fs.mkdirSync(path.join(base, 'cfg', 'projects'), { recursive: true });
  return w;
}

// A local target as start records it, in a folder that holds who.txt with the text given.
function folder(w, name, text, extra = {}) {
  const cwd = fs.mkdtempSync(path.join(w.base, 'folder-'));
  fs.writeFileSync(path.join(cwd, 'who.txt'), text);
  return {
    kind: 'local', name, description: `${name} of the test`, allow: ['cat *'], cwd, path: '/usr/bin:/bin', protected: [], state: 'up', ...extra,
  };
}
const api = (name, extra = {}) => ({
  kind: 'http', name, description: `${name} of the test`, allow: ['GET /...'], state: 'up', ...extra,
});
const jira = (extra = {}) => ({
  kind: 'mcp', name: 'jira', description: 'issues', allow: ['get_issue'], state: 'up', ...extra,
});
const JIRA = { mcp: [{ name: 'jira', command: ['/opt/mcp/jira'], allow: ['get_issue'] }] };
const names = (tools) => tools.map((tool) => tool.name);
const FIXED = ['list_targets', 'ssh_exec', 'kubectl', 'local_exec'];
const listed = async (backend, args = {}) => JSON.parse((await backend.call('list_targets', args)).text);

test('initialize, tools/list and tools/call of handleMessage ask the backend it is given, and no other', async () => {
  const asked = [];
  const backend = {
    instructions: () => 'made-up instructions',
    tools: () => [{ name: 'made_up' }],
    call: async (...args) => {
      asked.push(args);
      return { text: 'made-up answer', isError: false };
    },
  };
  const send = async (method, params, options = {}) => (await handleMessage({
    jsonrpc: '2.0', id: 1, method, params,
  }, { [PROJECT_KEY]: 'Not A Project' }, { backend, ...options })).result;
  assert.equal((await send('initialize')).instructions, 'made-up instructions');
  assert.deepEqual(await send('tools/list'), { tools: [{ name: 'made_up' }] });
  const { signal } = new AbortController();
  const origin = { from: '192.0.2.7', client: 'laptop' };
  assert.deepEqual(
    await send('tools/call', { name: 'local_exec', arguments: { target: 'shop/infra' } }, { origin, signal }),
    { content: [{ type: 'text', text: 'made-up answer' }], isError: false },
  );
  await send('tools/call', { name: 'list_targets' });
  assert.deepEqual(asked, [
    ['local_exec', { target: 'shop/infra' }, { origin, signal }],
    ['list_targets', {}, { origin: undefined, signal: undefined }],
  ]);
});

test('oneProject, the backend when none is given, answers as the functions of one project', async () => {
  const w = world();
  w.inventory('shop', JIRA);
  w.live('shop', [folder(w, 'infra', 'shop files\n')]);
  w.tools('shop', [['jira', 'get_issue']]);
  const env = withProject(w.env, 'shop');
  const backend = oneProject(env);
  assert.deepEqual(Object.keys(backend), ['instructions', 'tools', 'call']);
  assert.equal(backend.instructions(), instructionsFor(env));
  assert.deepEqual(backend.tools(), listedTools(env));
  assert.deepEqual(names(backend.tools()), [...FIXED, 'jira__get_issue']);
  const call = ['local_exec', { target: 'infra', command: 'cat who.txt' }];
  assert.deepEqual(await backend.call(...call), await callTool(...call, env));
  assert.deepEqual(w.log('shop').filter((e) => e.event === 'call').map((e) => [e.target, e.decision]), [['infra', 'allowed'], ['infra', 'allowed']]);
  // A backend is made for every message: an env that breaks the project rule still gives an internal error, not a throw.
  const broken = await handleMessage({ jsonrpc: '2.0', id: 1, method: 'initialize' }, { ...w.env, [PROJECT_KEY]: 'Not A Project' });
  assert.equal(broken.error.code, -32603);
});

test('inventoryForTools and mayHaveMcp say whether a project may have tools of a live session', () => {
  const w = world();
  w.inventory('shop', JIRA);
  w.inventory('ops', '{ not json');
  const of = (project) => inventoryForTools(withProject(w.env, project));
  assert.deepEqual(of(null), {});
  assert.equal(of('ops'), null);
  assert.deepEqual([null, 'shop', 'ops'].map((project) => mayHaveMcp(of(project))), [false, true, true]);
});

test('the instructions name a target PROJECT/TARGET and say how every project is started', () => {
  assert.equal(backendOf(world().env).instructions(), 'Run commands on the ssh servers, Kubernetes clusters, local folders, and '
    + 'database, queue and HTTP API targets of every project the user has running. A target is named '
    + 'PROJECT/TARGET, for example "shop/web1". Call list_targets first. Every call is checked against a per-target '
    + 'allowlist and logged. If a project is not running, ask the user to run "ksproxy start --project NAME", or '
    + '"ksproxy start --all-projects" for every project.');
});

test('a target that is not a text, or is not PROJECT/TARGET, reaches no project and no log, with the tool of every kind', async () => {
  const w = world();
  for (const project of [null, 'shop', 'ops']) w.live(project, KINDS.map((kind) => ({ kind: kind.key, name: 'web1', allow: 'any', state: 'up' })));
  const asked = await Promise.all([null, 'shop', 'ops'].map((project) => w.serve(project, () => 'never')));
  const backend = backendOf(w.env);
  for (const { tool } of KINDS) {
    for (const value of [undefined, null, 5, true, ['shop/web1'], { project: 'shop', target: 'web1' }]) {
      const args = value === undefined ? {} : { [tool.nameKey]: value };
      const routed = backend.projectOfCall(tool.name, args);
      assert.deepEqual(routed, { answer: failure(`invalid arguments: ${tool.nameKey} must be a string`) }, tool.name);
      assert.deepEqual(await backend.call(tool.name, args), routed.answer);
    }
    // The name of a target that every project has, and of one that only one has, is never guessed.
    for (const value of ['web1', 'a/b/c', '/web1', 'shop/', '', 'Shop/web1', 'shop/web_1', 'shop//web1', '../web1', 'shop/web1\n']) {
      const args = { [tool.nameKey]: value, [tool.detailKey]: 'x' };
      assert.deepEqual(backend.projectOfCall(tool.name, args), { answer: failure(INVALID_TARGET) }, `${tool.name} ${value}`);
      assert.deepEqual(await backend.call(tool.name, args), failure(INVALID_TARGET));
    }
  }
  assert.deepEqual(asked, [[], [], []]);
  for (const project of [null, 'shop', 'ops']) assert.deepEqual(w.log(project), []);
});

test('a project that is not running gets its own text, whether it exists or not, and no other project gets the call', async () => {
  const w = world();
  w.live('shop', [folder(w, 'infra', 'shop files\n')]);
  w.inventory('web', { local: [{ name: 'infra', cwd: '/srv/web', allow: ['cat *'] }] });
  // ops ended: its folder is there, its session is not. old has a session of a process that is gone.
  w.live('ops', []);
  w.stop('ops');
  const { pid } = spawnSync(process.execPath, ['-e', '']);
  writeSession(path.join(w.stateOf('old'), 'session'), { version: 1, pid, targets: [] });
  const backend = backendOf(w.env);
  const call = (target) => backend.call('local_exec', { target, command: 'cat who.txt' });
  for (const project of ['ops', 'old', 'web', 'nope']) assert.deepEqual(await call(`${project}/infra`), failure(stopped(project)));
  assert.deepEqual(await call('default/infra'), failure(DEFAULT_STOPPED));
  assert.deepEqual(w.log('shop'), []);
  assert.deepEqual(['web', 'nope'].map((project) => fs.existsSync(w.stateOf(project))), [false, false], 'a call makes no folder');
  assert.deepEqual(await call('shop/infra'), { text: 'exit code: 0\n--- stdout ---\nshop files', isError: false });
});

test('a project folder that is a link is never followed: not by a call, the list, or the tools of its MCP servers', async () => {
  const w = world();
  w.inventory('shop', JIRA);
  w.inventory('ops', JIRA);
  w.live('shop', [folder(w, 'infra', 'shop files\n'), jira()]);
  w.tools('shop', [['jira', 'get_issue']]);
  const asked = await w.serve('shop', () => 'exit code: 0');
  const backend = backendOf(w.env);
  // ops is a link to the folder of shop: a call for ops must not become one of shop.
  fs.symlinkSync(w.stateOf('shop'), w.stateOf('ops'));
  assert.deepEqual(await backend.call('local_exec', { target: 'ops/infra', command: 'cat who.txt' }), failure(stopped('ops')));
  assert.deepEqual(await backend.call('list_targets', { project: 'ops' }), { text: stopped('ops'), isError: false });
  assert.deepEqual((await listed(backend)).projects.map((p) => p.name), ['shop']);
  assert.deepEqual(names(backend.tools()).filter((name) => name.includes('__')), ['shop__jira__get_issue']);
  assert.deepEqual(await backend.call('ops__jira__get_issue', {}), failure('unknown tool: ops__jira__get_issue'));
  assert.deepEqual(asked, []);

  // The folder of shop becomes a link between the routing of a call and its run.
  const direct = backend.projectOfCall('shop__jira__get_issue', {});
  const fixed = backend.projectOfCall('local_exec', { target: 'shop/infra', command: 'cat who.txt' });
  fs.rmSync(w.stateOf('ops'));
  fs.renameSync(w.stateOf('shop'), path.join(w.base, 'moved'));
  fs.symlinkSync(path.join(w.base, 'moved'), w.stateOf('shop'));
  assert.deepEqual(await direct.run({}), failure('unknown tool: shop__jira__get_issue'));
  assert.deepEqual(await fixed.run({}), failure(stopped('shop')));
  assert.deepEqual(asked, []);
});

test('a target with the same name in three projects: the call reaches the one that is named, by its rules, and is in its log only', async () => {
  const w = world();
  w.live(null, [folder(w, 'infra', 'default files\n', { allow: ['cat who.txt'] })]);
  w.live('shop', [folder(w, 'infra', 'shop files\n', { allow: ['cat who.txt', 'ls'] })]);
  w.live('ops', [folder(w, 'infra', 'ops files\n', { allow: ['ls'] })]);
  // An inherited project, as a user may have set it by hand, chooses nothing.
  const backend = backendOf({ ...w.env, [PROJECT_KEY]: 'ops' });
  const run = (target, command) => backend.call('local_exec', { target, command });
  assert.equal((await run('default/infra', 'cat who.txt')).text, 'exit code: 0\n--- stdout ---\ndefault files');
  assert.equal((await run('shop/infra', 'cat who.txt')).text, 'exit code: 0\n--- stdout ---\nshop files');
  assert.equal((await run('ops/infra', 'ls')).text, 'exit code: 0\n--- stdout ---\nwho.txt');

  // The refusal shows the full name. The command for the user, and the reason in the log, keep today's text.
  const refused = await run('ops/infra', 'cat who.txt');
  const own = await callTool('local_exec', { target: 'infra', command: 'cat who.txt' }, withProject(w.env, 'ops'));
  assert.equal(refused.isError, true);
  assert.ok(own.text.startsWith('REFUSED (local infra): not on the allowlist'), own.text);
  assert.equal(refused.text, own.text.replace('REFUSED (local infra): ', 'REFUSED (local ops/infra): '));

  const calls = (project) => w.log(project).filter((e) => e.event === 'call').map((e) => [e.target, e.command, e.decision, e.reason]);
  assert.deepEqual(calls(null), [['infra', 'cat who.txt', 'allowed', undefined]]);
  assert.deepEqual(calls('shop'), [['infra', 'cat who.txt', 'allowed', undefined]]);
  const reason = own.text.slice('REFUSED (local infra): '.length);
  assert.deepEqual(calls('ops'), [
    ['infra', 'ls', 'allowed', undefined], ['infra', 'cat who.txt', 'refused', reason], ['infra', 'cat who.txt', 'refused', reason],
  ]);
});

test('projectOfCall gives the project before the call runs, and the session is read when it runs', async () => {
  const w = world();
  const backend = backendOf(w.env);
  const args = { target: 'shop/infra', command: 'cat who.txt' };
  const before = backend.projectOfCall('local_exec', args);
  assert.deepEqual(Object.keys(before), ['project', 'run']);
  assert.equal(before.project, 'shop');
  assert.equal(backend.projectOfCall('local_exec', { ...args, target: 'default/infra' }).project, null);
  assert.deepEqual(args, { target: 'shop/infra', command: 'cat who.txt' }, 'the arguments of the caller are not changed');
  // shop starts after its call was routed, and ends after another one was.
  w.live('shop', [folder(w, 'infra', 'shop files\n')]);
  assert.equal((await before.run({})).text, 'exit code: 0\n--- stdout ---\nshop files');
  const late = backend.projectOfCall('local_exec', args);
  w.stop('shop');
  assert.deepEqual(await late.run({}), failure(stopped('shop')));
  assert.equal(w.log('shop').filter((e) => e.event === 'call').length, 1);
});

test('the options of a call are passed on: the origin, the signal, the reviewer and stderr', async () => {
  const w = world();
  w.live('shop', [folder(w, 'infra', 'shop files\n', { allow: [], review: true, programs: ['cat', 'tail'] })]);
  const subjects = [];
  const options = {
    origin: { from: '192.0.2.7', client: 'laptop' },
    review: async (socket, subject) => {
      subjects.push([socket, subject]);
      return { allowed: true, certainty: 'sure', reason: 'fine' };
    },
    // A view of the caller never takes the place of the one of this backend.
    view: { target: () => 'wrong', noSession: () => 'wrong' },
  };
  const backend = backendOf(w.env);
  assert.equal((await backend.call('local_exec', { target: 'shop/infra', command: 'cat who.txt' }, options)).text, 'exit code: 0\n--- stdout ---\nshop files');
  assert.deepEqual(subjects, [[path.join(w.stateOf('shop'), 's', 'review-sock'), { kind: 'local', name: 'infra', argv: ['cat', 'who.txt'] }]]);
  assert.deepEqual(await backend.call('local_exec', { target: 'shop/nope', command: 'ls' }, options), failure('unknown local target: "shop/nope"; targets that are open: shop/infra'));
  await backend.call('list_targets', {}, options);
  assert.deepEqual(w.log('shop').map((e) => [e.event, e.from, e.client]), [
    ['call_start', '192.0.2.7', 'laptop'], ['call', '192.0.2.7', 'laptop'], ['call', '192.0.2.7', 'laptop'], ['list', '192.0.2.7', 'laptop'],
  ]);
  // The signal stops the program, which never ends on its own, long before its time limit.
  const controller = new AbortController();
  const running = backend.call('local_exec', { target: 'shop/infra', command: 'tail -f who.txt' }, { ...options, signal: controller.signal });
  await waitFor(() => w.log('shop').filter((e) => e.event === 'call_start').length === 2, 20000, 'the call to start');
  controller.abort();
  const cut = await running;
  assert.ok(cut.isError === true && cut.text.startsWith('exit code: null'), cut.text);
  assert.deepEqual(w.log('shop').slice(-1).map((e) => [e.event, e.command, e.exitCode, e.timedOut]), [['call', 'tail -f who.txt', null, false]]);

  // A log that cannot be written is said on the stderr given.
  fs.rmSync(path.join(w.stateOf('shop'), 'logs'), { recursive: true });
  let said = '';
  await backend.call('list_targets', {}, { stderr: { write: (text) => { said += text; } } });
  assert.match(said, /^ksproxy: could not write audit log: /);
});

test('an unknown target is answered with full names, and logged with the short ones', async () => {
  const w = world();
  w.live('shop', [folder(w, 'infra', ''), folder(w, 'web', ''), api('grafana')]);
  w.live(null, [api('grafana')]);
  const backend = backendOf(w.env);
  assert.deepEqual(
    await backend.call('local_exec', { target: 'shop/nope', command: 'ls' }),
    failure('unknown local target: "shop/nope"; targets that are open: shop/infra, shop/web'),
  );
  // A target of another project is as unknown as any: the answer does not say which project has it.
  assert.deepEqual(await backend.call('local_exec', { target: 'default/infra', command: 'ls' }), failure('unknown local target: "default/infra"; targets that are open: none'));
  assert.deepEqual(w.log('shop').map((e) => [e.target, e.reason, e.short]), [['nope', 'unknown local target: "nope"; targets that are open: infra, web', 'unknown target']]);
  assert.deepEqual(w.log(null).map((e) => [e.target, e.reason]), [['infra', 'unknown local target: "infra"; targets that are open: none']]);
});

test('only the exact start of a refusal of this call gets the full name, and nothing after it changes', async () => {
  const w = world();
  w.live('shop', [api('grafana')]);
  let text;
  await w.serve('shop', () => text);
  const backend = backendOf(w.env);
  const call = async () => (await backend.call('http_request', { target: 'shop/grafana', method: 'GET', path: '/api' })).text;
  const why = 'not on the allowlist. $& $1 the target grafana; run `ksproxy check --project shop http grafana`; REFUSED (http grafana): again';
  text = `REFUSED (http grafana): ${why}`;
  assert.equal(await call(), `REFUSED (http shop/grafana): ${why}`);
  for (text of [
    'REFUSED (http grafana2): why', 'REFUSED (ssh grafana): why', 'REFUSED (http grafana) : why', 'REFUSED (http grafana):why',
    'REFUSED: why', ' REFUSED (http grafana): why', 'refused (http grafana): why', 'unknown tool: grafana', '',
    'exit code: 0\n--- stdout ---\nREFUSED (http grafana): said by the server',
  ]) assert.equal(await call(), text);
});

test('the output of a program that starts with REFUSED is not changed', async () => {
  const w = world();
  w.live('shop', [folder(w, 'infra', 'REFUSED (local infra): said by the file\n')]);
  assert.deepEqual(await backendOf(w.env).call('local_exec', { target: 'shop/infra', command: 'cat who.txt' }), {
    text: 'exit code: 0\n--- stdout ---\nREFUSED (local infra): said by the file', isError: false,
  });
});

test('list_targets gives the targets of every running project, the default first, then by name, with one entry in each log', async () => {
  const w = world();
  const targets = {
    shop: [folder(w, 'infra', '', { block: ['cat x'] }), api('grafana', { review: true, maxOutputKiB: 512 })],
    ops: [folder(w, 'infra', ''), jira({ tools: ['get_issue', 'x'.repeat(40)] })],
    default: [folder(w, 'infra', '')],
  };
  w.live('shop', targets.shop);
  w.live('ops', targets.ops);
  w.live('gone', [folder(w, 'infra', '')]);
  w.stop('gone');
  const backend = backendOf(w.env);
  for (const args of [[], [{}], [{ project: 'shop' }]]) {
    assert.deepEqual(Object.keys(backend.projectOfCall('list_targets', ...args)), ['list']);
  }

  // Without the default: ops, then shop.
  assert.deepEqual((await listed(backend)).projects, [{ name: 'ops', startedAt: STARTED.ops }, { name: 'shop', startedAt: STARTED.shop }]);
  w.live(null, targets.default);
  const answer = await backend.call('list_targets', {});
  assert.equal(answer.isError, false);
  const list = JSON.parse(answer.text);
  assert.equal(answer.text, JSON.stringify(list, null, 2));
  assert.deepEqual(Object.keys(list), ['projects', 'targets']);
  assert.deepEqual(list.projects, [
    { name: 'default', startedAt: STARTED.default }, { name: 'ops', startedAt: STARTED.ops }, { name: 'shop', startedAt: STARTED.shop },
  ]);
  assert.deepEqual(list.targets.map((t) => t.name), ['default/infra', 'ops/infra', 'ops/jira', 'shop/infra', 'shop/grafana']);
  const entries = (project) => w.log(project).map((e) => e.event);
  assert.deepEqual([null, 'ops', 'shop', 'gone'].map(entries), [['list'], ['list', 'list'], ['list', 'list'], []]);

  // Every other field, and their order, are those of the list of the project itself, but for the tools of an MCP server:
  // those have the names of this server's tool list.
  for (const project of [null, 'ops', 'shop']) {
    const own = JSON.parse((await callTool('list_targets', {}, withProject(w.env, project))).text).targets;
    const shown = list.targets.filter((t) => t.name.startsWith(`${project ?? 'default'}/`));
    assert.equal(JSON.stringify(shown), JSON.stringify(own.map((t) => ({
      ...t,
      name: `${project ?? 'default'}/${t.name}`,
      ...(t.tools === undefined ? {} : { tools: ['ops__jira__get_issue', directName('ops', 'jira', 'x'.repeat(40))] }),
    }))));
  }
  assert.equal(list.targets[4].outputLimit, '512 KiB per stream');
});

test('list_targets with a project gives that project only, and takes nothing but the name of one', async () => {
  const w = world();
  w.live('shop', [folder(w, 'infra', '')]);
  w.live(null, [folder(w, 'web', '')]);
  const backend = backendOf(w.env);
  const shop = await listed(backend, { project: 'shop' });
  assert.deepEqual([shop.projects.map((p) => p.name), shop.targets.map((t) => t.name)], [['shop'], ['shop/infra']]);
  assert.deepEqual([w.log(null).length, w.log('shop').length], [0, 1], 'only the log of the project that was shown has an entry');
  const own = await listed(backend, { project: 'default' });
  assert.deepEqual([own.projects.map((p) => p.name), own.targets.map((t) => t.name)], [['default'], ['default/web']]);

  assert.deepEqual(await backend.call('list_targets', { project: 'ops' }), { text: stopped('ops'), isError: false });
  w.stop(null);
  assert.deepEqual(await backend.call('list_targets', { project: 'default' }), { text: DEFAULT_STOPPED, isError: false });
  for (const project of [5, null, '', 'Shop', 'shop/infra', 'shop/', 'a'.repeat(25), ['shop'], {}]) {
    assert.deepEqual(backend.projectOfCall('list_targets', { project }), { answer: failure(INVALID_PROJECT) }, JSON.stringify(project));
    assert.deepEqual(await backend.call('list_targets', { project }), failure(INVALID_PROJECT));
  }
  w.stop('shop');
  assert.deepEqual(await backend.call('list_targets', {}), { text: NONE_RUNNING, isError: false });
  assert.deepEqual([w.log(null).length, w.log('shop').length], [1, 1]);
});

test('list_targets never rejects: a session that cannot be shown gives the internal error of today', async () => {
  const w = world();
  w.live('shop', [null]);
  const { list } = backendOf(w.env).projectOfCall('list_targets', {});
  const own = await callTool('list_targets', {}, withProject(w.env, 'shop'));
  assert.match(own.text, /^internal error: /);
  assert.deepEqual(await list(), own);
});

test('the tool list has the tool of every kind that some inventory names, as copies that name a target PROJECT/TARGET', () => {
  const w = world();
  const shared = structuredClone([toolDefinitions(null), KINDS.map((kind) => kind.tool.definition)]);
  const backend = backendOf(w.env);
  assert.deepEqual(names(backend.tools()), FIXED, 'no project at all');

  w.inventory('shop', { redis: [{ name: 'cache', host: 'cache.example', allow: ['GET *'] }] });
  w.inventory('ops', { http: [{ name: 'grafana', baseUrl: 'https://grafana.example', allow: ['GET /...'] }] });
  assert.deepEqual(names(backend.tools()), [...FIXED, 'http_request', 'redis_command']);
  w.inventory(null, { kafka: [{ name: 'events', bootstrap: 'events.example:9092', allow: ['topics --list'] }] });
  assert.deepEqual(names(backend.tools()), [...FIXED, 'http_request', 'redis_command', 'kafka_exec']);
  // A project file that is a link to nothing counts as no file, as with one project: it names no target.
  fs.symlinkSync(path.join(w.base, 'nothing.json'), path.join(w.base, 'cfg', 'projects', 'empty.json'));
  // projects/default.json is no project: what it names is not listed.
  w.inventory('default', { mongodb: [{ name: 'orders', uriEnv: 'ORDERS_URI', database: 'shop', allow: ['find orders'] }] });
  assert.deepEqual(names(backend.tools()), [...FIXED, 'http_request', 'redis_command', 'kafka_exec']);

  // An inventory that cannot be read may name every kind.
  w.inventory('web', '{ not json');
  const every = backend.tools();
  assert.deepEqual(names(every), names(toolDefinitions(null)));
  assert.ok(!names(every).includes('mcp_call'));
  assert.deepEqual(every[0].inputSchema, { type: 'object', properties: { project: PROJECT_ARGUMENT }, additionalProperties: false });
  toolDefinitions(null).forEach((definition, i) => {
    const expected = structuredClone(definition);
    if (i === 0) expected.inputSchema.properties.project = PROJECT_ARGUMENT;
    else expected.inputSchema.properties[KINDS.find((kind) => kind.tool.name === definition.name).tool.nameKey].description = TARGET_ARGUMENT;
    assert.equal(JSON.stringify(every[i]), JSON.stringify(expected), 'only the one text, or the one property, differs');
  });
  assert.deepEqual([toolDefinitions(null), KINDS.map((kind) => kind.tool.definition)], shared, 'the shared definitions are as before');
});

test('a projects folder that cannot be read may name every kind, and the running projects keep the tools of their MCP servers', () => {
  const w = world();
  w.live('shop', [jira()]);
  w.tools('shop', [['jira', 'get_issue']]);
  const backend = backendOf(w.env);
  assert.deepEqual(names(backend.tools()), FIXED, 'without an inventory file, as with one project');
  const projects = path.join(w.base, 'cfg', 'projects');
  fs.chmodSync(projects, 0o000);
  try {
    assert.deepEqual(names(backend.tools()), [...names(toolDefinitions(null)), 'shop__jira__get_issue']);
  } finally {
    fs.chmodSync(projects, 0o700);
  }
});

test('the tools of MCP servers: the same target and tool in three projects have three names, and each call reaches its own', async () => {
  const w = world();
  const asked = {};
  for (const project of [null, 'ops', 'shop']) {
    const name = project ?? 'default';
    w.inventory(project, JIRA);
    w.live(project, [jira()]);
    w.tools(project, [['jira', 'get_issue']]);
    asked[name] = await w.serve(project, () => `exit code: 0\n--- stdout ---\nthe issue of ${name}`);
  }
  // web runs and has such a tool in its file, but its inventory names no MCP server: as with one project, it has none.
  w.inventory('web', {});
  w.live('web', [jira()]);
  w.tools('web', [['jira', 'get_issue']]);
  const backend = backendOf(w.env);
  const direct = backend.tools().filter((tool) => tool.name.includes('__'));
  assert.deepEqual(direct, ['default', 'ops', 'shop'].map((name) => ({
    name: `${name}__jira__get_issue`,
    description: `[from the MCP server "${name}/jira", tool "get_issue"] about get_issue`,
    inputSchema: { type: 'object', properties: { id: { type: 'string' } } },
  })));
  for (const name of ['default', 'ops', 'shop']) {
    const call = [`${name}__jira__get_issue`, { id: `${name}-1`, target: 'shop/jira', timeout_seconds: 'its own' }];
    const { project, run } = backend.projectOfCall(...call);
    assert.equal(project, name === 'default' ? null : name);
    assert.deepEqual(await run({}), { text: `exit code: 0\n--- stdout ---\nthe issue of ${name}`, isError: false });
    // The arguments are those of the tool: whole, and none of them chooses a target.
    assert.deepEqual(asked[name], [{
      kind: 'mcp', name: 'jira', input: { tool: 'get_issue', arguments: call[1] }, timeoutSeconds: 30,
    }]);
  }
  // The same tool through mcp_call, which is not listed but answers.
  await backend.call('mcp_call', { target: 'ops/jira', tool: 'get_issue', arguments: { id: 'ops-2' } });
  assert.deepEqual([asked.default.length, asked.ops.length, asked.shop.length], [1, 2, 1]);
  assert.deepEqual(asked.ops[1].input, { tool: 'get_issue', arguments: { id: 'ops-2' } });

  for (const name of ['jira__get_issue', 'web__jira__get_issue', 'shop__jira__delete_issue', 'constructor', '__proto__', 'nope', 'nope_0123abcd']) {
    assert.deepEqual(backend.projectOfCall(name, {}), { answer: failure(`unknown tool: ${name}`) }, name);
    assert.deepEqual(await backend.call(name, {}), failure(`unknown tool: ${name}`));
  }
  assert.deepEqual([asked.default.length, asked.ops.length, asked.shop.length], [1, 2, 1]);
});

test('a tool name of neither form that the tools of MCP servers have is answered without reading anything', (t) => {
  const w = world();
  w.inventory('shop', JIRA);
  w.live('shop', [jira()]);
  w.tools('shop', [['jira', 'get_issue']]);
  const backend = backendOf(w.env);
  // What a lookup reads with: the folders of the projects, the inventories and the sessions.
  const reads = ['readdirSync', 'existsSync', 'readFileSync', 'openSync', 'lstatSync', 'statSync'].map((name) => t.mock.method(fs, name));
  const count = () => reads.reduce((sum, read) => sum + read.mock.callCount(), 0);
  for (const name of ['nope', '', 'shop_jira_get_issue', 'shop/jira', 'jira_0123abc', 'jira_0123ABCD', 'jira-0123abcd', 'jira_0123abcd_', 'toString']) {
    assert.deepEqual(backend.projectOfCall(name, {}), { answer: failure(`unknown tool: ${name}`) }, name);
  }
  assert.equal(count(), 0);
  // A name of either form is looked up, so it does read.
  for (const name of ['shop__nope', 'nope_0123abcd']) {
    const before = count();
    assert.deepEqual(backend.projectOfCall(name, {}), { answer: failure(`unknown tool: ${name}`) }, name);
    assert.ok(count() > before, name);
  }
});

test('a refusal of a tool of an MCP server shows the full name of its target', async () => {
  const w = world();
  w.inventory('shop', JIRA);
  w.live('shop', [jira()]);
  w.tools('shop', [['jira', 'get_issue']]);
  await w.serve('shop', () => 'REFUSED (mcp jira): no rule allows get_issue');
  const backend = backendOf(w.env);
  assert.equal((await backend.call('shop__jira__get_issue', {})).text, 'REFUSED (mcp shop/jira): no rule allows get_issue');
  // The session answers no call any more: the refusal and the log entry are made on this side.
  await servers.pop().close();
  assert.deepEqual(await backend.call('shop__jira__get_issue', { id: 'SHOP-1' }), failure('REFUSED (mcp shop/jira): the session did not answer'));
  assert.deepEqual(w.log('shop').map((e) => [e.tool, e.target, e.request, e.decision, e.reason]), [
    ['mcp_call', 'jira', { tool: 'get_issue', arguments: { id: 'SHOP-1' } }, 'refused', 'the session did not answer'],
  ]);
});

test('a tool of a project that stops between the list and the call, or between the routing and the run, is an unknown tool', async () => {
  const w = world();
  for (const project of ['shop', 'ops']) {
    w.inventory(project, JIRA);
    w.live(project, [jira()]);
    w.tools(project, [['jira', 'get_issue']]);
  }
  const asked = await w.serve('ops', () => 'exit code: 0');
  const backend = backendOf(w.env);
  assert.ok(names(backend.tools()).includes('shop__jira__get_issue'));
  const { project, run } = backend.projectOfCall('shop__jira__get_issue', {});
  assert.equal(project, 'shop');
  w.stop('shop');
  // The name in the answer is the one the agent used, not the one of the session.
  assert.deepEqual(await run({}), failure('unknown tool: shop__jira__get_issue'));
  assert.deepEqual(await backend.call('shop__jira__get_issue', {}), failure('unknown tool: shop__jira__get_issue'));
  assert.deepEqual(names(backend.tools()).filter((name) => name.includes('__')), ['ops__jira__get_issue']);
  assert.deepEqual(asked, []);
});

test('a long name, and a project whose name holds __, give a shortened name that calls the same tool', async () => {
  const w = world();
  // Project a__b with target c and tool d, and project a with target b and tool c__d: one plain name for two tools.
  const long = 'get_issue_and_every_comment_of_the_board';
  const tools = { shop: [['jira', long]], a__b: [['c', 'd']], a: [['b', 'c__d']] };
  const asked = {};
  for (const [project, list] of Object.entries(tools)) {
    w.inventory(project, { mcp: [{ name: list[0][0], command: ['/opt/mcp/it'], allow: [list[0][1]] }] });
    w.live(project, [jira({ name: list[0][0] })]);
    w.tools(project, list);
    asked[project] = await w.serve(project, () => 'exit code: 0');
  }
  const backend = backendOf(w.env);
  const direct = backend.tools().slice(FIXED.length);
  const expected = [directName('a', 'b', 'c__d'), directName('a__b', 'c', 'd'), directName('shop', 'jira', long)];
  assert.deepEqual(names(direct), expected);
  assert.equal(expected[0], 'a__b__c__d');
  assert.match(expected[1], /^a_b_c_d_[0-9a-f]{8}$/);
  assert.match(expected[2], /^shop_jira_get_issue_[a-z_]+_[0-9a-f]{8}$/);
  assert.ok(expected[2].length <= MAX_NAME);
  assert.deepEqual(direct.map((tool) => tool.description), [
    '[from the MCP server "a/b", tool "c__d"] about c__d', '[from the MCP server "a__b/c", tool "d"] about d',
    `[from the MCP server "shop/jira", tool "${long}"] about ${long}`,
  ]);
  for (const name of expected) await backend.call(name, {});
  assert.deepEqual(Object.entries(asked).map(([project, list]) => [project, list.map((r) => [r.name, r.input.tool])]), [
    ['shop', [['jira', long]]], ['a__b', [['c', 'd']]], ['a', [['b', 'c__d']]],
  ]);
  // Another hash is another name, and no tool.
  const other = expected[2].replace(/.$/, (last) => (last === '0' ? '1' : '0'));
  assert.deepEqual(await backend.call(other, {}), failure(`unknown tool: ${other}`));
});

test('two tools that get one shortened name are both left out, and the name calls neither', async () => {
  const w = world();
  // Found by trying: the starts and the 8 characters of the hashes of these two are the same.
  const [one, two] = ['00003269', '00037164'].map((end) => `${'x'.repeat(31)}${end}`);
  const name = directName('shop', 'jira', one);
  assert.equal(directName('shop', 'jira', two), name);
  w.inventory('shop', JIRA);
  w.live('shop', [jira()]);
  const asked = await w.serve('shop', () => 'exit code: 0');
  const backend = backendOf(w.env);
  w.tools('shop', [['jira', one], ['jira', 'get_issue']]);
  assert.deepEqual(names(backend.tools()), [...FIXED, name, 'shop__jira__get_issue']);
  w.tools('shop', [['jira', one], ['jira', 'get_issue'], ['jira', two]]);
  assert.deepEqual(names(backend.tools()), [...FIXED, 'shop__jira__get_issue']);
  assert.deepEqual(await backend.call(name, {}), failure(`unknown tool: ${name}`));
  assert.deepEqual(asked, []);
});

// Counts the programs ps that this process starts, and what it opens below the config folder of w, until the test ends.
function counting(t, w) {
  const opened = t.mock.method(fs, 'openSync');
  const started = t.mock.method(childProcess, 'spawnSync');
  syncBuiltinESMExports();
  t.after(() => {
    started.mock.restore();
    syncBuiltinESMExports();
  });
  return () => ({
    inventories: opened.mock.calls.filter((call) => String(call.arguments[0]).startsWith(path.join(w.base, 'cfg'))).length,
    ps: started.mock.calls.filter((call) => call.arguments[0] === 'ps').length,
  });
}

test('the stamp of the tool list changes with every inventory, project folder and session, and only with them', (t) => {
  const w = world();
  const backend = backendOf({ ...w.env, [PROJECT_KEY]: 'ops' });
  let last = backend.stamp();
  const same = (what) => assert.equal(backend.stamp(), last, what);
  const changed = (what) => {
    const now = backend.stamp();
    assert.notEqual(now, last, what);
    last = now;
    same(`${what}, and nothing after it`);
  };
  same('nothing at all');
  const steps = {
    'inventory.json is made': () => w.inventory(null, {}),
    'a project is made': () => w.inventory('shop', {}),
    'an inventory is changed in its place': () => w.inventory('shop', JIRA),
    'another project is made': () => w.inventory('ops', '{ not json'),
    'only the mode of an inventory changes': () => fs.chmodSync(path.join(w.base, 'cfg', 'projects', 'ops.json'), 0o600),
    'a project starts': () => w.live('shop', [jira()]),
    'the tools of its MCP servers are written': () => w.tools('shop', [['jira', 'get_issue']]),
    'the default project starts': () => w.live(null, []),
    'the default project ends': () => w.stop(null),
    'a project ends': () => w.stop('shop'),
    'a project is removed': () => fs.rmSync(path.join(w.base, 'cfg', 'projects', 'ops.json')),
    'a project folder is made': () => fs.mkdirSync(w.stateOf('web')),
    'a project folder is removed': () => fs.rmdirSync(w.stateOf('web')),
  };
  for (const [what, step] of Object.entries(steps)) {
    step();
    changed(what);
  }
  // Nothing that the tool list does not read: a link in the place of a project folder, a name that is no project, a log.
  fs.symlinkSync(w.stateOf('shop'), w.stateOf('link'));
  same('a link');
  fs.mkdirSync(w.stateOf('default'));
  fs.mkdirSync(w.stateOf('Not A Project'));
  same('names that are no project');
  fs.writeFileSync(path.join(w.stateOf('shop'), 'logs', 'audit.log'), '{}\n');
  same('a log');

  // A project folder is replaced by a link to itself: the project is gone.
  fs.renameSync(w.stateOf('shop'), path.join(w.base, 'moved'));
  fs.symlinkSync(path.join(w.base, 'moved'), w.stateOf('shop'));
  changed('a folder becomes a link');
  // Asking for it starts nothing and reads no inventory.
  const count = counting(t, w);
  same('counted');
  assert.deepEqual(count(), { inventories: 0, ps: 0 });
});

test('the stamp changes when the process of a project ends without a word', async () => {
  const w = world();
  const child = childProcess.spawn(process.execPath, ['-e', 'setInterval(() => {}, 1000)'], { stdio: 'ignore' });
  const exited = new Promise((resolve) => { child.on('exit', resolve); });
  try {
    writeSession(path.join(w.stateOf('shop'), 'session'), { version: 1, pid: child.pid, targets: [] });
    const backend = backendOf(w.env);
    const last = backend.stamp();
    assert.equal(backend.stamp(), last);
    child.kill('SIGKILL');
    await exited;
    assert.notEqual(backend.stamp(), last);
  } finally {
    child.kill('SIGKILL');
  }
});

test('a file or a folder that cannot be looked at does not hide what changes in another project', () => {
  const w = world();
  for (const project of ['shop', 'ops']) w.live(project, []);
  const closed = [path.join(w.stateOf('ops'), 'session'), path.join(w.base, 'cfg', 'projects')];
  const backend = backendOf(w.env);
  let last = backend.stamp();
  const changed = (what) => {
    const now = backend.stamp();
    assert.notEqual(now, last, what);
    last = now;
    assert.equal(backend.stamp(), last, what);
  };
  for (const folder of closed) fs.chmodSync(folder, 0o000);
  try {
    changed('two folders are closed');
    w.stop('shop');
    changed('another project ends');
    w.inventory(null, {});
    changed('the default inventory is made');
  } finally {
    for (const folder of closed) fs.chmodSync(folder, 0o700);
  }
  changed('they are open again');
  // An inventory that is a link to itself has no stat.
  const loop = path.join(w.base, 'cfg', 'projects', 'web.json');
  fs.symlinkSync(loop, loop);
  changed('a link to itself');
  w.live('shop', []);
  changed('another project starts');
});

test('the watch of the tool list for every project: a notification when it changed, and no ps and no inventory while nothing does', (t) => {
  const w = world();
  w.inventory('shop', JIRA);
  w.live('ops', []);
  const backend = backendOf(w.env);
  const written = [];
  const watch = listWatch(w.env, (text) => written.push(text), { watches: () => true, stamp: backend.stamp, tools: backend.tools });
  assert.equal(watch.declare(), true, 'whatever the inventories hold');
  watch.gave(backend.tools());
  assert.equal(watch.tick(), false, 'the list given is the list now');
  const count = counting(t, w);
  for (let i = 0; i < 5; i += 1) assert.equal(watch.tick(), false);
  assert.deepEqual(count(), { inventories: 0, ps: 0 });

  w.live('shop', [jira()]);
  w.tools('shop', [['jira', 'get_issue']]);
  assert.equal(watch.tick(), true, 'shop started with a tool');
  const after = count();
  assert.ok(after.inventories > 0 && after.ps > 0, JSON.stringify(after));
  assert.equal(watch.tick(), false);
  assert.deepEqual(count(), after, 'and nothing more');
  w.live('ops', [folder(w, 'infra', '')]);
  assert.equal(watch.tick(), false, 'ops started again: the list is the same');
  w.inventory('web', { redis: [{ name: 'cache', host: 'cache.example', allow: ['GET *'] }] });
  assert.equal(watch.tick(), true, 'a project with a new kind was made');
  // An inventory that cannot be read may name every kind, so the mode of its file alone changes the list.
  const file = path.join(w.base, 'cfg', 'projects', 'web.json');
  for (const mode of [0o000, 0o600]) {
    fs.chmodSync(file, mode);
    assert.equal(watch.tick(), true, `the mode ${mode.toString(8)}`);
  }
  w.stop('shop');
  assert.equal(watch.tick(), true, 'shop ended');
  assert.deepEqual(written, Array(5).fill('{"jsonrpc":"2.0","method":"notifications/tools/list_changed"}\n'));
});

test('projects and targets named as the members of every object are only names', async () => {
  const w = world();
  w.inventory('constructor', { mcp: [{ name: 'constructor', command: ['/opt/mcp/it'], allow: ['toString'] }] });
  w.live('constructor', [jira({ name: 'constructor' }), folder(w, 'valueof', 'its files\n')]);
  w.tools('constructor', [['constructor', 'toString']]);
  const asked = await w.serve('constructor', () => 'exit code: 0');
  const backend = backendOf(w.env);
  assert.deepEqual(names(backend.tools()).slice(FIXED.length), ['constructor__constructor__toString']);
  await backend.call('constructor__constructor__toString', {});
  assert.deepEqual(asked.map((r) => [r.name, r.input.tool]), [['constructor', 'toString']]);
  assert.equal((await backend.call('local_exec', { target: 'constructor/valueof', command: 'cat who.txt' })).text, 'exit code: 0\n--- stdout ---\nits files');
  assert.deepEqual(await backend.call('local_exec', { target: 'shop/constructor', command: 'ls' }), failure(stopped('shop')));
});

test('the description of a tool of an MCP server always starts with where it comes from', () => {
  const w = world();
  w.inventory('shop', JIRA);
  w.live('shop', [jira()]);
  const described = (description) => {
    w.tools('shop', [['jira', 'get_issue']], (entry) => ({ ...entry, definition: { ...entry.definition, description } }));
    return backendOf(w.env).tools().at(-1).description;
  };
  const from = '[from the MCP server "shop/jira", tool "get_issue"]';
  assert.equal(described('[from the MCP server "jira"] Get one issue'), `${from} Get one issue`);
  // A tool without a description has the first words alone, without a space, as today.
  assert.equal(described('[from the MCP server "jira"]'), from);
  assert.equal(described('Get one issue [from the MCP server "jira"]'), `${from} Get one issue [from the MCP server "jira"]`);
});
