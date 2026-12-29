// The code that reads a refusal of a value: each case holds what it reads, the property or the form, and the text.
import test from 'node:test';
import assert from 'node:assert/strict';
import { InventoryError, checkPort, checkSecretVariable } from '../src/inventory/checks.js';
import { validateInventory } from '../src/inventory/inventory.js';
import { hideRoute } from '../src/ports/portforward.js';
import { sayText } from '../src/texts/say.js';

const thrown = (run) => {
  try {
    run();
  } catch (err) {
    return err;
  }
  return null;
};

test('a name that is not one carries notAName, which credentials.js reads in place of the words', () => {
  const bad = thrown(() => checkSecretVariable('a b', 'W'));
  assert.equal(bad.notAName, true);
  assert.equal(bad.message, 'W: must be the name of an environment variable (capitals, digits and "_") that does not start with KSPROXY_');
  const session = thrown(() => checkSecretVariable('PATH', 'W'));
  assert.equal(session.notAName, undefined);
  assert.equal(session.message, 'W: PATH is a variable the session needs; name a variable that must hold only the secret');
  // A key of credentials that was not given is needed, whether the entry wrote another key or none.
  const redis = { name: 'r', host: 'redis1', allow: ['ping'] };
  const needs = (raw) => thrown(() => validateInventory(raw)).message;
  assert.equal(needs({ redis: [{ ...redis, credentials: { user: { from: 'secret', key: 'U' } } }] }), 'redis "r": credentials.user: needs credentials.password as well');
  const mongo = { name: 'm', database: 'shop', allow: ['find users'] };
  assert.equal(needs({ mongodb: [mongo] }), 'mongodb "m": needs credentials.uri: { from, key }');
});

test('a refusal of a host or a port starts with the place and the field, which a port forward looks for', () => {
  for (const said of [
    sayText('valDbHost', { where: 'W', max: 253 }), sayText('valHostName', { where: 'W' }),
  ]) assert.ok(said.startsWith('W: host: '), said);
  assert.ok(sayText('valIntegerRange', { where: 'W: port', min: 1, max: 65535 }).startsWith('W: port: '));
  const taken = thrown(() => checkPort(5000, 'W: port', new Set([5000])));
  assert.ok(taken instanceof InventoryError);
  assert.equal(taken.message, 'W: port: port 5000 is already used elsewhere in the inventory');
});

test('the warning of an old field holds " is old; write ", which a test of a run and the end to end test look for', () => {
  assert.equal(sayText('valOldField', { field: 'passwordEnv', form: '"credentials"' }), 'passwordEnv is old; write "credentials"');
});

test('a route that says its address is not that of a port forward shows the name in quotes', () => {
  const said = sayText('valForwardAddress', { name: 'admin-ui' });
  assert.equal(said, 'its address is not the one of portforward "admin-ui"');
  assert.equal(hideRoute(said), said);
  assert.equal(hideRoute(`the forwards of k8s: ${said}`), `the forwards of k8s: ${said}`);
});
