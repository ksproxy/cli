import './guard.js';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  ARCHIVE_FILES, NODE_VERSION, TARGETS, checkedSum, nodeArchive, ownerFlags, seaConfig, targetOf,
} from '../scripts/build-binary.mjs';
import { pageFiles } from '../src/web/page-process.js';

// The pure parts of scripts/build-binary.mjs, which makes the program file of a release. The build itself downloads Node
// and runs on the runners of .github/workflows/binaries.yml, which then try the file with scripts/test-binary.mjs.

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

test('the Node inside the file is 26.15.1, and the four platforms are those of the releases', () => {
  assert.equal(NODE_VERSION, '26.15.1');
  assert.deepEqual(TARGETS, ['darwin-arm64', 'darwin-x64', 'linux-x64', 'linux-arm64']);
  assert.equal(nodeArchive('linux-arm64'), 'node-v26.15.1-linux-arm64.tar.gz');
});

test('targetOf: the platform and processor of this machine, or an error that names them', () => {
  assert.equal(targetOf('darwin', 'arm64'), 'darwin-arm64');
  assert.equal(targetOf('linux', 'x64'), 'linux-x64');
  assert.throws(() => targetOf('win32', 'x64'), /win32-x64/);
  assert.throws(() => targetOf('linux', 'ia32'), /linux-ia32/);
});

test('checkedSum: the file must have the sum that SHASUMS256.txt gives for its name', () => {
  const data = Buffer.from('a node');
  const sum = crypto.createHash('sha256').update(data).digest('hex');
  const sums = `${'0'.repeat(64)}  node-v26.15.1-linux-x64.tar.xz\n${sum}  node-v26.15.1-linux-x64.tar.gz\n`;
  assert.equal(checkedSum(data, sums, 'node-v26.15.1-linux-x64.tar.gz'), sum);
  assert.throws(() => checkedSum(data, sums, 'node-v26.15.1-linux-x64.tar.xz'), /does not match/);
  assert.throws(() => checkedSum(data, sums, 'node-v26.15.1-darwin-x64.tar.gz'), /not named/);
});

test('seaConfig: an ES module, the flag of the bin inside, NODE_OPTIONS read, and each page file as an asset', () => {
  const config = seaConfig({ main: '/b/ksproxy.mjs', output: '/o/ksproxy', executable: '/n/node' });
  const { assets, ...rest } = config;
  assert.deepEqual(rest, {
    main: '/b/ksproxy.mjs', mainFormat: 'module', output: '/o/ksproxy', executable: '/n/node', useCodeCache: true,
    execArgv: ['--disable-sigusr1'], execArgvExtension: 'env', disableExperimentalSEAWarning: true,
  });
  assert.deepEqual(Object.keys(assets).sort(), Object.keys(pageFiles()).map((name) => `page/${name}`).sort());
  for (const [key, file] of Object.entries(assets)) {
    assert.equal(file, path.join(ROOT, 'src', 'web', ...key.split('/')), key);
    assert.ok(fs.statSync(file).isFile(), file);
  }
});

test('esbuild is the only package, a devDependency of a fixed version', () => {
  const pkg = JSON.parse(fs.readFileSync(path.join(ROOT, 'package.json'), 'utf8'));
  assert.deepEqual(pkg.devDependencies, { esbuild: '0.28.2' });
  assert.equal(pkg.dependencies, undefined);
});

test('the binaries workflow builds and tries each of the four files on a runner of its own platform, without comments', () => {
  const text = fs.readFileSync(path.join(ROOT, '.github', 'workflows', 'binaries.yml'), 'utf8');
  const jobs = [...text.matchAll(/- target: (\S+)\n\s+runner: (\S+)/g)].map((m) => [m[1], m[2]]);
  assert.deepEqual(jobs, [
    ['darwin-arm64', 'macos-15'], ['darwin-x64', 'macos-15-intel'], ['linux-x64', 'ubuntu-24.04'], ['linux-arm64', 'ubuntu-24.04-arm'],
  ]);
  assert.deepEqual(jobs.map(([target]) => target), TARGETS);
  assert.ok(text.includes('npm ci --ignore-scripts'));
  assert.ok(text.includes('node scripts/test-binary.mjs'));
  assert.ok(!/^\s*#|\s#\s/m.test(text), 'a comment');
});

test('the files of the archive belong to root, whoever built them: GNU tar and the tar of macOS each have their words', () => {
  assert.deepEqual(ownerFlags('linux-x64'), ['--owner=0', '--group=0', '--numeric-owner']);
  assert.deepEqual(ownerFlags('darwin-arm64'), ['--uid', '0', '--gid', '0', '--numeric-owner']);
});

test('each archive holds ksproxy, our LICENSE and the licence of Node as LICENSE-node', () => {
  assert.deepEqual(ARCHIVE_FILES, ['ksproxy', 'LICENSE', 'LICENSE-node']);
  const workflow = fs.readFileSync(path.join(ROOT, '.github', 'workflows', 'binaries.yml'), 'utf8');
  for (const name of ARCHIVE_FILES.slice(1)) assert.ok(workflow.includes(`test -f unpacked/${name}\n`), name);
});
