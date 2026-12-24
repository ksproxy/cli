import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { Duplex } from 'node:stream';
import tls from 'node:tls';
import { openRelay } from '../src/kinds/engines/relay.js';
import { oracleSecondHandshake } from '../src/kinds/oracle/index.js';
import { caSigned, selfSigned } from './fixtures/self-signed.js';
import { tempDir } from './temp.js';

// The second TLS handshake of an Oracle TCPS listener, on the relay of a run. The stand-in does what the listener does:
// it takes the first bytes of the client, answers with a RESEND packet and starts a new TLS session on the same TCP
// connection.

const RESEND = Buffer.from('000800000b080000', 'hex');
const ACCEPT = Buffer.from('000800000200000041', 'hex').subarray(0, 8);
const good = caSigned('db.example.com');
const otherCa = caSigned('db.example.com');
const otherName = { ...caSigned('other.example.com') };
const caFile = path.join(tempDir('ks-ora-ca-'), 'ca.pem');
fs.writeFileSync(caFile, good.caCert);

// A TLS session of the server on raw, fed by the data of raw while it is the one in use.
function sessionOn(raw, state, { cert, key }) {
  const pipe = new Duplex({
    read() {}, write(chunk, encoding, done) { raw.write(chunk, done); },
  });
  state.pipe = pipe;
  const socket = new tls.TLSSocket(pipe, { isServer: true, secureContext: tls.createSecureContext({ cert, key }) });
  socket.on('error', () => {});
  return socket;
}

// script(start, raw): start(certificate) gives a new TLS session on the connection; the first is made at once.
async function listener(t, script, first = good) {
  // handshakes: of the last connection, which is that of the client; the one before it is the check of the relay.
  const seen = { data: [], handshakes: 0 };
  const open = new Set();
  const server = net.createServer((raw) => {
    open.add(raw);
    raw.on('close', () => open.delete(raw));
    raw.on('error', () => {});
    const state = { pipe: null };
    let handshakes = 0;
    raw.on('data', (data) => state.pipe.push(data));
    raw.on('end', () => state.pipe.push(null));
    const start = (certificate) => {
      const socket = sessionOn(raw, state, certificate);
      socket.on('secure', () => {
        handshakes += 1;
        seen.handshakes = handshakes;
      });
      socket.on('data', (data) => seen.data.push(data));
      return socket;
    };
    script(start, raw, start(first));
  });
  await new Promise((resolve) => { server.listen(0, '127.0.0.1', resolve); });
  t.after(() => {
    for (const raw of open) raw.destroy();
    server.close();
  });
  return { port: server.address().port, seen };
}

// Answers the first data with the packets given, one write each, then runs then(start).
const answer = (packets, then = () => {}) => (start, raw, first) => {
  first.once('data', () => {
    const send = ([packet, ...rest]) => (packet === undefined ? then(start, first) : first.write(packet, () => setImmediate(send, rest)));
    send(packets);
  });
};
// The second session, which answers each data with pong.
const again = (certificate = good) => (start) => {
  const second = start(certificate);
  second.on('data', (data) => second.write(Buffer.concat([Buffer.from('pong '), data])));
};

async function relayTo(t, port, extra = {}) {
  const relay = await openRelay({
    address: { host: '127.0.0.1', port }, name: 'db.example.com', checked: true, caFile, timeoutMs: 10000, secondHandshake: oracleSecondHandshake, ...extra,
  });
  assert.equal(relay.error, undefined, relay.error);
  t.after(() => relay.close());
  return relay;
}

// A client of the relay: what it got, and whether the connection ended.
function client(relay) {
  const socket = net.connect(relay.port, relay.host);
  const got = [];
  socket.on('error', () => {});
  socket.on('data', (data) => got.push(data));
  const closed = new Promise((resolve) => { socket.on('close', resolve); });
  const until = async (length) => {
    while (Buffer.concat(got).length < length) await new Promise((resolve) => { setTimeout(resolve, 5); });
    return Buffer.concat(got);
  };
  return {
    socket, got: () => Buffer.concat(got), until, closed,
  };
}
// Whether the relay ended the connection within the time given, so that a relay that keeps it fails a test and does not
// hang it.
const endsWithin = (one, ms = 5000) => new Promise((resolve) => {
  const timer = setTimeout(() => resolve(false), ms);
  one.closed.then(() => {
    clearTimeout(timer);
    resolve(true);
  });
});
const later = (ms = 150) => new Promise((resolve) => { setTimeout(resolve, ms); });

