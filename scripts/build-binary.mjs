// Builds the program file of ksproxy for the machine it runs on: Node's own program of one fixed version, downloaded
// from nodejs.org and checked against its SHASUMS256.txt, with ksproxy bundled into one module by esbuild and put into
// it by node --build-sea. Run it with npm ci --ignore-scripts first: node scripts/build-binary.mjs [--out DIR].
// It writes DIR/ksproxy-PLATFORM (to try) and DIR/ksproxy-PLATFORM.tar.gz (for the release).
import { execFileSync } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { ICON_ASSET, ICON_SOURCE } from '../src/start-screen/install-icons.js';
import { ASSET_PREFIX, PAGE_DIR, pageFiles } from '../src/web/page-process.js';

export const NODE_VERSION = '26.15.1';
export const TARGETS = ['darwin-arm64', 'darwin-x64', 'linux-x64', 'linux-arm64'];
const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const NODE_DOWNLOADS = `https://nodejs.org/dist/v${NODE_VERSION}`;
// What each .tar.gz holds, at its top level.
export const ARCHIVE_FILES = ['ksproxy', 'LICENSE', 'LICENSE-node'];

export function targetOf(platform = process.platform, arch = process.arch) {
  const target = `${platform}-${arch}`;
  if (!TARGETS.includes(target)) throw new Error(`no program file for ${target}: only ${TARGETS.join(', ')}`);
  return target;
}

export const nodeArchive = (target) => `node-v${NODE_VERSION}-${target}.tar.gz`;

// The SHA-256 of data, which sums, the text of SHASUMS256.txt, must give for name.
export function checkedSum(data, sums, name) {
  const line = sums.split('\n').find((one) => one.endsWith(`  ${name}`));
  if (line === undefined) throw new Error(`${name} is not named in SHASUMS256.txt`);
  const sum = crypto.createHash('sha256').update(data).digest('hex');
  if (line.slice(0, line.indexOf(' ')) !== sum) throw new Error(`${name} does not match SHASUMS256.txt`);
  return sum;
}

// The config of node --build-sea. The flag of the shebang of bin/ksproxy.js goes into the program, and NODE_OPTIONS
// stays read, as by node. The assets are the page files, under the names that assetFiles reads, and the font of the icons.
export function seaConfig({ main, output, executable }) {
  const assets = Object.fromEntries(Object.keys(pageFiles()).map((name) => [`${ASSET_PREFIX}${name}`, path.join(PAGE_DIR, ...name.split('/'))]));
  assets[ICON_ASSET] = ICON_SOURCE;
  return {
    main, mainFormat: 'module', output, executable, useCodeCache: true,
    execArgv: ['--disable-sigusr1'], execArgvExtension: 'env', disableExperimentalSEAWarning: true, assets,
  };
}

// The words of tar that give every file of an archive to root, so that an unpack as root leaves no file that a user of
// this machine with the number of the builder could replace.
export function ownerFlags(target) {
  return target.startsWith('darwin') ? ['--uid', '0', '--gid', '0', '--numeric-owner'] : ['--owner=0', '--group=0', '--numeric-owner'];
}

async function download(name) {
  const response = await fetch(`${NODE_DOWNLOADS}/${name}`);
  if (!response.ok) throw new Error(`${NODE_DOWNLOADS}/${name}: HTTP ${response.status}`);
  return Buffer.from(await response.arrayBuffer());
}

// Node of NODE_VERSION for this machine, unpacked into cache: { node, licence }.
async function fetchNode(target, cache) {
  const name = nodeArchive(target);
  const data = await download(name);
  checkedSum(data, (await download('SHASUMS256.txt')).toString('utf8'), name);
  const archive = path.join(cache, name);
  fs.writeFileSync(archive, data);
  execFileSync('tar', ['-xzf', archive, '-C', cache]);
  const folder = path.join(cache, name.slice(0, -'.tar.gz'.length));
  return { node: path.join(folder, 'bin', 'node'), licence: path.join(folder, 'LICENSE') };
}

async function bundle(outfile) {
  const { build } = await import('esbuild');
  await build({
    entryPoints: [path.join(ROOT, 'bin', 'ksproxy.js')], bundle: true, platform: 'node', format: 'esm', target: 'node26', outfile,
  });
}

export async function buildBinary({ out, target = targetOf(), say = console.log }) {
  const work = fs.mkdtempSync(path.join(os.tmpdir(), 'ksproxy-build-'));
  try {
    fs.mkdirSync(out, { recursive: true });
    const { node, licence } = await fetchNode(target, work);
    const main = path.join(work, 'ksproxy.mjs');
    await bundle(main);
    const output = path.join(out, `ksproxy-${target}`);
    const config = path.join(work, 'sea.json');
    fs.writeFileSync(config, JSON.stringify(seaConfig({ main, output, executable: node })));
    execFileSync(node, ['--build-sea', config], { stdio: 'inherit' });
    fs.chmodSync(output, 0o755);
    // macOS runs no program with a broken signature; an ad hoc one needs no account of Apple.
    if (target.startsWith('darwin')) execFileSync('codesign', ['--force', '--sign', '-', output], { stdio: 'inherit' });
    const stage = path.join(work, 'stage');
    fs.mkdirSync(stage);
    fs.copyFileSync(output, path.join(stage, 'ksproxy'));
    fs.chmodSync(path.join(stage, 'ksproxy'), 0o755);
    fs.copyFileSync(path.join(ROOT, 'LICENSE'), path.join(stage, 'LICENSE'));
    fs.copyFileSync(licence, path.join(stage, 'LICENSE-node'));
    const archive = `${output}.tar.gz`;
    // COPYFILE_DISABLE: without it the tar of macOS adds a ._ file beside each file.
    execFileSync('tar', [...ownerFlags(target), '-czf', archive, '-C', stage, ...ARCHIVE_FILES], { env: { ...process.env, COPYFILE_DISABLE: '1' } });
    say(`${output}\n${archive}`);
    return { output, archive };
  } finally {
    fs.rmSync(work, { recursive: true, force: true });
  }
}

if (process.argv[1] && fs.realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const at = process.argv.indexOf('--out');
  await buildBinary({ out: path.resolve(at === -1 ? 'dist' : process.argv[at + 1]) });
}
