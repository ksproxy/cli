import test, { after, beforeEach } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import {
  NO_CERTIFICATE_WHY, TUNNEL_STEP_MS, checkRouteSockets, closeTarget, openFirstServers, openTarget, routeText,
  routesOf, tunnelChecked, tunnelGoneText,
} from '../src/start.js';
import { validateInventory } from '../src/inventory.js';
import { openMaster } from '../src/kinds/ssh/master.js';
import { KINDS } from '../src/kinds/index.js';
import { holdTunnel, keepTunnel, tunnelControl } from '../src/tools.js';
import { checkKind } from './kind-contract.js';
import {
  resetSteer, startService, steer, tunnelledKind,
} from './fixtures/kind-tunnelled.js';
import {
  JUMPED, ROUTE, SECRETS, noChildLeft as sharedNoChildLeft, openOf, opening, pidsOf, refused, sshWorld,
} from './tunnel-helpers.js';
import { tempDir } from './temp.js';

const key = (name) => ['KSPROXY', name].join('_');
const STATE_KEY = key('STATE_DIR');
const PORT_KEY = key('FAKE_SSH_STREAM_PORT');
const FAIL_KEY = key('FAKE_SSH_STREAM_FAIL');
const PID_KEY = key('FAKE_SSH_PID_LOG');
const LOG_KEY = key('FAKE_SSH_LOG');
const HOST_FAIL_KEY = key('FAKE_SSH_FAIL_HOST');

const streamKind = tunnelledKind('tvs', 'tvs');
const listenerKind = tunnelledKind('tvl', 'tvl', { listener: true });
const bareKind = tunnelledKind('tvb', 'tvb', { close: false });
KINDS.push(streamKind, listenerKind, bareKind);
const service = await startService();
after(async () => {
  for (const kind of [streamKind, listenerKind, bareKind]) KINDS.splice(KINDS.indexOf(kind), 1);
  await service.close();
});
beforeEach(() => {
  resetSteer();
  service.silent = false;
  service.lines.length = 0;
});

const TARGET = (kind, name = 'a', extra = {}) => ({
  kind: kind.key, name, tokenEnv: 'TVS_TOKEN', description: '', allow: ['read *'], ...extra,
});
const setup = (extra = {}) => sshWorld('ksproxy-tnlo-', { [PORT_KEY]: String(service.port) }, extra);

const pids = (env) => pidsOf(env[PID_KEY]);
const noChildLeft = (env) => sharedNoChildLeft(env[PID_KEY], 'every stream ssh to end', 10);

// A connection to a listener answers PING only while its gate is held; else it is closed at once.
function ping(port) {
  return new Promise((resolve) => {
    const s = net.connect({ port, host: '127.0.0.1' });
    let text = '';
    s.on('data', (c) => {
      text += c;
      if (text.includes('\n')) s.destroy();
    });
    s.on('error', () => {});
    s.on('close', () => resolve(text.trim() || null));
    s.write('PING\n');
  });
}

test('the stand-in kinds meet the contract', () => {
  for (const kind of [streamKind, listenerKind, bareKind]) checkKind(kind, KINDS);
});

test('routeText names the first server and the number of jumps', () => {
  assert.equal(routeText(ROUTE), 'through bastion1');
  assert.equal(routeText(JUMPED), 'through bastion1, then 1 jump');
  assert.equal(routeText({ host: 'web1.example.com', jumps: ['ssh a@b', 'ssh c@d'] }), 'through web1.example.com, then 2 jumps');
  assert.equal(TUNNEL_STEP_MS, 10000);
  assert.equal(tunnelGoneText('web1'), 'the shared connection of its tunnel does not answer: if it stays down, run ksproxy reconnect web1 or ksproxy start again');
});

test('routesOf gives the route of each selected target that has one, in the order start opens them', () => {
  const entry = (name, extra = {}) => ({
    name, tokenEnv: 'TVS_TOKEN', allow: ['read *'], ...extra,
  });
  const inventory = validateInventory({
    tvl: [entry('b', { tunnel: { host: 'bastion2' } })],
    tvs: [entry('a', { tunnel: { host: 'bastion1', jumps: JUMPED.jumps } }), entry('plain')],
  });
  const routes = routesOf(inventory, { ...Object.fromEntries(KINDS.map((k) => [k.key, []])), tvs: inventory.tvs, tvl: inventory.tvl });
  assert.deepEqual([...routes.keys()], ['tvs:a', 'tvl:b']);
  assert.deepEqual(routes.get('tvs:a'), JUMPED);
  const none = routesOf(inventory, { ...Object.fromEntries(KINDS.map((k) => [k.key, []])), tvs: [inventory.tvs[1]] });
  assert.equal(none.size, 0);
});

test('checkRouteSockets checks the socket of every first server before anything opens', () => {
  const { masters } = setup();
  assert.doesNotThrow(() => checkRouteSockets(new Map([['tvs:a', ROUTE]]), masters));
  const long = setup({ [STATE_KEY]: path.join(tempDir('ksproxy-tnlo-'), 'd'.repeat(80)) });
  assert.throws(() => checkRouteSockets(new Map([['tvs:a', ROUTE]]), long.masters), /^Error: socket path too long/);
});

test('openFirstServers opens each first server once, in order, and stops when asked', async () => {
  const { env, masters } = setup();
  const routes = new Map([['tvs:a', ROUTE], ['tvl:b', JUMPED], ['tvs:c', { host: 'bastion2', jumps: [] }]]);
  await openFirstServers(routes, masters, () => false);
  const calls = fs.readFileSync(env[LOG_KEY], 'utf8').trim().split('\n').map((line) => JSON.parse(line));
  const opened = calls.filter((argv) => argv.includes('-M')).map((argv) => argv.at(-1));
  assert.deepEqual(opened, ['bastion1', 'bastion2']);
  const other = setup();
  let asked = 0;
  await openFirstServers(routes, other.masters, () => {
    asked += 1;
    return asked > 1;
  });
  const first = fs.readFileSync(other.env[LOG_KEY], 'utf8').trim().split('\n').map((line) => JSON.parse(line));
  assert.deepEqual(first.filter((argv) => argv.includes('-M')).map((argv) => argv.at(-1)), ['bastion1']);
  await masters.closeAll();
  await other.masters.closeAll();
  // A route through a cluster has no first server that could ask: its way opens with the first target that uses it.
  const hosts = [];
  const CLUSTER = { host: 'kubernetes:k8s-dev', jumps: [], kubernetes: 'k8s-dev' };
  await openFirstServers(new Map([['tvs:a', CLUSTER], ['tvs:b', ROUTE]]), { open: async (host) => hosts.push(host) }, () => false);
  assert.deepEqual(hosts, ['bastion1']);
});

