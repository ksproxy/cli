// Preloaded into a JavaScript test file: every call it makes to the kind local is written down, with the name of the
// test and the folder it was made in. record.sh runs it.
import fs from 'node:fs';
import path from 'node:path';
import { beforeEach } from 'node:test';
import { pathToFileURL } from 'node:url';

const { KSP_TREE: tree, KSP_OUT: out, TMPDIR: root } = process.env;
const { default: kind } = await import(pathToFileURL(path.join(tree, 'src/kinds/local/index.js')));
const file = path.basename(process.argv.find((a) => a.endsWith('.test.js')) ?? '');
let test = '';
beforeEach((t) => { test = t.name; });

// Every entry below dir: [type, name, the end of a link or the mode of a folder].
function walk(dir, rel, entries) {
  let names;
  try {
    names = fs.readdirSync(dir);
  } catch {
    return entries;
  }
  for (const name of names.sort()) {
    const full = path.join(dir, name);
    const at = rel === '' ? name : `${rel}/${name}`;
    const stat = fs.lstatSync(full);
    if (stat.isSymbolicLink()) entries.push(['l', at, fs.readlinkSync(full)]);
    else if (stat.isDirectory()) {
      entries.push(['d', at, stat.mode & 0o777]);
      walk(full, at, entries);
    } else if (stat.isFile()) entries.push(['f', at, stat.mode & 0o777]);
  }
  return entries;
}

const ENV = /^(KSPROXY_|PATH$|HOME$|LANG$|LC_ALL$|TMPDIR$)/;
const env = (all) => (all === undefined ? undefined : Object.fromEntries(Object.entries(all).filter(([k]) => ENV.test(k))));
const own = (ctx) => (ctx?.env === undefined ? ctx : { ...ctx, env: env(ctx.env) });

const ARGS = {
  decide: ([target, input, e, platform]) => [target, input ?? null, env(e ?? process.env), platform ?? null],
  validate: ([entry, where, ctx]) => [entry, where, { reviewers: ctx.reviewers }],
  agentSection: (a) => a,
  ruleWarnings: (a) => a,
  count: ([t]) => [t],
  record: ([o, ctx]) => [o.target, own(ctx)],
  open: ([t, ctx]) => [t, own(ctx)],
  doctor: ([o, ctx]) => [o.target, own(ctx)],
  forCheck: ([t, ctx]) => [t, own(ctx)],
  command: ([t, decision, ctx]) => [t, decision, own(ctx)],
  state: ([t]) => [t],
  scrubDirs: (a) => a,
  reviewServerCheck: (a) => a,
};

function write(line) {
  fs.appendFileSync(out, `${JSON.stringify(line).replaceAll(root, '@B').replaceAll(tree, '@T')}\n`);
}

for (const [name, shape] of Object.entries(ARGS)) {
  const real = kind[name];
  kind[name] = function wrapped(...args) {
    const line = {
      file, test, f: name, a: shape(args), home: process.env.HOME, tree: walk(root, '', []),
    };
    const done = (key, value) => write({ ...line, [key]: value });
    let result;
    try {
      result = real.apply(this, args);
    } catch (err) {
      done('threw', String(err.message));
      throw err;
    }
    if (result instanceof Promise) result.then((r) => done('r', r), () => {});
    else done('r', result);
    return result;
  };
}
