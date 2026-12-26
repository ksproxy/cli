// Calls each recorded function again in a fresh process, and keeps the pairs that give the same answer; the others
// depend on files, time or state. An answer that only comes while the rule tester marks is kept with "marked": true.
// Usage: replay.mjs TREE RECORDED-DIR OUT-DIR
//        replay.mjs --again TREE ANSWERS-DIR   the kept lines once more, in another process: with a clock 400 days
//                                              ahead; the caller gives another user, home and /tmp (record.sh)
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { gunzipSync, gzipSync } from 'node:zlib';

const { enc, errorOf, nameOf } = globalThis.ksproxyRecord;
const again = process.argv[2] === '--again';
const [tree, from, to = from] = process.argv.slice(again ? 3 : 2);
// Half of a surrogate pair: JavaScript text can hold it, Rust text cannot.
const HALF = /(?<!\\)(?:\\\\)*\\ud[89a-f]/;
// Functions that have far more kept lines than a port needs: only this many, spread evenly over the sorted lines.
const SAMPLE = { 'web/tally.js feedTally': 300 };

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

// The file of src/ whose answers are named m: the reverse of nameOf in record.mjs.
const scripts = fs.readdirSync(path.join(tree, 'src'), { recursive: true }).filter((rel) => rel.endsWith('.js'));
const places = new Map(scripts.filter((rel) => !rel.startsWith(`web${path.sep}page${path.sep}`)).map((rel) => [nameOf(rel), rel]));
const load = (m) => import(pathToFileURL(path.join(tree, 'src', places.get(m) ?? m)).href);
const marking = places.has('allowlist.js') ? (await load('allowlist.js')).marked : undefined;

// Whether the call of this line gives its answer, and leaves its arguments as they were left, when run through wrap.
function holds(module, { f, a, r, e, after }, wrap) {
  // "default.decide" is a method: it is called on the object that holds it.
  const names = f.split('.');
  const last = names.pop();
  const holder = names.reduce((object, key) => object[key], module);
  const args = dec(a);
  let got;
  try { got = { r: enc(wrap(() => holder[last](...args))) }; } catch (err) { got = { e: errorOf(err) }; }
  if (JSON.stringify(got) !== JSON.stringify(e === undefined ? { r } : { e })) return false;
  try { return JSON.stringify(enc(args)) === JSON.stringify(after ?? a); } catch { return false; }
}

// The line as it is kept, or null.
function check(module, line) {
  const pair = JSON.parse(line);
  if (!pair.marked && holds(module, pair, (work) => work())) return line;
  if (marking && holds(module, pair, marking)) return pair.marked ? line : JSON.stringify({ ...pair, marked: true });
  return null;
}

const fileOf = (m) => `${m.replaceAll('/', '.').replace(/\.js$/, '')}.jsonl.gz`;
const write = (file, lines) => {
  if (lines.length > 0) fs.writeFileSync(file, gzipSync(`${lines.sort().join('\n')}\n`, { level: 9 }));
  else fs.rmSync(file, { force: true });
};
const save = (report, half) => fs.writeFileSync(path.join(to, 'REPORT.json'), `${JSON.stringify({ report, half }, null, 1)}\n`);

function summary(report, half) {
  const all = Object.values(report);
  const sum = (key) => all.reduce((n, e) => n + (e[key] ?? 0), 0);
  console.log(`functions with answers ${all.filter((e) => e.kept > 0).length} of ${all.length} called, kept ${sum('kept')}, dropped ${sum('dropped')}, half ${half.length}`);
}

async function first() {
  const modules = new Map(); // src file -> its lines, each once
  const report = {}; // `${file} ${function}` -> how many pairs were kept, dropped, and why others were not recorded
  const entry = (m, f) => (report[`${m} ${f}`] ??= { kept: 0, dropped: 0, notRecorded: [] });
  const half = [];
  for (const file of fs.readdirSync(from)) {
    for (const line of fs.readFileSync(path.join(from, file), 'utf8').split('\n').filter(Boolean)) {
      const { m, f, skip, count } = JSON.parse(line);
      const e = entry(m, f);
      if (count !== undefined) { e[skip] = (e[skip] ?? 0) + count; continue; }
      if (skip) { if (!e.notRecorded.includes(skip)) e.notRecorded.push(skip); continue; }
      if (HALF.test(line)) { if (!half.includes(line)) half.push(line); continue; }
      if (!modules.has(m)) modules.set(m, new Set());
      modules.get(m).add(line);
    }
  }

  fs.mkdirSync(to, { recursive: true });
  for (const [m, lines] of [...modules].sort()) {
    const module = await load(m);
    const keep = new Map(); // function -> its kept lines
    for (const line of lines) {
      const { f } = JSON.parse(line);
      const kept = check(module, line);
      if (kept === null) { entry(m, f).dropped += 1; continue; }
      if (!keep.has(f)) keep.set(f, []);
      keep.get(f).push(kept);
    }
    for (const [f, all] of keep) {
      const most = SAMPLE[`${m} ${f}`];
      if (most !== undefined && all.length > most) {
        all.sort();
        entry(m, f).sampledOut = all.length - most;
        keep.set(f, Array.from({ length: most }, (_, i) => all[Math.floor((i * all.length) / most)]));
      }
      entry(m, f).kept = keep.get(f).length;
    }
    write(path.join(to, fileOf(m)), [...keep.values()].flat());
  }
  save(report, half);
  summary(report, half);
}

async function second() {
  // What depends on the date of the recording must not hold.
  const Real = Date;
  const ahead = () => Real.now() + 400 * 86400000;
  globalThis.Date = class extends Real {
    constructor(...args) { if (args.length === 0) super(ahead()); else super(...args); }
    static now() { return ahead(); }
    static [Symbol.hasInstance](x) { return x instanceof Real; }
  };
  const { report, half } = JSON.parse(fs.readFileSync(path.join(from, 'REPORT.json'), 'utf8'));
  for (const file of fs.readdirSync(from).filter((name) => name.endsWith('.jsonl.gz')).sort()) {
    const lines = gunzipSync(fs.readFileSync(path.join(from, file))).toString().split('\n').filter(Boolean);
    const module = await load(JSON.parse(lines[0]).m);
    write(path.join(from, file), lines.filter((line) => {
      if (check(module, line) === line) return true;
      const { m, f } = JSON.parse(line);
      const e = report[`${m} ${f}`];
      e.kept -= 1;
      e.dropped += 1;
      e.droppedElsewhere = (e.droppedElsewhere ?? 0) + 1;
      return false;
    }));
  }
  save(report, half);
  summary(report, half);
}

await (again ? second() : first());
process.exit(0);
