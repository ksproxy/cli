// What the generators of random calls share: numbers that are the same in every run, and the packed file of answers.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';
import { fileURLToPath } from 'node:url';

export const tree = process.env.KSP_TREE;
export const here = path.dirname(fileURLToPath(import.meta.url));

// mulberry32
export function dice(seed) {
  let state = seed;
  const next = () => {
    state = (state + 0x6d2b79f5) | 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  const below = (n) => Math.floor(next() * n);
  return { next, below, one: (list) => list[below(list.length)], chance: (p) => next() < p };
}

export const temp = (name) => fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), name)));

// One JSON line for each answer; the text is written with \u for all that is not ASCII, so that it is the same bytes for
// every reader.
export function pack(name, lines) {
  const text = lines.map((line) => `${JSON.stringify(line).replace(/[\u007f-\uffff]/g, (c) => `\\u${c.charCodeAt(0).toString(16).padStart(4, '0')}`)}\n`).join('');
  fs.writeFileSync(path.join(process.env.KSP_OUT, `${name}.jsonl.gz`), zlib.gzipSync(text, { level: 9 }));
  console.log(`${name}: ${lines.length} lines`);
}
