import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { closeMaster, openMaster, routeMasterStderr } from '../src/kinds/ssh/master.js';
import { run } from '../src/exec.js';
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

test('routeMasterStderr: the standard error of the ssh of a connection goes to the function, line by line, not to the terminal', async () => {
  const dir = folder();
  const env = { ...process.env, KSPROXY_SSH: noisySsh(dir) };
  const socket = path.join(dir, 's.sock');
  const lines = [];
  routeMasterStderr((line) => lines.push(line));
  const opened = await openMaster({ socket, host: 'web1' }, env);
  assert.equal(opened.ok, true);
  assert.deepEqual(lines, ['Warning: Permanently added a host', '\u001b[2Jtwo']);
  // The later line of the background connection comes too, for as long as its socket is there; an open again reads on.
  const again = await openMaster({ socket, host: 'web1' }, env);
  assert.equal(again.ok, true);
  const end = Date.now() + 5000;
  while (!lines.includes('Timeout, server not responding') && Date.now() < end) await new Promise((resolve) => { setTimeout(resolve, 50); });
  routeMasterStderr(null);
  assert.equal(lines.filter((line) => line === 'Timeout, server not responding').length >= 1, true);
  // Each start of the ssh says its lines once, whoever reads: the later reads never say a line twice.
  const warnings = lines.filter((line) => line === 'Warning: Permanently added a host').length;
  assert.equal(lines.filter((line) => line === '\u001b[2Jtwo').length, warnings);
  await closeMaster({ socket, host: 'web1' }, env);
});

test('without routeMasterStderr nothing is collected: the ssh keeps the terminal as before', async () => {
  const dir = folder();
  const env = { ...process.env, KSPROXY_SSH: noisySsh(dir) };
  const socket = path.join(dir, 's.sock');
  const opened = await openMaster({ socket, host: 'web1' }, env);
  assert.equal(opened.ok, true);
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
