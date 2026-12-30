import fs from 'node:fs';
import path from 'node:path';
import {
  logOptionsFor, rotatedLogs, sanitizeForTerminal,
} from '../log/audit.js';
import { absolutePath, checkSecretVariable, targetWarnings } from '../inventory/checks.js';
import { ADD_AGENTS, agentCommand, mcpConfig } from './agent-md.js';
import { parseExpose } from '../server/expose.js';
import { TEXTS as EXPOSE_TEXTS, exposeCommand, parseExposeArgs } from './expose-cli.js';
import { doctor } from './doctor.js';
import { checkAccess, unwritableText } from '../inventory/inventory-access.js';
import {
  InventoryError, loadInventory, sampleInventory, tunnelRoute,
} from '../inventory/inventory.js';
import {
  FORWARD_KEY, SECTION_KEY, forwardWarnings, forwardsOf,
} from '../ports/portforward.js';
import {
  KINDS, cliName, flaggedKinds, kindByCliName, kindByKey,
} from '../kinds/index.js';
import { kindsOf, kindsOfSession } from '../kinds/own.js';
import { REFUSED_REASONS } from '../kinds/mcp/index.js';
import { listenerLines } from '../server/listen-status.js';
import { lastCallSummary, lineSubjects, logRows } from '../log/log-read.js';
import { DEFAULT_FORMAT, makeLogPrinter, parseLogFormat } from '../log/log-format.js';
import { ruleLookup } from '../rules/rules-history.js';
import { serve, SERVER_INFO } from '../server/mcp.js';
import { serveAll } from '../server/mcp-all.js';
import { parsePortforwardArgs, portforwardCommand } from './portforward-cli.js';
import { reconnectCommand } from './reconnect-cli.js';
import { secretsCommand } from '../secrets/secrets-cli.js';
import {
  PROJECT_DEFAULT, PROJECT_RE, PROJECT_RULE, auditLogPath, ensureDir, initCommand, inventoryPath, logDir, projectOf,
  projectsDir, rootStateDir, startCommand, withProject, writeFileAtomic,
} from '../inventory/paths.js';
import {
  everyCredential, everySecretFile, liveSessions, otherInventories, projectFileNames, projectNames, usedPorts,
} from '../inventory/projects.js';
import {
  BIN_PATH, manyProjectsProblem, namesFlag, start, withoutVariables,
} from '../start/start.js';
import { startMany } from '../start/start-many.js';
import { routeMasterStderr } from '../kinds/ssh/master.js';
import { makeScreen } from '../start/screen/index.js';
import { installIcons } from '../start/screen/install-icons.js';
import { makeTerminal } from './terminal.js';
import { validate } from './validate.js';
import { vaultAccess } from '../secrets/vault-access.js';
import {
  revokeToken, tokenLines, tokenPath, tokenState,
} from '../server/token.js';
import { reviewRoute, targetState } from '../server/tools.js';
import { sayText } from '../texts/say.js';

export const WEB_NEEDS_TERMINAL = sayText('viewNeedsTerminal');
const START_INDENT = '        ';
const USAGE_WIDTH = 78;
const PROJECT_USAGE = sayText('usageProject');
// The last item of the start lines: the extra CA files, which doctor takes as start ... too.
const EXTRA_CA_USAGE = `${sayText('usageExtraCa')}...`;
const ALL_PROJECTS = '--all-projects';
const INTERACTIVE_NEEDS_TERMINAL = sayText('interactiveNeedsTerminal');
// The commands that take a list of projects and --all-projects, as start does.
const START_LIKE = ['start', 'doctor', 'portforward'];
const NAMES_OF_ONE = sayText('namesOfOne');
const ALL_AND_ONE = sayText('allAndProject', { flag: ALL_PROJECTS });

// The start line of the usage, from the list of kinds: the flag of each kind that is not brokered, then --all and
// --verbose, then the flags of the brokered kinds and --portforward, --project and --extra-ca-file on lines of their
// own, wrapped at USAGE_WIDTH. A kind without a flag shows none.
function startUsage() {
  const shown = flaggedKinds().map((kind, i) => ({ brokered: kind.brokered === true, text: `[--${kind.flag} ${i % 2 === 0 ? 'a,b' : 'x,y'}]` }));
  const first = shown.filter((s) => !s.brokered).map((s) => s.text);
  const lines = [['  start', ...first, '[--all]', '[-v|--verbose]', '[--view]'].join(' ')];
  let line = '';
  for (const text of ['[-i|--interactive]', ...shown.filter((s) => s.brokered).map((s) => s.text), `[--${FORWARD_KEY} a,b]`, PROJECT_USAGE, EXTRA_CA_USAGE]) {
    if (line !== '' && START_INDENT.length + line.length + 1 + text.length > USAGE_WIDTH) {
      lines.push(START_INDENT + line);
      line = '';
    }
    line = line === '' ? text : `${line} ${text}`;
  }
  if (line !== '') lines.push(START_INDENT + line);
  return lines.join('\n');
}

// The kind names check takes, from the list of kinds: <ssh|kube|local|...>, the key of a kind without a flag.
const checkKinds = () => `<${KINDS.map(cliName).join('|')}>`;

