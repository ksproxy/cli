// Preloaded into a JavaScript test file: every call it makes to the kind KSP_KIND is written down, with the name of the
// test. record.sh runs it.
import fs from 'node:fs';
import path from 'node:path';
import { beforeEach } from 'node:test';
import { pathToFileURL } from 'node:url';

const { KSP_TREE: tree, KSP_KIND: name, KSP_OUT: out, TMPDIR: root } = process.env;
const { default: kind } = await import(pathToFileURL(path.join(tree, `src/kinds/${name}/index.js`)));
const file = path.basename(process.argv.find((a) => a.endsWith('.test.js')) ?? '');
let test = '';
beforeEach((t) => { test = t.name; });

// Every entry below dir: [type, name, the end of a link].
function walk(dir, rel, entries) {
  let names;
  try {
    names = fs.readdirSync(dir);
  } catch {
    return entries;
  }
  for (const entry of names.sort()) {
    const full = path.join(dir, entry);
    const at = rel === '' ? entry : `${rel}/${entry}`;
    const stat = fs.lstatSync(full);
    if (stat.isSymbolicLink()) entries.push(['l', at, fs.readlinkSync(full)]);
    else if (stat.isDirectory()) {
      entries.push(['d', at]);
      walk(full, at, entries);
    } else if (stat.isFile()) {
      // What a small file holds that is no program: a client file of kafka with its passwords.
      const text = name === 'kafka' && (stat.mode & 0o111) === 0 && stat.size < 4096 ? fs.readFileSync(full, 'utf8') : null;
      entries.push(['f', at, stat.mode & 0o777, ...(text === null ? [] : [text])]);
    }
  }
  return entries;
}

const ENV = /^(KSPROXY_|PATH$|HOME$)/;
const env = (all) => Object.fromEntries(Object.entries(all ?? {}).filter(([k]) => ENV.test(k)));
const own = (ctx) => ({ env: env(ctx?.env) });
const entry = ([o]) => [{ target: o?.target, programs: o?.programs, privatePaths: o?.privatePaths }];
const target = ([t]) => [t];
const two = ([t, s]) => [t, s ?? {}];
// What of each call is written: the arguments that decide the answer.
const ARGS = {
  mongodb: {
    decide: ([t, input]) => [t, input ?? null],
    validate: ([e, where, ctx]) => [e, where, { reviewers: ctx.reviewers }],
    agentSection: target,
    openingMessage: target,
    ruleWarnings: target,
    secrets: target,
    checkInput: target,
    hiddenForms: two,
    valueProblem: two,
    tunnelTo: two,
    record: ([o, ctx]) => [{ target: o.target, program: o.program }, { env: {}, reviewed: ctx.reviewed }],
  },
  kafka: {
    decide: ([t, input, e]) => [t, input ?? null, env(e ?? process.env)],
    validate: ([e, where, ctx]) => [e, where, { reviewers: ctx.reviewers }],
    agentSection: target,
    openingMessage: target,
    ruleWarnings: target,
    secrets: target,
    secretFiles: target,
    hiddenNow: entry,
    record: ([o, ctx]) => [{ target: o.target, programs: o.programs }, { env: {}, reviewed: ctx.reviewed }],
    open: ([t, ctx]) => [t, { env: env(ctx.env), secrets: ctx.secrets ?? {} }],
    forCheck: ([t, ctx]) => [t, own(ctx)],
  },
  redis: {
    decide: ([t, input]) => [t, input ?? null],
    validate: ([entry, where, ctx]) => [entry, where, { reviewers: ctx.reviewers }],
    agentSection: target,
    openingMessage: target,
    ruleWarnings: target,
    secrets: target,
    tunnelChecksCertificate: target,
    tunnelTo: two,
    hiddenForms: two,
    userForms: two,
    valueProblem: two,
    record: ([o, ctx]) => [{ target: o.target }, { reviewed: ctx.reviewed }],
    open: ([t, ctx]) => [t, { secrets: ctx.secrets }],
  },
  command: {
    decide: ([t, input, e]) => [t, input ?? null, env(e ?? process.env)],
    validate: ([entry, where, ctx]) => [entry, where, { reviewers: ctx.reviewers }],
    agentSection: target,
    openingMessage: target,
    ruleWarnings: target,
    secrets: target,
    wordPlaces: target,
    hiddenForms: two,
    record: ([o, ctx]) => [{ target: o.target, program: o.program }, { env: {}, reviewed: ctx.reviewed }],
    open: ([t, ctx]) => [t, own(ctx)],
    forCheck: ([t, ctx]) => [t, own(ctx)],
    doctor: ([o, ctx]) => [{ target: o.target }, own(ctx)],
  },
};

function write(line) {
  fs.appendFileSync(out, `${JSON.stringify(line).replaceAll(root, '@B').replaceAll(tree, '@T')}\n`);
}

for (const [fn, shape] of Object.entries(ARGS[name])) {
  const real = kind[fn];
  kind[fn] = function wrapped(...args) {
    const line = { file, test, f: fn, a: shape(args), home: process.env.HOME };
    // The folders that the call can see, for one whose answer depends on them.
    const seen = { command: ['decide', 'open', 'forCheck', 'doctor'], kafka: ['decide', 'open', 'forCheck', 'hiddenNow'] };
    if (seen[name]?.includes(fn)) line.tree = walk(root, '', []);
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
