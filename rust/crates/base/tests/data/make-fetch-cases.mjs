// Writes random requests with what `fetch` of Node puts on the wire for them, or null where it refuses to send:
// [method, path, headers, body or null, the request as one text of bytes with PORT for the port]. The server is one of
// this script on 127.0.0.1. Recorded with Node 22 (undici 6); Node 24 and 26 were not tried.
//
//   node rust/crates/base/tests/data/make-fetch-cases.mjs [count] [seed] [file]
//
// Without arguments it writes the 1,500 cases of fetch-cases.json.gz. KSP_FETCH_CASES names another file for the test.
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import zlib from 'node:zlib';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const count = Number(process.argv[2] ?? 1500);
let seed = Number(process.argv[3] ?? 1);
const out = process.argv[4] ?? path.join(here, 'fetch-cases.json.gz');
const random = () => {
  seed = (seed * 48271) % 2147483647;
  return seed / 2147483647;
};
const pick = (list) => list[Math.floor(random() * list.length)];

const METHODS = ['GET', 'HEAD', 'POST', 'PUT', 'DELETE', 'PATCH', 'OPTIONS', 'PROPFIND', 'PROPPATCH', 'QUERY', 'MKCOL',
  'PURGE', 'get', 'post', 'Put', 'patch', 'delete', 'TRACE', 'CONNECT', 'TRACK', 'b d', ''];
const NAMES = ['accept', 'accept-encoding', 'accept-language', 'authorization', 'content-type', 'content-length', 'host',
  'connection', 'keep-alive', 'transfer-encoding', 'upgrade', 'expect', 'te', 'trailer', 'cookie', 'origin', 'referer',
  'user-agent', 'sec-fetch-mode', 'sec-fetch-site', 'proxy-authorization', 'x-api-key', 'mcp-session-id', 'last-event-id',
  'x-a', 'a b', 'x:y', ''];
const VALUES = ['v', '', ' v ', '\tv\t', 'a, b', 'é', 'Ā', 'a\u0001b', 'a\u007fb', 'a\nb', 'v\r\n', 'a  b', 'close',
  'keep-alive', '5', 'text/event-stream', 'Bearer t'];

let seen = '';
const server = net.createServer((socket) => {
  socket.on('error', () => {});
  socket.on('data', (data) => {
    seen += data.toString('latin1');
    setImmediate(() => socket.end('HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n'));
  });
});
await new Promise((resolve) => { server.listen(0, '127.0.0.1', resolve); });
const { port } = server.address();

const cases = [];
while (cases.length < count) {
  const method = random() < 0.7 ? pick(METHODS.slice(0, 8)) : pick(METHODS);
  const target = pick(['/', '/p/q', '/p?a=1&b=%20', '/a%2Fb', '/?', '/x y']);
  const headers = [];
  const names = new Set();
  for (let i = Math.floor(random() * 4); i > 0; i -= 1) {
    const name = random() < 0.6 ? pick(['accept', 'authorization', 'content-type', 'x-api-key', 'user-agent', 'x-a']) : pick(NAMES);
    if (names.has(name)) continue;
    names.add(name);
    headers.push([name, random() < 0.7 ? pick(['v', 'text/event-stream', 'Bearer t', 'close', 'keep-alive']) : pick(VALUES)]);
  }
  const body = random() < 0.3 ? pick(['', '{}', 'a=1']) : null;
  seen = '';
  let wire = null;
  try {
    const reply = await fetch(`http://127.0.0.1:${port}${target}`, {
      method, headers, redirect: 'manual', ...(body === null ? {} : { body: Buffer.from(body) }),
    });
    await reply.arrayBuffer();
    wire = seen.replaceAll(String(port), 'PORT');
  } catch {
    wire = null;
  }
  // A request that Node gave up halfway can reach the server late, before the next one: such a case is left out.
  if (wire !== null && !wire.toUpperCase().startsWith(`${method.toUpperCase()} `)) continue;
  cases.push([method, target, headers, body, wire]);
}
server.close();
fs.writeFileSync(out, zlib.gzipSync(JSON.stringify(cases), { level: 9 }));
console.log(`${cases.length} cases, ${cases.filter((c) => c[4] === null).length} refused`);
process.exit();