// The page of ksproxy --help, from src/texts/help.js, with the parts that come from the list of kinds.
const usage = () => sayText('usage', {
  start: startUsage(), checkKinds: checkKinds(), pattern: ['time', 'status', 'name', 'command'].map((field) => `{${field}}`).join(' '),
});

function makeContext(proc) {
  return {
    proc,
    out: (text) => proc.stdout.write(`${text}\n`),
    err: (text) => proc.stderr.write(`${text}\n`),
  };
}

function usageError(ctx, message) {
  ctx.err(message);
  ctx.proc.stderr.write(usage());
  return 2;
}

// usageError of ctx, for a command that finds a usage mistake only once its files are read.
const usageFor = (ctx) => (message) => usageError(ctx, message);

// The first of projects/default.json in the config folder and p/default in the root state folder that exists, or null.
function oldDefaultProject(env) {
  return [path.join(projectsDir(env), `${PROJECT_DEFAULT}.json`), path.join(rootStateDir(env), 'p', PROJECT_DEFAULT)]
    .find((file) => fs.existsSync(file)) ?? null;
}

// Why the default cannot be used while an old project of that name is still there, or null.
function oldDefaultRefusal(env) {
  const old = oldDefaultProject(env);
  return old === null ? null : sayText('oldDefault', { path: old });
}

// --project NAME or --project=NAME, once. With beforeKind (check) only the words before the first word that does not
// start with a dash are looked at: the words after the kind are the command being checked. The name default is the
// default inventory, as no flag is, for every command, unless an old project of that name is still there: with env,
// a given default is then refused. With list (start) the value may be a comma-separated list of names, none twice, and
// projects gives them in order; any other command refuses a list. With named (list) the result also says whether the
// flag was given, so that no flag and default, which both give null, can be told apart.
// --all-projects, once and never with --project, is taken only with allProjects: the result then has allProjects true,
// no project, and the other words in rest. Without allProjects the flag is refused.
export function takeProject(args, {
  beforeKind = false, list = false, env = null, named = false, allProjects = false,
} = {}) {
  let projects = [null];
  let given = false;
  let every = false;
  const rest = [];
  let open = true;
  for (let i = 0; i < args.length; i += 1) {
    const arg = args[i];
    if (beforeKind && !arg.startsWith('-')) open = false;
    if (open && arg === ALL_PROJECTS) {
      if (!allProjects) return { error: sayText('allOnlyWith', { flag: ALL_PROJECTS }) };
      if (every) return { error: sayText('givenTwice', { flag: ALL_PROJECTS }) };
      if (given) return { error: ALL_AND_ONE };
      every = true;
      continue;
    }
    if (!open || (arg !== '--project' && !arg.startsWith('--project='))) {
      rest.push(arg);
      continue;
    }
    if (every) return { error: ALL_AND_ONE };
    if (given) return { error: sayText('givenTwice', { flag: '--project' }) };
    const value = arg === '--project' ? args[i + 1] : arg.slice('--project='.length);
    if (arg === '--project') i += 1;
    if (value === undefined || value === '') return { error: sayText('projectNeedsName') };
    const names = value.split(',');
    if (names.length > 1 && !list) return { error: sayText('listOnlyWith') };
    if (!names.every((name) => PROJECT_RE.test(name))) return { error: PROJECT_RULE };
    const twice = names.find((name, at) => names.indexOf(name) !== at);
    if (twice !== undefined) return { error: sayText('projectTwice', { name: twice }) };
    const old = names.includes(PROJECT_DEFAULT) && env !== null ? oldDefaultRefusal(env) : null;
    if (old !== null) return { error: old };
    given = true;
    projects = names.map((name) => (name === PROJECT_DEFAULT ? null : name));
  }
  if (every) {
    return {
      allProjects: true, project: null, projects: [], rest,
    };
  }
  const taken = list ? { project: projects[0], projects, rest } : { project: projects[0], rest };
  return named ? { ...taken, named: given } : taken;
}

// The start options that take a value: --extra-ca-file, given once per file, and --log-format, given once, which doctor
// does not take. VALUE_NEEDS says what each needs when its value is missing or empty.
const VALUE_FLAG = /^(--extra-ca-file|--log-format)(?:=(.*))?$/;
const LOG_FORMAT_FLAG = /^--log-format(?:=(.*))?$/;
const VALUE_NEEDS = { '--extra-ca-file': sayText('aPath'), '--log-format': sayText('aPatternOrJson') };

// The options that start and doctor had for the listener.
const LISTENER_FLAG = /^(--listen|--new-token|--tls-cert|--tls-key)(?:=|$)/;

// The flags with which expose serves every target of the projects that start or doctor serve, those of taken, as
// takeProject gave them.
function exposeAllFlags(taken) {
  if (taken.allProjects) return sayText('exposeEverything', { flag: ALL_PROJECTS });
  if (taken.projects.length === 1 && taken.projects[0] === null) return '--all';
  return sayText('exposeProjects', { names: taken.projects.map((project) => project ?? PROJECT_DEFAULT).join(',') });
}

