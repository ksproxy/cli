import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  InventoryError, credentialVariables, referencesOf, tunnelRoute, validateInventory,
} from '../src/inventory/inventory.js';
import { KINDS } from '../src/kinds/index.js';
import { notLookedUp, sharedMasters } from '../src/kinds/engines/tunnel.js';
import { closeForwardProxy, openForwardProxy } from '../src/kinds/kubernetes/forward.js';
import { clusterForwards } from '../src/kinds/kubernetes/routes.js';
import { refusedText } from '../src/kinds/ssh/login-texts.js';
import {
  lookedUpLogin, notNeeded, refusedByServer, savedPasswordLogin, wayOutOf,
} from '../src/kinds/ssh/password-login.js';
import { forwardCluster } from '../src/ports/portforward.js';
import {
  forwardAbout, reviewerAbout, shownAbout, tunnelAbout,
} from '../src/secrets/credentials.js';
import { secretSources } from '../src/secrets/secret-sources.js';
import {
  clustersOf, firstServerLabel, keptValues, loginMemory, openAskpass, openFirstServers, passwordWanted,
} from '../src/start/start.js';

// The saved password of the tunnels, piece by piece: the field in the inventory, the helper functions of a login, the
// shared connections and the proxies of the clusters with passwords, and what start keeps and asks for.

const NAME = 'B1_PASSWORD';
const VALUE = 'correct horse 42';
const fakeSsh = fileURLToPath(new URL('./fixtures/fake-ssh.js', import.meta.url));
const fakeKubectl = fileURLToPath(new URL('./fixtures/fake-kubectl.js', import.meta.url));
const dirs = [];
after(() => {
  for (const dir of dirs) fs.rmSync(dir, { recursive: true, force: true });
});
// Under /tmp, as makeWorld does, not os.tmpdir(): the TMPDIR of macOS (/private/var/folders/...) is about 50 bytes
// long, and a socket of an ssh master below it would be over its limit of 83 bytes (socketPath).
const tempDir = (prefix) => {
  const dir = fs.realpathSync(fs.mkdtempSync(path.join('/tmp', prefix)));
  dirs.push(dir);
  return dir;
};

const pg = (name, tunnel) => ({
  name, host: 'db1.internal', database: 'app', user: 'ro', passwordEnv: 'PG_PASSWORD', allow: ['select ...'], tunnel,
});
const refused = (raw) => {
  try {
    validateInventory(raw);
  } catch (err) {
    assert.ok(err instanceof InventoryError);
    return err.message;
  }
  return null;
};

test('inventory: a service tunnel takes passwordEnv, its route keeps the name, and the host key rule holds there too', () => {
  const inventory = validateInventory({ postgres: [pg('a', { host: 'bastion1', passwordEnv: NAME })] });
  assert.equal(tunnelRoute(inventory, 'postgres', 'a').passwordEnv, NAME);
  assert.ok(Object.isFrozen(tunnelRoute(inventory, 'postgres', 'a')));
  assert.equal('passwordEnv' in tunnelRoute(validateInventory({ postgres: [pg('a', { host: 'bastion1' })] }), 'postgres', 'a'), false);
  assert.equal(
    refused({ postgres: [pg('a', { host: 'bastion1', passwordEnv: NAME, options: ['StrictHostKeyChecking=accept-new'] })] }),
    'postgres "a": tunnel.passwordEnv: options may set StrictHostKeyChecking only to yes, true or ask: with accept-new ssh would give the password to any server that answers',
  );
  assert.match(refused({ postgres: [pg('a', { host: 'bastion1', passwordEnv: 'b1' })] }), /^postgres "a": tunnel\.passwordEnv: must be the name of an environment variable/);
});

test('inventory: targets behind one first server must give the same passwordEnv; one that differs, or leaves it out, is refused', () => {
  const said = 'postgres "b": tunnel: every target behind bastion1 must give the same identityFile, options and passwordEnv, or none (they share one connection)';
  assert.equal(refused({ postgres: [pg('a', { host: 'bastion1', passwordEnv: NAME }), pg('b', { host: 'bastion1', passwordEnv: 'B2_PASSWORD' })] }), said);
  assert.equal(refused({ postgres: [pg('a', { host: 'bastion1', passwordEnv: NAME }), pg('b', { host: 'bastion1' })] }), said);
  assert.equal(refused({ postgres: [pg('a', { host: 'bastion1', passwordEnv: NAME }), pg('b', { host: 'bastion1', passwordEnv: NAME })] }), null);
  // A port forward through the same first server shares the connection too.
  assert.equal(
    refused({ portforwards: { ssh: [{ name: 'orders', to: 'db1.example.com:5432', host: 'bastion1' }] }, postgres: [pg('a', { host: 'bastion1', passwordEnv: NAME })] }),
    'postgres "a": tunnel: every target behind bastion1 must give the same identityFile, options and passwordEnv, or none (they share one connection)',
  );
});

