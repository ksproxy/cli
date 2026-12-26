import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { EventEmitter } from 'node:events';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  ASK_PROGRAM_NAME, CANNOT_SHOW, HELPER_NO_ANSWER, MAX_ASK_CONNECTIONS, NOT_ANSWERED, NO_TERMINAL, PASSWORD_RE,
  RECONNECT_CANNOT, afterItGotText, askpassServer, decide, endText, programText, questionText, refusedText,
  shellQuote, sshPasswordProblem, terminalQuestion,
} from '../src/kinds/ssh/askpass.js';
import { askSocketPath, socketDir } from '../src/inventory/paths.js';
import { MAX_ASK_LINE_BYTES } from '../src/ssh-askpass.js';
import { makeTerminal } from '../src/cli/terminal.js';
import { tempDir } from './temp.js';

const TIMEOUT = { timeout: 30000 };
const HELPER = fileURLToPath(new URL('../src/ssh-askpass.js', import.meta.url));
const NAME = 'WEB1_PASSWORD';
const VALUE = 'correct horse 42';
const PASSWORD = { name: NAME, value: VALUE };
// The texts that OpenSSH 8.4 and 10.0 gave in the trial of step 0.
const Q_PASSWORD = "alice@web1's password: ";
const Q_KBDINT = '(alice@web1) Password: ';
const Q_KBDINT_84 = 'Password: ';
const Q_JUMP = "alice@jump1's password: ";
const Q_HOST_KEY = "The authenticity of host '[web1]:2222 ([192.0.2.10]:2222)' can't be established.\n"
  + 'ED25519 key fingerprint is SHA256:Xq0bWm2l1mR6c9tYkq6S2yH9b9nq3n0m0zj8qv7m1aQ.\n'
  + 'This key is not known by any other names.\n'
  + 'Are you sure you want to continue connecting (yes/no/[fingerprint])? ';

// The stand-in of a process: a script of /bin/sh under a name of our own, in a folder whose path has no ssh in it. ps
// shows its path in the arguments of its process ("/bin/sh DIR/ssh -c ..."), and the script of -c runs in that same
// process, so it is the parent of what it starts. Not a copy of /bin/sh: macOS kills a copy of a system program that
// runs from another place (SIGKILL before it does anything).
const STAND_IN = '#!/bin/sh\n[ "$1" = -c ] || exit 2\nshift\neval "$1"\n';

function standIns() {
  let dir = tempDir('ksp-askk-');
  while (dir.includes('ssh')) dir = tempDir('ksp-askk-');
  for (const name of ['ssh', 'asker']) fs.writeFileSync(path.join(dir, name), STAND_IN, { mode: 0o755 });
  return { ssh: path.join(dir, 'ssh'), asker: path.join(dir, 'asker'), dir };
}

// Runs a stand-in with sh -c script: its pid at once (onPid), then { code, signal, out }.
function runStandIn(file, script, env, onPid = () => {}) {
  return new Promise((resolve) => {
    const child = spawn(file, ['-c', script], { env, stdio: ['ignore', 'pipe', 'pipe'] });
    onPid(child.pid);
    let out = '';
    child.stdout.on('data', (chunk) => { out += chunk; });
    child.stderr.on('data', () => {});
    child.on('close', (code, signal) => resolve({ code, signal, out }));
  });
}

// The script of a stand-in that asks the helper as ssh does: the program in PROG, the question in Q, the answer
// into the file OUT, then it says that it is still there.
const ASKS = '"$PROG" "$Q" > "$OUT"; echo "after $?"';

// A world: the state folder with its socket folder, the session folder, and a server on them.
async function world(t, options = {}) {
  const root = tempDir('ksp-askw-');
  const env = { ...process.env, KSPROXY_STATE_DIR: root, ...options.env };
  fs.mkdirSync(socketDir(env), { recursive: true, mode: 0o700 });
  const sessionDir = path.join(root, 'session');
  fs.mkdirSync(sessionDir, { mode: 0o700 });
  const server = await askpassServer({ env, sessionDir, ...options.server });
  t.after(() => server.close());
  return { root, env, sessionDir, server, out: path.join(root, 'answer') };
}

// Writes one line to the socket and collects what comes back until the server closes the connection.
function raw(socket, text, { keepOpen = false } = {}) {
  return new Promise((resolve) => {
    const conn = net.connect(socket);
    let got = '';
    conn.setEncoding('utf8');
    conn.on('data', (chunk) => { got += chunk; });
    conn.on('error', () => {});
    conn.on('close', () => resolve(got));
    conn.on('connect', () => { if (text !== null) conn.write(text); if (!keepOpen && text === null) conn.end(); });
  });
}

const line = (message) => `${JSON.stringify(message)}\n`;
const answerLine = (answer) => line({ answer });

function fakeTerminal({ tty = true } = {}) {
  const input = new EventEmitter();
  input.isTTY = tty;
  input.setRawMode = () => {};
  input.resume = () => {};
  input.pause = () => {};
  const output = { text: '', write(s) { this.text += s; return true; } };
  const signals = new EventEmitter();
  signals.on('SIGINT', () => {});
  return { input, output, terminal: makeTerminal({ input, output, signals }) };
}

const tick = (ms = 20) => new Promise((resolve) => { setTimeout(resolve, ms); });

async function until(predicate, what) {
  for (let i = 0; i < 500; i += 1) {
    if (predicate()) return;
    await tick(10);
  }
  assert.fail(`timed out waiting for ${what}`);
}

test('the texts of a login that ends', () => {
  assert.equal(refusedText(NAME), 'the server refused WEB1_PASSWORD');
  assert.equal(afterItGotText(255, NAME), 'ssh exited with code 255 after it got WEB1_PASSWORD; if the server refused it, replace it');
  assert.equal(NOT_ANSWERED, 'the question of ssh was not answered');
  assert.equal(CANNOT_SHOW, 'ssh asked a question that ksproxy cannot show');
  assert.equal(HELPER_NO_ANSWER, 'the ssh helper gave no answer');
  assert.equal(NO_TERMINAL, 'ssh asked a question, and ksproxy start has no terminal');
  assert.equal(RECONNECT_CANNOT, 'ssh asked a question that a reconnect cannot answer');
  assert.equal(ASK_PROGRAM_NAME, 'ssh-askpass');
  assert.equal(MAX_ASK_CONNECTIONS, 8);
});

