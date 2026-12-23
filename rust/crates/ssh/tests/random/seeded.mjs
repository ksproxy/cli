// The random numbers of the make-*.mjs files, the same for the same seed, and how they write their lines.
import fs from 'node:fs';
import { gzipSync } from 'node:zlib';

export function random(seedText) {
  let state = [...seedText].reduce((h, c) => Math.imul(h ^ c.charCodeAt(0), 16777619) >>> 0, 2166136261);
  const next = () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  const pick = (list) => list[Math.floor(next() * list.length)];
  return {
    next,
    pick,
    chance: (p) => next() < p,
    some: (list, max) => Array.from({ length: Math.floor(next() * (max + 1)) }, () => pick(list)),
  };
}

// A line with half of a surrogate pair is left out: Rust text cannot hold one (DIFFERENCES.md).
export function write(out, lines) {
  const texts = lines.map((line) => JSON.stringify(line)).filter((text) => !/(?<!\\)(?:\\\\)*\\ud[89a-f]/.test(text));
  const all = `${texts.join('\n')}\n`;
  fs.writeFileSync(out, out.endsWith('.gz') ? gzipSync(all, { level: 9 }) : all);
}
