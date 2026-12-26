// The review of a target of a kind of the owner, in a real start and in ksproxy check.
import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { main } from '../src/cli/cli.js';
import { callTool } from '../src/server/tools.js';
import {
  cleanupAll, fakeProcess, makeWorld, ready, registerRun, stopWith,
} from './start-helpers.js';
import { NO_LATE_OPENING } from './start-rows.js';

const server = http.createServer((req, res) => {
  let body = '';
  req.setEncoding('utf8');
  req.on('data', (chunk) => { body += chunk; });
  req.on('end', () => {
    // It approves a command that reads and refuses one that deletes.
    const { command } = JSON.parse(JSON.parse(body).messages[1].content);
    const verdict = command.includes('delete') ? 'deny' : 'allow';
    const content = JSON.stringify({ verdict, certainty: 'sure', reason: 'stand-in' });
    res.writeHead(200, { 'content-type': 'application/json' });
    res.end(JSON.stringify({ choices: [{ message: { content } }] }));
  });
});
await new Promise((resolve) => { server.listen(0, '127.0.0.1', resolve); });
after(async () => {
  cleanupAll();
  server.closeAllConnections();
  await new Promise((resolve) => { server.close(resolve); });
});

async function shopWorld() {
  const world = await makeWorld();
  const config = world.env.KSPROXY_CONFIG_DIR;
  const bin = path.join(path.dirname(config), 'bin');
  fs.mkdirSync(bin);
  fs.writeFileSync(path.join(bin, 'shopctl'), '#!/bin/sh\necho "ran $*"\n', { mode: 0o755 });
  world.env.PATH = `${bin}:${world.env.PATH}`;
  fs.writeFileSync(path.join(config, 'inventory.json'), JSON.stringify({
    reviewers: { r: { baseUrl: `http://127.0.0.1:${server.address().port}/v1`, model: 'm' } },
    kinds: { shop: { program: 'shopctl' } },
    targets: { shop: [{ name: 'shop-eu', allow: ['orders list'], review: { reviewer: 'r', policy: 'reads only' } }] },
  }), { mode: 0o600 });
  return world;
}

function runMain(world, argv, host = {}) {
  const proc = fakeProcess();
  const run = { proc, done: main(argv, world.env, { ...host, process: proc }) };
  registerRun(run);
  return run;
}

test('in a started session the reviewer of a target of an own kind decides: an approved call runs, a refused one does not', async () => {
  const world = await shopWorld();
  const run = runMain(world, ['start', '--all'], { limits: NO_LATE_OPENING });
  await ready(run);
  const approved = await callTool('shop_exec', { target: 'shop-eu', command: 'orders show' }, world.env);
  assert.equal(approved.isError, false, approved.text);
  assert.match(approved.text, /ran orders show/);
  const refused = await callTool('shop_exec', { target: 'shop-eu', command: 'orders delete' }, world.env);
  assert.equal(refused.isError, true, refused.text);
  assert.match(refused.text, /^REFUSED \(shop shop-eu\): /);
  assert.doesNotMatch(refused.text, /review not available|ran orders/);
  assert.equal(await stopWith(run), 0);
});

test('check of a target of an own kind with a review says that a running session asks the reviewer', async () => {
  const world = await shopWorld();
  const run = runMain(world, ['check', 'shop', 'shop-eu', 'orders', 'show']);
  assert.equal(await run.done, 1);
  assert.equal(run.proc.stdout.text, 'NOT ON THE ALLOWLIST: a running session asks reviewer "r"\n');
});
