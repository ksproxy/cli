import test, { after, afterEach, beforeEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { againControl, againKind } from './fixtures/kind-again.js';
import { KINDS } from '../src/kinds/index.js';
import { askCall } from '../src/server/broker.js';
import { main } from '../src/cli/cli.js';
import { askControl, startControlServer } from '../src/server/control.js';
import {
  auditLogPath, callSocketPath, controlSocketPath, withProject,
} from '../src/inventory/paths.js';
import {
  cleanupAll, fakeProcess, launch, makeWorld, ready, stopWith, waitFor,
} from './start-helpers.js';

// A reconnect when several projects run: each project has its own control socket, the same name in two projects needs
// --project, and a reconnect of one project touches nothing of the other. start runs in-process with the test kind agn:
// once through startMany with two projects, and once as two separate start runs, one per project, on one state folder.

const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const LIMIT = { timeout: 60000 };
const C3 = 'web1 is in more than one running project (ops, shop): add --project NAME';

KINDS.push(againKind('agn'));

after(() => cleanupAll());
// Every start of a test is stopped when the test ends, also when it failed, so that one failure stays one failure.
const runs = new Set();
afterEach(async () => {
  for (const run of runs) {
    run.proc.emit('SIGINT');
    await run.done.catch(() => {});
  }
  runs.clear();
});
beforeEach(() => againControl.reset());

const target = (name) => ({ name, description: `the ${name} box`, allow: ['ping'] });
// The world of makeWorld with an empty default inventory and the projects given, each a list of agn targets.
async function world(projects) {
  const w = await makeWorld({ ssh: [], extraEnv: { NO_COLOR: '1' } });
  const dir = path.join(w.env[CONFIG_KEY], 'projects');
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  for (const [name, targets] of Object.entries(projects)) {
    fs.writeFileSync(path.join(dir, `${name}.json`), JSON.stringify({ agn: targets }));
  }
  w.of = (project) => withProject(w.env, project);
  return w;
}
// ksproxy reconnect, in-process: the exit code and what it printed.
async function command(w, args) {
  const proc = fakeProcess();
  const code = await main(['reconnect', ...args], w.env, { process: proc });
  return { code, out: proc.stdout.text, err: proc.stderr.text };
}
// The nonce of the entry that answers a call to name in the session of env.
async function nonceBehind(env, name) {
  const { text } = await askCall(callSocketPath(env), {
    kind: 'agn', name, input: 'ping', timeoutSeconds: 5,
  }, 10000, 'agn');
  const found = /reached (\S+)$/.exec(text);
  assert.ok(found !== null, text);
  return found[1];
}
const reconnectsIn = (env) => fs.readFileSync(auditLogPath(env), 'utf8').split('\n').filter((line) => line.includes('"target_reconnect"')).length;

test('startMany with shop and ops: each has its own control socket, web1 alone is C3 and sends nothing, --project shop touches only shop', LIMIT, async () => {
  const w = await world({ shop: [target('web1')], ops: [target('web1')] });
  // Both projects are ready once both control servers started and what follows their start in start ran: ready() is
  // called right after it. So no reconnect below is held by the wait of startMany for every project.
  const started = [];
  const proc = fakeProcess();
  const run = { proc };
  run.done = main(['start', '--project', 'shop,ops', '--all'], w.env, {
    process: proc,
    limits: { followMs: 50 },
    startControlServer: async (options) => {
      const server = await startControlServer(options);
      started.push(options.socket);
      return server;
    },
  });
  runs.add(run);
  await waitFor(() => started.length === 2, 20000, 'the control servers of both projects');
  await new Promise((resolve) => { setImmediate(resolve); });
  const [shop, ops] = [w.of('shop'), w.of('ops')];
  assert.notEqual(controlSocketPath(shop), controlSocketPath(ops));
  assert.deepEqual([...started].sort(), [controlSocketPath(ops), controlSocketPath(shop)].sort());
  for (const env of [shop, ops]) assert.ok(fs.statSync(controlSocketPath(env)).isSocket());
  // Each project has its own entry web1: the nonce in the answer of a call tells them apart, so the records of
  // againControl, kept by name, need no other name.
  const before = { shop: await nonceBehind(shop, 'web1'), ops: await nonceBehind(ops, 'web1') };
  assert.notEqual(before.shop, before.ops);
  const opens = againControl.opened.length;

  assert.deepEqual(await command(w, ['web1']), { code: 1, out: '', err: `${C3}\n` });
  assert.equal(againControl.opened.length, opens, 'nothing was opened');
  assert.deepEqual(againControl.closed, [], 'nothing was closed');
  assert.deepEqual([reconnectsIn(shop), reconnectsIn(ops)], [0, 0], 'no request reached a project');

  assert.deepEqual(await command(w, ['--project', 'shop', 'web1']), { code: 0, out: 'agn web1 UP\n', err: '' });
  const now = { shop: await nonceBehind(shop, 'web1'), ops: await nonceBehind(ops, 'web1') };
  assert.notEqual(now.shop, before.shop, 'web1 of shop was opened again');
  assert.equal(now.ops, before.ops, 'web1 of ops was not touched');
  assert.deepEqual(againControl.closed.map((o) => o.nonce), [before.shop], 'only web1 of shop was closed');
  assert.deepEqual([reconnectsIn(shop), reconnectsIn(ops)], [1, 0]);
  assert.match(proc.stderr.text, /^\d\d:\d\d:\d\d {2}agn {3}shop\/web1 +REOPEN +the owner asked to connect this target again$/m);
  assert.doesNotMatch(proc.stderr.text, /\d\d:\d\d:\d\d {2}agn {3}ops\/web1 +REOPEN/);
  proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

test('--all-projects: a reconnect that waits for every project goes on once the one that cannot open is left out', LIMIT, async () => {
  const w = await world({ shop: [target('s1')], ops: [{ ...target('o1'), needs: true, tokenEnv: 'AGN_VAR_TOKEN' }] });
  w.env.AGN_VAR_TOKEN = 'refused-value';
  againControl.slow.add('o1');
  const proc = fakeProcess();
  const run = { proc, done: main(['start', '--all-projects', '--all'], w.env, { process: proc, limits: { followMs: 50 } }) };
  runs.add(run);
  const shop = w.of('shop');
  // shop has opened its target and its control socket; its last lines wait for the summary of the table, which comes
  // once ops is done.
  await waitFor(() => fs.existsSync(controlSocketPath(shop)), 20000, 'the control socket of shop');
  const messages = [];
  const going = askControl(controlSocketPath(shop), 's1', (message) => messages.push(message));
  assert.ok(!proc.stdout.text.includes('Leave this running'), 'ops still opens');
  assert.ok(!proc.stdout.text.includes('mcp-template claude --all-projects'), 'ops still opens');
  againControl.letOpen();
  assert.deepEqual(await going, { end: 0 });
  assert.deepEqual(messages, [{ line: 'agn s1 UP' }]);
  assert.match(proc.stderr.text, /^\[ops\] nothing to open: left out$/m);
  assert.doesNotMatch(proc.stderr.text, /CLOSING/);
  // ops never ran: its control socket is gone, and shop is the one project of this start.
  assert.equal(fs.existsSync(controlSocketPath(w.of('ops'))), false);
  assert.ok(proc.stdout.text.includes('[shop] Leave this running'));
  assert.equal(proc.stdout.text.split('Connect your agent (once): ksproxy mcp-template claude --all-projects\n').length, 2);
  proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

test('two start runs, one per project, on one state folder: each has its own control socket, and stopping one leaves the other', LIMIT, async () => {
  const w = await world({ shop: [target('s1')], ops: [target('o1')] });
  const begin = (project) => {
    const run = launch({ env: w.of(project) }, { all: true }, { limits: { followMs: 50 } });
    runs.add(run);
    return run;
  };
  const shopRun = begin('shop');
  const opsRun = begin('ops');
  const [shop, ops] = [w.of('shop'), w.of('ops')];
  for (const [run, env] of [[shopRun, shop], [opsRun, ops]]) {
    await ready(run);
    await waitFor(() => fs.existsSync(controlSocketPath(env)), 20000, 'a control socket');
  }
  const ask = async (env, name) => {
    const messages = [];
    const result = await askControl(controlSocketPath(env), name, (message) => messages.push(message));
    return { messages, result };
  };
  // The socket of shop serves shop only: o1 is not part of its session.
  assert.deepEqual(await ask(shop, 'o1'), { messages: [{ error: 'o1 is not part of the running session' }], result: { end: 1 } });
  assert.deepEqual(await ask(ops, 'o1'), { messages: [{ line: 'agn o1 UP' }], result: { end: 0 } });
  assert.deepEqual(await command(w, ['s1']), { code: 0, out: 'agn s1 UP\n', err: '' });

  // Stopping shop closes its control socket; ops still answers on its own.
  assert.equal(await stopWith(shopRun), 0);
  assert.equal(fs.existsSync(controlSocketPath(shop)), false);
  assert.deepEqual(await ask(shop, 's1'), { messages: [], result: { gone: 'refused' } });
  const opsNonce = await nonceBehind(ops, 'o1');
  assert.deepEqual(await command(w, ['o1']), { code: 0, out: 'agn o1 UP\n', err: '' });
  assert.notEqual(await nonceBehind(ops, 'o1'), opsNonce);
  assert.deepEqual(await command(w, ['s1']), { code: 1, out: '', err: 'no running session has a target named s1\n' });
  assert.deepEqual(againControl.closed.map((o) => o.name).sort(), ['o1', 'o1', 's1', 's1']);
  assert.equal(await stopWith(opsRun), 0);
});
