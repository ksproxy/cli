import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { PassThrough } from 'node:stream';
import vault, { control } from './fixtures/kind-brokered.js';
import { KINDS } from '../src/kinds/index.js';
import { InventoryError, checkSecretVariable } from '../src/inventory/checks.js';
import { validateInventory } from '../src/inventory/inventory.js';
import { serve } from '../src/server/mcp.js';
import { callTool } from '../src/server/tools.js';
import { writeSession } from '../src/server/session.js';
import {
  cleanupAll, launch, makeWorld, ready, stopWith, waitFor,
} from './start-helpers.js';

KINDS.push(vault);
after(() => cleanupAll());

const TOKEN_VAR = 'VAULT_TEST_TOKEN';

async function vaultWorld() {
  const world = await makeWorld({ extraEnv: { [TOKEN_VAR]: 'tok-for-the-audit-test' } });
  const file = path.join(world.env.KSPROXY_CONFIG_DIR, 'inventory.json');
  const inventory = JSON.parse(fs.readFileSync(file, 'utf8'));
  inventory.vault = [{
    name: 'v1', tokenEnv: TOKEN_VAR, description: 'test vault', allow: ['read *'],
  }];
  fs.writeFileSync(file, JSON.stringify(inventory));
  world.auditFile = path.join(world.env.KSPROXY_STATE_DIR, 'logs', 'audit.log');
  return world;
}

const callsOf = (file) => fs.readFileSync(file, 'utf8').trim().split('\n').map((line) => JSON.parse(line))
  .filter((e) => e.event === 'call' && e.tool === 'vault_read');

test('the refusals ksproxy mcp makes itself for a brokered kind are audited once, by mcp; a forwarded call once, by start', async () => {
  const world = await vaultWorld();
  const run = launch(world, { vault: ['v1'] });
  await ready(run);
  const ask = (args) => callTool('vault_read', args, world.env);
  assert.equal((await ask({ target: 'v1', command: 5 })).text, 'invalid arguments: command must be a string');
  assert.equal((await ask({ target: 7, command: 'read a' })).text, 'invalid arguments: target must be a string');
  assert.equal((await ask({ target: 'v1', command: 'read a', timeout_seconds: 0 })).text,
    'invalid arguments: timeout_seconds must be an integer from 1 to 600');
  assert.equal((await ask({ target: 'nope', command: 'read a' })).text, 'unknown vault target: "nope"; targets that are open: v1');
  assert.equal((await ask({ target: 'v1', command: 'read a' })).isError, false);
  assert.equal((await ask({ target: 'v1', command: 'write a' })).isError, true);

  const calls = callsOf(world.auditFile);
  // A call refused before any rule decided it has no ruleAt; the allowed and the refused one that start decided have one.
  assert.deepEqual(calls.map((e) => [e.target, e.command, e.decision, e.short ?? e.ruleAt, e.kind, Object.hasOwn(e, 'ruleAt')]), [
    ['v1', null, 'refused', 'invalid arguments', 'vlt', false],
    ['7', 'read a', 'refused', 'invalid arguments', 'vlt', false],
    ['v1', 'read a', 'refused', 'invalid arguments', 'vlt', false],
    ['nope', 'read a', 'refused', 'unknown target', 'vlt', false],
    ['v1', 'read a', 'allowed', 'allow[0]', 'vlt', true],
    ['v1', 'write a', 'refused', 'not on allowlist', 'vlt', true],
  ]);
  assert.equal(calls[5].ruleAt, 'none');
  assert.equal(calls[3].reason, 'unknown vault target: "nope"; targets that are open: v1');
  await waitFor(() => /vlt +nope +DENIED +read a {2}\[unknown target\]/.test(run.proc.stdout.text), 10000, 'the live line');
  assert.equal(await stopWith(run), 0);
  assert.match(run.proc.stderr.text, /CLOSED +6 calls: 1 ok, 0 failed, 5 denied/);
});

test('a call socket path that cannot be used is refused and audited by mcp', async () => {
  const world = await vaultWorld();
  const env = { ...world.env, KSPROXY_STATE_DIR: path.join(world.base, 'd'.repeat(90)) };
  const sessionDir = path.join(env.KSPROXY_STATE_DIR, 'session');
  fs.mkdirSync(path.join(env.KSPROXY_STATE_DIR, 'logs'), { recursive: true });
  writeSession(sessionDir, {
    pid: process.pid,
    startedAt: 'now',
    targets: [{
      kind: 'vault', name: 'v1', description: '', allow: ['read *'], state: 'up',
    }],
  });
  assert.deepEqual(await callTool('vault_read', { target: 'v1', command: 'read a' }, env), {
    text: 'REFUSED (vault v1): the session did not answer', isError: true,
  });
  const [entry] = callsOf(path.join(env.KSPROXY_STATE_DIR, 'logs', 'audit.log'));
  assert.equal(entry.decision, 'refused');
  assert.equal(entry.short, 'session did not answer');
  assert.equal(entry.reason, 'the session did not answer');
  assert.equal(entry.command, 'read a');
});

