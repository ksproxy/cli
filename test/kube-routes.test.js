import test from 'node:test';
import assert from 'node:assert/strict';
import path from 'node:path';
import {
  ASK_REUSE_MS, clusterDown, clusterForwards, forwardsAgain, movedWarning, notOpen, openMayAsk, ownClusterDown, placesThrough,
  routeMasters,
} from '../src/kinds/kubernetes/routes.js';
import { clusterHost } from '../src/portforward.js';
import { FORWARD_START_MS } from '../src/kinds/kubernetes/forward.js';

// The proxies of the forwards of the clusters of one start, with a stand-in for the proxy, its health and its streams,
// and the calls of sharedMasters that send a route through a cluster to them.

const ROUTE = Object.freeze({
  host: clusterHost('k8s-dev'),
  jumps: [],
  kubernetes: 'k8s-dev',
  namespace: 'billing',
  service: 'cache',
  port: 6379,
  forward: 'cache-k8s',
  expect: 'cache.billing.svc:6379',
});
const TARGET = { name: 'k8s-dev', kubeconfig: '/k.yaml' };

// A stand-in io: open gives what next gives (a handle by default), health what healthy says, stream a record. The
// clock moves ASK_REUSE_MS at each reading unless clock is given, so that each check asks again.
function world({
  own = false, open = true, clock, places = [ROUTE], tunnel, ownTunnel,
} = {}) {
  let moving = 0;
  const log = [];
  const state = {
    own, open, problem: undefined, healthy: null, next: null, wait: null, healthWait: null, seen: [], again: [],
  };
  let made = 0;
  const io = {
    async open(target, places, options) {
      log.push(['open', target.name, places.length, options]);
      if (state.wait !== null) await state.wait;
      if (state.next !== null) return state.next;
      made += 1;
      return { ok: true, handle: { socket: `/s/kfw-${made}` }, problem: null };
    },
    async close(handle) {
      log.push(['close', handle.socket]);
    },
    async health(handle, place, options) {
      log.push(['health', handle.socket, place.service]);
      state.seen.push(options);
      if (state.healthWait !== null) await state.healthWait;
      if (state.byNamespace?.[place.namespace] !== undefined) return state.byNamespace[place.namespace];
      if (state.answers !== undefined && state.answers.length > 0) return state.answers.shift();
      return state.healthy;
    },
    stream(socket, place) {
      return { socket, place };
    },
  };
  const clusters = clusterForwards({
    env: { KSPROXY_STATE_DIR: '/st' },
    sessionDir: '/st/session',
    cluster: (name, again) => {
      state.again.push(again === true);
      // againProblem: a problem that only a cluster asked with again has, as the ports read again at a reconnect give it.
      const problem = again === true && state.againProblem !== undefined ? state.againProblem : state.problem;
      return {
        target: { ...TARGET, name, ...(tunnel === undefined ? {} : { tunnel }) },
        open: state.open,
        ...(state.own ? { own: true } : {}),
        ...(problem === undefined ? {} : { problem }),
      };
    },
    places: () => places,
    ...(ownTunnel === undefined ? {} : { ownTunnel }),
    io,
    now: clock ?? (() => {
      moving += ASK_REUSE_MS;
      return moving;
    }),
  });
  return { clusters, state, log };
}

// Waits until check() is true, within 3 s: never a fixed pause that a slow machine could outrun.
async function until(check) {
  const deadline = Date.now() + 3000;
  while (!check()) {
    if (Date.now() > deadline) throw new Error('not within 3000 ms');
    await new Promise((resolve) => { setTimeout(resolve, 5); });
  }
}

