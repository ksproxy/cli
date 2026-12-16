import test from 'node:test';
import assert from 'node:assert/strict';
import net from 'node:net';
import { PassThrough } from 'node:stream';
import { portHeld } from '../src/kinds/kubernetes/cluster.js';
import { validateInventory } from '../src/inventory.js';
import {
  OWNER_FAILED_MS, OWNER_JUMP_CONNECTIONS, OWNER_LABEL, listenOwner, ownerForwards, ownerPorts, ownerWarning, portAnswers, portBusy,
  sharedWarning,
} from '../src/owner-ports.js';
import { chooseTargets, chosenNames, routesOf } from '../src/start.js';
import { MAX_LISTENER_CONNECTIONS } from '../src/kinds/engines/tunnel.js';
import { clusterDown } from '../src/kinds/kubernetes/routes.js';

// The ports of the owner: the entries with localPort, their listener on 127.0.0.1, and what start says of them, with
// stand-ins for the routes (masters) and the listener.

const ADMIN = {
  name: 'admin-ui', to: 'db1.example.com:5433', host: 'bastion1', localPort: 15433, description: 'the admin page',
};
const JUMPED = {
  name: 'jump-ui', to: 'db1.example.com:5434', host: 'bastion1', jumps: ['ssh ops@192.0.2.10'], localPort: 15434,
};
const PLAIN = { name: 'billing-pg', to: 'db1.example.com:5432', host: 'bastion1' };
const PG = {
  name: 'billing-db', portforward: 'admin-ui', database: 'billing', user: 'agent_ro', passwordEnv: 'PG_PW', allow: ['select ...'],
};
const ssh = (...entries) => ({ portforwards: { ssh: entries } });
const inventory = validateInventory({ ...ssh(ADMIN, PLAIN, JUMPED), postgres: [PG] });

// Every wait of a socket has its own limit, so that one check that fails never hangs the file.
const LIMIT_MS = 3000;
const within = (promise, what) => {
  let timer;
  const late = new Promise((resolve, reject) => {
    timer = setTimeout(() => reject(new Error(`${what}: no answer within ${LIMIT_MS} ms`)), LIMIT_MS);
  });
  return Promise.race([promise, late]).finally(() => clearTimeout(timer));
};
const freePort = () => new Promise((resolve) => {
  const s = net.createServer();
  s.listen(0, '127.0.0.1', () => {
    const { port } = s.address();
    s.close(() => resolve(port));
  });
});
// A connection to host at port, given to keep (closed by the test's end); it fails at its own limit.
const connectTo = (port, keep, host = '127.0.0.1') => within(new Promise((resolve, reject) => {
  const socket = net.connect(port, host);
  keep(() => socket.destroy());
  socket.once('connect', () => resolve(socket));
  socket.once('error', reject);
}), `a connection to ${host}:${port}`);
const closedOf = (socket) => within(new Promise((resolve) => {
  if (socket.destroyed) resolve();
  else socket.once('close', resolve);
}), 'the close of a connection');
const dataOf = (socket) => within(new Promise((resolve) => {
  socket.once('data', resolve);
}), 'an answer');
// Waits, within its limit, until check() is true: never a fixed pause that a slow machine could outrun.
async function until(check, what) {
  const deadline = Date.now() + LIMIT_MS;
  while (!check()) {
    if (Date.now() > deadline) throw new Error(`${what}: not within ${LIMIT_MS} ms`);
    await new Promise((resolve) => { setTimeout(resolve, 5); });
  }
}
// What a test opened, closed at its end also when a check failed.
const keeper = (t) => (close) => t.after(close);
const bindsAt = (host) => new Promise((resolve) => {
  const s = net.createServer();
  s.once('error', () => resolve(false));
  s.listen(0, host, () => s.close(() => resolve(true)));
});
// A second loopback address that this machine really has: ::1 (macOS, most machines), else 127.0.0.2 (Linux
// without IPv6). With neither the test fails with this text: it is needed for the coverage of the guards.
async function secondLoopback() {
  for (const host of ['::1', '127.0.0.2']) {
    if (await bindsAt(host)) return host;
  }
  throw new Error('this machine has no second loopback address: neither ::1 nor 127.0.0.2 can be bound');
}
// An echo stream: what is written is read back.
const echo = () => new PassThrough();

test('ownerForwards gives the entries with localPort, with their route, never the others', () => {
  const owners = ownerForwards(inventory);
  assert.deepEqual(owners.map((f) => [f.name, f.localPort, f.description]), [
    ['admin-ui', 15433, 'the admin page'], ['jump-ui', 15434, ''],
  ]);
  assert.equal(owners[0].route.host, 'bastion1');
  assert.equal(owners[0].route.expect, 'db1.example.com:5433');
  assert.equal(owners[0].route.forward, 'admin-ui');
  assert.deepEqual(owners[1].route.jumps, ['ssh ops@192.0.2.10']);
  assert.ok(Object.isFrozen(owners[0]));
  assert.equal(ownerWarning(3000), 'port 3000 is open to every program on this machine, also to an agent with a shell. No rule and no log of what is sent.');
  assert.equal(sharedWarning('grafana-ui'), 'while grafana-ui has a localPort, these rules bind no agent with a shell');
});

