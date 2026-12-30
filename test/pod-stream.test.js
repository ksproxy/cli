import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import {
  MAX_MESSAGE, PROTOCOL, REASONS, slowReason, apiGet, clientFrame, errorReason, findPod, frameReader, podStream,
} from '../src/kinds/engines/pod-stream.js';
import { channel, clientFrames, startFakeApi } from './fixtures/fake-kube-api.js';

// The stream to a port of a pod over the socket file of a kubectl proxy, against a stand-in for the proxy and the API
// server, with an echo service as the far end of a forwarded port.

const echo = net.createServer((s) => s.pipe(s));
await new Promise((resolve) => echo.listen(0, '127.0.0.1', resolve));
const ECHO = echo.address().port;
after(() => echo.close());

const NS = '/api/v1/namespaces/billing';
const pod = (name, extra = {}) => ({
  metadata: { name },
  spec: { containers: [{ name: 'db', ports: [{ name: 'pg', containerPort: 5432 }] }] },
  status: { phase: 'Running', conditions: [{ type: 'Ready', status: 'True' }] },
  ...extra,
});
const SERVICE = { spec: { selector: { app: 'pg', tier: 'db' }, ports: [{ name: 'db', port: 5432, targetPort: 'pg' }] } };
const LIST = `${NS}/pods?labelSelector=${encodeURIComponent('app=pg,tier=db')}`;
const OBJECTS = {
  [`${NS}/services/postgres`]: [200, SERVICE],
  [LIST]: [200, { items: [pod('postgres-b'), pod('postgres-a')] }],
  [`${NS}/pods/postgres-0`]: [200, pod('postgres-0')],
};
const PLACE = { namespace: 'billing', service: 'postgres', port: 5432 };

const apis = [];
async function api(options = {}) {
  const a = await startFakeApi({ objects: OBJECTS, ports: { 5432: ECHO, 7000: ECHO }, ...options });
  apis.push(a);
  return a;
}
after(() => Promise.all(apis.map((a) => a.close())));

const collect = (stream) => new Promise((resolve) => {
  const parts = [];
  stream.on('data', (d) => parts.push(d));
  stream.on('error', () => {});
  stream.on('close', () => resolve(Buffer.concat(parts)));
});
const until = async (check, ms = 5000) => {
  const end = Date.now() + ms;
  while (!check()) {
    if (Date.now() > end) throw new Error('timed out');
    await new Promise((r) => setTimeout(r, 5));
  }
};
async function roundTrip(stream, data) {
  const parts = [];
  let got = 0;
  stream.on('data', (d) => {
    parts.push(d);
    got += d.length;
  });
  stream.write(data);
  await until(() => got >= data.length, 10000);
  return Buffer.concat(parts);
}

test('findPod: the first ready pod of the selector by name, and the port that the name of the target port gives', async () => {
  const a = await api({
    objects: {
      ...OBJECTS,
      [LIST]: [200, {
        items: [pod('postgres-c'), pod('postgres-b'), pod('postgres-a', { status: { phase: 'Pending' } }),
          pod('postgres-0', { metadata: { name: 'postgres-0', deletionTimestamp: 'x' } }), pod('postgres-d', { status: { phase: 'Running' } }), pod('postgres-1', { status: { phase: 'Running', conditions: [{ type: 'Ready', status: 'False' }] } }), { metadata: {} }, null],
      }],
    },
  });
  assert.deepEqual(await findPod(a.socket, PLACE), { pod: 'postgres-b', port: 5432 });
  assert.deepEqual(a.state.requests, [`GET ${NS}/services/postgres localhost`, `GET ${LIST} localhost`]);
});