test('a cluster that is open for the port forwards only: its proxy opens its tunnel itself and checks the version; a problem of it is said each time', async () => {
  const w = world({ own: true });
  w.state.problem = 'port 16443 is also used by project ops; give each project its own port';
  assert.deepEqual(await w.clusters.open('k8s-dev'), { ok: false, error: `the forwards of k8s-dev: ${w.state.problem}` });
  assert.deepEqual(await w.clusters.openAgain('k8s-dev'), { ok: false, error: `the forwards of k8s-dev: ${w.state.problem}` });
  assert.deepEqual(w.log, [], 'nothing was opened');
  w.state.problem = undefined;
  w.state.next = {
    ok: true, handle: { socket: '/s/own' }, problem: null, version: 'v1.31.2',
  };
  assert.deepEqual(await w.clusters.open('k8s-dev'), { ok: true, version: 'v1.31.2' });
  const [what, name, count, { signal, ...options }] = w.log[0];
  assert.deepEqual([what, name, count, options], ['open', 'k8s-dev', 1, {
    sessionDir: '/st/session', ownTunnel: true, version: true, startMs: FORWARD_START_MS, again: false,
  }]);
  assert.equal(signal.aborted, false);
  // A reconnect that opens it again: again, so that the ssh of its tunnel cannot ask a question.
  w.state.healthy = 'the cluster does not answer';
  w.state.next = null;
  assert.deepEqual(await w.clusters.openAgain('k8s-dev', new AbortController().signal), { ok: true });
  assert.equal(w.log.filter((entry) => entry[0] === 'open').at(-1)[3].again, true);
  // Its DOWN text names the line, whose reconnect opens the cluster again; that of a kubernetes target of the start names it.
  assert.equal(w.clusters.goneText('k8s-dev', 'cache-ui'), ownClusterDown('cache-ui'));
  assert.equal(ownClusterDown('cache-ui'), 'its cluster does not answer: if it stays down, run ksproxy reconnect cache-ui or ksproxy start again');
  assert.equal(world().clusters.goneText('k8s-dev', 'cache-ui'), clusterDown('k8s-dev'));
});

test('open: a cluster that is not open is said each time; then one proxy, its result kept', async () => {
  const w = world();
  w.state.open = false;
  assert.deepEqual(await w.clusters.open('k8s-dev'), { ok: false, error: notOpen('k8s-dev') });
  w.state.open = true;
  const [a, b] = await Promise.all([w.clusters.open('k8s-dev'), w.clusters.open('k8s-dev')]);
  assert.deepEqual(a, { ok: true });
  assert.equal(a, b);
  assert.equal(w.log.length, 1);
  const [what, name, count, { signal, ...options }] = w.log[0];
  assert.deepEqual([what, name, count, options], ['open', 'k8s-dev', 1, {
    sessionDir: '/st/session', ownTunnel: false, version: false, startMs: FORWARD_START_MS, again: false,
  }]);
  assert.equal(signal.aborted, false);
  assert.equal(w.clusters.socketFor('k8s-dev'), path.join('/st', 's', 'kfw-k8s-dev'));
});

test('a reconnect of a cluster for the port forwards only asks its problem again, with again, only when its proxy opens again', async () => {
  const w = world({ own: true });
  assert.deepEqual(await w.clusters.open('k8s-dev'), { ok: true });
  const opens = () => w.log.filter((entry) => entry[0] === 'open').length;
  // A proxy that answers well is kept, also when the port of its tunnel is named by another project since.
  const problem = 'port 16443 is also used by project ops; give each project its own port';
  w.state.againProblem = problem;
  w.state.again.length = 0;
  assert.deepEqual(await w.clusters.openAgain('k8s-dev', new AbortController().signal), { ok: true });
  assert.deepEqual(w.state.again, [false]);
  assert.equal(opens(), 1);
  // One that does not answer is closed, and its problem asked again before it opens: the problem is the result, kept for
  // open too, and nothing opens.
  w.state.healthy = 'the cluster does not answer';
  const refused = { ok: false, error: `the forwards of k8s-dev: ${problem}` };
  assert.deepEqual(await w.clusters.openAgain('k8s-dev', new AbortController().signal), refused);
  assert.deepEqual(w.state.again, [false, false, true]);
  assert.equal(opens(), 1);
  assert.deepEqual(w.log.at(-1), ['close', '/s/kfw-1']);
  assert.deepEqual(await w.clusters.open('k8s-dev'), refused);
  // Once the port is free again, the next reconnect opens it.
  w.state.againProblem = undefined;
  assert.deepEqual(await w.clusters.openAgain('k8s-dev', new AbortController().signal), { ok: true });
  assert.equal(opens(), 2);
});

