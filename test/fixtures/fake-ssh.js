#!/usr/bin/env node
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';

const argv = process.argv.slice(2);
const last = argv[argv.length - 1];

if (process.env.KSPROXY_FAKE_SSH_LOG) {
  fs.appendFileSync(process.env.KSPROXY_FAKE_SSH_LOG, `${JSON.stringify(argv)}\n`);
}
if (process.env.KSPROXY_FAKE_SSH_ENV_LOG) {
  fs.appendFileSync(process.env.KSPROXY_FAKE_SSH_ENV_LOG, `${JSON.stringify({ argv, env: process.env })}\n`);
}

// With KSPROXY_FAKE_SSH_KEY_LOG, each ssh with -i adds a line with the path of that key file, its mode and content.
if (process.env.KSPROXY_FAKE_SSH_KEY_LOG && argv.includes('-i')) {
  const file = argv[argv.indexOf('-i') + 1];
  fs.appendFileSync(process.env.KSPROXY_FAKE_SSH_KEY_LOG, `${JSON.stringify({ file, mode: fs.statSync(file).mode & 0o777, content: fs.readFileSync(file, 'utf8') })}\n`);
}

// ssh -V: KSPROXY_FAKE_SSH_VERSION is the text on stderr, as OpenSSH writes its version there; without it the ssh gives
// no text and ends with 0, as one whose version cannot be read.
if (argv.length === 1 && argv[0] === '-V') {
  process.stderr.write(process.env.KSPROXY_FAKE_SSH_VERSION ?? '', () => process.exit(0));
  await new Promise(() => {});
}

function valueAfter(flag) {
  const i = argv.indexOf(flag);
  return i === -1 ? undefined : argv[i + 1];
}

// The stream mode of the service tunnels: the arguments must be exactly the isolation options of the design, then
// either -W ADDRESS -- ksproxy-tunnel, or -T -e none -- ksproxy-tunnel and one nested command whose every hop has the
// fixed words of a jump and whose last hop alone has -W just before its server. Anything else exits with 64, but for
// the header of a remote command without -W in a nested command, which is the run mode below.
// Without the socket of the shared connection it fails as ssh does. Else stdin and stdout are joined to the loopback
// port KSPROXY_FAKE_SSH_STREAM_PORT, each end passed on. KSPROXY_FAKE_SSH_STREAM_FAIL: "quiet" exits with 255 and
// prints nothing, a number N prints a line and N more bytes to stderr first. KSPROXY_FAKE_SSH_STREAM_LINGER: the
// process stays after its output ended, until it is killed. KSPROXY_FAKE_SSH_STREAM_DONE: prints that text and exits
// with 0 without reading stdin. KSPROXY_FAKE_SSH_STREAM_COMMAND: the exact nested command.
const ISOLATION = (socket) => [
  '-F', '/dev/null', '-o', `ControlPath=${socket}`, '-o', 'ControlMaster=no', '-o', 'HostName=ksproxy.invalid',
  '-o', 'ProxyCommand=/usr/bin/false', '-o', 'BatchMode=yes', '-o', 'UserKnownHostsFile=/dev/null',
  '-o', 'IdentityAgent=none', '-o', 'IdentitiesOnly=yes', '-o', 'IdentityFile=/dev/null', '-o', 'PubkeyAuthentication=no', '-o', 'PasswordAuthentication=no',
  '-o', 'KbdInteractiveAuthentication=no',
];
const PLAIN = /^[A-Za-z0-9_@%+=:,./-]+$/;
const ADDRESS = /^(\[[0-9A-Fa-f:.]+\]|[A-Za-z0-9._-]+):[0-9]+$/;
const JUMP_FLAGS = ['-i', '-p', '-l', '-o', '-J'];

function refuse(why) {
  process.stderr.write(`fake-ssh: ${why}\n`);
  process.exit(64);
}

