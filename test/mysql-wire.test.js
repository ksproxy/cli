import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { Duplex } from 'node:stream';
import {
  CAPS, Cursor, MAX_MESSAGE, ROW_LIMIT, cachingSha2Password, handshakeResponse, mysqlEngine, nativePassword, printNames, printRow,
  printValue, readError, readGreeting, readPacket, writePacket,
} from '../src/kinds/engines/mysql-wire.js';
import { BUILTIN_SCRIPT as BUILTIN, answer, builtinInvocation } from '../src/kinds/engines/builtin-client.js';
import { runClient } from '../src/kinds/engines/command.js';
import { WireError } from '../src/kinds/engines/wire.js';
import { batchForms } from '../src/kinds/mysql/index.js';
import {
  AUTOCOMMIT, CAPS as SERVER, MORE_RESULTS, SCRAMBLE, SERVER_CAPS, eofPacket, errPacket, greeting, lenInt, lenText, mysqlServer,
  nativeCheck, okPacket, packet, packets, parseHandshake, resultSet, rowPacket, sha2Check, columnDef,
} from './fixtures/mysql-server.js';
import { caSigned } from './fixtures/self-signed.js';

// The MySQL protocol of the built-in client, against the stand-in server of fixtures/mysql-server.js, which has its
// own reader and checks the login as a real server does, and against bytes written by hand.

const PASSWORD = 'pw-My5QL-4b2d-unmistakable';
const servers = [];
after(async () => {
  for (const server of servers) await server.close();
});

async function server(options = {}) {
  const s = await mysqlServer({ password: PASSWORD, ...options });
  servers.push(s);
  return s;
}

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ksproxy-mysql-wire-'));
after(() => fs.rmSync(tmp, { recursive: true, force: true }));
const pair = caSigned('db1.example.com');
const caFile = path.join(tmp, 'ca.pem');
fs.writeFileSync(caFile, pair.caCert);
const keys = { cert: pair.cert, key: pair.key };

const sink = () => {
  const parts = [];
  return { write: (chunk) => { parts.push(Buffer.from(chunk)); return true; }, text: () => Buffer.concat(parts).toString('utf8'), buffer: () => Buffer.concat(parts) };
};

const requestOf = (fields = {}) => ({
  kind: 'mysql',
  host: '127.0.0.1',
  port: 3306,
  name: 'db1.example.com',
  user: 'agent_ro',
  password: PASSWORD,
  database: 'crm',
  tls: 'prefer',
  caFile: null,
  readOnly: true,
  statement: 'select 1',
  ...fields,
});

async function call(fields = {}, options = {}) {
  const stdout = sink();
  const stderr = sink();
  const code = await answer(JSON.stringify(requestOf(fields)), {
    stdout, stderr, loginMs: 2000, ...options,
  });
  return {
    code, stdout: stdout.text(), stderr: stderr.text(), raw: stdout.buffer(),
  };
}

const through = (s, fields = {}, options = {}) => call({ port: s.port, ...fields }, options);

// A connect hook whose socket gives the bytes of a server, then ends unless end is false; what the client writes is
// kept in written.
function scripted(bytes, written = [], { end = true } = {}) {
  return () => {
    const socket = new Duplex({
      read() {},
      write(chunk, encoding, done) {
        written.push(chunk);
        done();
      },
    });
    setImmediate(() => socket.emit('connect'));
    setTimeout(() => {
      if (bytes.length > 0) socket.push(bytes);
      if (end) socket.push(null);
    }, 1);
    return socket;
  };
}

// A wire stand-in for readPacket: reads come from bytes; past their end the server closed the connection.
function bytesWire(bytes) {
  let at = 0;
  return {
    async read(n) {
      if (at + n > bytes.length) throw new WireError('the server closed the connection');
      at += n;
      return bytes.subarray(at - n, at);
    },
  };
}

// Waits until check() is true, at most 5 seconds.
async function waitFor(check) {
  const until = Date.now() + 5000;
  while (!check()) {
    if (Date.now() > until) throw new Error('waited in vain');
    await new Promise((resolve) => { setTimeout(resolve, 5); });
  }
}

const refused = (detail) => `the answer of the server could not be read: ${detail}`;
const throwsRefusal = (fn, detail) => assert.throws(fn, (err) => {
  assert.ok(err instanceof WireError);
  assert.equal(err.message, refused(detail));
  return true;
});

// The login of the transcripts below: caching_sha2_password in its fast form, without TLS.
const LOGIN = Buffer.concat([
  packet(0, greeting({ caps: SERVER_CAPS & ~SERVER.SSL })), packet(2, Buffer.from([0x01, 0x03])), packet(3, okPacket()),
]);
const SETTINGS = Buffer.concat([packet(1, okPacket()), packet(1, okPacket()), packet(1, okPacket())]);

test('the limits: 1000 rows a result, 16 MiB a message, the largest packet the client says it takes', () => {
  assert.equal(ROW_LIMIT, 1000);
  assert.equal(MAX_MESSAGE, 16 * 1024 * 1024);
});

test('the two login answers pass the check of a server, which holds only the hash it stores', () => {
  // The stored form of mysql_native_password for the password "password", as MySQL's PASSWORD() printed it.
  const sha1 = (data) => crypto.createHash('sha1').update(data).digest();
  assert.equal(sha1(sha1(Buffer.from('password'))).toString('hex').toUpperCase(), '2470C0C06DEE42FD1618BB99005ADCA2EC9D1E19');
  for (const password of ['password', PASSWORD, 'pässwörd ✓', 'a\tb\\c']) {
    const scramble = crypto.randomBytes(20);
    assert.equal(nativePassword(password, scramble).length, 20);
    assert.equal(nativeCheck(password, scramble, nativePassword(password, scramble)), true);
    assert.equal(nativeCheck(`${password}x`, scramble, nativePassword(password, scramble)), false);
    assert.equal(cachingSha2Password(password, scramble).length, 32);
    assert.equal(sha2Check(password, scramble, cachingSha2Password(password, scramble)), true);
    assert.equal(sha2Check(password, crypto.randomBytes(20), cachingSha2Password(password, scramble)), false);
  }
  assert.deepEqual(nativePassword('', SCRAMBLE), Buffer.alloc(0));
  assert.deepEqual(cachingSha2Password('', SCRAMBLE), Buffer.alloc(0));
});

test('Cursor reads each field after checking that its bytes are there', () => {
  const cursor = new Cursor(Buffer.from([
    7, 1, 2, 1, 2, 3, 4, 0x61, 0x62, 0, 0xfc, 0x34, 0x12, 0xfd, 1, 2, 3, 0xfe, 1, 0, 0, 0, 0, 0, 0, 0, 0xfb, 2, 0x78, 0x79, 0x7a,
  ]));
  assert.equal(cursor.u8(), 7);
  assert.equal(cursor.u16(), 0x0201);
  assert.equal(cursor.u32(), 0x04030201);
  assert.equal(cursor.nulText().toString(), 'ab');
  assert.equal(cursor.lenInt(), 0x1234);
  assert.equal(cursor.lenInt(), 0x030201);
  assert.equal(cursor.lenInt(), 1);
  assert.equal(cursor.lenBytes({ nullable: true }), null);
  assert.equal(cursor.lenBytes().toString(), 'xy');
  assert.equal(cursor.rest().toString(), 'z');
  cursor.end();
  assert.equal(new Cursor(Buffer.from('end')).nulText({ end: true }).toString(), 'end');
  const big = Buffer.from([0xfe, 0, 0, 0, 0, 0xff, 0xff, 0x1f, 0]);
  assert.equal(new Cursor(big).lenInt(), 0x1fffff * 0x100000000);
});