test('open: a failure, and a first answer with a problem, are kept until openAgain; the problem closes the proxy', async () => {
  const w = world();
  w.state.next = { ok: false, error: 'the kubectl proxy of the forwards did not start; see fwd-k8s-dev.log' };
  assert.deepEqual(await w.clusters.open('k8s-dev'), { ok: false, error: 'the forwards of k8s-dev: the kubectl proxy of the forwards did not start; see fwd-k8s-dev.log' });
  w.state.next = { ok: true, handle: { socket: '/s/bad' }, problem: 'the login of the cluster was refused or failed' };
  assert.equal((await w.clusters.open('k8s-dev')).ok, false, 'kept');
  assert.deepEqual(await w.clusters.openAgain('k8s-dev'), { ok: false, error: 'the forwards of k8s-dev: the login of the cluster was refused or failed' });
  assert.deepEqual(w.log.at(-1), ['close', '/s/bad']);
  w.state.next = null;
  assert.deepEqual(await w.clusters.openAgain('k8s-dev'), { ok: true });
});

// A route through the same cluster in another namespace, and a second one there.
const WEB = Object.freeze({
  ...ROUTE, namespace: 'web', service: 'web1', port: 80, forward: 'web-ui', expect: 'web1.web.svc:80',
});
const WEB2 = Object.freeze({ ...WEB, service: 'web2', forward: 'web2-ui', expect: 'web2.web.svc:80' });
const FORBIDDEN = 'the login of the cluster may not do this; see the role in docs/kinds/kubernetes.md';

test('open asks each namespace of the cluster once: a route whose namespace has a problem gets it, the others open', async () => {
  const w = world({ places: [ROUTE, WEB, WEB2] });
  w.state.byNamespace = { web: FORBIDDEN };
  const opened = await w.clusters.open('k8s-dev', ROUTE);
  assert.deepEqual(opened, { ok: true });
  assert.deepEqual(await w.clusters.open('k8s-dev', WEB), { ok: false, error: `the forwards of k8s-dev: ${FORBIDDEN}` });
  assert.deepEqual(await w.clusters.open('k8s-dev', WEB2), { ok: false, error: `the forwards of k8s-dev: ${FORBIDDEN}` });
  assert.deepEqual(await w.clusters.open('k8s-dev'), { ok: true }, 'without a route, the proxy alone');
  // The first namespace was asked by the open of the proxy; web once, for both of its routes.
  assert.deepEqual(w.log.filter(([what]) => what === 'health'), [['health', '/s/kfw-1', 'web1']]);
  // A reconnect that keeps the proxy asks the namespaces again: the role was fixed meanwhile.
  w.state.byNamespace = {};
  assert.deepEqual(await w.clusters.openAgain('k8s-dev', undefined, WEB), { ok: true });
  assert.deepEqual(await w.clusters.open('k8s-dev', WEB2), { ok: true });
  // And one that opens a new proxy asks them anew too.
  w.state.byNamespace = { web: FORBIDDEN };
  w.state.healthy = 'gone';
  assert.deepEqual(await w.clusters.openAgain('k8s-dev', undefined, WEB), { ok: false, error: `the forwards of k8s-dev: ${FORBIDDEN}` });
  assert.deepEqual(await w.clusters.openAgain('k8s-dev', undefined, ROUTE), { ok: true });
});

test('a stop while the namespaces are asked closes the new proxy and keeps nothing', async () => {
  const w = world({ places: [ROUTE, WEB] });
  let answer;
  w.state.healthWait = new Promise((resolve) => {
    answer = resolve;
  });
  const opening = w.clusters.open('k8s-dev', WEB);
  await until(() => w.log.some(([what]) => what === 'health'));
  const closing = w.clusters.closeAll();
  answer();
  assert.deepEqual(await opening, { ok: false, error: 'the forwards are closed' });
  await closing;
  assert.deepEqual(w.log.filter(([what]) => what === 'close'), [['close', '/s/kfw-1']]);
});