test('the selection: --all takes the ports of the owner, the flags none, startMany names them, the picker has a group of them', async () => {
  const all = await chooseTargets(inventory, { all: true }, {}, null);
  assert.deepEqual(all.selection.portforward.map((f) => f.name), ['admin-ui', 'jump-ui']);
  assert.deepEqual(chosenNames(null, all.selection).map((n) => n.target), ['billing-db', 'admin-ui', 'jump-ui']);
  const routes = routesOf(inventory, all.selection);
  assert.deepEqual([...routes.keys()], ['postgres:billing-db', 'portforward:admin-ui', 'portforward:jump-ui']);

  const flags = await chooseTargets(inventory, { pg: ['billing-db'] }, {}, null);
  assert.deepEqual(flags.selection.portforward, []);
  const named = await chooseTargets(inventory, { named: { portforward: ['jump-ui'] } }, {}, null);
  assert.deepEqual(named.selection.portforward.map((f) => f.name), ['jump-ui']);
  assert.deepEqual(named.selection.postgres, []);
  const unknown = await chooseTargets(inventory, { named: { portforward: ['nope'] } }, {}, null);
  assert.equal(unknown.error, 'unknown portforward target "nope"; known portforward targets: admin-ui, jump-ui');
  const plain = await chooseTargets(inventory, { named: { portforward: ['billing-pg'] } }, {}, null);
  assert.equal(plain.error, NO_LOCAL_PORT);

  const asked = [];
  const answers = [[0, 1], [0], [1]];
  const pick = async (request) => {
    asked.push([request.title, request.items.map((i) => `${i.label} ${i.hint}`)]);
    return answers.shift();
  };
  const picked = await chooseTargets(inventory, {}, { stdin: { isTTY: true } }, pick);
  assert.deepEqual(asked, [
    ['Which kinds of proxy?', ['postgres 1 postgres target(s)', 'portforward 2 port(s)']],
    ['Which postgres targets?', [asked[1][1][0]]],
    ['Which ports for yourself?', ['admin-ui the admin page', 'jump-ui ']],
  ]);
  assert.ok(!asked[2][1].some((text) => /db1|bastion1|15433/.test(text)), 'the picker never shows the address of a port');
  assert.deepEqual(picked.selection.portforward.map((f) => f.name), ['jump-ui']);
  assert.deepEqual(picked.selection.postgres.map((t) => t.name), ['billing-db']);

  // The description of a port is cleaned and cut as that of a target is: nothing in it can reach the terminal.
  const description = `\u001b[2Jred‮\nline ${'x'.repeat(400)}`;
  const loud = validateInventory(ssh({ ...ADMIN, description }));
  await chooseTargets(loud, {}, { stdin: { isTTY: true } }, async (request) => {
    const [{ hint }] = request.items;
    assert.ok(!/[\u0000-\u001f\u007f-\u009f‮]/.test(hint), JSON.stringify(hint));
    assert.ok(hint.length > 0 && hint.length < 200, hint);
    return [0];
  });

  const cancelled = await chooseTargets(inventory, {}, { stdin: { isTTY: true } }, async () => null);
  assert.deepEqual(cancelled.selection.portforward, []);
  const onlyPorts = validateInventory(ssh(ADMIN));
  const one = await chooseTargets(onlyPorts, {}, { stdin: { isTTY: true } }, async (request) => {
    assert.equal(request.title, 'Which ports for yourself?');
    return [0];
  });
  assert.deepEqual(one.selection.portforward.map((f) => f.name), ['admin-ui']);
});

const NO_LOCAL_PORT = 'portforward "billing-pg" has no localPort, so it opens with the target that uses it';

test('--portforward names ports of the owner: alone no target and no picker, with the flags of the kinds, and with --all as they do', async () => {
  const noPicker = async () => assert.fail('no picker with --portforward');
  const alone = await chooseTargets(inventory, { portforward: ['jump-ui', 'admin-ui'] }, { stdin: { isTTY: true } }, noPicker);
  assert.deepEqual(alone.selection.portforward.map((f) => f.name), ['admin-ui', 'jump-ui']);
  assert.deepEqual(alone.selection.postgres, []);
  const both = await chooseTargets(inventory, { pg: ['billing-db'], portforward: ['admin-ui'] }, {}, noPicker);
  assert.deepEqual(both.selection.postgres.map((t) => t.name), ['billing-db']);
  assert.deepEqual(both.selection.portforward.map((f) => f.name), ['admin-ui']);
  // With --all every name is taken, as with the flags of the kinds: a wrong one is not looked at.
  const all = await chooseTargets(inventory, { all: true, portforward: ['nope'], pg: ['nope'] }, {}, noPicker);
  assert.deepEqual(all.selection.portforward.map((f) => f.name), ['admin-ui', 'jump-ui']);
  // The names of startMany and of doctor come by kind key: the flag is not read then.
  const named = await chooseTargets(inventory, { named: { portforward: ['jump-ui'] }, portforward: ['nope'] }, {}, noPicker);
  assert.deepEqual(named.selection.portforward.map((f) => f.name), ['jump-ui']);
});