test('findPod: a number as target port, none (the port itself), a named pod, and every fixed refusal', async () => {
  const svc = (spec) => ({ [`${NS}/services/postgres`]: [200, { spec }] });
  const base = { selector: { app: 'pg', tier: 'db' } };
  const cases = [
    [{ ...svc({ ...base, ports: [{ port: 5432, targetPort: 6432 }] }) }, { pod: 'postgres-a', port: 6432 }],
    [{ ...svc({ ...base, ports: [{ port: 5432 }] }) }, { pod: 'postgres-a', port: 5432 }],
    [{ ...svc({ type: 'ExternalName', externalName: 'db.example.com' }) }, REASONS.externalName],
    [{ ...svc({ ports: [{ port: 5432 }] }) }, REASONS.noSelector],
    [{ ...svc({ selector: {}, ports: [{ port: 5432 }] }) }, REASONS.noSelector],
    [{ [`${NS}/services/postgres`]: [200, {}] }, REASONS.noSelector],
    [{ [`${NS}/services/postgres`]: [200, null] }, REASONS.noSelector],
    [{ ...svc({ ...base, ports: [{ port: 5433 }, null] }) }, REASONS.noPort],
    [{ ...svc({ ...base }) }, REASONS.noPort],
    [{ ...svc({ ...base, ports: [{ port: 5432, targetPort: 'nope' }] }) }, REASONS.noNamedPort],
    [{ ...svc({ ...base, ports: [{ port: 5432, targetPort: 0 }] }) }, REASONS.noNamedPort],
    [{ [LIST]: [200, { items: [] }] }, REASONS.noPod],
    [{ [LIST]: [200, {}] }, REASONS.noPod],
    [{ [LIST]: [200, null] }, REASONS.noPod],
    [{ [LIST]: [200, { items: [pod('p', { spec: {} })] }], ...svc({ ...base, ports: [{ port: 5432, targetPort: 'pg' }] }) }, REASONS.noNamedPort],
    [{ [LIST]: [200, { items: [pod('p', { spec: { containers: [null, { name: 'x' }, { ports: [null, { name: 'pg' }] }] } })] }] }, REASONS.noNamedPort],
    [{ [`${NS}/services/postgres`]: [403, { message: 'User "system:serviceaccount:billing:none" cannot get' }] }, REASONS.forbidden],
    [{ [`${NS}/services/postgres`]: [401, {}] }, REASONS.login],
    [{ [`${NS}/services/postgres`]: [500, 'getting credentials: exec plugin cannot support interactive mode'] }, REASONS.login],
    [{ [`${NS}/services/postgres`]: [502, '{}'] }, REASONS.answer],
    [{ [`${NS}/services/postgres`]: [200, 'not json'] }, REASONS.answer],
  ];
  for (const [objects, want] of cases) {
    const a = await api({ objects: { ...OBJECTS, [LIST]: [200, { items: [pod('postgres-a')] }], ...objects } });
    if (typeof want === 'string') await assert.rejects(findPod(a.socket, PLACE), { message: want }, JSON.stringify(objects));
    else assert.deepEqual(await findPod(a.socket, PLACE), want);
  }
  const a = await api();
  await assert.rejects(findPod(a.socket, { ...PLACE, service: 'gone' }), { message: REASONS.notFound });
  assert.deepEqual(await findPod(a.socket, { namespace: 'billing', service: 'postgres', pod: 'postgres-0', port: 7000 }), { pod: 'postgres-0', port: 7000 });
  for (const status of [{ phase: 'Pending' }, undefined]) {
    const b = await api({ objects: { [`${NS}/pods/postgres-0`]: [200, pod('postgres-0', { status })] } });
    await assert.rejects(findPod(b.socket, { ...PLACE, pod: 'postgres-0' }), { message: REASONS.podNotRunning });
  }
  const c = await api({ objects: { [`${NS}/pods/postgres-0`]: [200, null] } });
  await assert.rejects(findPod(c.socket, { ...PLACE, pod: 'postgres-0' }), { message: REASONS.podNotRunning });
});

test('apiGet: a proxy that is gone, one that does not answer in time, and an answer that is too large', async () => {
  await assert.rejects(apiGet('/nonexistent/ks/socket', '/api'), { message: REASONS.proxyGone });
  const a = await api({ objects: { '/big': [200, `"${'x'.repeat(MAX_MESSAGE + 10)}"`] } });
  await assert.rejects(apiGet(a.socket, '/big'), { message: REASONS.answer });
  const silent = await new Promise((resolve) => {
    const server = net.createServer(() => {});
    server.listen(`${a.dir}/silent.sock`, () => resolve(server));
  });
  await assert.rejects(apiGet(`${a.dir}/silent.sock`, '/api', 50), { message: slowReason(50) });
  silent.close();
});

