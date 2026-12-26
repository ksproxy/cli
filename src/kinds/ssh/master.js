import fs from 'node:fs';
import path from 'node:path';
import { StringDecoder } from 'node:string_decoder';
import { SAFE_TOKEN, tokenizeSshCommand } from '../../rules/allowlist.js';
import { HOST_RE, InventoryError } from '../../inventory/checks.js';
import { run } from '../../server/exec.js';
import { HELPER_NO_ANSWER, NOT_ANSWERED, endText } from './login-texts.js';
import {
  ASK_SOCKET_NAME, CALL_SOCKET_NAME, CONTROL_SOCKET_NAME, REVIEW_SOCKET_NAME, expandHome, sshBin,
} from '../../inventory/paths.js';
import { commandLine, holdsSocket, pidGone, processStartTime } from '../../server/session.js';
import { noted } from '../../start/started.js';
import { connectionMask } from './connection-words.js';

export const MAX_JUMPS = 5;
const JUMP_OPTIONS = ['-i', '-p', '-l', '-o', '-J'];
export const JUMP_SETTINGS = [
  'Port', 'User', 'IdentityFile', 'IdentitiesOnly', 'StrictHostKeyChecking', 'UserKnownHostsFile', 'HostKeyAlias',
  'ConnectTimeout', 'AddressFamily', 'LogLevel', 'ServerAliveInterval', 'ServerAliveCountMax', 'ProxyJump', 'Compression',
  'HostKeyAlgorithms', 'PubkeyAcceptedAlgorithms', 'KexAlgorithms', 'Ciphers', 'MACs', 'PreferredAuthentications',
];
// The keys that options of a connection may hold: the settings of a jump but IdentityFile (it has its own field),
// and WarnWeakCrypto. WarnWeakCrypto is not in the list of a jump because it is a setting for the ssh on this machine
// that opens the connection, while the ssh of a jump runs on a server.
export const OPTION_SETTINGS = [
  ...JUMP_SETTINGS.filter((setting) => setting !== 'IdentityFile'), 'WarnWeakCrypto',
];
const SETTING_RE = /^([^=]+)=(.+)$/;

// A word that zsh may rewrite with a non-default setting: a leading "=", "==" or ":=".
export function zshEqualsWord(word) {
  return word.startsWith('=') || word.includes('==') || word.includes(':=');
}

// A "-" where ssh would read the start of the login or of the host of a ProxyJump hop: after a comma, an "@" or
// "//". The start of the whole value is checked before.
const HOP_DASH_RE = /(?:,|@|\/\/)-/;

// Checks the value of one -o option of a jump, Key=Value: the form, the key (in any letter case, one of
// JUMP_SETTINGS), and for ProxyJump the value, which may not start with "-" and whose hops may not either
// (HOP_DASH_RE, so neither the login nor the host of a hop starts with "-"), the same rule as for -J in parseJump.
// Names the key as the owner wrote it. Throws an Error.
function checkSetting(value) {
  const match = SETTING_RE.exec(value);
  if (match === null) throw new Error('the value of -o must have the form Key=Value');
  const key = match[1].toLowerCase();
  if (!JUMP_SETTINGS.some((setting) => setting.toLowerCase() === key)) {
    throw new Error(`the setting ${match[1]} is not supported in a jump; supported: ${JUMP_SETTINGS.join(' ')}`);
  }
  if (key !== 'proxyjump') return;
  if (match[2].startsWith('-')) throw new Error(`the value of ${match[1]} may not start with "-"`);
  if (HOP_DASH_RE.test(match[2])) throw new Error(`a hop of ${match[1]} may not start with "-"`);
}

export const MAX_SSH_OPTIONS = 16;

