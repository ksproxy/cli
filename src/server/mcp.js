import fs from 'node:fs';
import os from 'node:os';
import readline from 'node:readline';
import { loadInventory } from '../inventory/inventory.js';
import { kindsOfSession } from '../kinds/own.js';
import { inventoryPath, sessionDir, startCommand } from '../inventory/paths.js';
import { sessionStamp } from './session-tools.js';
import { liveSession } from './session.js';
import { callTool, directTools, toolDefinitions } from './tools.js';
import pkg from '../../package.json' with { type: 'json' };

export const SERVER_INFO = { name: 'ksproxy', version: pkg.version };

const PROTOCOL_VERSIONS = ['2024-11-05', '2025-03-26', '2025-06-18'];

// The instructions of initialize: the last sentence names the command that starts the session of this project, or of
// the default.
export function instructionsFor(env) {
  return 'Run commands on the ssh servers, Kubernetes clusters, local folders and service targets (databases, queues and HTTP APIs) the user has opened. '
    + 'Call list_targets first. Every call is checked against a per-target allowlist and logged. '
    + `If there is no active session, ask the user to run "${startCommand(env)}".`;
}

export function failure(id, code, message) {
  return { jsonrpc: '2.0', id, error: { code, message } };
}

function success(id, result) {
  return { jsonrpc: '2.0', id, result };
}

// The inventory as the tool listing needs it. No inventory file holds no target; a file that cannot be read or is
// not a valid inventory gives null, and then every tool is listed. The inventory holds no credential, and reading
// it here reads nothing else; a failure never stops the server.
export function inventoryForTools(env) {
  const file = inventoryPath(env);
  if (!fs.existsSync(file)) return {};
  try {
    return loadInventory(file);
  } catch {
    return null;
  }
}

// Whether the inventory may give the agent tools of a live session: it holds an mcp target, or it cannot be read (then
// every tool is listed, and it may hold one). Without, the session is never read for the tool list, so no ps runs.
export const mayHaveMcp = (inventory) => inventory === null || (inventory.mcp ?? []).length > 0;

// The tool list of tools/list: the fixed tools for the inventory, then the tools of the live session, see directTools,
// when the inventory may have them. only: the targets that the caller may see, as callTool takes it. When the inventory
// cannot be read, the own kinds are those of the session that runs.
export function listedTools(env, only = undefined) {
  const inventory = inventoryForTools(env);
  const own = inventory === null ? kindsOfSession(liveSession(sessionDir(env))) : undefined;
  return toolDefinitions(inventory, mayHaveMcp(inventory) ? directTools(env, only) : [], only, own);
}

// How often, once its client is initialized, serve checks whether the tool list changed.
export const LIST_POLL_MS = 2000;
const LIST_CHANGED = `${JSON.stringify({ jsonrpc: '2.0', method: 'notifications/tools/list_changed' })}\n`;

// Whether serve declares tools.listChanged: when the inventory holds an mcp target, or cannot be read (then every tool
// is listed, and it may hold one). A user without an mcp target gets the initialize answer of before, and no poll runs.
function watchesTools(env) {
  try {
    return mayHaveMcp(inventoryForTools(env));
  } catch {
    return false;
  }
}

// What listWatch asks about the tool list of the one project of env: watches, whether the list is watched at all; stamp, a
// text that changes whenever the list may have changed, at the cost of no ps and no inventory; tools, the list.
// allProjects of src/inventory/all-projects.js gives stamp and tools for every project.
function oneList(env) {
  const stampOf = sessionStamp();
  return { watches: () => watchesTools(env), stamp: () => stampOf(sessionDir(env)), tools: () => listedTools(env) };
}

// What serve keeps to tell its client that the tool list changed. declare, at initialize, says whether listChanged is
// declared; start, at notifications/initialized, starts the poll when it was, once; gave keeps the list of each
// tools/list answer; stop ends the poll. Each tick compares the stamp of source first and computes the list again only
// when it changed; it writes notifications/tools/list_changed only when that list differs from the last one given or
// announced, and only once a list was given. A tick never throws; it says whether it wrote.
export function listWatch(env, write, source = oneList(env)) {
  let declared = false;
  let timer = null;
  let given = null;
  let stamp = null;
  const tick = () => {
    try {
      const last = stamp;
      stamp = source.stamp();
      if (stamp === last) return false;
      const now = JSON.stringify(source.tools());
      if (given === null || now === given) return false;
      given = now;
      write(LIST_CHANGED);
      return true;
    } catch {
      return false;
    }
  };
  return {
    declare() {
      declared = source.watches();
      return declared;
    },
    start(everyMs) {
      if (!declared || timer !== null) return;
      timer = setInterval(tick, everyMs);
      timer.unref();
    },
    gave(tools) {
      given = JSON.stringify(tools);
    },
    tick,
    stop() {
      clearInterval(timer);
      timer = null;
    },
  };
}

