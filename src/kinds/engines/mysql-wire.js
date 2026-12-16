import crypto from 'node:crypto';
import { WireError, useTls } from './wire.js';

// The MySQL protocol, which MariaDB speaks too, for the built-in client: the reader of packets, the greeting, TLS,
// the login with mysql_native_password or caching_sha2_password, the settings of the session, one statement through
// the text protocol, and its results printed as the mysql program prints them with --batch. Every byte the server
// sends is hostile: each length is checked against the packet before anything is taken from it, and a message that is
// not expected at its place ends the call.

// The most a message of several packets may hold: 16 MiB, the largest packet the client tells the server it takes, as
// the mysql program takes by default. A row is printed from one buffer, so its size bounds the memory of a call.
export const MAX_MESSAGE = 16 * 1024 * 1024;
// The rows of a result at most, as the mysql kind sets them.
export const ROW_LIMIT = 1000;
// The collation of the login: utf8mb4_general_ci.
const COLLATION = 45;
const MAX_PACKET = 0xffffff;
const MAX_COLUMNS = 4096;
// The most that a message of the login, a setting, an OK or the definition of a column may hold: 4096 columns of
// such definitions stay within 16 MiB, whatever the server sends.
const SMALL = 4096;
const CLIENT_MAX_PACKET = MAX_MESSAGE;

export const CAPS = {
  LONG_PASSWORD: 0x1,
  LONG_FLAG: 0x4,
  CONNECT_WITH_DB: 0x8,
  PROTOCOL_41: 0x200,
  SSL: 0x800,
  TRANSACTIONS: 0x2000,
  SECURE_CONNECTION: 0x8000,
  MULTI_RESULTS: 0x20000,
  PLUGIN_AUTH: 0x80000,
};
// What the client asks for when the server offers it. MULTI_STATEMENTS, LOCAL_FILES, compression, DEPRECATE_EOF,
// SESSION_TRACK, QUERY_ATTRIBUTES, OPTIONAL_RESULTSET_METADATA, CONNECT_ATTRS and the extensions of MariaDB stay off.
const WANTED = CAPS.LONG_PASSWORD | CAPS.LONG_FLAG | CAPS.CONNECT_WITH_DB | CAPS.PROTOCOL_41 | CAPS.TRANSACTIONS
  | CAPS.SECURE_CONNECTION | CAPS.PLUGIN_AUTH | CAPS.MULTI_RESULTS;
// What the server must offer: the protocol of MySQL 5.5 and later.
const NEEDED = CAPS.CONNECT_WITH_DB | CAPS.PROTOCOL_41 | CAPS.SECURE_CONNECTION | CAPS.PLUGIN_AUTH;
const MORE_RESULTS = 0x8;

const NATIVE = 'mysql_native_password';
const SHA2 = 'caching_sha2_password';
const CLEAR = 'mysql_clear_password';
const SHA256 = 'sha256_password';
const METHOD_NAME = /^[A-Za-z0-9_.-]{1,64}$/;

const TOO_OLD = 'the server does not speak the protocol of MySQL 5.5 or later; use the program';
const NO_FILE = 'the server asked for a file of this machine; the built-in client sends none';
const SHA256_TEXT = 'the server asks for the login method sha256_password, which the built-in client does not speak; use the program, or check the user: a MySQL server names it for some users that do not exist';
const CLEAR_TEXT = 'the server asked for the password in plain text (mysql_clear_password); the built-in client never sends it; use the program';
// The long form comes without TLS only from a server that offers none (prefer). A MySQL server also asks for it for a
// wrong password, as the fast form cannot pass then, and for some users that do not exist; MariaDB 11.4 keeps no cache
// and asks at every login.
const FULL_NEEDS_TLS = 'the server asked for the password itself (the long form of caching_sha2_password), which the built-in client sends only over TLS, and this server offers no TLS; turn TLS on in the server. A MySQL server also asks for it for a wrong password or for some users that do not exist, and, for a right one, until a login by hand with mysql --get-server-public-key has filled its cache; MariaDB 11.4 asks for it at every login';
const SWITCHED_TWICE = 'the server asked to change the login method twice';
const LOCKED = 'the account of the user is locked; an administrator of the server unlocks it with ALTER USER ... ACCOUNT UNLOCK';
const TOO_LONG = 'the statement is longer than 16 MiB';
const LOGIN_TEXTS = {
  1045: 'the server refused the user or the password',
  1044: 'the user may not use the database',
  1049: 'the server does not know the database',
  1129: 'the server blocks this host after many connection errors',
  1130: 'the server does not let this host connect',
  3159: 'the server requires TLS for this user',
  1040: 'the server has too many connections',
  1203: 'the server has too many connections',
  // The client does not say that it can handle an expired password, so the server refuses the login with 1862.
  1862: 'the password of the user has expired; set a new one with the program (ALTER USER), then give that one to ksproxy',
  // 3118 in MySQL, 4151 in MariaDB.
  3118: LOCKED,
  4151: LOCKED,
  3955: 'the account of the user is locked for a while after too many failed logins; check the password that ksproxy gives, then wait, or have an administrator of the server unlock it with ALTER USER ... ACCOUNT UNLOCK',
};
const LOGIN_FAILED = 'the login failed';
// The settings of the session, each sent alone, each needing its OK before the next.
const NAMES = 'SET NAMES utf8mb4';
const SELECT_LIMIT = `SET SESSION sql_select_limit=${ROW_LIMIT}`;
const READ_ONLY = 'SET SESSION TRANSACTION READ ONLY';