test('endText: the text of the login first, then after it got, then the exit code', () => {
  assert.equal(endText({ asked: true, given: true, error: refusedText(NAME) }, NAME, 255), 'the server refused WEB1_PASSWORD');
  assert.equal(endText({ asked: true, given: true, error: null }, NAME, 255), afterItGotText(255, NAME));
  assert.equal(endText({ asked: false, given: false, error: null }, NAME, 255), 'ssh exited with code 255');
});

test('PASSWORD_RE matches the password questions of OpenSSH and nothing else', () => {
  for (const text of [Q_PASSWORD, Q_KBDINT, Q_KBDINT_84, Q_JUMP, 'Password:', 'password: ', 'Password for alice@web1:', 'PASSWORD: ']) {
    assert.ok(PASSWORD_RE.test(text), text);
  }
  for (const text of [
    'Enter password:', 'LDAP Password:', 'Old password: ', 'New password: ', 'One-time password (OATH) for alice@web1: ',
    'Enter passphrase for key /home/alice/.ssh/id_ed25519: ', 'Enter PIN for ED25519-SK key: ', 'Verification code: ',
    'Passwort: ', Q_HOST_KEY, 'Password: \n', ' Password: ', '(a b@web1) Password: ', "alice@web1's password:  ",
  ]) {
    assert.ok(!PASSWORD_RE.test(text), text);
  }
});

test('decide: the password only for a password question of the started ssh, once', () => {
  assert.equal(decide({ pid: 10, startedPid: 10, prompt: Q_PASSWORD, asked: false }), 'password');
  // Rule 2: another pid, a jump, or no pid yet.
  assert.equal(decide({ pid: 11, startedPid: 10, prompt: Q_PASSWORD, asked: false }), 'other');
  assert.equal(decide({ pid: 10, startedPid: null, prompt: Q_PASSWORD, asked: false }), 'other');
  // Rule 3: not a password question.
  assert.equal(decide({ pid: 10, startedPid: 10, prompt: Q_HOST_KEY, asked: false }), 'other');
  // Rule 4: the second time.
  assert.equal(decide({ pid: 10, startedPid: 10, prompt: Q_KBDINT, asked: true }), 'refused');
  assert.equal(decide({ pid: 11, startedPid: 10, prompt: Q_KBDINT, asked: true }), 'other');
});

test('sshPasswordProblem: one line of at most 1023 bytes without CR, LF and NUL', () => {
  const text = 'WEB1_PASSWORD cannot be an ssh password: it has a line end or is longer than 1023 bytes';
  assert.equal(sshPasswordProblem(NAME, VALUE), null);
  assert.equal(sshPasswordProblem(NAME, 'x'.repeat(1023)), null);
  for (const bad of ['x'.repeat(1024), 'a\nb', 'a\rb', 'a\u0000b', 'é'.repeat(512)]) assert.equal(sshPasswordProblem(NAME, bad), text);
  assert.ok(!sshPasswordProblem(NAME, 'secret\n').includes('secret'));
});

test('questionText: every line cleaned and cut, the target first, (hidden) last', () => {
  assert.equal(questionText('web1', Q_JUMP), "ssh of web1: alice@jump1's password: (hidden) ");
  const lines = questionText('web1', Q_HOST_KEY).split('\n');
  assert.equal(lines.length, 4);
  assert.equal(lines[0], "ssh of web1: The authenticity of host '[web1]:2222 ([192.0.2.10]:2222)' can't be established.");
  assert.equal(lines[3], 'Are you sure you want to continue connecting (yes/no/[fingerprint])? (hidden) ');
  const evil = questionText('web1', `a\u001b[2Jb\r\nc‮d\n\n`).split('\n');
  assert.deepEqual(evil, ['ssh of web1: a\\u001b[2Jb', 'c\\u202ed (hidden) ']);
  const cut = questionText('web1', 'y'.repeat(1000));
  assert.ok(cut.length < 300, cut);
  assert.ok(cut.endsWith('... (hidden) '));
  assert.equal(questionText('web1', ''), 'ssh of web1: (hidden) ');
});

test('questionText of a jump: the first line says the question comes from a jump on the way to the target', () => {
  assert.equal(questionText('web1', Q_JUMP, { jump: true }), "ssh of a jump to web1: alice@jump1's password: (hidden) ");
  const lines = questionText('web1', Q_HOST_KEY, { jump: true }).split('\n');
  assert.equal(lines[0], "ssh of a jump to web1: The authenticity of host '[web1]:2222 ([192.0.2.10]:2222)' can't be established.");
  assert.equal(questionText('we\u001bb1', 'x', { jump: true }), 'ssh of a jump to we\\u001bb1: x (hidden) ');
  assert.equal(questionText('web1', Q_JUMP, { jump: false }), questionText('web1', Q_JUMP));
});

test('shellQuote and programText: the program of the plan, each path quoted for /bin/sh', () => {
  assert.equal(shellQuote("/a b/it's"), "'/a b/it'\\''s'");
  const text = programText('/opt/node/bin/node', '/x/src/ssh-askpass.js');
  assert.equal(text, [
    '#!/bin/sh',
    '# Without an argument: the trial of ksproxy. ssh always gives one.',
    "[ \"$#\" -eq 0 ] && exec '/opt/node/bin/node' --disable-sigusr1 '/x/src/ssh-askpass.js'",
    '[ "$SSH_ASKPASS_PROMPT" = none ] && exit 0',
    "'/opt/node/bin/node' --disable-sigusr1 '/x/src/ssh-askpass.js' \"$PPID\" \"$1\" && exit 0",
    '# No answer: the asking ssh is ended, as it would send an empty password.',
    'case "$(ps -ww -o args= -p "$PPID" 2>/dev/null)" in',
    "  ''|*ssh*) [ \"$PPID\" -gt 1 ] && kill -KILL \"$PPID\" ;;",
    'esac',
    'exit 1',
    '',
  ].join('\n'));
});