test('a call too large to send never reaches start, so mcp refuses and audits it, once', async () => {
  const world = await vaultWorld();
  const run = launch(world, { vault: ['v1'] });
  await ready(run);
  const big = `read ${'x'.repeat(300 * 1024)}`;
  assert.deepEqual(await callTool('vault_read', { target: 'v1', command: big }, world.env), {
    text: 'REFUSED (vault v1): the call could not be sent', isError: true,
  });
  assert.equal(await stopWith(run), 0);
  const calls = callsOf(world.auditFile);
  assert.equal(calls.length, 1);
  assert.equal(calls[0].decision, 'refused');
  assert.equal(calls[0].short, 'call not sent');
  assert.equal(calls[0].reason, 'the call could not be sent');
  assert.equal(calls[0].target, 'v1');
});

test('a session whose call socket is missing never sees the call, so mcp refuses and audits it', async () => {
  const world = await vaultWorld();
  const sessionDir = path.join(world.env.KSPROXY_STATE_DIR, 'session');
  fs.mkdirSync(path.join(world.env.KSPROXY_STATE_DIR, 'logs'), { recursive: true });
  writeSession(sessionDir, {
    pid: process.pid,
    startedAt: 'now',
    targets: [{
      kind: 'vault', name: 'v1', description: '', allow: ['read *'], state: 'up',
    }],
  });
  assert.deepEqual(await callTool('vault_read', { target: 'v1', command: 'read a' }, world.env), {
    text: 'REFUSED (vault v1): the session did not answer', isError: true,
  });
  const calls = callsOf(world.auditFile);
  assert.equal(calls.length, 1);
  assert.equal(calls[0].short, 'session did not answer');
  assert.equal(calls[0].reason, 'the session did not answer');
  assert.equal(calls[0].command, 'read a');
});

test('a 65th call while 64 run is dropped unread by start, so mcp refuses and audits it; every call is audited once', async () => {
  const world = await vaultWorld();
  const file = path.join(world.env.KSPROXY_CONFIG_DIR, 'inventory.json');
  const inventory = JSON.parse(fs.readFileSync(file, 'utf8'));
  inventory.vault[0].allow = ['read *', 'hang'];
  fs.writeFileSync(file, JSON.stringify(inventory));
  const run = launch(world, { vault: ['v1'] });
  await ready(run);
  const before = control.hanging;
  const held = Array.from({ length: 64 }, () => callTool('vault_read', { target: 'v1', command: 'hang', timeout_seconds: 600 }, world.env));
  await waitFor(() => control.hanging === before + 64, 20000, '64 calls running inside start');
  assert.deepEqual(await callTool('vault_read', { target: 'v1', command: 'read a' }, world.env), {
    text: 'REFUSED (vault v1): the session did not answer', isError: true,
  });
  assert.equal(await stopWith(run), 0);
  await Promise.all(held);
  const calls = callsOf(world.auditFile);
  assert.equal(calls.length, 65);
  const byMcp = calls.filter((e) => e.command === 'read a');
  assert.equal(byMcp.length, 1);
  assert.equal(byMcp[0].short, 'session did not answer');
  assert.equal(byMcp[0].reason, 'the session did not answer');
  assert.equal(calls.filter((e) => e.command === 'hang').length, 64);
});

