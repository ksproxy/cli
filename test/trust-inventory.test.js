import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { InventoryError, loadInventory, validateInventory } from '../src/inventory/inventory.js';
import { tempDir } from './temp.js';

function rejects(extraCaFiles, message) {
  assert.throws(() => validateInventory({ extraCaFiles }), (err) => {
    assert.ok(err instanceof InventoryError, err.stack);
    assert.equal(err.message, message);
    return true;
  });
}

test('an inventory without extraCaFiles has none', () => {
  assert.deepEqual(validateInventory({}).extraCaFiles, []);
  assert.deepEqual(validateInventory({ ssh: [{ name: 'web1', host: 'web1.example.com' }] }).extraCaFiles, []);
});

test('extraCaFiles gives each path as written and as the absolute, normalised path of the file', () => {
  const inventory = validateInventory({
    extraCaFiles: ['~/certs/proxy-root.pem', '/etc/certs/./corp/../proxy-second.pem'],
    ssh: [{ name: 'web1', host: 'web1.example.com' }],
  });
  assert.deepEqual(inventory.extraCaFiles, [
    { written: '~/certs/proxy-root.pem', path: path.join(os.homedir(), 'certs', 'proxy-root.pem') },
    { written: '/etc/certs/./corp/../proxy-second.pem', path: '/etc/certs/proxy-second.pem' },
  ]);
  assert.equal(inventory.ssh[0].name, 'web1');
});

test('extraCaFiles that is not a list, or an empty list, is refused', () => {
  for (const value of ['~/certs/proxy-root.pem', { file: '/certs/a.pem' }, null, 5, true]) {
    rejects(value, 'inventory: extraCaFiles: must be a list of paths');
  }
  rejects([], 'inventory: extraCaFiles: must name at least one file');
});

test('an entry of extraCaFiles that is not a non-empty absolute or ~/ path is refused with its position', () => {
  for (const value of [5, '', null, ['/certs/a.pem'], { path: '/certs/a.pem' }]) {
    rejects(['/certs/a.pem', value], 'inventory: extraCaFiles[1]: must be a non-empty path');
  }
  for (const value of ['certs/a.pem', './a.pem', '~certs/a.pem', '$HOME/a.pem']) {
    rejects([value], 'inventory: extraCaFiles[0]: must be an absolute path or start with "~/"');
  }
});

test('two entries of extraCaFiles that name the same file are refused', () => {
  rejects(['/certs/a.pem', '/certs/b.pem', '/certs/x/../a.pem'], 'inventory: extraCaFiles[2]: names the same file as extraCaFiles[0]');
  rejects(['/certs/a.pem', '/certs/a.pem'], 'inventory: extraCaFiles[1]: names the same file as extraCaFiles[0]');
  rejects(['/certs/b.pem', '~/certs/a.pem', path.join(os.homedir(), 'certs', 'a.pem')], 'inventory: extraCaFiles[2]: names the same file as extraCaFiles[1]');
});

test('loadInventory reads extraCaFiles from the file', () => {
  const dir = tempDir('ksproxy-trust-inventory-');
  const file = path.join(dir, 'inventory.json');
  fs.writeFileSync(file, JSON.stringify({ extraCaFiles: ['/certs/proxy-root.pem'] }));
  assert.deepEqual(loadInventory(file).extraCaFiles, [{ written: '/certs/proxy-root.pem', path: '/certs/proxy-root.pem' }]);
});
