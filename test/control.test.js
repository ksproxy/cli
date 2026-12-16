import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { spawn } from 'node:child_process';
import net from 'node:net';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  MAX_CONTROL_CONNECTIONS, MAX_CONTROL_LINE_BYTES, MAX_CONTROL_REQUEST_BYTES, askControl, startControlServer,
} from '../src/control.js';
import { tempDir } from './temp.js';

const TIMEOUT = { timeout: 15000 };
const BAD = '{"error":"the request could not be read"}\n';

const socketIn = () => path.join(tempDir('ksp-again-'), 'ctl');

// Writes text on a raw connection, then collects what the server answers until it closes the connection.
// half: end our side after the text, as a client that sends its line and closes its output does.
function raw(socket, text, { half = false } = {}) {
  return new Promise((resolve, reject) => {
    const conn = net.connect(socket);
    let got = '';
    conn.setEncoding('utf8');
    conn.on('data', (chunk) => { got += chunk; });
    conn.on('error', reject);
    conn.on('close', () => resolve(got));
    conn.on('connect', () => (half ? conn.end(text) : conn.write(text)));
  });
}

// A server that has never been asked: its handler records every call.
async function serve(t, handle, options = {}) {
  const socket = socketIn();
  const calls = [];
  const control = await startControlServer({
    socket,
    handle: async (name, send, signal) => {
      calls.push(name);
      return handle(name, send, signal);
    },
    ...options,
  });
  t.after(() => control.close());
  return { socket, calls, control };
}

// A net server of the test's own: listen(), and every connection destroyed and the server closed when the test ends.
function ownServer(t, onConnection) {
  const socket = socketIn();
  const conns = new Set();
  const server = net.createServer((conn) => {
    conns.add(conn);
    conn.on('error', () => {});
    conn.on('close', () => conns.delete(conn));
    onConnection(conn);
  });
  return new Promise((resolve) => {
    server.listen(socket, () => {
      t.after(() => new Promise((done) => { server.close(done); conns.forEach((conn) => conn.destroy()); }));
      resolve(socket);
    });
  });
}

// A server of the test's own that writes the given text to a client and ends: for answers the real server never gives.
function textServer(t, text) {
  return ownServer(t, (conn) => conn.on('data', () => conn.end(text)));
}

test('a request and its answers arrive in order, and the socket is private', TIMEOUT, async (t) => {
  const { socket, calls } = await serve(t, async (name, send) => {
    send({ wait: 'passphrase' });
    send({ login: 'http://127.0.0.1:1/x' });
    send({ line: `live ${name} UP` });
    send({ error: 'a reason' });
    send({ end: 0 });
  });
  assert.equal(fs.statSync(socket).mode & 0o777, 0o600);
  const seen = [];
  const result = await askControl(socket, 'web1', (m) => seen.push(m));
  assert.deepEqual(result, { end: 0 });
  assert.deepEqual(seen, [
    { wait: 'passphrase' }, { login: 'http://127.0.0.1:1/x' }, { line: 'live web1 UP' }, { error: 'a reason' },
  ]);
  assert.deepEqual(calls, ['web1']);
});

test('an end with 1 is passed on', TIMEOUT, async (t) => {
  const { socket } = await serve(t, async (name, send) => { send({ end: 1 }); });
  assert.deepEqual(await askControl(socket, 'web1', () => {}), { end: 1 });
});

test('the limits are the ones of the plan', () => {
  assert.equal(MAX_CONTROL_REQUEST_BYTES, 1024);
  assert.equal(MAX_CONTROL_LINE_BYTES, 16384);
  assert.equal(MAX_CONTROL_CONNECTIONS, 8);
});

test('a request that is not exactly the reconnect of a name gets one error answer, and handle is never called', TIMEOUT, async (t) => {
  const { socket, calls } = await serve(t, async () => {});
  const requests = [
    '{"reconnect":"web 1"}\n',
    '{"reconnect":"Web1"}\n',
    '{"reconnect":""}\n',
    `{"reconnect":"${'a'.repeat(32)}"}\n`,
    '{"reconnect":1}\n',
    '{"reconnect":"web1","x":1}\n',
    '{"x":"web1"}\n',
    '{}\n',
    '[]\n',
    'null\n',
    '"web1"\n',
    'not json\n',
    '\n',
    `${'x'.repeat(MAX_CONTROL_REQUEST_BYTES + 1)}\n`,
    'x'.repeat(MAX_CONTROL_REQUEST_BYTES + 1),
    // one byte over the limit with the newline: a valid request padded with spaces
    `{"reconnect":"web1"${' '.repeat(MAX_CONTROL_REQUEST_BYTES - 20)}}\n`,
  ];
  for (const request of requests) {
    assert.equal(await raw(socket, request), BAD, JSON.stringify(request.slice(0, 40)));
  }
  assert.deepEqual(calls, []);
});

