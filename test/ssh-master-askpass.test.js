import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  HELPER_NO_ANSWER, MAX_ASK_CONNECTIONS, NOT_ANSWERED, RECONNECT_CANNOT, afterItGotText, askpassServer, refusedText,
} from '../src/kinds/ssh/askpass.js';
import { masterArgs, noQuestionEnv, openMaster } from '../src/kinds/ssh/master.js';
import { socketDir } from '../src/inventory/paths.js';
import { tempDir } from './temp.js';

// openMaster with a saved ssh password (askpass): the trial, the arguments, the environment, the signals and the texts,
// against test/fixtures/fake-ssh.js, which asks through SSH_ASKPASS as OpenSSH does.

const TIMEOUT = { timeout: 60000 };
const fakeSsh = fileURLToPath(new URL('./fixtures/fake-ssh.js', import.meta.url));
const NAME = 'WEB1_PASSWORD';
const VALUE = 'correct horse 42';
const JUMP_VALUE = 'jump horse 7';
// The names of the fake's settings, built from parts.
const key = (name) => ['KSPROXY', name].join('_');

// A world: the state folder with its socket folder, the session folder, a server on them, and the fake ssh with the
// given steps (KSPROXY_FAKE_SSH_ASK) and logs of its words, its environment and its questions.
async function world(t, { steps, server = {}, env: more = {} } = {}) {
  const root = tempDir('ksp-mask-');
  const logs = { env: path.join(root, 'env.log'), ask: path.join(root, 'ask.log') };
  const env = {
    ...process.env,
    KSPROXY_STATE_DIR: root,
    [key('SSH')]: fakeSsh,
    [key('FAKE_SSH_ENV_LOG')]: logs.env,
    [key('FAKE_SSH_ASK_LOG')]: logs.ask,
    [key('FAKE_SSH_ASK_PASSWORD')]: VALUE,
    [key('FAKE_SSH_ASK_JUMP_PASSWORD')]: JUMP_VALUE,
    ...(steps === undefined ? {} : { [key('FAKE_SSH_ASK')]: steps }),
    ...more,
  };
  fs.mkdirSync(socketDir(env), { recursive: true, mode: 0o700 });
  const sessionDir = path.join(root, 'session');
  fs.mkdirSync(sessionDir, { mode: 0o700 });
  const ask = await askpassServer({ env, sessionDir, ...server });
  t.after(() => ask.close());
  return {
    root, env, sessionDir, server: ask, socket: path.join(socketDir(env), 'ssh-web1'), logs,
  };
}

// The lines of a log file of the fake, as objects.
function lines(file) {
  if (!fs.existsSync(file)) return [];
  return fs.readFileSync(file, 'utf8').trim().split('\n').map((one) => JSON.parse(one));
}

// The words and the environment of every -M that ran.
const masters = (w) => lines(w.logs.env).filter((one) => one.argv.includes('-M'));

function login(w, { value = VALUE, other = null, target = 'web1' } = {}) {
  return w.server.login({ target, password: { name: NAME, value }, other });
}

const tick = (ms = 20) => new Promise((resolve) => { setTimeout(resolve, ms); });

async function until(predicate, what) {
  for (let i = 0; i < 1000; i += 1) {
    if (predicate()) return;
    await tick(10);
  }
  assert.fail(`timed out waiting for ${what}`);
}

const HOST_KEY_END = 'Are you sure you want to continue connecting (yes/no/[fingerprint])? ';

