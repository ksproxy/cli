import crypto from 'node:crypto';
import net from 'node:net';
import { Duplex } from 'node:stream';
import tls from 'node:tls';

// A stand-in MySQL server on the loopback address, with its own small reader and writer of packets, so that the
// engine is checked by code written apart from it. It greets, takes TLS when the client asks for it, checks the login
// as a real server does (from the stored hash, never from the password the client would send), and answers each
// statement through onQuery. It records what every connection sent.

export const CAPS = {
  LONG_PASSWORD: 0x1,
  FOUND_ROWS: 0x2,
  LONG_FLAG: 0x4,
  CONNECT_WITH_DB: 0x8,
  NO_SCHEMA: 0x10,
  COMPRESS: 0x20,
  LOCAL_FILES: 0x80,
  PROTOCOL_41: 0x200,
  INTERACTIVE: 0x400,
  SSL: 0x800,
  TRANSACTIONS: 0x2000,
  SECURE_CONNECTION: 0x8000,
  MULTI_STATEMENTS: 0x10000,
  MULTI_RESULTS: 0x20000,
  PS_MULTI_RESULTS: 0x40000,
  PLUGIN_AUTH: 0x80000,
  CONNECT_ATTRS: 0x100000,
  PLUGIN_AUTH_LENENC: 0x200000,
  EXPIRED_PASSWORDS: 0x400000,
  SESSION_TRACK: 0x800000,
  DEPRECATE_EOF: 0x1000000,
  OPTIONAL_METADATA: 0x2000000,
  ZSTD: 0x4000000,
  QUERY_ATTRIBUTES: 0x8000000,
};
// What a MySQL 8 server offers: everything above.
export const SERVER_CAPS = Object.values(CAPS).reduce((all, flag) => (all | flag) >>> 0, 0);
export const MORE_RESULTS = 0x8;
export const AUTOCOMMIT = 0x2;
export const SCRAMBLE = Buffer.from('0123456789abcdefghij');

const sha1 = (...parts) => crypto.createHash('sha1').update(Buffer.concat(parts)).digest();
const sha256 = (...parts) => crypto.createHash('sha256').update(Buffer.concat(parts)).digest();
const xor = (a, b) => Buffer.from(a.map((byte, i) => byte ^ b[i]));

// One packet: a length of three bytes, the sequence number, the payload.
export function packet(seq, payload) {
  const head = Buffer.alloc(4);
  head.writeUIntLE(payload.length, 0, 3);
  head[3] = seq & 0xff;
  return Buffer.concat([head, payload]);
}

// Payloads as packets from seq on, one after the other.
export const packets = (seq, payloads) => Buffer.concat(payloads.map((payload, i) => packet(seq + i, payload)));

export function lenInt(n) {
  if (n < 0xfb) return Buffer.from([n]);
  if (n < 0x10000) return Buffer.from([0xfc, n & 0xff, n >> 8]);
  if (n < 0x1000000) return Buffer.from([0xfd, n & 0xff, (n >> 8) & 0xff, n >> 16]);
  const out = Buffer.alloc(9);
  out[0] = 0xfe;
  out.writeBigUInt64LE(BigInt(n), 1);
  return out;
}

export const lenText = (value) => {
  const data = Buffer.isBuffer(value) ? value : Buffer.from(value, 'utf8');
  return Buffer.concat([lenInt(data.length), data]);
};

const u16 = (n) => Buffer.from([n & 0xff, (n >> 8) & 0xff]);
const u32 = (n) => {
  const out = Buffer.alloc(4);
  out.writeUInt32LE(n >>> 0);
  return out;
};
const nul = (text) => Buffer.concat([Buffer.from(text, 'utf8'), Buffer.from([0])]);

export function okPacket({
  affected = 0, insertId = 0, status = AUTOCOMMIT, warnings = 0, info = '',
} = {}) {
  return Buffer.concat([Buffer.from([0]), lenInt(affected), lenInt(insertId), u16(status), u16(warnings), Buffer.from(info)]);
}

