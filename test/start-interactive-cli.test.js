import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import fs from 'node:fs';
import path from 'node:path';
import { fakeSsh } from './start-helpers.js';
import { main } from '../src/cli.js';
import { appendAudit } from '../src/audit.js';
import {
  cleanupAll, fakeProcess, freePorts, makeWorld, waitFor,
} from './start-helpers.js';

after(cleanupAll);

const FULL = '\u001b[?1049h';
const LEAVE = '\u001b[?1049l';

// A process whose input and error are terminals: raw mode and resume are no-ops, data is what the test types.
function terminalProcess() {
  const proc = fakeProcess();
  proc.stdin = Object.assign(new EventEmitter(), {
    isTTY: true, setRawMode() {}, resume() {}, pause() {},
  });
  Object.assign(proc.stderr, { isTTY: true, columns: 100, rows: 20 });
  Object.assign(proc.stdout, { isTTY: true, columns: 100, rows: 20 });
  return proc;
}

test('--interactive with --log-format is a usage error, and so is a start without a terminal or with TERM=dumb', async () => {
  const world = await makeWorld();
  const flat = fakeProcess();
  assert.equal(await main(['start', '--all', '--interactive', '--log-format', 'json'], world.env, { process: flat }), 2);
  assert.ok(flat.stderr.text.includes('--interactive cannot be used with --log-format'));
  const plain = fakeProcess();
  assert.equal(await main(['start', '--all', '--interactive'], world.env, { process: plain }), 2);
  assert.ok(plain.stderr.text.startsWith('--interactive needs a terminal\n'));
  const dumb = terminalProcess();
  assert.equal(await main(['start', '--all', '--interactive'], { ...world.env, TERM: 'dumb' }, { process: dumb }), 2);
  assert.ok(dumb.stderr.text.startsWith('--interactive needs a terminal\n'));
  assert.ok(!dumb.stderr.text.includes(FULL));
  const help = fakeProcess();
  await main(['--help'], world.env, { process: help });
  assert.ok(`${help.stdout.text}${help.stderr.text}`.includes('[-i|--interactive]'));
});

test('-i is the short form of --interactive, for start only: the same answers, and the other commands answer -i as before', async () => {
  const world = await makeWorld();
  const answer = async (args, env = world.env, proc = fakeProcess()) => ({ code: await main(args, env, { process: proc }), err: proc.stderr.text });
  for (const [long, short] of [
    [['start', '--all', '--interactive', '--log-format', 'json'], ['start', '--all', '-i', '--log-format', 'json']],
    [['start', '--all', '--interactive'], ['start', '--all', '-i']],
  ]) assert.deepEqual(await answer(short), await answer(long));
  assert.equal((await answer(['start', '--all', '-i', '--log-format', 'json'])).err.split('\n')[0], '--interactive cannot be used with --log-format');
  const dumb = (args) => answer(args, { ...world.env, TERM: 'dumb' }, terminalProcess());
  assert.deepEqual(await dumb(['start', '--all', '-i']), await dumb(['start', '--all', '--interactive']));
  for (const command of ['doctor', 'status', 'list', 'check']) {
    const long = await answer([command, '--interactive']);
    const short = await answer([command, '-i']);
    assert.equal(short.code, long.code, command);
    assert.equal(short.err.split('\n')[0], long.err.split('\n')[0].replace('--interactive', '-i'), command);
  }
  assert.match((await answer(['doctor', '-i'])).err, /^unknown option for doctor: -i\n/);
});

