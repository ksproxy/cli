import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import net from 'node:net';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  ASK_TIME_LIMIT_MS, MAX_ANSWER_BYTES, MAX_ASK_LINE_BYTES, MAX_REPLY_BYTES, askOnce, fitsOneLine, main, startedAsProgram,
} from '../src/ssh-askpass.js';
import { tempDir } from './temp.js';

const TIMEOUT = { timeout: 15000 };
const HELPER = fileURLToPath(new URL('../src/ssh-askpass.js', import.meta.url));
const TOKEN = 'a'.repeat(64);
const QUESTION = "alice@web1's password: ";

// A socket that answers each connection with reply(line, conn), and keeps every line it got.
async function server(t, reply) {
  const socket = path.join(tempDir('ksp-askh-'), 'ask-sock');
  const lines = [];
  const open = new Set();
  const srv = net.createServer((conn) => {
    open.add(conn);
    conn.on('close', () => open.delete(conn));
    conn.on('error', () => {});
    conn.setEncoding('utf8');
    let buffered = '';
    conn.on('data', (chunk) => {
      buffered += chunk;
      const stop = buffered.indexOf('\n');
      if (stop === -1) return;
      const line = buffered.slice(0, stop);
      buffered = '';
      lines.push(line);
      reply(line, conn);
    });
  });
  await new Promise((resolve) => { srv.listen(socket, resolve); });
  t.after(() => new Promise((resolve) => {
    for (const conn of open) conn.destroy();
    srv.close(resolve);
  }));
  return { socket, lines };
}

const answering = (message) => (line, conn) => conn.end(`${JSON.stringify(message)}\n`);
const envOf = (socket) => ({ KSPROXY_ASK_SOCKET: socket, KSPROXY_ASK_TOKEN: TOKEN });

// Runs main in this process: the exit code and what it wrote.
async function inProcess(argv, env) {
  let out = '';
  const code = await main(argv, env, (text) => { out += text; });
  return { code, out };
}

// Runs the helper as its own process, as the program file does.
function asProcess(args, env) {
  return new Promise((resolve) => {
    const child = spawn(process.execPath, ['--disable-sigusr1', HELPER, ...args], { env: { PATH: process.env.PATH, ...env } });
    let out = '';
    let err = '';
    child.stdout.on('data', (chunk) => { out += chunk; });
    child.stderr.on('data', (chunk) => { err += chunk; });
    child.on('close', (code) => resolve({ code, out, err }));
  });
}

test('the limits of the helper', () => {
  assert.equal(MAX_ASK_LINE_BYTES, 4096);
  assert.equal(MAX_ANSWER_BYTES, 1023);
  assert.ok(MAX_REPLY_BYTES >= 6 * MAX_ANSWER_BYTES + 20);
  assert.equal(ASK_TIME_LIMIT_MS, 120000);
});

test('fitsOneLine: one line of at most 1023 bytes without CR, LF or NUL', () => {
  assert.equal(fitsOneLine('s3cret'), true);
  assert.equal(fitsOneLine(''), true);
  assert.equal(fitsOneLine('x'.repeat(1023)), true);
  assert.equal(fitsOneLine('x'.repeat(1024)), false);
  assert.equal(fitsOneLine('é'.repeat(512)), false);
  for (const bad of ['a\nb', 'a\rb', 'a\u0000b', 'end\n']) assert.equal(fitsOneLine(bad), false, JSON.stringify(bad));
  assert.equal(fitsOneLine(42), false);
  assert.equal(fitsOneLine(null), false);
});

test('without an argument the helper ends with 0 at once and writes nothing: the trial', TIMEOUT, async () => {
  assert.deepEqual(await inProcess([], {}), { code: 0, out: '' });
  assert.deepEqual(await asProcess([], {}), { code: 0, out: '', err: '' });
});

test('the helper sends token, pid and question as one line and prints the answer with a line end', TIMEOUT, async (t) => {
  const { socket, lines } = await server(t, answering({ answer: 's3cret' }));
  assert.deepEqual(await inProcess(['4242', QUESTION], envOf(socket)), { code: 0, out: 's3cret\n' });
  assert.deepEqual(lines.map((line) => JSON.parse(line)), [{ token: TOKEN, pid: 4242, prompt: QUESTION }]);
  assert.deepEqual(await asProcess(['4243', QUESTION], envOf(socket)), { code: 0, out: 's3cret\n', err: '' });
  assert.deepEqual(JSON.parse(lines[1]), { token: TOKEN, pid: 4243, prompt: QUESTION });
});

test('an empty answer is printed as an empty line', TIMEOUT, async (t) => {
  const { socket } = await server(t, answering({ answer: '' }));
  assert.deepEqual(await inProcess(['4242', 'Verification code: '], envOf(socket)), { code: 0, out: '\n' });
});

test('an answer that comes in pieces, with bytes after its line end, is read up to the line end', TIMEOUT, async (t) => {
  const { socket } = await server(t, (line, conn) => {
    conn.write('{"ans');
    setTimeout(() => conn.end('wer":"s3cret"}\nmore'), 20);
  });
  assert.deepEqual(await inProcess(['4242', QUESTION], envOf(socket)), { code: 0, out: 's3cret\n' });
});

