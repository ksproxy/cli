import path from 'node:path';
import readline from 'node:readline';
import { appendAudit } from './audit.js';
import {
  countText, exposeProblem, exposedOf, parseExpose,
} from './expose.js';
import { KINDS } from './kinds/index.js';
import {
  LISTEN, WARN_MS, checkListen, terminalLines,
} from './listener-lines.js';
import { startListener } from './listen.js';
import {
  PROJECT_DEFAULT, auditLogPath, ensureDir, inventoryPath, logDir, withProject,
} from './paths.js';
import { everyCredential, projectNames } from './projects.js';
import { loadProject, runningSession, servedEnvs } from './start-many.js';
import { withoutVariables } from './start.js';
import { sanitizeForTerminal } from './text.js';

// ksproxy expose: it serves targets of the running starts to the network (src/listen.js). It opens no target and asks
// for no password: as ksproxy mcp, it hands each call to the session that runs, and it takes the calls from the
// network. Its own texts are here, in one place.

export const TEXTS = Object.freeze({
  needsListen: 'expose needs --listen HOST:PORT',
  needsList: 'expose needs a list, such as default/ssh/dev, or --all',
  allAndList: '--all and a list cannot be given together',
  noInventory: 'no inventory \u2014 run: ksproxy init',
  nothing: 'no project has anything to open',
  counts: (name, text) => `${LISTEN}${name}: ${text}`,
  notRunning: (name) => `${LISTEN}${name} is not running: its calls are refused until you start it`,
  cannotListen: (message) => `${LISTEN}cannot listen: ${message}`,
  crash: (message) => `${LISTEN}error: ${message}`,
  // The two rows in the log of each project, which the terminal of its start shows.
  exposed: (count, bound) => `${count} on ${bound}`,
  unexposed: (bound) => `no longer exposed on ${bound}`,
});

const VALUE_FLAG = /^(--listen|--tls-cert|--tls-key)(?:=(.*))?$/;
const VALUE_NEEDS = { '--listen': 'HOST:PORT', '--tls-cert': 'a file', '--tls-key': 'a file' };

// The words of expose: { plan: { words, all, listen, newToken, tls } } or { error }. A word that does not start with a
// dash is part of the list.
export function parseExposeArgs(args) {
  const words = [];
  const listen = [];
  const files = { '--tls-cert': null, '--tls-key': null };
  let all = false;
  let newToken = false;
  for (let i = 0; i < args.length; i += 1) {
    const arg = args[i];
    const valued = VALUE_FLAG.exec(arg);
    if (arg === '--all') {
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
      if (value === undefined || value === '') return { error: `${flag} needs ${VALUE_NEEDS[flag]}` };
      if (flag === '--listen') listen.push(value);
      else if (files[flag] !== null) return { error: `${flag} given twice` };
      else files[flag] = value;
    } else if (arg.startsWith('-')) {
      return { error: `unknown option for expose: ${sanitizeForTerminal(arg)}` };
    } else {
      words.push(arg);
    }
  }
  const { '--tls-cert': cert, '--tls-key': key } = files;
  if ((cert === null) !== (key === null)) return { error: '--tls-cert and --tls-key go together' };
  return {
    plan: {
      words, all, listen, newToken, tls: cert === null ? null : { cert, key },
    },
  };
}

// What expose serves: { projects }, one of { project, inventory, only } for each project that has something exposed, or
// { error }. entries null is --all: every project that has an inventory, but those without any target.
function exposedProjects(entries, env) {
  const found = projectNames(env);
  if (found.problem !== null) return { error: found.problem };
  if (found.names.length === 0) return { error: TEXTS.noInventory };
  // A named project that has no inventory file is left to exposeProblem, which says that there is no such project.
  const wanted = entries === null ? found.names : found.names.filter((name) => entries.some((entry) => entry.project === name));
  const inventories = new Map();
  for (const project of wanted) {
    const { inventory, error } = loadProject(project, env);
    if (error !== undefined) return { error: `[${project ?? PROJECT_DEFAULT}] ${error}` };
    inventories.set(project, inventory);
  }
  const problem = entries === null ? null : exposeProblem(entries, inventories);
  if (problem !== null) return { error: sanitizeForTerminal(problem) };
  const projects = [...inventories]
    .filter(([, inventory]) => KINDS.some((kind) => inventory[kind.key].length > 0))
    .map(([project, inventory]) => ({ project, inventory, only: exposedOf(entries, project) }));
  return projects.length === 0 ? { error: TEXTS.nothing } : { projects };
}

// Runs ksproxy expose until a signal or a closed output, and gives the exit code. env is the root env, without a
// project; entries is what parseExpose gave, null for --all; plan is that of parseExposeArgs. host.process is the real
// process, host.now the clock of a test, and host.limits may name warnMs.
export async function exposeCommand(entries, plan, env, host) {
  const { process: proc } = host;
  const now = host.now ?? (() => new Date());
  const show = (text) => proc.stdout.write(`${text}\n`);
  const complain = (text) => proc.stderr.write(`${text}\n`);
  const refuse = (text) => {
    complain(text);
    return 1;
  };
  const chosen = exposedProjects(entries, env);
  if (chosen.error !== undefined) return refuse(chosen.error);
  const { projects } = chosen;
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
  // With --all the listener gets no only at all: its list of tools is then that of ksproxy mcp, whatever the inventory
  // file says by now, and a call reaches whatever the session holds.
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
        complain(`ksproxy: could not write audit log: ${err.message}`);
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
