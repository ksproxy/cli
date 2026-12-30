import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { getEventListeners } from 'node:events';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  ACK_LINE, CALL_FAILED, GO_LINE, MAX_ACK_WAIT_MS, MAX_ANSWER_BYTES, MAX_CALL_BYTES, MAX_CONNECTIONS, STOP_GO_WAIT_MS, askCall, callRefusal,
  callSocketOpen, sendAndClose, startCallServer,
} from '../src/server/broker.js';
import { tempDir } from './temp.js';

const call = (extra = {}) => ({
  kind: 'vault', name: 'v1', input: 'say hi', timeoutSeconds: 5, ...extra,
});
const refused = (why, word = 'vault', name = 'v1') => ({ text: `REFUSED (${word} ${name}): ${why}`, isError: true });
// A refusal of a call that never reached the session: the caller audits it with notSent.
const notSent = (why, short, word = 'vault', name = 'v1') => ({ ...refused(why, word, name), notSent: { reason: why, short } });
const plain = (why) => ({ text: `REFUSED: ${why}`, isError: true });

function tmp() {
  return fs.realpathSync(tempDir('ks-brk-'));
}

async function withServer(handle, body, options = {}) {
  const dir = tmp();
  const socket = path.join(dir, 'call-sock');
  const server = await startCallServer({
    socket, handle, requestTimeoutMs: options.requestTimeoutMs, goMarginMs: options.goMarginMs,
  });
  try {
    await body(socket, dir);
  } finally {
    await server.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

async function withRawServer(onConnection, body) {
  const dir = tmp();
  const socket = path.join(dir, 's');
  const open = new Set();
  const server = net.createServer((conn) => {
    open.add(conn);
    conn.on('close', () => open.delete(conn));
    conn.on('error', () => {});
    onConnection(conn);
  });
  await new Promise((resolve) => server.listen(socket, resolve));
  try {
    await body(socket);
  } finally {
    for (const conn of open) conn.destroy();
    await new Promise((resolve) => server.close(resolve));
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

function raw(socket, text, { end = false } = {}) {
  return new Promise((resolve) => {
    let got = '';
    const conn = net.connect(socket, () => {
      if (end) conn.end(text);
      else conn.write(text);
    });
    conn.setEncoding('utf8');
    conn.on('data', (c) => { got += c; });
    conn.on('close', () => resolve(got));
    conn.on('error', () => {});
  });
}

test('the fixed texts are defined once and a refusal names the target when it can', () => {
  assert.deepEqual(CALL_FAILED, {
    noAnswer: 'the session did not answer',
    timedOut: 'the session did not answer: timed out',
    unsendable: 'the call could not be sent',
    replyTooLarge: 'the answer is too large',
    badReply: 'the answer could not be read',
    badRequest: 'the call could not be read',
    failed: 'the call failed inside the session',
    notOpen: 'this target is not open in the session',
  });
  assert.equal(MAX_CALL_BYTES, 256 * 1024);
  assert.equal(MAX_ANSWER_BYTES, 16 * 1024 * 1024);
  assert.deepEqual(callRefusal(CALL_FAILED.failed), plain(CALL_FAILED.failed));
  assert.deepEqual(callRefusal(CALL_FAILED.failed, 'vault', 'x'.repeat(100)), {
    text: `REFUSED (vault ${'x'.repeat(63)}…): the call failed inside the session`, isError: true,
  });
});

test('a good call reaches the handler with the request and a signal, and its answer comes back; the socket is private', async () => {
  const seen = [];
  await withServer(async (request, signal) => {
    seen.push({ request, aborted: signal.aborted });
    return { text: `did ${request.input}`, isError: false };
  }, async (socket, dir) => {
    assert.equal(fs.statSync(socket).mode & 0o777, 0o600);
    assert.ok(fs.statSync(dir).isDirectory());
    assert.deepEqual(await askCall(socket, call(), 2000, 'vault'), { text: 'did say hi', isError: false });
    assert.deepEqual(await askCall(socket, call({ input: ['a', 'b'] }), 2000, 'vault'), { text: 'did a,b', isError: false });
    assert.deepEqual(await askCall(socket, call(), 2000, 'vault'), { text: 'did say hi', isError: false });
  });
  assert.deepEqual(seen[0], { request: call(), aborted: false });
  assert.deepEqual(seen[1].request.input, ['a', 'b']);
  assert.equal(seen.length, 3);
});

test('a handler that throws, rejects or answers with a wrong shape is a refusal with the fixed text, never the error', async () => {
  const answers = [
    () => { throw new Error('/secret/path SECRET=1'); },
    async () => { throw new Error('/secret/path SECRET=1'); },
    async () => null,
    async () => ({ text: 1, isError: false }),
    async () => ({ text: 'x', isError: 'no' }),
    async () => 'just text',
  ];
  let i = 0;
  await withServer((...args) => answers[i](...args), async (socket) => {
    for (i = 0; i < answers.length; i += 1) {
      const reply = await askCall(socket, call(), 2000, 'vault');
      assert.deepEqual(reply, plain(CALL_FAILED.failed), String(i));
      assert.ok(!reply.text.includes('SECRET'));
    }
  });
});

test('a request with a wrong shape is refused by the server before the handler', async () => {
  let calls = 0;
  await withServer(async () => {
    calls += 1;
    return { text: 'ran', isError: false };
  }, async (socket) => {
    const bad = [
      null, [], 'text', 5,
      { name: 'v1', input: 'x', timeoutSeconds: 5 },
      call({ kind: 1 }), call({ name: null }), call({ input: undefined }),
      call({ timeoutSeconds: 0 }), call({ timeoutSeconds: 601 }), call({ timeoutSeconds: 1.5 }), call({ timeoutSeconds: '5' }),
    ];
    for (const request of bad) {
      const reply = await askCall(socket, request, 2000, 'vault');
      assert.equal(reply.isError, true, JSON.stringify(request));
      assert.match(reply.text, /: the call could not be read$/, JSON.stringify(request));
    }
    assert.deepEqual(JSON.parse(await raw(socket, '{nope\n')), plain(CALL_FAILED.badRequest));
    assert.deepEqual(await askCall(socket, call({ timeoutSeconds: 600 }), 2000, 'vault'), { text: 'ran', isError: false });
    assert.deepEqual(await askCall(socket, call({ timeoutSeconds: 1 }), 2000, 'vault'), { text: 'ran', isError: false });
  });
  assert.equal(calls, 2);
});

test('the server reads one request per connection across chunks, and ignores what follows the newline', async () => {
  const seen = [];
  await withServer(async (request) => {
    seen.push(request);
    return { text: 'ok', isError: false };
  }, async (socket) => {
    const text = `${JSON.stringify(call())}\n${JSON.stringify(call({ input: 'second' }))}\n`;
    const got = await new Promise((resolve) => {
      let out = '';
      const conn = net.connect(socket, () => {
        conn.write(text.slice(0, 10));
        setTimeout(() => conn.write(text.slice(10)), 30);
      });
      conn.setEncoding('utf8');
      conn.on('data', (c) => { out += c; });
      conn.on('close', () => resolve(out));
    });
    assert.deepEqual(JSON.parse(got), { text: 'ok', isError: false });
  });
  assert.equal(seen.length, 1);
  assert.equal(seen[0].input, 'say hi');
});

test('an oversized request is refused by the client without sending, and dropped by the server', async () => {
  let calls = 0;
  await withServer(async () => {
    calls += 1;
    return { text: 'ran', isError: false };
  }, async (socket) => {
    assert.deepEqual(await askCall(socket, call({ input: 'x'.repeat(MAX_CALL_BYTES) }), 2000, 'vault'), notSent(CALL_FAILED.unsendable, 'call not sent'));
    assert.deepEqual(await askCall(socket, call({ input: 10n }), 2000, 'vault'), notSent(CALL_FAILED.unsendable, 'call not sent'));
    assert.equal(await raw(socket, 'x'.repeat(MAX_CALL_BYTES + 10)), '');
    const fits = call({ input: 'y'.repeat(MAX_CALL_BYTES - 200) });
    assert.deepEqual(await askCall(socket, fits, 2000, 'vault'), { text: 'ran', isError: false });
  });
  assert.equal(calls, 1);
});

test('an oversized answer is replaced by the server and refused by the client', async () => {
  await withServer(async () => ({ text: 'z'.repeat(MAX_ANSWER_BYTES), isError: false }), async (socket) => {
    assert.deepEqual(await askCall(socket, call(), 5000, 'vault'), plain(CALL_FAILED.replyTooLarge));
  });
  await withRawServer((conn) => {
    conn.resume();
    conn.end(`${JSON.stringify({ text: 'z'.repeat(MAX_ANSWER_BYTES + 10), isError: false })}\n`);
  }, async (socket) => {
    assert.deepEqual(await askCall(socket, call(), 5000, 'vault'), refused(CALL_FAILED.replyTooLarge));
  });
});

test('the client counts the bytes of the answer, not its characters, over many chunks', async () => {
  const line = (count) => `${JSON.stringify({ text: 'é'.repeat(count), isError: false })}\n`;
  const fits = (MAX_ANSWER_BYTES - Buffer.byteLength(line(0))) / 2;
  let count = fits;
  await withRawServer((conn) => {
    conn.resume();
    conn.end(line(count));
  }, async (socket) => {
    const whole = await askCall(socket, call(), 5000, 'vault');
    assert.equal(whole.text.length, fits);
    assert.equal(whole.isError, false);
    count = fits + 1;
    assert.deepEqual(await askCall(socket, call(), 5000, 'vault'), refused(CALL_FAILED.replyTooLarge));
  });
});

test('a malformed answer, an empty one and a closed connection are refusals', async () => {
  let mode;
  await withRawServer((conn) => {
    conn.resume();
    if (mode === 'garbage') conn.end('not json\n');
    if (mode === 'null') conn.end('null\n');
    if (mode === 'text') conn.end('{"text":5,"isError":false}\n');
    if (mode === 'flag') conn.end('{"text":"t","isError":"yes"}\n');
    if (mode === 'empty') conn.end();
    if (mode === 'drop') conn.destroy();
    if (mode === 'good') conn.end('{"text":"t","isError":true}\n');
  }, async (socket) => {
    for (mode of ['garbage', 'null', 'text', 'flag']) {
      assert.deepEqual(await askCall(socket, call(), 2000, 'vault'), refused(CALL_FAILED.badReply), mode);
    }
    for (mode of ['empty', 'drop']) {
      assert.deepEqual(await askCall(socket, call(), 2000, 'vault'), refused(CALL_FAILED.noAnswer), mode);
    }
    mode = 'good';
    assert.deepEqual(await askCall(socket, call(), 2000, 'vault'), { text: 't', isError: true });
  });
});

test('no socket is a refusal', async () => {
  assert.deepEqual(await askCall('/tmp/ks-no-such-call-socket', call(), 2000, 'vault'), notSent(CALL_FAILED.noAnswer, 'session did not answer'));
  assert.deepEqual(await askCall('/tmp/ks-no-such-call-socket', call({ name: 'other' }), 2000, 'echo'), notSent(CALL_FAILED.noAnswer, 'session did not answer', 'echo', 'other'));
});

test('the client gives up at its time limit, also on a server that trickles bytes', async () => {
  const timers = new Set();
  await withRawServer((conn) => {
    conn.resume();
    const timer = setInterval(() => conn.write(' '), 20);
    timers.add(timer);
    conn.on('close', () => clearInterval(timer));
  }, async (socket) => {
    const started = Date.now();
    assert.deepEqual(await askCall(socket, call(), 150, 'vault'), refused(CALL_FAILED.timedOut));
    assert.ok(Date.now() - started < 2000);
  });
  for (const timer of timers) clearInterval(timer);
});

test('the server drops a client that does not finish its request in time', async () => {
  let calls = 0;
  await withServer(async () => {
    calls += 1;
    return { text: 'ran', isError: false };
  }, async (socket) => {
    const started = Date.now();
    assert.equal(await raw(socket, '{"kind":"vault"'), '');
    assert.ok(Date.now() - started < 3000);
  }, { requestTimeoutMs: 100 });
  assert.equal(calls, 0);
});

test('the time limit covers the whole request, so a client that sends a byte now and then is dropped too', async () => {
  let calls = 0;
  await withServer(async () => {
    calls += 1;
    return { text: 'ran', isError: false };
  }, async (socket) => {
    const started = Date.now();
    const closed = await new Promise((resolve) => {
      const conn = net.connect(socket);
      conn.on('error', () => {});
      const timer = setInterval(() => conn.write(' '), 50);
      conn.on('close', () => {
        clearInterval(timer);
        resolve(Date.now() - started);
      });
    });
    assert.ok(closed < 3000, `dropped after ${closed} ms`);
  }, { requestTimeoutMs: 300 });
  assert.equal(calls, 0);
});

test('the server takes at most 64 connections at once', async () => {
  await withServer(async () => ({ text: 'ran', isError: false }), async (socket) => {
    const held = [];
    for (let i = 0; i < 64; i += 1) {
      held.push(await new Promise((resolve) => {
        const conn = net.connect(socket, () => resolve(conn));
        conn.on('error', () => {});
      }));
    }
    await new Promise((resolve) => setTimeout(resolve, 100));
    assert.equal(await raw(socket, `${JSON.stringify(call())}\n`), '');
    held.pop().destroy();
    await new Promise((resolve) => setTimeout(resolve, 100));
    assert.deepEqual(JSON.parse(await raw(socket, `${JSON.stringify(call())}\n`)), { text: 'ran', isError: false });
    for (const conn of held) conn.destroy();
  });
});

// A client that sends one line and then keeps its side open for ever, reading or not.
function holdAfterLine(socket, line, { read = true } = {}) {
  return new Promise((resolve) => {
    const conn = net.connect({ path: socket, allowHalfOpen: true }, () => {
      conn.write(line);
      resolve(conn);
    });
    if (!read) conn.pause();
    conn.on('error', () => {});
  });
}

test('64 clients that send a line and never close do not stop a 65th call: the server closes each one after its answer', async () => {
  await withServer(async () => ({ text: 'ran', isError: false }), async (socket) => {
    const held = [];
    for (let i = 0; i < 64; i += 1) held.push(await holdAfterLine(socket, `${JSON.stringify(call())}\n`));
    for (let i = 0; i < 64; i += 1) held.push(await holdAfterLine(socket, '{"kind":"http","name":"x","input":{},"timeoutSeconds":5}\n'));
    await new Promise((resolve) => setTimeout(resolve, 200));
    assert.deepEqual(await askCall(socket, call(), 2000, 'vault'), { text: 'ran', isError: false });
    for (const conn of held) conn.destroy();
  }, { requestTimeoutMs: 60000 });
});

test('a client that does not read a large answer is dropped requestTimeoutMs after the answer, so it gives its place back', async () => {
  await withServer(async (request) => ({ text: request.input === 'big' ? 'x'.repeat(900000) : 'ran', isError: false }), async (socket) => {
    const line = `${JSON.stringify(call({ input: 'big' }))}\n`;
    const held = await Promise.all(Array.from({ length: 64 }, () => holdAfterLine(socket, line, { read: false })));
    await new Promise((resolve) => setTimeout(resolve, 2500));
    assert.deepEqual(await askCall(socket, call(), 2000, 'vault'), { text: 'ran', isError: false });
    for (const conn of held) conn.destroy();
  }, { requestTimeoutMs: 2000 });
});

// Whether the system buffers a large answer is up to the system, so the drop of a client that does not read is shown
// on a stand-in connection whose write never finishes.
test('sendAndClose destroys a connection whose answer is never sent once waitMs has passed, and clears its timer on close', async () => {
  const made = () => {
    const events = { close: [] };
    const conn = {
      destroyed: 0,
      ended: null,
      on: (name, fn) => events[name].push(fn),
      end(line) { this.ended = line; },
      destroy() {
        this.destroyed += 1;
        for (const fn of events.close) fn();
      },
    };
    return conn;
  };
  const stuck = made();
  sendAndClose(stuck, 'line\n', 50);
  assert.equal(stuck.ended, 'line\n');
  assert.equal(stuck.destroyed, 0);
  await new Promise((resolve) => setTimeout(resolve, 120));
  assert.equal(stuck.destroyed, 1);
  const sent = made();
  sent.end = (line, done) => done();
  sendAndClose(sent, 'line\n', 50);
  assert.equal(sent.destroyed, 1);
  await new Promise((resolve) => setTimeout(resolve, 120));
  assert.equal(sent.destroyed, 1, 'the timer was cleared when the connection closed');
});

test('a client that sent its line and waits for a long call keeps its place, and gets the answer', async () => {
  let release;
  const gate = new Promise((resolve) => { release = resolve; });
  await withServer(async () => {
    await gate;
    return { text: 'late', isError: false };
  }, async (socket) => {
    const waiting = askCall(socket, call(), 5000, 'vault');
    await new Promise((resolve) => setTimeout(resolve, 300));
    release();
    assert.deepEqual(await waiting, { text: 'late', isError: false });
  }, { requestTimeoutMs: 100 });
});

test('closing the server mid-call ends the call as a refusal, aborts the handler, removes the socket, and does not wait', async () => {
  const dir = tmp();
  const socket = path.join(dir, 'call-sock');
  let signal;
  let arrived;
  const inside = new Promise((resolve) => { arrived = resolve; });
  const server = await startCallServer({
    socket,
    handle: (request, s) => {
      signal = s;
      arrived();
      return new Promise(() => {});
    },
  });
  try {
    const waiting = askCall(socket, call(), 10000, 'vault');
    await inside;
    const started = Date.now();
    await server.close();
    assert.ok(Date.now() - started < 2000);
    assert.equal(signal.aborted, true);
    assert.deepEqual(await waiting, refused(CALL_FAILED.noAnswer));
    assert.equal(fs.existsSync(socket), false);
    assert.equal(await callSocketOpen(socket), false);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('a handler that answers after its client left does not upset the server', async () => {
  let release;
  let arrived;
  const inside = new Promise((resolve) => { arrived = resolve; });
  let first = true;
  await withServer((request) => {
    if (!first) return { text: `again ${request.input}`, isError: false };
    first = false;
    arrived();
    return new Promise((resolve) => { release = resolve; });
  }, async (socket) => {
    const conn = net.connect(socket, () => conn.write(`${JSON.stringify(call())}\n`));
    conn.on('error', () => {});
    await inside;
    await new Promise((resolve) => { conn.on('close', resolve); conn.destroy(); });
    release({ text: 'late', isError: false });
    await new Promise((resolve) => setImmediate(resolve));
    assert.deepEqual(await askCall(socket, call(), 2000, 'vault'), { text: 'again say hi', isError: false });
  });
});

test('callSocketOpen says whether something accepts a connection on the socket', async () => {
  await withServer(async () => ({ text: 'x', isError: false }), async (socket) => {
    assert.equal(await callSocketOpen(socket), true);
  });
  assert.equal(await callSocketOpen('/tmp/ks-no-such-call-socket'), false);
  const dir = tmp();
  const socket = path.join(dir, 's');
  const server = net.createServer(() => {});
  await new Promise((resolve) => server.listen(socket, resolve));
  try {
    assert.equal(await callSocketOpen(socket), true);
  } finally {
    await new Promise((resolve) => server.close(resolve));
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('startCallServer replaces a stale socket file and fails cleanly when it cannot listen or chmod', async (t) => {
  const dir = tmp();
  try {
    const socket = path.join(dir, 'call-sock');
    fs.writeFileSync(socket, 'stale');
    const server = await startCallServer({ socket, handle: async () => ({ text: 'fresh', isError: false }) });
    assert.deepEqual(await askCall(socket, call(), 2000, 'vault'), { text: 'fresh', isError: false });
    await server.close();
    await assert.rejects(startCallServer({ socket: path.join(dir, 'missing', 's'), handle: async () => null }), /listen/);
    t.mock.method(fs, 'chmodSync', () => { throw new Error('chmod failed'); });
    await assert.rejects(startCallServer({ socket, handle: async () => null }), /chmod failed/);
    t.mock.restoreAll();
    assert.deepEqual(await askCall(socket, call(), 2000, 'vault'), notSent(CALL_FAILED.noAnswer, 'session did not answer'));
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('the session acknowledges a call that asks for it, and runs it only on GO', async () => {
  let ran = 0;
  await withServer(async () => {
    ran += 1;
    return { text: 'ran', isError: false };
  }, async (socket) => {
    const got = await new Promise((resolve) => {
      let text = '';
      const conn = net.connect(socket, () => conn.write(`${JSON.stringify({ ...call(), ackWaitMs: 5000 })}\n`));
      conn.setEncoding('utf8');
      conn.on('data', (chunk) => {
        text += chunk;
        if (text === ACK_LINE) {
          assert.equal(ran, 0);
          conn.write(GO_LINE);
        }
      });
      conn.on('close', () => resolve(text));
    });
    assert.equal(got, `${ACK_LINE}{"text":"ran","isError":false}\n`);
  });
  assert.equal(ran, 1);
});

test('with acks, the acknowledgement is read and left out, also when it comes in pieces', async () => {
  await withRawServer((conn) => {
    conn.write(ACK_LINE.slice(0, 5));
    setImmediate(() => conn.end(`${ACK_LINE.slice(5)}{"text":"t","isError":false}\n`));
  }, async (socket) => {
    assert.deepEqual(await askCall(socket, call(), 2000, 'vault', { acks: true }), { text: 't', isError: false });
  });
  await withRawServer((conn) => conn.end(ACK_LINE), async (socket) => {
    // Acknowledged, then closed without an answer: the session had the call, so it audits it, not the caller.
    assert.deepEqual(await askCall(socket, call(), 2000, 'vault', { acks: true }), refused(CALL_FAILED.noAnswer));
  });
});

test('with acks, a call the session never read is marked not sent; without acks only an unopened connection is', async () => {
  await withRawServer((conn) => conn.end(), async (socket) => {
    assert.deepEqual(await askCall(socket, call(), 2000, 'vault', { acks: true }), notSent(CALL_FAILED.noAnswer, 'session did not answer'));
    assert.deepEqual(await askCall(socket, call(), 2000, 'vault'), refused(CALL_FAILED.noAnswer));
  });
  await withRawServer(() => {}, async (socket) => {
    assert.deepEqual(await askCall(socket, call(), 100, 'vault', { acks: true }), notSent(CALL_FAILED.timedOut, 'session did not answer'));
    assert.deepEqual(await askCall(socket, call(), 100, 'vault'), refused(CALL_FAILED.timedOut));
  });
});

test('with acks, a call over MAX_CONNECTIONS that the session drops unread is marked not sent', async () => {
  let started = 0;
  let allStarted;
  const full = new Promise((resolve) => { allStarted = resolve; });
  await withServer(async (_request, signal) => {
    started += 1;
    if (started === MAX_CONNECTIONS) allStarted();
    await new Promise((resolve) => { signal.addEventListener('abort', resolve, { once: true }); });
    return { text: 'stopped', isError: true };
  }, async (socket) => {
    const held = Array.from({ length: MAX_CONNECTIONS }, () => askCall(socket, call(), 10000, 'vault', { acks: true }));
    await full;
    assert.deepEqual(await askCall(socket, call(), 10000, 'vault', { acks: true }), notSent(CALL_FAILED.noAnswer, 'session did not answer'));
  });
  assert.equal(started, MAX_CONNECTIONS);
});

test('a call whose caller left before GO is never run', async () => {
  let ran = 0;
  await withServer(async () => {
    ran += 1;
    return { text: 'ran', isError: false };
  }, async (socket) => {
    await new Promise((resolve) => {
      const conn = net.connect(socket, () => {
        conn.write(`${JSON.stringify({ ...call(), ackWaitMs: 5000 })}\n`);
        conn.destroy();
        resolve();
      });
    });
    assert.deepEqual(await askCall(socket, call(), 2000, 'vault', { acks: true }), { text: 'ran', isError: false });
  });
  assert.equal(ran, 1);
});

test('a caller that leaves before its GO answers at once and sends none: with acks the call is marked not sent', async () => {
  for (const acks of [true, false]) {
    const leaver = new AbortController();
    let read = '';
    let closed;
    const gone = new Promise((resolve) => { closed = resolve; });
    await withRawServer((conn) => {
      conn.setEncoding('utf8');
      conn.on('data', (chunk) => {
        read += chunk;
        if (read.endsWith('\n')) leaver.abort();
      });
      conn.on('close', closed);
    }, async (socket) => {
      // The server never answers. The time limit has an answer of its own.
      const answer = await askCall(socket, call(), 10000, 'vault', { acks, leave: leaver.signal });
      assert.deepEqual(answer, acks ? notSent(CALL_FAILED.noAnswer, 'session did not answer') : refused(CALL_FAILED.noAnswer));
      await gone;
      assert.equal(read.split('\n').length, 2, 'the request line, and no GO');
      assert.equal(getEventListeners(leaver.signal, 'abort').length, 0);
    });
  }
});

test('a caller that leaves after its GO does not stop the call: the session ends it, and nobody gets the answer', async () => {
  const leaver = new AbortController();
  let began;
  const running = new Promise((resolve) => { began = resolve; });
  let release;
  const held = new Promise((resolve) => { release = resolve; });
  let ended = false;
  await withServer(async (request, signal) => {
    if (request.input === 'next') return { text: 'the next call', isError: false };
    began(signal);
    await held;
    ended = true;
    return { text: 'ran', isError: false };
  }, async (socket) => {
    const asked = askCall(socket, call(), 10000, 'vault', { acks: true, leave: leaver.signal });
    const signal = await running;
    leaver.abort();
    // Not marked: the session has the call, and audits it.
    assert.deepEqual(await asked, refused(CALL_FAILED.noAnswer));
    assert.deepEqual([ended, signal.aborted], [false, false], 'the call goes on');
    release();
    assert.deepEqual(await askCall(socket, call({ input: 'next' }), 5000, 'vault', { acks: true }), { text: 'the next call', isError: false });
    assert.deepEqual([ended, signal.aborted], [true, false]);
  });
});

test('a caller that has left already sends nothing, and one that got its answer listens to its signal no more', async () => {
  const leaver = new AbortController();
  let ran = 0;
  await withServer(async () => {
    ran += 1;
    return { text: 'ran', isError: false };
  }, async (socket) => {
    const options = { acks: true, leave: leaver.signal };
    assert.deepEqual(await askCall(socket, call(), 5000, 'vault', options), { text: 'ran', isError: false });
    assert.equal(getEventListeners(leaver.signal, 'abort').length, 0);
    leaver.abort();
    assert.deepEqual(await askCall(socket, call(), 5000, 'vault', options), notSent(CALL_FAILED.noAnswer, 'session did not answer'));
  });
  assert.equal(ran, 1);
});

test('a caller that asks for no acknowledgement, an older ksproxy mcp, gets the answer line alone', async () => {
  await withServer(async () => ({ text: 'ran', isError: false }), async (socket) => {
    assert.equal(await raw(socket, `${JSON.stringify(call())}\n`), '{"text":"ran","isError":false}\n');
  });
});

test('a call acknowledged but given no GO is dropped unrun: none, another line, or a long line', async () => {
  let ran = 0;
  await withServer(async () => {
    ran += 1;
    return { text: 'ran', isError: false };
  }, async (socket) => {
    const asking = `${JSON.stringify({ ...call(), ackWaitMs: 10 })}\n`;
    assert.equal(await raw(socket, asking), ACK_LINE);
    assert.equal(await raw(socket, `${asking}{"go":false}\n`), ACK_LINE);
    assert.equal(await raw(socket, `${asking}${'x'.repeat(GO_LINE.length)}`), ACK_LINE);
  }, { goMarginMs: 20 });
  assert.equal(ran, 0);
});

test('a wait that is not a positive number asks for no acknowledgement, and a long one is capped', async () => {
  await withServer(async () => ({ text: 'ran', isError: false }), async (socket) => {
    for (const ackWaitMs of [0, -5, '100', null]) {
      assert.equal(await raw(socket, `${JSON.stringify({ ...call(), ackWaitMs })}\n`), '{"text":"ran","isError":false}\n', String(ackWaitMs));
    }
  });
  await withServer(async () => ({ text: 'ran', isError: false }), async (socket) => {
    const capped = raw(socket, `${JSON.stringify({ ...call(), ackWaitMs: MAX_ACK_WAIT_MS * 10 })}\n`);
    let timer;
    const late = new Promise((resolve) => { timer = setTimeout(() => resolve('still open after 5 s'), 5000); });
    assert.equal(await Promise.race([capped, late]), ACK_LINE);
    clearTimeout(timer);
  }, { goMarginMs: 20 - MAX_ACK_WAIT_MS });
});

test('a line that is not a call is never acknowledged, so it cannot hold a place waiting for GO', async () => {
  await withServer(async () => ({ text: 'ran', isError: false }), async (socket) => {
    // Acknowledged, it would wait for a GO for 700 s: the deadline below decides.
    const answered = raw(socket, '{"ackWaitMs":700000}\n');
    let timer;
    const late = new Promise((resolve) => { timer = setTimeout(() => resolve('still open after 5 s'), 5000); });
    assert.equal(await Promise.race([answered, late]), `${JSON.stringify(plain(CALL_FAILED.badRequest))}\n`);
    clearTimeout(timer);
  });
});

test('with acks, askCall asks for the acknowledgement with its own wait, and the handler never sees ackWaitMs', async () => {
  let line = '';
  await withRawServer((conn) => {
    conn.setEncoding('utf8');
    conn.on('data', (chunk) => {
      line += chunk;
      if (line.endsWith('\n') && !line.includes(GO_LINE)) conn.end(`${ACK_LINE}{"text":"t","isError":false}\n`);
    });
  }, async (socket) => {
    assert.deepEqual(await askCall(socket, call(), 10000, 'vault', { acks: true }), { text: 't', isError: false });
    assert.equal(JSON.parse(line.split('\n')[0]).ackWaitMs, 10000);
  });
  let seen = null;
  await withServer(async (request) => {
    seen = request;
    return { text: 'ran', isError: false };
  }, async (socket) => {
    assert.deepEqual(await askCall(socket, call(), 10000, 'vault', { acks: true }), { text: 'ran', isError: false });
  });
  assert.equal(Object.hasOwn(seen, 'ackWaitMs'), false);
});

test('with acks, an older session that answers without an acknowledgement is read as before', async () => {
  await withRawServer((conn) => conn.end('{"text":"old","isError":false}\n'), async (socket) => {
    assert.deepEqual(await askCall(socket, call(), 2000, 'vault', { acks: true }), { text: 'old', isError: false });
  });
});

test('with acks, an acknowledgement still unread at the time limit gets no GO: the call is marked not sent', async () => {
  let after = '';
  await withRawServer((conn) => {
    conn.setEncoding('utf8');
    conn.once('data', () => {
      conn.on('data', (chunk) => { after += chunk; });
      conn.write(ACK_LINE, () => {
        // Stand-in for a session that was stopped: the caller's time limit passes while the acknowledgement waits unread.
        const until = Date.now() + 300;
        while (Date.now() < until);
      });
    });
  }, async (socket) => {
    assert.deepEqual(await askCall(socket, call(), 100, 'vault', { acks: true }), notSent(CALL_FAILED.timedOut, 'session did not answer'));
  });
  assert.equal(after.includes(GO_LINE), false);
});

test('a GO already waiting when the wait of the session ends is read first, so the call runs', async () => {
  let ran = 0;
  await withServer(async () => {
    ran += 1;
    return { text: 'ran', isError: false };
  }, async (socket) => {
    const got = await new Promise((resolve) => {
      let text = '';
      const conn = net.connect(socket, () => conn.write(`${JSON.stringify({ ...call(), ackWaitMs: 1 })}\n`));
      conn.setEncoding('utf8');
      conn.on('data', (chunk) => {
        text += chunk;
        if (text === ACK_LINE) {
          conn.write(GO_LINE, () => {
            // Stand-in for a session that was stopped: its wait for GO (1 + 100 ms) ends while the GO waits unread.
            const until = Date.now() + 300;
            while (Date.now() < until);
          });
        }
      });
      conn.on('close', () => resolve(text));
    });
    assert.equal(got, `${ACK_LINE}{"text":"ran","isError":false}\n`);
  }, { goMarginMs: 100 });
  assert.equal(ran, 1);
});

test('a stop runs a call whose GO was already sent, with the stopped signal, and drops one that gets none', async () => {
  for (const sendGo of [true, false]) {
    const dir = tmp();
    const socket = path.join(dir, 'call-sock');
    const runs = [];
    const server = await startCallServer({
      socket,
      handle: async (_request, signal) => {
        runs.push(signal.aborted);
        return { text: 'stopped', isError: true };
      },
    });
    let closing;
    await new Promise((resolve) => {
      const conn = net.connect(socket, () => conn.write(`${JSON.stringify({ ...call(), ackWaitMs: 5000 })}\n`));
      conn.setEncoding('utf8');
      conn.on('error', () => {});
      conn.on('data', (chunk) => {
        if (chunk.startsWith(ACK_LINE)) {
          if (sendGo) conn.write(GO_LINE);
          closing = server.close();
        }
      });
      conn.on('close', resolve);
    });
    const started = Date.now();
    await closing;
    assert.ok(Date.now() - started <= STOP_GO_WAIT_MS + 1000);
    assert.deepEqual(runs, sendGo ? [true] : [], String(sendGo));
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('at a stop, a GO that came while the session was busy past STOP_GO_WAIT_MS is read first, so the call runs', async () => {
  const dir = tmp();
  const socket = path.join(dir, 'call-sock');
  const runs = [];
  const server = await startCallServer({
    socket,
    handle: async (_request, signal) => {
      runs.push(signal.aborted);
      return { text: 'stopped', isError: true };
    },
  });
  const conn = net.connect(socket, () => conn.write(`${JSON.stringify({ ...call(), ackWaitMs: 5000 })}\n`));
  conn.on('error', () => {});
  await new Promise((resolve) => { conn.once('data', resolve); });
  const closing = server.close();
  conn.write(GO_LINE, () => {
    // Stand-in for a busy session: the stop wait ends while the GO waits unread.
    const until = Date.now() + STOP_GO_WAIT_MS + 100;
    while (Date.now() < until);
  });
  await closing;
  assert.deepEqual(runs, [true]);
  fs.rmSync(dir, { recursive: true, force: true });
});

test('with acks, the acknowledgement does not count toward the answer limit', async () => {
  const room = MAX_ANSWER_BYTES - Buffer.byteLength(JSON.stringify({ text: '', isError: false })) - 1;
  const answerOf = (length) => `${JSON.stringify({ text: 'a'.repeat(length), isError: false })}\n`;
  assert.equal(Buffer.byteLength(answerOf(room)), MAX_ANSWER_BYTES);
  for (const [length, fits] of [[room, true], [room + 1, false]]) {
    await withRawServer((conn) => conn.end(`${ACK_LINE}${answerOf(length)}`), async (socket) => {
      const reply = await askCall(socket, call(), 10000, 'vault', { acks: true });
      if (fits) assert.equal(reply.text.length, room);
      else assert.deepEqual(reply, refused(CALL_FAILED.replyTooLarge));
    });
  }
});

test('during a stop no call is acknowledged, and no connection is taken', async () => {
  const dir = tmp();
  const socket = path.join(dir, 'call-sock');
  let ran = 0;
  const server = await startCallServer({
    socket,
    handle: async () => {
      ran += 1;
      return { text: 'ran', isError: false };
    },
  });
  const asking = (line) => `${JSON.stringify({ ...call(), ackWaitMs: 5000 })}\n${line}`;
  // One call waits for its GO, so the stop waits STOP_GO_WAIT_MS; a second connection is already open.
  const waiting = net.connect(socket, () => waiting.write(asking('')));
  waiting.on('error', () => {});
  await new Promise((resolve) => { waiting.once('data', resolve); });
  const late = net.connect(socket);
  late.setEncoding('utf8');
  late.on('error', () => {});
  await new Promise((resolve) => { late.once('connect', resolve); });
  const closing = server.close();
  let got = '';
  late.on('data', (chunk) => { got += chunk; });
  const lateClosed = new Promise((resolve) => { late.on('close', resolve); });
  late.write(asking(GO_LINE));
  await lateClosed;
  assert.equal(got, '');
  assert.deepEqual(await askCall(socket, call(), 2000, 'vault', { acks: true }), notSent(CALL_FAILED.noAnswer, 'session did not answer'));
  assert.equal(await callSocketOpen(socket), false);
  await closing;
  assert.equal(ran, 0);
  fs.rmSync(dir, { recursive: true, force: true });
});

test('with acks, a caller that was frozen past its limit reads the acknowledgement late and sends no GO', async () => {
  let after = '';
  await withRawServer((conn) => {
    conn.setEncoding('utf8');
    conn.once('data', () => {
      conn.on('data', (chunk) => { after += chunk; });
      // Stand-in for a frozen ksproxy mcp: inside a timer, the acknowledgement arrives and the process stops past its
      // own limit; afterwards the acknowledgement is read before the caller's own timer runs.
      setTimeout(() => {
        conn.write(ACK_LINE);
        const until = Date.now() + 400;
        while (Date.now() < until);
      }, 0);
    });
  }, async (socket) => {
    assert.deepEqual(await askCall(socket, call(), 200, 'vault', { acks: true }), notSent(CALL_FAILED.timedOut, 'session did not answer'));
  });
  assert.equal(after.includes(GO_LINE), false);
});

// Runs test/fixtures/broker-child.js and gives { code, out } once the child ends BY ITSELF; a child that is still running
// after waitMs is killed and gives code null. The child is also ended when the test ends.
function runChild(t, scenario, waitMs) {
  const script = fileURLToPath(new URL('./fixtures/broker-child.js', import.meta.url));
  return new Promise((resolve) => {
    const child = spawn(process.execPath, [script, path.join(tmp(), 'call-sock'), scenario], { stdio: ['ignore', 'pipe', 'inherit'] });
    t.after(() => child.kill('SIGKILL'));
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

test('after close() and a call that settles later, no timer of the server is left: the process ends by itself', { timeout: 30000 }, async (t) => {
  assert.deepEqual(await runChild(t, 'close', 10000), { code: 0, out: 'done\n' });
});

test('after the client left and a call that settles later, no timer of the server is left: the process ends by itself', { timeout: 30000 }, async (t) => {
  assert.deepEqual(await runChild(t, 'leave', 10000), { code: 0, out: 'done\n' });
});

test('sendAndClose of a connection that is already destroyed writes nothing, starts no timer and listens to nothing', () => {
  const used = [];
  const conn = {
    destroyed: true,
    on: (name) => used.push(`on ${name}`),
    end: () => used.push('end'),
    destroy: () => used.push('destroy'),
  };
  sendAndClose(conn, 'line\n', 60000);
  assert.deepEqual(used, []);
});
