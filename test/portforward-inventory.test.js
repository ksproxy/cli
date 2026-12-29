import nodeTest from 'node:test';
import assert from 'node:assert/strict';
import util from 'node:util';
import {
  InventoryError, routeKeyFiles, tunnelRoute, validateInventory as validate,
} from '../src/inventory/inventory.js';
import { KINDS } from '../src/kinds/index.js';
import {
  BAD_CLUSTER_TO, clusterTo, forwardCluster, forwardOfTarget, forwardWarnings, forwardsOf, newClusterFiles, newClusters,
} from '../src/ports/portforward.js';
import { sharedMasters } from '../src/kinds/engines/tunnel.js';
import mysql from '../src/kinds/mysql/index.js';
import postgres from '../src/kinds/postgres/index.js';
import redis from '../src/kinds/redis/index.js';

// The section "portforwards" of an inventory, with a list for ssh and one for kubernetes, and the field portforward of a
// target that names one of its entries.

const KUBE = {
  name: 'k8s-dev', kubeconfig: '/home/me/.kube/dev.yaml', proxyPort: 8011, allow: ['get pods -n web'],
};
const WEB = { name: 'web1', host: 'deploy@web1.example.com', allow: ['uptime'] };
const PG = {
  name: 'billing-db', database: 'billing', user: 'agent_ro', passwordEnv: 'BILLING_DB_PASSWORD', allow: ['select 1'],
};
// A new server with a jump, a new server without, a port forward through the ssh target web1, one through the cluster
// k8s-dev and one through a new cluster.
const SSH_FWD = {
  name: 'billing-pg', to: 'db1.example.com:5432', host: 'bastion1', jumps: ['ssh ops@192.0.2.10'],
};
const PLAIN_FWD = { name: 'f', to: 'db1.example.com:5432', host: 'bastion1' };
const VIA_WEB = { name: 'cache-route', target: 'web1', to: '192.0.2.30:6379' };
const KUBE_FWD = { name: 'billing-k8s', target: 'k8s-dev', to: 'postgres.billing.svc:5432' };
const NEW_KUBE = {
  name: 'reports', kubeconfig: '/home/me/.kube/reports.yaml', to: 'reports.reports.svc:8080', localPort: 18080,
  tunnel: { host: 'bastion2.example.com', localPort: 16443, remote: '127.0.0.1:6443' },
};
const section = ({ ssh, kubernetes }) => ({ portforwards: { ...(ssh ? { ssh } : {}), ...(kubernetes ? { kubernetes } : {}) } });

// The two forms of a file: the kinds at the top level, the older one, or under "targets". The section stands at the top
// level in both. Each test of this file runs in both forms: form makes the one of the running test out of a file that a
// test wrote in the older form.
const KIND_KEYS = KINDS.map((kind) => kind.key);
const FORMS = {
  'the kinds at the top level': (raw) => raw,
  'the kinds under "targets"': (raw) => {
    const own = Object.entries(raw);
    return {
      ...Object.fromEntries(own.filter(([key]) => !KIND_KEYS.includes(key))),
      targets: Object.fromEntries(own.filter(([key]) => KIND_KEYS.includes(key))),
    };
  },
};
let form = null;
const validateInventory = (raw) => validate(form(raw));
const test = (name, run) => {
  for (const [word, make] of Object.entries(FORMS)) {
    nodeTest(`${name} (${word})`, async (t) => {
      form = make;
      await run(t);
    });
  }
};

const refused = (raw) => {
  try {
    validateInventory(raw);
  } catch (err) {
    assert.ok(err instanceof InventoryError, err.message);
    return err.message;
  }
  return assert.fail('was accepted');
};
const plainRoute = (route) => ({ ...route, jumps: [...route.jumps] });

test('an inventory without the section is the same as before: no key, no forward, no warning', () => {
  const inventory = validateInventory({ postgres: [{ ...PG, host: 'db1.example.com' }] });
  assert.equal('portforwards' in inventory, false);
  assert.deepEqual(forwardsOf(inventory), []);
  assert.deepEqual(forwardWarnings(inventory), []);
  assert.deepEqual(newClusters(inventory), []);
  assert.equal(forwardOfTarget(inventory, 'postgres', 'billing-db'), null);
  assert.deepEqual(validateInventory({ portforwards: {} }), validateInventory({}));
  assert.deepEqual(validateInventory({ portforwards: { ssh: [], kubernetes: [] } }), validateInventory({}));
});