// The -W address of a nested command, after its strict check.
function nestedAddress(command) {
  const words = command.split(' ');
  if (!words.every((w) => PLAIN.test(w))) refuse('a word of the nested command is not plain');
  const hops = [[]];
  for (const w of words) {
    if (w === '--') hops.push([]);
    else hops.at(-1).push(w);
  }
  if (hops.length > 5) refuse('more than five jumps');
  let address;
  hops.forEach((hop, i) => {
    const lastHop = i === hops.length - 1;
    const tail = lastHop ? hop.slice(-5) : hop.slice(-3);
    if (hop.slice(0, 6).join(' ') !== 'ssh -T -e none -o BatchMode=yes') refuse(`hop ${i}: not the fixed words`);
    if (tail[0] !== '-o' || tail[1] !== 'ConnectTimeout=10') refuse(`hop ${i}: no connect timeout before the server`);
    if (lastHop && tail[2] !== '-W') refuse('-W is not just before the last server');
    const middle = hop.slice(6, hop.length - tail.length);
    for (let j = 0; j < middle.length; j += 2) {
      if (!JUMP_FLAGS.includes(middle[j]) || middle[j + 1] === undefined || middle[j + 1].startsWith('-')) {
        refuse(`hop ${i}: an option that a jump cannot have`);
      }
    }
    if (lastHop) address = tail[3];
  });
  return address;
}

// Without the socket of the shared connection, an ssh that may not connect by itself fails: true once that is said.
function socketGone(socket) {
  if (fs.existsSync(socket)) return false;
  process.stderr.write(`Control socket connect(${socket}): No such file or directory\n`);
  process.stderr.write('kex_exchange_identification: Connection closed by remote host\n', () => process.exit(255));
  return true;
}

// The run mode of a client on a server: the isolation options with -o LogLevel=ERROR right after BatchMode=yes, then
// -T -e none -- ksproxy-tunnel and the command on the server. Without jumps that is its words, one argument each. With
// jumps it is one nested command: each hop has the fixed words of a jump, its server and --, and the words of the
// command come after the last one. A hop whose first LogLevel is not ERROR, FATAL or QUIET prints a note that names
// its server, at INFO level, as ssh does when it adds a host key to a known hosts file; the exit code stays the
// program's. Every word must be plain, none may be one that zsh rewrites, and there must be at least one;
// KSPROXY_FAKE_SSH_RUN_WORDS: the exact words, as JSON. Anything else exits with 64. Without the socket of the shared
// connection it fails as ssh does. KSPROXY_FAKE_SSH_RUN_STALL: that text is printed to stderr, then the process waits
// until it is ended, and ends with 255 at SIGTERM, as ssh does. KSPROXY_FAKE_SSH_RUN_FAIL: that text is printed to
// stderr and the exit code is 255, as when a jump fails. Else KSPROXY_FAKE_SSH_RUN_PROGRAM runs in place of the first
// word, with the other words as its arguments, on the same standard input, output and error, and the exit code is its
// own, 255 after a signal. Without it the server has no such program: the text of bash, and 127.
const HOP_HEAD = 'ssh -T -e none -o BatchMode=yes';
const QUIET_LEVELS = ['ERROR', 'FATAL', 'QUIET'];
const zshWord = (w) => w.startsWith('=') || w.includes('==') || w.includes(':=');

// The words of the command, and the notes that the hops print.
function runWords(remote) {
  if (remote.length !== 1 || !remote[0].includes(' ')) return { words: remote, notes: [] };
  const words = remote[0].split(' ');
  const notes = [];
  let at = 0;
  let hops = 0;
  while (words.slice(at, at + 6).join(' ') === HOP_HEAD) {
    const end = words.indexOf('--', at);
    if (end === -1) refuse(`hop ${hops}: no -- after its server`);
    const hop = words.slice(at, end);
    const tail = hop.slice(-3);
    if (tail[0] !== '-o' || tail[1] !== 'ConnectTimeout=10') refuse(`hop ${hops}: no connect timeout before the server`);
    const middle = hop.slice(6, hop.length - 3);
    let level = null;
    for (let j = 0; j < middle.length; j += 2) {
      if (!JUMP_FLAGS.includes(middle[j]) || middle[j + 1] === undefined || middle[j + 1].startsWith('-')) {
        refuse(`hop ${hops}: an option that a jump cannot have`);
      }
      // ssh keeps the first value given for an option.
      if (middle[j] === '-o' && level === null && /^loglevel=/i.test(middle[j + 1])) level = middle[j + 1].slice(9).toUpperCase();
    }
    if (!QUIET_LEVELS.includes(level)) {
      notes.push(`Warning: Permanently added '${tail[2].split('@').pop()}' (ED25519) to the list of known hosts.`);
    }
    hops += 1;
    at = end + 1;
  }
  if (hops === 0) refuse('one argument with spaces, but no jump in it');
  if (hops > 5) refuse('more than five jumps');
  return { words: words.slice(at), notes };
}