// Why start or doctor does not take the options of the listener in given, in the order of the line, and what to run for
// them. It names the first, and the line to run has every one, so that who copies it does not go from https to http. It
// serves the projects that start served and no other: those of taken, as takeProject gave them.
function movedText(command, given, taken) {
  const tls = given.includes('--tls-cert') || given.includes('--tls-key') ? sayText('listenerTls') : '';
  const token = given.includes('--new-token') ? ' --new-token' : '';
  const other = command === 'start' ? 'it' : sayText('besideStart');
  return sayText('listenerMoved', {
    command, flag: given[0], other, targets: exposeAllFlags(taken), options: `${tls}${token}`,
  });
}

// One value of --extra-ca-file as checkExtraCaFiles of the inventory gives an entry: { written, path }, written the
// value as given, path absolute and normalised; or { error } when it is neither absolute nor after ~/.
function extraCaFile(written) {
  try {
    return { written, path: path.resolve(absolutePath(written, '--extra-ca-file')) };
  } catch (err) {
    return { error: err.message };
  }
}

// Puts the format that parseLogFormat reads from the value of --log-format into options.logFormat: null when it did, or
// the error: the flag given twice, or a pattern that parseLogFormat refuses.
function setLogFormat(options, value) {
  if (options.logFormat !== undefined) return { error: sayText('givenTwice', { flag: '--log-format' }) };
  const read = parseLogFormat(value);
  if (read.error !== undefined) return read;
  options.logFormat = read.format;
  return null;
}

// The arguments of start: options, the object start takes as before. count is the number of projects: a kind flag names
// targets of one. An option that start had for the listener gives { moved }, every such option from there on, for
// movedText.
// command is start or doctor: doctor takes the same arguments, and a word that does not start with a dash is a target
// name for it, kept in names; start refuses such a word as before. Only the kinds that have a flag give an option, and
// --portforward, which names ports of the owner, read as their flags are; doctor checks no port of the owner, so it
// takes no --portforward.
// --log-format puts the format that parseLogFormat reads into options.logFormat, only when given: a pattern that it
// refuses is an error here, before anything opens.
function parseStartArgs(args, count, command = 'start') {
  const flags = [...flaggedKinds().map((kind) => kind.flag), ...(command === 'start' ? [FORWARD_KEY] : [])];
  const options = {
    ...Object.fromEntries(flags.map((flag) => [flag, null])), all: false, verbose: false,
  };
  const plain = [];
  const extraCaFiles = [];
  for (let i = 0; i < args.length; i += 1) {
    const arg = args[i];
    if (arg === '--all') {
      options.all = true;
      continue;
    }
    if (arg === '-v' || arg === '--verbose') {
      options.verbose = true;
      continue;
    }
    if (arg === '--view' && command === 'start') {
      options.web = true;
      continue;
    }
    if ((arg === '--interactive' || arg === '-i') && command === 'start') {
      options.interactive = true;
      continue;
    }
    // Nothing more of the line is read but its other options of the listener.
    if (LISTENER_FLAG.test(arg)) return { moved: args.slice(i).flatMap((word) => LISTENER_FLAG.exec(word)?.[1] ?? []) };
    const valued = VALUE_FLAG.exec(arg);
    if (valued) {
      const [, flag] = valued;
      if (flag === '--log-format' && command === 'doctor') return { error: sayText('unknownOptionFor', { command, option: arg }) };
      let value = valued[2];
      if (value === undefined) {
        i += 1;
        value = args[i];
      }
      if (value === undefined || value === '') return { error: sayText('needsValue', { flag, what: VALUE_NEEDS[flag] }) };
      if (flag === '--extra-ca-file') {
        const entry = extraCaFile(value);
        if (entry.error !== undefined) return entry;
        extraCaFiles.push(entry);
      } else {
        const refused = setLogFormat(options, value);
        if (refused !== null) return refused;
      }
      continue;
    }
    const read = namesFlag(args, i, flags);
    if (read === null && command === 'doctor' && !arg.startsWith('-')) {
      plain.push(arg);
      continue;
    }
    if (read === null) return { error: sayText('unknownOptionFor', { command, option: arg }) };
    if (read.error !== undefined) return read;
    options[read.key] = [...(options[read.key] ?? []), ...read.names];
    i = read.at;
  }
  if (options.interactive === true && options.logFormat !== undefined) return { error: sayText('interactiveWithFormat') };
  const many = manyProjectsProblem(options, flags, count);
  if (many !== null) return { error: many };
  if (count > 1 && plain.length > 0) return { error: NAMES_OF_ONE };
  return { options, names: plain, extraCaFiles };
}

// The projects of start and doctor, from what takeProject gave: { projects }, or with --all-projects
// { projects, everyProject: true }, the default when inventory.json exists and then every project file by name, read
// now, once. { code } is the exit code once it said why there are none: no inventory file, a folder projects/ that
// cannot be read, or an old project named default while the default is one of them, which is a usage error as it is for
// --project default.
function projectsOf(taken, env, ctx) {
  if (!taken.allProjects) return { projects: taken.projects };
  const { names, problem } = projectNames(env);
  if (problem !== null || names.length === 0) {
    ctx.err(problem ?? NO_INVENTORY);
    return { code: 1 };
  }
  const old = names.includes(null) ? oldDefaultRefusal(env) : null;
  return old === null ? { projects: names, everyProject: true } : { code: usageError(ctx, old) };
}

