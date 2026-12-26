import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { run } from '../src/server/exec.js';
import sshKind from '../src/kinds/ssh/index.js';
import { checkInitRuns, initCheckArgs } from '../src/kinds/ssh/init.js';
import { tempDir } from './temp.js';

// The check of init when a connection opens: the words of its ssh, and each answer it gives, with the stand-in ssh;
// then one small group with the real sh of this machine as the server.

const fakeSsh = fileURLToPath(new URL('./fixtures/fake-ssh.js', import.meta.url));
const shSsh = fileURLToPath(new URL('./fixtures/sh-ssh.js', import.meta.url));
const LIMIT = { timeout: 30000 };
const JUMP = 'ssh deploy@192.0.2.20';
const PREFIX = 'ssh -T -e none -o BatchMode=yes -o ConnectTimeout=10 deploy@192.0.2.20 --';
const NOT_RUN = 'init did not run the check command; its first entry must open a shell that reads commands, for example "sudo su"';
const ISOLATION = (socket) => [
  '-F', '/dev/null', '-o', `ControlPath=${socket}`, '-o', 'ControlMaster=no', '-o', 'HostName=ksproxy.invalid',
  '-o', 'ProxyCommand=/usr/bin/false', '-o', 'BatchMode=yes', '-o', 'UserKnownHostsFile=/dev/null',
  '-o', 'IdentityAgent=none', '-o', 'IdentitiesOnly=yes', '-o', 'IdentityFile=/dev/null', '-o', 'PubkeyAuthentication=no',
  '-o', 'PasswordAuthentication=no', '-o', 'KbdInteractiveAuthentication=no',
];

const dir = fs.realpathSync(tempDir('ks-ir-'));
const socket = path.join(dir, 'ssh-web1');
fs.writeFileSync(socket, '');
const inputLog = path.join(dir, 'input.log');
const env = { ...process.env, KSPROXY_SSH: fakeSsh, KSPROXY_FAKE_SSH_INPUT_LOG: inputLog };
const withReply = (reply) => ({ ...env, KSPROXY_FAKE_SSH_INIT_REPLY: JSON.stringify(reply) });
const target = (extra = {}) => ({
  socket, host: 'deploy@bastion1.example.com', init: ['sudo su', 'cd /var/log'], ...extra,
});
const inputs = () => fs.readFileSync(inputLog, 'utf8').trim().split('\n').map((line) => JSON.parse(line));

test('initCheckArgs: the isolation options, -T --, the host and the first entry, after the jump prefix with jumps', () => {
  assert.deepEqual(initCheckArgs({ socket: '/s/ssh-web1', host: 'web1.example.com', init: ['sudo su', 'cd /var/log'] }), [
    ...ISOLATION('/s/ssh-web1'), '-T', '--', 'web1.example.com', 'sudo su',
  ]);
  assert.deepEqual(initCheckArgs({
    socket: '/s/ssh-web1', host: 'web1.example.com', jumps: [JUMP], init: ['sudo su'],
  }), [...ISOLATION('/s/ssh-web1'), '-T', '--', 'web1.example.com', `${PREFIX} sudo su`]);
});

test('a shell that runs the echo gives ok, and its standard input is the other entries and the echo', LIMIT, async () => {
  assert.deepEqual(await checkInitRuns(target(), env), { ok: true });
  const last = inputs().pop();
  assert.deepEqual(last, { argv: [...ISOLATION(socket), '-T', '--', 'deploy@bastion1.example.com', 'sudo su'], stdin: 'cd /var/log && echo ksproxy-init-ok\n' });
  assert.deepEqual(await checkInitRuns(target({ init: ['sudo su'], jumps: [JUMP] }), env), { ok: true });
  assert.deepEqual(inputs().pop(), {
    argv: [...ISOLATION(socket), '-T', '--', 'deploy@bastion1.example.com', `${PREFIX} sudo su`], stdin: 'echo ksproxy-init-ok\n',
  });
});

test('other lines before and after the answer are fine, and so is a \\r at its end', LIMIT, async () => {
  const stdout = 'Last login: Mon Dec  7 00:00:00 2026\nwelcome\nksproxy-init-ok\r\nbye\n';
  assert.deepEqual(await checkInitRuns(target(), withReply({ stdout, stderr: 'a note\n' })), { ok: true });
  assert.deepEqual(await checkInitRuns(target(), withReply({ stdout: 'ksproxy-init-ok' })), { ok: true });
});