test('the four forms of an entry: an ssh target, a new server, a kubernetes target, a new cluster', () => {
  const inventory = validateInventory({
    ssh: [WEB],
    kubernetes: [KUBE],
    ...section({ ssh: [VIA_WEB, { ...PLAIN_FWD, name: 'orders', identityFile: '/home/me/.ssh/bastion1', localPort: 15433 }], kubernetes: [{ ...KUBE_FWD, localPort: 15432 }, NEW_KUBE] }),
  });
  assert.deepEqual(forwardsOf(inventory).map((f) => ({ ...f, usedBy: [...f.usedBy] })), [
    {
      name: 'cache-route', description: '', localPort: null, kind: 'ssh', target: 'web1', cluster: null, usedBy: [],
    },
    {
      name: 'orders', description: '', localPort: 15433, kind: 'ssh', target: null, cluster: null, usedBy: [],
    },
    {
      name: 'billing-k8s', description: '', localPort: 15432, kind: 'kubernetes', target: 'k8s-dev', cluster: 'k8s-dev', usedBy: [],
    },
    {
      name: 'reports', description: '', localPort: 18080, kind: 'kubernetes', target: null, cluster: 'reports', usedBy: [],
    },
  ]);
  assert.ok(Object.isFrozen(forwardsOf(inventory)[0]));
  // Through an ssh target, the route is the connection of that target.
  assert.deepEqual(plainRoute(tunnelRoute(inventory, 'portforward', 'cache-route')), {
    host: 'deploy@web1.example.com', jumps: [], forward: 'cache-route', expect: '192.0.2.30:6379',
  });
  assert.deepEqual(plainRoute(tunnelRoute(inventory, 'portforward', 'orders')), {
    host: 'bastion1', jumps: [], identityFile: '/home/me/.ssh/bastion1', forward: 'orders', expect: 'db1.example.com:5432',
  });
  assert.deepEqual(plainRoute(tunnelRoute(inventory, 'portforward', 'reports')), {
    host: 'kubernetes:reports',
    jumps: [],
    forward: 'reports',
    expect: 'reports.reports.svc:8080',
    kubernetes: 'reports',
    namespace: 'reports',
    service: 'reports',
    port: 8080,
  });
  // The new cluster, named after its first entry: only the opener of a cluster gets it.
  assert.deepEqual(newClusters(inventory), ['reports']);
  assert.deepEqual({ ...forwardCluster(inventory, 'reports'), tunnel: { ...forwardCluster(inventory, 'reports').tunnel } }, {
    name: 'reports', kubeconfig: '/home/me/.kube/reports.yaml', tunnel: { host: 'bastion2.example.com', localPort: 16443, remote: '127.0.0.1:6443' },
  });
  assert.ok(Object.isFrozen(forwardCluster(inventory, 'reports')));
  assert.ok(Object.isFrozen(forwardCluster(inventory, 'reports').tunnel));
  assert.equal(forwardCluster(inventory, 'k8s-dev'), inventory.kubernetes[0]);
  assert.equal(forwardCluster(inventory, 'nope'), null);
  // Its files are kept from local targets, as those of the new server are.
  assert.deepEqual(routeKeyFiles(inventory), ['/home/me/.ssh/bastion1', '/home/me/.kube/reports.yaml']);
  // Nothing of the section is in the inventory: no target, no route, no host.
  assert.deepEqual(inventory.ssh.map((t) => t.name), ['web1']);
  assert.deepEqual(inventory.kubernetes.map((t) => t.name), ['k8s-dev']);
  for (const text of [JSON.stringify(inventory), util.inspect(inventory, { depth: 9 }), JSON.stringify(structuredClone(inventory))]) {
    for (const part of ['bastion', 'reports', 'orders', '192.0.2', '15433', 'cache-route']) assert.ok(!text.includes(part), `${part} in ${text}`);
  }
});

test('the files of a new cluster: its kubeconfig, the key file and the known hosts files of its tunnel', () => {
  const inventory = validateInventory(section({
    kubernetes: [{
      ...NEW_KUBE, tunnel: { ...NEW_KUBE.tunnel, identityFile: '/home/me/.ssh/b2', options: ['UserKnownHostsFile=/home/me/.ssh/b2_hosts'] },
    }, { ...NEW_KUBE, name: 'plain', kubeconfig: '/home/me/.kube/plain.yaml', tunnel: undefined, localPort: undefined }],
  }));
  assert.deepEqual(newClusterFiles(inventory), ['/home/me/.kube/reports.yaml', '/home/me/.ssh/b2', '/home/me/.ssh/b2_hosts', '/home/me/.kube/plain.yaml']);
  assert.equal(forwardCluster(inventory, 'plain').tunnel, null);
  assert.deepEqual(newClusters(inventory), ['reports', 'plain']);
});

test('postgres through an entry over ssh: the same target as one with host, port and the tunnel, and the route of the entry', () => {
  const via = validateInventory({ ...section({ ssh: [SSH_FWD] }), postgres: [{ ...PG, portforward: 'billing-pg' }] });
  const plain = validateInventory({ postgres: [{ ...PG, host: 'db1.example.com', port: 5432, tunnel: { host: 'bastion1', jumps: SSH_FWD.jumps } }] });
  assert.deepEqual(via.postgres, plain.postgres);
  assert.deepEqual(plainRoute(tunnelRoute(via, 'postgres', 'billing-db')), {
    host: 'bastion1', jumps: ['ssh ops@192.0.2.10'], forward: 'billing-pg', expect: 'db1.example.com:5432',
  });
  assert.ok(Object.isFrozen(tunnelRoute(via, 'postgres', 'billing-db')));
  assert.equal(forwardOfTarget(via, 'postgres', 'billing-db'), 'billing-pg');
  assert.equal(forwardOfTarget(plain, 'postgres', 'billing-db'), null);
  assert.deepEqual(Object.keys(via), Object.keys(plain));
  for (const text of [JSON.stringify(via), util.inspect(via, { depth: 9 }), JSON.stringify(structuredClone(via))]) {
    for (const part of ['billing-pg', 'bastion1', '192.0.2.10']) assert.ok(!text.includes(part), `${part} in ${text}`);
  }
  assert.deepEqual(forwardsOf(via)[0].usedBy, ['postgres:billing-db']);
});

test('a target through an entry that goes through an ssh target: the connection of that target, with its jumps', () => {
  const jumped = { ...WEB, jumps: ['ssh ops@192.0.2.10'], identityFile: '/home/me/.ssh/web', options: ['Port=2222'] };
  const inventory = validateInventory({
    ssh: [jumped],
    ...section({ ssh: [{ ...VIA_WEB, to: 'cache1.example.com:6379' }] }),
    redis: [{ name: 'cache', portforward: 'cache-route', allow: ['get *'] }],
  });
  assert.deepEqual(plainRoute(tunnelRoute(inventory, 'redis', 'cache')), {
    host: 'deploy@web1.example.com',
    jumps: ['ssh ops@192.0.2.10'],
    identityFile: '/home/me/.ssh/web',
    options: ['Port=2222'],
    forward: 'cache-route',
    expect: 'cache1.example.com:6379',
  });
  // The rules of the target do not matter: one with allow "any" works as well.
  validateInventory({ ssh: [{ ...WEB, allow: 'any' }], ...section({ ssh: [VIA_WEB] }) });
  // An IPv6 address cannot be used with the jumps of the target, which are known once it is checked.
  assert.equal(refused({ ssh: [jumped], ...section({ ssh: [{ ...VIA_WEB, to: '[2001:db8::5]:6379' }] }) }), 'portforwards.ssh "cache-route": to: an IPv6 service address cannot be used with jumps');
  validateInventory({ ssh: [WEB], ...section({ ssh: [{ ...VIA_WEB, to: '[2001:db8::5]:6379' }] }) });
});