// The number of projects for parseStartArgs: --all-projects counts as several, also when it finds one.
const projectCount = (taken) => (taken.allProjects ? Infinity : taken.projects.length);

// The arguments of log. --log-format json is --json: it sets options.json and leaves no format; any other pattern is
// options.logFormat. Both flags together are an error, in either order.
function parseLogArgs(args) {
  const options = { count: 50, denied: false, json: false };
  for (let i = 0; i < args.length; i += 1) {
    const arg = args[i];
    const valued = LOG_FORMAT_FLAG.exec(arg);
    if (valued) {
      let value = valued[1];
      if (value === undefined) {
        i += 1;
        value = args[i];
      }
      if (value === undefined || value === '') return { error: sayText('needsValue', { flag: '--log-format', what: VALUE_NEEDS['--log-format'] }) };
      const refused = setLogFormat(options, value);
      if (refused !== null) return refused;
    } else if (arg === '--denied') {
      options.denied = true;
    } else if (arg === '--json') {
      options.json = true;
    } else if (arg === '--from') {
      i += 1;
      if (args[i] === undefined) return { error: sayText('fromNeedsAddress') };
      options.from = args[i];
    } else if (arg === '-n') {
      i += 1;
      const value = args[i];
      if (value === undefined || !/^\d+$/.test(value)) return { error: sayText('countNeedsNumber') };
      const count = Number(value);
      if (count < 1 || count > 5000) return { error: sayText('countNeedsNumber') };
      options.count = count;
    } else {
      return { error: sayText('unknownOptionFor', { command: 'log', option: arg }) };
    }
  }
  if (options.json && options.logFormat !== undefined) return { error: sayText('jsonWithFormat') };
  if (options.logFormat?.json === true) {
    options.json = true;
    delete options.logFormat;
  }
  return { options };
}

// The rows are chosen first (the newest files are read only while -n needs more), then the width of the name column
// is set from the targets of the rows that are shown, then the lines are built.
function showLog(options, env, { proc, out }) {
  const file = auditLogPath(env);
  const older = rotatedLogs(logDir(env));
  if (!fs.existsSync(file) && older.length === 0) {
    out(sayText('noLogYet'));
    return 0;
  }
  const project = projectOf(env);
  const printer = makeLogPrinter({
    format: options.logFormat ?? DEFAULT_FORMAT, project, verbose: true, ruleText: ruleLookup(env),
  });
  // The files are read newest first, so the end of a call is read before its call_start in an older file.
  const ended = new Set();
  let rows = logRows(file, options, printer, ended);
  for (const name of older) {
    if (rows.length >= options.count) break;
    rows = [...logRows(path.join(logDir(env), name), options, printer, ended), ...rows];
  }
  const shown = rows.slice(-options.count);
  printer.setNames(shown.map(({ entry }) => ({ project, target: entry.target })));
  const look = logOptionsFor(proc.stdout, env);
  // The id column of the call, on a terminal only, as start does.
  const showId = proc.stdout.isTTY === true && env.TERM !== 'dumb';
  // The newest entry first, as ksproxy log shows it; --json in the same order.
  for (const { entry, raw } of shown.reverse()) out(options.json ? sanitizeForTerminal(raw) : printer.line(entry, { ...look, showId }));
  return 0;
}

function init(env, { out, err }) {
  const file = inventoryPath(env);
  if (fs.existsSync(file)) {
    out(sayText('alreadyExists', { file }));
    return 0;
  }
  // The ports of the sample are ones that no other inventory file or live session uses.
  const taken = new Set(usedPorts(env).used.keys());
  try {
    // A folder that is there is left as it is: it may be root's, which the owner chose so that the inventory needs sudo
    // to change. One that init makes is private, and the file in it too.
    if (!fs.existsSync(path.dirname(file))) ensureDir(path.dirname(file));
    writeFileAtomic(file, `${JSON.stringify(sampleInventory(taken), null, 2)}\n`);
  } catch (e) {
    const text = unwritableText(file, e);
    if (text === null) throw e;
    err(text);
    return 1;
  }
  out(sayText('wrote', { file, command: startCommand(env) }));
  return 0;
}

// The state column: 6 characters wide, and a longer state (connecting, skipped) keeps one space after it.
const stateCell = (state) => (state.length > 6 ? `${state} ` : state.padEnd(6));

// The lines of one live session and whether each of its targets is up, or null when its file is malformed: a target
// whose state cannot be found, or whose state is not a text. Such a session is left out, as one that is not live. A
// selected target without a record is skipped: it has a line and does not change up.
async function sessionLines({ project, session, env }, stateOf) {
  const lines = [sayText('sessionLine', {
    project: project === null ? '' : sayText('sessionOfProject', { project }), pid: session.pid, time: session.startedAt,
  })];
  let up = true;
  try {
    const kinds = kindsOfSession(session);
    for (const { target, skipped } of lineSubjects(session)) {
      if (skipped !== undefined) {
        lines.push(`  ${stateCell('skipped')}${kindByKey(skipped.kind, kinds).label.padEnd(6)}${skipped.name}`);
        continue;
      }
      const state = await stateOf(target, env, kinds);
      if (typeof state !== 'string') return null;
      if (state !== 'up') up = false;
      const label = kindByKey(target.kind, kinds)?.label ?? '--';
      // A session that an older ksproxy started holds the old text of an ended browser login.
      const refused = state === 'down' && target.state === 'down'
        && (REFUSED_REASONS.includes(target.reason) || target.reason === 'the login ended: log in again');
      lines.push(`  ${stateCell(state)}${label.padEnd(6)}${target.name}${refused ? `: ${target.reason}` : ''}`);
    }
  } catch {
    return null;
  }
  const summary = lastCallSummary(env);
  if (summary !== null) lines.push(summary);
  return { lines, up };
}

