import { randomBytes } from 'node:crypto';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { sanitizeForTerminal } from '../../log/audit.js';
import { askSocketPath } from '../../inventory/paths.js';
import { PART_VARIABLE, ownFile } from '../../cli/self.js';
import { MAX_ASK_LINE_BYTES, fitsOneLine } from '../../ssh-askpass.js';
import {
  CANNOT_SHOW, HELPER_NO_ANSWER, NOT_ANSWERED, NO_TERMINAL, RECONNECT_CANNOT, refusedText,
} from './login-texts.js';
import { sayText } from '../../texts/say.js';

// The side of ksproxy start for a saved ssh password: the socket ask-sock in the socket folder, the program file
// ssh-askpass in the session folder, one token per login, and the decision on each question that ssh asks the helper
// (src/ssh-askpass.js). The value is only ever written to the helper's connection: never to an argument, a variable or
// a file.

// "root@web1's password: ", "(root@web1) Password: ", "Password:", "Password for root@web1:"
export const PASSWORD_RE = /^(?:\([^()\s]+@[^()\s]+\) )?(?:\S+@\S+'s )?password(?: for \S+)?: ?$/i;

export const ASK_PROGRAM_NAME = 'ssh-askpass';
export const MAX_ASK_CONNECTIONS = 8;

// How a login ends: the texts are in login-texts.js, so that master.js can use them too.
export {
  CANNOT_SHOW, HELPER_NO_ANSWER, NOT_ANSWERED, NO_TERMINAL, RECONNECT_CANNOT, afterItGotText, endText, refusedText,
} from './login-texts.js';

// Null when ssh can take the value whole as one answer, else the refusal; the value is never in it.
export function sshPasswordProblem(name, value) {
  return fitsOneLine(value) ? null : sayText('loginUnfit', { name });
}

// The decision on one question whose token is that of a login that runs (rule 1): 'password' for the password
// question of the ssh that ksproxy started (rules 2 and 3) when it was not asked yet (rule 4), 'refused' when it was,
// 'other' for every other question, which goes to the owner.
export function decide({
  pid, startedPid, prompt, asked,
}) {
  if (pid !== startedPid || !PASSWORD_RE.test(prompt)) return 'other';
  return asked ? 'refused' : 'password';
}

const MAX_SHOWN_CHARS = 200;

// The question of ssh as the terminal shows it: line by line, each cleaned and cut, the first one naming the target,
// the last one ending with (hidden). jump: the question comes from another ssh than the started one, as the ssh of a
// jump; the first line says so, as the server that asks is then not the target.
export function questionText(target, text, { jump = false } = {}) {
  const lines = text.split(/\r\n|\r|\n/);
  while (lines.length > 1 && lines.at(-1) === '') lines.pop();
  const shown = lines.map((one) => {
    const clean = sanitizeForTerminal(one);
    return clean.length > MAX_SHOWN_CHARS ? `${clean.slice(0, MAX_SHOWN_CHARS)}...` : clean;
  });
  shown[0] = `ssh of ${jump ? 'a jump to ' : ''}${sanitizeForTerminal(target)}: ${shown[0]}`;
  shown[shown.length - 1] = `${shown.at(-1).trimEnd()} (hidden) `;
  return shown.join('\n');
}

// other for a login of start: the question in the owner's terminal, hidden, one at a time. Gives what was typed, null
// when it was cancelled, stopped or too long, and { error: NO_TERMINAL } when start has no terminal.
export function terminalQuestion(terminal) {
  return async (text, { stop, target, jump }) => {
    if (terminal?.canAsk !== true) return { error: NO_TERMINAL };
    const got = await terminal.exclusive(() => terminal.ask(questionText(target, text, { jump }), { stop }));
    if (got.cancelled || got.tooLong) return null;
    return got.value;
  };
}

// A text in single quotes for /bin/sh.
export function shellQuote(text) {
  return `'${text.replaceAll("'", "'\\''")}'`;
}

// The program file that ssh runs as SSH_ASKPASS. When the helper gives no answer, it ends the ssh that asks: else that
// ssh would send an empty password. Without an argument it is the trial, which must never reach the kill. helper null:
// node is a program file of ksproxy, which runs as the helper when KSPROXY_PART says so.
export function programText(node, helper) {
  const call = helper === null
    ? `${PART_VARIABLE}=askpass ${shellQuote(node)}`
    : `${shellQuote(node)} --disable-sigusr1 ${shellQuote(helper)}`;
  return [
    '#!/bin/sh',
    '# Without an argument: the trial of ksproxy. ssh always gives one.',
    helper === null ? `[ "$#" -eq 0 ] && { ${call}; exit; }` : `[ "$#" -eq 0 ] && exec ${call}`,
    '[ "$SSH_ASKPASS_PROMPT" = none ] && exit 0',
    `${call} "$PPID" "$1" && exit 0`,
    '# No answer: the asking ssh is ended, as it would send an empty password.',
    'case "$(ps -ww -o args= -p "$PPID" 2>/dev/null)" in',
    "  ''|*ssh*) [ \"$PPID\" -gt 1 ] && kill -KILL \"$PPID\" ;;",
    'esac',
    'exit 1',
    '',
  ].join('\n');
}

// A running start keeps this path: the program file for ssh holds it.
const HELPER = ownFile(new URL('../../ssh-askpass.js', import.meta.url));

// Written through a temporary file and a rename, with mode 0700: writeFileAtomic gives 0600.
function writeProgram(file, text) {
  const tmp = `${file}.${process.pid}.${randomBytes(6).toString('hex')}.tmp`;
  try {
    fs.writeFileSync(tmp, text, { flag: 'wx', mode: 0o700 });
    fs.chmodSync(tmp, 0o700);
    fs.renameSync(tmp, file);
  } catch (err) {
    fs.rmSync(tmp, { force: true });
    throw err;
  }
}

// The request of one line: an object with the token, or null.
function requestOf(text) {
  let request;
  try {
    request = JSON.parse(text);
  } catch {
    return null;
  }
  if (request === null || typeof request !== 'object' || Array.isArray(request)) return null;
  return typeof request.token === 'string' ? request : null;
}

// True for exactly { token, pid, prompt } with a positive integer pid and a text: the only question that can be shown.
function readable(request) {
  const keys = Object.keys(request).sort().join(',');
  return keys === 'pid,prompt,token' && Number.isSafeInteger(request.pid) && request.pid > 0
    && typeof request.prompt === 'string';
}

// One server per start, or per doctor run of a project. The socket folder and the session folder must exist; the
// socket is made 0600 and the program file 0700. requestTimeoutMs bounds the wait for the one line of a connection;
// node and helper are the programs the program file runs. Gives { socket, program, login, close }.
export async function askpassServer({
  env = process.env, sessionDir, requestTimeoutMs = 5000, node = process.execPath, helper = HELPER,
}) {
  const socket = askSocketPath(env);
  const program = path.join(sessionDir, ASK_PROGRAM_NAME);
  const logins = new Map();
  const open = new Set();
  let closed = false;

  // One connection: one line within requestTimeoutMs and MAX_ASK_LINE_BYTES, then the login of its token answers it.
  // Anything else, a wrong token too, closes it and says nothing.
  const serveOne = (conn) => {
    open.add(conn);
    conn.setEncoding('utf8');
    const gone = new AbortController();
    // An error of a connection ends it; its close is what the code acts on.
    const drop = () => conn.destroy();
    conn.on('error', drop);
    const deadline = setTimeout(drop, requestTimeoutMs);
    conn.on('close', () => {
      clearTimeout(deadline);
      open.delete(conn);
      gone.abort();
    });
    let buffered = '';
    const onData = (chunk) => {
      buffered += chunk;
      const stop = buffered.indexOf('\n');
      if (Buffer.byteLength(stop === -1 ? buffered : buffered.slice(0, stop + 1)) > MAX_ASK_LINE_BYTES) {
        drop();
        return;
      }
      if (stop === -1) return;
      conn.off('data', onData);
      clearTimeout(deadline);
      const request = requestOf(buffered.slice(0, stop));
      const login = request === null ? undefined : logins.get(request.token);
      if (login === undefined) drop();
      else login.question(request, conn, gone.signal);
    };
    conn.on('data', onData);
  };

  // Writes the answer and ends the connection; a client that does not close its side is dropped requestTimeoutMs
  // later. False when the connection is gone. Else written(true) once the answer was handed to the socket, written(false)
  // when that write failed, as when the helper went away after the question.
  const reply = (conn, answer, written) => {
    if (conn.destroyed || !conn.writable) return false;
    const late = setTimeout(() => conn.destroy(), requestTimeoutMs);
    conn.on('close', () => clearTimeout(late));
    conn.write(`${JSON.stringify({ answer })}\n`, (err) => written(!err));
    conn.end();
    return true;
  };

  // password: { name, value }. other: async (text, { stop, target, jump }) giving a text, null, or { error }; null at a
  // reconnect, where only the password question can be answered. jump is true for a question of another ssh than the
  // started one. The login also gives the name of the secret and the program file, for openMaster.
  const login = ({ target, password, other }) => {
    if (closed) throw new Error('the ssh helper is closed');
    const problem = password.value === '' ? sayText('whyNotSet', { name: password.name }) : sshPasswordProblem(password.name, password.value);
    if (problem !== null) throw new Error(problem);
    const token = randomBytes(32).toString('hex');
    const ender = new AbortController();
    const state = {
      pid: null, asked: false, given: false, error: null, open: 0,
    };
    const end = () => {
      logins.delete(token);
      ender.abort();
    };
    const fail = (text) => {
      if (state.error === null) state.error = text;
      end();
    };
    // Gives the answer; then() once it was handed to the helper's connection. A connection that is gone, or a write
    // that fails: HELPER_NO_ANSWER.
    const give = (conn, answer, then = () => {}) => {
      const queued = reply(conn, answer, (written) => {
        if (written) then();
        else fail(HELPER_NO_ANSWER);
      });
      if (!queued) fail(HELPER_NO_ANSWER);
    };
    const answerOne = async (request, conn, gone) => {
      if (!readable(request)) {
        fail(CANNOT_SHOW);
        conn.destroy();
        return;
      }
      const { prompt } = request;
      const decision = decide({
        pid: request.pid, startedPid: state.pid, prompt, asked: state.asked,
      });
      if (decision === 'refused') {
        fail(refusedText(password.name));
        conn.destroy();
        return;
      }
      if (decision === 'password') {
        state.asked = true;
        give(conn, password.value, () => {
          state.given = true;
        });
        return;
      }
      if (other === null) {
        fail(RECONNECT_CANNOT);
        conn.destroy();
        return;
      }
      let answer;
      try {
        answer = await other(prompt, {
          stop: AbortSignal.any([ender.signal, gone]), target, jump: request.pid !== state.pid,
        });
      } catch {
        answer = null;
      }
      if (ender.signal.aborted) {
        conn.destroy();
        return;
      }
      if (typeof answer?.error === 'string') {
        fail(answer.error);
        conn.destroy();
        return;
      }
      // Enter alone at a password question, of a jump, is no answer: no empty password is ever sent.
      if (!fitsOneLine(answer) || (answer === '' && PASSWORD_RE.test(prompt))) {
        fail(NOT_ANSWERED);
        conn.destroy();
        return;
      }
      give(conn, answer);
    };
    // A question is open from its line until it was answered or refused.
    const question = async (request, conn, gone) => {
      state.open += 1;
      try {
        await answerOne(request, conn, gone);
      } finally {
        state.open -= 1;
      }
    };
    logins.set(token, { question, end });
    const loginEnv = { ...env };
    delete loginEnv.SSH_ASKPASS_PROMPT;
    return {
      name: password.name,
      program,
      env: {
        ...loginEnv,
        SSH_ASKPASS: program,
        SSH_ASKPASS_REQUIRE: 'force',
        KSPROXY_ASK_SOCKET: socket,
        KSPROXY_ASK_TOKEN: token,
      },
      started(pid) {
        state.pid = pid;
      },
      signal: ender.signal,
      result: () => ({ asked: state.asked, given: state.given, error: state.error }),
      // True while a question of this login waits for its answer, as one in the terminal.
      questionOpen: () => state.open > 0,
      end,
    };
  };

  const server = net.createServer(serveOne);
  server.maxConnections = MAX_ASK_CONNECTIONS;
  await new Promise((resolve, reject) => {
    fs.rmSync(socket, { force: true });
    server.once('error', reject);
    server.listen(socket, () => {
      try {
        fs.chmodSync(socket, 0o600);
        writeProgram(program, programText(node, helper));
      } catch (err) {
        server.close(() => {
          fs.rmSync(socket, { force: true });
          reject(err);
        });
        return;
      }
      resolve();
    });
  });

  // Ends every login that runs, then closes the socket, then removes the program file.
  const close = () => new Promise((done) => {
    if (closed) {
      done();
      return;
    }
    closed = true;
    for (const one of [...logins.values()]) one.end();
    server.close(() => {
      fs.rmSync(socket, { force: true });
      fs.rmSync(program, { force: true });
      done();
    });
    for (const conn of open) conn.destroy();
  });

  return {
    socket, program, login, close,
  };
}
