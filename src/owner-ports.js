import net from 'node:net';
import { PORT_KIND } from './audit.js';
import { tunnelRoute } from './inventory.js';
import { MAX_LISTENER_CONNECTIONS, join } from './kinds/engines/tunnel.js';
import { openMayAsk } from './kinds/kubernetes/routes.js';
import { REASONS } from './kinds/engines/pod-stream.js';
import { noticeOf } from './opening-line.js';
import { FORWARD_KEY, forwardsOf, hideRoute } from './portforward.js';

// The ports of the owner: a port forward with localPort gets a listener on 127.0.0.1 at that port while start or
// ksproxy portforward runs, with no gate, so that a browser or a database program of the owner reaches the service. Any
// program on this machine can use it, an agent with a shell too: no rule binds it, and the log has no word of what is
// sent. It is no kind and no target: no record, no tool, no AGENT.md and no list_targets names it. Only session.json of
// start lists it, by its name and description, for ksproxy reconnect.

// The kind column of its lines.
export const OWNER_LABEL = PORT_KIND;
// The connections of one port at once: through ssh with jumps fewer, as one server takes few, and an open browser
// must not starve the targets.
export const OWNER_JUMP_CONNECTIONS = 2;
export const ownerWarning = (port) => `port ${port} is open to every program on this machine, also to an agent with a shell. No rule and no log of what is sent.`;
export const sharedWarning = (forward) => `while ${forward} has a localPort, these rules bind no agent with a shell`;
// The DOWN text of a port of start whose route does not answer: that of its cluster (goneText of routeMasters), or this.
export const routeGone = (name) => `its route does not answer: if it stays down, run ksproxy reconnect ${name} or ksproxy start again`;
const BACK = 'its route answers again';
// A stream of a port that failed with a fixed reason is said once; the same reason of the same port again within this
// time is not said again.
export const OWNER_FAILED_MS = 60000;
const failedText = (reason) => `a connection failed: ${reason}`;
// The reason of a stream that failed, as said: a fixed text of a pod stream as it is; any other text, the stderr of an
// ssh that may name a host, as SSH_FAILED; null for a stream that did not fail.
const SSH_FAILED = 'the stream through ssh failed';
const FIXED = new Set(Object.values(REASONS));
const toldReason = (reason) => {
  if (reason === null || reason === undefined) return null;
  return FIXED.has(reason) ? reason : SSH_FAILED;
};
const STOPPED = 'stopped';
// The stop signal of a caller that gives none: it never fires.
const NEVER = new AbortController().signal;

// The entries of an inventory that validateInventory gave that have a localPort, in the order of the section: { name,
// description, localPort, route }. The route is the frozen one of the entry, with forward and expect, never shown.
export function ownerForwards(inventory) {
  return forwardsOf(inventory).filter((f) => f.localPort !== null).map((f) => Object.freeze({
    name: f.name, description: f.description, localPort: f.localPort, route: tunnelRoute(inventory, FORWARD_KEY, f.name),
  }));
}

// The refusal of the first of names that is no port of the owner, when it is an entry of the section without
// localPort, or null: such an entry opens with the target that uses it. A name that is not in the section is left to
// the refusal of an unknown name.
export function withoutLocalPort(inventory, names) {
  const forwards = forwardsOf(inventory);
  const wrong = names.find((name) => !forwards.some((f) => f.name === name && f.localPort !== null));
  const plain = forwards.some((f) => f.name === wrong);
  return plain ? `${FORWARD_KEY} "${wrong}" has no localPort, so it opens with the target that uses it` : null;
}

// The loopback addresses that are held at the port too, with no connection ever joined: so that no other program can
// listen there and get what a browser sends to localhost, which it may try as ::1 first.
export const GUARDS = Object.freeze(['::1']);
// The errors of a guard address that this machine does not have: no IPv6, or no such address.
const ABSENT = ['EAFNOSUPPORT', 'EADDRNOTAVAIL'];