async function status(env, { out }, stateOf) {
  const project = projectOf(env);
  const shown = [];
  for (const live of liveSessions(env)) {
    if (project !== null && live.project !== project) continue;
    const block = await sessionLines(live, stateOf);
    if (block !== null) shown.push(block);
  }
  if (shown.length === 0) {
    out(sayText('noSessionToShow', { command: startCommand(env) }));
    return 1;
  }
  for (const { lines } of shown) {
    for (const line of lines) out(line);
  }
  for (const line of listenerLines(env)) out(line);
  return shown.every((block) => block.up) ? 0 : 1;
}

const NO_INVENTORY = sayText('noInventory');

// The lines of one project: its name, then each kind that has targets (only, when it is not null, is the one kind to
// show) with the names of its targets, then, when no kind is asked for, its port forwards. A project without any target
// or port forward shows (no targets) when no kind is asked for, and no line when one is.
function projectLines(name, inventory, only) {
  const kinds = kindsOf(inventory).filter((kind) => (only === null || kind === only) && inventory[kind.key].length > 0);
  // The port forwards, without a kind word only: by name, and the description of one that has it. Never where it leads.
  const forwards = only === null ? forwardsOf(inventory) : [];
  if (kinds.length === 0 && forwards.length === 0) return only === null ? [sayText('listProject', { name }), sayText('listNoTargets')] : [];
  const described = (f) => (f.description === '' ? '' : ` - ${sanitizeForTerminal(f.description)}`);
  return [
    sayText('listProject', { name }),
    ...kinds.flatMap((kind) => [`  ${kind.key}`, ...inventory[kind.key].map((target) => `    ${target.name}`)]),
    ...(forwards.length === 0 ? [] : [`  ${SECTION_KEY}`, ...forwards.map((f) => `    ${f.name}${described(f)}`)]),
  ];
}

// ksproxy list: the targets that the inventory files define, by project and kind, read from the files alone. taken is
// what takeProject gave with named: the given project, or the default and every project file. Exit 1 when no file
// exists or a file or the folder cannot be read; 2 for a word that is no kind, a second word or an option.
function list(taken, env, ctx) {
  const { out, err } = ctx;
  const option = taken.rest.find((arg) => arg.startsWith('-'));
  if (option !== undefined) return usageError(ctx, sayText('unknownOption', { option }));
  if (taken.rest.length > 1) return usageError(ctx, sayText('listOneKind'));
  const [word] = taken.rest;
  // The key of a kind, or the word that check takes. A word that is no kind of ksproxy is looked up in each inventory
  // that loads, which may define it.
  const named = (kinds) => kindByKey(word, kinds) ?? kindByCliName(word, kinds);
  const only = word === undefined ? null : named(KINDS);
  let found = only !== undefined;
  const files = taken.named ? { names: [], problem: null } : projectFileNames(env);
  const sources = taken.named ? [taken.project] : [...(fs.existsSync(inventoryPath(env)) ? [null] : []), ...files.names];
  if (sources.length === 0 && files.problem === null) {
    if (!found) return usageError(ctx, sayText('unknownKindWord', { word }));
    err(NO_INVENTORY);
    return 1;
  }
  let failed = files.problem !== null;
  if (failed) err(files.problem);
  let shown = 0;
  for (const project of sources) {
    const own = withProject(env, project);
    try {
      const inventory = loadInventory(inventoryPath(own), initCommand(own));
      // A kind of this inventory, when the word is none of ksproxy: a project that does not have it shows nothing.
      const kind = only === undefined ? named(kindsOf(inventory)) : only;
      if (kind === undefined) continue;
      found = true;
      const lines = projectLines(project ?? PROJECT_DEFAULT, inventory, kind);
      for (const line of lines) out(line);
      if (lines.length > 0) shown += 1;
    } catch (e) {
      err(taken.named ? e.message : sayText('listProjectProblem', { name: project ?? PROJECT_DEFAULT, problem: e.message }));
      failed = true;
    }
  }
  if (!found && !failed) return usageError(ctx, sayText('unknownKindWord', { word }));
  if (only !== null && shown === 0 && !failed) out(sayText('listNoneOfKind', { kind: only?.key ?? word }));
  return failed ? 1 : 0;
}

