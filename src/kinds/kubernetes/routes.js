import path from 'node:path';
import { isRegexRule } from '../../allowlist.js';
import { socketPath } from '../../paths.js';
import { CLUSTER_HOST } from '../../portforward.js';
import { READ_VERBS } from './cluster.js';
import { podStream } from '../engines/pod-stream.js';
import { wayOutOf } from '../ssh/password-login.js';
import {
  FORWARD_START_MS, closeForwardProxy, forwardHealth, openForwardProxy,
} from './forward.js';

// The routes through a cluster: a port forward through a cluster, and a target that uses one, reach its service over a
// pod stream, through the second kubectl proxy of that cluster (src/kinds/kubernetes/forward.js). The cluster is a
// kubernetes target of the file, or a new cluster of the port forwards. clusterForwards keeps that proxy, one per
// cluster, as sharedMasters keeps the ssh connections, and routeMasters puts both behind the one set of calls that
// start, doctor and ksproxy portforward make, by the host of a route.

const isCluster = (host) => host.startsWith(CLUSTER_HOST);
const nameOf = (host) => host.slice(CLUSTER_HOST.length);

export const notOpen = (name) => `its cluster ${name} is not open`;
export const clusterDown = (name) => `its cluster ${name} is down: run ksproxy reconnect ${name}`;
// The DOWN text of a line whose route goes through a cluster that is open for the port forwards only: no target of the
// start is that cluster, so the reconnect is that of the line itself (named), which opens the cluster again.
export const ownClusterDown = (named) => `its cluster does not answer: if it stays down, run ksproxy reconnect ${named} or ksproxy start again`;
const CLOSED = Object.freeze({ ok: false, error: 'the forwards are closed' });
// How long one health answer of a proxy serves every target and port through its cluster: one GET for a whole round,
// not one for each of them.
export const ASK_REUSE_MS = 2000;

