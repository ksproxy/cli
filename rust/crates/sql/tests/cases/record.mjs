// Records the calls of the tests of the Node version to the modules of this part. record.sh runs it three ways:
// `wrap` in the copy of the tree, as a preload of each test file, and `pack` at the end.
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import { pathToFileURL } from 'node:url';

export const MODULES = ['kinds/engines/sql', 'kinds/engines/sql-connection', 'kinds/engines/sql-service', 'kinds/postgres/index', 'kinds/mysql/index', 'kinds/sqlite/index'];

// The methods of a kind that are recorded, and the arguments that are kept of each: open, perform and doctor run
// programs and have tests of their own.
const first = (a) => [a[0]];
// The paths of a sqlite target that are links, or lie behind one, each with its real path: the replay makes them again.
function links(t) {
  const found = [];
  for (const p of [t.file, ...(Array.isArray(t.protected) ? t.protected : [])]) {
    if (typeof p !== 'string') continue;
    try {
      const real = fs.realpathSync(p);
      if (real !== p) found.push([p, real]);
    } catch {
      try {
        if (fs.lstatSync(p).isSymbolicLink()) found.push([p, null]);
      } catch {
        // No such file.
      }
    }
  }
  return found;
}
// The variables that a decision reads.
const own = (env) => Object.fromEntries(Object.entries(env ?? {}).filter(([name]) => /^(KSPROXY_(STATE|CONFIG)_DIR|HOME)$/.test(name)));
const METHODS = {
  decide: ([t, input, env]) => (t.kind === 'sqlite' ? [t, input ?? null, own(env ?? process.env), links(t)] : [t, input ?? null]),
  validate: ([entry, where, ctx]) => [entry, where, { reviewers: ctx.reviewers }],
  record: ([o, ctx]) => [{ kind: o.kind, target: o.target, program: o.program, ...(o.family === undefined ? {} : { family: o.family }), ...(o.server === undefined ? {} : { server: o.server }), ...(o.tunnel === undefined ? {} : { tunnel: true }) }, {
    reviewed: ctx?.reviewed === true,
    ...(o.kind === 'sqlite' ? { env: own(ctx?.env), secretFiles: ctx?.secretFiles ?? [] } : {}),
  }],
  forCheck: ([t, c]) => [t, { env: own(c.env), secretFiles: c.secretFiles, secretFilesProblem: c.secretFilesProblem ?? null, route: c.route ?? null }],
  downMessage: ([t, state]) => [t, state],
  openingMessage: ([t, ctx]) => (ctx?.extraCaBundle ? [t, ctx.extraCaBundle] : [t]),
  agentSection: first,
  ruleWarnings: first,
  secrets: first,
  shownSecrets: first,
  tunnelChecksCertificate: first,
  tunnelProblem: first,
  wordPlaces: first,
  tunnelTo: (a) => [a[0], a[1] ?? {}],
  hiddenForms: (a) => [a[0], a[1]],
  valueProblem: ([t, s, o]) => [t, s, { tunnel: o?.tunnel === true }],
};

const [command, from, to] = process.argv.slice(2);

async function wrap() {
  for (const name of MODULES) {
    const file = `src/${name}.js`;
    const real = `./${path.basename(name)}.real.js`;
    const exported = await import(pathToFileURL(path.resolve(file)));
    fs.renameSync(file, path.join(path.dirname(file), real));
    const lines = [
      `import * as real from '${real}';`,
      `export * from '${real}';`,
      'const { wrapped, methods } = globalThis.ksRecord ?? { wrapped: (m, f, fn) => fn, methods: () => {} };',
    ];
    if (exported.default !== undefined) {
      lines.push(`import kind from '${real}';`, `methods('${name}', kind);`, 'export default kind;');
    }
    for (const [f, value] of Object.entries(exported)) {
      if (typeof value === 'function' && f !== 'default' && !/^[A-Z]/.test(f)) {
        lines.push(`export const ${f} = wrapped('${name}', '${f}', real.${f});`);
      }
    }
    fs.writeFileSync(file, `${lines.join('\n')}\n`);
  }
}