function check(args, env, ctx) {
  const { out, err } = ctx;
  const [kindArg, name, ...rest] = args;
  // The flag of a kind, or the key of a kind without a flag. A word that is no kind of ksproxy is looked up in the
  // inventory, which may define it.
  const wrongKind = () => usageError(ctx, sayText('usageCheck', { project: PROJECT_USAGE, kinds: checkKinds() }));
  if (kindArg === undefined || name === undefined || rest.length === 0) return wrongKind();
  // With no inventory file, no word but a kind of ksproxy can be one.
  if (kindByCliName(kindArg) === undefined && !fs.existsSync(inventoryPath(env))) return wrongKind();
  // A target name never starts with a dash: the flag was written after the kind.
  if (name.startsWith('--project')) {
    return usageError(ctx, sayText('checkProjectFirst'));
  }
  let inventory;
  try {
    inventory = loadInventory(inventoryPath(env), initCommand(env));
  } catch (e) {
    if (e instanceof InventoryError) {
      err(e.message);
      return 2;
    }
    throw e;
  }
  const kindOfArg = kindByCliName(kindArg, kindsOf(inventory));
  if (kindOfArg === undefined) return wrongKind();
  const list = inventory[kindOfArg.key];
  const target = list.find((t) => t.name === name);
  if (!target) {
    err(sayText('unknownKindTarget', { kind: kindArg, name, known: list.map((t) => t.name).join(', ') || 'none' }));
    return 2;
  }
  const warnings = targetWarnings(kindOfArg, target);
  for (const warning of warnings) err(sayText('checkWarning', { kind: kindOfArg.key, name: target.name, warning }));
  for (const warning of forwardWarnings(inventory)) err(sayText('checkForwardWarning', { warning }));
  // The files of every inventory file, as start protects them, and the route of a target with a tunnel.
  const secret = kindOfArg.forCheck === undefined ? null : everySecretFile(inventory, otherInventories(env));
  const prepared = secret === null
    ? { target }
    : kindOfArg.forCheck(target, {
      env, secretFiles: secret.files, secretFilesProblem: secret.problem, route: tunnelRoute(inventory, kindOfArg.key, target.name),
    });
  if (prepared.refusal !== undefined) {
    out(sayText('checkDenied', { reason: prepared.refusal, note: '' }));
    return 1;
  }
  let input = kindOfArg.tool.detailIsArray ? rest : rest.join(' ');
  if (kindOfArg.checkInput !== undefined) input = kindOfArg.checkInput(rest);
  const decision = kindOfArg.decide(prepared.target, input, env);
  if (decision.allowed) {
    out(sayText('checkAllowed', { rule: decision.rule }));
    if (kindOfArg.checkExtra !== undefined) {
      for (const line of kindOfArg.checkExtra(target, decision)) out(line);
    }
    return 0;
  }
  // A kind of the inventory is not found by its key.
  const route = reviewRoute(kindOfArg.base === undefined ? kindOfArg.key : kindOfArg, decision, target.review !== undefined);
  if (route?.argv) {
    out(sayText('checkAsksReviewer', { reviewer: target.review.reviewer }));
    return 1;
  }
  out(sayText('checkDenied', { reason: decision.reason, note: route?.note ? `. ${route.note}` : '' }));
  return 1;
}

const NEW_TOKEN_HINT = sayText('tokenNewHint');

// What ksproxy token revoke prints for each result of revokeToken but unreadable.
const REVOKE_TEXTS = {
  none: sayText('tokenNone'),
  revoked: sayText('tokenRevoked', { hint: NEW_TOKEN_HINT }),
  already: sayText('tokenAlreadyRevoked', { hint: NEW_TOKEN_HINT }),
};

// ksproxy token and ksproxy token revoke. The token is the same for every project, so neither takes --project, and any
// other word is a usage error. The token itself is never printed: the file holds only its digest.
function token(args, env, ctx) {
  const revoke = args.length === 1 && args[0] === 'revoke';
  if (args.length > 0 && !revoke) {
    return usageError(ctx, sayText('usageToken'));
  }
  const { state, record } = revoke ? { state: revokeToken(env), record: null } : tokenState(env);
  if (state === 'unreadable') {
    ctx.err(sayText('tokenFileUnreadable', { file: tokenPath(env) }));
    return 1;
  }
  if (revoke) {
    ctx.out(REVOKE_TEXTS[state]);
  } else if (state === 'none') {
    ctx.out(sayText('tokenNotYet'));
  } else {
    for (const line of tokenLines(record)) ctx.out(line);
  }
  return 0;
}

// The name after set when it follows the rule of secret names, as a list of one; else, and for any other command, none.
// A word that breaks the rule is left in the environment: it ends as a usage error before the store is used, and it may
// be a variable that the store's folder is found by, such as KSPROXY_STATE_DIR.
function nameOfSet(args) {
  try {
    return args[0] === 'set' && args.length > 1 ? [checkSecretVariable(args[1], 'NAME')] : [];
  } catch {
    return [];
  }
}

// Whether the inventory files may not be used because others can change them: the refusal is said as start says it, and the
// command that asked ends with 1 before it runs anything. It reads every inventory file, as secrets and reconnect do to
// keep credential variables from the programs they run.
function unsafeInventories(env, { err }, host) {
  const access = checkAccess(projectNames(env).names, env, host.access);
  if (access.refusal === null) return false;
  for (const line of access.refusal) err(line);
  return true;
}