test('a stream kind: the tunnel is { connect }, the trial runs through it, and close leaves no ssh', async () => {
  const s = setup();
  const t = TARGET(streamKind);
  const made = await opening(streamKind, t, ROUTE, s);
  assert.deepEqual(Object.keys(made), ['tunnel']);
  assert.deepEqual(Object.keys(made.tunnel), ['connect']);
  assert.ok(Object.isFrozen(made.tunnel));
  assert.deepEqual(service.lines, ['PING']);
  // The trial saw the entry without the extras of open, its tunnel not enumerable.
  const [trial] = steer.trials;
  assert.deepEqual(trial, { kind: 'tvs', target: t });
  assert.equal(trial.tunnel, made.tunnel);
  assert.equal(JSON.stringify(trial).includes('tunnel'), false);
  const control = tunnelControl({ tunnel: made.tunnel });
  assert.equal(control.host, 'bastion1');
  assert.equal(control.down, false);
  // A stream kind has no gate: holding gives a release that does nothing.
  holdTunnel({ tunnel: made.tunnel })();
  // A stream that is open at close is ended, its ssh with it.
  const open = made.tunnel.connect();
  await new Promise((resolve) => { open.once('connect', resolve); });
  await closeTarget(bareKind, { kind: 'tvb', target: t, tunnel: made.tunnel }, s.env, {});
  assert.equal(open.destroyed, true);
  assert.equal(control.down, true);
  await noChildLeft(s.env);
  await s.masters.closeAll();
});

test('a listener kind: the tunnel is { host, port, hold }, and the listener accepts only while held and not down', async () => {
  const s = setup();
  const made = await opening(listenerKind, TARGET(listenerKind), JUMPED, s);
  assert.deepEqual(Object.keys(made.tunnel), ['host', 'port', 'hold']);
  assert.equal(made.tunnel.host, '127.0.0.1');
  assert.deepEqual(service.lines, ['PING']);
  const entry = { tunnel: made.tunnel };
  assert.equal(await ping(made.tunnel.port), null);
  const release = holdTunnel(entry);
  assert.equal(await ping(made.tunnel.port), 'PONG');
  release();
  assert.equal(await ping(made.tunnel.port), null);
  // The kind's own hold is the same gate.
  const own = made.tunnel.hold();
  assert.equal(await ping(made.tunnel.port), 'PONG');
  own();
  // While down, the gate does not open.
  tunnelControl(entry).down = true;
  const none = holdTunnel(entry);
  assert.equal(await ping(made.tunnel.port), null);
  none();
  await tunnelControl(entry).close();
  assert.equal(await refused(made.tunnel.port), true);
  await noChildLeft(s.env);
  await s.masters.closeAll();
});

test('tunnelControl and holdTunnel of an entry without a tunnel, or of none', () => {
  assert.equal(tunnelControl(undefined), undefined);
  assert.equal(tunnelControl({ kind: 'vault' }), undefined);
  assert.equal(holdTunnel({ kind: 'vault' })(), undefined);
  // A tunnel object that the core did not keep has no state.
  assert.equal(tunnelControl({ tunnel: {} }), undefined);
  const tunnel = {};
  keepTunnel(tunnel, { hold: () => () => 'released' });
  assert.equal(holdTunnel({ tunnel })(), 'released');
});

test('a first server that failed skips the target with the text of ssh, and says that it was the first server, never its host', async () => {
  const s = setup({ [HOST_FAIL_KEY]: 'bastion2' });
  const made = await opening(streamKind, TARGET(streamKind), { host: 'bastion2', jumps: [] }, s);
  assert.deepEqual(made, { skipped: 'ssh exited with code 255', firstFailed: true });
  assert.deepEqual(steer.trials, []);
  await s.masters.closeAll();
});

test('tunnelTo: a refusal, a throw, another shape and a broken address each skip the target, and nothing opens', async () => {
  const s = setup();
  const t = TARGET(streamKind);
  steer.to = () => ({ error: 'a test refusal of this address' });
  assert.deepEqual(await opening(streamKind, t, ROUTE, s), { skipped: 'a test refusal of this address' });
  steer.to = (target, secrets) => {
    throw new Error(`broke with ${secrets.TVS_TOKEN}`);
  };
  assert.deepEqual(await opening(streamKind, t, ROUTE, s), { skipped: 'the address of the service could not be found' });
  for (const shape of [5432, null, undefined, { error: 5 }, ['svc.example.com:5432']]) {
    steer.to = () => shape;
    assert.deepEqual(await opening(streamKind, t, ROUTE, s), { skipped: 'the address of the service could not be found' });
  }
  steer.to = () => '/run/svc.sock';
  assert.deepEqual(await opening(streamKind, t, ROUTE, s), { skipped: 'the service address must be host:port or [IPv6]:port' });
  steer.to = () => '[2001:db8::5]:5432';
  assert.deepEqual(await opening(streamKind, t, JUMPED, s), { skipped: 'an IPv6 service address cannot be used with jumps' });
  assert.deepEqual(steer.trials, []);
  assert.deepEqual(pids(s.env), []);
  await s.masters.closeAll();
});

test('a listener that cannot open skips the target', async () => {
  const s = setup();
  const made = await opening(listenerKind, TARGET(listenerKind), ROUTE, s, { listen: () => Promise.reject(new Error('no room')) });
  assert.deepEqual(made, { skipped: 'the loopback port could not be opened: no room' });
  await s.masters.closeAll();
});