test('--portforward refuses a name that is not in the section, and one of an entry without localPort, before anything opens', async () => {
  const unknown = await chooseTargets(inventory, { portforward: ['admin-ui', 'nope'] }, {}, null);
  assert.equal(unknown.error, 'unknown portforward target "nope"; known portforward targets: admin-ui, jump-ui');
  const plain = await chooseTargets(inventory, { pg: ['billing-db'], portforward: ['admin-ui', 'billing-pg'] }, {}, null);
  assert.equal(plain.error, NO_LOCAL_PORT);
  const target = await chooseTargets(inventory, { portforward: ['billing-db'] }, {}, null);
  assert.equal(target.error, 'unknown portforward target "billing-db"; known portforward targets: admin-ui, jump-ui');
  // The first wrong name is said, as given: an unknown one before an entry without localPort, and the other way round.
  const first = await chooseTargets(inventory, { portforward: ['nope', 'billing-pg'] }, {}, null);
  assert.equal(first.error, 'unknown portforward target "nope"; known portforward targets: admin-ui, jump-ui');
  const second = await chooseTargets(inventory, { portforward: ['billing-pg', 'nope'] }, {}, null);
  assert.equal(second.error, NO_LOCAL_PORT);
});

test('without a terminal the text names --portforward when the inventory has an entry with localPort, and only then', async () => {
  const noTerminal = { stdin: { isTTY: false } };
  const withPorts = await chooseTargets(inventory, {}, noTerminal, null);
  assert.equal(withPorts.error, 'no targets selected: use --ssh, --kube, --local, --pg, --portforward or --all when not running in a terminal');
  const without = await chooseTargets(validateInventory({ ...ssh(PLAIN), postgres: [{ ...PG, portforward: 'billing-pg' }] }), {}, noTerminal, null);
  assert.equal(without.error, 'no targets selected: use --ssh, --kube, --local, --pg or --all when not running in a terminal');
});

test('listenOwner: 127.0.0.1 at its port, at most max connections, a connect that throws closes the connection, each end is told', async (t) => {
  const keep = keeper(t);
  const port = await freePort();
  const ended = [];
  let fail = false;
  const listener = await listenOwner(port, 2, () => {
    if (fail) throw new Error('no route');
    return echo();
  }, (sizes) => ended.push(sizes), []);
  keep(() => listener.close());
  const a = await connectTo(port, keep);
  const b = await connectTo(port, keep);
  a.write('PING\n');
  await dataOf(a);
  b.write('x');
  await dataOf(b);
  const third = await connectTo(port, keep);
  await closedOf(third);
  a.end();
  await closedOf(a);
  await until(() => ended.length === 1, 'the end of the first connection');
  assert.equal(ended[0].bytesIn, 5);
  assert.equal(ended[0].bytesOut, 5);
  assert.equal(typeof ended[0].ms, 'number');
  fail = true;
  await assert.rejects(listenOwner(port, 2, echo, () => {}, []), { code: 'EADDRINUSE' });
  const refused = await connectTo(port, keep);
  await closedOf(refused);
  const closing = listener.close();
  assert.equal(listener.close(), closing);
  await within(closing, 'the close of the listener');
  await closedOf(b);
  await assert.rejects(connectTo(port, keep), { code: 'ECONNREFUSED' });
});

test('portAnswers: true when something answers at 127.0.0.1; a try that met itself, as loopback can do at a port of the ephemeral range, is no answer', async (t) => {
  const server = net.createServer((socket) => socket.destroy());
  await within(new Promise((resolve) => {
    server.listen(0, '127.0.0.1', resolve);
  }), 'the listen');
  const { port } = server.address();
  try {
    assert.equal(await within(portAnswers(port), 'the try'), true);
    // A connection to itself has the port it tries as its own port.
    const connect = net.connect;
    t.mock.method(net, 'connect', (...args) => Object.defineProperty(connect.apply(net, args), 'localPort', { get: () => port }));
    assert.equal(await within(portAnswers(port), 'the try'), false);
  } finally {
    await new Promise((resolve) => {
      server.close(resolve);
    });
  }
});

test('listenOwner first binds 127.0.0.1 at the port for a moment: a port that is held is taken, and no connection reaches its program', async (t) => {
  const keep = keeper(t);
  const port = await freePort();
  let asked = 0;
  const other = net.createServer((socket) => {
    asked += 1;
    socket.destroy();
  });
  keep(() => new Promise((resolve) => { other.close(() => resolve()); }));
  await within(new Promise((resolve) => { other.listen(port, '127.0.0.1', resolve); }), 'the listen of the other program');
  assert.equal(await within(portHeld(port), 'the bind'), true);
  await assert.rejects(listenOwner(port, 2, echo, () => {}, []), {
    code: 'EADDRINUSE', message: `listen EADDRINUSE: address already in use 127.0.0.1:${port}`,
  });
  assert.equal(asked, 0);
  // On macOS a program on 0.0.0.0 answers at 127.0.0.1 too, while a bind there works: then only a connection tells.
  // Here the bind is made to work, and the connection finds the program.
  t.mock.method(net, 'createServer', () => ({
    once() {},
    listen(options, listening) { listening(); },
    close(closed) { closed(); },
  }), { times: 1 });
  await assert.rejects(listenOwner(port, 2, echo, () => {}, []), { code: 'EADDRINUSE' });
  // The server may see the connection a moment after its client did.
  await until(() => asked > 0, 'the connection at the other program');
  assert.equal(asked, 1);
});