test('the server makes the socket 0600 and the program file 0700, and close removes both', TIMEOUT, async (t) => {
  const w = await world(t);
  const socket = askSocketPath(w.env);
  const program = path.join(w.sessionDir, ASK_PROGRAM_NAME);
  assert.equal(w.server.socket, socket);
  assert.equal(w.server.program, program);
  assert.ok(fs.statSync(socket).isSocket());
  assert.equal(fs.statSync(socket).mode & 0o777, 0o600);
  assert.equal(fs.statSync(program).mode & 0o777, 0o700);
  assert.equal(fs.readFileSync(program, 'utf8'), programText(process.execPath, HELPER));
  assert.deepEqual(fs.readdirSync(w.sessionDir), [ASK_PROGRAM_NAME]);
  await w.server.close();
  assert.ok(!fs.existsSync(socket));
  assert.ok(!fs.existsSync(program));
  await w.server.close();
  assert.throws(() => w.server.login({ target: 'web1', password: PASSWORD, other: null }), /closed/);
});

test('an old file at the socket path is removed first', TIMEOUT, async (t) => {
  const root = tempDir('ksp-askw-');
  const env = { ...process.env, KSPROXY_STATE_DIR: root };
  fs.mkdirSync(socketDir(env), { recursive: true });
  fs.writeFileSync(askSocketPath(env), 'old');
  const server = await askpassServer({ env, sessionDir: root });
  t.after(() => server.close());
  assert.ok(fs.statSync(askSocketPath(env)).isSocket());
});

test('the server fails cleanly without a socket folder, without a session folder, and when chmod fails', TIMEOUT, async (t) => {
  const root = tempDir('ksp-askw-');
  const env = { ...process.env, KSPROXY_STATE_DIR: root };
  await assert.rejects(askpassServer({ env, sessionDir: root }), /ENOENT|EACCES/);
  assert.deepEqual(fs.readdirSync(root), []);
  fs.mkdirSync(socketDir(env));
  await assert.rejects(askpassServer({ env, sessionDir: path.join(root, 'none') }), /ENOENT/);
  assert.deepEqual(fs.readdirSync(socketDir(env)), []);
  assert.deepEqual(fs.readdirSync(root), ['s']);
  t.mock.method(fs, 'chmodSync', () => { throw new Error('chmod failed'); });
  await assert.rejects(askpassServer({ env, sessionDir: root }), /chmod failed/);
  assert.deepEqual(fs.readdirSync(socketDir(env)), []);
  assert.deepEqual(fs.readdirSync(root), ['s']);
});

test('the environment of a login: the four variables, a token of its own, no SSH_ASKPASS_PROMPT, no value', TIMEOUT, async (t) => {
  const w = await world(t, { env: { SSH_ASKPASS_PROMPT: 'none', KEEP_ME: 'yes' } });
  const one = w.server.login({ target: 'web1', password: PASSWORD, other: null });
  const two = w.server.login({ target: 'web2', password: PASSWORD, other: null });
  assert.equal(one.env.SSH_ASKPASS, path.join(w.sessionDir, ASK_PROGRAM_NAME));
  assert.equal(one.env.SSH_ASKPASS_REQUIRE, 'force');
  assert.equal(one.env.KSPROXY_ASK_SOCKET, askSocketPath(w.env));
  assert.match(one.env.KSPROXY_ASK_TOKEN, /^[0-9a-f]{64}$/);
  assert.notEqual(one.env.KSPROXY_ASK_TOKEN, two.env.KSPROXY_ASK_TOKEN);
  assert.equal(one.env.KEEP_ME, 'yes');
  assert.ok(!Object.hasOwn(one.env, 'SSH_ASKPASS_PROMPT'));
  assert.equal(w.env.SSH_ASKPASS_PROMPT, 'none');
  assert.ok(!JSON.stringify(one.env).includes(VALUE));
  assert.equal(one.signal.aborted, false);
  assert.deepEqual(one.result(), { asked: false, given: false, error: null });
  // What openMaster needs besides: the name of the secret for its texts, and the program file for the trial.
  assert.equal(one.name, NAME);
  assert.equal(one.program, path.join(w.sessionDir, ASK_PROGRAM_NAME));
  assert.equal(one.program, w.server.program);
});

test('given only once the value was handed to the helper: a write that fails after it was queued is no answer', TIMEOUT, async (t) => {
  const w = await world(t);
  for (let i = 0; i < 5; i += 1) {
    const login = w.server.login({ target: 'web1', password: PASSWORD, other: null });
    login.started(10);
    // The question and at once the end of the client: the server reads the line, and its write then finds no reader.
    await new Promise((resolve) => {
      const conn = net.connect(login.env.KSPROXY_ASK_SOCKET, () => {
        conn.write(line({ token: login.env.KSPROXY_ASK_TOKEN, pid: 10, prompt: Q_PASSWORD }), () => conn.destroy());
      });
      conn.on('error', () => {});
      conn.on('close', resolve);
    });
    // The write was queued, as the server had not seen the close yet, and then failed (EPIPE): not given.
    await until(() => login.signal.aborted, 'the end of the login');
    assert.deepEqual(login.result(), { asked: true, given: false, error: HELPER_NO_ANSWER });
  }
});

test('a login refuses a value that is empty or that ssh cannot take', TIMEOUT, async (t) => {
  const w = await world(t);
  assert.throws(() => w.server.login({ target: 'web1', password: { name: NAME, value: '' }, other: null }), /^Error: WEB1_PASSWORD is not set$/);
  assert.throws(() => w.server.login({ target: 'web1', password: { name: NAME, value: 'a\nb' }, other: null }), /WEB1_PASSWORD cannot be an ssh password/);
});

test('the stand-ins run their script in their own process; ps names ssh in the arguments of one and not of the other', TIMEOUT, async () => {
  const stand = standIns();
  const script = 'echo "$$"; ps -o args= -p "$$"';
  for (const [file, named] of [[stand.ssh, true], [stand.asker, false]]) {
    let pid;
    const r = await runStandIn(file, script, process.env, (one) => { pid = one; });
    assert.equal(r.code, 0);
    const [own, args] = r.out.split('\n');
    assert.equal(Number(own), pid);
    assert.ok(args.includes(file), args);
    assert.equal(args.includes('ssh'), named, args);
  }
});

