import './guard.js';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { TARGETS } from '../scripts/build-binary.mjs';
import { tempDir } from './temp.js';

// .github/workflows/release.yml, as far as it can be checked without a tag: the order of its steps, and the shell of the
// steps that sum and publish the program files, run here with a stand-in gh.

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const release = fs.readFileSync(path.join(ROOT, '.github', 'workflows', 'release.yml'), 'utf8');
const binaries = fs.readFileSync(path.join(ROOT, '.github', 'workflows', 'binaries.yml'), 'utf8');
const ARCHIVES = TARGETS.map((target) => `ksproxy-${target}.tar.gz`);

// The text of the run: | block of the step of that name.
function script(name) {
  const lines = release.split('\n');
  const at = lines.findIndex((line) => line.trim() === `- name: ${name}`);
  assert.notEqual(at, -1, name);
  const run = lines.findIndex((line, i) => i > at && line.trim() === 'run: |');
  const indent = lines[run].indexOf('run:') + 2;
  const body = [];
  for (const line of lines.slice(run + 1)) {
    if (line.trim() !== '' && line.length - line.trimStart().length < indent) break;
    body.push(line.slice(indent));
  }
  return body.join('\n');
}

// A folder with the files of names, a stand-in sha256sum (macOS may have none) and a stand-in gh that notes its words.
function world(names, { exists = false } = {}) {
  const dir = tempDir('ksp-rel-');
  fs.mkdirSync(path.join(dir, 'dist'));
  fs.mkdirSync(path.join(dir, 'bin'));
  for (const name of names) fs.writeFileSync(path.join(dir, 'dist', name), name);
  fs.writeFileSync(path.join(dir, 'bin', 'sha256sum'), `#!/bin/sh
for f in "$@"; do [ -f "$f" ] || exit 1; printf '%064d  %s\\n' 0 "$f"; done
`, { mode: 0o755 });
  fs.writeFileSync(path.join(dir, 'bin', 'gh'), `#!/bin/sh
printf '%s\\n' "$*" >> "${dir}/gh.log"
[ "$2" = view ] && exit ${exists ? 0 : 1}
exit 0
`, { mode: 0o755 });
  const run = (name) => spawnSync('bash', ['-eo', 'pipefail', '-c', script(name)], {
    cwd: dir, encoding: 'utf8', env: { PATH: `${path.join(dir, 'bin')}:/usr/bin:/bin`, TAG: 'v1.2.3', REPO: 'o/r' },
  });
  const gh = () => fs.readFileSync(path.join(dir, 'gh.log'), 'utf8').trim().split('\n');
  return { dir, run, gh };
}

test('the files are built and tried before anything is published', () => {
  assert.match(release, /\n  binaries:\n    uses: \.\/\.github\/workflows\/binaries\.yml\n/);
  assert.match(release, /\n  publish:\n    needs: binaries\n/);
  const order = ['Check tag against package.json', 'Test', 'Fetch the program files', 'Sum the program files', 'Publish to npm', 'Create GitHub release'];
  const places = order.map((name) => release.indexOf(`- name: ${name}\n`));
  assert.ok(places.every((at) => at !== -1), places.join());
  assert.deepEqual([...places].sort((a, b) => a - b), places);
});

test('each runner keeps its packed file under a name of its own, only after it was tried', () => {
  assert.match(binaries, /node scripts\/test-binary\.mjs[\s\S]*actions\/upload-artifact@[0-9a-f]{40}/);
  assert.match(binaries, /name: ksproxy-\$\{\{ matrix\.target \}\}\n\s+path: dist\/ksproxy-\$\{\{ matrix\.target \}\}\.tar\.gz\n\s+if-no-files-found: error\n/);
  assert.match(release, /actions\/download-artifact@[0-9a-f]{40}\n\s+with:\n\s+pattern: ksproxy-\*\n\s+path: dist\n\s+merge-multiple: true\n/);
});

test('SHA256SUMS names all four files, and one that is missing stops the release', () => {
  const all = world(ARCHIVES);
  assert.equal(all.run('Sum the program files').status, 0);
  const sums = fs.readFileSync(path.join(all.dir, 'dist', 'SHA256SUMS'), 'utf8').trim().split('\n');
  assert.deepEqual(sums.map((line) => line.split('  ')[1]).sort(), [...ARCHIVES].sort());
  for (const missing of ARCHIVES) {
    assert.notEqual(world(ARCHIVES.filter((one) => one !== missing)).run('Sum the program files').status, 0, missing);
  }
});

test('the release gets the four files and SHA256SUMS, also when it exists already', () => {
  for (const exists of [false, true]) {
    const w = world(ARCHIVES, { exists });
    assert.equal(w.run('Sum the program files').status, 0);
    const done = w.run('Create GitHub release');
    assert.equal(done.status, 0, done.stderr);
    const said = w.gh().find((line) => /^release (upload|create) /.test(line));
    // gh release create with files makes a draft first: one that stopped there is published by the next run.
    assert.equal(w.gh().at(-1) === 'release edit v1.2.3 --repo o/r --draft=false', exists, w.gh().join(' | '));
    assert.ok(said.startsWith(exists ? 'release upload v1.2.3 ' : 'release create v1.2.3 '), said);
    for (const name of [...ARCHIVES, 'SHA256SUMS']) assert.ok(said.includes(` dist/${name}`), `${name}: ${said}`);
    assert.ok(said.includes('--repo o/r'), said);
    assert.equal(said.includes(exists ? '--clobber' : '--verify-tag'), true, said);
  }
});

test('the release workflow has no comments', () => {
  assert.ok(!/^\s*#|\s#\s/m.test(release));
});