// The proxies of the forwards of one start (or one doctor run, or one ksproxy portforward), one per cluster:
//   cluster(name, again): { target, open, own, problem }; again is true when openAgain asks, before the proxy opens again. target is the kubernetes target of that name, or the new cluster
//     (forwardCluster of src/portforward.js); open is true while the cluster can take the proxy: for a target of the
//     selection, while its own proxy is open. own: the cluster is open for the port forwards only (a kubernetes target
//     that is not in the selection, or a new cluster): its proxy opens the ssh tunnel of the cluster itself, lets GET
//     /version through and checks it (openForwardProxy). problem: a text that keeps it from opening (a port of its
//     tunnel that another project uses), or undefined.
//   places(name): the places of the routes through it, for its --accept-paths.
//   ownTunnel: for ksproxy doctor, every proxy opens the ssh tunnel of its cluster itself (openForwardProxy).
//   io: the open, close, health and stream of src/kinds/kubernetes/forward.js and pod-stream.js; a test gives its own.
//   now: the clock of the reuse of a health answer (ASK_REUSE_MS); a test gives its own.
//   signal: the stop of the run (Ctrl-C), which ends the start of a proxy that is under way, as closeAll does.
//   startMs: how long the start of a proxy may take (FORWARD_START_MS); a test gives a longer one.
//   passwords: for a proxy that opens the ssh tunnel of its cluster itself (own, or ownTunnel) when that tunnel has
//     passwordEnv, and for a kubeconfig or a key from a source: { askpass, lookup, remember, say, privateFiles }. askpass() gives the helper of the run, or null; lookup(name,
//     label) the value, as a target's; remember(names) keeps a typed value once the proxy opened without a problem
//     (start only); say(line) says the way out (wayOutOf) of a value that the server may have refused. A reconnect gives
//     its own lookup and say (openAgain). Without it, or without a helper, the tunnel opens as before.
// open(name, route) opens the proxy once, while the cluster is open, and gives { ok } or { ok: false, error }, also to
// every later call, until openAgain; a proxy whose first answer has a problem (the login) is closed, and that is the
// error. Each other namespace of its routes is asked once too, by the GET of its first place: a route whose namespace
// has a problem (the role is short there) gets it as its error, while the routes of the other namespaces open.
// A cluster that is not open or has a problem is said at each call, and nothing is kept for it. goneText(name, named)
// is the DOWN text of a line, named the name of its target or port: that of clusterDown for a kubernetes target of the
// selection, else ownClusterDown, as the reconnect of the line opens the cluster again.
// openAgain(name, signal, route, again) keeps a proxy that answers well, and asks its other namespaces again, else closes it
// and opens a new one; two calls at once share one. again: { lookup, say } of the reconnect, for the value of an own
// tunnel with passwordEnv, looked up only when the proxy opens again. Without a route, the result is the one of the proxy alone. closeCluster(name) closes the proxy of a cluster that is reconnected, so that its streams end first, and gives
// whether there was one to open again; its targets are down until an openAgain. check(name) asks the proxy (forwardHealth) and keeps the answer: connect throws while
// it failed; answers(name) only asks. An answer, or a question still waiting, serves every check and answers of the
// same proxy for ASK_REUSE_MS, while no open or close came between. closeAll() aborts a start under way, closes them all
// and opens nothing more.
export function clusterForwards({
  env, sessionDir, cluster, places, ownTunnel = false, io = {
    open: openForwardProxy, close: (handle) => closeForwardProxy(handle, {}, env), health: forwardHealth, stream: podStream,
  }, now = Date.now, signal: runStop, startMs = FORWARD_START_MS, passwords,
}) {
  const proxies = new Map();
  let shut = false;
  // Aborted by closeAll: the start of a proxy that is under way ends at once, as the stop of start.
  const stop = new AbortController();

  const entryOf = (name) => {
    if (!proxies.has(name)) {
      proxies.set(name, {
        opening: null, busy: false, handle: null, ok: false, round: 0, last: null, problems: new Map(),
      });
    }
    return proxies.get(name);
  };

  // The cluster of name when it can take a proxy now, or the result that says why not.
  const reach = (name) => {
    if (shut) return { result: CLOSED };
    const found = cluster(name);
    if (found.problem !== undefined) return { result: { ok: false, error: `the forwards of ${name}: ${found.problem}` } };
    if (!found.open) return { result: { ok: false, error: notOpen(name) } };
    return { found, proxy: entryOf(name) };
  };

  // The signal of closeAll, of the run and of a reconnect (openAgain), in one.
  const stopOf = (signal) => AbortSignal.any([stop.signal, runStop, signal].filter(Boolean));

  // The namespaces of the routes through name after the first, which the open or the health check of the proxy asks,
  // each asked once by the GET of its first place: a Map of each one that has a problem to its fixed reason. Each ask
  // gets the signal stopped; once it is aborted, no other namespace is asked.
  const askNamespaces = async (name, handle, stopped) => {
    const [first, ...rest] = places(name);
    const asked = new Set([first.namespace]);
    const problems = new Map();
    for (const place of rest) {
      if (asked.has(place.namespace)) continue;
      asked.add(place.namespace);
      const problem = await io.health(handle, place, { signal: stopped });
      if (stopped.aborted) break;
      if (problem !== null) problems.set(place.namespace, problem);
    }
    return problems;
  };

  // The login with a saved password of the ssh tunnel that the proxy of name opens itself, or undefined: for a tunnel
  // with passwordEnv, while the helper of the run is there and access is given: the lookup and the say of a reconnect,
  // or passwords at the begin. Without either, the tunnel opens as before (at a reconnect with batch, so the password
  // is never asked).
  const passwordOf = (name, found, access) => {
    const tunnelOwned = (ownTunnel || found.own === true) && found.target.tunnel?.passwordEnv !== undefined;
    const askpass = tunnelOwned && access !== undefined ? passwords?.askpass() ?? null : null;
    if (askpass === null) return undefined;
    const label = `the tunnel of ${name}`;
    return { askpass, name: label, lookup: (secret) => access.lookup(secret, label) };
  };

  // What a proxy of name needs for a kubeconfig or a key from a source (openForwardProxy), or undefined for a run
  // without private files: the lookup of access, the lookup and say of a reconnect or passwords at the begin.
  const keysOf = (name, access) => (passwords?.privateFiles === undefined ? undefined : {
    files: passwords.privateFiles,
    lookup: access?.lookup === undefined ? undefined : (ref) => access.lookup(ref, `the tunnel of ${name}`),
  });

  // The start of a proxy: it gets the signal of closeAll, and that of a reconnect (openAgain); once one is aborted,
  // what it started is closed and nothing is kept. again: a reconnect, at which the ssh of its own tunnel cannot ask;
  // given: the lookup and say of that reconnect. The way out of a value that the server may have refused is said;
  // at the begin a typed value is remembered once the proxy opened without a problem.
  const opened = async (name, proxy, found, signal, again = false, given = undefined) => {
    const stopped = stopOf(signal);
    const own = found.own === true;
    const access = again ? given : passwords;
    const password = passwordOf(name, found, access);
    const keys = keysOf(name, access);
    const r = await io.open(found.target, places(name), {
      sessionDir, ownTunnel: ownTunnel || own, version: own, startMs, signal: stopped, again, ...(password === undefined ? {} : { password }),
      ...(keys === undefined ? {} : { keys }),
    }, env);
    if (r.gaveSecret !== undefined) access.say(wayOutOf(r.gaveSecret, r.from), password.name);
    if (password !== undefined && !again && r.ok && r.problem === null && r.unusedSecrets === undefined) {
      await passwords.remember([found.target.tunnel.passwordEnv]);
    }
    proxy.round += 1;
    if (!r.ok) return stopped.aborted ? CLOSED : { ok: false, error: `the forwards of ${name}: ${r.error}` };
    if (r.problem !== null) {
      await io.close(r.handle);
      return { ok: false, error: `the forwards of ${name}: ${r.problem}` };
    }
    const problems = await askNamespaces(name, r.handle, stopped);
    if (stopped.aborted) {
      await io.close(r.handle);
      return CLOSED;
    }
    Object.assign(proxy, { handle: r.handle, ok: true, problems });
    return r.version === null || r.version === undefined ? { ok: true } : { ok: true, version: r.version };
  };

  // The result of an open of the proxy of name for route: the problem of the namespace of the route, when it had one at
  // the last ask; without a route, the promise of the proxy as it is.
  const forRoute = (promise, name, proxy, route) => {
    if (route === undefined) return promise;
    return promise.then((result) => {
      const problem = result.ok ? proxy.problems.get(route.namespace) : undefined;
      return problem === undefined ? result : { ok: false, error: `the forwards of ${name}: ${problem}` };
    });
  };

  // Ends the proxy of an entry, if it has one; its streams end with it.
  const ended = async (proxy) => {
    const { handle } = proxy;
    Object.assign(proxy, { handle: null, ok: false });
    proxy.round += 1;
    if (handle !== null) await io.close(handle);
  };

  const begin = (proxy, work) => {
    proxy.busy = true;
    proxy.opening = work().finally(() => {
      proxy.busy = false;
    });
    return proxy.opening;
  };

  // The answer of the proxy of name, or false when it has none; and its entry and its round before it. The last
  // question of the same round, asked less than ASK_REUSE_MS ago, gives its answer again.
  const asked = async (name) => {
    const proxy = proxies.get(name);
    if (shut || proxy === undefined || proxy.handle === null) return { proxy: null, ok: false };
    const { round, last } = proxy;
    if (last === null || last.round !== round || now() - last.at >= ASK_REUSE_MS) {
      const answer = io.health(proxy.handle, places(name)[0]).then((problem) => problem === null);
      proxy.last = { round, at: now(), answer };
    }
    return { proxy, round, ok: await proxy.last.answer };
  };

  // Whether an open of the proxy of name may start the ssh of a tunnel that asks its own question on the terminal: a
  // cluster with a tunnel whose proxy opens it (own, or ownTunnel).
  const asks = (name) => {
    const found = cluster(name);
    return (ownTunnel || found.own === true) && Boolean(found.target.tunnel);
  };

  return {
    // The socket of the proxy of name; for a cluster that opens its ssh tunnel itself, that of the tunnel is checked
    // first, as its limit is smaller (socketPath throws when a path is too long).
    socketFor(name) {
      if (asks(name)) socketPath('tun', name, env);
      return socketPath('kfw', name, env);
    },
    open(name, route) {
      const { found, proxy, result } = reach(name);
      if (result !== undefined) return Promise.resolve(result);
      if (proxy.opening === null) begin(proxy, () => opened(name, proxy, found));
      return forRoute(proxy.opening, name, proxy, route);
    },
    openAgain(name, signal, route, again = undefined) {
      const { found, proxy, result } = reach(name);
      if (result !== undefined) return Promise.resolve(result);
      if (proxy.busy) return forRoute(proxy.opening, name, proxy, route);
      return forRoute(begin(proxy, async () => {
        const stopped = stopOf(signal);
        if (proxy.handle !== null && (await io.health(proxy.handle, places(name)[0], { signal: stopped })) === null) {
          proxy.problems = await askNamespaces(name, proxy.handle, stopped);
          proxy.ok = !shut;
          proxy.round += 1;
          return shut ? CLOSED : { ok: true };
        }
        await ended(proxy);
        if (shut || signal?.aborted) return CLOSED;
        // The proxy opens again: the cluster is asked again first, with again, so that the problem of a cluster for the
        // port forwards only is found with the ports that the other projects name now. A proxy that answers well keeps
        // its tunnel and is never refused so.
        const now = cluster(name, true);
        if (now.problem !== undefined) return { ok: false, error: `the forwards of ${name}: ${now.problem}` };
        return opened(name, proxy, found, signal, true, again);
      }), name, proxy, route);
    },
    async closeCluster(name) {
      const proxy = proxies.get(name);
      if (proxy === undefined) return false;
      await proxy.opening;
      await ended(proxy);
      proxy.opening = Promise.resolve({ ok: false, error: clusterDown(name) });
      return true;
    },
    connector({
      kubernetes: name, namespace, service, pod, port, expect, forward,
    }, to) {
      if (to.toLowerCase() !== expect.toLowerCase()) throw new Error(`its address is not the one of portforward ${forward}`);
      const place = {
        namespace, service, ...(pod === undefined ? {} : { pod }), port,
      };
      return () => {
        const proxy = proxies.get(name);
        if (shut || proxy === undefined || !proxy.ok) throw new Error(clusterDown(name));
        return io.stream(proxy.handle.socket, place);
      };
    },
    async check(name) {
      const { proxy, round, ok } = await asked(name);
      if (proxy === null) return false;
      if (proxy.round === round) proxy.ok = ok && !shut;
      return proxy.ok;
    },
    async answers(name) {
      return (await asked(name)).ok;
    },
    goneText(name, named) {
      return cluster(name).own === true ? ownClusterDown(named) : clusterDown(name);
    },
    asks,
    async closeAll() {
      shut = true;
      stop.abort();
      for (const proxy of proxies.values()) {
        await proxy.opening;
        await ended(proxy);
      }
    },
  };
}

