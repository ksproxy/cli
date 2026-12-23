// Patterns at the edges of the reading of a regex rule (parts that are not plain text, escapes before a line end, classes
// that are not closed, texts too many or too long to make), with what Node warns of each.
//
//   node make-edges.mjs edges.jsonl.gz
import kind from '../../../../../src/kinds/kubernetes/index.js';
import { lockWarnings, rejectPaths } from '../../../../../src/kinds/kubernetes/cluster.js';
import { write } from './seeded.mjs';

const many = (n, text) => text.repeat(n);
const PATTERNS = [
  'get (?m:secrets)', 'get (?m-i:secrets)', '(?m-is:get) secrets', 'get (?i-m:secrets)', 'get [abc', 'get [abc\\', 'get [a\\]b] secrets', 'get [\\\n] secrets', 'get [a\\\nb] secrets',
  'get \\u0073ecrets', 'get \\x73ecrets', 'get \\xzz secrets', 'get \\u00 secrets', 'get\\x20secrets', 'get\\u0020secrets', 'get\\ secrets', 'get\\\nsecrets', 'get secrets\\\n', 'get secrets\\\r', 'get\\\u2028secrets', 'get secrets\\\u2029x', 'get \\\nsecrets|x', 'get [a]\\\nsecrets', 'get (secrets|a\\\nb)',
  'get (?=x)secrets', 'get (?<!x)secrets', 'get (?<word>secrets)', 'get (?<=get )secrets', 'get (a|b|c|d|e|f|g|h){3} secrets', 'get [a-z]{2} [0-9]{3} secrets', 'get (aa|bb|cc|dd){12} secrets',
  `get ${many(8, '(a|b)')} secrets`, `get ${many(14, '[ab]')} secrets`, 'get x{5000} secrets', `get (${many(64, 'x')}){100} secrets`, `get ${many(3000, 'x')} ${many(3000, 'y')} secrets`,
  `get ${many(301, '(')}a${many(301, ')')} secrets`, 'get secrets \\', 'get sec(rets)? x', 'get sec[r]ets', 'get  secrets', 'get .secrets', '^get secrets$', 'get \\s secrets', 'get \\c secrets',
];

const lines = [];
const note = (f, raw, work) => {
  const line = { f, raw };
  try {
    line.want = work(...raw.map((text) => JSON.parse(text)));
  } catch {
    // Left without an answer: Node throws.
  }
  lines.push(line);
};
for (const pattern of PATTERNS) {
  const allow = [`regex(${pattern})`];
  note('lockWarnings', [JSON.stringify(allow), '[]'], (a, b) => lockWarnings(a, b));
  note('rejectPaths', [JSON.stringify(allow), '[]'], (a, b) => rejectPaths(a, b));
  note('ruleWarnings', [JSON.stringify({ name: 'k', kind: 'kubernetes', allow })], (t) => kind.ruleWarnings(t));
}
write(process.argv[2], lines);
