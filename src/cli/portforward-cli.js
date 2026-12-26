import fs from 'node:fs';
import {
  PORT_CLOSE_EVENT, PORT_OPEN_EVENT, appendAudit, logOptionsFor,
} from '../log/audit.js';
import { FORWARDS_FOLDER, makeDoctorFolder, reapDoctorFolders } from './doctor-folder.js';
import { KINDS, flaggedKinds } from '../kinds/index.js';
import { kindsOf } from '../kinds/own.js';
import { sharedMasters } from '../kinds/engines/tunnel.js';
import {
  clusterForwards, placesThrough, routeMasters,
} from '../kinds/kubernetes/routes.js';
import { DEFAULT_FORMAT, makeLogPrinter } from '../log/log-format.js';
import { OPENING_MS } from '../start/opening-line.js';
import { ownerForwards, ownerPorts, portBusy } from '../ports/owner-ports.js';
import {
  STATE_FOLDER, auditLogPath, ensureDir, logDir, sessionDir, socketDir, withProject,
} from '../inventory/paths.js';
import { FORWARD_KEY, forwardCluster, hideRoute } from '../ports/portforward.js';
import {
  everyCredential, otherInventories, portTaken, usedPorts,
} from '../inventory/projects.js';
import { endLeftovers } from '../start/started.js';
import { checkbox } from '../inventory/select.js';
import {
  checkRouteSockets, chooseTargets, chosenNames, clustersOf, healthEvery, openAskpass, routesOf, withoutVariables,
} from '../start/start.js';
import { loadProject, nameOf } from '../start/start-many.js';
import { makeStartTable, shownDescription } from '../start/start-table.js';
import { checkAccess, checkNamed } from '../inventory/inventory-access.js';
import { credentialVariables, referencesOf } from '../inventory/inventory.js';
import { secretFiles } from '../secrets/secret-file.js';
import { secretSources } from '../secrets/secret-sources.js';
import { makeTerminal } from './terminal.js';
import { vaultAccess } from '../secrets/vault-access.js';

// ksproxy portforward: the ports for yourself, the port forwards with a localPort, opened without a start and without
// anything for an agent: no session file, no AGENT.md, no tool, no socket of start and no line of list_targets. It
// runs in the foreground, each project in a temporary state folder of its own (makeDoctorFolder with FORWARDS_FOLDER),
// so that it runs beside a start of the same project and beside another ksproxy portforward; what a killed one left,
// the next doctor, start or portforward cleans (reapDoctorFolders). Its lines are those of the ports in start: the same
// table, then log lines. The access log of each project gets one entry when a port opens and one when it closes.

export const NEEDS_TERMINAL = 'ksproxy portforward needs a terminal: run it in one';
// The options of start that this command does not take: each is refused with this text, never ignored.
const ONLY = 'ksproxy portforward takes only --project, --all-projects, --all and the names of port forwards';
export const NOT_HERE = (flag) => `${flag} is an option of start: ${ONLY}`;
export const NAMES_OF_ONE = 'the names of port forwards belong to one project; use them with a single --project';
export const ALL_OR_NAMES = 'give --all or the names of port forwards, not both';
// The DOWN text of a port: there is no reconnect, so the way out is a new run.
export const PORT_GONE = 'its route does not answer: if it stays down, end with Ctrl-C and run ksproxy portforward again';
// The SKIPPED text of a port that something holds already, such as a start of the same project, as the listen says it.
export const portInUse = (port) => `port ${port} could not be opened: EADDRINUSE`;
export const NOTHING_OPENED = 'nothing could be opened';
export const NONE_HERE = 'nothing to open: no port forward has a localPort';
export const NOTHING_ANYWHERE = 'no project has anything to open';
export const LEAVE_RUNNING = 'Leave this running. Ctrl-C closes every port.';
// The lines of a port that are rows of the table while it runs, as in start.
const TABLE_EVENTS = new Set(['target_opening', 'target_up', 'target_skipped', 'target_warn']);