test('the password question of the started ssh gets the value, and nothing of it is in an argument, a variable or a file', TIMEOUT, async (t) => {
  const w = await world(t);
  const stand = standIns();
  const login = w.server.login({ target: 'web1', password: PASSWORD, other: null });
  const record = path.join(w.root, 'record');
  const script = `echo "$0 $*" > "${record}"; env >> "${record}"; ${ASKS}`;
  const env = {
    ...login.env, PROG: login.env.SSH_ASKPASS, Q: Q_PASSWORD, OUT: w.out,
  };
  const r = await runStandIn(stand.ssh, script, env, (pid) => login.started(pid));
  assert.deepEqual(r, { code: 0, signal: null, out: 'after 0\n' });
  assert.equal(fs.readFileSync(w.out, 'utf8'), `${VALUE}\n`);
  assert.deepEqual(login.result(), { asked: true, given: true, error: null });
  assert.equal(login.signal.aborted, false);
  fs.rmSync(w.out);
  // The value is in no argument and no variable of the ssh, so none of the helper, and in no file of the folders.
  assert.ok(!fs.readFileSync(record, 'utf8').includes(VALUE));
  const files = [w.sessionDir, socketDir(w.env), w.root].flatMap((dir) => fs.readdirSync(dir).map((name) => path.join(dir, name)));
  for (const file of files.filter((one) => fs.statSync(one).isFile())) {
    assert.ok(!fs.readFileSync(file, 'utf8').includes(VALUE), file);
  }
  login.end();
  assert.equal(login.signal.aborted, true);
  assert.deepEqual(login.result(), { asked: true, given: true, error: null });
});

test('the password question again ends the login: the server refused, and that ssh is ended', TIMEOUT, async (t) => {
  const w = await world(t);
  const stand = standIns();
  const login = w.server.login({ target: 'web1', password: PASSWORD, other: null });
  const env = { ...login.env, PROG: login.env.SSH_ASKPASS, OUT: w.out };
  const r = await runStandIn(stand.ssh, `"$PROG" "$Q1" > "$OUT"; "$PROG" "$Q2" >> "$OUT"; echo "after $?"`, {
    ...env, Q1: Q_KBDINT, Q2: Q_PASSWORD,
  }, (pid) => login.started(pid));
  assert.equal(r.signal, 'SIGKILL');
  assert.equal(r.out, '');
  assert.equal(fs.readFileSync(w.out, 'utf8'), `${VALUE}\n`);
  assert.deepEqual(login.result(), { asked: true, given: true, error: 'the server refused WEB1_PASSWORD' });
  assert.equal(login.signal.aborted, true);
});

test('the question of a jump, another pid, is never given the value: it goes to other', TIMEOUT, async (t) => {
  const w = await world(t);
  const stand = standIns();
  const asked = [];
  const login = w.server.login({
    target: 'web1',
    password: PASSWORD,
    other: async (text, { stop, target, jump }) => {
      asked.push({
        text, target, jump, stop: stop instanceof AbortSignal,
      });
      return 'jump-secret';
    },
  });
  // The outer ssh starts the inner one, as ssh starts the ssh of a ProxyJump; only the outer pid is the started one.
  const env = {
    ...login.env, PROG: login.env.SSH_ASKPASS, Q: Q_JUMP, OUT: w.out, INNER: stand.ssh,
  };
  const r = await runStandIn(stand.ssh, `"$INNER" -c '${ASKS}'; echo "outer $?"`, env, (pid) => login.started(pid));
  assert.equal(r.out, 'after 0\nouter 0\n');
  assert.equal(fs.readFileSync(w.out, 'utf8'), 'jump-secret\n');
  assert.deepEqual(asked, [{
    text: Q_JUMP, target: 'web1', jump: true, stop: true,
  }]);
  assert.deepEqual(login.result(), { asked: false, given: false, error: null });
});

test('a question before started is not given the value', TIMEOUT, async (t) => {
  const w = await world(t);
  const stand = standIns();
  const login = w.server.login({ target: 'web1', password: PASSWORD, other: null });
  const env = {
    ...login.env, PROG: login.env.SSH_ASKPASS, Q: Q_PASSWORD, OUT: w.out,
  };
  const r = await runStandIn(stand.ssh, ASKS, env);
  assert.equal(r.signal, 'SIGKILL');
  assert.equal(fs.readFileSync(w.out, 'utf8'), '');
  assert.deepEqual(login.result(), { asked: false, given: false, error: RECONNECT_CANNOT });
});

test('another question: its answer from other, an empty line too, but never an empty password', TIMEOUT, async (t) => {
  const w = await world(t);
  const answers = new Map([[Q_HOST_KEY, 'yes'], ['Verification code: ', ''], [Q_JUMP, '']]);
  const login = w.server.login({ target: 'web1', password: PASSWORD, other: async (text) => answers.get(text) });
  login.started(10);
  const token = login.env.KSPROXY_ASK_TOKEN;
  assert.equal(await raw(login.env.KSPROXY_ASK_SOCKET, line({ token, pid: 10, prompt: Q_HOST_KEY })), answerLine('yes'));
  assert.equal(await raw(login.env.KSPROXY_ASK_SOCKET, line({ token, pid: 10, prompt: 'Verification code: ' })), answerLine(''));
  assert.deepEqual(login.result(), { asked: false, given: false, error: null });
  // Enter alone at a password question of a jump: no answer, the login ends.
  assert.equal(await raw(login.env.KSPROXY_ASK_SOCKET, line({ token, pid: 11, prompt: Q_JUMP })), '');
  assert.deepEqual(login.result(), { asked: false, given: false, error: NOT_ANSWERED });
  assert.equal(login.signal.aborted, true);
});

test('other that gives no answer, a broken one, or throws: the question was not answered', TIMEOUT, async (t) => {
  const w = await world(t);
  for (const other of [async () => null, async () => 'two\nlines', async () => 'x'.repeat(1024), async () => { throw new Error('gone'); }, async () => 42]) {
    const login = w.server.login({ target: 'web1', password: PASSWORD, other });
    login.started(10);
    const token = login.env.KSPROXY_ASK_TOKEN;
    assert.equal(await raw(login.env.KSPROXY_ASK_SOCKET, line({ token, pid: 10, prompt: Q_HOST_KEY })), '');
    assert.deepEqual(login.result(), { asked: false, given: false, error: NOT_ANSWERED }, other.toString());
    assert.equal(login.signal.aborted, true);
  }
});

