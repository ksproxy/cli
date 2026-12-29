// The refusal of each wrong value of an entry or a field, word for word: test/golden/value-errors.json holds pairs of an
// inventory and what is said of it, the reworded texts and the unchanged ones alike.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { validateInventory } from '../src/inventory/inventory.js';

const CASES = JSON.parse(fs.readFileSync(path.join(path.dirname(fileURLToPath(import.meta.url)), 'golden', 'value-errors.json'), 'utf8'));

test('each wrong value of an inventory is refused with its own words', () => {
  const said = CASES.map(([raw]) => {
    try {
      validateInventory(structuredClone(raw));
    } catch (err) {
      return err.message;
    }
    return 'accepted';
  });
  assert.deepEqual(said, CASES.map(([, message]) => message));
});
