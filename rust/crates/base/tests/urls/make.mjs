// Makes addresses at random and writes what `new URL` of Node makes of each, for tests/url_random.rs.
//   node make.mjs OUT.jsonl.gz SEED COUNT
// Run it with the Node version that the answers were recorded with.
import fs from 'node:fs';
import { gzipSync } from 'node:zlib';
import {
  addressFindings, addressHidden, checkServiceUrl, plainHttpWarnings, queryValues, shownAddress,
} from '../../../../../src/checks.js';

const [out, seed, count] = process.argv.slice(2);
let state = [...seed].reduce((n, c) => Math.imul(n ^ c.charCodeAt(0), 0x01000193), 0x811c9dc5) >>> 0;
const next = () => {
  state = (state + 0x6d2b79f5) >>> 0;
  let n = Math.imul(state ^ (state >>> 15), state | 1);
  n ^= n + Math.imul(n ^ (n >>> 7), n | 61);
  return (n ^ (n >>> 14)) >>> 0;
};
const below = (n) => next() % n;
const one = (list) => list[below(list.length)];
const many = (list, most) => Array.from({ length: below(most + 1) }, () => one(list)).join('');

const SCHEMES = ['http', 'https', 'HTTP', 'hTtPs', 'ftp', 'file', 'file', 'File', 'ws', 'wss', 'postgres', 'postgresql', 'mysql', 'redis', 'rediss', 'mongodb', 'mongodb+srv', 'amqp', 'amqps', 'git', 'a', 'a.b-c+d', 'data', 'mailto', 'javascript', 'blob', '', '1http', 'ht tp', 'htt\tp'];
const SEPARATORS = ['://', '://', '://', '://', ':', ':/', ':///', ':\\\\', ':\\/', '//', '', ':////'];
const USERS = ['', '', '', '', 'u@', 'u:p@', '@', ':@', 'u:@', ':p@', '%40@', 'a@b@', 'u:p:q@', 'ü:é@', 'u s:p w@', '[u]@', 'u%zz@', "'\"<>@"];
const HOSTS = ['web1', 'db1.example.com', 'EXAMPLE.com', 'localhost', '192.0.2.1', '127.1', '0x7f.1', '0300.0.2.1', '4294967295', '4294967296', '999.1.1.1', '1.2.3.4.5', '1.2.3.08', '0x.0x.0', 'a.1', '1.a', '1.', '09', '[::1]', '[::]', '[::ffff:192.0.2.1]', '[2001:db8::1]', '[1:2:3:4:5:6:7:8]', '[1:0:0:0:0:0:0:8]', '[fe80::1%25eth0]', '[1::2::3]', '[::1', '::1', '[v1.a]', '[::1.2.3.4]', '[0:0::0:1]', 'ex%41mple.com', '%77eb1', 'münchen.de', 'ＥＸＡＭＰＬＥ.com', 'xn--ls8h', 'xn--mnchen-3ya.de', 'xn--a', 'xn--', 'xn--zz-', 'a..b', 'a.b.', '.a', '-a.com', 'a-.com', 'ab--c.de', 'a_b.com', 'a*b', '%2e', '.', '..', '', 'faß.de', 'ς.gr', 'a\u00adb', 'a\u200db', 'a\u200cb', '☕.ws', '💩.la', 'العربية.example', 'a.א1', '1א', 'a b', '<', '^', '|', '%', '%zz', 'h%00', 'h%2Fx', 'h%3Ax', 'h%40x', 'a。b．c｡d', 'Ⅻ.com', 'ⓦⓔⓑ', '¹.²', 'ǅ', 'İ.com', 'K.com', '\u0300a', 'a'.repeat(70), `${'a.'.repeat(130)}com`];
const PORTS = ['', '', '', '', ':', ':80', ':443', ':21', ':0', ':8080', ':65535', ':65536', ':99999999999', ':abc', ':0080', ':00', ':-1', ':+1', ':8 0', ':80a', ': 80'];
const PATHS = ['/hooks/ghp_MARKERMARKER1234/v1', '/a%2Fb0123456789012345678901', '/a:/../b', '/C|/..', '/x:/%2e%2e/y', '////../a', '//./b', '///..//c', '/..//d', '\\a:\\..', '/ab:/..', '', '/', '/a/b', '/a/', '/..', '/a/../b', '/./x', '/%2e%2E/a', '/a/.%2e', '\\a\\..', '/a b', '/é中', '/|^`{}"<>', "/'()*+,;=:@[]", '/%zz%', '/%41', 'C:/x', '/C|/x', '//x//y', '///', 'a', '.', '..', '/\u{1f600}', '/~!$&'];
const QUERIES = ['?api_key=abcdefgh&x=abcdefghij0123456789', '?token=%E2%9C%93+abcd+%E0%A4%A&&n', '?k=a+b+c+d+e&password=%41%zz', '', '', '', '?', '?q=1&r=é', '??', "? '\"<>#`", '?a=%zz', '?|^{}\\', '?key=abc+def'];
const FRAGMENTS = ['', '', '', '#', '#frag', '##', '# "<>`{}|^\\é'];
const BITS = ['\t', '\n', '\r', ' ', '\u0000', '\u0001', '\u001f', '\u007f', '\u0085', '\u00a0', '\u2028', '\ufeff', '%', '[', ']', '@', ':', '/', '\\', '?', '#', '.', '=', '&', '-', '_', '~', '!', '$', "'", '(', ')', '*', '+', ',', ';', 'é', '中', '😀', '｡', '。', '^', '|', '`', '{', '}', '"', '<', '>', '0', '1', 'x', 'X', 'a', 'Z', '%2e', '%41', '\ufffd', '\u0378', '\ufdd0'];

