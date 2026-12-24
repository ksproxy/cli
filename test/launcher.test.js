import './guard.js';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { tempDir } from './temp.js';

// npm/main/bin/ksproxy.js, the launcher of the npm package of the Rust version, in a made-up node_modules with a shell
// script in place of the program file.

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const LAUNCHER = path.join(ROOT, 'npm', 'main', 'bin', 'ksproxy.js');
const PLATFORM = `${process.platform}-${process.arch}`;
const NO_EXECVE = '--import=data:text/javascript,process.execve=undefined';
const PROGRAM = `#!/bin/sh
case $1 in
  wait) echo "ready $$"; exec sleep 30 ;;
  echo) cat; exit 0 ;;
esac
echo "pid $$"
for word in "$@"; do echo "arg $word"; done
echo "env $MADE_UP"
exit 7
`;

function install({ platform = true, file = true } = {}) {
  const modules = path.join(tempDir('ksp-launch-'), 'node_modules', '@ksproxy');
  const main = path.join(modules, 'cli', 'bin', 'ksproxy.js');
  fs.mkdirSync(path.dirname(main), { recursive: true });
  fs.copyFileSync(LAUNCHER, main);
  fs.chmodSync(main, 0o755);
  fs.writeFileSync(path.join(modules, 'cli', 'package.json'), '{"name":"@ksproxy/cli","type":"module"}\n');
  if (platform) {
    const own = path.join(modules, `cli-${PLATFORM}`);
    fs.mkdirSync(path.join(own, 'bin'), { recursive: true });
    fs.writeFileSync(path.join(own, 'package.json'), `{"name":"@ksproxy/cli-${PLATFORM}"}\n`);
    if (file) fs.writeFileSync(path.join(own, 'bin', 'ksproxy'), PROGRAM, { mode: 0o755 });
  }
  return main;
}

const env = (more = {}) => ({ PATH: `${path.dirname(process.execPath)}:/usr/bin:/bin`, MADE_UP: 'value', ...more });
const run = (command, args, more, input) => spawnSync(command, args, { env: env(more), encoding: 'utf8', input, timeout: 60000 });
const missing = (platform) => `ksproxy: the program file for ${platform} is missing: run npm install -g @ksproxy/cli without --omit=optional, or use install.sh\n`;

// Runs until the program says ready, then signals the process that was started.
async function signalled(command, args, more, signal) {
  const child = spawn(command, args, { env: env(more), stdio: ['ignore', 'pipe', 'pipe'] });
  let out = '';
  let err = '';
  child.stderr.on('data', (data) => { err += data; });
  const ended = new Promise((resolve) => { child.on('exit', (code, got) => resolve({ code, signal: got })); });
  await new Promise((resolve) => {
    child.stdout.on('data', (data) => { out += data; if (out.includes('\n')) resolve(); });
  });
  child.kill(signal);
  return { ...(await ended), started: child.pid, program: Number(out.split(' ')[1]), err };
}

test('the program takes the place of the launcher, with its words, environment and exit code', () => {
  const main = install();
  const got = run(main, ['mcp', 'two words']);
  assert.equal(got.status, 7, got.stderr);
  assert.equal(got.stdout, `pid ${got.pid}\narg mcp\narg two words\nenv value\n`);
  assert.equal(got.stderr, '');
});

test('the agent line of a Node install goes on working', () => {
  const main = install();
  const got = run(process.execPath, ['--disable-sigusr1', main, 'mcp']);
  assert.equal(got.status, 7, got.stderr);
  assert.equal(got.stdout, `pid ${got.pid}\narg mcp\nenv value\n`);
  assert.equal(got.stderr, '');
});

test('standard input and output are those of the program', () => {
  const got = run(install(), ['echo'], {}, 'first line\nlast, without a newline');
  assert.equal(got.status, 0, got.stderr);
  assert.equal(got.stdout, 'first line\nlast, without a newline');
});

test('a signal reaches the program', async () => {
  const got = await signalled(install(), ['wait'], {}, 'SIGTERM');
  assert.equal(got.program, got.started);
  assert.equal(got.signal, 'SIGTERM', got.err);
});

test('without process.execve: a child, its exit code and its standard input', () => {
  const main = install();
  const more = { NODE_OPTIONS: NO_EXECVE };
  const got = run(main, ['mcp'], more);
  assert.equal(got.status, 7, got.stderr);
  assert.notEqual(got.stdout.split('\n')[0], `pid ${got.pid}`);
  assert.equal(run(main, ['echo'], more, 'text').stdout, 'text');
});

test('without process.execve: a signal is passed on, and the launcher ends by the one that ended the program', async () => {
  for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP', 'SIGQUIT', 'SIGUSR2']) {
    const got = await signalled(install(), ['wait'], { NODE_OPTIONS: NO_EXECVE }, signal);
    assert.notEqual(got.program, got.started);
    assert.equal(got.signal, signal, got.err);
    assert.throws(() => process.kill(got.program, 0), { code: 'ESRCH' }, signal);
  }
});

test('without the platform package, or without its file: one line and exit code 1', () => {
  for (const main of [install({ platform: false }), install({ file: false })]) {
    const got = run(main, ['--version']);
    assert.equal(got.status, 1);
    assert.equal(got.stdout, '');
    assert.equal(got.stderr, missing(PLATFORM));
  }
});

// A file without the run bit, as on a disk that is mounted noexec: execve would end node with its own stack trace.
test('a program file that cannot be run: one line and exit code 1, with and without process.execve', () => {
  const main = install();
  const file = fs.realpathSync(path.join(path.dirname(main), '..', '..', `cli-${PLATFORM}`, 'bin', 'ksproxy'));
  fs.chmodSync(file, 0o644);
  for (const more of [{}, { NODE_OPTIONS: NO_EXECVE }]) {
    const got = run(main, ['--version'], more);
    assert.equal(got.status, 1, got.stderr);
    assert.equal(got.stdout, '');
    assert.equal(got.stderr, `ksproxy: cannot start ${file}: it cannot be run (EACCES)\n`);
  }
});

test('another system gets the same line, with its name', () => {
  const other = "Object.defineProperty(process,'arch',{value:'riscv64'})";
  const got = run(install(), ['--version'], { NODE_OPTIONS: `--import=data:text/javascript,${encodeURIComponent(other)}` });
  assert.equal(got.status, 1);
  assert.equal(got.stderr, missing(`${process.platform}-riscv64`));
});
