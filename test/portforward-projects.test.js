import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { main } from '../src/cli.js';
import { validateInventory } from '../src/inventory.js';
import { withProject } from '../src/paths.js';
import {
  everySecretFile, otherInventories, otherSecretFiles, usedPorts,
} from '../src/projects.js';
import { cleanupAll, fakeProcess, makeWorld } from './start-helpers.js';

// The portforward entries of the other inventory files: their key files are kept from local targets, and their local
// ports are taken; ksproxy check warns about an entry that does nothing.

after(cleanupAll);

const fileOf = (w, project) => (project === null
  ? path.join(w.env.KSPROXY_CONFIG_DIR, 'inventory.json')
  : path.join(w.env.KSPROXY_CONFIG_DIR, 'projects', `${project}.json`));
function write(w, project, inventory) {
  fs.mkdirSync(path.dirname(fileOf(w, project)), { recursive: true });
  fs.writeFileSync(fileOf(w, project), JSON.stringify(inventory));
}
async function check(w, args) {
  const proc = fakeProcess();
  const code = await main(['check', ...args], w.env, { process: proc });
  return { code, out: proc.stdout.text, err: proc.stderr.text };
}

test('the key and known hosts files of the entries of every other file are kept from local targets, used or not', async () => {
  const w = await makeWorld();
  write(w, null, {
    portforward: [
      { tunnel: { host: 'bastion1', identityFile: '/k/fwd_key', options: ['UserKnownHostsFile=/k/./fwd_hosts'] } },
      { tunnel: { kubernetes: 'k8s-dev' } }, { tunnel: { identityFile: '~/k/home_key' } }, { tunnel: 'x' }, null, 'x',
    ],
  });
  write(w, 'ops', { portforward: { tunnel: { identityFile: '/k/not-a-list' } } });
  write(w, 'shop', { portforward: [{ tunnel: { identityFile: '/k/own-file-is-not-other' } }] });
  const inventories = otherInventories(withProject(w.env, 'shop'));
  const others = ['/k/fwd_key', '/k/fwd_hosts', path.join(os.homedir(), 'k', 'home_key')];
  assert.deepEqual(otherSecretFiles(inventories), others);
  const own = validateInventory({ portforward: [{ name: 'f', to: 'db1.example.com:5432', tunnel: { host: 'bastion2', identityFile: '/k/own_key' } }] });
  assert.deepEqual(everySecretFile(own, inventories), { files: ['/k/own_key', ...others], problem: null });
});

test('the localPort of an entry of another file is a used port; one that is not an integer is not', async () => {
  const w = await makeWorld();
  write(w, null, { portforward: [{ localPort: 3000 }, { localPort: '3001' }, null, {}], kubernetes: [{ proxyPort: 3000 }] });
  write(w, 'ops', { portforward: [{ localPort: 3002 }, { localPort: 3000 }] });
  write(w, 'web', { portforward: { localPort: 3003 } });
  const { used } = usedPorts(withProject(w.env, 'shop'));
  assert.deepEqual([...used], [[3000, 'the default inventory'], [3002, 'project ops']]);
});

test('ksproxy check warns about each entry that no target uses and that has no localPort, and decides as before', async () => {
  const w = await makeWorld();
  const inventory = JSON.parse(fs.readFileSync(fileOf(w, null), 'utf8'));
  write(w, null, {
    ...inventory,
    portforward: [
      { name: 'idle', to: 'db1.example.com:5432', tunnel: { host: 'bastion1' } },
      { name: 'mine', to: 'db1.example.com:5432', tunnel: { host: 'bastion1' }, localPort: 3000 },
    ],
  });
  assert.deepEqual(await check(w, ['ssh', 'web1', 'uptime']), {
    code: 0,
    out: 'ALLOWED by rule: uptime\n',
    err: 'WARNING: portforward "idle": no target uses it and it has no localPort, so it does nothing\n',
  });
  write(w, null, inventory);
  assert.deepEqual(await check(w, ['ssh', 'web1', 'uptime']), { code: 0, out: 'ALLOWED by rule: uptime\n', err: '' });
});
