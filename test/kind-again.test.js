import test, { after, beforeEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { spawn } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import againKindFor, { againControl, againKind } from './fixtures/kind-again.js';
import { checkKind } from './kind-contract.js';
import { validateInventory } from '../src/inventory/inventory.js';
import { KINDS } from '../src/kinds/index.js';
import { callTool } from '../src/server/tools.js';
import {
  cleanupAll, fakeProcess, launch, makeWorld, ready, stopWith, waitFor,
} from './start-helpers.js';
import { NO_LATE_OPENING, rowRe } from './start-rows.js';

const kind = againKind('agn');
KINDS.push(kind);

after(() => cleanupAll());
beforeEach(() => againControl.reset());

const TOKEN_VAR = 'AGAIN_TEST_VALUE';
const call = (world, command = 'ping', target = 'a1') => callTool('agn_call', { target, command }, world.env);

async function againWorld(targets = [{}], extraEnv = {}) {
  const world = await makeWorld({ extraEnv: { NO_COLOR: '1', ...extraEnv } });
  const file = path.join(world.env.KSPROXY_CONFIG_DIR, 'inventory.json');
  const inventory = JSON.parse(fs.readFileSync(file, 'utf8'));
  inventory.agn = targets.map((t) => ({ name: 'a1', description: 'an again box', allow: ['ping'], ...t }));
  fs.writeFileSync(file, JSON.stringify(inventory));
  return world;
}

test('the kind meets the contract, and the default export is the factory', () => {
  assert.equal(againKindFor, againKind);
  assert.doesNotThrow(() => checkKind(kind, KINDS));
  assert.equal(kind.closeLimit, 'agnCloseMs');
  assert.ok(kind.closeMs > 0);
  assert.equal(kind.flag, undefined);
});

test('validate: the fields of the kind, needs only with tokenEnv, review as the other brokered kinds', () => {
  const ok = validateInventory({ agn: [{ name: 'a1', tokenEnv: TOKEN_VAR, needs: true, allow: ['ping'] }] });
  assert.deepEqual(ok.agn[0], {
    kind: 'agn', name: 'a1', tokenEnv: TOKEN_VAR, description: '', allow: ['ping'], needs: true,
  });
  assert.equal(validateInventory({ agn: [{ name: 'a1', allow: ['ping'] }] }).agn[0].tokenEnv, undefined);
  const bad = (entry, message) => assert.throws(() => validateInventory({ agn: [entry] }), message);
  bad({ name: 'a1', allow: ['ping'], hold: true }, /hold/);
  bad({ name: 'a1', allow: ['ping'], slowOpen: true }, /slowOpen/);
  bad({ name: 'a1', allow: ['ping'], needs: true }, /needs: must come with tokenEnv/);
  bad({ name: 'a1', allow: ['ping'], tokenEnv: TOKEN_VAR, needs: 1 }, /needs: must be true/);
  bad({ name: 'a1', allow: ['ping'], tokenEnv: 'bad name' }, /tokenEnv/);
  bad({ name: 'a1', allow: ['ping'], review: { reviewer: 'nobody', policy: 'x' } }, /reviewer/);
  const reviewed = validateInventory({
    reviewers: { r1: { baseUrl: 'http://127.0.0.1:1/v1', model: 'm', keyEnv: 'TEST_REVIEW_KEY' } },
    agn: [{ name: 'a1', allow: ['ping'], review: { reviewer: 'r1', policy: 'read only' } }],
  });
  assert.equal(reviewed.agn[0].review.reviewer, 'r1');
});

test('open records the nonce, a call answers with it, a probe and a close record it, and no secret value is kept', { timeout: 30000 }, async () => {
  const world = await againWorld([{ tokenEnv: TOKEN_VAR, needs: true }], { [TOKEN_VAR]: 'good-value' });
  const run = launch(world, { all: true });
  await ready(run);
  assert.equal(againControl.opened.length, 1);
  const [{ name, nonce }] = againControl.opened;
  assert.equal(name, 'a1');
  assert.match(nonce, /^[0-9a-f-]{36}$/);
  const answer = await call(world);
  assert.equal(answer.isError, false);
  assert.match(answer.text, new RegExp(`a1 reached ${nonce}`));
  assert.deepEqual(againControl.calls, [{ name: 'a1', nonce }]);
  await waitFor(() => againControl.probes.length > 0, 20000, 'a probe');
  assert.deepEqual(againControl.probes[0], { name: 'a1', nonce });
  await stopWith(run);
  assert.deepEqual(againControl.closed, [{ name: 'a1', nonce }]);
  assert.ok(againControl.secretLengths.length >= 1);
  assert.ok(againControl.secretLengths.every((s) => s.name === 'a1' && s.length === 10));
  const { opened, closed, probes, calls, cutCalls, aborted, secretLengths } = againControl;
  assert.ok(!JSON.stringify({ opened, closed, probes, calls, cutCalls, aborted, secretLengths }).includes('good-value'));
});

test('needs: a token other than control.good is refused, and good can be changed', { timeout: 30000 }, async () => {
  const world = await againWorld([{ tokenEnv: TOKEN_VAR, needs: true }], { [TOKEN_VAR]: 'bad-value' });
  const proc = fakeProcess();
  const run = launch(world, { all: true }, { process: proc });
  await waitFor(() => rowRe('agn', 'SKIPPED', 'a1', 'an again box +the token was refused').test(proc.stderr.text), 20000, 'the refusal');
  assert.deepEqual(againControl.opened, []);
  run.proc.emit('SIGINT');
  await run.done;
  againControl.good = 'bad-value';
  const again = launch(world, { all: true });
  await ready(again);
  assert.equal(againControl.opened.length, 1);
  await stopWith(again);
});

test('slow: the next open of a name waits for letOpen, once; the signal ends it and records the name', { timeout: 30000 }, async () => {
  const world = await againWorld([{}]);
  againControl.slow.add('a1');
  const proc = fakeProcess();
  const run = launch(world, { all: true }, { process: proc, limits: NO_LATE_OPENING });
  // The open begins when the kind takes the name out of slow; this kind shows no OPENING row for a quick open.
  await waitFor(() => againControl.slow.size === 0, 20000, 'the open to begin');
  assert.doesNotMatch(proc.stderr.text, /OPENING +a1/);
  assert.deepEqual(againControl.opened, []);
  againControl.letOpen();
  await ready(run);
  assert.equal(againControl.opened.length, 1);
  await stopWith(run);

  againControl.reset();
  againControl.slow.add('a1');
  const stopped = launch(world, { all: true });
  await waitFor(() => againControl.slow.size === 0, 20000, 'the open to begin');
  stopped.proc.emit('SIGINT');
  await stopped.done;
  assert.deepEqual(againControl.aborted, ['a1']);
  assert.deepEqual(againControl.opened, []);
});

test('holdCalls: a call waits until letCalls, or until its signal fires, which is recorded', { timeout: 30000 }, async () => {
  const world = await againWorld([{}]);
  const run = launch(world, { all: true });
  await ready(run);
  againControl.holdCalls = true;
  const held = call(world);
  await waitFor(() => againControl.calls.length === 1, 20000, 'the call to begin');
  let finished = false;
  held.then(() => { finished = true; });
  await new Promise((resolve) => { setTimeout(resolve, 100); });
  assert.equal(finished, false);
  againControl.letCalls();
  assert.match((await held).text, /a1 reached/);
  assert.equal(againControl.holdCalls, false);

  againControl.holdCalls = true;
  const cut = call(world);
  await waitFor(() => againControl.calls.length === 2, 20000, 'the second call to begin');
  await stopWith(run);
  await cut;
  assert.deepEqual(againControl.cutCalls, ['a1']);
});

test('holdProbes: a probe waits until letProbes, and its answer is control.probe', { timeout: 30000 }, async () => {
  const world = await againWorld([{}]);
  againControl.holdProbes = true;
  const proc = fakeProcess();
  const run = launch(world, { all: true }, { process: proc });
  await ready(run);
  await waitFor(() => againControl.probes.length === 1, 20000, 'a probe to begin');
  await new Promise((resolve) => { setTimeout(resolve, 600); });
  assert.equal(againControl.probes.length, 1, 'the probe waits');
  againControl.probe = 'down';
  againControl.letProbes();
  await waitFor(() => /agn +a1 +DOWN/.test(proc.stderr.text), 20000, 'the DOWN line');
  assert.ok(againControl.probes.length >= 1);
  await stopWith(run);
});

test('reset releases every waiter, so that an open that waits goes on', { timeout: 30000 }, async () => {
  const world = await againWorld([{}]);
  againControl.slow.add('a1');
  const run = launch(world, { all: true });
  await waitFor(() => againControl.slow.size === 0, 20000, 'the open to begin');
  againControl.reset();
  await ready(run);
  assert.equal(againControl.opened.length, 1);
  assert.equal(againControl.slow.size, 0);
  await stopWith(run);
});

const opened = { again: { nonce: 'n1' } };
const performWith = (signal) => kind.perform({ name: 'a1' }, {}, { opened, secrets: {}, signal });

test('a held probe and a held call end by themselves after waitMs, once, with the switch still set', { timeout: 30000 }, async () => {
  againControl.waitMs = 100;
  againControl.holdProbes = true;
  againControl.holdCalls = true;
  const started = Date.now();
  assert.equal(await kind.probe({ name: 'a1' }, { opened }), 'up');
  const call = await performWith(new AbortController().signal);
  assert.equal(call.exitCode, 0);
  assert.ok(Date.now() - started < 5000);
  assert.equal(againControl.holdProbes, true);
  assert.deepEqual(againControl.cutCalls, []);
  againControl.reset();
  assert.equal(againControl.waitMs, 20000);
});

test('a signal that is aborted already ends the wait of a call at once', { timeout: 30000 }, async () => {
  againControl.holdCalls = true;
  const started = Date.now();
  const call = await performWith(AbortSignal.abort());
  assert.ok(Date.now() - started < 2000);
  assert.equal(call.timedOut, true);
  assert.deepEqual(againControl.cutCalls, ['a1']);
});

test('reset frees a probe and a call that wait', { timeout: 30000 }, async () => {
  againControl.holdProbes = true;
  againControl.holdCalls = true;
  const probe = kind.probe({ name: 'a1' }, { opened });
  const call = performWith(new AbortController().signal);
  againControl.reset();
  assert.equal(await probe, 'up');
  assert.equal((await call).exitCode, 0);
});

test('a process that forgets to release a probe and a call ends by itself', { timeout: 30000 }, async () => {
  const script = fileURLToPath(new URL('./fixtures/again-child.js', import.meta.url));
  const result = await new Promise((resolve) => {
    const child = spawn(process.execPath, [script], { stdio: ['ignore', 'pipe', 'inherit'] });
    let out = '';
    child.stdout.setEncoding('utf8');
    child.stdout.on('data', (chunk) => { out += chunk; });
    const killer = setTimeout(() => child.kill('SIGKILL'), 10000);
    child.on('close', (code) => {
      clearTimeout(killer);
      resolve({ code, out });
    });
  });
  assert.deepEqual(result, { code: 0, out: 'up 0\n' });
});