function runMode(socket, remote) {
  const { words, notes } = runWords(remote);
  if (words.length === 0) refuse('no command for the server');
  if (!words.every((w) => PLAIN.test(w) && !zshWord(w))) refuse('a word of the command is not plain');
  const want = process.env.KSPROXY_FAKE_SSH_RUN_WORDS;
  if (want !== undefined && JSON.stringify(words) !== want) refuse('not the expected words');
  if (socketGone(socket)) return;
  for (const note of notes) fs.writeSync(2, `${note}\n`);
  const stall = process.env.KSPROXY_FAKE_SSH_RUN_STALL;
  if (stall !== undefined) {
    process.on('SIGTERM', () => process.exit(255));
    fs.writeSync(2, `${stall}\n`);
  }
  // The pid is written once the process is ready to be ended.
  if (process.env.KSPROXY_FAKE_SSH_PID_LOG) fs.appendFileSync(process.env.KSPROXY_FAKE_SSH_PID_LOG, `${process.pid}\n`);
  if (stall !== undefined) {
    setInterval(() => {}, 60000);
    return;
  }
  const fail = process.env.KSPROXY_FAKE_SSH_RUN_FAIL;
  if (fail !== undefined) {
    process.stderr.write(`${fail}\n`, () => process.exit(255));
    return;
  }
  const program = process.env.KSPROXY_FAKE_SSH_RUN_PROGRAM;
  if (program === undefined) {
    process.stderr.write(`bash: line 1: ${words[0]}: command not found\n`, () => process.exit(127));
    return;
  }
  const child = spawn(program, words.slice(1), { stdio: 'inherit' });
  child.on('exit', (code) => process.exit(code ?? 255));
}

// A run, not a stream: the header of a remote command, and no -W in a nested command.
function isRun(rest) {
  if (rest.slice(0, 5).join(' ') !== '-T -e none -- ksproxy-tunnel') return false;
  return !(rest.length === 6 && rest[5].split(' ').includes('-W'));
}

// The isolation options of a run: those of a stream, with -o LogLevel=ERROR right after BatchMode=yes.
function runIsolation(socket) {
  const own = ISOLATION(socket);
  const at = own.indexOf('BatchMode=yes') + 1;
  return [...own.slice(0, at), '-o', 'LogLevel=ERROR', ...own.slice(at)];
}

function isolatedMode() {
  const control = argv[3] ?? '';
  const socket = control.slice('ControlPath='.length);
  const begins = (list) => control.startsWith('ControlPath=') && JSON.stringify(argv.slice(0, list.length)) === JSON.stringify(list);
  const quiet = runIsolation(socket);
  if (begins(quiet)) {
    const rest = argv.slice(quiet.length);
    if (!isRun(rest)) refuse('LogLevel=ERROR on a stream');
    runMode(socket, rest.slice(5));
    return;
  }
  const own = ISOLATION(socket);
  if (!begins(own)) refuse('not the isolation options');
  const rest = argv.slice(own.length);
  if (rest[0] === '-T' && rest[1] === '--') {
    initMode(socket, rest.slice(2));
    return;
  }
  if (isRun(rest)) refuse('a run without LogLevel=ERROR right after BatchMode=yes');
  streamMode(socket, rest);
}

// The whole standard input as text.
async function readInput() {
  const chunks = [];
  for await (const chunk of process.stdin) chunks.push(chunk);
  return Buffer.concat(chunks).toString('utf8');
}

// KSPROXY_FAKE_SSH_INPUT_LOG names a file: the check of init and a call (the -F mode) read their standard input whole
// and add one line { argv, stdin } to it, as JSON.
function logInput(stdin) {
  const file = process.env.KSPROXY_FAKE_SSH_INPUT_LOG;
  if (file !== undefined) fs.appendFileSync(file, `${JSON.stringify({ argv, stdin })}\n`);
}

