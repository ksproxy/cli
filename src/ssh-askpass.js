import fs from 'node:fs';
import net from 'node:net';
import { fileURLToPath } from 'node:url';
import sea from 'node:sea';

// The ssh password helper. ssh runs the program file ssh-askpass of the session folder (src/kinds/ssh/askpass.js
// writes it) as its SSH_ASKPASS, and that file runs this one with the pid of the asking ssh and the text of the
// question. It asks ksproxy start over the socket of KSPROXY_ASK_SOCKET and prints the answer. Without an argument it
// is the trial of ksproxy and ends with 0 at once. Any failure: no output and exit 1, and the program file then ends
// the asking ssh, which would send an empty password.

// The one line sent, with its line end. A longer question is sent as { token, pid, long: true }.
export const MAX_ASK_LINE_BYTES = 4096;
// ssh reads at most 1023 bytes of the answer.
export const MAX_ANSWER_BYTES = 1023;
// The answer line: an answer of 1023 bytes, each one written as an escape of 6 bytes, still fits.
export const MAX_REPLY_BYTES = 8192;
// The whole exchange, as long as the run of the ssh that asks.
export const ASK_TIME_LIMIT_MS = 120000;

const LINE_END = /[\r\n\u0000]/;

// True for a string that ssh takes whole as one answer: at most 1023 bytes, without CR, LF and NUL.
export function fitsOneLine(value) {
  return typeof value === 'string' && !LINE_END.test(value) && Buffer.byteLength(value) <= MAX_ANSWER_BYTES;
}

// The answer of one reply line, or null when the line is not exactly { "answer": TEXT } with a text that fits.
function answerOf(line) {
  let message;
  try {
    message = JSON.parse(line);
  } catch {
    return null;
  }
  if (message === null || typeof message !== 'object' || Array.isArray(message)) return null;
  const keys = Object.keys(message);
  if (keys.length !== 1 || keys[0] !== 'answer') return null;
  return fitsOneLine(message.answer) ? message.answer : null;
}

// Sends the question and gives the answer, or null: no socket, a close before a whole line, a line that is too long
// or broken, or no answer within timeoutMs.
export function askOnce({
  socket, token, pid, prompt, timeoutMs = ASK_TIME_LIMIT_MS,
}) {
  return new Promise((resolve) => {
    let line = JSON.stringify({ token, pid, prompt });
    if (Buffer.byteLength(line) + 1 > MAX_ASK_LINE_BYTES) line = JSON.stringify({ token, pid, long: true });
    const conn = net.connect(socket);
    let buffered = '';
    let settled = false;
    const finish = (answer) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      conn.destroy();
      resolve(answer);
    };
    const timer = setTimeout(() => finish(null), timeoutMs);
    conn.setEncoding('utf8');
    conn.on('error', () => finish(null));
    conn.on('close', () => finish(null));
    conn.on('connect', () => conn.write(`${line}\n`));
    conn.on('data', (chunk) => {
      buffered += chunk;
      const stop = buffered.indexOf('\n');
      const head = stop === -1 ? buffered : buffered.slice(0, stop + 1);
      if (Buffer.byteLength(head) > MAX_REPLY_BYTES) finish(null);
      else if (stop !== -1) finish(answerOf(buffered.slice(0, stop)));
    });
  });
}

// argv is what the program file passes: nothing (the trial), or the pid of the asking ssh and the question. write
// takes the output. Gives the exit code.
export async function main(argv, env, write) {
  if (argv.length === 0) return 0;
  if (argv.length !== 2 || !/^[1-9][0-9]*$/.test(argv[0])) return 1;
  const socket = env.KSPROXY_ASK_SOCKET;
  const token = env.KSPROXY_ASK_TOKEN;
  if (!socket || !token) return 1;
  const answer = await askOnce({
    socket, token, pid: Number(argv[0]), prompt: argv[1],
  });
  if (answer === null) return 1;
  write(`${answer}\n`);
  return 0;
}

// True when this file is the program that Node runs, not a module that another one imports. A process without a
// script file (node -e) has none. Inside a program file every module has the url of the program, so this would be true
// for each start of it; there runEntry (src/cli/entry.js) calls main. This file imports no other of ksproxy.
export function startedAsProgram(inProgram = sea.isSea(), script = process.argv[1], url = import.meta.url) {
  if (inProgram) return false;
  try {
    return fs.realpathSync(script) === fileURLToPath(url);
  } catch {
    return false;
  }
}

if (startedAsProgram()) {
  process.exitCode = await main(process.argv.slice(2), process.env, (text) => process.stdout.write(text));
}