// The optional ssh settings of an ssh connection that start opens: [] when they are left out, else a copy of the list.
// Each is one plain word (SAFE_TOKEN) of the form Key=Value, not a word that zsh may rewrite (zshEqualsWord, as in a
// jump: ssh runs a ProxyJump with the user's shell), its key one of OPTION_SETTINGS in any case (the settings of a
// jump but IdentityFile, which has its own field, and WarnWeakCrypto), and named once. Its value may not start with
// "-", and for ProxyJump, a list of hops separated by commas, each [ssh://][user@]host[:port], neither the login nor
// the host of a hop may (HOP_DASH_RE), so that no value can carry an option of ssh. A ProxyJump value may also not
// hold "%": ssh replaces a % token, as %h, with a text that this check never sees. Other values may
// (UserKnownHostsFile=/x/%h). With these rules none of the listed settings lets the inventory name a program to run.
// where names the field, for example: ssh "web1": options.
export function checkSshOptions(value, where) {
  if (value === undefined) return [];
  if (!Array.isArray(value) || value.length < 1 || value.length > MAX_SSH_OPTIONS) {
    throw new InventoryError(`${where}: must be a list of 1 to ${MAX_SSH_OPTIONS} ssh settings, each "Key=Value"`);
  }
  const seen = new Set();
  value.forEach((item, j) => {
    const at = `${where}[${j}]`;
    const match = typeof item === 'string' && SAFE_TOKEN.test(item) ? SETTING_RE.exec(item) : null;
    if (match === null) {
      throw new InventoryError(`${at}: must have the form Key=Value, with only letters, digits and _ @ % + = : , . / -`);
    }
    if (zshEqualsWord(item)) throw new InventoryError(`${at}: a word may not start with "=" or contain "==" or ":="`);
    const key = match[1].toLowerCase();
    if (key === 'identityfile') throw new InventoryError(`${at}: the setting IdentityFile is not supported here; use "credentials": { "identityFile": ... }`);
    if (!OPTION_SETTINGS.some((setting) => setting.toLowerCase() === key)) {
      throw new InventoryError(`${at}: the setting ${match[1]} is not supported; supported: ${OPTION_SETTINGS.join(' ')}`);
    }
    // A value that ssh could read as an option, as -oProxyCommand=... after ProxyJump=, also as the login or the host
    // of a hop of it.
    if (match[2].startsWith('-')) throw new InventoryError(`${at}: the value of ${match[1]} may not start with "-"`);
    if (key === 'proxyjump' && HOP_DASH_RE.test(match[2])) {
      throw new InventoryError(`${at}: a hop of ${match[1]} may not start with "-"`);
    }
    if (key === 'proxyjump' && match[2].includes('%')) {
      throw new InventoryError(`${at}: the value of ${match[1]} may not contain "%"`);
    }
    if (seen.has(key)) throw new InventoryError(`${at}: names ${match[1]} twice`);
    seen.add(key);
  });
  return [...value];
}

const KNOWN_HOSTS_RE = /^userknownhostsfile=(.+)$/i;

// The known hosts files that the UserKnownHostsFile of options names, which ssh trusts for the key of the server, so
// that no local target may change them: each value with a leading ~/ expanded, kept when it is an absolute path without
// "%". ssh replaces a "%" token, so the real file of such a value cannot be known, and reads a relative value from the
// folder that start runs in: neither is kept. options may be anything, as an entry of another inventory file is not
// checked: what is not a list of texts gives none.
export function knownHostsFiles(options) {
  if (!Array.isArray(options)) return [];
  return options.flatMap((item) => {
    const match = typeof item === 'string' ? KNOWN_HOSTS_RE.exec(item) : null;
    const file = match === null ? '' : expandHome(match[1]);
    return path.isAbsolute(file) && !file.includes('%') ? [file] : [];
  });
}

