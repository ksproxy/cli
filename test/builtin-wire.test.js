import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { Duplex } from 'node:stream';
import tls from 'node:tls';
import {
  LOGIN_MS, MAX_CHUNKS, MAX_READ, Wire, WireError, tlsOptions, useTls,
} from '../src/kinds/engines/wire.js';
import { caSigned } from './fixtures/self-signed.js';

// The shared connection of the built-in clients, against small servers on the loopback address. No protocol here:
// the servers send and take plain bytes, and a test drives the connection as an engine would.

const servers = [];
after(async () => {
  for (const server of servers) {
    for (const socket of server.sockets) socket.destroy();
    await new Promise((resolve) => { server.close(resolve); });
  }
});

// A server that calls onSocket for each connection; its port, and its sockets for the clean-up.
async function plainServer(onSocket) {
  const server = net.createServer((socket) => {
    server.sockets.add(socket);
    socket.on('error', () => {});
    onSocket(socket);
  });
  server.sockets = new Set();
  servers.push(server);
  await new Promise((resolve) => { server.listen(0, '127.0.0.1', resolve); });
  return server.address().port;
}

// A port where nothing listens.
async function closedPort() {
  const server = net.createServer();
  await new Promise((resolve) => { server.listen(0, '127.0.0.1', resolve); });
  const { port } = server.address();
  await new Promise((resolve) => { server.close(resolve); });
  return port;
}

// A server that speaks TLS at once with the key and certificate given; before(socket) runs first and may write plain
// bytes.
async function tlsServer({ cert, key }, { before = () => {}, onSecure = () => {} } = {}) {
  return plainServer((socket) => {
    before(socket);
    const secure = new tls.TLSSocket(socket, { isServer: true, cert, key });
    secure.on('error', () => {});
    secure.on('secure', () => onSecure(secure));
  });
}

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ksproxy-wire-'));
after(() => fs.rmSync(tmp, { recursive: true, force: true }));
const named = caSigned('db1.example.com');
const byIp = caSigned('127.0.0.1');
const caFile = path.join(tmp, 'ca.pem');
fs.writeFileSync(caFile, named.caCert);
const ipCaFile = path.join(tmp, 'ip-ca.pem');
fs.writeFileSync(ipCaFile, byIp.caCert);

// Waits until check() is true, at most 5 seconds.
async function waitFor(check) {
  const until = Date.now() + 5000;
  while (!check()) {
    if (Date.now() > until) throw new Error('waited in vain');
    await new Promise((resolve) => { setTimeout(resolve, 5); });
  }
}

const request = (fields) => ({
  host: '127.0.0.1', name: 'db1.example.com', tls: 'verify', caFile, ...fields,
});

const failsWith = async (promise, message, extra = {}) => {
  await assert.rejects(promise, (err) => {
    assert.ok(err instanceof WireError, `not a WireError: ${err}`);
    assert.equal(err.message, message);
    for (const [key, value] of Object.entries(extra)) assert.equal(err[key], value);
    return true;
  });
};

// Opens a wire to port and changes it to TLS with the request given.
async function upgraded(port, fields, options = {}) {
  const wire = await Wire.open({ host: '127.0.0.1', port, limitMs: options.limitMs ?? 2000 });
  try {
    await wire.startTls(request(fields));
  } catch (err) {
    wire.close();
    throw err;
  }
  return wire;
}

test('the limit to connect and log in is 10 seconds, and a read takes at most 16 MiB at once', () => {
  assert.equal(LOGIN_MS, 10000);
  assert.equal(MAX_READ, 16 * 1024 * 1024);
});

test('read gives exactly the bytes asked for, across chunks and from bytes that came before the read', async () => {
  const port = await plainServer((socket) => {
    socket.write('ab');
    setTimeout(() => socket.write('cdefg'), 20);
    setTimeout(() => socket.end('h'), 40);
  });
  const wire = await Wire.open({ host: '127.0.0.1', port, limitMs: 2000 });
  assert.deepEqual(await wire.read(3), Buffer.from('abc'));
  assert.deepEqual(await wire.read(0), Buffer.alloc(0));
  assert.deepEqual(await wire.read(2), Buffer.from('de'));
  await new Promise((resolve) => { setTimeout(resolve, 80); });
  // The server has closed, but what it sent before is still read.
  assert.deepEqual(await wire.read(3), Buffer.from('fgh'));
  await failsWith(wire.read(1), 'the server closed the connection');
  // A failure stays.
  await failsWith(wire.read(1), 'the server closed the connection');
  wire.write(Buffer.from('ignored after the failure'));
  wire.close();
  wire.close();
});

