import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  closeMaster, closeStaleSockets, openMaster, routeMasterStderr,
} from '../src/kinds/ssh/master.js';
import { run } from '../src/server/exec.js';
import { tempDir } from './temp.js';

const fakeSsh = fileURLToPath(new URL('./fixtures/fake-ssh.js', import.meta.url));
const dirs = [];
const folder = () => {
  const dir = fs.realpathSync(tempDir('ks-mr-'));
  dirs.push(dir);
  return dir;
};
after(() => {
  routeMasterStderr(null);
  for (const dir of dirs) fs.rmSync(dir, { recursive: true, force: true });
});

// An ssh that says two lines on standard error, as ssh does, then is the fake ssh. The lines hold a sign that moves the cursor.
function noisySsh(dir) {
  const file = path.join(dir, 'noisy-ssh.js');
  fs.writeFileSync(file, [
    '#!/usr/bin/env node',
    "const { spawnSync } = require('node:child_process');",
    "process.stderr.write('Warning: Permanently added a host\\n\\n\\u001b[2Jtwo\\n');",
    // The connection that stays in the background says one more thing later, on the standard error it inherited.
    "const { spawn } = require('node:child_process');",
    "spawn(process.execPath, ['-e', \"setTimeout(() => process.stderr.write('Timeout, server not responding\\\\r\\\\n'), 300)\"], { detached: true, stdio: ['ignore', 'ignore', 2] }).unref();",
    `const done = spawnSync(process.execPath, [${JSON.stringify(fakeSsh)}, ...process.argv.slice(2)], { stdio: 'inherit' });`,
    'process.exit(done.status);',
    '',
  ].join('\n'), { mode: 0o755 });
  return file;
}

const until = async (check, what) => {
  const end = Date.now() + 8000;
  while (!check()) {
    if (Date.now() > end) throw new Error(`timed out waiting for ${what}`);
    await new Promise((resolve) => { setTimeout(resolve, 30); });
  }
};

test('routeMasterStderr: the standard error of the ssh of a connection goes to the function, line by line, and the later words of the background connection too, each once', async () => {
  const dir = folder();
  const env = { ...process.env, KSPROXY_SSH: noisySsh(dir) };
  const socket = path.join(dir, 's.sock');
  const lines = [];
  routeMasterStderr((line) => lines.push(line));
  const opened = await openMaster({ socket, host: 'web1' }, env);
  assert.equal(opened.ok, true);
  assert.deepEqual(lines.slice(0, 2), ['Warning: Permanently added a host', '\u001b[2Jtwo']);
  await until(() => lines.includes('Timeout, server not responding'), 'the late line');
  await closeMaster({ socket, host: 'web1' }, env);
  // The reader of the first connection ends with its socket; an open again says only what is new.
  await new Promise((resolve) => { setTimeout(resolve, 1200); });
  const again = await openMaster({ socket, host: 'web1' }, env);
  assert.equal(again.ok, true);
  await until(() => lines.filter((line) => line === 'Timeout, server not responding').length === 2, 'the second late line');
  routeMasterStderr(null);
  assert.deepEqual(lines, [
    'Warning: Permanently added a host', '\u001b[2Jtwo', 'Timeout, server not responding',
    'Warning: Permanently added a host', '\u001b[2Jtwo', 'Timeout, server not responding',
  ]);
  await closeMaster({ socket, host: 'web1' }, env);
});

test('routeMasterStderr: at most 50 lines of a connection are given, then one line says that more were not shown', async () => {
  const dir = folder();
  const flood = path.join(dir, 'flood-ssh.js');
  fs.writeFileSync(flood, [
    '#!/usr/bin/env node',
    "const { spawnSync } = require('node:child_process');",
    "if (process.argv.includes('-M')) process.stderr.write(`${'banner line\\n'.repeat(80)}${'x'.repeat(70000)}\\n`);",
    `const done = spawnSync(process.execPath, [${JSON.stringify(fakeSsh)}, ...process.argv.slice(2)], { stdio: 'inherit' });`,
    'process.exit(done.status);',
    '',
  ].join('\n'), { mode: 0o755 });
  const env = { ...process.env, KSPROXY_SSH: flood };
  const socket = path.join(dir, 's.sock');
  const lines = [];
  routeMasterStderr((line) => lines.push(line));
  assert.equal((await openMaster({ socket, host: 'web1' }, env)).ok, true);
  await closeMaster({ socket, host: 'web1' }, env);
  await until(() => lines.includes('more lines of the ssh were not shown'), 'the end of the reader');
  routeMasterStderr(null);
  assert.equal(lines.length, 51);
  assert.equal(lines.at(-1), 'more lines of the ssh were not shown');
});

test('a failed open leaves no reader and no line is lost: what the ssh said before it failed is given', async () => {
  const dir = folder();
  const failing = path.join(dir, 'failing-ssh.js');
  fs.writeFileSync(failing, [
    '#!/usr/bin/env node',
    "if (process.argv.includes('-M')) { process.stderr.write('Permission denied (publickey)\\n'); process.exit(255); }",
    'process.exit(0);',
    '',
  ].join('\n'), { mode: 0o755 });
  const lines = [];
  routeMasterStderr((line) => lines.push(line));
  const opened = await openMaster({ socket: path.join(dir, 's.sock'), host: 'web1' }, { ...process.env, KSPROXY_SSH: failing });
  routeMasterStderr(null);
  assert.equal(opened.ok, false);
  assert.deepEqual(lines, ['Permission denied (publickey)']);
});