test('portHeld and portBusy: a free port is neither, and the bind of the check is closed again at once', async () => {
  const port = await freePort();
  assert.equal(await within(portHeld(port), 'the bind'), false);
  assert.equal(await within(portBusy(port), 'the check'), false);
  // The port is free again: a program can listen there.
  const server = net.createServer();
  await within(new Promise((resolve) => { server.listen(port, '127.0.0.1', resolve); }), 'the listen after the check');
  await new Promise((resolve) => { server.close(resolve); });
});

test('listenOwner tells the fixed reason of a stream that failed, a fixed text for any other, and null for one that did not', async (t) => {
  const keep = keeper(t);
  const port = await freePort();
  const ended = [];
  let reason = null;
  const listener = await listenOwner(port, 2, () => {
    const stream = echo();
    if (reason !== null) {
      setImmediate(() => {
        stream.reason = reason;
        stream.destroy(new Error(reason));
      });
    }
    return stream;
  }, (sizes, why) => ended.push(why), []);
  keep(() => listener.close());
  const good = await connectTo(port, keep);
  good.end();
  await closedOf(good);
  await until(() => ended.length === 1, 'the end of the first connection');
  reason = 'the service has no ready pod';
  const bad = await connectTo(port, keep);
  await closedOf(bad);
  await until(() => ended.length === 2, 'the end of the second connection');
  // The text of an ssh that failed may name a host: only a fixed text is told for it.
  reason = 'ssh: connect to host bastion1 port 22: Connection refused';
  const ssh = await connectTo(port, keep);
  await closedOf(ssh);
  await until(() => ended.length === 3, 'the end of the third connection');
  assert.deepEqual(ended, [null, 'the service has no ready pod', 'the stream through ssh failed']);
  await within(listener.close(), 'the close of the listener');
});

test('listenOwner holds the port of each guard address the machine has, closes each connection to it, and passes over one it has not', async (t) => {
  const keep = keeper(t);
  // A second loopback address of this machine, and one that no machine has on its loopback (TEST-NET-1).
  const guard = await secondLoopback();
  const port = await freePort();
  const listener = await listenOwner(port, 2, echo, () => {}, [guard, '192.0.2.1']);
  keep(() => listener.close());
  const plain = await connectTo(port, keep);
  plain.destroy();
  const atGuard = await connectTo(port, keep, guard);
  await closedOf(atGuard);
  await within(listener.close(), 'the close of the listener');
  await assert.rejects(connectTo(port, keep, guard), { code: 'ECONNREFUSED' });

  // A guard address whose port another program holds: refused, and nothing stays open.
  const other = await freePort();
  const squatter = net.createServer();
  keep(() => new Promise((resolve) => { squatter.close(() => resolve()); }));
  await within(new Promise((resolve) => { squatter.listen(other, guard, resolve); }), 'the listen of the squatter');
  await assert.rejects(listenOwner(other, 2, echo, () => {}, [guard]), { code: 'EADDRINUSE' });
  await assert.rejects(connectTo(other, keep), { code: 'ECONNREFUSED' });
});

// Stand-ins for the routes of start: open, openAgain and check give what the test sets; connector gives connect.
function fakeMasters(state = {}) {
  const calls = [];
  return {
    calls,
    state,
    open: async (host, route) => {
      calls.push(['open', host, route.forward]);
      return state.open ?? { ok: true };
    },
    openAgain: async (host, route, signal) => {
      calls.push(['openAgain', host, route.forward, signal.aborted]);
      return state.openAgain ?? { ok: true };
    },
    check: async (host) => {
      calls.push(['check', host]);
      if (state.during !== undefined) await state.during();
      return state.check ?? true;
    },
    connector: (route, to) => {
      calls.push(['connector', route.forward, to]);
      if (state.connector !== undefined) throw new Error(state.connector);
      return echo;
    },
    // As routeMasters: the text of a cluster that is a target, null for an ssh connection.
    goneText: (host) => (host.startsWith('kubernetes:') ? clusterDown(host.slice('kubernetes:'.length)) : null),
  };
}
const fakeListen = (state) => async (port, max, connect, ended) => {
  state.listened.push([port, max]);
  if (state.listenFails) {
    const err = new Error('busy');
    if (state.withCode !== false) err.code = 'EADDRINUSE';
    throw err;
  }
  if (state.during !== undefined) await state.during();
  state.connect = connect;
  state.ended = ended;
  return { close: async () => { state.closed += 1; } };
};
function ports(forwards, masterState = {}, listenState = {}, extra = {}) {
  const lines = [];
  const records = [];
  const masters = fakeMasters(masterState);
  const listen = { listened: [], closed: 0, ...listenState };
  const made = ownerPorts(forwards, {
    masters, lifecycle: (entry) => lines.push(entry), record: (entry) => records.push(entry), listen: fakeListen(listen), ...extra,
  });
  return {
    made, lines, records, masters, listen,
  };
}
const result = (text, end) => [{ line: `fwd admin-ui ${text}` }, { end }];
// Each line as text: its message or, for UP, the description and the count, which the table shows in its last columns.
const texts = (lines) => lines.map((l) => [l.kind, l.target, l.event, l.message, l.description, l.count].filter((part) => part !== undefined).join(' '));