test('without askpass the words and the environment of the ssh are those of before, byte for byte', TIMEOUT, async (t) => {
  const w = await world(t);
  const identityFile = path.join(w.root, 'id_web1');
  fs.writeFileSync(identityFile, 'not a key\n', { mode: 0o600 });
  const before = (socket, batch, identity) => [
    '-M', '-N', '-f',
    ...(batch ? ['-o', 'BatchMode=yes'] : []),
    '-o', `ControlPath=${socket}`, '-o', 'ControlPersist=no', '-o', 'ExitOnForwardFailure=yes',
    '-o', 'Port=2222', '-o', 'User=alice',
    ...(identity ? ['-i', identityFile, '-o', 'IdentitiesOnly=yes'] : []),
    '-o', 'ServerAliveInterval=30', '-o', 'ServerAliveCountMax=3',
    '-L', '127.0.0.1:8001:127.0.0.1:6443',
    '--', 'web1',
  ];
  const cases = [
    { batch: false, identity: false },
    { batch: true, identity: false },
    { batch: false, identity: true },
    { batch: true, identity: true },
  ];
  for (const { batch, identity } of cases) {
    fs.rmSync(w.logs.env, { force: true });
    const r = await openMaster({
      socket: w.socket,
      host: 'web1',
      extra: ['-L', '127.0.0.1:8001:127.0.0.1:6443'],
      options: ['Port=2222', 'User=alice'],
      ...(identity ? { identityFile } : {}),
      ...(batch ? { batch } : {}),
    }, w.env);
    assert.deepEqual(r, { ok: true, pid: null });
    const [m] = masters(w);
    assert.deepEqual(m.argv, before(w.socket, batch, identity));
    assert.deepEqual(m.argv, masterArgs(w.socket, 'web1', ['-L', '127.0.0.1:8001:127.0.0.1:6443'], {
      options: ['Port=2222', 'User=alice'], batch, ...(identity ? { identityFile } : {}),
    }));
    assert.deepEqual(m.env, batch ? noQuestionEnv(w.env) : w.env);
  }
  // No trial ran, and the helper was never asked.
  assert.deepEqual(lines(w.logs.ask), []);
});

test('masterArgs with password: BatchMode=no and one prompt before the options, the methods after them without a key', () => {
  assert.deepEqual(masterArgs('/s', 'web1', [], { options: ['Port=2222'], password: true }), [
    '-M', '-N', '-f',
    '-o', 'BatchMode=no', '-o', 'NumberOfPasswordPrompts=1',
    '-o', 'ControlPath=/s', '-o', 'ControlPersist=no', '-o', 'ExitOnForwardFailure=yes',
    '-o', 'Port=2222',
    '-o', 'PreferredAuthentications=keyboard-interactive,password',
    '-o', 'ServerAliveInterval=30', '-o', 'ServerAliveCountMax=3',
    '--', 'web1',
  ]);
  // With a key the owner chose it: ssh may offer it first, and no method is forced.
  assert.deepEqual(masterArgs('/s', 'web1', [], { identityFile: '/k', password: true }), [
    '-M', '-N', '-f',
    '-o', 'BatchMode=no', '-o', 'NumberOfPasswordPrompts=1',
    '-o', 'ControlPath=/s', '-o', 'ControlPersist=no', '-o', 'ExitOnForwardFailure=yes',
    '-i', '/k', '-o', 'IdentitiesOnly=yes',
    '-o', 'ServerAliveInterval=30', '-o', 'ServerAliveCountMax=3',
    '--', 'web1',
  ]);
});

test('the password question of the started ssh gets the saved value: it opens, and the value is in no word or variable', TIMEOUT, async (t) => {
  for (const steps of ['password', 'kbdint', 'kbdint84']) {
    const w = await world(t, { steps });
    const one = login(w);
    const r = await openMaster({
      socket: w.socket, host: 'web1', options: ['Port=2222'], askpass: one,
    }, w.env);
    assert.deepEqual(r, { ok: true, pid: null, password: { asked: true, given: true } }, steps);
    // The login ended with the open: its token is worth nothing now.
    assert.equal(one.signal.aborted, true);
    const [m] = masters(w);
    assert.deepEqual(m.argv, masterArgs(w.socket, 'web1', [], { options: ['Port=2222'], password: true }));
    assert.deepEqual(m.env, one.env);
    assert.equal(m.env.SSH_ASKPASS, path.join(w.sessionDir, 'ssh-askpass'));
    // The value is in no word and no variable of the ssh, but the fake's own setting that is the server's password.
    const seen = { argv: m.argv, env: { ...m.env } };
    delete seen.env[key('FAKE_SSH_ASK_PASSWORD')];
    assert.ok(!JSON.stringify(seen).includes(VALUE));
    const asked = lines(w.logs.ask);
    assert.equal(asked.length, 1);
    assert.equal(asked[0].right, true);
    assert.ok(/password: $/i.test(asked[0].prompt), asked[0].prompt);
  }
});

