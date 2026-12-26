// Random requests, whole and broken, in pieces, and what the listener of Node answers to the bytes. The date is left
// out; every token in them is made up here.
import net from 'node:net';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import {
  dice, pack, temp, tree,
} from './random.mjs';

const load = (file) => import(pathToFileURL(path.join(tree, 'src', file)));
const { startListener } = await load('server/listen.js');
const { newToken } = await load('server/token.js');
const { below, one, chance } = dice(20260215);
const env = { KSPROXY_STATE_DIR: temp('kw-'), PATH: process.env.PATH };
const token = newToken(env);
const listener = await startListener({
  addresses: [{ host: '127.0.0.1', port: 0, family: 4 }],
  tls: null,
  projects: new Map([[null, env], ['shop', env]]),
  env,
  onEvent: () => {},
  limits: {
    maxConnections: 5000, maxPerAddress: 5000, maxCalls: 5000, wrongMax: 1e9, maxBody: 300,
  },
});
const port = Number(listener.bound[0].split(':')[1]);

const PING = '{"jsonrpc":"2.0","id":1,"method":"ping"}';
const BODIES = [PING, PING, PING, '{"jsonrpc":"2.0","method":"notifications/initialized"}', '{"jsonrpc":"1.0","id":5,"method":"ping"}',
  '{"jsonrpc":"1.0"}', 'no json', '', '\u00ff', `${' '.repeat(300 - PING.length)}${PING}`, `${' '.repeat(301 - PING.length)}${PING}`];
const CHARS = ['\0', '\x01', '\t', '\n', '\r', '\r\n', ' ', '"', '#', ',', '/', ':', ';', '=', '?', '@', '[', '\\', ']', '\x7f', '\x80', '\xa0', '\xff', 'a', '0', 'chunked', 'close'];
const case_ = (text) => (chance(0.15) ? one([text.toLowerCase(), text.toUpperCase()]) : text);
const spaced = (text) => (chance(0.1) ? `${one(['', ' ', '\t', '  '])}${text}${one(['', ' ', '\t ', '\xa0'])}` : text);
const tokens = (words) => Array.from({ length: 1 + below(3) }, () => spaced(one(words))).join(one([',', ', ', ' ', ' , ']));

function url() {
  if (chance(0.8)) return one(['/mcp', '/mcp', '/mcp', '/p/default/mcp', '/p/shop/mcp', '/mcp?x=/nope', '/mcp?']);
  if (chance(0.5)) return one(['/nope', '/p/nope/mcp', '/mcp/', '/mcp#a', '/%6dcp', '*', '//mcp', '/p//mcp']);
  return one(['http', 'x', 'h1', '']) + one([':', '']) + one(['//', '/', '']) + Array.from({ length: below(5) }, () => one(['a', '@', '/', '?', '#', '[', ']', '%', '|', ':', 'mcp', '*'])).join('');
}

function chunks(text) {
  let out = '';
  for (let rest = text; rest !== '';) {
    const size = 1 + below(rest.length);
    const extension = chance(0.15) ? Array.from({ length: 1 + below(5) }, () => one([';', ';a', '=', 'b', '"', '"c d"', '\\', ' ', ';e="\\""'])).join('') : '';
    out += `${case_(size.toString(16))}${extension}\r\n${rest.slice(0, size)}\r\n`;
    rest = rest.slice(size);
  }
  const trailer = chance(0.1) ? one(['X: y\r\n', 'Content-Length: 1\r\n', 'Transfer-Encoding: x\r\n', 'Host: b\r\n', 'X y\r\n', 'Connection: close\r\n']) : '';
  return `${out}${one(['0', '0', '00', '0;a=b'])}\r\n${trailer}\r\n`;
}

