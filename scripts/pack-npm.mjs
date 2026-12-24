// Packs the five npm packages of the Rust version from the four packed program files (scripts/build-rust.mjs):
// node scripts/pack-npm.mjs DIST OUT. OUT gets one .tgz for each package and packages.json, which names them in the
// order in which they are published: the four platform packages, then @ksproxy/cli. Nothing is published here.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { TARGETS } from './build-binary.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const readJson = (...parts) => JSON.parse(fs.readFileSync(path.join(...parts), 'utf8'));

export function packNpm({ dist, out, say = console.log }) {
  const root = readJson(ROOT, 'package.json');
  const { version, license, repository, homepage, bugs, author, publishConfig } = root;
  const shared = { version, license, repository, homepage, bugs, author, publishConfig };
  const work = fs.mkdtempSync(path.join(os.tmpdir(), 'ksproxy-pack-'));
  try {
    fs.mkdirSync(out, { recursive: true });
    const packed = [];
    const pack = (folder, manifest) => {
      fs.writeFileSync(path.join(folder, 'package.json'), `${JSON.stringify(manifest, null, 2)}\n`);
      const words = ['pack', '--json', '--ignore-scripts', '--pack-destination', path.resolve(out)];
      const [{ filename, files }] = JSON.parse(execFileSync('npm', words, { cwd: folder, encoding: 'utf8' }));
      const modes = Object.fromEntries(files.map((one) => [one.path, (one.mode & 0o777).toString(8)]).sort());
      packed.push({ manifest, file: filename, modes });
      say(`${filename} ${JSON.stringify(modes)}`);
    };
    const copy = (from, to, mode) => {
      fs.copyFileSync(from, to);
      fs.chmodSync(to, mode);
    };

    for (const target of TARGETS) {
      const folder = path.join(work, target);
      const unpacked = path.join(work, `${target}-archive`);
      for (const one of [path.join(folder, 'bin'), unpacked]) fs.mkdirSync(one, { recursive: true });
      execFileSync('tar', ['-xzf', path.resolve(dist, `ksproxy-${target}.tar.gz`), '-C', unpacked], { stdio: 'pipe' });
      copy(path.join(unpacked, 'ksproxy'), path.join(folder, 'bin', 'ksproxy'), 0o755);
      for (const name of ['LICENSE', 'LICENSE-third-party']) copy(path.join(unpacked, name), path.join(folder, name), 0o644);
      pack(folder, { ...readJson(ROOT, 'npm', target, 'package.json'), ...shared });
    }

    const folder = path.join(work, 'main');
    fs.mkdirSync(path.join(folder, 'bin'), { recursive: true });
    copy(path.join(ROOT, 'npm', 'main', 'bin', 'ksproxy.js'), path.join(folder, 'bin', 'ksproxy.js'), 0o755);
    for (const name of ['README.md', 'LICENSE', 'CHANGELOG.md']) copy(path.join(ROOT, name), path.join(folder, name), 0o644);
    pack(folder, {
      ...readJson(ROOT, 'npm', 'main', 'package.json'),
      ...shared,
      description: root.description,
      keywords: root.keywords,
      optionalDependencies: Object.fromEntries(TARGETS.map((target) => [`@ksproxy/cli-${target}`, version])),
    });
    fs.writeFileSync(path.join(out, 'packages.json'), `${JSON.stringify(packed, null, 2)}\n`);
    return packed;
  } finally {
    fs.rmSync(work, { recursive: true, force: true });
  }
}

if (process.argv[1] && fs.realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  packNpm({ dist: path.resolve(process.argv[2]), out: path.resolve(process.argv[3]) });
}