// Checks the words of one jump and returns its options (flags and values, in order) and its server. The value of
// -J, as the value of -o ProxyJump=, may not start with "-" and no hop of it may (HOP_DASH_RE), so that neither the
// login nor the host of a hop can be read by ssh as an option. A "%" stays allowed here.
export function parseJump(words) {
  if (words[0] !== 'ssh') throw new Error('must start with "ssh"');
  if (words.some(zshEqualsWord)) throw new Error('a word may not start with "=" or contain "==" or ":="');
  const options = [];
  let i = 1;
  while (i < words.length && words[i].startsWith('-')) {
    const flag = words[i];
    if (!JUMP_OPTIONS.includes(flag)) {
      throw new Error(`option ${flag} is not supported; the supported options are ${JUMP_OPTIONS.join(' ')}, each followed by its value as a separate word; for other settings use -o Key=Value`);
    }
    const value = words[i + 1];
    if (value === undefined) throw new Error(`option ${flag} needs a value`);
    if (value.startsWith('-')) throw new Error(`the value of ${flag} may not start with "-"`);
    if (flag === '-J' && HOP_DASH_RE.test(value)) throw new Error('a hop of -J may not start with "-"');
    if (flag === '-o') checkSetting(value);
    options.push(flag, value);
    i += 2;
  }
  const server = words[i];
  if (server === undefined) throw new Error('needs a server after the options');
  if (!HOST_RE.test(server)) throw new Error(`server must match ${HOST_RE} (no leading "-")`);
  if (i + 1 < words.length) throw new Error('nothing may follow the server; the command comes from the allow list');
  return { options, server };
}

// The words of one jump without its server: ssh, ksproxy's fixed options, the owner's options from parseJump, and the
// connect timeout after them, so that a value of the owner wins. Throws the error of the tokenizer or of parseJump.
export function jumpWords(jump) {
  const { options, server } = parseJump(tokenizeSshCommand(jump));
  return { words: ['ssh', '-T', '-e', 'none', '-o', 'BatchMode=yes', ...options, '-o', 'ConnectTimeout=10'], server };
}

// The text that goes before the agent's command: '' without jumps, null when the jumps cannot be used.
export function jumpPrefix(jumps) {
  if (jumps === undefined) return '';
  if (!Array.isArray(jumps) || jumps.length === 0 || jumps.length > MAX_JUMPS) return null;
  const parts = [];
  try {
    for (const jump of jumps) {
      const { words, server } = jumpWords(jump);
      parts.push([...words, server, '--'].join(' '));
    }
  } catch {
    return null;
  }
  return parts.join(' ');
}

// The words of the ssh that opens a shared connection. The owner's options and the key come after the three settings
// that the owner can never change and before the ones the owner may: ssh keeps the first value it gets for a setting.
// -i takes the path as one word; IdentitiesOnly=yes makes ssh offer only that key.
// batch, at a reconnect and for the key alone (a saved password that was not found): -o BatchMode=yes comes before every other -o, so that no setting of options can switch
// it off (ssh keeps the first value of a setting). Without it the words are as they always were.
// password, for a saved password (the helper of src/kinds/ssh/askpass.js): -o BatchMode=no, as the owner's ssh config
// may say yes, and -o NumberOfPasswordPrompts=1 come before every other -o; without an identityFile,
// -o PreferredAuthentications=keyboard-interactive,password comes after the options and the key, so that no key of
// the agent comes before the password and a value of the owner in options wins. password drops batch: BatchMode=yes
// would switch the password off.
export function masterArgs(socket, host, extra = [], {
  identityFile, options = [], batch = false, password = false,
} = {}) {
  return [
    '-M', '-N', '-f',
    ...(batch && !password ? ['-o', 'BatchMode=yes'] : []),
    ...(password ? ['-o', 'BatchMode=no', '-o', 'NumberOfPasswordPrompts=1'] : []),
    '-o', `ControlPath=${socket}`,
    '-o', 'ControlPersist=no',
    '-o', 'ExitOnForwardFailure=yes',
    ...options.flatMap((setting) => ['-o', setting]),
    ...(identityFile === undefined ? [] : ['-i', identityFile, '-o', 'IdentitiesOnly=yes']),
    ...(password && identityFile === undefined ? ['-o', 'PreferredAuthentications=keyboard-interactive,password'] : []),
    '-o', 'ServerAliveInterval=30',
    '-o', 'ServerAliveCountMax=3',
    ...extra,
    '--', host,
  ];
}