function request() {
  const body = one(BODIES);
  const headers = [];
  const add = (likely, name, value) => { if (chance(likely)) headers.push([case_(name), value]); };
  add(0.97, 'Host', chance(0.9) ? `127.0.0.1:${port}` : one([`localhost:${port}`, `LOCALHOST:${port}`, '127.0.0.1', `[::1]:${port}`, 'evil.example', '', `127.0.0.1:0${port}`, `[::1%lo]:${port}`]));
  add(0.03, 'Host', 'evil.example');
  add(0.97, 'Authorization', chance(0.9) ? `${one(['Bearer', 'bearer', 'BEARER'])} ${chance(0.1) ? '  ' : ''}${token}` : one(['Bearer', 'Bearer ksp_wrong', `Basic ${token}`, `Bearer ${token} x`, `Bearer\t${token}`, '', `Bearer ${token}\xa0`]));
  add(0.03, 'Authorization', 'Bearer ksp_other');
  add(0.97, 'Content-Type', chance(0.9) ? 'application/json' : one(['application/json;x', ' Application/JSON\t; a', 'text/plain', '', 'application/json\xa0', 'application/json, a']));
  add(0.03, 'Origin', one(['null', '', 'http://web1.example.com']));
  add(0.12, 'Connection', tokens(['close', 'keep-alive', 'x', 'closed', 'upgrade', 'Close', '']));
  add(0.03, 'Proxy-Connection', tokens(['close', 'keep-alive']));
  add(0.03, 'Upgrade', 'websocket');
  add(0.06, 'Expect', one(['100-continue', '100-Continue', 'x', '', 'a, 100-continue', '100-continued', 'x100-continue', '100-continue;q', '\xe9100-continue']));
  add(0.02, 'Expect', '100-continue');
  const kind = below(20);
  let sent = body;
  if (kind < 12) headers.push([case_('Content-Length'), chance(0.95) ? String(body.length) : one(['+1', '', '1 1', '1,1', '0x1', '99999999999999999999', '18446744073709551615', `00${body.length}`, ` ${body.length}\t`, '301'])]);
  else if (kind < 18) {
    headers.push([case_('Transfer-Encoding'), chance(0.85) ? 'chunked' : tokens(['chunked', 'gzip', 'Chunked', 'x', ''])]);
    sent = chunks(body);
    if (chance(0.05)) headers.push(one([['Content-Length', '1'], ['Transfer-Encoding', 'chunked'], ['Transfer-Encoding', 'gzip'], ['Transfer-Encoding', '']]));
  } else sent = '';
  headers.sort(() => below(3) - 1);
  const method = chance(0.93) ? 'POST' : one(['GET', 'HEAD', 'PUT', 'OPTIONS', 'CONNECT', 'QUERY', 'M-SEARCH', 'PATCH', 'post', 'PO', 'POSTS', 'DESCRIBE', '']);
  const version = chance(0.94) ? 'HTTP/1.1' : one(['HTTP/1.0', 'HTTP/0.9', 'HTTP/2.0', 'HTTP/1.2', 'http/1.1', 'HTTP/1.10', 'HTTP/11', '', 'HTTP/3.0', 'HTTPS/1.1']);
  const lines = headers.map(([name, value]) => `${name}${chance(0.01) ? ' ' : ''}:${chance(0.9) ? ' ' : one(['', '\t', '   '])}${value}${chance(0.05) ? one([' ', '\t']) : ''}\r\n`);
  return `${chance(0.04) ? one(['\r\n', '\n', '\r', '\r\n\r\n', ' ']) : ''}${method} ${chance(0.02) ? ' ' : ''}${url()} ${chance(0.02) ? ' ' : ''}${version}\r\n${lines.join('')}\r\n${sent}`;
}

// The limits of a head, at and just past them: the bytes, the number of headers, the extensions of a chunk.
function long() {
  const own = `Host: 127.0.0.1:${port}\r\nAuthorization: Bearer ${token}\r\nContent-Type: application/json\r\n`;
  const counted = '/mcp'.length + own.replace(/: |\r\n/g, '').length;
  const off = below(7) - 3;
  switch (below(5)) {
    case 0: return `POST /mcp HTTP/1.1\r\n${own}Content-Length: 0\r\nA: ${'x'.repeat(16384 - counted - 'Content-Length0A'.length + off)}\r\n\r\n`;
    case 1: return `GET /${'x'.repeat(16383 + off)} HTTP/1.1\r\n\r\n`;
    case 2: return `POST /mcp HTTP/1.1\r\n${own}Content-Length: 0\r\n${'a:b\r\n'.repeat(996 + off)}\r\n`;
    case 3: return `POST /mcp HTTP/1.1\r\n${own}Transfer-Encoding: chunked\r\n\r\n1;${'a'.repeat(16384 + off)}\r\n1\r\n0\r\n\r\n`;
    default: return `POST /mcp HTTP/1.1\r\n${own}Transfer-Encoding: chunked\r\n\r\n1\r\n1\r\n0\r\nA: ${'x'.repeat(16383 + off)}\r\n\r\n`;
  }
}