export function errPacket(code, state, message) {
  return Buffer.concat([Buffer.from([0xff]), u16(code), Buffer.from(`#${state}`), Buffer.from(message, 'utf8')]);
}

export const eofPacket = (status = AUTOCOMMIT, warnings = 0) => Buffer.concat([Buffer.from([0xfe]), u16(warnings), u16(status)]);

// The greeting of protocol 10: version, connection id, the scramble in two parts, the capabilities, the collation,
// the status, the length of the scramble, ten bytes kept free, and the name of the login method.
export function greeting({
  protocol = 10, version = '8.0.36', caps = SERVER_CAPS, plugin = 'caching_sha2_password', scramble = SCRAMBLE,
} = {}) {
  return Buffer.concat([
    Buffer.from([protocol]), nul(version), u32(7), scramble.subarray(0, 8), Buffer.from([0]), u16(caps & 0xffff),
    Buffer.from([255]), u16(AUTOCOMMIT), u16(caps >>> 16), Buffer.from([scramble.length + 1]), Buffer.alloc(10),
    scramble.subarray(8), Buffer.from([0]), nul(plugin),
  ]);
}

export function columnDef(name, { type = 0xfd, charset = 45 } = {}) {
  return Buffer.concat([
    lenText('def'), lenText('crm'), lenText('t'), lenText('t'), lenText(name), lenText(name), lenInt(0x0c), u16(charset), u32(1024),
    Buffer.from([type]), u16(0), Buffer.from([0]), Buffer.alloc(2),
  ]);
}

// A row of the text protocol: NULL as 0xfb, every other value with its length.
export const rowPacket = (values) => Buffer.concat(values.map((value) => (value === null ? Buffer.from([0xfb]) : lenText(value))));

// The payloads of a result: the number of columns, their definitions, an EOF, the rows and an EOF with status.
export function resultSet(names, rows, { status = AUTOCOMMIT } = {}) {
  return [lenInt(names.length), ...names.map((name) => columnDef(name)), eofPacket(), ...rows.map(rowPacket), eofPacket(status)];
}

// How a server checks the two login answers, from what it stores: sha1(sha1(password)) for mysql_native_password,
// sha256(sha256(password)) for the fast form of caching_sha2_password.
export function nativeCheck(password, scramble, response) {
  if (password === '') return response.length === 0;
  const stored = sha1(sha1(Buffer.from(password, 'utf8')));
  if (response.length !== 20) return false;
  const stage1 = xor(response, sha1(scramble, stored));
  return sha1(stage1).equals(stored);
}

export function sha2Check(password, scramble, response) {
  if (password === '') return response.length === 0;
  const stored = sha256(sha256(Buffer.from(password, 'utf8')));
  if (response.length !== 32) return false;
  const stage1 = xor(response, sha256(stored, scramble));
  return sha256(stage1).equals(stored);
}

// The fields of a handshake response, read by the stand-in's own reader.
export function parseHandshake(payload) {
  let at = 0;
  const flags = payload.readUInt32LE(at);
  at += 4;
  const maxPacket = payload.readUInt32LE(at);
  at += 4;
  const charset = payload[at];
  at += 24;
  if (payload.length === 32) return { flags, maxPacket, charset, sslOnly: true };
  const end = payload.indexOf(0, at);
  const user = payload.subarray(at, end).toString('utf8');
  at = end + 1;
  const authLength = payload[at];
  const auth = payload.subarray(at + 1, at + 1 + authLength);
  at += 1 + authLength;
  const dbEnd = payload.indexOf(0, at);
  const database = payload.subarray(at, dbEnd).toString('utf8');
  at = dbEnd + 1;
  const pluginEnd = payload.indexOf(0, at);
  const plugin = payload.subarray(at, pluginEnd).toString('utf8');
  return {
    flags, maxPacket, charset, user, auth, database, plugin, rest: payload.subarray(pluginEnd + 1),
  };
}

