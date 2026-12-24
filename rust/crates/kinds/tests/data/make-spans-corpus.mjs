// The corpus of test/spans-corpus.js as tests/data/spans-corpus.jsonl.gz: the first line holds the hashes of
// test/fixtures/spans-corpus-decisions.json, each other line one group (a kind, a list and a target) with its calls in
// order. The folders of the run are written <base>. Run it from the folder rust:
// HOME=/nonexistent-ks/home node crates/kinds/tests/data/make-spans-corpus.mjs
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';
import { corpusCases, corpusFolders } from '../../../../../test/spans-corpus.js';

const base = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'ks-spans-')));
const cases = corpusCases(corpusFolders(base));
const groups = new Map();
for (const one of cases) {
  const group = one.label.replace(/ call \d+$/, '');
  if (!groups.has(group)) groups.set(group, { group, kind: one.kind, target: one.target, inputs: [] });
  groups.get(group).inputs.push(one.input);
}
const hashes = JSON.parse(fs.readFileSync(new URL('../../../../../test/fixtures/spans-corpus-decisions.json', import.meta.url), 'utf8'));
const lines = [hashes, ...groups.values()].map((line) => JSON.stringify(line).split(base).join('<base>'));
fs.writeFileSync(new URL('spans-corpus.jsonl.gz', import.meta.url), zlib.gzipSync(`${lines.join('\n')}\n`, { level: 9 }));
fs.rmSync(base, { recursive: true, force: true });
console.log(`${cases.length} cases in ${groups.size} groups`);
