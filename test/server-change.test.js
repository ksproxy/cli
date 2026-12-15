import test from 'node:test';
import assert from 'node:assert/strict';
import { serverMoved, serverOf } from '../src/server-change.js';

// The server of a target whose connection comes from a string (uriEnv), kept only in memory on its slot, and the line
// of a reconnect that uses another server.

test('serverOf: the address for a target with uriEnv; null without uriEnv, and the address is then not asked', () => {
  assert.equal(serverOf({ uriEnv: 'SHOP_DB_URI' }, () => ({ address: 'db1.example.test:5432' })), 'db1.example.test:5432');
  assert.equal(serverOf({}, () => assert.fail('asked')), null);
  // A refusal of the kind, which a target that opened does not give: nothing is kept, so nothing is compared.
  assert.equal(serverOf({ uriEnv: 'SHOP_DB_URI' }, () => ({ error: 'SHOP_DB_URI: no' })), null);
});

test('serverMoved: the line only when two known servers differ; it names the variable, never a server', () => {
  const t = { uriEnv: 'SHOP_DB_URI' };
  assert.equal(serverMoved(t, 'db1.example.test:5432', 'db2.example.test:5432'), 'now connects to another server (SHOP_DB_URI changed)');
  assert.equal(serverMoved(t, 'db1.example.test:5432', 'db1.example.test:5433'), 'now connects to another server (SHOP_DB_URI changed)');
  assert.equal(serverMoved(t, 'db1.example.test:5432', 'db1.example.test:5432'), null);
  assert.equal(serverMoved(t, undefined, 'db1.example.test:5432'), null, 'no server was used before');
  assert.equal(serverMoved(t, null, 'db1.example.test:5432'), null);
  assert.equal(serverMoved(t, 'db1.example.test:5432', null), null);
  assert.equal(serverMoved({}, null, null), null);
});
