// Preloaded into JavaScript test files: the inventory that each test gives to validateInventory or loadInventory is
// written down, with the name of the test. record.sh runs it; make.mjs works out what Node answers.
import fs from 'node:fs';
import path from 'node:path';
import { registerHooks } from 'node:module';
import { beforeEach } from 'node:test';
import { pathToFileURL } from 'node:url';

const { KSP_TREE: tree, KSP_OUT: out, TMPDIR: root } = process.env;
const real = pathToFileURL(path.join(tree, 'src/inventory/inventory.js')).href;
const file = path.basename(process.argv.find((a) => a.endsWith('.test.js')) ?? '');
let test = '';
beforeEach((t) => { test = t.name; });

// The folders of the recording give way to fixed ones: nothing of this machine is written down.
const fixed = (text) => text.replaceAll(root, '/rec/tmp').replaceAll(tree, '/rec/tree');

globalThis.kspRecord = (f, value) => {
  let input;
  try {
    input = f === 'load' ? { text: fs.readFileSync(value, 'utf8') } : { raw: JSON.parse(JSON.stringify(value) ?? 'null') };
  } catch {
    return;
  }
  const text = input.text ?? JSON.stringify(input.raw);
  if (text.length > 20000) return;
  fs.appendFileSync(out, `${fixed(JSON.stringify({ file, test, text }))}\n`);
};

const wrapper = `
export * from '${real}';
import * as real from '${real}';
export function validateInventory(raw) {
  globalThis.kspRecord('validate', raw);
  return real.validateInventory(raw);
}
export function loadInventory(file, ...rest) {
  globalThis.kspRecord('load', file);
  return real.loadInventory(file, ...rest);
}
`;

registerHooks({
  resolve(specifier, context, next) {
    const found = next(specifier, context);
    if (found.url === real && context.parentURL?.includes('/test/')) return { ...found, url: `${real}?recorded`, shortCircuit: true };
    return found;
  },
  load(url, context, next) {
    if (url === `${real}?recorded`) return { format: 'module', source: wrapper, shortCircuit: true };
    return next(url, context);
  },
});