test('read refuses a length that is not a whole number from 0 to 16 MiB before it waits for anything', async () => {
  const port = await plainServer(() => {});
  const wire = await Wire.open({ host: '127.0.0.1', port, limitMs: 2000 });
  for (const n of [-1, 1.5, MAX_READ + 1, Number.NaN, '4']) {
    await failsWith(wire.read(n), 'the server sent a length that is out of range');
  }
  wire.close();
});

test('a second read while one waits is a mistake of the engine, not of the server', async () => {
  const port = await plainServer(() => {});
  const wire = await Wire.open({ host: '127.0.0.1', port, limitMs: 2000 });
  const first = wire.read(1);
  await assert.rejects(wire.read(1), { message: 'one read at a time' });
  wire.close();
  await failsWith(first, 'the connection was closed');
});

test('a server that sends much more than is read is paused, and goes on when the reads catch up', async () => {
  const big = Buffer.alloc(300000, 0x61);
  const port = await plainServer((socket) => socket.end(big));
  const wire = await Wire.open({
    host: '127.0.0.1', port, limitMs: 2000, highWater: 1000,
  });
  await waitFor(() => wire.socket.isPaused());
  assert.ok(wire.size < 300000, 'not everything was taken in while paused');
  let read = 0;
  while (read < big.length) read += (await wire.read(Math.min(50000, big.length - read))).length;
  assert.equal(read, big.length);
  assert.equal(wire.socket.isPaused(), false);
  wire.close();
});

// A socket that the test feeds itself, one data event at a time.
function fedSocket() {
  const socket = new EventEmitter();
  Object.assign(socket, {
    pause() {}, resume() {}, destroy() {}, write() {}, end() {}, unref() {},
  });
  return socket;
}

test('pieces that come one byte at a time are joined each MAX_CHUNKS in a row, and reads across them give the bytes in order', async () => {
  assert.equal(MAX_CHUNKS, 1024);
  const socket = fedSocket();
  const wire = new Wire(socket);
  const bytes = Buffer.from(Array.from({ length: 3 * MAX_CHUNKS + 10 }, (_, i) => (i * 7) % 256));
  for (const byte of bytes) socket.emit('data', Buffer.from([byte]));
  assert.equal(wire.chunks.length, 3 + 10, 'three joined pieces and the ten that came after them');
  assert.equal(wire.size, bytes.length);
  // Reads that end inside a joined piece, across pieces and in the pieces not yet joined.
  const parts = [];
  for (const n of [5, MAX_CHUNKS, 1, 2 * MAX_CHUNKS - 3, 7]) parts.push(await wire.read(n));
  assert.deepEqual(Buffer.concat(parts), bytes);
  assert.equal(wire.size, 0);
  assert.equal(wire.chunks.length, 0);
  // A read that waits takes in pieces of one byte, more than MAX_CHUNKS of them, and gets them all in order.
  const waiting = wire.read(2 * MAX_CHUNKS + 1);
  const more = Buffer.from(Array.from({ length: 2 * MAX_CHUNKS + 3 }, (_, i) => (i * 13) % 256));
  for (const byte of more) socket.emit('data', Buffer.from([byte]));
  assert.deepEqual(await waiting, more.subarray(0, 2 * MAX_CHUNKS + 1));
  assert.deepEqual(await wire.read(2), more.subarray(2 * MAX_CHUNKS + 1));
  wire.close();
});

test('pieces that come after reads left fewer of them than were new are still joined each MAX_CHUNKS', async () => {
  const socket = fedSocket();
  const wire = new Wire(socket);
  for (let i = 0; i < MAX_CHUNKS - 1; i += 1) socket.emit('data', Buffer.from([1]));
  // The read takes all but one of the new pieces; the next MAX_CHUNKS - 1 make one piece with that one.
  assert.equal((await wire.read(MAX_CHUNKS - 2)).length, MAX_CHUNKS - 2);
  for (let i = 0; i < MAX_CHUNKS - 1; i += 1) socket.emit('data', Buffer.from([2]));
  assert.equal(wire.chunks.length, 1);
  assert.deepEqual(await wire.read(MAX_CHUNKS), Buffer.concat([Buffer.from([1]), Buffer.alloc(MAX_CHUNKS - 1, 2)]));
  wire.close();
});

