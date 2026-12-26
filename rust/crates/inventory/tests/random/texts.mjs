// Random texts for hideRoute and clusterTo, with what Node answers: texts.jsonl.gz.
// Run: /opt/node24/bin/node tests/random/texts.mjs [count] [seed] [file]
import fs from 'node:fs';
import zlib from 'node:zlib';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const src = path.join(here, '../../../../../src');
const { hideRoute, clusterTo } = await import(path.join(src, 'ports/portforward.js'));
const { rawItems, forwardItems } = await import(path.join(src, 'inventory/raw-inventory.js'));

const [count = '12000', seed = '1', file = path.join(here, 'texts.jsonl.gz')] = process.argv.slice(2);
let state = Number(seed);
const next = (n) => {
  state = (state * 48271) % 2147483647;
  return state % n;
};
const pick = (list) => list[next(list.length)];
const many = (list, most) => Array.from({ length: next(most) + 1 }, () => pick(list));

const WORDS = [
  'to', 'host', 'hostname', 'server', 'for', 'at', 'by', 'via', 'from', 'lookup', 'address', 'added', 'resolve', 'To', 'HOST:',
  'is', 'are', 'was', 'not', 'no', 'the', 'a', 'an', 'its', 'this', 'project', 'check', 'protect', 'IS', 'The',
  'ssh', 'tunnel:', 'ssh tunnel: ', 'the forwards of web: ', 'the forwards of ', 'connect', 'port', '22:', 'refused',
  'web1', 'db1.example.com', 'deploy@192.0.2.5', '/home/x/.ssh/k', '[2001:db8::1]:22', 'a-', '-a', '_a', 'a_b', 'a'.repeat(64),
  'b'.repeat(65), '(', ')', '"', "'", '<', '>', '{', '}', '[', ']', '.', ',', ';', ':', '!', '?', '|', '||', '-', '_', '@', '/', '\\',
  'docs/', 'kinds/', 'TUNNELS', '.md', 'docs/a_b.md', 'docs/kinds/x_y.md', 'docs/a-b.md', 'fwd-', '.log', 'é', 'İ', 'ſ', 'K', '\u{1F600}', '\u00a0', '\ufeff', '\u0085', '\u2028',
  'secrets', 'is not set', 'run ksproxy secrets set', 'credentials.', 'tunnel.', 'identityFile: ', 'env', 'env[', ']: ',
  'PFKEY', '; the key alone was tried: ', 'variable', 'file', 'bash', 'command', '--from-file PATH', '\n', '\t',
];
const LABELS = ['a', 'b0', 'svc', 'cluster', 'local', '', '-a', 'a-', 'A', 'a_b', 'é', 'a'.repeat(63), 'a'.repeat(64), 'x-y'];
const PORTS = ['1', '80', '65535', '65536', '0', '080', '999999', '', 'x', '8 ', '+8', '８'];

// A file whose lists stand in odd places, "portforwards" under another key too.
const shape = (depth) => {
  if (depth > 2) return pick([1, 'x', null, [depth, next(9)]]);
  const out = {};
  for (let i = next(4); i > 0; i -= 1) {
    out[pick(['ssh', 'kubernetes', 'extraCaFiles', 'targets', 'portforwards', 'other', '1'])] = next(3) === 0 ? [next(9)] : shape(depth + 1);
  }
  return out;
};
const lines = [];
for (let i = 0; i < Number(count); i += 1) {
  if (i % 6 === 1) {
    const raw = shape(0);
    const key = pick(['ssh', 'kubernetes', 'extraCaFiles']);
    const f = pick(['rawItems', 'forwardItems']);
    lines.push({ f, a: raw, k: key, r: (f === 'rawItems' ? rawItems : forwardItems)(raw, key) });
  } else if (i % 3 === 0) {
    const to = `${many(LABELS, 5).join('.')}${pick(['.svc', '.svc.cluster.local', '', '.cluster.local', '.svc.cluster'])}${pick([':', '::', ''])}${pick(PORTS)}`;
    let answer;
    try {
      answer = { r: clusterTo(to) };
    } catch (err) {
      answer = { e: err.message };
    }
    lines.push({ f: 'clusterTo', a: to, ...answer });
  } else {
    const text = many(WORDS, 9).map((w) => w + pick([' ', ' ', ' ', '', '  '])).join('');
    lines.push({ f: 'hideRoute', a: text, r: hideRoute(text) });
  }
}
fs.writeFileSync(file, zlib.gzipSync(lines.map((l) => `${JSON.stringify(l)}\n`).join(''), { level: 9 }));
console.log(`${lines.length} lines`);