const refuse = (detail) => new WireError(`the answer of the server could not be read: ${detail}`);

// The fields of one payload, read in order. Each read checks that the bytes are there first.
export class Cursor {
  constructor(payload) {
    this.payload = payload;
    this.at = 0;
  }

  need(n) {
    if (n > this.payload.length - this.at) throw refuse('a message is shorter than its fields');
  }

  u8() {
    this.need(1);
    this.at += 1;
    return this.payload[this.at - 1];
  }

  u16() {
    this.need(2);
    this.at += 2;
    return this.payload.readUInt16LE(this.at - 2);
  }

  u32() {
    this.need(4);
    this.at += 4;
    return this.payload.readUInt32LE(this.at - 4);
  }

  bytes(n) {
    this.need(n);
    this.at += n;
    return this.payload.subarray(this.at - n, this.at);
  }

  // A text that ends with a NUL; end: the end of the payload may end it too.
  nulText({ end = false } = {}) {
    const stop = this.payload.indexOf(0, this.at);
    if (stop === -1 && !end) throw refuse('a text does not end');
    const text = this.payload.subarray(this.at, stop === -1 ? this.payload.length : stop);
    this.at = stop === -1 ? this.payload.length : stop + 1;
    return text;
  }

  // An integer of the length-encoded form; 0xfb is NULL, which only a value of a row may be (nullable).
  lenInt({ nullable = false } = {}) {
    const first = this.u8();
    if (first < 0xfb) return first;
    if (first === 0xfb && nullable) return null;
    if (first === 0xfc) return this.u16();
    if (first === 0xfd) {
      const low = this.u16();
      return low + this.u8() * 0x10000;
    }
    if (first === 0xfe) {
      const low = this.u32();
      const high = this.u32();
      if (high > 0x1fffff) throw refuse('a number is too large');
      return high * 0x100000000 + low;
    }
    throw refuse('a number is not valid');
  }

  // Bytes after their length; null for NULL when nullable.
  lenBytes({ nullable = false } = {}) {
    const n = this.lenInt({ nullable });
    return n === null ? null : this.bytes(n);
  }

  rest() {
    return this.bytes(this.payload.length - this.at);
  }

  // The payload must be read to its end.
  end() {
    if (this.at !== this.payload.length) throw refuse('a message holds more than its fields');
  }
}

// The next message: a length of three bytes and a sequence number, which must be the one expected, then the payload.
// A payload of 0xffffff bytes goes on in the next packet; all of them together may hold max bytes at most.
export async function readPacket(wire, state, max = MAX_MESSAGE) {
  const parts = [];
  let total = 0;
  for (;;) {
    const head = await wire.read(4);
    const length = head.readUIntLE(0, 3);
    if (head[3] !== state.seq) throw refuse('a packet is out of order');
    state.seq = (state.seq + 1) & 0xff;
    total += length;
    if (total > max) throw refuse(`a message is larger than ${max} bytes`);
    parts.push(await wire.read(length));
    if (length < MAX_PACKET) return parts.length === 1 ? parts[0] : Buffer.concat(parts);
  }
}

// One packet of the client, with the next sequence number. The payload is always below 16 MiB.
export function writePacket(wire, state, payload) {
  const head = Buffer.alloc(4);
  head.writeUIntLE(payload.length, 0, 3);
  head[3] = state.seq;
  state.seq = (state.seq + 1) & 0xff;
  wire.write(Buffer.concat([head, payload]));
}

const hash = (name, ...parts) => crypto.createHash(name).update(Buffer.concat(parts)).digest();
const xor = (a, b) => Buffer.from(a.map((byte, i) => byte ^ b[i]));