export function controlArgs(socket, op, host) {
  return ['-S', socket, '-O', op, host];
}

export function sshConfigText(targets) {
  return targets.map(({ name, socket }) => [
    `Host ${name}`,
    '  HostName ksproxy.invalid',
    `  ControlPath ${socket}`,
    '  ControlMaster no',
    '  BatchMode yes',
    '  IdentityAgent none',
    '  IdentitiesOnly yes',
    '  IdentityFile /dev/null',
    '  PubkeyAuthentication no',
    '  PasswordAuthentication no',
    '  KbdInteractiveAuthentication no',
    '  ProxyCommand /usr/bin/false',
    '  UserKnownHostsFile /dev/null',
    '',
  ].join('\n')).join('\n');
}

export function execArgs(configFile, name, command) {
  return ['-F', configFile, '-T', name, '--', command];
}

export async function checkMaster({ socket, host }, env = process.env) {
  const r = await run(sshBin(env), controlArgs(socket, 'check', host), { timeoutMs: 5000, env });
  return r.exitCode === 0;
}

// What ssh -O check writes on stderr for a live shared connection, then \r\n.
const MASTER_PID_RE = /Master running \(pid=(\d+)\)/;

// The pid of the shared connection in the stderr text of ssh -O check: a positive integer, or null without it.
export function masterPid(text) {
  const match = MASTER_PID_RE.exec(text);
  const pid = match === null ? 0 : Number(match[1]);
  return Number.isSafeInteger(pid) && pid > 0 ? pid : null;
}

// Waits up to ms, looking every 50 ms, for the process pid to be gone; true when it is.
async function waitGone(pid, ms, kill) {
  const deadline = Date.now() + ms;
  while (!pidGone(pid, kill) && Date.now() < deadline) await new Promise((resolve) => { setTimeout(resolve, 50); });
  return pidGone(pid, kill);
}

// Stops the shared connection of socket by its pid, when -O exit did not end it: only a positive integer pid is used.
// It waits up to waitMs for the process to be gone; if it is still there and its command line holds the socket path,
// it sends SIGTERM, waits up to termMs, and sends SIGKILL if it is still there and still holds the path. A process
// whose command line does not hold the path, as one that got a reused pid, is not signalled, apart from the short
// time between a check and its signal. Never throws.
export async function stopMaster(pid, socket, { waitMs = 1000, termMs = 2000, kill = (p, s) => process.kill(p, s) } = {}) {
  if (!Number.isInteger(pid) || pid <= 0) return;
  for (const [ms, signal] of [[waitMs, 'SIGTERM'], [termMs, 'SIGKILL']]) {
    if ((await waitGone(pid, ms, kill)) || !holdsSocket(commandLine(pid), socket)) return;
    try {
      kill(pid, signal);
    } catch {
      return;
    }
  }
}

// The shared connections that are in the list of this process (src/start/started.js): socket to { pid, forget }. A connection
// is listed once its pid is known, with the start time of that process, which begins only after the login.
const listed = new Map();

function list(socket, pid, env) {
  if (pid === null) return;
  listed.set(socket, {
    pid, forget: noted(pid, {
      program: sshBin(env), group: false, startedAt: processStartTime(pid), socket,
    }),
  });
}

// Takes the connection of socket out of the list once no process of its pid holds the socket: it ended, or it is a zombie.
function unlist(socket) {
  const known = listed.get(socket);
  if (known === undefined) return;
  if (!pidGone(known.pid, process.kill.bind(process)) && holdsSocket(commandLine(known.pid), socket)) return;
  known.forget();
  listed.delete(socket);
}

