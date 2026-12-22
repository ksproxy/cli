// Writes what Node does with text, numbers and keys, for the tests of base::js.
// Run: node crates/base/tests/data/make-js-tables.mjs (from rust/, with the Node.js 24 or later that wrote them).
import fs from 'node:fs';

const out = (name, value) => fs.writeFileSync(new URL(name, import.meta.url), `${JSON.stringify(value)}\n`);
const chars = [];
for (let c = 0; c <= 0x10ffff; c += 1) if (c < 0xd800 || c > 0xdfff) chars.push(String.fromCodePoint(c));

out('js-classes.json', {
  node: process.version,
  space: chars.filter((c) => /\s/.test(c)),
  trimmed: chars.filter((c) => `${c}a${c}`.trim() === 'a'),
  word: chars.filter((c) => /\w/.test(c)),
  digit: chars.filter((c) => /\d/.test(c)),
});

// Code points that change, with the result; all others stay.
out('js-case.json', {
  lower: chars.filter((c) => c.toLowerCase() !== c).map((c) => [c, c.toLowerCase()]),
  upper: chars.filter((c) => c.toUpperCase() !== c).map((c) => [c, c.toUpperCase()]),
  words: ['ΟΔΟΣ', 'ΟΔΟΣ.', 'Σ', 'ΣΑ', 'AΣ ', 'Σ\u0301', 'ΟΔΟΣ123', 'İSTANBUL', 'ǅ', 'ﬁn', 'straße', 'ŉ', 'Ǻ'].map((w) => [w, w.toLowerCase(), w.toUpperCase()]),
});

// Numbers by their 64 bits, from a fixed start, and the ones at the edges of the forms.
let seed = 0x9e3779b97f4a7c15n;
const next = () => {
  seed = BigInt.asUintN(64, seed * 6364136223846793005n + 1442695040888963407n);
  return seed;
};
const view = new DataView(new ArrayBuffer(8));
const numbers = [0, -0, 1, -1, 1.5, 100, 1e20, 1e21, -1e21, 1.5e21, 1e-6, 1e-7, 1.5e-7, 123456789012345680000,
  0.1, 0.30000000000000004, 5e-324, Number.MAX_VALUE, Number.MIN_VALUE, Number.MAX_SAFE_INTEGER, NaN, Infinity, -Infinity,
  0.25, 0.75, 1.25, 1.35, 2.5, 9.95, 9.949999999999999, 1023.95];
for (let i = 0; i < 1500; i += 1) {
  view.setBigUint64(0, next());
  numbers.push(view.getFloat64(0));
  numbers.push(Number(next() % 100000000n) / 1000);
  numbers.push(Number(next() % 1000n) * 10 ** (Number(next() % 60n) - 30));
}
const bits = (x) => {
  view.setFloat64(0, x);
  return view.getBigUint64(0).toString(16).padStart(16, '0');
};
out('js-numbers.json', numbers.map((x) => [bits(x), String(x), x >= 0 && x < 1e6 ? x.toFixed(1) : null]));

const keys = [
  ['b', 'a'], ['b', '2', 'a', '1'], ['10', '9', '1'], ['01', '1', '-1', '+1', '1.0', ' 1', '0'],
  ['z', '4294967294', '4294967295', '4294967293', 'y'], ['1e3', '1000', ''], ['x', '__proto__x', '3'],
];
out('js-keys.json', keys.map((k) => [k, Object.keys(JSON.parse(JSON.stringify(Object.fromEntries(k.map((x, i) => [x, i])))))]));

const slices = [];
for (const text of ['', 'abc', 'a😀b', '😀😀', 'é€𝔘x']) {
  for (const start of [-9, -3, -2, -1, 0, 1, 2, 3, 9]) {
    for (const end of [null, -9, -2, -1, 0, 1, 2, 3, 4, 9]) {
      const piece = end === null ? text.slice(start) : text.slice(start, end);
      // Half of a pair becomes U+FFFD, which is what Node writes out for it.
      slices.push([text, start, end, piece.toWellFormed(), piece.length]);
    }
  }
}
out('js-slices.json', slices);

const encoded = [...chars.slice(0, 300), 'é', '€', '😀', 'a b c', 'ab', 'abc', ''];
out('js-encodings.json', encoded.map((t) => [t, encodeURIComponent(t), new URLSearchParams({ a: t }).toString().slice(2), Buffer.from(t).toString('base64')]));

const { posix } = await import('node:path');
const paths = ['', '.', '..', '/', '//', '///a//b///', 'a', 'a/', 'a/b', '/a', '/a/b/', './a', '../a', 'a/..', 'a/../..', '/..', '/../a',
  'a/./b', 'a//b/../c/', '.hidden', 'a.txt', '/x/.y', '/x/y.tar.gz', 'x.', '..x', 'x/...', '~', '~/a', 'é/😀.ü', ' ', '/a/b/c', '/a/bc'];
out('js-paths.json', {
  one: paths.map((p) => [p, posix.normalize(p), posix.dirname(p), posix.basename(p), posix.extname(p), posix.isAbsolute(p), posix.resolve('/w/d', p)]),
  two: paths.flatMap((a) => paths.map((b) => [a, b, posix.join(a, b), posix.resolve('/w/d', a, b), posix.relative(posix.resolve('/w/d', a), posix.resolve('/w/d', b)), posix.basename(a, b)])),
});

const { getSystemErrorMap } = await import('node:util');
out('js-errors.json', [...getSystemErrorMap()].filter(([n]) => n > -4000).map(([n, [code, text]]) => [-n, code, text]));

const values = [null, true, 0, -0, 1.5, 1e21, 1e-7, 123456789012345680000, 9007199254740993, '', 'a"b\\c\n\t\u0007\u007f é😀\u2028', [], {}, [1, [], {}, [null]],
  { b: 1, a: { c: [], d: {} }, 2: 'x', 1: 'y' }, { 'k"ey\n': [{ x: 1 }] }];
out('js-json.json', values.map((v) => [JSON.stringify(v), JSON.stringify(v), JSON.stringify(v, null, 2)]));