const OPS = Object.freeze({
  ...ROUTE, namespace: 'ops', service: 'ops1', forward: 'ops-ui', expect: 'ops1.ops.svc:6379',
});

test('the stop reaches each ask of a namespace, and no namespace after it is asked: at the open and at a reconnect', async () => {
  const asks = (w) => w.log.filter(([what]) => what === 'health').map(([, , service]) => service);
  const w = world({ places: [ROUTE, WEB, OPS] });
  let answer;
  w.state.healthWait = new Promise((resolve) => {
    answer = resolve;
  });
  const opening = w.clusters.open('k8s-dev');
  await until(() => asks(w).length === 1);
  assert.equal(w.state.seen[0]?.signal?.aborted, false);
  const closing = w.clusters.closeAll();
  assert.equal(w.state.seen[0].signal.aborted, true);
  answer();
  assert.deepEqual(await opening, { ok: false, error: 'the forwards are closed' });
  await closing;
  assert.deepEqual(asks(w), ['web1'], 'ops is not asked once the stop came');

  // A reconnect that keeps its proxy: its health and its asks get the signal of the reconnect.
  const again = world({ places: [ROUTE, WEB, OPS] });
  assert.deepEqual(await again.clusters.open('k8s-dev'), { ok: true });
  assert.deepEqual(asks(again), ['web1', 'ops1']);
  let next;
  again.state.healthWait = new Promise((resolve) => {
    next = resolve;
  });
  const stop = new AbortController();
  const reopening = again.clusters.openAgain('k8s-dev', stop.signal);
  await until(() => asks(again).length === 3);
  assert.equal(again.state.seen[2]?.signal?.aborted, false);
  stop.abort();
  assert.equal(again.state.seen[2].signal.aborted, true);
  next();
  await reopening;
  assert.deepEqual(asks(again), ['web1', 'ops1', 'cache', 'web1'], 'ops is not asked once the stop came');
  assert.equal(again.state.seen[3].signal.aborted, true);
});

test('routeMasters gives the route to the open and the openAgain of a cluster', async () => {
  const seen = [];
  const kube = {
    open: (...args) => seen.push(['open', ...args]),
    openAgain: (...args) => seen.push(['openAgain', ...args]),
  };
  const m = routeMasters({}, kube);
  const signal = new AbortController().signal;
  m.open(clusterHost('k8s-dev'), WEB);
  m.openAgain(clusterHost('k8s-dev'), WEB, signal);
  assert.deepEqual(seen, [['open', 'k8s-dev', WEB], ['openAgain', 'k8s-dev', signal, WEB]]);
});

test('asks: only a cluster with a tunnel whose proxy opens it may start an ssh that asks; openMayAsk adds it to routeAsks', () => {
  const tunnel = { host: 'bastion2.example.com', localPort: 16443, remote: '127.0.0.1:6443' };
  assert.equal(world({ own: true, tunnel }).clusters.asks('k8s-dev'), true);
  assert.equal(world({ own: true }).clusters.asks('k8s-dev'), false, 'no tunnel');
  assert.equal(world({ tunnel }).clusters.asks('k8s-dev'), false, 'a target of the start opened its tunnel before');
  assert.equal(world({ tunnel, ownTunnel: true }).clusters.asks('k8s-dev'), true, 'doctor opens every tunnel itself');
  const m = routeMasters({}, world({ own: true, tunnel }).clusters);
  assert.equal(m.asks(clusterHost('k8s-dev')), true);
  assert.equal(m.asks('bastion1'), false, 'a first server is said by routeAsks');
  assert.equal(openMayAsk({ host: 'bastion1' }, {}), true);
  assert.equal(openMayAsk(ROUTE, {}), false, 'masters without asks');
  assert.equal(openMayAsk(ROUTE, m), true);
  assert.equal(openMayAsk(ROUTE, routeMasters({}, world({ tunnel }).clusters)), false);
});

