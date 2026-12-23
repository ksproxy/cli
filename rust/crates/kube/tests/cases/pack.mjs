// Each call of a test once, and each long value (a target, an environment, a folder layout) once: a line {"value"},
// which a call names as {"$":N}.
import fs from 'node:fs';
import { gzipSync } from 'node:zlib';

const [from, to] = process.argv.slice(2);
const values = new Map();
const shared = (value) => {
  const text = JSON.stringify(value);
  if (text === undefined || text.length < 80) return value;
  if (!values.has(text)) values.set(text, values.size);
  return { $: values.get(text) };
};
const calls = new Set();
for (const text of fs.readFileSync(from, 'utf8').split('\n')) {
  if (text === '') continue;
  const call = JSON.parse(text);
  call.tree = shared(call.tree);
  call.a = call.a.map(shared);
  if (call.r !== undefined) call.r = shared(call.r);
  calls.add(JSON.stringify(call));
}
fs.writeFileSync(to, gzipSync([...[...values.keys()].map((v) => `{"value":${v}}`), ...[...calls].sort(), ''].join('\n'), { level: 9 }));
