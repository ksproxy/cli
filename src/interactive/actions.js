import { AsyncLocalStorage } from 'node:async_hooks';
import { spawn as realSpawn } from 'node:child_process';
import { EventEmitter } from 'node:events';
import { fileURLToPath } from 'node:url';
import { NODE_FLAGS } from '../agent-md.js';
import { openBrowser as openOfLogin } from '../kinds/mcp/browser-login.js';
import { withProject } from '../paths.js';
import { reconnectCommand } from '../reconnect-cli.js';
import { checkbox } from '../select.js';
import { pidAlive } from '../session.js';
import { nameOf } from '../start-many.js';
import { start } from '../start.js';
import { LOCKED, vaultAccess } from '../vault-access.js';
import { terminalFor } from './terminals.js';

// The actions of the interactive screen, each on its own: a start of one project inside the process of the screen, the
// one store that those starts share, doctor as a program of its own, and a reconnect as ksproxy reconnect does it. The
// main loop of src/interactive/index.js asks first and calls them. See the section of this file in docs/LOGIC.md.

export const STOP_ELSEWHERE = 'Stop it with Ctrl-C in its terminal.';
const BIN = fileURLToPath(new URL('../../bin/ksproxy.js', import.meta.url));

// The names, as a list in a sentence: a; a and b; a, b and c. In the order of the alphabet.
function listed(names) {
  const sorted = [...names].sort();
  const last = sorted.pop();
  return sorted.length === 0 ? last : `${sorted.join(', ')} and ${last}`;
}

// The question of a quit while projects of the screen run, names those projects (default for the default).
export const quitQuestion = (names) => `This stops ${listed(names)}. Quit? y/n`;

// One output stream of a start in the screen, as the LineStream of startMany: each whole line with the prefix of the
// project, a log line through writeWhole as it is. While the screen is full (shown is false) nothing is written: a log
// line is dropped, as it is in the log file and on the Log screen, and a line of the start itself is given to keep,
// without its prefix, for the Log screen; a blank one is not. isTTY and columns are those of the real stream.
export class ScreenStream extends EventEmitter {
  #real;

  #prefix;

  #shown;

  #keep;

  #partial = '';

  constructor(real, prefix, { shown, keep }) {
    super();
    this.#real = real;
    this.#prefix = prefix;
    this.#shown = shown;
    this.#keep = keep;
  }

  get isTTY() {
    return this.#real.isTTY;
  }

  get columns() {
    return this.#real.columns;
  }

