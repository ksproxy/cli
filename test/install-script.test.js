import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { tempDir } from './temp.js';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const SCRIPT = fs.readFileSync(path.join(ROOT, 'site', 'install.sh'), 'utf8');
const NPM = 'npm install -g @ksproxy/cli';
const BASE = 'https://github.com/ksproxy/cli/releases';
const LINUX = 'ksproxy-linux-x64.tar.gz';
const NAMES = ['ksproxy-darwin-arm64.tar.gz', 'ksproxy-darwin-x64.tar.gz', LINUX, 'ksproxy-linux-arm64.tar.gz'];

function which(name) {
  for (const dir of process.env.PATH.split(path.delimiter)) {
    const file = path.join(dir, name);
    if (fs.existsSync(file) && fs.statSync(file).isFile()) return file;
  }
  return null;
}

const SHELLS = [['dash'], ['bash', '--posix']]
  .filter(([name]) => which(name))
  .map(([name, ...args]) => ({ label: [name, ...args].join(' '), file: which(name), args }));

function program(file, lines) {
  fs.writeFileSync(file, `#!/bin/sh\n${lines}\n`, { mode: 0o755 });
}

// The stand-in for curl serves a local folder laid out as the download part of the releases, and notes each address.
// As on GitHub, a release file is behind a redirect, so without -L nothing of it arrives; and as curl does, without -f
// a refusal is a success whose text is saved.
const CURL = `out=
url=
code=
fail=
follow=
while [ $# -gt 0 ]; do
  case $1 in
    -o) out=$2; shift ;;
    -w) code=yes; shift ;;
    -*)
      case $1 in *f*) fail=yes ;; esac
      case $1 in *L*) follow=yes ;; esac
      ;;
    *) url=$1 ;;
  esac
  shift
done
printf '%s\\n' "$url" >> "$FAKE_ROOT/calls"
status() { [ -z "$code" ] || printf '%s' "$1"; }
refuse() {
  status "$1"
  if [ -z "$fail" ]; then echo 'Not Found' > "$out"; exit 0; fi
  echo "curl: (22) The requested URL returned error: $1" >&2
  exit 22
}
if [ -z "$follow" ]; then : > "$out"; status 302; exit 0; fi
file=$FAKE_ROOT/releases\${url#${BASE}}
case $FAKE_MODE:\${url##*/} in
  offline:*) status 000; echo 'curl: (6) Could not resolve host: github.com' >&2; exit 6 ;;
  cut:*.tar.gz) head -c 20 "$file" > "$out"; status 200; echo 'curl: (18) transfer closed' >&2; exit 18 ;;
  HUP:*.tar.gz | INT:*.tar.gz | TERM:*.tar.gz) head -c 20 "$file" > "$out"; kill "-$FAKE_MODE" "$PPID"; exit 1 ;;
  limit:*) refuse 403 ;;
esac
[ -f "$file" ] || refuse 404
cat "$file" > "$out"
status 200`;

const TOOLS = ['uname', 'awk', 'tar', 'gzip', 'mktemp', 'mkdir', 'cp', 'mv', 'chmod', 'rm', 'grep', 'sed', 'cat', 'head', 'tr', 'sha256sum', 'shasum'];

// A machine of its own for one run: a home folder, a temporary folder, and a PATH that holds nothing but stand-ins and
// wrappers of the few programs that the script and the stand-ins use.
function machine({ os = 'Linux', arch = 'x86_64', libc = 'ldd (GNU libc) 2.36', macos = '14.4', without = [], home = 'home' } = {}) {
  const root = fs.realpathSync(tempDir('ksp-install-'));
  const bin = path.join(root, 'bin');
  const m = {
    root,
    bin,
    home: path.join(root, home),
    tmp: path.join(root, 'tmp'),
    releases: path.join(root, 'releases'),
  };
  for (const dir of [bin, m.home, m.tmp, m.releases]) fs.mkdirSync(dir, { recursive: true });
  for (const name of TOOLS) {
    const real = which(name);
    if (real && !without.includes(name)) program(path.join(bin, name), `exec "${real}" "$@"`);
  }
  program(path.join(bin, 'uname'), `case $1 in -m) echo '${arch}' ;; *) echo '${os}' ;; esac`);
  program(path.join(bin, 'ldd'), `echo '${libc}' >&2`);
  program(path.join(bin, 'sw_vers'), `echo '${macos}'`);
  if (!without.includes('curl')) program(path.join(bin, 'curl'), CURL);
  return m;
}

