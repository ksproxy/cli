import test from 'node:test';
import assert from 'node:assert/strict';
import { getEventListeners } from 'node:events';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import tls from 'node:tls';
import { fileURLToPath } from 'node:url';
import { openRelay } from '../src/kinds/engines/relay.js';
import { sqlServiceKind } from '../src/kinds/engines/sql-service.js';
import { selfSigned } from './fixtures/self-signed.js';
import { tempDir } from './temp.js';

// The local relay of a kind on sqlServiceKind whose client cannot check a certificate: ksproxy opens the TLS connection
// itself and the client talks in plain text to a loopback port of the call. The stand-in client is the one of
// sql-service-choices.test.js.

const fake = fileURLToPath(new URL('./fixtures/fake-sqlish.js', import.meta.url));
const invoked = [];

const spec = {
  key: 'relayed',
  label: 'rly',
  word: 'relayed',
  noun: 'relayed target',
  countNoun: 'relayed target',
  title: 'Relayed',
  dialect: 'postgres',
  defaultPort: 9042,
  sample: [],
  extraKeys: [],
  extra: () => ({}),
  findings: () => [],
  program: () => fake,
  invocation: (target, statement, { relay, tunnel }) => {
    invoked.push({ relay, tunnel });
    const to = relay ?? { host: target.host, port: target.port };
    return { fixedArgs: ['--host', to.host, '--port', String(to.port)], words: [], input: statement };
  },
  serverOf: () => 'a server',
  serverIn: (stdout) => JSON.parse(stdout).answers[0],
  versionQuery: 'ping 1',
  doctorQuery: 'ping 1',
  relay: (target) => target.tls !== 'prefer',
  notHolding: [],
  printedForms: () => [],
  notes: [],
  tool: { name: 'relayed_query' },
};
const kind = sqlServiceKind(spec);

// A TLS server that answers each line with pong and closes; its port, and how many connections it saw.
async function server(t, { dnsName = 'db.internal', dropFirst = false } = {}) {
  const { cert, key } = selfSigned(dnsName);
  const seen = { connections: 0, names: [] };
  const open = new Set();
  const listening = tls.createServer({ cert, key }, (socket) => {
    seen.connections += 1;
    seen.names.push(socket.servername);
    socket.on('error', () => {});
    if (dropFirst && seen.connections === 1) socket.end();
    else socket.once('data', (data) => socket.end(`pong ${data}`));
  });
  listening.on('tlsClientError', () => {});
  listening.on('connection', (socket) => {
    open.add(socket);
    socket.on('close', () => open.delete(socket));
  });
  await new Promise((resolve) => { listening.listen(0, '127.0.0.1', resolve); });
  t.after(() => {
    for (const socket of open) socket.destroy();
    listening.close();
  });
  const dir = tempDir('ks-relay-ca-');
  const caFile = path.join(dir, 'ca.pem');
  fs.writeFileSync(caFile, cert);
  return {
    port: listening.address().port, caFile, cert, seen,
  };
}

const world = () => {
  const dir = tempDir('ks-relay-');
  return {
    PATH: process.env.PATH, HOME: dir, KSPROXY_STATE_DIR: path.join(dir, 'st'), KSPROXY_CONFIG_DIR: path.join(dir, 'cfg'),
  };
};
const starts = (env) => (fs.existsSync(path.join(env.HOME, 'sqlish-starts.log')) ? 1 : 0);
const target = (extra) => kind.validate({
  name: 'ring', host: 'localhost', database: 'shop', user: 'agent_ro', passwordEnv: 'RING_PASSWORD', allow: ['select ...'], ...extra,
}, 'entry "ring"', { reviewers: [] });
const ctxOf = (env, said = []) => ({
  env, secrets: { RING_PASSWORD: 'secret' }, signal: new AbortController().signal, say: (text) => said.push(text), timeoutMs: 20000, maxBytes: 65536,
});
const perform = (of, env, input = 'ping 1', options = {}) => kind.perform({ ...of, program: fake }, { allowed: true }, {
  ...ctxOf(env), input, opened: {}, ...options,
});
const refused = (port) => new Promise((resolve) => {
  const socket = net.connect(port, '127.0.0.1');
  socket.on('connect', () => { socket.destroy(); resolve(false); });
  socket.on('error', () => resolve(true));
});

