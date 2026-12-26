// Records what each exported function of src/ gets and gives while the tests call it: one line of JSON for each call,
// in REC_OUT. Calls inside src/ are not recorded, but for the methods of the default export of each kind, which are
// recorded from everywhere, as "default.decide". Loaded with --import; the tests run as before.
import { registerHooks } from 'node:module';
import fs from 'node:fs';
import { pathToFileURL } from 'node:url';

const SRC = pathToFileURL(`${process.env.REC_TREE}/src/`).href;
const FILE = `${process.env.REC_OUT}/${process.pid}.jsonl`;
const MOST_CALLS = 3000; // of one function in one test file
const MOST_NEW = 200000; // calls past MOST_CALLS that are kept because their answer is a new one
const MOST_CHARS = 1 << 19; // of one line: above the limit of 64 KiB that ksproxy itself has
const MOST_DEPTH = 100; // above the limit of 64 levels of ksproxy, and below the 128 that a reader of JSON may have
// The answers of a file are named by the place it had before src/ was grouped into folders, so that they keep their
// names (the `check` calls of the Rust tests use them): log/audit.js is audit.js, start/screen/x.js is start-screen/x.js.
const FOLDERS = /^(cli|inventory|rules|secrets|server|start|log|ports)\//;
const nameOf = (rel) => (rel === 'kinds/icons.js' ? 'icons.js'
  : rel.startsWith('start/screen/') ? `start-screen/${rel.slice('start/screen/'.length)}` : rel.replace(FOLDERS, ''));
const seen = new Set();
const functions = new Map(); // m and f -> what was written and what was left out
let lines = [];

// A value as JSON; { "$": type } stands for what JSON has no form for. Throws for a function, a stream and the like.
function enc(v, depth = 0) {
  if (depth > MOST_DEPTH) throw new Error('too deep');
  if (v === null || typeof v === 'string' || typeof v === 'boolean') return v;
  if (v === undefined) return { $: 'undefined' };
  if (typeof v === 'number') return Number.isFinite(v) && !Object.is(v, -0) ? v : { $: 'number', v: String(v) };
  if (typeof v === 'bigint') return { $: 'bigint', v: String(v) };
  if (typeof v !== 'object') throw new Error('no data');
  if (Buffer.isBuffer(v)) return { $: 'bytes', v: v.toString('base64') };
  if (v instanceof RegExp) return { $: 'regex', v: v.source, f: v.flags };
  if (v instanceof Map) return { $: 'map', v: [...v].map((x) => enc(x, depth + 1)) };
  if (v instanceof Set) return { $: 'set', v: [...v].map((x) => enc(x, depth + 1)) };
  if (Array.isArray(v)) return Array.from(v, (x) => enc(x, depth + 1));
  const proto = Object.getPrototypeOf(v);
  if (proto !== Object.prototype && proto !== null) throw new Error('no data');
  return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, enc(x, depth + 1)]));
}

function flush() {
  if (lines.length > 0) fs.appendFileSync(FILE, lines.join(''));
  lines = [];
}

function note(m, f, what) {
  const line = `${JSON.stringify({ m, f, ...what })}\n`;
  if (seen.has(line)) return;
  const key = `${m} ${f}`;
  if (!functions.has(key)) functions.set(key, { m, f, written: 0, more: 0, overLimit: 0, tooLong: 0, answers: new Set() });
  const fn = functions.get(key);
  if (line.length > MOST_CHARS) { fn.tooLong += 1; return; }
  const answer = what.skip ? undefined : JSON.stringify([what.r, what.e]);
  if (fn.written < MOST_CALLS) fn.written += 1;
  else if (answer !== undefined && !fn.answers.has(answer) && fn.more < MOST_NEW) fn.more += 1;
  else { fn.overLimit += 1; return; }
  if (answer !== undefined) fn.answers.add(answer);
  seen.add(line);
  lines.push(line);
  if (lines.length > 500) flush();
}

export const errorOf = (e) => ({ name: e?.name, message: e?.message, short: e?.short });