test('ownerPorts: openAll says OPENING, UP and the warning of an open port; at most 2 connections with jumps, 16 without', async () => {
  const owners = ownerForwards(inventory);
  const p = ports(owners);
  await p.made.openAll(() => false);
  assert.deepEqual(texts(p.lines), [
    'fwd admin-ui target_opening the admin page',
    'fwd admin-ui target_up the admin page 127.0.0.1:15433',
    `fwd admin-ui target_warn ${ownerWarning(15433)}`,
    'fwd jump-ui target_opening',
    'fwd jump-ui target_up 127.0.0.1:15434',
    `fwd jump-ui target_warn ${ownerWarning(15434)}`,
  ]);
  // The UP entry has the fields of the one of a target: its count is the last column of the table.
  assert.deepEqual(p.lines[1], {
    event: 'target_up', kind: 'fwd', target: 'admin-ui', description: 'the admin page', count: '127.0.0.1:15433',
  });
  assert.deepEqual(p.lines[4], {
    event: 'target_up', kind: 'fwd', target: 'jump-ui', count: '127.0.0.1:15434',
  });
  assert.equal(OWNER_LABEL, 'fwd');
  assert.deepEqual(p.listen.listened, [[15433, MAX_LISTENER_CONNECTIONS], [15434, OWNER_JUMP_CONNECTIONS]]);
  assert.deepEqual(p.masters.calls.filter((c) => c[0] === 'connector'), [
    ['connector', 'admin-ui', 'db1.example.com:5433'], ['connector', 'jump-ui', 'db1.example.com:5434'],
  ]);
  // A connection that ended is logged with its sizes only.
  p.listen.ended({ ms: 12, bytesIn: 5, bytesOut: 7 });
  assert.deepEqual(p.records, [{
    event: 'forward_connection', kind: 'fwd', target: 'jump-ui', ms: 12, bytesIn: 5, bytesOut: 7,
  }]);
  assert.equal(p.made.has('admin-ui'), true);
  assert.equal(p.made.has('billing-pg'), false);
  assert.equal(p.made.opened('admin-ui'), true);
  assert.equal(p.made.opened(undefined), false);
  assert.equal(p.made.count(), 2);
  assert.deepEqual(p.made.list(), [{ name: 'admin-ui', description: 'the admin page', state: 'up' }, { name: 'jump-ui', description: '', state: 'up' }]);
  await p.made.closeAll();
  assert.equal(p.listen.closed, 2);
  // Nothing opens after closeAll.
  await p.made.openAll(() => false);
  assert.equal(p.listen.listened.length, 2);
});

test('ownerPorts: the OPENING line on the screen comes before a route through ssh opens, late for one through a cluster, and never after the result or a stop', async () => {
  const [admin, cache] = ownerForwards(validateInventory({
    kubernetes: [{
      name: 'k8s-dev', kubeconfig: '/home/me/kubeconfig-dev.yaml', proxyPort: 8011, allow: ['get pods'],
    }],
    portforwards: {
      ssh: [ADMIN],
      kubernetes: [{
        name: 'cache-ui', target: 'k8s-dev', to: 'cache.billing.svc:6379', localPort: 16379, description: 'the cache',
      }],
    },
  }));
  // The lines that a screen gets, each with whether the route was asked to open by then.
  const screen = (forward, ms, extra = {}) => {
    const shown = [];
    const opening = {
      ms, exclusive: (fn) => Promise.resolve().then(fn), show: (entry) => shown.push([entry, made.masters.calls.length > 0]),
    };
    const made = ports([forward], {}, {}, { opening, ...extra });
    return { ...made, shown };
  };
  const row = (target, message) => ({
    event: 'target_opening', kind: 'fwd', target, message,
  });

  // An ssh may ask its own question: the line is there before the route opens, and once only.
  const ssh = screen(admin, 0, { signal: new AbortController().signal });
  await ssh.made.openAll(() => false);
  assert.deepEqual(ssh.shown, [[row('admin-ui', 'the admin page'), false]]);
  // A port without a description: an empty text, as for a target.
  const plain = screen(ownerForwards(inventory)[1], 0);
  await plain.made.openAll(() => false);
  assert.deepEqual(plain.shown, [[row('jump-ui', ''), false]]);

  // Nothing asks on the way through a cluster: a quick open has no line, a slow one gets it while it opens.
  const quick = screen(cache, 600000);
  await quick.made.openAll(() => false);
  assert.deepEqual(quick.shown, []);
  const slow = screen(cache, 1);
  slow.listen.during = () => until(() => slow.shown.length > 0, 'the late OPENING line');
  await slow.made.openAll(() => false);
  assert.deepEqual(slow.shown, [[row('cache-ui', 'the cache'), true]]);
  // A cluster whose proxy opens its own ssh tunnel (masters.asks): that ssh may ask, so the line is there before it.
  const own = screen(cache, 600000);
  own.masters.asks = (host) => host === 'kubernetes:k8s-dev';
  await own.made.openAll(() => false);
  assert.deepEqual(own.shown, [[row('cache-ui', 'the cache'), false]]);
  const notOwn = screen(cache, 600000);
  notOwn.masters.asks = () => false;
  await notOwn.made.openAll(() => false);
  assert.deepEqual(notOwn.shown, []);

  // An open that throws: no line comes after it.
  const thrown = screen(cache, 1);
  thrown.masters.open = async () => {
    throw new Error('boom');
  };
  await assert.rejects(thrown.made.openAll(() => false), /boom/);
  // A stop while the line waits for its turn: no line, the route is not opened, and nothing more is said.
  const stop = new AbortController();
  stop.abort();
  const stopped = screen(admin, 0, { signal: stop.signal });
  await stopped.made.openAll(() => false);
  await new Promise((resolve) => { setTimeout(resolve, 20); });
  assert.deepEqual(thrown.shown, []);
  assert.deepEqual(stopped.shown, []);
  assert.deepEqual(stopped.masters.calls, []);
  assert.deepEqual(texts(stopped.lines), ['fwd admin-ui target_opening the admin page']);
});

