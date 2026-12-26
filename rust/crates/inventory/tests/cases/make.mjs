// What Node answers to an inventory, with what its kinds answer on the way: the kinds themselves are not in this part,
// so the Rust test gives those answers back through stand-ins. A call that is not written down fails that test.
//   node make.mjs from raw.jsonl out.jsonl.gz      the inputs that record.mjs wrote
//   node make.mjs targeted out.jsonl.gz            the inputs of targeted.mjs
//   node make.mjs answers out.jsonl.gz             what the kinds answer to the recorded validateInventory calls
//   node make.mjs world COUNT SEED out.jsonl.gz bases.jsonl.gz    folders of several projects (world.mjs)
//   node make.mjs random COUNT SEED out.jsonl.gz bases.jsonl.gz   inputs made from the recorded ones with one change
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';
import readline from 'node:readline';
import { registerHooks } from 'node:module';
import { fileURLToPath } from 'node:url';

const HOME = '/home/ksp-record';
process.env.HOME = HOME;
const here = path.dirname(fileURLToPath(import.meta.url));
const src = path.join(here, '../../../../../src');
// The kinds of the owner are made inside the check of an inventory: each is wrapped as it is made.
registerHooks({
  load(url, context, next) {
    const loaded = next(url, context);
    if (!url.endsWith('/src/kinds/own.js')) return loaded;
    const source = `${String(loaded.source).replace('export function ownKind(', 'function madeKind(')}
export function ownKind(definition) { return globalThis.kspOwnKind(madeKind(definition)); }\n`;
    return { ...loaded, source };
  },
});
const inventory = await import(path.join(src, 'inventory/inventory.js'));
const forwards = await import(path.join(src, 'ports/portforward.js'));
const { KINDS } = await import(path.join(src, 'kinds/index.js'));
const { kindsOf } = await import(path.join(src, 'kinds/own.js'));

// --- what the kinds answer ---
let calls = [];
const written = new Set();
function wrap(kind, name, args, after) {
  const real = kind[name];
  if (typeof real !== 'function') return;
  kind[name] = function wrapped(...given) {
    const line = { k: kind.key, f: name, a: JSON.stringify(args(...given)) };
    const before = after?.before(...given);
    try {
      const result = real.apply(this, given);
      line.r = result === undefined ? null : result;
      return result;
    } catch (err) {
      line.e = String(err.message);
      throw err;
    } finally {
      if (after) line.added = after.added(before, ...given);
      calls.push(JSON.parse(JSON.stringify(line)));
    }
  };
}
const attrs = {};
for (const kind of KINDS) {
  attrs[kind.key] = {
    brokered: kind.brokered === true,
    way: kind.tunnelListener === true ? 'listener' : kind.tunnelRuns === true ? 'runs' : kind.tunnelTo ? 'streams' : 'none',
    sample: kind.sample,
    free: typeof kind.freeSample === 'function',
    secrets: typeof kind.secrets === 'function',
    ports: typeof kind.ports === 'function',
    secretFiles: typeof kind.secretFiles === 'function',
    tunnelProblem: typeof kind.tunnelProblem === 'function',
  };
  wrap(kind, 'validate', (entry, where, ctx) => [entry, where, ctx.reviewers, [...(ctx.seenPorts ?? [])].sort((a, b) => a - b)], {
    before: (entry, where, ctx) => new Set(ctx.seenPorts),
    added: (before, entry, where, ctx) => [...(ctx.seenPorts ?? [])].filter((port) => !before.has(port)),
  });
  wrap(kind, 'freeSample', (taken) => [[...taken].sort((a, b) => a - b)]);
  wrap(kind, 'secrets', (target) => [target]);
  wrap(kind, 'ports', (entries) => [entries]);
  wrap(kind, 'secretFiles', (entries) => [entries]);
  wrap(kind, 'tunnelTo', (target) => [target]);
  wrap(kind, 'tunnelProblem', (target) => [target]);
}

globalThis.kspOwnKind = (kind) => {
  wrap(kind, 'validate', (entry, where, ctx) => [entry, where, ctx.reviewers, [...(ctx.seenPorts ?? [])].sort((a, b) => a - b)], {
    before: (entry, where, ctx) => new Set(ctx.seenPorts),
    added: (before, entry, where, ctx) => [...(ctx.seenPorts ?? [])].filter((port) => !before.has(port)),
  });
  wrap(kind, 'secrets', (target) => [target]);
  return kind;
};

// --- what the inventory answers ---
const work = fs.mkdtempSync(path.join(os.tmpdir(), 'ksp-inv-'));
const file = path.join(work, 'inventory.json');

function outcomeOf(inv) {
  const targets = kindsOf(inv).flatMap((kind) => inv[kind.key].map((t) => [kind.key, t]));
  const list = forwards.forwardsOf(inv);
  const ids = [...targets.map(([kind, t]) => [kind, t.name]), ...list.map((f) => ['portforward', f.name])];
  const old = [...ids, ...Object.keys(inv.reviewers).map((name) => ['reviewer', name])]
    .map(([kind, name]) => [`${kind}:${name}`, inventory.oldFieldWarnings(inv, kind, name)]).filter(([, texts]) => texts.length > 0);
  return {
    inventory: inv,
    routes: ids.map(([kind, name]) => [`${kind}:${name}`, inventory.tunnelRoute(inv, kind, name)]).filter(([, route]) => route !== null),
    forwards: list,
    uses: targets.map(([kind, t]) => [`${kind}:${t.name}`, forwards.forwardOfTarget(inv, kind, t.name)]).filter(([, name]) => name !== null),
    clusters: forwards.newClusters(inv).map((name) => forwards.forwardCluster(inv, name)),
    clusterFiles: forwards.newClusterFiles(inv),
    idle: forwards.forwardWarnings(inv),
    keyFiles: inventory.routeKeyFiles(inv),
    knownHosts: inventory.routeKnownHosts(inv),
    variables: inventory.credentialVariables(inv),
    refs: [...inventory.referencesOf(inv)].map(([name, r]) => [name, { source: r.source, field: r.field, fields: [...r.fields], whole: r.whole === true }]),
    files: inventory.credentialFiles(inv),
    old,
    shared: inventory.sharedOldFieldWarnings(inv, targets.map(([, t]) => t), list),
  };
}

