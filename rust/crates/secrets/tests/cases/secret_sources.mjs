// What src/secrets/secret-sources.js does in random runs, for src/secret_sources/tests.rs: a project with random variables,
// commands, a store, answers and references, and random calls one after the other. A line holds the project, the calls,
// and every result, question, use of the store and line that was said. All values are made up.
//   cd rust/crates/secrets/tests/cases && node secret_sources.mjs ../../../../../src/secrets/secret-sources.js | gzip -9n > secret_sources.jsonl.gz
// A second argument makes that many times more cases, with another start, for a run that is not kept.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const { secretSources } = await import(pathToFileURL(path.resolve(process.argv[2])).href);
const times = Number(process.argv[3] ?? 1);
let state = times === 1 ? 20261226 : Date.now() | 0;
const next = () => {
  state = (state + 0x6d2b79f5) | 0;
  let t = Math.imul(state ^ (state >>> 15), 1 | state);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 2 ** 32;
};
const below = (n) => Math.floor(next() * n);
const pick = (list) => list[below(list.length)];
const some = (make, chance = 2) => Object.fromEntries(NAMES.filter(() => below(chance) === 0).map((name) => [name, make()]));

const NAMES = ['A_TOKEN', 'B_TOKEN', 'C_TOKEN'];
const VALUES = ['made-up', 'made-up\n', 'a\r\n', ' a\nb\n\n', '\n', '', 'a\u0000b', '\ufffd', 'caf\u00e9', '\ufeffa'];
const COMMANDS = [['printf', 'from-command\\n'], ['printf', 'x'], ['false'], ['sh', '-c', 'exit 3'], ['true'], ['/nonexistent/program'], ['printf', 'a\\000b']];
const LINES = ['printf from-bash', 'echo a | tr a b', 'exit 4', 'true', 'echo "', 'echo "$BASH_ENV$ENV$SHOP"'];
// The files of tests.rs, `files`.
const root = fs.mkdtempSync(path.join(os.tmpdir(), 'ks-sources-'));
const FILES = ['good', 'empty', 'nul', 'large', 'larger', 'none', 'folder'];
fs.writeFileSync(path.join(root, 'good'), 'line one\nline two\r\n');
fs.writeFileSync(path.join(root, 'empty'), '\n');
fs.writeFileSync(path.join(root, 'nul'), 'a\u0000');
fs.writeFileSync(path.join(root, 'large'), 'x'.repeat(65537));
fs.writeFileSync(path.join(root, 'larger'), 'x'.repeat(65539));
fs.mkdirSync(path.join(root, 'folder'));
const commandEnv = { PATH: process.env.PATH, BASH_ENV: '/nonexistent/env', ENV: '/nonexistent/env', SHOP: 'lab' };

for (let i = 0; i < 1500 * times; i += 1) {
  const project = {
    held: some(() => pick(VALUES)),
    commands: some(() => pick(COMMANDS), 4),
    items: some(() => pick([...VALUES, 7, null, { a: 1 }])),
    locked: below(12) === 0,
    notWritten: below(6) === 0,
    answers: Array.from({ length: 8 }, () => pick([...VALUES, null, null, 'typed'])),
    canAsk: below(4) > 0,
    ask: below(4) > 0,
    label: pick(['', '[shop] ']),
    commandsOnTerminal: below(2) === 0,
    refs: [],
  };
  const fields = () => (below(2) === 0 ? [] : [[pick(['web1', 'db1']), 'tunnel.credentials.password']]);
  for (const name of NAMES) {
    if (below(3) > 0) project.refs.push([`secret ${name}`, { from: 'secret', key: name, whole: below(4) === 0, field: 'credentials.password', fields: fields() }]);
    if (below(2) === 0) project.refs.push([`env ${name}`, { from: 'env', key: name, whole: below(4) === 0, field: `env[${name}]`, fields: fields() }]);
  }
  if (below(2) === 0) project.refs.push(['file (password)', { from: 'file', key: pick(FILES), whole: below(2) === 0, field: 'credentials.identityFile', fields: fields() }]);
  if (below(2) === 0) project.refs.push(['bash (password)', { from: 'bash', args: pick(LINES), whole: false, field: 'credentials.token', fields: fields() }]);
  if (below(2) === 0) project.refs.push(['user (credentials.user)', { from: 'plain', value: 'report', whole: false, field: 'credentials.user', fields: fields() }]);

  const events = [];
  const answers = [...project.answers];
  const terminal = {
    canAsk: project.canAsk,
    exclusive: async (fn) => fn(),
    async ask(prompt) {
      events.push(['ask', prompt]);
      const answer = answers.shift() ?? null;
      return answer === null ? { cancelled: true } : { value: answer };
    },
  };
  const items = { ...project.items };
  const vault = {
    async read(kind, name) {
      events.push(['read', kind, name]);
      if (project.locked) return { error: 'the store is locked' };
      return Object.hasOwn(items, name) ? { value: items[name], written: '2026-12-01' } : { missing: true };
    },
    async write(kind, name, value) {
      events.push(['write', kind, name, value]);
      if (project.notWritten) return { error: 'the store cannot be written' };
      items[name] = value;
      return { ok: true };
    },
  };
  const controller = new AbortController();
  const refs = new Map(project.refs.map(([ref, one]) => {
    const { whole, field, fields: own, ...source } = one;
    if (source.from === 'file') source.key = path.join(root, source.key);
    return [ref, { source, whole, field, fields: new Map(own) }];
  }));
  const sources = secretSources({
    held: new Map(Object.entries(project.held)),
    commands: Object.fromEntries(Object.entries(project.commands).map(([name, command]) => [name, { command }])),
    commandEnv, vault, terminal, ask: project.ask, label: project.label, signal: controller.signal, refs,
    say: (text) => events.push(['say', text]), commandsOnTerminal: project.commandsOnTerminal, now: () => new Date(0),
  });
  const wanted = [...NAMES, ...NAMES, ...project.refs.map(([ref]) => ref)];
  const calls = [];
  for (let n = 3 + below(8); n > 0; n -= 1) {
    const what = below(20);
    if (what < 12) {
      const call = { f: 'lookup', name: pick(wanted), about: pick(['web1', 'db1']) };
      const got = await sources.lookup(call.name, call.about);
      calls.push({ ...call, got });
    } else if (what < 15) {
      const call = { f: 'remember', names: Array.from({ length: below(4) }, () => pick(wanted)) };
      await sources.remember(call.names);
      calls.push(call);
    } else if (what < 18) {
      const call = { f: 'origins', skip: Array.from({ length: below(2) }, () => pick(wanted)) };
      calls.push({ ...call, got: sources.origins(call.skip) });
    } else if (what === 18) {
      sources.clear();
      calls.push({ f: 'clear' });
    } else {
      controller.abort();
      calls.push({ f: 'stop' });
    }
  }
  process.stdout.write(`${JSON.stringify({ project, calls, events })}\n`);
}
fs.rmSync(root, { recursive: true });