function ksproxy(version) {
  return `#!/bin/sh\necho ${version}\n`;
}

// Makes one release in the local folder: the archives, and SHA256SUMS over them.
// A release of Node holds LICENSE-node, one of the Rust version LICENSE-third-party: the script tells them apart by it.
function release(m, { version = '0.25.0', names = NAMES, body = ksproxy(version), latest = true, sums, rust = false } = {}) {
  const notices = rust ? 'LICENSE-third-party' : 'LICENSE-node';
  const src = fs.mkdtempSync(path.join(m.root, 'pack-'));
  fs.writeFileSync(path.join(src, 'ksproxy'), body, { mode: 0o755 });
  fs.writeFileSync(path.join(src, 'LICENSE'), 'made up\n');
  fs.writeFileSync(path.join(src, notices), 'made up\n');
  const dirs = [path.join(m.releases, 'download', `v${version}`)];
  if (latest) dirs.push(path.join(m.releases, 'latest', 'download'));
  for (const dir of dirs) {
    fs.mkdirSync(dir, { recursive: true });
    const lines = names.map((name) => {
      const file = path.join(dir, name);
      execFileSync('tar', ['-czf', file, '-C', src, 'ksproxy', 'LICENSE', notices]);
      return `${crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex')}  ${name}`;
    });
    fs.writeFileSync(path.join(dir, 'SHA256SUMS'), sums === undefined ? `${lines.join('\n')}\n` : sums);
  }
}

function run(m, shell, env = {}, script = SCRIPT) {
  const result = spawnSync(shell.file, shell.args, {
    input: script,
    encoding: 'utf8',
    cwd: m.root,
    timeout: 60000,
    env: { PATH: m.bin, HOME: m.home, TMPDIR: m.tmp, FAKE_ROOT: m.root, FAKE_MODE: '', ...env },
  });
  return { status: result.status, out: result.stdout, err: result.stderr, all: `${result.stdout}${result.stderr}` };
}

const target = (m) => path.join(m.home, '.local', 'bin', 'ksproxy');
const calls = (m) => {
  const file = path.join(m.root, 'calls');
  return fs.existsSync(file) ? fs.readFileSync(file, 'utf8').trim().split('\n') : [];
};

function assertNoLeftovers(m, dir = path.dirname(target(m))) {
  assert.deepEqual(fs.readdirSync(m.tmp), [], 'the temporary folder is empty');
  if (fs.existsSync(dir)) assert.deepEqual(fs.readdirSync(dir).filter((name) => name !== 'ksproxy'), []);
}

function assertFailed(m, result, ...patterns) {
  assert.notEqual(result.status, 0, result.all);
  for (const pattern of patterns) assert.match(result.err, pattern);
  assertNoLeftovers(m);
}

assert.ok(SHELLS.length > 0, 'dash or bash is needed');