test('inventory: a port forward takes passwordEnv for a new server and in the tunnel of a new cluster; through a target, that of the target', () => {
  const inventory = validateInventory({
    ssh: [{
      name: 'web1', host: 'bastion1', passwordEnv: NAME, allow: ['uptime'],
    }],
    portforwards: {
      ssh: [
        { name: 'orders', to: 'db1.example.com:5432', host: 'bastion2', passwordEnv: 'B2_PASSWORD' },
        { name: 'cache', to: 'cache1.example.com:6379', target: 'web1' },
      ],
      kubernetes: [{
        name: 'reports', to: 'reports.billing.svc:80', kubeconfig: '/home/me/.kube/r.yaml', tunnel: { host: 'bastion3', localPort: 16443, remote: '127.0.0.1:6443', passwordEnv: 'B3_PASSWORD' },
      }],
    },
  });
  assert.equal(tunnelRoute(inventory, 'portforward', 'orders').passwordEnv, 'B2_PASSWORD');
  assert.equal(tunnelRoute(inventory, 'portforward', 'cache').passwordEnv, NAME);
  assert.equal(forwardCluster(inventory, 'reports').tunnel.passwordEnv, 'B3_PASSWORD');
  // Every name is a credential: none of them reaches a program that ksproxy starts.
  assert.deepEqual(credentialVariables(inventory), [NAME, 'B2_PASSWORD', NAME, 'B3_PASSWORD']);
  assert.equal(
    refused({
      ssh: [{
        name: 'web1', host: 'bastion1', passwordEnv: NAME, allow: ['uptime'],
      }],
      portforwards: { ssh: [{ name: 'orders', to: 'db1.example.com:5432', host: 'bastion1' }, { name: 'cache', to: 'cache1.example.com:6379', target: 'web1' }] },
    }),
    'portforwards.ssh "cache": target: the ssh target "web1" gives other identityFile, options or passwordEnv than another port forward or tunnel through its first server; they share one connection, so give them the same ones',
  );
});

test('credentialVariables: the names of the routes and of the tunnels of clusters; any object that validateInventory did not give throws', () => {
  const inventory = validateInventory({
    kubernetes: [{
      name: 'lab', kubeconfig: '/home/me/.kube/lab.yaml', proxyPort: 18001, allow: ['get pods'], tunnel: { host: 'bastion1', localPort: 16444, remote: '127.0.0.1:6443', passwordEnv: NAME },
    }],
    postgres: [pg('a', { host: 'bastion2', passwordEnv: 'B2_PASSWORD' })],
  });
  assert.deepEqual(credentialVariables(inventory), [NAME, 'PG_PASSWORD', 'B2_PASSWORD']);
  assert.throws(() => credentialVariables({ ...inventory }), /^Error: credentialVariables: not an inventory that validateInventory gave$/);
  assert.deepEqual(credentialVariables({ ...inventory }, []), [NAME, 'PG_PASSWORD']);
});

test('keptValues: the value of a variable for the passwordEnv of each route of a slot, or of each connection given', () => {
  const kind = KINDS.find((one) => one.key === 'local');
  const held = new Map([[NAME, VALUE], ['B2_PASSWORD', ''], ['OTHER', 'x']]);
  const slots = [{ kind, target: {}, route: { host: 'bastion1', passwordEnv: NAME } }, { kind, target: {} }];
  assert.deepEqual([...keptValues(slots, held)], [[NAME, VALUE]]);
  assert.deepEqual([...keptValues(slots, held, [{ passwordEnv: 'B2_PASSWORD' }, {}])], []);
});

test('passwordWanted, clustersOf and firstServerLabel', () => {
  const none = { ssh: [] };
  assert.equal(passwordWanted(none), false);
  assert.equal(passwordWanted({ ssh: [], kubernetes: [{ tunnel: null }] }), false);
  assert.equal(passwordWanted({ ssh: [], kubernetes: [{ tunnel: { passwordEnv: NAME } }] }), true);
  assert.equal(passwordWanted(none, new Map([['postgres:a', { passwordEnv: NAME }]])), true);
  assert.equal(passwordWanted(none, new Map(), [{ tunnel: null }, { tunnel: { passwordEnv: NAME } }]), true);
  assert.equal(passwordWanted(none, new Map([['postgres:a', {}]]), [null, { tunnel: null }]), false);
  const inventory = validateInventory({
    kubernetes: [{
      name: 'lab', kubeconfig: '/home/me/.kube/lab.yaml', proxyPort: 18002, allow: ['get pods'],
    }],
  });
  const routes = new Map([['postgres:a', { host: 'kubernetes:lab', kubernetes: 'lab' }], ['postgres:b', { host: 'kubernetes:lab', kubernetes: 'lab' }], ['postgres:c', { host: 'bastion1' }]]);
  assert.deepEqual(clustersOf(inventory, routes).map((cluster) => cluster.name), ['lab']);
  assert.equal(firstServerLabel('postgres:a'), 'the tunnel of a');
  assert.equal(firstServerLabel('portforward:orders'), 'portforward orders');
});

test('openFirstServers gives masters the label of the first route to each server', async () => {
  const seen = [];
  const masters = { open: async (...args) => seen.push(args) };
  const one = { host: 'bastion1', jumps: [] };
  await openFirstServers(new Map([['portforward:orders', one], ['postgres:a', one], ['postgres:b', { host: 'kubernetes:lab', jumps: [] }]]), masters, () => false);
  assert.deepEqual(seen, [['bastion1', one, 'portforward orders']]);
});

test('refusedByServer, notNeeded and wayOutOf', () => {
  assert.equal(refusedByServer(refusedText(NAME), NAME), true);
  assert.equal(refusedByServer(`ssh exited with code 255 after it got ${NAME}; if the server refused it, replace it`, NAME), true);
  assert.equal(refusedByServer('ssh exited with code 255', NAME), false);
  assert.equal(refusedByServer('the question of ssh was not answered', NAME), false);
  assert.equal(notNeeded(NAME), `${NAME} was not needed: ssh logged in without it`);
  assert.equal(wayOutOf(NAME, 'typed'), `to replace ${NAME}, run: ksproxy secrets set ${NAME}`);
});