test('Cursor refuses a field past the end, a NULL where none may be, a number too large and bytes left over', () => {
  throwsRefusal(() => new Cursor(Buffer.alloc(0)).u8(), 'a message is shorter than its fields');
  throwsRefusal(() => new Cursor(Buffer.from([1])).u16(), 'a message is shorter than its fields');
  throwsRefusal(() => new Cursor(Buffer.from([1, 2, 3])).u32(), 'a message is shorter than its fields');
  throwsRefusal(() => new Cursor(Buffer.from([5, 1])).lenBytes(), 'a message is shorter than its fields');
  throwsRefusal(() => new Cursor(Buffer.from([0xfc, 0xff, 0xff])).lenBytes(), 'a message is shorter than its fields');
  throwsRefusal(() => new Cursor(Buffer.from('abc')).nulText(), 'a text does not end');
  throwsRefusal(() => new Cursor(Buffer.from([0xfb])).lenInt(), 'a number is not valid');
  throwsRefusal(() => new Cursor(Buffer.from([0xff])).lenInt(), 'a number is not valid');
  throwsRefusal(() => new Cursor(Buffer.from([0xfe, 0, 0, 0, 0, 0, 0, 0x20, 0])).lenInt(), 'a number is too large');
  throwsRefusal(() => new Cursor(Buffer.from([0xfd, 1, 2])).lenInt(), 'a message is shorter than its fields');
  throwsRefusal(() => new Cursor(Buffer.from([1, 2])).end(), 'a message holds more than its fields');
});

test('readPacket checks the sequence number, joins a message of several packets, and stops at the limit before reading on', async () => {
  const state = { seq: 0 };
  assert.deepEqual(await readPacket(bytesWire(packet(0, Buffer.from('ab'))), state), Buffer.from('ab'));
  assert.equal(state.seq, 1);
  await assert.rejects(readPacket(bytesWire(packet(5, Buffer.from('ab'))), { seq: 0 }), { message: refused('a packet is out of order') });
  const wrapping = { seq: 255 };
  await readPacket(bytesWire(packet(255, Buffer.alloc(0))), wrapping);
  assert.equal(wrapping.seq, 0);
  const full = Buffer.alloc(0xffffff, 0x61);
  const joined = Buffer.concat([packet(0, full), packet(1, Buffer.from('b'))]);
  const message = await readPacket(bytesWire(joined), { seq: 0 });
  assert.equal(message.length, 0x1000000);
  assert.equal(message.at(-1), 0x62);
  // A message that would pass the limit ends at the head of the packet that passes it.
  const endless = Buffer.concat([packet(0, full), Buffer.from([0xff, 0xff, 0xff, 1])]);
  await assert.rejects(readPacket(bytesWire(endless), { seq: 0 }, 0x1000000), { message: refused('a message is larger than 16777216 bytes') });
});

test('writePacket writes the length and the next sequence number', () => {
  const written = [];
  const state = { seq: 254 };
  writePacket({ write: (data) => written.push(data) }, state, Buffer.from('xyz'));
  writePacket({ write: (data) => written.push(data) }, state, Buffer.alloc(0));
  assert.deepEqual(written, [Buffer.from([3, 0, 0, 254, 0x78, 0x79, 0x7a]), Buffer.from([0, 0, 0, 255])]);
  assert.equal(state.seq, 0);
});

test('readGreeting takes protocol 10 with the protocol of MySQL 5.5 and later, and its scramble of 20 bytes', () => {
  const read = readGreeting(greeting());
  assert.equal(read.caps, SERVER_CAPS);
  assert.deepEqual(read.scramble, SCRAMBLE);
  assert.equal(read.plugin, 'caching_sha2_password');
  // A method name without its NUL at the end, as some servers send it.
  assert.equal(readGreeting(greeting({ plugin: 'mysql_native_password' }).subarray(0, -1)).plugin, 'mysql_native_password');
  const tooOld = 'the server does not speak the protocol of MySQL 5.5 or later; use the program';
  assert.throws(() => readGreeting(greeting({ protocol: 9 })), { message: tooOld });
  for (const missing of [SERVER.PROTOCOL_41, SERVER.SECURE_CONNECTION, SERVER.PLUGIN_AUTH, SERVER.CONNECT_WITH_DB]) {
    assert.throws(() => readGreeting(greeting({ caps: SERVER_CAPS & ~missing })), { message: tooOld });
  }
  const short = greeting();
  assert.throws(() => readGreeting(short.subarray(0, short.indexOf(0) + 1 + 4 + 8 + 1 + 2)), { message: tooOld });
  throwsRefusal(() => readGreeting(short.subarray(0, 20)), 'a message is shorter than its fields');
});

test('a greeting that is an error is a refused login, by the number of the error, without the text of the server', () => {
  const texts = [
    [1040, 'the server has too many connections'], [1203, 'the server has too many connections'], [1251, 'the login failed'],
    [1044, 'the user may not use the database'], [1129, 'the server blocks this host after many connection errors'],
    [1130, 'the server does not let this host connect'], [3159, 'the server requires TLS for this user'],
    [1045, 'the server refused the user or the password'], [1049, 'the server does not know the database'],
  ];
  for (const [code, text] of texts) {
    assert.throws(() => readGreeting(errPacket(code, 'HY000', `secret ${PASSWORD}`)), { message: text });
  }
  const plain = Buffer.concat([Buffer.from([0xff, 0x69, 0x04]), Buffer.from('Host is blocked')]);
  assert.throws(() => readGreeting(plain), { message: 'the server blocks this host after many connection errors' });
});

test('readError reads the number, the SQLSTATE and the message, and refuses a SQLSTATE that is not one', () => {
  assert.deepEqual(readError(errPacket(1146, '42S02', "Table 'crm.x' doesn't exist")), { code: 1146, state: '42S02', message: Buffer.from("Table 'crm.x' doesn't exist") });
  assert.deepEqual(readError(Buffer.from([0xff, 1, 0, 0x6e, 0x6f])), { code: 1, state: 'HY000', message: Buffer.from('no') });
  throwsRefusal(() => readError(errPacket(1, 'ab\ncd', 'x')), 'an error has a SQLSTATE that is not valid');
  throwsRefusal(() => readError(Buffer.from([0xff, 1, 0, 0x23, 0x34])), 'a message is shorter than its fields');
});