// Asks the shared connection to exit (-O exit, within exitMs), stops it by its pid when that did not end it
// (stopMaster, with waitMs and termMs), then removes the socket file. Never throws.
export async function closeMaster({ socket, host, pid = null }, env = process.env, { exitMs = 5000, waitMs = 1000, termMs = 2000 } = {}) {
  try {
    await run(sshBin(env), controlArgs(socket, 'exit', host), { timeoutMs: exitMs, env });
  } catch {
    // run never rejects; guard anyway
  }
  await stopMaster(pid, socket, { waitMs, termMs });
  unlist(socket);
  try {
    fs.rmSync(socket, { force: true });
  } catch {
    // best effort
  }
}

// Why the identity file cannot be given to ssh, or null: it must be there and be a regular file, a link to one
// included. Only stat looks at it; the file is never opened or read. ssh would only warn about a missing file and then
// try its default keys, which is not what the owner wrote.
function identityProblem(file) {
  let stat;
  try {
    stat = fs.statSync(file);
  } catch {
    return `identity file not found: ${file}`;
  }
  return stat.isFile() ? null : `identity file is not a regular file: ${file}`;
}

const STOPPED = 'stopped';

// The environment of an ssh that may not ask a question: any question (a password, a passphrase, a host key) goes to
// the program /usr/bin/false, by its full path so that no search of PATH finds another one, which answers nothing,
// also in an ssh that this ssh starts. OpenSSH 8.4 or later reads it.
export function noQuestionEnv(env) {
  return { ...env, SSH_ASKPASS: '/usr/bin/false', SSH_ASKPASS_REQUIRE: 'force' };
}

// The end of an open that its signal stopped: the connection, if the ssh already made one, is closed by the pid that
// a check gives, and the socket file is removed. Gives the failed result with error, stopped by default.
async function stoppedOpen(socket, host, env, error = STOPPED) {
  const check = await run(sshBin(env), controlArgs(socket, 'check', host), { timeoutMs: 5000, env });
  await closeMaster({ socket, host, pid: masterPid(check.stderr) }, env);
  return { ok: false, error };
}

// The text of an ssh with a saved password that failed by itself, while its login has no text (a login with a text has
// fired its signal, which openOnce looks at first). open: a question of the login was open when the ssh ended. After
// the time limit of run: NOT_ANSWERED when a question was open, as the time ran out while it waited; else the text of
// the code, also after the SIGKILL that follows the SIGTERM of the limit. Else a SIGKILL is the program file of the
// helper, which ends the ssh that asked when the helper got no answer (its connection was refused, as at the limit of
// connections, or start was gone). Else endText: after it got NAME when the value was given, else the exit code.
function passwordEnd(askpass, r, open) {
  if (r.timedOut && open) return NOT_ANSWERED;
  if (r.signal === 'SIGKILL' && !r.timedOut) return HELPER_NO_ANSWER;
  return endText(askpass.result(), askpass.name, r.exitCode);
}

// Where the lines that the ssh of a connection writes on its standard error go, when the terminal is a screen that must not
// be written over (start --interactive): the function is called with each line, else the ssh writes on the terminal as ever.
// The ssh stays in the background after its open (-f) and keeps its standard error for as long as it lives, so that is a
// file next to its socket, never the terminal (ssh ignores SIGPIPE, ssh.c main, so a pipe that closed would be no harm
// either). The file is read again every half second while the socket is there, at most MAX_ERROR_BYTES in all.
let routed = null;
export function routeMasterStderr(fn) {
  routed = fn;
}
const MAX_ERROR_BYTES = 65536;
const MAX_ERROR_LINES = 50;
const ERROR_POLL_MS = 500;
// How long a reader waits for the socket to appear (the open may ask a question first), more than the limit of an open.
const SOCKET_WAIT_MS = 150000;
const followers = new Map();