// The calls of sharedMasters for the routes of a start or a doctor run: those to a host of clusterHost go to clusters,
// every other to masters. closeForwards closes the proxies of the forwards alone, which start does before it closes
// its targets, a cluster among them; closeAll closes them too, then the ssh connections, on which a cluster may depend.
export function routeMasters(masters, clusters) {
  const by = (host, cluster, ssh) => (isCluster(host) ? cluster(nameOf(host)) : ssh(host));
  return {
    socketFor: (host) => by(host, clusters.socketFor, masters.socketFor),
    open: (host, setting, ...label) => by(host, (n) => clusters.open(n, setting), (h) => masters.open(h, setting, ...label)),
    openAgain: (host, setting, signal, ...again) => by(host, (n) => clusters.openAgain(n, signal, setting, ...again), (h) => masters.openAgain(h, setting, signal, ...again)),
    check: (host) => by(host, clusters.check, masters.check),
    answers: (host) => by(host, clusters.answers, masters.answers),
    // The DOWN text of the line named whose route goes to host, for a cluster; null for an ssh connection, whose text
    // is the caller's.
    goneText: (host, named) => (isCluster(host) ? clusters.goneText(nameOf(host), named) : null),
    // Whether the open of a route to host may start the ssh of a tunnel of a cluster that asks on the terminal
    // (clusters.asks); a first server is said by routeAsks.
    asks: (host) => isCluster(host) && clusters.asks(nameOf(host)),
    connector: (route, to) => (isCluster(route.host) ? clusters.connector(route, to) : masters.connector(route, to)),
    runner: (route) => masters.runner(route),
    closeCluster: (name) => clusters.closeCluster(name),
    closeForwards: () => clusters.closeAll(),
    async closeAll() {
      await clusters.closeAll();
      await masters.closeAll();
    },
  };
}