test('handshakeResponse holds the flags, 16 MiB, collation 45, the user, the answer, the database and the method', () => {
  const auth = Buffer.alloc(32, 7);
  const parsed = parseHandshake(handshakeResponse(0x000aa20d, { user: 'agent_ro', database: 'crm' }, 'caching_sha2_password', auth));
  assert.equal(parsed.flags, 0x000aa20d);
  assert.equal(parsed.maxPacket, 16 * 1024 * 1024);
  assert.equal(parsed.charset, 45);
  assert.equal(parsed.user, 'agent_ro');
  assert.deepEqual(parsed.auth, auth);
  assert.equal(parsed.database, 'crm');
  assert.equal(parsed.plugin, 'caching_sha2_password');
  assert.deepEqual(parsed.rest, Buffer.alloc(0));
});

test('printValue writes a backslash, a tab, a newline and a NUL out, and NULL for no value; the names are written out the same way', () => {
  assert.deepEqual(printValue(null), Buffer.from('NULL'));
  assert.deepEqual(printValue(Buffer.alloc(0)), Buffer.alloc(0));
  assert.deepEqual(printValue(Buffer.from('a\\b\tc\nd\0e\rf')), Buffer.from('a\\\\b\\tc\\nd\\0e\rf'));
  assert.deepEqual(printValue(Buffer.from([0xff, 0x00, 0x80])), Buffer.from([0xff, 0x5c, 0x30, 0x80]));
  assert.deepEqual(printRow([Buffer.from('1'), null, Buffer.from('')]), Buffer.from('1\tNULL\t\n'));
  assert.deepEqual(printNames([Buffer.from('a\tb'), Buffer.from('c\nd\0e\\f')]), Buffer.from('a\\tb\tc\\nd\\0e\\\\f\n'));
});

test('printValue takes a large value full of bytes to write out in one pass, and gives a value without them as it is', () => {
  const plain = Buffer.from('plain value');
  assert.equal(printValue(plain), plain);
  const started = Date.now();
  const printed = printValue(Buffer.alloc(16 * 1024 * 1024, 0x5c));
  assert.equal(printed.length, 32 * 1024 * 1024);
  assert.ok(printed.every((byte) => byte === 0x5c));
  assert.ok(Date.now() - started < 10000);
});

test('a password in a row is printed in one of the forms that the mysql kind hides', () => {
  const passwords = [PASSWORD, 'p\\w', 'p\tw', 'p\nw', 'p\0w', 'p"w', '{"a":"\\b"}'];
  for (const password of passwords) {
    const printed = printValue(Buffer.from(password)).toString();
    assert.ok(printed === password || batchForms(password).includes(printed), password);
    const json = JSON.stringify({ secret: password });
    const inJson = printValue(Buffer.from(json)).toString();
    const forms = [password, ...batchForms(password)];
    assert.ok(forms.some((form) => inJson.includes(form)), `JSON with ${password}`);
  }
});

test('a call: the login of caching_sha2_password, the settings one by one, the statement as it is, its rows and the end', async () => {
  const s = await server({
    onQuery: (sql) => (sql.startsWith('select') ? resultSet(['id', 'name'], [['1', 'Ann'], ['2', null]]) : [okPacket()]),
  });
  const result = await through(s, { statement: 'select id, name from customers where id < 3' });
  assert.deepEqual(result, {
    code: 0, stdout: 'id\tname\n1\tAnn\n2\tNULL\n', stderr: '', raw: Buffer.from('id\tname\n1\tAnn\n2\tNULL\n'),
  });
  const [connection] = s.connections;
  assert.deepEqual(connection.commands, [
    'SET NAMES utf8mb4', 'SET SESSION sql_select_limit=1000', 'SET SESSION TRANSACTION READ ONLY', 'select id, name from customers where id < 3',
  ]);
  assert.equal(connection.handshake.plugin, 'caching_sha2_password');
  await waitFor(() => connection.closedByClient);
  assert.equal(connection.tls, false);
});

test('the flags: those the client wants and the server offers, never multiple statements, local files or the newer forms', async () => {
  const s = await server();
  await through(s);
  const { flags } = s.connections[0].handshake;
  const expected = SERVER.LONG_PASSWORD | SERVER.LONG_FLAG | SERVER.CONNECT_WITH_DB | SERVER.PROTOCOL_41 | SERVER.TRANSACTIONS
    | SERVER.SECURE_CONNECTION | SERVER.PLUGIN_AUTH | SERVER.MULTI_RESULTS;
  assert.equal(flags, expected);
  assert.equal(CAPS.MULTI_RESULTS, SERVER.MULTI_RESULTS);
  // A MariaDB server says so by leaving out LONG_PASSWORD; the client then leaves it out too.
  const mariadb = await server({ greet: { caps: SERVER_CAPS & ~SERVER.SSL & ~SERVER.LONG_PASSWORD } });
  await through(mariadb);
  assert.equal(mariadb.connections[0].handshake.flags, expected & ~SERVER.LONG_PASSWORD);
});

test('a target that may write gets no read-only setting', async () => {
  const s = await server();
  await through(s, { readOnly: false, statement: 'update t set a = 1' });
  assert.deepEqual(s.connections[0].commands, ['SET NAMES utf8mb4', 'SET SESSION sql_select_limit=1000', 'update t set a = 1']);
});

test('TLS: the request for TLS, then the login over TLS with the same flags and SSL', async () => {
  const s = await server({ tls: keys, cached: false });
  const result = await through(s, { tls: 'verify', caFile });
  assert.equal(result.code, 0);
  const [connection] = s.connections;
  assert.equal(connection.tls, true);
  assert.equal(connection.sslRequest.flags, connection.handshake.flags);
  assert.ok((connection.handshake.flags & SERVER.SSL) !== 0);
  assert.equal(connection.packets[0].seq, 1);
  assert.equal(connection.packets[1].seq, 2);
  // The long form of caching_sha2_password handed the password over, over TLS.
  assert.deepEqual(connection.fullPassword, Buffer.from(`${PASSWORD}\0`));
});

test('TLS: prefer uses TLS when it is offered, and goes on in plain text when it is not; require then ends the call', async () => {
  const secure = await server({ tls: keys });
  assert.equal((await through(secure, { tls: 'prefer' })).code, 0);
  assert.equal(secure.connections[0].tls, true);
  const plain = await server();
  assert.equal((await through(plain, { tls: 'prefer' })).code, 0);
  assert.equal(plain.connections[0].sslRequest, null);
  const required = await through(plain, { tls: 'require' });
  assert.deepEqual([required.code, required.stderr], [1, 'the server does not offer TLS\n']);
  await waitFor(() => plain.connections[1].closed);
  assert.equal(plain.connections[1].handshake, null, 'nothing was sent');
});

test('TLS: prefer with TLS offered and a handshake that fails ends the call, and never tries again without TLS', async () => {
  const s = await server({ greet: { caps: SERVER_CAPS } });
  const result = await through(s, { tls: 'prefer' });
  assert.deepEqual([result.code, result.stderr], [1, 'the TLS handshake with the server failed\n']);
  assert.equal(s.connections.length, 1);
  assert.notEqual(s.connections[0].sslRequest, null);
  await waitFor(() => s.connections[0].closed);
  assert.equal(s.connections[0].handshake, null, 'no login was sent');
});