// The check of an ssh target with init: the isolation options, then -T -- HOST and one argument, the first entry of
// init, after the jump prefix when the target has jumps. The host must be plain and every word of the argument plain
// and not one that zsh rewrites; anything else exits with 64. Without the socket of the shared connection it fails as
// ssh does. KSPROXY_FAKE_SSH_INIT_FAIL_FILE names a file: while it holds the host, the check writes
// "sudo: a password is required" to stderr and ends with 1, as a sudo that asks for a password.
// KSPROXY_FAKE_SSH_INIT_REPLY, as JSON { host, stdout, stderr, code, signal, stall }: the check of that host, or of
// every host without host, writes stdout and stderr, then waits until it is ended with stall, else ends by the signal,
// else with the code. Else it is a shell that the first
// entry opened: of the line on its standard input, split at " && ", each part "echo WORDS" prints WORDS, and it ends
// with 0.
async function initMode(socket, rest) {
  if (rest.length !== 2 || !PLAIN.test(rest[0])) refuse('not -T -- HOST and one argument');
  if (!rest[1].split(' ').every((w) => PLAIN.test(w) && !zshWord(w))) refuse('a word of the first entry is not plain');
  const stdin = await readInput();
  logInput(stdin);
  if (socketGone(socket)) return;
  const failFile = process.env.KSPROXY_FAKE_SSH_INIT_FAIL_FILE;
  if (failFile !== undefined && fs.existsSync(failFile) && fs.readFileSync(failFile, 'utf8') === rest[0]) {
    process.stderr.write('sudo: a password is required\n', () => process.exit(1));
    return;
  }
  const reply = process.env.KSPROXY_FAKE_SSH_INIT_REPLY === undefined ? undefined : JSON.parse(process.env.KSPROXY_FAKE_SSH_INIT_REPLY);
  if (reply !== undefined && (reply.host === undefined || reply.host === rest[0])) {
    const {
      stdout = '', stderr = '', code = 0, signal, stall,
    } = reply;
    fs.writeSync(1, stdout);
    fs.writeSync(2, stderr);
    if (stall) setInterval(() => {}, 60000);
    else if (signal !== undefined) process.kill(process.pid, signal);
    else process.exit(code);
    return;
  }
  const said = stdin.replace(/\n$/, '').split(' && ').filter((part) => part.startsWith('echo '));
  for (const part of said) fs.writeSync(1, `${part.slice(5)}\n`);
  process.exit(0);
}

function streamMode(socket, rest) {
  let address;
  if (rest[0] === '-W') {
    if (rest.length !== 4 || rest[2] !== '--' || rest[3] !== 'ksproxy-tunnel') refuse('-W is not in its place');
    address = rest[1];
  } else {
    if (rest.length !== 6 || rest.slice(0, 5).join(' ') !== '-T -e none -- ksproxy-tunnel') refuse('not a nested command');
    const want = process.env.KSPROXY_FAKE_SSH_STREAM_COMMAND;
    if (want !== undefined && rest[5] !== want) refuse('not the expected nested command');
    address = nestedAddress(rest[5]);
  }
  if (!ADDRESS.test(address)) refuse('not a service address');
  if (socketGone(socket)) return;
  if (process.env.KSPROXY_FAKE_SSH_PID_LOG) fs.appendFileSync(process.env.KSPROXY_FAKE_SSH_PID_LOG, `${process.pid}\n`);
  const fail = process.env.KSPROXY_FAKE_SSH_STREAM_FAIL;
  if (fail === 'quiet') process.exit(255);
  if (fail !== undefined) {
    const text = `channel 0: open failed: connect failed: Connection refused\n${'x'.repeat(Number(fail))}`;
    process.stderr.write(text, () => process.exit(255));
    return;
  }
  const done = process.env.KSPROXY_FAKE_SSH_STREAM_DONE;
  if (done !== undefined) {
    process.stdout.write(done, () => process.exit(0));
    return;
  }
  // A socket on fd 1, not a file stream: a file stream fails with "write failed" when the pipe is full.
  const out = new net.Socket({ fd: 1, readable: false, writable: true });
  out.on('error', () => process.exit(255));
  const sock = net.connect({ port: Number(process.env.KSPROXY_FAKE_SSH_STREAM_PORT), host: '127.0.0.1', allowHalfOpen: true });
  let sockClosed = false;
  let outClosed = false;
  const linger = process.env.KSPROXY_FAKE_SSH_STREAM_LINGER !== undefined;
  if (linger) setInterval(() => {}, 60000);
  const maybeExit = () => {
    if (sockClosed && outClosed && !linger) process.exit(0);
  };
  sock.on('error', () => process.exit(255));
  sock.on('close', () => {
    sockClosed = true;
    maybeExit();
  });
  out.on('close', () => {
    outClosed = true;
    maybeExit();
  });
  process.stdin.pipe(sock);
  sock.pipe(out);
}

