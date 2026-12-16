import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { PassThrough, Readable } from 'node:stream';
import tls from 'node:tls';
import { fileURLToPath } from 'node:url';
import {
  BUILTIN_SCRIPT, answer, builtinInvocation, guard, main, readInput, readRequest,
} from '../src/kinds/engines/builtin-client.js';
import { WireError, useTls } from '../src/kinds/engines/wire.js';
import { runClient } from '../src/kinds/engines/command.js';
import { caSigned } from './fixtures/self-signed.js';

// The helper process of the built-in clients: the request it reads, the answer it gives, and the invocation that
// runs it. A made-up engine stands for a protocol here; mysql-wire has its own tests.

const PASSWORD = 'pw-builtin-7c1e-unmistakable';
const servers = [];
after(async () => {
  for (const server of servers) {
    for (const socket of server.sockets) socket.destroy();
    await new Promise((resolve) => { server.close(resolve); });
  }
});

async function server(onSocket) {
  const s = net.createServer((socket) => {
    s.sockets.add(socket);
    socket.on('error', () => {});
    onSocket(socket);
  });
  s.sockets = new Set();
  servers.push(s);
  await new Promise((resolve) => { s.listen(0, '127.0.0.1', resolve); });
  return s.address().port;
}

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ksproxy-builtin-'));
after(() => fs.rmSync(tmp, { recursive: true, force: true }));
const pair = caSigned('db1.example.com');
const caFile = path.join(tmp, 'ca.pem');
fs.writeFileSync(caFile, pair.caCert);

const target = (fields = {}) => ({
  kind: 'echo',
  name: 'crm-db',
  host: 'db1.example.com',
  port: 3306,
  database: 'crm',
  user: 'agent_ro',
  passwordEnv: 'CRM_DB_PASSWORD',
  readOnly: true,
  tls: 'prefer',
  caFile: null,
  ...fields,
});

