import path from 'node:path';
import readline from 'node:readline';
import { appendAudit } from '../log/audit.js';
import {
  countText, exposeProblem, exposedOf, parseExpose, unknownKind,
} from '../server/expose.js';
import { KINDS, flaggedKinds } from '../kinds/index.js';
import { kindsOf } from '../kinds/own.js';
import {
  LISTEN, WARN_MS, checkListen, terminalLines,
} from '../server/listener-lines.js';
import { startListener } from '../server/listen.js';
import {
  PROJECT_DEFAULT, auditLogPath, ensureDir, logDir, withProject,
} from '../inventory/paths.js';
import { everyCredential, projectNames } from '../inventory/projects.js';
import { loadProject, runningSession, servedEnvs } from '../start/start-many.js';
import {
  chooseTargets, manyProjectsProblem, namesFlag, withoutVariables,
} from '../start/start.js';
import { sanitizeForTerminal } from './text.js';
import { sayText } from '../texts/say.js';

// ksproxy expose: it serves targets of the running starts to the network (src/server/listen.js). It opens no target and asks
// for no password: as ksproxy mcp, it hands each call to the session that runs, and it takes the calls from the
// network. TEXTS holds what a run says; the words come from src/texts/cli.js.

export const TEXTS = Object.freeze({
  needsListen: sayText('exposeNeedsListen'),
  needsWhat: sayText('exposeNeedsWhat'),
  listAndFlag: (flag) => sayText('exposeListAndFlag', { flag }),
  nothingSelected: sayText('nothingChosen'),
  noInventory: sayText('noInventory'),
  nothing: sayText('exposeNothingAnywhere'),
  counts: (name, text) => `${LISTEN}${name}: ${text}`,
  notRunning: (name) => sayText('exposeNotRunning', { listen: LISTEN, name }),
  cannotListen: (message) => sayText('exposeCannotListen', { listen: LISTEN, message }),
  crash: (message) => sayText('exposeCrash', { listen: LISTEN, message }),
  // The two rows in the log of each project, which the terminal of its start shows.
  exposed: (count, bound) => sayText('exposeOn', { count, bound }),
  unexposed: (bound) => sayText('exposeNoLonger', { bound }),
});

const VALUE_FLAG = /^(--listen|--tls-cert|--tls-key)(?:=(.*))?$/;
const VALUE_NEEDS = { '--listen': 'HOST:PORT', '--tls-cert': sayText('exposeFileValue'), '--tls-key': sayText('exposeFileValue') };

// The words of expose, but for --project and --all-projects, which takeProject of src/cli/cli.js read: { plan: { words, all,
// named, listen, newToken, tls } } or { error }. A word that does not start with a dash is part of the list. named holds
// the names of each kind flag of start that was given, by flag, or is null; count is the number of projects.
export function parseExposeArgs(args, count) {
  const flags = flaggedKinds().map((kind) => kind.flag);
  const named = {};
  const words = [];
  const listen = [];
  const files = { '--tls-cert': null, '--tls-key': null };
  let all = false;
  let newToken = false;
  for (let i = 0; i < args.length; i += 1) {
    const arg = args[i];
    const valued = VALUE_FLAG.exec(arg);
    const read = namesFlag(args, i, flags);
    if (read !== null) {
      if (read.error !== undefined) return read;
      named[read.key] = [...(named[read.key] ?? []), ...read.names];
      i = read.at;
    } else if (arg === '--all') {
      all = true;
    } else if (arg === '--new-token') {
      newToken = true;
    } else if (valued) {
      const [, flag] = valued;
      let value = valued[2];
      if (value === undefined) {
        i += 1;
        value = args[i];
      }
      if (value === undefined || value === '') return { error: sayText('needsValue', { flag, what: VALUE_NEEDS[flag] }) };
      if (flag === '--listen') listen.push(value);
      else if (files[flag] !== null) return { error: sayText('givenTwice', { flag }) };
      else files[flag] = value;
    } else if (arg.startsWith('-')) {
      return { error: sayText('unknownOptionFor', { command: 'expose', option: sanitizeForTerminal(arg) }) };
    } else {
      words.push(arg);
    }
  }
  const many = manyProjectsProblem(named, flags, count);
  if (many !== null) return { error: many };
  const { '--tls-cert': cert, '--tls-key': key } = files;
  if ((cert === null) !== (key === null)) return { error: sayText('exposeTlsTogether') };
  return {
    plan: {
      words, all, named: Object.keys(named).length > 0 ? named : null, listen, newToken, tls: cert === null ? null : { cert, key },
    },
  };
}

