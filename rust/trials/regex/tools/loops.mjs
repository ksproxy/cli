// Small patterns of nested repeats, groups, look-arounds and back references over a and b, with every text of a and b
// of up to 5 characters: a dense search for wrong loops. loops.mjs OUT-DIR SEED COUNT
import path from 'node:path';
import { randomOf, writeJobs } from './shared.mjs';

const [out, seed, count] = process.argv.slice(2);
const texts = [''];
for (let i = 0; texts[i].length < 5; i += 1) texts.push(`${texts[i]}a`, `${texts[i]}b`);
const REPEATS = ['*', '+', '?', '*?', '+?', '??', '{2}', '{0,2}', '{1,2}?', '{2,}', '{0}', '{7}', '{0,7}?'];
const node = (r, depth) => {
  const kind = r.next();
  if (depth === 0 || kind < 0.3) return r.pick(['a', 'b', '.', '[ab]', 'a', 'b', '\\b', '\\B', '^', '$', '', '\\1', '\\2', '[^a]']);
  if (kind < 0.62) {
    const one = node(r, depth - 1);
    const grouped = /^(?:[ab.]|\[\^?ab?\]|\\[12]|\((?!\?<?[=!]).*\))$/.test(one) && !/^\(.*\).*\(.*\)$/.test(one) ? one : `(?:${one})`;
    return `${grouped}${r.pick(REPEATS)}`;
  }
  if (kind < 0.8) return `${node(r, depth - 1)}${node(r, depth - 1)}`;
  if (kind < 0.88) return `(?:${node(r, depth - 1)}|${node(r, depth - 1)})`;
  if (kind < 0.96) return `(${node(r, depth - 1)})`;
  return `(${r.pick(['?=', '?!', '?<=', '?<!'])}${node(r, depth - 1)})`;
};
for (let part = 0; part < 4; part += 1) {
  const r = randomOf(`${seed}/${part}`);
  const patterns = new Set();
  while (patterns.size < Number(count) / 4) patterns.add(node(r, 1 + r.below(5)));
  writeJobs(path.join(out, `9-loops.${part}`), [[[...patterns], texts]]);
}
