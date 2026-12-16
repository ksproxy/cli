import test from 'node:test';
import assert from 'node:assert/strict';
import { inventory as wholeInventory } from '../e2e/driver/inventory.js';
import { validateInventory } from '../src/inventory.js';

// The groups of e2e/driver/main.js: the kinds of each, and whether they stand under "targets". The check runs without
// Docker: it loads each group's inventory with ksproxy's own loader, so a target under the wrong kind fails here.
const GROUPS = {
  a: { kinds: ['ssh', 'postgres', 'mysql', 'sqlite', 'redis', 'mongodb', 'rabbitmq', 'http', 'mcp'], underTargets: false },
  b: { kinds: ['elasticsearch', 'kafka', 'command'], underTargets: true },
  c: { kinds: ['kubernetes'], underTargets: false },
};

for (const [name, group] of Object.entries(GROUPS)) {
  test(`e2e inventory of group ${name}: ksproxy's own loader accepts it`, () => {
    const inventory = Object.fromEntries(Object.entries(wholeInventory).filter(([kind]) => group.kinds.includes(kind)));
    const written = JSON.parse(JSON.stringify(group.underTargets ? { targets: inventory } : inventory));
    assert.doesNotThrow(() => validateInventory(written));
  });
}

test('e2e inventory: every kind of the inventory belongs to a group', () => {
  const grouped = Object.values(GROUPS).flatMap((group) => group.kinds);
  assert.deepEqual(Object.keys(wholeInventory).filter((kind) => !grouped.includes(kind)), []);
});

test('e2e inventory: the new http and mcp targets stand under their own kinds', () => {
  assert.ok(wholeInventory.http.some((target) => target.name === 'gf-wide'));
  assert.ok(wholeInventory.mcp.some((target) => target.name === 'gateway-mcp'));
  assert.ok(!wholeInventory.redis.some((target) => target.name === 'gf-wide'));
});

test('e2e drivers: no two Grafana searches use the same words, so the log of the stand-in tells the targets apart', async () => {
  const fs = await import('node:fs');
  const words = [];
  for (const file of ['http.js', 'tunnels.js']) {
    const text = fs.readFileSync(new URL(`../e2e/driver/${file}`, import.meta.url), 'utf8');
    for (const match of text.matchAll(/query: \{ query: '([^']+)' \}/g)) words.push(match[1]);
    for (const match of text.matchAll(/\b(?:search|read)\('[a-z-]+', '([^']+)'/g)) words.push(match[1]);
  }
  assert.ok(words.length >= 7, `found only ${words.length} search words`);
  assert.deepEqual(words.filter((word, i) => words.indexOf(word) !== i), []);
});
