import { run } from './exec.js';

// A credential command that the owner names in the inventory's secrets: its time limit and the most bytes its value
// may have.
export const SECRET_COMMAND_MS = 120000;
export const SECRET_MAX_BYTES = 65536;

// What a value that cannot be used holds, as a text says it after its source: the command printed ..., the file holds ...
export const UNUSABLE_VALUE = 'more than 64 KiB, a NUL character or text that is not UTF-8';

// The value in the bytes of a source: one line end, LF or CR LF, at the very end is taken off, and the rest is kept, a
// byte order mark too. Gives { value }, a text of 1 byte to 64 KiB, or { empty: true }, or { unusable: true } for more
// bytes, a NUL character or bytes that are not UTF-8.
export function valueOf(bytes) {
  let text;
  try {
    text = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(bytes);
  } catch {
    return { unusable: true };
  }
  const value = text.replace(/\r?\n$/, '');
  if (value === '') return { empty: true };
  if (value.includes('\u0000') || Buffer.byteLength(value) > SECRET_MAX_BYTES) return { unusable: true };
  return { value };
}

// Runs the command of one secret: command is the program and its arguments, run without a shell, with env (the
// environment of start without the credential variables) and the terminal for its questions. The value is its standard
// output with one line end at the very end taken off: 1 byte to 64 KiB of UTF-8 without a NUL character. Gives
// { value } or { error }, an error text that never holds the output. env must be given, an object that is not an array:
// without it run would give the command the whole environment of ksproxy, every other credential with it, so a call
// without it throws a TypeError. terminal false runs the command without the terminal, for a reconnect: its standard
// input is /dev/null, so it cannot ask a question, its standard error is collected by run and never shown or given,
// and it runs in its own process group. The limits and the texts are the same; its standard error counts towards the
// output limit of run as its standard output does. tree, for a line of shell on the terminal: a command that is stopped
// ends with every program that it started (see run).
export async function runSecretCommand(name, command, {
  env, signal, timeoutMs = SECRET_COMMAND_MS, runner = run, terminal = true, tree = false,
} = {}) {
  if (typeof env !== 'object' || env === null || Array.isArray(env)) throw new TypeError('runSecretCommand needs env');
  // Room for the value and a line end of two bytes; a longer value is refused after the line end is taken off.
  const mode = terminal ? { terminal: true, ...(tree ? { tree: true } : {}) } : { terminal: false, keepStdout: true };
  const result = await runner(command[0], command.slice(1), {
    env, signal, timeoutMs, ...mode, maxBytes: SECRET_MAX_BYTES + 2, stopAtLimit: true,
  });
  const unusable = { error: `${name}: the command printed ${UNUSABLE_VALUE}` };
  if (result.spawnError !== null) return { error: `${name}: the command failed (it could not start)` };
  if (result.timedOut) return { error: `${name}: the command took too long` };
  // run itself kills a command that prints past the limit, so its signal then is not the command's failure.
  if (result.truncated) return unusable;
  if (result.signal !== null) return { error: `${name}: the command failed (signal ${result.signal})` };
  if (result.exitCode !== 0) return { error: `${name}: the command failed (exit code ${result.exitCode})` };
  // A child of the command still held standard output when run closed it: what was read may be only a part.
  if (result.cutOff) return { error: `${name}: the command failed (its output did not end)` };
  const got = valueOf(result.stdoutBuffer);
  if (got.unusable) return unusable;
  if (got.empty) return { error: `${name}: the command printed nothing` };
  return got;
}