// An askpass of the run whose login is counted, and whose memory is loginMemory.
function stubAskpass({ fail = null } = {}) {
  const logins = [];
  return {
    logins,
    other: async () => null,
    memory: loginMemory(),
    login(args) {
      if (fail !== null) throw new Error(fail);
      logins.push(args);
      return { name: args.password.name };
    },
  };
}
const way = {
  name: 'the tunnel of a', host: 'bastion1', options: ['User=ops'], passwordEnv: NAME,
};

test('savedPasswordLogin: a login that cannot be made, one that worked, one refused, one at a stop, one that never asked', async () => {
  assert.deepEqual(await savedPasswordLogin({ askpass: stubAskpass({ fail: 'the ssh helper is closed' }), way, value: VALUE }, () => assert.fail('no open')), {
    ok: false, error: 'the ssh helper is closed',
  });
  const askpass = stubAskpass();
  const refusedOne = `ssh exited with code 255 after it got ${NAME}; if the server refused it, replace it`;
  const stop = new AbortController();
  stop.abort();
  const atStop = await savedPasswordLogin({
    askpass, way, value: VALUE, signal: stop.signal,
  }, async () => ({ ok: false, error: refusedOne, password: { asked: true, given: true } }));
  assert.equal(atStop.gaveSecret, undefined);
  assert.equal(askpass.memory.problem(way), null);
  const gave = await savedPasswordLogin({ askpass, way, value: VALUE }, async () => ({ ok: false, error: refusedOne, password: { asked: true, given: true } }));
  assert.equal(gave.gaveSecret, NAME);
  assert.match(askpass.memory.problem(way), /^not tried: an earlier login of the tunnel of a failed/);
  const other = stubAskpass();
  const fine = await savedPasswordLogin({ askpass: other, way, value: VALUE }, async () => ({ ok: true, password: { asked: true, given: true } }));
  assert.equal(fine.unusedSecrets, undefined);
  // A value that logged in to that server is never marked wrong afterwards.
  other.memory.failed(way);
  assert.equal(other.memory.problem(way), null);
  const unused = await savedPasswordLogin({ askpass: other, way, value: VALUE }, async () => ({ ok: true, password: { asked: false, given: false } }));
  assert.deepEqual(unused.unusedSecrets, [NAME]);
  await savedPasswordLogin({
    askpass: other, way, value: VALUE, reconnect: true,
  }, async () => ({ ok: true, password: { asked: true, given: true } }));
  assert.deepEqual(other.logins.map((one) => one.other), [other.other, other.other, null]);
});

test('lookedUpLogin: the memory first, then the value, then a stop, then the login with where the value came from', async () => {
  const askpass = stubAskpass();
  askpass.memory.failed(way);
  let looked = 0;
  const lookup = async () => {
    looked += 1;
    return { value: VALUE, from: 'env' };
  };
  const open = async () => ({ ok: true, password: { asked: true, given: true } });
  assert.match((await lookedUpLogin({ askpass, way, lookup }, open)).error, /^not tried/);
  assert.equal(looked, 0);
  assert.deepEqual(await lookedUpLogin({
    askpass, way, lookup, reconnect: true,
  }, open), { ok: true, password: { asked: true, given: true }, from: 'env' });
  const fresh = stubAskpass();
  assert.deepEqual(await lookedUpLogin({ askpass: fresh, way, lookup: async () => ({ error: `${NAME} is not set` }) }, open), { ok: false, error: `${NAME} is not set` });
  // Without the value, withoutValue opens with the key alone at a reconnect and at a start that could not ask, never after an answer.
  const without = [];
  const withoutValue = async (missing) => {
    without.push(missing);
    return { ok: true, key: 'alone' };
  };
  const notSet = { error: `${NAME} is not set` };
  assert.deepEqual(await lookedUpLogin({ askpass: fresh, way, lookup: async () => notSet, withoutValue }, open), { ok: false, error: notSet.error });
  assert.deepEqual(await lookedUpLogin({ askpass: fresh, way, lookup: async () => ({ ...notSet, unasked: true }), withoutValue }, open), { ok: true, key: 'alone' });
  assert.deepEqual(await lookedUpLogin({
    askpass: fresh, way, lookup: async () => notSet, withoutValue, reconnect: true,
  }, open), { ok: true, key: 'alone' });
  assert.deepEqual(without, [notSet.error, notSet.error]);
  // A stop never opens the key alone: neither a fired signal nor stopped() calls withoutValue.
  const fired = new AbortController();
  fired.abort();
  const unaskedLookup = async () => ({ ...notSet, unasked: true });
  assert.deepEqual(await lookedUpLogin({
    askpass: fresh, way, lookup: unaskedLookup, withoutValue, signal: fired.signal,
  }, open), { ok: false, error: 'stopped' });
  assert.deepEqual(await lookedUpLogin({
    askpass: fresh, way, lookup: unaskedLookup, withoutValue, stopped: () => true,
  }, open), { ok: false, error: 'stopped' });
  assert.equal(without.length, 2);
  assert.deepEqual(await lookedUpLogin({
    askpass: fresh, way, lookup, stopped: () => true,
  }, open), { ok: false, error: 'stopped' });
  const stop = new AbortController();
  stop.abort();
  assert.deepEqual(await lookedUpLogin({
    askpass: fresh, way, lookup, signal: stop.signal,
  }, open), { ok: false, error: 'stopped' });
});

