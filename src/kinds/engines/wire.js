import fs from 'node:fs';
import net from 'node:net';
import tls from 'node:tls';

// The connection that the built-in clients share: one TCP socket to the server, read as exact counts of bytes, with a
// change to TLS in the middle, one time limit to connect and log in, and fixed texts for every failure. It knows no
// protocol; mysql-wire.js speaks MySQL over it. Every byte the server sends is hostile: a length is checked before
// anything is allocated from it, and bytes that arrive where the protocol allows none end the call.

// The time to connect and log in, as both programs have it.
export const LOGIN_MS = 10000;
// The most that one read takes; a protocol reads a larger message in parts.
export const MAX_READ = 16 * 1024 * 1024;
// Bytes taken in before they are read; above this the socket is paused until a read needs more.
const HIGH_WATER = 4 * 1024 * 1024;
// Pieces that came in a row and are joined into one: a server that sends one byte at a time makes one piece of each,
// and so many pieces would cost far more memory than their bytes, and time to take.
export const MAX_CHUNKS = 1024;

const REACH = 'the server could not be reached';
const HANDSHAKE = 'the TLS handshake with the server failed';
const LOST = 'the server closed the connection';
const CLOSED = 'the connection was closed';
const SILENT = 'the server did not let the call log in within 10 seconds';
const EARLY = 'the server sent bytes before the TLS handshake';
const LENGTH = 'the server sent a length that is out of range';
const NO_TLS = 'the server does not offer TLS';
const CERTIFICATE = "the server's TLS certificate did not verify";
const CA_FILE = 'the CA file could not be read';

// A failure of the call with a fixed text, which the helper writes to stderr as it is. exitCode is the exit code of
// the helper; tls is 'noTls' or 'certificate' for the two failures that the TLS check at open answers on its own.
export class WireError extends Error {
  constructor(message, { exitCode = 1, tls: tlsResult } = {}) {
    super(message);
    this.exitCode = exitCode;
    if (tlsResult !== undefined) this.tls = tlsResult;
  }
}

// Whether the call goes on over TLS, from the mode of the request and whether the server offers TLS: always when it
// offers it, and without it only for prefer. require and verify end the call there.
export function useTls(request, offered) {
  if (offered) return true;
  if (request.tls === 'prefer') return false;
  throw new WireError(NO_TLS, { tls: 'noTls' });
}

function readCa(file) {
  try {
    return [fs.readFileSync(file, 'utf8')];
  } catch {
    throw new WireError(CA_FILE);
  }
}

// The options of tls.connect for the request. host is always the real name of the server, never the address the
// socket goes to (the loopback address of a tunnel), so that Node checks the certificate against that name; SNI is
// sent only for a name, as Node refuses an address there. The wire checks authorized itself, so rejectUnauthorized is
// false. verify trusts the CA file of the request, else the CAs of Node and of the system together; require and
// prefer take any certificate.
export function tlsOptions(request) {
  const options = {
    host: request.name, ...(net.isIP(request.name) === 0 ? { servername: request.name } : {}), rejectUnauthorized: false,
  };
  if (request.tls !== 'verify') return options;
  const ca = request.caFile === null
    ? [...tls.getCACertificates('default'), ...tls.getCACertificates('system')]
    : readCa(request.caFile);
  return { ...options, ca };
}

const defaultConnect = ({ host, port }) => net.connect({ host, port });

// One connection. open connects; read(n) gives exactly n bytes; write sends; startTls changes to TLS; unlimit ends the
// time limit to log in; close ends it all. The first failure stays: every later read gives it again.
export class Wire {
  constructor(socket, { highWater = HIGH_WATER } = {}) {
    this.chunks = [];
    this.size = 0;
    // The pieces at the end of chunks that came since the last join.
    this.fresh = 0;
    this.highWater = highWater;
    this.waiting = null;
    this.failure = null;
    this.timer = null;
    this.stage = REACH;
    this.secure = false;
    this.attach(socket);
  }

  // Connects to host and port through connect (net.connect unless a test gives its own), within limitMs for the
  // connection and the login after it. A connect that throws, a refusal and a name that cannot be found are one text.
  static async open({
    host, port, connect = defaultConnect, limitMs = LOGIN_MS, highWater,
  }) {
    let socket;
    try {
      socket = connect({ host, port });
    } catch {
      throw new WireError(REACH);
    }
    const wire = new Wire(socket, { highWater });
    wire.limit(limitMs);
    try {
      await wire.until('connect');
    } catch (err) {
      wire.close();
      throw err;
    }
    wire.stage = LOST;
    return wire;
  }

  attach(socket) {
    this.socket = socket;
    this.listeners = {
      data: (chunk) => this.received(chunk),
      end: () => this.fail(new WireError(this.stage)),
      close: () => this.fail(new WireError(this.stage)),
      error: () => this.fail(new WireError(this.stage)),
    };
    for (const [event, listener] of Object.entries(this.listeners)) socket.on(event, listener);
  }

  // Takes the listeners of bytes and of the end off the socket, which TLS now reads; its error listener stays, so
  // that an error of the plain socket under TLS still ends the call.
  detach() {
    for (const event of ['data', 'end', 'close']) this.socket.off(event, this.listeners[event]);
  }