// ksproxy expose: the words are read, then what it needs is asked for, before any inventory is. --project and
// --all-projects are read as for start. What it serves is a list, or the flags of start for the projects they name.
async function expose(args, env, ctx, host) {
  const taken = takeProject(args, {
    list: true, env, allProjects: true,
  });
  if (taken.error) return usageError(ctx, taken.error);
  const parsed = parseExposeArgs(taken.rest, projectCount(taken));
  if (parsed.error !== undefined) return usageError(ctx, parsed.error);
  const { plan } = parsed;
  if (plan.listen.length === 0) {
    ctx.err(EXPOSE_TEXTS.needsListen);
    return 1;
  }
  if (!plan.all && plan.named === null && plan.words.length === 0) {
    ctx.err(EXPOSE_TEXTS.needsWhat);
    return 1;
  }
  const flags = ['--all', ALL_PROJECTS, '--project', ...flaggedKinds().map((kind) => `--${kind.flag}`)];
  const beside = plan.words.length > 0 ? args.map((arg) => arg.split('=')[0]).find((arg) => flags.includes(arg)) : undefined;
  if (beside !== undefined) return usageError(ctx, EXPOSE_TEXTS.listAndFlag(beside));
  let choice;
  if (plan.words.length > 0) choice = parseExpose(plan.words);
  else choice = taken.allProjects ? { entries: null } : { projects: taken.projects };
  if (choice.error !== undefined) return usageError(ctx, sanitizeForTerminal(choice.error));
  // As for start, a line that does not say default is not refused for an old project of that name: the flags then mean
  // inventory.json, and takeProject has refused --project default. A list that names default is refused, and
  // --all-projects when it serves the default.
  let hasDefault = false;
  if (choice.entries === null) hasDefault = projectNames(env).names.includes(null);
  else if (choice.projects === undefined) hasDefault = choice.entries.some((entry) => entry.project === null);
  const old = hasDefault ? oldDefaultRefusal(env) : null;
  if (old !== null) return usageError(ctx, old);
  const code = await exposeCommand(choice, plan, env, { ...host, process: ctx.proc, usage: usageFor(ctx) });
  // A program that a call did not leave in time would keep the process alive: what is still listed ends at the exit.
  ctx.proc.exit(code);
  return code;
}