test('sharedMasters: a route with passwordEnv opens nothing without the passwords or the helper, nor at a reconnect without its lookup', async () => {
  const env = { ...process.env, KSPROXY_STATE_DIR: tempDir('ks-spr-'), KSPROXY_SSH: path.join(os.tmpdir(), 'no-such-ssh-at-all') };
  const route = { host: 'bastion1', jumps: [], passwordEnv: NAME };
  assert.deepEqual(await sharedMasters(env).open('bastion1', route), { ok: false, error: notLookedUp(NAME) });
  const passwords = {
    askpass: () => null, lookup: async () => assert.fail('no lookup'), remember: async () => {}, say: () => {}, stopped: () => false,
  };
  assert.deepEqual(await sharedMasters(env, passwords).open('bastion1', route), { ok: false, error: notLookedUp(NAME) });
  const said = [];
  const masters = sharedMasters(env, {
    ...passwords, askpass: () => stubAskpass(), lookup: async () => ({ error: `${NAME} is not set` }), say: (line) => said.push(line),
  });
  assert.deepEqual(await masters.open('bastion1', route, 'the tunnel of a'), { ok: false, error: `${NAME} is not set` });
  // A reconnect without again, then with a lookup that finds nothing: the failure is kept, nothing ran.
  assert.deepEqual(await masters.openAgain('bastion1', route, new AbortController().signal), { ok: false, error: notLookedUp(NAME) });
  assert.deepEqual(await masters.openAgain('bastion1', route, new AbortController().signal, {
    lookup: async () => ({ error: `${NAME} is not set` }), say: (line) => said.push(line), name: 'the tunnel of a',
  }), { ok: false, error: `${NAME} is not set` });
  assert.deepEqual(said, []);
  await masters.closeAll();
});

test('sharedMasters: through the fake ssh, a right value is remembered at the begin and not at a reconnect; a refused one says its way out', async () => {
  const dir = tempDir('ks-spr-ok-');
  const sessionDir = path.join(dir, 'session');
  const env = {
    ...process.env,
    KSPROXY_STATE_DIR: dir,
    KSPROXY_SSH: fakeSsh,
    KSPROXY_FAKE_SSH_ASK: 'password',
    KSPROXY_FAKE_SSH_ASK_PASSWORD: VALUE,
  };
  fs.mkdirSync(path.join(dir, 's'), { recursive: true, mode: 0o700 });
  fs.mkdirSync(sessionDir, { recursive: true });
  const run = await openAskpass({
    env, sessionDir, terminal: null, selection: { ssh: [] }, routes: new Map([['postgres:a', { passwordEnv: NAME }]]),
  });
  const remembered = [];
  const said = [];
  let value = VALUE;
  const passwords = {
    askpass: () => run.askpass,
    lookup: async () => ({ value, from: 'store' }),
    remember: async (names) => remembered.push(...names),
    say: (line) => said.push(line),
    stopped: () => false,
  };
  const masters = sharedMasters(env, passwords);
  const route = { host: 'bastion1', jumps: [], passwordEnv: NAME };
  try {
    assert.deepEqual(await masters.open('bastion1', route, 'the tunnel of a'), { ok: true, from: 'store' });
    assert.deepEqual(remembered, [NAME]);
    // The connection is gone: a reconnect looks the value up with its own lookup, and remembers nothing.
    fs.rmSync(fs.readdirSync(path.join(dir, 's')).filter((one) => one.startsWith('tnl-')).map((one) => path.join(dir, 's', one))[0]);
    value = 'wrong horse 17';
    const again = await masters.openAgain('bastion1', route, new AbortController().signal, {
      lookup: async () => ({ value, from: 'env' }), say: (line) => said.push(`again ${line}`), name: 'the tunnel of a',
    });
    assert.equal(again.gaveSecret, NAME);
    assert.deepEqual(said, [`again ${NAME} came from the variable ${NAME}: change it and start again`]);
    assert.deepEqual(remembered, [NAME]);
    // At the begin, a refused value says its way out through passwords.
    const other = sharedMasters(env, passwords);
    const refusedOpen = await other.open('bastion2', { ...route, host: 'bastion2' });
    assert.equal(refusedOpen.gaveSecret, NAME);
    assert.equal(said.at(-1), `to replace ${NAME}, run: ksproxy secrets set ${NAME}`);
    await other.closeAll();
  } finally {
    await masters.closeAll();
    await run.close();
  }
});

// A cluster for the port forwards only, with a tunnel that has the field.
const cluster = {
  name: 'reports',
  kubeconfig: '/home/me/.kube/r.yaml',
  tunnel: {
    host: 'bastion3', localPort: 16443, remote: '127.0.0.1:6443', passwordEnv: NAME,
  },
};
const place = { namespace: 'billing', service: 'reports', port: 80 };

function forwardsWith({ result = { ok: true, handle: { socket: 's' }, problem: null }, askpass = stubAskpass(), none = false } = {}) {
  const calls = [];
  const remembered = [];
  const said = [];
  const health = [];
  const passwords = none ? undefined : {
    askpass: () => askpass,
    lookup: async (name, label) => ({ value: VALUE, from: 'store', label }),
    remember: async (names) => remembered.push(...names),
    say: (line) => said.push(line),
  };
  const forwards = clusterForwards({
    env: {},
    sessionDir: '/nowhere',
    cluster: () => ({ target: cluster, open: true, own: true }),
    places: () => [place],
    passwords,
    io: {
      open: async (target, places, options) => {
        calls.push(options);
        return typeof result === 'function' ? result(options) : result;
      },
      close: async () => {},
      health: async () => health.shift() ?? 'gone',
      stream: () => null,
    },
  });
  return {
    forwards, calls, remembered, said, health,
  };
}

