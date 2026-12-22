// The pieces that ruleWarning (overlap), runWays (pieceTest) and patternSpans ask about alone: one character, escape or
// class, also with the flag i, against one character. pieces.mjs OUT-DIR SEED COUNT
import path from 'node:path';
import { ESCAPES, ODD, classOf } from './random.mjs';
import { randomOf, writeJobs } from './shared.mjs';

const [out, seed, count] = process.argv.slice(2);
// PROBES of src/allowlist.js, and more.
const texts = [...Array.from({ length: 256 }, (_, code) => String.fromCharCode(code)), ...ODD, '\u03a3', '\u1f80', '\u1f88', '\u2126', '\ufb01', '\u0531', '\u0561', ''];
for (let part = 0; part < 4; part += 1) {
  const r = randomOf(`p${seed}/${part}`);
  const pieces = new Set(texts.slice(0, -1).flatMap((c) => [c, `\\${c}`, `\\u${c.charCodeAt(0).toString(16).padStart(4, '0')}`]));
  for (const [source] of ESCAPES) pieces.add(source);
  while (pieces.size < Number(count) / 8) pieces.add(classOf(r)[0]);
  writeJobs(path.join(out, `10-pieces.${part}`), [[[...pieces].flatMap((p) => [p, `(?i:${p})`]), texts]]);
}