test('a request line of exactly the limit is read', TIMEOUT, async (t) => {
  const { socket, calls } = await serve(t, async (name, send) => { send({ end: 0 }); });
  const padded = `{"reconnect":"web1"${' '.repeat(MAX_CONTROL_REQUEST_BYTES - 21)}}\n`;
  assert.equal(Buffer.byteLength(padded), MAX_CONTROL_REQUEST_BYTES);
  assert.equal(await raw(socket, padded), '{"end":0}\n');
  assert.deepEqual(calls, ['web1']);
});

test('only the first line is a request: what follows it is ignored', TIMEOUT, async (t) => {
  const { socket, calls } = await serve(t, async (name, send) => { send({ end: 0 }); });
  assert.equal(await raw(socket, '{"reconnect":"web1"}\n{"reconnect":"web2"}\n'), '{"end":0}\n');
  assert.deepEqual(calls, ['web1']);
});

test('a request that arrives in pieces is parsed once its line is whole', TIMEOUT, async (t) => {
  const { socket, calls } = await serve(t, async (name, send) => { send({ end: 0 }); });
  let callsBefore = null;
  const answer = new Promise((resolve) => {
    const conn = net.connect(socket);
    let got = '';
    conn.setEncoding('utf8');
    conn.on('data', (chunk) => { got += chunk; });
    conn.on('close', () => resolve(got));
    conn.on('connect', async () => {
      conn.write('{"recon');
      await new Promise((done) => { setTimeout(done, 30); });
      callsBefore = [...calls];
      conn.write('nect":"web1"}\n');
    });
  });
  assert.equal(await answer, '{"end":0}\n');
  assert.deepEqual(callsBefore, []);
  assert.deepEqual(calls, ['web1']);
});

test('no whole line within requestTimeoutMs closes the connection, and handle is never called', TIMEOUT, async (t) => {
  const { socket, calls } = await serve(t, async () => {}, { requestTimeoutMs: 100 });
  const started = Date.now();
  assert.equal(await raw(socket, '{"reconnect":"web1"'), '');
  assert.ok(Date.now() - started < 5000);
  assert.deepEqual(calls, []);
});

test('a client that closes without a line is dropped at once', TIMEOUT, async (t) => {
  const { socket, calls } = await serve(t, async () => {}, { requestTimeoutMs: 60000 });
  assert.equal(await raw(socket, '', { half: true }), '');
  assert.deepEqual(calls, []);
});

test('a message over the line limit is not sent and says so; the next one arrives', TIMEOUT, async (t) => {
  const results = [];
  const { socket } = await serve(t, async (name, send) => {
    results.push(send({ line: 'x'.repeat(MAX_CONTROL_LINE_BYTES) }));
    results.push(send({ line: 'x'.repeat(MAX_CONTROL_LINE_BYTES - 20) }));
    results.push(send({ line: 'after' }));
    results.push(send(undefined));
    const loop = {};
    loop.self = loop;
    results.push(send(loop));
    send({ end: 0 });
  });
  const seen = [];
  assert.deepEqual(await askControl(socket, 'web1', (m) => seen.push(m)), { end: 0 });
  assert.deepEqual(results, [false, true, true, false, false]);
  assert.equal(seen.length, 2);
  assert.equal(seen[1].line, 'after');
});

