// Records what each exported function of src/ gets and gives while the tests call it: one line of JSON for each call,
// in REC_OUT. Calls inside src/ are not recorded. Loaded with --import; the tests run as before.
import { registerHooks } from 'node:module';
import fs from 'node:fs';
import { pathToFileURL } from 'node:url';

const SRC = pathToFileURL(`${process.env.REC_TREE}/src/`).href;
const FILE = `${process.env.REC_OUT}/${process.pid}.jsonl`;
const MOST_CALLS = 3000; // of one function in one test file
const MOST_CHARS = 65536; // of one line
const seen = new Set();
const calls = {};
let lines = [];

// A value as JSON; { "$": type } stands for what JSON has no form for. Throws for a function, a stream and the like.
function enc(v, depth = 0) {
  if (depth > 40) throw new Error('too deep');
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
  if (seen.has(line) || line.length > MOST_CHARS) return;
  calls[m + f] = (calls[m + f] ?? 0) + 1;
  if (calls[m + f] > MOST_CALLS) return;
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
      let out;
      try { out = Reflect.apply(target, self, args); } catch (e) { note(m, f, { a, e: errorOf(e) }); throw e; }
      if (out instanceof Promise) { note(m, f, { skip: 'async' }); return out; }
      try { note(m, f, { a, r: enc(out) }); } catch { note(m, f, { skip: 'result' }); }
      return out;
    },
  });
}

globalThis.ksproxyRecord = { enc, errorOf, recorded };
process.on('exit', flush);

if (process.env.REC_TREE) registerHooks({
  resolve(name, context, next) {
    const found = next(name, context);
    const from = context.parentURL ?? '';
    const own = found.url.startsWith(SRC) && found.url.endsWith('.js') && !found.url.includes('/web/page/');
    return own && !from.startsWith(SRC) ? { ...found, url: `${found.url}?rec` } : found;
  },
  load(url, context, next) {
    if (!url.endsWith('?rec')) return next(url, context);
    const real = url.slice(0, -4);
    const text = fs.readFileSync(new URL(real), 'utf8');
    const m = JSON.stringify(real.slice(SRC.length));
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