// A reader of packets on a stream: next() gives { seq, payload }, or null at the end.
function packetReader(stream) {
  let buffer = Buffer.alloc(0);
  let waiting = null;
  let ended = false;
  const tryRead = () => {
    if (waiting === null) return;
    if (buffer.length >= 4) {
      const length = buffer.readUIntLE(0, 3);
      if (buffer.length >= 4 + length) {
        const found = { seq: buffer[3], payload: buffer.subarray(4, 4 + length) };
        buffer = buffer.subarray(4 + length);
        const resolve = waiting;
        waiting = null;
        resolve(found);
        return;
      }
    }
    if (ended) {
      const resolve = waiting;
      waiting = null;
      resolve(null);
    }
  };
  const onData = (chunk) => {
    buffer = Buffer.concat([buffer, chunk]);
    tryRead();
  };
  const onEnd = () => {
    ended = true;
    tryRead();
  };
  stream.on('data', onData);
  stream.on('end', onEnd);
  stream.on('close', onEnd);
  return {
    next: () => new Promise((resolve) => {
      waiting = resolve;
      tryRead();
    }),
    // Stops reading the stream and gives the bytes that came after the last packet.
    release() {
      stream.off('data', onData);
      stream.off('end', onEnd);
      stream.off('close', onEnd);
      return buffer;
    },
  };
}

// TLS over socket for a server, fed first with the bytes that came after the request for TLS.
function serverTls(socket, rest, { cert, key }) {
  const feed = new Duplex({
    read() {},
    write(chunk, encoding, done) {
      socket.write(chunk, done);
    },
  });
  feed.push(rest);
  socket.on('data', (chunk) => feed.push(chunk));
  socket.on('end', () => feed.push(null));
  const secure = new tls.TLSSocket(feed, { isServer: true, cert, key });
  secure.on('error', () => {});
  return secure;
}

// The default answer to a statement: one column and one row for a select, OK for anything else.
export function defaultQuery(sql) {
  if (/^select/i.test(sql)) return resultSet(['1'], [['1']]);
  return [okPacket()];
}