  #put(lines) {
    if (this.#shown()) {
      this.#real.write(lines.map((line) => `${this.#prefix}${line}\n`).join(''));
      return;
    }
    for (const line of lines) {
      if (line.trim() !== '') this.#keep(line);
    }
  }

  write(text) {
    const lines = `${this.#partial}${text}`.split('\n');
    this.#partial = lines.pop();
    if (lines.length > 0) this.#put(lines);
    return true;
  }

  writeWhole(text) {
    if (this.#shown()) this.#real.write(text);
    return true;
  }

  // The line still waiting for its end, once the session is over.
  flush() {
    if (this.#partial === '') return;
    const rest = this.#partial;
    this.#partial = '';
    this.#put([rest]);
  }

  fail(err) {
    if (this.listenerCount('error') > 0) this.emit('error', err);
  }
}

// The stand-in process of one start: its own signal and fatal events, which the main loop emits, two ScreenStreams,
// and the real stdin, pid and execPath.
export function standIn(real, prefix, options) {
  const proc = new EventEmitter();
  proc.stdout = new ScreenStream(real.stdout, prefix, options);
  proc.stderr = new ScreenStream(real.stderr, prefix, options);
  proc.stdin = real.stdin;
  proc.pid = real.pid;
  proc.execPath = real.execPath;
  return proc;
}

// everyReady of the starts of the screen: wait gives a promise that settles once nothing holds the gate, at once when
// nothing does. A start holds it until it is ready or has ended, doctor while it runs; hold gives the release, which
// counts once.
export function readyGate() {
  let held = 0;
  const waiting = [];
  return {
    wait() {
      if (held === 0) return Promise.resolve();
      return new Promise((resolve) => { waiting.push(resolve); });
    },
    hold() {
      held += 1;
      let released = false;
      return () => {
        if (released) return;
        released = true;
        held -= 1;
        if (held === 0) for (const resolve of waiting.splice(0)) resolve();
      };
    },
  };
}

// The one store of the screen, for every start in it: forStart(thin) gives the store of one start, with the methods of
// vaultAccess. The store itself is made at its first use, with envOf() then. Each use runs as the call of that start:
// a question of the store goes through its thin terminal, so a Ctrl-C there reaches that start only, and its stopped
// is that start's. A LOCKED that another start's question gave (that start stopped, or gave up) is not kept for this
// one: the lock is forgotten and the use tried once more, so this start asks its own question. A start whose own
// question ended locked is not asked again, as in ksproxy start, until its forgetLock (a reconnect calls it); a key
// that another start unlocked since serves it all the same. access makes the store (vaultAccess; a test gives its own).
export function screenStore(envOf, { access = vaultAccess } = {}) {
  const callers = new AsyncLocalStorage();
  let base = null;
  // The start whose terminal the last block of questions of the store went to.
  let asker = null;
  const routed = {
    get canAsk() {
      return callers.getStore()?.canAsk === true;
    },
    exclusive(fn, options) {
      const caller = callers.getStore();
      asker = caller;
      return caller.exclusive(fn, options);
    },
    ask: (prompt, options) => callers.getStore().ask(prompt, options),
    note: (text) => callers.getStore().note(text),
    get stopped() {
      return callers.getStore()?.stopped === true;
    },
  };
  const store = () => {
    if (base === null) base = access({ env: envOf(), terminal: routed });
    return base;
  };
  function forStart(thin) {
    let refused = false;
    const once = (method, args) => callers.run(thin, () => store()[method](...args));
    const use = (method) => async (...args) => {
      const got = await once(method, args);
      if (got.error !== LOCKED) return got;
      if (asker === thin) refused = true;
      if (refused || thin.stopped) return got;
      store().forgetLock();
      const again = await once(method, args);
      if (again.error === LOCKED && asker === thin) refused = true;
      return again;
    };
    return {
      exists: () => store().exists(),
      needsPassphrase: () => store().needsPassphrase(),
      forgetLock() {
        refused = false;
        base?.forgetLock();
      },
      read: use('read'),
      write: use('write'),
      remove: use('remove'),
      list: use('list'),
      itemPath: use('itemPath'),
    };
  }
  return { forStart };
}

// Whether a session runs, for the screen: its process lives, asked with signal 0, as src/interactive/data.js asks it.
// isLive would also ask ps for its start time, and the screen, with the sessions in it, would stand still meanwhile.
const aliveNow = (session) => pidAlive(session?.pid);

// The projects that the screen stepped aside for: those whose start before it is ready, whose question or picker, or
// whose reconnect runs aside now. Only their lines are shown on the normal screen; the lines of another project wait,
// kept for the Log screen as on the full screen. during counts one aside of a project while fn runs; fn is called at
// once, so that a note of a thin terminal still throws where it is written.
export function talkers() {
  const counts = new Map();
  return {
    has: (project) => counts.has(project),
    async during(project, fn) {
      counts.set(project, (counts.get(project) ?? 0) + 1);
      try {
        return await fn();
      } finally {
        const left = counts.get(project) - 1;
        if (left === 0) counts.delete(project);
        else counts.set(project, left);
      }
    },
  };
}

// ksproxy doctor of one project (null: the default) as a program of its own, on the normal screen: the program of
// ksproxy with execPath and the flags of its shebang (NODE_FLAGS: SIGUSR1 never opens the inspector, not even before the
// bin listens to it), stdio of the screen's process, env without a project. { interrupt, done }: interrupt gives it
// the SIGINT of a Ctrl-C; done gives its exit code, 1 for a signal or when it cannot run, which say tells.
export function runDoctor(project, {
  env, execPath, spawn = realSpawn, say,
}) {
  const args = [...NODE_FLAGS, BIN, 'doctor', ...(project === null ? [] : ['--project', project])];
  const child = spawn(execPath, args, { stdio: 'inherit', env: withProject(env, null) });
  const done = new Promise((resolve) => {
    child.on('error', (err) => {
      say(`cannot run ksproxy doctor: ${err.message}`);
      resolve(1);
    });
    child.on('exit', (code) => resolve(code ?? 1));
  });
  return { interrupt: () => child.kill('SIGINT'), done };
}

// A reconnect of one target of one project (null: the default), as ksproxy reconnect --project NAME TARGET does it,
// for a project of the screen and of another terminal alike: out and err get its lines, openBrowser the address of a
// login, which quietLogin does not print (a start of the screen says it itself). The session is found with signal 0
// alone (aliveNow), so the screen never waits for ps. { interrupt, done }: interrupt, a Ctrl-C, drops the connection to
// the start and ends the wait at once with 1, and from then on nothing of it is said or opened; the running start goes
// on with the reconnect, as when ksproxy reconnect gets a Ctrl-C. command is reconnectCommand (a test gives its own).
export function runReconnect({ project, target }, {
  env, out, err, openBrowser = openOfLogin, quietLogin = false, command = reconnectCommand,
}) {
  const leave = new AbortController();
  let silent = false;
  let cut;
  const cutShort = new Promise((resolve) => { cut = resolve; });
  const quiet = (fn) => (...args) => {
    if (!silent) fn(...args);
  };
  const ctx = {
    out: quiet(out),
    err: quiet(err),
    usage(text) {
      if (!silent) err(text);
      return 2;
    },
  };
  const taken = { project, named: true, rest: [target] };
  const options = {
    openBrowser: quiet(openBrowser), quietLogin, live: aliveNow, signal: leave.signal,
  };
  const done = Promise.race([command(taken, env, ctx, options), cutShort]);
  return {
    interrupt() {
      silent = true;
      leave.abort();
      cut(1);
    },
    done,
  };
}

// One start of one project (null: the default) inside the process of the screen, with the hooks of startMany and
// those of the screen. ctx: env, the root env; real, the process of the screen; screen and shared, of the screen and
// its terminal; store, of screenStore; gate, of readyGate; credentials(), the credential variables to keep from
// commands; keep(said), for the lines of the Log screen; talking, of talkers; hooks, of a test; run, start (a test
// gives its own). Its lines show on the normal screen once the screen closed, or while it is aside for this project.
// { project, name, wrapper, thin, picker, stop(reason), opened, done }: opened gives true once it is ready, false when
// it ended before; done its exit code. See the section of this file in docs/LOGIC.md.
export function startProject(project, {
  env, real, screen, shared, store, gate, credentials, keep, talking, hooks = {}, run = start,
}) {
  const name = nameOf(project);
  const label = `[${name}] `;
  const wrapper = standIn(real, label, {
    shown: () => screen.state === 'closed' || (screen.state === 'aside' && talking.has(project)),
    keep: (text) => keep({
      project, time: Date.now(), kind: '', target: '', text,
    }),
  });
  // Each aside of its terminal, a question, a note or the picker, is one of this project.
  const thin = terminalFor({ ...shared, aside: (fn) => shared.aside(() => talking.during(project, fn)) }, { signals: wrapper });
  // The picker of the targets listens to SIGTERM and SIGHUP here: the end of the screen tells it.
  const picker = new EventEmitter();
  const release = gate.hold();
  let stopWith;
  const stopped = new Promise((resolve) => { stopWith = resolve; });
  let readyNow;
  const ready = new Promise((resolve) => { readyNow = resolve; });
  const host = {
    ...hooks,
    process: wrapper,
    stop: stopped,
    ready() {
      release();
      readyNow(true);
    },
    get everyReady() {
      return gate.wait();
    },
    terminal: thin,
    terminalLabel: label,
    vault: store.forStart(thin),
    allCredentials: credentials(),
    several: true,
    extraCasMore: true,
    inScreen: true,
    ended: () => thin.stop(),
    said: (said) => keep({
      project, time: Date.parse(said.ts), kind: said.kind, target: said.target, text: said.text,
    }),
    checkbox: (request) => thin.exclusive(() => (thin.stopped ? null : checkbox({
      ...request, input: real.stdin, output: real.stderr, signals: picker,
    }))),
  };
  const done = Promise.resolve()
    .then(() => run({}, withProject(env, project), host))
    .catch((err) => {
      wrapper.stderr.write(`ksproxy: ${err.message}\n`);
      return 1;
    })
    .then((code) => {
      wrapper.stdout.flush();
      wrapper.stderr.flush();
      thin.stop();
      picker.emit('SIGHUP');
      release();
      return code;
    });
  return {
    project,
    name,
    wrapper,
    thin,
    picker,
    stop: stopWith,
    opened: Promise.race([ready, done.then(() => false)]),
    done,
  };
}
