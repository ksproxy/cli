import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { spawn } from 'node:child_process';
import {
  commandLine, readSession, isLive, pidGone, psEnv, parseLstart, processStartTime,
} from '../src/server/session.js';
import { tempDir } from './temp.js';

function tmp() {
  return tempDir('ks-sx-');
}

// The promise, or an error once ms have passed.
function within(promise, what, ms) {
  let timer;
  const late = new Promise((resolve, reject) => {
    timer = setTimeout(() => reject(new Error(`timed out waiting for ${what}`)), ms);
  });
  return Promise.race([promise, late]).finally(() => clearTimeout(timer));
}

test('readSession is null when the file holds JSON that is not an object', () => {
  const dir = tmp();
  try {
    for (const text of ['5', 'null', '"text"', 'true']) {
      fs.writeFileSync(path.join(dir, 'session.json'), text);
      assert.equal(readSession(dir), null, text);
    }
    fs.writeFileSync(path.join(dir, 'session.json'), '{"pid": 7}');
    assert.deepEqual(readSession(dir), { pid: 7 });
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('psEnv keeps the given PATH and falls back to the system directories without one', () => {
  assert.deepEqual(psEnv({ PATH: '/opt/x' }), { PATH: '/opt/x', LC_ALL: 'C', TZ: 'UTC0' });
  assert.deepEqual(psEnv({}), { PATH: '/bin:/usr/bin', LC_ALL: 'C', TZ: 'UTC0' });
  assert.equal(psEnv().LC_ALL, 'C');
});

test('parseLstart turns a ps start time into milliseconds and rejects garbage', () => {
  const ms = parseLstart('Fri Nov 20 10:15:30 2026\n');
  assert.equal(ms, Date.UTC(2026, 10, 20, 10, 15, 30));
  assert.equal(parseLstart('not a date'), null);
  assert.equal(parseLstart(''), null);
});

test('processStartTime is the same whatever TZ is', () => {
  const before = process.env.TZ;
  try {
    const found = ['UTC', 'Etc/GMT-14', 'America/New_York'].map((zone) => {
      process.env.TZ = zone;
      return processStartTime(process.pid);
    });
    assert.ok(Math.abs(found[0] - (Date.now() - process.uptime() * 1000)) <= 5000, `${found[0]}`);
    assert.deepEqual(found, [found[0], found[0], found[0]]);
  } finally {
    if (before === undefined) delete process.env.TZ;
    else process.env.TZ = before;
  }
});

test('a process owned by someone else is still treated as alive (EPERM from signal 0)', () => {
  assert.equal(isLive({ pid: 1 }), true);
  assert.equal(typeof processStartTime(1), 'number');
});

test('commandLine returns the command of a live process and null for a missing one', () => {
  assert.ok(commandLine(process.pid).includes(process.execPath.split('/').pop()));
  assert.equal(commandLine(2 ** 22 + 54321), null);
});

// BSD ps on macOS cuts each line at about 79 columns when no stream is a terminal, unless -ww is given.
test('commandLine gives a command line of at least 300 characters whole', async (t) => {
  const word = `ControlPath=/tmp/${'x'.repeat(300)}/ssh-web1`;
  const child = spawn(process.execPath, ['-e', 'process.stdout.write("ready"); setInterval(() => {}, 1000)', word], {
    stdio: ['ignore', 'pipe', 'ignore'],
  });
  t.after(() => child.kill('SIGKILL'));
  await within(new Promise((resolve) => { child.stdout.once('data', resolve); }), 'the process to start', 10000);
  const command = commandLine(child.pid);
  assert.ok(command.length >= 300, `${command.length} characters`);
  assert.ok(command.endsWith(` ${word}`), command);
  const exited = new Promise((resolve) => { child.once('exit', resolve); });
  child.kill('SIGTERM');
  await within(exited, 'the process to end', 10000);
});

test('pidGone is true only when signal 0 fails with ESRCH', () => {
  assert.equal(pidGone(process.pid, (pid, signal) => process.kill(pid, signal)), false);
  const gone = () => { throw Object.assign(new Error('no such process'), { code: 'ESRCH' }); };
  assert.equal(pidGone(42, gone), true);
  const other = () => { throw Object.assign(new Error('operation not permitted'), { code: 'EPERM' }); };
  assert.equal(pidGone(42, other), false);
});
