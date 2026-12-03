import fs from 'node:fs';
import path from 'node:path';
import { tokenizeSshCommand } from '../../allowlist.js';
import { HOST_RE } from '../../checks.js';
import { run } from '../../exec.js';
import { CALL_SOCKET_NAME, REVIEW_SOCKET_NAME, sshBin } from '../../paths.js';
import { commandLine, pidGone } from '../../session.js';

export const MAX_JUMPS = 5;
const JUMP_OPTIONS = ['-i', '-p', '-l', '-o', '-J'];
export const JUMP_SETTINGS = [
  'Port', 'User', 'IdentityFile', 'IdentitiesOnly', 'StrictHostKeyChecking', 'UserKnownHostsFile', 'HostKeyAlias',
  'ConnectTimeout', 'AddressFamily', 'LogLevel', 'ServerAliveInterval', 'ServerAliveCountMax', 'ProxyJump', 'Compression',
  'HostKeyAlgorithms', 'PubkeyAcceptedAlgorithms', 'KexAlgorithms', 'Ciphers', 'MACs', 'PreferredAuthentications',
];
const SETTING_RE = /^([^=]+)=(.+)$/;

// A word that zsh may rewrite with a non-default setting: a leading "=", "==" or ":=".
export function zshEqualsWord(word) {
  return word.startsWith('=') || word.includes('==') || word.includes(':=');
}

function checkSetting(value) {
  const match = SETTING_RE.exec(value);
  if (match === null) throw new Error('the value of -o must have the form Key=Value');
  const key = match[1].toLowerCase();
  if (!JUMP_SETTINGS.some((setting) => setting.toLowerCase() === key)) {
    throw new Error(`the setting ${match[1]} is not supported in a jump; supported: ${JUMP_SETTINGS.join(' ')}`);
  }
}

// Checks the words of one jump and returns its options (flags and values, in order) and its server.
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

export function masterArgs(socket, host, extra = []) {
  return [
    '-M', '-N', '-f',
    '-o', `ControlPath=${socket}`,
    '-o', 'ControlPersist=no',
    '-o', 'ExitOnForwardFailure=yes',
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

// Whether a command line holds the socket path whole: after the start of the line, a space or an equals sign, and
// before the end of the line or a space. A longer path that starts or ends with it does not count.
function holdsSocket(command, socket) {
  return command !== null && new RegExp(`(?:^|[\\s=])${RegExp.escape(String(socket))}(?:\\s|$)`).test(command);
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
// whose command line does not hold the path, as one that got a reused pid, is not signalled, apart from the few
// milliseconds between a check and its signal. Never throws.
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

// Asks the shared connection to exit (-O exit, within exitMs), stops it by its pid when that did not end it
// (stopMaster, with waitMs and termMs), then removes the socket file. Never throws.
export async function closeMaster({ socket, host, pid = null }, env = process.env, { exitMs = 5000, waitMs = 1000, termMs = 2000 } = {}) {
  try {
    await run(sshBin(env), controlArgs(socket, 'exit', host), { timeoutMs: exitMs, env });
  } catch {
    // run never rejects; guard anyway
  }
  await stopMaster(pid, socket, { waitMs, termMs });
  try {
    fs.rmSync(socket, { force: true });
  } catch {
    // best effort
  }
}

// Gives { ok: true, pid }: pid comes from the stderr of the last -O check (masterPid), so that closeMaster can stop
// the connection by it; null when ssh does not write it.
export async function openMaster({ socket, host, extra = [] }, env = process.env) {
  await closeMaster({ socket, host }, env);
  const r = await run(sshBin(env), masterArgs(socket, host, extra), { inherit: true, timeoutMs: 120000, env });
  if (r.spawnError) return { ok: false, error: r.spawnError };
  if (r.exitCode !== 0) return { ok: false, error: `ssh exited with code ${r.exitCode}` };
  const check = await run(sshBin(env), controlArgs(socket, 'check', host), { timeoutMs: 5000, env });
  if (check.exitCode !== 0) return { ok: false, error: 'the connection did not stay open' };
  return { ok: true, pid: masterPid(check.stderr) };
}

export async function closeStaleSockets(dir, env) {
  let names;
  try {
    names = fs.readdirSync(dir);
  } catch {
    return;
  }
  for (const name of names) {
    if (name.endsWith('.pid') || name === REVIEW_SOCKET_NAME || name === CALL_SOCKET_NAME) continue;
    await closeMaster({ socket: path.join(dir, name), host: 'stale' }, env);
  }
}