test('a stream: bytes both ways, 1 byte, 1 MiB, and what was written before it was up; the port of the pod is asked', async () => {
  for (const mode of ['forward', 'late', 'split', 'ping']) {
    const a = await api({ mode });
    const stream = podStream(a.socket, PLACE);
    let connected = false;
    stream.once('connect', () => {
      connected = true;
    });
    const early = Buffer.from('before-up');
    const back = await roundTrip(stream, early);
    assert.equal(back.toString(), 'before-up', mode);
    assert.ok(connected);
    if (mode === 'forward') {
      const one = await roundTrip(stream, Buffer.from('x'));
      assert.equal(one.subarray(-1).toString(), 'x');
      const big = Buffer.alloc(1024 * 1024, 7);
      big[0] = 1;
      const echoed = await roundTrip(stream, big);
      assert.ok(echoed.subarray(-big.length).equals(big));
    }
    if (mode === 'ping') await until(() => a.state.pongs.length === 1);
    assert.deepEqual(a.state.pongs, mode === 'ping' ? ['hi'] : []);
    assert.equal(a.state.requests.at(-1), `UPGRADE ${NS}/pods/postgres-a/portforward?ports=5432 ${PROTOCOL}`);
    stream.destroy();
    assert.deepEqual(await stream.exited, { reason: null });
    await until(() => a.state.streams[0].closed);
    assert.deepEqual(a.state.closes.map((c) => [...c]), [[0x03, 0xe8]]);
    assert.equal(a.state.unmasked, undefined, 'every frame of the client is masked');
  }
});

test('the end of what is written does not close the stream: what the far end still sends comes back, then the end', async () => {
  const a = await api();
  const stream = podStream(a.socket, PLACE);
  const all = collect(stream);
  let back = '';
  stream.on('data', (d) => { back += d; });
  stream.write('last words');
  stream.end();
  // The echo comes back only after the end was called: the stream still reads, whatever the speed of the machine.
  await until(() => back === 'last words');
  assert.equal(a.state.streams[0].closed, false, 'no close was sent for the end');
  stream.destroy();
  assert.equal((await all).toString(), 'last words');
});

test('the far end closes: the stream ends without an error, and exited has no reason', async () => {
  const quit = net.createServer((s) => s.end('bye'));
  await new Promise((resolve) => quit.listen(0, '127.0.0.1', resolve));
  const a = await api({ ports: { 5432: quit.address().port } });
  const stream = podStream(a.socket, PLACE);
  stream.resume();
  const ended = new Promise((resolve) => stream.once('end', resolve));
  await ended;
  assert.deepEqual(await stream.exited, { reason: null });
  stream.destroy();
  quit.close();
});

test('failures: a fixed reason on the stream and in exited, never the text of the cluster', async () => {
  const cases = [
    ['refused', REASONS.refused],
    ['deny', REASONS.forbidden],
    ['protocol', REASONS.upgrade],
    ['garbage', REASONS.protocol],
    ['plain', REASONS.upgrade],
    ['channel3', REASONS.protocol],
    ['bare', REASONS.refused],
  ];
  for (const [mode, reason] of cases) {
    const a = await api({ mode });
    const stream = podStream(a.socket, PLACE);
    const errors = [];
    stream.on('error', (err) => errors.push(err.message));
    stream.resume();
    const closed = new Promise((resolve) => stream.once('close', resolve));
    assert.deepEqual(await stream.exited, { reason }, mode);
    await closed;
    assert.deepEqual(errors, [reason], mode);
    assert.equal(stream.reason, reason);
  }
  const gone = podStream('/nonexistent/ks/socket', PLACE);
  gone.on('error', () => {});
  assert.deepEqual(await gone.exited, { reason: REASONS.proxyGone });
  const a = await api({ objects: { ...OBJECTS, [`${NS}/pods/postgres-x`]: [200, pod('postgres-x')] } });
  const missing = podStream(a.socket, { ...PLACE, pod: 'postgres-x' });
  missing.on('error', () => {});
  a.setMode('deny');
  assert.deepEqual(await missing.exited, { reason: REASONS.forbidden });
});

test('a find that fails gives its fixed reason; an upgrade that never comes is too slow', async () => {
  const a = await api();
  const thrown = podStream(a.socket, PLACE, {
    find: async () => {
      throw Object.assign(new Error(REASONS.notFound), { fixed: true });
    },
  });
  thrown.on('error', () => {});
  assert.deepEqual(await thrown.exited, { reason: REASONS.notFound });
  const b = await api({ mode: 'silent' });
  const slow = podStream(b.socket, PLACE, { openMs: 100 });
  slow.on('error', () => {});
  assert.deepEqual(await slow.exited, { reason: slowReason(100) });
  assert.equal(slow.reason, slowReason(100));
});