test('TLS check: ok after a login, noTls and certificate before any login', async () => {
  const secure = await server({ tls: keys });
  const plain = await server();
  const check = (s, fields) => through(s, { statement: null, ...fields });
  assert.equal((await check(secure, { tls: 'verify', caFile })).stdout, '{"result":"ok"}\n');
  assert.equal((await check(secure, { tls: 'verify', caFile, name: 'db2.example.com' })).stdout, '{"result":"certificate"}\n');
  assert.equal((await check(plain, { tls: 'require' })).stdout, '{"result":"noTls"}\n');
  // The check that passed logged in, ran nothing and quit; the two others sent no login.
  await waitFor(() => secure.connections[0].closedByClient);
  assert.deepEqual(secure.connections[0].commands, []);
  assert.equal(secure.connections[1].handshake, null);
  assert.equal(plain.connections[0].handshake, null);
});

// The long form without TLS, which happens only when the server offers no TLS: its way out, and the other causes.
const FULL_NEEDS_TLS = 'the server asked for the password itself (the long form of caching_sha2_password), which the built-in client sends only over TLS, and this server offers no TLS; turn TLS on in the server. A MySQL server also asks for it for a wrong password or for some users that do not exist, and, for a right one, until a login by hand with mysql --get-server-public-key has filled its cache; MariaDB 11.4 asks for it at every login\n';
// A method that is not spoken; sha256_password is also what a MySQL server names for some users that do not exist.
const notSpoken = (named) => `the server asks for ${named}, which the built-in client does not speak; use the program`;
const SHA256_NOT_SPOKEN = 'the server asks for the login method sha256_password, which the built-in client does not speak; use the program, or check the user: a MySQL server names it for some users that do not exist';

test('the long form of caching_sha2_password without TLS ends the call and names the way out; the password is never sent', async () => {
  const s = await server({ cached: false });
  const result = await through(s);
  assert.equal(result.code, 1);
  assert.equal(result.stderr, FULL_NEEDS_TLS);
  await waitFor(() => s.connections[0].closed);
  const sent = Buffer.concat(s.connections[0].packets.map((p) => p.payload));
  assert.equal(sent.includes(Buffer.from(PASSWORD)), false);
});

// Answers recorded from real servers without TLS, with a made-up connection id and scramble: the greeting of
// MariaDB 11.4 (mysql_native_password, its own capabilities in the bytes kept free) and of MySQL 8.4
// (caching_sha2_password); a change of method with a scramble of 20 bytes and a NUL; the request for the long form.
const recorded = (hex) => Buffer.from(hex.replace(/\s/g, ''), 'hex');
const MARIADB_11_4 = recorded(`0a 31312e342e31342d4d6172696144422d756275323430342d6c6f6700 07000000 3031323334353637 00 fef7 08 0200 ff81 15
  000000000000 1d000000 38396162636465666768696a00 6d7973716c5f6e61746976655f70617373776f726400`);
const MYSQL_8_4 = recorded(`0a 382e342e313300 07000000 3031323334353637 00 fff7 08 0200 ff9f 15 00000000000000000000 38396162636465666768696a00
  63616368696e675f736861325f70617373776f726400`);
const changeTo = (plugin) => Buffer.concat([Buffer.from([0xfe]), Buffer.from(`${plugin}\0`), Buffer.from('ABCDEFGHIJKLMNOPQRST\0')]);
const LONG_FORM = Buffer.from([0x01, 0x04]);

// A stand-in that greets with greet and answers the handshake with one packet, then keeps what the client sends next.
function recordedServer(greet, answerOfLogin) {
  return server({
    greet: () => greet,
    login: async (connection, handshake, io) => {
      io.send([answerOfLogin]);
      const next = await io.reader.next();
      if (next !== null) {
        connection.packets.push(next);
        connection.authResponses.push(next.payload);
      }
      return null;
    },
  });
}

test('recorded answers: the long form without TLS from MariaDB 11.4, which asks for it at every login, and from MySQL 8.4 for a wrong password', async () => {
  // MariaDB changes to caching_sha2_password with a new scramble, takes its answer, and asks for the long form.
  const mariadb = await server({
    greet: () => MARIADB_11_4, switchTo: { plugin: 'caching_sha2_password', data: Buffer.from('ABCDEFGHIJKLMNOPQRST\0') }, cached: false,
  });
  const fromMariadb = await through(mariadb);
  assert.deepEqual([fromMariadb.code, fromMariadb.stderr], [1, FULL_NEEDS_TLS]);
  assert.equal(mariadb.connections[0].handshake.plugin, 'mysql_native_password');
  assert.deepEqual(mariadb.connections[0].authResponses.map((response) => response.length), [20, 32]);
  const mysql = await recordedServer(MYSQL_8_4, LONG_FORM);
  const fromMysql = await through(mysql, { password: 'not-the-password' });
  assert.deepEqual([fromMysql.code, fromMysql.stderr], [1, FULL_NEEDS_TLS]);
  for (const s of [mariadb, mysql]) {
    await waitFor(() => s.connections[0].closed);
    const sent = Buffer.concat(s.connections[0].packets.map((p) => p.payload));
    assert.equal(sent.includes(Buffer.from(PASSWORD)), false);
    assert.equal(sent.includes(Buffer.from('not-the-password')), false);
  }
});

test('recorded answer: MySQL 8.4 names sha256_password, a method of its own, for a user that does not exist', async () => {
  const s = await recordedServer(MYSQL_8_4, changeTo('sha256_password'));
  const result = await through(s, { user: 'nobody' });
  assert.deepEqual([result.code, result.stderr], [1, `${SHA256_NOT_SPOKEN}\n`]);
  await waitFor(() => s.connections[0].closed);
  assert.equal(s.connections[0].authResponses.length, 1, 'nothing answered the change');
});

test('mysql_native_password: as the method of the greeting, and as the one the server changes to', async () => {
  const direct = await server({ plugin: 'mysql_native_password', greet: { plugin: 'mysql_native_password', caps: SERVER_CAPS & ~SERVER.SSL } });
  assert.equal((await through(direct)).code, 0);
  assert.equal(direct.connections[0].handshake.plugin, 'mysql_native_password');
  assert.equal(direct.connections[0].authResponses.length, 1);
  const changed = await server({ plugin: 'mysql_native_password', greet: { plugin: 'caching_sha2_password', caps: SERVER_CAPS & ~SERVER.SSL } });
  assert.equal((await through(changed)).code, 0);
  assert.equal(changed.connections[0].authResponses.length, 2);
});