// The pid that the -M of KSPROXY_FAKE_SSH_MASTER_PROCESS wrote in a socket file, or null: a file without one, a file
// that cannot be read, or no file.
function heldPid(socket) {
  let text = '';
  try {
    text = fs.readFileSync(socket, 'utf8');
  } catch {
    return null;
  }
  return /^[1-9][0-9]*$/.test(text) ? Number(text) : null;
}

// The shared connection as ssh -f leaves it: a process of its own, in its own group, that is not a child of the
// caller, whose command line holds ControlPath=SOCKET, and that stays until it is killed. It ends by itself after
// 10 minutes only so that a test that fails can never leave it behind for good.
const MASTER_SCRIPT = 'setTimeout(() => {}, 600000)';
// The same with a forward: it listens on the local port given after the socket, writes ok on its stdout once it does,
// or fail when it cannot, as ssh with ExitOnForwardFailure=yes fails when the port is taken.
const FORWARD_SCRIPT = [
  "const server = require('node:net').createServer((c) => c.destroy());",
  "server.on('error', () => process.stdout.write('fail\\n', () => process.exit(1)));",
  "server.listen(Number(process.argv[2]), '127.0.0.1', () => process.stdout.write('ok\\n'));",
  'setTimeout(() => process.exit(0), 600000);',
].join(' ');

// KSPROXY_FAKE_SSH_FAIL_HOST_FILE names a file: while it holds the host of a -M, that -M fails with 255, as
// KSPROXY_FAKE_SSH_FAIL_HOST does, so that a test can let the first server in later.
function hostRefused() {
  const file = process.env.KSPROXY_FAKE_SSH_FAIL_HOST_FILE;
  return file !== undefined && fs.existsSync(file) && fs.readFileSync(file, 'utf8') === last;
}

// KSPROXY_FAKE_SSH_MASTER_WAIT names a file: while it is there, a -M waits before it does its work, as an ssh that is
// slow to log in.
const masterWait = process.env.KSPROXY_FAKE_SSH_MASTER_WAIT;
if (argv.includes('-M') && masterWait !== undefined && fs.existsSync(masterWait)) {
  // Its pid is written first, so that a test can see that it was ended.
  if (process.env.KSPROXY_FAKE_SSH_PID_LOG) fs.appendFileSync(process.env.KSPROXY_FAKE_SSH_PID_LOG, `${process.pid}\n`);
  await new Promise((resolve) => {
    const timer = setInterval(() => {
      if (fs.existsSync(masterWait)) return;
      clearInterval(timer);
      resolve();
    }, 10);
  });
}