test('mysql and redis take host and port from "to" too, also an IPv6 address; two targets may use one entry', () => {
  const inventory = validateInventory({
    ...section({ ssh: [{ ...PLAIN_FWD, name: 'f1', to: '[2001:db8::5]:6380' }, { ...PLAIN_FWD, name: 'f2', to: 'DB2.example.com:3307' }] }),
    redis: [{ name: 'cache', portforward: 'f1', allow: ['get *'] }, { name: 'cache2', portforward: 'f1', allow: ['get *'] }],
    mysql: [{
      name: 'crm', portforward: 'f2', database: 'crm', user: 'agent_ro', passwordEnv: 'CRM_PASSWORD', allow: ['select 1'],
    }],
  });
  assert.equal(inventory.redis[0].host, '2001:db8::5');
  assert.equal(inventory.redis[0].port, 6380);
  assert.equal(inventory.mysql[0].host, 'DB2.example.com');
  assert.equal(inventory.mysql[0].port, 3307);
  assert.deepEqual(forwardsOf(inventory)[0].usedBy, ['redis:cache', 'redis:cache2']);
  assert.equal(tunnelRoute(inventory, 'redis', 'cache2').expect, '[2001:db8::5]:6380');
});

test('http, elasticsearch and rabbitmq keep their address, which must be the one of "to", in any letter case', () => {
  const ui = (to) => section({ ssh: [{ ...PLAIN_FWD, name: 'ui', to }] });
  const via = validateInventory({
    ...ui('Grafana.Internal.example.com:443'),
    http: [{ name: 'grafana', baseUrl: 'https://grafana.internal.example.com', allow: ['GET /api/*'], portforward: 'ui' }],
  });
  assert.equal(tunnelRoute(via, 'http', 'grafana').forward, 'ui');
  assert.equal(refused({
    ...ui('grafana.internal.example.com:3000'),
    http: [{ name: 'grafana', baseUrl: 'https://grafana.internal.example.com', allow: ['GET /api/*'], portforward: 'ui' }],
  }), 'http "grafana": its address is not the one of portforward "ui"');
  for (const [key, entry] of [
    ['elasticsearch', { name: 'logs', url: 'https://es1.example.com:9200', allow: ['GET /_cat/indices'] }],
    ['rabbitmq', { name: 'mq', url: 'https://mq1.example.com:15671', allow: ['GET /api/queues'] }]]) {
    const address = new URL(entry.url).host;
    const ok = validateInventory({ ...section({ ssh: [{ ...PLAIN_FWD, to: address }] }), [key]: [{ ...entry, portforward: 'f' }] });
    assert.equal(tunnelRoute(ok, key, entry.name).expect, address);
    assert.equal(refused({ ...section({ ssh: [{ ...PLAIN_FWD, to: 'other.example.com:1' }] }), [key]: [{ ...entry, portforward: 'f' }] }), `${key} "${entry.name}": its address is not the one of portforward "f"`);
  }
});

test('mongodb: its address is in a secret, so it is compared when the connection is made', () => {
  const inventory = validateInventory({
    ...section({ ssh: [{ ...PLAIN_FWD, to: 'mongo1.example.com:27017' }] }),
    mongodb: [{ name: 'docs', uriEnv: 'DOCS_URI', database: 'docs', allow: ['db.items.find({})'], portforward: 'f' }],
  });
  const route = tunnelRoute(inventory, 'mongodb', 'docs');
  assert.equal(route.expect, 'mongo1.example.com:27017');
  const masters = sharedMasters({ ...process.env, KSPROXY_STATE_DIR: '/tmp/ks-pf-unit' });
  assert.throws(() => masters.connector(route, 'mongo2.example.com:27017'), { message: 'its address is not the one of portforward "f"' });
  assert.throws(() => masters.connector(route, 'MONGO1.example.com:27017')(), { message: 'the shared connection is not open' }, 'a matching address gets as far as the connection');
  assert.equal(typeof masters.connector({ host: 'bastion1', jumps: [] }, 'mongo2.example.com:27017'), 'function');
});

test('postgres, mysql and redis with uriEnv: the string names the server, so it is compared with "to" when the connection is made', () => {
  const masters = sharedMasters({ ...process.env, KSPROXY_STATE_DIR: '/tmp/ks-pf-unit' });
  const OPEN = { message: 'the shared connection is not open' };
  const OTHER = { message: 'its address is not the one of portforward "f"' };
  for (const [kind, to, same, others] of [
    [postgres, 'DB1.example.com:5432', ['db1.example.com', 'Db1.Example.Com:5432'], ['db2.example.com', 'db1.example.com:5433']],
    [redis, '[2001:db8::5]:5433', ['[2001:db8::5]:5433'], ['[2001:db8::5]', '[2001:db8::6]:5433']],
    [mysql, 'localhost:3306', ['localhost', 'LOCALHOST:3306'], ['127.0.0.1', 'localhost:3307']],
    [redis, 'cache1.example.com:6379', ['cache1.example.com'], ['cache2.example.com', 'cache1.example.com:6380']],
  ]) {
    const inventory = validateInventory({
      ...section({ ssh: [{ ...PLAIN_FWD, to }] }),
      [kind.key]: [{
        name: 't', portforward: 'f', uriEnv: 'T_URI', allow: ['get *'],
      }],
    });
    const [target] = inventory[kind.key];
    assert.deepEqual([target.host, target.port, target.uriEnv], [null, null, 'T_URI']);
    const route = tunnelRoute(inventory, kind.key, 't');
    assert.equal(route.expect, to);
    const tried = (server) => masters.connector(route, kind.tunnelTo(target, {
      T_URI: `${kind.key}://u:pw-long-enough@${server}${kind === redis ? '' : '/app'}`,
    }));
    for (const server of same) assert.throws(() => tried(server)(), OPEN, `${to} ${server}: a matching address gets as far as the connection`);
    for (const server of others) assert.throws(() => tried(server), OTHER, `${to} ${server}`);
  }
});

