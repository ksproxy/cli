import './guard.js';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { TARGETS } from '../scripts/build-binary.mjs';
import { packNpm } from '../scripts/pack-npm.mjs';
import { tempDir } from './temp.js';

// scripts/pack-npm.mjs: the five npm packages of the Rust version, from the four packed program files.

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const root = JSON.parse(fs.readFileSync(path.join(ROOT, 'package.json'), 'utf8'));
const read = (...parts) => fs.readFileSync(path.join(...parts), 'utf8');

function dist(targets = TARGETS) {
  const dir = tempDir('ksp-dist-');
  for (const target of targets) {
    const stage = tempDir('ksp-stage-');
    fs.writeFileSync(path.join(stage, 'ksproxy'), `#!/bin/sh\necho ${target}\n`, { mode: 0o755 });
    fs.writeFileSync(path.join(stage, 'LICENSE'), 'our licence\n');
    fs.writeFileSync(path.join(stage, 'LICENSE-third-party'), `licences of ${target}\n`);
    execFileSync('tar', ['-czf', path.join(dir, `ksproxy-${target}.tar.gz`), '-C', stage, 'ksproxy', 'LICENSE', 'LICENSE-third-party']);
  }
  return dir;
}

test('five packages: the four of the platforms first, @ksproxy/cli last', () => {
  const out = path.join(tempDir('ksp-pack-'), 'out');
  const packed = packNpm({ dist: dist(), out, say: () => {} });
  assert.deepEqual(packed.map((one) => one.manifest.name), [...TARGETS.map((target) => `@ksproxy/cli-${target}`), '@ksproxy/cli']);
  assert.deepEqual(JSON.parse(read(out, 'packages.json')), packed);
  for (const one of packed) {
    assert.ok(fs.existsSync(path.join(out, one.file)), one.file);
    assert.equal(one.manifest.version, root.version);
    assert.equal(one.manifest.license, 'MIT');
    assert.deepEqual(one.manifest.repository, root.repository);
    assert.deepEqual(one.manifest.publishConfig, { access: 'public' });
    assert.equal(one.manifest.scripts, undefined, 'no install script');
    assert.equal(one.manifest.dependencies, undefined);
    assert.equal(one.manifest.devDependencies, undefined);
  }
});

test('a platform package holds the program, which can be run, and the licences', () => {
  const out = path.join(tempDir('ksp-pack-'), 'out');
  const packed = packNpm({ dist: dist(), out, say: () => {} });
  for (const [at, target] of TARGETS.entries()) {
    const one = packed[at];
    const [system, cpu] = target.split('-');
    assert.deepEqual([one.manifest.os, one.manifest.cpu, one.manifest.preferUnplugged], [[system], [cpu], true]);
    assert.deepEqual(one.modes, { LICENSE: '644', 'LICENSE-third-party': '644', 'bin/ksproxy': '755', 'package.json': '644' });
    const unpacked = tempDir('ksp-un-');
    execFileSync('tar', ['-xzf', path.join(out, one.file), '-C', unpacked]);
    assert.equal(read(unpacked, 'package', 'bin', 'ksproxy'), `#!/bin/sh\necho ${target}\n`);
    assert.equal(read(unpacked, 'package', 'LICENSE-third-party'), `licences of ${target}\n`);
  }
});

test('@ksproxy/cli holds the launcher, the documents, and the four packages at its own exact version', () => {
  const out = path.join(tempDir('ksp-pack-'), 'out');
  const main = packNpm({ dist: dist(), out, say: () => {} }).at(-1);
  assert.deepEqual(main.manifest.optionalDependencies, Object.fromEntries(TARGETS.map((target) => [`@ksproxy/cli-${target}`, root.version])));
  assert.deepEqual(main.manifest.bin, { ksproxy: 'bin/ksproxy.js' });
  assert.deepEqual(main.manifest.os, root.os);
  assert.deepEqual(main.manifest.engines, { node: '^22.14.0 || >=23.7.0' });
  assert.deepEqual(main.modes, { 'CHANGELOG.md': '644', LICENSE: '644', 'README.md': '644', 'bin/ksproxy.js': '755', 'package.json': '644' });
});

test('a platform whose file is missing stops the packing', () => {
  const out = path.join(tempDir('ksp-pack-'), 'out');
  assert.throws(() => packNpm({ dist: dist(TARGETS.slice(1)), out, say: () => {} }), /ksproxy-darwin-arm64\.tar\.gz/);
});

test('the Node package does not change: it names no optional package and holds nothing of npm/', () => {
  assert.equal(root.optionalDependencies, undefined);
  assert.deepEqual(root.files, ['bin', 'src', 'README.md', 'LICENSE', 'CHANGELOG.md']);
  assert.match(read(ROOT, 'bin', 'ksproxy.js'), /src\/cli\/entry\.js/);
});