// The answer of mysql_native_password: sha1(password) XOR sha1(scramble + sha1(sha1(password))); empty for no password.
export function nativePassword(password, scramble) {
  if (password === '') return Buffer.alloc(0);
  const stage1 = hash('sha1', Buffer.from(password, 'utf8'));
  return xor(stage1, hash('sha1', scramble, hash('sha1', stage1)));
}

// The fast answer of caching_sha2_password: sha256(password) XOR sha256(sha256(sha256(password)) + scramble); empty
// for no password.
export function cachingSha2Password(password, scramble) {
  if (password === '') return Buffer.alloc(0);
  const stage1 = hash('sha256', Buffer.from(password, 'utf8'));
  return xor(stage1, hash('sha256', hash('sha256', stage1), scramble));
}

const METHODS = { [NATIVE]: nativePassword, [SHA2]: cachingSha2Password };

// The error of a login method that the built-in client does not answer; its name only when it looks like one.
// sha256_password is also what a MySQL server names for some users that do not exist, so its text says to check the user.
function methodError(name) {
  if (name === CLEAR) return new WireError(CLEAR_TEXT);
  if (name === SHA256) return new WireError(SHA256_TEXT);
  const named = METHOD_NAME.test(name) ? `the login method ${name}` : 'a login method';
  return new WireError(`the server asks for ${named}, which the built-in client does not speak; use the program`);
}

// An ERR packet: its number, its SQLSTATE (HY000 when it has none) and its message, as bytes.
export function readError(payload) {
  const cursor = new Cursor(payload);
  cursor.u8();
  const code = cursor.u16();
  let state = 'HY000';
  if (payload[cursor.at] === 0x23) {
    cursor.u8();
    state = cursor.bytes(5).toString('latin1');
    if (!/^[0-9A-Z]{5}$/.test(state)) throw refuse('an error has a SQLSTATE that is not valid');
  }
  return { code, state, message: cursor.rest() };
}

// The fixed text of a login that the server refused, by the number of its error; never what the server wrote.
const loginError = (payload) => new WireError(LOGIN_TEXTS[readError(payload).code] ?? LOGIN_FAILED);

// The greeting of the server: protocol 10, its capabilities, the scramble of 20 bytes and its login method. An error
// in its place is a refused login.
export function readGreeting(payload) {
  const cursor = new Cursor(payload);
  const protocol = cursor.u8();
  if (protocol === 0xff) throw loginError(payload);
  if (protocol !== 10) throw new WireError(TOO_OLD);
  cursor.nulText();
  cursor.u32();
  const first = cursor.bytes(8);
  cursor.u8();
  const low = cursor.u16();
  if (cursor.at === payload.length) throw new WireError(TOO_OLD);
  cursor.u8();
  cursor.u16();
  const caps = (low | (cursor.u16() << 16)) >>> 0;
  const scrambleLength = cursor.u8();
  cursor.bytes(10);
  if ((caps & NEEDED) !== NEEDED) throw new WireError(TOO_OLD);
  const second = cursor.bytes(Math.max(13, scrambleLength - 8));
  const plugin = cursor.nulText({ end: true }).toString('latin1');
  const scramble = Buffer.concat([first, second.subarray(0, 12)]);
  return { caps, scramble, plugin };
}

// The 32 bytes that start a handshake response and that the request for TLS is made of.
function responseHead(flags) {
  const head = Buffer.alloc(32);
  head.writeUInt32LE(flags >>> 0, 0);
  head.writeUInt32LE(CLIENT_MAX_PACKET, 4);
  head[8] = COLLATION;
  return head;
}

// The handshake response: the head, the user, the login answer after its length, the database and the method.
export function handshakeResponse(flags, { user, database }, plugin, auth) {
  return Buffer.concat([
    responseHead(flags), Buffer.from(user, 'utf8'), Buffer.from([0, auth.length]), auth, Buffer.from(database, 'utf8'), Buffer.from([0]),
    Buffer.from(plugin, 'latin1'), Buffer.from([0]),
  ]);
}

// The greeting, then TLS when useTls says so, after the request for TLS. Gives the session: the sequence state, the
// greeting and whether the connection is secure.
export async function greet(wire, request) {
  const state = { seq: 0 };
  const greeting = readGreeting(await readPacket(wire, state, SMALL));
  const secure = useTls(request, (greeting.caps & CAPS.SSL) !== 0);
  const flags = ((greeting.caps & WANTED) | (secure ? CAPS.SSL : 0)) >>> 0;
  if (secure) {
    writePacket(wire, state, responseHead(flags));
    await wire.startTls(request);
  }
  return {
    state, greeting, flags, secure,
  };
}