test('an entry without --all-projects waits for start as long as ever: the limit of the call and 75 s, and 70 s for the reviewer', async (t) => {
  const world = await vaultWorld();
  const state = world.env.KSPROXY_STATE_DIR;
  for (const folder of ['logs', 's']) fs.mkdirSync(path.join(state, folder), { recursive: true });
  writeSession(path.join(state, 'session'), {
    pid: process.pid,
    startedAt: 'now',
    callGo: true,
    targets: [
      {
        kind: 'vault', name: 'v1', description: '', allow: ['read *'], state: 'up',
      },
      {
        kind: 'local', name: 'infra', description: '', allow: [], state: 'up', review: true, programs: ['touch'], cwd: world.proj, path: '/usr/bin:/bin', protected: [],
      },
    ],
  });
  // Stand-ins for the two sockets of start, which read and answer only when the test closes them.
  const held = [];
  const silent = ['call', 'review'].map((name) => net.createServer((conn) => conn.once('data', () => held.push(conn)))
    .listen(path.join(state, 's', `${name}-sock`)));
  await Promise.all(silent.map((server) => new Promise((resolve) => { server.on('listening', resolve); })));
  const timers = t.mock.method(globalThis, 'setTimeout');
  const limits = () => timers.mock.calls.map((call) => call.arguments[1]).filter((ms) => ms >= 60000);
  const input = new PassThrough();
  const output = new PassThrough();
  let written = '';
  output.on('data', (chunk) => { written += chunk; });
  try {
    const done = serve({ input, output, env: world.env });
    const send = (id, name, args) => input.write(`${JSON.stringify({
      jsonrpc: '2.0', id, method: 'tools/call', params: { name, arguments: args },
    })}\n`);
    send(1, 'vault_read', { target: 'v1', command: 'read a', timeout_seconds: 600 });
    await waitFor(() => held.length === 1, 20000, 'the call');
    send(2, 'local_exec', { target: 'infra', command: 'touch made.txt' });
    // The end of the input ends no wait: the two calls are answered one after the other, once their sockets close.
    input.end();
    assert.deepEqual([written, limits()], ['', [675000]]);
    held[0].destroy();
    await waitFor(() => held.length === 2, 20000, 'the review');
    assert.deepEqual(limits(), [675000, 70000]);
    held[1].destroy();
    await done;
  } finally {
    await Promise.all(silent.map((server) => new Promise((resolve) => { server.close(resolve); })));
  }
  const answers = written.trim().split('\n').map((line) => JSON.parse(line));
  assert.deepEqual(answers.map((answer) => [answer.id, answer.result.isError]), [[1, true], [2, true]]);
  assert.equal(answers[0].result.content[0].text, 'REFUSED (vault v1): the session did not answer');
  assert.match(answers[1].result.content[0].text, /^REFUSED \(local infra\): .* The reviewer did not approve it\.$/);
});

test('a caller that leaves during a call of start does not end it: start writes its one entry, and mcp none', async () => {
  const world = await vaultWorld();
  const file = path.join(world.env.KSPROXY_CONFIG_DIR, 'inventory.json');
  const inventory = JSON.parse(fs.readFileSync(file, 'utf8'));
  inventory.vault[0].allow = ['hang'];
  fs.writeFileSync(file, JSON.stringify(inventory));
  const run = launch(world, { vault: ['v1'] });
  await ready(run);
  const [before, aborted] = [control.hanging, control.aborted];
  const leaver = new AbortController();
  // signal, the one that ends a program of this process, does not end the wait for start. leave does.
  const { signal } = leaver;
  let ended = false;
  const call = (options) => callTool('vault_read', { target: 'v1', command: 'hang', timeout_seconds: 20 }, world.env, options);
  const waiting = call({ signal }).then(() => { ended = true; });
  const left = call({ leave: signal });
  await waitFor(() => control.hanging === before + 2, 20000, 'two calls running inside start');
  leaver.abort();
  assert.deepEqual(await left, { text: 'REFUSED (vault v1): the session did not answer', isError: true });
  assert.deepEqual([ended, control.aborted], [false, aborted], 'both calls go on in start');
  assert.deepEqual(callsOf(world.auditFile), []);
  assert.equal(await stopWith(run), 0);
  await waiting;
  assert.deepEqual(callsOf(world.auditFile).map((e) => [e.command, e.decision, e.short]), [
    ['hang', 'refused', 'session stopped'], ['hang', 'refused', 'session stopped'],
  ]);
});

test('a caller that leaves before start has read its call, or while the reviewer is asked, is audited by mcp', async () => {
  const world = await vaultWorld();
  const state = world.env.KSPROXY_STATE_DIR;
  for (const folder of ['logs', 's']) fs.mkdirSync(path.join(state, folder), { recursive: true });
  const folder = { cwd: world.proj, path: '/usr/bin:/bin', protected: [] };
  writeSession(path.join(state, 'session'), {
    pid: process.pid,
    startedAt: 'now',
    callGo: true,
    targets: [
      {
        kind: 'vault', name: 'v1', description: '', allow: ['read *'], state: 'up',
      },
      {
        kind: 'local', name: 'infra', description: '', allow: [], state: 'up', review: true, programs: ['touch'], ...folder,
      },
    ],
  });
  // Stand-ins for the two sockets of start, which read and never answer.
  const leavers = { call: new AbortController(), review: new AbortController() };
  const silent = Object.entries(leavers).map(([name, leaver]) => net.createServer((conn) => conn.once('data', () => leaver.abort()))
    .listen(path.join(state, 's', `${name}-sock`)));
  await Promise.all(silent.map((server) => new Promise((resolve) => { server.on('listening', resolve); })));
  try {
    assert.deepEqual(await callTool('vault_read', { target: 'v1', command: 'read a' }, world.env, { leave: leavers.call.signal }), {
      text: 'REFUSED (vault v1): the session did not answer', isError: true,
    });
    const refused = await callTool('local_exec', { target: 'infra', command: 'touch made.txt' }, world.env, { leave: leavers.review.signal });
    assert.equal(refused.isError, true);
    assert.match(refused.text, /^REFUSED \(local infra\): .* The reviewer did not approve it\.$/);
    assert.equal(fs.existsSync(path.join(world.proj, 'made.txt')), false);
  } finally {
    await Promise.all(silent.map((server) => new Promise((resolve) => { server.close(resolve); })));
  }
  const entries = fs.readFileSync(world.auditFile, 'utf8').trim().split('\n').map((line) => JSON.parse(line));
  assert.deepEqual(entries.map((e) => [e.event, e.target, e.decision, e.short]), [
    ['call', 'v1', 'refused', 'session did not answer'], ['call', 'infra', 'refused', 'review not available'],
  ]);
});