for (const shell of SHELLS) {
  const it = (name, body) => test(`install.sh (${shell.label}): ${name}`, body);

  it('installs the newest release into ~/.local/bin and says how to add it to PATH', () => {
    const m = machine();
    release(m);
    const result = run(m, shell);
    assert.equal(result.status, 0, result.all);
    assert.equal(execFileSync(target(m), { encoding: 'utf8' }), '0.25.0\n');
    assert.equal(fs.statSync(target(m)).mode & 0o777, 0o755);
    assert.match(result.out, /Installed ksproxy 0\.25\.0/);
    assert.ok(result.out.includes(`export PATH="${path.dirname(target(m))}:$PATH"`), result.out);
    assert.deepEqual(calls(m), [`${BASE}/latest/download/SHA256SUMS`, `${BASE}/latest/download/${LINUX}`]);
    assert.deepEqual(fs.readdirSync(m.home), ['.local'], 'no shell file is written');
    assertNoLeftovers(m);
  });

  it('says nothing about PATH when the folder is on it', () => {
    for (const end of ['', '/']) {
      const m = machine();
      release(m);
      const result = run(m, shell, { PATH: `${m.bin}:${path.dirname(target(m))}${end}` });
      assert.equal(result.status, 0, result.all);
      assert.doesNotMatch(result.all, /export PATH/);
    }
  });

  for (const [os, arch, name] of [
    ['Darwin', 'arm64', 'ksproxy-darwin-arm64.tar.gz'],
    ['Darwin', 'x86_64', 'ksproxy-darwin-x64.tar.gz'],
    ['Linux', 'x86_64', LINUX],
    ['Linux', 'aarch64', 'ksproxy-linux-arm64.tar.gz'],
  ]) {
    it(`takes ${name} on ${os} ${arch}`, () => {
      const m = machine({ os, arch });
      release(m);
      const result = run(m, shell);
      assert.equal(result.status, 0, result.all);
      assert.equal(calls(m)[1], `${BASE}/latest/download/${name}`);
    });
  }

  it('takes the Apple silicon file in a shell under Rosetta, where uname says x86_64', () => {
    for (const [translated, name] of [['echo 1', 'ksproxy-darwin-arm64.tar.gz'], ['echo 0', 'ksproxy-darwin-x64.tar.gz'], ['exit 1', 'ksproxy-darwin-x64.tar.gz']]) {
      const m = machine({ os: 'Darwin', arch: 'x86_64' });
      program(path.join(m.bin, 'sysctl'), translated);
      release(m);
      const result = run(m, shell);
      assert.equal(result.status, 0, result.all);
      assert.equal(calls(m)[1], `${BASE}/latest/download/${name}`, translated);
    }
  });

  it('takes KSPROXY_VERSION with or without a v', () => {
    for (const asked of ['0.25.0', 'v0.25.0']) {
      const m = machine();
      release(m, { latest: false });
      release(m, { version: '0.26.0' });
      const result = run(m, shell, { KSPROXY_VERSION: asked });
      assert.equal(result.status, 0, result.all);
      assert.equal(execFileSync(target(m), { encoding: 'utf8' }), '0.25.0\n');
      assert.equal(calls(m)[0], `${BASE}/download/v0.25.0/SHA256SUMS`);
    }
  });

  it('replaces an older file by a rename, in KSPROXY_INSTALL_DIR with a space in its name', () => {
    const m = machine();
    release(m);
    const dir = path.join(m.root, 'my tools', 'bin');
    fs.mkdirSync(dir, { recursive: true });
    const file = path.join(dir, 'ksproxy');
    program(file, 'echo 0.24.0');
    const old = fs.openSync(file, 'r');
    const result = run(m, shell, { KSPROXY_INSTALL_DIR: dir });
    assert.equal(result.status, 0, result.all);
    assert.equal(execFileSync(file, { encoding: 'utf8' }), '0.25.0\n');
    // A rename leaves the old file as it was for a ksproxy that runs: writing into it would cut it.
    assert.equal(fs.readFileSync(old, 'utf8'), '#!/bin/sh\necho 0.24.0\n');
    fs.closeSync(old);
    assert.ok(result.out.includes(`export PATH="${dir}:$PATH"`), result.out);
    assertNoLeftovers(m, dir);
  });

  it('takes a relative KSPROXY_INSTALL_DIR and names the whole path', () => {
    const m = machine();
    release(m);
    const result = run(m, shell, { KSPROXY_INSTALL_DIR: 'tools' });
    assert.equal(result.status, 0, result.all);
    assert.ok(result.out.includes(`export PATH="${path.join(m.root, 'tools')}:$PATH"`), result.out);
  });

  it('works with shasum where there is no sha256sum, and the other way round', () => {
    for (const without of ['sha256sum', 'shasum']) {
      if (!which(without === 'sha256sum' ? 'shasum' : 'sha256sum')) continue;
      const m = machine({ without: [without] });
      release(m);
      const result = run(m, shell);
      assert.equal(result.status, 0, result.all);
    }
  });

  it('stops without sha256sum and shasum', () => {
    const m = machine({ without: ['sha256sum', 'shasum'] });
    release(m);
    assertFailed(m, run(m, shell), /sha256sum or shasum/);
    assert.ok(!fs.existsSync(target(m)));
  });

  it('stops on a wrong sum and changes nothing', () => {
    const m = machine();
    release(m, { sums: `${'0'.repeat(64)}  ${LINUX}\n` });
    fs.mkdirSync(path.dirname(target(m)), { recursive: true });
    program(target(m), 'echo 0.24.0');
    assertFailed(m, run(m, shell), /does not match SHA256SUMS/, /Nothing was changed/);
    assert.equal(execFileSync(target(m), { encoding: 'utf8' }), '0.24.0\n');
  });

  it('stops when SHA256SUMS has no line for the file, and does not download it', () => {
    const m = machine({ os: 'Darwin', arch: 'x86_64' });
    release(m, { names: NAMES.filter((name) => !name.includes('darwin-x64')) });
    assertFailed(m, run(m, shell), /no program file for this system/, /ksproxy-darwin-x64\.tar\.gz/);
    assert.match(run(m, shell).err, new RegExp(NPM));
    assert.ok(!calls(m).some((url) => url.endsWith('.tar.gz')));
    assert.ok(!fs.existsSync(path.join(m.home, '.local')));
  });

  it('says so for a release without program files', () => {
    for (const env of [{}, { KSPROXY_VERSION: '0.24.0' }]) {
      const m = machine();
      const result = run(m, shell, env);
      assertFailed(m, result, /no program files for download \(SHA256SUMS was not found/, new RegExp(NPM));
      assert.match(result.err, env.KSPROXY_VERSION ? /v0\.24\.0/ : /newest release/);
      assert.doesNotMatch(result.err, /curl: \(22\)/);
    }
  });

  it('says so when the archive of a listed file is not there', () => {
    const m = machine();
    release(m);
    fs.rmSync(path.join(m.releases, 'latest', 'download', LINUX));
    assertFailed(m, run(m, shell), /no program files for download \(ksproxy-linux-x64\.tar\.gz was not found/, new RegExp(NPM));
  });

  it('says so when there is no network', () => {
    const m = machine();
    assertFailed(m, run(m, shell, { FAKE_MODE: 'offline' }), /Could not download/, /network/, /Could not resolve host/);
  });

  it('gives the HTTP status of another refusal', () => {
    const m = machine();
    release(m);
    assertFailed(m, run(m, shell, { FAKE_MODE: 'limit' }), /Could not download/, /HTTP 403/);
  });

  it('changes nothing when the download is cut', () => {
    const m = machine();
    release(m);
    assertFailed(m, run(m, shell, { FAKE_MODE: 'cut' }), /Could not download/);
    assert.ok(!fs.existsSync(target(m)));
  });

  for (const [signal, status] of [['HUP', 129], ['INT', 130], ['TERM', 143]]) {
    it(`removes its temporary files when it is stopped by ${signal}`, () => {
      const m = machine();
      release(m);
      const result = run(m, shell, { FAKE_MODE: signal });
      assert.equal(result.status, status, result.all);
      assertNoLeftovers(m);
      assert.ok(!fs.existsSync(target(m)));
    });
  }

  it('leaves no file in the folder when it fails before the rename', () => {
    const m = machine();
    release(m);
    program(path.join(m.bin, 'chmod'), 'exit 1');
    assertFailed(m, run(m, shell));
    assert.deepEqual(fs.readdirSync(path.dirname(target(m))), []);
  });

  it('keeps a warning of the program out of the version line', () => {
    const m = machine();
    release(m, { body: '#!/bin/sh\necho "a warning" >&2\necho 0.25.0\n' });
    const result = run(m, shell);
    assert.equal(result.status, 0, result.all);
    assert.match(result.out, /Installed ksproxy 0\.25\.0 in /);
  });

  it('runs nothing when the script itself is cut', () => {
    const m = machine();
    release(m);
    const whole = SCRIPT.trimEnd();
    assert.match(whole, /\nmain$/);
    const cuts = [whole.length - 1, whole.length - 3, whole.length - 'main'.length];
    for (let part = 1; part < 20; part += 1) cuts.push(Math.floor((whole.length * part) / 20));
    for (const cut of cuts) run(m, shell, {}, whole.slice(0, cut));
    assert.deepEqual(calls(m), []);
    assert.deepEqual(fs.readdirSync(m.home), []);
  });

  it('names a missing system library', () => {
    const m = machine();
    release(m, {
      body: '#!/bin/sh\necho "ksproxy: error while loading shared libraries: libatomic.so.1: cannot open shared object file" >&2\nexit 127\n',
    });
    const result = run(m, shell);
    assertFailed(m, result, /does not run/, /system library libatomic\.so\.1 is missing/, /libatomic1/);
  });

  it('says so when the installed file does not run', () => {
    const m = machine();
    release(m, { body: '#!/bin/sh\necho broken >&2\nexit 1\n' });
    const result = run(m, shell);
    assertFailed(m, result, /does not run/, /broken/);
    assert.doesNotMatch(result.err, /library/);
  });

  for (const [title, options, pattern] of [
    ['Windows', { os: 'MINGW64_NT-10.0-22631' }, /Windows/],
    ['another system', { os: 'FreeBSD' }, /FreeBSD/],
    ['another processor', { arch: 'armv7l' }, /armv7l/],
    ['macOS 10.11 on Intel', { os: 'Darwin', arch: 'x86_64', macos: '10.11.6' }, /10\.12/],
    ['macOS 10.15 on Apple silicon', { os: 'Darwin', arch: 'arm64', macos: '10.15' }, /11\.0/],
  ]) {
    it(`refuses ${title} with a plain message and downloads nothing`, () => {
      const m = machine(options);
      release(m);
      assertFailed(m, run(m, shell), pattern);
      assert.deepEqual(calls(m), []);
    });
  }

  for (const [title, options, pattern] of [
    ['Linux with musl', { libc: 'musl libc (x86_64)' }, /musl, such as Alpine[\s\S]*npm install -g/],
    ['macOS 13.4', { os: 'Darwin', arch: 'arm64', macos: '13.4.1' }, /13\.5 or later, and this is macOS 13\.4\.1/],
    ['macOS 12', { os: 'Darwin', arch: 'x86_64', macos: '12.7' }, /13\.5 or later/],
  ]) {
    it(`refuses the Node program file on ${title} and changes nothing`, () => {
      const m = machine(options);
      release(m);
      assertFailed(m, run(m, shell), pattern);
      assert.ok(!fs.existsSync(path.join(m.home, '.local')));
    });
  }

  for (const [title, options] of [
    ['Linux with musl', { libc: 'musl libc (x86_64)' }],
    ['macOS 11.0 on Apple silicon', { os: 'Darwin', arch: 'arm64', macos: '11.0' }],
    ['macOS 10.12 on Intel', { os: 'Darwin', arch: 'x86_64', macos: '10.12' }],
    ['macOS 12.7 on Intel', { os: 'Darwin', arch: 'x86_64', macos: '12.7' }],
  ]) {
    it(`installs the program file of the Rust version on ${title}`, () => {
      const m = machine(options);
      release(m, { version: '0.29.0-alpha.1', rust: true });
      const result = run(m, shell, { KSPROXY_VERSION: '0.29.0-alpha.1' });
      assert.equal(result.status, 0, result.all);
      assert.equal(execFileSync(target(m), { encoding: 'utf8' }), '0.29.0-alpha.1\n');
    });
  }

  it('takes macOS 13.5', () => {
    const m = machine({ os: 'Darwin', arch: 'arm64', macos: '13.5' });
    release(m);
    assert.equal(run(m, shell).status, 0);
  });

  it('says that curl is needed', () => {
    const m = machine({ without: ['curl'] });
    assertFailed(m, run(m, shell), /curl/, new RegExp(NPM));
  });
}
