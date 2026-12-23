// Each call once, and each long value once: a line {"value"}, which a call names as {"$":N}.
import fs from 'node:fs';
import zlib from 'node:zlib';

const [from, to] = process.argv.slice(2);
const values = new Map();
const shared = (value) => {
  const text = JSON.stringify(value);
  if (text === undefined || text.length < 80) return value;
  if (!values.has(text)) values.set(text, values.size);
  return { $: values.get(text) };
};
const calls = new Set();
const seen = new Set();
for (const text of fs.readFileSync(from, 'utf8').split('\n')) {
  if (text === '') continue;
  const call = JSON.parse(text);
  // One of the same call and answer is enough, whichever test made it.
  const key = JSON.stringify([call.f, call.a, call.r, call.threw]);
  const first = !seen.has(key);
  seen.add(key);
  if (!first) continue;
  if (call.tree !== undefined) call.tree = shared(call.tree);
  call.a = call.a.map(shared);
  if (call.r !== undefined) call.r = shared(call.r);
  calls.add(JSON.stringify(call));
}
const data = [...[...values.keys()].map((v) => `{"value":${v}}`), ...calls, ''].join('\n');
fs.writeFileSync(to, zlib.gzipSync(data, { level: 9 }));
