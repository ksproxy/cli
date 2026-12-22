// What the differing patterns of a group have in common. classify.mjs SRC-TREE JOBS NODE RUST...
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { readJobs } from './shared.mjs';

const [tree, ...files] = process.argv.slice(2);
const { ruleWarning } = await import(pathToFileURL(path.join(tree, 'src/allowlist.js')).href);
const n = {};
const add = (key) => { n[key] = (n[key] ?? 0) + 1; };
// Those worth a look: slow without the mark, and different without (?i:.
const unmarked = new Set();
for (let k = 0; k < files.length; k += 3) {
  const [a, b] = [fs.readFileSync(files[k + 1]), fs.readFileSync(files[k + 2])];
  let at = 0;
  for (const [patterns, texts] of readJobs(files[k])) {
    for (const p of patterns) {
      const compiled = a[at] === 1 && b[at] === 1;
      at += 1;
      for (const text of texts) {
        const [u, v] = [a.readUInt32LE(at), b.readUInt32LE(at)];
        at += 4;
        if (!compiled || u === 2 || v === 2 || u === v || u === 5) continue;
        const kind = u === 1 ? 'only Node slow' : v === 1 ? 'only Rust slow' : (u > 3) !== (v > 3) ? 'answer differs' : 'places of groups differ';
        const flag = /\(\?[a-z]*i[a-z]*(?:-[a-z]*)?:/.test(p) ? 'with (?i:' : 'without (?i:';
        const marked = ruleWarning(`regex(${p})`) === null ? 'not marked slow' : 'marked slow';
        add(kind.includes('slow') ? `${kind}, ${marked}` : `${kind}, ${flag}`);
        if (kind.includes('slow') ? marked.startsWith('not') : flag.startsWith('without')) unmarked.add(`${JSON.stringify(p).slice(0, 400)} ${JSON.stringify(text).slice(0, 60)}`);
      }
    }
  }
}
console.log(n);
for (const line of [...unmarked].sort((x, y) => x.length - y.length).slice(0, 12)) console.log(line);
