// Writes random bases, path segments and queries with what buildUrl and urlAddress of src/kinds/engines/http.js give:
// [base, segments, query, URL or null where it is refused, address]. They are two functions of `new URL` alone, taken
// from the text of http.js, so that any Node from 22 on runs this.
//
//   node rust/crates/base/tests/data/make-http-url-cases.mjs [count] [seed] [file]
//
// Without arguments it writes the 4,000 cases of http-url-cases.json.gz. KSP_HTTP_URL_CASES names another file for the
// test.
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const count = Number(process.argv[2] ?? 4000);
let seed = Number(process.argv[3] ?? 1);
const out = process.argv[4] ?? path.join(here, 'http-url-cases.json.gz');

const source = fs.readFileSync(path.join(here, '../../../../../src/kinds/engines/http.js'), 'utf8');
const piece = (start) => {
  const from = source.indexOf(start);
  return source.slice(from, source.indexOf('\n}\n', from) + 3).replace('export ', '');
};
const { buildUrl, urlAddress } = new Function('refuse', `${piece('export function buildUrl(')}
${piece('export function urlAddress(')}
return { buildUrl, urlAddress };`)(() => { throw new Error('refused'); });

const random = () => {
  seed = (seed * 48271) % 2147483647;
  return seed / 2147483647;
};
const pick = (list) => list[Math.floor(random() * list.length)];
const some = (least, most, make) => Array.from({ length: least + Math.floor(random() * (most - least + 1)) }, make);

const HOSTS = ['web1', 'web1.example.com', 'WEB1.Example.Com', 'web1.example.com.', '192.0.2.7', '0x7f.1', '[2001:db8::1]',
  '[::ffff:192.0.2.7]', 'xn--a', 'XN--zz-.example.com', 'bücher.example.com', 'a_b', '%41.example.com'];
const PORTS = ['', '', ':80', ':443', ':8080', ':0', ':65535', ':00080'];
// No "^": a newer Node writes it as %5E in a path (as the package url does), and Node 22 leaves it. No "x0--",
// which js::url does not read over.
const PIECES = ['a', 'b', '.', '..', '%2e', '%2E%2e', '%2F', '%2f', 'a:', 'c|', 'a%20b', "x'y", '*', '~', '(1)', '!$&', '=,', '+',
  '', ' ', '"', '<', '>', '`', '{', '}', '|', '\\', '?', '#', '?q=1', '#f', 'é', '%', '%zz', 'xn--', '@', ';', ':'];
const word = () => some(0, 3, () => pick(PIECES)).join('');

const cases = [];
while (cases.length < count) {
  const prefix = some(0, 3, word).map((one) => `${one}/`).join('');
  const base = `${pick(['http', 'https', 'HTTP'])}://${pick(HOSTS)}${pick(PORTS)}/${prefix}`;
  let href;
  try {
    // The base of a target is what validateBaseUrl gave.
    href = new URL(base).href;
  } catch {
    continue;
  }
  if (!href.endsWith('/')) continue;
  // Node 22 can leave a "." or ".." segment in an address: such a base says nothing of the URL standard.
  if (/\/(\.|%2e){1,2}\//i.test(new URL(href).pathname)) continue;
  // The reader of a request refuses a segment of dots, and Node 22 leaves some of them in a path where a later Node
  // and the package url resolve them.
  const segments = some(0, 3, word).filter((one) => !/^(\.|%2e){1,2}($|[ ?#])/i.test(one));
  const query = random() < 0.3 ? some(1, 2, () => [word(), word()]) : [];
  let url = null;
  try {
    url = buildUrl(href, segments, query);
  } catch {
    url = null;
  }
  cases.push([href, segments, query, url, urlAddress(href)]);
}
fs.writeFileSync(out, zlib.gzipSync(JSON.stringify(cases), { level: 9 }));
console.log(`${cases.length} cases, ${cases.filter((c) => c[3] === null).length} refused`);