test('a RESEND with the TLS flag as the first bytes of the server starts a second handshake, and the client gets it', async (t) => {
  const { port, seen } = await listener(t, answer([RESEND], again()));
  const one = client(await relayTo(t, port));
  one.socket.write('connect-1');
  assert.deepEqual(await one.until(8), RESEND);
  one.socket.write('connect-2');
  assert.equal(String((await one.until(8 + 14)).subarray(8)), 'pong connect-2');
  assert.deepEqual(seen.data.map(String), ['connect-1', 'connect-2']);
});

test('a RESEND cut in two is held until it is whole', async (t) => {
  const { port, seen } = await listener(t, answer([RESEND.subarray(0, 3), RESEND.subarray(3)], again()));
  const one = client(await relayTo(t, port));
  one.socket.write('connect-1');
  assert.deepEqual(await one.until(8), RESEND);
  assert.equal(seen.handshakes, 2);
});

test('half a RESEND and then nothing: the client gets no part of it', async (t) => {
  const { port } = await listener(t, answer([RESEND.subarray(0, 4)], (start, first) => first.end()));
  const one = client(await relayTo(t, port));
  one.socket.write('connect-1');
  await one.closed;
  assert.equal(one.got().length, 0);
});

test('a second handshake that shows a certificate of another CA ends the connection, and nothing more is sent', async (t) => {
  for (const bad of [otherCa, otherName, selfSigned('db.example.com')]) {
    const { port, seen } = await listener(t, answer([RESEND], again(bad)));
    const one = client(await relayTo(t, port));
    one.socket.write('connect-1');
    await one.closed;
    assert.equal(one.got().length, 0, 'the client never hears of the RESEND');
    assert.deepEqual(seen.data.map(String), ['connect-1']);
  }
});

test('a server that does not start TLS again ends the connection: never plain', async (t) => {
  const { port, seen } = await listener(t, answer([RESEND], (start, first) => {
    // Reads the ClientHello away and answers in plain text.
    first.destroy = () => {};
    setImmediate(() => first.end());
  }));
  const one = client(await relayTo(t, port));
  one.socket.write('connect-1');
  await one.closed;
  assert.equal(one.got().length, 0);
  assert.deepEqual(seen.data.map(String), ['connect-1']);
});

test('a RESEND after other bytes is only bytes: no second handshake', async (t) => {
  const { port, seen } = await listener(t, answer([ACCEPT, RESEND]));
  const one = client(await relayTo(t, port));
  one.socket.write('connect-1');
  assert.deepEqual(await one.until(16), Buffer.concat([ACCEPT, RESEND]));
  one.socket.write('more');
  await later();
  assert.equal(seen.handshakes, 1);
  assert.deepEqual(seen.data.map(String), ['connect-1', 'more']);
});

test('a RESEND without the TLS flag is only bytes', async (t) => {
  const plain = Buffer.from('000800000b000000', 'hex');
  const { port, seen } = await listener(t, answer([plain]));
  const one = client(await relayTo(t, port));
  one.socket.write('connect-1');
  assert.deepEqual(await one.until(8), plain);
  one.socket.write('connect-2');
  await later();
  assert.equal(seen.handshakes, 1);
  assert.deepEqual(seen.data.map(String), ['connect-1', 'connect-2']);
});

test('a second RESEND with the TLS flag ends the connection', async (t) => {
  const { port, seen } = await listener(t, answer([RESEND], (start) => {
    const second = start(good);
    second.once('data', () => second.write(RESEND));
  }));
  const one = client(await relayTo(t, port));
  one.socket.write('connect-1');
  await one.until(8);
  one.socket.write('connect-2');
  await one.closed;
  assert.equal(one.got().length, 8);
  assert.equal(seen.handshakes, 2, 'the first and the second session, no third');
});

test('a RESEND with the TLS flag that is not those 8 bytes ends the connection', async (t) => {
  for (const packet of ['000900000b08000000', '000800010b080000', '000800000b080001', '000800000b080000ff', '000800000b280000']) {
    const { port, seen } = await listener(t, answer([Buffer.from(packet, 'hex')]));
    const one = client(await relayTo(t, port));
    one.socket.write('connect-1');
    await one.closed;
    assert.equal(one.got().length, 0, packet);
    assert.equal(seen.handshakes, 1, packet);
  }
});