test('host or port beside uriEnv and a portforward is refused with the text of uriEnv', () => {
  for (const [field, value] of [['host', 'db1.example.com'], ['port', 5432]]) {
    assert.equal(refused({
      ...section({ ssh: [SSH_FWD] }),
      postgres: [{
        name: 'billing-db', portforward: 'billing-pg', uriEnv: 'BILLING_URI', [field]: value, allow: ['select 1'],
      }],
    }), `postgres "billing-db": give uriEnv or ${field}, not both`);
  }
});

test('the kinds that take no portforward say so, whatever else the entry holds', () => {
  const base = section({ ssh: [SSH_FWD] });
  for (const [key, entry] of [
    ['sqlite', { name: 't', file: '/srv/app.db', allow: ['select 1'] }],
    ['kafka', { name: 't', brokers: ['k1.example.com:9092'], allow: ['topics'] }],
    ['command', { name: 't', run: ['/usr/bin/true'] }],
    ['mcp', { name: 't', command: ['/usr/bin/true'] }],
    ['ssh', { name: 't', host: 'web1' }],
    ['local', { name: 't', allow: ['ls'] }],
    ['kubernetes', { ...KUBE, name: 't' }]]) {
    assert.equal(refused({ ...base, [key]: [{ ...entry, portforward: 'billing-pg' }] }), `${key} "t": this kind cannot use a portforward`);
  }
});

test('every refusal of the field in a target, with its exact text', () => {
  const pg = (extra) => ({ ...section({ ssh: [SSH_FWD] }), postgres: [{ ...PG, portforward: 'billing-pg', ...extra }] });
  assert.equal(refused(pg({ tunnel: { host: 'bastion1' } })), 'postgres "billing-db": portforward and tunnel cannot be used together');
  assert.equal(refused(pg({ portforward: 'nope' })), 'postgres "billing-db": portforward: there is no entry "nope" in the portforwards section of this file');
  assert.equal(refused(pg({ portforward: 7 })), 'postgres "billing-db": portforward: must be the name of an entry of the portforwards section');
  assert.equal(refused(pg({ host: 'db9.example.com' })), 'postgres "billing-db": host and port come from portforward "billing-pg"; leave them out');
  assert.equal(refused(pg({ port: 5432 })), 'postgres "billing-db": host and port come from portforward "billing-pg"; leave them out');
  assert.equal(refused({ ...section({ ssh: [SSH_FWD] }), http: [{ name: 'h', baseUrl: 'https://db1.example.com:5432', host: 'x', portforward: 'billing-pg' }] }), 'http "h": unknown field "host"');
  assert.equal(refused({
    ...section({ ssh: [{ ...PLAIN_FWD, to: 'db1_x.example.com:5432' }] }),
    postgres: [{ ...PG, portforward: 'f' }],
  }), 'postgres "billing-db": portforward "f": its "to" cannot be used by this kind: host: must be a host name or address of letters, digits, "." and "-", at most 253 characters, not starting with "-"');
  assert.match(refused({
    ...section({ ssh: [{ ...PLAIN_FWD, to: 'db1.example.com:3306' }] }),
    mysql: [{
      name: 'crm', portforward: 'f', database: 'crm', user: 'u', passwordEnv: 'CRM_PASSWORD', tls: 'verify', allow: ['select 1'],
    }],
  }), /^mysql "crm": tunnel: "tls": "verify" cannot be used through a tunnel/);
});

test('the section: where it stands, its keys and its lists', () => {
  assert.equal(refused({ portforwards: [] }), 'inventory: portforwards: must be an object with the lists ssh and kubernetes');
  assert.equal(refused({ portforwards: 7 }), 'inventory: portforwards: must be an object with the lists ssh and kubernetes');
  assert.equal(refused({ portforwards: { http: [] } }), 'inventory: portforwards: unknown field "http"');
  assert.equal(refused({ portforwards: { ssh: {} } }), 'inventory: portforwards.ssh: must be an array');
  assert.equal(refused({ portforwards: { kubernetes: 'x' } }), 'inventory: portforwards.kubernetes: must be an array');
  // The top-level list of the version before is no key of the file.
  assert.equal(refused({ portforward: [] }), 'inventory: unknown field "portforward"');
});

nodeTest('"portforwards" inside "targets" is refused with a text of its own', () => {
  const message = 'inventory: "portforwards" is in "targets", but the port forwards are a section of their own, beside "targets"; move it to the top level';
  for (const raw of [{ targets: { portforwards: {} } }, { targets: { ssh: [WEB], portforwards: { ssh: [VIA_WEB] } } }]) {
    assert.throws(() => validate(raw), { message });
  }
  // Beside "targets", and beside the kinds at the top level.
  validate({ targets: { ssh: [WEB] }, portforwards: { ssh: [VIA_WEB] } });
  validate({ ssh: [WEB], portforwards: { ssh: [VIA_WEB] } });
  // A setting in "targets" keeps its text.
  assert.throws(() => validate({ targets: { secrets: {} } }), { message: 'inventory: "secrets" is in "targets", but it is a setting of the whole file; move it to the top level' });
  // The setting of the version before is no setting: under "targets" it is an unknown key there.
  assert.throws(() => validate({ targets: { portforward: [] } }), { message: 'inventory: targets: unknown field "portforward"' });
});

