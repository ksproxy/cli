import test, { after, before } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  callTool, scrubOutput, targetState,
} from '../src/server/tools.js';
import sshKind from '../src/kinds/ssh/index.js';
import kubernetesKind from '../src/kinds/kubernetes/index.js';
import { writeSession } from '../src/server/session.js';
import { KINDS } from '../src/kinds/index.js';
import { tempDir } from './temp.js';

const decideSsh = sshKind.decide;
const decideKube = kubernetesKind.decide;

const flood = fileURLToPath(new URL('./fixtures/fake-ssh-flood.js', import.meta.url));
const pathFlood = fileURLToPath(new URL('./fixtures/fake-ssh-path.js', import.meta.url));
const fakeSsh = fileURLToPath(new URL('./fixtures/fake-ssh.js', import.meta.url));

let base;
let sessionDir;
let env;

before(() => {
  base = fs.realpathSync(tempDir('ks-tlx-'));
  sessionDir = path.join(base, 'session');
  fs.mkdirSync(path.join(base, 's'));
  fs.mkdirSync(path.join(base, 'logs'));
  fs.mkdirSync(sessionDir);
  fs.writeFileSync(path.join(sessionDir, 'ssh_config'), '');
  fs.writeFileSync(path.join(base, 's', 'ssh-web1'), '');
  env = { ...process.env, KSPROXY_STATE_DIR: base, KSPROXY_SSH: fakeSsh };
  writeSession(sessionDir, {
    version: 1,
    pid: process.pid,
    startedAt: '2026-11-20T00:00:00.000Z',
    targets: [{
      kind: 'ssh',
      name: 'web1',
      description: 'web box',
      allow: ['uptime', 'big'],
      host: 'web1.example.com',
      socket: path.join(base, 's', 'ssh-web1'),
      state: 'up',
    }],
  });
});

after(() => {
  fs.rmSync(base, { recursive: true, force: true });
});

function auditEntries() {
  const file = path.join(base, 'logs', 'audit.log');
  if (!fs.existsSync(file) || fs.statSync(file).isDirectory()) return [];
  return fs.readFileSync(file, 'utf8').trim().split('\n').filter(Boolean).map((l) => JSON.parse(l));
}

test('targetState reports a Kubernetes target as down when its proxy port is closed', async () => {
  const server = net.createServer();
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address();
  assert.equal(await targetState({ kind: 'kubernetes', proxyPort: port, state: 'auth' }), 'auth');
  await new Promise((resolve) => server.close(resolve));
  assert.equal(await targetState({ kind: 'kubernetes', proxyPort: port, state: 'up' }), 'down');
});

test('decideSsh refuses a command that is not a string, and lets other failures through', () => {
  const target = { allow: ['uptime'] };
  assert.deepEqual(decideSsh(target, 123), {
    allowed: false, reason: 'command must be a string', short: 'invalid command',
  });
  assert.throws(() => decideSsh(null, 'uptime'), TypeError);
});

test('decideKube works for a target without manifestRoots', () => {
  const decision = decideKube({ allow: ['get ...'] }, ['get', 'pods']);
  assert.equal(decision.allowed, true);
  assert.equal(decideKube({ allow: ['get ...'] }, ['apply', '-f', '/tmp/x.yaml']).allowed, false);
});

test('scrubOutput works for a session that has no target list', () => {
  const out = scrubOutput(`seen ${base}/s/ssh-web1`, {}, { KSPROXY_STATE_DIR: base });
  assert.equal(out, 'seen <ksproxy>/s/ssh-web1');
});

test('output over the size limit is cut, says how much near the top, and shows its end', async () => {
  const r = await callTool('ssh_exec', { server: 'web1', command: 'big' }, { ...env, KSPROXY_SSH: flood });
  assert.equal(r.isError, false);
  assert.ok(r.text.startsWith([
    'exit code: 0',
    '[stdout cut: showing 256 KiB of 293 KiB]',
    'narrow it: tail -n 200, head -n 200, grep -m 50 PATTERN, or wc -l first',
    '--- stdout ---',
    'x'.repeat(262144 - 16383 - 64),
    '[... 37 KiB cut here ...]',
    'x'.repeat(16383),
  ].join('\n')));
  // The 16 KiB of the end part count the trailing newline, which is then trimmed.
  assert.ok(r.text.endsWith(`\n${'x'.repeat(16383)}`));
  const entry = auditEntries().filter((e) => e.event === 'call').at(-1);
  assert.equal(entry.stdoutBytes, 300001);
});