// One server at host and port, exclusive: a promise of the server, rejected with the error of its listen.
function bound(server, port, host) {
  return new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen({ port, host, exclusive: true }, () => {
      server.off('error', reject);
      resolve(server);
    });
  });
}
const shutOf = (server) => new Promise((resolve) => {
  server.close(resolve);
});
// The longest wait of the try below: on loopback an answer or a refusal comes at once.
const PROBE_MS = 2000;
// Whether something answers a connection to 127.0.0.1 at port: a promise of true or false. On macOS a program that
// listens on 0.0.0.0 answers there too, while a bind of 127.0.0.1 at its port works: only a connection tells. A
// connection whose own port is port met itself, which loopback can do when nothing listens at a port of the ephemeral
// range: that is no answer.
export const portAnswers = (port) => new Promise((resolve) => {
  let answered = false;
  const socket = net.connect(port, '127.0.0.1');
  socket.setTimeout(PROBE_MS);
  socket.once('timeout', socket.destroy);
  socket.on('error', () => {});
  socket.once('connect', () => {
    answered = socket.localPort !== port;
    socket.destroy();
  });
  socket.once('close', () => resolve(answered));
});

// Whether a bind of 127.0.0.1 at port fails because something holds it: a promise of true or false. The bind is
// closed again at once. It makes no connection, so a program that holds the port, such as a start or a ksproxy
// portforward, is not reached. Any other error gives false: the listen says it.
export const portHeld = (port) => new Promise((resolve) => {
  const server = net.createServer();
  server.once('error', (err) => resolve(err.code === 'EADDRINUSE'));
  server.listen({ port, host: '127.0.0.1', exclusive: true }, () => server.close(() => resolve(false)));
});

// Whether port is in use at 127.0.0.1: held, as portHeld finds, else answering a connection (portAnswers), as a
// program on 0.0.0.0 does on macOS. Only a port whose bind works is tried with a connection.
export const portBusy = async (port) => await portHeld(port) || portAnswers(port);

// The listener of one port: 127.0.0.1 only, at port. Each accepted connection is joined to connect(), while fewer
// than max are open; any other, and one whose connect throws, is closed at once. Each one that ends is told to
// ended({ ms, bytesIn, bytesOut }, reason), reason the fixed text of a stream that failed (toldReason of its
// stream.reason), else null. The same port of each address of guards is held too, and each connection to it is
// closed at once; an address that this machine does not have is passed over. Gives a promise of { close }, rejected
// when the port, or the port of a guard that the machine has, cannot be opened (nothing stays open then); close ends
// the port, the guards and every connection, and is fulfilled once they are all gone. Before the listen, a connection
// to 127.0.0.1 at port is tried, unless a bind there finds it held (portBusy): either way the port is taken, rejected
// as EADDRINUSE.
export async function listenOwner(port, max, connect, ended, guards = GUARDS) {
  if (await portBusy(port)) {
    throw Object.assign(new Error(`listen EADDRINUSE: address already in use 127.0.0.1:${port}`), { code: 'EADDRINUSE' });
  }
  const live = new Set();
  const server = net.createServer({ allowHalfOpen: true }, (socket) => {
    if (live.size >= max) {
      socket.destroy();
      return;
    }
    let stream;
    try {
      stream = connect();
    } catch {
      socket.destroy();
      return;
    }
    const began = Date.now();
    const pair = { socket, stream, done: join(socket, stream) };
    live.add(pair);
    pair.done.then(() => {
      live.delete(pair);
      ended({ ms: Date.now() - began, bytesIn: socket.bytesRead, bytesOut: socket.bytesWritten }, toldReason(stream.reason));
    });
  });
  await bound(server, port, '127.0.0.1');
  const held = [];
  for (const host of guards) {
    const guard = net.createServer((socket) => socket.destroy());
    try {
      held.push(await bound(guard, port, host));
    } catch (err) {
      if (ABSENT.includes(err.code)) continue;
      await Promise.all([server, ...held].map(shutOf));
      throw err;
    }
  }
  let closing = null;
  const close = () => {
    closing ??= (async () => {
      const stopped = [server, ...held].map(shutOf);
      const gone = [...live].map((pair) => {
        pair.socket.destroy();
        pair.stream.destroy();
        return pair.done;
      });
      await Promise.all([...stopped, ...gone]);
    })();
    return closing;
  };
  return { close };
}

