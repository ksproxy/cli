import fs from 'node:fs';
import net from 'node:net';
import { NAME_RE } from './checks.js';

// The private socket of ksproxy start for the owner's own commands. It is not the call socket: nothing of the agent's
// side imports this file.
export const MAX_CONTROL_REQUEST_BYTES = 1024;
export const MAX_CONTROL_LINE_BYTES = 16384;
export const MAX_CONTROL_CONNECTIONS = 8;

// An error of a connection is always followed by its close, which is what the code acts on.
const ignore = () => {};
const BAD_REQUEST = { error: 'the request could not be read' };

// The name of a request line that is exactly { "reconnect": NAME }, or null.
function requestName(line) {
  let request;
  try {
    request = JSON.parse(line);
  } catch {
    return null;
  }
  if (request === null || typeof request !== 'object' || Array.isArray(request)) return null;
  const keys = Object.keys(request);
  if (keys.length !== 1 || keys[0] !== 'reconnect') return null;
  return typeof request.reconnect === 'string' && NAME_RE.test(request.reconnect) ? request.reconnect : null;
}

// One connection: one request line within requestTimeoutMs and MAX_CONTROL_REQUEST_BYTES, then handle answers. What follows
// the first line is ignored.
function serveOne(conn, handle, signal, requestTimeoutMs, open) {
  open.add(conn);
  conn.setEncoding('utf8');
  let buffered = '';
  const dropConnection = () => conn.destroy();
  const deadline = setTimeout(dropConnection, requestTimeoutMs);
  conn.on('error', ignore);
  conn.on('close', () => {
    clearTimeout(deadline);
    open.delete(conn);
  });
  // Writes one JSON line. False when the message cannot be made into a line, is over the limit, or the connection is gone.
  const send = (message) => {
    let text;
    try {
      text = JSON.stringify(message);
    } catch {
      return false;
    }
    if (text === undefined || Buffer.byteLength(text) + 1 > MAX_CONTROL_LINE_BYTES) return false;
    if (conn.destroyed || !conn.writable) return false;
    conn.write(`${text}\n`);
    return true;
  };
  // The connection ends once its answer is written; a client that does not read is dropped requestTimeoutMs later.
  // A connection that is already destroyed (close() or a client that left) gets nothing and starts no timer.
  const finish = () => {
    if (conn.destroyed) return;
    const drop = setTimeout(dropConnection, requestTimeoutMs);
    conn.on('close', () => clearTimeout(drop));
    conn.end(dropConnection);
  };
  const run = async (name) => {
    try {
      await handle(name, send, signal);
    } catch {
      send({ end: 1 });
    }
    finish();
  };
  const onData = (chunk) => {
    buffered += chunk;
    const stop = buffered.indexOf('\n');
    if (Buffer.byteLength(stop === -1 ? buffered : buffered.slice(0, stop + 1)) > MAX_CONTROL_REQUEST_BYTES) {
      conn.off('data', onData);
      clearTimeout(deadline);
      send(BAD_REQUEST);
      finish();
      return;
    }
    if (stop === -1) return;
    conn.off('data', onData);
    clearTimeout(deadline);
    const name = requestName(buffered.slice(0, stop));
    if (name === null) {
      send(BAD_REQUEST);
      finish();
      return;
    }
    run(name);
  };
  conn.on('data', onData);
}

// Listens on socket with mode 0600 (an old file at the path is removed first). handle(name, send, signal) answers one
// request by calling send; the connection ends once handle is done, and a throw sends { end: 1 } first. close() takes no
// new connection, aborts the signal, drops every connection and removes the file.
export function startControlServer({ socket, handle, requestTimeoutMs = 5000 }) {
  const open = new Set();
  const stopper = new AbortController();
  // A client that closes its side ends the connection: its later messages are not sent, as send says.
  const server = net.createServer((conn) => serveOne(conn, handle, stopper.signal, requestTimeoutMs, open));
  server.maxConnections = MAX_CONTROL_CONNECTIONS;
  return new Promise((resolve, reject) => {
    fs.rmSync(socket, { force: true });
    server.once('error', reject);
    server.listen(socket, () => {
      try {
        fs.chmodSync(socket, 0o600);
      } catch (err) {
        server.close(() => reject(err));
        return;
      }
      resolve({
        close: () => new Promise((done) => {
          stopper.abort();
          server.close(() => {
            fs.rmSync(socket, { force: true });
            done();
          });
          for (const conn of open) conn.destroy();
        }),
      });
    });
  });
}

// The message of one answer line, or null when the line is not one of the five shapes.
function answerOf(line) {
  let message;
  try {
    message = JSON.parse(line);
  } catch {
    return null;
  }
  if (message === null || typeof message !== 'object' || Array.isArray(message)) return null;
  const keys = Object.keys(message);
  if (keys.length !== 1) return null;
  const [key] = keys;
  const value = message[key];
  if (key === 'wait') return value === 'passphrase' ? message : null;
  if (key === 'end') return value === 0 || value === 1 ? message : null;
  return ['login', 'line', 'error'].includes(key) && typeof value === 'string' ? message : null;
}

// Sends the request and gives each valid answer message to onMessage, until { end } or until the connection is gone.
// No time limit: a reconnect can wait for a login. A line that is not one of the five shapes, or is too long, ends it,
// and so does an onMessage that gives false (the command takes the message as one it must not go on after). signal,
// which only a host that runs starts in one process gives: its abort drops the connection at once and ends with { gone: 'aborted' },
// and a signal aborted before connects nothing.
export function askControl(socket, name, onMessage, { signal } = {}) {
  return new Promise((resolve) => {
    if (signal?.aborted) {
      resolve({ gone: 'aborted' });
      return;
    }
    const conn = net.connect(socket);
    let connected = false;
    let settled = false;
    let buffered = '';
    conn.setEncoding('utf8');
    const finish = (result) => {
      if (settled) return;
      settled = true;
      signal?.removeEventListener('abort', onAbort);
      conn.destroy();
      resolve(result);
    };
    function onAbort() {
      finish({ gone: 'aborted' });
    }
    signal?.addEventListener('abort', onAbort, { once: true });
    // Nothing listening is a close before the connect.
    conn.on('error', ignore);
    conn.on('close', () => finish({ gone: connected ? 'closed' : 'refused' }));
    conn.on('connect', () => {
      connected = true;
      conn.write(`${JSON.stringify({ reconnect: name })}\n`);
    });
    conn.on('data', (chunk) => {
      buffered += chunk;
      let stop = buffered.indexOf('\n');
      while (!settled && stop !== -1) {
        const line = buffered.slice(0, stop);
        buffered = buffered.slice(stop + 1);
        const message = Buffer.byteLength(line) + 1 > MAX_CONTROL_LINE_BYTES ? null : answerOf(line);
        if (message === null) return finish({ gone: 'closed' });
        if (Object.hasOwn(message, 'end')) return finish({ end: message.end });
        if (onMessage(message) === false) return finish({ gone: 'closed' });
        stop = buffered.indexOf('\n');
      }
      if (!settled && Buffer.byteLength(buffered) >= MAX_CONTROL_LINE_BYTES) finish({ gone: 'closed' });
      return undefined;
    });
  });
}