test('a path that crosses the visible limit is replaced whole before the output is cut', async () => {
  const r = await callTool('ssh_exec', { server: 'web1', command: 'big' }, { ...env, KSPROXY_SSH: pathFlood });
  assert.equal(r.isError, false);
  const stdout = r.text.slice(r.text.indexOf('--- stdout ---\n') + 15);
  assert.ok(Buffer.byteLength(stdout) <= 262144);
  assert.ok(r.text.startsWith('exit code: 0\n[stdout cut: showing '));
  assert.ok(r.text.endsWith(`${'x'.repeat(100)}<ksproxy>/y`));
  assert.ok(!r.text.includes(base.slice(0, 5)));
});

test('a path that straddles the visible end of a stream that reached the read limit is never shown in part', async () => {
  for (const into of [5, 20, 40, 200]) {
    const script = path.join(base, `path-at-drop-${into}.js`);
    fs.writeFileSync(script, `#!/usr/bin/env node\nprocess.stdout.write('x'.repeat(${262144 - into}) + ${JSON.stringify(base)} + '/file\\n' + 'y'.repeat(400000));\n`, { mode: 0o755 });
    const r = await callTool('ssh_exec', { server: 'web1', command: 'big' }, { ...env, KSPROXY_SSH: script });
    assert.match(r.text, /\n\[stdout cut: showing 256 KiB of 64\d KiB\]\n/, `${into}`);
    assert.ok(r.text.endsWith(`\n${'y'.repeat(16384)}`), `${into}`);
    for (let n = 2; n <= base.length; n += 1) assert.ok(!r.text.includes(`x${base.slice(0, n)}`), `${into}: ${n} characters of the path are shown`);
  }
});

test('output just under the visible limit after scrubbing is shown whole and not marked as cut', async () => {
  const short = path.join(base, 'path-short.js');
  fs.writeFileSync(short, `#!/usr/bin/env node\nprocess.stdout.write('x'.repeat(262144 - ${base.length} + 5) + ${JSON.stringify(base)} + '/y');\n`, { mode: 0o755 });
  const r = await callTool('ssh_exec', { server: 'web1', command: 'big' }, { ...env, KSPROXY_SSH: short });
  assert.ok(r.text.endsWith(`${'x'.repeat(10)}<ksproxy>/y`));
  assert.ok(!r.text.includes('cut'));
});

test('a call whose output cannot be scrubbed is still audited as run, and the agent gets no output', async () => {
  const breaker = { key: 'breaker', scrubText() { throw new Error('scrub broke'); } };
  KINDS.push(breaker);
  try {
    const r = await callTool('ssh_exec', { server: 'web1', command: 'uptime' }, env);
    assert.deepEqual(r, { text: 'exit code: 0\nthe output could not be shown', isError: true });
  } finally {
    KINDS.splice(KINDS.indexOf(breaker), 1);
  }
  const entry = auditEntries().filter((e) => e.event === 'call').at(-1);
  assert.equal(entry.decision, 'allowed');
  assert.equal(entry.command, 'uptime');
  assert.equal(entry.exitCode, 0);
});

test('a target name that cannot be printed is refused and logged as unprintable', async () => {
  const server = { toString() { throw new Error('no string form'); } };
  const r = await callTool('ssh_exec', { server, command: 'uptime' }, env);
  assert.deepEqual(r, { text: 'invalid arguments: server must be a string', isError: true });
  const entry = auditEntries().at(-1);
  assert.equal(entry.target, '(unprintable)');
  assert.equal(entry.decision, 'refused');
});

test('an unknown cluster says that no clusters are open when there are none', async () => {
  const r = await callTool('kubectl', { cluster: 'lab', args: ['get', 'pods'] }, env);
  assert.equal(r.isError, true);
  assert.equal(r.text, 'unknown cluster: "lab"; targets that are open: none');
});

// A view that shows each name with the project shop before it, and a text of its own for a session that is not live.
const shopView = { target: (short) => `shop/${short}`, noSession: () => 'shop is not running' };

test('with a view the answer for an unknown target shows its names, and the log keeps the short ones', async () => {
  const shown = async (name, args) => (await callTool(name, args, env, { view: shopView })).text;
  const args = { server: 'nope', command: 'uptime' };
  assert.deepEqual(await callTool('ssh_exec', args, env, { view: shopView }), {
    text: 'unknown ssh server: "shop/nope"; targets that are open: shop/web1', isError: true,
  });
  const withView = auditEntries().at(-1);
  assert.deepEqual([withView.target, withView.short, withView.reason], ['nope', 'unknown target', 'unknown ssh server: "nope"; targets that are open: web1']);
  assert.equal((await callTool('ssh_exec', args, env)).text, 'unknown ssh server: "nope"; targets that are open: web1');
  const without = auditEntries().at(-1);
  assert.match(withView.callId, /^[0-9a-f]{16}$/);
  assert.notEqual(withView.callId, without.callId);
  assert.deepEqual({ ...withView, ts: '', callId: '' }, { ...without, ts: '', callId: '' }, 'the entry is the same with a view and without');
  assert.equal(await shown('kubectl', { cluster: 'lab', args: ['get', 'pods'] }), 'unknown cluster: "shop/lab"; targets that are open: none');
  assert.equal(auditEntries().at(-1).reason, 'unknown cluster: "lab"; targets that are open: none');
  // A long name is cut to 64 characters, the project with it.
  assert.equal(await shown('ssh_exec', { server: 'x'.repeat(100), command: 'uptime' }), `unknown ssh server: "shop/${'x'.repeat(58)}…"; targets that are open: shop/web1`);
  assert.equal(auditEntries().at(-1).reason, `unknown ssh server: "${'x'.repeat(63)}…"; targets that are open: web1`);
});

