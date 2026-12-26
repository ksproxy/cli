import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { main } from '../src/cli/cli.js';
import { validateInventory } from '../src/inventory/inventory.js';
import { KINDS, cliName, kindByKey } from '../src/kinds/index.js';
import { fakeProcess } from './start-helpers.js';
import { shellWords } from './shell-words.js';
import { tempDir } from './temp.js';

// The page of each kind, docs/kinds/<key>.md, shows in its "Examples" section a read-only entry and a read-and-write
// entry, each with sample calls marked as allowed or refused; docs/EXAMPLES.md is a table of the kinds that links to
// these sections. This test keeps those pages true: every kind has its page and every page is a kind, the table names
// the kinds in their order, every entry passes the real inventory validation, and every sample call gets the decision
// the page claims from the code that ksproxy check runs. Nothing is opened or run: check decides from the rules alone,
// and what a kind looks up first (a folder, a program, the Kafka clients) is made in a temporary folder.

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const KINDS_DIR = path.join(ROOT, 'docs', 'kinds');
const INDEX = fs.readFileSync(path.join(ROOT, 'docs', 'EXAMPLES.md'), 'utf8');
// own.md is the page of the kinds of the owner, which are no kinds of ksproxy: test/own-doc.test.js checks it.
const PAGE_FILES = fs.readdirSync(KINDS_DIR).filter((name) => name.endsWith('.md') && name !== 'own.md').sort();
const CONFIG_DIR = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const STATE_DIR = ['KSPROXY', 'STATE', 'DIR'].join('_');
const LABELS = { 'Read-only': 'read-only', 'Read and write': 'read and write', 'Another example': 'another' };
const MARKER = /^\*\*(Read-only|Read and write|Another example):\*\*/;
const SAMPLE = /^- \*\*(Allowed|Refused):\*\* `([^`]+)`/;
const KAFKA_CLIENTS = ['kafka-topics', 'kafka-consumer-groups', 'kafka-configs', 'kafka-acls', 'kafka-log-dirs', 'kafka-broker-api-versions'];
// The "## Examples" section of a kind page: how many the page has, and each example with its label, the text of its
// JSON block and its sample lines. Fenced blocks are skipped when looking for headings, markers and samples. A marker
// outside that section fails, so that no example of a page is left unchecked.
function readExamples(text, file) {
  const examples = [];
  let sections = 0;
  let inExamples = false;
  let example = null;
  let fence = null;
  for (const line of text.split('\n')) {
    if (fence !== null) {
      if (line.startsWith('```')) {
        if (example !== null && fence.json && example.json === null) example.json = fence.lines.join('\n');
        fence = null;
      } else {
        fence.lines.push(line);
      }
      continue;
    }
    if (line.startsWith('```')) {
      fence = { json: line.trim() === '```json', lines: [] };
      continue;
    }
    if (line.startsWith('## ')) {
      inExamples = line.trim() === '## Examples';
      if (inExamples) sections += 1;
      example = null;
      continue;
    }
    const marker = MARKER.exec(line);
    if (marker !== null) {
      assert.ok(inExamples, `${file}: an example outside the Examples section: ${line}`);
      example = { label: LABELS[marker[1]], json: null, samples: [] };
      examples.push(example);
      continue;
    }
    const sample = SAMPLE.exec(line);
    if (sample !== null) {
      assert.ok(example !== null && example.json !== null, `${file}: a sample call outside an example: ${line}`);
      example.samples.push({ expected: sample[1] === 'Allowed' ? 'allowed' : 'refused', line: sample[2] });
    }
  }
  assert.equal(fence, null, `${file}: a fenced block is not closed`);
  return { sections, examples };
}

// The pages by the name of their file, which is the key of a kind.
const PAGES = new Map(PAGE_FILES.map((name) => [name.slice(0, -3),
  readExamples(fs.readFileSync(path.join(KINDS_DIR, name), 'utf8'), `docs/kinds/${name}`)]));
// Each example with its kind; a page that names no kind fails the first test, and its examples are left out here.
const EXAMPLES = KINDS.filter((kind) => PAGES.has(kind.key))
  .flatMap((kind) => PAGES.get(kind.key).examples.map((example) => ({ ...example, kind })));

// An executable file that is never run: check only looks it up.
function fakeProgram(dir, name) {
  const file = path.join(dir, name);
  fs.writeFileSync(file, '#!/bin/sh\nexit 1\n', { mode: 0o755 });
  return file;
}

// The folders of fileRoots are made under base, and a word of a sample call that names a path in one of them names
// it there instead; such a path that is not the folder itself is made as an empty file. word gives the word to send.
function fileRootsWorld(entry, base) {
  const roots = entry.fileRoots ?? [];
  for (const root of roots) fs.mkdirSync(path.join(base, root), { recursive: true });
  const word = (text) => {
    for (const root of roots) {
      const at = text.indexOf(root);
      const after = text[at + root.length];
      if (at === -1 || (after !== undefined && after !== '/')) continue;
      const named = path.join(base, text.slice(at));
      if (named !== path.join(base, root)) {
        fs.mkdirSync(path.dirname(named), { recursive: true });
        fs.writeFileSync(named, '');
      }
      return `${text.slice(0, at)}${named}`;
    }
    return text;
  };
  return { fileRoots: roots.map((root) => path.join(base, root)), word };
}

