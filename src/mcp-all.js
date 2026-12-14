import os from 'node:os';
import readline from 'node:readline';
import { allProjects } from './all-projects.js';
import {
  LIST_POLL_MS, answerOnStdio, failure, listWatch,
} from './mcp.js';
import { withProject } from './paths.js';

// ksproxy mcp --all-projects: one MCP server on stdio for every project. serve of src/mcp.js answers one message after
// the other. Here a call of one project must not hold up another project, so this loop reads every message at once, and
// only the calls of the same project wait for each other, and the calls of list_targets for each other.

// The signals that stop the server.
const STOP_SIGNALS = ['SIGTERM', 'SIGINT', 'SIGHUP'];

// The queue of list_targets, beside those of the projects. Each one asks for the state of every target, which costs a
// connection to ksproxy start or a program for each, and start takes 64 connections at once: several at the same time
// would leave it none for a call of a project, which is then refused.
const LISTS = Symbol('list_targets');

// The calls that have not ended, in a queue for each project, null for the default, and one for LISTS. Each queue is in
// the order the calls came: the first one runs, the others wait.
function callQueues() {
  const queues = new Map();
  return {
    // Puts the call of the request id at the end of a queue. Gives true when its turn has come, at once when the queue
    // has no other call, or false when it was dropped while it waited.
    turn(name, id) {
      const queue = queues.get(name) ?? [];
      queues.set(name, queue);
      return new Promise((decide) => {
        queue.push({ id, decide });
        if (queue.length === 1) decide(true);
      });
    },
    // The running call of a queue has ended: it is the turn of the next one.
    ended(name) {
      const queue = queues.get(name);
      queue.shift();
      if (queue.length === 0) queues.delete(name);
      else queue[0].decide(true);
    },
    // Drops every waiting call whose id isDropped names. A running call is never dropped.
    drop(isDropped) {
      for (const [name, [running, ...waiting]] of queues) {
        queues.set(name, [running, ...waiting.filter(({ id }) => !isDropped(id))]);
        for (const { id, decide } of waiting) if (isDropped(id)) decide(false);
      }
    },
  };
}

// One whole pass of the event loop. A write whose client is gone has failed, and said so, by the end of it. With nothing
// held back the write is tried at once, and its error comes before any setImmediate. An output that still holds data
// keeps the write back, and the error comes when the loop looks at the output again: that can be after the next
// setImmediate, but never after the one behind it.
const loopPass = () => new Promise((resolve) => { setImmediate(() => setImmediate(resolve)); });

// Whether a message is the notification that the client needs the answer of a request no more.
const isCancel = (message) => message?.method === 'notifications/cancelled' && message.jsonrpc === '2.0' && !Object.hasOwn(message, 'id');

// Serves until the input ends, the client is gone or a signal comes, and gives the exit code. A project that env names
// chooses nothing.
//
// A call waits until each call of its project that came before has ended, and its answer was written without an error; its
// project is taken from the call when the line is read, and its session is read when it runs. A list_targets waits in the
// same way for each list_targets before it, and for no call of a project. Everything else is answered at once. A cancel
// drops a call that waits, without an answer, and changes nothing for a running one.
//
// - The input ends: every call that was read is answered first, and the output has taken each answer. Then 0.
// - The client is gone, as the output or the input fails: nothing is written any more, the calls that wait are dropped,
//   and stopper is aborted. Its signal kills the programs that run in this process, and ends the waits for ksproxy start.
//   The server ends once each of these calls has ended, so its end is in the log. Then 0.
// - A signal from signals does the same, with 128 and the number of the signal. A second one does not wait.
//
// No listener is left at the end. The input may still be open then, and the output may hold what its client never read,
// so the caller ends the process.
export async function serveAll({
  input = process.stdin, output = process.stdout, env = process.env, pollMs = LIST_POLL_MS, signals = process,
} = {}) {
  const root = withProject(env, null);
  const all = allProjects(root);
  const queues = callQueues();
  const stopper = new AbortController();
  const { promise: over, resolve: finish } = Promise.withResolvers();
  // The messages that are not done with, the writes that the output has not taken, and whether the input ended.
  let open = 0;
  let unwritten = 0;
  let inputEnded = false;
  // The exit code once the server stops, and whether a signal came.
  let code = null;
  let signalled = false;

  const check = () => {
    if (open === 0 && (code !== null || (inputEnded && unwritten === 0))) finish();
  };
  const stop = (exitCode) => {
    code = exitCode;
    queues.drop(() => true);
    stopper.abort();
    lines.close();
    check();
  };
  const clientGone = () => {
    if (code === null) stop(0);
  };
  const onSignal = (name) => {
    if (signalled) {
      finish();
      return;
    }
    signalled = true;
    stop(128 + os.constants.signals[name]);
  };
  // One line, in one write. A write that fails says that the client is gone, as the error event of the output does: an
  // output that was closed before gives no event.
  const write = (text) => {
    if (code !== null) return;
    unwritten += 1;
    output.write(text, (err) => {
      unwritten -= 1;
      if (err) clientGone();
      check();
    });
  };
  const watch = listWatch(root, write, { watches: () => true, stamp: all.stamp, tools: all.tools });

  // One message, from its line to its answer. handleMessage checks the message and the parameters of a call; only then
  // the call is asked for its queue and waits for its turn. The turn ends one loopPass after the answer was written:
  // when the client is gone, the write has failed by then and the calls that wait are dropped, so none of them starts. The
  // turn does not wait until the output has taken the answer, as a client that reads late must not hold up its calls.
  const take = async (message) => {
    let queued;
    let dropped = false;
    const call = async (name, args, options) => {
      const { answer, list, project, run = list } = all.projectOfCall(name, args);
      if (answer !== undefined) return answer;
      const queue = list === undefined ? project : LISTS;
      dropped = !(await queues.turn(queue, message.id));
      if (dropped) return { text: '', isError: true };
      queued = queue;
      return run({ ...options, leave: options.signal });
    };
    const response = await answerOnStdio(message, root, watch, pollMs, { backend: { ...all, call }, signal: stopper.signal });
    if (response !== null && !dropped) write(`${JSON.stringify(response)}\n`);
    if (queued !== undefined) {
      await loopPass();
      queues.ended(queued);
    }
    open -= 1;
    check();
  };

  const onLine = (line) => {
    // After a stop nothing new starts: the other lines of a piece of input that was read before it still come here.
    if (code !== null || line.trim() === '') return;
    let message;
    try {
      message = JSON.parse(line);
    } catch {
      write(`${JSON.stringify(failure(null, -32700, 'Parse error'))}\n`);
      return;
    }
    // At once, before the next line: a cancel never reaches a call that comes after it.
    if (isCancel(message)) queues.drop((id) => id === message.params?.requestId);
    open += 1;
    take(message);
  };

  const handlers = STOP_SIGNALS.map((name) => [name, () => onSignal(name)]);
  for (const [name, handler] of handlers) signals.on(name, handler);
  output.on('error', clientGone);
  const lines = readline.createInterface({ input, crlfDelay: Infinity });
  lines.on('line', onLine);
  lines.on('error', clientGone);
  lines.on('close', () => {
    inputEnded = true;
    check();
  });

  await over;
  watch.stop();
  output.off('error', clientGone);
  for (const [name, handler] of handlers) signals.off(name, handler);
  return code ?? 0;
}