function validId(id) {
  return typeof id === 'string' || (typeof id === 'number' && Number.isFinite(id));
}

// What answers initialize, tools/list and tools/call in handleMessage: the instructions, the tool list, and one call as
// { text, isError }. This one serves the project of env only. serveAll of src/server/mcp-all.js makes one for every project.
// only, a function (kind, name) => boolean, keeps the list and the calls to the targets that it gives.
export const oneProject = (env, { only } = {}) => ({
  instructions: () => instructionsFor(env),
  tools: () => listedTools(env, only),
  call: (name, args, options) => callTool(name, args, env, { ...options, only }),
});

// origin is { from, client } for a message that came over the network, and is passed on to callTool for its audit
// entries; signal is the AbortSignal of the network listener or of serveAll in src/server/mcp-all.js, which ends a program that
// a call runs here. serve gives neither. listChanged true declares tools.listChanged at initialize: only serve and
// serveAll give it, never the listener, which cannot push a notification. backend is what answers for the projects, the
// one project of env by default; with another one env is not used.
export async function handleMessage(message, env = process.env, {
  origin, signal, listChanged = false, backend = oneProject(env),
} = {}) {
  const isObject = message !== null && typeof message === 'object' && !Array.isArray(message);
  if (isObject && message.method === undefined && (Object.hasOwn(message, 'result') || Object.hasOwn(message, 'error'))) {
    return null;
  }
  if (!isObject || message.jsonrpc !== '2.0' || typeof message.method !== 'string') {
    return failure(validId(message?.id) ? message.id : null, -32600, 'Invalid Request');
  }
  if (Object.hasOwn(message, 'id') && !validId(message.id)) return failure(null, -32600, 'Invalid Request');
  if (!Object.hasOwn(message, 'id')) return null;
  const { id, method, params } = message;
  try {
    switch (method) {
      case 'initialize': {
        const asked = params?.protocolVersion;
        return success(id, {
          protocolVersion: PROTOCOL_VERSIONS.includes(asked) ? asked : '2025-06-18',
          capabilities: { tools: listChanged ? { listChanged: true } : {} },
          serverInfo: SERVER_INFO,
          instructions: backend.instructions(),
        });
      }
      case 'ping':
        return success(id, {});
      case 'tools/list':
        return success(id, { tools: backend.tools() });
      case 'tools/call': {
        const args = params?.arguments;
        const okParams = params !== null && typeof params === 'object' && typeof params.name === 'string'
          && (args === undefined || (args !== null && typeof args === 'object' && !Array.isArray(args)));
        if (!okParams) return failure(id, -32602, 'Invalid params');
        const { text, isError } = await backend.call(params.name, args ?? {}, { origin, signal });
        return success(id, { content: [{ type: 'text', text }], isError });
      }
      default:
        return failure(id, -32601, `Method not found: ${method}`);
    }
  } catch (err) {
    return failure(id, -32603, `Internal error: ${err?.message ?? err}`);
  }
}

// One message on stdio: handleMessage, with tools.listChanged declared at initialize when watch.declare says so. The
// poll starts at the notification notifications/initialized, and the tools of each tools/list answer are what the
// client was given. options are more options of handleMessage: serve gives none, serveAll of src/server/mcp-all.js its backend
// and its signal.
export async function answerOnStdio(message, env, watch, pollMs, options = {}) {
  const method = message?.method;
  const listChanged = method === 'initialize' && watch.declare();
  const response = await handleMessage(message, env, { ...options, listChanged });
  if (method === 'notifications/initialized' && response === null) watch.start(pollMs);
  if (method === 'tools/list' && response?.result !== undefined) watch.gave(response.result.tools);
  return response;
}

// The signals that stop serve, and serveAll of src/server/mcp-all.js.
const STOP_SIGNALS = ['SIGTERM', 'SIGINT', 'SIGHUP'];

