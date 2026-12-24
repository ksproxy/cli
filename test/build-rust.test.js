import './guard.js';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { TARGETS } from '../scripts/build-binary.mjs';
import {
  TRIPLES, buildEnv, buildRust, cargoWords, checkedVersion, isStatic, thirdPartyText,
} from '../scripts/build-rust.mjs';
import { tempDir } from './temp.js';

// scripts/build-rust.mjs, which builds the program file of the Rust version. cargo, rustc and codesign are stand-ins:
// the real build runs on the runners of .github/workflows/release-rust.yml.

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const { version } = JSON.parse(fs.readFileSync(path.join(ROOT, 'package.json'), 'utf8'));
const write = (file, text, mode = 0o644) => {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, text, { mode });
  return file;
};

test('the four targets: Linux as static musl, macOS as it is', () => {
  assert.deepEqual(Object.keys(TRIPLES), TARGETS);
  assert.deepEqual(TRIPLES, {
    'darwin-arm64': 'aarch64-apple-darwin', 'darwin-x64': 'x86_64-apple-darwin',
    'linux-x64': 'x86_64-unknown-linux-musl', 'linux-arm64': 'aarch64-unknown-linux-musl',
  });
  assert.deepEqual(cargoWords('t'), ['build', '--release', '--locked', '--target', 't', '-p', 'ksproxy']);
});

test('the build never takes an AWS-LC of the machine and never aborts on a panic', () => {
  for (const target of TARGETS) {
    const env = buildEnv(target, { AWS_LC_SYS_USE_SYSTEM: '1', CARGO_PROFILE_RELEASE_PANIC: 'abort', KEPT: 'yes' });
    assert.equal(env.AWS_LC_SYS_USE_SYSTEM, '0');
    assert.equal(env.CARGO_PROFILE_RELEASE_PANIC, 'unwind');
    assert.equal(env.CARGO_PROFILE_RELEASE_STRIP, 'symbols');
    assert.equal(env.KEPT, 'yes');
  }
  assert.equal(buildEnv('linux-x64', {}).CC_x86_64_unknown_linux_musl, 'musl-gcc');
  assert.equal(buildEnv('linux-arm64', {}).CC_aarch64_unknown_linux_musl, 'musl-gcc');
  assert.equal(buildEnv('linux-arm64', {}).CFLAGS_aarch64_unknown_linux_musl, '-mno-outline-atomics');
  assert.equal(buildEnv('darwin-arm64', {}).CC_aarch64_apple_darwin, undefined);
  assert.equal(buildEnv('darwin-arm64', { MACOSX_DEPLOYMENT_TARGET: '15.0' }).MACOSX_DEPLOYMENT_TARGET, '11.0');
  assert.equal(buildEnv('darwin-x64', {}).MACOSX_DEPLOYMENT_TARGET, '10.12');
  assert.equal(buildEnv('linux-x64', {}).MACOSX_DEPLOYMENT_TARGET, undefined);
  assert.doesNotMatch(fs.readFileSync(path.join(ROOT, 'rust', 'Cargo.toml'), 'utf8'), /^\s*panic\s*=/m);
});

test('package.json and Cargo.toml must name the same version', () => {
  const toml = (own) => `[workspace]\nmembers = []\n\n[workspace.package]\nversion = "${own}"\n\n[dependencies.x]\nversion = "9.9.9"\n`;
  assert.equal(checkedVersion('1.2.3-alpha.1', toml('1.2.3-alpha.1')), '1.2.3-alpha.1');
  assert.throws(() => checkedVersion('1.2.3', toml('1.2.4')), /1\.2\.3.*1\.2\.4/);
  assert.throws(() => checkedVersion('1.2.3', '[workspace]\n'), /no version/);
  checkedVersion(version, fs.readFileSync(path.join(ROOT, 'rust', 'Cargo.toml'), 'utf8'));
});

// A little-endian ELF64 header with one program header of each type.
function elf(...types) {
  const data = Buffer.alloc(64 + 56 * types.length);
  data.write('\x7fELF', 'latin1');
  data[4] = 2;
  data[5] = 1;
  data.writeBigUInt64LE(64n, 32);
  data.writeUInt16LE(56, 54);
  data.writeUInt16LE(types.length, 56);
  types.forEach((type, i) => data.writeUInt32LE(type, 64 + 56 * i));
  return data;
}

test('isStatic: an ELF program that names no loader', () => {
  assert.equal(isStatic(elf(1, 2)), true);
  assert.equal(isStatic(elf(1, 3)), false);
  assert.throws(() => isStatic(Buffer.from('#!/bin/sh\n')), /not an ELF/);
});

// Made-up crates: the metadata of cargo, with a folder for each.
function crates(list) {
  const dir = tempDir('ksp-crates-');
  const packages = list.map(([name, more = {}]) => {
    const folder = path.join(dir, name);
    write(path.join(folder, 'Cargo.toml'), '');
    for (const [file, text] of Object.entries(more.files ?? {})) write(path.join(folder, file), text);
    return {
      id: name, name, version: '1.0.0', license: more.license ?? 'MIT', repository: more.repository ?? null,
      authors: ['Made Up'], manifest_path: path.join(folder, 'Cargo.toml'),
    };
  });
  const nodes = list.map(([name, more = {}]) => ({
    id: name,
    deps: Object.entries(more.deps ?? {}).map(([pkg, kind]) => ({ pkg, dep_kinds: [{ kind }] })),
  }));
  return { packages, workspace_members: ['ksproxy', 'own'], resolve: { nodes } };
}

