// Writes compressed bodies for the tests that damage them at random: [coding, the body in base64]. The text is made of
// random words, so that the blocks have tables to build; a flush between the pieces makes many small blocks.
//
//   node rust/crates/base/tests/data/make-http-damage-seeds.mjs
//
// Recorded with Node 24.24.0.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import zlib from 'node:zlib';

const here = path.dirname(fileURLToPath(import.meta.url));
let seed = 1;
const random = (below) => {
  seed = (seed * 48271) % 2147483647;
  return seed % below;
};
const WORDS = ['alpha', 'beta', 'gamma', 'delta', 'index', 'status', 'green', 'shard', '"id":', '{', '}', ',', '17', '4096', 'é'];
const words = (count) => Array.from({ length: count }, () => (random(5) === 0 ? String(random(100000)) : WORDS[random(WORDS.length)])).join(' ');

const flushed = (create, pieces) => new Promise((resolve) => {
  const out = [];
  const stream = create();
  stream.on('data', (chunk) => out.push(chunk));
  stream.on('end', () => resolve(Buffer.concat(out)));
  const next = (at) => {
    // The last piece goes with the end: the last block of a frame then holds text, and can take tables over.
    if (at === pieces.length - 1) stream.end(pieces[at]);
    else stream.write(pieces[at], () => stream.flush(() => next(at + 1)));
  };
  next(0);
});

const seeds = [];
for (const count of [1, 4, 12]) {
  const pieces = Array.from({ length: count }, () => words(120 + random(200)));
  seeds.push(['zstd', await flushed(() => zlib.createZstdCompress(), pieces)]);
  seeds.push(['br', await flushed(() => zlib.createBrotliCompress(), pieces)]);
  seeds.push(['gzip', await flushed(() => zlib.createGzip(), pieces)]);
  seeds.push(['deflate', await flushed(() => zlib.createDeflate(), pieces)]);
}
// Many blocks alike, so that later ones take the tables of earlier ones over, at a low and a high level.
for (const [count, size, level] of [[3, 150, 3], [8, 60, 3], [6, 120, 19], [12, 40, 19], [2, 900, 3], [5, 250, 1]]) {
  const pieces = Array.from({ length: count }, () => words(size + random(30)));
  const params = { [zlib.constants.ZSTD_c_compressionLevel]: level };
  seeds.push(['zstd', await flushed(() => zlib.createZstdCompress({ params }), pieces)]);
}
// Two frames one after the other.
seeds.push(['zstd', Buffer.concat([zlib.zstdCompressSync(words(300)), zlib.zstdCompressSync(words(300))])]);
fs.writeFileSync(path.join(here, 'http-damage-seeds.json'), `[\n${seeds.map(([coding, body]) => JSON.stringify([coding, body.toString('base64')])).join(',\n')}\n]\n`);
console.log(seeds.map(([coding, body]) => `${coding} ${body.length}`).join(', '));