test('with a view the answer without a live session is its text, for every tool', async () => {
  const dir = fs.realpathSync(tempDir('ks-tlx-view-'));
  const none = { ...env, KSPROXY_STATE_DIR: dir };
  assert.deepEqual(await callTool('ssh_exec', { server: 'web1', command: 'uptime' }, none, { view: shopView }), { text: 'shop is not running', isError: true });
  assert.deepEqual(await callTool('list_targets', {}, none, { view: shopView }), { text: 'shop is not running', isError: false });
  assert.deepEqual(await callTool('ssh_exec', { server: 'web1', command: 'uptime' }, none), {
    text: 'no session is running; ask the user to run "ksproxy start" in a terminal', isError: true,
  });
  assert.deepEqual(fs.readdirSync(dir), [], 'nothing was written');
});

test('a view changes no other answer: an allowed call, a refusal, wrong arguments, the list and an unknown tool', async () => {
  for (const [name, args] of [
    ['ssh_exec', { server: 'web1', command: 'uptime' }],
    ['ssh_exec', { server: 'web1', command: 'reboot' }],
    ['ssh_exec', { server: 5, command: 'uptime' }],
    ['ssh_exec', []],
    ['list_targets', {}],
    ['no_such_tool', {}],
  ]) {
    assert.deepEqual(await callTool(name, args, env, { view: shopView }), await callTool(name, args, env), `${name} ${JSON.stringify(args)}`);
  }
});

test('an internal failure is reported as an internal error', async () => {
  const broken = await callTool('list_targets', {}, null);
  assert.equal(broken.isError, true);
  assert.match(broken.text, /^internal error: /);

  const args = { get server() { throw 'plain failure'; } };
  const thrown = await callTool('ssh_exec', args, env);
  assert.deepEqual(thrown, { text: 'internal error: plain failure', isError: true });
});

test('a log that cannot be written is reported on stderr and the call still succeeds', async () => {
  const dir = fs.realpathSync(tempDir('ks-tlx2-'));
  try {
    const session = path.join(dir, 'session');
    fs.mkdirSync(session);
    fs.mkdirSync(path.join(dir, 'logs', 'audit.log'), { recursive: true });
    writeSession(session, {
      version: 1, pid: process.pid, startedAt: 'x', targets: [],
    });
    const messages = [];
    const stderr = { write: (text) => { messages.push(text); } };
    const r = await callTool('list_targets', {}, { ...process.env, KSPROXY_STATE_DIR: dir }, { stderr });
    assert.equal(r.isError, false);
    assert.equal(messages.length, 1);
    assert.match(messages[0], /^ksproxy: could not write audit log: .*EISDIR/);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('the MCP side never creates the logs folder: a missing one is reported and the call still succeeds', async () => {
  const dir = fs.realpathSync(tempDir('ks-tlx3-'));
  try {
    const session = path.join(dir, 'session');
    fs.mkdirSync(session);
    writeSession(session, {
      version: 1, pid: process.pid, startedAt: 'x', targets: [],
    });
    const messages = [];
    const stderr = { write: (text) => { messages.push(text); } };
    const r = await callTool('list_targets', {}, { ...process.env, KSPROXY_STATE_DIR: dir }, { stderr });
    assert.equal(r.isError, false);
    assert.equal(messages.length, 1);
    assert.match(messages[0], /^ksproxy: could not write audit log: .*ENOENT/);
    assert.ok(!fs.existsSync(path.join(dir, 'logs')));
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('targetState reports an ssh target as down when its control socket is gone, and up when it is there', async () => {
  const target = {
    kind: 'ssh', host: 'web1.example.com', socket: path.join(base, 's', 'ssh-web1'), state: 'up',
  };
  assert.equal(await targetState(target, env), 'up');
  assert.equal(await targetState({ ...target, socket: path.join(base, 's', 'missing') }, env), 'down');
});