// The login: the answer of the greeting's method, or for a method it does not speak (sha256_password, client_ed25519,
// mysql_clear_password) the answer of caching_sha2_password under its own name, which the MySQL client names in that
// case too: a MySQL server then asks again under the user's own method, and a server that takes the first answer gets
// a valid one. An empty answer under the greeting's name would be taken for an empty password by sha256_password, a
// refused login the server counts. Then at most one change of the method, and for caching_sha2_password its fast
// form, or its long form, which hands over the password, over TLS only. mysql_clear_password is never answered.
// Anything else ends the call.
export async function login(wire, request, session) {
  const { state, greeting, flags } = session;
  let method = Object.hasOwn(METHODS, greeting.plugin) ? greeting.plugin : SHA2;
  writePacket(wire, state, handshakeResponse(flags, request, method, METHODS[method](request.password, greeting.scramble)));
  let switched = false;
  let more = false;
  for (;;) {
    const payload = await readPacket(wire, state, SMALL);
    const kind = payload[0];
    if (kind === 0x00) {
      okStatus(payload);
      return;
    }
    if (kind === 0xff) throw loginError(payload);
    if (kind === 0xfe && !switched && !more) {
      switched = true;
      const cursor = new Cursor(payload);
      cursor.u8();
      const name = cursor.nulText().toString('latin1');
      if (!Object.hasOwn(METHODS, name)) throw methodError(name);
      let data = cursor.rest();
      if (data.length === 21 && data[20] === 0) data = data.subarray(0, 20);
      if (data.length !== 20) throw refuse('a new login method came without a scramble of 20 bytes');
      method = name;
      writePacket(wire, state, METHODS[method](request.password, data));
    } else if (kind === 0xfe && switched) {
      throw new WireError(SWITCHED_TWICE);
    } else if (kind === 0x01 && method === SHA2 && !more && payload.length === 2 && (payload[1] === 3 || payload[1] === 4)) {
      more = true;
      if (payload[1] === 4) {
        if (!session.secure) throw new WireError(FULL_NEEDS_TLS);
        writePacket(wire, state, Buffer.concat([Buffer.from(request.password, 'utf8'), Buffer.from([0])]));
      }
    } else {
      throw refuse('a message of the login was not expected');
    }
  }
}

// The status of an OK packet: affected rows and the last id, then the status flags.
function okStatus(payload) {
  const cursor = new Cursor(payload);
  cursor.u8();
  cursor.lenInt();
  cursor.lenInt();
  return cursor.u16();
}

// The status of an EOF packet, which is exactly 5 bytes.
function eofStatus(payload) {
  if (payload.length !== 5) throw refuse('an end of rows is not valid');
  return payload.readUInt16LE(3);
}

// One statement through COM_QUERY, with sequence numbers from 0.
function query(wire, statement) {
  const state = { seq: 0 };
  const text = Buffer.from(statement, 'utf8');
  if (text.length + 1 >= MAX_PACKET) throw new WireError(TOO_LONG);
  writePacket(wire, state, Buffer.concat([Buffer.from([0x03]), text]));
  return state;
}

// A setting of the session: its OK, or the call ends before the statement is sent.
async function setting(wire, statement) {
  const state = query(wire, statement);
  const payload = await readPacket(wire, state, SMALL);
  if (payload[0] !== 0x00) throw new WireError(`the server did not take ${statement}; the statement was not sent`);
  okStatus(payload);
}

const ESCAPES = {
  0x5c: 0x5c, 0x09: 0x74, 0x0a: 0x6e, 0x00: 0x30,
};

// A value as mysql --batch prints it: a backslash, a tab, a newline and a NUL written out; NULL as NULL. The bytes to
// write out are counted first, so the line is one buffer of its final size, made in one pass.
export function printValue(value) {
  if (value === null) return Buffer.from('NULL');
  let count = 0;
  for (const byte of value) if (ESCAPES[byte] !== undefined) count += 1;
  if (count === 0) return value;
  const out = Buffer.alloc(value.length + count);
  let at = 0;
  for (const byte of value) {
    const letter = ESCAPES[byte];
    if (letter === undefined) {
      out[at] = byte;
      at += 1;
    } else {
      out[at] = 0x5c;
      out[at + 1] = letter;
      at += 2;
    }
  }
  return out;
}

// One line of tab-separated fields.
const line = (fields) => Buffer.concat([...fields.flatMap((field, i) => (i === 0 ? [field] : [Buffer.from('\t'), field])), Buffer.from('\n')]);