// The questions of a login through SSH_ASKPASS, as OpenSSH 8.4 and 10.0 ask them (the texts of step 0 of the ssh
// password plan). KSPROXY_FAKE_SSH_ASK is a list of steps, separated by commas, that a -M takes before it does its work:
//   password  "alice@HOST's password: " (the method password)
//   kbdint    "(alice@HOST) Password: " (keyboard-interactive with PAM, OpenSSH 10)
//   kbdint84  "Password: " (the same with OpenSSH 8.4)
//   hostkey   the question on an unknown host key, of several lines; only "yes" goes on, else "Host key verification
//             failed." and 255
//   code      "(alice@HOST) Verification code: " (a one-time code of keyboard-interactive); only
//             KSPROXY_FAKE_SSH_ASK_CODE goes on, else "alice@HOST: Permission denied (keyboard-interactive)." and 255
//   hang      waits until it is killed, and lets SIGTERM pass, as an ssh that is stuck
//   jump      a child process, as the ssh of a ProxyJump, with the words "-l alice -p 2222 -W [HOST]:2222 jump1" and
//             another pid, asks "alice@jump1's password: "; it ends with 0 when it got KSPROXY_FAKE_SSH_ASK_JUMP_PASSWORD,
//             else with 255. When it fails, this ssh says "Connection closed by UNKNOWN port 65535" and ends with 255.
// HOST is the host of the -M. A password step whose answer is KSPROXY_FAKE_SSH_ASK_PASSWORD logs in, and the steps
// after it that ask a password are not taken; an answer that is wrong or empty goes on to the next password step, as a
// server that asks again with another method (PAM asks twice: kbdint,password). When no password step logged in:
// "alice@HOST: Permission denied (publickey,password,keyboard-interactive)." and 255. With -o BatchMode=yes first
// among the -o BatchMode settings no password, code or host key question is asked, as ssh then asks none.
// KSPROXY_FAKE_SSH_ASK_FILE names a file: while it is there, its text (without the line end) takes the place of
// KSPROXY_FAKE_SSH_ASK, so that a test can change the steps of a running start, as before a reconnect.
// As ssh: SSH_ASKPASS runs with one argument, the question, only with SSH_ASKPASS_REQUIRE=force; the answer is its
// first line, cut at CR or LF and at 1023 bytes, and it is empty when the program fails. KSPROXY_FAKE_SSH_ASK_LOG
// names a file: one line { pid, argv, prompt, right } per question, as JSON; the answer itself is never written.
const ASK_HOST_KEY = (host) => [
  `The authenticity of host '[${host}]:2222 ([192.0.2.10]:2222)' can't be established.`,
  'ED25519 key fingerprint is SHA256:Xq0bWm2l1mR6c9tYkq6S2yH9b9nq3n0m0zj8qv7m1aQ.',
  'This key is not known by any other names.',
  'Are you sure you want to continue connecting (yes/no/[fingerprint])? ',
].join('\n');
const ASK_PROMPTS = {
  password: (host) => `alice@${host}'s password: `,
  kbdint: (host) => `(alice@${host}) Password: `,
  kbdint84: () => 'Password: ',
};

// The answer of SSH_ASKPASS to one question, as ssh reads it.
function askpassAnswer(prompt) {
  const program = process.env.SSH_ASKPASS;
  if (program === undefined || process.env.SSH_ASKPASS_REQUIRE !== 'force') return Promise.resolve('');
  return new Promise((resolve) => {
    const child = spawn(program, [prompt], { stdio: ['ignore', 'pipe', 'ignore'] });
    const chunks = [];
    child.stdout.on('data', (chunk) => chunks.push(chunk));
    child.on('error', () => resolve(''));
    child.on('close', (code) => {
      if (code !== 0) {
        resolve('');
        return;
      }
      const first = Buffer.concat(chunks).subarray(0, 1023).toString('utf8');
      resolve(first.split(/[\r\n]/)[0]);
    });
  });
}

function logAsk(prompt, right) {
  const file = process.env.KSPROXY_FAKE_SSH_ASK_LOG;
  if (file !== undefined) {
    fs.appendFileSync(file, `${JSON.stringify({
      pid: process.pid, argv, prompt, right,
    })}\n`);
  }
}

// Ends this ssh with a text on stderr and 255.
function loginFails(text) {
  process.stderr.write(`${text}\n`, () => process.exit(255));
  return new Promise(() => {});
}

// The steps of a -M: the text of the file KSPROXY_FAKE_SSH_ASK_FILE while it is there, else KSPROXY_FAKE_SSH_ASK, or
// undefined without either.
function askStepsText() {
  const file = process.env.KSPROXY_FAKE_SSH_ASK_FILE;
  if (file !== undefined && fs.existsSync(file)) return fs.readFileSync(file, 'utf8').trim();
  return process.env.KSPROXY_FAKE_SSH_ASK;
}