function pack(dir, out) {
  const calls = new Map();
  const perTest = new Map();
  for (const file of fs.readdirSync(dir).sort()) {
    for (const text of fs.readFileSync(path.join(dir, file), 'utf8').split('\n')) {
      if (text === '') continue;
      const { m, t, line } = JSON.parse(text);
      const key = JSON.stringify([m, line]);
      const test = `${file.replace('.jsonl', '')}\t${t}`;
      if (!calls.has(key)) calls.set(key, { m, line });
      const seen = perTest.get(test) ?? new Map();
      seen.set(key, m);
      perTest.set(test, seen);
    }
  }
  // Every call once, each module in a file of its own, and for each test how many different calls it made.
  for (const name of MODULES) {
    const lines = [...calls.values()].filter((c) => c.m === name).map((c) => c.line);
    const base = name.replaceAll('/', '.');
    fs.writeFileSync(path.join(out, `${base}.jsonl.gz`), zlib.gzipSync(`${lines.join('\n')}\n`, { level: 9 }));
    console.log(base, lines.length, 'calls');
  }
  const counts = [...perTest].map(([test, seen]) => `${test}\t${seen.size}`);
  fs.writeFileSync(path.join(out, 'tests.tsv'), `${counts.sort().join('\n')}\n`);
}

if (command === 'wrap') await wrap();
else if (command === 'pack') pack(from, to);
else {
  const { beforeEach } = await import('node:test');
  const { KSP_OUT: out, KSP_WORK: work } = process.env;
  let test = '';
  beforeEach((t) => { test = t.name; });
  const seen = new Set();
  // A table of the tests can call a matcher millions of times: the first calls of each function in each test are kept.
  const counts = new Map();
  const most = 600;
  // A value that JSON holds as it is.
  const plain = (value) => value === undefined || (typeof value !== 'function' && typeof value !== 'symbol'
    && (value === null || typeof value !== 'object'
      || (Array.isArray(value) ? value.every(plain) : Object.getPrototypeOf(value) === Object.prototype && Object.values(value).every(plain))));
  const write = (m, f, args, answer) => {
    // The folders that the tests make get a new name each time.
    const temp = /\/tmp\/(ksp-guard|ks[a-z-]*)-[A-Za-z0-9]{6}/g;
    const text = (value) => JSON.stringify(value)?.replaceAll(work, '@T').replace(temp, '/tmp/$1-tmp');
    const line = JSON.stringify([f, args.map(text), text(answer)]);
    const key = `${test}\n${m}\n${line}`;
    if (seen.has(key) || line.length > 100_000) return;
    seen.add(key);
    const of = `${test}\n${m}\n${f}`;
    const count = (counts.get(of) ?? 0) + 1;
    counts.set(of, count);
    if (count > most) return;
    fs.appendFileSync(out, `${JSON.stringify({ m, t: test, line })}\n`);
  };
  // A method of a kind: the call is written with the arguments that METHODS keeps of it.
  const method = (m, f, fn, shape) => function recorded(...args) {
    const done = (answer, name) => {
      let kept;
      try {
        kept = shape(args);
      } catch {
        return;
      }
      if (kept.every(plain) && !kept.includes(undefined)) write(m, name, kept, answer);
    };
    try {
      const r = fn.apply(this, args);
      done(r === undefined ? {} : { r }, r?.trace === undefined ? f : 'markedDecide');
      return r;
    } catch (err) {
      done({ e: err.message }, f);
      throw err;
    }
  };
  globalThis.ksRecord = {
    methods: (m, kind) => {
      for (const [f, shape] of Object.entries(METHODS)) {
        if (typeof kind[f] === 'function') kind[f] = method(m, f, kind[f], shape);
      }
    },
    wrapped: (m, f, fn) => function recorded(...args) {
      if (!args.every(plain) || args.includes(undefined)) return fn.apply(this, args);
      const kept = f === 'fileProblem' ? [...args, links({ file: args[0], protected: args[1] })] : args;
      try {
        const r = fn.apply(this, args);
        write(m, f, kept, { r });
        return r;
      } catch (err) {
        write(m, f, kept, { e: [err.message, err.short ?? null, err.at ?? null] });
        throw err;
      }
    },
  };
}
