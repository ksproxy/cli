// What start, check and validate do with a kind of the owner. The kind is pushed into KINDS, so that these tests read no
// "kinds" of an inventory: test/own-kinds-inventory.test.js does.
import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { KINDS } from '../src/kinds/index.js';
import { ownKind } from '../src/kinds/own.js';
import { main } from '../src/cli/cli.js';
import {
  cleanupAll, fakeProcess, makeWorld, ready, registerRun, stopWith, waitFor,
} from './start-helpers.js';
import { NO_LATE_OPENING } from './start-rows.js';

KINDS.push(ownKind({ name: 'shop', label: 'sh', description: 'the shop', program: 'shopctl' }));
KINDS.push(ownKind({ name: 'dns', program: 'dig' }));

after(() => cleanupAll());

const SECRET_VAR = 'OWN_KIND_TEST_SHOP_TOKEN';

async function shopWorld() {
  const world = await makeWorld();
  const bin = path.join(path.dirname(world.env.KSPROXY_CONFIG_DIR), 'bin');
  fs.mkdirSync(bin);
  fs.writeFileSync(path.join(bin, 'shopctl'), '#!/bin/sh\nexit 0\n', { mode: 0o755 });
  world.env.PATH = `${bin}:${world.env.PATH}`;
  const file = path.join(world.env.KSPROXY_CONFIG_DIR, 'inventory.json');
  const inventory = JSON.parse(fs.readFileSync(file, 'utf8'));
  inventory.shop = [{ name: 'shop-eu', env: { SHOP_TOKEN: { fromEnv: SECRET_VAR } }, allow: ['orders list'] }];
  fs.writeFileSync(file, JSON.stringify(inventory));
  return world;
}

function runMain(world, argv, host = {}) {
  const proc = fakeProcess();
  const run = { proc, done: main(argv, world.env, { ...host, process: proc }) };
  registerRun(run);
  return run;
}

const sessionOf = (world) => JSON.parse(fs.readFileSync(path.join(world.sessionDir, 'session.json'), 'utf8'));

// A screen of --interactive that keeps what start registers.
function screenStandIn() {
  const screen = {
    connect() {}, open() {}, close() {}, targets() {}, register(project) { screen.project = project; },
  };
  return screen;
}

test('session.json names the own kinds of the selected targets, and the screen gets the base of each target', async () => {
  const world = await shopWorld();
  world.env[SECRET_VAR] = 'a-value-long-enough';
  const screen = screenStandIn();
  const run = runMain(world, ['start', '--all'], { limits: NO_LATE_OPENING, screen });
  await ready(run);
  const session = sessionOf(world);
  assert.deepEqual(session.targets.map((t) => t.kind), ['ssh', 'shop']);
  assert.deepEqual(session.kinds, [{ name: 'shop', label: 'sh', description: 'the shop' }]);
  assert.equal(screen.project.item('shop-eu').base, 'command');
  assert.equal(Object.hasOwn(screen.project.item('web1'), 'base'), false);
  assert.equal(await stopWith(run), 0);
});

test('a session without a target of an own kind has no kinds field', async () => {
  const world = await shopWorld();
  const run = runMain(world, ['start', '--ssh', 'web1'], { limits: NO_LATE_OPENING });
  await ready(run);
  assert.equal(Object.hasOwn(sessionOf(world), 'kinds'), false);
  assert.equal(await stopWith(run), 0);
});

test('validate says that a missing secret of a target of an own kind is missing', async () => {
  const world = await shopWorld();
  const run = runMain(world, ['validate']);
  assert.equal(await run.done, 1);
  assert.match(run.proc.stdout.text, new RegExp(`shop-eu .*${SECRET_VAR}`));
  assert.doesNotMatch(run.proc.stdout.text, /shop-eu .*no credentials/);
});

test('check of a target of an own kind says whether a command would be allowed', async () => {
  const world = await shopWorld();
  const allowed = runMain(world, ['check', 'shop', 'shop-eu', 'orders', 'list']);
  assert.equal(await allowed.done, 0);
  assert.equal(allowed.proc.stdout.text, 'ALLOWED by rule: orders list\n');
  const refused = runMain(world, ['check', 'shop', 'shop-eu', 'orders', 'delete']);
  assert.equal(await refused.done, 1);
  assert.match(refused.proc.stdout.text, /^DENIED: not on the allowlist for this target/);
});

// A stand-in for targetState that keeps the kinds it is given for the target of the own kind.
function stateStandIn() {
  const given = [];
  const stateOf = async (target, env, kinds) => {
    if (target.name === 'shop-eu') given.push(kinds);
    return 'up';
  };
  return { given, stateOf };
}
const keysOf = (kinds) => (Array.isArray(kinds) ? kinds.map((kind) => kind.key) : []);

test('the health loop of start and ksproxy status give targetState the kinds that hold the own kind', async () => {
  const world = await shopWorld();
  world.env[SECRET_VAR] = 'a-value-long-enough';
  const health = stateStandIn();
  const run = runMain(world, ['start', '--all'], { limits: NO_LATE_OPENING, targetState: health.stateOf });
  await ready(run);
  await waitFor(() => health.given.length > 0, 10000, 'a health round');
  assert.ok(keysOf(health.given[0]).includes('shop'));
  const asked = stateStandIn();
  const status = runMain(world, ['status'], { targetState: asked.stateOf });
  assert.equal(await status.done, 0);
  assert.match(status.proc.stdout.text, /up {4}sh {4}shop-eu\n/);
  assert.ok(keysOf(asked.given[0]).includes('shop'));
  assert.equal(await stopWith(run), 0);
});
