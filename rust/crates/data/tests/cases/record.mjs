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

const target = ([t]) => [t];
const two = ([t, s]) => [t, s ?? {}];
// What of each call is written: the arguments that decide the answer.
const ARGS = {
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
};

function write(line) {
  fs.appendFileSync(out, `${JSON.stringify(line).replaceAll(root, '@B').replaceAll(tree, '@T')}\n`);
}

for (const [fn, shape] of Object.entries(ARGS[name])) {
  const real = kind[fn];
  kind[fn] = function wrapped(...args) {
    const line = { file, test, f: fn, a: shape(args) };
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