// Each connection records closed once its socket closed, after every byte the client sent was read.
// options: user, password, database, plugin (the user's method: caching_sha2_password or mysql_native_password),
// cached (the fast form of caching_sha2_password), greet (fields of greeting, or a function of the connection that
// gives the payload), tls ({ cert, key } to offer TLS), switchTo ({ plugin, data } to change the method once, or a
// list for more), login(connection, handshake) to replace the check, and onQuery(sql, connection, seq), which gives the
// payloads of the answer, or a Buffer of raw bytes, or null to close, or undefined when it writes the answer itself
// through connection.write, from the sequence number seq.
export async function mysqlServer(options = {}) {
  const {
    user = 'agent_ro', password = 'pw', database = 'crm', plugin = 'caching_sha2_password', cached = true, tls: tlsKeys = null,
    onQuery = defaultQuery,
  } = options;
  const connections = [];
  const sockets = new Set();
  const greet = options.greet ?? {};
  const serve = async (socket) => {
    const connection = {
      commands: [], packets: [], tls: false, handshake: null, sslRequest: null, closedByClient: false, authResponses: [],
    };
    connections.push(connection);
    socket.on('close', () => { connection.closed = true; });
    let stream = socket;
    let reader = packetReader(stream);
    const send = (seq, payloads) => stream.write(packets(seq, payloads));
    const offered = tlsKeys === null ? SERVER_CAPS & ~CAPS.SSL : SERVER_CAPS;
    const greetPayload = typeof greet === 'function' ? greet(connection) : greeting({ caps: offered, plugin, ...greet });
    if (greetPayload === null) return;
    send(0, [greetPayload]);
    let first = await reader.next();
    if (first === null) return;
    connection.packets.push(first);
    let seq = first.seq + 1;
    let handshake = parseHandshake(first.payload);
    if (handshake.sslOnly) {
      connection.sslRequest = handshake;
      if (tlsKeys === null) {
        stream.destroy();
        return;
      }
      const rest = reader.release();
      stream = serverTls(socket, rest, tlsKeys);
      sockets.add(stream);
      connection.tls = true;
      reader = packetReader(stream);
      first = await reader.next();
      if (first === null) return;
      connection.packets.push(first);
      seq = first.seq + 1;
      handshake = parseHandshake(first.payload);
    }
    connection.handshake = handshake;
    connection.authResponses.push(handshake.auth);
    const answerLogin = options.login ?? (async () => {
      let method = handshake.plugin;
      let scramble = SCRAMBLE;
      let response = handshake.auth;
      const switches = options.switchTo === undefined ? [] : [options.switchTo].flat();
      for (const change of switches) {
        send(seq, [Buffer.concat([Buffer.from([0xfe]), nul(change.plugin), change.data ?? Buffer.concat([SCRAMBLE, Buffer.from([0])])])]);
        const next = await reader.next();
        if (next === null) return false;
        connection.packets.push(next);
        seq = next.seq + 1;
        method = change.plugin;
        scramble = (change.data ?? SCRAMBLE).subarray(0, 20);
        response = next.payload;
        connection.authResponses.push(response);
      }
      if (method !== plugin && switches.length === 0) {
        send(seq, [Buffer.concat([Buffer.from([0xfe]), nul(plugin), SCRAMBLE, Buffer.from([0])])]);
        const next = await reader.next();
        if (next === null) return false;
        connection.packets.push(next);
        seq = next.seq + 1;
        method = plugin;
        response = next.payload;
        connection.authResponses.push(response);
      }
      const known = handshake.user === user && handshake.database === database;
      if (method === 'mysql_native_password') return known && nativeCheck(password, scramble, response);
      if (!known || !sha2Check(password, scramble, response)) return false;
      if (cached) {
        send(seq, [Buffer.from([0x01, 0x03])]);
        seq += 1;
        return true;
      }
      send(seq, [Buffer.from([0x01, 0x04])]);
      seq += 1;
      const full = await reader.next();
      if (full === null) return false;
      connection.packets.push(full);
      seq = full.seq + 1;
      connection.fullPassword = full.payload;
      return full.payload.equals(nul(password));
    });
    const loggedIn = await answerLogin(connection, handshake, { send: (payloads) => { send(seq, payloads); seq += payloads.length; }, reader });
    if (loggedIn === null) return;
    if (!loggedIn) {
      send(seq, [errPacket(1045, '28000', `Access denied for user '${handshake.user}'@'localhost' (using password: YES)`)]);
      stream.end();
      return;
    }
    send(seq, [okPacket()]);
    for (;;) {
      const command = await reader.next();
      if (command === null) return;
      connection.packets.push(command);
      if (command.payload[0] === 0x01) {
        connection.closedByClient = true;
        stream.end();
        return;
      }
      const sql = command.payload.subarray(1).toString('utf8');
      connection.commands.push(sql);
      connection.write = (bytes) => stream.write(bytes);
      const answer = await onQuery(sql, connection, command.seq + 1);
      if (answer === undefined) continue;
      if (answer === null) {
        stream.destroy();
        return;
      }
      stream.write(Buffer.isBuffer(answer) ? answer : packets(command.seq + 1, answer));
    }
  };
  const server = net.createServer((socket) => {
    sockets.add(socket);
    socket.on('error', () => {});
    serve(socket).catch(() => socket.destroy());
  });
  await new Promise((resolve) => { server.listen(0, '127.0.0.1', resolve); });
  return {
    port: server.address().port,
    connections,
    async close() {
      for (const socket of sockets) socket.destroy();
      await new Promise((resolve) => { server.close(resolve); });
    },
  };
}