test('a wrong value: ssh failed after it got the value', TIMEOUT, async (t) => {
  const w = await world(t, { steps: 'password' });
  const r = await openMaster({ socket: w.socket, host: 'web1', askpass: login(w, { value: 'wrong value' }) }, w.env);
  assert.deepEqual(r, { ok: false, error: afterItGotText(255, NAME), password: { asked: true, given: true } });
  assert.equal(r.error, 'ssh exited with code 255 after it got WEB1_PASSWORD; if the server refused it, replace it');
});

test('a wrong value at a server that asks twice (PAM): the server refused it, sent once', TIMEOUT, async (t) => {
  const w = await world(t, { steps: 'kbdint,password' });
  const r = await openMaster({ socket: w.socket, host: 'web1', askpass: login(w, { value: 'wrong value' }) }, w.env);
  assert.deepEqual(r, { ok: false, error: refusedText(NAME), password: { asked: true, given: true } });
  // Only the first question got the value: the second one ended the ssh.
  assert.deepEqual(lines(w.logs.ask).map((one) => [one.prompt, one.right]), [['(alice@web1) Password: ', false]]);
  // The right value at the first of the two: it opens.
  const good = await openMaster({ socket: w.socket, host: 'web1', askpass: login(w) }, w.env);
  assert.deepEqual(good, { ok: true, pid: null, password: { asked: true, given: true } });
});

test('a key that was enough: nothing asked, given false, and no method forced', TIMEOUT, async (t) => {
  const w = await world(t, { steps: 'hostkey' });
  const identityFile = path.join(w.root, 'id_web1');
  fs.writeFileSync(identityFile, 'not a key\n', { mode: 0o600 });
  const r = await openMaster({
    socket: w.socket, host: 'web1', identityFile, askpass: login(w, { other: async () => 'yes' }),
  }, w.env);
  assert.deepEqual(r, { ok: true, pid: null, password: { asked: false, given: false } });
  assert.ok(!masters(w)[0].argv.some((word) => word.startsWith('PreferredAuthentications')));
});

test('the host key question goes to other, with the target; at a reconnect it ends the login', TIMEOUT, async (t) => {
  const w = await world(t, { steps: 'hostkey,password' });
  const seen = [];
  const r = await openMaster({
    socket: w.socket,
    host: 'web1',
    askpass: login(w, {
      other: async (text, { target, jump }) => {
        seen.push({ end: text.endsWith(HOST_KEY_END), target, jump });
        return 'yes';
      },
    }),
  }, w.env);
  assert.deepEqual(r, { ok: true, pid: null, password: { asked: true, given: true } });
  assert.deepEqual(seen, [{ end: true, target: 'web1', jump: false }]);

  const again = await openMaster({ socket: w.socket, host: 'web1', askpass: login(w) }, w.env);
  assert.deepEqual(again, { ok: false, error: RECONNECT_CANNOT, password: { asked: false, given: false } });
});