test('at a reconnect (other null) another question ends the login', TIMEOUT, async (t) => {
  const w = await world(t);
  const login = w.server.login({ target: 'web1', password: PASSWORD, other: null });
  login.started(10);
  const token = login.env.KSPROXY_ASK_TOKEN;
  assert.equal(await raw(login.env.KSPROXY_ASK_SOCKET, line({ token, pid: 10, prompt: Q_HOST_KEY })), '');
  assert.deepEqual(login.result(), { asked: false, given: false, error: 'ssh asked a question that a reconnect cannot answer' });
  assert.equal(login.signal.aborted, true);
  // Its token is worth nothing now: the password question gets nothing.
  assert.equal(await raw(login.env.KSPROXY_ASK_SOCKET, line({ token, pid: 10, prompt: Q_PASSWORD })), '');
  assert.deepEqual(login.result(), { asked: false, given: false, error: RECONNECT_CANNOT });
});

test('the stop of other fires when the helper connection closes, and when the login ends', TIMEOUT, async (t) => {
  const w = await world(t);
  const stops = [];
  const other = (text, { stop }) => new Promise((resolve) => {
    stops.push(stop);
    stop.addEventListener('abort', () => resolve(null));
  });
  const first = w.server.login({ target: 'web1', password: PASSWORD, other });
  first.started(10);
  const conn = net.connect(first.env.KSPROXY_ASK_SOCKET);
  conn.on('error', () => {});
  conn.write(line({ token: first.env.KSPROXY_ASK_TOKEN, pid: 10, prompt: Q_HOST_KEY }));
  await until(() => stops.length === 1, 'the first question');
  conn.destroy();
  await until(() => stops[0].aborted, 'the stop at the close');
  await until(() => first.result().error !== null, 'the end of the login');
  assert.deepEqual(first.result(), { asked: false, given: false, error: NOT_ANSWERED });

  const second = w.server.login({ target: 'web1', password: PASSWORD, other });
  second.started(10);
  const got = raw(second.env.KSPROXY_ASK_SOCKET, line({ token: second.env.KSPROXY_ASK_TOKEN, pid: 10, prompt: Q_HOST_KEY }));
  await until(() => stops.length === 2, 'the second question');
  second.end();
  assert.equal(stops[1].aborted, true);
  assert.equal(await got, '');
  assert.deepEqual(second.result(), { asked: false, given: false, error: null });
});

test('an answer that cannot be written any more: the ssh helper gave no answer', TIMEOUT, async (t) => {
  const w = await world(t);
  let release;
  const login = w.server.login({
    target: 'web1', password: PASSWORD, other: () => new Promise((resolve) => { release = () => resolve('yes'); }),
  });
  login.started(10);
  const conn = net.connect(login.env.KSPROXY_ASK_SOCKET);
  conn.on('error', () => {});
  conn.write(line({ token: login.env.KSPROXY_ASK_TOKEN, pid: 10, prompt: Q_HOST_KEY }));
  await until(() => release !== undefined, 'the question');
  conn.destroy();
  await tick(50);
  release();
  await until(() => login.result().error !== null, 'the end of the login');
  assert.deepEqual(login.result(), { asked: false, given: false, error: HELPER_NO_ANSWER });
});

test('a wrong token, a token after end, and two logins at once with each its own token', TIMEOUT, async (t) => {
  const w = await world(t);
  const one = w.server.login({ target: 'web1', password: PASSWORD, other: null });
  const two = w.server.login({ target: 'web2', password: { name: 'WEB2_PASSWORD', value: 'other value' }, other: null });
  one.started(10);
  two.started(20);
  const socket = one.env.KSPROXY_ASK_SOCKET;
  assert.equal(await raw(socket, line({ token: 'f'.repeat(64), pid: 10, prompt: Q_PASSWORD })), '');
  assert.equal(await raw(socket, line({ token: 42, pid: 10, prompt: Q_PASSWORD })), '');
  const [a, b] = await Promise.all([
    raw(socket, line({ token: one.env.KSPROXY_ASK_TOKEN, pid: 10, prompt: Q_PASSWORD })),
    raw(socket, line({ token: two.env.KSPROXY_ASK_TOKEN, pid: 20, prompt: Q_PASSWORD })),
  ]);
  assert.equal(a, answerLine(VALUE));
  assert.equal(b, answerLine('other value'));
  // The token of one login is no proof for the pid of another.
  const three = w.server.login({ target: 'web3', password: PASSWORD, other: null });
  three.started(30);
  assert.equal(await raw(socket, line({ token: three.env.KSPROXY_ASK_TOKEN, pid: 10, prompt: Q_PASSWORD })), '');
  assert.equal(three.result().error, RECONNECT_CANNOT);
  one.end();
  one.end();
  assert.equal(await raw(socket, line({ token: one.env.KSPROXY_ASK_TOKEN, pid: 10, prompt: Q_PASSWORD })), '');
  assert.deepEqual(one.result(), { asked: true, given: true, error: null });
  assert.deepEqual(two.result(), { asked: true, given: true, error: null });
});

test('a line over 4 KiB, no line, and a broken line close the connection and touch no login', TIMEOUT, async (t) => {
  const w = await world(t, { server: { requestTimeoutMs: 200 } });
  const login = w.server.login({ target: 'web1', password: PASSWORD, other: null });
  login.started(10);
  const socket = login.env.KSPROXY_ASK_SOCKET;
  const token = login.env.KSPROXY_ASK_TOKEN;
  assert.equal(await raw(socket, 'x'.repeat(MAX_ASK_LINE_BYTES + 1)), '');
  assert.equal(await raw(socket, `${JSON.stringify({ token, pid: 10, prompt: 'y'.repeat(MAX_ASK_LINE_BYTES) })}\n`), '');
  assert.equal(await raw(socket, line({ token, pid: 10, prompt: Q_PASSWORD }).slice(0, -1)), '');
  assert.equal(await raw(socket, null, { keepOpen: true }), '');
  for (const broken of ['not json\n', 'null\n', '[1]\n', '"text"\n']) assert.equal(await raw(socket, broken), '');
  assert.deepEqual(login.result(), { asked: false, given: false, error: null });
  assert.equal(await raw(socket, line({ token, pid: 10, prompt: Q_PASSWORD })), answerLine(VALUE));
});

