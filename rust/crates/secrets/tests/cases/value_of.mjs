// What valueOf of src/secrets/secret-command.js answers to random bytes, for src/secret_command/tests.rs.
//   cd rust/crates/secrets/tests/cases && node value_of.mjs ../../../../../src/secrets/secret-command.js | gzip -9n > value_of.jsonl.gz
// A second argument makes that many times more cases, for a run that is not kept.
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const { valueOf } = await import(pathToFileURL(path.resolve(process.argv[2])).href);
const below = (n) => Math.floor(Math.random() * n);
const pick = (list) => list[below(list.length)];
const PIECES = [[0x61], [0x61], [0x0a], [0x0d], [0x0d, 0x0a], [0x00], [0x20], [0x85], [0xc3, 0xa9], [0xc3], [0xa9], [0xef, 0xbb, 0xbf], [0xe2, 0x80, 0xa8],
  [0xed, 0xa0, 0x80], [0xf0, 0x9f, 0x98, 0x80], [0xf0, 0x9f, 0x98], [0xf4, 0x90, 0x80, 0x80], [0xc0, 0x80], [0xff]];
for (let i = 0; i < 4000 * Number(process.argv[3] ?? 1); i += 1) {
  const good = below(2) === 0;
  const pieces = Array.from({ length: below(6) }, () => pick(good ? PIECES.slice(0, 5) : PIECES));
  if (below(40) === 0) pieces.unshift(Array(65536 - below(4)).fill(0x61));
  const bytes = Buffer.from(pieces.flat());
  process.stdout.write(`${JSON.stringify([bytes.toString('base64'), valueOf(bytes)])}\n`);
}