test('the client talks to a loopback port of the call, ksproxy checks the certificate, and the port closes with the call', async (t) => {
  const { port, caFile, seen } = await server(t, { dnsName: 'localhost' });
  invoked.length = 0;
  const result = await perform(target({ port, caFile }), world(), 'ping 2');
  assert.equal(result.exitCode, 0, result.stderr);
  const got = JSON.parse(result.stdout);
  assert.deepEqual(got.answers, ['pong ping', 'pong ping']);
  assert.equal(got.host, '127.0.0.1');
  assert.notEqual(got.port, port);
  assert.deepEqual(invoked[0].relay, { host: '127.0.0.1', port: got.port });
  assert.ok(seen.names.length >= 2 && seen.names.every((name) => name === 'localhost'), String(seen.names));
  assert.equal(await refused(got.port), true);
});

test('a certificate that does not verify stops the call before the client starts, and open and doctor say so', async (t) => {
  const { port } = await server(t, { dnsName: 'localhost' });
  const env = world();
  const result = await perform(target({ port, tls: 'verify' }), env);
  assert.equal(result.exitCode, 1);
  assert.equal(result.stdout, '');
  assert.match(result.stderr, /certificate/);
  const said = [];
  const opened = await kind.open(target({ port, tls: 'verify' }), ctxOf(env, said));
  assert.deepEqual(opened, { ok: false, error: 'the server\'s TLS certificate did not verify' });
  assert.match(said[0], /^the certificate was checked against the system's CAs/);
  const checked = await kind.doctor({ target: target({ port, tls: 'verify' }), program: fake }, ctxOf(env));
  assert.equal(checked.detail, 'the server\'s TLS certificate did not verify');
  assert.equal(starts(env), 0);
});

test('the certificate must name the host of the target', async (t) => {
  const { port, caFile } = await server(t, { dnsName: 'other.internal' });
  const env = world();
  const result = await perform(target({ port, caFile }), env);
  assert.equal(result.exitCode, 1);
  assert.match(result.stderr, /certificate/);
  assert.equal(starts(env), 0);
});

test('without a caFile the relay trusts the default CAs of the process, so the extra CAs too', async (t) => {
  const { port, cert } = await server(t, { dnsName: 'localhost' });
  const before = tls.getCACertificates('default');
  tls.setDefaultCACertificates([...before, cert]);
  t.after(() => tls.setDefaultCACertificates(before));
  const result = await perform(target({ port, tls: 'verify' }), world());
  assert.equal(result.exitCode, 0, result.stderr);
});

test('require checks no certificate', async (t) => {
  const { port } = await server(t, { dnsName: 'other.internal' });
  const result = await perform(target({ port, tls: 'require' }), world());
  assert.equal(result.exitCode, 0, result.stderr);
  assert.deepEqual(JSON.parse(result.stdout).answers, ['pong ping']);
});

test('through a tunnel the relay connects to the tunnel and checks the real host', async (t) => {
  const { port, caFile, seen } = await server(t, { dnsName: 'db.internal' });
  invoked.length = 0;
  const tunnel = { host: '127.0.0.1', port };
  const result = await perform(target({ host: 'db.internal', port: 1, caFile }), world(), 'ping 1', { opened: { tunnel } });
  assert.equal(result.exitCode, 0, result.stderr);
  assert.ok(seen.names.length >= 1 && seen.names.every((name) => name === 'db.internal'), String(seen.names));
  assert.deepEqual(invoked[0].tunnel, tunnel);
  assert.notEqual(invoked[0].relay.port, port);
});

test('a host that is an address is checked as one, also through a tunnel', async (t) => {
  const { port, caFile } = await server(t, { dnsName: 'db.internal' });
  const result = await perform(target({ host: '192.0.2.10', port: 1, caFile }), world(), 'ping 1', { opened: { tunnel: { host: '127.0.0.1', port } } });
  assert.equal(result.exitCode, 1);
  assert.match(result.stderr, /192\.0\.2\.10/);
});

test('the question at open and the doctor check go through a relay of their own', async (t) => {
  const { port, caFile } = await server(t, { dnsName: 'localhost' });
  const of = target({ port, caFile });
  const opened = await kind.open(of, ctxOf(world()));
  assert.equal(opened.extras.server, 'pong ping');
  assert.deepEqual(await kind.doctor({ target: of, program: fake }, ctxOf(world())), { ok: true, detail: 'ping 1 answered' });
});

test('each connection of the client is checked too, and nothing is sent to one that does not verify', async (t) => {
  const good = selfSigned('localhost');
  const bad = selfSigned('localhost');
  const received = [];
  const changing = tls.createServer({ ...good }, (socket) => {
    socket.on('error', () => {});
    socket.on('data', (data) => received.push(String(data)));
  });
  changing.on('tlsClientError', () => {});
  // The first connection is the check of the relay; every later one gets a certificate that does not verify.
  let connections = 0;
  changing.prependListener('connection', () => {
    connections += 1;
    if (connections === 2) changing.setSecureContext(bad);
  });
  await new Promise((resolve) => { changing.listen(0, '127.0.0.1', resolve); });
  t.after(() => changing.close());
  const caFile = path.join(tempDir('ks-relay-ca-'), 'ca.pem');
  fs.writeFileSync(caFile, good.cert);
  const result = await perform(target({ port: changing.address().port, caFile }), world());
  assert.equal(result.exitCode, 0, result.stderr);
  assert.doesNotMatch(result.stdout, /pong/);
  assert.deepEqual(received, []);
});

test('a client that opens no connection ends the call as usual', async (t) => {
  const { port, caFile } = await server(t, { dnsName: 'localhost' });
  const result = await perform(target({ port, caFile }), world(), 'ping 0');
  assert.equal(result.exitCode, 0, result.stderr);
});

test('a server that is not there fails the call, and one that never answers ends at the time limit or at a stop', async (t) => {
  const env = world();
  const gone = await perform(target({ port: 1, tls: 'require' }), env);
  assert.equal(gone.exitCode, 1);
  assert.match(gone.stderr, /ECONNREFUSED/);
  const held = new Set();
  const silent = net.createServer((socket) => { held.add(socket); });
  await new Promise((resolve) => { silent.listen(0, '127.0.0.1', resolve); });
  t.after(() => {
    for (const socket of held) socket.destroy();
    silent.close();
  });
  const of = target({ port: silent.address().port, tls: 'require' });
  const slow = await perform(of, env, 'ping 1', { timeoutMs: 300 });
  assert.equal(slow.timedOut, true);
  assert.equal(slow.exitCode, null);
  const stop = new AbortController();
  setTimeout(() => stop.abort(), 300);
  const stopped = await perform(of, env, 'ping 1', { signal: stop.signal });
  assert.equal(stopped.timedOut, true);
  const already = await perform(of, env, 'ping 1', { signal: AbortSignal.abort() });
  assert.equal(already.timedOut, true);
  assert.equal(starts(env), 0);
});

test('a caFile that is gone fails the call', async (t) => {
  const { port } = await server(t);
  const result = await perform(target({ port, caFile: '/no/such/ca.pem' }), world());
  assert.equal(result.exitCode, 1);
  assert.match(result.stderr, /no\/such\/ca\.pem/);
});

test('a run without a signal has a relay too', async (t) => {
  const { port, caFile } = await server(t, { dnsName: 'localhost' });
  const result = await perform(target({ port, caFile }), world(), 'ping 1', { signal: undefined });
  assert.equal(result.exitCode, 0, result.stderr);
});

test('a kind that asks for no relay gets none', async (t) => {
  const { port } = await server(t);
  invoked.length = 0;
  const result = await perform(target({ port, tls: 'prefer' }), world(), 'ping 0');
  assert.equal(result.exitCode, 0, result.stderr);
  assert.equal(invoked[0].relay, undefined);
});

// A server that speaks no TLS: it answers the first bytes of any client in plain text and closes.
async function plainServer(t) {
  const listening = net.createServer((socket) => {
    socket.on('error', () => {});
    socket.once('data', () => socket.end('HTTP/1.1 400 Bad Request\r\n\r\n'));
  });
  await new Promise((resolve) => { listening.listen(0, '127.0.0.1', resolve); });
  t.after(() => listening.close());
  return listening.address().port;
}

test('a server without TLS is named by open, the doctor check and a call, with the way out', async (t) => {
  const port = await plainServer(t);
  for (const tlsMode of ['require', 'verify']) {
    const env = world();
    const of = target({ port, tls: tlsMode });
    const said = [];
    assert.deepEqual(await kind.open(of, ctxOf(env, said)), { ok: false, error: 'the server does not offer TLS' });
    const wayOut = `"tls" is "${tlsMode}", which needs TLS; set "tls" to "prefer" to connect without it`;
    assert.deepEqual(said, [wayOut]);
    assert.deepEqual(await kind.doctor({ target: of, program: fake }, ctxOf(env)), { ok: false, detail: 'the server does not offer TLS', wayOut });
    const result = await perform(of, env);
    assert.equal(result.exitCode, 1);
    assert.equal(result.stderr, `the server does not offer TLS; ${wayOut}`);
    assert.equal(starts(env), 0);
  }
});

test('a server without TLS has no way out to "prefer" where the kind has no such mode', async (t) => {
  const port = await plainServer(t);
  const strict = sqlServiceKind({ ...spec, key: 'strict', tls: { modes: ['verify', 'require'], byDefault: 'require', withCaFile: 'verify' } });
  const of = strict.validate({
    name: 'ring', host: 'localhost', port, database: 'shop', user: 'agent_ro', passwordEnv: 'RING_PASSWORD', allow: ['select ...'],
  }, 'entry "ring"', { reviewers: [] });
  const said = [];
  await strict.open(of, ctxOf(world(), said));
  assert.deepEqual(said, ['"tls" is "require", which needs TLS']);
});

test('through a tunnel the way out of a certificate that does not verify names the portforward entry', async (t) => {
  const { port } = await server(t, { dnsName: 'localhost' });
  const said = [];
  const opened = await kind.open(target({ port, tls: 'verify' }), { ...ctxOf(world(), said), tunnel: { host: '127.0.0.1', port, forward: 'ring-way' } });
  assert.deepEqual(opened, { ok: false, error: 'the server\'s TLS certificate did not verify' });
  assert.match(said[0], /the host in "to" of the port forward "ring-way"/);
});

// A server that takes a connection and says nothing: no handshake ends.
async function silentServer(t) {
  const open = new Set();
  const listening = net.createServer((socket) => { open.add(socket); socket.on('error', () => {}); });
  await new Promise((resolve) => { listening.listen(0, '127.0.0.1', resolve); });
  t.after(() => {
    for (const socket of open) socket.destroy();
    listening.close();
  });
  return listening.address().port;
}

test('a stop ends the handshake at once, not at the time limit', async (t) => {
  const port = await silentServer(t);
  const stop = new AbortController();
  setTimeout(() => stop.abort(), 100);
  const started = Date.now();
  const outcome = await openRelay({
    address: { host: '127.0.0.1', port }, name: 'localhost', checked: false, caFile: null, timeoutMs: 20000, signal: stop.signal,
  });
  assert.deepEqual(outcome, { timedOut: true });
  assert.ok(Date.now() - started < 10000, 'the stop was heard');
});

test('the handshake leaves no listener on the stop signal', async (t) => {
  const { port } = await server(t, { dnsName: 'localhost' });
  const stop = new AbortController();
  const relay = await openRelay({
    address: { host: '127.0.0.1', port }, name: 'localhost', checked: false, caFile: null, timeoutMs: 20000, signal: stop.signal,
  });
  t.after(() => relay.close());
  assert.equal(getEventListeners(stop.signal, 'abort').length, 0);
});

test('without a caFile the certificate may be signed by a CA of the system', async (t) => {
  const { port, cert } = await server(t, { dnsName: 'localhost' });
  t.mock.method(tls, 'getCACertificates', (type) => (type === 'system' ? [cert] : []));
  const relay = await openRelay({
    address: { host: '127.0.0.1', port }, name: 'localhost', checked: true, caFile: null, timeoutMs: 20000,
  });
  t.after(() => relay.close?.());
  assert.equal(relay.error, undefined);
});

// The relay's first connection counts in the time limit of the run: here its handshake takes 2.5 of the 4 seconds, so
// the client that never ends is stopped 1.5 seconds later.
test('the time that the relay takes is taken off the time limit of the client', async (t) => {
  const { cert, key } = selfSigned('localhost');
  const secure = tls.createServer({ cert, key }, (socket) => socket.on('error', () => {}));
  const open = new Set();
  const slow = net.createServer((socket) => {
    open.add(socket);
    socket.on('error', () => {});
    socket.pause();
    setTimeout(() => secure.emit('connection', socket), 2500);
  });
  await new Promise((resolve) => { slow.listen(0, '127.0.0.1', resolve); });
  t.after(() => {
    for (const socket of open) socket.destroy();
    slow.close();
  });
  const started = Date.now();
  const result = await perform(target({ port: slow.address().port, tls: 'require' }), world(), JSON.stringify({ waits: true }), { timeoutMs: 4000 });
  assert.equal(result.timedOut, true);
  const took = Date.now() - started;
  assert.ok(took < 5800, `took ${took} ms`);
});
