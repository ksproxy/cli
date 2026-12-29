import { tokenizeSshCommand } from '../../rules/allowlist.js';
import { minimalEnv, run } from '../../server/exec.js';
import { sshBin } from '../../inventory/paths.js';
import { clip } from '../../cli/text.js';
import { isolationArgs } from '../engines/tunnel.js';
import { jumpPrefix, zshEqualsWord } from './master.js';
import { sayText } from '../../texts/say.js';

// The field init of an ssh target: commands that run on the server before each command of the agent. The first entry
// goes on the ssh command line in place of the agent's command and opens a shell there; the other entries and the
// agent's command go to that shell on standard input as one line, joined by " && ".

export const MAX_INIT = 10;
export const INIT_OK = 'ksproxy-init-ok';
export const INIT_CHECK_MS = 30000;

// The programs a later entry may not start with: each one opens a shell, changes the user or runs another command.
// A later entry reads an ended standard input, so a shell it opened would end at once and the agent's command would
// run with the rights from before that entry. Not every such program is known.
export const NOT_AFTER_FIRST = [
  'sudo', 'doas', 'su', 'pkexec', 'runuser', 'sg', 'newgrp', 'chroot', 'unshare', 'nsenter', 'setpriv', 'capsh', 'fakeroot',
  'sh', 'bash', 'rbash', 'dash', 'zsh', 'ksh', 'mksh', 'fish', 'csh', 'tcsh', 'ash', 'busybox',
  'ssh',
  'env', 'exec', 'command', 'builtin', 'eval', 'nohup', 'nice', 'time', 'timeout', 'setsid', 'script',
];

const BLANK_RE = /^[ \t]*$/;

// Throws when list is not a list of 1 to MAX_INIT entries.
export function checkInitList(list) {
  if (!Array.isArray(list) || list.length === 0 || list.length > MAX_INIT) {
    throw new Error(`init: must be a list of 1 to ${MAX_INIT} commands, for example ["sudo su"]`);
  }
}

// The words of entry j, or a throw with its place.
function initWords(entry, j) {
  if (typeof entry !== 'string' || BLANK_RE.test(entry)) throw new Error(`init[${j}]: must be a command, for example "sudo su"`);
  let words;
  try {
    words = tokenizeSshCommand(entry);
  } catch (err) {
    throw new Error(`init[${j}]: ${err.message}`);
  }
  if (words.some(zshEqualsWord)) throw new Error(sayText('valAt', { where: `init[${j}]`, problem: sayText('valJumpWord') }));
  const program = words[0].slice(words[0].lastIndexOf('/') + 1);
  if (j > 0 && NOT_AFTER_FIRST.includes(program)) {
    throw new Error(`init[${j}]: only the first entry may open a shell or change the user; ${words[0]} is not accepted in a later entry`);
  }
  return words;
}

// The clean list of init: the words of each entry joined by single spaces. Throws an Error whose message starts with
// "init: " or "init[J]: ".
export function parseInit(list) {
  checkInitList(list);
  return list.map((entry, j) => initWords(entry, j).join(' '));
}

// The one way to read init of a target, of the inventory and of the session file alike: undefined without it, else
// the clean list. Throws for a value that is not usable.
export function usableInit(value) {
  return value === undefined ? undefined : parseInit(value);
}

// The text for standard input: the other entries and the command, joined by " && ", and a newline.
export function initInput(init, command) {
  return `${[...init.slice(1), command].join(' && ')}\n`;
}

// The words of the ssh of the check: tied to the shared connection at socket and to nothing else, then the first
// entry, after the jump prefix when the target has jumps.
export function initCheckArgs({
  socket, host, jumps, init,
}) {
  const sent = jumps === undefined ? init[0] : `${jumpPrefix(jumps)} ${init[0]}`;
  return [...isolationArgs(socket), '-T', '--', host, sent];
}

// The first line of text that is not empty, trimmed and cut to 200 characters, or null. The text of the server is not
// cleaned here, because every place that prints the reason cleans it: the lines of start and of doctor through
// logFields of src/log/audit.js, which the printer of src/log/log-format.js uses, and the lines of ksproxy reconnect through
// sanitizeForTerminal.
function firstLine(text) {
  const line = text.split('\n').find((one) => one.trim() !== '');
  return line === undefined ? null : clip(line.trim(), 200);
}

// Whether a line of the output is exactly the answer, with one \r at its end dropped.
function answered(stdout) {
  return stdout.split('\n').some((line) => line.replace(/\r$/, '') === INIT_OK);
}

// Sends `echo ksproxy-init-ok` through init once, over the shared connection, and gives { ok: true } when a line of
// standard output is exactly the answer, else { ok: false, error }. It does not close the connection.
export async function checkInitRuns({
  socket, host, jumps, init, signal,
}, env, { ms = INIT_CHECK_MS } = {}) {
  const r = await run(sshBin(env), initCheckArgs({
    socket, host, jumps, init,
  }), {
    env: minimalEnv(env), input: initInput(init, `echo ${INIT_OK}`), timeoutMs: ms, signal,
  });
  if (signal?.aborted) return { ok: false, error: 'stopped' };
  if (r.spawnError) return { ok: false, error: `init could not start: ${r.spawnError}` };
  if (r.timedOut) return { ok: false, error: `init did not finish in ${ms / 1000} seconds` };
  if (r.exitCode === null) return { ok: false, error: `init was ended by signal ${r.signal}` };
  if (r.exitCode !== 0) {
    const line = firstLine(r.stderr);
    return { ok: false, error: `init failed with code ${r.exitCode}${line === null ? '' : `: ${line}`}` };
  }
  if (!answered(r.stdout)) {
    return {
      ok: false,
      error: 'init did not run the check command; its first entry must open a shell that reads commands, for example "sudo su"',
    };
  }
  return { ok: true };
}
