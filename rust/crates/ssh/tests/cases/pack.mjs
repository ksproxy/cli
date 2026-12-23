// Each call of a test once, and each long value once: a line {"value"}, which a call names as {"$n":N}. Writes
// OUT-1.jsonl.gz and so on, each a whole file of its own and under 1 MB.
import fs from 'node:fs';
import { gzipSync } from 'node:zlib';

const [out, most, ...from] = process.argv.slice(2);
const HALF = /(?<!\\)(?:\\\\)*\\ud[89a-f]/;
const calls = [...new Set(from.flatMap((file) => fs.readFileSync(file, 'utf8').split('\n')))].filter((c) => c !== '' && !HALF.test(c)).sort();
const parts = Math.ceil(calls.length / Number(most));
for (let part = 0; part < parts; part += 1) {
  const values = new Map();
  const shared = (value) => {
    const text = JSON.stringify(value);
    if (text === undefined || text.length < 80) return value;
    if (!values.has(text)) values.set(text, values.size);
    return { $n: values.get(text) };
  };
  const lines = calls.slice(part * Number(most), (part + 1) * Number(most)).map((text) => {
    const call = JSON.parse(text);
    call.a = call.a.map(shared);
    if (call.r !== undefined) call.r = shared(call.r);
    return JSON.stringify(call);
  });
  const all = [...[...values.keys()].map((v) => `{"value":${v}}`), ...lines, ''].join('\n');
  const packed = gzipSync(all, { level: 9 });
  if (packed.length > 1000000) throw new Error('over 1 MB: take fewer calls for a file');
  fs.writeFileSync(`${out}-${part + 1}.jsonl.gz`, packed);
}
console.log(`${calls.length} calls, ${parts} files`);