// The steps of askStepsText for the host of this -M; resolves once logged in.
async function askSteps(host) {
  const steps = askStepsText().split(',');
  const setting = argv.find((a, i) => argv[i - 1] === '-o' && /^batchmode=/i.test(a));
  const batch = setting !== undefined && /=yes$/i.test(setting);
  let loggedIn = false;
  for (const step of steps) {
    if (step === 'hostkey') {
      const prompt = ASK_HOST_KEY(host);
      const right = !batch && (await askpassAnswer(prompt)) === 'yes';
      if (!batch) logAsk(prompt, right);
      if (!right) await loginFails('Host key verification failed.');
    } else if (step === 'jump') {
      const child = spawn(process.execPath, [process.argv[1], '-l', 'alice', '-p', '2222', '-W', `[${host}]:2222`, 'jump1'], {
        stdio: ['ignore', 'ignore', 'inherit'],
      });
      const code = await new Promise((resolve) => { child.on('exit', (c) => resolve(c)); });
      if (code !== 0) await loginFails('Connection closed by UNKNOWN port 65535');
    } else if (step === 'code') {
      const prompt = `(alice@${host}) Verification code: `;
      const right = !batch && (await askpassAnswer(prompt)) === process.env.KSPROXY_FAKE_SSH_ASK_CODE;
      if (!batch) logAsk(prompt, right);
      if (!right) await loginFails(`alice@${host}: Permission denied (keyboard-interactive).`);
    } else if (step === 'hang') {
      process.on('SIGTERM', () => {});
      await new Promise(() => { setInterval(() => {}, 60000); });
    } else if (!(step in ASK_PROMPTS)) {
      refuse(`no such step: ${step}`);
    } else if (!loggedIn && !batch) {
      const prompt = ASK_PROMPTS[step](host);
      const right = (await askpassAnswer(prompt)) === process.env.KSPROXY_FAKE_SSH_ASK_PASSWORD;
      logAsk(prompt, right);
      loggedIn = right;
    }
  }
  if (!loggedIn && steps.some((step) => step in ASK_PROMPTS)) {
    await loginFails(`alice@${host}: Permission denied (publickey,password,keyboard-interactive).`);
  }
}

// The ssh of a jump that askSteps starts: it asks its own password, and the program of SSH_ASKPASS ends it when that
// program gets no answer.
async function jumpAsk() {
  const prompt = "alice@jump1's password: ";
  const right = (await askpassAnswer(prompt)) === process.env.KSPROXY_FAKE_SSH_ASK_JUMP_PASSWORD;
  logAsk(prompt, right);
  process.exit(right ? 0 : 255);
}