test('socketFor: a cluster that opens its own ssh tunnel has the socket of that tunnel checked too, whose limit is smaller', () => {
  const tunnel = { host: 'bastion2.example.com', localPort: 16443, remote: '127.0.0.1:6443' };
  // A state folder whose kfw- socket fits in 100 bytes, while the tun- socket of an ssh master, 83 at most, does not.
  const env = { KSPROXY_STATE_DIR: `/${'d'.repeat(80)}` };
  const forwards = (own) => clusterForwards({
    env,
    sessionDir: '/st/session',
    cluster: (name) => ({ target: { ...TARGET, name, tunnel }, open: true, ...(own ? { own: true } : {}) }),
    places: () => [ROUTE],
  });
  assert.equal(forwards(false).socketFor('k8s-dev'), path.join(env.KSPROXY_STATE_DIR, 's', 'kfw-k8s-dev'));
  assert.throws(() => forwards(true).socketFor('k8s-dev'), /^Error: socket path too long \(\d+ bytes, limit 83\)/);
});

test('connector: the address must be "to"; a stream needs a proxy that is open and well, else the cluster is down', async () => {
  const w = world();
  assert.throws(() => w.clusters.connector(ROUTE, 'other.billing.svc:6379'), { message: 'its address is not the one of portforward cache-k8s' });
  const connect = w.clusters.connector(ROUTE, 'CACHE.billing.svc:6379');
  assert.throws(connect, { message: clusterDown('k8s-dev') });
  await w.clusters.open('k8s-dev');
  assert.deepEqual(connect(), {
    socket: '/s/kfw-1',
    place: {
      namespace: 'billing', service: 'cache', port: 6379,
    },
  });
  const podRoute = { ...ROUTE, pod: 'cache-0' };
  assert.deepEqual(w.clusters.connector(podRoute, ROUTE.expect)().place, {
    namespace: 'billing', service: 'cache', pod: 'cache-0', port: 6379,
  });
  w.state.healthy = 'the kubectl proxy of the forwards does not answer';
  assert.equal(await w.clusters.check('k8s-dev'), false);
  assert.throws(connect, { message: clusterDown('k8s-dev') });
  assert.equal(await w.clusters.answers('k8s-dev'), false);
  w.state.healthy = null;
  assert.equal(await w.clusters.answers('k8s-dev'), true);
  assert.equal(await w.clusters.check('k8s-dev'), true);
  assert.equal(connect().socket, '/s/kfw-1');
});

test('check and answers: false with no proxy; a check that a reopen overtook keeps what the reopen set', async () => {
  const w = world();
  assert.equal(await w.clusters.check('k8s-dev'), false);
  assert.equal(await w.clusters.answers('k8s-dev'), false);
  await w.clusters.open('k8s-dev');
  let answer;
  w.state.healthWait = new Promise((resolve) => {
    answer = resolve;
  });
  w.state.healthy = 'the kubectl proxy of the forwards does not answer';
  const checking = w.clusters.check('k8s-dev');
  await w.clusters.closeCluster('k8s-dev');
  assert.deepEqual(await w.clusters.openAgain('k8s-dev'), { ok: true });
  answer();
  assert.equal(await checking, true);
  assert.equal(w.clusters.connector(ROUTE, ROUTE.expect)().socket, '/s/kfw-2');
});