test('ownerPorts: a stream that fails says one WARN with its fixed reason; the same reason within a minute is not said again', async () => {
  const [admin] = ownerForwards(inventory);
  let clock = 1000;
  const p = ports([admin], {}, {}, { now: () => clock });
  await p.made.openAll(() => false);
  const warned = () => texts(p.lines).filter((line) => line.includes('a connection failed'));
  const sizes = { ms: 1, bytesIn: 0, bytesOut: 0 };
  p.listen.ended(sizes, null);
  assert.deepEqual(warned(), []);
  p.listen.ended(sizes, 'the service has no ready pod');
  assert.deepEqual(warned(), ['fwd admin-ui target_warn a connection failed: the service has no ready pod']);
  clock += 59999;
  p.listen.ended(sizes, 'the service has no ready pod');
  assert.equal(warned().length, 1, 'not again within a minute');
  p.listen.ended(sizes, 'the pod refused the connection on that port');
  assert.equal(warned().length, 2, 'another reason is said');
  clock += 1;
  p.listen.ended(sizes, 'the service has no ready pod');
  assert.deepEqual(warned().slice(2), ['fwd admin-ui target_warn a connection failed: the service has no ready pod']);
  // Each connection is logged by its sizes alone, also one that failed.
  assert.equal(p.records.length, 5);
  assert.ok(p.records.every((r) => !JSON.stringify(r).includes('pod')));
  assert.equal(OWNER_FAILED_MS, 60000);
  await p.made.closeAll();
  // A stream that ends at the close says nothing.
  p.listen.ended(sizes, 'the cluster broke the stream protocol');
  assert.equal(warned().length, 3);
});

test('ownerPorts: a route that fails, a connector that throws, a port that is taken and a stop skip the port', async () => {
  const [admin] = ownerForwards(inventory);
  const route = ports([admin], { open: { ok: false, error: 'the shared connection could not be opened' } });
  await route.made.openAll(() => false);
  assert.deepEqual(texts(route.lines).slice(1), ['fwd admin-ui target_skipped the shared connection could not be opened']);
  assert.equal(route.made.count(), 0);
  assert.deepEqual(route.made.list(), [{ name: 'admin-ui', description: 'the admin page', state: 'skipped' }]);

  const thrown = ports([admin], { connector: 'its address is not the one of portforward admin-ui' });
  await thrown.made.openAll(() => false);
  assert.deepEqual(texts(thrown.lines).slice(1), ['fwd admin-ui target_skipped its address is not the one of portforward admin-ui']);

  const taken = ports([admin], {}, { listenFails: true });
  await taken.made.openAll(() => false);
  assert.deepEqual(texts(taken.lines).slice(1), ['fwd admin-ui target_skipped port 15433 could not be opened: EADDRINUSE']);
  const odd = ports([admin], {}, { listenFails: true, withCode: false });
  await odd.made.openAll(() => false);
  assert.deepEqual(texts(odd.lines).slice(1), ['fwd admin-ui target_skipped port 15433 could not be opened: busy']);

  const stopped = ports([admin]);
  await stopped.made.openAll(() => true);
  assert.deepEqual(stopped.lines, []);

  // A stop asked while the port opens: it is closed again, and says stopped.
  const asked = ports([admin]);
  let calls = 0;
  // The first two asks are before the open: at the start of the port and after taken.
  await asked.made.openAll(() => {
    calls += 1;
    return calls > 2;
  });
  assert.deepEqual(texts(asked.lines).slice(1), ['fwd admin-ui target_skipped stopped']);
  assert.equal(asked.listen.closed, 1);
  // closeAll while the port opens: the same.
  const late = ports([admin]);
  late.listen.during = () => late.made.closeAll();
  await late.made.openAll(() => false);
  assert.deepEqual(texts(late.lines).slice(1), ['fwd admin-ui target_skipped stopped']);
  assert.equal(late.listen.closed, 1);
});