const hasTargets = (inventory) => kindsOf(inventory).some((kind) => inventory[kind.key].length > 0);

// The entries that the flags stand for, those of a list that says the same: each whole project with --all, else the targets
// that the kind flags name in the one project, found as start finds them. { entries } or { error }. With --all and several
// projects, those without a target are left out, unless that leaves none: start takes one with only ports of the owner.
async function flagEntries(projects, plan, inventories) {
  const words = [];
  const withTargets = projects.filter((project) => hasTargets(inventories.get(project)));
  for (const project of plan.all && withTargets.length > 0 ? withTargets : projects) {
    const shown = project ?? PROJECT_DEFAULT;
    if (plan.all) {
      words.push(shown);
      continue;
    }
    const picked = await chooseTargets(inventories.get(project), plan.named);
    if (picked.error !== undefined) return { error: sanitizeForTerminal(picked.error) };
    words.push(...KINDS.flatMap(({ key }) => picked.selection[key].map(({ name }) => `${shown}/${key}/${name}`)));
  }
  return words.length === 0 ? { error: TEXTS.nothingSelected } : parseExpose(words);
}

// What expose serves: { entries, projects }, projects one of { project, inventory, only } for each project that has
// something exposed, or { error }, with usage true for a word that is no kind of target, which the usage is shown for. choice is { entries } of a list, entries null for --all-projects --all, every project
// that has an inventory but those without any target; or { projects } of the flags, which plan has.
async function exposedProjects(choice, plan, env) {
  const found = projectNames(env);
  if (found.problem !== null) return { error: found.problem };
  const flags = choice.projects !== undefined;
  if (!flags && found.names.length === 0) return { error: TEXTS.noInventory };
  let { entries } = choice;
  // A project of the flags that has no inventory file is loaded too: the load says so, as start does. One that a list
  // names is left to exposeProblem, which says that there is no such project.
  let wanted = choice.projects;
  if (!flags) {
    wanted = entries === null ? found.names : found.names.filter((name) => entries.some((entry) => entry.project === name));
  }
  const inventories = new Map();
  for (const project of wanted) {
    const { inventory, error } = loadProject(project, env);
    if (error !== undefined) {
      const label = flags && !found.names.includes(project) ? '' : `[${project ?? PROJECT_DEFAULT}] `;
      return { error: `${label}${error}` };
    }
    inventories.set(project, inventory);
  }
  if (flags) {
    const made = await flagEntries(wanted, plan, inventories);
    if (made.error !== undefined) return made;
    entries = made.entries;
  }
  const word = entries === null ? null : unknownKind(entries, inventories);
  if (word !== null) return { error: sanitizeForTerminal(word), usage: true };
  const problem = entries === null ? null : exposeProblem(entries, inventories);
  if (problem !== null) return { error: sanitizeForTerminal(problem) };
  const projects = [...inventories]
    .filter(([, inventory]) => hasTargets(inventory))
    .map(([project, inventory]) => ({ project, inventory, only: exposedOf(entries, project) }));
  return projects.length === 0 ? { error: TEXTS.nothing } : { entries, projects };
}

