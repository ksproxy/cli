import nodeTest from 'node:test';
import assert from 'node:assert/strict';
import util from 'node:util';
import {
  InventoryError, routeKeyFiles, tunnelRoute, validateInventory as validate,
} from '../src/inventory.js';
import { KINDS } from '../src/kinds/index.js';
import {
  BAD_CLUSTER_TO, clusterTo, forwardOfTarget, forwardWarnings, forwardsOf,
} from '../src/portforward.js';
import { sharedMasters } from '../src/kinds/engines/tunnel.js';
import mysql from '../src/kinds/mysql/index.js';
import postgres from '../src/kinds/postgres/index.js';
import redis from '../src/kinds/redis/index.js';

// The portforward section of an inventory and the field of a target that names one of its entries (task 2: the
// entries through ssh work; an entry through a cluster is checked, but no target may use it yet).

const KUBE = {
  name: 'k8s-dev', kubeconfig: '/home/me/.kube/dev.yaml', proxyPort: 8011, allow: ['get pods -n web'],
};
const PG = {
  name: 'billing-db', database: 'billing', user: 'agent_ro', passwordEnv: 'BILLING_DB_PASSWORD', allow: ['select 1'],
};
const SSH_FWD = { name: 'billing-pg', to: 'db1.example.com:5432', tunnel: { host: 'bastion1', jumps: ['ssh ops@192.0.2.10'] } };
const KUBE_FWD = { name: 'billing-k8s', to: 'postgres.billing.svc:5432', tunnel: { kubernetes: 'k8s-dev' } };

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

test('an inventory without the section is the same as before: no key, no forward, no warning', () => {
  const inventory = validateInventory({ postgres: [{ ...PG, host: 'db1.example.com' }] });
  assert.equal('portforward' in inventory, false);
  assert.deepEqual(forwardsOf(inventory), []);
  assert.deepEqual(forwardWarnings(inventory), []);
  assert.equal(forwardOfTarget(inventory, 'postgres', 'billing-db'), null);
  assert.deepEqual(validateInventory({ portforward: [] }), validateInventory({}));
});

test('postgres through an entry over ssh: the same target as one with host, port and the tunnel, and the route of the entry', () => {
  const via = validateInventory({ portforward: [SSH_FWD], postgres: [{ ...PG, portforward: 'billing-pg' }] });
  const plain = validateInventory({ postgres: [{ ...PG, host: 'db1.example.com', port: 5432, tunnel: SSH_FWD.tunnel }] });
  assert.deepEqual(via.postgres, plain.postgres);
  assert.deepEqual({ ...tunnelRoute(via, 'postgres', 'billing-db') }, {
    host: 'bastion1', jumps: ['ssh ops@192.0.2.10'], forward: 'billing-pg', expect: 'db1.example.com:5432',
  });
  assert.ok(Object.isFrozen(tunnelRoute(via, 'postgres', 'billing-db')));
  assert.equal(forwardOfTarget(via, 'postgres', 'billing-db'), 'billing-pg');
  assert.equal(forwardOfTarget(plain, 'postgres', 'billing-db'), null);
  // The entry is kept beside the inventory, as the routes are, never in it.
  assert.deepEqual(Object.keys(via), Object.keys(plain));
  for (const text of [JSON.stringify(via), util.inspect(via, { depth: 9 }), JSON.stringify(structuredClone(via))]) {
    for (const part of ['billing-pg', 'bastion1', '192.0.2.10']) assert.ok(!text.includes(part), `${part} in ${text}`);
  }
  assert.deepEqual(forwardsOf(via).map((f) => ({ ...f })), [{
    name: 'billing-pg', description: '', localPort: null, through: 'ssh', usedBy: ['postgres:billing-db'],
  }]);
  assert.ok(Object.isFrozen(forwardsOf(via)[0]));
});

