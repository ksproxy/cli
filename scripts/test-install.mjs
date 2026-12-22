// Installs the built archive of this machine with site/install.sh, as a release of it would be installed:
// node scripts/test-install.mjs DIST. The script runs with the sh and the tools of this machine, in a made-up home;
// only curl is a stand-in, which gives the files of a made-up release: the archive and a SHA256SUMS over it.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { targetOf } from './build-binary.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const version = JSON.parse(fs.readFileSync(path.join(ROOT, 'package.json'), 'utf8')).version;
const name = `ksproxy-${targetOf()}.tar.gz`;
const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'ksproxy-install-try-'));
try {
  const [bin, home, release] = ['bin', 'home', 'release'].map((one) => path.join(dir, one));
  for (const one of [bin, home, release]) fs.mkdirSync(one);
  fs.copyFileSync(path.join(path.resolve(process.argv[2]), name), path.join(release, name));
  const sum = crypto.createHash('sha256').update(fs.readFileSync(path.join(release, name))).digest('hex');
  fs.writeFileSync(path.join(release, 'SHA256SUMS'), `${sum}  ${name}\n`);
  fs.writeFileSync(path.join(bin, 'curl'), `#!/bin/sh
while [ $# -gt 0 ]; do
  case $1 in
    -o) out=$2; shift 2 ;;
    -w) shift 2 ;;
    -*) shift ;;
    *) url=$1; shift ;;
  esac
done
cp "$RELEASE/\${url##*/}" "$out" || exit 22
printf 200
`, { mode: 0o755 });
  const env = { HOME: home, PATH: `${bin}:/usr/bin:/bin`, RELEASE: release };
  execFileSync('sh', [path.join(ROOT, 'site', 'install.sh')], { env, stdio: ['ignore', 'inherit', 'inherit'] });
  const said = execFileSync(path.join(home, '.local', 'bin', 'ksproxy'), ['--version'], { env, encoding: 'utf8' });
  assert.equal(said.trim(), version);
  console.log(`ok: install.sh installs the built file, and it says ${version}`);
} finally {
  fs.rmSync(dir, { recursive: true, force: true });
}