  // Ends the call at ms from now with the text of a server that did not answer in time.
  limit(ms) {
    this.timer = setTimeout(() => this.fail(new WireError(SILENT)), ms);
  }

  unlimit() {
    clearTimeout(this.timer);
  }

  // The first failure: kept, the socket destroyed, a waiting read or handshake told.
  fail(err) {
    if (this.failure !== null) return;
    this.failure = err;
    clearTimeout(this.timer);
    this.socket.destroy();
    const { waiting } = this;
    this.waiting = null;
    waiting?.reject(err);
  }

  // Waits for event of the socket, or for the failure that comes first. Never while a read waits.
  until(event) {
    if (this.waiting !== null) throw new Error('one read at a time');
    return new Promise((resolve, reject) => {
      this.waiting = { reject };
      this.socket.once(event, () => {
        this.waiting = null;
        resolve();
      });
    });
  }

  // Keeps a piece; each MAX_CHUNKS pieces in a row become one, so that each byte is copied once more at most.
  received(chunk) {
    this.chunks.push(chunk);
    this.size += chunk.length;
    this.fresh += 1;
    if (this.fresh === MAX_CHUNKS) {
      this.chunks.push(Buffer.concat(this.chunks.splice(-MAX_CHUNKS)));
      this.fresh = 0;
    }
    this.serve();
    if (this.size > this.highWater && this.waiting?.n === undefined) this.socket.pause();
  }

  // Gives a waiting read its bytes when they are all there.
  serve() {
    const { waiting } = this;
    if (waiting?.n === undefined || this.size < waiting.n) return;
    this.waiting = null;
    waiting.resolve(this.take(waiting.n));
  }

  // The first n bytes taken in, which are there. The buffer is made only now, so its size comes from bytes that
  // arrived, never from a length the server wrote. The pieces are walked with an index and the whole ones taken out
  // in one step, so that a read of many pieces costs as much as their bytes.
  take(n) {
    const out = Buffer.alloc(n);
    let at = 0;
    let used = 0;
    while (at < n) {
      const chunk = this.chunks[used];
      const piece = Math.min(chunk.length, n - at);
      chunk.copy(out, at, 0, piece);
      at += piece;
      if (piece === chunk.length) used += 1;
      else this.chunks[used] = chunk.subarray(piece);
    }
    this.chunks.splice(0, used);
    this.fresh = Math.min(this.fresh, this.chunks.length);
    this.size -= n;
    return out;
  }

  // Exactly n bytes, n from 0 to MAX_READ. Bytes that arrived before a failure are still given; after them the
  // failure is.
  read(n) {
    if (!Number.isInteger(n) || n < 0 || n > MAX_READ) return Promise.reject(new WireError(LENGTH));
    if (this.waiting !== null) return Promise.reject(new Error('one read at a time'));
    if (this.size >= n) return Promise.resolve(this.take(n));
    if (this.failure !== null) return Promise.reject(this.failure);
    // A read that needs more than was taken in lets the socket go on, also above the high water mark.
    this.socket.resume();
    return new Promise((resolve, reject) => {
      this.waiting = { n, resolve, reject };
    });
  }

  write(buffer) {
    if (this.failure === null) this.socket.write(buffer);
  }

  // Changes the connection to TLS with the options of the request, after the protocol asked for it, once. A byte that
  // arrived before, taken in or still in the socket's own buffer, is not part of the handshake and ends the call. With verify a certificate that Node did not
  // accept, for its CA or its name, ends the call before anything is sent over TLS.
  async startTls(request) {
    if (this.failure !== null) throw this.failure;
    if (this.waiting !== null || this.secure) throw new Error('one handshake, after the reads');
    if (this.size > 0 || this.socket.readableLength > 0) {
      this.chunks = [];
      this.size = 0;
      this.fresh = 0;
      this.fail(new WireError(EARLY));
      throw this.failure;
    }
    const options = tlsOptions(request);
    const raw = this.socket;
    this.secure = true;
    this.detach();
    this.stage = HANDSHAKE;
    this.attach(tls.connect({ ...options, socket: raw }));
    await this.until('secureConnect');
    if (request.tls === 'verify' && !this.socket.authorized) {
      this.fail(new WireError(CERTIFICATE, { tls: 'certificate' }));
      throw this.failure;
    }
    this.stage = LOST;
  }

  // Ends the connection; a read that waits is told that it was closed. After a failure the socket is already
  // destroyed; else what was written goes out first (the last word of the protocol), and the socket no longer keeps
  // the helper alive, so a server that never closes its side cannot hold it.
  close() {
    if (this.failure !== null) return;
    this.failure = new WireError(CLOSED);
    clearTimeout(this.timer);
    this.socket.end();
    this.socket.unref?.();
    // A write that the server never takes would still keep the helper alive; a second later the socket goes.
    setTimeout(() => this.socket.destroy(), 1000).unref();
    const { waiting } = this;
    this.waiting = null;
    waiting?.reject(this.failure);
  }
}