test('a handle that throws or rejects ends the answer with end 1; one that returns leaves the connection to close', TIMEOUT, async (t) => {
  const { socket } = await serve(t, async (name, send) => {
    if (name === 'boom') throw new Error('secret reason');
    if (name === 'sync') return Promise.reject(new Error('x'));
    send({ line: 'only a line' });
    return undefined;
  });
  const seen = [];
  assert.deepEqual(await askControl(socket, 'boom', (m) => seen.push(m)), { end: 1 });
  assert.deepEqual(await askControl(socket, 'sync', (m) => seen.push(m)), { end: 1 });
  assert.deepEqual(seen, []);
  assert.deepEqual(await askControl(socket, 'quiet', (m) => seen.push(m)), { gone: 'closed' });
  assert.deepEqual(seen, [{ line: 'only a line' }]);
});

test('a throw before the first await also ends with end 1', TIMEOUT, async (t) => {
  const socket = socketIn();
  const control = await startControlServer({
    socket,
    handle: () => { throw new Error('plain throw'); },
  });
  t.after(() => control.close());
  assert.deepEqual(await askControl(socket, 'web1', () => {}), { end: 1 });
});

test('close during a handle aborts its signal, drops the connection, and removes the file', TIMEOUT, async (t) => {
  let aborted = null;
  let sentAfter = null;
  let release;
  const reached = new Promise((resolve) => { release = resolve; });
  const { socket, control } = await serve(t, async (name, send, signal) => {
    release();
    await new Promise((resolve) => { signal.addEventListener('abort', resolve, { once: true }); });
    aborted = signal.aborted;
    sentAfter = send({ line: 'too late' });
  });
  const seen = [];
  const asked = askControl(socket, 'web1', (m) => seen.push(m));
  await reached;
  await control.close();
  assert.deepEqual(await asked, { gone: 'closed' });
  assert.equal(aborted, true);
  assert.equal(sentAfter, false);
  assert.deepEqual(seen, []);
  assert.equal(fs.existsSync(socket), false);
  assert.deepEqual(await askControl(socket, 'web1', () => {}), { gone: 'refused' });
});

test('a client that leaves does not stop the handle, and its later messages say they were not sent', TIMEOUT, async (t) => {
  let release;
  const gate = new Promise((resolve) => { release = resolve; });
  let signalState = null;
  const results = [];
  let done;
  const finished = new Promise((resolve) => { done = resolve; });
  const { socket } = await serve(t, async (name, send, signal) => {
    results.push(send({ line: 'first' }));
    await gate;
    await new Promise((resolve) => { setTimeout(resolve, 100); });
    results.push(send({ line: 'second' }));
    signalState = signal.aborted;
    done();
  });
  await new Promise((resolve) => {
    const conn = net.connect(socket);
    conn.on('error', () => {});
    conn.on('connect', () => conn.write('{"reconnect":"web1"}\n'));
    conn.once('data', () => { conn.destroy(); resolve(); });
  });
  release();
  await finished;
  assert.deepEqual(results, [true, false]);
  assert.equal(signalState, false);
});

test('at most MAX_CONTROL_CONNECTIONS connections are open at once', TIMEOUT, async (t) => {
  const { socket } = await serve(t, async (name, send) => { send({ end: 0 }); }, { requestTimeoutMs: 60000 });
  const idle = [];
  for (let i = 0; i < MAX_CONTROL_CONNECTIONS; i += 1) {
    await new Promise((resolve) => {
      const conn = net.connect(socket, resolve);
      conn.on('error', () => {});
      idle.push(conn);
    });
  }
  t.after(() => idle.forEach((conn) => conn.destroy()));
  assert.equal(await raw(socket, '{"reconnect":"web1"}\n').catch(() => ''), '');
  idle.pop().destroy();
  await new Promise((resolve) => { setTimeout(resolve, 100); });
  assert.equal(await raw(socket, '{"reconnect":"web1"}\n'), '{"end":0}\n');
});

test('an old file at the path is removed first', TIMEOUT, async (t) => {
  const socket = socketIn();
  fs.writeFileSync(socket, 'old');
  const control = await startControlServer({ socket, handle: async (name, send) => { send({ end: 0 }); } });
  t.after(() => control.close());
  assert.deepEqual(await askControl(socket, 'web1', () => {}), { end: 0 });
});

