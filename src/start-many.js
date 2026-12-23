import { EventEmitter } from 'node:events';
import path from 'node:path';
import readline from 'node:readline';
import { createSecureContext } from 'node:tls';
import { connectCommand, connectHint } from './agent-md.js';
import { sanitizeForTerminal } from './audit.js';
import { CAN_CHANGE, checkAccess, checkNamed } from './inventory-access.js';
import { InventoryError, credentialVariables, loadInventory } from './inventory.js';
import { KINDS } from './kinds/index.js';
import { liveListener, parseListen, startListener } from './listen.js';
import { ownerForwards } from './owner-ports.js';
import {
  PROJECT_DEFAULT, initCommand, inventoryPath, sessionDir, withProject,
} from './paths.js';
import { FORWARD_KEY } from './portforward.js';
import { checkbox } from './select.js';
import { everyCredential } from './projects.js';
import { liveSession } from './session.js';
import { makeTestRouter } from './rule-tester.js';
import { makeRows } from './start-live.js';
import { addCommand } from './start-screen/connect.js';
import { makeStartTable } from './start-table.js';
import {
  chooseTargets, chosenNames, namesByKind, openWebPage, start, trustCas, withoutVariables,
} from './start.js';
import { makeTerminal } from './terminal.js';
import {
  checkToken, expiryWarning, newToken, tokenPath, tokenState,
} from './token.js';
import { FileProblem, readLimitedFile } from './trust.js';
import { vaultAccess } from './vault-access.js';

// Several projects in one ksproxy start, and the network listener that serves them. Each project runs the start of
// src/start.js, unchanged, with a stand-in process whose output lines carry the project's name, its log lines in their
// name column; this module checks everything before any of them opens, starts the listener once every session is
// ready, and stops them together. With --all-projects, everyProject in the plan, a project that runs already is
// skipped and one with nothing to open is left out, each with its line, and the others go on; with a list both stop
// the start.

const DAY_MS = 24 * 60 * 60 * 1000;
// The events of the real process that go to every session: startMany closes the listener first.
const RELAYED = ['SIGINT', 'SIGTERM', 'SIGHUP', 'uncaughtException', 'unhandledRejection'];
const ANOTHER_STOPPED = 'another project stopped';
const NO_LISTENER = 'the listener could not start';
const OUTPUT_CLOSED = 'output closed';
// With --all-projects: every project runs already, and no project is left that opened anything.
export const EVERY_RUNNING = 'every project is already running';
const NOTHING_ANYWHERE = 'no project has anything to open';
const LISTEN = '[listen] ';
// A new token is printed only on a terminal, never into a file or a pipe such as tee.
const NO_TERMINAL = 'a new token is shown only on a terminal';
const NO_TERMINAL_START = `${NO_TERMINAL}: run this start once with its output on a terminal`;

// One output stream of a session: each whole line goes to the real stream with the prefix in front, and a line without
// its end waits for the rest. A log line goes through writeWhole instead, without the prefix. isTTY and columns are
// those of the real stream: only a log line is cut at the width, and it has no prefix. fail passes an error of the
// real stream on to the error listeners of the session, when it still has any.
export class LineStream extends EventEmitter {
  #real;

  #prefix;

  #partial = '';

  constructor(real, prefix) {
    super();
    this.#real = real;
    this.#prefix = prefix;
  }

  get isTTY() {
    return this.#real.isTTY;
  }

  get columns() {
    return this.#real.columns;
  }

  write(text) {
    const lines = `${this.#partial}${text}`.split('\n');
    this.#partial = lines.pop();
    if (lines.length > 0) this.#real.write(lines.map((line) => `${this.#prefix}${line}\n`).join(''));
    return true;
  }

  // Whole lines of the log, which name their project themselves, written to the real stream as they are, in one write,
  // without the prefix. A piece that waits for its end keeps waiting. An error of the write is thrown to the caller.
  writeWhole(text) {
    this.#real.write(text);
    return true;
  }

