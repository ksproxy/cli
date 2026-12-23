// Preloaded into a JavaScript test file: every call it makes to the kind ssh is written down, with the name of the test.
// record.sh runs it. `open`, `close`, `doctor`, `state` and `reapStale` start programs: they have tests of their own.
import fs from 'node:fs';
import path from 'node:path';
import { beforeEach } from 'node:test';
import { pathToFileURL } from 'node:url';

const { KSP_TREE: tree, KSP_OUT: out } = process.env;
const { default: kind } = await import(pathToFileURL(path.join(tree, 'src/kinds/ssh/index.js')));
const file = path.basename(process.argv.find((a) => a.endsWith('.test.js')) ?? '');
let test = '';
beforeEach((t) => { test = t.name; });

const ENV = /^(KSPROXY_|PATH$|HOME$|LANG$|LC_ALL$|TMPDIR$|XDG_)/;
const env = (all) => Object.fromEntries(Object.entries(all).filter(([k]) => ENV.test(k)));
const own = (ctx) => (ctx?.env === undefined ? {} : { env: env(ctx.env) });

const ARGS = {
  decide: ([target, input, e]) => [target, input ?? null, env(e ?? process.env)],
  validate: ([entry, where, ctx]) => [entry, where, { reviewers: ctx.reviewers }],
  agentSection: (a) => a,
  ruleWarnings: (a) => a,
  secrets: (a) => a,
  passwordWay: (a) => a,
  secretFiles: (a) => a,
  prepare: ([targets, ctx]) => [targets, own(ctx)],
  openingMessage: (a) => a,
  record: ([o, ctx]) => [o, { reviewed: ctx.reviewed }],
  sessionFiles: ([opened]) => [opened],
  wordPlaces: (a) => a,
  wordsNotForReview: (a) => a,
  command: ([t, decision, ctx]) => [t, decision, { dir: ctx.dir, ...own(ctx) }],
  checkExtra: (a) => a,
};

// The answer as the answer files write it (rust/tools/record.mjs).
function answer(value) {
  if (value === undefined) return { $: 'undefined' };
  return value instanceof Map ? { $: 'map', v: [...value] } : value;
}

function write(line) {
  // The letters that mktemp chose, of the same length, as some answers are about the length of a path.
  fs.appendFileSync(out, `${JSON.stringify(line).replaceAll(/ksp-ssh-record\.\w{6}/g, 'ksp-ssh-record.FOLDER')}\n`);
}

for (const [name, shape] of Object.entries(ARGS)) {
  const real = kind[name];
  kind[name] = function wrapped(...args) {
    const line = { file, test, f: name, a: shape(args), home: process.env.HOME };
    let result;
    try {
      result = real.apply(this, args);
    } catch (err) {
      write({ ...line, threw: String(err.message) });
      throw err;
    }
    write({ ...line, r: answer(result) });
    return result;
  };
}
