import test from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import { fileURLToPath } from 'node:url';
import { minimalEnv, run } from '../src/server/exec.js';

const fake = fileURLToPath(new URL('./fixtures/fake-client.js', import.meta.url));
const node = process.execPath;
const env = minimalEnv(process.env);

const groupOf = (pid) => execFileSync('ps', ['-o', 'pgid=', '-p', String(pid)], { encoding: 'utf8' }).trim();
const fileOf = (fd) => {
  const stat = fs.fstatSync(fd);
  return `${stat.dev}:${stat.ino}`;
};

// A child that prints, as JSON, its process group and the files of its standard input and standard error, writes a
// line on standard error, and exits.
const SHOW = `
const fs = require('node:fs');
const { execFileSync } = require('node:child_process');
const fileOf = (fd) => { const s = fs.fstatSync(fd); return s.dev + ':' + s.ino; };
const group = execFileSync('ps', ['-o', 'pgid=', '-p', String(process.pid)], { encoding: 'utf8' }).trim();
process.stderr.write('asked\\n');
process.stdout.write(JSON.stringify({ group, stdin: fileOf(0), stderr: fileOf(2) }));
`;

test('run with terminal: stdin and stderr are those of this process, stdout is captured, and the child shares the group', async () => {
  const result = await run(node, ['-e', SHOW], { env, terminal: true, timeoutMs: 20000 });
  assert.equal(result.spawnError, null);
  assert.equal(result.exitCode, 0);
  assert.equal(result.stderr, '');
  assert.equal(result.stderrBytes, 0);
  const seen = JSON.parse(result.stdout);
  assert.equal(seen.group, groupOf(process.pid));
  assert.equal(seen.stdin, fileOf(0));
  assert.equal(seen.stderr, fileOf(2));
  assert.ok(Buffer.isBuffer(result.stdoutBuffer));
  assert.equal(result.stdoutBuffer.toString('utf8'), result.stdout);
});

test('run with terminal: stdoutBuffer holds the exact bytes, also those that are not UTF-8', async () => {
  const bytes = [0x61, 0x00, 0xff, 0xfe, 0x0d, 0x0a, 0xc3, 0xa9];
  const result = await run(node, ['-e', `process.stdout.write(Buffer.from(${JSON.stringify(bytes)}))`], {
    env, terminal: true, timeoutMs: 20000,
  });
  assert.equal(result.exitCode, 0);
  assert.deepEqual([...result.stdoutBuffer], bytes);
});

test('run with terminal: input and inherit are not used', async () => {
  const result = await run(node, ['-e', SHOW], { env, terminal: true, inherit: true, input: 'select 1;', timeoutMs: 20000 });
  assert.equal(result.exitCode, 0);
  const seen = JSON.parse(result.stdout);
  assert.equal(seen.stdin, fileOf(0));
  assert.equal(seen.group, groupOf(process.pid));
});

test('run with terminal: an abort of the signal stops the child, before or during the run', async () => {
  const controller = new AbortController();
  const started = Date.now();
  const pending = run(node, ['-e', 'process.stdout.write("x"); setTimeout(() => {}, 30000)'], {
    env, terminal: true, signal: controller.signal, timeoutMs: 60000,
  });
  setTimeout(() => controller.abort(), 200);
  const result = await pending;
  assert.equal(result.signal, 'SIGKILL');
  assert.equal(result.timedOut, false);
  assert.ok(Date.now() - started < 20000);

  const already = await run(node, ['-e', 'setTimeout(() => {}, 30000)'], {
    env, terminal: true, signal: AbortSignal.abort(), timeoutMs: 60000,
  });
  assert.equal(already.signal, 'SIGKILL');
});

test('run with terminal: the time limit stops the child', async () => {
  const result = await run(node, ['-e', 'setTimeout(() => {}, 30000)'], { env, terminal: true, timeoutMs: 200 });
  assert.equal(result.timedOut, true);
  assert.equal(result.signal, 'SIGTERM');
});

test('run with terminal: the output limit stops the child', async () => {
  const result = await run(node, [fake, 'flood'], { env, terminal: true, maxBytes: 1000, stopAtLimit: true, timeoutMs: 20000 });
  assert.equal(result.truncated, true);
  assert.equal(result.timedOut, false);
  assert.equal(result.stdoutBuffer.length, 1000);
});

test('run with terminal: a program that cannot be started gives spawnError', async () => {
  const missing = await run('/nonexistent/ksp-no-such-program', [], { env, terminal: true });
  assert.equal(missing.exitCode, null);
  assert.match(missing.spawnError, /ENOENT/);
  const thrown = await run(node, ['bad\0argument'], { env, terminal: true });
  assert.ok(thrown.spawnError !== null);
});

test('run without terminal is unchanged: stdin is /dev/null, stderr is collected, no stdoutBuffer, its own group', async () => {
  const result = await run(node, [fake, 'stdin'], { env, timeoutMs: 20000 });
  assert.equal(result.exitCode, 0, result.stderr);
  assert.equal(JSON.parse(result.stdout).stdinKind, 'character device');
  assert.equal('stdoutBuffer' in result, false);
  const shown = await run(node, ['-e', SHOW], { env, timeoutMs: 20000 });
  assert.equal(shown.stderr, 'asked\n');
  assert.notEqual(JSON.parse(shown.stdout).group, groupOf(process.pid));
});

test('run with keepStdout and without terminal: stdoutBuffer holds the exact bytes, the rest is as without it', { timeout: 30000 }, async () => {
  const bytes = [0x61, 0x00, 0xff, 0xfe, 0x0d, 0x0a, 0xc3, 0xa9];
  const exact = await run(node, ['-e', `process.stdout.write(Buffer.from(${JSON.stringify(bytes)}))`], {
    env, keepStdout: true, timeoutMs: 20000,
  });
  assert.equal(exact.exitCode, 0);
  assert.deepEqual([...exact.stdoutBuffer], bytes);
  const result = await run(node, [fake, 'stdin'], { env, keepStdout: true, timeoutMs: 20000 });
  assert.equal(result.exitCode, 0, result.stderr);
  assert.equal(JSON.parse(result.stdout).stdinKind, 'character device');
  assert.equal(result.stdoutBuffer.toString('utf8'), result.stdout);
  const shown = await run(node, ['-e', SHOW], { env, keepStdout: true, timeoutMs: 20000 });
  assert.equal(shown.stderr, 'asked\n');
  assert.notEqual(JSON.parse(shown.stdout).group, groupOf(process.pid));
  const limited = await run(node, [fake, 'flood'], { env, keepStdout: true, maxBytes: 1000, stopAtLimit: true, timeoutMs: 20000 });
  assert.equal(limited.truncated, true);
  assert.equal(limited.stdoutBuffer.length, 1000);
});

test('run with keepStdout false is the run of before: no stdoutBuffer without terminal, one with it', { timeout: 30000 }, async () => {
  const off = await run(node, ['-e', 'process.stdout.write("x")'], { env, keepStdout: false, timeoutMs: 20000 });
  assert.equal('stdoutBuffer' in off, false);
  const terminal = await run(node, ['-e', 'process.stdout.write("x")'], { env, terminal: true, keepStdout: false, timeoutMs: 20000 });
  assert.equal(terminal.stdoutBuffer.toString('utf8'), 'x');
});
