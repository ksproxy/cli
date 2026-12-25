import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { tunnelRoute, validateInventory } from '../src/inventory/inventory.js';
import { CASSANDRA_PROJECT, inventory } from '../e2e/driver/inventory.js';
import { PROJECT_INVENTORY as TUNNEL_PROJECT } from '../e2e/driver/tunnels.js';
import { PROJECT_INVENTORY as PASSWORD_PROJECT } from '../e2e/driver/ssh-password.js';
import { MSSQL_INVENTORY, mssqlInventory } from '../e2e/driver/mssql-inventory.js';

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
  validateInventory(structuredClone(CASSANDRA_PROJECT));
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

const wholeInventory = inventory;

// The groups of e2e/driver/main.js: the kinds of each, and whether they stand under "targets". The check runs without
// Docker: it loads each group's inventory with ksproxy's own loader, so a target under the wrong kind fails here.
const GROUPS = {
  a: { kinds: ['ssh', 'postgres', 'mysql', 'sqlite', 'redis', 'mongodb', 'rabbitmq', 'http', 'mcp', 'cassandra'], underTargets: false },
  b: { kinds: ['elasticsearch', 'kafka', 'command'], underTargets: true },
  c: { kinds: ['kubernetes'], underTargets: false },
  d: { kinds: ['oracle'], underTargets: true },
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

// Group m of scripts/e2e.sh has its own driver (e2e/driver/mssql.js) and inventory.
test('the inventory of the mssql group loads: the three kinds of tls, a wrong CA, a tunnel and a server that demands encryption', () => {
  const checked = validateInventory(structuredClone(MSSQL_INVENTORY));
  const targets = checked.mssql;
  const tls = Object.fromEntries(targets.map((t) => [t.name, t.tls]));
  assert.deepEqual(tls, {
    'ms-verify': 'verify', 'ms-require': 'require', 'ms-none': 'off', 'ms-bad-ca': 'verify', 'ms-rw': 'verify', 'ms-owner': 'verify', 'ms-tunnel': 'verify', 'ms-wrong-login': 'require', 'ms-forced-require': 'require', 'ms-forced-none': 'off',
  });
  assert.equal(tunnelRoute(checked, 'mssql', 'ms-tunnel').host, 'web1');
  const made = read('e2e/setup/secrets.sh');
  for (const variable of new Set(targets.map((t) => t.passwordEnv))) {
    assert.ok(made.includes(`runner/${variable.toLowerCase()}`), variable);
  }
});

// The ignore file of the runner image lets nothing in but what its "!" lines name, so a COPY of anything else fails
// the build.
test('every file that the runner image copies from the repository is let into its build context', () => {
  const allowed = read('e2e/images/runner/Dockerfile.dockerignore').split('\n').filter((line) => line.startsWith('!')).map((line) => line.slice(1));
  const sources = read('e2e/images/runner/Dockerfile').split('\n').filter((line) => line.startsWith('COPY ') && !line.includes('--from='))
    .flatMap((line) => line.split(/\s+/).slice(1).filter((word) => !word.startsWith('--')).slice(0, -1));
  assert.ok(sources.length > 5, sources.join(' '));
  assert.deepEqual(sources.filter((source) => !allowed.some((entry) => source === entry || source.startsWith(`${entry}/`))), []);
});

// The driver of group m also runs on a machine that has the two servers on ports of its own and no ssh server.
test('the inventory of the mssql group on a machine: the servers at the given addresses, and no tunnel without a route', () => {
  const targets = validateInventory(mssqlInventory({ E2E_MSSQL: '127.0.0.1:11433', E2E_MSSQL_FORCED: '127.0.0.1:11434', E2E_NO_TUNNEL: '1' })).mssql;
  assert.equal(targets.some((t) => t.name === 'ms-tunnel'), false);
  const address = (name) => targets.filter((t) => t.name === name).map((t) => `${t.host}:${t.port}`)[0];
  assert.deepEqual([address('ms-verify'), address('ms-forced-none')], ['127.0.0.1:11433', '127.0.0.1:11434']);
});
