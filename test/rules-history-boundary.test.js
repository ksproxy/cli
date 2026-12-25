// The rules history (src/rules/rules-history.js) is only shown, never used to decide: nothing that decides a call imports it,
// directly or through another module. The deciding code is allowlist.js, block.js, tools.js and every file of
// src/kinds; they may import the pure id of src/rules/rules-id.js, which reads no file.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const SRC = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'src');
const HISTORY = path.join(SRC, 'rules', 'rules-history.js');
const SPECIFIER = /(?:\bfrom\s*|\bimport\s*\(?\s*)['"](\.{1,2}\/[^'"]+)['"]/g;

// The files of the code under a folder, every depth.
function filesUnder(dir) {
  return fs.readdirSync(dir, { withFileTypes: true }).flatMap((one) => {
    const full = path.join(dir, one.name);
    if (one.isDirectory()) return filesUnder(full);
    return one.name.endsWith('.js') ? [full] : [];
  });
}

// The relative modules a file imports, statically or with import().
const importsOf = (file) => [...fs.readFileSync(file, 'utf8').matchAll(SPECIFIER)].map((match) => path.resolve(path.dirname(file), match[1]));

// Every module that a file reaches through its imports, itself included, with the chain that reaches each one.
function reach(root) {
  const chains = new Map([[root, [root]]]);
  const queue = [root];
  while (queue.length > 0) {
    const file = queue.shift();
    for (const next of importsOf(file)) {
      if (chains.has(next) || !fs.existsSync(next)) continue;
      chains.set(next, [...chains.get(file), next]);
      queue.push(next);
    }
  }
  return chains;
}

const DECIDING = [path.join(SRC, 'rules', 'allowlist.js'), path.join(SRC, 'rules', 'block.js'), path.join(SRC, 'server', 'tools.js'), ...filesUnder(path.join(SRC, 'kinds'))];

test('no module that decides imports the rules history, directly or through another module', () => {
  assert.ok(DECIDING.length > 40, `${DECIDING.length} files`);
  for (const root of DECIDING) {
    const chain = reach(root).get(HISTORY);
    assert.equal(chain, undefined, `${path.relative(SRC, root)} reaches the history: ${chain?.map((file) => path.relative(SRC, file)).join(' -> ')}`);
  }
});

test('the walk finds an import of the history where there is one, and tools.js reaches the pure id', () => {
  assert.ok(reach(path.join(SRC, 'start', 'start.js')).has(HISTORY));
  assert.ok(reach(path.join(SRC, 'cli', 'cli.js')).has(HISTORY));
  assert.ok(reach(path.join(SRC, 'server', 'tools.js')).has(path.join(SRC, 'rules', 'rules-id.js')));
  assert.ok(!reach(path.join(SRC, 'rules', 'rules-id.js')).has(HISTORY));
});