test('destroyed before it is up: nothing is opened, a write waiting is let go, and exited has no reason', async () => {
  const a = await api();
  let release;
  let opened = 0;
  const stream = podStream(a.socket, PLACE, {
    find: () => new Promise((resolve) => {
      release = () => resolve({ pod: 'postgres-a', port: 5432 });
    }),
    open: async () => {
      opened += 1;
      throw new Error('opened after the destroy');
    },
  });
  let written = false;
  stream.write('x', () => {
    written = true;
  });
  await until(() => release !== undefined);
  stream.destroy();
  assert.equal(written, true);
  assert.deepEqual(await stream.exited, { reason: null });
  release();
  // The step after find runs in the microtasks of release: once they ran, it opened nothing, on any machine.
  await new Promise((r) => { setImmediate(r); });
  assert.equal(opened, 0);
  assert.deepEqual(a.state.streams, []);
  // Destroyed while the upgrade is on the way: it is given up, and nothing is left open.
  const late = podStream(a.socket, PLACE, { find: async () => ({ pod: 'postgres-a', port: 5432 }) });
  late.on('error', () => {});
  await until(() => a.state.requests.some((r) => r.startsWith('UPGRADE')));
  late.destroy();
  assert.deepEqual(await late.exited, { reason: null });
});

test('frameReader: a frame in two pieces, a long length, a message in pieces, and every broken frame', () => {
  const read = frameReader();
  const one = channel(0, 'hello');
  assert.deepEqual(read(one.subarray(0, 1)), []);
  assert.deepEqual(read(one.subarray(1, 3)), []);
  assert.deepEqual(read(one.subarray(3)).map((f) => [f.op, f.payload.toString()]), [[2, '\u0000hello']]);
  const mid = channel(0, Buffer.alloc(300, 1));
  assert.deepEqual(read(mid.subarray(0, 3)), []);
  assert.equal(read(mid.subarray(3))[0].payload.length, 301);
  const long = channel(0, Buffer.alloc(70000, 2));
  assert.deepEqual(read(long.subarray(0, 9)), []);
  assert.equal(read(long.subarray(9))[0].payload.length, 70001);
  // A message in pieces: start without FIN, a ping between, then a continuation with FIN.
  const parts = Buffer.concat([Buffer.from([0x02, 2, 0, 65]), Buffer.from([0x89, 0]), Buffer.from([0x80, 1, 66])]);
  assert.deepEqual(read(parts).map((f) => [f.op, [...f.payload]]), [[9, []], [2, [0, 65, 66]]]);
  const broken = [
    Buffer.from([0x82, 0x81, 1, 2, 3, 4, 5]),
    Buffer.from([0x80, 1, 0]),
    Buffer.from([0x09, 0]),
    (() => {
      const b = Buffer.alloc(10);
      b[0] = 0x82;
      b[1] = 127;
      b.writeBigUInt64BE(BigInt(MAX_MESSAGE + 1), 2);
      return b;
    })(),
  ];
  for (const frame of broken) assert.throws(() => frameReader()(frame), { message: REASONS.protocol });
  const pieces = frameReader();
  const half = Buffer.alloc(10);
  half[0] = 0x02;
  half[1] = 127;
  half.writeBigUInt64BE(BigInt(MAX_MESSAGE), 2);
  assert.deepEqual(pieces(Buffer.concat([half, Buffer.alloc(MAX_MESSAGE)])), []);
  assert.throws(() => pieces(Buffer.from([0x80, 1, 0])), { message: REASONS.protocol });
});

test('clientFrame: masked, with each form of the length; errorReason: two fixed texts', () => {
  for (const size of [0, 125, 126, 65535, 65536]) {
    const { frames, rest } = clientFrames(clientFrame(2, Buffer.alloc(size, 9)));
    assert.equal(rest.length, 0);
    assert.equal(frames[0].payload.length, size);
    assert.equal(frames[0].masked, true);
  }
  assert.equal(errorReason('dial tcp4 127.0.0.1:5999: connect: Connection refused'), REASONS.refused);
  assert.equal(errorReason('failed to execute portforward in network namespace'), REASONS.unreachable);
});