// What stops a server on stdio before its input ends: a signal from signals, or a client that is gone, as clientGone
// is called or output fails. The first one stops the server: signal aborts, which kills the programs that run in this
// process and ends the waits for ksproxy start, then onStop ends the reading. code() is null before, then 128 and the
// number of the signal, or 0 for a client that is gone; a first signal after that gives its code. A second signal calls
// onSecondSignal: nothing is waited for any more. release removes every listener.
export function stopSwitch({
  signals, output, onStop, onSecondSignal,
}) {
  const controller = new AbortController();
  let code = null;
  let signalled = false;
  const stop = (exitCode) => {
    code = exitCode;
    controller.abort();
    onStop();
  };
  const clientGone = () => {
    if (code === null) stop(0);
  };
  const onSignal = (name) => {
    if (signalled) {
      onSecondSignal();
      return;
    }
    signalled = true;
    stop(128 + os.constants.signals[name]);
  };
  const handlers = STOP_SIGNALS.map((name) => [name, () => onSignal(name)]);
  for (const [name, handler] of handlers) signals.on(name, handler);
  output.on('error', clientGone);
  return {
    signal: controller.signal,
    code: () => code,
    clientGone,
    release() {
      output.off('error', clientGone);
      for (const [name, handler] of handlers) signals.off(name, handler);
    },
  };
}

// The options of a call that ksproxy mcp runs, on stdio: the signal of stopSwitch also ends the waits for ksproxy start
// (leave), and a program that runs here ends with its session (watchSession, see callTool).
export const stdioCall = (options) => ({ ...options, leave: options.signal, watchSession: true });

// One whole pass of the event loop. A write whose client is gone has failed, and said so, by the end of it. With nothing
// held back the write is tried at once, and its error comes before any setImmediate. An output that still holds data
// keeps the write back, and the error comes when the loop looks at the output again: that can be after the next
// setImmediate, but never after the one behind it.
export const loopPass = () => new Promise((resolve) => { setImmediate(() => setImmediate(resolve)); });

// Serves the project of env, one message after the other, until the input ends, the client is gone or a signal comes,
// and gives the exit code.
//
// - The input ends: every call that was read is answered first, and the output has taken each answer. Then 0.
// - The client is gone, as the output or the input fails, or a signal comes, see stopSwitch: nothing is written any
//   more, and no other message is taken. The server ends once the running call has ended, so its end is in the log. A
//   second signal does not wait.
//
// No listener is left at the end. The input may still be open then, so the caller ends the process.
// pollMs: how often the poll runs, LIST_POLL_MS unless a test lowers it. The poll's timer does not keep the process
// alive, and it stops when the server ends.
export async function serve({
  input = process.stdin, output = process.stdout, env = process.env, pollMs = LIST_POLL_MS, signals = process,
} = {}) {
  const { promise: over, resolve: finish } = Promise.withResolvers();
  // The writes that the output has not taken, and whether no more message is taken.
  let unwritten = 0;
  let read = false;
  const rl = readline.createInterface({ input, crlfDelay: Infinity });
  const stopper = stopSwitch({
    signals, output, onStop: () => rl.close(), onSecondSignal: finish,
  });
  const check = () => {
    if (read && (stopper.code() !== null || unwritten === 0)) finish();
  };
  // One line, in one write. A write that fails says that the client is gone, as the error event of the output does: an
  // output that was closed before gives no event.
  const write = (text) => {
    if (stopper.code() !== null) return;
    unwritten += 1;
    output.write(text, (err) => {
      unwritten -= 1;
      if (err) stopper.clientGone();
      check();
    });
  };
  rl.on('error', stopper.clientGone);
  const project = oneProject(env);
  const backend = { ...project, call: (name, args, options) => project.call(name, args, stdioCall(options)) };
  const watch = listWatch(env, write);
  const loop = async () => {
    for await (const line of rl) {
      // The lines of a piece of input that was read before a stop still come here.
      if (stopper.code() !== null) break;
      if (line.trim() === '') continue;
      let response;
      let parsed;
      try {
        parsed = JSON.parse(line);
      } catch {
        response = failure(null, -32700, 'Parse error');
      }
      if (response === undefined) response = await answerOnStdio(parsed, env, watch, pollMs, { backend, signal: stopper.signal });
      if (response === null) continue;
      write(`${JSON.stringify(response)}\n`);
      // Before the next message: a client that is gone has said so, and its call never starts.
      await loopPass();
    }
  };
  // The loop fails only as the input does, which has stopped the server by then.
  const done = () => {
    read = true;
    check();
  };
  loop().then(done, done);
  await over;
  watch.stop();
  stopper.release();
  return stopper.code() ?? 0;
}
