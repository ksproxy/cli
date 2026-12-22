import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {
  closeMaster, openMaster, routeMasterStderr, stopMaster,
} from '../src/kinds/ssh/master.js';
import { tempDir } from './temp.js';

// The branches of a shared connection that hang on the order of events, each forced by an ssh of this file that waits
// where the test says, so that every run takes them, whatever the speed of the machine and its ssh.

after(() => routeMasterStderr(null));

const STUB = `#!${process.execPath}
const fs = require('node:fs');
const argv = process.argv.slice(2);
const env = process.env;
const op = argv.includes('-O') ? argv[argv.indexOf('-O') + 1] : 'master';
const socket = op === 'master' ? argv.find((a) => a.startsWith('ControlPath=')).slice(12) : argv[argv.indexOf('-S') + 1];
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, Number(ms ?? 0)));
(async () => {
  if (op === 'exit') fs.rmSync(socket, { force: true });
  if (op === 'check') {
    if (env.STUB_CHECKING) fs.writeFileSync(env.STUB_CHECKING, '');
    await sleep(env.STUB_CHECK_MS);
    process.exitCode = fs.existsSync(socket) ? 0 : 255;
    return;
  }
  if (op !== 'master') return;
  process.stderr.write(env.STUB_SAY ?? '');
  await sleep(env.STUB_BEFORE_MS);
  fs.writeFileSync(socket, '');
  await sleep(env.STUB_AFTER_MS);
  if (env.STUB_DROP) fs.rmSync(socket);
  process.exitCode = Number(env.STUB_EXIT ?? 0);
})();
`;

function world(settings = {}) {
  const dir = fs.realpathSync(tempDir('ks-mt-'));
  const ssh = path.join(dir, 'ssh.js');
  fs.writeFileSync(ssh, STUB, { mode: 0o755 });
  const lines = [];
  routeMasterStderr((line) => lines.push(line));
  return {
    dir, lines, socket: path.join(dir, 's.sock'), env: { ...process.env, KSPROXY_SSH: ssh, ...settings },
  };
}
const open = (w, more = {}) => openMaster({ socket: w.socket, host: 'web1', ...more }, w.env);
const close = (w) => closeMaster({ socket: w.socket, host: 'web1' }, w.env);
// Longer than one round of the reader of the lines.
const round = () => new Promise((resolve) => { setTimeout(resolve, 800); });

test('a reader says so when the lines go past its limit after it was reached', async () => {
  const w = world({ STUB_SAY: `${'x'.repeat(70000)}\n` });
  assert.equal((await open(w)).ok, true);
  await round();
  await close(w);
  await round();
  assert.equal(w.lines.at(-1), 'more lines of the ssh were not shown');
});

test('a reader waits for a socket that comes late, and ends when its file is gone', async () => {
  const w = world({ STUB_SAY: 'first\n', STUB_BEFORE_MS: '900' });
  assert.equal((await open(w)).ok, true);
  assert.deepEqual(w.lines, ['first']);
  fs.rmSync(`${w.socket}.err`);
  await round();
  fs.writeFileSync(`${w.socket}.err`, 'after\n');
  await round();
  assert.deepEqual(w.lines, ['first']);
  await close(w);
});

test('an open again ends the reader of the open before it at once', async () => {
  const w = world({ STUB_SAY: 'said\n' });
  assert.equal((await open(w)).ok, true);
  assert.equal((await open(w)).ok, true);
  await close(w);
  await round();
  assert.deepEqual(w.lines, ['said', 'said']);
});

test('an open that fails after its socket came and went ends its reader once', async () => {
  const w = world({
    STUB_SAY: 'said\n', STUB_AFTER_MS: '900', STUB_DROP: '1', STUB_EXIT: '255',
  });
  assert.deepEqual(await open(w), { ok: false, error: 'ssh exited with code 255' });
  assert.deepEqual(w.lines, ['said']);
});

test('a stop during the check of a new connection closes it', async () => {
  const w = world({ STUB_CHECK_MS: '600' });
  const checking = path.join(w.dir, 'checking');
  w.env.STUB_CHECKING = checking;
  const stop = new AbortController();
  const opening = open(w, { signal: stop.signal });
  while (!fs.existsSync(checking)) await new Promise((resolve) => { setTimeout(resolve, 10); });
  stop.abort();
  assert.deepEqual(await opening, { ok: false, error: 'stopped' });
  assert.equal(fs.existsSync(w.socket), false);
});

test('a process without a command line to read gets no signal', async () => {
  const sent = [];
  // No process has this number, and the stand-in says one is there.
  await stopMaster(2 ** 30, '/no/socket', { waitMs: 0, termMs: 0, kill: (pid, signal) => { sent.push(signal); } });
  assert.deepEqual(sent.filter((signal) => signal !== 0), []);
});