test('a trial whose ssh ended with an error is a failure of the route, with its reason on one line', async () => {
  for (const kind of [streamKind, listenerKind]) {
    const s = setup({ [FAIL_KEY]: '0' });
    const made = await opening(kind, TARGET(kind), ROUTE, s);
    assert.deepEqual(made, { skipped: 'the route failed: channel 0: open failed: connect failed: Connection refused' });
    await noChildLeft(s.env);
    await s.masters.closeAll();
  }
  const s = setup({ [FAIL_KEY]: '400' });
  const made = await opening(streamKind, TARGET(streamKind), ROUTE, s);
  assert.equal(made.skipped.length, 'the route failed: '.length + 300);
  assert.match(made.skipped, /^the route failed: channel 0: open failed: connect failed: Connection refused; x+…$/);
  await s.masters.closeAll();
});

test('a trial whose connection could not be made is a failure of the route', async () => {
  const s = setup();
  steer.onDoctor = async () => {
    fs.rmSync(s.masters.socketFor('bastion1'));
    assert.equal(await s.masters.check('bastion1'), false);
  };
  assert.deepEqual(await opening(streamKind, TARGET(streamKind), ROUTE, s), { skipped: 'the route failed: the shared connection is not open' });
  await s.masters.closeAll();
});

test('a trial that fails with no reason of its route, while the shared connection no longer answers, is a failure of the route', async () => {
  // The stream gave no reason (none was made here), so only a check of the shared connection can tell that the route,
  // not the service, failed. With a way out, and for a client on a server, the route still comes first.
  for (const answer of [{ ok: false, detail: 'no answer to PING' }, { ok: false, detail: 'reason-1', wayOut: 'way-out-1' }]) {
    for (const kind of [streamKind, { ...streamKind, tunnelRuns: true }]) {
      const s = setup();
      const gone = {
        ...kind,
        doctor: async () => {
          fs.rmSync(s.masters.socketFor('bastion1'));
          return answer;
        },
      };
      assert.deepEqual(await opening(gone, TARGET(streamKind), ROUTE, s), { skipped: 'the route failed: the shared connection of its tunnel does not answer' });
      await s.masters.closeAll();
    }
  }
});

test('a new server of a port forward: its failure and a shared connection that no longer answers name the port forward, never the server', async () => {
  // The first server fails: the text of ssh, with no word of the first server, as its line is not one of a tunnel.
  const failing = setup({ [HOST_FAIL_KEY]: 'bastion2' });
  const route = { host: 'bastion2', jumps: [], forward: 'orders' };
  assert.deepEqual(await opening(streamKind, TARGET(streamKind), route, failing), { skipped: 'ssh exited with code 255', firstFailed: true });
  await failing.masters.closeAll();
  // The trial fails with no reason while the shared connection no longer answers.
  const s = setup();
  const gone = {
    ...streamKind,
    doctor: async () => {
      fs.rmSync(s.masters.socketFor('bastion1'));
      return { ok: false, detail: 'no answer to PING' };
    },
  };
  const made = await opening(gone, TARGET(streamKind), { ...ROUTE, forward: 'orders' }, s);
  assert.deepEqual(made, { skipped: 'the route failed: the route of portforward orders does not answer' });
  assert.doesNotMatch(JSON.stringify(made), /bastion/);
  await s.masters.closeAll();
});

test('the check after a failed trial runs once and leaves the shared connection alone: a check that fails once does not stop the next target', async () => {
  service.silent = true;
  const s = setup();
  const once = path.join(s.dir, 'fail-once');
  s.env.KSPROXY_FAKE_SSH_CHECK_FAIL_ONCE = once;
  let asked = 0;
  const masters = { ...s.masters, answers: (host) => { asked += 1; return s.masters.answers(host); } };
  // The first server is open before the check fails once, as the open runs a check of its own.
  assert.equal((await s.masters.open('bastion1')).ok, true);
  fs.writeFileSync(once, 'bastion1');
  assert.deepEqual(await opening(streamKind, TARGET(streamKind), ROUTE, { ...s, masters }), { skipped: 'the route failed: the shared connection of its tunnel does not answer' });
  assert.equal(asked, 1);
  assert.equal(fs.existsSync(once), false);
  // The next target behind the same first server still gets its own trial, which works once the service answers.
  service.silent = false;
  const made = await opening(streamKind, TARGET(streamKind, 'b'), ROUTE, { ...s, masters });
  assert.deepEqual(Object.keys(made), ['tunnel']);
  assert.equal(await s.masters.check('bastion1'), true);
  await tunnelControl({ tunnel: made.tunnel }).close();
  await noChildLeft(s.env);
  await s.masters.closeAll();
});

test('answers of the shared connections: false for a host never opened and after closeAll, else the check, which changes nothing', async () => {
  const s = setup();
  assert.equal(await s.masters.answers('bastion1'), false);
  assert.equal((await s.masters.open('bastion1')).ok, true);
  assert.equal(await s.masters.answers('bastion1'), true);
  fs.rmSync(s.masters.socketFor('bastion1'));
  assert.equal(await s.masters.answers('bastion1'), false);
  fs.writeFileSync(s.masters.socketFor('bastion1'), '');
  assert.equal(await s.masters.answers('bastion1'), true);
  await s.masters.closeAll();
  assert.equal(await s.masters.answers('bastion1'), false);
});

test('a stop during the check of the shared connection after a failed trial says nothing more', async () => {
  const s = setup();
  const controller = new AbortController();
  let tried = false;
  const masters = {
    ...s.masters,
    answers: async (host) => {
      if (tried) controller.abort();
      return s.masters.answers(host);
    },
  };
  const kind = {
    ...streamKind,
    doctor: async () => {
      tried = true;
      return { ok: false, detail: 'no answer to PING' };
    },
  };
  assert.deepEqual(await opening(kind, TARGET(streamKind), ROUTE, { ...s, masters }, { signal: controller.signal }), { late: true });
  await s.masters.closeAll();
});

test('a trial that fails through a route that works is a failure of the service', async () => {
  service.silent = true;
  for (const kind of [streamKind, listenerKind]) {
    const s = setup();
    const made = await opening(kind, TARGET(kind), ROUTE, s);
    assert.deepEqual(made, { skipped: 'the service did not answer through the tunnel: no answer to PING' });
    await noChildLeft(s.env);
    await s.masters.closeAll();
  }
});

