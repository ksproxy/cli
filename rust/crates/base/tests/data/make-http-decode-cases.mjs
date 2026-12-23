// Writes br and zstd bodies, whole and damaged, with what the decoders of Node give for them as src/kinds/engines/http.js
// sets them: [case, content codings, the body in base64, the length of the text, whether it failed]. Every text is a
// start of `TEXT` repeated, so its length says it all. It needs the Node that ksproxy is built with.
//
//   node rust/crates/base/tests/data/make-http-decode-cases.mjs
//
// Recorded with Node 24.24.0; Node 22 says less of zstd (cut frames, several frames).

import fs from 'node:fs';
import path from 'node:path';
import { Readable, pipeline } from 'node:stream';
import { fileURLToPath } from 'node:url';
import zlib from 'node:zlib';

const here = path.dirname(fileURLToPath(import.meta.url));
const TEXT = 'hello hello hello ';
const { constants: c } = zlib;
const DECODERS = {
  gzip: () => zlib.createGunzip({ flush: c.Z_SYNC_FLUSH, finishFlush: c.Z_SYNC_FLUSH }),
  br: () => zlib.createBrotliDecompress({ flush: c.BROTLI_OPERATION_FLUSH, finishFlush: c.BROTLI_OPERATION_FLUSH }),
  zstd: () => zlib.createZstdDecompress({ flush: c.ZSTD_e_continue, finishFlush: c.ZSTD_e_end }),
};

// As `send` reads it: a `for await` over the last stage, which hears a failure that comes after the callback of
// pipeline, such as that of a zstd frame that stops too early.
const decode = async (codings, body) => {
  const stages = codings.toReversed().map((name) => DECODERS[name]());
  // A decoder can report its failure once more after the pipeline is done.
  for (const stage of stages) stage.on('error', () => {});
  const last = pipeline(Readable.from([body]), ...stages, () => {});
  const out = [];
  let failed = false;
  try {
    for await (const chunk of last) out.push(chunk);
  } catch {
    failed = true;
  }
  return [Buffer.concat(out), failed];
};

const text = Buffer.from(TEXT.repeat(20000));
const short = Buffer.from(TEXT);
const br = zlib.brotliCompressSync(text);
const brShort = zlib.brotliCompressSync(short);
const zstd = zlib.zstdCompressSync(text);
const zstdShort = zlib.zstdCompressSync(short);
const summed = zlib.zstdCompressSync(text, { params: { [c.ZSTD_c_checksumFlag]: 1 } });
const wrongSum = Buffer.from(summed);
wrongSum[wrongSum.length - 1] ^= 1;
const skippable = Buffer.from([0x50, 0x2a, 0x4d, 0x18, 3, 0, 0, 0, 1, 2, 3]);
const window = (byte) => Buffer.from([0x28, 0xb5, 0x2f, 0xfd, 0x00, byte, 0x91, 0x00, 0x00, ...short]);
const cut = (buffer, less) => buffer.subarray(0, buffer.length - less);
const join = (...parts) => Buffer.concat(parts);
const junk = Buffer.from('xxxxxx');
const frame = (times) => zlib.zstdCompressSync(Buffer.from(TEXT.repeat(times)));
// One frame of many small blocks: a flush after each piece.
const small = () => new Promise((resolve) => {
  const out = [];
  const stream = zlib.createZstdCompress();
  stream.on('data', (chunk) => out.push(chunk));
  stream.on('end', () => resolve(Buffer.concat(out)));
  const next = (at) => (at === 300 ? stream.end() : stream.write(TEXT.repeat(40), () => stream.flush(() => next(at + 1))));
  next(0);
});
// A frame of one block of bytes as they are, the first ten of TEXT.
const raw = Buffer.from([0x28, 0xb5, 0x2f, 0xfd, 0x00, 0x38, 0x51, 0x00, 0x00, ...short.subarray(0, 10)]);