const requestOf = (fields = {}) => ({
  kind: 'echo',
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

// A text sink with write, as process.stdout has it.
const sink = () => {
  const parts = [];
  return { write: (chunk) => { parts.push(Buffer.from(chunk)); return true; }, text: () => Buffer.concat(parts).toString('utf8') };
};

// A made-up engine: greet reads one byte, which says whether TLS is offered (T) or not (P), and changes to TLS when
// useTls says so; login writes the password; run writes the statement back and gives exit code 0. Each step can be
// replaced.
const echoEngine = (overrides = {}) => ({
  async greet(wire, request) {
    const offered = (await wire.read(1)).toString() === 'T';
    if (useTls(request, offered)) await wire.startTls(request);
    return { offered };
  },
  async login(wire, request) {
    wire.write(Buffer.from(`${request.password}\n`));
    const ok = await wire.read(2);
    if (ok.toString() !== 'OK') throw new WireError('the login failed');
  },
  async run(wire, request, session, { stdout }) {
    stdout.write(`${request.statement}\n`);
    return 0;
  },
  quit(wire) {
    wire.write(Buffer.from('QUIT\n'));
  },
  ...overrides,
});

async function call(fields, { engine = echoEngine(), port, ...options } = {}) {
  const stdout = sink();
  const stderr = sink();
  const code = await answer(JSON.stringify(requestOf({ port, ...fields })), {
    stdout, stderr, engines: { echo: engine }, loginMs: 2000, ...options,
  });
  return { code, stdout: stdout.text(), stderr: stderr.text() };
}

test('the script is this file, run by the Node that runs ksproxy', () => {
  assert.equal(BUILTIN_SCRIPT, fileURLToPath(new URL('../src/kinds/engines/builtin-client.js', import.meta.url)));
});

test('builtinInvocation: Node and the script, no argument from the target, the password only in the text for standard input', () => {
  const invocation = builtinInvocation(target(), 'select * from t', { password: PASSWORD, timeoutMs: 5000 });
  assert.equal(invocation.program, process.execPath);
  assert.deepEqual(invocation.fixedArgs, ['--disable-sigusr1', BUILTIN_SCRIPT]);
  assert.deepEqual(invocation.words, []);
  assert.deepEqual(invocation.childEnv, {});
  assert.deepEqual(invocation.folderPaths, {});
  assert.deepEqual(JSON.parse(invocation.input), {
    kind: 'echo',
    host: 'db1.example.com',
    port: 3306,
    name: 'db1.example.com',
    user: 'agent_ro',
    password: PASSWORD,
    database: 'crm',
    tls: 'prefer',
    caFile: null,
    readOnly: true,
    statement: 'select * from t',
  });
  const outside = JSON.stringify([invocation.program, invocation.fixedArgs, invocation.words, invocation.childEnv]);
  assert.ok(!outside.includes(PASSWORD));
});

test('builtinInvocation: through a tunnel the address is the loopback one, and the name stays the real host', () => {
  const tunnel = { host: '127.0.0.1', port: 40123 };
  const request = JSON.parse(builtinInvocation(target({ tls: 'verify' }), 'select 1', { password: PASSWORD, tunnel }).input);
  assert.equal(request.host, '127.0.0.1');
  assert.equal(request.port, 40123);
  assert.equal(request.name, 'db1.example.com');
});

test('builtinInvocation: verify trusts caFile, else the bundle of the extra CAs, else nothing named; the other modes never get a file', () => {
  const caOf = (fields, caBundle) => JSON.parse(builtinInvocation(target(fields), 'select 1', { password: PASSWORD, caBundle }).input).caFile;
  assert.equal(caOf({ tls: 'verify', caFile: '/etc/db/ca.pem' }, '/run/bundle.pem'), '/etc/db/ca.pem');
  assert.equal(caOf({ tls: 'verify' }, '/run/bundle.pem'), '/run/bundle.pem');
  assert.equal(caOf({ tls: 'verify' }, null), null);
  assert.equal(caOf({ tls: 'verify' }), null);
  assert.equal(caOf({ tls: 'require' }, '/run/bundle.pem'), null);
  assert.equal(caOf({ tls: 'prefer' }, '/run/bundle.pem'), null);
});

test('builtinInvocation: readOnly is true unless the target says false', () => {
  const readOnly = (value) => JSON.parse(builtinInvocation(target({ readOnly: value }), 'select 1', { password: PASSWORD }).input).readOnly;
  assert.equal(readOnly(true), true);
  assert.equal(readOnly(undefined), true);
  assert.equal(readOnly(false), false);
});

test('builtinInvocation: the output limit of the call goes into the request when it is given, and only then', () => {
  const requestWith = (options) => JSON.parse(builtinInvocation(target(), 'select 1', { password: PASSWORD, ...options }).input);
  assert.equal(requestWith({ maxBytes: 65536 }).maxBytes, 65536);
  assert.equal(Object.hasOwn(requestWith({}), 'maxBytes'), false);
  assert.equal(Object.hasOwn(requestWith({ maxBytes: undefined }), 'maxBytes'), false);
});

test('builtinInvocation: the TLS check has no statement, and the password to log in', () => {
  const request = JSON.parse(builtinInvocation(target({ tls: 'require' }), null, { password: PASSWORD }).input);
  assert.equal(request.statement, null);
  assert.equal(request.password, PASSWORD);
});

test('readRequest takes a request with every field of the right type', () => {
  const engines = { echo: echoEngine() };
  assert.deepEqual(readRequest(JSON.stringify(requestOf()), engines), requestOf());
  assert.deepEqual(readRequest(JSON.stringify(requestOf({ statement: null })), engines), requestOf({ statement: null }));
  assert.deepEqual(readRequest(JSON.stringify(requestOf({ password: '' })), engines).password, '');
  assert.deepEqual(readRequest(JSON.stringify(requestOf({ maxBytes: 1 })), engines), requestOf({ maxBytes: 1 }));
  assert.equal(readRequest(JSON.stringify(requestOf({ maxBytes: 262144 })), engines).maxBytes, 262144);
});

test('readRequest refuses anything else with one fixed text that repeats nothing of it', () => {
  const engines = { echo: echoEngine() };
  const bad = [
    'not json', '', 'null', '[]', '"text"', '42', JSON.stringify({ ...requestOf(), extra: 1 }),
    ...['kind', 'host', 'port', 'name', 'user', 'password', 'database', 'tls', 'caFile', 'readOnly', 'statement'].map((key) => {
      const request = requestOf();
      delete request[key];
      return JSON.stringify(request);
    }),
    ...[
      { kind: 'mysql' }, { kind: 'toString' }, { kind: '__proto__' }, { kind: 1 },
      { host: '' }, { host: '-db1' }, { host: 'db1;rm' }, { host: 'a'.repeat(254) }, { host: 7 },
      { port: 0 }, { port: 65536 }, { port: 1.5 }, { port: '3306' },
      { name: 'db 1' }, { name: null },
      { user: '' }, { user: 'a\u0000b' }, { user: 'a'.repeat(257) }, { user: 5 },
      { database: '' }, { database: 'x\u0000' },
      { password: 'p\u0000w' }, { password: 5 },
      { tls: 'off' }, { tls: null },
      { caFile: '' }, { caFile: 'relative.pem' }, { caFile: 5 },
      { readOnly: 'yes' },
      { statement: 5 },
      { statement: 'select \ud800' },
      { password: null },
      { maxBytes: 0 }, { maxBytes: -1 }, { maxBytes: 1.5 }, { maxBytes: '100' }, { maxBytes: null }, { maxBytes: 2 ** 53 },
    ].map((fields) => JSON.stringify(requestOf(fields))),
  ];
  for (const text of bad) {
    assert.throws(() => readRequest(text, engines), (err) => {
      assert.ok(err instanceof WireError, text);
      assert.equal(err.message, 'the request to the built-in client is not valid');
      assert.equal(err.exitCode, 1);
      return true;
    }, text);
  }
  const proto = `{"__proto__": {"x": 1}, ${JSON.stringify(requestOf()).slice(1)}`;
  assert.throws(() => readRequest(proto, engines), { message: 'the request to the built-in client is not valid' });
});

test('answer: a call connects, greets, logs in, runs, and gives the exit code of the run', async () => {
  let received = '';
  const port = await server((socket) => {
    socket.write('P');
    socket.on('data', (chunk) => {
      received += chunk;
      socket.write('OK');
    });
  });
  const result = await call({}, { port });
  assert.deepEqual(result, { code: 0, stdout: 'select 1\n', stderr: '' });
  assert.equal(received, `${PASSWORD}\n`);
});

test('answer: the time limit to log in ends after the login, so a slow statement is the business of the time limit of the call', async () => {
  const port = await server((socket) => {
    socket.write('P');
    socket.on('data', () => socket.write('OK'));
  });
  const engine = echoEngine({
    async run(wire, request, session, { stdout }) {
      await new Promise((resolve) => { setTimeout(resolve, 1500); });
      stdout.write('late\n');
      return 3;
    },
  });
  assert.deepEqual(await call({}, { port, engine, loginMs: 1000 }), { code: 3, stdout: 'late\n', stderr: '' });
});

test('answer: a failure of the wire or of the engine is its fixed text on stderr with its exit code', async () => {
  const refusing = await server((socket) => {
    socket.write('P');
    socket.on('data', () => socket.write('NO'));
  });
  assert.deepEqual(await call({}, { port: refusing }), { code: 1, stdout: '', stderr: 'the login failed\n' });
  const engine = echoEngine({
    async run() {
      throw new WireError('ERROR 1146 (42S02) at line 1: no table', { exitCode: 1 });
    },
  });
  const ok = await server((socket) => {
    socket.write('P');
    socket.on('data', () => socket.write('OK'));
  });
  assert.deepEqual(await call({}, { port: ok, engine }), { code: 1, stdout: '', stderr: 'ERROR 1146 (42S02) at line 1: no table\n' });
  const silent = await server(() => {});
  assert.deepEqual(await call({}, { port: silent, loginMs: 100 }), {
    code: 1, stdout: '', stderr: 'the server did not let the call log in within 10 seconds\n',
  });
});

test('answer: a request that is not valid is a fixed text, and nothing connects', async () => {
  let connected = false;
  const connect = () => {
    connected = true;
    throw new Error('no');
  };
  const stdout = sink();
  const stderr = sink();
  const code = await answer(`{"password": "${PASSWORD}"`, { stdout, stderr, connect });
  assert.equal(code, 1);
  assert.equal(stdout.text(), '');
  assert.equal(stderr.text(), 'the request to the built-in client is not valid\n');
  assert.equal(connected, false);
});

test('answer: an unexpected error is one fixed text and exit code 1, without its message, its stack or the password', async () => {
  const port = await server((socket) => {
    socket.write('P');
    socket.on('data', () => socket.write('OK'));
  });
  for (const thrown of [new TypeError(`cannot read ${PASSWORD}`), `a string ${PASSWORD}`, null]) {
    const engine = echoEngine({
      async run() {
        throw thrown;
      },
    });
    const result = await call({}, { port, engine });
    assert.deepEqual(result, { code: 1, stdout: '', stderr: 'the built-in client failed unexpectedly\n' });
  }
});

test('answer: the TLS check logs in, quits and answers ok, or answers noTls or certificate before any login', async () => {
  let loggedIn = 0;
  const engine = echoEngine({
    async login() {
      loggedIn += 1;
    },
  });
  const check = (fields, port) => call({ statement: null, ...fields }, { port, engine });
  const plain = await server((socket) => socket.write('P'));
  assert.deepEqual(await check({ tls: 'prefer' }, plain), { code: 0, stdout: '{"result":"ok"}\n', stderr: '' });
  assert.deepEqual(await check({ tls: 'require' }, plain), { code: 0, stdout: '{"result":"noTls"}\n', stderr: '' });
  const secure = await server((socket) => {
    socket.write('T');
    const tlsSocket = new tls.TLSSocket(socket, { isServer: true, cert: pair.cert, key: pair.key });
    tlsSocket.on('error', () => {});
  });
  assert.deepEqual(await check({ tls: 'verify', caFile }, secure), { code: 0, stdout: '{"result":"ok"}\n', stderr: '' });
  assert.deepEqual(await check({ tls: 'require' }, secure), { code: 0, stdout: '{"result":"ok"}\n', stderr: '' });
  assert.deepEqual(await check({ tls: 'verify', caFile, name: 'db2.example.com' }, secure), { code: 0, stdout: '{"result":"certificate"}\n', stderr: '' });
  assert.equal(loggedIn, 3, 'the three checks that got TLS or plain text as wanted logged in');
});

test('answer: a TLS check whose login fails is that failure, not a TLS answer', async () => {
  const refusing = await server((socket) => {
    socket.write('P');
    socket.on('data', () => socket.write('NO'));
  });
  assert.deepEqual(await call({ statement: null }, { port: refusing }), { code: 1, stdout: '', stderr: 'the login failed\n' });
});

test('answer: any other failure of the TLS check is its text and exit code, as for a call', async () => {
  const silent = await server(() => {});
  const result = await call({ statement: null }, { port: silent, loginMs: 100 });
  assert.deepEqual(result, { code: 1, stdout: '', stderr: 'the server did not let the call log in within 10 seconds\n' });
});

test('guard: an error that escapes everything is one fixed text and exit code 1', () => {
  for (const event of ['uncaughtException', 'unhandledRejection']) {
    const proc = new EventEmitter();
    const stderr = sink();
    proc.stderr = stderr;
    let exited = null;
    proc.exit = (code) => {
      exited = code;
    };
    guard(proc);
    proc.emit(event, new Error(`boom ${PASSWORD}`));
    assert.equal(stderr.text(), 'the built-in client failed unexpectedly\n');
    assert.equal(exited, 1);
  }
});

test('guard: SIGTERM, the time limit, ends the helper with 143 once what stdout holds is written', () => {
  const proc = new EventEmitter();
  const order = [];
  proc.stdout = {
    write: (text, done) => {
      order.push(`write ${JSON.stringify(text)}`);
      done();
    },
  };
  proc.exit = (code) => order.push(`exit ${code}`);
  guard(proc);
  proc.emit('SIGTERM');
  assert.deepEqual(order, ['write ""', 'exit 143']);
});

test('main reads the whole of standard input and answers it', async () => {
  const stdout = sink();
  const stderr = sink();
  const stdin = Readable.from([Buffer.from('{"kind"'), Buffer.from(': 1}')]);
  assert.equal(await main({ stdin, stdout, stderr }), 1);
  assert.equal(stderr.text(), 'the request to the built-in client is not valid\n');
  assert.throws(() => readRequest(null), { message: 'the request to the built-in client is not valid' });
});

test('readInput gives the text of standard input, and null past 64 MiB', async () => {
  assert.equal(await readInput(Readable.from([Buffer.from('ab'), Buffer.from('ç')])), 'abç');
  const big = new PassThrough();
  const done = readInput(big);
  const chunk = Buffer.alloc(1024 * 1024, 0x20);
  for (let i = 0; i < 64; i += 1) big.write(chunk);
  big.write('x');
  big.end();
  assert.equal(await done, null);
  const exact = new PassThrough();
  const whole = readInput(exact);
  for (let i = 0; i < 64; i += 1) exact.write(chunk);
  exact.end();
  assert.equal((await whole).length, 64 * 1024 * 1024);
});

test('the real script: a request that is not valid gives the fixed text and exit code 1', async () => {
  const result = await runClient({
    program: process.execPath,
    fixedArgs: ['--disable-sigusr1', BUILTIN_SCRIPT],
    env: { ...process.env, KSPROXY_STATE_DIR: path.join(tmp, 'state') },
    timeoutMs: 10000,
    maxBytes: 4096,
    input: `{"password": "${PASSWORD}"}`,
  });
  assert.equal(result.exitCode, 1);
  assert.equal(result.stdout, '');
  assert.equal(result.stderr, 'the request to the built-in client is not valid\n');
});
