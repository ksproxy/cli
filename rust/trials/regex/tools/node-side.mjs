// Answers a job file as src/allowlist.js of 0.25.0 does: RegExp(source), RegExp(^(?:source)$), re.test in a context of
// its own under 100 ms. For a match, also the places of its groups. node-side.mjs JOBS RESULTS
// Every 500 patterns (EACH) get a fresh process, as a start of ksproxy is one.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import vm from 'node:vm';
import { readJobs } from './shared.mjs';

const [jobs, results, start] = process.argv.slice(2);
const timeout = 100;
const EACH = Number(process.env.EACH ?? 500);
const blocks = readJobs(jobs);
if (start === undefined) {
  const count = blocks.reduce((n, [patterns]) => n + patterns.length, 0);
  fs.writeFileSync(results, '');
  for (let from = 0; from < count; from += EACH) {
    const { status } = spawnSync(process.execPath, [process.argv[1], jobs, results, String(from)], { stdio: 'inherit' });
    if (status !== 0) throw new Error(`the part from ${from} ended with ${status}`);
  }
  process.exit(0);
}
const [NO, SLOW, SKIPPED, NONE, UNKNOWN, MATCH] = [0, 1, 2, 3, 5, 16];
const MOST_SLOW = 6;
const context = vm.createContext({ re: null, text: '', texts: null });
const all = new vm.Script('texts.map((t) => re.test(t))');
const one = new vm.Script('re.test(text)');
const places = new vm.Script('(() => { const m = re.exec(text); return JSON.stringify(m.indices); })()');
const allPlaces = new vm.Script('JSON.stringify(texts.map((t) => re.exec(t).indices))');
const run = (script) => { try { return script.runInContext(context, { timeout }); } catch { return null; } };

function hash(indices) {
  let h = 0x811c9dc5;
  for (const place of indices) {
    for (const value of place ?? [0xffffffff, 0xffffffff]) {
      h = Math.imul(h ^ value, 0x01000193) >>> 0;
      h = (h ^ (h >>> 15)) >>> 0;
    }
  }
  return (h | MATCH) >>> 0;
}

const out = [];
let index = -1;
for (const [patterns, texts] of blocks) {
  for (const source of patterns) {
    index += 1;
    if (index < Number(start) || index >= Number(start) + EACH) continue;
    const answers = Buffer.alloc(texts.length * 4);
    const set = (i, value) => answers.writeUInt32LE(value, i * 4);
    let re = null;
    let withPlaces = null;
    try {
      RegExp(source);
      re = RegExp(`^(?:${source})$`);
      withPlaces = RegExp(`^(?:${source})$`, 'd');
    } catch {}
    out.push(Buffer.from([re === null ? 0 : 1]), answers);
    if (re === null) { texts.forEach((_, i) => set(i, NONE)); continue; }
    context.re = re;
    context.texts = texts;
    let found = run(all);
    if (found === null) {
      let slow = 0;
      found = texts.map((text) => {
        if (slow === MOST_SLOW) return SKIPPED;
        context.text = text;
        const answer = run(one);
        if (answer === null) slow += 1;
        return answer;
      });
    }
    const matched = [];
    for (let i = 0; i < texts.length; i += 1) {
      const answer = found[i];
      if (answer === true) matched.push(i);
      else set(i, answer === null ? SLOW : answer === SKIPPED ? SKIPPED : NO);
    }
    if (matched.length === 0) continue;
    context.re = withPlaces;
    context.texts = matched.map((i) => texts[i]);
    const list = run(allPlaces);
    if (list !== null) JSON.parse(list).forEach((indices, k) => set(matched[k], hash(indices)));
    else for (const i of matched) { context.text = texts[i]; const p = run(places); set(i, p === null ? UNKNOWN : hash(JSON.parse(p))); }
  }
}
fs.appendFileSync(results, Buffer.concat(out));
