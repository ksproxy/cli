// Builds the program file of the Rust version of ksproxy for the machine it runs on:
// node scripts/build-rust.mjs [--out DIR]. It needs the toolchain of rust/rust-toolchain.toml with the target of this
// machine, and on Linux musl-gcc. It writes DIR/ksproxy-PLATFORM (to try) and DIR/ksproxy-PLATFORM.tar.gz (for the
// release and for the npm package of the platform), with the licence texts of what is in the program. The names are
// those of scripts/build-binary.mjs, so that the scripts that try a program file and site/install.sh take either one.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { ownerFlags, targetOf } from './build-binary.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const RUST = path.join(ROOT, 'rust');
const MUSL_NOTICE = '/usr/share/doc/musl/copyright';
const LICENCE_FILE = /^(licen[cs]e|copying|copyright|notice|unlicense)/i;
const ARCHIVE_FILES = ['ksproxy', 'LICENSE', 'LICENSE-third-party'];

export const TRIPLES = {
  'darwin-arm64': 'aarch64-apple-darwin',
  'darwin-x64': 'x86_64-apple-darwin',
  'linux-x64': 'x86_64-unknown-linux-musl',
  'linux-arm64': 'aarch64-unknown-linux-musl',
};

// The oldest macOS that the program is for: the lowest that Rust builds for.
const MACOS = { 'darwin-arm64': '11.0', 'darwin-x64': '10.12' };

export const cargoWords = (triple) => ['build', '--release', '--locked', '--target', triple, '-p', 'ksproxy'];

export function buildEnv(target, base = process.env) {
  const env = {
    ...base,
    // The source of AWS-LC that comes with the crate, never a library of the build machine.
    AWS_LC_SYS_USE_SYSTEM: '0',
    // The rule check catches a panic of the regex engine and then refuses the call.
    CARGO_PROFILE_RELEASE_PANIC: 'unwind',
    CARGO_PROFILE_RELEASE_STRIP: 'symbols',
  };
  if (target.startsWith('darwin')) env.MACOSX_DEPLOYMENT_TARGET = MACOS[target];
  if (target.startsWith('linux')) {
    const name = TRIPLES[target].replaceAll('-', '_');
    env[`CC_${name}`] = 'musl-gcc';
    // gcc on arm64 calls helpers of libgcc for atomics, which need a function that musl does not have.
    if (target === 'linux-arm64') env[`CFLAGS_${name}`] = '-mno-outline-atomics';
  }
  return env;
}

// version is that of package.json; toml is rust/Cargo.toml. The program says the second, the packages carry the first.
export function checkedVersion(version, toml) {
  const found = /^\[workspace\.package\]\n(?:(?!\[).*\n)*?version\s*=\s*"([^"]+)"/m.exec(toml);
  if (found === null) throw new Error('rust/Cargo.toml has no version in [workspace.package]');
  if (found[1] !== version) throw new Error(`package.json is version ${version} and rust/Cargo.toml is ${found[1]}`);
  return version;
}

export function isStatic(data) {
  if (data.subarray(0, 4).toString('latin1') !== '\x7fELF' || data[4] !== 2 || data[5] !== 1) throw new Error('not an ELF program of 64 bits');
  const [from, size, count] = [Number(data.readBigUInt64LE(32)), data.readUInt16LE(54), data.readUInt16LE(56)];
  // 3 is PT_INTERP, which names the loader of a program that is linked at run time.
  return !Array.from({ length: count }, (_, i) => data.readUInt32LE(from + size * i)).includes(3);
}

// The packages that cargo builds into ksproxy: all that it depends on, also to build, but not for its tests.
function builtFrom(metadata) {
  const byId = new Map(metadata.packages.map((one) => [one.id, one]));
  const nodes = new Map(metadata.resolve.nodes.map((one) => [one.id, one]));
  const start = metadata.packages.find((one) => one.name === 'ksproxy').id;
  const seen = new Set([start]);
  for (const id of seen) {
    for (const dep of nodes.get(id).deps) if (dep.dep_kinds.some((one) => one.kind !== 'dev')) seen.add(dep.pkg);
  }
  const own = new Set(metadata.workspace_members);
  return [...seen].filter((id) => !own.has(id)).map((id) => byId.get(id))
    .sort((a, b) => `${a.name} ${a.version}`.localeCompare(`${b.name} ${b.version}`, 'en'));
}

function licenceTexts(one) {
  const folder = path.dirname(one.manifest_path);
  return fs.readdirSync(folder, { withFileTypes: true })
    .filter((entry) => entry.isFile() && LICENCE_FILE.test(entry.name))
    .map((entry) => entry.name).sort()
    .map((name) => `--- ${name}\n\n${fs.readFileSync(path.join(folder, name), 'utf8').trim()}\n`);
}