test('the question of a jump, another pid with the words of a jump, never gets the value', TIMEOUT, async (t) => {
  const w = await world(t, { steps: 'jump,password' });
  const seen = [];
  const r = await openMaster({
    socket: w.socket,
    host: 'web1',
    askpass: login(w, {
      other: async (text, { jump }) => {
        seen.push({ text, jump });
        return JUMP_VALUE;
      },
    }),
  }, w.env);
  assert.deepEqual(r, { ok: true, pid: null, password: { asked: true, given: true } });
  assert.deepEqual(seen, [{ text: "alice@jump1's password: ", jump: true }]);
  const asked = lines(w.logs.ask);
  assert.deepEqual(asked.map((one) => [one.prompt, one.right]), [["alice@jump1's password: ", true], ["alice@web1's password: ", true]]);
  assert.notEqual(asked[0].pid, asked[1].pid);
  assert.deepEqual(asked[0].argv, ['-l', 'alice', '-p', '2222', '-W', '[web1]:2222', 'jump1']);

  // At a reconnect the jump's question ends the login; the jump's ssh is ended by the program file.
  fs.rmSync(w.logs.ask);
  const again = await openMaster({ socket: w.socket, host: 'web1', askpass: login(w) }, w.env);
  assert.deepEqual(again, { ok: false, error: RECONNECT_CANNOT, password: { asked: false, given: false } });
  // Enter alone at the jump's password question: no answer, and no empty password.
  const empty = await openMaster({ socket: w.socket, host: 'web1', askpass: login(w, { other: async () => '' }) }, w.env);
  assert.deepEqual(empty, { ok: false, error: NOT_ANSWERED, password: { asked: false, given: false } });
  assert.deepEqual(lines(w.logs.ask), []);
});

test('the trial of the program file: when it fails nothing runs and the session folder is named', TIMEOUT, async (t) => {
  const w = await world(t, { steps: 'password', server: { node: path.join(tempDir('ksp-maskn-'), 'gone', 'node') } });
  const one = login(w);
  const r = await openMaster({ socket: w.socket, host: 'web1', askpass: one }, w.env);
  assert.deepEqual(r, {
    ok: false, error: `the ssh helper cannot run in "${w.sessionDir}"`, password: { asked: false, given: false },
  });
  assert.deepEqual(masters(w), []);
  assert.equal(one.signal.aborted, true);
});

test('a stop by the owner stays stopped, also during a question; the question ends with it', TIMEOUT, async (t) => {
  const w = await world(t, { steps: 'hostkey,password' });
  const owner = new AbortController();
  let stop;
  const one = login(w, {
    other: (text, options) => new Promise((resolve) => {
      ({ stop } = options);
      stop.addEventListener('abort', () => resolve(null));
    }),
  });
  const opening = openMaster({
    socket: w.socket, host: 'web1', askpass: one, signal: owner.signal,
  }, w.env);
  await until(() => stop !== undefined, 'the host key question');
  owner.abort();
  assert.deepEqual(await opening, { ok: false, error: 'stopped', password: { asked: false, given: false } });
  assert.equal(stop.aborted, true);
  assert.equal(one.signal.aborted, true);

  // Stopped before: no trial, no ssh.
  const before = new AbortController();
  before.abort();
  const two = login(w);
  assert.deepEqual(await openMaster({
    socket: w.socket, host: 'web1', askpass: two, signal: before.signal,
  }, w.env), { ok: false, error: 'stopped', password: { asked: false, given: false } });
  assert.equal(two.signal.aborted, true);
  assert.equal(masters(w).length, 1);
});

test('a stop by the owner during the trial: stopped, and no ssh', TIMEOUT, async (t) => {
  // A Node that takes its time: the trial runs until the stop.
  const slow = path.join(tempDir('ksp-masks-'), 'node');
  fs.writeFileSync(slow, '#!/bin/sh\nsleep 30\n', { mode: 0o700 });
  const w = await world(t, { steps: 'password', server: { node: slow } });
  const owner = new AbortController();
  const one = login(w);
  const opening = openMaster({
    socket: w.socket, host: 'web1', askpass: one, signal: owner.signal,
  }, w.env);
  await tick(300);
  owner.abort();
  assert.deepEqual(await opening, { ok: false, error: 'stopped', password: { asked: false, given: false } });
  assert.deepEqual(masters(w), []);
});

