// Random texts for the pure functions of src/kinds/mcp/oauth-http.js, with the answers of the Node version.
//
//   node oauth.mjs OUT.jsonl.gz SEED COUNT
//
// Each line is [function, arguments, answer].
import fs from 'node:fs';
import zlib from 'node:zlib';
import { holdsHidden, loginUrlProblem, parseChallenge, plainLoginHosts, resourceOf } from '../../../../../src/kinds/mcp/oauth-http.js';

const [out, seedText = 'seed', countText = '5000'] = process.argv.slice(2);
let state = [...seedText].reduce((h, c) => Math.imul(h ^ c.charCodeAt(0), 16777619) >>> 0, 2166136261);
const random = () => {
  state = (state + 0x6d2b79f5) >>> 0;
  let t = state;
  t = Math.imul(t ^ (t >>> 15), t | 1);
  t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};
const chance = (p) => random() < p;
const pick = (list) => list[Math.floor(random() * list.length)];
const many = (max, list) => Array.from({ length: Math.floor(random() * (max + 1)) }, () => pick(list)).join('');

const HEADER = ['Bearer', 'bearer', 'Basic', 'error', 'scope', 'resource_metadata', 'Error', 'a', 'realm', '=', '=', '="', '"', '\\', ',', ',', ' ', ' ', '\t', '\n', ' ', 'x/y==', '==', 'é', '😀', ':', ';', '@', "'", '*', 'insufficient_scope', 'https://a.example/x'];
const URLS = ['xn--', 'xn--', 'xn--nxasmq6b', 'xn--a', '%58n--', '.xn--', '%20%20', '%09', '%23', '%5C', 'https://', 'http://', 'HTTP://', 'ftp://', '//', 'user@', 'u:p@', '@', 'auth.example.com', 'AUTH.Example.COM', 'localhost', '127.0.0.1', '[::1]', '0x7f.1', '%41', '%2e', '%zz', '%C3%A9', '%C3', 'ß', ':443', ':0443', ':80', ':', '/', '/', '?', '#', '&', '=', '+', '..', '.', ' ', '\\', 'token', 'to', 'sec', 'a b', '%20', 'x'];
const address = () => (chance(0.85) ? pick(['https://', 'http://', 'HTTPS://', 'http:', '']) : '') + many(7, URLS);
const HIDDEN = ['to', 'sec', 'SEC', 'token', 'ex', 'au', '443', '0443', '80', 'a b', 'x', '41', '%41', 'A', 'é', '.com', 'h.e', '/t', '=x', 'a&b', ':4', '?', 'user', 'localhost', 'auth.example.com', 'long-secret-value', '::1', '[::1]', '127.0.0.1'];

const lines = [];
for (let i = 0; i < Number(countText); i += 1) {
  const roll = random();
  let name;
  let args;
  let fn;
  if (roll < 0.4) {
    [name, args, fn] = ['parseChallenge', [(chance(0.6) ? 'Bearer ' : '') + many(14, HEADER)], parseChallenge];
  } else if (roll < 0.75) {
    [name, args, fn] = ['holdsHidden', [address(), Array.from({ length: 1 + Math.floor(random() * 2) }, () => pick(HIDDEN))], holdsHidden];
  } else if (roll < 0.87) {
    [name, args, fn] = ['loginUrlProblem', [address()], loginUrlProblem];
  } else if (roll < 0.95) {
    [name, args, fn] = ['plainLoginHosts', [[address(), address()]], plainLoginHosts];
  } else {
    let url = address();
    while (!URL.canParse(url)) url = address();
    [name, args, fn] = ['resourceOf', [url], resourceOf];
  }
  // Node 24 and Node 26, which the program files ship with, read some broken `xn--` labels differently (0x7f and the
  // like); js::url takes them as Node 26 does, so such hosts are left out.
  if (/(xn|%58n)--0x7f/i.test(JSON.stringify(args))) continue;
  lines.push(JSON.stringify([name, args, fn(...args)]));
}
fs.writeFileSync(out, zlib.gzipSync(`${lines.join('\n')}\n`, { level: 9 }));