const section = (title, texts) => `${'='.repeat(100)}\n${title}\n\n${texts.join('\n')}\n`;

// metadata is what cargo metadata prints. A crate that ships no licence file takes the texts of a crate of its own
// repository, and says so; with none there, the build stops.
export function thirdPartyText(metadata) {
  const packages = builtFrom(metadata);
  const texts = new Map(packages.map((one) => [one, licenceTexts(one)]));
  return packages.map((one) => {
    const title = `${one.name} ${one.version} (${one.license ?? 'see its files'})`;
    if (texts.get(one).length > 0) return section(title, texts.get(one));
    const sibling = packages.find((other) => one.repository !== null && other.repository === one.repository && texts.get(other).length > 0);
    if (sibling === undefined) throw new Error(`no licence text for ${title}`);
    const said = `The crate ships no licence file. Authors: ${one.authors.join(', ')}. These are the files of ${sibling.name} ${sibling.version}, of the same repository.\n`;
    return section(title, [said, ...texts.get(sibling)]);
  }).join('');
}

// What is in the program beside the crates: the standard library of Rust, and on Linux the C library musl.
function systemText(target, env, musl) {
  const sysroot = execFileSync('rustc', ['--print', 'sysroot'], { cwd: RUST, env, encoding: 'utf8' }).trim();
  const rust = ['MIT', 'Apache-2.0'].map((name) => `--- ${name}\n\n${fs.readFileSync(path.join(sysroot, 'share', 'doc', 'rust', 'licenses', `${name}.txt`), 'utf8').trim()}\n`);
  const parts = [section('The Rust standard library, by the contributors of the Rust project (MIT OR Apache-2.0)', rust)];
  if (target.startsWith('linux')) parts.push(section('musl, the C library (MIT)', [fs.readFileSync(musl, 'utf8')]));
  return parts.join('');
}

export function buildRust({ out, target = targetOf(), env = process.env, musl = MUSL_NOTICE, say = console.log }) {
  const version = JSON.parse(fs.readFileSync(path.join(ROOT, 'package.json'), 'utf8')).version;
  checkedVersion(version, fs.readFileSync(path.join(RUST, 'Cargo.toml'), 'utf8'));
  const triple = TRIPLES[target];
  const built = buildEnv(target, env);
  const cargo = (words, more = {}) => execFileSync('cargo', words, { cwd: RUST, env: built, ...more });
  const work = fs.mkdtempSync(path.join(os.tmpdir(), 'ksproxy-build-'));
  try {
    cargo(cargoWords(triple), { stdio: 'inherit' });
    const program = path.join(built.CARGO_TARGET_DIR ?? path.join(RUST, 'target'), triple, 'release', 'ksproxy');
    if (target.startsWith('linux') && !isStatic(fs.readFileSync(program))) throw new Error(`${program} is not static`);
    const metadata = JSON.parse(cargo(['metadata', '--format-version', '1', '--locked', '--filter-platform', triple], { encoding: 'utf8', maxBuffer: 1 << 28 }));
    fs.mkdirSync(out, { recursive: true });
    const output = path.join(out, `ksproxy-${target}`);
    fs.copyFileSync(program, output);
    fs.chmodSync(output, 0o755);
    // macOS runs no program with a broken signature; an ad hoc one needs no account of Apple.
    if (target.startsWith('darwin')) execFileSync('codesign', ['--force', '--sign', '-', output], { env: built, stdio: 'inherit' });
    fs.copyFileSync(output, path.join(work, 'ksproxy'));
    fs.chmodSync(path.join(work, 'ksproxy'), 0o755);
    fs.copyFileSync(path.join(ROOT, 'LICENSE'), path.join(work, 'LICENSE'));
    fs.writeFileSync(path.join(work, 'LICENSE-third-party'), thirdPartyText(metadata) + systemText(target, built, musl));
    const archive = `${output}.tar.gz`;
    // COPYFILE_DISABLE: without it the tar of macOS adds a ._ file beside each file.
    execFileSync('tar', [...ownerFlags(process.platform), '-czf', archive, '-C', work, ...ARCHIVE_FILES], { env: { ...process.env, COPYFILE_DISABLE: '1' } });
    say(`${output}\n${archive}`);
    return { output, archive };
  } finally {
    fs.rmSync(work, { recursive: true, force: true });
  }
}

if (process.argv[1] && fs.realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const at = process.argv.indexOf('--out');
  buildRust({ out: path.resolve(at === -1 ? 'dist' : process.argv[at + 1]) });
}
