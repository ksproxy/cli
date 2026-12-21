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
  routeMasterStderr(null);
  assert.equal(opened.ok, true);
  assert.deepEqual(lines, ['Warning: Permanently added a host', '\u001b[2Jtwo']);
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

test('run with inherit and stderrPipe: standard error is the result, standard output stays with the terminal', async () => {
  const result = await run(process.execPath, ['-e', "process.stderr.write('oops\\n');"], { inherit: true, stderrPipe: true });
  assert.equal(result.exitCode, 0);
  assert.equal(result.stderr, 'oops\n');
});