test('a refused connection, a host that cannot be found and a connect that throws are each the same fixed text', async () => {
  await failsWith(Wire.open({ host: '127.0.0.1', port: await closedPort(), limitMs: 2000 }), 'the server could not be reached');
  await failsWith(Wire.open({ host: 'db1.invalid', port: 3306, limitMs: 2000 }), 'the server could not be reached');
  const throwing = () => {
    throw new Error('EMFILE with the password pw-secret');
  };
  await failsWith(Wire.open({
    host: '127.0.0.1', port: 1, limitMs: 2000, connect: throwing,
  }), 'the server could not be reached');
});

test('a connection that never opens ends at the limit, and the socket is destroyed', async () => {
  const silent = new Duplex({ read() {}, write(chunk, encoding, done) { done(); } });
  const started = Date.now();
  await failsWith(Wire.open({
    host: '127.0.0.1', port: 1, limitMs: 100, connect: () => silent,
  }), 'the server did not let the call log in within 10 seconds');
  assert.ok(Date.now() - started < 5000);
  assert.equal(silent.destroyed, true);
});

test('a server that says nothing ends a read at the limit, and unlimit lets a read wait longer', async () => {
  const port = await plainServer((socket) => setTimeout(() => socket.write('x'), 1000));
  const wire = await Wire.open({ host: '127.0.0.1', port, limitMs: 500 });
  await failsWith(wire.read(1), 'the server did not let the call log in within 10 seconds');
  const other = await Wire.open({ host: '127.0.0.1', port, limitMs: 500 });
  other.unlimit();
  assert.deepEqual(await other.read(1), Buffer.from('x'));
  other.close();
});

test('a connection reset while reading is the server closing the connection', async () => {
  const port = await plainServer((socket) => setTimeout(() => socket.resetAndDestroy(), 20));
  const wire = await Wire.open({ host: '127.0.0.1', port, limitMs: 2000 });
  await failsWith(wire.read(1), 'the server closed the connection');
});

test('useTls: prefer goes on in plain text without TLS, require and verify end the call there', () => {
  assert.equal(useTls({ tls: 'prefer' }, false), false);
  assert.equal(useTls({ tls: 'prefer' }, true), true);
  assert.equal(useTls({ tls: 'require' }, true), true);
  assert.equal(useTls({ tls: 'verify' }, true), true);
  for (const mode of ['require', 'verify']) {
    assert.throws(() => useTls({ tls: mode }, false), (err) => {
      assert.ok(err instanceof WireError);
      assert.equal(err.message, 'the server does not offer TLS');
      assert.equal(err.tls, 'noTls');
      return true;
    });
  }
});

test('tlsOptions: always the real name of the server as host, SNI only for a name, never an address', () => {
  const plain = tlsOptions(request({ tls: 'require', caFile: null }));
  assert.deepEqual(plain, { host: 'db1.example.com', servername: 'db1.example.com', rejectUnauthorized: false });
  assert.deepEqual(tlsOptions(request({ tls: 'prefer', caFile: null, name: '192.0.2.10' })), { host: '192.0.2.10', rejectUnauthorized: false });
  const verify = tlsOptions(request({}));
  assert.deepEqual(verify.ca, [named.caCert]);
  assert.equal(verify.host, 'db1.example.com');
  assert.equal(verify.rejectUnauthorized, false, 'the wire checks authorized itself, so that a failed check has its own answer');
});

test('tlsOptions: a CA file that cannot be read is a fixed text without its content', () => {
  assert.throws(() => tlsOptions(request({ caFile: path.join(tmp, 'missing.pem') })), (err) => {
    assert.ok(err instanceof WireError);
    assert.equal(err.message, 'the CA file could not be read');
    return true;
  });
});

test('verify: a certificate signed by the CA of caFile for the real name passes, also when the wire connects to 127.0.0.1', async () => {
  let secured = null;
  const port = await tlsServer(named, { onSecure: (s) => { secured = s; s.write('after'); } });
  const wire = await upgraded(port, {});
  assert.deepEqual(await wire.read(5), Buffer.from('after'));
  wire.write(Buffer.from('ok'));
  await new Promise((resolve) => { setTimeout(resolve, 20); });
  assert.equal(secured.servername, 'db1.example.com');
  wire.close();
});

test('verify: a certificate for an IP address passes for that address, without SNI', async () => {
  let secured = null;
  const port = await tlsServer(byIp, { onSecure: (s) => { secured = s; } });
  const wire = await upgraded(port, { name: '127.0.0.1', caFile: ipCaFile });
  await new Promise((resolve) => { setTimeout(resolve, 20); });
  assert.equal(secured.servername, false);
  wire.close();
});