// The flags of start that are refused here: every kind flag, --portforward, and the other options of start.
const startFlags = () => [
  ...flaggedKinds().map((kind) => `--${kind.flag}`), `--${FORWARD_KEY}`,
  '-v', '--verbose', '--extra-ca-file', '--log-format', '--view',
];

// The arguments after the projects: { all, names }, or { error }. count is the number of projects, Infinity with
// --all-projects: names go with one project only. A word that does not start with a dash is a name.
export function parsePortforwardArgs(args, count) {
  const names = [];
  let all = false;
  const refused = startFlags();
  for (const arg of args) {
    if (arg === '--all') {
      all = true;
    } else if (!arg.startsWith('-')) {
      names.push(arg);
    } else {
      const flag = arg.split('=')[0];
      return { error: refused.includes(flag) ? NOT_HERE(flag) : `unknown option for portforward: ${arg}` };
    }
  }
  if (all && names.length > 0) return { error: ALL_OR_NAMES };
  if (count > 1 && names.length > 0) return { error: NAMES_OF_ONE };
  return { all, names };
}

// The ports of one project to open: { forwards }, { error }, or { cancelled } when the picker was left. names and all
// as parsePortforwardArgs gave them: the names as start --portforward takes them, with its texts; --all every port; with
// neither the picker asks, as start asks, with only the ports for yourself, each by its name and description.
async function choosePorts(inventory, plan, pick, label) {
  if (plan.names.length > 0) {
    const picked = await chooseTargets(inventory, { all: false, [FORWARD_KEY]: plan.names }, { stdin: { isTTY: true } }, pick);
    return picked.error === undefined ? { forwards: picked.selection[FORWARD_KEY] } : { error: picked.error };
  }
  const owners = ownerForwards(inventory);
  if (plan.all || owners.length === 0) return { forwards: owners };
  const items = owners.map((f) => ({ label: f.name, hint: shownDescription(f.description) }));
  const answer = await pick({ title: `${label}Which ports for yourself?`, items });
  return answer === null ? { cancelled: true } : { forwards: answer.map((i) => owners[i]) };
}

// The selection of start with only the port forwards.
const selectionOf = (forwards, kinds = KINDS) => ({ ...Object.fromEntries(kinds.map((kind) => [kind.key, []])), [FORWARD_KEY]: forwards });