// A temporary config folder whose inventory holds the entry, with what the kind's check looks up made next to it: the
// folder of a local target, the program of a command target, the clients and the client configuration of a kafka
// target, the folders of fileRoots. The environment names only that folder, the state folder and the temporary PATH;
// word gives the word of a sample call to send (see fileRootsWorld).
function worldFor(kind, entry) {
  const base = fs.realpathSync(tempDir('ks-examples-'));
  const bin = path.join(base, 'bin');
  const config = path.join(base, 'cfg');
  fs.mkdirSync(bin);
  fs.mkdirSync(config);
  const target = { ...entry };
  if (kind.key === 'local') {
    target.cwd = path.join(base, 'work');
    fs.mkdirSync(target.cwd);
  }
  if (kind.key === 'command') {
    const program = fakeProgram(bin, path.basename(entry.program));
    if (path.isAbsolute(entry.program)) target.program = program;
  }
  if (kind.key === 'kafka') {
    for (const name of KAFKA_CLIENTS) fakeProgram(bin, name);
    target.binDir = bin;
    // The client file of a page, in either form, is a temp file here; a source other than a file needs none.
    const client = path.join(base, 'client.properties');
    fs.writeFileSync(client, '');
    if (entry.clientConfig !== undefined) target.clientConfig = client;
    if (entry.credentials?.clientConfig?.from === 'file') {
      target.credentials = { ...entry.credentials, clientConfig: { from: 'file', key: client } };
    }
  }
  const { fileRoots, word } = fileRootsWorld(entry, base);
  if (entry.fileRoots !== undefined) target.fileRoots = fileRoots;
  fs.writeFileSync(path.join(config, 'inventory.json'), JSON.stringify({ [kind.key]: [target] }));
  return { env: { PATH: bin, [CONFIG_DIR]: config, [STATE_DIR]: path.join(base, 'st') }, word };
}

test('every kind has its page in docs/kinds, and there is no page for a kind that does not exist', () => {
  assert.deepEqual(KINDS.filter((kind) => !PAGES.has(kind.key)).map((kind) => kind.key), [], 'kinds without a page');
  assert.deepEqual([...PAGES.keys()].filter((key) => kindByKey(key) === undefined), [], 'pages that name no kind');
});

test('docs/EXAMPLES.md has a table of the kinds, in the order of the kinds, each with a link to its examples', () => {
  const rows = INDEX.split('\n').filter((line) => line.startsWith('| [')).map((line) => /^\| \[([^\]]+)\]\(([^)]+)\) \|/.exec(line));
  assert.ok(rows.every((row) => row !== null), 'every row starts with a link');
  assert.deepEqual(rows.map((row) => row[1]), KINDS.map((kind) => kind.key));
  assert.deepEqual(rows.map((row) => row[2]), KINDS.map((kind) => `kinds/${kind.key}.md#examples`));
});

test('every kind page has one Examples section that opens with a read-only and a read-and-write example', () => {
  for (const kind of KINDS.filter((k) => PAGES.has(k.key))) {
    const { sections, examples } = PAGES.get(kind.key);
    assert.equal(sections, 1, `${kind.key}: one "## Examples" section`);
    const labels = examples.map((example) => example.label);
    assert.deepEqual(labels.slice(0, 2), ['read-only', 'read and write'], kind.key);
    // A kind may add more examples after these two, each marked "Another example".
    assert.ok(labels.slice(2).every((label) => label === 'another'), kind.key);
  }
});

test('every example is one valid inventory entry of its kind, with a sample call allowed and one refused', () => {
  for (const { kind, label, json, samples } of EXAMPLES) {
    const where = `${kind.key} ${label}`;
    assert.notEqual(json, null, `${where}: no JSON block`);
    const entry = JSON.parse(json);
    assert.equal(typeof entry, 'object', where);
    assert.ok(!Array.isArray(entry), where);
    assert.doesNotThrow(() => validateInventory({ [kind.key]: [entry] }), where);
    assert.ok(samples.some((sample) => sample.expected === 'allowed'), `${where}: no allowed sample`);
    assert.ok(samples.some((sample) => sample.expected === 'refused'), `${where}: no refused sample`);
  }
});

test('the examples of a kind have different names', () => {
  for (const [key, page] of PAGES) {
    const names = page.examples.map((example) => JSON.parse(example.json).name);
    assert.equal(new Set(names).size, names.length, key);
  }
});

for (const { kind, label, json, samples } of EXAMPLES) {
  test(`${kind.key}, ${label}: ksproxy check decides each sample call as the page says`, async () => {
    const entry = JSON.parse(json);
    const { env, word } = worldFor(kind, entry);
    for (const { expected, line } of samples) {
      const words = shellWords(line).map(word);
      assert.deepEqual(words.slice(0, 4), ['ksproxy', 'check', cliName(kind), entry.name], line);
      assert.ok(words.length > 4, `no call in: ${line}`);
      const proc = fakeProcess();
      const code = await main(words.slice(1), env, { process: proc });
      const said = `${line}\n${proc.stdout.text}${proc.stderr.text}`;
      if (expected === 'allowed') {
        assert.equal(code, 0, said);
        assert.match(proc.stdout.text, /^ALLOWED by rule: /, said);
      } else {
        assert.equal(code, 1, said);
        assert.match(proc.stdout.text, /^DENIED: /, said);
      }
      assert.equal(proc.stderr.text, '', said);
    }
  });
}