function recorded(m, f, fn) {
  if (typeof fn !== 'function' || /^class\b/.test(Function.prototype.toString.call(fn))) return fn;
  return new Proxy(fn, {
    apply(target, self, args) {
      let a;
      try { a = enc(args); } catch { note(m, f, { skip: 'args' }); return Reflect.apply(target, self, args); }
      // The arguments as the call left them, when it changed them.
      const write = (answer) => {
        let after;
        try { after = enc(args); } catch { note(m, f, { skip: 'args' }); return; }
        note(m, f, { a, ...answer, ...(JSON.stringify(after) === JSON.stringify(a) ? {} : { after }) });
      };
      let out;
      try { out = Reflect.apply(target, self, args); } catch (e) { write({ e: errorOf(e) }); throw e; }
      if (out instanceof Promise) { note(m, f, { skip: 'async' }); return out; }
      let r;
      try { r = enc(out); } catch { note(m, f, { skip: 'result' }); return out; }
      write({ r });
      return out;
    },
  });
}

const unwrapped = new WeakMap(); // a recorded method -> the function of src/

// Puts the recorded function in the place of each method, on the object itself, so that the default export, KINDS and
// kindByKey stay one object. A method that another kind has recorded already is recorded under its own name.
function patch(m, object, name = 'default') {
  for (const [key, { value, writable, get, set }] of Object.entries(Object.getOwnPropertyDescriptors(object))) {
    if (get || set) throw new Error(`cannot record ${m} ${name}.${key}: an accessor`);
    if (typeof value === 'function') {
      const fn = unwrapped.get(value) ?? value;
      const wrapped = recorded(m, `${name}.${key}`, fn);
      if (wrapped === fn) continue;
      if (!writable || Object.isFrozen(object)) throw new Error(`cannot record ${m} ${name}.${key}: it is frozen`);
      unwrapped.set(wrapped, fn);
      object[key] = wrapped;
    } else if (value !== null && typeof value === 'object' && Object.getPrototypeOf(value) === Object.prototype) {
      patch(m, value, `${name}.${key}`);
    }
  }
}

globalThis.ksproxyRecord = { enc, errorOf, recorded, patch, nameOf };
process.on('exit', () => {
  for (const { m, f, overLimit, tooLong } of functions.values()) {
    for (const [skip, count] of Object.entries({ overLimit, tooLong })) {
      if (count > 0) lines.push(`${JSON.stringify({ m, f, skip, count })}\n`);
    }
  }
  flush();
});

if (process.env.REC_TREE) registerHooks({
  resolve(name, context, next) {
    const found = next(name, context);
    const from = context.parentURL ?? '';
    const own = found.url.startsWith(SRC) && found.url.endsWith('.js') && !found.url.includes('/web/page/');
    return own && !from.startsWith(SRC) ? { ...found, url: `${found.url}?rec` } : found;
  },
  load(url, context, next) {
    // The module of a kind patches its own default export when it has run, also when only src/ imports it.
    const kind = url.startsWith(SRC) ? /^kinds\/[^/]+\/index\.js$/.exec(url.slice(SRC.length))?.[0] : undefined;
    if (kind !== undefined) {
      const found = next(url, context);
      const self = `import * as ksproxySelf from ${JSON.stringify(url)};`;
      const call = `globalThis.ksproxyRecord.patch(${JSON.stringify(kind)}, ksproxySelf.default);`;
      return { ...found, source: `${found.source}\n${self}\n${call}\n`, shortCircuit: true };
    }
    if (!url.endsWith('?rec')) return next(url, context);
    const real = url.slice(0, -4);
    const text = fs.readFileSync(new URL(real), 'utf8');
    const m = JSON.stringify(nameOf(real.slice(SRC.length)));
    const names = [...text.matchAll(/^export (?:async )?(?:function\*?|const|let) ([A-Za-z_$][\w$]*)/gm)].map((x) => x[1]);
    const source = [
      `import * as real from ${JSON.stringify(real)};`,
      `export * from ${JSON.stringify(real)};`,
      ...(/^export default /m.test(text) ? ['export default real.default;'] : []),
      ...names.map((f) => `const r_${f} = globalThis.ksproxyRecord.recorded(${m}, '${f}', real.${f}); export { r_${f} as ${f} };`),
    ].join('\n');
    return { format: 'module', source, shortCircuit: true };
  },
});
