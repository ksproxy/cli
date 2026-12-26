// Random requests to the call server as raw bytes in pieces, and random answers of a session to askCall, with what
// src/broker.js makes of them. A client that sends no GO ends its side, so that nothing depends on a time limit.
import net from 'node:net';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import {
  dice, pack, temp, tree,
} from './random.mjs';

const { ACK_LINE, GO_LINE, askCall, startCallServer } = await import(pathToFileURL(path.join(tree, 'src/server/broker.js')));
const { below, one, chance } = dice(20260106);
const lines = [];
const dir = temp('kw-');
const pause = (ms) => new Promise((resolve) => { setTimeout(resolve, ms); });

const ANY = () => one([null, true, false, 0, 1, -1, 5, 1.5, 600, 601, 1e300, '', 'x', '5', [], [5], {}, { a: 1 }, 'é中\u{1F600}']);
function request() {
  const r = {
    kind: one(['ssh', 'postgres', 'x']), name: one(['db1', 'web1', '']), input: one(['uptime', ['a', 'b'], { sql: 'select 1' }, null, 7, 'é\u{1F600}']), timeoutSeconds: one([1, 5, 600, 60]),
  };
  if (chance(0.3)) r.origin = ANY();
  if (chance(0.6)) r.ackWaitMs = one([60000, 60000, 60000, 0.5e5, 1e9, 1e300]);
  else if (chance(0.3)) r.ackWaitMs = one([0, -1, '60000', null, true, [1], {}]);
  if (chance(0.2)) r[one(['kind', 'name', 'input', 'timeoutSeconds'])] = ANY();
  if (chance(0.08)) delete r[one(['kind', 'name', 'input', 'timeoutSeconds'])];
  if (chance(0.1)) r[one(['extra', '7', '__proto__', 'constructor'])] = ANY();
  if (chance(0.1)) return Object.fromEntries(Object.entries(r).reverse());
  return r;
}
function cut(bytes) {
  const pieces = [];
  let rest = bytes;
  while (rest.length > 0) {
    const take = chance(0.5) ? rest.length : 1 + below(rest.length);
    pieces.push(rest.subarray(0, take).toString('base64'));
    rest = rest.subarray(take);
  }
  return pieces;
}

const socket = path.join(dir, 'calls');
const server = await startCallServer({
  socket,
  handle: async (call, signal) => {
    if (call.name === 'web1' && call.kind === 'x') throw new Error('boom');
    return { text: `${JSON.stringify(call)} ${signal.aborted}`, isError: call.input === null };
  },
});
function send(pieces, end) {
  return new Promise((resolve) => {
    let got = '';
    const conn = net.connect({ path: socket, allowHalfOpen: true }, async () => {
      for (const piece of pieces) {
        if (!conn.destroyed) conn.write(Buffer.from(piece, 'base64'));
        await pause(3);
      }
      if (end) conn.end();
    });
    conn.setEncoding('utf8');
    conn.on('data', (text) => { got += text; });
    let broken = false;
    conn.on('error', () => { broken = true; });
    conn.on('end', () => conn.end());
    conn.on('close', () => resolve(broken ? null : got));
  });
}
const sends = Array.from({ length: 3000 }, () => {
  let text = chance(0.05) ? one(['', ' ', 'nope', '[]', '"x"', '7', 'null', '\u00a0{}', '{"a":1']) : JSON.stringify(request());
  if (chance(0.05)) text = text.replace(/"timeoutSeconds":(\d+)/, one(['"timeoutSeconds":$1.0', '"timeoutSeconds":$1e0', '"timeoutSeconds":0$1', '"timeoutSeconds":9,"timeoutSeconds":$1']));
  text += '\n';
  // What answers the acknowledgement; most of the wrong ones are close to GO.
  const kind = below(10);
  let end = false;
  if (kind < 6) text += GO_LINE + one(['', '', 'more', GO_LINE]);
  else if (kind < 8) text += one(['{"go":false}\n', '\n', '{"go": true}\n', ' {"go":true}\n', '{"go":true}\r\n', '{"go":true} ', 'xxxxxxxxxxxx', '{"GO":true}\n', '{"go":true}}\n', 'éééééééééééé', '{"go":1}\n']);
  else end = true;
  let bytes = Buffer.from(text);
  if (chance(0.04)) bytes[below(bytes.length)] = one([0xff, 0xc3, 0x00, 0x22]);
  // Without a whole line and an end, the client would wait for the limit.
  if (!bytes.includes(10) || bytes.subarray(bytes.indexOf(10)).length < 2) end = true;
  return { pieces: cut(bytes), end: end || (kind >= 8) };
});
for (let i = 0; i < sends.length; i += 40) {
  const some = sends.slice(i, i + 40);
  const got = await Promise.all(some.map(async (s) => {
    const first = await send(s.pieces, s.end);
    if (first !== null) return first;
    // The server had answered while a piece was still to come, and this client lost the answer: all at once then.
    s.pieces = [Buffer.concat(s.pieces.map((piece) => Buffer.from(piece, 'base64'))).toString('base64')];
    return send(s.pieces, s.end);
  }));
  if (got.includes(null)) throw new Error('an answer was lost');
  some.forEach((s, k) => lines.push({ send: s.pieces, end: s.end, got: got[k] }));
}
await server.close();

// The caller: a session that answers with these pieces after the request line, then ends its side and reads on.
let script = [];
let after = '';
let done = null;
const fake = net.createServer({ allowHalfOpen: true }, (conn) => {
  let got = '';
  let started = false;
  conn.setEncoding('utf8');
  conn.on('error', () => {});
  conn.on('data', async (text) => {
    got += text;
    if (started || !got.includes('\n')) return;
    started = true;
    for (const piece of script) {
      conn.write(Buffer.from(piece, 'base64'));
      await pause(1);
    }
    conn.end();
  });
  conn.on('close', () => { after = got.slice(got.indexOf('\n') + 1); done(); });
});
const at = path.join(dir, 'session');
await new Promise((resolve) => { fake.listen(at, resolve); });
for (let n = 0; n < 2500; n += 1) {
  const answer = { text: one(['ran', '', 'é中\u{1F600}', 'a\nb']), isError: one([true, false]) };
  if (chance(0.15)) answer[one(['text', 'isError', 'more'])] = ANY();
  if (chance(0.05)) delete answer[one(['text', 'isError'])];
  let text = `${chance(0.7) ? ACK_LINE : ''}${JSON.stringify(answer)}${chance(0.9) ? '\n' : ''}`;
  if (chance(0.15)) text = one(['', ACK_LINE, ACK_LINE.slice(0, 1 + below(ACK_LINE.length - 1)), `${ACK_LINE}${text}`, ` ${text}`, text.slice(1), '{"received":false}\n', '{"received": true}\n', 'null\n', '[]', `${text}${ACK_LINE}`]);
  let bytes = Buffer.from(text);
  if (chance(0.05) && bytes.length > 0) bytes[below(bytes.length)] = one([0xff, 0xc3, 0x00]);
  if (chance(0.03)) bytes = bytes.subarray(0, below(bytes.length + 1));
  script = cut(bytes);
  const closed = new Promise((resolve) => { done = resolve; });
  const acks = chance(0.75);
  const word = chance(0.8) ? 'pg' : undefined;
  const got = await askCall(at, { kind: 'postgres', name: 'db1', input: 'x', timeoutSeconds: 5 }, 60000, word, { acks });
  await closed;
  lines.push({
    answer: script, acks, word: word ?? null, got, after,
  });
}
fake.close();
pack('broker', lines);