test('start --interactive: the normal screen first, the full screen once ready, the terminal given back at Ctrl-C, CLOSING after it', async () => {
  const world = await makeWorld();
  // An ssh that says a line on standard error: it is a line of the normal screen, never written by the ssh itself.
  const noisy = path.join(world.base, 'noisy-ssh.js');
  fs.writeFileSync(noisy, [
    '#!/usr/bin/env node',
    "const { spawnSync } = require('node:child_process');",
    "if (process.argv.includes('-M')) process.stderr.write('Warning: from the ssh of web1\\n');",
    `const done = spawnSync(process.execPath, [${JSON.stringify(fakeSsh)}, ...process.argv.slice(2)], { stdio: 'inherit' });`,
    'process.exit(done.status);',
    '',
  ].join('\n'), { mode: 0o755 });
  world.env.KSPROXY_SSH = noisy;
  const proc = terminalProcess();
  const done = main(['start', '--all', '--interactive'], world.env, { process: proc });
  await waitFor(() => proc.stderr.text.includes(FULL), 20000, 'the full screen');
  assert.ok(proc.stdout.text.includes('Leave this running'));
  assert.ok(proc.stderr.text.includes('ssh: Warning: from the ssh of web1\n'));
  assert.ok(proc.stderr.text.includes('web1'));
  appendAudit(world.auditLog, {
    ts: new Date().toISOString(), kind: 'ssh', target: 'web1', decision: 'allowed', callId: 'eeeeeeeeeeeeeeee', command: 'uptime', event: 'call_start',
  });
  await waitFor(() => proc.stderr.text.includes('STARTED'), 5000, 'a STARTED row on the screen');
  proc.stdin.emit('data', Buffer.from('\u0003'));
  assert.equal(await done, 0);
  assert.ok(proc.stderr.text.includes(LEAVE));
  assert.ok(proc.stderr.text.indexOf(LEAVE) < proc.stderr.text.lastIndexOf('CLOSING'));
  assert.ok(!proc.stderr.text.includes('tail'));
});

test('start --interactive through startMany: one listener, the screen opens once, q then y stops it', async () => {
  const world = await makeWorld();
  const [port] = await freePorts(1);
  const proc = terminalProcess();
  const done = main(['start', '--all', '--interactive', '--listen', `127.0.0.1:${port}`], world.env, { process: proc });
  await waitFor(() => proc.stderr.text.includes(FULL), 20000, 'the full screen');
  assert.equal(proc.stderr.text.split(FULL).length, 2);
  proc.stdin.emit('data', Buffer.from('q'));
  proc.stdin.emit('data', Buffer.from('y'));
  assert.equal(await done, 0);
  assert.ok(proc.stderr.text.includes(LEAVE));
});

test('a terminal that cannot be used makes start end with the reason and exit 1', async () => {
  const world = await makeWorld();
  const proc = terminalProcess();
  proc.stdin.setRawMode = () => { throw new Error('no raw mode'); };
  assert.equal(await main(['start', '--all', '--interactive'], world.env, { process: proc }), 1);
  assert.ok(proc.stderr.text.includes('error: no raw mode'));
  assert.ok(!proc.stderr.text.includes(FULL) || proc.stderr.text.includes(LEAVE));
});

test('what start tells the screen: the validated target of a name it has, nothing for one it has not, and the reconnect handle', async () => {
  const world = await makeWorld();
  const proc = fakeProcess();
  const seen = { targets: [], registered: null, opened: 0, closed: 0 };
  const screen = {
    targets: (list) => seen.targets.push(list),
    register: (info) => { seen.registered = info; },
    open: () => { seen.opened += 1; },
    close: () => { seen.closed += 1; },
  };
  const done = main(['start', '--all'], world.env, { process: proc, screen });
  await waitFor(() => seen.opened === 1, 20000, 'the screen to be opened');
  assert.equal(seen.registered.project, null);
  assert.equal(seen.registered.item('web1').kind, 'ssh');
  assert.equal(seen.registered.item('nobody'), null);
  assert.equal(typeof seen.registered.reconnect, 'function');
  assert.equal(typeof seen.registered.ruleText, 'function');
  assert.deepEqual(seen.targets.flat().map((item) => item.target), ['web1']);
  proc.emit('SIGINT');
  assert.equal(await done, 0);
  assert.ok(seen.closed >= 1);
});

test('--listen with --interactive: no reader of typed lines exists, so Enter, a search and the keys of the screen never reach new-token', async () => {
  const world = await makeWorld();
  const [port] = await freePorts(1);
  const proc = terminalProcess();
  const done = main(['start', '--all', '--interactive', '--listen', `127.0.0.1:${port}`], world.env, { process: proc });
  await waitFor(() => proc.stderr.text.includes(FULL), 20000, 'the full screen');
  for (const key of ['/', 'n', 'e', 'w', '\r', '\u001b', 'g', '1', '\r', '\r', 'new-token\r']) proc.stdin.emit('data', Buffer.from(key));
  await new Promise((resolve) => { setTimeout(resolve, 300); });
  const all = `${proc.stdout.text}${proc.stderr.text}`;
  assert.ok(!all.includes('type new-token to replace the token'));
  assert.ok(!all.includes('a new token was made', all.indexOf(FULL)));
  assert.equal(proc.stdin.listenerCount('data'), 1);
  proc.stdin.emit('data', Buffer.from('\u0003'));
  assert.equal(await done, 0);
});