// Gives each new line of the file, from its end at this moment, to say: now and then every ERROR_POLL_MS for as long as the
// socket exists (or until it has not come in SOCKET_WAIT_MS). At most MAX_ERROR_BYTES and MAX_ERROR_LINES of one reader are
// given, then one line says that more were not shown: a server cannot fill the log with its banner. A reader for a file ends
// the earlier one of that file, so an open again never says an old line twice.
function followErrors(file, socket, say) {
  followers.get(file)?.stop();
  let offset = 0;
  try {
    offset = fs.statSync(file).size;
  } catch {
    // a first open: the file is made by the ssh
  }
  const began = Date.now();
  const decoder = new StringDecoder('utf8');
  let taken = 0;
  let lines = 0;
  let capped = false;
  let rest = '';
  let seen = false;
  let timer = null;
  const give = (line) => {
    if (line.trim() === '') return;
    if (lines < MAX_ERROR_LINES) {
      lines += 1;
      say(line.replace(/\r$/, ''));
    } else capped = true;
  };
  const stop = () => {
    clearInterval(timer);
    if (followers.get(file) === me) followers.delete(file);
  };
  const read = () => {
    let size;
    try {
      size = fs.statSync(file).size;
    } catch {
      stop();
      return;
    }
    if (size > offset && taken >= MAX_ERROR_BYTES) capped = true;
    if (size > offset && taken < MAX_ERROR_BYTES) {
      const want = Math.min(size - offset, MAX_ERROR_BYTES - taken);
      const buffer = Buffer.alloc(want);
      const fd = fs.openSync(file, 'r');
      try {
        fs.readSync(fd, buffer, 0, want, offset);
      } finally {
        fs.closeSync(fd);
      }
      offset += want;
      taken += want;
      const parts = `${rest}${decoder.write(buffer)}`.split('\n');
      rest = parts.pop();
      for (const line of parts) give(line);
    }
    if (fs.existsSync(socket)) seen = true;
    else if (seen || Date.now() - began > SOCKET_WAIT_MS) {
      stop();
      if (capped) say('more lines of the ssh were not shown');
    }
  };
  const me = { stop, read };
  followers.set(file, me);
  timer = setInterval(read, ERROR_POLL_MS);
  timer.unref();
  return me;
}

// The open of openMaster, without the end of the login.
async function openOnce({
  socket, host, extra, identityFile, options, signal, batch, askpass, timeoutMs, hide,
}, env) {
  const problem = identityFile === undefined ? null : identityProblem(identityFile);
  // The text holds the path, which is a private file for a key from a source.
  if (problem !== null) return { ok: false, error: hide(problem) };
  await closeMaster({ socket, host }, env);
  if (signal?.aborted) return { ok: false, error: STOPPED };
  const password = askpass !== undefined;
  const stops = password ? AbortSignal.any([askpass.signal, ...(signal === undefined ? [] : [signal])]) : signal;
  if (password) {
    // The trial: the program file without an argument ends with 0 at once when the helper can run. The end of the
    // login stops it too.
    const trial = await run(askpass.program, [], { timeoutMs: 10000, env: askpass.env, signal: stops });
    if (signal?.aborted || askpass.signal.aborted) return { ok: false, error: STOPPED };
    if (trial.exitCode !== 0) return { ok: false, error: `the ssh helper cannot run in ${path.dirname(askpass.program)}` };
  }
  let sshEnv = batch ? noQuestionEnv(env) : env;
  if (password) sshEnv = askpass.env;
  // Under start --interactive: the standard error of the ssh goes to a file that is read from now on, so that a line that comes
  // before a question of the ssh is shown before it.
  const mask = routed === null ? null : connectionMask({ host, extra, options });
  const route = routed;
  const follower = route === null ? null : followErrors(`${socket}.err`, socket, (line) => route(mask(hide(line))));
  // This ssh is in no group of its own, so run does not list it (src/start/started.js): it is listed here while it runs, as it
  // may wait long for a login.
  let forget = () => {};
  const r = await run(sshBin(env), masterArgs(socket, host, extra, {
    identityFile, options, batch, password,
  }), {
    inherit: true,
    stderrFile: routed === null ? undefined : `${socket}.err`,
    timeoutMs,
    env: sshEnv,
    signal: stops,
    onSpawn: (pid) => {
      askpass?.started(pid);
      forget = noted(pid, { program: sshBin(env), group: false, socket });
    },
  });
  forget();
  if (follower !== null) {
    follower.read();
    if (!fs.existsSync(socket)) follower.stop();
  }
  // With a saved password: whether the login ended during the ssh, and whether a question was open, then its end, at
  // once, so that a question still in the terminal stops with the ssh, before any clean-up.
  const ended = password && askpass.signal.aborted;
  const open = password && askpass.questionOpen();
  if (password) askpass.end();
  if (signal?.aborted) return stoppedOpen(socket, host, env);
  // The login ended during the ssh: its own text, or stopped when the helper was closed (the end of start).
  if (ended) return stoppedOpen(socket, host, env, askpass.result().error ?? STOPPED);
  if (r.spawnError) return { ok: false, error: r.spawnError };
  if (r.exitCode !== 0) return { ok: false, error: password ? passwordEnd(askpass, r, open) : `ssh exited with code ${r.exitCode}` };
  const check = await run(sshBin(env), controlArgs(socket, 'check', host), { timeoutMs: 5000, env });
  if (signal?.aborted) return stoppedOpen(socket, host, env);
  if (check.exitCode !== 0) return { ok: false, error: 'the connection did not stay open' };
  const pid = masterPid(check.stderr);
  list(socket, pid, env);
  return { ok: true, pid };
}