const CASES = [
  ['br', ['br'], br],
  ['br, nothing', ['br'], Buffer.alloc(0)],
  ['br, cut', ['br'], cut(br, 3)],
  ['br, cut to one byte', ['br'], brShort.subarray(0, 1)],
  ['br, junk after it', ['br'], join(brShort, junk)],
  ['br, twice', ['br'], join(brShort, brShort)],
  ['br, junk alone', ['br'], Buffer.from('garbage garbage garbage')],
  ['zstd', ['zstd'], zstd],
  ['zstd, nothing', ['zstd'], Buffer.alloc(0)],
  ['zstd, cut', ['zstd'], cut(zstd, 3)],
  ['zstd, a short frame cut', ['zstd'], cut(zstdShort, 3)],
  ['zstd, cut to one byte', ['zstd'], zstdShort.subarray(0, 1)],
  ['zstd, cut behind the header', ['zstd'], zstdShort.subarray(0, 9)],
  ['zstd, one byte after it', ['zstd'], join(zstdShort, junk.subarray(0, 1))],
  ['zstd, four bytes of a next frame', ['zstd'], join(zstdShort, zstdShort.subarray(0, 4))],
  ['zstd, a frame to skip cut', ['zstd'], join(zstdShort, skippable.subarray(0, 9))],
  ['zstd, a frame to skip cut in its length', ['zstd'], join(zstdShort, skippable.subarray(0, 6))],
  ['zstd cut in gzip', ['zstd', 'gzip'], zlib.gzipSync(cut(zstd, 3))],
  ...['5a', '5a2a', '28b52f', '78', '28b52ffd', '5a2a4d18', '5a2a4d', '787878787878']
    .map((bytes) => [`zstd, ${bytes} after it`, ['zstd'], join(zstdShort, Buffer.from(bytes, 'hex'))]),
  ...[0, 1, 5, 10].map((less) => [`zstd, a raw block cut by ${less}`, ['zstd'], cut(raw, less)]),
  ['zstd, two short frames before a long one', ['zstd'], join(frame(39), frame(39), frame(11112))],
  ['zstd, small blocks behind a frame', ['zstd'], join(frame(39), await small())],
  ['zstd, many frames', ['zstd'], join(...Array.from({ length: 40 }, (_, at) => frame(1 + (at % 7) * 90)))],
  ['gzip cut in zstd', ['gzip', 'zstd'], zlib.zstdCompressSync(cut(zlib.gzipSync(text), 8))],
  ['zstd, cut in the magic number', ['zstd'], zstdShort.subarray(0, 2)],
  ['zstd, cut in the frame header', ['zstd'], zstdShort.subarray(0, 5)],
  ['zstd, two bytes after it', ['zstd'], join(zstdShort, junk.subarray(0, 2))],
  ['zstd, junk after it', ['zstd'], join(zstdShort, junk)],
  ['zstd, two frames', ['zstd'], join(zstdShort, zstdShort)],
  ['zstd, a frame to skip before', ['zstd'], join(skippable, zstdShort)],
  ['zstd, a frame to skip after', ['zstd'], join(zstdShort, skippable)],
  ['zstd, a second frame cut', ['zstd'], join(zstdShort, zstd.subarray(0, 20))],
  ['zstd, a wrong check sum', ['zstd'], wrongSum],
  ['zstd, the check sum cut', ['zstd'], cut(summed, 2)],
  ['zstd, the check sum gone', ['zstd'], cut(summed, 4)],
  ['zstd, junk alone', ['zstd'], Buffer.from('garbage garbage')],
  ['zstd, a window of 128 MB', ['zstd'], window(0x88)],
  ['zstd, a window of 256 MB', ['zstd'], window(0x90)],
  ['gzip in br', ['gzip', 'br'], zlib.brotliCompressSync(zlib.gzipSync(text))],
  ['br in zstd', ['br', 'zstd'], zlib.zstdCompressSync(br)],
  ['zstd in gzip', ['zstd', 'gzip'], zlib.gzipSync(zstd)],
  ['br in br', ['br', 'br'], zlib.brotliCompressSync(br)],
];

const [count, start, file] = process.argv.slice(2);
if (count !== undefined) {
  let seed = Number(start);
  const random = (below) => {
    seed = (seed * 48271) % 2147483647;
    return seed % below;
  };
  const whole = [br, brShort, zstd, zstdShort, summed, zlib.brotliCompressSync(Buffer.from(TEXT.repeat(300))),
    zlib.zstdCompressSync(Buffer.from(TEXT.repeat(9000)))];
  const codingOf = (buffer) => (buffer.readUInt32LE(0) === 0xfd2fb528 ? 'zstd' : 'br');
  CASES.length = 0;
  for (let i = 0; i < Number(count); i += 1) {
    const one = whole[random(whole.length)];
    const what = random(5);
    let body = Buffer.from(one);
    if (what === 0) body = body.subarray(0, random(body.length + 1));
    else if (what === 1) body[random(body.length)] ^= 1 << random(8);
    else if (what === 2) body = join(body, Buffer.from(Array.from({ length: random(12) }, () => random(256))));
    else if (what === 3) body = join(body, whole[random(whole.length)].subarray(0, random(30)));
    else {
      // Whole frames one after the other, short and long.
      const frames = Array.from({ length: 2 + random(5) }, () => frame(random(3) === 0 ? 8000 + random(5000) : 1 + random(200)));
      body = join(...frames);
      CASES.push([`${i}: ${what}`, ['zstd'], body]);
      continue;
    }
    CASES.push([`${i}: ${what}`, [codingOf(one)], body]);
  }
}

const cases = [];
for (const [name, codings, body] of CASES) {
  const [out, failed] = await decode(codings, body);
  const plain = out.equals(Buffer.from(TEXT.repeat(Math.ceil(out.length / TEXT.length))).subarray(0, out.length));
  if (!plain && count === undefined) throw new Error(name);
  // Damage can decode to another text: then only whether it failed is compared.
  cases.push([name, codings, body.toString('base64'), plain ? out.length : -1, failed]);
  if (count === undefined) console.log(`${String(out.length).padStart(7)} ${failed ? 'failed' : '      '} ${name}`);
}
fs.writeFileSync(file ?? path.join(here, 'http-decode-cases.json'), `[\n${cases.map((one) => JSON.stringify(one)).join(',\n')}\n]\n`);