// The ports of one project, in a temporary state folder of its own: { project, routes, masters, owners, close }. Each
// cluster is open for the port forwards only, as a kubernetes target that start did not pick: its proxy opens its ssh
// tunnel itself and checks the version, and the port of its tunnel is one that no other project names. A port of
// another project, and one that something answers on already, is SKIPPED before its route opens. Every command that
// opens a route gets the environment without the credential variables of any inventory file.
// A route or the tunnel of a cluster with passwordEnv logs in with a saved password, as in start: the value comes from
// the variable, the command of the inventory or the store (vault, which may ask for its passphrase in terminal), never
// from a question, since this command asks for no other secret; ssh asks every other question (a host key) through the
// helper of the project (openHelper, once the run is made), in terminal. Nothing is remembered. The way out of a
// refused value is a line of the project (say).
function projectRun({ project, inventory, forwards }, env, {
  pid, signal, show, terminal, vault, say,
}) {
  const own = withProject(env, project);
  const inventories = otherInventories(own);
  const ports = usedPorts(own, inventories);
  const bare = withoutVariables(own, everyCredential(own, inventories));
  const folder = makeDoctorFolder(env, pid, FORWARDS_FOLDER);
  const openEnv = { ...bare, [STATE_FOLDER]: folder };
  ensureDir(socketDir(openEnv));
  ensureDir(sessionDir(openEnv));
  const routes = routesOf(inventory, selectionOf(forwards, kindsOf(inventory)));
  const sources = secretSources({
    held: new Map(credentialVariables(inventory).map((name) => [name, own[name]])),
    commands: inventory.secrets,
    refs: referencesOf(inventory),
    commandEnv: bare,
    vault,
    terminal,
    ask: false,
    signal,
    say,
  });
  let helper = null;
  // The private files of a key or a kubeconfig from a source stand in the folder of this run, removed with it.
  const privateFiles = secretFiles(sessionDir(openEnv), { env: bare });
  const passwords = {
    privateFiles,
    askpass: () => helper?.askpass ?? null,
    lookup: (name, about) => sources.lookup(name, about),
    remember: async () => {},
    say,
    stopped: () => signal.aborted,
  };
  const masters = routeMasters(sharedMasters(openEnv, passwords), clusterForwards({
    env: openEnv,
    sessionDir: sessionDir(openEnv),
    signal,
    passwords,
    places: (name) => placesThrough(routes, name),
    cluster: (name) => {
      const target = forwardCluster(inventory, name);
      return {
        target, open: true, own: true, problem: portTaken(target.tunnel?.localPort, ports) ?? undefined,
      };
    },
  }));
  // The access log of the project: an entry when a port first opens, and one for each such port when the run ends.
  const opened = new Set();
  const log = (event, name) => {
    try {
      ensureDir(logDir(own));
      appendAudit(auditLogPath(own), { event, port: name, pid });
    } catch {
      // the log is best effort
    }
  };
  const lifecycle = (entry) => {
    if (entry.event === 'target_up' && !opened.has(entry.target)) {
      opened.add(entry.target);
      log(PORT_OPEN_EVENT, entry.target);
    }
    if (entry.event !== 'target_opening') show(project, entry);
  };
  const owners = ownerPorts(forwards, {
    masters,
    lifecycle,
    record: () => {},
    opening: { show: (entry) => show(project, entry), ms: OPENING_MS, exclusive: (fn) => fn() },
    taken: async (port) => portTaken(port, ports) ?? (await portBusy(port) ? portInUse(port) : null),
    signal,
    gone: () => PORT_GONE,
  });
  // The helper of the saved ssh passwords, only when a route or the tunnel of a cluster of this run has passwordEnv.
  const openHelper = async (open = openAskpass) => {
    helper = await open({
      env: openEnv, sessionDir: sessionDir(openEnv), terminal, selection: selectionOf(forwards, kindsOf(inventory)), routes, clusters: clustersOf(inventory, routes),
    });
  };
  let closing = null;
  const close = () => {
    closing ??= (async () => {
      await owners.closeAll();
      await masters.closeAll();
      if (helper !== null) await helper.close();
      privateFiles.close();
      sources.clear();
      for (const name of opened) log(PORT_CLOSE_EVENT, name);
      fs.rmSync(folder, { recursive: true, force: true });
    })();
    return closing;
  };
  return {
    project, routes, masters, owners, close, openHelper,
  };
}