test('the end of the helper during a login (close of start) stops that ssh: stopped', TIMEOUT, async (t) => {
  const w = await world(t, { steps: 'hostkey,password' });
  let asked = false;
  const one = login(w, {
    other: (text, { stop }) => new Promise((resolve) => {
      asked = true;
      stop.addEventListener('abort', () => resolve(null));
    }),
  });
  const opening = openMaster({ socket: w.socket, host: 'web1', askpass: one }, w.env);
  await until(() => asked, 'the host key question');
  await w.server.close();
  assert.deepEqual(await opening, { ok: false, error: 'stopped', password: { asked: false, given: false } });
});

test('a helper refused for the limit of connections: the program file ends the ssh, and the text says so', TIMEOUT, async (t) => {
  const w = await world(t, { steps: 'password', server: { requestTimeoutMs: 60000 } });
  const one = login(w);
  const idle = [];
  for (let i = 0; i < MAX_ASK_CONNECTIONS; i += 1) {
    await new Promise((resolve) => {
      const conn = net.connect(one.env.KSPROXY_ASK_SOCKET, resolve);
      conn.on('error', () => {});
      idle.push(conn);
    });
  }
  t.after(() => idle.forEach((conn) => conn.destroy()));
  const r = await openMaster({ socket: w.socket, host: 'web1', askpass: one }, w.env);
  assert.deepEqual(r, { ok: false, error: HELPER_NO_ANSWER, password: { asked: false, given: false } });
});

test('with askpass and batch, askpass wins: passwords stay on, and the helper is the only one asked', TIMEOUT, async (t) => {
  const w = await world(t, { steps: 'password' });
  const one = login(w);
  const r = await openMaster({
    socket: w.socket, host: 'web1', askpass: one, batch: true,
  }, w.env);
  assert.deepEqual(r, { ok: true, pid: null, password: { asked: true, given: true } });
  const [m] = masters(w);
  assert.deepEqual(m.argv, masterArgs(w.socket, 'web1', [], { password: true }));
  assert.ok(!m.argv.includes('BatchMode=yes'));
  assert.deepEqual(m.env, one.env);
});

test('the fake: with BatchMode=yes it asks nothing and fails, as ssh does', TIMEOUT, async (t) => {
  const w = await world(t, { steps: 'hostkey' });
  const r = await openMaster({ socket: w.socket, host: 'web1', batch: true }, w.env);
  assert.deepEqual(r, { ok: false, error: 'ssh exited with code 255' });
  const v = await world(t, { steps: 'password' });
  assert.deepEqual(await openMaster({ socket: v.socket, host: 'web1', batch: true }, v.env), { ok: false, error: 'ssh exited with code 255' });
  assert.deepEqual(lines(w.logs.ask), []);
  assert.deepEqual(lines(v.logs.ask), []);
});

test('the other ways out with askpass: a key file, a spawn error, a failure before the question; the login ends each time', TIMEOUT, async (t) => {
  const w = await world(t, { steps: 'password' });
  const missing = login(w);
  assert.deepEqual(await openMaster({
    socket: w.socket, host: 'web1', identityFile: path.join(w.root, 'none'), askpass: missing,
  }, w.env), { ok: false, error: `identity file not found: "${path.join(w.root, 'none')}"`, password: { asked: false, given: false } });
  assert.equal(missing.signal.aborted, true);

  const spawnFails = login(w);
  const r = await openMaster({ socket: w.socket, host: 'web1', askpass: spawnFails }, { ...w.env, [key('SSH')]: path.join(w.root, 'no-ssh') });
  assert.match(r.error, /ENOENT/);
  assert.deepEqual(r.password, { asked: false, given: false });
  assert.equal(spawnFails.signal.aborted, true);

  // The ssh gets the environment of the login, made from that of the server.
  const v = await world(t, { steps: 'password', env: { [key('FAKE_SSH_FAIL_HOST')]: 'web1' } });
  const early = login(v);
  assert.deepEqual(await openMaster({ socket: v.socket, host: 'web1', askpass: early }, v.env), {
    ok: false, error: 'ssh exited with code 255', password: { asked: false, given: false },
  });
  assert.equal(early.signal.aborted, true);
});

