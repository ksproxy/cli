// Tests of record.mjs, rename.mjs and replay.mjs on a made-up tree: node --test rust/tools/tools.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { gunzipSync } from 'node:zlib';

const TOOLS = path.dirname(fileURLToPath(import.meta.url));
const RECORD = path.join(TOOLS, 'record.mjs');

function node(args, env = {}) {
  const run = spawnSync(process.execPath, args, { encoding: 'utf8', env: { PATH: process.env.PATH, ...env }, maxBuffer: 1 << 28 });
  assert.equal(run.status, 0, run.stderr || run.stdout);
  return run.stdout;
}

// A tree with the given files, and a test file that calls them; recorded, renamed and replayed.
function world(files, calls) {
  const dir = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'tools-')));
  const at = (...p) => path.join(dir, ...p);
  for (const d of ['tree/src', 'out', 'lines', 'answers']) fs.mkdirSync(at(d), { recursive: true });
  fs.writeFileSync(at('tree/package.json'), '{"type":"module"}');
  for (const [name, text] of Object.entries(files)) {
    fs.mkdirSync(path.dirname(at('tree/src', name)), { recursive: true });
    fs.writeFileSync(at('tree/src', name), text);
  }
  fs.writeFileSync(at('tree/calls.mjs'), calls);
  node(['--import', RECORD, at('tree/calls.mjs')], { REC_TREE: at('tree'), REC_OUT: at('out'), HOME: dir });
  node([path.join(TOOLS, 'rename.mjs'), at('out'), at('lines/all.jsonl')]);
  node(['--import', RECORD, path.join(TOOLS, 'replay.mjs'), at('tree'), at('lines'), at('answers')], { HOME: dir });
  const answers = (module) => {
    const file = at('answers', `${module}.jsonl.gz`);
    if (!fs.existsSync(file)) return [];
    return gunzipSync(fs.readFileSync(file)).toString().split('\n').filter(Boolean).map((l) => JSON.parse(l));
  };
  const report = () => JSON.parse(fs.readFileSync(at('answers/REPORT.json'), 'utf8')).report;
  const again = (env) => node(['--import', RECORD, path.join(TOOLS, 'replay.mjs'), '--again', at('tree'), at('answers')], env);
  return { dir, at, answers, report, again };
}

const MARKING = `
let marking = false;
export function marked(work) { marking = true; try { return work(); } finally { marking = false; } }
export const markedWith = (d, t) => (marking ? { ...d, trace: t() } : d);
`;

test('an answer that only marking gives is kept with marked: true', () => {
  const w = world({
    'rules/allowlist.js': MARKING,
    'm.js': `import { markedWith } from './rules/allowlist.js';\nexport function decide(x) { return markedWith({ x }, () => 'by ' + x); }\n`,
  }, `
    import { marked } from './src/rules/allowlist.js';
    import { decide } from './src/m.js';
    decide(1);
    marked(() => decide(2));
  `);
  assert.deepEqual(w.answers('m'), [
    { m: 'm.js', f: 'decide', a: [1], r: { x: 1 } },
    { m: 'm.js', f: 'decide', a: [2], r: { x: 2, trace: 'by 2' }, marked: true },
  ]);
  w.again({ HOME: w.dir });
  assert.equal(w.answers('m').length, 2);
});

test('a file in a folder of src/ is recorded under the name its answers have', () => {
  const one = (name) => `export function ${name}(x) { return x; }\n`;
  const w = world({ 'log/audit.js': one('a'), 'start/screen/view.js': one('b'), 'start/start.js': one('c'), 'kinds/icons.js': one('d') }, `
    import { a } from './src/log/audit.js';
    import { b } from './src/start/screen/view.js';
    import { c } from './src/start/start.js';
    import { d } from './src/kinds/icons.js';
    a(1); b(2); c(3); d(4);
  `);
  for (const [file, m] of [['audit', 'audit.js'], ['start-screen.view', 'start-screen/view.js'], ['start', 'start.js'], ['icons', 'icons.js']]) {
    assert.deepEqual(w.answers(file).map((line) => line.m), [m], file);
  }
  w.again({ HOME: w.dir });
  assert.equal(w.answers('start-screen.view').length, 1);
});

