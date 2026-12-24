import fs from 'node:fs';
import net from 'node:net';
import tls from 'node:tls';
import { openListener } from './tunnel.js';

// The local relay of one run, for a client that cannot check a certificate: ksproxy opens the TLS connections to the
// server itself, and the client talks in plain text to a loopback port that lives as long as the run.

// What OpenSSL says when what answers is no TLS at all.
const NOT_TLS = ['ERR_SSL_WRONG_VERSION_NUMBER', 'ERR_SSL_PACKET_LENGTH_TOO_LONG'];

// The TLS connections to address ({ host, port }, the server or the listener of a tunnel). With checked, the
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
  return () => tls.connect(options);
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
// { error } with the reason, and noTls true when the server offers no TLS, or { timedOut: true }.
export async function openRelay({ timeoutMs, signal, ...server }) {
  let connect;
  let outcome;
  try {
    connect = connector(server);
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
  const listener = await openListener(connect);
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