test('a question that would make the line longer than 4 KiB is sent as long, without its text', TIMEOUT, async (t) => {
  const { socket, lines } = await server(t, (line, conn) => conn.destroy());
  const long = 'x'.repeat(MAX_ASK_LINE_BYTES);
  assert.deepEqual(await inProcess(['4242', long], envOf(socket)), { code: 1, out: '' });
  assert.deepEqual(JSON.parse(lines[0]), { token: TOKEN, pid: 4242, long: true });
});

test('missing or broken arguments and variables give no output and exit 1, and nothing is sent', TIMEOUT, async (t) => {
  const { socket, lines } = await server(t, answering({ answer: 's3cret' }));
  const env = envOf(socket);
  const cases = [
    [['4242'], env],
    [['4242', QUESTION, 'more'], env],
    [['nope', QUESTION], env],
    [['0', QUESTION], env],
    [['-3', QUESTION], env],
    [['1.5', QUESTION], env],
    [['4242', QUESTION], { KSPROXY_ASK_TOKEN: TOKEN }],
    [['4242', QUESTION], { KSPROXY_ASK_SOCKET: socket }],
    [['4242', QUESTION], { KSPROXY_ASK_SOCKET: '', KSPROXY_ASK_TOKEN: TOKEN }],
    [['4242', QUESTION], { KSPROXY_ASK_SOCKET: socket, KSPROXY_ASK_TOKEN: '' }],
  ];
  for (const [argv, caseEnv] of cases) {
    assert.deepEqual(await inProcess(argv, caseEnv), { code: 1, out: '' }, JSON.stringify(argv));
  }
  assert.deepEqual(lines, []);
});

test('no socket, a socket that closes without an answer, and a broken answer give no output and exit 1', TIMEOUT, async (t) => {
  const missing = path.join(tempDir('ksp-askh-'), 'none');
  assert.deepEqual(await inProcess(['4242', QUESTION], envOf(missing)), { code: 1, out: '' });
  assert.deepEqual(await asProcess(['4242', QUESTION], envOf(missing)), { code: 1, out: '', err: '' });
  const replies = [
    (line, conn) => conn.end(),
    (line, conn) => conn.destroy(),
    (line, conn) => conn.end('{"answer":"s3cret"}'),
    (line, conn) => conn.end('not json\n'),
    (line, conn) => conn.end('null\n'),
    (line, conn) => conn.end('["s3cret"]\n'),
    (line, conn) => conn.end('{"answer":42}\n'),
    (line, conn) => conn.end('{"answer":"s3cret","more":1}\n'),
    (line, conn) => conn.end(`${JSON.stringify({ answer: 'two\nlines' })}\n`),
    (line, conn) => conn.end(`${JSON.stringify({ answer: 'x'.repeat(MAX_ANSWER_BYTES + 1) })}\n`),
    (line, conn) => conn.end('x'.repeat(MAX_REPLY_BYTES + 1)),
    (line, conn) => conn.end(`{"answer":"${'x'.repeat(MAX_REPLY_BYTES)}"}\n`),
  ];
  for (const reply of replies) {
    const { socket } = await server(t, reply);
    assert.deepEqual(await inProcess(['4242', QUESTION], envOf(socket)), { code: 1, out: '' }, reply.toString());
  }
});

test('askOnce gives up after its time limit when no answer comes', TIMEOUT, async (t) => {
  const { socket, lines } = await server(t, () => {});
  const started = Date.now();
  const answer = await askOnce({
    socket, token: TOKEN, pid: 4242, prompt: QUESTION, timeoutMs: 100,
  });
  assert.equal(answer, null);
  assert.ok(Date.now() - started < 5000);
  assert.equal(lines.length, 1);
});

test('askOnce gives the answer of a server that answers in time', TIMEOUT, async (t) => {
  const { socket } = await server(t, answering({ answer: 's3cret' }));
  assert.equal(await askOnce({
    socket, token: TOKEN, pid: 4242, prompt: QUESTION, timeoutMs: 5000,
  }), 's3cret');
});

test('importing the helper from a process without a script file runs nothing and throws nothing', TIMEOUT, async () => {
  const code = `const m = await import(${JSON.stringify(HELPER)}); console.log(typeof m.main);`;
  const r = await new Promise((resolve) => {
    const child = spawn(process.execPath, ['--input-type=module', '-e', code], { env: { PATH: process.env.PATH } });
    let out = '';
    let err = '';
    child.stdout.on('data', (chunk) => { out += chunk; });
    child.stderr.on('data', (chunk) => { err += chunk; });
    child.on('close', (status) => resolve({ status, out, err }));
  });
  assert.deepEqual(r, { status: 0, out: 'function\n', err: '' });
});

test('startedAsProgram: the script that Node runs, never inside a program file, where every module has the url of the program', () => {
  const url = new URL('../src/ssh-askpass.js', import.meta.url).href;
  assert.equal(startedAsProgram(false, HELPER, url), true);
  assert.equal(startedAsProgram(true, HELPER, url), false);
  assert.equal(startedAsProgram(false, '/nowhere/file', url), false);
  assert.equal(startedAsProgram(false, undefined, url), false);
});