test('every refusal of an entry, with its exact text', () => {
  const ssh = (entry, extra = {}) => refused({ kubernetes: [KUBE], ssh: [WEB], ...section({ ssh: [entry] }), ...extra });
  const kube = (entry, extra = {}) => refused({ kubernetes: [KUBE], ssh: [WEB], ...section({ kubernetes: [entry] }), ...extra });
  assert.equal(ssh(7), 'portforwards.ssh #0: must be an object');
  assert.equal(kube(null), 'portforwards.kubernetes #0: must be an object');
  assert.equal(ssh({ ...SSH_FWD, name: 'Bad' }), 'portforwards.ssh #0: name: must match /^[a-z0-9][a-z0-9-]{0,30}$/');
  assert.equal(ssh({ ...SSH_FWD, port: 1 }), 'portforwards.ssh "billing-pg": unknown field "port"');
  assert.equal(ssh({ ...SSH_FWD, tunnel: { host: 'x' } }), 'portforwards.ssh "billing-pg": unknown field "tunnel"');
  assert.equal(kube({ ...NEW_KUBE, host: 'x' }), 'portforwards.kubernetes "reports": unknown field "host"');
  assert.equal(ssh({ ...SSH_FWD, description: 1 }), 'portforwards.ssh "billing-pg": description: must be a string');
  // to.
  assert.equal(ssh({ ...SSH_FWD, to: undefined }), 'portforwards.ssh "billing-pg": to: the service address must be host:port or [IPv6]:port');
  assert.equal(ssh({ ...VIA_WEB, to: 'db1.example.com' }), 'portforwards.ssh "cache-route": to: the service address must be host:port or [IPv6]:port');
  assert.equal(ssh({ ...SSH_FWD, to: '[2001:db8::5]:5432' }), 'portforwards.ssh "billing-pg": to: an IPv6 service address cannot be used with jumps');
  assert.equal(kube({ ...KUBE_FWD, to: 'db1.example.com:5432' }), `portforwards.kubernetes "billing-k8s": to: ${BAD_CLUSTER_TO}`);
  assert.equal(kube({ ...NEW_KUBE, to: undefined }), `portforwards.kubernetes "reports": to: ${BAD_CLUSTER_TO}`);
  // target.
  assert.equal(ssh({ ...VIA_WEB, target: 3 }), 'portforwards.ssh "cache-route": target: must be the name of an ssh target of this file');
  assert.equal(kube({ ...KUBE_FWD, target: [] }), 'portforwards.kubernetes "billing-k8s": target: must be the name of a kubernetes target of this file');
  assert.equal(ssh({ ...VIA_WEB, target: 'web9' }), 'portforwards.ssh "cache-route": target: there is no ssh target "web9" in this file');
  assert.equal(kube({ ...KUBE_FWD, target: 'k8s-prod' }), 'portforwards.kubernetes "billing-k8s": target: there is no kubernetes target "k8s-prod" in this file');
  assert.equal(ssh({ ...VIA_WEB, target: 'k8s-dev' }), 'portforwards.ssh "cache-route": target: "k8s-dev" is not an ssh target: its kind is kubernetes');
  assert.equal(kube({ ...KUBE_FWD, target: 'web1' }), 'portforwards.kubernetes "billing-k8s": target: "web1" is not a kubernetes target: its kind is ssh');
  assert.equal(kube({ ...KUBE_FWD, target: 'db' }, { postgres: [{ ...PG, name: 'db', host: 'db1' }] }), 'portforwards.kubernetes "billing-k8s": target: "db" is not a kubernetes target: its kind is postgres');
  // Another entry is no target.
  assert.equal(refused({ ssh: [WEB], ...section({ ssh: [SSH_FWD, { ...VIA_WEB, target: 'billing-pg' }] }) }), 'portforwards.ssh "cache-route": target: there is no ssh target "billing-pg" in this file');
  // localPort.
  for (const port of [0, 1023, 65536, '3000', 3000.5, null]) {
    assert.equal(ssh({ ...SSH_FWD, localPort: port }), 'portforwards.ssh "billing-pg": localPort: must be an integer between 1024 and 65535');
  }
});

test('one way of exactly two: an existing target or a new server or cluster, never both and never neither', () => {
  const SSH_WAYS = 'either "target", the name of an ssh target of this file, or a new server: "host", with optional "credentials", "options" and "jumps"';
  const KUBE_WAYS = 'either "target", the name of a kubernetes target of this file, or a new cluster: "credentials" with a "kubeconfig", and an optional "tunnel"';
  const ssh = (entry) => refused({ ssh: [WEB], ...section({ ssh: [entry] }) });
  const kube = (entry) => refused({ kubernetes: [KUBE], ...section({ kubernetes: [entry] }) });
  for (const field of ['host', 'identityFile', 'options', 'jumps']) {
    assert.equal(ssh({ ...VIA_WEB, [field]: SSH_FWD[field] ?? 'x' }), `portforwards.ssh "cache-route": give one way, not both: ${SSH_WAYS}`);
  }
  for (const field of ['kubeconfig', 'tunnel']) {
    assert.equal(kube({ ...KUBE_FWD, [field]: NEW_KUBE[field] }), `portforwards.kubernetes "billing-k8s": give one way, not both: ${KUBE_WAYS}`);
  }
  assert.equal(ssh({ name: 'f', to: 'db1.example.com:5432' }), `portforwards.ssh "f": needs ${SSH_WAYS}`);
  assert.equal(kube({ name: 'f', to: 'a.b.svc:1', localPort: 3000 }), `portforwards.kubernetes "f": needs ${KUBE_WAYS}`);
  // One field of a new server or cluster is a new one: its other fields are checked as those of a target.
  assert.equal(ssh({ name: 'f', to: 'db1.example.com:5432', jumps: ['ssh a@b'] }), 'portforwards.ssh "f": host: must match /^[A-Za-z0-9][A-Za-z0-9._@-]*$/ (no leading "-")');
  assert.equal(kube({ name: 'f', to: 'a.b.svc:1', tunnel: NEW_KUBE.tunnel }), 'portforwards.kubernetes "f": needs credentials.kubeconfig: { from, key }');
});