export function answer(text) {
  calls = [];
  // As Node reads the file: the bytes as UTF-8.
  fs.writeFileSync(file, text);
  const read = fs.readFileSync(file, 'utf8');
  let out;
  try {
    out = outcomeOf(inventory.loadInventory(file));
  } catch (err) {
    out = { error: err.message.replaceAll(file, '@F') };
  }
  const seen = new Set();
  const kinds = calls.filter((call) => {
    const key = JSON.stringify([call.k, call.f, call.a]);
    return !seen.has(key) && seen.add(key);
  });
  return { text: read, kinds, out: JSON.stringify(out) };
}

// Half a surrogate pair, which JSON.stringify writes as an escape, becomes U+FFFD: Rust cannot hold it (DIFFERENCES.md).
const stored = (line) => JSON.stringify(line).replace(/(?<!\\)((?:\\\\)*)\\ud[89a-f][0-9a-f]{2}/g, '$1\\ufffd').replaceAll(HOME, '@@HOME@@');

// What `ksproxy init` writes, for some ports that are taken.
function samples() {
  return [[], [8001], [8001, 8002, 16443, 16444]].map((taken) => {
    calls = [];
    const out = JSON.stringify(inventory.sampleInventory(new Set(taken)));
    return { taken, kinds: calls, out };
  });
}

// Writes the lines packed, without holding them all.
async function writeAll(target, lines) {
  const gzip = zlib.createGzip({ level: 9 });
  const done = new Promise((resolve, reject) => gzip.pipe(fs.createWriteStream(target)).on('finish', resolve).on('error', reject));
  gzip.write(`${stored({ attrs, samples: samples() })}\n`);
  let count = 0;
  for (const line of lines) {
    count += 1;
    if (!gzip.write(`${stored(line)}\n`)) await new Promise((resolve) => gzip.once('drain', resolve));
  }
  gzip.end();
  await done;
  console.log(`${count} lines`);
}

async function readLines(source) {
  const raw = source.endsWith('.gz') ? fs.createReadStream(source).pipe(zlib.createGunzip()) : fs.createReadStream(source);
  const lines = [];
  for await (const line of readline.createInterface({ input: raw, crlfDelay: Infinity })) lines.push(line);
  return lines.map((line) => JSON.parse(line.replaceAll('@@HOME@@', HOME)));
}

const [mode, ...rest] = process.argv.slice(2);
if (mode === 'from') {
  const [source, target] = rest;
  const inputs = new Map();
  for (const line of await readLines(source)) {
    if (!inputs.has(line.text)) inputs.set(line.text, new Set());
    inputs.get(line.text).add(`${line.file}: ${line.test}`);
  }
  await writeAll(target, [...inputs].map(([text, from]) => ({ from: [...from], ...answer(text) })));
} else if (mode === 'targeted') {
  const { TARGETED } = await import('./targeted.mjs');
  await writeAll(rest[0], TARGETED.map((raw) => ({ from: ['targeted'], ...answer(JSON.stringify(raw)) })));
} else if (mode === 'answers') {
  // One line for each validateInventory call of rust/answers/, in its order: what the kinds answered. A call whose
  // input JSON cannot hold, or that Node answers in another way here, is marked with the reason.
  const recorded = (await readLines(path.join(here, '../../../../answers/inventory.jsonl.gz')))
    .filter((line) => line.f === 'validateInventory');
  await writeAll(rest[0], recorded.map((line) => {
    if (line.a.length > 1 || JSON.stringify(line.a).includes('{"$":')) return { skip: 'JSON cannot hold the input', kinds: [] };
    calls = [];
    let got;
    try {
      got = { r: inventory.validateInventory(line.a[0]) };
    } catch (err) {
      got = { e: err.message };
    }
    const want = line.e ? { e: line.e.message } : { r: line.r };
    const same = JSON.stringify(got).replaceAll(HOME, '/home/me') === JSON.stringify(want);
    return same ? { kinds: calls, out: JSON.stringify(got) } : { skip: 'Node answers in another way here', kinds: calls };
  }));
} else if (mode === 'world') {
  const { worlds, worldAnswer } = await import('./world.mjs');
  const [count, seed, target, bases] = rest;
  const valid = (await readLines(bases)).filter((line) => line.out !== undefined && !JSON.parse(line.out).error).map((line) => line.text);
  const made = worlds(valid, Number(seed));
  await writeAll(target, (function* lines() {
    for (let i = 0; i < Number(count); i += 1) yield worldAnswer(made(), () => { calls = []; return () => calls; });
  }()));
} else if (mode === 'random') {
  const { mutations } = await import('./mutate.mjs');
  const [count, seed, target, bases] = rest;
  const valid = (await readLines(bases)).filter((line) => line.out !== undefined && !JSON.parse(line.out).error).map((line) => line.text);
  const made = mutations(valid, Number(seed));
  await writeAll(target, (function* lines() {
    for (let i = 0; i < Number(count); i += 1) yield answer(made());
  }()));
}
if (mode) fs.rmSync(work, { recursive: true, force: true });
