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

// Numbers whose shortest digits hold a tie, powers of two, and many random ones: [bits, String(x)].
const more = [2 ** -25, 909214075574057.25, 5e-324, 2 ** 53, 2 ** 53 + 2];
for (let k = -1074; k <= 1023; k += 1) more.push(2 ** k);
for (let i = 0; i < 4000; i += 1) {
  view.setBigUint64(0, next());
  more.push(view.getFloat64(0));
  more.push(Number(next() % 10000000000000000000n) / 2 ** Number(next() % 40n));
}
out('js-numbers-more.json', more.map((x) => [bits(x), String(x)]));

// What JSON.parse reads, written again: one form of each number, Node's order of the keys, the last of two equal keys.
const texts = ['1', '1.0', '1e0', '10e-1', '-0', '-0.0', '[1.5,2.50]', '5432.0', '9007199254740992', '9007199254740993',
  '-9007199254740993', '12345678901234567890', '123456789012345678901234567890', '1e21', '1E+2', '1e-7', '1e-400',
  '{"level":1.0}', '{"b":1,"2":{"z":1,"10":2,"9":3},"1":[{"y":1,"0":2}]}', '{"a":1,"b":2,"a":3}', '{"1":1,"a":2,"1":3}',
  '{"__proto__":1,"constructor":2}', '"\\u0041\\ud83d\\ude00"', ' [ 1 , "x" , null , true , false , {} ] ', '{"a":0.1}'];
out('js-parse.json', texts.map((t) => [t, JSON.stringify(JSON.parse(t))]));

const encodedNames = ['é', 'éé', 'a/é', 'é/', 'xé', '€.ü', 'ü', '.ü', 'a/😀', '😀', 'a/x😀', '😀/', 'é.é/'];
out('js-basename.json', encodedNames.flatMap((a) => encodedNames.map((b) => [a, b, posix.basename(a, b)])));

// The marks of the general categories Mn and Me, as ranges.
const ranges = (re) => {
  const found = [];
  for (let c = 0; c <= 0x10ffff; c += 1) {
    if ((c >= 0xd800 && c <= 0xdfff) || !re.test(String.fromCodePoint(c))) continue;
    if (found.length > 0 && found.at(-1)[1] === c - 1) found.at(-1)[1] = c;
    else found.push([c, c]);
  }
  return found;
};
const [mn, me] = [ranges(/\p{Mn}/u), ranges(/\p{Me}/u)];
out('js-marks.json', { mn, me });
const rows = (list) => list.map(([a, b]) => `    (0x${a.toString(16)}, 0x${b.toString(16)}),`).join('\n');
fs.writeFileSync(new URL('../../src/js/marks.rs', import.meta.url), `//! Written by tests/data/make-js-tables.mjs from Node ${process.version}: do not edit.\n
#[rustfmt::skip]\npub(super) const NONSPACING: &[(u32, u32)] = &[\n${rows(mn)}\n];\n
#[rustfmt::skip]\npub(super) const ENCLOSING: &[(u32, u32)] = &[\n${rows(me)}\n];\n`);

const units = ['', 'a', ' a  b ', 'ab\t\ncd', '\u00a0x\ufeff', '   ', 'a😀b', '\uff01', '\u{1f600}', 'é', 'z', 'Z'];
out('js-units.json', {
  split: units.map((t) => [t, t.split(/\s+/)]),
  pad: units.flatMap((t) => [['', 5], [' ', 5], ['ab', 6], ['😀', 4], ['x', 0], ['x', 1]].map(([f, n]) => [t, n, f, t.padStart(n, f).toWellFormed(), t.padEnd(n, f).toWellFormed()])),
  sorted: [...units].sort(),
});

// What Buffer.from reads as base64, for texts that are no base64 too.
const odd = ['', 'Y', 'YQ', 'YQ=', 'Y===', 'YQ==Yg==', 'YQ=Yg', 'Y Q\nY', 'ab!d', 'é YWI', 'YW-_', '=YWI', 'Y=WI', 'YW=I', 'YWJjZA', 'YĀQ', 'YŁQ==', 'Zm9v\r\n', '😀Zm9v'];
const signs = [...'AaQz09+/-_= \n!é'];
for (let i = 0; i < 600; i += 1) odd.push(Array.from({ length: Number(next() % 12n) }, () => signs[Number(next() % BigInt(signs.length))]).join(''));
out('js-base64.json', odd.map((t) => [t, Buffer.from(t, 'base64').toString('hex'), Buffer.from(t, 'base64').toString('base64') === t]));

// What new Date(value) reads in the forms of a log, with TZ=UTC so that a time without a zone is the same everywhere.
process.env.TZ = 'UTC';
const stamps = [null, true, false, 0, 1, -1, 1790000000000, 8.64e15, 8.64e15 + 1, -8.64e15, 1.5, '', 'not a time', '2026-11-20T10:11:12.000Z',
  '2026-11-20T10:11:12Z', '2026-11-20T10:11Z', '2026-11-20', '2026-11', '2026', '2026-11-20T10:11:12', '2026-11-20T10:11:12.5Z',
  '2026-11-20T10:11:12.123456Z', '2026-11-20T10:11:12+02:00', '2026-11-20T10:11:12-11:30', '2026-02-29', '2024-02-29', '2026-13-01',
  '2026-11-31', '2026-11-20T24:00:00Z', '2026-11-20T24:00:01Z', '2026-11-20T25:00:00Z', '0033-01-02T03:04:05.000Z', '+010000-01-01T00:00:00Z',
  '-000001-01-01T00:00:00Z', '1969-12-31T23:59:59.999Z', '2026-11-20t10:11:12z'];
out('js-dates.json', stamps.map((t) => {
  const d = new Date(t);
  const ms = d.getTime();
  return Number.isNaN(ms) ? [t, null] : [t, ms, d.toISOString(), [d.getUTCFullYear(), d.getUTCMonth() + 1, d.getUTCDate(), d.getUTCHours(), d.getUTCMinutes(), d.getUTCSeconds()]];
}));