test('the fields of an agent are refused, not ignored, each with its own text', () => {
  const NO_RULES = 'a port forward has no rules, since the agent cannot use it';
  for (const [key, value] of [['allow', ['uptime']], ['block', ['rm']], ['review', 'r1'], ['init', ['true']], ['manifestRoots', ['/srv']],
    ['fileRoots', ['/srv']], ['maxOutputKiB', 64], ['allow', 'any']]) {
    assert.equal(refused({ ssh: [WEB], ...section({ ssh: [{ ...VIA_WEB, [key]: value }] }) }), `portforwards.ssh "cache-route": ${key}: ${NO_RULES}`);
    assert.equal(refused({ kubernetes: [KUBE], ...section({ kubernetes: [{ ...NEW_KUBE, [key]: value }] }) }), `portforwards.kubernetes "reports": ${key}: ${NO_RULES}`);
  }
  assert.equal(refused({ kubernetes: [KUBE], ...section({ kubernetes: [{ ...NEW_KUBE, proxyPort: 18001 }] }) }), 'portforwards.kubernetes "reports": proxyPort: a port forward needs none, since no agent uses it');
  assert.equal(refused(section({ ssh: [{ ...SSH_FWD, proxyPort: 18001 }] })), 'portforwards.ssh "billing-pg": proxyPort: a port forward needs none, since no agent uses it');
  // Before any other key: an unknown key beside one of them does not hide it.
  assert.equal(refused(section({ ssh: [{ ...SSH_FWD, zzz: 1, allow: [] }] })), `portforwards.ssh "billing-pg": allow: ${NO_RULES}`);
});

test('one set of names: the entries of both lists and the targets of every kind', () => {
  assert.equal(refused(section({ ssh: [SSH_FWD, SSH_FWD] })), 'portforwards.ssh "billing-pg": name: duplicate name');
  assert.equal(refused(section({ ssh: [SSH_FWD], kubernetes: [{ ...NEW_KUBE, name: 'billing-pg' }] })), 'portforwards.kubernetes "billing-pg": name: duplicate name: portforwards.ssh already has an entry of this name');
  // An entry that has the name of a target is refused as the entry, wherever the target stands in the file.
  assert.equal(refused({ kubernetes: [KUBE], ...section({ ssh: [{ ...SSH_FWD, name: 'k8s-dev' }] }) }), 'portforwards.ssh "k8s-dev": name: duplicate name: "kubernetes" already has a target of this name');
  assert.equal(refused({ ssh: [WEB], ...section({ kubernetes: [{ ...NEW_KUBE, name: 'web1' }] }) }), 'portforwards.kubernetes "web1": name: duplicate name: "ssh" already has a target of this name');
  assert.equal(refused({ postgres: [{ ...PG, host: 'db1' }], ...section({ ssh: [{ ...SSH_FWD, name: 'billing-db' }] }) }), 'portforwards.ssh "billing-db": name: duplicate name: "postgres" already has a target of this name');
});

test('the ports: localPort and the tunnel of a new cluster share one set with the ports of the targets', () => {
  const used = (where, port) => `${where}: port ${port} is already used elsewhere in the inventory`;
  const ssh = (entry, extra = {}) => refused({ kubernetes: [KUBE], ...section({ ssh: [entry] }), ...extra });
  assert.equal(ssh({ ...SSH_FWD, localPort: 8011 }), used('portforwards.ssh "billing-pg": localPort', 8011));
  const tunnelled = { ...KUBE, tunnel: { host: 'bastion1', localPort: 16443, remote: '127.0.0.1:6443' } };
  assert.equal(refused({ kubernetes: [tunnelled], ...section({ ssh: [{ ...SSH_FWD, localPort: 16443 }] }) }), used('portforwards.ssh "billing-pg": localPort', 16443));
  assert.equal(refused({ kubernetes: [tunnelled], ...section({ kubernetes: [NEW_KUBE] }) }), used('portforwards.kubernetes "reports": tunnel.localPort', 16443));
  assert.equal(refused({ kubernetes: [{ ...KUBE, proxyPort: 18080 }], ...section({ kubernetes: [NEW_KUBE] }) }), used('portforwards.kubernetes "reports": localPort', 18080));
  assert.equal(refused(section({ ssh: [{ ...SSH_FWD, localPort: 16443 }], kubernetes: [NEW_KUBE] })), used('portforwards.kubernetes "reports": tunnel.localPort', 16443));
  assert.equal(refused(section({ kubernetes: [{ ...NEW_KUBE, localPort: 16443 }] })), used('portforwards.kubernetes "reports": localPort', 16443));
  assert.equal(refused(section({ ssh: [{ ...SSH_FWD, localPort: 3000 }, { ...SSH_FWD, name: 'f2', localPort: 3000 }] })), used('portforwards.ssh "f2": localPort', 3000));
  // A target that is no object, or a cluster without a port of its own, leaves its refusal to its kind.
  assert.equal(refused({ kubernetes: [7], ...section({ ssh: [{ ...SSH_FWD, localPort: 3000 }] }) }), 'kubernetes #0: must be an object');
  assert.equal(refused({ kubernetes: [{ ...KUBE, proxyPort: undefined }], ...section({ ssh: [{ ...SSH_FWD, localPort: 3000 }] }) }), 'kubernetes "k8s-dev": proxyPort: must be an integer between 1024 and 65535');
  // A target after the section with a port of an entry is refused as the target.
  assert.equal(refused({ ...section({ kubernetes: [NEW_KUBE] }), kubernetes: [{ ...KUBE, name: 'k2', proxyPort: 18002, tunnel: { host: 'b', localPort: 16443, remote: '127.0.0.1:6443' } }] }), 'portforwards.kubernetes "reports": tunnel.localPort: port 16443 is already used elsewhere in the inventory');
});