test('the answer only as part of a longer line, only on standard error, or not at all, is not ok', LIMIT, async () => {
  for (const reply of [
    { stdout: 'echo ksproxy-init-ok\n' },
    { stdout: 'ksproxy-init-ok \n' },
    { stdout: 'xksproxy-init-ok\n' },
    { stdout: 'ksproxy-init-ok\r\r\n' },
    { stderr: 'ksproxy-init-ok\n' },
    {},
  ]) {
    assert.deepEqual(await checkInitRuns(target(), withReply(reply)), { ok: false, error: NOT_RUN }, JSON.stringify(reply));
  }
});

test('a code that is not 0 gives the code and the first line of standard error that is not empty', LIMIT, async () => {
  assert.deepEqual(await checkInitRuns(target(), withReply({ stderr: '\n  \n  sudo: a password is required  \nmore\n', code: 1 })), {
    ok: false, error: 'init failed with code 1: sudo: a password is required',
  });
  assert.deepEqual(await checkInitRuns(target(), withReply({ stdout: 'ksproxy-init-ok\n', code: 3 })), {
    ok: false, error: 'init failed with code 3',
  });
  assert.deepEqual(await checkInitRuns(target(), withReply({ stderr: ' \n\t\n', code: 2 })), { ok: false, error: 'init failed with code 2' });
  assert.deepEqual(await checkInitRuns(target(), withReply({ stderr: `${'x'.repeat(300)}\n`, code: 1 })), {
    ok: false, error: `init failed with code 1: ${'x'.repeat(199)}…`,
  });
  const failFile = path.join(dir, 'init-fail');
  fs.writeFileSync(failFile, 'deploy@bastion1.example.com');
  assert.deepEqual(await checkInitRuns(target(), { ...env, KSPROXY_FAKE_SSH_INIT_FAIL_FILE: failFile }), {
    ok: false, error: 'init failed with code 1: sudo: a password is required',
  });
  fs.writeFileSync(failFile, 'web2.example.com');
  assert.deepEqual(await checkInitRuns(target(), { ...env, KSPROXY_FAKE_SSH_INIT_FAIL_FILE: failFile }), { ok: true });
});

// The text of the server is given as it is, trimmed and cut: every place that prints the reason cleans it.
test('the first line of standard error that is not empty is trimmed and cut to 200 characters, and not cleaned here', LIMIT, async () => {
  const stderr = `\n \t\n   ${'y'.repeat(300)}   \nsecond line\n`;
  const r = await checkInitRuns(target(), withReply({ stderr, code: 1 }));
  assert.deepEqual(r, { ok: false, error: `init failed with code 1: ${'y'.repeat(199)}…` });
  assert.equal(r.error.length, 'init failed with code 1: '.length + 200);
  assert.deepEqual(await checkInitRuns(target(), withReply({ stderr: '\u001b[31mdenied\u202e\n', code: 1 })), {
    ok: false, error: 'init failed with code 1: \u001b[31mdenied\u202e',
  });
});

test('without the shared connection the check fails with the text of ssh', LIMIT, async () => {
  const gone = path.join(dir, 'ssh-gone');
  assert.deepEqual(await checkInitRuns(target({ socket: gone }), env), {
    ok: false, error: `init failed with code 255: Control socket connect(${gone}): No such file or directory`,
  });
});

test('an end by a signal, a program that cannot start, and the time limit', LIMIT, async () => {
  assert.deepEqual(await checkInitRuns(target(), withReply({ signal: 'SIGKILL' })), { ok: false, error: 'init was ended by signal SIGKILL' });
  const missing = path.join(dir, 'no-ssh-here');
  assert.deepEqual(await checkInitRuns(target(), { ...env, KSPROXY_SSH: missing }), {
    ok: false, error: `init could not start: spawn ${missing} ENOENT`,
  });
  const started = Date.now();
  assert.deepEqual(await checkInitRuns(target(), withReply({ stall: true }), { ms: 300 }), {
    ok: false, error: 'init did not finish in 0.3 seconds',
  });
  assert.ok(Date.now() - started < 10000);
});

