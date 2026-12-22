// Writes the job files of the comparison. jobs.mjs SRC-TREE RECORDED-DIR PAIRS-DIR OUT-DIR SEED
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { SYNTAX, SYNTAX_TEXTS } from './syntax.mjs';
import { garbage, patternAndTexts, oddText } from './random.mjs';
import { randomOf, writeJobs } from './shared.mjs';

const [tree, recorded, pairsDir, out, seed = '1'] = process.argv.slice(2);
const { isRegexRule, regexSource, ruleWarning } = await import(pathToFileURL(path.join(tree, 'src/allowlist.js')).href);
const PARTS = 4;
fs.mkdirSync(out, { recursive: true });
const lines = (dir) => fs.readdirSync(dir).sort().flatMap((f) => fs.readFileSync(path.join(dir, f), 'utf8').split('\n').filter(Boolean).map((l) => JSON.parse(l)));

// Every pattern of a regex(...) rule anywhere in the recorded calls; every list of words that a rule or a decision was
// asked about, joined, and every text of runWays.
const patterns = new Set();
const texts = new Set();
const walk = (v) => {
  if (typeof v === 'string') { if (isRegexRule(v)) patterns.add(regexSource(v)); } else if (v !== null && typeof v === 'object') Object.values(v).forEach(walk);
};
for (const { m, f, a } of lines(recorded)) {
  if (a === undefined) continue;
  walk(a);
  if (m === 'allowlist.js' && (f === 'runWays' || f === 'namedInPattern' || f === 'writtenInPattern')) patterns.add(a[f === 'runWays' ? 0 : 1]);
  if (m === 'allowlist.js' && f === 'runWays') texts.add(a[1]);
  if ((m === 'allowlist.js' || m === 'block.js') && Array.isArray(a[0]) && a[0].every((w) => typeof w === 'string') && f !== 'allowWarnings') texts.add(a[0].join(' '));
}
const kept = [...texts].filter((t) => t.length <= 1000);
const slow = (p) => ruleWarning(`regex(${p})`) !== null;
const [fast, marked] = [[...patterns].filter((p) => !slow(p)), [...patterns].filter(slow)];
console.log(`recorded: ${patterns.size} patterns, ${marked.length} of them marked slow, ${kept.length} texts of at most 1000 (${texts.size - kept.length} longer)`);

const split = (list, n) => Array.from({ length: PARTS }, (_, k) => list.filter((_, i) => i % PARTS === k))[n];
const write = (name, blocksOf) => { for (let k = 0; k < PARTS; k += 1) writeJobs(path.join(out, `${name}.${k}`), blocksOf(k)); };
write('1-recorded', (k) => [[split(fast, k), kept]]);
write('2-slow', (k) => [[split(marked, k), kept]]);
write('3-dot-all', (k) => [[split(fast, k).map((p) => `(?s:${p})`), kept]]);

// The pairs that the tests really ran, with the patterns of the naming.
const byText = new Map();
for (const [kind, p, t] of lines(pairsDir)) {
  const source = kind === 'naming' ? p : p.slice(4, -2);
  if (!byText.has(t)) byText.set(t, new Set());
  byText.get(t).add(source);
}
const ran = [...byText].map(([t, set]) => [[...set], [t]]);
write('4-really-run', (k) => split(ran, k));

const random = randomOf(seed);
const odd = Array.from({ length: 300 }, () => oddText(random, kept));
write('5-recorded-odd-texts', (k) => [[split(fast, k), odd]]);
write('6-syntax', (k) => [[split(SYNTAX, k), [...SYNTAX_TEXTS, ...odd.slice(0, 100)]]]);
write('7-random', (k) => { const r = randomOf(`${seed}/${k}`); return Array.from({ length: 40000 }, () => patternAndTexts(r)); });
write('8-garbage', (k) => { const r = randomOf(`g${seed}/${k}`); return Array.from({ length: 100000 }, () => garbage(r)); });
console.log(`written: ${ran.length} texts really run, ${SYNTAX.length} patterns of the list`);
