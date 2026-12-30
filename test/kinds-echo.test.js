import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import echo from './fixtures/kind-echo.js';
import { KINDS, kindByFlag, kindByKey, kindByTool } from '../src/kinds/index.js';
import { checkKind } from './kind-contract.js';
import { InventoryError, sampleInventory, validateInventory } from '../src/inventory/inventory.js';
import { handleMessage } from '../src/server/mcp.js';
import { callTool } from '../src/server/tools.js';
import { main } from '../src/cli/cli.js';
import {
  cleanupAll, fakeProcess, makeWorld, ready, registerRun, stopWith, waitFor,
} from './start-helpers.js';
import { tempDir } from './temp.js';
import { NO_LATE_OPENING, openingsOf, rowRe } from './start-rows.js';

KINDS.push(echo);

after(() => cleanupAll());

const sessionOf = (world) => JSON.parse(fs.readFileSync(path.join(world.sessionDir, 'session.json'), 'utf8'));

async function echoWorld() {
  const world = await makeWorld({ kubernetes: [{ name: 'lab' }], local: [{}] });
  const file = path.join(world.env.KSPROXY_CONFIG_DIR, 'inventory.json');
  const inventory = JSON.parse(fs.readFileSync(file, 'utf8'));
  inventory.echo = [{ name: 'x', description: 'prints words', allow: ['say *', 'hello ...'] }];
  fs.writeFileSync(file, JSON.stringify(inventory));
  return world;
}

function runMain(world, argv, host = {}) {
  const proc = fakeProcess();
  const run = { proc, done: main(argv, world.env, { ...host, process: proc }) };
  registerRun(run);
  return run;
}

test('the list holds echo after the three built-in kinds and the lookups find it', () => {
  assert.deepEqual(KINDS.map((kind) => kind.key), ['ssh', 'kubernetes', 'local', 'http', 'command', 'elasticsearch', 'rabbitmq', 'redis', 'postgres', 'mysql', 'sqlite', 'oracle', 'mongodb', 'kafka', 'cassandra', 'mcp', 'mssql', 'echo']);
  assert.equal(kindByKey('echo'), echo);
  assert.equal(kindByFlag('echo'), echo);
  assert.equal(kindByTool('echo_exec'), echo);
});

test('an inventory with an echo entry validates and a bad one is refused with a message that names it', () => {
  const inventory = validateInventory({ echo: [{ name: 'x', description: 'd', allow: ['say *'] }] });
  assert.deepEqual(Object.keys(inventory), ['ssh', 'kubernetes', 'local', 'http', 'command', 'elasticsearch', 'rabbitmq', 'redis', 'postgres', 'mysql', 'sqlite', 'oracle', 'mongodb', 'kafka', 'cassandra', 'mcp', 'mssql', 'echo', 'reviewers', 'extraCaFiles', 'secrets']);
  assert.deepEqual(inventory.echo, [{ kind: 'echo', name: 'x', description: 'd', allow: ['say *'] }]);
  assert.throws(() => validateInventory({ echo: [{ name: 'x', allow: 'nope' }] }), (err) => {
    assert.ok(err instanceof InventoryError);
    assert.match(err.message, /^echo "x": allow: /);
    return true;
  });
  assert.throws(() => validateInventory({ echo: [{ name: 'x', host: 'h' }] }), /echo "x": unknown field "host"/);
  assert.throws(() => validateInventory({ echo: [{ name: 'x' }, { name: 'x' }] }), /echo "x": name: duplicate name/);
  assert.throws(() => validateInventory({ echo: 'x' }), /inventory: echo: must be an array/);
  // sqlite has no sample, so the sample inventory has no list for it.
  assert.deepEqual(Object.keys(sampleInventory().targets), ['ssh', 'kubernetes', 'local', 'http', 'command', 'elasticsearch', 'rabbitmq', 'redis', 'postgres', 'mysql', 'oracle', 'mongodb', 'kafka', 'cassandra', 'mcp', 'mssql', 'echo']);
});

test('echo meets the contract of a kind', () => {
  checkKind(echo, KINDS);
  assert.equal(echo.close, undefined);
});

test('tools/list ends with echo_exec', async () => {
  const dir = tempDir('ks-echo-');
  const env = { KSPROXY_CONFIG_DIR: path.join(dir, 'cfg'), KSPROXY_STATE_DIR: path.join(dir, 'st') };
  const reply = await handleMessage({ jsonrpc: '2.0', id: 1, method: 'tools/list' }, env);
  assert.deepEqual(reply.result.tools.map((t) => t.name), ['list_targets', 'ssh_exec', 'kubectl', 'local_exec', 'echo_exec']);
});