test('clusterForwards: the own tunnel of a cluster gets the login, a value that opened is remembered, a refused one says its way out', async () => {
  const opened = forwardsWith();
  assert.deepEqual(await opened.forwards.open('reports'), { ok: true });
  const [options] = opened.calls;
  assert.equal(options.password.name, 'the tunnel of reports');
  assert.deepEqual(await options.password.lookup(NAME), { value: VALUE, from: 'store', label: 'the tunnel of reports' });
  assert.deepEqual(opened.remembered, [NAME]);
  // A reconnect: its own lookup and say; nothing is remembered.
  const again = {
    lookup: async () => ({ value: VALUE, from: 'env' }), say: (line) => opened.said.push(`again ${line}`),
  };
  assert.deepEqual(await opened.forwards.openAgain('reports', new AbortController().signal, undefined, again), { ok: true });
  assert.deepEqual(await opened.calls[1].password.lookup(NAME), { value: VALUE, from: 'env' });
  assert.deepEqual(opened.remembered, [NAME]);
  // A reconnect without its lookup, or a run without the helper: the tunnel opens as before, without a login.
  await opened.forwards.openAgain('reports', new AbortController().signal);
  assert.equal('password' in opened.calls[2], false);
  const helperless = forwardsWith({ askpass: null });
  await helperless.forwards.open('reports');
  assert.equal('password' in helperless.calls[0], false);
  const without = forwardsWith({ none: true });
  await without.forwards.open('reports');
  assert.equal('password' in without.calls[0], false);
  // Refused, never needed, or a problem of the cluster: nothing is remembered.
  const refusedOne = forwardsWith({
    result: {
      ok: false, error: 'ssh tunnel: the server refused it', gaveSecret: NAME, from: 'command',
    },
  });
  assert.equal((await refusedOne.forwards.open('reports')).ok, false);
  assert.deepEqual(refusedOne.said, [`${NAME} came from its command in "secrets": change what the command gives and start again`]);
  const unused = forwardsWith({
    result: {
      ok: true, handle: { socket: 's' }, problem: null, unusedSecrets: [NAME],
    },
  });
  await unused.forwards.open('reports');
  const problem = forwardsWith({ result: { ok: true, handle: { socket: 's' }, problem: 'the login failed' } });
  await problem.forwards.open('reports');
  assert.deepEqual([...unused.remembered, ...problem.remembered], []);
});

test('openForwardProxy: an own tunnel with passwordEnv logs in through the helper and gives where the value came from', { timeout: 30000 }, async () => {
  const dir = tempDir('ks-spr-fwd-');
  const sessionDir = path.join(dir, 'session');
  fs.mkdirSync(sessionDir);
  const kubeconfig = path.join(dir, 'kube.yaml');
  fs.writeFileSync(kubeconfig, 'made-up kubeconfig\n', { mode: 0o600 });
  const free = await new Promise((resolve) => {
    const probe = net.createServer().listen(0, '127.0.0.1', () => {
      const { port } = probe.address();
      probe.close(() => resolve(port));
    });
  });
  const env = {
    ...process.env,
    KSPROXY_STATE_DIR: path.join(dir, 'st'),
    KSPROXY_SSH: fakeSsh,
    KSPROXY_KUBECTL: fakeKubectl,
    KSPROXY_FAKE_KUBECTL_API: JSON.stringify({ objects: { '/api/v1/namespaces/billing/services/reports': [200, { spec: { selector: { app: 'r' }, ports: [{ port: 80, targetPort: 80 }] } }] } }),
    KSPROXY_FAKE_SSH_ASK: 'password',
    KSPROXY_FAKE_SSH_ASK_PASSWORD: VALUE,
  };
  fs.mkdirSync(path.join(dir, 'st', 's'), { recursive: true, mode: 0o700 });
  const target = { name: 'reports', kubeconfig, tunnel: { ...cluster.tunnel, localPort: free } };
  const run = await openAskpass({
    env, sessionDir, terminal: null, selection: { ssh: [] }, clusters: [target],
  });
  try {
    const opened = await openForwardProxy(target, [place], {
      sessionDir, ownTunnel: true, password: { askpass: run.askpass, name: 'the tunnel of reports', lookup: async () => ({ value: VALUE, from: 'store' }) },
    }, env);
    try {
      assert.equal(opened.ok, true, opened.error);
      assert.equal(opened.from, 'store');
    } finally {
      await closeForwardProxy(opened.handle, {}, env);
    }
    const wrong = await openForwardProxy(target, [place], {
      sessionDir, ownTunnel: true, again: true, password: { askpass: run.askpass, name: 'the tunnel of reports', lookup: async () => ({ value: 'wrong horse 17', from: 'env' }) },
    }, env);
    assert.equal(wrong.ok, false);
    assert.equal(wrong.gaveSecret, NAME);
    assert.equal(wrong.from, 'env');
    assert.match(wrong.error, /^ssh tunnel: ssh exited with code 255 after it got B1_PASSWORD/);
  } finally {
    await run.close();
  }
  // An ssh that asks nothing: the value is not needed. The login takes the environment of its helper.
  const { KSPROXY_FAKE_SSH_ASK: steps, ...quiet } = env;
  assert.equal(steps, 'password');
  const silent = await openAskpass({
    env: quiet, sessionDir, terminal: null, selection: { ssh: [] }, clusters: [target],
  });
  const unused = await openForwardProxy(target, [place], {
    sessionDir, ownTunnel: true, password: { askpass: silent.askpass, name: 'the tunnel of reports', lookup: async () => ({ value: VALUE, from: 'store' }) },
  }, quiet);
  try {
    assert.equal(unused.ok, true, unused.error);
    assert.deepEqual(unused.unusedSecrets, [NAME]);
  } finally {
    await closeForwardProxy(unused.handle, {}, env);
    await silent.close();
  }
});

