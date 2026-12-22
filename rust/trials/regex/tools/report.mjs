// Counts the differences of the two sides. report.mjs JOBS NODE RUST [EXAMPLES] [AGAIN]: into the job file AGAIN go the
// patterns that differ, each a block, so that each can be asked again in a process of its own.
import fs from 'node:fs';
import { readJobs, writeJobs } from './shared.mjs';

const [jobs, node, rust, most = '8', again] = process.argv.slice(2);
const [a, b] = [fs.readFileSync(node), fs.readFileSync(rust)];
const n = {
  patterns: 0, pairs: 0, compared: 0, matches: 0, onlyNodeMatches: 0, onlyRustMatches: 0, groupsDiffer: 0, onlyNodeCompiles: 0, onlyRustCompiles: 0, noneCompiles: 0, bothSlow: 0, onlyNodeSlow: 0, onlyRustSlow: 0, skipped: 0, compileSlow: 0,
};
const shown = {};
// The shortest patterns of each kind say most.
const show = (kind, pattern, text) => (shown[kind] ??= new Map()).set(pattern, text);
let at = 0;
for (const [patterns, texts] of readJobs(jobs)) {
  for (const p of patterns) {
    n.patterns += 1;
    const [x, y] = [a[at], b[at]];
    at += 1;
    const from = at;
    at += texts.length * 4;
    if (y === 2) { n.compileSlow += 1; show('compileSlow', p); continue; }
    if (x !== y) { const kind = x === 1 ? 'onlyNodeCompiles' : 'onlyRustCompiles'; n[kind] += 1; show(kind, p); continue; }
    if (x === 0) { n.noneCompiles += 1; continue; }
    for (let i = 0; i < texts.length; i += 1) {
      n.pairs += 1;
      const [u, v] = [a.readUInt32LE(from + i * 4), b.readUInt32LE(from + i * 4)];
      if (u === 2 || v === 2) n.skipped += 1;
      else if (u === 1 && v === 1) n.bothSlow += 1;
      else if (u === 1) { n.onlyNodeSlow += 1; show('onlyNodeSlow', p, texts[i]); } else if (v === 1) { n.onlyRustSlow += 1; show('onlyRustSlow', p, texts[i]); } else {
        n.compared += 1;
        if (u > 3) n.matches += 1;
        if ((u > 3) !== (v > 3)) { const kind = u > 3 ? 'onlyNodeMatches' : 'onlyRustMatches'; n[kind] += 1; show(kind, p, texts[i]); } else if (u !== v && u !== 5) { n.groupsDiffer += 1; show('groupsDiffer', p, texts[i]); }
      }
    }
  }
}
if (at !== a.length || at !== b.length) throw new Error('the results do not fit the jobs');
console.log(JSON.stringify(n));
if (again !== undefined) writeJobs(again, Object.values(shown).flatMap((all) => [...all].map(([p, text]) => [[p], [text ?? '']])));
for (const [kind, all] of Object.entries(shown)) {
  const list = [...all].sort((x, y) => x[0].length - y[0].length).slice(0, Number(most));
  console.log(list.map(([p, text]) => `${kind} ${JSON.stringify(p).slice(0, 160)} ${text === undefined ? '' : JSON.stringify(text).slice(0, 80)}`).join('\n'));
}