test('a client that keeps its side open after the answer is dropped after the time limit', TIMEOUT, async (t) => {
  const w = await world(t, { server: { requestTimeoutMs: 300 } });
  const login = w.server.login({ target: 'web1', password: PASSWORD, other: null });
  login.started(10);
  const conn = net.connect({ path: login.env.KSPROXY_ASK_SOCKET, allowHalfOpen: true });
  t.after(() => conn.destroy());
  let text = '';
  const errors = [];
  conn.setEncoding('utf8');
  conn.on('data', (chunk) => { text += chunk; });
  conn.on('error', (err) => errors.push(err.code));
  conn.write(line({ token: login.env.KSPROXY_ASK_TOKEN, pid: 10, prompt: Q_PASSWORD }));
  await until(() => text !== '', 'the answer');
  assert.equal(text, answerLine(VALUE));
  // Still open on the side of the server: a write goes through.
  conn.write('x');
  await tick(50);
  assert.deepEqual(errors, []);
  // Dropped once the time limit passed: a write finds no reader.
  await tick(400);
  conn.write('x');
  await until(() => errors.length > 0, 'the error of a write to a dropped connection');
  assert.deepEqual(errors, ['EPIPE']);
});

test('a question that is too long or cannot be read ends its login: ssh asked a question that ksproxy cannot show', TIMEOUT, async (t) => {
  const w = await world(t);
  const shapes = [
    (token) => ({ token, pid: 10, long: true }),
    (token) => ({ token, pid: 10 }),
    (token) => ({ token, pid: 10, prompt: 42 }),
    (token) => ({ token, pid: '10', prompt: Q_PASSWORD }),
    (token) => ({ token, pid: 0, prompt: Q_PASSWORD }),
    (token) => ({ token, pid: 10, prompt: Q_PASSWORD, more: 1 }),
    (token) => ({ token, pid: 10, long: 'yes' }),
  ];
  for (const shape of shapes) {
    const login = w.server.login({ target: 'web1', password: PASSWORD, other: async () => 'yes' });
    login.started(10);
    assert.equal(await raw(login.env.KSPROXY_ASK_SOCKET, line(shape(login.env.KSPROXY_ASK_TOKEN))), '');
    assert.deepEqual(login.result(), { asked: false, given: false, error: CANNOT_SHOW }, shape.toString());
    assert.equal(login.signal.aborted, true);
  }
});

test('the real helper sends a question over 4 KiB as long: the login says it cannot show it', TIMEOUT, async (t) => {
  const w = await world(t);
  const stand = standIns();
  const login = w.server.login({ target: 'web1', password: PASSWORD, other: async () => 'yes' });
  const env = {
    ...login.env, PROG: login.env.SSH_ASKPASS, Q: 'z'.repeat(5000), OUT: w.out,
  };
  const r = await runStandIn(stand.ssh, ASKS, env, (pid) => login.started(pid));
  assert.equal(r.signal, 'SIGKILL');
  assert.equal(fs.readFileSync(w.out, 'utf8'), '');
  assert.deepEqual(login.result(), { asked: false, given: false, error: CANNOT_SHOW });
});

test('at most MAX_ASK_CONNECTIONS connections are open at once', TIMEOUT, async (t) => {
  const w = await world(t, { server: { requestTimeoutMs: 60000 } });
  const login = w.server.login({ target: 'web1', password: PASSWORD, other: null });
  login.started(10);
  const socket = login.env.KSPROXY_ASK_SOCKET;
  const idle = [];
  for (let i = 0; i < MAX_ASK_CONNECTIONS; i += 1) {
    await new Promise((resolve) => {
      const conn = net.connect(socket, resolve);
      conn.on('error', () => {});
      idle.push(conn);
    });
  }
  t.after(() => idle.forEach((conn) => conn.destroy()));
  const request = line({ token: login.env.KSPROXY_ASK_TOKEN, pid: 10, prompt: Q_PASSWORD });
  assert.equal(await raw(socket, request), '');
  assert.deepEqual(login.result(), { asked: false, given: false, error: null });
  idle.pop().destroy();
  await tick(100);
  assert.equal(await raw(socket, request), answerLine(VALUE));
});

test('close ends every login that runs, its questions and its connections', TIMEOUT, async (t) => {
  const w = await world(t);
  let stop;
  const login = w.server.login({
    target: 'web1', password: PASSWORD, other: (text, options) => new Promise((resolve) => { stop = options.stop; stop.addEventListener('abort', () => resolve('late')); }),
  });
  login.started(10);
  const got = raw(login.env.KSPROXY_ASK_SOCKET, line({ token: login.env.KSPROXY_ASK_TOKEN, pid: 10, prompt: Q_HOST_KEY }));
  await until(() => stop !== undefined, 'the question');
  await w.server.close();
  assert.equal(stop.aborted, true);
  assert.equal(login.signal.aborted, true);
  assert.equal(await got, '');
  assert.deepEqual(login.result(), { asked: false, given: false, error: null });
});

test('when the helper gets no answer the asking ssh is ended: no socket, a closed one, no answer', TIMEOUT, async (t) => {
  const w = await world(t);
  const stand = standIns();
  const login = w.server.login({ target: 'web1', password: PASSWORD, other: null });
  const base = {
    ...login.env, PROG: login.env.SSH_ASKPASS, Q: Q_PASSWORD, OUT: w.out,
  };
  // A socket that closes every connection at once, without an answer.
  const closedSocket = path.join(w.root, 'closed-sock');
  const closer = net.createServer((conn) => conn.destroy());
  await new Promise((resolve) => { closer.listen(closedSocket, resolve); });
  t.after(() => new Promise((resolve) => { closer.close(resolve); }));
  const cases = [
    { ...base, KSPROXY_ASK_SOCKET: path.join(w.root, 'none') },
    { ...base, KSPROXY_ASK_SOCKET: closedSocket },
    { ...base, KSPROXY_ASK_TOKEN: 'f'.repeat(64) },
  ];
  for (const env of cases) {
    const r = await runStandIn(stand.ssh, ASKS, env);
    assert.equal(r.signal, 'SIGKILL', env.KSPROXY_ASK_SOCKET);
    assert.equal(r.out, '');
    assert.equal(fs.readFileSync(w.out, 'utf8'), '');
    // The same as the child of another process, as the ssh of a jump: only the asking one is ended.
    const outer = await runStandIn(stand.asker, `"$INNER" -c '${ASKS}'; echo "outer $?"`, { ...env, INNER: stand.ssh });
    assert.deepEqual(outer, { code: 0, signal: null, out: 'outer 137\n' });
    // A process of another name is left alone: the helper only fails.
    const other = await runStandIn(stand.asker, ASKS, env);
    assert.deepEqual(other, { code: 0, signal: null, out: 'after 1\n' });
  }
  assert.deepEqual(login.result(), { asked: false, given: false, error: null });
});