test('the kubernetes kind: a reconnect without the value of a tunnel with an identityFile tries the key alone and says why', async () => {
  const kube = KINDS.find((one) => one.key === 'kubernetes');
  const t = {
    name: 'lab', kubeconfig: path.join(os.tmpdir(), 'no-such-kubeconfig-here.yaml'), proxyPort: 18003, tunnel: { host: 'bastion1', localPort: 16445, remote: '127.0.0.1:6443', identityFile: '/keys/id_b1', passwordEnv: NAME },
  };
  assert.deepEqual(kube.secrets(t), { env: [NAME], files: [], optionalAtReconnect: [NAME] });
  assert.deepEqual(kube.secrets({ ...t, tunnel: { ...t.tunnel, identityFile: undefined } }), { env: [NAME], files: [] });
  assert.deepEqual(kube.passwordWay(t), { ...t.tunnel, name: 'lab' });
  assert.equal(kube.passwordWay({ ...t, tunnel: null }), null);
  const got = await kube.open(t, {
    sessionDir: os.tmpdir(), env: process.env, signal: new AbortController().signal, reconnect: true, askpass: stubAskpass(), secrets: {}, missingSecrets: { [NAME]: `${NAME} is not set` },
  });
  assert.deepEqual(got, { ok: false, error: `kubeconfig not found: "${t.kubeconfig}"; the key alone was tried: ${NAME} is not set` });
});

test('sharedMasters: at a reconnect a route with an identityFile whose value is not found opens with the key alone, batch, or says why it failed', async () => {
  const dir = tempDir('ks-spr-key-');
  const sessionDir = path.join(dir, 'session');
  const key = path.join(dir, 'id_b1');
  fs.writeFileSync(key, 'not a key\n');
  const argvLog = path.join(dir, 'argv.log');
  const failFile = path.join(dir, 'fail-host');
  const env = {
    ...process.env, KSPROXY_STATE_DIR: dir, KSPROXY_SSH: fakeSsh, KSPROXY_FAKE_SSH_LOG: argvLog, KSPROXY_FAKE_SSH_FAIL_HOST_FILE: failFile,
  };
  fs.mkdirSync(path.join(dir, 's'), { recursive: true, mode: 0o700 });
  fs.mkdirSync(sessionDir, { recursive: true });
  const run = await openAskpass({
    env, sessionDir, terminal: null, selection: { ssh: [] }, routes: new Map([['postgres:a', { passwordEnv: NAME }]]),
  });
  const passwords = {
    askpass: () => run.askpass, lookup: async () => ({ value: VALUE, from: 'store' }), remember: async () => {}, say: () => {}, stopped: () => false,
  };
  const masters = sharedMasters(env, passwords);
  const route = {
    host: 'bastion1', jumps: [], identityFile: key, passwordEnv: NAME,
  };
  const notSet = {
    lookup: async () => ({ error: `${NAME} is not set` }), say: () => {}, name: 'the tunnel of a',
  };
  const gone = () => {
    for (const one of fs.readdirSync(path.join(dir, 's')).filter((name) => name.startsWith('tnl-'))) fs.rmSync(path.join(dir, 's', one));
  };
  try {
    assert.equal((await masters.open('bastion1', route, 'the tunnel of a')).ok, true);
    gone();
    assert.deepEqual(await masters.openAgain('bastion1', route, new AbortController().signal, notSet), { ok: true });
    const last = fs.readFileSync(argvLog, 'utf8').trim().split('\n').map((line) => JSON.parse(line)).filter((argv) => argv.includes('-M')).at(-1);
    assert.ok(last.includes('BatchMode=yes'));
    assert.equal(last.includes('BatchMode=no'), false);
    gone();
    fs.writeFileSync(failFile, 'bastion1');
    assert.deepEqual(await masters.openAgain('bastion1', route, new AbortController().signal, notSet), {
      ok: false, error: `ssh exited with code 255; the key alone was tried: ${NAME} is not set`,
    });
  } finally {
    await masters.closeAll();
    await run.close();
  }
});

test('the kubernetes kind: at a start that could not ask, a tunnel with an identityFile whose value is not found opens with the key alone, batch', async () => {
  const kube = KINDS.find((one) => one.key === 'kubernetes');
  const t = {
    name: 'lab', kubeconfig: path.join(os.tmpdir(), 'no-such-kubeconfig-here.yaml'), proxyPort: 18003, tunnel: { host: 'bastion1', localPort: 16445, remote: '127.0.0.1:6443', identityFile: '/keys/id_b1', passwordEnv: NAME },
  };
  const got = await kube.open(t, {
    sessionDir: os.tmpdir(), env: process.env, signal: new AbortController().signal, askpass: stubAskpass(), secrets: {}, missingSecrets: { [NAME]: `${NAME} is not set` },
  });
  assert.deepEqual(got, { ok: false, error: `kubeconfig not found: "${t.kubeconfig}"; the key alone was tried: ${NAME} is not set` });
});

