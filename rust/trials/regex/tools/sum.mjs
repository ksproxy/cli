// Adds up the counts of the parts of one group, and shows their examples.
import fs from 'node:fs';

const sum = {};
const shown = [];
for (const file of process.argv.slice(2)) {
  const [counts, ...rest] = fs.readFileSync(file, 'utf8').trimEnd().split('\n');
  for (const [key, n] of Object.entries(JSON.parse(counts))) sum[key] = (sum[key] ?? 0) + n;
  shown.push(...rest);
}
console.log(Object.entries(sum).filter(([, n]) => n > 0).map(([key, n]) => `${key} ${n}`).join(', '));
if (shown.length > 0) console.log(shown.sort().join('\n'));
