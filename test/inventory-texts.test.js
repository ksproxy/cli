// Each reworded text of an inventory that does not load, held word for word. The unchanged ones are held by the tests of
// their own parts.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { InventoryError, loadInventory, validateInventory } from '../src/inventory/inventory.js';
import { inspectFiles, unwritableText } from '../src/inventory/inventory-access.js';
import { projectFileNames, usedPorts } from '../src/inventory/projects.js';
import { repeatedKeyProblem } from '../src/inventory/raw-inventory.js';
import { readExtraCas, trustLines } from '../src/inventory/trust.js';
import { tempDir } from './temp.js';

const written = (text) => {
  const file = path.join(tempDir('ks-invtext-'), 'inventory.json');
  fs.writeFileSync(file, text, { mode: 0o600 });
  return file;
};
const thrown = (run) => {
  try {
    run();
  } catch (err) {
    return err.message;
  }
  return null;
};
const invalid = (raw) => thrown(() => validateInventory(raw));
const code = (name) => Object.assign(new Error(name), { code: name });

test('a file that is missing or cannot be read', () => {
  const dir = tempDir('ks-invtext-');
  const missing = path.join(dir, 'none.json');
  assert.equal(thrown(() => loadInventory(missing)), `inventory not found: "${missing}"; run ksproxy init to write one`);
  assert.equal(thrown(() => loadInventory(missing, 'ksproxy init --project shop')), `inventory not found: "${missing}"; run ksproxy init --project shop to write one`);
  assert.throws(() => loadInventory(dir), (err) => err instanceof InventoryError && err.unreadable === true
    && err.message === `could not read inventory "${dir}": is not a regular file`);
});

test('a file that is not JSON, or has a key twice', () => {
  const bad = written('{\n  oops');
  assert.equal(thrown(() => loadInventory(bad)), `inventory "${bad}" is not valid JSON at line 2, column 3`);
  const twice = written('{"ssh": [],\n"ssh": []}');
  assert.equal(thrown(() => loadInventory(twice)), `inventory "${twice}": "ssh" is written twice, again at line 2, column 1; put both into one`);
  assert.equal(repeatedKeyProblem('{"ssh": [{"name": "a",\n"name": "b"}]}'), '"name" is written twice, again at line 2, column 1; keep one');
});

test('a file with two forms', () => {
  assert.equal(invalid({ targets: { ssh: [] }, ssh: [] }), 'inventory: "ssh" is at the top level and in "targets"; put its entries into the list in "targets"');
  assert.equal(invalid({ targets: { ssh: [], local: [] }, ssh: [], local: [] }), 'inventory: "ssh", "local" are at the top level and in "targets"; put their entries into the lists in "targets"');
  assert.equal(invalid({ targets: {}, ssh: [] }), 'inventory: "ssh" is at the top level, but this file has "targets"; move it into "targets"');
  assert.equal(invalid({ targets: {}, ssh: [], local: [] }), 'inventory: "ssh", "local" are at the top level, but this file has "targets"; move them into "targets"');
  assert.equal(invalid({ targets: { portforwards: {} } }), 'inventory: "portforwards" is in "targets", but the port forwards are a section of their own, beside "targets"; move it to the top level');
  assert.equal(invalid({ targets: { reviewers: {} } }), 'inventory: "reviewers" is in "targets", but it is a setting of the whole file; move it to the top level');
});

test('a field that is not known', () => {
  assert.equal(invalid({ other: 1 }), 'inventory: unknown field "other"');
});

test('a port of another project', () => {
  const env = { KSPROXY_CONFIG_DIR: tempDir('ks-invtext-'), KSPROXY_STATE_DIR: tempDir('ks-invtext-') };
  fs.mkdirSync(path.join(env.KSPROXY_CONFIG_DIR, 'projects'), { mode: 0o700 });
  const entry = { name: 'k8s', kubeconfig: '/srv/k', localPort: 5000 };
  fs.writeFileSync(path.join(env.KSPROXY_CONFIG_DIR, 'projects', 'shop.json'), JSON.stringify({ portforwards: { kubernetes: [entry] } }), { mode: 0o600 });
  assert.equal(usedPorts(env).used.get(5000), 'project "shop"');
});