// The ports of the owner of one start, or of one ksproxy portforward. forwards is what ownerForwards gave for the
// selection; masters the routes (routeMasters); lifecycle prints and logs a line; record only logs an entry. listen is
// listenOwner (a test gives another), now the clock of OWNER_FAILED_MS. changed() is called each time the state of a
// port changes, right after its line, so that start writes session.json then. opening and signal, the stop signal of the
// run, are those of noticeOf (src/opening-line.js), for the OPENING line on the screen. taken(port, again) gives why the
// port may not open, as another project names it, or null, or a promise of one of them (ksproxy portforward also asks
// whether something answers on the port, before the route opens); again is true at a reconnect. gone(name, route) is the DOWN
// text of a port whose route does not answer: by default that of its cluster (masters.goneText), else routeGone.
// moved(route) is the WARN after UP of a port whose route goes through a cluster on which an agent may move the service
// (movedWarning of src/kinds/kubernetes/routes.js), or null, the default.
//   openAll(stopped): each port, in order, unless stopped(): OPENING, then UP and the WARN of ownerWarning, or SKIPPED
//     with the reason. The UP entry has the description of the port and, as its count, the address that the owner
//     connects to: the last column of the table of start. The OPENING line comes to the screen at once for a route
//     whose open may start an ssh that asks its own question (openMayAsk of src/kinds/kubernetes/routes.js), and late
//     for any other one through a cluster; when a stop comes by then, the
//     route is not opened and nothing more is said. A port that another project names, whose route is not open, or that
//     is taken, is skipped. A reason that the route gives is said without a host, an address or a path (hideRoute). A
//     connection whose stream fails with a fixed reason gets a WARN with it, once for each reason of a port within
//     OWNER_FAILED_MS.
//   opened(name): whether that port is open; list(): { name, description, state } of each, for session.json, state up,
//     down or skipped; has(name): whether name is a port of this run.
//   check(): one health round: each open port asks its route (masters.check), and says DOWN or UP when that changed;
//     an answer that a reconnect of the port overtook is passed over.
//   reconnect(name, signal): closes the port, opens its route again (masters.openAgain) and then the port. Gives the
//     messages for ksproxy reconnect: the result line (fwd NAME UP ... or SKIPPED reason) and the end, 0 when the
//     port is open; while a reconnect of it runs already, an error and end 1.
//   closeAll(): closes every port and opens none from then on.
export function ownerPorts(forwards, {
  masters, lifecycle, record, listen = listenOwner, now = Date.now, changed = () => {}, opening, signal: stop = NEVER,
  taken = () => null, gone = (name, route) => masters.goneText(route.host, name) ?? routeGone(name), moved = () => null,
}) {
  const ports = new Map(forwards.map((f) => [f.name, {
    forward: f, state: 'skipped', port: null, up: true, busy: false, said: new Map(), round: 0,
  }]));
  let shut = false;
  const line = (event, name, message) => lifecycle({
    event, kind: OWNER_LABEL, target: name, ...(message === undefined ? {} : { message }),
  });

  // The WARN of a stream of one that failed with reason, unless that reason was said for it within OWNER_FAILED_MS, or
  // the ports are closing.
  const failed = (one, reason) => {
    const at = now();
    const last = one.said.get(reason);
    if (shut || last !== undefined && at - last < OWNER_FAILED_MS) return;
    one.said.set(reason, at);
    line('target_warn', one.forward.name, failedText(reason));
  };

  // The port of one entry: its route, then its listener. Gives null, or the reason it did not open.
  const openOne = async (one, first, stopped) => {
    const { forward } = one;
    const { route } = forward;
    if (!first.ok) return hideRoute(first.error);
    let connect;
    try {
      connect = masters.connector(route, route.expect);
    } catch (err) {
      return hideRoute(err.message);
    }
    const max = route.jumps.length > 0 ? OWNER_JUMP_CONNECTIONS : MAX_LISTENER_CONNECTIONS;
    const ended = (sizes, reason) => {
      record({
        event: 'forward_connection', kind: OWNER_LABEL, target: forward.name, ...sizes,
      });
      if (reason !== null) failed(one, reason);
    };
    try {
      one.port = await listen(forward.localPort, max, connect, ended);
    } catch (err) {
      return `port ${forward.localPort} could not be opened: ${err.code ?? err.message}`;
    }
    if (shut || stopped()) {
      await one.port.close();
      one.port = null;
      return STOPPED;
    }
    one.state = 'up';
    one.up = true;
    return null;
  };

  // The lines of one open: the result, then the warning of an open port.
  const said = (one, reason) => {
    const { name, description, localPort } = one.forward;
    if (reason !== null) {
      one.state = 'skipped';
      line('target_skipped', name, reason);
      changed();
      return `SKIPPED ${reason}`;
    }
    const address = `127.0.0.1:${localPort}`;
    lifecycle({
      event: 'target_up', kind: OWNER_LABEL, target: name, ...(description === '' ? {} : { description }), count: address,
    });
    changed();
    line('target_warn', name, ownerWarning(localPort));
    const warning = moved(one.forward.route);
    if (warning !== null) line('target_warn', name, warning);
    return `UP on ${address}`;
  };

  const openAll = async (stopped) => {
    for (const one of ports.values()) {
      if (stopped() || shut) return;
      const {
        name, description, route, localPort,
      } = one.forward;
      line('target_opening', name, description === '' ? undefined : description);
      const blocked = await taken(localPort);
      // A stop that came while taken was asked: nothing more is said of this port.
      if (stopped() || shut) return;
      if (blocked !== null) {
        said(one, blocked);
        continue;
      }
      const notice = noticeOf({ kind: OWNER_LABEL, name, description }, opening, stop);
      let reason;
      try {
        if (openMayAsk(route, masters)) await notice.now();
        if (stop.aborted) return;
        notice.start();
        reason = await openOne(one, await masters.open(route.host, route), stopped);
      } finally {
        notice.end();
      }
      said(one, reason);
    }
  };

  const check = async () => {
    for (const one of ports.values()) {
      if (shut || one.state === 'skipped' || one.busy) continue;
      const { name, route } = one.forward;
      const { round } = one;
      const up = await masters.check(route.host);
      if (shut || one.round !== round || one.state === 'skipped' || up === one.up) continue;
      one.up = up;
      one.state = up ? 'up' : 'down';
      if (up) line('target_recovered', name, BACK);
      else line('target_down', name, gone(name, route));
      changed();
    }
  };

  const closeOne = async (one) => {
    const { port } = one;
    one.port = null;
    if (port !== null) await port.close();
  };

  // The result text of a reconnect of one port.
  const again = async (one, signal) => {
    line('target_reconnect', one.forward.name, 'the owner asked to connect this port again');
    one.round += 1;
    await closeOne(one);
    one.state = 'skipped';
    changed();
    if (shut || signal.aborted) return `SKIPPED ${STOPPED}`;
    const { route, localPort } = one.forward;
    const blocked = await taken(localPort, true);
    if (shut || signal.aborted) return `SKIPPED ${STOPPED}`;
    if (blocked !== null) return said(one, blocked);
    const first = await masters.openAgain(route.host, route, signal);
    return said(one, await openOne(one, first, () => signal.aborted));
  };

  const reconnect = async (name, signal) => {
    const one = ports.get(name);
    if (one.busy) return [{ error: `${name} is being connected again already` }, { end: 1 }];
    one.busy = true;
    try {
      const text = await again(one, signal);
      return [{ line: `${OWNER_LABEL} ${name} ${text}` }, { end: one.state === 'up' ? 0 : 1 }];
    } finally {
      one.busy = false;
    }
  };

  const closeAll = async () => {
    shut = true;
    await Promise.all([...ports.values()].map(closeOne));
  };

  return {
    openAll,
    check,
    reconnect,
    closeAll,
    has: (name) => ports.has(name),
    opened: (name) => ports.get(name)?.state === 'up',
    count: () => [...ports.values()].filter((one) => one.state !== 'skipped').length,
    list: () => [...ports.values()].map(({ forward, state }) => ({ name: forward.name, description: forward.description, state })),
  };
}