test('a doctor hook that throws, gives another shape, or does not finish in time fails the trial', async () => {
  const s = setup();
  const t = TARGET(streamKind);
  const base = { ...streamKind };
  const cases = [
    [async () => { throw new Error('broke'); }, 'the check failed'],
    [async () => ({ ok: 'yes', detail: 'x' }), 'the check failed'],
    [async () => null, 'the check failed'],
    [async () => ({ ok: true }), 'the check failed'],
    [async () => ({ ok: false, detail: 'line one\n  line two' }), 'line one; line two'],
  ];
  for (const [doctor, detail] of cases) {
    const made = await opening({ ...base, doctor }, t, ROUTE, s);
    assert.deepEqual(made, { skipped: `the service did not answer through the tunnel: ${detail}` });
  }
  // The time limit: the step for the first server and for each jump, and one step more.
  let seen = null;
  const slow = {
    ...base,
    doctor: (opened, { timeoutMs, signal }) => {
      seen = timeoutMs;
      return new Promise((resolve) => { signal.addEventListener('abort', () => resolve({ ok: true, detail: 'late' })); });
    },
  };
  assert.deepEqual(await opening(slow, t, JUMPED, s, { stepMs: 10 }), { skipped: 'the service did not answer through the tunnel: the check did not finish within 0.03 seconds' });
  assert.equal(seen, 30);
  // A kind without a doctor hook has no trial.
  const none = { ...base };
  delete none.doctor;
  assert.deepEqual(Object.keys(await opening(none, t, ROUTE, s)), ['tunnel']);
  await s.masters.closeAll();
});

test('a stop during the trial closes the tunnel and gives late, for both kinds', async () => {
  for (const kind of [streamKind, listenerKind]) {
    const s = setup();
    const controller = new AbortController();
    let port = null;
    steer.onDoctor = (opened) => {
      port = opened.tunnel.port ?? null;
      controller.abort();
    };
    const made = await opening(kind, TARGET(kind), ROUTE, s, { signal: controller.signal });
    assert.deepEqual(made, { late: true });
    if (port !== null) assert.equal(await refused(port), true);
    await noChildLeft(s.env);
    await s.masters.closeAll();
  }
  // A stop that came before: the trial ends at once.
  const s = setup();
  const controller = new AbortController();
  controller.abort();
  steer.onDoctor = null;
  assert.deepEqual(await opening(streamKind, TARGET(streamKind), ROUTE, s, { signal: controller.signal }), { late: true });
  await s.masters.closeAll();
});

test('a stop that comes while a failed trial waits for its reason gives late, and nothing is said', async () => {
  const s = setup();
  const controller = new AbortController();
  // The hook leaves a stream that is ending: its end, which the wait for the reason of the route waits for, fires the stop.
  const kind = {
    ...streamKind,
    doctor: async (opened) => {
      const stream = opened.tunnel.connect();
      stream.once('close', () => controller.abort());
      stream.destroy();
      return { ok: false, detail: 'reason-1', wayOut: 'way-out-1' };
    },
  };
  // No check of the shared connection runs once the stop has come.
  let asked = 0;
  const masters = { ...s.masters, answers: (host) => { asked += 1; return s.masters.answers(host); } };
  assert.deepEqual(await opening(kind, TARGET(streamKind), ROUTE, { ...s, masters }, { signal: controller.signal }), { late: true });
  assert.equal(asked, 0);
  await noChildLeft(s.env);
  await s.masters.closeAll();
});

test('a way out counts only when it and the reason are texts that are not empty', async () => {
  const s = setup();
  const t = TARGET(streamKind);
  const silent = 'the service did not answer through the tunnel: ';
  const cases = [
    [{ ok: false, detail: 'reason-1', wayOut: 'way-out-1' }, { skipped: 'reason-1', wayOut: 'way-out-1' }],
    [{ ok: false, detail: 'reason-1', wayOut: '' }, { skipped: `${silent}reason-1` }],
    [{ ok: false, detail: 'reason-1', wayOut: ' \n ' }, { skipped: `${silent}reason-1` }],
    [{ ok: false, detail: 'reason-1', wayOut: 5 }, { skipped: `${silent}reason-1` }],
    [{ ok: false, detail: '', wayOut: 'way-out-1' }, { skipped: silent }],
    [{ ok: false, detail: '  ', wayOut: 'way-out-1' }, { skipped: silent }],
  ];
  for (const [answer, expected] of cases) {
    const made = await opening({ ...streamKind, doctor: async () => answer }, t, ROUTE, s);
    assert.deepEqual(made, expected, JSON.stringify(answer));
  }
  await s.masters.closeAll();
});

test('tunnelChecked: a check sets down, and once the control was closed it stays down whatever a late check says', async () => {
  const s = setup();
  const made = await opening(listenerKind, TARGET(listenerKind), ROUTE, s);
  const control = tunnelControl({ tunnel: made.tunnel });
  assert.equal(control.closed, false);
  assert.equal(tunnelChecked(control, false), true);
  assert.equal(control.down, true);
  assert.equal(tunnelChecked(control, true), false);
  assert.equal(control.down, false);
  // A check that began before the close and ends after it: it passed, but the tunnel is closed.
  const late = control.check();
  await control.close();
  assert.equal(control.closed, true);
  assert.equal(tunnelChecked(control, await late), true);
  assert.equal(control.down, true);
  assert.equal(holdTunnel({ tunnel: made.tunnel })(), undefined);
  assert.equal(await refused(made.tunnel.port), true);
  await noChildLeft(s.env);
  await s.masters.closeAll();
});

test('closeTarget: the kind closes first, then its tunnel, within the limit of each', async () => {
  const s = setup();
  const made = await opening(listenerKind, TARGET(listenerKind), ROUTE, s);
  const order = [];
  const control = tunnelControl({ tunnel: made.tunnel });
  const close = control.close;
  control.close = async () => {
    order.push('tunnel');
    await close();
  };
  const kind = {
    ...listenerKind,
    close: async () => { order.push('kind'); },
  };
  await closeTarget(kind, { kind: 'tvl', target: TARGET(listenerKind), tunnel: made.tunnel }, s.env, { tunnelCloseMs: 2000 });
  assert.deepEqual(order, ['kind', 'tunnel']);
  assert.equal(await refused(made.tunnel.port), true);
  // A tunnel close that does not end is waited for only up to its limit.
  const stuck = {};
  keepTunnel(stuck, { close: () => new Promise(() => {}) });
  const started = Date.now();
  await closeTarget(bareKind, { kind: 'tvb', target: TARGET(bareKind), tunnel: stuck }, s.env, { tunnelCloseMs: 20 });
  assert.ok(Date.now() - started < 2000);
  // Without a tunnel, only the kind.
  await closeTarget(kind, { kind: 'tvl', target: TARGET(listenerKind) }, s.env, {});
  assert.deepEqual(order, ['kind', 'tunnel', 'kind']);
  await s.masters.closeAll();
});