test('openAgain: a proxy that answers is kept; one that does not is closed and opened again; a stop or closeAll opens nothing', async () => {
  const w = world();
  await w.clusters.open('k8s-dev');
  assert.deepEqual(await w.clusters.openAgain('k8s-dev'), { ok: true });
  assert.equal(w.log.filter(([what]) => what === 'open').length, 1);
  w.state.healthy = 'gone';
  const stop = new AbortController();
  stop.abort();
  assert.deepEqual(await w.clusters.openAgain('k8s-dev', stop.signal), { ok: false, error: 'the forwards are closed' });
  assert.deepEqual(w.log.at(-1), ['close', '/s/kfw-1']);
  w.state.healthy = null;
  // Two at once share one open.
  const [a, b] = [w.clusters.openAgain('k8s-dev'), w.clusters.openAgain('k8s-dev')];
  assert.equal(a, b);
  assert.deepEqual(await a, { ok: true });
  assert.equal(w.clusters.connector(ROUTE, ROUTE.expect)().socket, '/s/kfw-2');
});

test('the stop reaches the start of a proxy: closeAll, or the signal of openAgain, aborts the signal of its open', async () => {
  const w = world();
  let go;
  w.state.wait = new Promise((resolve) => {
    go = resolve;
  });
  const opening = w.clusters.open('k8s-dev');
  await until(() => w.log.length === 1);
  const { signal } = w.log[0][3];
  const closing = w.clusters.closeAll();
  assert.equal(signal.aborted, true);
  w.state.next = { ok: false, error: 'stopped' };
  go();
  assert.deepEqual(await opening, { ok: false, error: 'the forwards are closed' });
  await closing;
  assert.deepEqual(w.log.filter(([what]) => what === 'close'), []);

  // A reconnect that is stopped while its new proxy starts: that start is aborted, and the new proxy is not kept.
  const again = world();
  await again.clusters.open('k8s-dev');
  again.state.healthy = 'gone';
  let next;
  again.state.wait = new Promise((resolve) => {
    next = resolve;
  });
  const stop = new AbortController();
  const reopening = again.clusters.openAgain('k8s-dev', stop.signal);
  await until(() => again.log.filter(([what]) => what === 'open').length === 2);
  const second = again.log.filter(([what]) => what === 'open')[1][3].signal;
  assert.equal(second.aborted, false);
  stop.abort();
  assert.equal(second.aborted, true);
  next();
  assert.deepEqual(await reopening, { ok: false, error: 'the forwards are closed' });
  assert.deepEqual(again.log.filter(([what]) => what === 'close'), [['close', '/s/kfw-1'], ['close', '/s/kfw-2']]);
});

test('closeCluster: ends the proxy and says the cluster is down until openAgain; false for a cluster with none', async () => {
  const w = world();
  assert.equal(await w.clusters.closeCluster('k8s-dev'), false);
  await w.clusters.open('k8s-dev');
  assert.equal(await w.clusters.closeCluster('k8s-dev'), true);
  assert.deepEqual(w.log.at(-1), ['close', '/s/kfw-1']);
  assert.deepEqual(await w.clusters.open('k8s-dev'), { ok: false, error: clusterDown('k8s-dev') });
  assert.equal(await w.clusters.check('k8s-dev'), false);
  assert.deepEqual(await w.clusters.openAgain('k8s-dev'), { ok: true });
});

test('closeAll: waits for an open, closes every proxy, and nothing opens or connects after it', async () => {
  const w = world();
  let go;
  w.state.wait = new Promise((resolve) => {
    go = resolve;
  });
  const opening = w.clusters.open('k8s-dev');
  const closing = w.clusters.closeAll();
  go();
  assert.deepEqual(await opening, { ok: false, error: 'the forwards are closed' });
  await closing;
  assert.deepEqual(w.log.at(-1), ['close', '/s/kfw-1']);
  assert.deepEqual(await w.clusters.open('k8s-dev'), { ok: false, error: 'the forwards are closed' });
  assert.deepEqual(await w.clusters.openAgain('k8s-dev'), { ok: false, error: 'the forwards are closed' });
  assert.equal(await w.clusters.check('k8s-dev'), false);
  assert.throws(w.clusters.connector(ROUTE, ROUTE.expect), { message: clusterDown('k8s-dev') });
  // An openAgain whose health check ends after closeAll keeps nothing.
  const late = world();
  await late.clusters.open('k8s-dev');
  let answer;
  late.state.healthWait = new Promise((resolve) => {
    answer = resolve;
  });
  const health = late.clusters.openAgain('k8s-dev');
  const shutting = late.clusters.closeAll();
  answer();
  assert.deepEqual(await health, { ok: false, error: 'the forwards are closed' });
  await shutting;
});