  // The line still waiting for its end, written with an end, once the session is over.
  flush() {
    if (this.#partial === '') return;
    const rest = this.#partial;
    this.#partial = '';
    this.#real.write(`${this.#prefix}${rest}\n`);
  }

  fail(err) {
    if (this.listenerCount('error') > 0) this.emit('error', err);
  }
}

// The stand-in process of one session: its own signal and fatal events, which startMany emits, two LineStreams, and
// the real stdin, pid and execPath.
export function wrapProcess(real, prefix) {
  const proc = new EventEmitter();
  proc.stdout = new LineStream(real.stdout, prefix);
  proc.stderr = new LineStream(real.stderr, prefix);
  proc.stdin = real.stdin;
  proc.pid = real.pid;
  proc.execPath = real.execPath;
  return proc;
}

export const nameOf = (project) => project ?? PROJECT_DEFAULT;

// The URL of a project that the terminal prints: /mcp for the default, /p/NAME/mcp for a project, on the first bound
// HOST:PORT that has no zone. Only a link-local IPv6 address has one, as parseListen requires; when every address is
// link-local, the first is used, its % written %25 as a URL needs it.
export function projectUrl(scheme, bound, project) {
  const address = bound.find((text) => !text.includes('%')) ?? bound[0].replace('%', '%25');
  return `${scheme}://${address}${project === null ? '/mcp' : `/p/${project}/mcp`}`;
}

// The env the listener serves each project with: the env of start less every credential variable of every listed
// project, for that project. The listener never sees a credential; the sessions hold them.
export function servedEnvs(projects, inventories, env) {
  const bare = withoutVariables(env, inventories.flatMap((inventory) => credentialVariables(inventory)));
  return new Map(projects.map((project) => [project, withProject(bare, project)]));
}

// Pre-check 1 for one project: its inventory loads. Gives { inventory } or { error } for an InventoryError; any other
// error, such as a project name that breaks the rule, is thrown.
export function loadProject(project, env) {
  const own = withProject(env, project);
  try {
    return { inventory: loadInventory(inventoryPath(own), initCommand(own)) };
  } catch (err) {
    if (err instanceof InventoryError) return { error: err.message };
    throw err;
  }
}

// Pre-check 2 for one project: its live session, or null.
export function runningSession(project, env) {
  return liveSession(sessionDir(withProject(env, project)));
}

// Pre-check 1 for every project, in order: { entries }, a { project, inventory } for each, or { error } for the first
// inventory that does not load, after what label gives for its project: nothing for a list.
function loadProjects(projects, env, label = () => '') {
  const entries = [];
  for (const project of projects) {
    const { inventory, error } = loadProject(project, env);
    if (error !== undefined) return { error: `${label(project)}${error}` };
    entries.push({ project, inventory });
  }
  return { entries };
}

// Pre-checks 1 and 2 of a list: every inventory loads, then no project has a live session. Gives { entries, loaded },
// both the entries of loadProjects, or { error }.
function checkProjects(projects, env, label) {
  const { entries, error } = loadProjects(projects, env);
  if (error !== undefined) return { error };
  for (const project of projects) {
    const live = runningSession(project, env);
    if (live !== null) {
      return { error: `${label(project)}a session is already running (pid ${live.pid}); stop it with Ctrl-C in its terminal` };
    }
  }
  return { entries, loaded: entries };
}

// Pre-check 2 with --all-projects, for start and doctor: the projects that have no live session, in order. onRunning
// gets each of the others, with the pid of its session.
export function notRunning(projects, env, onRunning) {
  return projects.filter((project) => {
    const live = runningSession(project, env);
    if (live !== null) onRunning(project, live.pid);
    return live === null;
  });
}

// Pre-checks 2 and 1 with --all-projects: first the projects that run are skipped, so that their inventories are not
// loaded, then every inventory of the others loads, then a project whose inventory has no target and no port of the
// owner is left out. A skipped inventory that is JSON but not valid does not stop the start. One that is not JSON or
// cannot be read does not either, but start then skips every local target, every sqlite target with a file on this
// machine and every target with a port of the others, as for any other project: it cannot tell which files to protect
// from them and which ports are taken.
// Gives { entries, loaded }, loaded also with those left out, or { error }: the first inventory that does not load, with
// the name of its project, or no project is left.
function checkEveryProject(projects, env, { label, skip, leaveOut }) {
  const idle = notRunning(projects, env, skip);
  if (idle.length === 0) return { error: EVERY_RUNNING };
  const { entries: loaded, error } = loadProjects(idle, env, label);
  if (error !== undefined) return { error };
  const entries = loaded.filter(({ project, inventory }) => {
    const some = KINDS.some((kind) => inventory[kind.key].length > 0) || ownerForwards(inventory).length > 0;
    if (!some) leaveOut(project);
    return some;
  });
  return entries.length === 0 ? { error: NOTHING_ANYWHERE } : { entries, loaded };
}

// Pre-check 3: each --listen value parses. Gives { addresses } or { error } for the first that does not.
export function parseAddresses(listen) {
  const addresses = [];
  for (const text of listen) {
    try {
      addresses.push(parseListen(text));
    } catch (err) {
      return { error: err.message };
    }
  }
  return { addresses };
}

// Pre-check 4: the TLS files, null or the two file names, are read into memory and make a TLS context together.
// Each is read by readLimitedFile with pipes, so that it may come from a process substitution such as
// <(pass show ...), and a named pipe, a device or a file over 4 MiB is refused with its reason.
// Gives { tls }, null without files, or { error }.
export function readTls(files) {
  if (files === null) return { tls: null };
  const tls = {};
  for (const [key, flag] of [['cert', '--tls-cert'], ['key', '--tls-key']]) {
    try {
      tls[key] = readLimitedFile(files[key], { pipes: true });
    } catch (err) {
      return { error: `${flag}: cannot read ${files[key]}${err instanceof FileProblem ? `: ${err.message}` : ''}` };
    }
  }
  try {
    createSecureContext({ cert: tls.cert, key: tls.key });
  } catch (err) {
    return { error: `--tls-cert and --tls-key cannot be used together: ${err.message}` };
  }
  return { tls };
}

// Pre-check 5: the text when another listener is live, else null.
export function listenerProblem(env) {
  const pid = liveListener(env);
  return pid === null ? null : `another ksproxy start is listening (pid ${pid})`;
}

// Pre-checks 6 and 7: the token file can be read unless --new-token replaces it, and a new token is made only when
// stdout is a terminal. The text of the first that fails, else null.
export function tokenProblem(plan, env, now, terminal) {
  const { state } = tokenState(env, now());
  if (!plan.newToken && state === 'unreadable') return `cannot read ${tokenPath(env)}: start with --new-token to replace it`;
  if ((plan.newToken || state !== 'ok') && !terminal) return NO_TERMINAL_START;
  return null;
}

// Pre-checks 3 to 7, with --listen only, in order; the first failure stops. Gives the addresses and TLS, or { error }.
function checkListen(plan, env, now, terminal) {
  const parsed = parseAddresses(plan.listen);
  if (parsed.error !== undefined) return parsed;
  const read = readTls(plan.tls);
  if (read.error !== undefined) return read;
  const problem = listenerProblem(env) ?? tokenProblem(plan, env, now, terminal);
  return problem === null ? { addresses: parsed.addresses, tls: read.tls } : { error: problem };
}

// Pre-check 7: the options each start gets, added to its entry of loadProjects with names, the chosen targets of the
// project as chosenNames of src/start.js gives them: { chosen }, or { error }. --all, kind flags or --portforward go
// to every start as given, and chooseTargets finds the names they choose without a picker; a name that the inventory
// does not have gives none, and the start of that project says so, as before. Else the picker runs here, once per project, one after the
// other, its titles with the prefix of the project, and the names picked go to the start of that project by kind key,
// as named, which reaches a kind without a flag too, so start never runs a picker of its own. A project with nothing
// picked is an error of a list; with --all-projects, leaveOut given, it gets the project, which is then not in chosen.
// A picker that was cancelled (q, Ctrl-C, a signal, the end of the input) is an error of both: the owner stops the start.
async function chooseAll(entries, options, proc, pick, label, leaveOut) {
  const given = namesByKind(options);
  if (options.all || KINDS.some((kind) => given[kind.key]) || Array.isArray(options[FORWARD_KEY])) {
    const chosen = [];
    for (const entry of entries) {
      const picked = await chooseTargets(entry.inventory, options, proc, pick);
      chosen.push({ ...entry, options, names: picked.error === undefined ? chosenNames(entry.project, picked.selection) : [] });
    }
    return { chosen };
  }
  const several = leaveOut !== null || entries.length > 1;
  if (several && !proc.stdin.isTTY) return { error: 'several projects need --all when not running in a terminal' };
  const chosen = [];
  for (const entry of entries) {
    const { project, inventory } = entry;
    let cancelled = false;
    const ask = async (request) => {
      const answer = await pick({ ...request, title: `${label(project)}${request.title}` });
      if (answer === null) cancelled = true;
      return answer;
    };
    const picked = await chooseTargets(inventory, options, proc, ask);
    if (picked.error !== undefined) return { error: picked.error };
    const named = Object.fromEntries([...KINDS.map((kind) => kind.key), FORWARD_KEY].map((key) => [key, picked.selection[key].map((t) => t.name)]));
    if (Object.values(named).some((list) => list.length > 0)) {
      chosen.push({ ...entry, options: { ...options, named }, names: chosenNames(project, picked.selection) });
    } else if (leaveOut === null || cancelled) {
      return { error: `${label(project)}nothing selected` };
    } else {
      leaveOut(project);
    }
  }
  return chosen.length === 0 ? { error: NOTHING_ANYWHERE } : { chosen };
}

// Runs every project of plan in this process. plan: projects (names, null for the default), everyProject (true with
// --all-projects), options (as start takes them), listen (the --listen values), newToken, tls (null or the two file
// names), extraCaFiles (those of --extra-ca-file). env is the root env, without a project. host.process is the real
// process, host.tlsModule the tls module of a test, and the other hooks of host go on to each start. Gives 0 only when
// every session gave 0, none ended on its own, and the listener, when asked for, started. With everyProject a project
// that was skipped or left out does not count, but one at least must have opened a target or a port of the owner.
export async function startMany(plan, env, host) {
  const { options, listen, everyProject = false } = plan;
  const { process: real } = host;
  // The rows of this start process (src/start-live.js): every write to the terminal goes through it, so that it can count
  // the rows on the screen, and every project shares its counter of row keys.
  const rows = host.rows ?? makeRows({ stdout: real.stdout, stderr: real.stderr, env });
  const proc = {
    stdin: real.stdin,
    pid: real.pid,
    execPath: real.execPath,
    stdout: rows.stream('stdout'),
    stderr: rows.stream('stderr'),
    on: (...args) => real.on(...args),
    once: (...args) => real.once(...args),
    off: (...args) => real.off(...args),
    emit: (...args) => real.emit(...args),
  };
  const now = host.now ?? (() => new Date());
  const limits = { warnMs: DAY_MS, ...host.limits };
  const pick = host.checkbox ?? ((request) => checkbox({
    ...request, input: proc.stdin, output: proc.stderr, signals: proc,
  }));
  // Several projects: a list of two or more, or --all-projects, also when one project is left. Their lines that are no
  // log lines then carry the prefix of the project, and their log lines name it in the name column.
  const several = everyProject || plan.projects.length > 1;
  const label = (project) => (several ? `[${nameOf(project)}] ` : '');
  // Only a stdout that is a terminal shows a new token.
  const terminal = proc.stdout.isTTY === true;
  const complain = (text) => proc.stderr.write(`${text}\n`);
  const refuse = (text) => {
    complain(text);
    return 1;
  };

  const leftOutLine = (project) => `${label(project)}nothing to open: left out`;
  const leaveOut = everyProject ? (project) => complain(leftOutLine(project)) : null;

  // Who can change the inventory files, for every project of the list, before any is read: one bad file refuses the whole
  // start. The WARN is said once here and not again by each start.
  const access = checkAccess(plan.projects, env, host.access);
  if (access.refusal !== null) {
    for (const line of access.refusal) complain(line);
    return 1;
  }
  if (access.warn) complain(`WARN ${CAN_CHANGE}`);

  const checked = everyProject
    ? checkEveryProject(plan.projects, env, {
      label, skip: (project, pid) => complain(`${label(project)}already running (pid ${pid}): skipped`), leaveOut,
    })
    : checkProjects(plan.projects, env, label);
  if (checked.error !== undefined) return refuse(checked.error);
  const named = checkNamed(checked.entries.map(({ inventory }) => inventory), host.access);
  if (named.refusal !== null) {
    for (const line of named.refusal) complain(line);
    return 1;
  }
  // The extra CA files of every project and of --extra-ca-file are trusted once, by the whole process, before anything
  // opens, each line said as [trust] LINE without a prefix, cleaned by sanitizeForTerminal as start cleans it; no start
  // below sets them again.
  const trusted = trustCas([...checked.entries.flatMap(({ inventory }) => inventory.extraCaFiles), ...plan.extraCaFiles], {
    tlsModule: host.tlsModule, say: (line) => complain(`[trust] ${sanitizeForTerminal(line)}`), now: now(),
  });
  if (trusted.error !== undefined) return refuse(trusted.error);
  const listening = listen.length === 0 ? { addresses: [], tls: null } : checkListen(plan, env, now, terminal);
  if (listening.error !== undefined) return refuse(listening.error);
  // The page of --view: opened once, here, before the picker; one finally ends it, whatever ends this start. Every
  // session gets it as host.webPage (null when it could not start, so that none opens its own) and tells it its project.
  // The tests of the rule test that the page asks go to the start of their project, which registers its tester
  // (register, src/rule-tester.js).
  let stopping = false;
  let page = null;
  const testRouter = makeTestRouter({ send: (line) => page?.send(line) });
  if (options.web === true) {
    page = await openWebPage({
      env,
      open: host.openPage,
      say: complain,
      stopped: () => stopping,
      onLine: testRouter.onLine,
      onAddress: (web) => host.screen?.connect({ web }),
    });
  }
  let stoppingTold = false;
  const sharedPage = options.web === true ? {
    send: (line) => {
      if (line.stopping === true) {
        if (stoppingTold) return;
        stoppingTold = true;
      }
      page?.send(line);
    },
    register: testRouter.register,
  } : undefined;
  try {
    const picked = await chooseAll(checked.entries, options, proc, pick, label, leaveOut);
    if (picked.error !== undefined) return refuse(picked.error);

    const projects = picked.chosen.map(({ project }) => project);
    // The chosen targets of every project that starts, for the widths of the log lines of each one: a project that runs
    // already, or that was left out before it starts, is not among them.
    const logNames = picked.chosen.flatMap(({ names }) => names);
    // One table of the opening part for the whole run, in the default format: every project writes its rows into it, and
    // the project that finishes last writes the summary. None with --log-format.
    const table = options.logFormat === undefined
      ? makeStartTable({ targets: logNames, projects: picked.chosen.map(({ project }) => project), several })
      : null;
    const inventories = checked.loaded.map(({ inventory }) => inventory);
    const served = servedEnvs(projects, inventories, env);
    const secretFiles = plan.tls === null ? [] : [path.resolve(plan.tls.key)];
    const scheme = listening.tls === null ? 'http' : 'https';
    const show = (text) => proc.stdout.write(`${text}\n`);

    const wrappers = projects.map((project) => wrapProcess(proc, label(project)));
    // One terminal and one store for every project: one question at a time for the whole process, on the real stderr,
    // as a LineStream would hold a question that has no line end; and the passphrase of the store asked once. A command
    // and a keychain program get no credential variable of any valid inventory file, of these projects or of another.
    const allCredentials = inventories.flatMap((inventory) => credentialVariables(inventory));
    const sharedTerminal = host.terminal ?? rows.guard(makeTerminal({ input: proc.stdin, output: proc.stderr, signals: proc }));
    const sharedVault = vaultAccess({
      env: withoutVariables(env, [...allCredentials, ...everyCredential(env)]), terminal: sharedTerminal,
    });
    const stoppers = [];
    let failed = false;
    let listenerStart = Promise.resolve(null);
    let listenerOpened = false;
    let typed = null;
    let warnTimer = null;
    let readyCount = 0;
    // With everyProject: the projects that were left out, as their start ended with nothing open. opened: every other
    // project of this start, set once they are all ready, for the listener and its lines.
    const leftOut = new Set();
    let opened = [];
    let wake;
    const settled = new Promise((resolve) => { wake = resolve; });
    // Every session is ready: only then may a reconnect of any session begin, so that none joins a question of another
    // session's begin. Unlike settled, a session that ends never makes it come, but for one that is left out: the others
    // do not wait for it.
    let allReady;
    const everyReady = new Promise((resolve) => { allReady = resolve; });
    const checkReady = () => {
      if (readyCount < projects.length - leftOut.size) return;
      allReady();
      wake();
    };

    // The table that one session gets: the shared one, but for its finish once the session is left out (leaving()):
    // that finish waits for release, after the left out line, and its summary, which ends with a line end, is announced
    // on stderr, as the session's own output is done. A session that is not left out finishes as it is.
    const holdPart = (leaving) => {
      let release;
      const released = new Promise((resolve) => { release = resolve; });
      const held = Object.create(table);
      held.finish = (project, write) => {
        if (!leaving()) return table.finish(project, write);
        return released.then(() => table.finish(project, (text) => announce(proc.stderr, text.slice(0, -1))));
      };
      return { table: held, release };
    };

    const closeListener = async () => {
      const listener = await listenerStart;
      if (listener !== null) await listener.close();
    };
    // Stops every session with one close reason; only the first call does anything. The table ends at once, without a
    // summary. When a listener was opened, it is closed first; else every session is told in the same step, as relay
    // tells them, with nothing awaited before. The shared terminal is not stopped here: each session stops it when it
    // hears its stop, so a question it ends is never answered before every session was told. The listener opens only
    // once every session is ready, and a ready session asks nothing more. A session calls this only after a step of its
    // own run, never while startMany starts it, so every stopper is there.
    const stopAll = async (reason) => {
      if (stopping) return;
      stopping = true;
      // A stop ends the table without a summary, before a project that ended on its own finishes its part.
      table?.close();
      if (listenerOpened) await closeListener();
      for (const stop of stoppers) stop(reason);
    };
    // A session ends on its own when no stop was asked: the run fails, and every other session is stopped.
    const endedAlone = () => {
      if (!stopping) failed = true;
      stopAll(ANOTHER_STOPPED);
    };
    // A line of startMany itself while the sessions run. When it cannot be written every session stops, as one does whose
    // own output is gone.
    const announce = (stream, text) => {
      try {
        stream.write(`${text}\n`);
      } catch {
        failed = true;
        stopAll(OUTPUT_CLOSED);
      }
    };
    // A signal reaches every session at once when no listener was opened: a question ended by the same signal, or by the
    // Ctrl-C typed at it, gives its answer only after every session heard the stop. Else after the listener is closed.
    const relay = (name) => async (...args) => {
      stopping = true;
      if (listenerOpened) await closeListener();
      for (const wrapper of wrappers) wrapper.emit(name, ...args);
      sharedTerminal.stop();
    };
    const handlers = RELAYED.map((name) => [name, relay(name)]);
    const streamErrors = ['stdout', 'stderr'].map((name) => [name, (err) => {
      for (const wrapper of wrappers) wrapper[name].fail(err);
    }]);

    // With the screen of --interactive the text of a token made in this start is kept, in memory only, for the page of its
    // key c, until it lets nobody in any more.
    let made = null;
    const makeToken = () => {
      const token = newToken(env, now());
      if (host.screen !== undefined) made = token;
      return token;
    };
    const serversOf = (bound) => opened.map((project) => ({ name: nameOf(project), url: projectUrl(scheme, bound, project) }));
    const showNewToken = (bound) => {
      const token = makeToken();
      show(`${LISTEN}a new token was made; it is shown only now`);
      for (const server of serversOf(bound)) show(addCommand(server, token));
    };
    // What the page of the key c needs of the listener.
    const connectable = (bound) => ({
      servers: serversOf(bound),
      token: () => {
        const at = now();
        if (made !== null && checkToken(env, made, at) !== 'ok') made = null;
        return { text: made, ...tokenState(env, at) };
      },
      renew: () => { makeToken(); },
    });
    const warn = () => {
      const at = now();
      const { record } = tokenState(env, at);
      const text = record === null ? null : expiryWarning(record, at, host.screen === undefined ? undefined : 'press c, then n,');
      if (text !== null) show(`${LISTEN}${text}`);
    };
    const onLine = (bound) => (line) => {
      const word = line.trim();
      if (word === '') return;
      if (word !== 'new-token') {
        show(`${LISTEN}type new-token to replace the token`);
        return;
      }
      if (!terminal) {
        complain(`${LISTEN}${NO_TERMINAL}`);
        return;
      }
      try {
        showNewToken(bound);
      } catch (err) {
        complain(`${LISTEN}cannot make a new token: ${err.message}`);
      }
    };
    const onEvent = (event) => {
      if (event.type === 'connected') show(`${LISTEN}${event.from} ${event.client} connected`);
      else show(`${LISTEN}refused ${event.count} wrong ${event.count === 1 ? 'token' : 'tokens'} from ${event.from}`);
    };

    // The listener, its lines, the daily warning and the typed lines; null when it could not start, its line on stderr
    // said why, and the listener is closed again when it had started.
    const openListener = async () => {
      let listener = null;
      const fail = async (text) => {
        if (listener !== null) await listener.close();
        complain(`${LISTEN}${text}`);
        return null;
      };
      try {
        listener = await startListener({
          addresses: listening.addresses,
          tls: listening.tls,
          projects: new Map(opened.map((project) => [project, served.get(project)])),
          env,
          onEvent,
          now,
        });
        const { bound } = listener;
        show(`${LISTEN}listening on ${bound.join(', ')} (${scheme})`);
        // The token is read, and a new one made, only once this listener runs: a start whose listener is refused never
        // touches the token of the one that runs. The pre-check refused a new token without a terminal; the token can
        // have been revoked or removed since, and then none is made.
        const { state, record } = tokenState(env, now());
        if (plan.newToken || state !== 'ok') {
          if (!terminal) return await fail(NO_TERMINAL);
          showNewToken(bound);
        } else {
          show(`${LISTEN}token from ${record.created.slice(0, 10)}, expires ${record.expires.slice(0, 10)}`);
          for (const { name, url } of serversOf(bound)) show(`${LISTEN}${name}: ${url}`);
        }
        host.screen?.connect({ listener: connectable(bound) });
        warn();
        warnTimer = setInterval(warn, limits.warnMs);
        warnTimer.unref();
        // Under --interactive the screen owns the input: no line of it may reach this reader, so there is none.
        if (proc.stdin.isTTY && options.interactive !== true) {
          const onTyped = onLine(bound);
          const read = () => {
            typed = readline.createInterface({ input: proc.stdin, terminal: false });
            typed.on('line', onTyped);
          };
          read();
          // The reader lends the input to the terminal: it is closed while a question, or a block of questions such as the
          // passphrase of the store at a reconnect, takes the input, so that no byte of an answer reaches it as a line, and
          // made again once the input is given back. Neither ever throws: a reader that cannot be made again is lost, and
          // the answer of the question stands.
          const lent = (fn) => () => {
            try {
              fn();
            } catch {
              typed = null;
            }
          };
          sharedTerminal.lendInput({
            stop: lent(() => {
              typed.close();
              typed = null;
            }),
            again: lent(read),
          });
        }
        return listener;
      } catch (err) {
        return fail(`cannot listen: ${err.message}`);
      }
    };

    for (const [name, handler] of handlers) proc.on(name, handler);
    for (const [name, handler] of streamErrors) proc[name].on('error', handler);
    try {
      const sessions = picked.chosen.map(({ project, options: own }, i) => {
        const stopped = new Promise((resolve) => { stoppers.push(resolve); });
        const wrapper = wrappers[i];
        const ready = () => {
          readyCount += 1;
          checkReady();
        };
        // With everyProject: this session began to end on its own, and no target and no port of it was open.
        let nothingOpened = false;
        // Its part of the shared table, held back while it is left out: the count line comes after its left out line.
        const held = holdPart(() => nothingOpened);
        return start(own, withProject(env, project), {
          ...host,
          process: wrapper,
          stop: stopped,
          secretFiles,
          ready,
          everyReady,
          extraCasApplied: true,
          permissionsChecked: true,
          extraCaFiles: plan.extraCaFiles,
          extraCaResult: trusted.result,
          terminal: sharedTerminal,
          rows,
          vault: sharedVault,
          terminalLabel: label(project),
          several,
          logNames,
          ...(sharedPage === undefined ? {} : { webPage: sharedPage }),
          ...(table === null ? {} : { table: held.table }),
          allCredentials,
          // A session that begins to end on its own, before its clean-up: every other one is stopped. With everyProject,
          // one with nothing open stops nobody: it was never ready, and it is left out below, once its clean-up is done.
          ended: (anyOpen) => {
            if (everyProject && !anyOpen) nothingOpened = true;
            else endedAlone();
          },
        }).catch((err) => {
          wrapper.stderr.write(`ksproxy: ${err.message}\n`);
          return 1;
        }).then((code) => {
          wrapper.stdout.flush();
          wrapper.stderr.flush();
          if (nothingOpened) {
            announce(proc.stderr, leftOutLine(project));
            held.release();
            leftOut.add(project);
            // The page was told this project began: it is not running here any more.
            page?.send({ ended: project });
            checkReady();
            return 0;
          }
          endedAlone();
          wake();
          return code;
        });
      });
      await settled;
      opened = projects.filter((project) => !leftOut.has(project));
      // Once, after every project is open: the names in the one store, null while it is locked (never a question).
      if (page !== null) {
        try {
          page.send({ remembered: sharedVault.namesIfOpen() });
        } catch {
          // dropped: the page never stops start
        }
      }
      if (opened.length === 0) {
        failed = true;
        announce(proc.stderr, NOTHING_ANYWHERE);
      }
      // With several projects no project gives a hint of its own (host.several): the one hint for every project comes
      // here, once at least one project opened.
      if (!stopping && several && opened.length > 0) {
        announce(proc.stdout, connectHint({ everyProject: true }));
        host.screen?.connect({ local: connectCommand({ everyProject: true }) });
      }
      if (!stopping && opened.length > 0 && listen.length > 0) {
        listenerOpened = true;
        listenerStart = openListener();
        const listener = await listenerStart;
        if (listener === null) {
          failed = true;
          stopAll(NO_LISTENER);
        }
      }
      // The screen of --interactive opens once every project is ready and the listener is up.
      if (!stopping && opened.length > 0) {
        try {
          host.screen?.open();
        } catch (err) {
          failed = true;
          stopAll(`error: ${err.message}`);
        }
      }
      const codes = await Promise.all(sessions);
      await closeListener();
      return !failed && codes.every((code) => code === 0) ? 0 : 1;
    } finally {
      if (typed !== null) typed.close();
      clearInterval(warnTimer);
      for (const [name, handler] of handlers) proc.off(name, handler);
      for (const [name, handler] of streamErrors) proc[name].off('error', handler);
    }
  } finally {
    page?.close();
  }
}