if (argv[0] === '-F' && argv[1] === '/dev/null') {
  isolatedMode();
} else if (argv.includes('-M')) {
  if (process.env.KSPROXY_FAKE_SSH_FAIL_HOST && process.env.KSPROXY_FAKE_SSH_FAIL_HOST === last) process.exit(255);
  if (hostRefused()) process.exit(255);
  if (askStepsText() !== undefined) await askSteps(last);
  const opt = argv.find((a, i) => argv[i - 1] === '-o' && a.startsWith('ControlPath='));
  if (!opt) process.exit(64);
  const socket = opt.slice('ControlPath='.length);
  // KSPROXY_FAKE_SSH_FORWARD=1 with KSPROXY_FAKE_SSH_MASTER_PROCESS=1 and a -L 127.0.0.1:PORT:...: the process listens
  // on PORT, and the -M fails with 255 when that port is taken.
  const forward = process.env.KSPROXY_FAKE_SSH_FORWARD === '1' ? valueAfter('-L') : undefined;
  // KSPROXY_FAKE_SSH_MASTER_PROCESS=1: the socket file holds the pid of that process. Without it the file is empty.
  if (process.env.KSPROXY_FAKE_SSH_MASTER_PROCESS === '1' && forward !== undefined) {
    const master = spawn(process.execPath, ['-e', FORWARD_SCRIPT, opt, forward.split(':')[1]], { detached: true, stdio: ['ignore', 'pipe', 'ignore'] });
    master.stdout.once('data', (chunk) => {
      if (!String(chunk).startsWith('ok')) process.exit(255);
      fs.writeFileSync(socket, String(master.pid));
      master.stdout.destroy();
      master.unref();
      process.exit(0);
    });
  } else if (process.env.KSPROXY_FAKE_SSH_MASTER_PROCESS === '1') {
    const master = spawn(process.execPath, ['-e', MASTER_SCRIPT, opt], { detached: true, stdio: 'ignore' });
    master.unref();
    fs.writeFileSync(socket, String(master.pid));
    process.exit(0);
  } else {
    fs.writeFileSync(socket, '');
    process.exit(0);
  }
} else if (argv.includes('-O') && valueAfter('-O') === 'check') {
  const trace = (word) => {
    if (process.env.KSPROXY_FAKE_SSH_TRACE) {
      fs.appendFileSync(process.env.KSPROXY_FAKE_SSH_TRACE, `${word}\n`);
    }
  };
  // KSPROXY_FAKE_SSH_CHECK_FAIL_ONCE names a file: while it holds the host of this check, the check removes the file
  // and fails once, with the socket left as it is.
  const failOnce = () => {
    const file = process.env.KSPROXY_FAKE_SSH_CHECK_FAIL_ONCE;
    if (file === undefined || !fs.existsSync(file) || fs.readFileSync(file, 'utf8') !== last) return false;
    fs.rmSync(file, { force: true });
    return true;
  };
  // A socket file that holds a pid: the check also writes the line of real ssh that names it.
  const answer = (socket) => {
    if (!fs.existsSync(socket)) process.exit(255);
    const pid = heldPid(socket);
    if (pid === null) process.exit(0);
    process.stderr.write(`Master running (pid=${pid})\r\n`, () => process.exit(0));
  };
  // KSPROXY_FAKE_SSH_CHECK_HOLD names a file: a check that finds it holding "hold" writes "held" there, finds its answer
  // at once, and gives it only once the file is gone, as a check that is slow to come back.
  const held = () => {
    const file = process.env.KSPROXY_FAKE_SSH_CHECK_HOLD;
    if (file === undefined || !fs.existsSync(file) || fs.readFileSync(file, 'utf8') !== 'hold') return null;
    fs.writeFileSync(file, 'held');
    return file;
  };
  const finishCheck = () => {
    trace('end');
    if (failOnce()) process.exit(255);
    const socket = valueAfter('-S');
    const hold = held();
    if (hold === null) {
      answer(socket);
      return;
    }
    const code = fs.existsSync(socket) ? null : 255;
    const wait = setInterval(() => {
      if (fs.existsSync(hold)) return;
      clearInterval(wait);
      if (code !== null) process.exit(code);
      answer(socket);
    }, 10);
  };
  trace('begin');
  const delay = Number(process.env.KSPROXY_FAKE_SSH_CHECK_MS ?? 0);
  if (delay > 0) setTimeout(finishCheck, delay);
  else finishCheck();
} else if (argv.includes('-O') && valueAfter('-O') === 'exit') {
  // KSPROXY_FAKE_SSH_EXIT_HANG=1: the exit request never gets through and the process never ends by itself, as on a
  // machine so busy that the time limit of the caller ends it. Else the process whose pid the socket file holds, if
  // any, gets SIGTERM, as the shared connection ends at an exit request, and the file is removed.
  // KSPROXY_FAKE_SSH_EXIT_WAIT names a file: while it is there, the exit request waits before it does its work.
  const wait = process.env.KSPROXY_FAKE_SSH_EXIT_WAIT;
  const exitNow = () => {
    const socket = valueAfter('-S');
    const pid = heldPid(socket);
    if (pid !== null) {
      try {
        process.kill(pid, 'SIGTERM');
      } catch {
        // already gone
      }
    }
    fs.rmSync(socket, { force: true });
    process.exit(0);
  };
  if (process.env.KSPROXY_FAKE_SSH_EXIT_HANG === '1') {
    setInterval(() => {}, 60000);
  } else if (wait !== undefined && fs.existsSync(wait)) {
    const timer = setInterval(() => {
      if (fs.existsSync(wait)) return;
      clearInterval(timer);
      exitNow();
    }, 10);
  } else {
    exitNow();
  }
} else if (argv.includes('-F')) {
  if (process.env.KSPROXY_FAKE_SSH_INPUT_LOG !== undefined) logInput(await readInput());
  const sep = argv.indexOf('--');
  const name = argv[sep - 1];
  const command = argv.slice(sep + 1).join(' ');
  if (command === 'fail') {
    process.stderr.write('boom\n');
    process.exit(3);
  }
  if (command === 'env') {
    process.stdout.write(`ENV=${JSON.stringify(Object.keys(process.env).sort())}\n`);
    process.exit(0);
  }
  if (command === 'slow') {
    // A test that ends the call can find this process by its pid.
    if (process.env.KSPROXY_FAKE_SSH_PID_LOG) fs.appendFileSync(process.env.KSPROXY_FAKE_SSH_PID_LOG, `${process.pid}\n`);
    setTimeout(() => process.exit(0), 10000);
  } else {
    process.stdout.write(`ran ${name} ${command}\n`);
    process.exit(0);
  }
} else if (argv[0] === '-l' && argv.includes('-W') && process.env.KSPROXY_FAKE_SSH_ASK !== undefined) {
  await jumpAsk();
} else {
  process.exit(64);
}