test('openTarget with a tunnel: OPENING names the route, one WARN without a checked certificate, the entry gets the tunnel', async () => {
  const s = setup();
  const t = TARGET(listenerKind);
  const { run, lines, opened, secretsSeen } = openOf(listenerKind, t, s);
  const result = await run;
  assert.deepEqual(lines, [
    'target_opening token from TVS_TOKEN, through bastion1, then 1 jump',
    `target_warn ${NO_CERTIFICATE_WHY}`,
    'target_up',
  ]);
  assert.deepEqual(secretsSeen, [SECRETS]);
  const [entry] = opened;
  assert.equal(result.opened, entry);
  assert.deepEqual(entry, { kind: 'tvl', target: t, opener: 'tvl' });
  assert.equal(entry.tunnel, steer.tunnels.get('a'));
  assert.equal(JSON.stringify(entry).includes(String(entry.tunnel.port)), false);
  assert.deepEqual(Object.keys(entry), ['kind', 'target', 'opener']);
  await closeTarget(listenerKind, entry, s.env, {});
  // A target that checks the certificate has no WARN.
  const checked = openOf(streamKind, TARGET(streamKind, 'c', { description: 'checked' }), s, { route: ROUTE });
  await checked.run;
  assert.deepEqual(checked.lines, ['target_opening token from TVS_TOKEN, through bastion1', 'target_up']);
  await closeTarget(streamKind, checked.opened[0], s.env, {});
  // A kind without the hook does not check one.
  const plain = { ...streamKind };
  delete plain.tunnelChecksCertificate;
  const unchecked = openOf(plain, TARGET(streamKind, 'd', { description: 'checked' }), s, { route: ROUTE });
  await unchecked.run;
  assert.equal(unchecked.lines[1], `target_warn ${NO_CERTIFICATE_WHY}`);
  await closeTarget(plain, unchecked.opened[0], s.env, {});
  await noChildLeft(s.env);
  await s.masters.closeAll();
});

test('openTarget with a tunnel: the gate is held while open runs, and released after', async () => {
  const s = setup();
  const answers = [];
  steer.onOpen = async (target, ctx) => {
    answers.push(await ping(ctx.tunnel.port));
  };
  const { run } = openOf(listenerKind, TARGET(listenerKind), s);
  const { opened } = await run;
  assert.deepEqual(answers, ['PONG']);
  assert.equal(await ping(opened.tunnel.port), null);
  await closeTarget(listenerKind, opened, s.env, {});
  await s.masters.closeAll();
});

test('openTarget with a tunnel: a skip of the tunnel, a failed open, a late open and a throwing open close everything', async () => {
  const s = setup();
  steer.to = () => ({ error: 'refused here' });
  const skipped = openOf(listenerKind, TARGET(listenerKind), s);
  assert.deepEqual(await skipped.run, { skipped: 'refused here' });
  assert.equal(skipped.lines.at(-1), 'target_skipped refused here');
  steer.to = () => 'svc.example.com:5432';

  steer.openResult = { ok: false, error: 'open said no' };
  const failed = openOf(listenerKind, TARGET(listenerKind), s);
  assert.deepEqual(await failed.run, { skipped: 'open said no' });
  assert.equal(await refused(steer.tunnels.get('a').port), true);
  assert.deepEqual(failed.opened, []);

  steer.openResult = null;
  const late = openOf(listenerKind, TARGET(listenerKind), s, { open: async (call) => ({ ...(await call()), ok: false, late: true }) });
  assert.deepEqual(await late.run, { late: true });
  assert.equal(await refused(steer.tunnels.get('a').port), true);

  steer.onOpen = async () => { throw new Error('open broke'); };
  const thrown = openOf(listenerKind, TARGET(listenerKind), s);
  await assert.rejects(thrown.run, /open broke/);
  assert.equal(await refused(steer.tunnels.get('a').port), true);

  // A stop during the trial gives late before open.
  steer.onOpen = null;
  const controller = new AbortController();
  steer.onDoctor = () => controller.abort();
  const stopped = openOf(listenerKind, TARGET(listenerKind, 'e'), s, { signal: controller.signal });
  assert.deepEqual(await stopped.run, { late: true });
  assert.equal(steer.tunnels.has('e'), false);
  await noChildLeft(s.env);
  await s.masters.closeAll();
});

// masters.openAgain: the shared connection of a first server opened again for a reconnect, only when it does not answer.
const MASTER_KEY = key('FAKE_SSH_MASTER_PROCESS');
const FAIL_FILE_KEY = key('FAKE_SSH_FAIL_HOST_FILE');
const EXIT_WAIT_KEY = key('FAKE_SSH_EXIT_WAIT');
const CHECK_HOLD_KEY = key('FAKE_SSH_CHECK_HOLD');
const MASTER_WAIT_KEY = key('FAKE_SSH_MASTER_WAIT');
const CHECK_ONCE_KEY = key('FAKE_SSH_CHECK_FAIL_ONCE');
const CLOSED = { ok: false, error: 'the shared connections are closed' };
// The ssh commands of the shared connections that the fake saw, from count on: master, check or exit, and the host.
const sshSeen = (env, count = 0) => (fs.existsSync(env[LOG_KEY]) ? fs.readFileSync(env[LOG_KEY], 'utf8').trim().split('\n').filter(Boolean) : [])
  .map((line) => JSON.parse(line)).filter((argv) => argv.includes('-M') || argv.includes('-O'))
  .slice(count).map((argv) => `${argv.includes('-M') ? 'master' : argv[argv.indexOf('-O') + 1]} ${argv.at(-1)}`);