test('without routeMasterStderr nothing is collected: the ssh keeps the terminal as before, and no file is made', async () => {
  const dir = folder();
  const env = { ...process.env, KSPROXY_SSH: noisySsh(dir) };
  const socket = path.join(dir, 's.sock');
  const opened = await openMaster({ socket, host: 'web1' }, env);
  assert.equal(opened.ok, true);
  assert.equal(fs.existsSync(`${socket}.err`), false);
  await closeMaster({ socket, host: 'web1' }, env);
});

test('run with inherit and stderrFile: standard error is appended to the file, standard output stays with the terminal', async () => {
  const dir = folder();
  const file = path.join(dir, 'err.txt');
  const result = await run(process.execPath, ['-e', "process.stderr.write('oops\\n');"], { inherit: true, stderrFile: file });
  assert.equal(result.exitCode, 0);
  assert.equal(result.stderr, '');
  assert.equal(fs.readFileSync(file, 'utf8'), 'oops\n');
  assert.equal((fs.statSync(file).mode & 0o777).toString(8), '600');
  const bad = await run(process.execPath, ['-e', ''], { inherit: true, stderrFile: path.join(dir, 'missing', 'err.txt') });
  assert.ok(bad.spawnError);
});

test('a reader ends when its file is removed, and a left-over .err file is no stale connection', async () => {
  const dir = folder();
  const log = path.join(dir, 'ssh.log');
  const env = { ...process.env, KSPROXY_SSH: noisySsh(dir), KSPROXY_FAKE_SSH_LOG: log };
  const socket = path.join(dir, 's.sock');
  routeMasterStderr(() => {});
  assert.equal((await openMaster({ socket, host: 'web1' }, env)).ok, true);
  fs.rmSync(`${socket}.err`);
  await new Promise((resolve) => { setTimeout(resolve, 1200); });
  routeMasterStderr(null);
  await closeMaster({ socket, host: 'web1' }, env);
  fs.writeFileSync(path.join(dir, 'old.sock.err'), 'left over\n');
  fs.rmSync(log, { force: true });
  await closeStaleSockets(dir, env);
  const asked = fs.existsSync(log) ? fs.readFileSync(log, 'utf8') : '';
  assert.ok(!asked.includes('old.sock.err'));
});

test('an open again at once ends the reader of the open before it: nothing is said twice', async () => {
  const dir = folder();
  const env = { ...process.env, KSPROXY_SSH: noisySsh(dir) };
  const socket = path.join(dir, 's.sock');
  const lines = [];
  routeMasterStderr((line) => lines.push(line));
  assert.equal((await openMaster({ socket, host: 'web1' }, env)).ok, true);
  assert.equal((await openMaster({ socket, host: 'web1' }, env)).ok, true);
  await until(() => lines.filter((line) => line === 'Timeout, server not responding').length >= 1, 'a late line');
  routeMasterStderr(null);
  assert.equal(lines.filter((line) => line === 'Warning: Permanently added a host').length, 2);
  await closeMaster({ socket, host: 'web1' }, env);
});

test('the lines of the ssh come without the connection: host, user, port, jump host and address are taken out', async () => {
  const dir = folder();
  const naming = path.join(dir, 'naming-ssh.js');
  fs.writeFileSync(naming, [
    '#!/usr/bin/env node',
    "const { spawnSync } = require('node:child_process');",
    "if (process.argv.includes('-M')) process.stderr.write(\"Warning: Permanently added 'web1.example.com' (192.0.2.5) as deploy on port 2222 via bastion1.example.com\\n\");",
    `const done = spawnSync(process.execPath, [${JSON.stringify(fakeSsh)}, ...process.argv.slice(2)], { stdio: 'inherit' });`,
    'process.exit(done.status);',
    '',
  ].join('\n'), { mode: 0o755 });
  const lines = [];
  routeMasterStderr((line) => lines.push(line));
  const socket = path.join(dir, 's.sock');
  const env = { ...process.env, KSPROXY_SSH: naming };
  assert.equal((await openMaster({
    socket, host: 'deploy@web1.example.com', extra: ['-p', '2222'], options: ['ProxyJump=bastion1.example.com'],
  }, env)).ok, true);
  routeMasterStderr(null);
  assert.deepEqual(lines, ["Warning: Permanently added '[host]' ([address]) as [user] on port [port] via [host]"]);
  await closeMaster({ socket, host: 'web1' }, env);
});

test('routeMasterStderr: the key path is hidden before the connection is taken out of a line', async () => {
  const dir = folder();
  const key = path.join(dir, 'tunnel_web1_0a1b2c3d.tunnel.identityFile');
  fs.writeFileSync(key, 'made-up\n', { mode: 0o600 });
  const loud = path.join(dir, 'loud-ssh.js');
  fs.writeFileSync(loud, [
    '#!/usr/bin/env node',
    "const { spawnSync } = require('node:child_process');",
    `if (process.argv.includes('-M')) process.stderr.write(${JSON.stringify(`Load key "${key}": error for web1\n`)});`,
    `const done = spawnSync(process.execPath, [${JSON.stringify(fakeSsh)}, ...process.argv.slice(2)], { stdio: 'inherit' });`,
    'process.exit(done.status);',
    '',
  ].join('\n'), { mode: 0o755 });
  const env = { ...process.env, KSPROXY_SSH: loud };
  const socket = path.join(dir, 's.sock');
  const lines = [];
  routeMasterStderr((line) => lines.push(line));
  const opened = await openMaster({
    socket, host: 'web1', identityFile: key, hide: (text) => text.replaceAll(key, '[secret KEY]'),
  }, env);
  assert.equal(opened.ok, true);
  await closeMaster({ socket, host: 'web1' }, env);
  routeMasterStderr(null);
  assert.equal(lines[0], 'Load key "[secret KEY]": error for [host]');
});