// Gives { ok: true, pid }: pid comes from the stderr of the last -O check (masterPid), so that closeMaster can stop
// the connection by it; null when ssh does not write it. identityFile and options go to the ssh that opens the
// connection (masterArgs) only; with an identityFile that identityProblem refuses, nothing runs. signal, only at a
// reconnect: once it fired no -M starts, the -M that runs is killed at once (run), and a connection it made already
// is closed again; the result is then { ok: false, error: 'stopped' }. Without signal nothing changes. batch, only
// at a reconnect: the -M cannot ask a question (masterArgs with batch), and an ssh that it starts itself for a
// ProxyJump of options, which gets no -o of it, gets noQuestionEnv, so it cannot ask either.
// askpass, for a saved password: one login of askpassServer (src/kinds/ssh/askpass.js), made for this open with the
// same env. First the trial of its program file: when it fails nothing runs, and the text names the session folder.
// The ssh gets the login's env and the words of masterArgs with password; its pid goes to started at once; the login's
// signal ends it as the caller's does; batch is not used (the login of a reconnect, whose other is null, ends at every
// question but the password). The login's text comes before openMaster's own, but a stop by the caller stays stopped.
// The login is ended as soon as the ssh ended, and on every way out, and the result gains password: { asked, given }
// of the login. timeoutMs, 120 s, bounds the ssh; only tests change it. hide, the hide of the private files of the run
// (src/secrets/secret-file.js), is given each text of this function that may hold the path of a key: its problem and, for the
// screen, the lines of the ssh. A key path that ssh writes on the terminal itself is not changed.
export async function openMaster({
  socket, host, extra = [], identityFile, options = [], signal, batch = false, askpass, timeoutMs = 120000, hide = (text) => text,
}, env = process.env) {
  const open = {
    socket, host, extra, identityFile, options, signal, batch, askpass, timeoutMs, hide,
  };
  if (askpass === undefined) return openOnce(open, env);
  try {
    const result = await openOnce(open, env);
    const { asked, given } = askpass.result();
    return { ...result, password: { asked, given } };
  } finally {
    askpass.end();
  }
}

export async function closeStaleSockets(dir, env) {
  let names;
  try {
    names = fs.readdirSync(dir);
  } catch {
    return;
  }
  for (const name of names) {
    if (name.endsWith('.pid') || name.endsWith('.err') || name === REVIEW_SOCKET_NAME
      || name === CALL_SOCKET_NAME || name === CONTROL_SOCKET_NAME || name === ASK_SOCKET_NAME) continue;
    await closeMaster({ socket: path.join(dir, name), host: 'stale' }, env);
  }
}