test('the licence texts of every crate that the program is built from, and of no other', () => {
  const text = thirdPartyText(crates([
    ['ksproxy', { deps: { own: null, direct: null, tester: 'dev', builder: 'build' } }],
    ['own', { deps: { deep: null }, files: { LICENSE: 'our own' } }],
    ['direct', { files: { 'LICENSE-MIT': 'text of direct MIT', 'LICENSE-APACHE': 'text of direct Apache', 'README.md': 'readme' } }],
    ['deep', { repository: 'https://example.com/pair', files: { COPYING: 'text of deep', NOTICE: 'notice of deep' }, deps: { silent: null } }],
    ['silent', { repository: 'https://example.com/pair' }],
    ['tester', { files: { LICENSE: 'text of tester' } }],
    ['builder', { files: { LICENSE: 'text of builder' } }],
  ]));
  for (const part of ['direct 1.0.0', 'text of direct MIT', 'text of direct Apache', 'deep 1.0.0', 'notice of deep', 'builder 1.0.0', 'silent 1.0.0']) {
    assert.ok(text.includes(part), part);
  }
  for (const part of ['our own', 'readme', 'text of tester', 'own 1.0.0']) assert.ok(!text.includes(part), part);
  assert.match(text, /silent 1\.0\.0[^\n]*\n[^=]*no licence file[^=]*of deep 1\.0\.0[^=]*text of deep/);
});

test('a crate without a licence text, and without one of its repository, stops the build', () => {
  const metadata = crates([['ksproxy', { deps: { bare: null } }], ['bare', {}]]);
  assert.throws(() => thirdPartyText(metadata), /bare 1\.0\.0/);
});

// A tree with stand-ins for cargo, rustc and codesign.
function world(program) {
  const dir = tempDir('ksp-build-try-');
  const metadata = crates([['ksproxy', { deps: { dep: null } }], ['dep', { files: { LICENSE: 'text of dep' } }]]);
  write(path.join(dir, 'metadata.json'), JSON.stringify(metadata));
  fs.writeFileSync(path.join(dir, 'program'), program);
  write(path.join(dir, 'sysroot', 'share', 'doc', 'rust', 'licenses', 'MIT.txt'), 'the MIT text');
  write(path.join(dir, 'sysroot', 'share', 'doc', 'rust', 'licenses', 'Apache-2.0.txt'), 'the Apache text');
  const musl = write(path.join(dir, 'musl-copyright'), 'the musl notice');
  write(path.join(dir, 'bin', 'cargo'), `#!/bin/sh
echo "$* AWS=$AWS_LC_SYS_USE_SYSTEM in $(pwd)" >> '${dir}/log'
if [ "$1" = metadata ]; then cat '${dir}/metadata.json'; exit 0; fi
while [ "$1" != --target ]; do shift; done
mkdir -p "$CARGO_TARGET_DIR/$2/release" && cp '${dir}/program' "$CARGO_TARGET_DIR/$2/release/ksproxy"
`, 0o755);
  write(path.join(dir, 'bin', 'rustc'), `#!/bin/sh\necho '${dir}/sysroot'\n`, 0o755);
  write(path.join(dir, 'bin', 'codesign'), `#!/bin/sh\necho "codesign $*" >> '${dir}/log'\n`, 0o755);
  const env = { PATH: `${path.join(dir, 'bin')}:/usr/bin:/bin`, CARGO_TARGET_DIR: path.join(dir, 'target') };
  const build = (target) => buildRust({ out: path.join(dir, 'dist'), target, env, musl, say: () => {} });
  const log = () => fs.readFileSync(path.join(dir, 'log'), 'utf8');
  return { dir, build, log };
}

function unpacked(archive) {
  const dir = tempDir('ksp-un-');
  execFileSync('tar', ['-xzf', archive, '-C', dir]);
  return { names: fs.readdirSync(dir).sort(), read: (name) => fs.readFileSync(path.join(dir, name), 'utf8') };
}

test('a Linux build: the program and its archive, with the licences of the crates, of Rust and of musl', () => {
  const w = world(elf(1));
  const { output, archive } = w.build('linux-x64');
  assert.equal(output, path.join(w.dir, 'dist', 'ksproxy-linux-x64'));
  assert.equal(fs.statSync(output).mode & 0o777, 0o755);
  assert.equal(archive, `${output}.tar.gz`);
  const got = unpacked(archive);
  assert.deepEqual(got.names, ['LICENSE', 'LICENSE-third-party', 'ksproxy']);
  assert.equal(got.read('LICENSE'), fs.readFileSync(path.join(ROOT, 'LICENSE'), 'utf8'));
  for (const part of ['text of dep', 'the MIT text', 'the Apache text', 'the musl notice']) assert.ok(got.read('LICENSE-third-party').includes(part), part);
  assert.ok(w.log().includes(`build --release --locked --target x86_64-unknown-linux-musl -p ksproxy AWS=0 in ${path.join(ROOT, 'rust')}`), w.log());
  assert.ok(w.log().includes('metadata --format-version 1 --locked --filter-platform x86_64-unknown-linux-musl'), w.log());
  assert.ok(!w.log().includes('codesign'));
});

test('a Linux program that needs a loader stops the build', () => {
  assert.throws(() => world(elf(3)).build('linux-arm64'), /not static/);
});

test('a macOS build signs the file ad hoc, and says nothing of musl', () => {
  const w = world('a program of macOS');
  const { output, archive } = w.build('darwin-arm64');
  assert.ok(w.log().includes(`codesign --force --sign - ${output}\n`), w.log());
  assert.ok(!unpacked(archive).read('LICENSE-third-party').includes('the musl notice'));
});