test('a greeting with a method the client does not speak gets the answer of caching_sha2_password, which the server takes or changes', async () => {
  // A server whose own method is sha256_password, for a user of caching_sha2_password: as a MySQL server does, it asks
  // again under the user's method with a new scramble, and that answer logs in.
  const sha2User = await server({
    greet: { plugin: 'sha256_password', caps: SERVER_CAPS & ~SERVER.SSL },
    switchTo: { plugin: 'caching_sha2_password', data: Buffer.from('ABCDEFGHIJKLMNOPQRST\0') },
  });
  assert.equal((await through(sha2User)).code, 0);
  assert.equal(sha2User.connections[0].handshake.plugin, 'caching_sha2_password');
  assert.deepEqual(sha2User.connections[0].authResponses.map((response) => response.length), [32, 32]);
  // A server that takes the first answer gets a valid one.
  const takesFirst = await server({ greet: { plugin: 'sha256_password', caps: SERVER_CAPS & ~SERVER.SSL } });
  assert.equal((await through(takesFirst)).code, 0);
  assert.equal(takesFirst.connections[0].authResponses.length, 1);
  // For a user of mysql_native_password the server changes to it.
  const nativeUser = await server({ plugin: 'mysql_native_password', greet: { plugin: 'client_ed25519', caps: SERVER_CAPS & ~SERVER.SSL } });
  assert.equal((await through(nativeUser)).code, 0);
  assert.deepEqual(nativeUser.connections[0].authResponses.map((response) => response.length), [32, 20]);
  // For a user of sha256_password it changes to that, which is refused by its name; nothing more is sent.
  const sha256User = await server({
    greet: { plugin: 'sha256_password', caps: SERVER_CAPS & ~SERVER.SSL }, switchTo: { plugin: 'sha256_password' },
  });
  assert.deepEqual(await through(sha256User), {
    code: 1, stdout: '', stderr: `${SHA256_NOT_SPOKEN}\n`, raw: Buffer.alloc(0),
  });
  await waitFor(() => sha256User.connections[0].closed);
  assert.equal(sha256User.connections[0].authResponses.length, 1);
  // The empty password gives an empty answer here too.
  const empty = await server({ password: '', greet: { plugin: 'sha256_password', caps: SERVER_CAPS & ~SERVER.SSL } });
  assert.equal((await through(empty, { password: '' })).code, 0);
  assert.equal(empty.connections[0].handshake.plugin, 'caching_sha2_password');
  assert.deepEqual(empty.connections[0].authResponses[0], Buffer.alloc(0));
});

test('a login that the server ends with OK at once, without more data, is a login', async () => {
  const s = await server({ login: async () => true });
  assert.equal((await through(s)).code, 0);
});

test('require: the long form hands the password over to any certificate; only verify checks who gets it', async () => {
  const s = await server({ tls: keys, cached: false });
  const result = await through(s, { tls: 'require', name: 'web1.example.com' });
  assert.equal(result.code, 0);
  assert.deepEqual(s.connections[0].fullPassword, Buffer.from(`${PASSWORD}\0`));
  const checked = await through(s, { tls: 'verify', caFile, name: 'web1.example.com' });
  assert.equal(checked.stderr, "the server's TLS certificate did not verify\n");
  assert.equal(s.connections[1].handshake, null);
});

test('a column definition or a message of the login over 4096 bytes ends the call before it is read', async () => {
  const big = await server({ onQuery: (sql) => (sql === 'select 1' ? [lenInt(1), columnDef('a'.repeat(5000))] : [okPacket()]) });
  assert.equal((await through(big)).stderr, `${refused('a message is larger than 4096 bytes')}\n`);
  const login = await server({
    login: async (connection, handshake, io) => {
      io.send([Buffer.alloc(5000, 1)]);
      return null;
    },
  });
  assert.equal((await through(login)).stderr, `${refused('a message is larger than 4096 bytes')}\n`);
});

test('a row whose first value is empty is a row, not an OK', async () => {
  const s = await server({ onQuery: (sql) => (sql === 'select 1' ? resultSet(['a', 'b'], [['', 'x'], ['', '']]) : [okPacket()]) });
  assert.equal((await through(s)).stdout, 'a\tb\n\tx\n\t\n');
});

test('one change of the method; a second is refused', async () => {
  const twice = await server({
    switchTo: [{ plugin: 'mysql_native_password' }, { plugin: 'caching_sha2_password' }],
  });
  const result = await through(twice);
  assert.deepEqual([result.code, result.stderr], [1, 'the server asked to change the login method twice\n']);
});

test('each method that is not spoken is refused and named, mysql_clear_password before anything is sent', async () => {
  const cases = [
    ['mysql_clear_password', 'the server asked for the password in plain text (mysql_clear_password); the built-in client never sends it; use the program'],
    ['client_ed25519', notSpoken('the login method client_ed25519')],
    ['auth_gssapi_client', notSpoken('the login method auth_gssapi_client')],
    ['sha256_password', SHA256_NOT_SPOKEN],
    ['bad name\u001b[31m', notSpoken('a login method')],
  ];
  for (const [plugin, text] of cases) {
    const s = await server({ switchTo: { plugin } });
    const result = await through(s);
    assert.deepEqual([result.code, result.stderr], [1, `${text}\n`], plugin);
    await waitFor(() => s.connections[0].closed);
    assert.equal(s.connections[0].authResponses.length, 1, 'nothing answered the change');
  }
});

test('a change of method whose scramble is not 20 bytes, an old change of method, and a message the login does not expect end it', async () => {
  const bad = await server({ switchTo: { plugin: 'mysql_native_password', data: Buffer.from('short') } });
  assert.equal((await through(bad)).stderr, `${refused('a new login method came without a scramble of 20 bytes')}\n`);
  const cases = [
    [Buffer.from([0xfe])], [Buffer.from([0x01, 0x03])], [Buffer.from([0x02])], [Buffer.from([0x00, 0, 0])],
  ];
  for (const payloads of cases) {
    const s = await server({
      plugin: 'mysql_native_password',
      login: async (connection, handshake, io) => {
        io.send(payloads);
        return null;
      },
    });
    const result = await through(s);
    assert.equal(result.code, 1);
    assert.match(result.stderr, /^the answer of the server could not be read: |^the server closed the connection/);
  }
});

test('caching_sha2_password: a second more-data message, or one of another form, ends the login', async () => {
  for (const payloads of [[Buffer.from([0x01, 0x03]), Buffer.from([0x01, 0x03])], [Buffer.from([0x01, 0x05])], [Buffer.from([0x01, 0x03, 0x00])]]) {
    const s = await server({
      login: async (connection, handshake, io) => {
        io.send(payloads);
        return null;
      },
    });
    const result = await through(s);
    assert.equal(result.stderr, `${refused('a message of the login was not expected')}\n`);
  }
});

test('a refused login is a fixed text by the number of the error, never what the server wrote', async () => {
  const wrong = await server({ password: 'other' });
  assert.deepEqual((await through(wrong)).stderr, 'the server refused the user or the password\n');
  const locked = 'the account of the user is locked; an administrator of the server unlocks it with ALTER USER ... ACCOUNT UNLOCK';
  for (const [code, text] of [
    [1049, 'the server does not know the database'], [1040, 'the server has too many connections'], [1251, 'the login failed'],
    [1862, 'the password of the user has expired; set a new one with the program (ALTER USER), then give that one to ksproxy'],
    [3118, locked], [4151, locked],
    [3955, 'the account of the user is locked for a while after too many failed logins; check the password that ksproxy gives, then wait, or have an administrator of the server unlock it with ALTER USER ... ACCOUNT UNLOCK'],
  ]) {
    const s = await server({
      login: async (connection, handshake, io) => {
        io.send([errPacket(code, '42000', `no ${PASSWORD}`)]);
        return null;
      },
    });
    assert.equal((await through(s)).stderr, `${text}\n`);
  }
  const busy = await server({ greet: () => errPacket(1040, '08004', 'Too many connections') });
  assert.equal((await through(busy)).stderr, 'the server has too many connections\n');
});