test('the log reader gives nothing for a log that is made but still empty', () => {
  const env = { [LOG_KEY]: path.join(tempDir('ksp-logread-'), 'ssh.log') };
  fs.writeFileSync(env[LOG_KEY], '');
  assert.deepEqual(sshSeen(env), []);
  fs.appendFileSync(env[LOG_KEY], `${JSON.stringify(['-M', 'bastion1'])}\n`);
  assert.deepEqual(sshSeen(env), ['master bastion1']);
});
// The pid of the process of a shared connection, from its socket file, or null.
const masterPidOf = (masters, host) => {
  try {
    return Number(fs.readFileSync(masters.socketFor(host), 'utf8')) || null;
  } catch {
    return null;
  }
};
// A world whose shared connections are processes, and whose switches are files of its folder.
function againWorld() {
  const dir = tempDir('ksp-again-');
  const files = {
    fail: path.join(dir, 'fail-host'), exit: path.join(dir, 'exit-wait'), hold: path.join(dir, 'check-hold'),
    master: path.join(dir, 'master-wait'), once: path.join(dir, 'check-once'),
  };
  const s = setup({
    [MASTER_KEY]: '1', [FAIL_FILE_KEY]: files.fail, [EXIT_WAIT_KEY]: files.exit, [CHECK_HOLD_KEY]: files.hold,
    [MASTER_WAIT_KEY]: files.master, [CHECK_ONCE_KEY]: files.once,
  });
  const started = [];
  // Every process of a shared connection seen, so that the test ends each one.
  const seen = () => {
    const pid = masterPidOf(s.masters, 'bastion1');
    if (pid !== null && !started.includes(pid)) started.push(pid);
    return pid;
  };
  const end = async () => {
    await s.masters.closeAll();
    for (const pid of started) {
      try {
        process.kill(pid, 'SIGKILL');
      } catch {
        // gone already
      }
    }
  };
  return {
    ...s, files, seen, started, end,
  };
}
// The pids of the processes whose command line holds the socket path, as ps lists them.
const holding = (socket) => execFileSync('ps', ['-eo', 'pid=,args='], { encoding: 'utf8' }).split('\n')
  .filter((line) => line.includes(`ControlPath=${socket}`) && !line.includes(' -O ')).map((line) => Number(line.trim().split(' ')[0]));
const killMaster = (w) => {
  const pid = w.seen();
  process.kill(pid, 'SIGKILL');
  fs.rmSync(w.masters.socketFor('bastion1'), { force: true });
  return pid;
};
const until = async (check, what) => {
  const end = Date.now() + 10000;
  while (!check()) {
    if (Date.now() > end) throw new Error(`timed out waiting for ${what}`);
    await new Promise((resolve) => { setTimeout(resolve, 10); });
  }
};
const gone = (pid) => {
  try {
    process.kill(pid, 0);
    return false;
  } catch {
    return true;
  }
};

test('masters.openAgain: a connection that answers is kept, with one check and no exit, no new master', { timeout: 30000 }, async () => {
  const w = againWorld();
  try {
    assert.deepEqual(await w.masters.open('bastion1', ROUTE), { ok: true });
    const pid = w.seen();
    const count = sshSeen(w.env).length;
    assert.deepEqual(await w.masters.openAgain('bastion1', ROUTE), { ok: true });
    assert.deepEqual(sshSeen(w.env, count), ['check bastion1']);
    assert.equal(w.seen(), pid);
    assert.equal(gone(pid), false);
    assert.doesNotThrow(() => w.masters.connector(ROUTE, 'svc.example.com:5432')().destroy());
  } finally {
    await w.end();
  }
  await noChildLeft(w.env);
});

test('masters.openAgain: a connection that does not answer is closed by its pid, then opened again with the setting given', { timeout: 30000 }, async () => {
  const w = againWorld();
  try {
    assert.deepEqual(await w.masters.open('bastion1', ROUTE), { ok: true });
    // The socket is gone, but the process of the old connection still runs, as one that hangs.
    const old = w.seen();
    fs.rmSync(w.masters.socketFor('bastion1'));
    assert.equal(await w.masters.check('bastion1'), false);
    assert.throws(() => w.masters.connector(ROUTE, 'svc.example.com:5432')(), /the shared connection is not open/);
    const count = sshSeen(w.env).length;
    const setting = { ...ROUTE, options: ['Port=2222'] };
    assert.deepEqual(await w.masters.openAgain('bastion1', setting), { ok: true });
    // The check, the exit of closeMaster, the exit of openMaster before its own -M, the -M and its check.
    assert.deepEqual(sshSeen(w.env, count), ['check bastion1', 'exit bastion1', 'exit bastion1', 'master bastion1', 'check bastion1']);
    assert.equal(gone(old), true, 'the old process was ended by its pid');
    const fresh = w.seen();
    assert.ok(fresh !== old && !gone(fresh));
    const argv = fs.readFileSync(w.env[LOG_KEY], 'utf8').trim().split('\n').map((line) => JSON.parse(line)).filter((a) => a.includes('-M')).at(-1);
    assert.ok(argv.includes('Port=2222'), 'the -M has the options of the setting');
    // open gives the result of the open again, the connector works, and a check passes.
    assert.deepEqual(await w.masters.open('bastion1', ROUTE), { ok: true });
    assert.doesNotThrow(() => w.masters.connector(ROUTE, 'svc.example.com:5432')().destroy());
    assert.equal(await w.masters.check('bastion1'), true);
  } finally {
    await w.end();
  }
  await noChildLeft(w.env);
});

test('masters.openAgain: two calls at once while the connection is down share one open, and open gives the same', { timeout: 30000 }, async () => {
  const w = againWorld();
  try {
    await w.masters.open('bastion1', ROUTE);
    killMaster(w);
    const count = sshSeen(w.env).length;
    const first = w.masters.openAgain('bastion1', ROUTE);
    const second = w.masters.openAgain('bastion1', ROUTE);
    const third = w.masters.open('bastion1', ROUTE);
    assert.equal(second, first);
    assert.equal(third, first);
    assert.deepEqual(await Promise.all([first, second, third]), [{ ok: true }, { ok: true }, { ok: true }]);
    w.seen();
    assert.deepEqual(sshSeen(w.env, count).filter((e) => e.startsWith('master')), ['master bastion1']);
    // Once that open ended, a call checks again: the new connection answers.
    const later = sshSeen(w.env).length;
    assert.deepEqual(await w.masters.openAgain('bastion1', ROUTE), { ok: true });
    assert.deepEqual(sshSeen(w.env, later), ['check bastion1']);
  } finally {
    await w.end();
  }
});