function address() {
  let text;
  if (below(20) === 0) {
    text = many(BITS, 24);
  } else {
    let host = one(HOSTS);
    if (below(8) === 0) host += one(['.', '.com', '']) + one(HOSTS);
    if (below(12) === 0) host = `[${many(['0', '1', 'f', 'ffff', ':', '::', '.', '192.0.2.1', '12345', 'g', '%'], 10)}]`;
    if (below(12) === 0) host = many(['0', '1', '2', '7', '8', '9', '255', '256', '0x', '.', 'a', 'f'], 9);
    // Every sign of ASCII as an escape, in a host with and without a label "xn--".
    if (below(6) === 0) {
      host = one(['xn--a', 'xn--a.example', 'xn--nxasmq6b.example', 'xn--nxasmq6b.example.', 'web1.example.com', 'ex%41mple.com']);
      for (let n = 1 + below(2); n > 0; n -= 1) {
        const at = one([0, host.length, below(host.length + 1)]);
        host = `${host.slice(0, at)}%${below(128).toString(16).padStart(2, '0')}${host.slice(at)}`;
      }
    }
    text = one(SCHEMES.slice(0, below(3) === 0 ? SCHEMES.length : 4)) + one(SEPARATORS.slice(0, below(3) === 0 ? SEPARATORS.length : 4))
      + one(USERS) + host + one(PORTS) + one(PATHS) + one(QUERIES) + one(FRAGMENTS);
  }
  for (let n = below(5) === 0 ? 1 + below(3) : 0; n > 0; n -= 1) {
    const at = below(text.length + 1);
    text = text.slice(0, at) + one(BITS) + text.slice(at + below(2));
  }
  // The marks of js::url spelled by the address itself, with escapes and wide letters, in any part, beside paths that
  // are rewritten.
  if (below(10) === 0) {
    const sign = (c) => one([c, c, `%${c.charCodeAt(0).toString(16)}`, String.fromCharCode(c.charCodeAt(0) + 0xfee0), c.toUpperCase()]);
    const mark = () => [...`x0--${one(['l', 'e', 'c', 'b', ''])}`].map(sign).join('');
    const host = () => one([`${mark()}.example.com`, `xn--a.${mark()}`, `${mark()}1`, `${mark()}.xn--nxasmq6b`, 'web1', 'xn--a']);
    text = one(['http', 'https', 'file', 'ws', 'git']) + one(['://', '://', ':/', ':']) + one(['', '', 'u@', `${mark()}@`]) + host()
      + one(['/a:/x', '/a:/..', '//a', '/C|/..', `/${mark()}/a:`, '/x', '////b:', '']) + one(['', `?${mark()}`, `#${mark()}`]);
  }
  // Hosts of labels that begin with "xn--" and hold no good punycode, beside labels that need mapping.
  if (below(Number(process.env.IDN_ONE_IN || 12)) === 0) {
    const some = (list, most) => Array.from({ length: 1 + below(most) }, () => one(list)).join('');
    const junk = () => one(['xn--', 'XN--', 'Xn--']) + one([
      () => some(['a', 'b', 'x', 'n', '0', '1', '7', 'f', 'z', '-', '-'], 8),
      () => `xn--${some(['a', '-', 'g', 'u'], 6)}`,
      () => one(['', '0x7f', 'a', 'zz-', 'abc-', 'ls8h', 'mnchen-3ya', 'zca', '1-qfa', '4db', 'mgbh0fb', 'xn--a--gua', 'ab', '1', '0', '9999999999', 'nxasmq6b', 'fa-hia', '1ug', '0ug', 'ss-', 'e1a', 'ba--a']),
    ])();
    const mapped = () => some(['ß', 'ς', 'σ', 'Σ', '\u200d', '\u200c', 'א', 'ת', 'ا', 'ل', '\u05b0', '\u0660', '\u06f0', '1', '9', 'a', 'z', '-', 'é', 'İ', 'ﬁ', '\u00ad', '\u0301', '。', '．', 'ǅ', 'ⅸ', '☕', '\u{190ea}', '\u0080', 'क', '\u094d', 'ꭰ', 'ẞ'], 5);
    const host = Array.from({ length: 1 + below(3) }, () => one([junk, junk, mapped, () => one(['de', 'com', '1', 'a', 'xn--p1ai', ''])])()).join(one(['.', '.', '。']));
    text = `${one(['http', 'https', 'ws', 'ftp', 'file'])}://${host}${one(['/', '', ':80/x', '/a:/..'])}`;
  }
  // A text of Rust holds no half of a pair.
  return text.toWellFormed();
}

const lines = [];
const seen = new Set();
while (lines.length < Number(count)) {
  const text = address();
  if (seen.has(text) && seen.size < Number(count) / 2) continue;
  seen.add(text);
  let parts = null;
  try {
    const url = new URL(text);
    parts = [url.href, url.protocol, url.username, url.password, url.hostname, url.port, url.pathname, url.search, url.hash, url.origin];
  } catch {
    // no address
  }
  // What src/checks.js makes of it: what is refused gives its message.
  let service;
  try {
    service = checkServiceUrl(text, 'e').href;
  } catch (err) {
    service = { error: err.message };
  }
  const checks = parts === null ? null
    : [service, plainHttpWarnings(text, 'u').length, addressFindings(text), shownAddress(text), queryValues(text), addressHidden(text)];
  lines.push(JSON.stringify([text, parts, checks]));
}
fs.writeFileSync(out, gzipSync(`${lines.join('\n')}\n`, { level: 9 }));