test('the trial with Node gone fails and leaves its caller alive, also one named ssh', TIMEOUT, async (t) => {
  const w = await world(t, { server: { node: path.join(tempDir('ksp-askn-'), 'gone', 'node') } });
  const stand = standIns();
  const login = w.server.login({ target: 'web1', password: PASSWORD, other: null });
  const program = login.env.SSH_ASKPASS;
  // The exec of a missing file fails: 127 in dash and newer bash, 126 in the bash 3.2 that is /bin/sh on macOS. ksproxy
  // only needs a code other than 0.
  const trial = spawnSync(program, [], { env: login.env });
  assert.ok([126, 127].includes(trial.status), String(trial.status));
  assert.equal(trial.stdout.toString(), '');
  const r = await runStandIn(stand.ssh, '"$PROG"; echo "alive $?"', { ...login.env, PROG: program });
  assert.deepEqual(r, { code: 0, signal: null, out: `alive ${trial.status}\n` });
  // With a question and Node gone, the asking ssh is ended all the same, after its redirect made the answer file.
  const asked = await runStandIn(stand.ssh, ASKS, {
    ...login.env, PROG: program, Q: Q_PASSWORD, OUT: w.out,
  });
  assert.equal(asked.signal, 'SIGKILL');
  assert.equal(fs.readFileSync(w.out, 'utf8'), '');
});

test('the trial with Node there ends with 0 and writes nothing', TIMEOUT, async (t) => {
  const w = await world(t);
  const login = w.server.login({ target: 'web1', password: PASSWORD, other: null });
  const trial = spawnSync(login.env.SSH_ASKPASS, [], { env: login.env });
  assert.equal(trial.status, 0);
  assert.equal(trial.stdout.toString(), '');
  assert.deepEqual(login.result(), { asked: false, given: false, error: null });
});

test('SSH_ASKPASS_PROMPT=none, a notice of ssh, ends quietly and asks nothing', TIMEOUT, async (t) => {
  const w = await world(t, { server: { node: '/nonexistent/node' } });
  const stand = standIns();
  const login = w.server.login({ target: 'web1', password: PASSWORD, other: null });
  login.started(1);
  const r = await runStandIn(stand.ssh, ASKS, {
    ...login.env, SSH_ASKPASS_PROMPT: 'none', PROG: login.env.SSH_ASKPASS, Q: 'Confirm user presence for key ED25519-SK', OUT: w.out,
  });
  assert.deepEqual(r, { code: 0, signal: null, out: 'after 0\n' });
  assert.equal(fs.readFileSync(w.out, 'utf8'), '');
});

test('a program file whose paths have a space and a quote works', TIMEOUT, async (t) => {
  const odd = path.join(tempDir('ksp-askq-'), "it's a dir");
  fs.mkdirSync(odd);
  fs.copyFileSync(HELPER, path.join(odd, 'ssh-askpass.js'));
  fs.symlinkSync(process.execPath, path.join(odd, 'my node'));
  const w = await world(t, { server: { node: path.join(odd, 'my node'), helper: path.join(odd, 'ssh-askpass.js') } });
  const stand = standIns();
  const login = w.server.login({ target: 'web1', password: PASSWORD, other: null });
  assert.equal(spawnSync(login.env.SSH_ASKPASS, [], { env: login.env }).status, 0);
  const r = await runStandIn(stand.ssh, ASKS, {
    ...login.env, PROG: login.env.SSH_ASKPASS, Q: Q_PASSWORD, OUT: w.out,
  }, (pid) => login.started(pid));
  assert.deepEqual(r, { code: 0, signal: null, out: 'after 0\n' });
  assert.equal(fs.readFileSync(w.out, 'utf8'), `${VALUE}\n`);
});

test('terminalQuestion asks in the terminal, hidden, and gives what was typed', TIMEOUT, async () => {
  const f = fakeTerminal();
  const other = terminalQuestion(f.terminal);
  const got = other(Q_HOST_KEY, { stop: new AbortController().signal, target: 'web1' });
  await tick();
  f.input.emit('data', 'yes\r');
  assert.equal(await got, 'yes');
  assert.equal(f.output.text, `${questionText('web1', Q_HOST_KEY)}\n`);
  const empty = other('Verification code: ', { stop: new AbortController().signal, target: 'web1' });
  await tick();
  f.input.emit('data', '\r');
  assert.equal(await empty, '');
  // A question of a jump says so, so that it is not taken for one of the target.
  const jump = other(Q_JUMP, { stop: new AbortController().signal, target: 'web1', jump: true });
  await tick();
  f.input.emit('data', 'jump-secret\r');
  assert.equal(await jump, 'jump-secret');
  assert.ok(f.output.text.endsWith(`${questionText('web1', Q_JUMP, { jump: true })}\n`), f.output.text);
});

test('the question of the started ssh is not a jump; one of another pid is, and so is one before started', TIMEOUT, async (t) => {
  const w = await world(t);
  const seen = [];
  const login = w.server.login({
    target: 'web1', password: PASSWORD, other: async (text, { jump }) => { seen.push(jump); return 'yes'; },
  });
  const socket = login.env.KSPROXY_ASK_SOCKET;
  const token = login.env.KSPROXY_ASK_TOKEN;
  assert.equal(await raw(socket, line({ token, pid: 10, prompt: Q_HOST_KEY })), answerLine('yes'));
  login.started(10);
  assert.equal(await raw(socket, line({ token, pid: 10, prompt: Q_HOST_KEY })), answerLine('yes'));
  assert.equal(await raw(socket, line({ token, pid: 11, prompt: Q_HOST_KEY })), answerLine('yes'));
  assert.deepEqual(seen, [true, false, true]);
});

