import test from 'node:test';
import assert from 'node:assert/strict';
import { InventoryError, tunnelRoute, validateInventory } from '../src/inventory/inventory.js';
import { KUBE_CONNECTION_KEYS, KUBE_KEYS } from '../src/kinds/kubernetes/index.js';
import { SSH_CONNECTION_KEYS, SSH_KEYS } from '../src/kinds/ssh/index.js';
import {
  AGENT_KEYS, CONNECTION_KEYS, OWN_KEYS, forwardCluster,
} from '../src/ports/portforward.js';

// The connection fields of a target of the kinds ssh and kubernetes and of a new server or cluster of a port forward
// come from one function of each kind (sshConnection, kubeConnection): the same value and the same message in both.

// The fields of every target, which validateInventory checks for every kind, and those that a port forward has too.
const EVERY_KIND = ['maxOutputKiB', 'fileRoots'];
const BOTH = ['name', 'description'];

test('every key of a target of each kind is a connection field that both take, a field of both, or a field of the agent', () => {
  for (const [kind, keys, connection] of [['ssh', SSH_KEYS, SSH_CONNECTION_KEYS], ['kubernetes', KUBE_KEYS, KUBE_CONNECTION_KEYS]]) {
    assert.deepEqual(CONNECTION_KEYS[kind], connection);
    for (const key of [...keys, ...EVERY_KIND]) {
      const sorted = [connection.includes(key), BOTH.includes(key), AGENT_KEYS.includes(key)].filter(Boolean).length;
      assert.equal(sorted, 1, `${kind}: ${key} is not sorted, or sorted twice: a new field of the kind must be put in one list`);
    }
    for (const key of connection) assert.ok(keys.includes(key), `${kind}: ${key}`);
  }
  // Every field of the agent is a field of a target of one of the two kinds, or of every kind.
  for (const key of AGENT_KEYS) assert.ok([...SSH_KEYS, ...KUBE_KEYS, ...EVERY_KIND].includes(key), key);
  assert.ok(BOTH.every((key) => OWN_KEYS.includes(key)));
  for (const key of OWN_KEYS) assert.ok(!AGENT_KEYS.includes(key) && !SSH_CONNECTION_KEYS.includes(key) && !KUBE_CONNECTION_KEYS.includes(key), key);
});

// The outcome of one inventory: { value } with what get gives, or { message } without the name of the entry that holds
// the field, which differs: ssh "t" and portforwards.ssh "t".
function outcome(raw, where, get) {
  let inventory;
  try {
    inventory = validateInventory(raw);
  } catch (err) {
    assert.ok(err instanceof InventoryError, err.message);
    assert.ok(err.message.startsWith(`${where}: `), err.message);
    return { message: err.message.slice(where.length) };
  }
  return { value: get(inventory) };
}

const SSH_VALUES = {
  host: ['web1.example.com', 'deploy@192.0.2.5', '-x', 'a b', 7, '', ['web1']],
  identityFile: ['/home/me/.ssh/k', '~/.ssh/k', 'rel/k', '', 7, '/home/me/../me/.ssh/k'],
  options: [['Port=2222'], ['Port=2222', 'User=ops'], [], ['ProxyCommand=x'], 'Port=22', [7], ['Port'], ['UserKnownHostsFile=/home/me/.ssh/hosts']],
  jumps: [['ssh ops@192.0.2.10'], ['ssh   -p 2222 ops@j1', 'ssh ops@j2'], [], 'ssh j', [''], ['ssh ~/x'], [7], ['ls'], Array(9).fill('ssh a@b')],
  passwordEnv: ['WEB1_PASSWORD', 'web1_password', 'KSPROXY_WEB1', 'PATH', 7, ''],
};