test('masters.openAgain: a first server that failed is opened, a failure is kept for connector, and nothing closes what never opened', { timeout: 30000 }, async () => {
  const w = againWorld();
  try {
    fs.writeFileSync(w.files.fail, 'bastion1');
    const failed = { ok: false, error: 'ssh exited with code 255' };
    assert.deepEqual(await w.masters.open('bastion1', ROUTE), failed);
    let count = sshSeen(w.env).length;
    assert.deepEqual(await w.masters.openAgain('bastion1', ROUTE), failed);
    // No check and no close of a connection that never opened: the exit is the one of openMaster before its -M.
    assert.deepEqual(sshSeen(w.env, count), ['exit bastion1', 'master bastion1']);
    assert.deepEqual(await w.masters.open('bastion1', ROUTE), failed);
    assert.throws(() => w.masters.connector(ROUTE, 'svc.example.com:5432')(), /^Error: the shared connection is not open$/);
    assert.equal(await w.masters.check('bastion1'), false);
    fs.rmSync(w.files.fail);
    count = sshSeen(w.env).length;
    assert.deepEqual(await w.masters.openAgain('bastion1', ROUTE), { ok: true });
    assert.deepEqual(sshSeen(w.env, count), ['exit bastion1', 'master bastion1', 'check bastion1']);
    w.seen();
    assert.doesNotThrow(() => w.masters.connector(ROUTE, 'svc.example.com:5432')().destroy());
    // A host that was never opened is opened as open opens it.
    assert.deepEqual(await w.masters.openAgain('bastion2', { host: 'bastion2', jumps: [] }), { ok: true });
  } finally {
    await w.end();
  }
  await noChildLeft(w.env);
});

test('masters.openAgain after closeAll opens nothing, for a known host and a new one', { timeout: 30000 }, async () => {
  const w = againWorld();
  await w.masters.open('bastion1', ROUTE);
  w.seen();
  await w.end();
  const count = sshSeen(w.env).length;
  for (const host of ['bastion1', 'bastion9']) {
    assert.deepEqual(await w.masters.openAgain(host, ROUTE), CLOSED, host);
  }
  assert.deepEqual(sshSeen(w.env, count), []);
});

test('masters.openAgain: closeAll during the close of the old connection: nothing new opens, and closeAll waits for it', { timeout: 30000 }, async () => {
  const w = againWorld();
  try {
    await w.masters.open('bastion1', ROUTE);
    const old = killMaster(w);
    fs.writeFileSync(w.files.exit, '');
    const count = sshSeen(w.env).length;
    const again = w.masters.openAgain('bastion1', ROUTE);
    await until(() => sshSeen(w.env, count).includes('exit bastion1'), 'the exit of the old connection');
    let closed = false;
    const all = w.masters.closeAll().then(() => { closed = true; });
    await new Promise((resolve) => { setTimeout(resolve, 100); });
    assert.equal(closed, false, 'closeAll waits for the open again');
    fs.rmSync(w.files.exit);
    assert.deepEqual(await again, CLOSED);
    await all;
    assert.deepEqual(sshSeen(w.env, count).filter((e) => e.startsWith('master')), []);
    assert.equal(gone(old), true);
  } finally {
    fs.rmSync(w.files.exit, { force: true });
    await w.end();
  }
});

test('masters.openAgain: a stop, its signal, during the close of the old connection: nothing new opens', { timeout: 30000 }, async () => {
  const w = againWorld();
  try {
    await w.masters.open('bastion1', ROUTE);
    killMaster(w);
    fs.writeFileSync(w.files.exit, '');
    const count = sshSeen(w.env).length;
    const stop = new AbortController();
    const again = w.masters.openAgain('bastion1', ROUTE, stop.signal);
    await until(() => sshSeen(w.env, count).includes('exit bastion1'), 'the exit of the old connection');
    stop.abort();
    fs.rmSync(w.files.exit);
    assert.deepEqual(await again, CLOSED);
    assert.deepEqual(sshSeen(w.env, count), ['check bastion1', 'exit bastion1']);
    assert.throws(() => w.masters.connector(ROUTE, 'svc.example.com:5432')(), /the shared connection is not open/);
    // A signal that did not fire changes nothing.
    assert.deepEqual(await w.masters.openAgain('bastion1', ROUTE, new AbortController().signal), { ok: true });
    w.seen();
  } finally {
    fs.rmSync(w.files.exit, { force: true });
    await w.end();
  }
});

test('masters.openAgain: closeAll during its check of a connection that answers: the connection is not made open again', { timeout: 30000 }, async () => {
  const w = againWorld();
  try {
    await w.masters.open('bastion1', ROUTE);
    w.seen();
    fs.writeFileSync(w.files.hold, 'hold');
    const again = w.masters.openAgain('bastion1', ROUTE);
    await until(() => fs.readFileSync(w.files.hold, 'utf8') === 'held', 'the check to be held');
    const all = w.masters.closeAll();
    fs.rmSync(w.files.hold);
    assert.deepEqual(await again, CLOSED);
    await all;
    assert.throws(() => w.masters.connector(ROUTE, 'svc.example.com:5432')(), /the shared connection is not open/);
  } finally {
    fs.rmSync(w.files.hold, { force: true });
    await w.end();
  }
});

test('masters.check: a check that began before an open again ended does not undo it', { timeout: 30000 }, async () => {
  const w = againWorld();
  try {
    await w.masters.open('bastion1', ROUTE);
    killMaster(w);
    // A slow check that finds the connection down, and comes back only after the connection was opened again.
    fs.writeFileSync(w.files.hold, 'hold');
    const slow = w.masters.check('bastion1');
    await until(() => fs.readFileSync(w.files.hold, 'utf8') === 'held', 'the check to be held');
    assert.deepEqual(await w.masters.openAgain('bastion1', ROUTE), { ok: true });
    w.seen();
    fs.rmSync(w.files.hold);
    assert.equal(await slow, true, 'the check gives the state the open again left');
    assert.doesNotThrow(() => w.masters.connector(ROUTE, 'svc.example.com:5432')().destroy());
  } finally {
    fs.rmSync(w.files.hold, { force: true });
    await w.end();
  }
  await noChildLeft(w.env);
});