test('backpressure: a reader that waits pauses the socket, and nothing is lost', async () => {
  const a = await api();
  const stream = podStream(a.socket, PLACE);
  stream.pause();
  const big = Buffer.alloc(4 * 1024 * 1024, 3);
  big[big.length - 1] = 4;
  stream.write(big);
  await until(() => stream.readableLength >= 16 * 1024);
  await new Promise((r) => setTimeout(r, 100));
  const parts = [];
  let got = 0;
  stream.on('data', (d) => {
    parts.push(d);
    got += d.length;
  });
  stream.resume();
  await until(() => got >= big.length, 10000);
  assert.ok(Buffer.concat(parts).equals(big));
  stream.destroy();
});

test('a far end that stops reading: a write waits for room, and is let go when the socket goes', async () => {
  const a = await api({ mode: 'stall' });
  const stream = podStream(a.socket, PLACE);
  stream.on('error', () => {});
  await new Promise((resolve) => stream.once('connect', resolve));
  let calledBack = 0;
  for (let i = 0; i < 64; i += 1) stream.write(Buffer.alloc(256 * 1024), () => { calledBack += 1; });
  assert.deepEqual(await stream.exited, { reason: null });
  await until(() => calledBack === 64);
  stream.destroy();
});

test('a far end that does not answer the close: the socket is destroyed after the grace time', async () => {
  const a = await api();
  a.state.deaf = true;
  const stream = podStream(a.socket, PLACE);
  await roundTrip(stream, Buffer.from('a'));
  const t0 = Date.now();
  const closed = new Promise((resolve) => stream.once('close', resolve));
  stream.destroy();
  await closed;
  assert.ok(Date.now() - t0 >= 900, 'waited for the grace time');
  assert.equal(a.state.streams[0].closed, true);
});

