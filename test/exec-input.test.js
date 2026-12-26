import test from 'node:test';
import assert from 'node:assert/strict';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { minimalEnv, run } from '../src/server/exec.js';

const fake = fileURLToPath(new URL('./fixtures/fake-client.js', import.meta.url));
const node = process.execPath;
const env = minimalEnv(process.env);
// Far more than a pipe holds, so that a child which does not read leaves most of it unwritten.
const BIG = 4 * 1024 * 1024;

const report = (result) => JSON.parse(result.stdout);

test('run: input reaches the child whole on a pipe, with newlines and multi-byte UTF-8, and never on its command line', async () => {
  const statement = "select 'café', '中文', '\u{1F600}';\nselect 2;\n";
  const result = await run(node, [fake, 'stdin'], { env, input: statement, timeoutMs: 20000 });
  assert.equal(result.exitCode, 0, result.stderr);
  assert.equal(result.spawnError, null);
  const seen = report(result);
  assert.equal(seen.stdinKind, 'pipe');
  assert.equal(seen.stdin, statement);
  assert.equal(seen.stdinBytes, Buffer.byteLength(statement));
  assert.deepEqual(seen.argv, ['stdin']);

  const line = 'insert into t values (1, éè中\u{1F600});\n';
  const large = line.repeat(Math.ceil((BIG / 4) / Buffer.byteLength(line)));
  const whole = await run(node, [fake, 'stdin'], { env, input: large, timeoutMs: 20000, maxBytes: BIG * 2 });
  assert.equal(whole.exitCode, 0, whole.stderr);
  assert.equal(whole.truncated, false);
  const seenLarge = report(whole);
  assert.equal(seenLarge.stdinBytes, Buffer.byteLength(large));
  assert.equal(seenLarge.stdin, large);
});

test('run: an empty input is a pipe that ends at once', async () => {
  const result = await run(node, [fake, 'stdin'], { env, input: '', timeoutMs: 20000 });
  assert.equal(result.exitCode, 0, result.stderr);
  assert.deepEqual(report(result), {
    argv: ['stdin'], stdinKind: 'pipe', stdinBytes: 0, stdin: '',
  });
});

test('run: without input, or with input undefined, stdin is /dev/null and the child sees its end at once', async () => {
  for (const options of [{ env, timeoutMs: 20000 }, { env, timeoutMs: 20000, input: undefined }]) {
    const result = await run(node, [fake, 'stdin'], options);
    assert.equal(result.exitCode, 0, result.stderr);
    assert.equal(result.timedOut, false);
    assert.deepEqual(report(result), {
      argv: ['stdin'], stdinKind: 'character device', stdinBytes: 0, stdin: '',
    });
  }
});

test('run: a child that exits without reading its input gives its own exit code and output, not an error', async () => {
  const result = await run(node, [fake, 'leave'], { env, input: 'x'.repeat(BIG), timeoutMs: 20000 });
  assert.equal(result.spawnError, null);
  assert.equal(result.timedOut, false);
  assert.equal(result.exitCode, 4);
  assert.equal(result.stdout, 'stdin is a pipe, left unread\n');
  assert.equal(result.stderr, '');
});

test('run: a program that cannot be started is reported the same way with input', async () => {
  const missing = await run(path.join('/tmp', 'ks-no-such-program-xyz'), [], { env, input: 'x'.repeat(BIG) });
  assert.equal(missing.exitCode, null);
  assert.match(missing.spawnError, /ENOENT/);
  const thrown = await run(node, ['bad\0argument'], { env, input: 'select 1;' });
  assert.equal(thrown.exitCode, null);
  assert.ok(thrown.spawnError !== null);
});

test('run: with inherit, input is not used and the child shares the terminal as before', async () => {
  const result = await run(node, ['-e', 'process.exit(5)'], {
    env, inherit: true, input: 'select 1;', timeoutMs: 20000,
  });
  assert.equal(result.spawnError, null);
  assert.equal(result.exitCode, 5);
});