// Runs the command. plan: { projects, everyProject, all, names }, projects the names (null for the default) and
// everyProject true with --all-projects. env is the root env, without a project. host.process is the process (a test
// gives its own), host.checkbox the picker (a test gives its own). Gives 0 after Ctrl-C, SIGTERM or SIGHUP, else 1: an
// error that nothing caught, a project that does not load, a name that is not a port for yourself, nothing picked, a
// socket path that is too long, or nothing that could be opened. Before anything else its input must be a terminal,
// also with names or --all: a hurdle for a program that runs it, never a wall.
export async function portforwardCommand(plan, env, host = {}) {
  const { process: proc = process } = host;
  let stopping = false;
  let closeReason = null;
  let wake;
  const stopped = new Promise((resolve) => { wake = resolve; });
  const stop = new AbortController();
  let table = null;
  // What a stop ends besides the run: the terminal, once it is made, so that a question in it (the passphrase of the
  // store, a question of ssh through the helper) ends at a stop, as in start.
  const onStop = [];
  const requestStop = (reason) => {
    if (stopping) return;
    stopping = true;
    closeReason = reason;
    stop.abort();
    table?.close();
    for (const end of onStop) end();
    wake();
  };
  const alive = { stdout: true, stderr: true };
  const write = (name, text) => {
    if (!alive[name]) return;
    try {
      proc[name].write(text);
    } catch {
      alive[name] = false;
      requestStop('output closed');
    }
  };
  const say = (text) => write('stderr', `${text}\n`);
  if (proc.stdin.isTTY !== true) {
    say(NEEDS_TERMINAL);
    return 1;
  }

  const several = plan.everyProject === true || plan.projects.length > 1;
  const label = (project) => (several ? `[${nameOf(project)}] ` : '');
  // Who can change the inventory files, before anything is read, asked or opened.
  const access = checkAccess(plan.projects, env, host.access);
  if (access.refusal !== null) {
    for (const line of access.refusal) say(line);
    return 1;
  }
  const entries = [];
  for (const project of plan.projects) {
    const { inventory, error } = loadProject(project, env);
    if (error !== undefined) {
      say(`${label(project)}${error}`);
      return 1;
    }
    entries.push({ project, inventory });
  }
  const named = checkNamed(entries.map(({ inventory }) => inventory), host.access);
  if (named.refusal !== null) {
    for (const line of named.refusal) say(line);
    return 1;
  }
  const pick = host.checkbox ?? ((request) => checkbox({
    ...request, input: proc.stdin, output: proc.stderr, signals: proc,
  }));
  // A project with no port to open: with --all-projects it is left out, else that ends the command, as start says it.
  const chosen = [];
  for (const { project, inventory } of entries) {
    const got = await choosePorts(inventory, plan, pick, label(project));
    if (got.error !== undefined) {
      say(got.error);
      return 1;
    }
    const empty = got.cancelled === true || got.forwards.length === 0;
    if (empty && plan.everyProject === true && got.cancelled !== true) {
      say(`${label(project)}nothing to open: left out`);
      continue;
    }
    if (empty) {
      say(`${label(project)}${ownerForwards(inventory).length === 0 ? NONE_HERE : 'nothing selected'}`);
      return 1;
    }
    chosen.push({ project, inventory, forwards: got.forwards });
  }
  if (chosen.length === 0) {
    say(NOTHING_ANYWHERE);
    return 1;
  }

  const onSigint = () => requestStop('Ctrl-C');
  const onSigterm = () => requestStop('terminated');
  const onSighup = () => requestStop('terminal closed');
  // An error that nothing caught ends the run as a stop does, with exit code 1, so that every port and route closes.
  // Its text is shown with each host, address and path hidden, as every text that a route may give.
  let failed = false;
  const onFatal = (err) => {
    failed = true;
    requestStop(`error: ${hideRoute(err instanceof Error ? err.message : err)}`);
  };
  const onError = (name) => () => {
    alive[name] = false;
    requestStop('output closed');
  };
  const handlers = [
    ['SIGINT', onSigint], ['SIGTERM', onSigterm], ['SIGHUP', onSighup], ['uncaughtException', onFatal], ['unhandledRejection', onFatal],
  ];
  const streamHandlers = [['stdout', onError('stdout')], ['stderr', onError('stderr')]];
  for (const [name, handler] of handlers) proc.on(name, handler);
  for (const [name, handler] of streamHandlers) proc[name].on('error', handler);
  const runs = [];
  let healthTimer = null;
  const names = chosen.flatMap(({ project, forwards }) => chosenNames(project, selectionOf(forwards)));
  // portforward has no -v: with verbose its DOWN and UP lines keep their text, which is the only place that says why.
  const printers = new Map(chosen.map(({ project }) => {
    const printer = makeLogPrinter({ format: DEFAULT_FORMAT, project, several, verbose: true });
    printer.setNames(names);
    return [project, printer];
  }));
  // A line of a port: a row of the table while it runs, else a log line of its project.
  const show = (project, entry) => {
    const full = { ts: new Date().toISOString(), ...entry };
    const shape = logOptionsFor(proc.stderr, env);
    const line = table.running && TABLE_EVENTS.has(full.event)
      ? table.row(full, { project, ...shape })
      : printers.get(project).line(full, shape);
    if (line !== null) say(line);
  };
  const closeAll = () => Promise.all(runs.map((run) => run.close()));
  // One terminal for the run: no secret is asked here, only the passphrase of the store and the other questions of an
  // ssh that logs in with a saved password.
  const terminal = host.terminal ?? makeTerminal({ input: proc.stdin, output: proc.stderr, signals: proc });
  onStop.push(() => terminal.stop());
  try {
    // What a killed run left is closed with the environment without the credential variables of any inventory file.
    const reapEnv = withoutVariables(env, everyCredential(withProject(env, chosen[0].project)));
    for (const line of await endLeftovers(reapEnv, proc.pid)) say(line);
    for (const line of await reapDoctorFolders(reapEnv, proc.pid)) say(line);
    // The store, read only, by the environment without any credential variable, as for the reap.
    const vault = host.vault ?? vaultAccess({ env: reapEnv, terminal });
    table = makeStartTable({ targets: names, projects: chosen.map(({ project }) => project), several });
    for (const one of chosen) {
      const run = projectRun(one, env, {
        pid: proc.pid, signal: stop.signal, show, terminal, vault, say: (text) => say(`${label(one.project)}${text}`),
      });
      runs.push(run);
      try {
        checkRouteSockets(run.routes, run.masters);
      } catch (err) {
        say(`${label(one.project)}${err.message}`);
        return 1;
      }
      try {
        await run.openHelper(host.openAskpass);
      } catch (err) {
        say(`${label(one.project)}the ssh helper could not start: ${err.message}`);
        return 1;
      }
    }
    const header = table.header(logOptionsFor(proc.stderr, env));
    if (header !== null) say(header);
    for (const run of runs) {
      if (stopping) break;
      await run.owners.openAll(() => stopping);
    }
    if (!stopping) {
      // The project that finishes last writes the summary: every project finishes at once.
      await Promise.all(runs.map((run) => table.finish(run.project, (text) => write('stderr', text))));
      if (runs.every((run) => run.owners.count() === 0)) {
        say(NOTHING_OPENED);
        return 1;
      }
      write('stdout', `${LEAVE_RUNNING}\n`);
      // The health rounds, one after the other: a port whose route stops answering is DOWN, and UP once it answers again.
      const every = healthEvery(env);
      const round = async () => {
        for (const run of runs) await run.owners.check();
        if (!stopping) healthTimer = setTimeout(round, every);
      };
      healthTimer = setTimeout(round, every);
      await stopped;
    }
    // The lines of the end belong to the whole run, not to one project.
    const printer = makeLogPrinter({ format: DEFAULT_FORMAT, project: null, verbose: true });
    printer.setNames(names);
    const shape = logOptionsFor(proc.stderr, env);
    say(printer.line({ ts: new Date().toISOString(), event: 'session_closing', message: closeReason }, shape));
    await closeAll();
    const count = runs.reduce((sum, run) => sum + run.owners.count(), 0);
    say(printer.line({ ts: new Date().toISOString(), event: 'session_end', message: `${count} ${count === 1 ? 'port' : 'ports'} closed` }, shape));
    return failed ? 1 : 0;
  } finally {
    clearTimeout(healthTimer);
    table?.close();
    await closeAll();
    for (const [name, handler] of handlers) proc.off(name, handler);
    for (const [name, handler] of streamHandlers) proc[name].off('error', handler);
  }
}