test('two new entries with the same kubeconfig share one cluster, named after the first, with the same tunnel', () => {
  const second = {
    ...NEW_KUBE, name: 'reports-ui', to: 'ui.reports.svc:80', localPort: 18081, kubeconfig: '/home/me/.kube/../.kube/reports.yaml',
  };
  const inventory = validateInventory(section({ kubernetes: [NEW_KUBE, second] }));
  assert.deepEqual(newClusters(inventory), ['reports']);
  assert.equal(tunnelRoute(inventory, 'portforward', 'reports-ui').host, 'kubernetes:reports');
  assert.equal(tunnelRoute(inventory, 'portforward', 'reports-ui').kubernetes, 'reports');
  assert.deepEqual(forwardsOf(inventory).map((f) => f.cluster), ['reports', 'reports']);
  // The same tunnel.localPort in both is no duplicate; a third port of that number elsewhere still is.
  assert.equal(refused(section({ kubernetes: [NEW_KUBE, second], ssh: [{ ...SSH_FWD, localPort: 16443 }] })), 'portforwards.kubernetes "reports": tunnel.localPort: port 16443 is already used elsewhere in the inventory');
  assert.equal(refused(section({ kubernetes: [NEW_KUBE, { ...second, localPort: 16443 }] })), 'portforwards.kubernetes "reports-ui": localPort: port 16443 is already used elsewhere in the inventory');
  // Another tunnel, or none, for the same cluster is refused clearly.
  const differs = 'portforwards.kubernetes "reports-ui": tunnel: must be the one of portforwards.kubernetes "reports", which has the same kubeconfig: they share one cluster';
  assert.equal(refused(section({ kubernetes: [NEW_KUBE, { ...second, tunnel: { ...NEW_KUBE.tunnel, remote: '127.0.0.1:443' } }] })), differs);
  assert.equal(refused(section({ kubernetes: [NEW_KUBE, { ...second, tunnel: undefined }] })), differs);
  assert.equal(refused(section({ kubernetes: [{ ...NEW_KUBE, tunnel: undefined }, second] })), 'portforwards.kubernetes "reports-ui": tunnel: must be the one of portforwards.kubernetes "reports", which has the same kubeconfig: they share one cluster');
  assert.equal(refused(section({ kubernetes: [NEW_KUBE, { ...second, tunnel: { ...NEW_KUBE.tunnel, localPort: 16444 } }] })), differs);
  // Another kubeconfig is another cluster, with a port of its own.
  const other = validateInventory(section({ kubernetes: [NEW_KUBE, { ...second, kubeconfig: '/home/me/.kube/other.yaml', tunnel: undefined }] }));
  assert.deepEqual(newClusters(other), ['reports', 'reports-ui']);
});