test('a question left open when the time limit ends the ssh: the question of ssh was not answered', TIMEOUT, async (t) => {
  const w = await world(t, { steps: 'hostkey,password' });
  let stop;
  const one = login(w, {
    other: (text, options) => new Promise((resolve) => {
      ({ stop } = options);
      stop.addEventListener('abort', () => resolve(null));
    }),
  });
  const r = await openMaster({
    socket: w.socket, host: 'web1', askpass: one, timeoutMs: 1500,
  }, w.env);
  assert.deepEqual(r, { ok: false, error: NOT_ANSWERED, password: { asked: false, given: false } });
  assert.equal(stop.aborted, true);
});

test('the time limit with no question open keeps the text of the code, also after a SIGKILL', TIMEOUT, async (t) => {
  // hang: the fake ssh waits and lets SIGTERM pass, so run sends SIGKILL 2 s later; that is no "no answer".
  const w = await world(t, { steps: 'hang' });
  assert.deepEqual(await openMaster({
    socket: w.socket, host: 'web1', askpass: login(w), timeoutMs: 500,
  }, w.env), { ok: false, error: 'ssh exited with code null', password: { asked: false, given: false } });
  const v = await world(t, { steps: 'password,hang' });
  assert.deepEqual(await openMaster({
    socket: v.socket, host: 'web1', askpass: login(v), timeoutMs: 1500,
  }, v.env), { ok: false, error: afterItGotText(null, NAME), password: { asked: true, given: true } });
});

test('the question of the ssh is stopped as soon as the ssh ends, before its connection is cleaned up', TIMEOUT, async (t) => {
  const w = await world(t, { steps: 'hostkey,password' });
  const hold = path.join(w.root, 'exit-wait');
  const owner = new AbortController();
  let stop;
  const one = login(w, {
    other: (text, options) => new Promise((resolve) => {
      ({ stop } = options);
      stop.addEventListener('abort', () => resolve(null));
    }),
  });
  const env = { ...w.env, [key('FAKE_SSH_EXIT_WAIT')]: hold };
  const opening = openMaster({
    socket: w.socket, host: 'web1', askpass: one, signal: owner.signal,
  }, env);
  await until(() => stop !== undefined, 'the host key question');
  // From now on the -O exit of the clean-up waits until the file is gone.
  fs.writeFileSync(hold, '');
  let done = false;
  opening.then(() => { done = true; });
  owner.abort();
  for (let i = 0; i < 300 && !stop.aborted; i += 1) await tick(10);
  assert.equal(stop.aborted, true);
  assert.equal(done, false);
  fs.rmSync(hold);
  assert.deepEqual(await opening, { ok: false, error: 'stopped', password: { asked: false, given: false } });
});

test('the end of the login during the trial stops the trial, and no ssh runs', TIMEOUT, async (t) => {
  const slow = path.join(tempDir('ksp-masks-'), 'node');
  fs.writeFileSync(slow, '#!/bin/sh\nsleep 30\n', { mode: 0o700 });
  const w = await world(t, { steps: 'password', server: { node: slow } });
  const one = login(w);
  const started = Date.now();
  const opening = openMaster({ socket: w.socket, host: 'web1', askpass: one }, w.env);
  await tick(300);
  await w.server.close();
  assert.deepEqual(await opening, { ok: false, error: 'stopped', password: { asked: false, given: false } });
  assert.ok(Date.now() - started < 5000, `took ${Date.now() - started} ms`);
  assert.deepEqual(masters(w), []);
});

test('masterArgs: password drops batch, so the password cannot be switched off', () => {
  assert.deepEqual(
    masterArgs('/s', 'web1', [], { batch: true, password: true }),
    masterArgs('/s', 'web1', [], { password: true }),
  );
});