test('the server fails cleanly when it cannot listen, and when it cannot make the socket private', TIMEOUT, async (t) => {
  const missing = path.join(tempDir('ksp-again-'), 'none', 'ctl');
  await assert.rejects(startControlServer({ socket: missing, handle: async () => {} }), /ENOENT|EACCES/);
  const socket = socketIn();
  t.mock.method(fs, 'chmodSync', () => { throw new Error('chmod failed'); });
  await assert.rejects(startControlServer({ socket, handle: async () => {} }), /chmod failed/);
  t.mock.restoreAll();
  const control = await startControlServer({ socket, handle: async (name, send) => { send({ end: 0 }); } });
  t.after(() => control.close());
  assert.deepEqual(await askControl(socket, 'web1', () => {}), { end: 0 });
});

test('askControl says refused when nothing listens', TIMEOUT, async () => {
  const dir = tempDir('ksp-again-');
  assert.deepEqual(await askControl(path.join(dir, 'none'), 'web1', () => {}), { gone: 'refused' });
  const stale = path.join(dir, 'stale');
  fs.writeFileSync(stale, '');
  assert.deepEqual(await askControl(stale, 'web1', () => {}), { gone: 'refused' });
});

test('askControl ends with closed on an answer that is not one of the five shapes', TIMEOUT, async (t) => {
  const bad = [
    '{"other":1}\n', '{"wait":"other"}\n', '{"wait":1}\n', '{"login":1}\n', '{"line":1}\n', '{"error":null}\n',
    '{"end":2}\n', '{"end":"0"}\n', '{"line":"a","end":0}\n', '[]\n', 'null\n', '7\n', 'not json\n', '{}\n',
  ];
  for (const text of bad) {
    const socket = await textServer(t, `{"line":"fine"}\n${text}{"end":0}\n`);
    const seen = [];
    const result = await askControl(socket, 'web1', (m) => seen.push(m));
    assert.deepEqual(result, { gone: 'closed' }, text);
    assert.deepEqual(seen, [{ line: 'fine' }], text);
  }
});

test('askControl ends with closed on a line over the limit, whole or not', TIMEOUT, async (t) => {
  // One byte over the limit with its line end, after a short line: a socket of macOS gives at most 8 KiB at once, so
  // without the short line the limit would be reached just before the line end came, as with the endless line below.
  const line = JSON.stringify({ line: 'x'.repeat(MAX_CONTROL_LINE_BYTES - '{"line":""}'.length) });
  assert.equal(Buffer.byteLength(`${line}\n`), MAX_CONTROL_LINE_BYTES + 1);
  const whole = await textServer(t, `{"line":"fine"}\n${line}\n{"end":0}\n`);
  const seen = [];
  assert.deepEqual(await askControl(whole, 'web1', (m) => seen.push(m)), { gone: 'closed' });
  const endless = await textServer(t, 'y'.repeat(MAX_CONTROL_LINE_BYTES + 1));
  assert.deepEqual(await askControl(endless, 'web1', (m) => seen.push(m)), { gone: 'closed' });
  assert.deepEqual(seen, [{ line: 'fine' }]);
});

test('askControl ends with closed and drops the connection when over the limit is held with no newline and the server stays open', TIMEOUT, async (t) => {
  let closedByClient;
  const seen = new Promise((resolve) => { closedByClient = resolve; });
  const socket = await ownServer(t, (conn) => {
    conn.on('close', closedByClient);
    // The line never ends and the server never closes its side: only the limit of the client can end this.
    conn.on('data', () => conn.write('y'.repeat(MAX_CONTROL_LINE_BYTES + 1)));
  });
  const messages = [];
  assert.deepEqual(await askControl(socket, 'web1', (m) => messages.push(m)), { gone: 'closed' });
  await seen;
  assert.deepEqual(messages, []);
});

test('askControl ends with closed when the connection ends without an end, and ignores what follows an end', TIMEOUT, async (t) => {
  const none = await textServer(t, '{"line":"a"}\n');
  assert.deepEqual(await askControl(none, 'web1', () => {}), { gone: 'closed' });
  const half = await textServer(t, '{"line":"a"}\n{"line":"b"');
  assert.deepEqual(await askControl(half, 'web1', () => {}), { gone: 'closed' });
  const after = await textServer(t, '{"end":0}\n{"line":"late"}\n');
  const seen = [];
  assert.deepEqual(await askControl(after, 'web1', (m) => seen.push(m)), { end: 0 });
  assert.deepEqual(seen, []);
});

