import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { minimalEnv, run } from '../src/server/exec.js';
import { SECRET_COMMAND_MS, SECRET_MAX_BYTES, runSecretCommand } from '../src/secrets/secret-command.js';
import { withoutVariables } from '../src/start/start.js';
import { tempDir } from './temp.js';

const fake = fileURLToPath(new URL('./fixtures/fake-secret-cmd.js', import.meta.url));
const command = [process.execPath, fake];
const NAME = 'CLOUDFLARE_API_TOKEN';
const base = minimalEnv(process.env);

// The environment that makes the fake print these bytes (a string is taken as UTF-8), with more of its settings.
const envOf = (bytes, more = {}) => ({ ...base, FAKE_SECRET_OUT: Buffer.from(bytes).toString('base64'), ...more });
const out = (bytes, more = {}, options = {}) => runSecretCommand(NAME, command, { env: envOf(bytes, more), ...options });

async function until(check, ms = 20000) {
  const deadline = Date.now() + ms;
  while (!check()) {
    if (Date.now() > deadline) throw new Error('timed out waiting');
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
}

test('the limits are 120 seconds and 64 KiB', () => {
  assert.equal(SECRET_COMMAND_MS, 120000);
  assert.equal(SECRET_MAX_BYTES, 65536);
});

test('one line end is taken off the output and the rest is kept', async () => {
  assert.deepEqual(await out('abc\n'), { value: 'abc' });
  assert.deepEqual(await out('abc\r\n'), { value: 'abc' });
  assert.deepEqual(await out('abc\n\n'), { value: 'abc\n' });
  assert.deepEqual(await out(' a b '), { value: ' a b ' });
  assert.deepEqual(await out('abc\r'), { value: 'abc\r' });
  assert.deepEqual(await out('ab\ncd'), { value: 'ab\ncd' });
  assert.deepEqual(await out('café 中文 \u{1F600}\n'), { value: 'café 中文 \u{1F600}' });
  assert.deepEqual(await out('\uFEFFabc\n'), { value: '\uFEFFabc' });
});

test('an output that is empty or only a line end is printed nothing', async () => {
  const nothing = { error: `${NAME}: the command printed nothing` };
  assert.deepEqual(await out(''), nothing);
  assert.deepEqual(await out('\n'), nothing);
  assert.deepEqual(await out('\r\n'), nothing);
});

test('a command that fails gives its exit code', async () => {
  assert.deepEqual(await out('abc\n', { FAKE_SECRET_EXIT: '3' }), { error: `${NAME}: the command failed (exit code 3)` });
});

test('a command that runs past its time limit timed out', async () => {
  const result = await out('abc\n', { FAKE_SECRET_SLEEP_MS: '30000' }, { timeoutMs: 200 });
  assert.deepEqual(result, { error: `${NAME}: the command timed out after 0.2 seconds` });
});

test('a program that is not there could not start', async () => {
  const missing = path.join(tempDir('ksp-secret-cmd-'), 'no-such-program');
  const result = await runSecretCommand(NAME, [missing, 'read'], { env: base });
  assert.deepEqual(result, { error: `${NAME}: the command failed (it could not start)` });
});

test('a command killed from outside names the signal', async () => {
  const pidFile = path.join(tempDir('ksp-secret-cmd-'), 'pid');
  const pending = out('abc\n', { FAKE_SECRET_SLEEP_MS: '30000', FAKE_SECRET_PID_FILE: pidFile });
  await until(() => fs.existsSync(pidFile));
  process.kill(Number(fs.readFileSync(pidFile, 'utf8')), 'SIGKILL');
  assert.deepEqual(await pending, { error: `${NAME}: the command failed (signal SIGKILL)` });
});

test('a command that is stopped ends with the programs that it started', { timeout: 20000 }, async () => {
  const place = path.join(tempDir('ksp-secret-cmd-'), 'pid');
  const script = `(trap "" TERM; exec sh -c 'echo $$ > "$0.part"; mv "$0.part" "$0"; exec sleep 300' ${place}) | cat`;
  const controller = new AbortController();
  const pending = runSecretCommand(NAME, ['sh', '-c', script], { env: base, signal: controller.signal });
  await until(() => fs.existsSync(place));
  const pid = Number(fs.readFileSync(place, 'utf8'));
  controller.abort();
  assert.deepEqual(await pending, { error: `${NAME}: the command failed (signal SIGKILL)` });
  await until(() => {
    const got = spawnSync('ps', ['-o', 'stat=', '-p', String(pid)], { encoding: 'utf8' }).stdout.trim();
    return got === '' || got.startsWith('Z');
  });
});

test('an abort of the signal stops the command', async () => {
  const pidFile = path.join(tempDir('ksp-secret-cmd-'), 'pid');
  const controller = new AbortController();
  const pending = out('abc\n', { FAKE_SECRET_SLEEP_MS: '30000', FAKE_SECRET_PID_FILE: pidFile }, { signal: controller.signal });
  await until(() => fs.existsSync(pidFile));
  controller.abort();
  assert.deepEqual(await pending, { error: `${NAME}: the command failed (signal SIGKILL)` });
});

test('64 KiB is a value, more than 64 KiB, a NUL character or bytes that are not UTF-8 are refused', async () => {
  const unusable = { error: `${NAME}: the command printed more than 64 KiB, a NUL character or text that is not UTF-8` };
  const whole = 'x'.repeat(SECRET_MAX_BYTES);
  assert.deepEqual(await out(whole), { value: whole });
  assert.deepEqual(await out(`${whole}\n`), { value: whole });
  assert.deepEqual(await out(`${whole.slice(1)}\r\n`), { value: whole.slice(1) });
  assert.deepEqual(await out(`${whole}\r\n`), { value: whole });
  assert.deepEqual(await out(`${whole}x`), unusable);
  assert.deepEqual(await out(`${whole}x\n`), unusable);
  assert.deepEqual(await out(`${whole}\n\n`), unusable);
  assert.deepEqual(await out(`${whole}xy`), unusable);
  assert.deepEqual(await out(`${'é'.repeat(SECRET_MAX_BYTES / 2 - 1)}xyz`), unusable);
  assert.deepEqual(await out('y'.repeat(1024), { FAKE_SECRET_REPEAT: '1024' }), unusable);
  assert.deepEqual(await out('ab\u0000cd\n'), unusable);
  assert.deepEqual(await out(Buffer.from([0x61, 0xff, 0xfe, 0x0a])), unusable);
  assert.deepEqual(await out(Buffer.from([0xff, 0xfe])), unusable);
});

test('the output of a failed command is never in the result', async () => {
  for (const more of [{ FAKE_SECRET_EXIT: '3' }, { FAKE_SECRET_EXIT: '1' }]) {
    const result = await out('s3cr3t-value\n', more);
    assert.ok('error' in result);
    assert.equal(JSON.stringify(result).includes('s3cr3t-value'), false);
  }
  const unusable = await out('s3cr3t-value\u0000\n');
  assert.equal(JSON.stringify(unusable).includes('s3cr3t-value'), false);
});

test('the command gets no other credential', async () => {
  const envFile = path.join(tempDir('ksp-secret-cmd-'), 'env.json');
  const env = withoutVariables(envOf('abc\n', { JIRA_TOKEN: 'jira-secret', FAKE_SECRET_ENV_FILE: envFile }), ['JIRA_TOKEN']);
  assert.deepEqual(await runSecretCommand(NAME, command, { env }), { value: 'abc' });
  const names = JSON.parse(fs.readFileSync(envFile, 'utf8'));
  assert.equal(names.includes('JIRA_TOKEN'), false);
  assert.equal(names.includes('PATH'), true);
});

test('the command runs with the terminal, the limits and the program as given, with no shell', async () => {
  const seen = [];
  const runner = async (file, args, options) => {
    seen.push({ file, args, options });
    return run(process.execPath, [fake], options);
  };
  const env = envOf('abc\n');
  const controller = new AbortController();
  const result = await runSecretCommand(NAME, ['op', 'read', 'op://shop/cloudflare/credential'], {
    env, signal: controller.signal, runner,
  });
  assert.deepEqual(result, { value: 'abc' });
  assert.equal(seen.length, 1);
  assert.equal(seen[0].file, 'op');
  assert.deepEqual(seen[0].args, ['read', 'op://shop/cloudflare/credential']);
  assert.deepEqual(seen[0].options, {
    env, signal: controller.signal, timeoutMs: SECRET_COMMAND_MS, terminal: true, tree: true, maxBytes: SECRET_MAX_BYTES + 2, stopAtLimit: true,
  });
});

test('an output that did not end, as a child of the command still held it, is not taken as the secret', async () => {
  const childPidFile = path.join(tempDir('ksp-secret-cmd-'), 'child-pid');
  const result = await out('first-half', { FAKE_SECRET_LEFT_CHILD_MS: '1500', FAKE_SECRET_CHILD_PID_FILE: childPidFile });
  assert.deepEqual(result, { error: `${NAME}: the command failed (its output was not closed)` });
  assert.equal(JSON.stringify(result).includes('first-half'), false);
  const pid = Number(fs.readFileSync(childPidFile, 'utf8'));
  const alive = () => {
    try {
      process.kill(pid, 0);
      return true;
    } catch {
      return false;
    }
  };
  if (alive()) process.kill(pid, 'SIGKILL');
  await until(() => !alive());
});

test('a call without env is the caller\'s mistake: it throws and runs nothing', async () => {
  let called = 0;
  const runner = async () => {
    called += 1;
    return run(process.execPath, [fake], { env: base, terminal: true });
  };
  for (const options of [{ runner }, { runner, env: null }, { runner, env: 'PATH=/bin' }, { runner, env: ['PATH=/bin'] }]) {
    await assert.rejects(runSecretCommand(NAME, command, options), new TypeError('runSecretCommand needs env'));
  }
  await assert.rejects(runSecretCommand(NAME, command), new TypeError('runSecretCommand needs env'));
  assert.equal(called, 0);
});

// Without the terminal: the command's input is /dev/null, its standard error is kept away from ksproxy's, and the
// texts are those of a command run on the terminal.
const devNull = fs.statSync('/dev/null');
const inputOf = (file) => JSON.parse(fs.readFileSync(file, 'utf8'));
const off = (bytes, more = {}, options = {}) => out(bytes, more, { terminal: false, ...options });

test('the terminal is the default: terminal true gives the runner the options of before', { timeout: 20000 }, async () => {
  const seen = [];
  const runner = async (file, args, options) => {
    seen.push(options);
    return run(process.execPath, [fake], options);
  };
  const env = envOf('abc\n');
  const signal = new AbortController().signal;
  assert.deepEqual(await runSecretCommand(NAME, command, { env, signal, runner }), { value: 'abc' });
  assert.deepEqual(await runSecretCommand(NAME, command, { env, signal, runner, terminal: true }), { value: 'abc' });
  const before = {
    env, signal, timeoutMs: SECRET_COMMAND_MS, terminal: true, tree: true, maxBytes: SECRET_MAX_BYTES + 2, stopAtLimit: true,
  };
  assert.deepEqual(seen, [before, before]);
});

test('without the terminal the runner gets terminal false and keepStdout, with the same limits', { timeout: 20000 }, async () => {
  const seen = [];
  const runner = async (file, args, options) => {
    seen.push({ file, args, options });
    return run(process.execPath, [fake], options);
  };
  const env = envOf('abc\n');
  const signal = new AbortController().signal;
  const result = await runSecretCommand(NAME, ['op', 'read', 'op://shop/cloudflare/credential'], {
    env, signal, runner, terminal: false,
  });
  assert.deepEqual(result, { value: 'abc' });
  assert.deepEqual(seen, [{
    file: 'op',
    args: ['read', 'op://shop/cloudflare/credential'],
    options: {
      env, signal, timeoutMs: SECRET_COMMAND_MS, terminal: false, keepStdout: true, maxBytes: SECRET_MAX_BYTES + 2, stopAtLimit: true,
    },
  }]);
});

test('without the terminal the input of the command is /dev/null; with it, the input of this process', { timeout: 20000 }, async () => {
  const dir = tempDir('ksp-secret-cmd-');
  const stdinFile = path.join(dir, 'stdin.json');
  assert.deepEqual(await off('abc\n', { FAKE_SECRET_STDIN_FILE: stdinFile }), { value: 'abc' });
  const input = inputOf(stdinFile);
  assert.equal(input.characterDevice, true);
  assert.equal(input.rdev, devNull.rdev);
  assert.equal(input.ino, devNull.ino);
  fs.rmSync(stdinFile);
  assert.deepEqual(await out('abc\n', { FAKE_SECRET_STDIN_FILE: stdinFile }), { value: 'abc' });
  const own = fs.fstatSync(0);
  assert.deepEqual([inputOf(stdinFile).dev, inputOf(stdinFile).ino], [own.dev, own.ino]);
});

test('without the terminal the value is read again at each run', { timeout: 20000 }, async () => {
  const outFile = path.join(tempDir('ksp-secret-cmd-'), 'out');
  fs.writeFileSync(outFile, 'bad-value\n');
  assert.deepEqual(await off('', { FAKE_SECRET_OUT_FILE: outFile }), { value: 'bad-value' });
  fs.writeFileSync(outFile, 'good-value\n');
  assert.deepEqual(await off('', { FAKE_SECRET_OUT_FILE: outFile }), { value: 'good-value' });
});

test('without the terminal the texts are those of the terminal', { timeout: 20000 }, async () => {
  assert.deepEqual(await off('abc\n', { FAKE_SECRET_EXIT: '3' }), { error: `${NAME}: the command failed (exit code 3)` });
  assert.deepEqual(await off(''), { error: `${NAME}: the command printed nothing` });
  assert.deepEqual(await off('\n'), { error: `${NAME}: the command printed nothing` });
  const slow = await off('abc\n', { FAKE_SECRET_SLEEP_MS: '30000' }, { timeoutMs: 200 });
  assert.deepEqual(slow, { error: `${NAME}: the command timed out after 0.2 seconds` });
  const missing = path.join(tempDir('ksp-secret-cmd-'), 'no-such-program');
  assert.deepEqual(
    await runSecretCommand(NAME, [missing, 'read'], { env: base, terminal: false }),
    { error: `${NAME}: the command failed (it could not start)` },
  );
  const unusable = { error: `${NAME}: the command printed more than 64 KiB, a NUL character or text that is not UTF-8` };
  const whole = 'x'.repeat(SECRET_MAX_BYTES);
  assert.deepEqual(await off(`${whole}\n`), { value: whole });
  assert.deepEqual(await off(`${whole}x`), unusable);
  assert.deepEqual(await off('y'.repeat(1024), { FAKE_SECRET_REPEAT: '1024' }), unusable);
  assert.deepEqual(await off('ab\u0000cd\n'), unusable);
  assert.deepEqual(await off(Buffer.from([0x61, 0xff, 0xfe, 0x0a])), unusable);
  assert.deepEqual(await off('café\n'), { value: 'café' });
});

test('without the terminal a command killed from outside, or by the signal, names the signal', { timeout: 20000 }, async () => {
  const pidFile = path.join(tempDir('ksp-secret-cmd-'), 'pid');
  const pending = off('abc\n', { FAKE_SECRET_SLEEP_MS: '30000', FAKE_SECRET_PID_FILE: pidFile });
  await until(() => fs.existsSync(pidFile));
  process.kill(Number(fs.readFileSync(pidFile, 'utf8')), 'SIGKILL');
  assert.deepEqual(await pending, { error: `${NAME}: the command failed (signal SIGKILL)` });
  const stopFile = path.join(tempDir('ksp-secret-cmd-'), 'pid');
  const controller = new AbortController();
  const stopped = off('abc\n', { FAKE_SECRET_SLEEP_MS: '30000', FAKE_SECRET_PID_FILE: stopFile }, { signal: controller.signal });
  await until(() => fs.existsSync(stopFile));
  controller.abort();
  assert.deepEqual(await stopped, { error: `${NAME}: the command failed (signal SIGKILL)` });
});

test('without the terminal an output that did not end is not taken, and the child left behind is ended', { timeout: 20000 }, async () => {
  const childPidFile = path.join(tempDir('ksp-secret-cmd-'), 'child-pid');
  const result = await off('first-half', { FAKE_SECRET_LEFT_CHILD_MS: '1500', FAKE_SECRET_CHILD_PID_FILE: childPidFile });
  assert.deepEqual(result, { error: `${NAME}: the command failed (its output was not closed)` });
  const pid = Number(fs.readFileSync(childPidFile, 'utf8'));
  const alive = () => {
    try {
      process.kill(pid, 0);
      return true;
    } catch {
      return false;
    }
  };
  await until(() => !alive());
});

// A child process that runs one command with runSecretCommand and prints only the JSON of its result: what the
// command wrote on its standard error reaches the child's own standard error only when it runs on the terminal.
const CHILD = `
import { runSecretCommand } from ${JSON.stringify(new URL('../src/secrets/secret-command.js', import.meta.url).href)};
const said = 'stderr-made-up-4242 ' + process.argv[1];
const script = 'process.stderr.write(' + JSON.stringify(said) + '); process.stdout.write("s3cr3t-value"); process.exitCode = Number(process.argv[1]);';
const result = await runSecretCommand('CLOUDFLARE_API_TOKEN', [process.execPath, '-e', script, process.argv[2]], {
  env: { PATH: process.env.PATH }, terminal: process.argv[1] === 'on',
});
process.stdout.write(JSON.stringify(result));
`;

test('without the terminal the stderr of the command is in no output and no result; with it, it reaches the terminal', { timeout: 20000 }, async () => {
  const runChild = (mode, exit) => run(process.execPath, ['--input-type=module', '-e', CHILD, mode, exit], { env: base, timeoutMs: 20000 });
  for (const exit of ['0', '3']) {
    const quiet = await runChild('off', exit);
    assert.equal(quiet.exitCode, 0, quiet.stderr);
    assert.equal(quiet.stderr, '');
    assert.equal(quiet.stdout.includes('stderr-made-up-4242'), false);
    assert.deepEqual(JSON.parse(quiet.stdout), exit === '0' ? { value: 's3cr3t-value' } : { error: `${NAME}: the command failed (exit code 3)` });
    const shown = await runChild('on', exit);
    assert.equal(shown.exitCode, 0, shown.stderr);
    assert.equal(shown.stderr, 'stderr-made-up-4242 on');
    assert.equal(shown.stdout.includes('stderr-made-up-4242'), false);
  }
});

test('without the terminal a standard error past the limit stops the command as a standard output would', { timeout: 20000 }, async () => {
  const script = 'process.stderr.write("e".repeat(70000)); process.stdout.write("good-value"); setTimeout(() => {}, 30000);';
  const result = await runSecretCommand(NAME, [process.execPath, '-e', script], { env: base, terminal: false });
  assert.deepEqual(result, { error: `${NAME}: the command printed more than 64 KiB, a NUL character or text that is not UTF-8` });
});