export async function main(argv, env = process.env, host = {}) {
  const { process: proc = process } = host;
  const ctx = makeContext(proc);
  const [command, ...args] = argv;
  if (command === undefined || command === '--help' || command === '-h') {
    proc.stdout.write(usage());
    return 0;
  }
  if (command === '--version') {
    ctx.out(SERVER_INFO.version);
    return 0;
  }
  if (command === 'token') return token(args, withProject(env, null), ctx);
  if (command === 'expose') return expose(args, withProject(env, null), ctx, host);
  if (command === 'secrets') {
    const secretsEnv = withProject(env, null);
    if (unsafeInventories(secretsEnv, ctx, host)) return 1;
    const terminal = host.terminal ?? makeTerminal({ input: proc.stdin, output: proc.stderr, signals: proc });
    // The store, and the keychain program it runs, get no credential variable of any valid inventory file, and not the
    // variable that set names, when that is a secret name: it may be exported though no inventory names it yet.
    const vault = host.vault ?? vaultAccess({
      env: withoutVariables(secretsEnv, [...everyCredential(secretsEnv), ...nameOfSet(args)]), terminal,
    });
    return secretsCommand(args, { ...ctx, usage: usageFor(ctx) }, { terminal, vault, hints: proc.stdout.isTTY === true });
  }
  const taken = takeProject(args, {
    beforeKind: command === 'check',
    list: START_LIKE.includes(command),
    env,
    named: command === 'list' || command === 'reconnect',
    allProjects: START_LIKE.includes(command) || ['validate', 'mcp', 'mcp-template'].includes(command),
  });
  if (taken.error) return usageError(ctx, taken.error);
  const projectEnv = withProject(env, taken.project);
  switch (command) {
    case 'init':
      return init(projectEnv, ctx);
    case 'start': {
      const parsed = parseStartArgs(taken.rest, projectCount(taken));
      if (parsed.moved) {
        ctx.err(movedText(command, parsed.moved, taken));
        return 1;
      }
      if (parsed.error) return usageError(ctx, parsed.error);
      // The address of the page would stand in a file or in a service's log: --view wants a terminal on standard error.
      if (parsed.options.web === true && proc.stderr.isTTY !== true) {
        ctx.err(WEB_NEEDS_TERMINAL);
        return 1;
      }
      // The screen of --interactive needs a terminal on standard input and error: it is the one place that shows the rows.
      let screen = null;
      if (parsed.options.interactive === true) {
        if (proc.stdin.isTTY !== true || proc.stderr.isTTY !== true || env.TERM === 'dumb') return usageError(ctx, INTERACTIVE_NEEDS_TERMINAL);
        screen = makeScreen({
          process: proc,
          env,
          label: taken.allProjects || taken.projects.length > 1 ? sayText('allProjectsLabel') : (taken.projects[0] ?? PROJECT_DEFAULT),
          several: taken.allProjects === true || taken.projects.length > 1,
          serves: exposeAllFlags(taken),
          verbose: parsed.options.verbose,
          makeTerminal: (rows) => rows.guard(makeTerminal({ input: proc.stdin, output: proc.stderr, signals: proc })),
          // Only a start that goes on to show the screen installs the font: one that ends before writes nothing.
          beforeOpen: () => {
            const font = installIcons({ env, platform: host.platform ?? process.platform });
            if (font !== null) ctx.err(sayText('fontInstalled', { file: sanitizeForTerminal(font) }));
          },
        });
      }
      const withScreen = screen === null ? host : { ...host, screen, rows: screen.rows, terminal: screen.terminal };
      if (screen !== null) routeMasterStderr((line) => screen.say(line));
      try {
        // One project runs exactly as before, with the files of --extra-ca-file; anything more, and --all-projects
        // always, runs through startMany.
        if (taken.projects.length === 1) {
          return await start(parsed.options, projectEnv, { ...withScreen, extraCaFiles: parsed.extraCaFiles });
        }
        const chosen = projectsOf(taken, env, ctx);
        if (chosen.code !== undefined) return chosen.code;
        return await startMany({ ...chosen, ...parsed }, withProject(env, null), { ...withScreen, process: proc });
      } finally {
        if (screen !== null) routeMasterStderr(null);
        screen?.close();
      }
    }
    case 'doctor': {
      const parsed = parseStartArgs(taken.rest, projectCount(taken), command);
      if (parsed.moved) {
        ctx.err(movedText(command, parsed.moved, taken));
        return 1;
      }
      if (parsed.error) return usageError(ctx, parsed.error);
      const chosen = projectsOf(taken, env, ctx);
      if (chosen.code !== undefined) return chosen.code;
      return doctor({ ...chosen, ...parsed }, withProject(env, null), { ...host, process: proc });
    }
    case 'validate': {
      if (taken.rest.length > 0) return usageError(ctx, sayText('unknownOptionFor', { command, option: sanitizeForTerminal(taken.rest[0]) }));
      const chosen = projectsOf({ ...taken, projects: [taken.project] }, env, ctx);
      if (chosen.code !== undefined) return chosen.code;
      return validate(chosen, withProject(env, null), { ...host, process: proc });
    }
    case 'portforward': {
      const parsed = parsePortforwardArgs(taken.rest, projectCount(taken));
      if (parsed.error) return usageError(ctx, parsed.error);
      const chosen = projectsOf(taken, env, ctx);
      if (chosen.code !== undefined) return chosen.code;
      return portforwardCommand({ ...chosen, ...parsed }, withProject(env, null), { ...host, process: proc });
    }
    case 'status':
      return status(projectEnv, ctx, host.targetState ?? targetState);
    case 'list':
      return list(taken, withProject(env, null), ctx);
    case 'reconnect':
      if (unsafeInventories(withProject(env, null), ctx, host)) return 1;
      return reconnectCommand(taken, withProject(env, null), { ...ctx, usage: usageFor(ctx) }, { openBrowser: host.openBrowser });
    case 'log': {
      const parsed = parseLogArgs(taken.rest);
      if (parsed.error) return usageError(ctx, parsed.error);
      return showLog(parsed.options, projectEnv, ctx);
    }
    case 'check':
      return check(taken.rest, projectEnv, ctx);
    case 'mcp': {
      // mcp ignores a word that it does not know, but not a near miss of the flag: the agent would get one project only.
      const near = taken.rest.find((arg) => arg.startsWith('--all'));
      if (near !== undefined) return usageError(ctx, sayText('unknownOptionNear', { option: near, flag: ALL_PROJECTS }));
      const streams = {
        input: proc.stdin, output: proc.stdout, env: projectEnv, signals: proc,
      };
      const code = await (taken.allProjects === true ? serveAll : serve)(streams);
      // After a signal, an answer that nobody reads, or a program that a second signal did not wait for, would keep the
      // process alive. At the end of the input every answer is written by now.
      proc.exit(code);
      return code;
    }
    case 'mcp-template': {
      const [agent, ...more] = taken.rest;
      const known = [...ADD_AGENTS, 'json'];
      const use = { agents: known.slice(0, -1).join(', '), last: known.at(-1) };
      let wrong = null;
      if (agent === undefined) wrong = sayText('noAgent', use);
      else if (!known.includes(agent)) wrong = sayText('unknownAgent', { word: sanitizeForTerminal(agent), ...use });
      else if (more.length > 0) wrong = sayText('unexpectedWord', { word: sanitizeForTerminal(more[0]), ...use });
      if (wrong !== null) return usageError(ctx, wrong);
      const every = taken.allProjects === true;
      ctx.out(agent === 'json'
        ? JSON.stringify(mcpConfig(proc.execPath, BIN_PATH, taken.project, every), null, 2)
        : agentCommand(agent, proc.execPath, BIN_PATH, { project: taken.project, everyProject: every }));
      return 0;
    }
    default:
      return usageError(ctx, sayText('unknownCommand', { command }));
  }
}

export function runCli(argv, proc = process, mainFn = main) {
  return mainFn(argv, proc.env, { process: proc }).then(
    (code) => { proc.exitCode = code; },
    (err) => { proc.stderr.write(`${sayText('unexpectedProblem', { message: err?.message ?? err })}\n`); proc.exitCode = 1; },
  );
}