function broken(text) {
  const at = below(text.length + 1);
  switch (below(3)) {
    case 0: return text.slice(0, at);
    case 1: return text.slice(0, at) + one(CHARS) + text.slice(at);
    default: return text.slice(0, at) + text.slice(at + 1 + below(3));
  }
}

const cutsOf = (text) => Array.from({ length: chance(0.5) ? 0 : 1 + below(4) }, () => below(text.length)).sort((a, b) => a - b);
const pieces = (text, cuts) => [...cuts, text.length].map((cut, i) => text.slice(i === 0 ? 0 : cuts[i - 1], cut)).filter((piece) => piece !== '');

// All that comes back. The client ends its side once nothing came for a while, so that a cut request ends too.
function ask(parts) {
  return new Promise((resolve) => {
    const socket = net.connect({ port, host: '127.0.0.1', allowHalfOpen: true, noDelay: true });
    let got = '';
    const quiet = setTimeout(() => socket.end(), 150);
    socket.on('data', (piece) => { got += piece.toString('latin1'); quiet.refresh(); });
    socket.on('error', () => { got = null; });
    socket.on('close', () => { clearTimeout(quiet); resolve(got); });
    socket.on('end', () => socket.end());
    const write = (i) => {
      if (i === parts.length || socket.destroyed) return;
      socket.write(Buffer.from(parts[i], 'latin1'));
      quiet.refresh();
      setTimeout(write, 4, i + 1);
    };
    socket.on('connect', () => write(0));
  });
}

// Signs of the same length, so that the cuts and the limits stay.
const plain = (text) => text.replaceAll(token, 'T'.repeat(token.length)).replaceAll(String(port), 'P'.repeat(5));
const lines = [];
async function worker(count) {
  for (let n = 0; n < count; n += 1) {
    const alone = chance(0.02);
    let text = alone ? long() : request();
    if (chance(0.15)) text = broken(text);
    // Two requests come in one piece: with more, it is chance how much of the second one is there when the first one ends.
    const two = !alone && chance(0.1);
    if (two) text += request().replace('CONNECT', 'POST');
    const cuts = two ? [] : cutsOf(text);
    const got = await ask(pieces(text, cuts));
    // A connection that was reset may have lost its answer: it says nothing.
    if (got === null) continue;
    lines.push({ text: plain(text), cuts, got: plain(got.replace(/Date: [^\r]*\r\n/g, '')) });
  }
}

// Every short text of these words, as the extension of a chunk and as a Transfer-Encoding: whether Node takes the whole
// request, and for the second one whether it takes at least the head.
function words(abc, most) {
  const all = [''];
  for (let from = 0, n = 0; n < most; n += 1) {
    const to = all.length;
    for (; from < to; from += 1) all.push(...abc.map((word) => all[from] + word));
  }
  return all;
}
const taken = [];
async function short(texts, request_, note) {
  let next = 0;
  await Promise.all(Array.from({ length: 40 }, async () => {
    while (next < texts.length) {
      const text = texts[next];
      next += 1;
      const got = await new Promise((resolve) => {
        const socket = net.connect({ port, host: '127.0.0.1', allowHalfOpen: true });
        let answer = '';
        socket.on('data', (piece) => { answer += piece; });
        socket.on('error', () => {});
        socket.on('close', () => resolve(answer));
        socket.on('end', () => socket.destroy());
        socket.end(request_(text), 'latin1');
      });
      note(text, got);
    }
  }));
}
const own = `Host: 127.0.0.1:${port}\r\nAuthorization: Bearer ${token}\r\nContent-Type: application/json\r\n`;
await short(words([';', 'a', '=', '"', '\\', ' '], 5), (text) => `POST /mcp HTTP/1.1\r\n${own}Transfer-Encoding: chunked\r\n\r\n1${text}\r\nx\r\n0\r\n\r\n`,
  (text, got) => taken.push({ extension: text, whole: got.includes('Parse error') }));
await short(words(['chunked', 'gzip', ',', ' '], 5), (text) => `POST /mcp HTTP/1.1\r\n${own}Expect: 100-continue\r\nTransfer-Encoding: ${text}\r\n\r\n0\r\n\r\n`,
  (text, got) => taken.push({ coding: text, head: got.includes('100 Continue'), whole: got.includes('Parse error') }));
pack('listen-words', taken);
await Promise.all(Array.from({ length: 40 }, () => worker(300)));
await listener.close();
pack('listen', lines);
