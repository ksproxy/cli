// Calls each recorded function again in a fresh process, and keeps the pairs that give the same answer; the others
// depend on files, time or state. Usage: replay.mjs TREE RECORDED-DIR OUT-DIR
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { gzipSync } from 'node:zlib';

const { enc, errorOf } = globalThis.ksproxyRecord;
const [tree, from, to] = process.argv.slice(2);
// Half of a surrogate pair: JavaScript text can hold it, Rust text cannot.
const HALF = /(?<!\\)(?:\\\\)*\\ud[89a-f]/;

const OF_TYPE = {
  undefined: () => undefined,
  number: (v) => Number(v.v),
  bigint: (v) => BigInt(v.v),
  bytes: (v) => Buffer.from(v.v, 'base64'),
  regex: (v) => new RegExp(v.v, v.f),
  map: (v) => new Map(v.v.map(dec)),
  set: (v) => new Set(v.v.map(dec)),
};

function dec(v) {
  if (v === null || typeof v !== 'object') return v;
  if (Array.isArray(v)) return v.map(dec);
  if (typeof v.$ === 'string' && Object.hasOwn(OF_TYPE, v.$)) return OF_TYPE[v.$](v);
  return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, dec(x)]));
}

const modules = new Map(); // src file -> its lines, each once
const report = {}; // `${file} ${function}` -> how many pairs were kept, dropped, and why others were not recorded
const entry = (m, f) => (report[`${m} ${f}`] ??= { kept: 0, dropped: 0, notRecorded: [] });
const half = [];
for (const file of fs.readdirSync(from)) {
  for (const line of fs.readFileSync(path.join(from, file), 'utf8').split('\n').filter(Boolean)) {
    const { m, f, skip } = JSON.parse(line);
    const e = entry(m, f);
    if (skip) { if (!e.notRecorded.includes(skip)) e.notRecorded.push(skip); continue; }
    if (HALF.test(line)) { if (!half.includes(line)) half.push(line); continue; }
    if (!modules.has(m)) modules.set(m, new Set());
    modules.get(m).add(line);
  }
}

fs.mkdirSync(to, { recursive: true });
for (const [m, lines] of [...modules].sort()) {
  const module = await import(pathToFileURL(path.join(tree, 'src', m)).href);
  const keep = [];
  for (const line of lines) {
    const { f, a, r, e } = JSON.parse(line);
    let got;
    // "default.decide" is a method: it is called on the object that holds it.
    const names = f.split('.');
    const last = names.pop();
    const holder = names.reduce((object, key) => object[key], module);
    try { got = { r: enc(holder[last](...dec(a))) }; } catch (err) { got = { e: errorOf(err) }; }
    const same = JSON.stringify(got) === JSON.stringify(e === undefined ? { r } : { e });
    if (same) keep.push(line);
    entry(m, f)[same ? 'kept' : 'dropped'] += 1;
  }
  const name = `${m.replaceAll('/', '.').replace(/\.js$/, '')}.jsonl.gz`;
  if (keep.length > 0) fs.writeFileSync(path.join(to, name), gzipSync(`${keep.sort().join('\n')}\n`, { level: 9 }));
}
fs.writeFileSync(path.join(to, 'REPORT.json'), `${JSON.stringify({ report, half }, null, 1)}\n`);
const all = Object.values(report);
const sum = (key) => all.reduce((n, e) => n + e[key], 0);
console.log(`functions with answers ${all.filter((e) => e.kept > 0).length} of ${all.length} called, kept ${sum('kept')}, dropped ${sum('dropped')}, half ${half.length}`);
process.exit(0);