test('routeMasters: a host of a cluster goes to the forwards, every other to the ssh connections; closeAll closes both', async () => {
  const calls = [];
  const side = (who) => new Proxy({}, {
    get: (_, method) => (...args) => {
      calls.push([who, method, ...args.filter((a) => typeof a === 'string')]);
      return method === 'closeCluster' ? true : `${who}:${method}`;
    },
  });
  const m = routeMasters(side('ssh'), side('kube'));
  const kube = clusterHost('k8s-dev');
  assert.equal(m.socketFor(kube), 'kube:socketFor');
  assert.equal(m.socketFor('bastion1'), 'ssh:socketFor');
  assert.equal(m.open(kube, {}), 'kube:open');
  assert.equal(m.open('bastion1', {}), 'ssh:open');
  assert.equal(m.openAgain(kube, undefined, undefined), 'kube:openAgain');
  assert.equal(m.openAgain('bastion1', {}, undefined), 'ssh:openAgain');
  assert.equal(m.check(kube), 'kube:check');
  assert.equal(m.check('bastion1'), 'ssh:check');
  assert.equal(m.answers(kube), 'kube:answers');
  assert.equal(m.answers('bastion1'), 'ssh:answers');
  assert.equal(m.goneText(kube, 'cache-ui'), 'kube:goneText');
  assert.equal(m.goneText('bastion1', 'web1'), null);
  assert.equal(m.connector(ROUTE, 'x'), 'kube:connector');
  assert.equal(m.connector({ host: 'bastion1' }, 'x'), 'ssh:connector');
  assert.equal(m.runner({ host: 'bastion1' }), 'ssh:runner');
  assert.equal(m.closeCluster('k8s-dev'), true);
  assert.equal(m.closeForwards(), 'kube:closeAll');
  await m.closeAll();
  assert.deepEqual(calls.slice(-2), [['kube', 'closeAll'], ['ssh', 'closeAll']]);
  assert.deepEqual(calls.filter(([, method]) => method === 'open'), [['kube', 'open', 'k8s-dev'], ['ssh', 'open', 'bastion1']]);
});

test('the texts of a route through a cluster, its places, and the warning of a cluster on which an agent may move it', () => {
  assert.equal(clusterDown('k8s-dev'), 'its cluster k8s-dev is down: run ksproxy reconnect k8s-dev');
  const routes = new Map([['redis:a', ROUTE], ['redis:b', { host: 'bastion1', jumps: [] }], ['redis:c', { ...ROUTE, kubernetes: 'k8s-prod' }]]);
  assert.deepEqual(placesThrough(routes, 'k8s-dev'), [ROUTE]);
  const inventory = (allow, extra = {}) => ({ kubernetes: [{
    name: 'k8s-dev', kubeconfig: '/home/u/.kube/dev.yaml', allow, ...extra,
  }] });
  assert.equal(movedWarning(inventory(['get pods'], {}), undefined), null);
  assert.equal(movedWarning(inventory(['get pods']), { host: 'bastion1', jumps: [] }), null);
  assert.equal(movedWarning(inventory(['get pods', 'logs *', ' describe svc']), ROUTE), null);
  const text = 'the rules of k8s-dev let an agent move the service of portforward cache-k8s to a pod of its own, which then gets the password';
  assert.equal(movedWarning(inventory(['get pods', 'delete pod *']), ROUTE), text);
  assert.equal(movedWarning(inventory(['regex(^get .*)']), ROUTE), text);
  assert.equal(movedWarning(inventory('any'), ROUTE), text);
  assert.equal(movedWarning(inventory(['get pods'], { review: { reviewer: 'r1' } }), ROUTE), text);
  // A new cluster of the port forwards, which no agent uses: no kubernetes target has its name.
  assert.equal(movedWarning(inventory('any'), { ...ROUTE, kubernetes: 'reports' }), null);
  // Only the targets that an agent may use count, and each one on the same kubeconfig file reaches the cluster under
  // another name too: the first one with such rules is named.
  const read = { name: 'k8s-dev', kubeconfig: '/home/u/.kube/dev.yaml', allow: ['get pods'] };
  const admin = { name: 'k8s-admin', kubeconfig: '/home/u/.kube/../.kube/dev.yaml', allow: 'any' };
  const elsewhere = { name: 'k8s-prod', kubeconfig: '/home/u/.kube/prod.yaml', allow: 'any' };
  const both = { kubernetes: [read, admin, elsewhere] };
  const adminText = 'the rules of k8s-admin let an agent move the service of portforward cache-k8s to a pod of its own, which then gets the password';
  assert.equal(movedWarning(both, ROUTE), adminText, 'by default every target of the file may be used');
  assert.equal(movedWarning(both, ROUTE, [admin]), adminText, 'k8s-dev is open for the port forwards only, k8s-admin is picked');
  assert.equal(movedWarning(both, ROUTE, [read]), null, 'k8s-admin is not picked');
  assert.equal(movedWarning(both, ROUTE, [elsewhere]), null, 'another kubeconfig file');
  assert.equal(movedWarning(both, ROUTE, []), null);
  assert.equal(movedWarning(both, { ...ROUTE, kubernetes: 'k8s-admin' }, [read]), null);
});

