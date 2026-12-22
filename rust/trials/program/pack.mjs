// Writes and packs the four platform packages and the main one, as section 8 of the plan says, under made-up names.
// node pack.mjs --out DIR --binary PLATFORM=FILE... [--stubs] [--version X.Y.Z]
// --stubs gives each platform without a file a script that only fails, so that all four packages exist.
// DIR gets the folders, their .tgz files and packages.json, which registry.mjs serves. Nothing is published.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';

export const NAME = '@example/tool';
export const PLATFORMS = ['darwin-arm64', 'darwin-x64', 'linux-arm64', 'linux-x64'];
const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, '..', '..', '..');
const LICENSE = path.join(ROOT, 'LICENSE');
const { repository } = JSON.parse(fs.readFileSync(path.join(ROOT, 'package.json'), 'utf8'));
const PUBLISHED = { license: 'MIT', repository, publishConfig: { access: 'public' } };

const { values } = parseArgs({
  options: { out: { type: 'string' }, binary: { type: 'string', multiple: true, default: [] }, stubs: { type: 'boolean' }, version: { type: 'string', default: '1.0.0' } },
});
if (values.out === undefined) throw new Error('pack.mjs needs --out DIR');
const out = path.resolve(values.out);
const files = Object.fromEntries(values.binary.map((word) => [word.slice(0, word.indexOf('=')), path.resolve(word.slice(word.indexOf('=') + 1))]));
for (const platform of Object.keys(files)) if (!PLATFORMS.includes(platform)) throw new Error(`no such platform: ${platform}`);
const { version } = values;
const packed = [];

function pack(folder, manifest) {
  fs.writeFileSync(path.join(folder, 'package.json'), `${JSON.stringify(manifest, null, 2)}\n`);
  fs.copyFileSync(LICENSE, path.join(folder, 'LICENSE'));
  const [{ filename, files: listed }] = JSON.parse(execFileSync('npm', ['pack', '--json', '--ignore-scripts', '--pack-destination', out], { cwd: folder, encoding: 'utf8' }));
  packed.push({ manifest, file: filename, modes: Object.fromEntries(listed.map((one) => [one.path, (one.mode & 0o777).toString(8)])) });
}

fs.rmSync(out, { recursive: true, force: true });
for (const platform of PLATFORMS) {
  if (files[platform] === undefined && !values.stubs) throw new Error(`no --binary for ${platform}, and no --stubs`);
  const folder = path.join(out, platform);
  const program = path.join(folder, 'bin', 'ksproxy');
  fs.mkdirSync(path.dirname(program), { recursive: true });
  if (files[platform] === undefined) fs.writeFileSync(program, '#!/bin/sh\necho "a stub, not a program" >&2\nexit 99\n');
  else fs.copyFileSync(files[platform], program);
  // An upload and download of an artifact on GitHub loses this bit.
  fs.chmodSync(program, 0o755);
  const [system, cpu] = platform.split('-');
  // preferUnplugged: Yarn 2 and later keep a package in its zip file, where no program can run.
  pack(folder, { name: `${NAME}-${platform}`, version, ...PUBLISHED, os: [system], cpu: [cpu], files: ['bin'], preferUnplugged: true });
}

const main = path.join(out, 'main');
fs.mkdirSync(path.join(main, 'bin'), { recursive: true });
fs.copyFileSync(path.join(HERE, 'npm', 'ksproxy.js'), path.join(main, 'bin', 'ksproxy.js'));
fs.chmodSync(path.join(main, 'bin', 'ksproxy.js'), 0o755);
pack(main, {
  name: NAME,
  version,
  ...PUBLISHED,
  type: 'module',
  bin: { ksptrial: 'bin/ksproxy.js' },
  files: ['bin'],
  engines: { node: '>=24' },
  os: ['darwin', 'linux'],
  cpu: ['arm64', 'x64'],
  optionalDependencies: Object.fromEntries(PLATFORMS.map((platform) => [`${NAME}-${platform}`, version])),
});
fs.writeFileSync(path.join(out, 'packages.json'), `${JSON.stringify(packed, null, 2)}\n`);
for (const one of packed) console.log(`${one.file} ${fs.statSync(path.join(out, one.file)).size} bytes ${JSON.stringify(one.modes)}`);