// The result of a reconnect of a cluster once the proxy of its forwards was opened again (again): said as it was, or,
// when that failed, a WARN with its reason; an earlier WARN text goes to earlier, which the command gets first.
export function forwardsAgain(earlier, said, again) {
  if (again.ok) return said;
  if (said.startsWith('WARN ')) earlier.push(said.slice('WARN '.length));
  return `WARN ${again.error}`;
}

// The places of the routes through the cluster name, among routes (a Map of "KIND:NAME" to the route).
export function placesThrough(routes, name) {
  return [...routes.values()].filter((route) => route.kubernetes === name);
}


// Whether the open of a route starts an ssh of its own that can ask a question on the terminal: every route but one
// through a cluster. Such a route may start the ssh tunnel of its cluster all the same: openMayAsk.
export const routeAsks = (route) => !isCluster(route.host);

// routeAsks, or a route through a cluster whose proxy opens its ssh tunnel itself (masters.asks of routeMasters): the
// OPENING line of what opens it is shown at once, before that ssh starts.
export const openMayAsk = (route, masters) => routeAsks(route) || masters.asks?.(route.host) === true;

// The warning of a target whose route goes through a cluster on which an agent may do more than read: a rule whose verb
// is not one of READ_VERBS, a regex rule, allow "any", or a reviewer, as the plan asks (a reviewer of a cluster is
// asked only about reading verbs today, but that may change). Such an agent may change
// the service, or its pods, so that the stream reaches a pod of its own, which then gets what the client sends. The
// caller shows it only for a target that does not check the certificate of its service. reach: the kubernetes targets
// that an agent may use, those of the selection for start, every one of the file by default. Each of them on the same
// kubeconfig file as the cluster of the route reaches that cluster, under another name too: the first one with such
// rules is named. Null when there is none, and for a new cluster of the port forwards: validateInventory refuses one on
// the kubeconfig of a kubernetes target. A file of another name for the same API server cannot be told.
export function movedWarning(inventory, route, reach = inventory.kubernetes) {
  if (route?.kubernetes === undefined) return null;
  const cluster = inventory.kubernetes.find((k) => k.name === route.kubernetes);
  if (cluster === undefined) return null;
  const file = path.resolve(cluster.kubeconfig);
  const reads = (k) => Array.isArray(k.allow) && k.allow.every((rule) => !isRegexRule(rule) && READ_VERBS.has(rule.trim().split(/\s+/)[0]));
  const mover = reach.find((k) => path.resolve(k.kubeconfig) === file && (!reads(k) || Boolean(k.review)));
  if (mover === undefined) return null;
  return `the rules of ${mover.name} let an agent move the service of portforward ${route.forward} to a pod of its own, which then gets the password`;
}
