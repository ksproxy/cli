import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { validateInventory } from '../src/inventory.js';
import { inventory } from '../e2e/driver/inventory.js';
import { PROJECT_INVENTORY as TUNNEL_PROJECT } from '../e2e/driver/tunnels.js';
import { PROJECT_INVENTORY as PASSWORD_PROJECT } from '../e2e/driver/ssh-password.js';

// The e2e servers cannot run without Docker, but the inventories that the driver writes must load with the real
// validator, so that a target under the wrong kind or a bad passwordEnv fails here and not in a run of scripts/e2e.sh.
const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const read = (file) => fs.readFileSync(path.join(ROOT, file), 'utf8');

test('the e2e inventory loads, at the top level and under "targets"', () => {
  const flat = validateInventory(structuredClone(inventory));
  const nested = validateInventory({ targets: structuredClone(inventory) });
  for (const [kind, list] of Object.entries(inventory)) {
    assert.deepEqual(flat[kind].map((t) => t.name), list.map((t) => t.name), kind);
    assert.deepEqual(nested[kind].map((t) => t.name), list.map((t) => t.name), kind);
  }
});

test('the projects of the e2e driver load', () => {
  validateInventory(structuredClone(TUNNEL_PROJECT));
  const checked = validateInventory(structuredClone(PASSWORD_PROJECT));
  assert.deepEqual(checked.ssh.map((t) => t.name), ['web1-pw-bad', 'web1-pw-good', 'web1-key-nopw']);
  assert.deepEqual(checked.ssh.map((t) => t.passwordEnv), ['WEB1_WRONG_PASSWORD', 'WEB1_PASSWORD', 'WEB1_UNSET_PASSWORD']);
  // The key alone: an identityFile, and a variable that no source gives.
  assert.equal(checked.ssh[2].identityFile, '/secrets/id_ed25519');
  assert.equal(checked.ssh.filter((t) => t.identityFile !== undefined).length, 1);
});

test('the ssh targets with a saved password: the login, the ProxyJump and the variable', () => {
  const checked = validateInventory(structuredClone(inventory)).ssh;
  const web1 = checked.find((t) => t.name === 'web1-pw');
  const app1 = checked.find((t) => t.name === 'app1-pw');
  assert.equal(web1.passwordEnv, 'WEB1_PASSWORD');
  assert.equal(app1.passwordEnv, 'APP1_PASSWORD');
  assert.ok(app1.options.includes('ProxyJump=jumper@web1'));
  assert.equal(app1.jumps, undefined);
  assert.equal(checked.filter((t) => t.passwordEnv !== undefined).length, 2);
});

test('every password variable of the e2e servers is given by the driver, and its value is made and listed as a secret', () => {
  const main = read('e2e/driver/main.js');
  const script = read('e2e/setup/secrets.sh');
  const named = [
    ...validateInventory(structuredClone(inventory)).ssh,
    ...validateInventory(structuredClone(PASSWORD_PROJECT)).ssh,
  ].map((t) => t.passwordEnv).filter((name) => name !== undefined);
  assert.deepEqual([...new Set(named)].sort(), ['APP1_PASSWORD', 'WEB1_PASSWORD', 'WEB1_UNSET_PASSWORD', 'WEB1_WRONG_PASSWORD']);
  // WEB1_UNSET_PASSWORD is the one that no source holds: the driver never gives it, and there is no file for it.
  assert.equal(main.includes('WEB1_UNSET_PASSWORD'), false);
  assert.equal(script.includes('web1_unset_password'), false);
  for (const name of new Set(named).difference(new Set(['WEB1_UNSET_PASSWORD']))) {
    const file = name.toLowerCase();
    assert.ok(main.includes(`${name}: secretFile('${file}')`), `${name} is not given by main.js`);
    assert.ok(script.includes(`runner/${file}`), `${name} has no file in secrets.sh`);
    assert.ok(script.includes(`=$out/runner/${file}"`), `${name} is not listed for the leak check`);
  }
});

test('the validator refuses what the e2e check is there to catch: a bad passwordEnv, a lax host key check, and passwordEnv on another kind', () => {
  const ssh = (extra) => ({ ssh: [{ name: 'x1', host: 'web1', allow: ['uptime'], ...extra }] });
  assert.throws(() => validateInventory(ssh({ passwordEnv: 'not a name' })), /passwordEnv/);
  assert.throws(() => validateInventory(ssh({ passwordEnv: 'X1_PASSWORD', options: ['StrictHostKeyChecking=no'] })), /StrictHostKeyChecking/);
  assert.throws(() => validateInventory({ http: [{ name: 'h1', url: 'https://example.com', passwordEnv: 'X1_PASSWORD', allow: ['GET /'] }] }));
  assert.doesNotThrow(() => validateInventory(ssh({ passwordEnv: 'X1_PASSWORD', options: ['StrictHostKeyChecking=yes'] })));
});