test('mysql and redis take host and port from "to" too, also an IPv6 address; two targets may use one entry', () => {
  const inventory = validateInventory({
    portforward: [{ name: 'f1', to: '[2001:db8::5]:6380', tunnel: { host: 'bastion1' } }, { name: 'f2', to: 'DB2.example.com:3307', tunnel: { host: 'bastion1' } }],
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
  const inventory = validateInventory({
    portforward: [{ name: 'ui', to: 'Grafana.Internal.example.com:443', tunnel: { host: 'bastion1' } }],
    http: [{ name: 'grafana', baseUrl: 'https://grafana.internal.example.com', allow: ['GET /api/*'] }],
  });
  assert.equal(tunnelRoute(inventory, 'http', 'grafana'), null);
  const via = validateInventory({
    portforward: [{ name: 'ui', to: 'Grafana.Internal.example.com:443', tunnel: { host: 'bastion1' } }],
    http: [{ name: 'grafana', baseUrl: 'https://grafana.internal.example.com', allow: ['GET /api/*'], portforward: 'ui' }],
  });
  assert.equal(tunnelRoute(via, 'http', 'grafana').forward, 'ui');
  assert.equal(refused({
    portforward: [{ name: 'ui', to: 'grafana.internal.example.com:3000', tunnel: { host: 'bastion1' } }],
    http: [{ name: 'grafana', baseUrl: 'https://grafana.internal.example.com', allow: ['GET /api/*'], portforward: 'ui' }],
  }), 'http "grafana": its address is not the one of portforward ui');
  for (const [key, entry] of [
    ['elasticsearch', { name: 'logs', url: 'https://es1.example.com:9200', allow: ['GET /_cat/indices'] }],
    ['rabbitmq', { name: 'mq', url: 'https://mq1.example.com:15671', allow: ['GET /api/queues'] }]]) {
    const address = new URL(entry.url).host;
    const ok = validateInventory({ portforward: [{ name: 'f', to: address, tunnel: { host: 'bastion1' } }], [key]: [{ ...entry, portforward: 'f' }] });
    assert.equal(tunnelRoute(ok, key, entry.name).expect, address);
    assert.equal(refused({ portforward: [{ name: 'f', to: 'other.example.com:1', tunnel: { host: 'bastion1' } }], [key]: [{ ...entry, portforward: 'f' }] }), `${key} "${entry.name}": its address is not the one of portforward f`);
  }
});

test('mongodb: its address is in a secret, so it is compared when the connection is made', () => {
  const inventory = validateInventory({
    portforward: [{ name: 'f', to: 'mongo1.example.com:27017', tunnel: { host: 'bastion1' } }],
    mongodb: [{ name: 'docs', uriEnv: 'DOCS_URI', database: 'docs', allow: ['db.items.find({})'], portforward: 'f' }],
  });
  const route = tunnelRoute(inventory, 'mongodb', 'docs');
  assert.equal(route.expect, 'mongo1.example.com:27017');
  const masters = sharedMasters({ ...process.env, KSPROXY_STATE_DIR: '/tmp/ks-pf-unit' });
  assert.throws(() => masters.connector(route, 'mongo2.example.com:27017'), { message: 'its address is not the one of portforward f' });
  assert.throws(() => masters.connector(route, 'MONGO1.example.com:27017')(), { message: 'the shared connection is not open' }, 'a matching address gets as far as the connection');
  // A route without an entry is not compared.
  assert.equal(typeof masters.connector({ host: 'bastion1', jumps: [] }, 'mongo2.example.com:27017'), 'function');
});

test('postgres, mysql and redis with uriEnv: the string names the server, so it is compared with "to" when the connection is made', () => {
  const masters = sharedMasters({ ...process.env, KSPROXY_STATE_DIR: '/tmp/ks-pf-unit' });
  const OPEN = { message: 'the shared connection is not open' };
  const OTHER = { message: 'its address is not the one of portforward f' };
  for (const [kind, to, same, others] of [
    [postgres, 'DB1.example.com:5432', ['db1.example.com', 'Db1.Example.Com:5432'], ['db2.example.com', 'db1.example.com:5433']],
    [redis, '[2001:db8::5]:5433', ['[2001:db8::5]:5433'], ['[2001:db8::5]', '[2001:db8::6]:5433']],
    [mysql, 'localhost:3306', ['localhost', 'LOCALHOST:3306'], ['127.0.0.1', 'localhost:3307']],
    [redis, 'cache1.example.com:6379', ['cache1.example.com'], ['cache2.example.com', 'cache1.example.com:6380']],
  ]) {
    const inventory = validateInventory({
      portforward: [{ name: 'f', to, tunnel: { host: 'bastion1' } }],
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
      portforward: [SSH_FWD],
      postgres: [{
        name: 'billing-db', portforward: 'billing-pg', uriEnv: 'BILLING_URI', [field]: value, allow: ['select 1'],
      }],
    }), `postgres "billing-db": give uriEnv or ${field}, not both`);
  }
});

test('the kinds that take no portforward say so, whatever else the entry holds', () => {
  const base = { portforward: [SSH_FWD] };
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
  const pg = (extra) => ({ portforward: [SSH_FWD], postgres: [{ ...PG, portforward: 'billing-pg', ...extra }] });
  assert.equal(refused(pg({ tunnel: { host: 'bastion1' } })), 'postgres "billing-db": portforward and tunnel cannot be used together');
  assert.equal(refused(pg({ portforward: 'nope' })), 'postgres "billing-db": portforward: there is no portforward "nope" in this file');
  assert.equal(refused(pg({ portforward: 7 })), 'postgres "billing-db": portforward: must be the name of an entry of the portforward section');
  assert.equal(refused(pg({ host: 'db9.example.com' })), 'postgres "billing-db": host and port come from portforward billing-pg; leave them out');
  assert.equal(refused(pg({ port: 5432 })), 'postgres "billing-db": host and port come from portforward billing-pg; leave them out');
  assert.equal(refused({ portforward: [SSH_FWD], http: [{ name: 'h', baseUrl: 'https://db1.example.com:5432', host: 'x', portforward: 'billing-pg' }] }), 'http "h": unknown key "host"');
  // The address of the entry that the kind refuses: the error names portforward, not a field the owner did not write.
  assert.equal(refused({
    portforward: [{ name: 'f', to: 'db1_x.example.com:5432', tunnel: { host: 'bastion1' } }],
    postgres: [{ ...PG, portforward: 'f' }],
  }), 'postgres "billing-db": portforward f: its "to" cannot be used by this kind: host: must be a host name or address of letters, digits, "." and "-", at most 253 characters, not starting with "-"');
  // The rules of a tunnel still hold: mysql with verify.
  assert.match(refused({
    portforward: [{ name: 'f', to: 'db1.example.com:3306', tunnel: { host: 'bastion1' } }],
    mysql: [{
      name: 'crm', portforward: 'f', database: 'crm', user: 'u', passwordEnv: 'CRM_PASSWORD', tls: 'verify', allow: ['select 1'],
    }],
  }), /^mysql "crm": tunnel: "tls": "verify" cannot be used through a tunnel/);
});

test('every refusal of the section and of an entry, with its exact text', () => {
  const one = (entry, extra = {}) => refused({ kubernetes: [KUBE], portforward: [entry], ...extra });
  assert.equal(refused({ portforward: {} }), 'inventory: portforward: must be an array');
  assert.equal(one(7), 'portforward #0: must be an object');
  assert.equal(one({ ...SSH_FWD, name: 'Bad' }), 'portforward #0: name: must match /^[a-z0-9][a-z0-9-]{0,30}$/');
  assert.equal(one({ ...SSH_FWD, port: 1 }), 'portforward "billing-pg": unknown key "port"');
  assert.equal(one({ ...SSH_FWD, description: 1 }), 'portforward "billing-pg": description: must be a string');
  assert.equal(refused({ portforward: [SSH_FWD, SSH_FWD] }), 'portforward "billing-pg": name: duplicate name');
  // An entry that has the name of a target, or the port of a cluster, is refused as the entry, at the field that is
  // wrong, wherever the target stands in the file.
  assert.equal(one({ ...SSH_FWD, name: 'k8s-dev' }), 'portforward "k8s-dev": name: duplicate name: "kubernetes" already has a target of this name');
  assert.equal(one({ ...SSH_FWD, name: 'web1' }, { ssh: [{ name: 'web1', host: 'web1.example.com', allow: ['uptime'] }] }), 'portforward "web1": name: duplicate name: "ssh" already has a target of this name');
  assert.equal(one({ ...SSH_FWD, to: undefined }), 'portforward "billing-pg": to: the service address must be host:port or [IPv6]:port');
  assert.equal(one({ ...SSH_FWD, to: 'db1.example.com' }), 'portforward "billing-pg": to: the service address must be host:port or [IPv6]:port');
  assert.equal(one({ ...SSH_FWD, to: '[2001:db8::5]:5432' }), 'portforward "billing-pg": to: an IPv6 service address cannot be used with jumps');
  assert.equal(one({ ...SSH_FWD, tunnel: undefined }), 'portforward "billing-pg": tunnel: needed: {"kubernetes": NAME}, or "host" with optional "jumps", "identityFile" and "options"');
  assert.equal(one({ ...SSH_FWD, tunnel: 'bastion1' }), 'portforward "billing-pg": tunnel: needed: {"kubernetes": NAME}, or "host" with optional "jumps", "identityFile" and "options"');
  assert.equal(one({ ...SSH_FWD, tunnel: { host: '-x' } }), 'portforward "billing-pg": tunnel.host: must match /^[A-Za-z0-9][A-Za-z0-9._@-]*$/ (no leading "-")');
  assert.equal(one({ ...KUBE_FWD, tunnel: { kubernetes: 'k8s-dev', host: 'bastion1' } }), 'portforward "billing-k8s": tunnel: "kubernetes" stands alone: the route to the cluster is in the tunnel of its kubernetes target');
  assert.equal(one({ ...KUBE_FWD, tunnel: { kubernetes: 'k8s-prod' } }), 'portforward "billing-k8s": tunnel.kubernetes: there is no kubernetes target "k8s-prod" in this file');
  assert.equal(one({ ...KUBE_FWD, tunnel: { kubernetes: 3 } }), 'portforward "billing-k8s": tunnel.kubernetes: must be the name of a kubernetes target of this file');
  assert.equal(one({ ...KUBE_FWD, to: 'db1.example.com:5432' }), `portforward "billing-k8s": to: ${BAD_CLUSTER_TO}`);
  for (const port of [0, 1023, 65536, '3000', 3000.5]) {
    assert.equal(one({ ...SSH_FWD, localPort: port }), 'portforward "billing-pg": localPort: must be an integer between 1024 and 65535');
  }
  assert.equal(one({ ...SSH_FWD, localPort: 8011 }), 'portforward "billing-pg": localPort: port 8011 is already used elsewhere in the inventory');
  const tunnelled = { ...KUBE, tunnel: { host: 'bastion1', localPort: 16443 } };
  assert.equal(refused({ kubernetes: [tunnelled], portforward: [{ ...SSH_FWD, localPort: 16443 }] }), 'portforward "billing-pg": localPort: port 16443 is already used elsewhere in the inventory');
  // A target that is no object, or a cluster without a port of its own, leaves its refusal to its kind.
  assert.equal(refused({ kubernetes: [7], portforward: [{ ...SSH_FWD, localPort: 3000 }] }), 'kubernetes #0: must be an object');
  assert.equal(refused({ kubernetes: [{ ...KUBE, proxyPort: undefined }], portforward: [{ ...SSH_FWD, localPort: 3000 }] }), 'kubernetes "k8s-dev": proxyPort: must be an integer between 1024 and 65535');
  assert.equal(refused({ portforward: [{ ...SSH_FWD, localPort: 3000 }, { ...SSH_FWD, name: 'f2', localPort: 3000 }] }), 'portforward "f2": localPort: port 3000 is already used elsewhere in the inventory');
});

test('a target through a cluster: host and port from "to", and a route with the place of the entry, which no other route shares', () => {
  const pod = { ...KUBE_FWD, name: 'pod-k8s', to: 'postgres-0.postgres.billing.svc.cluster.local:5432' };
  const inventory = validateInventory({
    kubernetes: [KUBE],
    portforward: [KUBE_FWD, pod],
    postgres: [{ ...PG, portforward: 'billing-k8s' }, { ...PG, name: 'billing-pod', portforward: 'pod-k8s' }],
  });
  assert.equal(inventory.postgres[0].host, 'postgres.billing.svc');
  assert.equal(inventory.postgres[0].port, 5432);
  const route = tunnelRoute(inventory, 'postgres', 'billing-db');
  assert.ok(Object.isFrozen(route));
  assert.deepEqual({ ...route, jumps: [...route.jumps] }, {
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
  assert.deepEqual(routeKeyFiles(inventory), []);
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
  const inventory = validateInventory({ kubernetes: [KUBE], portforward: [{ ...KUBE_FWD, description: 'billing database' }] });
  assert.deepEqual({ ...forwardsOf(inventory)[0] }, {
    name: 'billing-k8s', description: 'billing database', localPort: null, through: 'kubernetes', usedBy: [],
  });
  // The route of the entry itself, for a port of the owner: the place in the cluster, never an ssh host.
  const own = tunnelRoute(inventory, 'portforward', 'billing-k8s');
  assert.deepEqual({ ...own, jumps: [...own.jumps] }, {
    host: 'kubernetes:k8s-dev',
    jumps: [],
    forward: 'billing-k8s',
    expect: 'postgres.billing.svc:5432',
    kubernetes: 'k8s-dev',
    namespace: 'billing',
    service: 'postgres',
    port: 5432,
  });
  assert.deepEqual(routeKeyFiles(inventory), []);
});

test('entries and targets behind one first server share its connection: the same identityFile and options, or none', () => {
  const keyed = { host: 'bastion1', identityFile: '/home/me/.ssh/a' };
  assert.equal(refused({
    portforward: [{ ...SSH_FWD, tunnel: keyed }],
    postgres: [{ ...PG, host: 'db2.example.com', tunnel: { host: 'bastion1' } }],
  }), 'postgres "billing-db": tunnel: every target behind bastion1 must give the same identityFile and options, or none (they share one connection)');
  assert.equal(refused({
    portforward: [{ ...SSH_FWD, tunnel: keyed }, { ...SSH_FWD, name: 'f2', tunnel: { host: 'bastion1' } }],
  }), 'portforward "f2": tunnel: every target behind bastion1 must give the same identityFile and options, or none (they share one connection)');
  validateInventory({ portforward: [{ ...SSH_FWD, tunnel: keyed }], postgres: [{ ...PG, host: 'db2.example.com', tunnel: keyed }] });
});

test('the key files of every entry, also one that no target uses, are kept from local targets', () => {
  const inventory = validateInventory({
    portforward: [{
      name: 'f', to: 'db1.example.com:5432', tunnel: { host: 'bastion1', identityFile: '/home/me/.ssh/fwd_key', options: ['UserKnownHostsFile=/home/me/.ssh/fwd_hosts'] },
    }],
  });
  assert.deepEqual(routeKeyFiles(inventory), ['/home/me/.ssh/fwd_key', '/home/me/.ssh/fwd_hosts']);
  assert.deepEqual({ ...tunnelRoute(inventory, 'portforward', 'f') }, {
    host: 'bastion1',
    jumps: [],
    identityFile: '/home/me/.ssh/fwd_key',
    options: ['UserKnownHostsFile=/home/me/.ssh/fwd_hosts'],
    forward: 'f',
    expect: 'db1.example.com:5432',
  });
});

test('forwardWarnings: an entry without localPort that no target uses, in the order of the section', () => {
  const inventory = validateInventory({
    portforward: [{ ...SSH_FWD, name: 'idle1' }, { ...SSH_FWD, name: 'mine', localPort: 3000 }, { ...SSH_FWD, name: 'used' }, { ...SSH_FWD, name: 'idle2' }],
    postgres: [{ ...PG, portforward: 'used' }],
  });
  assert.deepEqual(forwardWarnings(inventory), [
    'portforward "idle1": no target uses it and it has no localPort, so it does nothing',
    'portforward "idle2": no target uses it and it has no localPort, so it does nothing',
  ]);
});

test('forwardsOf, forwardOfTarget and forwardWarnings refuse an object that validateInventory did not give', () => {
  const inventory = validateInventory({ portforward: [SSH_FWD] });
  for (const fn of [forwardsOf, forwardWarnings, (i) => forwardOfTarget(i, 'postgres', 'x')]) {
    assert.throws(() => fn({ ...inventory }), /not an inventory that validateInventory gave/);
  }
});
