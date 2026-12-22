// The job files that src/main.rs reads too: blocks of patterns and texts, each text as UTF-16 units.
import fs from 'node:fs';
import { createHash } from 'node:crypto';

export function writeJobs(file, blocks) {
  const parts = [];
  const number = (n) => { const b = Buffer.alloc(4); b.writeUInt32LE(n); parts.push(b); };
  for (const lists of blocks) {
    for (const list of lists) {
      number(list.length);
      for (const text of list) { number(text.length); parts.push(Buffer.from(text, 'utf16le')); }
    }
  }
  fs.writeFileSync(file, Buffer.concat(parts));
}

export function readJobs(file) {
  const all = fs.readFileSync(file);
  let at = 0;
  const number = () => { at += 4; return all.readUInt32LE(at - 4); };
  const texts = () => Array.from({ length: number() }, () => {
    const from = at + 4;
    at = from + number() * 2;
    return all.toString('utf16le', from, at);
  });
  const blocks = [];
  while (at < all.length) blocks.push([texts(), texts()]);
  return blocks;
}

// Numbers that look random and are the same in every run.
export function randomOf(seed) {
  let state = createHash('sha256').update(String(seed)).digest().readUInt32LE();
  const next = () => {
    state = (state + 0x6d2b79f5) | 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 2 ** 32;
  };
  const below = (n) => Math.floor(next() * n);
  return { next, below, pick: (list) => list[below(list.length)] };
}