test('a refused SET NAMES or SET SESSION ends the call, and the statement is never sent', async () => {
  for (const refusedSetting of ['SET NAMES utf8mb4', 'SET SESSION sql_select_limit=1000', 'SET SESSION TRANSACTION READ ONLY']) {
    const s = await server({ onQuery: (sql) => (sql === refusedSetting ? [errPacket(1115, '42000', 'Unknown character set')] : [okPacket()]) });
    const result = await through(s);
    assert.deepEqual([result.code, result.stdout, result.stderr], [1, '', `the server did not take ${refusedSetting}; the statement was not sent\n`]);
    assert.equal(s.connections[0].commands.at(-1), refusedSetting);
  }
  const rows = await server({ onQuery: (sql) => (sql === 'SET NAMES utf8mb4' ? resultSet(['a'], []) : [okPacket()]) });
  assert.equal((await through(rows)).stderr, 'the server did not take SET NAMES utf8mb4; the statement was not sent\n');
  const shortOk = await server({ onQuery: () => [Buffer.from([0, 0])] });
  assert.equal((await through(shortOk)).stderr, `${refused('a message is shorter than its fields')}\n`);
});

test('values: texts, numbers, dates, bytes, NULL, an empty text, as the program prints them', async () => {
  const bytes = Buffer.from([0x00, 0x09, 0x0a, 0x5c, 0xff]);
  const s = await server({
    onQuery: (sql) => (sql.startsWith('select') ? resultSet(['t', 'n', 'd', 'b', 'z', 'e'], [
      ['héllo wörld', '-12.50', '2026-12-15 10:00:00', bytes, null, ''],
    ]) : [okPacket()]),
  });
  const result = await through(s);
  assert.deepEqual(result.raw, Buffer.concat([
    Buffer.from('t\tn\td\tb\tz\te\nhéllo wörld\t-12.50\t2026-12-15 10:00:00\t'), Buffer.from('\\0\\t\\n\\\\'), Buffer.from([0xff]), Buffer.from('\tNULL\t\n'),
  ]));
});

test('no rows prints the names; a write prints nothing', async () => {
  const s = await server({
    onQuery: (sql) => {
      if (sql.startsWith('select')) return resultSet(['a', 'b'], []);
      if (sql.startsWith('update')) return [okPacket({ affected: 3, info: 'Rows matched: 3' })];
      return [okPacket()];
    },
  });
  assert.deepEqual(await through(s, { statement: 'select a, b from t where 1 = 0' }), {
    code: 0, stdout: 'a\tb\n', stderr: '', raw: Buffer.from('a\tb\n'),
  });
  assert.deepEqual(await through(s, { statement: 'update t set a = 1', readOnly: false }), {
    code: 0, stdout: '', stderr: '', raw: Buffer.alloc(0),
  });
});

test('a name of a column with a tab, a line end, a NUL or a backslash is written out, so that it makes no column or row of its own', async () => {
  const s = await server({ onQuery: (sql) => (sql.startsWith('select') ? resultSet(['a\tb', 'c\nd', 'e\0f', 'g\\h'], [['1', '2', '3', '4']]) : [okPacket()]) });
  const result = await through(s, { statement: 'select * from odd_names' });
  assert.equal(result.code, 0);
  assert.equal(result.stdout, 'a\\tb\tc\\nd\te\\0f\tg\\\\h\n1\t2\t3\t4\n');
});

// Rows of one column that never end: a column n, then rows 1, 2, 3 and on, more each few milliseconds, and no end of
// rows. timers keeps each interval so that the test stops it at its end, or after() when it failed before.
const timers = [];
const stopTimers = () => timers.splice(0).forEach((timer) => clearInterval(timer));
after(stopTimers);
function endless(sql, connection, seq) {
  if (!sql.startsWith('select n')) return [okPacket()];
  const next = rowStream(connection, seq);
  next(5);
  timers.push(setInterval(() => next(5), 5));
  return undefined;
}

test('the output limit of the request: the call stops reading once what it printed passes it, with the rows so far', async () => {
  const s = await server({ onQuery: endless });
  // n, then rows 1 to 9 are 20 bytes; row 10 passes 20.
  assert.deepEqual(await through(s, { statement: 'select n from endless', maxBytes: 20 }), {
    code: 0, stdout: 'n\n1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n', stderr: '', raw: Buffer.from('n\n1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n'),
  });
  // The names alone pass a limit of 1.
  assert.deepEqual((await through(s, { statement: 'select n from endless', maxBytes: 1 })).stdout, 'n\n');
  stopTimers();
  // Exactly the limit does not pass it: the call goes on to the end of the rows.
  const ending = await server({ onQuery: (sql) => (sql.startsWith('select') ? resultSet(['n'], [['1'], ['2']]) : [okPacket()]) });
  assert.deepEqual((await through(ending, { statement: 'select n from t', maxBytes: 6 })).stdout, 'n\n1\n2\n');
  await waitFor(() => ending.connections[0].closedByClient);
});

test('the output limit of the request: a later result and an error after the limit are not read, and no COM_QUIT is sent', async () => {
  const twoResults = packets(1, [
    ...resultSet(['a'], [['1'], ['2']], { status: AUTOCOMMIT | MORE_RESULTS }), ...resultSet(['b'], [['3']]),
  ]);
  const written = [];
  const result = await call({ maxBytes: 3 }, { connect: scripted(Buffer.concat([LOGIN, SETTINGS, twoResults]), written, { end: false }) });
  assert.deepEqual([result.code, result.stdout, result.stderr], [0, 'a\n1\n', '']);
  assert.deepEqual(written.at(-1), Buffer.concat([Buffer.from([9, 0, 0, 0, 3]), Buffer.from('select 1')]), 'the last bytes sent: the statement');
  const errorAfter = packets(1, [lenInt(1), columnDef('a'), eofPacket(), rowPacket(['1']), errPacket(1317, '70100', 'interrupted')]);
  const stopped = await call({ maxBytes: 3 }, { connect: scripted(Buffer.concat([LOGIN, SETTINGS, errorAfter]), [], { end: false }) });
  assert.deepEqual([stopped.code, stopped.stdout, stopped.stderr], [0, 'a\n1\n', '']);
  // With room for the row the error is read and printed, as without a limit.
  const room = await call({ maxBytes: 4 }, { connect: scripted(Buffer.concat([LOGIN, SETTINGS, errorAfter]), [], { end: false }) });
  assert.deepEqual([room.code, room.stdout, room.stderr], [1, 'a\n1\n', 'ERROR 1317 (70100) at line 1: interrupted\n']);
});

