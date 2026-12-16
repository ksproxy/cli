import test from 'node:test';
import assert from 'node:assert/strict';
import { serverMoved, serverAddressOf } from '../src/server-change.js';

// The server of a target whose connection comes from a string (uriEnv), kept only in memory on its slot, and the line
// of a reconnect that uses another server.

const PG = { key: 'postgres' };

test('serverAddressOf: the address, its host lower-cased, for a target with uriEnv of postgres, mysql or redis', () => {
  for (const key of ['postgres', 'mysql', 'redis']) {
    assert.equal(serverAddressOf({ key }, { uriEnv: 'SHOP_DB_URI' }, () => ({ address: 'db1.example.test:5432' })), 'db1.example.test:5432');
  }
  assert.equal(serverAddressOf(PG, { uriEnv: 'SHOP_DB_URI' }, () => ({ address: 'DB1.Example.TEST:5432' })), 'db1.example.test:5432');
  assert.equal(serverAddressOf(PG, { uriEnv: 'SHOP_DB_URI' }, () => ({ address: '[2001:DB8::1]:5432' })), '[2001:db8::1]:5432');
  // A refusal of the kind, which a target that opened does not give: nothing is kept, so nothing is compared.
  assert.equal(serverAddressOf(PG, { uriEnv: 'SHOP_DB_URI' }, () => ({ error: 'SHOP_DB_URI: no' })), null);
});

test('serverAddressOf: null without uriEnv, and for any other kind with uriEnv (mongodb); address is then not asked', () => {
  const asked = () => assert.fail('asked');
  assert.equal(serverAddressOf(PG, {}, asked), null);
  assert.equal(serverAddressOf({ key: 'mongodb' }, { uriEnv: 'MGO_URI' }, asked), null);
  assert.equal(serverAddressOf({ key: 'http' }, { uriEnv: 'X_URI' }, asked), null);
});

test('serverMoved: the line only when two known servers differ; it names the variable, never a server', () => {
  const t = { uriEnv: 'SHOP_DB_URI' };
  assert.equal(serverMoved(t, 'db1.example.test:5432', 'db2.example.test:5432'), 'now connects to another server (SHOP_DB_URI changed)');
  assert.equal(serverMoved(t, 'db1.example.test:5432', 'db1.example.test:5433'), 'now connects to another server (SHOP_DB_URI changed)');
  assert.equal(serverMoved(t, 'db1.example.test:5432', 'db1.example.test:5432'), null);
  const same = (address) => serverAddressOf(PG, t, () => ({ address }));
  assert.equal(serverMoved(t, same('db1.example.test:5432'), same('DB1.example.test:5432')), null, 'the host in other capitals is the same server');
  assert.equal(serverMoved(t, undefined, 'db1.example.test:5432'), null, 'no server was used before');
  assert.equal(serverMoved(t, null, 'db1.example.test:5432'), null);
  assert.equal(serverMoved(t, 'db1.example.test:5432', null), null);
  assert.equal(serverMoved({}, null, null), null);
});
