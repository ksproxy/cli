// The errors and warnings of the rules of an inventory, word for word: test/golden/rule-texts.json holds pairs of an
// inventory and what is said of it at load, the refusal of the file or else the warnings of its targets in their order.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { validateInventory } from '../src/inventory/inventory.js';
import { targetWarnings } from '../src/inventory/checks.js';
import { KINDS, kindByKey } from '../src/kinds/index.js';
import { caseGroupProblem } from '../src/rules/allowlist.js';

const CASES = JSON.parse(fs.readFileSync(path.join(path.dirname(fileURLToPath(import.meta.url)), 'golden', 'rule-texts.json'), 'utf8'));

function said(raw) {
  let inventory;
  try {
    inventory = validateInventory(structuredClone(raw));
  } catch (err) {
    return err.message;
  }
  return KINDS.flatMap((kind) => (inventory[kind.key] ?? []).flatMap((target) => targetWarnings(kind, target)));
}

test('each error and warning of a rule is said with its own words, in its order', () => {
  CASES.forEach(([raw, expected], i) => assert.deepEqual(said(raw), expected, `case ${i}: ${JSON.stringify(raw)}`));
});

// Two texts that no inventory gives on every Node.js: the group with the flag i, and a field that only a warning names.
test('the words for a group with the flag i, and for a target without joins', () => {
  assert.equal(caseGroupProblem('(?i:drop)', true), `Node.js ${process.version} can miss a match of a group with the flag i, such as (?i:drop): use Node.js 26 or the ksproxy program file, or write both letters, such as [Dd][Rr][Oo][Pp]`);
  const target = validateInventory({ mongodb: [{ name: 't1', uriEnv: 'MONGO_URI', database: 'shop', allow: ['aggregate a'] }] }).mongodb[0];
  const decision = kindByKey('mongodb').decide(target, { command: { aggregate: 'a', pipeline: [{ $lookup: { from: 'b' } }] } });
  assert.equal(decision.needs, 'set "joins": true on the target');
});