test('terminalQuestion: cancelled, stopped or too long is no answer; no terminal says so', TIMEOUT, async () => {
  const f = fakeTerminal();
  const other = terminalQuestion(f.terminal);
  const cancelled = other(Q_JUMP, { stop: new AbortController().signal, target: 'web1' });
  await tick();
  f.input.emit('end');
  assert.equal(await cancelled, null);
  const stopper = new AbortController();
  const stopped = other(Q_JUMP, { stop: stopper.signal, target: 'web1' });
  await tick();
  stopper.abort();
  assert.equal(await stopped, null);
  const tooLong = other(Q_HOST_KEY, { stop: new AbortController().signal, target: 'web1' });
  await tick();
  f.input.emit('data', `${'y'.repeat(70000)}\r`);
  assert.equal(await tooLong, null);
  assert.deepEqual(await terminalQuestion(fakeTerminal({ tty: false }).terminal)(Q_HOST_KEY, { stop: new AbortController().signal, target: 'web1' }), { error: NO_TERMINAL });
  assert.deepEqual(await terminalQuestion(null)(Q_HOST_KEY, { stop: new AbortController().signal, target: 'web1' }), { error: NO_TERMINAL });
});

test('a login with the terminal: the host key answered, the password from the store, no terminal ends it', TIMEOUT, async (t) => {
  const w = await world(t);
  const f = fakeTerminal();
  const login = w.server.login({ target: 'web1', password: PASSWORD, other: terminalQuestion(f.terminal) });
  login.started(10);
  const socket = login.env.KSPROXY_ASK_SOCKET;
  const token = login.env.KSPROXY_ASK_TOKEN;
  const hostKey = raw(socket, line({ token, pid: 10, prompt: Q_HOST_KEY }));
  await until(() => f.output.text.includes('(hidden)'), 'the question');
  f.input.emit('data', 'yes\r');
  assert.equal(await hostKey, answerLine('yes'));
  assert.equal(await raw(socket, line({ token, pid: 10, prompt: Q_PASSWORD })), answerLine(VALUE));
  assert.ok(!f.output.text.includes(VALUE));
  // Enter alone at the password question of a jump ends the login, and no empty password is sent.
  const jump = raw(socket, line({ token, pid: 11, prompt: Q_JUMP }));
  await until(() => f.output.text.includes('jump1'), 'the jump question');
  f.input.emit('data', '\r');
  assert.equal(await jump, '');
  assert.deepEqual(login.result(), { asked: true, given: true, error: NOT_ANSWERED });

  const none = w.server.login({ target: 'web1', password: PASSWORD, other: terminalQuestion(fakeTerminal({ tty: false }).terminal) });
  none.started(10);
  assert.equal(await raw(socket, line({ token: none.env.KSPROXY_ASK_TOKEN, pid: 10, prompt: Q_HOST_KEY })), '');
  assert.deepEqual(none.result(), { asked: false, given: false, error: NO_TERMINAL });
  assert.equal(none.signal.aborted, true);
});

test('questionOpen: true while a question waits for its answer, false before and after', TIMEOUT, async (t) => {
  const w = await world(t);
  let release;
  const login = w.server.login({
    target: 'web1', password: PASSWORD, other: () => new Promise((resolve) => { release = () => resolve('yes'); }),
  });
  login.started(10);
  assert.equal(login.questionOpen(), false);
  const got = raw(login.env.KSPROXY_ASK_SOCKET, line({ token: login.env.KSPROXY_ASK_TOKEN, pid: 10, prompt: Q_HOST_KEY }));
  await until(() => release !== undefined, 'the question');
  assert.equal(login.questionOpen(), true);
  release();
  assert.equal(await got, answerLine('yes'));
  assert.equal(login.questionOpen(), false);
  // A question that ends the login is no longer open either.
  assert.equal(await raw(login.env.KSPROXY_ASK_SOCKET, line({ token: login.env.KSPROXY_ASK_TOKEN, pid: 10, prompt: 'x', more: 1 })), '');
  assert.equal(login.questionOpen(), false);
});

test('programText inside a program file: the program itself runs as the helper, told by KSPROXY_PART', () => {
  const text = programText('/a b/ksproxy', null);
  assert.equal(text, [
    '#!/bin/sh',
    '# Without an argument: the trial of ksproxy. ssh always gives one.',
    "[ \"$#\" -eq 0 ] && { KSPROXY_PART=askpass '/a b/ksproxy'; exit; }",
    '[ "$SSH_ASKPASS_PROMPT" = none ] && exit 0',
    "KSPROXY_PART=askpass '/a b/ksproxy' \"$PPID\" \"$1\" && exit 0",
    '# No answer: the asking ssh is ended, as it would send an empty password.',
    'case "$(ps -ww -o args= -p "$PPID" 2>/dev/null)" in',
    "  ''|*ssh*) [ \"$PPID\" -gt 1 ] && kill -KILL \"$PPID\" ;;",
    'esac',
    'exit 1',
    '',
  ].join('\n'));
});

test('the program text of a program file, run by /bin/sh: the part, the words and the exit code of the program', () => {
  const dir = tempDir('ksp-prog-');
  const program = path.join(dir, "it's ksproxy");
  fs.writeFileSync(program, '#!/bin/sh\nprintf "%s|" "$KSPROXY_PART" "$#" "$@"\nexit ${STUB_CODE:-0}\n', { mode: 0o755 });
  const file = path.join(dir, 'ssh-askpass');
  fs.writeFileSync(file, programText(program, null), { mode: 0o700 });
  const run = (args, env = {}) => spawnSync(file, args, { encoding: 'utf8', env: { PATH: process.env.PATH, ...env } });
  const trial = run([]);
  assert.deepEqual([trial.status, trial.stdout], [0, 'askpass|0|']);
  assert.equal(run([], { STUB_CODE: '3' }).status, 3);
  const asked = run(['root@web1\'s password: ']);
  assert.deepEqual([asked.status, asked.stdout], [0, `askpass|2|${process.pid}|root@web1's password: |`]);
});