test('ownerPorts: the health round says DOWN and UP when the route changes, and passes over a skipped or busy port', async () => {
  const owners = ownerForwards(inventory);
  const p = ports(owners);
  await p.made.openAll(() => false);
  p.lines.length = 0;
  await p.made.check();
  assert.deepEqual(p.lines, []);
  p.masters.state.check = false;
  await p.made.check();
  assert.deepEqual(texts(p.lines), [
    'fwd admin-ui target_down its route does not answer: if it stays down, run ksproxy reconnect admin-ui or ksproxy start again',
    'fwd jump-ui target_down its route does not answer: if it stays down, run ksproxy reconnect jump-ui or ksproxy start again',
  ]);
  assert.deepEqual(p.made.list().map((one) => one.state), ['down', 'down']);
  p.lines.length = 0;
  p.masters.state.check = true;
  await p.made.check();
  assert.deepEqual(texts(p.lines), ['fwd admin-ui target_recovered its route answers again', 'fwd jump-ui target_recovered its route answers again']);
  // A stop during a check: no line.
  p.lines.length = 0;
  p.masters.state.check = false;
  p.masters.state.during = () => { p.made.closeAll(); };
  await p.made.check();
  assert.deepEqual(p.lines, []);
  await p.made.check();
  assert.deepEqual(p.lines, []);

  // A cluster's port: the text of its cluster; a skipped port is never asked.
  const cluster = validateInventory({
    kubernetes: [{
      name: 'k8s-dev', kubeconfig: '/home/me/.kube/dev.yaml', proxyPort: 8011, allow: ['get pods'],
    }],
    portforwards: {
      kubernetes: [{
        name: 'cache-ui', target: 'k8s-dev', to: 'cache.billing.svc:6379', localPort: 16379,
      }],
      ssh: [{ ...ADMIN, localPort: 15435 }],
    },
  });
  const c = ports(ownerForwards(cluster), {}, {});
  await c.made.openAll(() => false);
  c.masters.state.open = { ok: false, error: 'no' };
  c.lines.length = 0;
  c.masters.state.check = false;
  await c.made.check();
  // The ssh port forwards come first, then those through a cluster.
  assert.deepEqual(texts(c.lines), [
    'fwd admin-ui target_down its route does not answer: if it stays down, run ksproxy reconnect admin-ui or ksproxy start again',
    'fwd cache-ui target_down its cluster k8s-dev is down: run ksproxy reconnect k8s-dev',
  ]);
  // A reconnect that fails while a check waits: the check says nothing of the port it skipped.
  const raced = ports([owners[0]]);
  await raced.made.openAll(() => false);
  raced.masters.state.openAgain = { ok: false, error: 'no' };
  raced.masters.state.check = false;
  raced.masters.state.during = async () => {
    delete raced.masters.state.during;
    await raced.made.reconnect('admin-ui', new AbortController().signal);
  };
  raced.lines.length = 0;
  await raced.made.check();
  assert.deepEqual(texts(raced.lines).map((t) => t.split(' ')[2]), ['target_reconnect', 'target_skipped']);
  assert.equal(raced.made.opened('admin-ui'), false);
  const skipped = ports([owners[0]], { open: { ok: false, error: 'no' } });
  await skipped.made.openAll(() => false);
  await skipped.made.check();
  assert.equal(skipped.masters.calls.some((call) => call[0] === 'check'), false);
});

test('ownerPorts: each change of the state of a port is told to changed, as its line is said, so session.json can match the screen', async () => {
  const owners = ownerForwards(inventory);
  const states = [];
  const p = ports(owners, {}, {}, { changed: () => states.push(p.made.list().map((one) => one.state).join(',')) });
  await p.made.openAll(() => false);
  assert.deepEqual(states, ['up,skipped', 'up,up']);
  p.masters.state.check = false;
  await p.made.check();
  assert.deepEqual(states.slice(2), ['down,up', 'down,down']);
  await p.made.check();
  assert.equal(states.length, 4, 'no change, nothing told');
  p.masters.state.check = true;
  await p.made.check();
  assert.deepEqual(states.slice(4), ['up,down', 'up,up']);
  const signal = new AbortController().signal;
  // A reconnect closes the port first: it is skipped until it is open again.
  await p.made.reconnect('admin-ui', signal);
  assert.deepEqual(states.slice(6), ['skipped,up', 'up,up']);
  p.masters.state.openAgain = { ok: false, error: 'no' };
  await p.made.reconnect('admin-ui', signal);
  assert.deepEqual(states.slice(8), ['skipped,up', 'skipped,up']);

  // A check whose answer came before a reconnect that opened the port again says nothing of it: the answer is old.
  const raced = ports([owners[0]]);
  await raced.made.openAll(() => false);
  raced.masters.state.check = false;
  raced.masters.state.during = async () => {
    delete raced.masters.state.during;
    await raced.made.reconnect('admin-ui', signal);
  };
  raced.lines.length = 0;
  await raced.made.check();
  assert.deepEqual(texts(raced.lines).map((t) => t.split(' ')[2]), ['target_reconnect', 'target_up', 'target_warn']);
  assert.deepEqual(raced.made.list(), [{ name: 'admin-ui', description: 'the admin page', state: 'up' }]);
  await p.made.closeAll();
  await raced.made.closeAll();
});