// The line of a row, its values printed with printValue.
export const printRow = (values) => line(values.map(printValue));

// The line of the names of the columns, written out as values are, so that a name with a tab, a line end or a NUL
// makes no column or row of its own. The mysql program writes names as they are; here the answer counts more.
export const printNames = (names) => line(names.map(printValue));

// The name of a column from its definition, which is read to its end.
function columnName(payload) {
  const cursor = new Cursor(payload);
  for (let i = 0; i < 4; i += 1) cursor.lenBytes();
  const name = cursor.lenBytes();
  cursor.lenBytes();
  if (cursor.lenInt() !== 0x0c) throw refuse('a column has fields of another length');
  cursor.bytes(12);
  cursor.end();
  return name;
}

// The values of a row of count columns, read to its end.
function rowValues(payload, count) {
  const cursor = new Cursor(payload);
  const values = [];
  for (let i = 0; i < count; i += 1) values.push(cursor.lenBytes({ nullable: true }));
  cursor.end();
  return values;
}

// The ERR of the statement, as the program writes it.
const errorLine = ({ code, state, message }) => Buffer.concat([Buffer.from(`ERROR ${code} (${state}) at line 1: `), message, Buffer.from('\n')]);

// Writes to out and waits when it asks to.
async function emit(out, data) {
  if (!out.write(data)) await new Promise((resolve) => { out.once('drain', resolve); });
}

// What printResult gives when the output limit was passed.
const FULL = Symbol('full');

// The lines of a call on stdout and stderr, and whether stdout passed limit bytes, the output limit of the call:
// runClient cuts the call there, so the rows after it would never be shown.
function printer({ stdout, stderr }, limit) {
  let written = 0;
  return {
    async line(data) {
      written += data.length;
      await emit(stdout, data);
    },
    full: () => written > limit,
    error: (data) => emit(stderr, data),
  };
}

// One result: the names, then the rows until the end of rows, or an error. Gives the status, null after an error, or
// FULL once the lines passed the output limit, without reading on.
async function printResult(wire, state, payload, print) {
  const cursor = new Cursor(payload);
  const count = cursor.lenInt();
  cursor.end();
  if (count > MAX_COLUMNS) throw refuse('a result has a number of columns that is not valid');
  const names = [];
  for (let i = 0; i < count; i += 1) names.push(columnName(await readPacket(wire, state, SMALL)));
  const eof = await readPacket(wire, state, SMALL);
  if (eof[0] !== 0xfe) throw refuse('the columns do not end where they should');
  eofStatus(eof);
  await print.line(printNames(names));
  for (;;) {
    if (print.full()) return FULL;
    const row = await readPacket(wire, state);
    if (row[0] === 0xfe && row.length < 9) return eofStatus(row);
    if (row[0] === 0xff) {
      await print.error(errorLine(readError(row)));
      return null;
    }
    await print.line(printRow(rowValues(row, count)));
  }
}

// The settings of the session, then the statement as it is, its results printed until the last one, then the end.
// Gives exit code 0, or 1 after an error of the server, which is printed as the program prints it. Once stdout passed
// the output limit of the request (maxBytes, when it has one) the call reads no more and ends with the code so far;
// the connection is closed in the middle of the rows, without COM_QUIT.
export async function run(wire, request, session, out) {
  await setting(wire, NAMES);
  await setting(wire, SELECT_LIMIT);
  if (request.readOnly) await setting(wire, READ_ONLY);
  const print = printer(out, request.maxBytes ?? Infinity);
  const state = query(wire, request.statement);
  let code = 0;
  for (let more = true; more;) {
    const payload = await readPacket(wire, state);
    const kind = payload[0];
    if (kind === 0x00) {
      more = (okStatus(payload) & MORE_RESULTS) !== 0;
    } else if (kind === 0xff) {
      await print.error(errorLine(readError(payload)));
      code = 1;
      more = false;
    } else if (kind === 0xfb) {
      throw new WireError(NO_FILE);
    } else if (kind === 0xfe) {
      throw refuse('a result was expected');
    } else {
      const status = await printResult(wire, state, payload, print);
      if (status === FULL) return code;
      code = status === null ? 1 : code;
      more = status !== null && (status & MORE_RESULTS) !== 0;
    }
  }
  writePacket(wire, { seq: 0 }, Buffer.from([0x01]));
  return code;
}

// The end of a connection that ran no statement, as the TLS check of open ends after its login.
export function quit(wire) {
  writePacket(wire, { seq: 0 }, Buffer.from([0x01]));
}

export const mysqlEngine = {
  greet, login, run, quit,
};