test('a projects folder that cannot be read', () => {
  const env = { KSPROXY_CONFIG_DIR: tempDir('ks-invtext-') };
  const folder = path.join(env.KSPROXY_CONFIG_DIR, 'projects');
  fs.symlinkSync(folder, folder);
  assert.match(projectFileNames(env).problem, new RegExp(`^could not read the folder "${folder}": ELOOP`));
});

test('a file or a folder that cannot be checked, at each place that looks', () => {
  const stat = {
    dev: 1, ino: 1, uid: 0, gid: 0, mode: 0o755, isSymbolicLink: () => false, isDirectory: () => true,
  };
  const said = (fsModule, options = {}) => inspectFiles(['/a/b'], {
    fsModule, uid: 1000, gid: 1000, ...options,
  }).problems.map((problem) => problem.reasons);
  const fail = () => { throw code('EIO'); };
  const gone = () => { throw code('ENOENT'); };
  const why = [['could not be checked: EIO']];
  assert.deepEqual(said({ realpathSync: fail }), why);
  let calls = 0;
  const second = () => (calls++ === 0 ? gone() : fail());
  assert.deepEqual(said({ realpathSync: second, lstatSync: () => stat }, { missing: true }), why);
  assert.deepEqual(said({ realpathSync: (p) => p, lstatSync: fail }).slice(0, 1), why);
  const link = { ...stat, isSymbolicLink: () => true };
  assert.deepEqual(said({ realpathSync: (p) => p, lstatSync: (p) => (p === '/a/b' ? link : stat), readlinkSync: fail }), why);
});

test('a file that is not there yet, in a folder that others may write', () => {
  const stat = (mode, ino) => ({
    dev: 1, ino, uid: 1000, gid: 7, mode, isSymbolicLink: () => false, isDirectory: () => true,
  });
  const fsModule = {
    realpathSync: (p) => { if (p === '/open/ca.pem') throw code('ENOENT'); return p; },
    lstatSync: (p) => (p === '/' ? { ...stat(0o755, 1), uid: 0 } : stat(0o757, 2)),
    readFileSync: () => { throw code('ENOENT'); },
  };
  const [{ reasons }] = inspectFiles(['/open/ca.pem'], {
    fsModule, uid: 1000, gid: 1000, missing: true,
  }).problems;
  assert.deepEqual(reasons, ['writable by others', 'the inventory names a file in it that is not there yet; name a file in a folder that only you can write']);
});

test('a file that cannot be written', () => {
  const file = '/srv/ksproxy/inventory.json';
  const owned = (uid) => ({ statSync: () => ({ uid }) });
  assert.equal(unwritableText(file, code('EACCES'), owned(0)), 'could not write "/srv/ksproxy/inventory.json": "/srv/ksproxy" is owned by root and you cannot write there, so it needs sudo to change (not sudo ksproxy: its home folder would be the one of root); see Inventory permissions in the README');
  assert.equal(unwritableText(file, code('EROFS'), owned(1000)), 'could not write "/srv/ksproxy/inventory.json": no permission to write in "/srv/ksproxy" (EROFS)');
});

test('an extra CA file that cannot be used, and its line', () => {
  const entries = [{ written: '~/ca.pem', path: '/home/x/ca.pem' }];
  const said = (read) => thrown(() => readExtraCas(entries, { read }));
  assert.equal(said(() => { throw code('ENOENT'); }), 'extra CA file "~/ca.pem": could not be read');
  assert.equal(said(() => 'no certificate here'), 'extra CA file "~/ca.pem": holds no certificate');
  assert.equal(said(() => '-----BEGIN CERTIFICATE-----\nx\n-----END CERTIFICATE-----'), 'extra CA file "~/ca.pem": holds a certificate that could not be read');
  const notAfter = new Date('2030-01-02T00:00:00Z');
  assert.deepEqual(trustLines([{ name: 'Root', notAfter, written: '~/ca.pem' }], new Date('2029-01-01T00:00:00Z')), ['extra CA: Root, until 2030-01-02 (from "~/ca.pem")']);
});
