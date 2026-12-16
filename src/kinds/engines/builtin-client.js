import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { mysqlEngine } from './mysql-wire.js';
import { LOGIN_MS, Wire, WireError } from './wire.js';

// The helper process of the built-in clients. ksproxy runs this file as a child of its own Node for each call, as it
// runs psql or mysql: runClient gives it the time limit, the output limit and Ctrl-C. It reads one JSON request on
// standard input, which holds the password; nothing of it is in the arguments or the environment. It speaks to one
// server, writes the answer as the program would, and ends. A hostile server can so break one call, never ksproxy
// start, and the child knows the password of one target only.

export const BUILTIN_SCRIPT = fileURLToPath(import.meta.url);
// The protocols the helper speaks, by kind.
const ENGINES = { mysql: mysqlEngine };
const MAX_INPUT = 64 * 1024 * 1024;
const HOST = /^[A-Za-z0-9][A-Za-z0-9.-]*$/;
const MAX_HOST = 253;
const MAX_NAME = 256;
const TLS_MODES = ['verify', 'require', 'prefer'];
const KEYS = ['kind', 'host', 'port', 'name', 'user', 'password', 'database', 'tls', 'caFile', 'readOnly', 'statement'];
// Fields a request may leave out.
const OPTIONAL_KEYS = ['maxBytes'];

const NOT_VALID = 'the request to the built-in client is not valid';
const UNEXPECTED = 'the built-in client failed unexpectedly';

// What runClient needs to run the helper for target: Node, the script, and the request as the text for standard
// input. The address is the target's host and port, or the loopback address and port of its tunnel; name is always
// the target's host, the name its certificate is checked against. caFile is the CA file that verify trusts: the
// target's own, else the bundle of the extra CAs (caBundle), else null for the CAs of Node and of the system. A
// statement of null asks for the TLS check of open, which logs in and runs nothing: a server counts a connection that
// ends before its login as an error, and blocks the host after enough of them. maxBytes, the output limit of the call
// that runClient gets too, goes into the request when it is given: the engine reads no more once its output passes it.
export function builtinInvocation(target, statement, {
  password, tunnel, caBundle = null, maxBytes,
}) {
  const request = {
    kind: target.kind,
    host: tunnel?.host ?? target.host,
    port: tunnel?.port ?? target.port,
    name: target.host,
    user: target.user,
    password,
    database: target.database,
    tls: target.tls,
    caFile: target.tls === 'verify' ? target.caFile ?? caBundle ?? null : null,
    readOnly: target.readOnly !== false,
    statement,
    ...(maxBytes === undefined ? {} : { maxBytes }),
  };
  return {
    program: process.execPath,
    fixedArgs: ['--disable-sigusr1', BUILTIN_SCRIPT],
    words: [],
    childEnv: {},
    folderPaths: {},
    input: JSON.stringify(request),
  };
}

const isHost = (value) => typeof value === 'string' && value.length <= MAX_HOST && HOST.test(value);
const isName = (value) => typeof value === 'string' && value.length > 0 && value.length <= MAX_NAME && !value.includes('\0');
const isPort = (value) => Number.isInteger(value) && value >= 1 && value <= 65535;

// The checks of each field. statement is null for the TLS check; a statement that is not well-formed text (a lone
// surrogate) is refused, as it could not be sent as it is.
const FIELDS = {
  kind: (value, engines) => typeof value === 'string' && Object.hasOwn(engines, value),
  host: isHost,
  port: isPort,
  name: isHost,
  user: isName,
  password: (value) => typeof value === 'string' && !value.includes('\0'),
  database: isName,
  tls: (value) => TLS_MODES.includes(value),
  caFile: (value) => value === null || (typeof value === 'string' && path.isAbsolute(value)),
  readOnly: (value) => typeof value === 'boolean',
  statement: (value) => value === null || (typeof value === 'string' && value.isWellFormed()),
  maxBytes: (value) => Number.isSafeInteger(value) && value >= 1,
};

// The request in text: a JSON object with exactly the fields of builtinInvocation, each of its type, for a kind that
// engines speaks, and maybe the optional ones. Anything else is one fixed text that repeats nothing of it.
export function readRequest(text, engines = ENGINES) {
  let request;
  try {
    request = JSON.parse(text);
  } catch {
    throw new WireError(NOT_VALID);
  }
  if (request === null || typeof request !== 'object' || Array.isArray(request)) throw new WireError(NOT_VALID);
  const valid = (key) => FIELDS[key](request[key], engines);
  const keys = Object.keys(request);
  const optional = keys.filter((key) => OPTIONAL_KEYS.includes(key));
  const complete = KEYS.every((key) => Object.hasOwn(request, key) && valid(key));
  if (keys.length !== KEYS.length + optional.length || !complete || !optional.every(valid)) throw new WireError(NOT_VALID);
  return request;
}

// One request, from its text to the exit code: connect, greet (the engine changes to TLS there when it should), log in
// and end the time limit to log in; then for the TLS check quit and one JSON line with ok, noTls or certificate, and
// for a call run. stdout and stderr are what the program would write; a failure of the wire or the engine is its fixed text on
// stderr with its exit code, and any other error one fixed text with exit code 1, never its message or a stack.
// connect, loginMs and engines are for the tests.
export async function answer(text, {
  stdout, stderr, connect, loginMs = LOGIN_MS, engines = ENGINES,
}) {
  let check = false;
  try {
    const request = readRequest(text, engines);
    check = request.statement === null;
    const engine = engines[request.kind];
    const wire = await Wire.open({
      host: request.host, port: request.port, connect, limitMs: loginMs,
    });
    try {
      const session = await engine.greet(wire, request);
      await engine.login(wire, request, session);
      wire.unlimit();
      if (check) {
        engine.quit(wire);
        stdout.write('{"result":"ok"}\n');
        return 0;
      }
      return await engine.run(wire, request, session, { stdout, stderr });
    } finally {
      wire.close();
    }
  } catch (err) {
    if (check && err?.tls !== undefined) {
      stdout.write(`${JSON.stringify({ result: err.tls })}\n`);
      return 0;
    }
    if (err instanceof WireError) {
      stderr.write(`${err.message}\n`);
      return err.exitCode;
    }
    stderr.write(`${UNEXPECTED}\n`);
    return 1;
  }
}

// An error that escapes answer, in a callback of a socket for example: one fixed text and exit code 1. SIGTERM, the
// time limit of runClient, ends the helper once what it wrote to stdout is out, so that the rows printed before the
// limit reach ksproxy; a write to a pipe may still wait in Node when the signal comes.
export function guard(proc) {
  const fatal = () => {
    proc.stderr.write(`${UNEXPECTED}\n`);
    proc.exit(1);
  };
  proc.on('uncaughtException', fatal);
  proc.on('unhandledRejection', fatal);
  proc.on('SIGTERM', () => proc.stdout.write('', () => proc.exit(143)));
}

// The text of stdin, or null when it is larger than MAX_INPUT.
export async function readInput(stdin) {
  const chunks = [];
  let size = 0;
  for await (const chunk of stdin) {
    size += chunk.length;
    if (size > MAX_INPUT) return null;
    chunks.push(chunk);
  }
  return Buffer.concat(chunks).toString('utf8');
}

// The helper: the request from stdin, the answer to stdout and stderr; gives the exit code. A text over the limit is
// null, which readRequest refuses as it refuses any request that is not an object.
export async function main({ stdin, stdout, stderr }) {
  return answer(await readInput(stdin), { stdout, stderr });
}

if (process.argv[1] === BUILTIN_SCRIPT) {
  guard(process);
  process.exitCode = await main(process);
}
