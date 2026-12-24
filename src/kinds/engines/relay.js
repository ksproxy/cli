import fs from 'node:fs';
import net from 'node:net';
import { Duplex } from 'node:stream';
import tls from 'node:tls';
import { openListener } from './tunnel.js';

// The local relay of one run, for a client that cannot check a certificate: ksproxy opens the TLS connections to the
// server itself, and the client talks in plain text to a loopback port that lives as long as the run.

// What OpenSSL says when what answers is no TLS at all.
const NOT_TLS = ['ERR_SSL_WRONG_VERSION_NUMBER', 'ERR_SSL_PACKET_LENGTH_TOO_LONG'];

// The options of the TLS connections to address ({ host, port }, the server or the listener of a tunnel). With checked, the
// certificate must be signed by the CA of caFile, else by a default CA of the process (the extra CAs among them) or one
// of the system, and must name name, the host of the target, whatever the address; without it nothing is checked.
function connector({
  address, name, checked, caFile,
}) {
  const options = {
    host: address.host,
    port: address.port,
    ...(net.isIP(name) === 0 ? { servername: name } : {}),
    rejectUnauthorized: checked,
    ...(checked ? {
      ca: caFile === null ? [...tls.getCACertificates('default'), ...tls.getCACertificates('system')] : fs.readFileSync(caFile),
      checkServerIdentity: (host, certificate) => tls.checkServerIdentity(name, certificate),
    } : {}),
  };
  return options;
}

// The TLS connection of a server that may ask for a second handshake on the same TCP connection, as a stream that
// stands for both. choose(bytes), the kind's, judges the first bytes that the server sends in a session: 'wait' for
// more, 'pass' them on, 'again' for a second handshake, or 'refuse'. A second handshake starts only when choose says so
// of the first bytes of the first session, after the client wrote something: once per connection, at no later point, and
// never by anything the client sends. It has the options, and so the checks, of the first. The bytes that asked for it
// reach the client only once it passed; when it does not pass, the connection ends. After the first bytes of a session
// were passed on, nothing is looked at.
function renegotiating({ host, port, ...options }, choose) {
  const raw = net.connect({ host, port });
  let session;
  let held = Buffer.alloc(0);
  let spoken = false;
  let again = false;
  let judged = false;
  const stream = new Duplex({
    read() {
      session.secure.resume();
    },
    write(chunk, encoding, done) {
      spoken = true;
      session.secure.write(chunk, done);
    },
    final(done) {
      session.secure.end();
      done();
    },
    destroy(error, done) {
      session.secure.destroy();
      raw.destroy();
      done(error);
    },
  });
  const pass = (data) => {
    if (!stream.push(data)) session.secure.pause();
  };
  // A new TLS session over raw. One that was left behind is destroyed, which sends nothing, and its events are not
  // taken any more.
  function start() {
    const mine = {};
    mine.pipe = new Duplex({
      read() {
        raw.resume();
      },
      write(chunk, encoding, done) {
        raw.write(chunk, done);
      },
      final(done) {
        raw.end();
        done();
      },
    });
    session = mine;
    mine.secure = tls.connect({ ...options, socket: mine.pipe });
    mine.secure.on('error', (error) => {
      if (session === mine) stream.destroy(error);
    });
    mine.secure.on('end', () => {
      if (session === mine) stream.push(null);
    });
    mine.secure.on('close', () => {
      if (session === mine) stream.destroy();
    });
    mine.secure.on('data', (data) => {
      if (judged) {
        pass(data);
        return;
      }
      held = Buffer.concat([held, data]);
      const choice = choose(held);
      if (choice === 'wait') return;
      if (choice === 'pass') {
        judged = true;
        pass(held);
      } else if (choice === 'again' && spoken && !again) {
        again = true;
        const asked = held;
        held = Buffer.alloc(0);
        const old = mine.secure;
        start();
        old.destroy();
        session.secure.once('secureConnect', () => pass(asked));
      } else {
        stream.destroy();
      }
    });
  }
  start();
  raw.on('data', (data) => {
    if (!session.pipe.push(data)) raw.pause();
  });
  raw.on('end', () => session.pipe.push(null));
  raw.on('error', (error) => stream.destroy(error));
  return stream;
}

// Waits for the handshake of socket, then ends it: {} when it passed, { error } when it failed, { timedOut: true } at
// the time limit or at the signal.
function handshake(socket, timeoutMs, signal) {
  return new Promise((resolve) => {
    const stop = () => done({ timedOut: true });
    const timer = setTimeout(stop, timeoutMs);
    function done(outcome) {
      clearTimeout(timer);
      signal?.removeEventListener('abort', stop);
      socket.destroy();
      resolve(outcome);
    }
    signal?.addEventListener('abort', stop);
    socket.once('secureConnect', () => done({}));
    socket.on('error', (error) => done({ error }));
    if (signal?.aborted === true) stop();
  });
}

// Opens the relay: one connection first, so that a server that cannot be reached or does not verify fails before any
// client starts, then a listener of openListener on 127.0.0.1, each connection to which gets a TLS connection of its
// own, checked the same way. Node sends nothing of the client before that check passed. The listener takes connections
// of any process of this machine while it is open, as a tunnel's listener does. Gives { host, port, close }, or
// { error } with the reason, and noTls true when the server offers no TLS, or { timedOut: true }. secondHandshake, the
// choice of a kind whose server asks for one (renegotiating), is left out by every other.
export async function openRelay({
  timeoutMs, signal, secondHandshake, ...server
}) {
  let connect;
  let client;
  let outcome;
  try {
    const options = connector(server);
    connect = () => tls.connect(options);
    if (secondHandshake !== undefined) client = () => renegotiating(options, secondHandshake);
    outcome = await handshake(connect(), timeoutMs, signal);
  } catch (error) {
    outcome = { error };
  }
  // An error of a name with several addresses has a code and no message.
  if (outcome.error !== undefined) {
    const { message, code } = outcome.error;
    return { error: [message, code].find(Boolean), ...(NOT_TLS.includes(code) ? { noTls: true } : {}) };
  }
  if (outcome.timedOut === true) return outcome;
  const listener = await openListener(client ?? connect);
  const release = listener.hold();
  return {
    host: listener.host,
    port: listener.port,
    close() {
      release();
      return listener.close();
    },
  };
}