test('forwardsAgain: the result of a reconnect of a cluster, and a WARN when its forwards did not open again', () => {
  const earlier = [];
  assert.equal(forwardsAgain(earlier, 'UP', { ok: true }), 'UP');
  assert.equal(forwardsAgain(earlier, 'UP', { ok: false, error: 'the forwards of k8s-dev: x' }), 'WARN the forwards of k8s-dev: x');
  assert.deepEqual(earlier, []);
  assert.equal(forwardsAgain(earlier, 'WARN first', { ok: false, error: 'second' }), 'WARN second');
  assert.deepEqual(earlier, ['first']);
});

test('openAgain that keeps a proxy that answers wins over a check that began before it', async () => {
  const w = world();
  await w.clusters.open('k8s-dev');
  let late;
  // The first answer, of the check, comes last and is bad; the second, of the openAgain, is good at once.
  w.state.answers = [new Promise((resolve) => {
    late = resolve;
  }), null];
  const checking = w.clusters.check('k8s-dev');
  assert.deepEqual(await w.clusters.openAgain('k8s-dev'), { ok: true });
  late('the kubectl proxy of the forwards does not answer');
  assert.equal(await checking, true);
  assert.equal(w.clusters.connector(ROUTE, ROUTE.expect)().socket, '/s/kfw-1');
});

test('one health answer serves every check of a proxy for ASK_REUSE_MS of the same round, also one still waiting', async () => {
  let time = 0;
  const w = world({ clock: () => time });
  await w.clusters.open('k8s-dev');
  let release;
  w.state.healthWait = new Promise((resolve) => { release = resolve; });
  const both = Promise.all([w.clusters.check('k8s-dev'), w.clusters.answers('k8s-dev')]);
  release();
  assert.deepEqual(await both, [true, true]);
  w.state.healthWait = null;
  time = ASK_REUSE_MS - 1;
  w.state.healthy = 'the kubectl proxy of the forwards does not answer';
  assert.equal(await w.clusters.check('k8s-dev'), true);
  assert.equal(w.log.filter((entry) => entry[0] === 'health').length, 1);
  // Later, or after an open of the proxy, it asks again.
  time = ASK_REUSE_MS;
  assert.equal(await w.clusters.check('k8s-dev'), false);
  w.state.healthy = null;
  assert.deepEqual(await w.clusters.openAgain('k8s-dev'), { ok: true });
  assert.equal(await w.clusters.check('k8s-dev'), true);
  assert.equal(w.log.filter((entry) => entry[0] === 'health').length, 4);
});
