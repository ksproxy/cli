import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { main } from '../src/cli/cli.js';
import { validateInventory } from '../src/inventory/inventory.js';
import { withProject } from '../src/inventory/paths.js';
import {
  everySecretFile, otherInventories, otherSecretFiles, usedPorts,
} from '../src/inventory/projects.js';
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

test('the files of the new servers and clusters of the port forwards of every other file are kept from local targets, used or not, also where the file is not valid', async () => {
  const w = await makeWorld();
  write(w, null, {
    portforwards: {
      ssh: [
        { host: 'bastion1', identityFile: '/k/fwd_key', options: ['UserKnownHostsFile=/k/./fwd_hosts'] },
        { target: 'web1' }, { identityFile: '~/k/home_key' }, { identityFile: 5 }, null, 'x',
      ],
      kubernetes: [{ kubeconfig: '/k/reports.yaml', tunnel: { host: 'bastion2', identityFile: '/k/tunnel_key' } }, { target: 'k8s-dev' }],
    },
  });
  // Under "targets", which is not valid: what is there is still kept. A list that is not one is no list of entries.
  write(w, 'ops', { targets: { portforwards: { kubernetes: [{ kubeconfig: '/k/ops.yaml' }] } }, portforwards: { ssh: { identityFile: '/k/not-a-list' } } });
  write(w, 'shop', { portforwards: { ssh: [{ identityFile: '/k/own-file-is-not-other' }] } });
  const inventories = otherInventories(withProject(w.env, 'shop'));
  const others = ['/k/fwd_key', '/k/fwd_hosts', path.join(os.homedir(), 'k', 'home_key'), '/k/reports.yaml', '/k/tunnel_key', '/k/ops.yaml'];
  assert.deepEqual(otherSecretFiles(inventories).sort(), [...others].sort());
  const own = validateInventory({ portforwards: { ssh: [{ name: 'f', to: 'db1.example.com:5432', host: 'bastion2', identityFile: '/k/own_key' }] } });
  const every = everySecretFile(own, inventories);
  assert.equal(every.problem, null);
  assert.deepEqual([...every.files].sort(), ['/k/own_key', ...others].sort());
});

test('the localPort and the tunnel port of the port forwards of another file are used ports (those of a live session: test/projects-ports.test.js)', async () => {
  const w = await makeWorld();
  write(w, null, {
    portforwards: {
      ssh: [{ localPort: 3000 }, { localPort: '3001' }, null, {}],
      kubernetes: [{ localPort: 3004, tunnel: { localPort: 3005 } }],
    },
    kubernetes: [{ proxyPort: 3000 }],
  });
  write(w, 'ops', { portforwards: { ssh: [{ localPort: 3002 }, { localPort: 3000 }] } });
  write(w, 'web', { portforwards: { ssh: { localPort: 3003 } }, targets: { portforwards: { ssh: [{ localPort: 3006 }] } } });
  const { used } = usedPorts(withProject(w.env, 'shop'));
  assert.deepEqual([...used].sort((a, b) => a[0] - b[0]), [
    [3000, 'the default inventory'], [3002, 'project ops'], [3004, 'the default inventory'], [3005, 'the default inventory'], [3006, 'project web'],
  ]);
});

test('ksproxy check warns about each port forward that no target uses and that has no localPort, and decides as before', async () => {
  const w = await makeWorld();
  const inventory = JSON.parse(fs.readFileSync(fileOf(w, null), 'utf8'));
  write(w, null, {
    ...inventory,
    portforwards: {
      ssh: [
        { name: 'idle', to: 'db1.example.com:5432', host: 'bastion1' },
        { name: 'mine', to: 'db1.example.com:5432', host: 'bastion1', localPort: 3000 },
        { name: 'quiet', to: 'db1.example.com:5432', target: 'web1' },
      ],
    },
  });
  assert.deepEqual(await check(w, ['ssh', 'web1', 'uptime']), {
    code: 0,
    out: 'ALLOWED by rule: uptime\n',
    err: 'WARNING: portforwards.ssh "idle": no target uses it and it has no localPort, so it does nothing\n'
      + 'WARNING: portforwards.ssh "quiet": no target uses it and it has no localPort, so it does nothing\n',
  });
  write(w, null, inventory);
  assert.deepEqual(await check(w, ['ssh', 'web1', 'uptime']), { code: 0, out: 'ALLOWED by rule: uptime\n', err: '' });
});
