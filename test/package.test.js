import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = fileURLToPath(new URL('..', import.meta.url));
const read = (name) => JSON.parse(fs.readFileSync(path.join(ROOT, name), 'utf8'));
const EXACT = /^\d+\.\d+\.\d+$/;

// What ships inside the ksproxy package. A new name here is a new package of other people inside ksproxy.
const SHIPPED = ['aws-ssl-profiles', 'generate-function', 'iconv-lite', 'is-property', 'long', 'lru.min', 'mysql2', 'safer-buffer', 'sql-escaper'];
// Peers of those, types only: npm may install them in a checkout, a user never gets them.
const PEERS = ['@types/node', 'undici-types'];

const pkg = read('package.json');
const lock = read('package-lock.json');
const installed = Object.entries(lock.packages)
  .filter(([key, entry]) => key !== '' && entry.dev !== true)
  .map(([key, entry]) => ({ key, name: key.slice(key.lastIndexOf('node_modules/') + 'node_modules/'.length), ...entry }));

test('every dependency is exact and ships inside the package', () => {
  for (const [name, version] of Object.entries(pkg.dependencies)) assert.match(version, EXACT, name);
  assert.deepEqual(pkg.bundleDependencies, Object.keys(pkg.dependencies));
  assert.deepEqual(lock.packages[''].dependencies, pkg.dependencies);
  assert.deepEqual(lock.packages[''].bundleDependencies, pkg.bundleDependencies);
});

test('package-lock.json holds only the packages of the fixed list', () => {
  assert.deepEqual(installed.filter((p) => !p.peer).map((p) => p.name).sort(), SHIPPED);
  assert.deepEqual(installed.filter((p) => p.peer).map((p) => p.name).sort(), PEERS);
});

test('no package runs a script at install', () => {
  for (const p of installed) {
    assert.notEqual(p.hasInstallScript, true, p.key);
    assert.match(p.version, EXACT, p.key);
  }
});

test('every package that ships is installed in the version of the lock, with its licence', () => {
  for (const p of installed.filter((entry) => !entry.peer)) {
    const dir = path.join(ROOT, p.key);
    const manifest = JSON.parse(fs.readFileSync(path.join(dir, 'package.json'), 'utf8'));
    assert.equal(manifest.version, p.version, p.key);
    assert.deepEqual(Object.keys(manifest.scripts ?? {}).filter((s) => /^(pre|post)?install$/.test(s)), [], p.key);
    // npm builds a package with this file at install, also without a script in its package.json.
    assert.ok(!fs.existsSync(path.join(dir, 'binding.gyp')), `${p.key} has a binding.gyp`);
    assert.ok(fs.readdirSync(dir).some((file) => /^licen[cs]e/i.test(file)), `${p.key} has no licence file`);
  }
});

test('README says to install the packages in a checkout', () => {
  assert.match(fs.readFileSync(path.join(ROOT, 'README.md'), 'utf8'), /`npm ci --ignore-scripts`, `npm link`/);
});