test('closeAll waits for a masters.openAgain whose -M runs, then closes the connection it opened: nothing is left', { timeout: 30000 }, async () => {
  const w = againWorld();
  try {
    await w.masters.open('bastion1', ROUTE);
    killMaster(w);
    fs.writeFileSync(w.files.master, '');
    const count = sshSeen(w.env).length;
    const again = w.masters.openAgain('bastion1', ROUTE);
    await until(() => sshSeen(w.env, count).includes('master bastion1'), 'the -M of the open again');
    let closed = false;
    const all = w.masters.closeAll().then(() => { closed = true; });
    await new Promise((resolve) => { setTimeout(resolve, 200); });
    assert.equal(closed, false, 'closeAll waits for the -M');
    fs.rmSync(w.files.master);
    await again;
    await all;
    assert.equal(closed, true);
    // No process of a shared connection to that socket is left: the one the -M made was closed by closeAll.
    await until(() => holding(w.masters.socketFor('bastion1')).length === 0, 'the connection the -M made to end');
    assert.deepEqual(sshSeen(w.env, count).slice(-1), ['exit bastion1'], 'closeAll closed it last');
    assert.equal(fs.existsSync(w.masters.socketFor('bastion1')), false, 'no socket file is left');
    await until(() => pids(w.env).every(gone), 'every ssh process to end');
  } finally {
    fs.rmSync(w.files.master, { force: true });
    await w.end();
  }
});

test('masters.openAgain: after a health check that failed, a connection that answers is open again at once, with only a check', { timeout: 30000 }, async () => {
  const w = againWorld();
  try {
    await w.masters.open('bastion1', ROUTE);
    w.seen();
    fs.writeFileSync(w.files.once, 'bastion1');
    assert.equal(await w.masters.check('bastion1'), false);
    assert.throws(() => w.masters.connector(ROUTE, 'svc.example.com:5432')(), /the shared connection is not open/);
    const count = sshSeen(w.env).length;
    assert.deepEqual(await w.masters.openAgain('bastion1', ROUTE), { ok: true });
    assert.deepEqual(sshSeen(w.env, count), ['check bastion1']);
    assert.doesNotThrow(() => w.masters.connector(ROUTE, 'svc.example.com:5432')().destroy());
  } finally {
    await w.end();
  }
  await noChildLeft(w.env);
});

test('openMaster with a signal: a stop ends the -M at once, also after the -M ended, and nothing is left; one asked before runs no -M', { timeout: 30000 }, async () => {
  const w = againWorld();
  const socket = w.masters.socketFor('bastion1');
  const STOPPED = { ok: false, error: 'stopped' };
  try {
    // During the -M.
    fs.writeFileSync(w.files.master, '');
    const stop = new AbortController();
    let count = sshSeen(w.env).length;
    const during = openMaster({ socket, host: 'bastion1', signal: stop.signal }, w.env);
    await until(() => sshSeen(w.env, count).includes('master bastion1') && pids(w.env).length > 0, 'the -M');
    const [held] = pids(w.env);
    const from = Date.now();
    stop.abort();
    assert.deepEqual(await during, STOPPED);
    assert.ok(Date.now() - from < 3000);
    assert.equal(gone(held), true, 'the -M was ended');
    fs.rmSync(w.files.master);
    assert.equal(fs.existsSync(socket), false);

    // After the -M made the connection, during its check: the connection is closed again.
    fs.writeFileSync(w.files.hold, 'hold');
    const late = new AbortController();
    count = sshSeen(w.env).length;
    const after = openMaster({ socket, host: 'bastion1', signal: late.signal }, w.env);
    await until(() => fs.readFileSync(w.files.hold, 'utf8') === 'held', 'the check after the -M');
    late.abort();
    fs.rmSync(w.files.hold);
    assert.deepEqual(await after, STOPPED);
    assert.equal(fs.existsSync(socket), false, 'the connection the -M made was closed');
    await until(() => holding(socket).length === 0, 'its process to end');

    // A stop asked before: no -M runs. Only the -O exit of the close that comes first runs: a -M that started, even one
    // killed before it wrote anything, would be followed by the -O check and -O exit of stoppedOpen.
    count = sshSeen(w.env).length;
    assert.deepEqual(await openMaster({ socket, host: 'bastion1', signal: AbortSignal.abort() }, w.env), STOPPED);
    assert.deepEqual(sshSeen(w.env, count), ['exit bastion1']);
  } finally {
    for (const file of [w.files.master, w.files.hold]) fs.rmSync(file, { force: true });
    await w.end();
  }
});

// A tunnel step that fails once the stop signal fired: at the begin of start (and in doctor) it keeps its SKIPPED line,
// as before; only the open of a reconnect is late then, so that nothing of it comes after CLOSING. The shared
// connection here is a stand-in whose open fires the stop and then fails, as an ssh -M that the stop ended.
test('openTarget: a tunnel step that fails after the stop keeps its SKIPPED line at the begin, and is late at a reconnect', async () => {
  const s = setup();
  const failing = (stop) => ({
    open: async () => {
      stop.abort();
      return { ok: false, error: 'the shared connection could not be opened' };
    },
  });
  for (const reconnect of [undefined, true]) {
    const stop = new AbortController();
    const lines = [];
    const result = await openTarget(listenerKind, TARGET(listenerKind), {
      lookup: async () => ({ value: SECRETS.TVS_TOKEN }),
      ports: { used: new Map(), unreadable: null },
      context: {
        env: s.env, signal: stop.signal, say: () => {}, ...(reconnect === undefined ? {} : { reconnect }),
      },
      lifecycle: (entry) => lines.push(`${entry.event} ${entry.message ?? ''}`.trim()),
      open: (call) => call(),
      onOpened: () => assert.fail('nothing opens'),
      tunnel: { route: ROUTE, masters: failing(stop) },
    });
    if (reconnect === undefined) {
      assert.deepEqual(result, { skipped: 'the shared connection could not be opened', firstFailed: true });
      assert.equal(lines.at(-1), 'target_skipped the shared connection could not be opened');
    } else {
      assert.deepEqual(result, { late: true });
      assert.ok(lines.every((line) => !line.startsWith('target_skipped')), lines.join('\n'));
    }
  }
});
