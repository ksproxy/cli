// Every UTF-16 unit against every other: which units does a pattern with this unit match? The answers of folds in
// src/main.rs, and of Node. folds.mjs PROGRAM OUT-FILE FORM PART, with X in FORM for the unit, and (?i:...) around it.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';

const [program, out, form, part] = process.argv.slice(2);
const from = Number(part) * 16384;
const all = Buffer.from(Uint16Array.from({ length: 65536 }, (_, i) => i).buffer).toString('utf16le');
spawnSync(program, ['folds', out, String(from), String(from + 16384), `(?i:${form})`], { stdio: 'inherit' });
const rust = fs.readFileSync(out);
let wrong = 0;
const examples = [];
for (let unit = from; unit < from + 16384; unit += 1) {
  const source = form.replaceAll('X', `\\u${unit.toString(16).padStart(4, '0')}`);
  let hash = 0x811c9dc5;
  for (const { index } of all.matchAll(new RegExp(source, 'gi'))) {
    hash = Math.imul(hash ^ index, 0x01000193) >>> 0;
    hash = (hash ^ (hash >>> 15)) >>> 0;
  }
  if (hash !== rust.readUInt32LE((unit - from) * 4)) { wrong += 1; if (examples.length < 12) examples.push(unit.toString(16)); }
}
console.log(`${form} part ${part}: 16384 units against 65536, ${wrong} wrong ${examples.join(' ')}`);
