import test, { after, afterEach, before } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { KINDS } from '../src/kinds/index.js';
import { askControl } from '../src/server/control.js';
import { REFUSED_REASONS } from '../src/kinds/mcp/index.js';
import { respServer, simpleAnswer } from './fixtures/resp-server.js';
import {
  cleanupAll, launch, makeWorld, ready, stopWith, trackDir, waitFor,
} from './start-helpers.js';
import { rowRe } from './start-rows.js';
import { tempDir } from './temp.js';

// The line of a reconnect that gets another server from uriEnv, through start: what it is compared with after a
// reconnect whose credential was refused and after a target skipped at start, and that mongodb, which has uriEnv too,
// never gets it. The redis kind is wrapped so that its open can call onRefused, as the mcp kind does when a server
// refuses a credential; the mongodb kind is wrapped so that a call of its tunnelTo is seen.

const fakeSecretCmd = new URL('./fixtures/fake-secret-cmd.js', import.meta.url).pathname;
const LIMIT = { timeout: 60000 };
const MOVED = 'now connects to another server';

const switches = { refuse: false, mongoTunnelTo: 0 };
const at = (key) => KINDS.findIndex((kind) => kind.key === key);
const redis = KINDS[at('redis')];
KINDS[at('redis')] = {
  ...redis,
  async open(target, ctx) {
    const r = await redis.open(target, ctx);
    if (switches.refuse) {
      switches.refuse = false;
      ctx.onRefused(REFUSED_REASONS[0]);
    }
    return r;
  },
};
const mongodb = KINDS[at('mongodb')];
KINDS[at('mongodb')] = {
  ...mongodb,
  tunnelTo(...args) {
    switches.mongoTunnelTo += 1;
    return mongodb.tunnelTo(...args);
  },
};

let one;
let two;
before(async () => {
  one = await respServer(simpleAnswer);
  two = await respServer(simpleAnswer);
});
const runs = new Set();
afterEach(async () => {
  for (const run of runs) {
    run.proc.emit('SIGINT');
    await run.done.catch(() => {});
  }
  runs.clear();
});
after(async () => {
  await one.close();
  await two.close();
  cleanupAll();
});

// A world whose variable SHOP_URI is the output of the stand-in secret command, read from a file at each run: set
// writes that file.
async function stringWorld(inventory, first) {
  const valueFile = path.join(tempDir('ks-moved-'), 'value');
  trackDir(path.dirname(valueFile));
  fs.writeFileSync(valueFile, first);
  const world = await makeWorld({ extraEnv: { NO_COLOR: '1', FAKE_SECRET_OUT_FILE: valueFile, KSPROXY_MONGOSH: process.execPath } });
  const file = path.join(world.env.KSPROXY_CONFIG_DIR, 'inventory.json');
  fs.writeFileSync(file, JSON.stringify({
    ...JSON.parse(fs.readFileSync(file, 'utf8')),
    ...inventory,
    secrets: { SHOP_URI: { command: [process.execPath, fakeSecretCmd] } },
  }));
  world.controlSocket = path.join(world.socketDir, 'ctl-sock');
  world.set = (value) => fs.writeFileSync(valueFile, value);
  return world;
}

async function begin(world, selection) {
  const run = launch(world, selection, { limits: { followMs: 50 } });
  runs.add(run);
  await ready(run);
  await waitFor(() => fs.existsSync(world.controlSocket), 20000, 'the control socket');
  return run;
}

// A reconnect of name that must end with end: gives the messages to the command.
async function again(world, name, end) {
  const messages = [];
  assert.deepEqual(await askControl(world.controlSocket, name, (message) => messages.push(message)), { end }, JSON.stringify(messages));
  return messages;
}

const said = (messages) => messages.filter((message) => JSON.stringify(message).includes(MOVED));
const screenLines = (run) => run.proc.stderr.text.split('\n').filter((line) => line.includes(MOVED));
const audited = (world) => fs.readFileSync(world.auditLog, 'utf8').trim().split('\n').map((line) => JSON.parse(line))
  .filter((entry) => entry.message?.includes(MOVED));
const LINE = `${MOVED} (SHOP_URI changed)`;
const redisAt = (server, db = 1) => `redis://:pw-moved-5c1d@127.0.0.1:${server.port}/${db}`;

test('a reconnect whose credential is refused leaves the kept server as it was: the next one compares with the server last used', LIMIT, async () => {
  const world = await stringWorld({ redis: [{ name: 'cache', uriEnv: 'SHOP_URI', allow: ['GET *'] }] }, redisAt(one));
  const run = await begin(world, { redis: ['cache'] });
  try {
    // Server two, but the server refuses the credential: the target is skipped, and server one stays the one used.
    world.set(redisAt(two));
    switches.refuse = true;
    assert.deepEqual(said(await again(world, 'cache', 1)), []);
    // Server one again: no line.
    world.set(redisAt(one, 2));
    assert.deepEqual(said(await again(world, 'cache', 0)), []);
    // Server two: the line.
    world.set(redisAt(two));
    assert.deepEqual(said(await again(world, 'cache', 0)), [{ error: `rds cache WARN ${LINE}` }]);
  } finally {
    assert.equal(await stopWith(run), 0);
  }
  assert.equal(screenLines(run).length, 1, run.proc.stderr.text);
  assert.deepEqual(audited(world).map(({ event, target, message }) => [event, target, message]), [['target_warn', 'cache', LINE]]);
});

test('a target skipped at start has no server to compare with: its first reconnect gives no line, the next one to another server does', LIMIT, async () => {
  const world = await stringWorld({
    redis: [
      { name: 'cache', uriEnv: 'SHOP_URI', allow: ['GET *'] },
      { name: 'keep', uriEnv: 'KEEP_URI', allow: ['GET *'] },
    ],
  }, 'not a string');
  world.env.KEEP_URI = redisAt(one);
  const run = await begin(world, { redis: ['cache', 'keep'] });
  try {
    assert.match(run.proc.stderr.text, rowRe('rds', 'SKIPPED', 'cache', 'SHOP_URI .*'));
    world.set(redisAt(one));
    assert.deepEqual(said(await again(world, 'cache', 0)), []);
    world.set(redisAt(two));
    assert.deepEqual(said(await again(world, 'cache', 0)), [{ error: `rds cache WARN ${LINE}` }]);
  } finally {
    assert.equal(await stopWith(run), 0);
  }
  assert.equal(screenLines(run).length, 1, run.proc.stderr.text);
  assert.equal(audited(world).length, 1);
});

test('mongodb, which has uriEnv too, never gets the line, and its tunnelTo is not called for it', LIMIT, async () => {
  const world = await stringWorld({
    mongodb: [{
      name: 'orders', uriEnv: 'SHOP_URI', database: 'shop', allow: ['find orders'],
    }],
  }, 'mongodb://report:pw-mongo-5c1d@db1.example.test:27017/');
  const run = await begin(world, { mongo: ['orders'] });
  try {
    world.set('mongodb://report:pw-mongo-5c1d@db2.example.test:27017/');
    assert.deepEqual(said(await again(world, 'orders', 0)), []);
  } finally {
    assert.equal(await stopWith(run), 0);
  }
  assert.equal(switches.mongoTunnelTo, 0);
  assert.deepEqual(screenLines(run), []);
  assert.deepEqual(audited(world), []);
});
