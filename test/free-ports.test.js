import test from 'node:test';
import assert from 'node:assert/strict';
import { freePorts } from './start-helpers.js';

test('freePorts: test files that run at the same time pick from parts of the range that do not overlap', async () => {
  const seen = new Map();
  for (const worker of ['1', '2', '3', '31', '32']) {
    for (const port of await freePorts(40, worker)) {
      assert.equal(seen.get(port) ?? worker, worker, `port ${port} of two workers`);
      assert.ok(port >= 15000 && port < 30000, String(port));
      seen.set(port, worker);
    }
  }
  assert.equal(seen.size, 200);
});

test('freePorts: a file that runs alone has no number and gets ports too', async () => {
  for (const worker of [undefined, '']) assert.equal(new Set(await freePorts(3, worker)).size, 3);
});

test('freePorts: a later call of the same file gives no port that an earlier call gave, though nothing holds it yet', async () => {
  const seen = [];
  for (let i = 0; i < 40; i += 1) seen.push(...await freePorts(i % 2 === 0 ? 2 : 6));
  assert.equal(new Set(seen).size, seen.length);
});