test('sharedMasters: at a start that could not ask, a route with an identityFile whose value is not found opens with the key alone, batch, or says why it failed; one that asked is skipped', async () => {
  const dir = tempDir('ks-spr-startkey-');
  const sessionDir = path.join(dir, 'session');
  const key = path.join(dir, 'id_b1');
  fs.writeFileSync(key, 'not a key\n');
  const argvLog = path.join(dir, 'argv.log');
  const failFile = path.join(dir, 'fail-host');
  const env = {
    ...process.env, KSPROXY_STATE_DIR: dir, KSPROXY_SSH: fakeSsh, KSPROXY_FAKE_SSH_LOG: argvLog, KSPROXY_FAKE_SSH_FAIL_HOST_FILE: failFile,
  };
  fs.mkdirSync(path.join(dir, 's'), { recursive: true, mode: 0o700 });
  fs.mkdirSync(sessionDir, { recursive: true });
  const run = await openAskpass({
    env, sessionDir, terminal: null, selection: { ssh: [] }, routes: new Map([['postgres:a', { passwordEnv: NAME }]]),
  });
  let answer = { error: `${NAME} is not set`, unasked: true };
  const passwords = {
    askpass: () => run.askpass, lookup: async () => answer, remember: async () => {}, say: () => {}, stopped: () => false,
  };
  const route = {
    host: 'bastion1', jumps: [], identityFile: key, passwordEnv: NAME,
  };
  const argvs = () => fs.readFileSync(argvLog, 'utf8').trim().split('\n').map((line) => JSON.parse(line)).filter((argv) => argv.includes('-M'));
  // The helper is closed whatever fails: its socket server would keep the test process alive.
  try {
    const masters = sharedMasters(env, passwords);
    try {
      assert.deepEqual(await masters.open('bastion1', route, 'the tunnel of a'), { ok: true });
      const [words] = argvs();
      assert.ok(words.includes('BatchMode=yes'));
      assert.equal(words.includes('BatchMode=no'), false);
    } finally {
      await masters.closeAll();
    }
    fs.writeFileSync(failFile, 'bastion1');
    const failing = sharedMasters(env, passwords);
    try {
      assert.deepEqual(await failing.open('bastion1', route, 'the tunnel of a'), {
        ok: false, error: `ssh exited with code 255; the key alone was tried: ${NAME} is not set`,
      });
    } finally {
      await failing.closeAll();
    }
    // A question that was asked and answered with nothing is no reason to try the key alone.
    answer = { error: `${NAME} is not set` };
    const skipped = sharedMasters(env, passwords);
    try {
      assert.deepEqual(await skipped.open('bastion1', route, 'the tunnel of a'), { ok: false, error: `${NAME} is not set` });
      assert.equal(argvs().length, 2);
    } finally {
      await skipped.closeAll();
    }
  } finally {
    await run.close();
  }
});

test('openForwardProxy: at a start that could not ask, an own tunnel with an identityFile whose value is not found tries the key alone in batch; one that asked fails', { timeout: 30000 }, async () => {
  const dir = tempDir('ks-spr-fwdstart-');
  const sessionDir = path.join(dir, 'session');
  fs.mkdirSync(sessionDir);
  const kubeconfig = path.join(dir, 'kube.yaml');
  fs.writeFileSync(kubeconfig, 'made-up kubeconfig\n', { mode: 0o600 });
  const key = path.join(dir, 'id_b3');
  fs.writeFileSync(key, 'not a key\n');
  const free = await new Promise((resolve) => {
    const probe = net.createServer().listen(0, '127.0.0.1', () => {
      const { port } = probe.address();
      probe.close(() => resolve(port));
    });
  });
  const argvLog = path.join(dir, 'argv.log');
  const env = {
    ...process.env,
    KSPROXY_STATE_DIR: path.join(dir, 'st'),
    KSPROXY_SSH: fakeSsh,
    KSPROXY_KUBECTL: fakeKubectl,
    KSPROXY_FAKE_SSH_LOG: argvLog,
    KSPROXY_FAKE_KUBECTL_API: JSON.stringify({ objects: { '/api/v1/namespaces/billing/services/reports': [200, { spec: { selector: { app: 'r' }, ports: [{ port: 80, targetPort: 80 }] } }] } }),
  };
  fs.mkdirSync(path.join(dir, 'st', 's'), { recursive: true, mode: 0o700 });
  const target = { name: 'reports', kubeconfig, tunnel: { ...cluster.tunnel, localPort: free, identityFile: key } };
  const run = await openAskpass({
    env, sessionDir, terminal: null, selection: { ssh: [] }, clusters: [target],
  });
  const password = (error) => ({ askpass: run.askpass, name: 'the tunnel of reports', lookup: async () => error });
  const unasked = { error: `${NAME} is not set`, unasked: true };
  try {
    const opened = await openForwardProxy(target, [place], { sessionDir, ownTunnel: true, password: password(unasked) }, env);
    try {
      assert.equal(opened.ok, true, opened.error);
    } finally {
      await closeForwardProxy(opened.handle, {}, env);
    }
    const [words] = fs.readFileSync(argvLog, 'utf8').trim().split('\n').map((line) => JSON.parse(line)).filter((argv) => argv.includes('-M'));
    assert.ok(words.includes('BatchMode=yes'));
    assert.deepEqual(await openForwardProxy(target, [place], { sessionDir, ownTunnel: true, password: password(unasked) }, { ...env, KSPROXY_FAKE_SSH_FAIL_HOST: 'bastion3' }), {
      ok: false, error: `ssh tunnel: ssh exited with code 255; the key alone was tried: ${NAME} is not set`,
    });
    assert.deepEqual(await openForwardProxy(target, [place], {
      sessionDir, ownTunnel: true, password: password({ error: `${NAME} is not set` }),
    }, env), { ok: false, error: `ssh tunnel: ${NAME} is not set` });
  } finally {
    await run.close();
  }
});