test('ssh: each connection field gives the same value and the same message in a target and in a new server', () => {
  for (const [field, values] of Object.entries(SSH_VALUES)) {
    for (const value of values) {
      const extra = field === 'host' ? { host: value } : { host: 'web1.example.com', [field]: value };
      const target = outcome({ ssh: [{ name: 't', allow: ['uptime'], ...extra }] }, 'ssh "t"', (i) => i.ssh[0][field]);
      const forward = outcome(
        { portforwards: { ssh: [{ name: 't', to: 'db1.example.com:5432', ...extra }] } },
        'portforwards.ssh "t"',
        (i) => tunnelRoute(i, 'portforward', 't')[field],
      );
      // A route with no jumps has an empty list, where a target leaves the field out.
      if (field === 'jumps' && target.value === undefined && forward.value !== undefined) forward.value = forward.value.length === 0 ? undefined : forward.value;
      const plain = (o) => (Array.isArray(o.value) ? { value: [...o.value] } : o);
      assert.deepEqual(plain(forward), plain(target), `${field}: ${JSON.stringify(value)}`);
    }
  }
});

test('ssh: passwordEnv with a StrictHostKeyChecking that would give the password to any server is refused the same in both', () => {
  for (const options of [['StrictHostKeyChecking=no'], ['stricthostkeychecking=accept-new'], ['StrictHostKeyChecking=ASK']]) {
    const extra = { host: 'web1.example.com', options, passwordEnv: 'WEB1_PASSWORD' };
    const target = outcome({ ssh: [{ name: 't', allow: ['uptime'], ...extra }] }, 'ssh "t"', (i) => i.ssh[0].passwordEnv);
    const forward = outcome(
      { portforwards: { ssh: [{ name: 't', to: 'db1.example.com:5432', ...extra }] } },
      'portforwards.ssh "t"',
      (i) => tunnelRoute(i, 'portforward', 't').passwordEnv,
    );
    assert.deepEqual(forward, target, JSON.stringify(options));
  }
});

const TUNNEL = { host: 'bastion2.example.com', localPort: 16443, remote: '127.0.0.1:6443' };
const KUBE_VALUES = {
  kubeconfig: ['/home/me/.kube/c.yaml', '~/.kube/c.yaml', 'c.yaml', '', 7],
  tunnel: [TUNNEL, { ...TUNNEL, identityFile: '~/.ssh/b2', options: ['Port=2222'] }, 'bastion', {}, { ...TUNNEL, localPort: 80 },
    { ...TUNNEL, remote: 'x' }, { ...TUNNEL, remote: '127.0.0.1:0' }, { ...TUNNEL, host: '-b' }, { ...TUNNEL, jumps: [] },
    { ...TUNNEL, identityFile: 'k' }, { ...TUNNEL, options: ['ProxyCommand=x'] }, null,
    { ...TUNNEL, passwordEnv: 'BASTION2_PASSWORD' }, { ...TUNNEL, passwordEnv: 'bastion2' }, { ...TUNNEL, passwordEnv: 'HOME' },
    { ...TUNNEL, passwordEnv: 'BASTION2_PASSWORD', options: ['StrictHostKeyChecking=no'] },
    { ...TUNNEL, passwordEnv: 'BASTION2_PASSWORD', options: ['StrictHostKeyChecking=yes'] }],
};

test('kubernetes: each connection field gives the same value and the same message in a target and in a new cluster', () => {
  for (const [field, values] of Object.entries(KUBE_VALUES)) {
    for (const value of values) {
      const extra = field === 'kubeconfig' ? { kubeconfig: value } : { kubeconfig: '/home/me/.kube/c.yaml', [field]: value };
      const target = outcome({ kubernetes: [{ name: 't', proxyPort: 18001, allow: ['get pods'], ...extra }] }, 'kubernetes "t"', (i) => i.kubernetes[0][field]);
      const forward = outcome(
        { portforwards: { kubernetes: [{ name: 't', to: 'a.b.svc:80', ...extra }] } },
        'portforwards.kubernetes "t"',
        (i) => forwardCluster(i, 't')[field],
      );
      const plain = (o) => (o.value !== null && typeof o.value === 'object' ? { value: { ...o.value } } : o);
      assert.deepEqual(plain(forward), plain(target), `${field}: ${JSON.stringify(value)}`);
    }
  }
});
