import test from 'node:test';
import assert from 'node:assert/strict';
import { InventoryError, credentialVariables, validateInventory } from '../src/inventory/inventory.js';

const CLOUD = 'CLOUDFLARE_API_TOKEN';
const JIRA = 'JIRA_TOKEN';
const base = {
  reviewers: { rv: { baseUrl: 'https://review.example.com/v1', model: 'm', keyEnv: JIRA } },
  http: [{
    name: 'cloud', baseUrl: 'https://api.example.com/', auth: { bearerEnv: CLOUD }, allow: ['GET /x'],
  }],
};

function rejects(secrets, message) {
  assert.throws(() => validateInventory({ ...base, secrets }), (err) => {
    assert.ok(err instanceof InventoryError);
    assert.equal(err.message, message);
    return true;
  });
}

test('without the key secrets, inventory.secrets is an empty object', () => {
  assert.deepEqual(validateInventory(base).secrets, {});
  assert.deepEqual(validateInventory({}).secrets, {});
});

test('a command for a variable that a target or a reviewer uses is kept', () => {
  const command = ['op', 'read', 'op://shop/cloudflare/credential'];
  assert.deepEqual(validateInventory({ ...base, secrets: { [CLOUD]: { command } } }).secrets, { [CLOUD]: { command } });
  const absolute = ['/usr/local/bin/pass', 'show', 'shop/jira'];
  assert.deepEqual(validateInventory({ ...base, secrets: { [JIRA]: { command: absolute }, [CLOUD]: { command } } }).secrets,
    { [JIRA]: { command: absolute }, [CLOUD]: { command } });
  const many = Array.from({ length: 32 }, (_, i) => `w${i}`);
  assert.equal(validateInventory({ ...base, secrets: { [CLOUD]: { command: many } } }).secrets[CLOUD].command.length, 32);
});

test('the kept command is a copy, not the raw list', () => {
  const command = ['op', 'read'];
  const out = validateInventory({ ...base, secrets: { [CLOUD]: { command } } });
  command.push('x');
  assert.deepEqual(out.secrets[CLOUD].command, ['op', 'read']);
});

test('secrets must be an object', () => {
  const message = 'inventory: secrets: must be an object';
  rejects([], message);
  rejects('x', message);
  rejects(null, message);
});

test('a key must be a variable name, and is never repeated', () => {
  const message = 'inventory: secrets: the name of a field must be the name of an environment variable (capitals, digits and "_") that does not start with KSPROXY_';
  rejects({ lower: { command: ['op'] } }, message);
  rejects({ [['KSPROXY', 'X'].join('_')]: { command: ['op'] } }, message);
});

test('a key that the session needs is refused', () => {
  rejects({ PATH: { command: ['op'] } },
    'inventory: secrets: PATH: PATH is a variable the session needs; name a variable that must hold only the secret');
});

test('an entry must be an object with only command', () => {
  rejects({ [CLOUD]: [] }, `inventory: secrets: ${CLOUD}: must be an object`);
  rejects({ [CLOUD]: 'op' }, `inventory: secrets: ${CLOUD}: must be an object`);
  rejects({ [CLOUD]: { command: ['op'], shell: true } }, `inventory: secrets: ${CLOUD}: unknown field "shell"`);
});

test('a command must be 1 to 32 non-empty strings', () => {
  const message = `inventory: secrets: ${CLOUD}: command: must be a list of 1 to 32 non-empty strings`;
  rejects({ [CLOUD]: {} }, message);
  rejects({ [CLOUD]: { command: [] } }, message);
  rejects({ [CLOUD]: { command: 'op read' } }, message);
  rejects({ [CLOUD]: { command: Array.from({ length: 33 }, () => 'w') } }, message);
  rejects({ [CLOUD]: { command: ['op', ''] } }, message);
  rejects({ [CLOUD]: { command: ['op', 5] } }, message);
  rejects({ [CLOUD]: { command: ['op', 'a\0b'] } }, message);
  rejects({ [CLOUD]: { command: ['o\0p', 'x'] } }, message);
  assert.ok(!message.includes('a'.concat('\0')));
  validateInventory({ ...base, secrets: { [CLOUD]: { command: ['op', 'a\nb'] } } });
});

test('the program is a name on PATH or an absolute path', () => {
  const message = `inventory: secrets: ${CLOUD}: command: the program must be a name found on PATH or an absolute path`;
  rejects({ [CLOUD]: { command: ['./op'] } }, message);
  rejects({ [CLOUD]: { command: ['bin/op'] } }, message);
  validateInventory({ ...base, secrets: { [CLOUD]: { command: ['op', './not-the-program'] } } });
});

test('a name that no target or reviewer uses is refused', () => {
  rejects({ OTHER_TOKEN: { command: ['op'] } }, 'inventory: secrets: OTHER_TOKEN: no target or reviewer uses it');
});

test('credentialVariables lists the reviewer keys, then the variables of the kinds', () => {
  assert.deepEqual(credentialVariables(validateInventory(base)), [JIRA, CLOUD]);
  assert.deepEqual(credentialVariables(validateInventory({})), []);
});