test('a stop by the signal gives "stopped", before or while the check runs', LIMIT, async () => {
  const before = new AbortController();
  before.abort();
  assert.deepEqual(await checkInitRuns(target({ signal: before.signal }), env), { ok: false, error: 'stopped' });
  const during = new AbortController();
  setTimeout(() => during.abort(), 200);
  const started = Date.now();
  assert.deepEqual(await checkInitRuns(target({ signal: during.signal }), withReply({ stall: true })), { ok: false, error: 'stopped' });
  assert.ok(Date.now() - started < 10000);
});

// With a real shell: the stand-in ssh runs the command for the server with the sh of this machine.

test('with a real shell: init ["sh", "cd /tmp"] runs the check and a command in /tmp', LIMIT, async () => {
  const shEnv = { ...process.env, KSPROXY_SSH: shSsh };
  const init = ['sh', 'cd /tmp'];
  assert.deepEqual(await checkInitRuns({ socket, host: 'web1', init }, shEnv), { ok: true });
  const t = { name: 'web1', allow: ['pwd'], init };
  const spec = sshKind.command(t, sshKind.decide(t, 'pwd'), { dir, env: shEnv });
  const r = await run(spec.program, spec.args, { ...spec.options, timeoutMs: 10000 });
  assert.equal(r.exitCode, 0, r.stderr);
  assert.equal(r.stdout, '/tmp\n');
});

test('with a real shell: a first entry that opens no shell does not run the check command', LIMIT, async () => {
  const shEnv = { ...process.env, KSPROXY_SSH: shSsh };
  assert.deepEqual(await checkInitRuns({ socket, host: 'web1', init: ['true'] }, shEnv), { ok: false, error: NOT_RUN });
});

test('with a real shell: a later entry that fails makes the check fail with a code, and the command does not run', LIMIT, async () => {
  const shEnv = { ...process.env, KSPROXY_SSH: shSsh };
  const init = ['sh', 'cd /nope-192-0-2'];
  const r = await checkInitRuns({ socket, host: 'web1', init }, shEnv);
  assert.equal(r.ok, false);
  assert.match(r.error, /^init failed with code [1-9][0-9]*: .*nope-192-0-2/);
  const t = { name: 'web1', allow: ['pwd'], init };
  const spec = sshKind.command(t, sshKind.decide(t, 'pwd'), { dir, env: shEnv });
  const call = await run(spec.program, spec.args, { ...spec.options, timeoutMs: 10000 });
  assert.notEqual(call.exitCode, 0);
  assert.equal(call.stdout, '');
  assert.match(call.stderr, /nope-192-0-2/);
});

test('the ssh of the check gets the small environment: PATH, HOME, LANG, LC_ALL, TMPDIR and the KSPROXY_ values only', LIMIT, async () => {
  const envLog = path.join(dir, 'env.log');
  const full = {
    ...env, KSPROXY_FAKE_SSH_ENV_LOG: envLog, SHOP_DB_PASSWORD: 'made-up-value-192-0-2', LANG: 'C', TMPDIR: dir,
  };
  assert.deepEqual(await checkInitRuns(target(), full), { ok: true });
  const seen = fs.readFileSync(envLog, 'utf8').trim().split('\n').map((line) => JSON.parse(line))
    .filter((e) => e.argv[0] === '-F' && e.argv[1] === '/dev/null');
  assert.equal(seen.length, 1);
  const keys = Object.keys(seen[0].env);
  assert.equal(keys.includes('SHOP_DB_PASSWORD'), false);
  assert.ok(keys.includes('PATH') && keys.includes('LANG') && keys.includes('TMPDIR') && keys.includes('KSPROXY_SSH'));
  // Under npm test, Node itself adds NODE_V8_COVERAGE to the environment of every child process, for the coverage, and
  // macOS adds __CF_USER_TEXT_ENCODING to that of a Node process as it starts; neither comes from ksproxy.
  for (const name of keys.filter((one) => !['NODE_V8_COVERAGE', '__CF_USER_TEXT_ENCODING'].includes(one))) {
    assert.ok(['PATH', 'HOME', 'LANG', 'LC_ALL', 'TMPDIR'].includes(name) || name.startsWith('KSPROXY_'), name);
  }
});