test('an argument that the call changes is written as it is afterwards too', () => {
  const w = world({
    'm.js': `export function push(list, x) { list.push(x); return list.length; }
export function fail(box) { box.seen = true; throw new Error('no'); }
export function same(list) { return list.length; }\n`,
  }, `
    import { push, same, fail } from './src/m.js';
    push([1], 2);
    same([1]);
    try { fail({}); } catch {}
  `);
  const [failed, pushed, unchanged] = w.answers('m');
  assert.deepEqual(pushed, { m: 'm.js', f: 'push', a: [[1], 2], r: 2, after: [[1, 2], 2] });
  assert.equal(Object.hasOwn(unchanged, 'after'), false);
  assert.deepEqual(failed.after, [{ seen: true }]);
});

test('a line whose arguments end differently in the replay is dropped', () => {
  const w = world({
    'm.js': `export function stamp(box) { box.words = process.argv.length; return 1; }\n`,
  }, `
    import { stamp } from './src/m.js';
    stamp({});
  `);
  assert.equal(w.report()['m.js stamp'].dropped, 1);
});

test('feedTally keeps a sample of 300 lines', () => {
  const w = world({
    'web/tally.js': `export function feedTally(tally, n) { tally.push(n); }\n`,
  }, `
    import { feedTally } from './src/web/tally.js';
    for (let i = 0; i < 400; i += 1) feedTally([], i);
  `);
  assert.equal(w.answers('web.tally').length, 300);
  assert.equal(w.report()['web/tally.js feedTally'].kept, 300);
  assert.equal(w.report()['web/tally.js feedTally'].sampledOut, 100);
});

test('cases past the limits of ksproxy itself are kept: 65 levels, 64 KiB', () => {
  const w = world({
    'm.js': `export function size(v) { return JSON.stringify(v).length; }\n`,
  }, `
    import { size } from './src/m.js';
    let deep = 1;
    for (let i = 0; i < 70; i += 1) deep = [deep];
    size(deep);
    size('x'.repeat(100000));
  `);
  assert.equal(w.answers('m').length, 2);
});

test('calls over the count limit are counted, a new answer is kept past it, and long lines are counted', () => {
  const w = world({
    'm.js': `export function sign(n) { return n < 3500 ? 'no' : null; }
export function length(s) { return s.length; }
export function late(n) { return n < 5000 ? 'refused ' + n : null; }\n`,
  }, `
    import { sign, length, late } from './src/m.js';
    for (let i = 0; i < 4000; i += 1) sign(i);
    for (let i = 0; i <= 5000; i += 1) late(i);
    length('x'.repeat(600000));
  `);
  const report = w.report();
  assert.equal(w.answers('m').filter((l) => l.f === 'sign' && l.r === null).length, 1);
  assert.equal(report['m.js sign'].kept, 3001);
  assert.equal(report['m.js sign'].overLimit, 999);
  assert.equal(report['m.js length'].tooLong, 1);
  assert.equal(w.answers('m').filter((l) => l.f === 'late' && l.r === null).length, 1, 'a new answer after very many new ones');
});

test('the second replay drops what holds only where it was recorded', () => {
  const w = world({
    'm.js': `import fs from 'node:fs';
export function pure(n) { return n + 1; }
export function here(name) { return fs.existsSync(process.env.HOME + '/' + name); }
export function today(n) { return new Date().getFullYear() + n; }\n`,
  }, `
    import fs from 'node:fs';
    import { pure, here, today } from './src/m.js';
    fs.writeFileSync(process.env.HOME + '/mark', '');
    pure(1);
    here('mark');
    today(0);
  `);
  assert.equal(w.answers('m').length, 3);
  const other = fs.mkdtempSync(path.join(os.tmpdir(), 'tools-home-'));
  w.again({ HOME: other });
  assert.deepEqual(w.answers('m').map((l) => l.f), ['pure']);
  assert.deepEqual([w.report()['m.js here'].kept, w.report()['m.js here'].dropped, w.report()['m.js here'].droppedElsewhere], [0, 1, 1]);
  assert.equal(w.report()['m.js today'].droppedElsewhere, 1);
});

test('real port numbers of ksproxy are not renamed', () => {
  const w = world({
    'm.js': `export function url(o) { return o.port; }\n`,
  }, `
    import { url } from './src/m.js';
    url({ port: 27017 });
    url({ proxyPort: 16444, port: 1 });
    url({ port: 45000 });
    url({ port: 1, args: ['--port=33333'] });
  `);
  assert.deepEqual(w.answers('m').filter((l) => !l.a[0].args).map((l) => l.a[0].proxyPort ?? l.a[0].port).sort(), [16444, 27017, 50001]);
  assert.deepEqual(w.answers('m').flatMap((l) => l.a[0].args ?? []), ['--port=40001']);
});