test('a new cluster with the kubeconfig of a kubernetes target of the file is refused: write "target"', () => {
  const said = 'portforwards.kubernetes "reports": kubeconfig: it is the one of the kubernetes target "k8s-dev"; write "target": "k8s-dev"';
  assert.equal(refused({ kubernetes: [KUBE], ...section({ kubernetes: [{ ...NEW_KUBE, kubeconfig: '/home/me/.kube/./dev.yaml', tunnel: undefined }] }) }), said);
  // Also with the tunnel of the target copied: that text, before its port is said to be taken.
  assert.equal(refused({ kubernetes: [{ ...KUBE, tunnel: NEW_KUBE.tunnel }], ...section({ kubernetes: [{ ...NEW_KUBE, kubeconfig: KUBE.kubeconfig }] }) }), said);
  // A target without a name, or whose kubeconfig is no path, is said by its own check, after the section.
  assert.match(refused({ kubernetes: [{ ...KUBE, name: 5 }], ...section({ kubernetes: [{ ...NEW_KUBE, kubeconfig: KUBE.kubeconfig, tunnel: undefined }] }) }), /^kubernetes #0: name: must match /);
  assert.equal(refused({ kubernetes: [{ ...KUBE, kubeconfig: 'dev.yaml' }], ...section({ kubernetes: [{ ...NEW_KUBE, tunnel: undefined }] }) }), 'kubernetes "k8s-dev": kubeconfig: must be an absolute path or start with "~/"');
});

test('the same-server rule: new servers, targets that an entry uses, and tunnels share one connection per first server', () => {
  const said = (where) => `${where}: every port forward and every tunnel through one first server must give the same identityFile, options and passwordEnv, or none (they share one connection)`;
  const keyed = { ...PLAIN_FWD, identityFile: '/home/me/.ssh/a' };
  assert.equal(refused(section({ ssh: [keyed, { ...PLAIN_FWD, name: 'f2' }] })), said('portforwards.ssh "f2"'));
  assert.equal(refused(section({ ssh: [keyed, { ...PLAIN_FWD, name: 'f2', identityFile: '/home/me/.ssh/a', options: ['Port=2'] }] })), said('portforwards.ssh "f2"'));
  // An ssh target that an entry uses counts with its own connection.
  assert.equal(refused({ ssh: [{ ...WEB, host: 'bastion1', identityFile: '/home/me/.ssh/b' }], ...section({ ssh: [keyed, { ...VIA_WEB }] }) }), 'portforwards.ssh "cache-route": target: the ssh target "web1" gives other identityFile, options or passwordEnv than another port forward or tunnel through its first server; they share one connection, so give them the same ones');
  validateInventory({ ssh: [{ ...WEB, host: 'bastion1', identityFile: '/home/me/.ssh/a' }], ...section({ ssh: [keyed, VIA_WEB] }) });
  // Two ssh targets on one server with other identityFiles are valid; through both, the second entry names its target.
  const twins = { ssh: [{ ...WEB, host: 'bastion1' }, { ...WEB, name: 'web2', host: 'bastion1', identityFile: '/home/me/.ssh/b' }] };
  validateInventory(twins);
  assert.equal(refused({ ...twins, ...section({ ssh: [VIA_WEB, { ...VIA_WEB, name: 'cache-2', target: 'web2' }] }) }), 'portforwards.ssh "cache-2": target: the ssh target "web2" gives other identityFile, options or passwordEnv than another port forward or tunnel through its first server; they share one connection, so give them the same ones');
  // A tunnel of a target after them: its own text, which names its own host.
  assert.equal(refused({
    ...section({ ssh: [keyed] }),
    postgres: [{ ...PG, host: 'db2.example.com', tunnel: { host: 'bastion1' } }],
  }), 'postgres "billing-db": tunnel: every target behind bastion1 must give the same identityFile, options and passwordEnv, or none (they share one connection)');
  validateInventory({ ...section({ ssh: [keyed] }), postgres: [{ ...PG, host: 'db2.example.com', tunnel: { host: 'bastion1', identityFile: '/home/me/.ssh/a' } }] });
  // An ssh target that no entry uses is not part of the rule.
  validateInventory({ ssh: [{ ...WEB, host: 'bastion1', identityFile: '/home/me/.ssh/b' }], ...section({ ssh: [keyed] }) });
});

test('"to" through a cluster: a service or a pod by the name it has in the cluster, and every refusal', () => {
  assert.deepEqual(clusterTo('postgres.billing.svc:5432'), { namespace: 'billing', service: 'postgres', port: 5432 });
  assert.deepEqual(clusterTo('postgres.billing.svc.cluster.local:5432'), { namespace: 'billing', service: 'postgres', port: 5432 });
  assert.deepEqual(clusterTo('postgres-0.postgres.billing.svc:5432'), {
    namespace: 'billing', service: 'postgres', pod: 'postgres-0', port: 5432,
  });
  assert.deepEqual(clusterTo('a.b.svc.cluster.local:1'), { namespace: 'b', service: 'a', port: 1 });
  const long = 'a'.repeat(63);
  assert.deepEqual(clusterTo(`${long}.${long}.svc:65535`), { namespace: long, service: long, port: 65535 });
  for (const bad of [
    'Postgres.billing.svc:5432', `${'a'.repeat(64)}.billing.svc:5432`, 'postgres..billing.svc:5432', '-x.billing.svc:5432',
    'x-.billing.svc:5432', 'postgres.billing.svc.:5432', 'svc:5432', 'billing.svc:5432', 'postgres.billing.svc',
    'postgres.billing.svc:0', 'postgres.billing.svc:65536', 'postgres.billing.svc:05432', 'postgres.billing.svc:port',
    'a.b.c.d.svc:1', 'postgres.billing.cluster.local:5432', 'postgres.billing.svc.cluster:5432', 'po_stgres.billing.svc:5432',
    '../x.billing.svc:1', 'postgres.billing.svc:5432 ', 5432, null]) {
    assert.throws(() => clusterTo(bad), { message: BAD_CLUSTER_TO }, String(bad));
  }
  assert.equal(BAD_CLUSTER_TO, 'through a cluster it must be SERVICE.NAMESPACE.svc:PORT or POD.SERVICE.NAMESPACE.svc:PORT');
});

test('a target through a cluster: host and port from "to", and a route with the place of the entry', () => {
  const pod = { ...KUBE_FWD, name: 'pod-k8s', to: 'postgres-0.postgres.billing.svc.cluster.local:5432' };
  const inventory = validateInventory({
    kubernetes: [KUBE],
    ...section({ kubernetes: [KUBE_FWD, pod, { ...NEW_KUBE, localPort: undefined, to: 'postgres.billing.svc:5432' }] }),
    postgres: [{ ...PG, portforward: 'billing-k8s' }, { ...PG, name: 'billing-pod', portforward: 'pod-k8s' }, { ...PG, name: 'billing-new', portforward: 'reports' }],
  });
  assert.equal(inventory.postgres[0].host, 'postgres.billing.svc');
  assert.equal(inventory.postgres[0].port, 5432);
  assert.deepEqual(plainRoute(tunnelRoute(inventory, 'postgres', 'billing-db')), {
    host: 'kubernetes:k8s-dev',
    jumps: [],
    forward: 'billing-k8s',
    expect: 'postgres.billing.svc:5432',
    kubernetes: 'k8s-dev',
    namespace: 'billing',
    service: 'postgres',
    port: 5432,
  });
  assert.equal(tunnelRoute(inventory, 'postgres', 'billing-pod').pod, 'postgres-0');
  assert.equal(tunnelRoute(inventory, 'postgres', 'billing-new').host, 'kubernetes:reports');
  assert.deepEqual(forwardsOf(inventory).map((f) => [f.name, [...f.usedBy]]), [
    ['billing-k8s', ['postgres:billing-db']], ['pod-k8s', ['postgres:billing-pod']], ['reports', ['postgres:billing-new']],
  ]);
});

test('forwardWarnings: an entry without localPort that no target uses, in the order of the section', () => {
  const inventory = validateInventory({
    ssh: [WEB],
    ...section({
      ssh: [{ ...SSH_FWD, name: 'idle1' }, { ...SSH_FWD, name: 'mine', localPort: 3000 }, { ...SSH_FWD, name: 'used' }, { ...VIA_WEB, name: 'idle2' }],
      kubernetes: [{ ...NEW_KUBE, localPort: undefined }],
    }),
    postgres: [{ ...PG, portforward: 'used' }],
  });
  assert.deepEqual(forwardWarnings(inventory), [
    'portforwards.ssh "idle1": no target uses it and it has no localPort, so it does nothing',
    'portforwards.ssh "idle2": no target uses it and it has no localPort, so it does nothing',
    'portforwards.kubernetes "reports": no target uses it and it has no localPort, so it does nothing',
  ]);
});

test('the functions of the kept entries refuse an object that validateInventory did not give', () => {
  const inventory = validateInventory(section({ ssh: [SSH_FWD] }));
  for (const fn of [forwardsOf, forwardWarnings, (i) => forwardOfTarget(i, 'postgres', 'x'), (i) => forwardCluster(i, 'x'), newClusters, newClusterFiles]) {
    assert.throws(() => fn({ ...inventory }), /not an inventory that validateInventory gave/);
  }
});