// Runs ksproxy expose until a signal or a closed output, and gives the exit code. env is the root env, without a
// project; choice is what exposedProjects takes; plan is that of parseExposeArgs. host.process is the real process,
// host.now the clock of a test, host.limits may name warnMs, and host.usage(message) prints the usage and gives 2.
export async function exposeCommand(choice, plan, env, host) {
  const { process: proc } = host;
  const now = host.now ?? (() => new Date());
  const show = (text) => proc.stdout.write(`${text}\n`);
  const complain = (text) => proc.stderr.write(`${text}\n`);
  const refuse = (text) => {
    complain(text);
    return 1;
  };
  const usage = host.usage ?? ((message) => {
    complain(message);
    return 2;
  });
  const chosen = await exposedProjects(choice, plan, env);
  if (chosen.error !== undefined) return chosen.usage === true ? usage(chosen.error) : refuse(chosen.error);
  const { entries, projects } = chosen;
  // Only a stdout that is a terminal shows a new token.
  const terminal = proc.stdout.isTTY === true;
  const listening = checkListen(plan, env, now, terminal);
  if (listening.error !== undefined) return refuse(listening.error);

  // Each project is served with the env less every credential variable of every inventory: a session holds its own.
  const served = servedEnvs(projects.map(({ project }) => project), projects.map(({ inventory }) => inventory),
    withoutVariables(env, everyCredential(env)));
  // The key file is kept from every target while expose runs, for every caller: listen.json names it.
  const keyFile = plan.tls === null ? null : path.resolve(plan.tls.key);
  const said = terminalLines({
    env,
    now,
    terminal,
    scheme: listening.tls === null ? 'http' : 'https',
    projects: projects.map(({ project }) => project),
    show,
    complain,
  });
  const counted = projects.map(({ project, inventory, only }) => ({
    project, inventory, targets: countText(only, inventory),
  }));
  // With --all-projects --all the listener gets no only at all: its list of tools is then that of ksproxy mcp,
  // whatever the inventory file says by now, and a call reaches whatever the session holds.
  const filterOf = (only) => (entries === null ? undefined : only);

  const { promise: over, resolve: end } = Promise.withResolvers();
  // An event or a warning that cannot be written ends expose, as a closed output does.
  const write = (fn) => (...args) => {
    try {
      fn(...args);
    } catch {
      end(1);
    }
  };
  const onSignal = () => end(0);
  const onCrash = (err) => {
    write(complain)(TEXTS.crash(sanitizeForTerminal(err?.message ?? err)));
    end(1);
  };
  const onGone = () => end(1);
  const handlers = [
    ...['SIGINT', 'SIGTERM', 'SIGHUP'].map((name) => [proc, name, onSignal]),
    ...['uncaughtException', 'unhandledRejection'].map((name) => [proc, name, onCrash]),
    ...[proc.stdout, proc.stderr].map((stream) => [stream, 'error', onGone]),
  ];
  for (const [emitter, name, handler] of handlers) emitter.on(name, handler);

  // A row in the log of each project that is exposed.
  const rows = (event, message) => {
    for (const { project, targets } of counted) {
      const own = withProject(env, project);
      try {
        ensureDir(logDir(own));
        appendAudit(auditLogPath(own), { event, message: message(targets.split(':')[0]) });
      } catch (err) {
        complain(sayText('auditNotWritten', { message: err.message }));
      }
    }
  };

  let listener = null;
  let typed = null;
  let timer = null;
  let bound = null;
  try {
    try {
      listener = await startListener({
        addresses: listening.addresses,
        tls: listening.tls,
        projects: new Map(projects.map(({ project, only }) => [project, { env: served.get(project), only: filterOf(only) }])),
        counts: counted.map(({ project, targets }) => ({ project: project ?? PROJECT_DEFAULT, targets })),
        keyFile,
        env,
        onEvent: write(said.onEvent),
        now,
      });
    } catch (err) {
      return refuse(TEXTS.cannotListen(err.message));
    }
    said.listening(listener.bound);
    for (const { project, targets } of counted) show(TEXTS.counts(project ?? PROJECT_DEFAULT, targets));
    for (const { project } of counted) {
      if (runningSession(project, env) === null) show(TEXTS.notRunning(project ?? PROJECT_DEFAULT));
    }
    // The token is read, and a new one made, only once this listener runs: an expose whose listener is refused never
    // touches the token of the one that runs.
    try {
      if (!said.token(listener.bound, plan.newToken)) return refuse(`${LISTEN}${said.NO_TERMINAL}`);
    } catch (err) {
      return refuse(TEXTS.cannotListen(err.message));
    }
    bound = listener.bound.join(', ');
    rows('session_exposed', (count) => TEXTS.exposed(count, bound));
    timer = said.watchExpiry(host.limits?.warnMs ?? WARN_MS);
    if (proc.stdin.isTTY) {
      typed = readline.createInterface({ input: proc.stdin, terminal: false });
      typed.on('line', write(said.typed(listener.bound)));
    }
    return await over;
  } finally {
    typed?.close();
    clearInterval(timer);
    await listener?.close();
    if (bound !== null) rows('session_unexposed', () => TEXTS.unexposed(bound));
    for (const [emitter, name, handler] of handlers) emitter.off(name, handler);
  }
}