test('a REDIRECT packet ends the connection, before and after the second handshake: the client never leaves the relay', async (t) => {
  const redirect = Buffer.from('000a0000050000000000', 'hex');
  const first = await listener(t, answer([redirect]));
  const one = client(await relayTo(t, first.port));
  one.socket.write('connect-1');
  assert.equal(await endsWithin(one), true, 'the connection is ended');
  assert.equal(one.got().length, 0, 'no byte of the redirect is passed on');
  const second = await listener(t, answer([RESEND], (start) => {
    const session = start(good);
    session.once('data', () => session.write(redirect));
  }));
  const two = client(await relayTo(t, second.port));
  two.socket.write('connect-1');
  await two.until(8);
  two.socket.write('connect-2');
  assert.equal(await endsWithin(two), true, 'the connection is ended');
  assert.deepEqual(two.got(), RESEND, 'no byte of the redirect is passed on');
});

test('a server that speaks before the client gets no second handshake, also when it would take one: the connection ends', async (t) => {
  // The server is ready for a second handshake, so that only the relay can refuse it.
  const { port, seen } = await listener(t, (start, raw, first) => {
    first.once('secure', () => first.write(RESEND, () => setImmediate(() => start(good))));
  });
  const one = client(await relayTo(t, port));
  assert.equal(await endsWithin(one), true, 'the connection is ended');
  assert.equal(one.got().length, 0);
  assert.equal(seen.handshakes, 1);
  assert.equal(seen.data.length, 0);
});

test('nothing that the client sends starts a handshake', async (t) => {
  const { port, seen } = await listener(t, () => {});
  const one = client(await relayTo(t, port));
  one.socket.write(RESEND);
  one.socket.write(RESEND);
  await later();
  assert.equal(seen.handshakes, 1);
  assert.equal(Buffer.concat(seen.data).toString('hex'), RESEND.toString('hex').repeat(2));
});

test('the end of each side ends the other', async (t) => {
  const { port } = await listener(t, answer([RESEND], (start) => {
    const second = start(good);
    second.once('data', () => second.end('bye from the server'));
  }));
  const relay = await relayTo(t, port);
  const one = client(relay);
  one.socket.write('connect-1');
  await one.until(8);
  one.socket.write('connect-2');
  await one.closed;
  assert.equal(String(one.got().subarray(8)), 'bye from the server');
  const ended = client(relay);
  ended.socket.end('x');
  await ended.closed;
});

test('a large answer passes whole', async (t) => {
  const big = Buffer.alloc(32 * 1024 * 1024, 7);
  const { port } = await listener(t, answer([RESEND], (start) => {
    const second = start(good);
    second.once('data', () => second.end(big));
  }));
  const one = client(await relayTo(t, port));
  one.socket.write('connect-1');
  await one.until(8);
  one.socket.write('connect-2');
  one.socket.pause();
  await later();
  one.socket.resume();
  await one.closed;
  assert.equal(one.got().length, 8 + big.length);
});

test('a server that drops the TCP connection without ending TLS ends the client too', async (t) => {
  const { port } = await listener(t, (start, raw, first) => { first.once('data', () => raw.end()); });
  const one = client(await relayTo(t, port));
  one.socket.write('connect-1');
  await one.closed;
  assert.equal(one.got().length, 0);
});

test('without the choice of a kind the relay passes a RESEND on, as before', async (t) => {
  const { port, seen } = await listener(t, answer([RESEND]));
  const one = client(await relayTo(t, port, { secondHandshake: undefined }));
  one.socket.write('connect-1');
  assert.deepEqual(await one.until(8), RESEND);
  one.socket.write('connect-2');
  await later();
  assert.equal(seen.handshakes, 1);
  assert.deepEqual(seen.data.map(String), ['connect-1', 'connect-2']);
});

test('a server that the check does not verify gets no relay', async (t) => {
  const { port } = await listener(t, () => {}, otherCa);
  const relay = await openRelay({
    address: { host: '127.0.0.1', port }, name: 'db.example.com', checked: true, caFile, timeoutMs: 10000, secondHandshake: oracleSecondHandshake,
  });
  assert.match(relay.error, /certificate/);
});

test('oracleSecondHandshake: only the whole 8 bytes of a RESEND with the TLS flag ask for a second handshake', () => {
  const of = (hex) => oracleSecondHandshake(Buffer.from(hex, 'hex'));
  assert.equal(of('000800000b080000'), 'again');
  assert.equal(of(''), 'wait');
  assert.equal(of('000800000b0800'), 'wait');
  assert.equal(of('000800000b080000ff'), 'refuse');
  assert.equal(of('000800000b180000'), 'refuse');
  assert.equal(of('000800000b000000'), 'pass');
  assert.equal(of('0008000002000000'), 'pass');
  assert.equal(of('0008000005000000'), 'refuse');
});
