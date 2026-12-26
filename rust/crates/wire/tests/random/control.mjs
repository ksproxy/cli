// Random requests to the control server as raw bytes in pieces, and random answers of a server to askControl, with what
// src/control.js makes of them.
import net from 'node:net';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import {
  dice, pack, temp, tree,
} from './random.mjs';

const { askControl, startControlServer } = await import(pathToFileURL(path.join(tree, 'src/server/control.js')));
const { below, one, chance } = dice(20260107);
const lines = [];
const dir = temp('kw-');
const pause = (ms) => new Promise((resolve) => { setTimeout(resolve, ms); });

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

const socket = path.join(dir, 'ctl');
const server = await startControlServer({
  socket,
  handle: async (name, send) => {
    send({ line: `for ${name} é\u001b` });
    if (name.startsWith('b')) throw new Error('boom');
    send({ error: 'x'.repeat(name.length * 1100) });
    if (!name.startsWith('q')) send({ end: name.length % 2 });
  },
});
function send(pieces, end) {
  return new Promise((resolve) => {
    let got = '';
    let broken = false;
    const conn = net.connect({ path: socket, allowHalfOpen: true }, async () => {
      for (const piece of pieces) {
        if (!conn.destroyed) conn.write(Buffer.from(piece, 'base64'));
        await pause(3);
      }
      if (end) conn.end();
    });
    conn.setEncoding('utf8');
    conn.on('data', (text) => { got += text; });
    conn.on('error', () => { broken = true; });
    conn.on('end', () => conn.end());
    conn.on('close', () => resolve(broken ? null : got));
  });
}
const ANY = () => one([null, true, 0, 1, '', 'x', [], ['web1'], {}, { a: 1 }]);
const NAMES = ['web1', 'b1', 'q2', 'a', '0', 'a-', 'x'.repeat(31), 'x'.repeat(32), '-a', 'Web1', 'a b', 'a_b', '', 'é', 'web1\n', 'constructor', '__proto__'];
const sends = Array.from({ length: 2500 }, () => {
  let text = `{"reconnect":${JSON.stringify(chance(0.9) ? one(NAMES) : ANY())}}`;
  if (chance(0.1)) text = JSON.stringify(ANY());
  if (chance(0.08)) text = text.replace('}', one([',"x":1}', ',"reconnect":"a"}', ', }', ' }']));
  if (chance(0.05)) text = text.replace('reconnect', one(['Reconnect', 'reconnec', '__proto__', '0']));
  if (chance(0.15)) text = text.padEnd(one([1022, 1023, 1024, 1025, 3000]));
  if (chance(0.05)) text = one(['', 'nope', ' ', '\u00a0{}', text.slice(1), ` ${text}\r`]);
  let end = false;
  if (chance(0.95)) text += `\n${one(['', '', 'more', '{"reconnect":"a"}\n'])}`;
  else end = true;
  let bytes = Buffer.from(text);
  if (chance(0.04) && bytes.length > 0) bytes[below(bytes.length)] = one([0xff, 0xc3, 0x00, 0x22]);
  if (!bytes.includes(10)) end = true;
  return { pieces: cut(bytes), end };
});
for (let i = 0; i < sends.length; i += 6) {
  const some = sends.slice(i, i + 6);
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

let script = [];
const fake = net.createServer({ allowHalfOpen: true }, (conn) => {
  conn.on('error', () => {});
  conn.on('end', () => conn.end());
  conn.once('data', async () => {
    for (const piece of script) {
      if (!conn.destroyed) conn.write(Buffer.from(piece, 'base64'));
      await pause(1);
    }
    conn.end();
  });
});
const at = path.join(dir, 'answers');
await new Promise((resolve) => { fake.listen(at, resolve); });
const message = () => one([
  () => ({ line: one(['live web1 UP', '', 'é中\u{1F600}', 'a\nb', 'x'.repeat(one([5000, 16372, 16373, 16374]))]) }), () => ({ line: 'fine' }), () => ({ wait: 'passphrase' }),
  () => ({ login: 'http://127.0.0.1:1/x' }), () => ({ error: 'a reason' }),
])();
for (let c = 0; c < 2500; c += 1) {
  const all = Array.from({ length: below(5) }, message);
  if (chance(0.8)) all.push({ end: one([0, 1]) });
  if (chance(0.2)) all.splice(below(all.length + 1), 0, one([{ end: ANY() }, { line: ANY() }, { wait: ANY() }, { login: ANY() }, { other: 1 }, {}, ANY(), { line: 'a', end: 0 }, { line: 'late' }, { end: 2 }, { end: -0.5 }]));
  let text = all.map((m) => `${JSON.stringify(m)}\n`).join('');
  if (chance(0.05)) text = text.replace('"end":0', one(['"end":0.0', '"end":-0', '"end":0e5', '"end":"0"']));
  if (chance(0.05)) text = text.replace('\n', one(['\r\n', '\n\n', ' \n', '']));
  let bytes = Buffer.from(text);
  if (chance(0.05) && bytes.length > 0) bytes[below(bytes.length)] = one([0xff, 0xc3, 0x00]);
  if (chance(0.05)) bytes = bytes.subarray(0, below(bytes.length + 1));
  script = cut(bytes);
  const stopAt = chance(0.1) ? 'login' : null;
  const seen = [];
  const result = await askControl(at, 'web1', (m) => { seen.push(m); return stopAt === null || !Object.hasOwn(m, stopAt); });
  lines.push({
    answer: script, stopAt, seen, result,
  });
}
fake.close();
pack('control', lines);