test('checkSecretVariable checks the name of any variable that holds a secret, with the field in the message', () => {
  assert.equal(checkSecretVariable('GRAFANA_TOKEN', 'http "g": auth.bearerEnv'), 'GRAFANA_TOKEN');
  const fails = (value, at, holds, message) => assert.throws(() => checkSecretVariable(value, at, holds), (err) => {
    assert.ok(err instanceof InventoryError);
    assert.equal(err.message, message);
    return true;
  });
  const shape = 'must be the name of an environment variable (capitals, digits and "_") that does not start with KSPROXY_';
  for (const value of [undefined, 5, '', 'lower', '1ABC', 'A-B', `A${'B'.repeat(64)}`, 'KSPROXY_X']) {
    fails(value, 'x "y": tokenEnv', undefined, `x "y": tokenEnv: ${shape}`);
  }
  for (const value of ['PATH', 'HOME', 'KUBECONFIG', 'LC_ALL', 'SSH_AUTH_SOCK', 'NODE_OPTIONS', 'NPM_TOKEN', 'XDG_DATA_HOME']) {
    fails(value, 'x "y": tokenEnv', undefined,
      `x "y": tokenEnv: ${value} is a variable the session needs; name a variable that must hold only the secret`);
  }
  fails('PATH', 'x "y": auth.basicPasswordEnv', 'the password',
    'x "y": auth.basicPasswordEnv: PATH is a variable the session needs; name a variable that must hold only the password');
  assert.throws(() => validateInventory({ reviewers: { r1: { baseUrl: 'https://r.example.com', model: 'm', keyEnv: 'HOME' } } }), {
    message: 'reviewer "r1": keyEnv: HOME is a variable the session needs; name a variable that must hold only the key',
  });
  assert.throws(() => validateInventory({ vault: [{ name: 'v', tokenEnv: 'PATH' }] }), {
    message: 'vault "v": tokenEnv: PATH is a variable the session needs; name a variable that must hold only the token',
  });
});

test('a call whose audited form cannot be made is refused and still audited by mcp, with no error text', async () => {
  const shaped = {
    ...vault,
    key: 'ovault',
    flag: 'ovault',
    label: 'ovlt',
    word: 'ovault',
    noun: 'ovault target',
    tool: {
      name: 'ovault_call',
      nameKey: 'target',
      detailKey: 'request',
      detailIsArray: false,
      detailShape: 'object',
      auditedDetail() {
        throw new Error('cannot show /secret/path');
      },
      definition: {},
    },
  };
  KINDS.push(shaped);
  try {
    const world = await vaultWorld();
    const { env } = world;
    const stateDir = env[['KSPROXY', 'STATE', 'DIR'].join('_')];
    writeSession(path.join(stateDir, 'session'), {
      pid: process.pid,
      startedAt: 'now',
      targets: [{
        kind: 'ovault', name: 'o1', description: '', allow: ['read *'], state: 'up',
      }],
    });
    fs.mkdirSync(path.join(stateDir, 'logs'), { recursive: true });
    assert.deepEqual(await callTool('ovault_call', { target: 'o1', path: 'x' }, env), {
      text: 'invalid arguments: the call could not be written to the log', isError: true,
    });
    const entries = fs.readFileSync(world.auditFile, 'utf8').trim().split('\n').map((line) => JSON.parse(line));
    const entry = entries.at(-1);
    assert.deepEqual([entry.event, entry.tool, entry.kind, entry.target, entry.request, entry.decision, entry.short], [
      'call', 'ovault_call', 'ovlt', 'o1', null, 'refused', 'invalid arguments',
    ]);
    assert.ok(!JSON.stringify(entries).includes('/secret/path'));
  } finally {
    KINDS.splice(KINDS.indexOf(shaped), 1);
  }
});
