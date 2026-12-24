import './guard.js';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { TARGETS } from '../scripts/build-binary.mjs';
import { TRIPLES } from '../scripts/build-rust.mjs';
import { tempDir } from './temp.js';

// .github/workflows/release-rust.yml, the release of a version that holds "-", as far as it can be checked without a
// tag: which release runs, the order of the jobs, and the shell of its steps, run here with stand-in npm and gh.

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const read = (name) => fs.readFileSync(path.join(ROOT, '.github', 'workflows', name), 'utf8');
const release = read('release.yml');
const rust = read('release-rust.yml');
const ARCHIVES = TARGETS.map((target) => `ksproxy-${target}.tar.gz`);
const PLATFORM_PACKAGES = TARGETS.map((target) => `@ksproxy/cli-${target}`);

function job(name) {
  const at = rust.indexOf(`\n  ${name}:\n`);
  assert.notEqual(at, -1, name);
  const rest = rust.slice(at + 1);
  const end = rest.slice(1).search(/\n {2}[a-z][a-z-]*:\n/);
  return end === -1 ? rest : rest.slice(0, end + 1);
}

function script(name) {
  const lines = rust.split('\n');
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

// A stand-in npm: view and pack find the names of published; a pack of a name of late fails that many times first.
function world({ published = [], late = {}, exists = false } = {}) {
  const dir = tempDir('ksp-rrel-');
  for (const one of ['dist', 'bin', 'packed', 'late']) fs.mkdirSync(path.join(dir, one));
  for (const name of ARCHIVES) fs.writeFileSync(path.join(dir, 'dist', name), name);
  for (const [name, times] of Object.entries(late)) fs.writeFileSync(path.join(dir, 'late', name.replace('@ksproxy/', '')), String(times));
  fs.writeFileSync(path.join(dir, 'published'), published.map((one) => `${one}@1.2.3-alpha.1\n`).join(''));
  const tool = (name, text) => fs.writeFileSync(path.join(dir, 'bin', name), `#!/bin/sh\n${text}`, { mode: 0o755 });
  tool('sha256sum', 'for f in "$@"; do [ -f "$f" ] || exit 1; printf \'%064d  %s\\n\' 0 "$f"; done\n');
  tool('sleep', 'exit 0\n');
  tool('gh', `printf '%s\\n' "$*" >> '${dir}/gh.log'\n[ "$2" = view ] && exit ${exists ? 0 : 1}\nexit 0\n`);
  tool('npm', `printf '%s\\n' "$*" >> '${dir}/npm.log'
case $1 in
  view) grep -qxF "$2" '${dir}/published' || exit 1 ;;
  publish) exit 0 ;;
  pack)
    name=\${2#@ksproxy/}; name=\${name%@*}; left='${dir}/late/'$name
    if [ -f "$left" ] && [ "$(cat "$left")" -gt 0 ]; then echo $(( $(cat "$left") - 1 )) > "$left"; exit 1; fi ;;
esac
exit 0
`);
  const run = (name, more = {}) => spawnSync('bash', ['-eo', 'pipefail', '-c', script(name)], {
    cwd: dir, encoding: 'utf8', timeout: 60000,
    env: { PATH: `${path.join(dir, 'bin')}:/usr/bin:/bin`, TAG: 'v1.2.3-alpha.1', REPO: 'o/r', VERSION: '1.2.3-alpha.1', DIST_TAG: 'alpha', ...more },
  });
  const log = (name) => (fs.existsSync(path.join(dir, `${name}.log`)) ? fs.readFileSync(path.join(dir, `${name}.log`), 'utf8').trim().split('\n') : []);
  return { dir, run, npm: () => log('npm'), gh: () => log('gh') };
}

test('a version with "-" takes the Rust release, any other the Node release as before', () => {
  assert.match(release, /\n  binaries:\n    uses: \.\/\.github\/workflows\/binaries\.yml\n    if: \$\{\{ !contains\(github\.ref_name, '-'\) \}\}\n/);
  assert.match(release, /\n  rust:\n    if: \$\{\{ contains\(github\.ref_name, '-'\) \}\}\n    uses: \.\/\.github\/workflows\/release-rust\.yml\n    permissions:\n      contents: write\n      id-token: write\n/);
  assert.match(release, /\n  publish:\n    needs: binaries\n    runs-on: ubuntu-latest\n/);
  assert.match(rust, /\non:\n  workflow_call:\n\npermissions:\n  contents: read\n/);
});

test('nothing is published before the Rust tests passed and the packages were tried on all four systems', () => {
  assert.match(job('check'), /cargo test --workspace --locked --no-fail-fast/);
  assert.match(job('pack'), /needs: build\n/);
  assert.match(job('try'), /needs: pack\n/);
  assert.match(job('publish'), /needs: \[check, try\]\n/);
  for (const name of ['check', 'build', 'pack', 'try']) assert.doesNotMatch(job(name), /npm publish|gh release|id-token/, name);
});

test('each of the four runners builds its own file, tries it as packed, and tries the packages', () => {
  const runners = { 'darwin-arm64': 'macos-15', 'darwin-x64': 'macos-15-intel', 'linux-x64': 'ubuntu-24.04', 'linux-arm64': 'ubuntu-24.04-arm' };
  for (const target of TARGETS) {
    assert.ok(job('build').includes(`- target: ${target}\n            triple: ${TRIPLES[target]}\n            runner: ${runners[target]}\n`), target);
    assert.ok(job('try').includes(runners[target]), target);
  }
  assert.match(job('build'), /node scripts\/build-rust\.mjs[\s\S]*test-binary\.mjs unpacked\/ksproxy[\s\S]*test-install\.mjs dist[\s\S]*upload-artifact/);
  assert.match(job('try'), /node scripts\/test-npm\.mjs packed\n[\s\S]*node-version: 22\.14\.0\n[\s\S]*node scripts\/test-npm\.mjs packed\n/);
  const { engines } = JSON.parse(fs.readFileSync(path.join(ROOT, 'npm', 'main', 'package.json'), 'utf8'));
  assert.equal(engines.node, '^22.14.0 || >=23.7.0');
  assert.match(job('build'), /vtool -show-build unpacked\/ksproxy/);
});

test('the tag must be v plus the version of package.json and of Cargo.toml', () => {
  const { version } = JSON.parse(fs.readFileSync(path.join(ROOT, 'package.json'), 'utf8'));
  const run = (TAG) => spawnSync('bash', ['-eo', 'pipefail', '-c', script('Check the tag against package.json and Cargo.toml')], {
    cwd: ROOT, encoding: 'utf8', env: { PATH: `${path.dirname(process.execPath)}:/usr/bin:/bin`, TAG },
  });
  assert.equal(run(`v${version}`).status, 0, run(`v${version}`).stderr);
  assert.notEqual(run(`v${version}-alpha.1`).status, 0);
});

test('the npm tag is the word after "-", alpha or beta, and nothing else', () => {
  for (const [TAG, want] of [['v1.2.3-alpha.1', 'alpha'], ['v1.2.3-beta.12', 'beta'], ['v1.2.3-rc.1', null], ['v1.2.3', null]]) {
    const w = world();
    const got = w.run('Read the version and the npm tag', { TAG, GITHUB_ENV: path.join(w.dir, 'env') });
    assert.equal(got.status === 0, want !== null, `${TAG}: ${got.stderr}`);
    if (want !== null) assert.equal(fs.readFileSync(path.join(w.dir, 'env'), 'utf8'), `VERSION=${TAG.slice(1)}\nDIST_TAG=${want}\n`);
  }
});

const publishes = (w) => w.npm().filter((line) => line.startsWith('publish '));
const tarball = (name) => `./packed/${name.replace('@', '').replace('/', '-')}-1.2.3-alpha.1.tgz`;

test('the four platform packages are published first, with the npm tag and provenance, and @ksproxy/cli last', () => {
  const w = world();
  for (const step of ['Publish the platform packages', 'Publish @ksproxy/cli']) assert.equal(w.run(step).status, 0);
  assert.deepEqual(publishes(w), [...PLATFORM_PACKAGES, '@ksproxy/cli'].map((name) => `publish ${tarball(name)} --provenance --access public --tag alpha`));
  const places = ['Publish the platform packages', 'Wait until all four can be downloaded', 'Publish @ksproxy/cli', 'Create GitHub prerelease']
    .map((name) => rust.indexOf(`- name: ${name}\n`));
  assert.ok(places.every((at) => at !== -1), places.join());
  assert.deepEqual([...places].sort((a, b) => a - b), places);
});

test('a version that is on npm already is not published again', () => {
  const w = world({ published: [PLATFORM_PACKAGES[0], PLATFORM_PACKAGES[2], '@ksproxy/cli'] });
  for (const step of ['Publish the platform packages', 'Publish @ksproxy/cli']) assert.equal(w.run(step).status, 0);
  assert.deepEqual(publishes(w).map((line) => line.split(' ')[1]), [tarball(PLATFORM_PACKAGES[1]), tarball(PLATFORM_PACKAGES[3])]);
});

test('the wait ends when all four were downloaded, and stops the release after too long', () => {
  const late = world({ late: { [PLATFORM_PACKAGES[1]]: 3 } });
  const got = late.run('Wait until all four can be downloaded');
  assert.equal(got.status, 0, got.stderr);
  const asked = late.npm().map((line) => line.split(' ')[1]);
  assert.deepEqual([...new Set(asked)], PLATFORM_PACKAGES.map((name) => `${name}@1.2.3-alpha.1`));
  assert.equal(asked.length, 7);
  const never = world({ late: { [PLATFORM_PACKAGES[3]]: 1000 } });
  assert.notEqual(never.run('Wait until all four can be downloaded').status, 0);
});

test('a prerelease on GitHub with the four files and SHA256SUMS, also when it exists already', () => {
  for (const exists of [false, true]) {
    const w = world({ exists });
    assert.equal(w.run('Sum the program files').status, 0);
    const done = w.run('Create GitHub prerelease');
    assert.equal(done.status, 0, done.stderr);
    const said = w.gh().find((line) => /^release (upload|create) /.test(line));
    for (const name of [...ARCHIVES, 'SHA256SUMS']) assert.ok(said.includes(` dist/${name}`), `${name}: ${said}`);
    assert.ok(said.startsWith(exists ? 'release upload v1.2.3-alpha.1 ' : 'release create v1.2.3-alpha.1 '), said);
    if (exists) assert.equal(w.gh().at(-1), 'release edit v1.2.3-alpha.1 --repo o/r --draft=false --prerelease');
    else assert.ok(said.includes('--prerelease') && said.includes('--verify-tag'), said);
  }
});

test('the workflow has no comments', () => {
  assert.ok(!/^\s*#|\s#\s/m.test(rust));
});