test('openForwardProxy: at a reconnect an own tunnel with an identityFile whose value is not found tries the key alone; without one it fails', { timeout: 30000 }, async () => {
  const dir = tempDir('ks-spr-fwdkey-');
  const sessionDir = path.join(dir, 'session');
  fs.mkdirSync(sessionDir);
  const kubeconfig = path.join(dir, 'kube.yaml');
  fs.writeFileSync(kubeconfig, 'made-up kubeconfig\n', { mode: 0o600 });
  const key = path.join(dir, 'id_b3');
  fs.writeFileSync(key, 'not a key\n');
  const free = await new Promise((resolve) => {
    const probe = net.createServer().listen(0, '127.0.0.1', () => {
      const { port } = probe.address();
      probe.close(() => resolve(port));
    });
  });
  const env = {
    ...process.env,
    KSPROXY_STATE_DIR: path.join(dir, 'st'),
    KSPROXY_SSH: fakeSsh,
    KSPROXY_KUBECTL: fakeKubectl,
    KSPROXY_FAKE_KUBECTL_API: JSON.stringify({ objects: { '/api/v1/namespaces/billing/services/reports': [200, { spec: { selector: { app: 'r' }, ports: [{ port: 80, targetPort: 80 }] } }] } }),
  };
  fs.mkdirSync(path.join(dir, 'st', 's'), { recursive: true, mode: 0o700 });
  const target = { name: 'reports', kubeconfig, tunnel: { ...cluster.tunnel, localPort: free, identityFile: key } };
  const run = await openAskpass({
    env, sessionDir, terminal: null, selection: { ssh: [] }, clusters: [target],
  });
  const password = { askpass: run.askpass, name: 'the tunnel of reports', lookup: async () => ({ error: `${NAME} is not set` }) };
  try {
    const opened = await openForwardProxy(target, [place], {
      sessionDir, ownTunnel: true, again: true, password,
    }, env);
    try {
      assert.equal(opened.ok, true, opened.error);
    } finally {
      await closeForwardProxy(opened.handle, {}, env);
    }
    assert.deepEqual(await openForwardProxy(target, [place], {
      sessionDir, ownTunnel: true, again: true, password,
    }, { ...env, KSPROXY_FAKE_SSH_FAIL_HOST: 'bastion3' }), {
      ok: false, error: `ssh tunnel: ssh exited with code 255; the key alone was tried: ${NAME} is not set`,
    });
    const { identityFile, ...keyless } = target.tunnel;
    assert.equal(identityFile, key);
    assert.deepEqual(await openForwardProxy({ ...target, tunnel: keyless }, [place], {
      sessionDir, ownTunnel: true, again: true, password,
    }, env), { ok: false, error: `ssh tunnel: ${NAME} is not set` });
  } finally {
    await run.close();
  }
});

// The name that a lookup is made under is a code value, and what a person reads is made from it.
test('a lookup name keeps its form, and is printed by the list', () => {
  assert.deepEqual(
    [forwardAbout('orders'), tunnelAbout('a'), reviewerAbout('main')],
    ['portforward orders', 'the tunnel of a', 'the reviewer main'],
  );
  assert.deepEqual(
    ['portforward orders', 'the tunnel of a', 'the reviewer main', 'web1'].map(shownAbout),
    ['port forward orders', 'the tunnel of a', 'the reviewer main', 'web1'],
  );
});

test('the question for a secret names a port forward as it is printed', async () => {
  const asked = [];
  const terminal = {
    canAsk: true,
    exclusive: (fn) => fn(),
    async ask(prompt) {
      asked.push(prompt);
      return { cancelled: true };
    },
  };
  const sources = secretSources({
    held: new Map(), commands: {}, refs: new Map(), commandEnv: {}, vault: { read: async () => ({ missing: true }) }, terminal, ask: true,
  });
  await sources.lookup('PW', forwardAbout('orders'));
  assert.deepEqual(asked, ['PW for port forward orders (hidden, Enter to skip): ']);
});

test('the names that a field is recorded under, for each place of a file', () => {
  const inventory = validateInventory({
    ssh: [{ name: 'web1', host: 'bastion3', credentials: { password: { from: 'secret', key: 'PW' } } }],
    // A kubernetes target records no name of a port forward's cluster: its name is longer than 'portforward '.
    kubernetes: [{
      name: 'billing-cluster', proxyPort: 18100, allow: ['get pods'], credentials: { kubeconfig: { from: 'secret', key: 'KC' } },
      tunnel: {
        host: 'bastion4', localPort: 18103, remote: '127.0.0.1:6443', credentials: { password: { from: 'secret', key: 'PW' } },
      },
    }],
    postgres: [{
      ...pg('a', { host: 'bastion1', credentials: { password: { from: 'secret', key: 'PW' } } }),
    }],
    portforwards: {
      ssh: [{
        name: 'orders', to: 'db1.example.com:5432', host: 'bastion2', localPort: 18101, credentials: { password: { from: 'secret', key: 'PW' } },
      }],
      kubernetes: [{
        name: 'cache', to: 'cache.billing.svc:6379', localPort: 18102, credentials: { kubeconfig: { from: 'secret', key: 'PW' } },
      }],
    },
  });
  const names = (ref) => [...referencesOf(inventory).get(ref).fields.keys()].sort();
  assert.deepEqual(names('secret PW'), [
    'portforward cache', 'portforward orders', 'the tunnel of a', 'the tunnel of billing-cluster', 'the tunnel of cache', 'web1',
  ]);
  assert.deepEqual(names('secret KC'), ['billing-cluster']);
});