test('ownerPorts: a stop that comes while taken is asked, at the open or at a reconnect, says nothing more of the port', async () => {
  const [admin] = ownerForwards(inventory);
  const reason = 'port 15433 could not be opened: EADDRINUSE';
  let stopped = false;
  const first = ports([admin], {}, {}, {
    taken: async () => {
      stopped = true;
      return reason;
    },
  });
  await first.made.openAll(() => stopped);
  assert.deepEqual(first.lines.map((l) => l.event), ['target_opening']);
  assert.deepEqual(first.masters.calls, []);
  assert.deepEqual(first.listen.listened, []);
  const controller = new AbortController();
  const again = ports([admin], {}, {}, {
    taken: async (port, asked) => {
      if (asked !== true) return null;
      controller.abort();
      return reason;
    },
  });
  await again.made.openAll(() => false);
  again.lines.length = 0;
  assert.deepEqual(await again.made.reconnect('admin-ui', controller.signal), result('SKIPPED stopped', 1));
  assert.deepEqual(texts(again.lines), ['fwd admin-ui target_reconnect the owner asked to connect this port again']);
  assert.equal(again.masters.calls.some((c) => c[0] === 'openAgain'), false);
  await again.made.closeAll();
});

test('ownerPorts: a port that another project names by the time of a reconnect is SKIPPED with that reason, and its route is not opened again', async () => {
  const [admin] = ownerForwards(inventory);
  let reason = null;
  const asked = [];
  const p = ports([admin], {}, {}, {
    taken: (port, again) => {
      asked.push([port, again]);
      return port === 15433 ? reason : null;
    },
  });
  await p.made.openAll(() => false);
  assert.equal(p.made.opened('admin-ui'), true);
  reason = 'port 15433 is also used by project ops; give each project its own port';
  p.lines.length = 0;
  assert.deepEqual(await p.made.reconnect('admin-ui', new AbortController().signal), result(`SKIPPED ${reason}`, 1));
  assert.deepEqual(texts(p.lines), [
    'fwd admin-ui target_reconnect the owner asked to connect this port again',
    `fwd admin-ui target_skipped ${reason}`,
  ]);
  assert.equal(p.masters.calls.some((c) => c[0] === 'openAgain'), false);
  assert.equal(p.made.opened('admin-ui'), false);
  assert.equal(p.listen.closed, 1);
  // The open asks once, the reconnect again: then the caller reads the ports of the other files anew.
  assert.deepEqual(asked, [[15433, undefined], [15433, true]]);
  await p.made.closeAll();
});

test('ownerPorts: a reconnect closes the port, opens its route again and the port; one at a time; a stop says stopped', async () => {
  const [admin] = ownerForwards(inventory);
  const p = ports([admin]);
  await p.made.openAll(() => false);
  p.lines.length = 0;
  const signal = new AbortController().signal;
  assert.deepEqual(await p.made.reconnect('admin-ui', signal), result('UP on 127.0.0.1:15433', 0));
  assert.deepEqual(texts(p.lines), [
    'fwd admin-ui target_reconnect the owner asked to connect this port again',
    'fwd admin-ui target_up the admin page 127.0.0.1:15433',
    `fwd admin-ui target_warn ${ownerWarning(15433)}`,
  ]);
  assert.equal(p.listen.closed, 1);
  assert.deepEqual(p.masters.calls.find((c) => c[0] === 'openAgain'), ['openAgain', 'bastion1', 'admin-ui', false]);

  // A reconnect while one runs: null; a check passes over the busy port.
  let release;
  p.listen.during = () => new Promise((resolve) => { release = resolve; });
  const first = p.made.reconnect('admin-ui', signal);
  await new Promise((resolve) => { setImmediate(resolve); });
  assert.deepEqual(await p.made.reconnect('admin-ui', signal), [{ error: 'admin-ui is being connected again already' }, { end: 1 }]);
  p.masters.state.check = false;
  const checks = p.masters.calls.filter((c) => c[0] === 'check').length;
  await p.made.check();
  assert.equal(p.masters.calls.filter((c) => c[0] === 'check').length, checks);
  release();
  assert.deepEqual(await first, result('UP on 127.0.0.1:15433', 0));
  delete p.listen.during;

  // A route that does not open again: SKIPPED with its reason, and the port stays closed.
  p.masters.state.openAgain = { ok: false, error: 'the shared connection could not be opened' };
  assert.deepEqual(await p.made.reconnect('admin-ui', signal), result('SKIPPED the shared connection could not be opened', 1));
  assert.equal(p.made.opened('admin-ui'), false);
  // A reconnect of a port that is not open closes nothing.
  const closed = p.listen.closed;
  delete p.masters.state.openAgain;
  const stop = new AbortController();
  stop.abort();
  assert.deepEqual(await p.made.reconnect('admin-ui', stop.signal), result('SKIPPED stopped', 1));
  assert.equal(p.listen.closed, closed);
  await p.made.closeAll();
  assert.deepEqual(await p.made.reconnect('admin-ui', signal), result('SKIPPED stopped', 1));
});