test('ksproxy start --echo opens it after the other kinds, a call prints the words, and the session closes cleanly', async () => {
  const world = await echoWorld();
  const run = runMain(world, ['start', '--ssh', 'web1', '--kube', 'lab', '--local', 'infra', '--echo', 'x'], { limits: NO_LATE_OPENING });
  await ready(run);

  const err = run.proc.stderr.text;
  // The open is quick: no OPENING row, and the connection is in the audit log only.
  assert.doesNotMatch(err, /OPENING +x/);
  assert.deepEqual(openingsOf(world.auditLog, 'x'), ['prints the words of x']);
  assert.match(err, rowRe('echo', 'UP', 'x', 'prints words +2 rules'));
  assert.ok(err.search(rowRe('loc', 'UP', 'infra', 'a repo +2 rules')) < err.search(rowRe('echo', 'UP', 'x', '.*')), err);

  const session = sessionOf(world);
  assert.deepEqual(session.targets.map((t) => t.kind), ['ssh', 'kubernetes', 'local', 'echo']);
  assert.deepEqual(session.targets[3], {
    kind: 'echo', name: 'x', description: 'prints words', allow: ['say *', 'hello ...'], state: 'up',
  });
  assert.match(run.proc.stdout.text, /READY +4 targets/);

  const agentMd = fs.readFileSync(path.join(world.sessionDir, 'AGENT.md'), 'utf8');
  assert.ok(agentMd.includes('- `echo_exec { target, command, timeout_seconds? }`'));
  assert.ok(agentMd.includes('### echo target `x`\n- Tool: `echo_exec` with `target: "x"`'));
  assert.ok(agentMd.indexOf('### Local folder') < agentMd.indexOf('### echo target'));

  const listed = await callTool('list_targets', {}, world.env);
  assert.equal(JSON.parse(listed.text).targets.at(-1).state, 'up');

  const ok = await callTool('echo_exec', { target: 'x', command: 'say hello' }, world.env);
  assert.equal(ok.isError, false, ok.text);
  assert.ok(ok.text.includes('say hello'), ok.text);
  const open = await callTool('echo_exec', { target: 'x', command: 'hello -v b c' }, world.env);
  assert.equal(open.isError, false, open.text);
  assert.ok(open.text.includes('hello -v b c'), open.text);
  const refused = await callTool('echo_exec', { target: 'x', command: 'other' }, world.env);
  assert.equal(refused.isError, true);
  assert.match(refused.text, /^REFUSED \(echo x\): not on the allowlist for this target/);
  const bad = await callTool('echo_exec', { target: 'x', command: 'say "a"' }, world.env);
  assert.match(bad.text, /^REFUSED \(echo x\): character /);
  const unknown = await callTool('echo_exec', { target: 'nope', command: 'say a' }, world.env);
  assert.match(unknown.text, /^unknown echo target: "nope"; targets that are open: x$/);

  await waitFor(() => /DENIED/.test(run.proc.stdout.text), 10000, 'the call lines');
  assert.match(run.proc.stdout.text, /echo {2}x +ok .*say hello/);
  assert.match(run.proc.stdout.text, /echo {2}x +DENIED +other {2}\[not on allowlist\]/);

  const status = runMain(world, ['status']);
  assert.equal(await status.done, 0);
  assert.match(status.proc.stdout.text, /up {4}echo {2}x\n/);

  assert.equal(await stopWith(run), 0);
  assert.match(run.proc.stderr.text, /CLOSED +5 calls: 2 ok, 0 failed, 3 denied/);
  assert.equal(fs.existsSync(path.join(world.sessionDir, 'session.json')), false);
});

test('ksproxy check echo says whether a command would be allowed', async () => {
  const world = await echoWorld();
  const allowed = runMain(world, ['check', 'echo', 'x', 'say', 'hi']);
  assert.equal(await allowed.done, 0);
  assert.equal(allowed.proc.stdout.text, 'ALLOWED by rule: say *\n');
  const refused = runMain(world, ['check', 'echo', 'x', 'other']);
  assert.equal(await refused.done, 1);
  assert.match(refused.proc.stdout.text, /^DENIED: not on the allowlist for this target/);
  const unknown = runMain(world, ['check', 'echo', 'nope', 'say', 'hi']);
  assert.equal(await unknown.done, 2);
  assert.match(unknown.proc.stderr.text, /^unknown echo target "nope"; known echo targets: x\n$/);
});

test('start --echo with a name that is not in the inventory is refused, and --all opens echo too', async () => {
  const world = await echoWorld();
  const wrong = runMain(world, ['start', '--echo', 'nope']);
  assert.equal(await wrong.done, 1);
  assert.match(wrong.proc.stderr.text, /^unknown echo target "nope"; known echo targets: x$/m);

  const run = runMain(world, ['start', '--all']);
  await ready(run);
  assert.deepEqual(sessionOf(world).targets.map((t) => t.kind), ['ssh', 'kubernetes', 'local', 'echo']);
  assert.equal(await stopWith(run), 0);
});