test('askControl ends with closed, and drops the connection, when onMessage gives false', TIMEOUT, async (t) => {
  let closedByClient;
  const closed = new Promise((resolve) => { closedByClient = resolve; });
  const socket = await ownServer(t, (conn) => {
    conn.on('close', closedByClient);
    // The server stays open after the second line: only the client can end this.
    conn.on('data', () => conn.write('{"line":"a"}\n{"login":"x"}\n{"line":"late"}\n'));
  });
  const seen = [];
  const result = await askControl(socket, 'web1', (m) => {
    seen.push(m);
    return Object.hasOwn(m, 'login') ? false : undefined;
  });
  assert.deepEqual(result, { gone: 'closed' });
  assert.deepEqual(seen, [{ line: 'a' }, { login: 'x' }]);
  await closed;
});

test('askControl sends exactly the request line', TIMEOUT, async (t) => {
  let got = '';
  const socket = await ownServer(t, (conn) => conn.on('data', (chunk) => { got += chunk; conn.end('{"end":0}\n'); }));
  assert.deepEqual(await askControl(socket, 'web1', () => {}), { end: 0 });
  assert.equal(got, '{"reconnect":"web1"}\n');
});

test('a connection that breaks after the connect is closed, not refused', TIMEOUT, async (t) => {
  const socket = await ownServer(t, (conn) => conn.on('data', () => conn.destroy()));
  assert.deepEqual(await askControl(socket, 'web1', () => {}), { gone: 'closed' });
});

// Runs test/fixtures/control-child.js and gives { code, out } once the child ends BY ITSELF; a child that is still running
// after waitMs is killed and gives code null.
function runChild(scenario, waitMs) {
  const script = fileURLToPath(new URL('./fixtures/control-child.js', import.meta.url));
  return new Promise((resolve) => {
    const child = spawn(process.execPath, [script, socketIn(), scenario], { stdio: ['ignore', 'pipe', 'inherit'] });
    let out = '';
    child.stdout.setEncoding('utf8');
    child.stdout.on('data', (chunk) => { out += chunk; });
    const killer = setTimeout(() => child.kill('SIGKILL'), waitMs);
    child.on('close', (code) => {
      clearTimeout(killer);
      resolve({ code, out });
    });
  });
}

test('after close() and a handle that settles later, no timer of the server is left: the process ends by itself', { timeout: 30000 }, async () => {
  assert.deepEqual(await runChild('close', 10000), { code: 0, out: 'false\n' });
});

test('after the client left and a handle that settles later, no timer of the server is left: the process ends by itself', { timeout: 30000 }, async () => {
  assert.deepEqual(await runChild('leave', 10000), { code: 0, out: 'false\n' });
});

// Waits for a condition, checked every few milliseconds, with a deadline.
async function waitUntil(predicate, what, ms = 10000) {
  const deadline = Date.now() + ms;
  while (!predicate()) {
    if (Date.now() > deadline) throw new Error(`timed out waiting for ${what}`);
    // eslint-disable-next-line no-await-in-loop
    await new Promise((resolve) => { setTimeout(resolve, 5); });
  }
}

test('askControl with a signal: an abort drops the connection at once, which the server sees, and ends with aborted', TIMEOUT, async () => {
  const socket = socketIn();
  const seen = { asked: 0, closed: false };
  const server = net.createServer((conn) => {
    conn.setEncoding('utf8');
    conn.on('error', () => {});
    conn.on('data', () => {
      seen.asked += 1;
      // As a start whose store waits for its passphrase in its own terminal, without limit.
      conn.write('{"wait":"passphrase"}\n');
    });
    conn.on('close', () => { seen.closed = true; });
  });
  await new Promise((resolve) => { server.listen(socket, resolve); });
  try {
    const stop = new AbortController();
    const messages = [];
    const asked = askControl(socket, 'web1', (m) => {
      messages.push(m);
      stop.abort();
    }, { signal: stop.signal });
    assert.deepEqual(await asked, { gone: 'aborted' });
    assert.deepEqual(messages, [{ wait: 'passphrase' }]);
    await waitUntil(() => seen.closed, 'the server to see the close');
    // A signal aborted before: nothing connects.
    assert.deepEqual(await askControl(socket, 'web1', () => {}, { signal: AbortSignal.abort() }), { gone: 'aborted' });
    assert.equal(seen.asked, 1);
  } finally {
    server.close();
  }
});