test('several results of a procedure are printed one after the other; an error in one ends the call there', async () => {
  const s = await server({
    onQuery: (sql) => {
      if (sql === 'call two()') {
        return [...resultSet(['a'], [['1']], { status: AUTOCOMMIT | MORE_RESULTS }), ...resultSet(['b'], [['2']], { status: AUTOCOMMIT | MORE_RESULTS }), okPacket()];
      }
      if (sql === 'call bad()') {
        return [...resultSet(['a'], [['1']], { status: AUTOCOMMIT | MORE_RESULTS }), errPacket(1644, '45000', 'stop')];
      }
      if (sql === 'call busy()') {
        return [okPacket({ status: AUTOCOMMIT | MORE_RESULTS }), ...resultSet(['c'], [['3']])];
      }
      return [okPacket()];
    },
  });
  assert.deepEqual(await through(s, { statement: 'call two()', readOnly: false }), {
    code: 0, stdout: 'a\n1\nb\n2\n', stderr: '', raw: Buffer.from('a\n1\nb\n2\n'),
  });
  const bad = await through(s, { statement: 'call bad()', readOnly: false });
  assert.deepEqual([bad.code, bad.stdout, bad.stderr], [1, 'a\n1\n', 'ERROR 1644 (45000) at line 1: stop\n']);
  assert.equal((await through(s, { statement: 'call busy()', readOnly: false })).stdout, 'c\n3\n');
});

test('an error of the statement is written as the program writes it, with exit code 1; an error among the rows keeps the rows', async () => {
  const s = await server({
    onQuery: (sql) => {
      if (sql === 'select * from x') return [errPacket(1146, '42S02', "Table 'crm.x' doesn't exist")];
      if (sql === 'select * from slow') return [lenInt(1), columnDef('a'), eofPacket(), rowPacket(['1']), errPacket(1317, '70100', 'Query execution was interrupted')];
      return [okPacket()];
    },
  });
  const missing = await through(s, { statement: 'select * from x' });
  assert.deepEqual([missing.code, missing.stdout, missing.stderr], [1, '', "ERROR 1146 (42S02) at line 1: Table 'crm.x' doesn't exist\n"]);
  const slow = await through(s, { statement: 'select * from slow' });
  assert.deepEqual([slow.code, slow.stdout, slow.stderr], [1, 'a\n1\n', 'ERROR 1317 (70100) at line 1: Query execution was interrupted\n']);
});

test('a request for a file of this machine ends the call, and nothing is sent', async () => {
  const s = await server({ onQuery: (sql) => (sql.startsWith('load') ? [Buffer.from('\xfb/etc/passwd', 'latin1')] : [okPacket()]) });
  const result = await through(s, { statement: "load data local infile '/etc/passwd' into table t", readOnly: false });
  assert.deepEqual([result.code, result.stderr], [1, 'the server asked for a file of this machine; the built-in client sends none\n']);
  await waitFor(() => s.connections[0].closed);
  const packetsAfter = s.connections[0].packets.at(-1);
  assert.equal(packetsAfter.payload[0], 0x03, 'the last thing the client sent is the statement');
});

test('results that are not valid end the call', async () => {
  const cases = [
    [[Buffer.from([0xfe, 0, 0, 2, 0])], 'a result was expected'],
    [[lenInt(4097)], 'a result has a number of columns that is not valid'],
    [[Buffer.from([1, 2])], 'a message holds more than its fields'],
    [[lenInt(1), columnDef('a'), okPacket()], 'the columns do not end where they should'],
    [[lenInt(1), columnDef('a'), Buffer.from([0xfe, 0, 0])], 'an end of rows is not valid'],
    [[lenInt(1), Buffer.concat([columnDef('a'), Buffer.from([1])])], 'a message holds more than its fields'],
    [[lenInt(1), Buffer.concat([lenText('def'), lenText('c'), lenText('t'), lenText('t'), lenText('a'), lenText('a'), lenInt(0x0d), Buffer.alloc(13)])], 'a column has fields of another length'],
    [[lenInt(1), columnDef('a'), eofPacket(), rowPacket(['1', '2'])], 'a message holds more than its fields'],
    [[lenInt(2), columnDef('a'), columnDef('b'), eofPacket(), rowPacket(['1'])], 'a message is shorter than its fields'],
    [[lenInt(1), columnDef('a'), eofPacket(), Buffer.from([5, 0x61])], 'a message is shorter than its fields'],
  ];
  for (const [payloads, detail] of cases) {
    const s = await server({ onQuery: (sql) => (sql === 'select 1' ? payloads : [okPacket()]) });
    const result = await through(s);
    assert.equal(result.stderr, `${refused(detail)}\n`, detail);
    assert.equal(result.code, 1);
  }
  const outOfOrder = await server({ onQuery: (sql) => (sql === 'select 1' ? packets(5, [okPacket()]) : [okPacket()]) });
  assert.equal((await through(outOfOrder)).stderr, `${refused('a packet is out of order')}\n`);
});

test('a statement of 16 MiB or more is not sent', async () => {
  const s = await server();
  const result = await through(s, { statement: `select '${'a'.repeat(0xffffff)}'` });
  assert.deepEqual([result.code, result.stderr], [1, 'the statement is longer than 16 MiB\n']);
  assert.equal(s.connections[0].commands.length, 3);
});

test('a server that closes in the middle of the rows keeps the rows printed so far', async () => {
  const s = await server({ onQuery: (sql) => (sql === 'select 1' ? packets(1, [lenInt(1), columnDef('a'), eofPacket(), rowPacket(['1'])]) : [okPacket()]) });
  const pending = through(s);
  await waitFor(() => s.connections[0]?.commands.includes('select 1'));
  await new Promise((resolve) => { setTimeout(resolve, 50); });
  await s.close();
  servers.splice(servers.indexOf(s), 1);
  const result = await pending;
  assert.deepEqual([result.code, result.stdout, result.stderr], [1, 'a\n1\n', 'the server closed the connection\n']);
});

// The bytes of a whole call: the login, the three settings and one result of two rows.
const CALL = Buffer.concat([LOGIN, SETTINGS, packets(1, resultSet(['a'], [['1'], ['x\ty']]))]);

test('a whole call from bytes written by hand gives the rows and the end', async () => {
  const written = [];
  const result = await call({}, { connect: scripted(CALL, written, { end: false }) });
  assert.deepEqual([result.code, result.stdout, result.stderr], [0, 'a\n1\nx\\ty\n', '']);
  assert.deepEqual(written.at(-1), Buffer.from([1, 0, 0, 0, 1]), 'the end: COM_QUIT');
});

test('a stdout that is full makes the client wait for drain before it reads on', async () => {
  const { EventEmitter } = await import('node:events');
  const stdout = new EventEmitter();
  const parts = [];
  let full = true;
  stdout.write = (chunk) => {
    parts.push(Buffer.from(chunk).toString());
    if (full) {
      full = false;
      setTimeout(() => stdout.emit('drain'), 30);
      return false;
    }
    return true;
  };
  const stderr = sink();
  const code = await answer(JSON.stringify(requestOf()), { stdout, stderr, connect: scripted(CALL, [], { end: false }) });
  assert.equal(code, 0);
  assert.deepEqual(parts, ['a\n', '1\n', 'x\\ty\n']);
});

