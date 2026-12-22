// Makes each pattern of a job file that gives different answers as small as it can. shrink.mjs JOBS RUST-PROGRAM [MOST]
import { spawnSync } from 'node:child_process';
import vm from 'node:vm';
import { readJobs } from './shared.mjs';

const [jobs, program, most = '1000'] = process.argv.slice(2);
const context = vm.createContext({ re: null, text: '' });
const scriptOnce = new vm.Script('(() => { const m = re.exec(text); return m === null ? "None" : JSON.stringify(m.indices); })()');
function node(p, t) {
  try { RegExp(p); context.re = RegExp(`^(?:${p})$`, 'd'); } catch { return 'no'; }
  context.text = t;
  try { return scriptOnce.runInContext(context, { timeout: 100 }); } catch { return 'slow'; }
}
function rust(p, t) {
  if (/\0/.test(p + t) || /[\ud800-\udfff]/.test((p + t).replace(/[\ud800-\udbff][\udc00-\udfff]/g, ''))) return 'skip';
  const { stdout, error } = spawnSync(program, ['one', p, t], { timeout: 100, encoding: 'utf8' });
  if (error) return 'slow';
  if (stdout.startsWith('does not')) return 'no';
  return stdout.startsWith('None') ? 'None' : JSON.stringify([...stdout.matchAll(/Some\((\d+)\.\.(\d+)\)|(None)/g)].map(([, a, b]) => (a === undefined ? null : [Number(a), Number(b)])));
}
const kind = (p, t) => {
  const b = rust(p, t);
  if (b === 'skip') return null;
  const a = node(p, t);
  if (a === b) return null;
  const word = (x) => (x.startsWith('[') ? 'match' : x);
  return `${word(a)}/${word(b)}`;
};
let runs = 0;
for (const [[p0], [t0]] of readJobs(jobs)) {
  let [p, t] = [p0, t0];
  const wanted = kind(p, t);
  if (wanted === null || runs >= Number(most)) continue;
  runs += 1;
  for (let changed = true; changed;) {
    changed = false;
    for (const of of ['p', 't']) {
      for (let size = Math.max(1, (of === 'p' ? p : t).length >> 1); size > 0; size >>= 1) {
        for (let at = 0; at + size <= (of === 'p' ? p : t).length;) {
          const cut = (s) => s.slice(0, at) + s.slice(at + size);
          const [q, u] = of === 'p' ? [cut(p), t] : [p, cut(t)];
          if (kind(q, u) === wanted) { [p, t] = [q, u]; changed = true; } else at += 1;
        }
      }
    }
    // A pair of brackets that is not needed.
    for (let i = 0; i < p.length; i += 1) for (let j = p.length - 1; j > i && p[i] === '('; j -= 1) {
      if (p[j] !== ')') continue;
      const q = p.slice(0, i) + p.slice(i + 1, j) + p.slice(j + 1);
      const v = q.replace(/^((?:.|\n){0,}?)\?[a-z:<=!-]*?[:=!]/, '$1');
      for (const w of [q, v]) if (w.length < p.length && kind(w, t) === wanted) { p = w; changed = true; break; }
    }
  }
  console.log(`${wanted}  ${JSON.stringify(p)}  ${JSON.stringify(t)}  Node ${node(p, t).slice(0, 60)}  Rust ${rust(p, t).slice(0, 60)}`);
}