test('verify: an unknown CA, another name and another address are each a certificate that did not verify', async () => {
  const port = await tlsServer(named);
  const certificate = { tls: 'certificate' };
  await failsWith(upgraded(port, { caFile: ipCaFile }), "the server's TLS certificate did not verify", certificate);
  await failsWith(upgraded(port, { name: 'db2.example.com' }), "the server's TLS certificate did not verify", certificate);
  await failsWith(upgraded(port, { caFile: null }), "the server's TLS certificate did not verify", certificate);
  const ipPort = await tlsServer(byIp);
  await failsWith(upgraded(ipPort, { name: '192.0.2.7', caFile: ipCaFile }), "the server's TLS certificate did not verify", certificate);
});

test('require and prefer take any certificate', async () => {
  const port = await tlsServer(named);
  for (const mode of ['require', 'prefer']) {
    const wire = await upgraded(port, { tls: mode, caFile: null, name: 'web1.example.com' });
    wire.close();
  }
});

test('bytes that came before the handshake end the call, and none of them is read', async () => {
  const port = await tlsServer(named, { before: (socket) => socket.write('injected') });
  const wire = await Wire.open({ host: '127.0.0.1', port, limitMs: 2000 });
  await waitFor(() => wire.size > 0);
  await failsWith(wire.startTls(request({})), 'the server sent bytes before the TLS handshake');
  await failsWith(wire.read(1), 'the server sent bytes before the TLS handshake');
});

test('bytes still in the paused socket count as bytes before the handshake too', async () => {
  const port = await plainServer((socket) => {
    socket.write('0123456789');
    setTimeout(() => socket.write('EVIL'), 100);
  });
  const wire = await Wire.open({
    host: '127.0.0.1', port, limitMs: 2000, highWater: 1,
  });
  await waitFor(() => wire.socket.readableLength > 0);
  assert.deepEqual(await wire.read(10), Buffer.from('0123456789'));
  assert.equal(wire.size, 0);
  await failsWith(wire.startTls(request({})), 'the server sent bytes before the TLS handshake');
});

test('a handshake while a read waits, or a second handshake, is a mistake of the engine', async () => {
  const port = await tlsServer(named);
  const wire = await Wire.open({ host: '127.0.0.1', port, limitMs: 2000 });
  const pending = wire.read(1);
  await assert.rejects(wire.startTls(request({})), { message: 'one handshake, after the reads' });
  assert.throws(() => wire.until('connect'), { message: 'one read at a time' });
  wire.close();
  await failsWith(pending, 'the connection was closed');
  const twice = await upgraded(port, {});
  await assert.rejects(twice.startTls(request({})), { message: 'one handshake, after the reads' });
  twice.close();
});

test('verify: after a certificate that did not verify the server got no byte over TLS', async () => {
  const got = [];
  const port = await tlsServer(named, { onSecure: (s) => s.on('data', (chunk) => got.push(chunk)) });
  await failsWith(upgraded(port, { name: 'db2.example.com' }), "the server's TLS certificate did not verify");
  await new Promise((resolve) => { setTimeout(resolve, 50); });
  assert.deepEqual(got, []);
});

test('a handshake that the server never answers ends at the limit', async () => {
  const port = await plainServer(() => {});
  const wire = await Wire.open({ host: '127.0.0.1', port, limitMs: 100 });
  await failsWith(wire.startTls(request({})), 'the server did not let the call log in within 10 seconds');
});

test('a server that closes or speaks plain text in the handshake is a TLS handshake that failed', async () => {
  const closing = await plainServer((socket) => socket.once('data', () => socket.end()));
  await failsWith(upgraded(closing, {}), 'the TLS handshake with the server failed');
  const talking = await plainServer((socket) => socket.once('data', () => socket.write('HTTP/1.0 400 nonsense\r\n\r\n')));
  await failsWith(upgraded(talking, { tls: 'require', caFile: null }), 'the TLS handshake with the server failed');
  // prefer does not try again without TLS.
  await failsWith(upgraded(closing, { tls: 'prefer', caFile: null }), 'the TLS handshake with the server failed');
});

test('startTls after the connection failed gives that failure', async () => {
  const port = await plainServer((socket) => socket.end());
  const wire = await Wire.open({ host: '127.0.0.1', port, limitMs: 2000 });
  await failsWith(wire.read(1), 'the server closed the connection');
  await failsWith(wire.startTls(request({})), 'the server closed the connection');
});

test('a server that closes after the handshake is the server closing the connection', async () => {
  const port = await tlsServer(named, { onSecure: (s) => s.end() });
  const wire = await upgraded(port, {});
  await failsWith(wire.read(1), 'the server closed the connection');
});