test('packets cut at every byte end the call with a fixed text, never with an unexpected error, never as a success', async () => {
  for (let cut = 0; cut < CALL.length; cut += 1) {
    const result = await call({}, { connect: scripted(CALL.subarray(0, cut)) });
    assert.equal(result.code, 1, `cut at ${cut}`);
    assert.notEqual(result.stderr, 'the built-in client failed unexpectedly\n', `cut at ${cut}`);
    assert.match(result.stderr, /^the (server closed the connection|answer of the server could not be read: .*)\n$/, `cut at ${cut}`);
  }
});

test('random bytes, from the start and after the login, end the call with a fixed text', async () => {
  let seed = 0x5eed;
  const random = (n) => Buffer.from(Array.from({ length: n }, () => {
    seed = (seed * 1103515245 + 12345) & 0x7fffffff;
    return seed >> 16 & 0xff;
  }));
  for (let i = 0; i < 300; i += 1) {
    const prefix = [Buffer.alloc(0), LOGIN, Buffer.concat([LOGIN, SETTINGS])][i % 3];
    const result = await call({}, { connect: scripted(Buffer.concat([prefix, random(1 + (i % 64))])) });
    assert.notEqual(result.stderr, 'the built-in client failed unexpectedly\n', `round ${i}`);
    assert.equal(result.code, 1, `round ${i}`);
  }
});

test('a length that is too large, a header that says more than comes, and NULL in a column definition end the call', async () => {
  const lying = Buffer.concat([LOGIN, SETTINGS, packet(1, lenInt(1)), Buffer.from([0xff, 0xff, 0xff, 2]), Buffer.from('abc')]);
  assert.equal((await call({}, { connect: scripted(lying) })).stderr, `${refused('a message is larger than 4096 bytes')}\n`);
  const cut = Buffer.concat([LOGIN, SETTINGS, packets(1, [lenInt(1), columnDef('a'), eofPacket()]), Buffer.from([0xff, 0xff, 0xff, 4]), Buffer.from('abc')]);
  assert.equal((await call({}, { connect: scripted(cut) })).stderr, 'the server closed the connection\n');
  const nullName = Buffer.concat([LOGIN, SETTINGS, packets(1, [lenInt(1), Buffer.from([0xfb])])]);
  assert.equal((await call({}, { connect: scripted(nullName) })).stderr, `${refused('a number is not valid')}\n`);
  const huge = Buffer.concat([LOGIN, SETTINGS, packets(1, [lenInt(1), columnDef('a'), eofPacket(), Buffer.from([0xfe, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff])])]);
  assert.equal((await call({}, { connect: scripted(huge) })).stderr, `${refused('a number is too large')}\n`);
});

test('mysqlEngine has greet, login and run', () => {
  assert.deepEqual(Object.keys(mysqlEngine).sort(), ['greet', 'login', 'quit', 'run']);
});

// The real script through runClient, as a call of the mysql kind will run it.
const target = (port) => ({
  kind: 'mysql', name: 'crm-db', host: '127.0.0.1', port, database: 'crm', user: 'agent_ro', passwordEnv: 'CRM_DB_PASSWORD', readOnly: true, tls: 'prefer', caFile: null,
});

function realCall(port, statement, { timeoutMs = 10000, maxBytes = 65536 } = {}) {
  const invocation = builtinInvocation(target(port), statement, { password: PASSWORD, maxBytes });
  return runClient({
    ...invocation, env: { ...process.env, KSPROXY_STATE_DIR: path.join(tmp, 'state') }, timeoutMs, maxBytes,
  });
}

// Rows of one column, written as the server's answer from seq on: each call of next() writes count more.
function rowStream(connection, seq) {
  let at = seq;
  const write = (payloads) => {
    connection.write(packets(at, payloads));
    at = (at + payloads.length) & 0xff;
  };
  write([lenInt(1), columnDef('n'), eofPacket()]);
  let n = 0;
  return (count) => write(Array.from({ length: count }, () => {
    n += 1;
    return rowPacket([String(n)]);
  }));
}

test('the real script: a call through runClient gives the rows, exit code 0 and nothing on stderr', async () => {
  const s = await server({ onQuery: (sql) => (sql === 'select 1' ? resultSet(['1'], [['1']]) : [okPacket()]) });
  const result = await realCall(s.port, 'select 1');
  assert.deepEqual([result.exitCode, result.stdout, result.stderr, result.timedOut], [0, '1\n1\n', '', false]);
});

test('the real script: rows that never end stop at the time limit, with the rows printed so far', async () => {
  let timer = null;
  const s = await server({
    onQuery: (sql, connection, seq) => {
      if (sql !== 'select n from endless') return [okPacket()];
      const next = rowStream(connection, seq);
      timer = setInterval(() => next(5), 10);
      return undefined;
    },
  });
  const result = await realCall(s.port, 'select n from endless', { timeoutMs: 4000 });
  clearInterval(timer);
  assert.equal(result.timedOut, true);
  const lines = result.stdout.split('\n');
  assert.equal(lines[0], 'n');
  assert.ok(lines.length > 20, `rows before the limit: ${lines.length}`);
  assert.equal(lines.at(-1), '', 'the output ends with a whole row');
  assert.deepEqual(lines.slice(1, 4), ['1', '2', '3']);
});

test('the real script: a large answer stops at the output limit with the rows so far', async () => {
  const s = await server({
    onQuery: (sql, connection, seq) => {
      if (sql !== 'select n from big') return [okPacket()];
      rowStream(connection, seq)(100000);
      return undefined;
    },
  });
  const result = await realCall(s.port, 'select n from big', { maxBytes: 2000 });
  assert.equal(result.truncated, true);
  assert.equal(result.timedOut, false);
  assert.ok(result.stdout.startsWith('n\n1\n2\n3\n'));
  assert.equal(result.stdout.length, 2000);
});

test('the real script: neither the arguments nor the environment of the child hold the password', { skip: process.platform !== 'linux' ? 'no /proc here' : false }, async () => {
  let release = null;
  const s = await server({
    onQuery: (sql) => {
      if (sql !== 'select 1') return [okPacket()];
      return new Promise((resolve) => {
        release = () => resolve(resultSet(['1'], [['1']]));
      });
    },
  });
  const pending = realCall(s.port, 'select 1');
  await waitFor(() => release !== null);
  const children = fs.readdirSync('/proc').filter((entry) => /^\d+$/.test(entry)).flatMap((pid) => {
    try {
      const cmdline = fs.readFileSync(`/proc/${pid}/cmdline`, 'utf8');
      // The fourth field of stat, after the name in brackets, is the parent: this test's own child only.
      const parent = Number(fs.readFileSync(`/proc/${pid}/stat`, 'utf8').split(') ')[1].split(' ')[1]);
      return cmdline.includes(BUILTIN) && parent === process.pid ? [{ cmdline, environ: fs.readFileSync(`/proc/${pid}/environ`, 'utf8') }] : [];
    } catch {
      return [];
    }
  });
  release();
  assert.equal((await pending).exitCode, 0);
  assert.equal(children.length, 1);
  assert.ok(!children[0].cmdline.includes(PASSWORD));
  assert.ok(!children[0].environ.includes(PASSWORD));
  assert.deepEqual(children[0].cmdline.split('\0').filter(Boolean).slice(1), ['--disable-sigusr1', BUILTIN]);
});