test('apiGet: a body cut off before its end is the proxy that went away; a server that trickles is too slow', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'ks-cut-'));
  const cut = net.createServer((s) => {
    s.once('data', () => {
      s.write('HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 100\r\n\r\n{"a":');
      setTimeout(() => s.destroy(), 20);
    });
  });
  const sockets = new Set();
  const trickle = net.createServer((s) => {
    sockets.add(s);
    s.once('data', () => {
      s.write('HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 100\r\n\r\n');
      const timer = setInterval(() => s.write(' '), 20);
      s.on('close', () => clearInterval(timer));
      s.on('error', () => {});
    });
  });
  await new Promise((resolve) => cut.listen(path.join(dir, 'cut.sock'), resolve));
  await new Promise((resolve) => trickle.listen(path.join(dir, 'trickle.sock'), resolve));
  try {
    await assert.rejects(apiGet(path.join(dir, 'cut.sock'), '/api', 2000), { message: REASONS.proxyGone });
    const t0 = Date.now();
    await assert.rejects(apiGet(path.join(dir, 'trickle.sock'), '/api', 200), { message: slowReason(200) });
    assert.ok(Date.now() - t0 < 2000);
    const stop = new AbortController();
    const asked = apiGet(path.join(dir, 'trickle.sock'), '/api', 5000, stop.signal);
    stop.abort();
    await assert.rejects(asked, { message: REASONS.proxyGone });
  } finally {
    cut.close();
    for (const s of sockets) s.destroy();
    await new Promise((resolve) => trickle.close(resolve));
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('a close of the server is answered, and a socket it never ends is destroyed after the grace time', async () => {
  const a = await api({ mode: 'closer' });
  a.state.deaf = true;
  const stream = podStream(a.socket, PLACE);
  stream.on('error', () => {});
  const ended = new Promise((resolve) => stream.once('end', resolve));
  stream.resume();
  assert.deepEqual(await stream.exited, { reason: null });
  await ended;
  assert.equal(a.state.streams[0].closed, true);
  stream.destroy();
});

test('an answer 101 whose accept is not the one of the key is refused', async () => {
  const a = await api({ mode: 'badaccept' });
  const stream = podStream(a.socket, PLACE);
  stream.on('error', () => {});
  assert.deepEqual(await stream.exited, { reason: REASONS.upgrade });
});

test('a stream destroyed while its upgrade ends: the socket that comes is destroyed, nothing is sent', async () => {
  let stream;
  const wire = new net.Socket();
  let destroyedWire = false;
  wire.destroy = () => {
    destroyedWire = true;
  };
  stream = podStream('/nowhere', PLACE, {
    find: async () => ({ pod: 'p', port: 1 }),
    open: async () => {
      stream.destroy();
      return { wire, head: Buffer.alloc(0) };
    },
  });
  let connected = false;
  stream.on('connect', () => { connected = true; });
  assert.deepEqual(await stream.exited, { reason: null });
  await new Promise((r) => setImmediate(r));
  assert.equal(destroyedWire, true);
  assert.equal(connected, false);
});

test('frameReader: reserved bits and op codes, a long control frame, a new message inside one in pieces', () => {
  const refused = (bytes) => assert.throws(() => frameReader()(Buffer.from(bytes)), { message: REASONS.protocol });
  refused([0xc2, 0]);
  refused([0x83, 0]);
  refused([0x8b, 0]);
  refused([0x89, 126, 0, 126]);
  refused([0x02, 1, 7, 0x82, 0]);
  // A head that comes a byte at a time is read once it is whole.
  const read = frameReader();
  const frame = [0x82, 126, 0, 200, ...Buffer.alloc(200, 5)];
  let got = [];
  for (const byte of frame) got = got.concat(read(Buffer.from([byte])));
  assert.equal(got.length, 1);
  assert.equal(got[0].payload.length, 200);
});

// A wire of a stream that a test drives: what the server sends is emitted as data, what the client writes is kept, and
// writableLength is what the test sets.
function fakeWire() {
  const wire = new EventEmitter();
  Object.assign(wire, {
    writableLength: 0,
    written: [],
    write(buffer) {
      wire.written.push(buffer);
      return true;
    },
    end(buffer) {
      if (buffer !== undefined) wire.written.push(buffer);
      wire.emit('close');
    },
    destroy() {
      wire.emit('close');
    },
    pause() {},
    resume() {},
  });
  return wire;
}
const pongsOf = (wire) => wire.written.flatMap((b) => clientFrames(b).frames).filter((f) => f.op === 10).map((f) => f.payload.toString());
const ping = (text) => Buffer.concat([Buffer.from([0x89, text.length]), Buffer.from(text)]);

test('pings: only the latest one is answered, and none while more than 64 KiB wait to be sent; at the drain the latest is', { timeout: 10000 }, async () => {
  const wire = fakeWire();
  const stream = podStream('/nowhere', PLACE, {
    find: async () => ({ pod: 'p', port: 1 }),
    open: async () => ({ wire, head: Buffer.alloc(0) }),
  });
  stream.on('error', () => {});
  await new Promise((resolve) => stream.once('connect', resolve));
  wire.emit('data', ping('a'));
  assert.deepEqual(pongsOf(wire), ['a']);
  wire.writableLength = 64 * 1024;
  wire.emit('data', ping('b'));
  assert.deepEqual(pongsOf(wire), ['a', 'b'], 'at the cap itself a pong goes');
  wire.writableLength = 64 * 1024 + 1;
  for (const text of ['c', 'd', 'e']) wire.emit('data', ping(text));
  assert.deepEqual(pongsOf(wire), ['a', 'b']);
  wire.emit('drain');
  assert.deepEqual(pongsOf(wire), ['a', 'b'], 'still over the cap');
  wire.writableLength = 0;
  wire.emit('drain');
  assert.deepEqual(pongsOf(wire), ['a', 'b', 'e']);
  wire.emit('drain');
  assert.deepEqual(pongsOf(wire), ['a', 'b', 'e'], 'each ping once');
  stream.destroy();
  await stream.exited;
});

test('frameReader: a piece of a message over the limit is refused once its head is read, before its body comes', () => {
  const pieces = frameReader();
  const half = Buffer.alloc(10);
  half[0] = 0x02;
  half[1] = 127;
  half.writeBigUInt64BE(BigInt(MAX_MESSAGE - 10), 2);
  assert.deepEqual(pieces(Buffer.concat([half, Buffer.alloc(MAX_MESSAGE - 10)])), []);
  // The head of the next piece says 11 bytes: over the limit, refused with only its 2 bytes held.
  assert.throws(() => pieces(Buffer.from([0x80, 11])), { message: REASONS.protocol });
  const fits = frameReader();
  assert.deepEqual(fits(Buffer.concat([half, Buffer.alloc(MAX_MESSAGE - 10)])), []);
  assert.deepEqual(fits(Buffer.from([0x80, 10])), []);
  assert.equal(fits(Buffer.alloc(10))[0].payload.length, MAX_MESSAGE);
});

test('frameReader: a frame that comes a byte at a time is held in a few buffers, not one for each byte', () => {
  const read = frameReader();
  const body = Buffer.alloc(100000);
  for (let i = 0; i < body.length; i += 1) body[i] = i % 251;
  const frame = channel(0, body);
  let got = [];
  let most = 0;
  for (let i = 0; i < frame.length; i += 1) {
    got = got.concat(read(frame.subarray(i, i + 1)));
    most = Math.max(most, read.buffers());
  }
  assert.ok(most <= 20, `${most} buffers held`);
  assert.equal(got.length, 1);
  assert.ok(got[0].payload.subarray(1).equals(body));
  assert.equal(read.buffers(), 1);
  assert.equal(read.partial(), false);
});

test('frameReader: a message in many small pieces, empty ones too, waits in a few buffers, not one for each piece', () => {
  const empty = Buffer.from([0x00, 0]);
  const one = Buffer.from([0x00, 1, 7]);
  const read = frameReader();
  assert.equal(read.pieces(), 0);
  assert.deepEqual(read(Buffer.from([0x02, 1, 0])), []);
  let most = 0;
  for (let i = 0; i < 20000; i += 1) {
    assert.deepEqual(read(i % 2 === 0 ? empty : one), []);
    most = Math.max(most, read.pieces());
  }
  assert.ok(most <= 40, `${most} pieces held`);
  // The same pieces in one chunk.
  const all = frameReader();
  assert.deepEqual(all(Buffer.concat([Buffer.from([0x02, 1, 0]), ...Array.from({ length: 20000 }, (_, i) => (i % 2 === 0 ? empty : one))])), []);
  assert.ok(all.pieces() <= 40, `${all.pieces()} pieces held`);
  for (const reader of [read, all]) {
    const [message] = reader(Buffer.from([0x80, 1, 7]));
    assert.equal(message.op, 2);
    assert.ok(message.payload.equals(Buffer.concat([Buffer.from([0]), Buffer.alloc(10001, 7)])));
    assert.equal(reader.pieces(), 0);
  }
});

test('a socket that closes in the middle of a frame or of a message in pieces: the reason is a broken protocol', { timeout: 10000 }, async () => {
  for (const cut of [Buffer.from([0x82, 10, 0, 1]), Buffer.from([0x02, 2, 0, 65])]) {
    const wire = fakeWire();
    const stream = podStream('/nowhere', PLACE, {
      find: async () => ({ pod: 'p', port: 1 }),
      open: async () => ({ wire, head: Buffer.alloc(0) }),
    });
    const failed = new Promise((resolve) => stream.once('error', resolve));
    await new Promise((resolve) => stream.once('connect', resolve));
    wire.emit('data', cut);
    wire.emit('close');
    assert.equal((await failed).message, REASONS.protocol);
    assert.deepEqual(await stream.exited, { reason: REASONS.protocol });
  }
  // A close between two frames is the normal end; one that our own destroy causes has no reason either.
  const wire = fakeWire();
  const stream = podStream('/nowhere', PLACE, {
    find: async () => ({ pod: 'p', port: 1 }),
    open: async () => ({ wire, head: Buffer.alloc(0) }),
  });
  const ended = new Promise((resolve) => stream.once('end', resolve));
  stream.resume();
  await new Promise((resolve) => stream.once('connect', resolve));
  wire.emit('data', channel(0, Buffer.from([0, 0])));
  wire.emit('close');
  await ended;
  assert.deepEqual(await stream.exited, { reason: null });
  const own = fakeWire();
  const mine = podStream('/nowhere', PLACE, {
    find: async () => ({ pod: 'p', port: 1 }),
    open: async () => ({ wire: own, head: Buffer.alloc(0) }),
  });
  await new Promise((resolve) => mine.once('connect', resolve));
  own.emit('data', Buffer.from([0x82, 10, 0]));
  mine.destroy();
  assert.deepEqual(await mine.exited, { reason: null });
});
