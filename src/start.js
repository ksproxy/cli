import fs from 'node:fs';
import path from 'node:path';
import {
  adoptOldLogs, appendAudit, logOptionsFor, MAX_LOG_BYTES, rotateAudit, sanitizeForTerminal,
} from './audit.js';
import {
  agentMdText, connectCommand, connectHint, mcpConfig,
} from './agent-md.js';
import { targetWarnings } from './checks.js';
import { reapDoctorFolders } from './doctor-folder.js';
import { endLeftovers } from './started.js';
import { CAN_CHANGE, checkAccess, checkNamed } from './inventory-access.js';
import {
  InventoryError, credentialVariables, loadInventory, oldFieldWarnings, referencesOf, sharedOldFieldWarnings, tunnelRoute,
} from './inventory.js';
import { secretNameOf, shownRef } from './credentials.js';
import { openListener, sharedMasters } from './kinds/engines/tunnel.js';
import {
  clusterForwards, forwardsAgain, movedWarning, openMayAsk, placesThrough, routeAsks, routeMasters,
} from './kinds/kubernetes/routes.js';
import {
  FORWARD_KEY, clusterHost, forwardCluster, routeSaid,
} from './portforward.js';
import {
  OWNER_LABEL, ownerForwards, ownerPorts, sharedWarning, withoutLocalPort,
} from './owner-ports.js';
import { DEFAULT_FORMAT, makeLogPrinter } from './log-format.js';
import { FOLLOW_INTERVAL_MS, startFollower } from './log-follow.js';
import { OPENING_MS, noticeOf } from './opening-line.js';
import { clip } from './text.js';
import { SERVER_INFO } from './mcp.js';
import { recordRules, ruleLookup } from './rules-history.js';
import { answerTest, makeTestRouter } from './rule-tester.js';
import {
  PROJECT_DEFAULT, auditLogPath, callSocketPath, controlSocketPath, ensureDir, initCommand, inventoryPath, logDir as logDirOf, projectOf,
  reviewSocketPath, rootStateDir, sshBin, sessionDir as sessionDirOf, socketDir as socketDirOf, stateDir as stateDirOf, writeFileAtomic,
} from './paths.js';
import { startCallServer } from './broker.js';
import { run as runProgram } from './exec.js';
import { startControlServer } from './control.js';
import {
  KINDS, cliName, countOf, flaggedKinds, kindByKey,
} from './kinds/index.js';
import { openBrowser } from './kinds/mcp/browser-login.js';
import { askpassServer, terminalQuestion } from './kinds/ssh/askpass.js';
import { wayOutOf } from './kinds/ssh/password-login.js';
import { REFUSED_REASONS } from './kinds/mcp/index.js';
import {
  everyCredential, everySecretFile, otherInventories, portProblem, portTaken, usedPorts,
} from './projects.js';
import { startReviewServer } from './review.js';
import { isSecretRef, removeSecretFiles, secretFiles as privateFilesIn } from './secret-file.js';
import { secretSources } from './secret-sources.js';
import { checkbox } from './select.js';
import { makeRows } from './start-live.js';
import { makeStartTable, shownDescription } from './start-table.js';
import {
  clearSession, liveSession, processStartTime, writeSession,
} from './session.js';
import {
  answerCall, holdTunnel, keepTunnel, targetState, tunnelControl,
} from './tools.js';
import { makeTerminal } from './terminal.js';
import {
  TrustError, applyExtraCas, removeBundle, writeBundle,
} from './trust.js';
import { LOCKED_NO_TERMINAL, vaultAccess } from './vault-access.js';
import { ownFile } from './self.js';
import { serverMoved, serverAddressOf } from './server-change.js';

// Null inside a program file, which starts the MCP server itself.
export const BIN_PATH = ownFile(new URL('../bin/ksproxy.js', import.meta.url));
export const WEB_ENDED = 'WARN the web page has ended';
export const webFailed = (reason) => `WARN the web page could not start: ${reason}`;
export const webLine = (address) => `Web page: ${address}   (only on this machine, ends with this start)`;
const DEFAULT_HEALTH_MS = 30000;
const MIN_HEALTH_MS = 200;
// The time between two health rounds: KSPROXY_HEALTH_MS, at least MIN_HEALTH_MS, else DEFAULT_HEALTH_MS. ksproxy
// portforward uses it too.
export function healthEvery(env) {
  const parsed = Number.parseInt(env.KSPROXY_HEALTH_MS ?? '', 10);
  return Number.isFinite(parsed) ? Math.max(MIN_HEALTH_MS, parsed) : DEFAULT_HEALTH_MS;
}
const EMPTY_ALLOW = 'allowlist is empty, every command will be refused';
const SHORT_SECRET = 8;
const SHORT_SECRET_WHY = `holds a secret shorter than ${SHORT_SECRET} characters: hiding it in output can give it away`;
const SHORT_FORM_WHY = `holds a secret with a part shorter than ${SHORT_SECRET} characters: hiding it in output can give it away`;
// The message of the audit entry of a reconnect, and the line start says when its control socket cannot be opened.
const REOPEN_WHY = 'the owner asked to connect this target again';
const CONTROL_OFF = 'reconnect is off: the control socket could not be opened';
// The reason of a SKIPPED result when a step of a reconnect failed in a way that is not a failed open.
const RECONNECT_FAILED = 'the reconnect failed inside start';
// The longest text of a result line of a reconnect: far below the line limit of the control socket, also when every
// character is written out as \uXXXX.
const RESULT_MAX = 2000;
// The reason of the result of a reconnect that a stop ended before or during its open, the word the trial of a tunnel
// gives for an open that saw the stop.
const STOPPED_WHY = 'stopped';
// C10: the reason of a reconnect that needs the passphrase of the store when start has no terminal to ask on.
const STORE_LOCKED_IN_START = 'the store is locked in the running start: stop start and start it again';
// How long a reconnect lets a brokered call that runs on the old entry go on before it cuts it, and how long it then
// waits for the cut call to end; and how long a stop waits for the reconnects that run. host.limits sets them in tests.
const CALL_WAIT_MS = 3000;
const RECONNECT_STOP_MS = 30000;
// The WARN of a target whose call service could not start; and C15 and C16, the WARN after a reconnect of a target with
// a review when the review service does not run, or when start holds no key of its reviewer.
const CALLS_OFF = 'calls are off: could not start the call service';
const REVIEW_NOT_RUNNING = 'review is off: the review service is not running';
const noReviewerKey = (name) => `review is off: the running start holds no key of the reviewer ${name}`;

export function bounded(promise, ms, onTimeout) {
  return new Promise((resolve) => {
    const timer = setTimeout(() => {
      try {
        if (onTimeout) onTimeout();
      } catch {
        // best effort
      }
      resolve();
    }, ms);
    const settle = () => {
      clearTimeout(timer);
      resolve();
    };
    promise.then(settle, settle);
  });
}

export function emptyDirectory(dir, keep = []) {
  let names;
  try {
    names = fs.readdirSync(dir);
  } catch {
    return;
  }
  for (const name of names) {
    if (keep.includes(name)) continue;
    try {
      fs.rmSync(path.join(dir, name), { recursive: true, force: true });
    } catch {
      // try the other entries
    }
  }
}

function pickByName(label, names, list) {
  const known = list.map((t) => t.name);
  const unknown = names.find((n) => !known.includes(n));
  if (unknown !== undefined) {
    return { error: `unknown ${label} target "${unknown}"; known ${label} targets: ${known.join(', ') || 'none'}` };
  }
  return { list: list.filter((t) => names.includes(t.name)) };
}

// The selection has one list per kind, under the kind's key, in list order, and the ports of the owner (ownerForwards
// of src/owner-ports.js) under FORWARD_KEY.
const NOTHING = () => ({ selection: { ...Object.fromEntries(KINDS.map((kind) => [kind.key, []])), [FORWARD_KEY]: [] } });

// The target names given for each kind, by kind key, or null. The command line gives them under the flag of each kind
// that has one; startMany (the picks) and doctor (the target names) give them by kind key in named, which reaches a
// kind without a flag too.
export function namesByKind(options) {
  return Object.fromEntries(KINDS.map((kind) => {
    let given;
    if (options.named !== undefined) given = options.named[kind.key];
    else if (kind.flag !== undefined) given = options[kind.flag];
    return [kind.key, given ?? null];
  }));
}

export async function chooseTargets(inventory, options, proc, pick) {
  const owners = ownerForwards(inventory);
  if (options.all) {
    return { selection: { ...Object.fromEntries(KINDS.map((kind) => [kind.key, inventory[kind.key]])), [FORWARD_KEY]: owners } };
  }

  // The ports of the owner come by --portforward, or from startMany by FORWARD_KEY in named.
  const named = namesByKind(options);
  const ownNames = (options.named === undefined ? options[FORWARD_KEY] : options.named[FORWARD_KEY]) ?? null;
  if (KINDS.some((kind) => named[kind.key]) || ownNames !== null) {
    const selection = {};
    for (const kind of KINDS) {
      const picked = pickByName(cliName(kind), named[kind.key] ?? [], inventory[kind.key]);
      if (picked.error) return picked;
      selection[kind.key] = picked.list;
    }
    const plain = withoutLocalPort(inventory, ownNames ?? []);
    if (plain !== null) return { error: plain };
    const ports = pickByName(FORWARD_KEY, ownNames ?? [], owners);
    if (ports.error) return ports;
    selection[FORWARD_KEY] = ports.list;
    return { selection };
  }

  if (!proc.stdin.isTTY) {
    // The flag of every kind that is not brokered, and of each brokered kind the inventory holds a target of; a kind
    // without a flag is named by none; then --portforward when the inventory has a port of the owner.
    const flags = flaggedKinds().filter((kind) => kind.brokered !== true || inventory[kind.key].length > 0).map((kind) => `--${kind.flag}`);
    if (owners.length > 0) flags.push(`--${FORWARD_KEY}`);
    return { error: `no targets selected: use ${flags.join(', ')} or --all when not running in a terminal` };
  }

  // One group per kind that has targets, and one for the ports of the owner, last, when the inventory has one: never
  // the address of a port, only its name and description.
  const groups = KINDS.filter((kind) => inventory[kind.key].length > 0).map((kind) => ({
    key: kind.key, list: inventory[kind.key], noun: kind.countNoun, title: `Which ${kind.key} targets?`,
  }));
  if (owners.length > 0) {
    groups.push({
      key: FORWARD_KEY, list: owners, noun: 'port(s)', title: 'Which ports for yourself?',
    });
  }
  const items = groups.map((group) => ({ key: group.key, label: group.key, hint: `${group.list.length} ${group.noun}` }));
  let chosenGroups = groups;
  if (groups.length > 1) {
    const picked = await pick({ title: 'Which kinds of proxy?', items });
    if (picked === null) return NOTHING();
    chosenGroups = picked.map((i) => groups[i]);
  }

  const selection = NOTHING().selection;
  for (const group of chosenGroups) {
    // Beside the name only the description, as the table shows it: never a host, port, user or database.
    const choices = group.list.map((t) => ({ label: t.name, hint: shownDescription(t.description) }));
    const picked = await pick({ title: group.title, items: choices });
    if (picked === null) return NOTHING();
    selection[group.key] = picked.map((i) => group.list[i]);
  }
  return { selection };
}

// The chosen targets of a selection, as setNames of a printer of src/log-format.js and makeStartTable of
// src/start-table.js take them: { project, target, kind, description } for each, project null for the default, kind the
// label of the kind, description that of the target or undefined, in selection order. start gives them to its printer
// and its table; startMany gathers those of every project for each of its starts and for the one table of the run.
export function chosenNames(project, selection) {
  const item = (kind) => (t) => ({
    project, target: t.name, kind, description: t.description,
  });
  return [...KINDS.flatMap((kind) => selection[kind.key].map(item(kind.label))), ...selection[FORWARD_KEY].map(item(OWNER_LABEL))];
}

const logKind = (key) => kindByKey(key).label;

// The lines of a target that are rows of the table of the opening part while it runs.
const TABLE_EVENTS = new Set(['target_opening', 'target_up', 'target_skipped', 'target_warn', 'target_review']);
// The text of the SKIPPED line of each target of a kind whose open threw: the error is said once, by CLOSING.
const KIND_FAILED_WHY = 'an error stopped the open of this kind';

// A target as its kind recorded it, with the maxOutputKiB of its inventory entry when it has one: the same for every
// kind, so that no kind's record has to copy it.
function withOutputLimit(recorded, target) {
  return target.maxOutputKiB === undefined ? recorded : { ...recorded, maxOutputKiB: target.maxOutputKiB };
}

export function fileSize(file) {
  try {
    return fs.statSync(file).size;
  } catch {
    return 0;
  }
}

// What a reconnect may use for a secret: for the env names of secrets of the target of each slot given, and the saved
// password (passwordEnv) and the key file and kubeconfig from a source of each connection given, the value that held gives, when it is not empty, by name. The
// connections are by default the route of each slot that has one; start gives those of its port forwards and the
// tunnels of its own clusters too. A kind without secrets gives nothing, and a held name that nothing names is not kept.
export function keptValues(slots, held, connections = slots.map((slot) => slot.route).filter((route) => route !== undefined)) {
  const kept = new Map();
  // A reference "env NAME" of credentials keeps the variable NAME, which is what it reads again.
  const keep = (ref) => {
    const name = ref.startsWith('env ') ? ref.slice(4) : ref;
    const value = held.get(name);
    if (value) kept.set(name, value);
  };
  for (const { kind, target } of slots) {
    if (kind.secrets === undefined) continue;
    for (const name of kind.secrets(target).env) keep(name);
  }
  for (const way of connections) {
    if (way.passwordEnv !== undefined) keep(way.passwordEnv);
    for (const ref of [way.identityFile, way.kubeconfig].filter(isSecretRef)) keep(ref);
  }
  return kept;
}

// The store as one reconnect uses it: each use that may unlock it (read, write, remove, list and itemPath) calls
// beforeUse first, with nothing, and the text of a store that has no terminal to ask for its passphrase becomes
// STORE_LOCKED_IN_START, which says what to do. The other three methods of the store are passed through unchanged, as
// none of them can unlock it or give a text: exists only looks for key.json, needsPassphrase reads key.json only, and
// forgetLock only drops a kept LOCKED. A test pins the methods of the store, so that a new one is wrapped or passed
// through by a choice made here.
export function storeOfReconnect(vault, beforeUse) {
  const use = (method) => async (...args) => {
    beforeUse();
    const got = await vault[method](...args);
    return got.error === LOCKED_NO_TERMINAL ? { ...got, error: STORE_LOCKED_IN_START } : got;
  };
  return {
    ...vault, read: use('read'), write: use('write'), remove: use('remove'), list: use('list'), itemPath: use('itemPath'),
  };
}

export function withoutVariables(env, names) {
  if (names.length === 0) return env;
  const out = { ...env };
  for (const name of names) delete out[name];
  return out;
}

// The secrets of one target, from lookup and the files it names: { secrets, short, shortForms } or { error }. lookup of
// a name gives { value }, a text that is not empty, or { error }; the first error is given, and no name after it is
// looked up. short names, for each value shorter than SHORT_SECRET characters, where it came from: the variable or the
// file. A variable the kind names in users holds only a user name and is never named. shortForms names the other
// sources of a form from hiddenForms shorter than SHORT_SECRET characters (see shortFormSources). from gives, for each
// variable, where its value came from (env, command, store or typed) when the lookup says it, for the way out of a
// secret that a server refused. At a reconnect (reconnect true), or when the lookup could not ask for it (unasked), a name that the kind gives
// in optionalAtReconnect may have no value: its error is kept in missing, by name, and the next name is looked up, so that
// the key alone is tried; else missing is empty.
export async function readSecrets(kind, target, lookup, { reconnect = false } = {}) {
  if (kind.secrets === undefined) {
    return {
      secrets: {}, short: [], shortForms: [], from: {}, missing: {},
    };
  }
  const {
    env: names, files, users = [], optionalAtReconnect = [],
  } = kind.secrets(target);
  const secrets = {};
  const from = {};
  const missing = {};
  const short = [];
  for (const name of names) {
    const got = await lookup(name);
    if (got.error !== undefined && (reconnect || got.unasked === true) && optionalAtReconnect.includes(name)) {
      missing[name] = got.error;
      continue;
    }
    if (got.error !== undefined) return { error: got.error };
    const { value } = got;
    secrets[name] = value;
    from[name] = got.from;
    // A plain user name of credentials is no secret, as a variable that the kind names in users holds none.
    if (isShort(value) && !users.includes(name) && got.from !== 'plain') short.push(name);
  }
  for (const file of files) {
    let text;
    try {
      text = fs.readFileSync(file, 'utf8');
    } catch {
      return { error: `${file} cannot be read` };
    }
    text = text.replace(/\r?\n$/, '');
    if (text === '') return { error: `${file} is empty` };
    secrets[file] = text;
    if (isShort(text)) short.push(file);
  }
  return {
    secrets, short, shortForms: shortFormSources(kind, target, secrets, [...users, ...names.filter((name) => from[name] === 'plain'), ...short]), from, missing,
  };
}

// The line of the way out of a secret that a server refused: src/kinds/ssh/password-login.js, where the tunnels use it.
export { wayOutOf };

const OLD_SSH = 'a saved password needs OpenSSH 8.4 or later on this machine';
const SSH_VERSION_RE = /OpenSSH_(\d+)\.(\d+)/;

// Whether the ssh of this machine is older than OpenSSH 8.4, which ignores SSH_ASKPASS_REQUIRE: one ssh -V. A version
// that cannot be read, a program that does not run or another ssh, counts as new enough.
export async function sshTooOld(env) {
  const got = await runProgram(sshBin(env), ['-V'], { timeoutMs: 5000, env });
  const match = SSH_VERSION_RE.exec(`${got.stderr}${got.stdout}`);
  if (match === null) return false;
  const [major, minor] = [Number(match[1]), Number(match[2])];
  return major < 8 || (major === 8 && minor < 4);
}

// What start and doctor know about the ssh logins of a project that use a saved password: the server that was
// asked for by the logins that failed after they got their value, and for the ones that worked, so that one value is
// never sent twice to the same server in one run. A login is of a way (src/kinds/ssh/password-login.js): an ssh
// target, the route of a service tunnel or a port forward, or the tunnel of a cluster, all of them alike. A server is the name of the secret, the host, and the User and Port
// of options; the text names the target of the first login that failed, never the host. tooOld: the ssh of this machine is older than OpenSSH 8.4.
// A reconnect looks the value up again and may try again: for it only tooOld is a problem.
export function loginMemory({ tooOld = false } = {}) {
  const failed = new Set();
  const worked = new Set();
  const option = (t, key) => (t.options ?? []).find((item) => item.toLowerCase().startsWith(`${key}=`))?.slice(key.length + 1) ?? '';
  // The same name written in the old form and in credentials is one password: a refused one is not sent twice.
  const serverOf = (t) => [secretNameOf(t.passwordEnv) ?? t.passwordEnv, t.host, option(t, 'user'), option(t, 'port')].join('\n');
  const failedBy = new Map();
  return {
    // The reason a target with passwordEnv is not tried, or null; at a reconnect only an ssh that is too old.
    problem(t, { reconnect = false } = {}) {
      if (t.passwordEnv === undefined) return null;
      if (tooOld) return OLD_SSH;
      return !reconnect && failed.has(serverOf(t)) ? `not tried: an earlier login of ${failedBy.get(serverOf(t))} failed after it got ${shownRef('password', t.passwordEnv)}` : null;
    },
    // A login of t that got its value and logged in: the value is right for that server.
    worked(t) {
      worked.add(serverOf(t));
    },
    // A login of t that got its value and failed: the server is not tried again with it, unless it worked before.
    failed(t) {
      if (worked.has(serverOf(t))) return;
      failed.add(serverOf(t));
      if (!failedBy.has(serverOf(t))) failedBy.set(serverOf(t), t.name);
    },
  };
}

// Whether a login of a run would use a saved password: a chosen ssh target or the tunnel of a chosen kubernetes target
// with passwordEnv, a route of routes with it, or the tunnel of one of clusters, the clusters that the routes go through.
export function passwordWanted(selection, routes = new Map(), clusters = []) {
  return selection.ssh.some((t) => t.passwordEnv !== undefined)
    || (selection.kubernetes ?? []).some((k) => k.tunnel?.passwordEnv !== undefined)
    || [...routes.values()].some((route) => route.passwordEnv !== undefined)
    || clusters.some((cluster) => cluster?.tunnel?.passwordEnv !== undefined);
}

// The clusters that routes go through, each once, as forwardCluster of inventory gives them: for passwordWanted.
export function clustersOf(inventory, routes) {
  return [...new Set([...routes.values()].map((route) => route.kubernetes).filter((name) => name !== undefined))]
    .map((name) => forwardCluster(inventory, name));
}

// The helper of the saved ssh passwords of one project, or null when no login of the run would use one
// (passwordWanted of selection, routes and clusters): its server (one socket in the socket folder, the program file in
// sessionDir), the terminal question for the other questions of ssh, and the memory of the logins. Gives { askpass,
// close }, askpass being what the open of a kind gets as ctx.askpass: { login, other, memory }. The ssh version is
// looked up once, when a login would use the field.
export async function openAskpass({
  env, sessionDir, terminal, selection, routes, clusters,
}) {
  if (!passwordWanted(selection, routes, clusters)) return null;
  const tooOld = await sshTooOld(env);
  const server = await askpassServer({ env, sessionDir });
  return {
    askpass: { login: server.login, other: terminalQuestion(terminal), memory: loginMemory({ tooOld }) },
    close: server.close,
  };
}

const STAND_IN = '\u0001'.repeat(SHORT_SECRET);

function isShort(value) {
  return [...value].length < SHORT_SECRET;
}

// The sources whose hidden forms hold one shorter than SHORT_SECRET characters, left out the sources in skip. A form
// belongs to a source when it is gone once that source's value is replaced by STAND_IN, a value of control characters
// with no structure, so a kind finds no part in it. A form that userForms of the kind names (a user name, hidden but
// no secret) is not counted. A kind without hiddenForms, or whose hiddenForms throws, gives none.
function shortFormSources(kind, target, secrets, skip) {
  if (kind.hiddenForms === undefined) return [];
  try {
    const users = kind.userForms === undefined ? [] : kind.userForms(target, secrets);
    const short = kind.hiddenForms(target, secrets).filter((form) => form !== '' && isShort(form) && !users.includes(form));
    if (short.length === 0) return [];
    return Object.keys(secrets).filter((source) => {
      if (skip.includes(source)) return false;
      const other = kind.hiddenForms(target, { ...secrets, [source]: STAND_IN });
      return short.some((form) => !other.includes(form));
    });
  } catch {
    return [];
  }
}

// The socket paths of a selection, checked kind by kind in list order through prepare, then the review socket when a
// selected target has a review, then the call socket when a brokered target is selected. Gives what each kind
// prepared, by kind key and target name; the first path over its limit throws.
export function prepareTargets(selection, env) {
  const prepared = new Map();
  for (const kind of KINDS) {
    prepared.set(kind.key, kind.prepare === undefined ? new Map() : kind.prepare(selection[kind.key], { env }));
  }
  if (KINDS.some((kind) => selection[kind.key].some((t) => t.review))) reviewSocketPath(env);
  if (KINDS.some((kind) => kind.brokered === true && selection[kind.key].length > 0)) callSocketPath(env);
  return prepared;
}

// One opened target: close of its kind when it has one, bounded by the kind's closeMs unless limits names the kind's
// closeLimit, with the kind's onCloseTimeout past it; then its tunnel when it has one, bounded by limits.tunnelCloseMs.
export async function closeTarget(kind, o, env, limits, privateFiles) {
  if (kind.close !== undefined) {
    await bounded(
      kind.close(o, { env }),
      limits[kind.closeLimit] ?? kind.closeMs,
      kind.onCloseTimeout === undefined ? undefined : () => kind.onCloseTimeout(o),
    );
  }
  const control = tunnelControl(o);
  if (control !== undefined) await bounded(control.close(), limits.tunnelCloseMs ?? TUNNEL_CLOSE_MS);
  privateFiles?.removeTarget(o.target.name);
}

// The service tunnels. The time limit of the trial is TUNNEL_STEP_MS for the first server and for each jump, and
// TUNNEL_STEP_MS more; host.limits.tunnelStepMs replaces it in tests.
export const TUNNEL_STEP_MS = 10000;
const TUNNEL_CLOSE_MS = 5000;
// After a failed trial, how long each of its streams is given to end, so that its reason is known.
const TRIAL_EXIT_MS = 3000;
const REASON_MAX = 300;
const ADDRESS_FAILED = 'the address of the service could not be found';
// The state a target with a tunnel has while the check of its shared connection fails, and the core's own DOWN text
// for it. Nothing opens the connection again by itself: one that really dropped stays down until the owner reconnects
// one of the targets behind it (masters.openAgain, then each of the others comes back at its own health check), or
// runs start again. The text names the target of its line, name, for the reconnect, and never the first server: the
// screen names no host (the OPENING entry of the log keeps the route).
const TUNNEL_GONE = 'tunnel gone';
const TUNNEL_NOT_ANSWERING = 'the shared connection of its tunnel does not answer';
export function tunnelGoneText(name) {
  return `${TUNNEL_NOT_ANSWERING}: if it stays down, run ksproxy reconnect ${name} or ksproxy start again`;
}
// The same for a route of a port forward, which names no host.
export function forwardGoneText(forward, name) {
  return `the route of portforward ${forward} does not answer: if it stays down, run ksproxy reconnect ${name} or ksproxy start again`;
}
// The DOWN text of the target name whose route does not answer: that of its cluster (masters.goneText), of its port
// forward, or of its first server.
export function goneTextOf(route, name, masters) {
  const text = masters.goneText(route.host, name);
  if (text !== null) return text;
  return route.forward === undefined ? tunnelGoneText(name) : forwardGoneText(route.forward, name);
}
export const NO_CERTIFICATE_WHY = 'the servers on the route can read and change the traffic: this target does not check the certificate of the service';

// The routes of a selection, by "KIND:NAME", in the order start opens the targets: only the targets that have one.
export function routesOf(inventory, selection) {
  const routes = new Map();
  for (const kind of KINDS) {
    for (const t of selection[kind.key]) {
      const route = tunnelRoute(inventory, kind.key, t.name);
      if (route !== null) routes.set(`${kind.key}:${t.name}`, route);
    }
  }
  // The ports of the owner last: their routes count for the sockets and, through a cluster, for its accept paths.
  for (const f of selection[FORWARD_KEY] ?? []) routes.set(`${FORWARD_KEY}:${f.name}`, f.route);
  return routes;
}

// The socket of the shared connection of every first server of routes, before anything opens: the first path over
// its limit, or two hosts on one socket, throws.
export function checkRouteSockets(routes, masters) {
  for (const route of routes.values()) masters.socketFor(route.host);
}

// What the lines and the questions of the login of a first server name: the first route to it, by its key KIND:NAME,
// as the tunnel of that target, or the port forward. Never the host.
export function firstServerLabel(key) {
  const name = key.slice(key.indexOf(':') + 1);
  return key.startsWith(`${FORWARD_KEY}:`) ? `portforward ${name}` : `the tunnel of ${name}`;
}

// The first-server phase: each distinct first server of routes, one at a time in their order, opened once through
// masters with the identityFile, options and passwordEnv of its first route (the inventory gives every route to one
// host the same ones), and the label of that route (firstServerLabel) for the login with a saved password; stopped() is
// asked before each. A failure is kept by masters and skips the targets behind it later, until a reconnect of one of
// them opens that connection again. A route through a cluster is left out: its way opens with the first target or port
// that uses it, so that a slow one, or the ssh tunnel of a cluster that opens it itself, gets the OPENING line of that
// target or port first (openMayAsk). For a route with passwordEnv, masters looks the value up before it opens the
// server and asks stopped() once more after that, and a value that is missing is the failure of that server, so each
// target behind it is skipped with the reason (savedLogin of src/kinds/engines/tunnel.js, with the passwords that
// start, doctor and ksproxy portforward give it).
export async function openFirstServers(routes, masters, stopped) {
  const first = new Map();
  for (const [key, route] of routes) {
    if (routeAsks(route) && !first.has(route.host)) first.set(route.host, { route, label: firstServerLabel(key) });
  }
  for (const [host, { route, label }] of first) {
    if (stopped()) return;
    await masters.open(host, route, label);
  }
}

// What the OPENING line adds for a route: the port forward that it is, which names no host, else the first server and
// the number of jumps when there are some.
export function routeText(route) {
  if (route.forward !== undefined) return `through portforward ${route.forward}`;
  const count = route.jumps.length;
  if (count === 0) return `through ${route.host}`;
  return `through ${route.host}, then ${count} ${count === 1 ? 'jump' : 'jumps'}`;
}

// The opened entry with its tunnel, not enumerable, so that no spread or JSON of the entry carries it.
function withTunnel(entry, tunnel) {
  return Object.defineProperty(entry, 'tunnel', { value: tunnel, enumerable: false });
}

// The address of the service from tunnelTo of the kind: { address } for a text, { error } for { error: text }, the
// kind's refusal. A throw, or anything else, gives ADDRESS_FAILED: its message may hold a secret.
function addressOf(kind, t, secrets) {
  let given;
  try {
    given = kind.tunnelTo(t, secrets);
  } catch {
    return { error: ADDRESS_FAILED };
  }
  if (typeof given === 'string') return { address: given };
  if (given !== null && typeof given === 'object' && typeof given.error === 'string') return { error: given.error };
  return { error: ADDRESS_FAILED };
}

// The promise's value, or fallback once ms passed.
function within(promise, ms, fallback) {
  let timer;
  const late = new Promise((resolve) => {
    timer = setTimeout(() => resolve(fallback), ms);
  });
  return Promise.race([promise, late]).finally(() => clearTimeout(timer));
}

// Whether the answer of a doctor hook has a way out that can be said: a text that is not empty after trimming, with a
// detail that is not empty after trimming either.
const hasWayOut = (r) => typeof r.wayOut === 'string' && r.wayOut.trim() !== '' && r.detail.trim() !== '';

// The trial: the doctor hook of the kind, run once through the tunnel with the entry without the extras of open, and
// ctx (env, secrets and extraCaBundle), within ms and until stop fires: { ok, detail, wayOut? }, wayOut when
// hasWayOut says it can be said. A kind without the hook passes. A hook that throws or gives another shape fails with
// "the check failed".
async function trialOf(kind, probe, ctx, ms, stop) {
  if (kind.doctor === undefined) return { ok: true, detail: 'no check' };
  const controller = new AbortController();
  const signal = AbortSignal.any([stop, controller.signal]);
  const failed = { ok: false, detail: 'the check failed' };
  const checked = Promise.resolve()
    .then(() => kind.doctor(probe, { ...ctx, timeoutMs: ms, signal }))
    .then(
      (r) => (r !== null && typeof r === 'object' && typeof r.ok === 'boolean' && typeof r.detail === 'string'
        ? { ok: r.ok, detail: r.detail, ...(hasWayOut(r) ? { wayOut: r.wayOut } : {}) }
        : failed),
      () => failed,
    );
  const stopped = new Promise((resolve) => {
    if (stop.aborted) resolve({ ok: false, detail: 'stopped' });
    signal.addEventListener('abort', () => resolve({ ok: false, detail: 'stopped' }), { once: true });
  });
  try {
    return await within(Promise.race([checked, stopped]), ms, { ok: false, detail: `the check did not finish within ${ms / 1000} seconds` });
  } finally {
    controller.abort();
  }
}

// Why the route of a failed trial failed, or null when it did not: the error of a connection or a run that could not
// be made, else the first reason of a stream or a run of the trial whose ssh ended with an error, each given
// TRIAL_EXIT_MS to end. seen.reasons holds a promise of the reason, or of null, for each.
async function routeFailure(seen) {
  if (seen.errors.length > 0) return seen.errors[0];
  const reasons = await Promise.all(seen.reasons.map((reason) => within(reason, TRIAL_EXIT_MS, null)));
  return reasons.find((reason) => reason !== null) ?? null;
}

// Sets the down mark of a tunnel's control from a check of its shared connection, and gives it: down while the check
// fails, and always down once the control was closed, so that a check that ends after a stop or a late close never
// makes a closed tunnel look up again.
export function tunnelChecked(control, ok) {
  control.down = control.closed || !ok;
  return control.down;
}

// What a stream kind's hold gives, and what takes the error of a stream so that it is never unhandled.
const nothing = () => {};

const oneLine = (text) => clip(text.trim().replace(/\s*\n\s*/g, '; '), REASON_MAX);

// The tunnel of a service target: tunnelTo, the connector, and the listener for a kind with tunnelListener. Gives
// { skipped } or { tunnel, hold, end }: the tunnel is { connect } or { host, port, hold }, the second with forward, the
// name of the portforward entry of the target, when it uses one, for its texts; the streams never throw an unhandled
// error; hold is the gate of the listener, nothing while control is down, or a gate that does nothing; end closes the
// listener (which waits for its holds), then destroys every stream still open and waits until each one's ssh is gone. A
// throw of the connector and the reason of each stream are seen by the trial while watch.seen is set.
async function streamTunnel(kind, t, secrets, {
  route, masters, listen, control, watch,
}) {
  const to = addressOf(kind, t, secrets);
  if (to.error !== undefined) return { skipped: to.error };
  let raw;
  try {
    raw = masters.connector(route, to.address);
  } catch (err) {
    return { skipped: err.message };
  }
  const live = new Set();
  const connect = () => {
    let stream;
    try {
      stream = raw();
    } catch (err) {
      watch.seen?.errors.push(err.message);
      throw err;
    }
    stream.on('error', nothing);
    live.add(stream);
    stream.once('close', () => live.delete(stream));
    watch.seen?.reasons.push(stream.exited.then((r) => r.reason));
    return stream;
  };
  const end = async (listener) => {
    if (listener !== null) await listener.close();
    await Promise.all([...live].map((s) => new Promise((resolve) => {
      s.once('close', resolve);
      s.destroy();
    })));
  };
  if (kind.tunnelListener !== true) return { tunnel: Object.freeze({ connect }), hold: () => nothing, end: () => end(null) };
  let listener;
  try {
    listener = await listen(connect);
  } catch (err) {
    return { skipped: `the loopback port could not be opened: ${err.message}` };
  }
  const hold = () => (control.down ? () => {} : listener.hold());
  const named = route.forward === undefined ? {} : { forward: route.forward };
  return { tunnel: Object.freeze({ host: listener.host, port: listener.port, hold, ...named }), hold, end: () => end(listener) };
}

// The tunnel of a kind whose client runs on the last server of its route (tunnelRuns): { tunnel, hold, end }. The
// tunnel is { run }: run(words, { input, timeoutMs, maxBytes, signal }) runs the words through raw, the runner of the
// route, with a signal that its own signal and end both fire, and gives the result alone, never the reason. A throw of
// raw, and the reason of each run, are seen by the trial while watch.seen is set. hold does nothing; end stops every
// run still going and waits until each one has ended.
function runTunnel(raw, watch) {
  const going = new Set();
  const run = (words, options) => {
    const stop = new AbortController();
    const signal = options.signal === undefined ? stop.signal : AbortSignal.any([options.signal, stop.signal]);
    let started;
    try {
      started = raw(words, { ...options, signal });
    } catch (err) {
      watch.seen?.errors.push(err.message);
      throw err;
    }
    const ended = started.then((r) => r.reason, () => null);
    const item = { stop, ended };
    going.add(item);
    ended.then(() => going.delete(item));
    watch.seen?.reasons.push(ended);
    return started.then((r) => r.result);
  };
  const end = () => Promise.all([...going].map((item) => {
    item.stop.abort();
    return item.ended;
  }));
  return { tunnel: Object.freeze({ run }), hold: () => nothing, end };
}

// The tunnel of one target before its kind's open: the first server, then streamTunnel, or runTunnel for a kind with
// tunnelRuns, then the trial. Gives { tunnel } (kept with keepTunnel), { skipped, firstFailed? }, { skipped, wayOut }
// when the trial failed with a way out and the route did not fail, or { late } when the signal fired (all closed),
// also when it fired while a failed trial waited for the reason of its route. The control kept for it has closed,
// which its close sets before it ends the tunnel, so that tunnelChecked keeps it down. listen opens the listener
// (openListener; a test gives one that fails). extraCaBundle, the bundle of the extra CAs or null, goes to the trial,
// which runs before open.
export async function openTunnel(kind, t, secrets, {
  route, masters, env, signal, stepMs = TUNNEL_STEP_MS, listen = openListener, extraCaBundle = null,
}) {
  const first = await masters.open(route.host, route);
  // No first server is named. The error of the route of a port forward is said without a host either (routeSaid).
  // firstFailed for a route that has a first server (routeAsks): not one through a cluster, which has none.
  if (!first.ok) return { skipped: routeSaid(route, first.error), ...(routeAsks(route) ? { firstFailed: true } : {}) };
  const watch = { seen: null };
  const control = {
    host: route.host, down: false, closed: false, check: () => masters.check(route.host), gone: (name) => goneTextOf(route, name, masters),
  };
  const made = kind.tunnelRuns === true
    ? runTunnel(masters.runner(route), watch)
    : await streamTunnel(kind, t, secrets, {
      route, masters, listen, control, watch,
    });
  if (made.skipped !== undefined) return made;
  const { tunnel } = made;
  control.hold = made.hold;
  control.close = async () => {
    control.closed = true;
    control.down = true;
    await made.end();
  };
  keepTunnel(tunnel, control);

  watch.seen = { errors: [], reasons: [] };
  const probe = withTunnel({ kind: kind.key, target: t }, tunnel);
  const release = control.hold();
  const ms = stepMs * (route.jumps.length + 1) + stepMs;
  let trial;
  try {
    trial = await trialOf(kind, probe, { env, secrets, extraCaBundle }, ms, signal);
  } finally {
    release();
  }
  const trialSeen = watch.seen;
  watch.seen = null;
  if (signal.aborted) {
    await control.close();
    return { late: true };
  }
  if (trial.ok) return { tunnel };
  let reason = await routeFailure(trialSeen);
  // No reason from the route: its streams may still have ended because the shared connection stopped answering, which
  // one check of that connection tells, so that the service is not blamed for a failure of the route. The check only
  // asks (answers): its answer is not kept, so the targets after this one are not refused for it.
  if (reason === null && !signal.aborted && !(await masters.answers(route.host))) {
    reason = masters.goneText(route.host, t.name)
      ?? (route.forward === undefined ? TUNNEL_NOT_ANSWERING : `the route of portforward ${route.forward} does not answer`);
  }
  await control.close();
  // A stop during the wait for the reason: nothing more is said.
  if (signal.aborted) return { late: true };
  if (reason !== null) return { skipped: `the route failed: ${routeSaid(route, oneLine(reason))}` };
  // A trial with a way out failed as open would: its reason as it is, and the way out for a line of its own.
  if (trial.wayOut !== undefined) return { skipped: oneLine(trial.detail), wayOut: trial.wayOut };
  // A client on a server reaches no service through the route: its reason as it is, as an open on this machine says it.
  if (kind.tunnelRuns === true) return { skipped: oneLine(trial.detail) };
  return { skipped: `the service did not answer through the tunnel: ${oneLine(trial.detail)}` };
}

// The signals that open gets as ctx.signal, one per target, so that no signal gathers the listeners of many targets:
// signal() gives a new one, and fire(), when a stop is asked, fires every one given so far and each one given later.
// drop(signal) forgets one that is no longer needed, such as the signal of an entry that a reconnect closed, so that
// the list does not grow with each reconnect; fire leaves a dropped signal alone.
export function stopSignals() {
  const controllers = new Map();
  let fired = false;
  return {
    signal() {
      const controller = new AbortController();
      if (fired) controller.abort();
      controllers.set(controller.signal, controller);
      return controller.signal;
    },
    fire() {
      fired = true;
      for (const controller of controllers.values()) controller.abort();
    },
    drop(signal) {
      controllers.delete(signal);
    },
  };
}

// The fields of the UP entry of an opened target: its description when it has one, and what it allows (countOf, with
// entries, the opened entries of its kind in the session with this one, when the caller gives them).
export function upFields(kind, t, opened, entries) {
  const description = typeof t.description === 'string' && t.description !== '' ? { description: t.description } : {};
  return { ...description, count: countOf(kind, t, opened, entries) };
}

// Opens one selected target as start opens it, and prints start's lines for it through lifecycle, which gets one
// entry at a time: the warnings of its rules, OPENING with the openingMessage of the target and the context, then
// SKIPPED for a port another file names or for a secret that cannot be read, else open. lookup gives the value of a
// name or why there is none, see readSecrets. The trial of a tunnel gets
// context.extraCaBundle, as open gets it in its context. open(call, secrets) gets the call of the kind's open with the
// context and the target's secrets, and the secrets themselves; it gives the result of open, or { late } when it
// closed a target that opened during a stop. An opened target goes to onOpened with its secrets, then UP or the WARN
// of open, the notes and the short secrets follow; a failed open is SKIPPED with its error. The way out of a failed
// trial goes to context.say, the ctx.say of the kind's open, before its SKIPPED line, and so does the way out of a
// secret that a failed open says it gave to the server (gaveSecret). Gives { opened, secrets, warn, short,
// unusedSecrets }, warn the text of the WARN line that replaced UP or null, short the texts of the WARN lines of the
// short secrets in the order written (names of variables or files, never a value; none for a kind that is not brokered),
// unusedSecrets the names that the open says it never used (start does not remember those), { skipped } with the text
// of the SKIPPED line, or { late }. countEntries(opened) gives the opened entries of the kind in the session for the count of the UP
// line (upFields), or undefined, the default, as for doctor.
export async function openTarget(kind, t, {
  lookup, ports, context, lifecycle, open, onOpened, onSecrets = () => {}, tunnel: route, opening, countEntries = () => undefined,
  oldFields = [],
}) {
  // A text of a program may name the private file of a key or a kubeconfig: the path is hidden in every line.
  const { privateFiles } = context;
  const hide = (text) => (privateFiles === undefined ? text : privateFiles.hide(text));
  const line = (event, message) => lifecycle({
    event, kind: kind.label, target: t.name, message: hide(message),
  });
  // Its private files go with a target that did not open.
  const dropFiles = () => privateFiles?.removeTarget(t.name);
  // A local target with a programs list runs commands without a rule, so an empty allow list refuses nothing there.
  if (Array.isArray(t.allow) && t.allow.length === 0 && t.programs === undefined) line('target_warn', EMPTY_ALLOW);
  for (const warning of [...targetWarnings(kind, t), ...oldFields]) {
    line('target_warn', warning);
  }
  const connection = kind.openingMessage(t, context);
  line('target_opening', route === undefined ? connection : `${connection}, ${routeText(route.route)}`);
  const notice = noticeOf({ kind: kind.label, name: t.name, description: t.description }, opening, context.signal);
  // An open that may start an ssh that can ask its own question: the line at once, before that ssh starts. Nothing asks
  // on a route through a cluster that its own target opened before: its line comes late, as for any slow open. A
  // cluster that is open for the port forwards only opens its tunnel with the first route through it (openMayAsk).
  if (route === undefined ? kind.sshMayAsk?.(t) === true : openMayAsk(route.route, route.masters)) await notice.now();
  // A client on a server has no service and no certificate: the servers on its route are trusted as an ssh target's jumps.
  if (route !== undefined && kind.tunnelRuns !== true && kind.tunnelChecksCertificate?.(t) !== true) {
    line('target_warn', NO_CERTIFICATE_WHY);
    // A route through a cluster on which an agent may move the service: moved, the text of movedWarning.
    if (typeof route.moved === 'string') line('target_warn', route.moved);
  }
  // Before any secret is looked up, so that no value is asked for a target that is not tried: a port another file names, or
  // a login with a saved password that cannot be tried (loginMemory, of the way that passwordWay of the kind gives: an
  // ssh target, the tunnel of a cluster). At a reconnect only an ssh that is too old counts: the value is looked up
  // again and may be tried again.
  const reconnect = context.reconnect === true;
  const way = kind.passwordWay?.(t) ?? null;
  const blocked = portProblem(kind, t, ports) ?? (way === null ? null : context.askpass?.memory.problem(way, { reconnect }) ?? null);
  if (blocked !== null) {
    line('target_skipped', blocked);
    return { skipped: blocked };
  }
  const secrets = await readSecrets(kind, t, lookup, { reconnect });
  // A stop asked by the time the secrets were looked up: the target is not opened, and what the lookup gave, which may
  // be the answer the stop gave it, is not shown as a reason.
  if (context.signal.aborted) return { late: true };
  if (secrets.error !== undefined) {
    line('target_skipped', secrets.error);
    return { skipped: secrets.error };
  }
  onSecrets(secrets.secrets);
  let tunnel;
  // The timer of the OPENING line runs only while the tunnel and then the kind open the target, and ends with them,
  // however they end.
  notice.start();
  if (route !== undefined) {
    let made;
    try {
      made = await openTunnel(kind, t, secrets.secrets, {
        ...route, env: context.env, signal: context.signal, extraCaBundle: context.extraCaBundle,
      });
    } finally {
      if (made?.tunnel === undefined) notice.end();
    }
    if (made.late) return { late: true };
    // At a reconnect, a tunnel step that failed once the stop signal fired ended at the stop, whatever its text (such
    // as a shared connection that another open started and the stop ended): late, so that nothing of it is said.
    if (made.skipped !== undefined && reconnect && context.signal.aborted) return { late: true };
    if (made.skipped !== undefined) {
      // The way out of a failed trial, said as the open of the kind says one: a line of its own before SKIPPED.
      if (made.wayOut !== undefined) context.say(made.wayOut);
      line('target_skipped', made.skipped);
      return made;
    }
    ({ tunnel } = made);
  }
  const control = tunnel === undefined ? undefined : tunnelControl({ tunnel });
  const shut = () => (control === undefined ? undefined : control.close());
  // The result of open is always awaited; the listener of a tunnel accepts connections while it runs.
  // A secret that a reconnect, or a start that cannot ask, goes without reaches open as missingSecrets, with the error of its lookup.
  const own = Object.keys(secrets.missing).length === 0 ? { secrets: secrets.secrets } : { secrets: secrets.secrets, missingSecrets: secrets.missing };
  const ctx = tunnel === undefined ? { ...context, ...own } : { ...context, ...own, tunnel };
  const release = control === undefined ? () => {} : control.hold();
  let r;
  try {
    r = await open(() => kind.open(t, ctx), secrets.secrets);
  } catch (err) {
    release();
    await shut();
    dropFiles();
    throw err;
  } finally {
    notice.end();
  }
  release();
  if (r.late) {
    await shut();
    dropFiles();
    return { late: true };
  }
  if (!r.ok) {
    await shut();
    dropFiles();
    // A secret that the open gave to the server (gaveSecret, the name): the way out to replace it, said as one line of
    // its own before SKIPPED.
    if (typeof r.gaveSecret === 'string') context.say(wayOutOf(r.gaveSecret, secrets.from[r.gaveSecret]));
    line('target_skipped', r.error);
    return { skipped: r.error };
  }
  const opened = { kind: kind.key, target: t, ...r.extras };
  if (tunnel !== undefined) withTunnel(opened, tunnel);
  onOpened(opened, secrets.secrets);
  if (r.warn === undefined) {
    lifecycle({
      event: 'target_up', kind: kind.label, target: t.name, ...upFields(kind, t, opened, countEntries(opened)),
    });
  } else {
    line('target_warn', r.warn);
  }
  for (const note of r.notes ?? []) line('target_warn', note);
  // Only a brokered kind hides its secrets in output: for any other kind a short secret is no warning.
  const short = kind.brokered === true ? [
    ...secrets.short.map((source) => `${source} ${SHORT_SECRET_WHY}`),
    ...secrets.shortForms.map((source) => `${source} ${SHORT_FORM_WHY}`),
  ] : [];
  for (const text of short) line('target_warn', text);
  return {
    opened, secrets: secrets.secrets, warn: r.warn ?? null, short, unusedSecrets: r.unusedSecrets ?? [],
  };
}

// The extra CA files of start, startMany and doctor: applyExtraCas of entries, the extra CA files of the inventories
// and of --extra-ca-file, with tlsModule, say for each line and now. Gives { result }, what applyExtraCas gave, null with no entry, or { error, added }, the text of a TrustError and
// whether the CAs were added to the default list before it came. Any other error is thrown.
export function trustCas(entries, {
  tlsModule, say, now,
}) {
  try {
    const result = applyExtraCas(entries, {
      tlsModule, say, now,
    });
    return { result };
  } catch (err) {
    if (err instanceof TrustError) return { error: err.message, added: err.added === true };
    throw err;
  }
}

// The state folder of this run, mode 0700. For a project it is root/p/NAME, and the root and root/p are made private
// too, whoever made them first: ensureDir sets the mode of the last folder only.
function ensureStateDir(env, project) {
  if (project !== null) {
    ensureDir(rootStateDir(env));
    ensureDir(path.dirname(stateDirOf(env)));
  }
  ensureDir(stateDirOf(env));
}

export const WEB_NO_MODULE = 'the page module did not load';
export const WEB_NO_START = 'the page did not start';
// Opens the page of --view, once, for start or startMany: the line of its address through say, or the WARN of why it
// could not start; null then. open is host.openPage of a test, else the real one, which is loaded only here, so that a
// start without --view never loads it. stopped() tells whether a stop was asked: the page that ends by itself says so
// then no more. stop, when given, is a promise that ends with a stop: the wait for the address then ends with it and
// the page, when it comes, is closed, and the wait is aborted (the signal of openPage). Nothing here throws or leaves a
// rejection: a module that does not load, and an opener that throws or rejects, are the WARN with WEB_NO_MODULE or
// WEB_NO_START. onLine, when given, gets each line that the page writes after its address: the tests of the rule
// test (makeTestRouter of src/rule-tester.js). onAddress, when given, gets the address, and null once the page ended by
// itself. load, for a test, gives the module.
export async function openWebPage({
  env, open, say, stopped, stop, onLine, onAddress, load = () => import('./web/process.js'),
}) {
  let opener = open;
  if (opener === undefined) {
    try {
      opener = (await load()).openPage;
    } catch {
      say(webFailed(WEB_NO_MODULE));
      return null;
    }
  }
  const control = new AbortController();
  // A throw, or a rejection, of the opener ends in the same place: opening is a promise that may reject.
  const opening = (async () => opener({
    env,
    signal: control.signal,
    onEnd: () => {
      onAddress?.(null);
      if (!stopped()) say(WEB_ENDED);
    },
    onLine,
  }))();
  let stopFirst = false;
  const waits = [opening];
  if (stop !== undefined) {
    waits.push(stop.then(() => {
      stopFirst = true;
      control.abort();
    }));
  }
  let page = null;
  let thrown = false;
  try {
    page = await Promise.race(waits);
  } catch {
    thrown = true;
  }
  if (stopFirst) {
    opening.then((late) => late.close?.(), () => {});
    return null;
  }
  if (thrown) {
    say(webFailed(WEB_NO_START));
    return null;
  }
  if (page.failed !== undefined) {
    say(webFailed(page.failed));
    return null;
  }
  say(webLine(page.address));
  onAddress?.(page.address);
  return page;
}

export async function start(options, startEnv = process.env, host = {}) {
  let env = startEnv;
  const { process: proc = process } = host;
  const openReview = host.startReviewServer ?? startReviewServer;
  const openCalls = host.startCallServer ?? startCallServer;
  const openControl = host.startControlServer ?? startControlServer;
  const pick = host.checkbox ?? ((request) => checkbox({
    ...request, input: proc.stdin, output: proc.stderr, signals: proc,
  }));
  const stateOf = host.targetState ?? targetState;
  const follow = host.startFollower ?? startFollower;
  const limits = {
    healthWaitMs: 6000,
    logBytes: MAX_LOG_BYTES,
    followMs: FOLLOW_INTERVAL_MS,
    openingMs: OPENING_MS,
    callWaitMs: CALL_WAIT_MS,
    reconnectStopMs: RECONNECT_STOP_MS,
    ...host.limits,
  };
  const verbose = options?.verbose === true;
  // The printer of the log lines, made before anything else: a crash while the picker is open prints CLOSING through
  // it, in the handler of the crash, which must never throw. The format is options.logFormat, else DEFAULT_FORMAT. From
  // startMany: several, and logNames, the chosen targets of every project of the start, known before any of them
  // starts; a start of its own sets the names of its own targets once it has chosen them (setNames, in the run).
  const ownProject = projectOf(startEnv);
  // The rows of this start process: the ids, and the STARTED rows that become their result (src/start-live.js); startMany
  // makes one for all its projects.
  const rows = host.rows ?? makeRows({ stdout: proc.stdout, stderr: proc.stderr, env: startEnv });
  const printer = makeLogPrinter({
    format: options?.logFormat ?? DEFAULT_FORMAT, project: ownProject, several: host.several === true, verbose, ruleText: ruleLookup(startEnv),
  });
  if (host.logNames !== undefined) printer.setNames(host.logNames);
  // The table of the opening part, only in the default format (no --log-format): the one of startMany, shared by its
  // projects, else one of this start, made once its targets are chosen. null with --log-format: no table then, and each line is a log line.
  const tabled = options?.logFormat === undefined;
  let table = tabled ? host.table ?? null : null;
  const alive = { stdout: true, stderr: true };
  let stopping = false;
  let closeReason = null;
  let wake;
  const stopRequested = new Promise((resolve) => { wake = resolve; });
  // The page of --view: the one startMany opened and gave in host.webPage (null when it did not open), else, with
  // options.web, the one this start opens in the run; null without --view. ownsWeb: this start ends it.
  let web = host.webPage ?? null;
  const ownsWeb = options?.web === true && host.webPage === undefined;
  // The rule test of the page (src/rule-tester.js): the router of the lines of a page this start opens, else the one of
  // startMany (host.webPage.register). The tester of this project is registered when the page hears of the project, and
  // taken away when the start ends. It only reads: it decides on the record of an open target, as a call is decided.
  const testRouter = ownsWeb ? makeTestRouter({ send: (line) => web?.send(line) }) : null;
  const registerTester = testRouter?.register ?? host.webPage?.register;
  let unregisterTester = () => {};
  // ctx.signal of each open: it fires when a stop is asked, so that an open that waits can end.
  const signals = stopSignals();
  // The terminal of the questions: startMany gives the one its projects share, else this start makes its own. A stop
  // tells it, so that nothing is asked after it.
  const terminal = host.terminal ?? rows.guard(makeTerminal({ input: proc.stdin, output: proc.stderr, signals: proc }));
  // ended is true when the run ended on its own and only its clean-up asks the stop: the terminal, which startMany shares,
  // is not stopped then, so another project at a question hears its own stop before that question ends. host.ended,
  // which only startMany gives, is called then, before the clean-up runs, so that every other project stops at once. It
  // is told whether any target, or any port of the owner, is open: with --all-projects, a project that opened none is
  // left out and stops nobody.
  const requestStop = (reason, ended = false) => {
    if (reason !== undefined && closeReason === null) closeReason = reason;
    if (stopping) return;
    stopping = true;
    // The screen of --interactive gives the terminal back first: CLOSING and the rows after it are lines on the screen.
    if (!ended) host.screen?.close();
    signals.fire();
    // A stop ends the table without a summary: every line after it is a log line. A run that ended on its own leaves it
    // to the other projects of startMany; its clean-up finishes its own part (finishTable).
    // The page is told of a stop that was asked, not of a run that ended on its own and leaves the others to run.
    if (!ended) web?.send({ stopping: true });
    if (!ended) table?.close();
    if (ended) host.ended?.(slots.some((slot) => slot.state === 'open') || (owners !== null && owners.count() > 0));
    else terminal.stop();
    wake();
  };
  // startMany stops a session with a close reason of its own, such as another project stopped.
  if (host.stop !== undefined) host.stop.then(requestStop);
  // A write that throws stops the run: its output is closed. A log line, whole true, goes to the stream as one whole
  // line: to a LineStream of startMany through its writeWhole, past the prefix of the project, as the line names the
  // project itself; any other line gets the prefix.
  // The stream that a line is written through, and whose width and colour it takes: the stream of the process, or, for a
  // start of a plain process, the one of the rows, which counts what is written to it. A stream of startMany (a LineStream)
  // already writes through the rows of startMany.
  const shaped = (name) => (typeof proc[name].writeWhole === 'function' ? proc[name] : rows.stream(name));
  // fn runs unless the stream is closed; a throw closes it and stops the run. Gives what fn gave, else false.
  const attempt = (name, fn) => {
    if (!alive[name]) return false;
    try {
      return fn();
    } catch {
      alive[name] = false;
      requestStop('output closed');
      return false;
    }
  };
  const write = (name, text, whole = false) => attempt(name, () => {
    if (whole) rows.text(name, text);
    else shaped(name).write(text);
  });
  const say = (text) => write('stderr', `${text}\n`);
  const out = (text) => write('stdout', text);
  // The lines of this project are rows of the table while it runs and until this project has opened its targets; with
  // startMany the table runs on for the other projects, and the later lines of this one are log lines.
  let ownRowsDone = false;
  const tableRows = () => table?.running === true && !ownRowsDone;
  // ctx.say of the open of one target: a line about it on stderr, said of the printer, never clipped and never in the
  // audit log. The kind may keep it and call it later. While the table runs, also for the other projects of startMany once the rows of this one are done, a line
  // that the kind marks as the output of another program (how.output, such as the stderr of an MCP server) is cut at the
  // width of stderr, so that it cannot wrap among the rows; every other line, which the owner may have to act on, is
  // never cut.
  const sayAbout = (kind, t) => (text, how) => {
    const said = { kind: kind.label, target: t.name, text };
    const ts = new Date().toISOString();
    const width = how?.output === true && table?.running === true ? logOptionsFor(shaped('stderr'), env).width : undefined;
    const id = tableRows() ? undefined : rows.id();
    const line = id === undefined
      ? table.said(said, { project: ownProject, width })
      : printer.said({ ts, ...said }, { width, showId: rows.isTerminal('stderr') });
    if (id !== undefined) rows.record({ id, said: { ts, ...said }, project: ownProject });
    write('stderr', `${line}\n`, true);
  };

  const onSigint = () => requestStop('Ctrl-C');
  const onSigterm = () => requestStop('terminated');
  const onSighup = () => requestStop('terminal closed');
  const onStdoutError = () => {
    alive.stdout = false;
    requestStop('output closed');
  };
  const onStderrError = () => {
    alive.stderr = false;
    requestStop('output closed');
  };

  // One slot per selected target, in selection order (the kinds in list order, then the targets of a kind in the order
  // of the selection), made before the first open: { kind, target, key, route, prepared, state, opened, secrets, signal,
  // record, item, refusal, generation, warnings, earlier }. kind is the kind object and key is KIND:NAME; route and prepared are what the
  // run found for it. state is skipped until the open loop opens it, then open. After that only a reconnect changes it:
  // connecting while it runs, then open or skipped. opened, secrets, signal (the stop signal given to that open) and
  // refusal are set when it opens, record when the records are made and item when the health loop starts; a reconnect
  // sets them again for its new entry, or sets them all to null when its open failed. generation is 0, and each
  // reconnect adds one, so that a health check that began before it can tell. warnings: the texts of the WARN lines that
  // can be the result of the last reconnect that opened the slot, in order (see openedAgain). earlier: the texts of the
  // WARN lines of that reconnect that the command gets before its result, in the order written: the counted ones but
  // the result, and the warnings of short secrets. server: for a target with uriEnv of postgres, mysql or redis, the
  // server of its last open left open (serverAddressOf, src/server-change.js), only in memory; null for any other target.
  const slots = [];
  // The reconnects that run, each one's promise, so that a stop waits for them; quiet is set once the stop no longer
  // waits for them, and from then on a reconnect writes no line and no audit entry.
  const reconnects = new Set();
  let quiet = false;
  // The credential variables read at start, and the sources of the secrets once the run made them: both are cleared
  // when the run ends, whichever way it ends. kept holds what a variable gave for a secret of a selected target, for a
  // reconnect: it is filled when held is cleared after the opens, and cleared when the run ends.
  const held = new Map();
  let kept = new Map();
  // reviewerKeys: what the lookup of start gave for the key of each reviewer it looked up, by the reviewer's name, kept
  // for the run and cleared when it ends; a reconnect does not look a reviewer's key up again.
  const reviewerKeys = new Map();
  let sources = null;
  let follower = null;
  let reviewStart = null;
  // reviewRuns: true once the review service started; a reconnect gives a target its review only then.
  let reviewRuns = false;
  let callStart = null;
  let controlStart = null;
  let pending = null;
  let cleanupPromise = null;
  let exitCode = 0;
  let owns = false;
  let auditFile = null;
  let healthTimer = null;
  let healthRun = null;
  let closingShown = false;
  let closedShown = false;
  // The session record once it is made, { dir, session }, written only by writeSessionFiles; and sessionLive, set once
  // the session file is written and the health loop runs: from then on a refusal is shown and written at once.
  let sessionOut = null;
  let sessionLive = false;
  // firstWritten is true once the session record was first written; stale is true when a record was made down after that
  // and before sessionLive was set, so the record must be written again then.
  let firstWritten = false;
  let stale = false;
  // The shared connections of the service tunnels of this start, once the selection is known. Only openFirstServers
  // and a reconnect (masters.openAgain) open one; the stop closes them all (closeAll), after the wait for reconnects.
  let masters = null;
  // The private files of secrets that are whole files (src/secret-file.js), once the sources are made.
  let privateFiles;
  // The helper of the saved ssh passwords of this run (openAskpass), or null; closed by cleanup.
  let askpassRun = null;
  // The promise of askpassRun while it is made, so that cleanup closes a helper that arrives late.
  let askpassStart = null;
  // The ports of the owner of this start (ownerPorts of src/owner-ports.js), once masters is made.
  let owners = null;
  // The ports of the port forwards of this start, once the selection is known.
  let forwardPorts = [];
  const counts = { ok: 0, failed: 0, denied: 0 };

  const record = (entry) => {
    const full = { ts: new Date().toISOString(), ...entry };
    if (owns && auditFile !== null) {
      try {
        appendAudit(auditFile, full);
      } catch {
        // the log is best effort
      }
    }
    return full;
  };
  // The line of an entry, as wide and coloured as the stream it goes to allows, read for each line: a row of the table
  // while it runs, for a line of a target, else a log line.
  const show = (full, stream = 'stderr', given) => {
    const shape = logOptionsFor(shaped(stream), env);
    const asRow = tableRows() && TABLE_EVENTS.has(full.event);
    const id = asRow ? undefined : given ?? rows.id();
    const line = asRow
      ? table.row(full, { project: ownProject, ...shape })
      : printer.line(full, { ...shape, showId: rows.isTerminal(stream) });
    rows.record({
      id, entry: full, project: ownProject, stream,
    });
    write(stream, `${line}\n`, true);
  };
  // The OPENING entry goes to the log file only: its line on the screen is the one of openTarget's opening.
  const lifecycle = (entry, stream = 'stderr') => {
    const full = record(entry);
    if (entry.event !== 'target_opening') show(full, stream);
  };
  // opening of openTarget: the OPENING line of a target on the screen, as a row of the table or a log line, its time
  // the time it is shown, never in the log file; exclusive keeps it out of a question of the terminal, with line, so that
  // the screen of start --interactive does not step aside for it (any other terminal ignores it). The
  // stop signal of the open ends its notice: no OPENING line after a stop, also at a reconnect.
  const opening = {
    show: (entry) => show({ ts: new Date().toISOString(), ...entry }),
    ms: limits.openingMs,
    exclusive: (fn) => terminal.exclusive(fn, { line: true }),
  };
  // This project's part of the table is done. The project of startMany that finishes last writes the summary, which
  // counts the rows of every project. Gives the wait until every project finished, or the table ended.
  const finishTable = () => {
    if (table === null) return Promise.resolve();
    return table.finish(ownProject, (text) => write('stderr', text, true));
  };

  const announceClosing = () => {
    if (closingShown) return;
    closingShown = true;
    if (host.several !== true) host.screen?.close();
    lifecycle({ event: 'session_closing', message: closeReason });
  };
  const announceClosed = () => {
    if (!closingShown || closedShown) return;
    closedShown = true;
    const total = counts.ok + counts.failed + counts.denied;
    lifecycle({
      event: 'session_end',
      ok: counts.ok,
      failed: counts.failed,
      denied: counts.denied,
      message: `${total} calls: ${counts.ok} ok, ${counts.failed} failed, ${counts.denied} denied`,
    });
  };

  // The STARTED row of a call, at once on a terminal and in no other output: it takes an id that the row of the result
  // keeps, and the row of the result takes its place when that is sure.
  const showStarted = (entry) => {
    if (!rows.isTerminal('stdout') || options?.logFormat?.json === true || typeof entry.callId !== 'string') return;
    const id = rows.id();
    const text = printer.line(entry, { ...logOptionsFor(shaped('stdout'), env), showId: true });
    rows.record({
      id, entry, project: ownProject, stream: 'stdout',
    });
    attempt('stdout', () => rows.started('stdout', {
      callId: entry.callId, id, text, ts: entry.ts,
    }));
  };
  // The result of a call: in the place of its STARTED row, with the time of its start, when that is sure; else a new
  // row with the id of the call.
  const showResult = (entry) => {
    const slot = typeof entry.callId === 'string' ? rows.take(entry.callId) : null;
    if (slot === null) {
      show(entry, 'stdout');
      return;
    }
    const text = printer.line({ ...entry, ts: slot.ts }, { ...logOptionsFor(shaped('stdout'), env), showId: true });
    rows.record({
      id: slot.id, entry, project: ownProject, stream: 'stdout',
    });
    if (alive.stdout && !attempt('stdout', () => slot.replace(text))) show(entry, 'stdout', slot.id);
  };
  const onEntry = (entry) => {
    // The rows that ksproxy expose writes, beside the lists that an agent asked for.
    if (['list', 'session_exposed', 'session_unexposed'].includes(entry.event)) {
      show(entry, 'stdout');
      return;
    }
    if (entry.event === 'call_start') {
      showStarted(entry);
      return;
    }
    if (entry.event !== undefined && entry.event !== 'call') return;
    if (entry.decision === 'refused') counts.denied += 1;
    else if ((entry.spawnError ?? null) !== null || entry.timedOut === true || entry.exitCode !== 0) counts.failed += 1;
    else counts.ok += 1;
    showResult(entry);
  };

  // One opened target of a kind that has close, bounded by the kind's closeMs unless host.limits names the kind's closeLimit.
  const closeOne = (kind, o) => closeTarget(kind, o, env, limits, privateFiles);

  const cleanup = () => {
    if (cleanupPromise) return cleanupPromise;
    requestStop(undefined, true);
    // A run that ended before its summary: its own table ends without one; its part of a shared table is done, so that
    // no other project waits for it (startMany holds it until the left out line of a project left out), and startMany
    // has ended that table when this run failed.
    if (host.table === undefined) table?.close();
    else finishTable();
    cleanupPromise = (async () => {
      // Once the stop is asked, the control socket before the other steps: no reconnect request is taken from now on.
      // Then the health round and the call service, as before: no new call is taken, and a call in flight is ended by the
      // stop. Then every reconnect that runs, at most reconnectStopMs: its open sees the stop signal, and it closes what
      // it holds. Past that wait it writes nothing more.
      if (controlStart) await bounded(controlStart.then((server) => server.close()), 2000);
      clearInterval(healthTimer);
      healthTimer = null;
      const running = healthRun;
      if (running) await bounded(running, limits.healthWaitMs);
      if (callStart) await bounded(callStart.then((server) => server.close()), 2000);
      await bounded(Promise.allSettled([...reconnects]), limits.reconnectStopMs);
      quiet = true;
      if (follower) {
        try {
          follower.stop();
        } catch {
          // best effort
        }
      }
      if (reviewStart) await bounded(reviewStart.then((server) => server.close()), 2000);
      // The proxies of the forwards first, so that no stream outlives the cluster it goes through; then each target's
      // kind, then its tunnel; then the shared connections, after their opens ended, before the socket folder is emptied.
      if (owners !== null) await owners.closeAll();
      if (masters !== null) await masters.closeForwards();
      await Promise.all(slots.filter((slot) => slot.state === 'open' && (slot.kind.close !== undefined || slot.opened.tunnel !== undefined))
        .map((slot) => closeOne(slot.kind, slot.opened)));
      if (masters !== null) await masters.closeAll();
      // Whatever private file is still there, and nothing is written from now on.
      privateFiles?.close();
      if (askpassStart !== null) {
        const made = await askpassStart.catch(() => null);
        if (made !== null) await made.close();
      }
      if (!owns) return;
      try {
        clearSession(sessionDirOf(env));
      } catch {
        // best effort
      }
      // clearSession removes session.json only: the bundle of the extra CAs goes here.
      removeBundle(sessionDirOf(env));
      emptyDirectory(socketDirOf(env));
    })();
    return cleanupPromise;
  };

  let fatalSeen = false;
  let fatalFlow = null;
  let signalFatal;
  const fatalArrived = new Promise((resolve) => { signalFatal = resolve; });
  const onFatal = (err) => {
    if (fatalSeen) return;
    fatalSeen = true;
    exitCode = 1;
    if (!closingShown) closeReason = `error: ${err?.message ?? err}`;
    requestStop();
    announceClosing();
    fatalFlow = (async () => {
      await cleanup();
      announceClosed();
      if (pending) await Promise.allSettled([pending]);
    })();
    signalFatal();
  };

  proc.on('SIGINT', onSigint);
  proc.on('SIGTERM', onSigterm);
  proc.on('SIGHUP', onSighup);
  proc.on('uncaughtException', onFatal);
  proc.on('unhandledRejection', onFatal);
  proc.stdout.on('error', onStdoutError);
  proc.stderr.on('error', onStderrError);

  // The refusal of one target as this run opens it: onRefused, given to its open as ctx.onRefused, is told the reason
  // when the target's server refuses its credential. Only the first reason of REFUSED_REASONS counts, and nothing
  // counts once a stop was asked. Before the records are made the reason is only kept: the record is made down when it
  // is made. Once the entry has its record, the record is made down at once. Until sessionLive is set (the file written
  // and the health loop running) nothing more happens now: the item is made refused when the loop starts, the file is
  // written again if it was already written, and the DOWN line follows. After it: the health item marked so that the
  // loop passes over it, the DOWN line with the reason, and the session record written again through
  // writeSessionFiles, without the files of the kinds. A target that did not open has no record, and its refusal does
  // nothing. The slot of a target that opened holds the refusal of its entry. A reconnect retires the refusal of the
  // entry it closes (retired): from then on it does nothing.
  const refusalFor = (kind, t) => {
    const refusal = {
      kind: kind.label, name: t.name, reason: null, record: null, item: null, retired: false,
    };
    refusal.onRefused = (reason) => {
      if (stopping || refusal.retired || refusal.reason !== null || !REFUSED_REASONS.includes(reason)) return;
      refusal.reason = reason;
      if (refusal.record === null) return;
      markRefused(refusal);
      if (!sessionLive) {
        if (firstWritten) stale = true;
        return;
      }
      refusal.item.up = false;
      refusal.item.refused = true;
      showRefused(refusal);
      writeSessionFiles({ kinds: [] });
    };
    return refusal;
  };
  // The record of a refused target in session.json: state down and the reason; no other field changes.
  const markRefused = (refusal) => {
    refusal.record.state = 'down';
    refusal.record.reason = refusal.reason;
  };
  const showRefused = (refusal) => lifecycle({
    event: 'target_down', kind: refusal.kind, target: refusal.name, message: refusal.reason,
  });

  // The names of the files that each kind gave at its last write, so that a file it no longer gives is removed.
  const kindFiles = new Map();
  // The one writer of the session record, from the slots: session.targets becomes the records of the slots that have
  // one, in selection order: the open slots, and a connecting slot that was open before its reconnect, whose record
  // is written with the state connecting; then the files of each kind in kinds, in the order given, from sessionFiles
  // of the kind with the opened entries of its open slots (also none) and { env }, and a file that the kind
  // gave at its last write and gives no more is removed; then AGENT.md; then session.json, last. The other fields of
  // the session object stay as they were made. Nothing is written when a stop was asked by the time it begins:
  // cleanup removes session.json, and a write after it would leave a stale file. A stop that comes in the middle of a
  // write does not cut that write short; cleanup removes session.json after it, as before.
  const writeSessionFiles = ({ kinds }) => {
    if (stopping) return;
    const { dir, session } = sessionOut;
    if (session.forwards !== undefined) session.forwards = owners.list();
    session.targets = slots.filter((slot) => slot.record !== null)
      .map((slot) => (slot.state === 'connecting' ? { ...slot.record, state: 'connecting' } : slot.record));
    const open = slots.filter((slot) => slot.state === 'open');
    for (const kind of kinds) {
      if (kind.sessionFiles === undefined) continue;
      const entries = open.filter((slot) => slot.kind === kind).map((slot) => slot.opened);
      const files = kind.sessionFiles(entries, { env });
      const names = new Set(files.map((file) => file.name));
      for (const name of kindFiles.get(kind) ?? []) {
        if (!names.has(name)) fs.rmSync(path.join(dir, name), { force: true });
      }
      kindFiles.set(kind, names);
      for (const file of files) writeFileAtomic(path.join(dir, file.name), file.text);
    }
    writeFileAtomic(path.join(dir, 'AGENT.md'), agentMdText(session));
    writeSession(dir, session);
  };

  // The health item of an open slot, kept in the slot and in its refusal: up when its record is up, refused when its
  // refusal has a reason. startHealth makes one for each open slot, and a reconnect one for its new entry.
  const healthItem = (slot) => {
    slot.item = {
      of: slot.kind,
      kind: slot.kind.label,
      name: slot.target.name,
      target: slot.record,
      opened: slot.opened,
      secrets: slot.secrets,
      up: slot.record.state === 'up',
      refused: slot.refusal.reason !== null,
      tunnel: tunnelControl(slot.opened),
    };
    slot.refusal.item = slot.item;
  };

  const startHealth = () => {
    const every = healthEvery(env);
    // One item for each open slot, kept in the slot and in its refusal. An item of a refused target has refused true,
    // and up false as its record is down.
    for (const slot of slots) {
      if (slot.state === 'open') healthItem(slot);
    }
    // A target with a tunnel asks its shared connection first, on every round: while that check fails the target is
    // down, its listener takes no connection and its kind is not asked; once a check passes again it is no longer
    // down, unless its control was closed (tunnelChecked). Then a kind with probe is asked with the target's secrets and its opened entry, while the listener's gate
    // is held; every other target goes through targetState.
    const stateNow = async (item) => {
      if (item.tunnel !== undefined) {
        if (tunnelChecked(item.tunnel, await item.tunnel.check())) return TUNNEL_GONE;
      }
      if (item.of.probe === undefined) return stateOf(item.target, env);
      const release = holdTunnel(item.opened);
      try {
        return await item.of.probe(item.target, { env, secrets: item.secrets, opened: item.opened });
      } finally {
        release();
      }
    };
    const downText = (item, state) => (state === TUNNEL_GONE
      ? item.tunnel.gone(item.name)
      : item.of.downMessage(item.target, state, item.opened));
    // Each round walks the slots in selection order. A slot that is not open is passed over. A refused item is passed
    // over, before its check and after it (a refusal can come while it is checked): its one DOWN line is the refusal's,
    // and no UP follows.
    // A reconnect that began while a slot was checked changed its generation: that result is of the old entry, and is
    // dropped, with no line and nothing set on the new item.
    const checkOnce = async () => {
      for (const slot of slots) {
        if (stopping) return;
        if (slot.state !== 'open') continue;
        const { item, generation } = slot;
        if (item.refused) continue;
        let state;
        try {
          state = await stateNow(item);
        } catch {
          continue;
        }
        if (stopping) return;
        if (slot.generation !== generation) continue;
        if (item.refused) continue;
        const up = state === 'up';
        if (up === item.up) continue;
        item.up = up;
        if (up) {
          lifecycle({
            event: 'target_recovered',
            kind: item.kind,
            target: item.name,
            message: item.of.backMessage,
          });
        } else {
          lifecycle({
            event: 'target_down', kind: item.kind, target: item.name, message: downText(item, state),
          });
        }
      }
      await owners.check();
    };
    healthTimer = setInterval(() => {
      if (healthRun !== null || stopping) return;
      const current = checkOnce().catch(() => {}).finally(() => {
        if (healthRun === current) healthRun = null;
      });
      healthRun = current;
    }, every);
    healthTimer.unref();
  };

  // The open of a kind: one that ends ok once a stop was asked is closed through closeFn, when the kind has close, and
  // gives late. It is kept in pending, which the fatal path waits for. That wait matters for the open loop only: a
  // reconnect runs once the opens are done, while the run waits for the stop, so the run ends first on the fatal path,
  // and the open of a reconnect never replaces the pending of the open loop.
  const openGuarded = (openFn, closeFn) => {
    const p = (async () => {
      const r = await openFn();
      if (closeFn !== undefined && r.ok && stopping) {
        await closeFn(r);
        return { ok: false, late: true };
      }
      return r;
    })();
    pending = p;
    const clear = () => {
      if (pending === p) pending = null;
    };
    p.then(clear, clear);
    return p;
  };
  // The lines and audit entries of a reconnect: none once the stop no longer waits for it. reconnectSay is the ctx.say
  // of the open of a reconnect: sayAbout, silent once a stop has begun, as what an open says then (such as the login
  // was not remembered, after the stop ended a question) is said after CLOSING and is not about the reconnect's end.
  const reconnectLine = (entry) => {
    if (!quiet) lifecycle(entry);
  };
  const reconnectSay = (kind, t) => {
    const said = sayAbout(kind, t);
    return (text, how) => {
      if (!stopping) said(text, how);
    };
  };

  const run = async () => {
    // The project of this run, or null. A value that breaks the rule throws here, before any file is read or written:
    // the run rejects and start rejects with it.
    const project = projectOf(env);
    // The page of --view hears where each secret of this start came from: only names, sources and dates (origins of the
    // sources, never a value), the user-name variables of the targets left out. Each line holds every name told so far,
    // a later origin of a name (a reconnect) replacing the earlier one. Nothing is computed without a page.
    const toldOrigins = new Map();
    const userNames = new Set();
    // Tells the page what a function gives, which may throw too (origins, send). Whatever fails is dropped: the page never
    // stops start, and what follows (the clear of the sources) always runs.
    const tellPage = (what) => {
      try {
        what();
      } catch {
        // dropped
      }
    };
    const tellSecrets = (origins) => tellPage(() => {
      for (const one of origins()) toldOrigins.set(one.name, one);
      web.send({ secrets: { project, items: [...toldOrigins.values()] } });
    });
    // Who can change the inventory is checked before anything else is read, asked or opened. A start of startMany, which
    // checked every file of its projects and said the one WARN, does not say them again.
    if (host.permissionsChecked !== true) {
      const access = checkAccess([project], env, host.access);
      if (access.refusal !== null) {
        for (const line of access.refusal) say(line);
        return 1;
      }
      if (access.warn) say(`WARN ${CAN_CHANGE}`);
    }
    let inventory;
    try {
      inventory = loadInventory(inventoryPath(env), initCommand(env));
    } catch (err) {
      if (err instanceof InventoryError) {
        say(err.message);
        return 1;
      }
      throw err;
    }
    // The files that the inventory names and that ksproxy trusts (extra CA files, known hosts files) are held to the same rule.
    const named = checkNamed([inventory], host.access);
    if (named.refusal !== null) {
      for (const line of named.refusal) say(line);
      return 1;
    }
    // The credentials are read once, here, and the run goes on with an environment that no longer holds them.
    const credentials = credentialVariables(inventory);
    for (const name of credentials) held.set(name, env[name]);
    env = withoutVariables(env, credentials);

    const sessionDir = sessionDirOf(env);
    const socketDir = socketDirOf(env);
    const existing = liveSession(sessionDir);
    if (existing) {
      say(`a session is already running (pid ${existing.pid}); stop it with Ctrl-C in its terminal`);
      return 1;
    }
    // The extra CA files of the inventory and of --extra-ca-file are trusted by the whole process before anything is
    // touched, each line said as [trust] LINE, cleaned by sanitizeForTerminal: the name of a certificate comes from its
    // file. startMany has already trusted those of all its projects once, and gives the result as host.extraCaResult.
    // trusted.result is null without any file, else the default CAs of before, the system's CAs and the certificates
    // added.It is said also when a later step fails, the read of the
    // system's CAs, since the CAs were added all the same; then the error.
    const extraCaFiles = host.extraCaFiles ?? [];
    const trusted = host.extraCasApplied === true ? { result: host.extraCaResult } : trustCas(
      [...inventory.extraCaFiles, ...extraCaFiles],
      {
        tlsModule: host.tlsModule, say: (line) => say(`[trust] ${sanitizeForTerminal(line)}`), now: new Date(),
      },
    );
    if (trusted.error !== undefined) {
      say(trusted.error);
      return 1;
    }
    owns = true;
    clearSession(sessionDir);
    // The private files that a killed start left.
    removeSecretFiles(sessionDir);
    // The programs that a killed ksproxy of any project left are ended first (src/started.js).
    for (const line of await endLeftovers(env, proc.pid)) say(line);
    // What a killed ksproxy doctor left in the root state folder goes first, with the lines of the kinds, as below.
    for (const line of await reapDoctorFolders(env, proc.pid)) say(line);
    // What a killed run left is cleaned in reverse list order: the cluster proxies are stopped before the sockets are closed.
    for (const kind of [...KINDS].reverse()) {
      if (kind.reapStale === undefined) continue;
      for (const line of await kind.reapStale({ socketDir, env })) say(line);
    }
    emptyDirectory(socketDir);

    // The page of --view: after the arguments and the inventory are accepted, before the picker and the first question.
    if (ownsWeb) {
      web = await openWebPage({
        env,
        open: host.openPage,
        say,
        stopped: () => stopping,
        stop: stopRequested,
        onLine: testRouter.onLine,
        onAddress: (web) => host.screen?.connect({ web: web ?? 'ended' }),
      });
      // A stop during the wait ends the run as a stop at the picker does, with no question asked.
      if (stopping) {
        say('nothing selected');
        return 1;
      }
    }
    const chosen = await chooseTargets(inventory, options, proc, pick);
    if (chosen.error) {
      say(chosen.error);
      return 1;
    }
    const { selection } = chosen;
    // The widths of the log lines: the names that startMany gave stay, else those of the targets chosen here.
    if (host.logNames === undefined) printer.setNames(chosenNames(project, selection));
    if (tabled && table === null) table = makeStartTable({ targets: chosenNames(project, selection), projects: [project] });
    host.screen?.targets(chosenNames(project, selection));
    // Every other inventory file is read once, before any target opens: for the files that hold credentials in each of
    // them, and with every other live session for the ports.
    const inventories = otherInventories(env);
    const { files, problem: secretFilesProblem } = everySecretFile(inventory, inventories);
    // startMany adds the TLS key file of its listener, and the files of --extra-ca-file come last: no local target may
    // reach them either. The extra CA files of the inventories are among files already.
    const secretFiles = [...files, ...(host.secretFiles ?? []), ...extraCaFiles.map((entry) => entry.path)];
    const ports = usedPorts(env, inventories);
    // A name that no variable gives comes from its command, the store or one question, see src/secret-sources.js. A
    // command and a keychain program get no credential variable of any valid inventory file (everyCredential of
    // src/projects.js), nor, from startMany, of its projects. startMany gives one store to all its projects; a start
    // of its own makes it here.
    const bare = withoutVariables(env, [...(host.allCredentials ?? []), ...everyCredential(env, inventories)]);
    const vault = host.vault ?? vaultAccess({ env: bare, terminal });
    privateFiles = privateFilesIn(sessionDir, { env: bare });
    sources = secretSources({
      held,
      commands: inventory.secrets,
      refs: referencesOf(inventory),
      commandEnv: bare,
      vault,
      terminal,
      ask: true,
      label: host.terminalLabel,
      signal: signals.signal(),
      say,
    });
    // ctx.login, for a kind that logs in through the browser: the store, the terminal, the label of the project and
    // the project, and the opener of the browser (host.openBrowser of a test, else the real one), started with the
    // environment of a credential command, bare, which holds no credential variable.
    const opener = host.openBrowser ?? openBrowser;
    const login = {
      vault, terminal, label: host.terminalLabel ?? '', project, browser: true, openBrowser: (address) => opener(address, { env: bare }),
    };
    if (KINDS.every((kind) => selection[kind.key].length === 0) && selection[FORWARD_KEY].length === 0) {
      say('nothing selected');
      return 1;
    }
    // This project starts: the page hears of it before its first target, and its tests go to this start. A target of
    // the test is the record of its slot while the slot is open: the very object that ksproxy mcp reads back from the
    // session file, and that answerCall decides on for a brokered kind.
    web?.send({ project });
    if (web !== null && registerTester !== undefined) {
      const targetOf = (kindKey, name) => {
        const slot = slots.find((one) => one.key === `${kindKey}:${name}`);
        if (slot === undefined) return null;
        return slot.state === 'open' && slot.record !== null ? { state: 'open', target: slot.record } : { state: slot.state };
      };
      unregisterTester = registerTester(project ?? PROJECT_DEFAULT, (request) => answerTest(request, { env, targetOf }));
    }

    ensureStateDir(env, project);
    ensureDir(socketDir);
    ensureDir(sessionDir);
    ensureDir(logDirOf(env));
    auditFile = auditLogPath(env);
    adoptOldLogs(sessionDir, auditFile);
    emptyDirectory(sessionDir);
    rotateAudit(auditFile, limits.logBytes);
    // The rules of every target of the inventory go into the rules history, which only shows them: a failed write is one
    // WARN, and the start goes on. The inventory is read once, above; a reconnect never reads it again.
    try {
      recordRules(env, inventory, { version: SERVER_INFO.version });
    } catch (err) {
      say(`WARN could not write the rules history: ${sanitizeForTerminal(err.message)}`);
    }
    // The bundle of the extra CAs for psql and mysql, written before any target opens and removed by cleanup: the
    // default CAs of before, then the system's CAs, then the extra ones, each once, mode 0600. null without any extra
    // CA file, and nothing is written.
    const extraCaBundle = writeBundle(sessionDir, trusted.result);

    // Socket paths are checked kind by kind in list order, then the review socket; the first error stops.
    let prepared;
    try {
      prepared = prepareTargets(selection, env);
    } catch (err) {
      say(err.message);
      return 1;
    }
    // The routes of the service tunnels, and the sockets of their shared connections, checked before anything opens.
    const routes = routesOf(inventory, selection);
    // The routes through a cluster go to the proxy of its forwards: while the kubernetes target of that name is open,
    // when it is in the selection; else the cluster, a kubernetes target that is not picked or a new cluster of the port
    // forwards, is open for the port forwards only (own), and its tunnel needs a port that no other project names.
    // An agent can reach a cluster only as a kubernetes target of this start: movedWarning looks at those alone, by the
    // kubeconfig file, so a cluster that only the port forwards use gives a warning only when a picked target reaches it
    // through the same file.
    const ownClusters = [...new Set([...routes.values()].map((route) => route.kubernetes).filter((name) => name !== undefined))]
      .filter((name) => !selection.kubernetes.some((k) => k.name === name));
    // The saved passwords of the connections that start opens without a target of their own: the first servers
    // (openFirstServers) and the ssh tunnel of a cluster that is open for the port forwards only. Looked up and
    // remembered as the secrets of a target; the way out of a refused one is a line of start.
    const passwords = {
      privateFiles,
      askpass: () => askpassRun?.askpass ?? null,
      lookup: (name, label) => sources.lookup(name, label),
      remember: (names) => sources.remember(names),
      say,
      stopped: () => stopping,
    };
    masters = routeMasters(sharedMasters(env, passwords), clusterForwards({
      env,
      sessionDir,
      signal: signals.signal(),
      startMs: limits.forwardStartMs,
      passwords,
      places: (name) => placesThrough(routes, name),
      cluster: (name, again) => {
        const slot = slots.find((one) => one.kind.key === 'kubernetes' && one.target.name === name);
        if (slot !== undefined) return { target: slot.target, open: slot.state === 'open' };
        // At a reconnect the ports of the other files and live sessions are read again, as for a kubernetes target.
        const target = forwardCluster(inventory, name);
        const port = target.tunnel?.localPort;
        const used = again === true && port !== undefined ? usedPorts(env, otherInventories(env)) : ports;
        return {
          target, open: true, own: true, problem: portTaken(port, used) ?? undefined,
        };
      },
    }));
    // The ports on this machine that the port forwards of this start hold: the port of the owner of each, and the
    // tunnel of each cluster that is open for them only. session.json names them, so that another project does not take
    // one while this start runs.
    forwardPorts = [...new Set([
      ...selection[FORWARD_KEY].map((f) => f.localPort),
      ...ownClusters.map((name) => forwardCluster(inventory, name).tunnel?.localPort).filter((port) => port !== undefined),
    ])];
    // session.json follows each change of the state of a port, once it is written: as the line on the screen.
    owners = ownerPorts(selection[FORWARD_KEY], {
      masters,
      lifecycle: (entry) => reconnectLine(entry),
      record,
      opening,
      // At a reconnect the ports of the other files and live sessions are read again, as for a kubernetes target.
      taken: (port, again) => portTaken(port, again === true ? usedPorts(env, otherInventories(env)) : ports),
      moved: (route) => movedWarning(inventory, route, selection.kubernetes),
      signal: signals.signal(),
      changed: () => {
        if (sessionLive) writeSessionFiles({ kinds: [] });
      },
    });
    try {
      checkRouteSockets(routes, masters);
    } catch (err) {
      say(err.message);
      return 1;
    }
    // One slot per selected target, in the order start opens them; each one is skipped until it opens.
    for (const kind of KINDS) {
      for (const t of selection[kind.key]) {
        const key = `${kind.key}:${t.name}`;
        slots.push({
          kind,
          target: t,
          key,
          route: routes.get(key),
          prepared: prepared.get(kind.key).get(t.name),
          state: 'skipped',
          opened: null,
          secrets: null,
          signal: null,
          record: null,
          item: null,
          refusal: null,
          generation: 0,
          warnings: [],
          earlier: [],
        });
      }
    }
    // The open context of the target of a slot: what openTarget gets besides the kind and the target, with lookup,
    // which the caller gives: the sources of the run for the open loop, null for a reconnect, whose openFresh gives its
    // own. Its open gets a new signal of signals and a new refusal (refusalFor), whose onRefused goes to the open as
    // ctx.onRefused; a kind with close is closed again when a stop arrived while it opened. onOpened gives the slot the
    // opened entry, its secrets, that signal and that refusal; the caller makes the slot open. For a reconnect
    // (reconnecting), the lines go through reconnectLine, its say through reconnectSay, the context has reconnect: true,
    // and an open that failed once its stop signal fired is late.
    const openOptions = (slot, lookup, reconnecting = false) => {
      const { kind, target: t } = slot;
      const refusal = refusalFor(kind, t);
      const signal = signals.signal();
      return {
        tunnel: slot.route === undefined ? undefined : {
          route: slot.route, masters, stepMs: limits.tunnelStepMs, moved: movedWarning(inventory, slot.route, selection.kubernetes),
        },
        lookup,
        // The old fields of the entry are said once, at the start, never at a reconnect.
        oldFields: reconnecting ? [] : oldFieldWarnings(inventory, kind.key, t.name),
        ports,
        context: {
          env,
          sessionDir,
          privateFiles,
          secretFiles,
          secretFilesProblem,
          extraCaBundle,
          prepared: slot.prepared,
          signal,
          say: reconnecting ? reconnectSay(kind, t) : sayAbout(kind, t),
          login,
          ...(askpassRun === null ? {} : { askpass: askpassRun.askpass }),
          onRefused: refusal.onRefused,
          // Only at a reconnect: a kind may then do what the begin of start does not, such as end its ssh at a stop.
          ...(reconnecting ? { reconnect: true } : {}),
          // Only with -v: a kind may then say each request it makes to a server (the mcp kind does), to this terminal only.
          ...(verbose ? { verbose: true } : {}),
          // Only in the screen of start --interactive (host.screen): a kind may then run a program apart from the terminal,
          // as kubernetes runs its proxy in a process group of its own.
          ...(host.screen !== undefined ? { inScreen: true } : {}),
        },
        lifecycle: reconnecting ? reconnectLine : lifecycle,
        opening,
        // The opened entries of this kind in the session, in list order, with the new one of this slot: what the next
        // write of the session files of the kind holds, for the count of the UP line, such as the tools of an MCP server
        // after the cut at 1 MiB. At a reconnect the slot is connecting, and the entries of the other open slots count.
        countEntries: (opened) => slots.filter((other) => other.kind === kind && (other.state === 'open' || other === slot))
          .map((other) => (other === slot ? opened : other.opened)),
        // At a reconnect, an open that failed once its stop signal fired ended at the stop, whatever its text: it is late,
        // as one that opened during the stop, so the result is SKIPPED stopped for every kind, and no line or audit entry
        // of it comes after CLOSING. In the open loop a failed open is SKIPPED with its own text, also at a stop.
        open: async (call) => {
          const r = await openGuarded(
            call,
            kind.close === undefined ? undefined : (made) => closeOne(kind, { kind: kind.key, target: t, ...made.extras }),
          );
          return reconnecting && !r.ok && signal.aborted ? { ok: false, late: true } : r;
        },
        onOpened: (o, secrets) => {
          slot.opened = o;
          slot.secrets = secrets;
          slot.signal = signal;
          slot.refusal = refusal;
        },
      };
    };
    let firstServers = false;

    try {
      // The header of the table, before the first target opens: once for every project of startMany.
      // The helper of the saved ssh passwords, only when a login of the run would use one (passwordWanted).
      askpassStart = (host.openAskpass ?? openAskpass)({
        env, sessionDir, terminal, selection, routes, clusters: clustersOf(inventory, routes),
      });
      askpassRun = await askpassStart;
      const header = table?.header(logOptionsFor(shaped('stderr'), env)) ?? null;
      if (header !== null) write('stderr', `${header}\n`, true);
      for (const text of sharedOldFieldWarnings(inventory, slots.map((slot) => slot.target), selection[FORWARD_KEY])) say(`WARN ${text}`);
      for (const slot of slots) {
        if (stopping) break;
        // Before the first target with a route, every first server of this start, once.
        if (slot.route !== undefined && !firstServers) {
          firstServers = true;
          await openFirstServers(routes, masters, () => stopping);
          if (stopping) break;
        }
        const { kind, target: t } = slot;
        let result;
        try {
          result = await openTarget(kind, t, openOptions(slot, (name) => sources.lookup(name, t.name)));
        } catch (err) {
          // A kind whose open throws: a SKIPPED row with a fixed text for this target and each later one of its kind, so
          // that each has its row and is counted; the error itself ends the run, and only CLOSING says it. A target that
          // opened before the throw (onOpened set its entry) keeps the row it has, UP or WARN.
          for (const other of slots.slice(slots.indexOf(slot) + (slot.opened === null ? 0 : 1))) {
            if (other.kind === kind) {
              lifecycle({
                event: 'target_skipped', kind: kind.label, target: other.target.name, message: KIND_FAILED_WHY,
              });
            }
          }
          throw err;
        }
        if (result.late) break;
        if (result.opened === undefined) continue;
        slot.state = 'open';
        slot.server = serverAddressOf(kind, t, () => addressOf(kind, t, slot.secrets));
        // A typed value is remembered only now that its target opened, with UP or a WARN.
        if (kind.secrets !== undefined) {
          await sources.remember(kind.secrets(t).env.filter((name) => !result.unusedSecrets.includes(name)));
        }
      }

      // The ports of the owner, below the targets; then the warning of each open target that uses the entry of one.
      await owners.openAll(() => stopping);
      for (const slot of slots) {
        const forward = slot.route?.forward;
        if (slot.state !== 'open' || !owners.opened(forward)) continue;
        lifecycle({
          event: 'target_warn', kind: slot.kind.label, target: slot.target.name, message: sharedWarning(forward),
        });
      }

      if (stopping) {
        announceClosing();
        await cleanup();
        announceClosed();
        return exitCode;
      }
      // The open slots, in selection order: the order of the opens, of the records and of the reviews.
      const open = slots.filter((slot) => slot.state === 'open');
      if (open.length === 0 && owners.count() === 0) {
        say('nothing could be opened');
        return 1;
      }

      const reviewed = new Map();
      // The entry of a reviewed target, as the review service reads it at each request, the same at the begin and at a
      // reconnect: by KIND:NAME, the kind key, the name, the reviewer, its key (null for a reviewer without keyEnv) and
      // the review settings of the target.
      const putReviewed = (kindKey, t, reviewer, key) => reviewed.set(`${kindKey}:${t.name}`, {
        kind: kindKey, name: t.name, reviewer, key, review: t.review,
      });
      for (const { opened: o } of open) {
        const { review } = o.target;
        if (!review) continue;
        const reviewer = inventory.reviewers[review.reviewer];
        let key = null;
        if (reviewer.keyEnv !== null) {
          // Looked up once per name; nothing checks a key at start, so a typed one is remembered at once.
          const got = await sources.lookup(reviewer.keyEnv, `the reviewer ${reviewer.name}`);
          // A stop asked by the time of the answer: no other key is looked up, and no line shows that answer.
          if (stopping) break;
          reviewerKeys.set(reviewer.name, got);
          if (got.error !== undefined) {
            lifecycle({
              event: 'target_warn', kind: logKind(o.kind), target: o.target.name, message: `review is off: ${got.error}`,
            });
            continue;
          }
          await sources.remember([reviewer.keyEnv]);
          // A stop asked while the key was remembered: no other key is looked up.
          if (stopping) break;
          key = got.value;
        }
        putReviewed(o.kind, o.target, reviewer, key);
      }
      // The page hears the sources of the secrets before they are cleared, and the names of the store once, after the last
      // project (a start that startMany runs leaves that to startMany): null while the store is locked, never a question.
      if (web !== null) {
        for (const { kind, target: t } of slots) {
          if (kind.secrets !== undefined) for (const name of kind.secrets(t).users ?? []) userNames.add(name);
        }
        tellSecrets(() => sources.origins(userNames));
        if (ownsWeb) tellPage(() => web.send({ remembered: vault.namesIfOpen() }));
      }
      // Only the secrets of the opened targets and the keys of their reviewers are kept, and in kept, for a reconnect, the
      // value that a variable gave for a secret of each selected target, also a skipped one: nothing that a command, the
      // store or a question gave.
      kept = keptValues(slots, held, [...routes.values(), ...clustersOf(inventory, routes).map((cluster) => cluster.tunnel ?? {})]);
      held.clear();
      sources.clear();
      if (stopping) {
        announceClosing();
        await cleanup();
        announceClosed();
        return exitCode;
      }
      if (reviewed.size > 0) {
        reviewStart = Promise.resolve().then(() => openReview({ socket: reviewSocketPath(env), targets: reviewed }));
        const started = await reviewStart.then(() => true, () => false);
        reviewRuns = started;
        if (stopping) {
          announceClosing();
          await cleanup();
          announceClosed();
          return exitCode;
        }
        if (!started) {
          for (const { kind, name } of reviewed.values()) {
            lifecycle({
              event: 'target_warn', kind: logKind(kind), target: name, message: 'review is off: could not start the review service',
            });
          }
          reviewed.clear();
        }
      }
      for (const { kind, name, reviewer, review } of reviewed.values()) {
        lifecycle({
          event: 'target_review', kind: logKind(kind), target: name, message: `reviewer ${reviewer.name}, accepts ${review.accept.join(' and ')}`,
        });
      }
      for (const slot of open) {
        slot.record = withOutputLimit(slot.kind.record(slot.opened, {
          env, selected: selection[slot.kind.key], secretFiles, reviewed: reviewed.has(slot.key),
        }), slot.target);
      }
      // The session object, written only by writeSessionFiles. A project's session file and session_start entry name the
      // project; the default's carry no project field. selected is the whole selection, by kind key and name, in
      // selection order, also the targets that did not open.
      const projectField = project === null ? {} : { project };
      const session = {
        version: 1,
        ...projectField,
        pid: proc.pid,
        startedAt: new Date().toISOString(),
        callGo: true,
        targets: open.map((slot) => slot.record),
        selected: slots.map((slot) => ({ kind: slot.kind.key, name: slot.target.name })),
        // The ports of the owner by name, description and state, for ksproxy reconnect: never the address of a service
        // or a route. forwardPorts: the ports of the port forwards, which no other project may take meanwhile.
        ...(selection[FORWARD_KEY].length === 0 ? {} : { forwards: owners.list() }),
        ...(forwardPorts.length === 0 ? {} : { forwardPorts }),
      };
      const ownStart = processStartTime(proc.pid);
      if (ownStart !== null) session.processStartedAt = ownStart;
      sessionOut = { dir: sessionDir, session };

      // The brokered targets as this run opened and recorded them: the only ones the call service acts on. perform gets
      // the opened entry too, with what open kept in its extras, which no file ever holds. The entry of a slot also holds
      // running, the calls in flight on it, and cut, which a reconnect aborts to end them (see answerCall). The call
      // service starts when a brokered target is selected, also when none of them opened; its session is the session
      // object, whose targets writeSessionFiles keeps.
      const calls = new Map();
      const callEntry = (slot) => ({
        target: slot.record, secrets: slot.secrets, opened: slot.opened, running: new Set(), cut: new AbortController(),
      });
      for (const slot of open) {
        if (slot.kind.brokered !== true) continue;
        calls.set(slot.key, callEntry(slot));
      }
      // callsOff: true when the call service of a selected brokered target could not start; a reconnect of a brokered
      // target then says so again.
      let callsOff = false;
      if (slots.some((slot) => slot.kind.brokered === true)) {
        const context = {
          calls,
          session,
          env,
          review: (subject) => reviewStart.then((server) => server.ask(subject)),
          stderr: { write: (text) => write('stderr', text) },
        };
        const handle = (request, signal) => answerCall(request, { ...context, signal });
        callStart = Promise.resolve().then(() => openCalls({ socket: callSocketPath(env), handle }));
        const started = await callStart.then(() => true, () => false);
        if (stopping) {
          announceClosing();
          await cleanup();
          announceClosed();
          return exitCode;
        }
        if (!started) {
          callsOff = true;
          for (const { target } of calls.values()) {
            lifecycle({
              event: 'target_warn', kind: logKind(target.kind), target: target.name, message: CALLS_OFF,
            });
          }
        }
      }
      // The refusal of each open slot gets its record. A refusal kept until now makes its record down, so the
      // session_start entry and the first session.json have it; its DOWN line follows once the file is written.
      for (const { refusal, record: made } of open) {
        refusal.record = made;
        if (refusal.reason !== null) markRefused(refusal);
      }

      const followFrom = fileSize(auditFile);
      const ready = record({
        event: 'session_start',
        ...projectField,
        pid: proc.pid,
        targets: session.targets.map((t) => ({
          kind: logKind(t.kind), name: t.name, state: t.state,
        })),
        message: `${session.targets.length} targets, pid ${proc.pid}`,
      });

      const config = mcpConfig(proc.execPath, BIN_PATH, project);
      const configText = `${JSON.stringify(config, null, 2)}\n`;
      // mcp.json, which never changes; then the session record: each kind's own files, in list order, written even when
      // no target of that kind is open, AGENT.md, and session.json last.
      writeFileAtomic(path.join(sessionDir, 'mcp.json'), configText);
      writeSessionFiles({ kinds: KINDS });
      firstWritten = true;
      ownRowsDone = true;
      // The summary of the table comes before the last lines: with startMany, once every project has opened its targets.
      // Only these lines wait: the session works meanwhile, with its calls, its health check and its control socket. A
      // stop ends the wait, and the lines are then not printed. The DOWN line of each refusal kept comes after them.
      const lastLines = Promise.race([finishTable(), stopRequested]).then(() => {
        if (stopping) return;
        out([
          `Session folder: ${sessionDir}`,
          // startMany says one hint for all its projects; a start of such a host says its own.
          ...(host.several === true ? [] : [connectHint({ project })]),
          '',
          'Leave this running. Ctrl-C closes every connection.',
          '',
        ].join('\n'));
        show(ready, 'stdout');
        for (const down of keptDowns) show(down);
      });

      follower = follow(auditFile, onEntry, followFrom, limits.followMs, limits.logBytes);
      startHealth();
      sessionLive = true;
      // A record made down after the first write is written now.
      if (stale) writeSessionFiles({ kinds: [] });
      // The refusals kept from the open, taken as the session goes live: each is written to the log now, so that a stop
      // during the wait above does not lose it, and its DOWN line is shown after the last lines, which a reconnect waits
      // for too. A refusal that comes later shows its own DOWN line at once (onRefused). lastLines reads keptDowns in a
      // later microtask, so it is set by then.
      const keptDowns = open.filter(({ refusal }) => refusal.reason !== null).map(({ refusal }) => record({
        event: 'target_down', kind: refusal.kind, target: refusal.name, message: refusal.reason,
      }));

      // A reconnect: the handle of the control socket, for one request of the owner. A name is one target of the session
      // (the inventory allows a name once), so byName gives its one slot.
      const byName = new Map(slots.map((slot) => [slot.target.name, slot]));
      // The credentials of the open of one reconnect, looked up fresh: a new secretSources over kept, what a variable gave
      // when start began, then the command of the inventory, run again without the terminal and outside its lock, then
      // the store, read again; it asks for no secret. forgetLock first, so that a store locked at an earlier reconnect
      // (three wrong passphrases, a cancelled question) is asked again. The store of the lookup and of ctx.login is
      // storeOfReconnect. The command is told once to wait for the passphrase (tell): before a use of the store, while the
      // store needs its passphrase and the terminal can ask (also while the question of another reconnect waits), and
      // just before a block of questions of the store that this open asks (beforeBlock of openFresh), such as the new
      // passphrase of a store that a login makes. No question follows when the keychain gives the key or the store is
      // unlocked: then nothing is told. A use after the reconnect ended sends to a connection that is gone, which sends
      // nothing. The login of a browser login gives its address to the command through showAddress, as the one login
      // message: ksproxy reconnect shows it and opens the browser, and start needs no terminal of its own for it; the
      // paste question is asked in the terminal of start when it can ask. clear empties the sources.
      const credentialsOf = (t, signal, send) => {
        let told = false;
        const tell = () => {
          if (told) return;
          told = true;
          send({ wait: 'passphrase' });
        };
        const store = storeOfReconnect(vault, () => {
          if (terminal.canAsk && vault.needsPassphrase()) tell();
        });
        vault.forgetLock();
        const fresh = secretSources({
          held: kept,
          commands: inventory.secrets,
          refs: referencesOf(inventory),
          commandEnv: bare,
          vault: store,
          terminal,
          ask: false,
          label: host.terminalLabel,
          signal,
          say,
          commandsOnTerminal: false,
        });
        return {
          lookup: (name) => fresh.lookup(name, t.name),
          login: { ...login, vault: store, showAddress: (address) => send({ login: address }) },
          origins: () => fresh.origins(userNames),
          clear: () => fresh.clear(),
          tell,
        };
      };
      // The open of a reconnect with its credentials of credentialsOf, all of it inside ctrlCCancels with the stop signal of
      // the open: a Ctrl-C at the passphrase of the store, or at any question of the open, cancels only that question, and
      // a stop ends it at once. The sources are cleared once the open ended, whichever way. A target with a route first
      // has the shared connection to its first server, or the proxy of its cluster, opened again when it does not answer
      // (masters.openAgain, with the stop signal of this open, so that nothing is opened once a stop was asked, and the
      // lookup of these credentials, used only when a new connection is opened, with the say of the open for the way
      // out of a refused value); one that answers is kept, and the other targets behind it are not touched. Its result is
      // not read here: the open of the tunnel in openTarget gets the same result from masters.open, and a failure is
      // SKIPPED with its error after the OPENING line, as at start. A stop asked while it ran gives late, before any line
      // of the open. A kind with ports then reads the ports of the other inventory files and live sessions again, just
      // before the open: another project may have taken one since start began, and openTarget then skips the target
      // with the text of portProblem.
      const openFresh = async (slot, options, send) => {
        const { kind, target: t } = slot;
        const { signal } = options.context;
        const fresh = credentialsOf(t, signal, send);
        const own = { ...options, lookup: fresh.lookup, context: { ...options.context, login: fresh.login } };
        const again = { lookup: fresh.lookup, say: options.context.say, name: firstServerLabel(slot.key) };
        try {
          return await terminal.ctrlCCancels(async () => {
            if (slot.route !== undefined) await masters.openAgain(slot.route.host, slot.route, signal, again);
            if (stopping) return { late: true };
            if (kind.ports !== undefined) own.ports = usedPorts(env, otherInventories(env));
            return openTarget(kind, t, own);
          }, { stop: signal, beforeBlock: fresh.tell });
        } finally {
          if (web !== null) tellSecrets(() => fresh.origins());
          fresh.clear();
        }
      };
      // A slot made skipped: as a target skipped at start, in no record, no file, no call map, no health round and not
      // reviewed.
      const leave = (slot) => {
        Object.assign(slot, {
          state: 'skipped', opened: null, secrets: null, signal: null, record: null, item: null, refusal: null,
        });
        calls.delete(slot.key);
        reviewed.delete(slot.key);
      };
      // A promise that settles, with no value, once every call now in running settled: it keeps no result of a call.
      const callsSettled = (running) => Promise.allSettled([...running]).then(() => {});
      // One wait for the calls in flight on the old entry of a slot: it ends once none runs or once callWaitMs passed,
      // and, when stopEnds is true, once a stop is asked.
      const callsEnd = async (running, stopEnds) => {
        const until = Date.now() + limits.callWaitMs;
        while (running.size > 0 && !(stopEnds && stopping) && Date.now() < until) {
          await bounded(stopEnds ? Promise.race([callsSettled(running), stopRequested]) : callsSettled(running), until - Date.now());
        }
      };
      // The calls get the first wait, which a stop ends. Before a stop, cut then ends them (answerCall answers each as a
      // failed call); once a stop is asked the reconnect cuts nothing, as the stop ends them through the call service. The
      // second wait lets each one's perform end, so that the old entry is closed after its calls, or callWaitMs later.
      const endCalls = async ({ running, cut }) => {
        await callsEnd(running, true);
        if (!stopping) cut.abort();
        await callsEnd(running, false);
      };
      // The slot of a request, or null once the request was refused: a name that is not selected, or a slot that a
      // reconnect connects already, gets its error and end 1.
      const requestedSlot = (name, send) => {
        const slot = byName.get(name);
        if (slot === undefined) {
          send({ error: `${name} is not part of the running session` });
          send({ end: 1 });
          return null;
        }
        if (slot.state === 'connecting') {
          send({ error: `${name} is being connected again already` });
          send({ end: 1 });
          return null;
        }
        return slot;
      };
      // The begin of a reconnect: the audit entry, the state connecting, the generation, the retired refusal, the entry
      // of review taken out (the review service, which reads reviewed at each request, has none for the target until
      // openedAgain puts one in) and the swapped calls entry. Gives hold, { entry, signal }: the entry this reconnect
      // holds and has not closed yet, and the stop signal of the open it belongs to (the old entry until its close
      // ended, then the new one once it opened), and calling, the calls entry of the old entry with its calls in flight,
      // read before the connecting one replaces it.
      const beginReconnect = (slot) => {
        const { kind, target: t } = slot;
        reconnectLine({
          event: 'target_reconnect', kind: kind.label, target: t.name, message: REOPEN_WHY,
        });
        const hold = { entry: slot.opened, signal: slot.signal };
        const calling = calls.get(slot.key);
        slot.state = 'connecting';
        reviewed.delete(slot.key);
        // A health check of the old entry that is still running drops its result.
        slot.generation += 1;
        // The refusal of the old entry is retired: a refusal of that entry that comes later does nothing.
        if (hold.entry !== null) slot.refusal.retired = true;
        // A new call to a brokered target is refused at once while it is connecting.
        if (kind.brokered === true) calls.set(slot.key, { connecting: true });
        return { hold, calling };
      };
      // The close of the entry held, when there is one; then its stop signal is dropped and nothing is held. A close that
      // throws leaves the entry held, for the catch of reconnect.
      const closeHeld = async (kind, hold) => {
        if (hold.entry === null) return;
        await closeOne(kind, hold.entry);
        signals.drop(hold.signal);
        hold.entry = null;
      };
      // The server refused the credential during the open of the reconnect: the reconnect failed. The new entry is
      // closed, its refusal retired, and the line is SKIPPED with the reason of the refusal, never DOWN. Gives the result.
      const refusedDuringOpen = async (slot, hold, reason) => {
        const { kind, target: t } = slot;
        slot.refusal.retired = true;
        await closeHeld(kind, hold);
        leave(slot);
        reconnectLine({
          event: 'target_skipped', kind: kind.label, target: t.name, message: reason,
        });
        return `SKIPPED ${reason}`;
      };
      // The review of a target that a reconnect opened: null when it has none. Its key is never looked up again: when the
      // review service runs and the reviewer needs no key, or reviewerKeys holds the value that the begin of start gave
      // for it, reviewed gets the entry of the target again, as the begin makes it, and the line is REVIEW. Else nothing
      // is put in reviewed and the line is a WARN: C15 when the service does not run, C16 when start holds no key of the
      // reviewer (never looked up, or the lookup failed). Gives the lifecycle entry of that line.
      const reviewAgain = (slot) => {
        const { kind, target: t } = slot;
        const { review } = t;
        if (!review) return null;
        const line = (event, message) => ({
          event, kind: kind.label, target: t.name, message,
        });
        if (!reviewRuns) return line('target_warn', REVIEW_NOT_RUNNING);
        const reviewer = inventory.reviewers[review.reviewer];
        let key = null;
        if (reviewer.keyEnv !== null) {
          const got = reviewerKeys.get(reviewer.name);
          if (got === undefined || got.error !== undefined) return line('target_warn', noReviewerKey(reviewer.name));
          key = got.value;
        }
        putReviewed(kind.key, t, reviewer, key);
        return line('target_review', `reviewer ${reviewer.name}, accepts ${review.accept.join(' and ')}`);
      };
      // The new entry of the slot gets its review, its record, its refusal's record and its health item before anything
      // else is awaited, then its calls entry, and the slot is open. Then, after the line of the open (UP, or the WARN
      // that replaced it), the line of its review, and calls are off again for a brokered target when the call service
      // could not start. slot.warnings gets the texts of those WARN lines, in order: the WARN that replaced UP, review is
      // off, calls are off. Gives the result: the last of them, else UP. slot.earlier gets the texts that reconnect sends
      // first, in the order start wrote them: the earlier ones of slot.warnings, and short, the texts of the warnings of
      // short secrets that openTarget wrote after the line of the open. No other line of the open is sent.
      // A rule: everything from reviewAgain to the state open stays synchronous, with no await. One await there would let
      // a call or a request of the review service come in a window in which the target has no entry in reviewed, or a
      // new one, while its calls entry is still the old one, the connecting entry.
      const openedAgain = (slot, warn, short) => {
        const { kind, target: t } = slot;
        const review = reviewAgain(slot);
        slot.record = withOutputLimit(kind.record(slot.opened, {
          env, selected: selection[kind.key], secretFiles, reviewed: reviewed.has(slot.key),
        }), t);
        slot.refusal.record = slot.record;
        healthItem(slot);
        if (kind.brokered === true) calls.set(slot.key, callEntry(slot));
        slot.state = 'open';
        slot.warnings = [];
        const written = [];
        const add = (text, counts) => {
          written.push({ text, counts });
          if (counts) slot.warnings.push(text);
        };
        if (warn !== null) add(warn, true);
        for (const text of short) add(text, false);
        if (review !== null) {
          reconnectLine(review);
          if (review.event === 'target_warn') add(review.message, true);
        }
        if (kind.brokered === true && callsOff) {
          reconnectLine({
            event: 'target_warn', kind: kind.label, target: t.name, message: CALLS_OFF,
          });
          add(CALLS_OFF, true);
        }
        const result = written.findLastIndex((line) => line.counts);
        slot.earlier = written.filter((line, at) => at !== result).map((line) => line.text);
        return slot.warnings.length === 0 ? 'UP' : `WARN ${slot.warnings.at(-1)}`;
      };
      // The open of the target again, as a reconnect, through openFresh, with send for the wait of the passphrase:
      // gives the result text. The ports step does not wait. A failed open, or one that ended at a stop (late, which has
      // no reason of its own and whose entry, if any, is closed already, also a stop while the shared connection was
      // opened again: stopped), makes the slot skipped; an entry whose credential was refused during the open is closed
      // again.
      const openAgain = async (slot, hold, send) => {
        const { kind, target: t } = slot;
        const options = openOptions(slot, null, true);
        hold.signal = options.context.signal;
        const result = await openFresh(slot, options, send);
        if (result.opened === undefined) {
          signals.drop(hold.signal);
          leave(slot);
          return `SKIPPED ${result.late === true ? STOPPED_WHY : result.skipped}`;
        }
        hold.entry = result.opened;
        const { reason } = slot.refusal;
        if (reason !== null) return refusedDuringOpen(slot, hold, reason);
        // The server of a string is compared with the one of the last open left open (serverMoved), and kept.
        const server = serverAddressOf(kind, t, () => addressOf(kind, t, slot.secrets));
        const moved = serverMoved(t, slot.server, server);
        slot.server = server;
        if (moved !== null) {
          reconnectLine({
            event: 'target_warn', kind: kind.label, target: t.name, message: moved,
          });
        }
        return openedAgain(slot, result.warn, moved === null ? result.short : [...result.short, moved]);
      };
      // A step failed in a way that is not a failed open: the calls in flight on the old entry, when the step failed before
      // endCalls ended them (calling is then the old calls entry, else undefined), are ended or cut by endCalls first, as
      // on the usual path; then the entry still held gets a close (one more for an entry whose close threw), whose own
      // throw is not shown; its signal is dropped, its refusal retired, and the slot is skipped. The text of the error
      // goes nowhere: it can hold a path or a part of a value. Gives the result.
      const failedInside = async (slot, hold, calling) => {
        const { kind, target: t } = slot;
        if (calling !== undefined) await endCalls(calling);
        if (hold.entry !== null) {
          try {
            await closeOne(kind, hold.entry);
          } catch {
            // nothing more can be done for it
          }
        }
        signals.drop(hold.signal);
        if (slot.refusal !== null) slot.refusal.retired = true;
        leave(slot);
        reconnectLine({
          event: 'target_skipped', kind: kind.label, target: t.name, message: RECONNECT_FAILED,
        });
        // The record again, with the files of the kind, or without them when that write fails too.
        try {
          writeSessionFiles({ kinds: [kind] });
        } catch {
          try {
            writeSessionFiles({ kinds: [] });
          } catch {
            // the record stays as it was
          }
        }
        return `SKIPPED ${RECONNECT_FAILED}`;
      };
      const reconnect = async (name, send) => {
        // In startMany a reconnect begins only once every session is ready: before, another session's begin may be at a
        // question of the shared terminal or store, which this reconnect must not join. A stop ends the wait at once, and
        // the reconnect then does nothing: the command sees the connection close, as for any reconnect a stop cut.
        if (host.everyReady !== undefined) {
          await Promise.race([host.everyReady, stopRequested]);
          if (stopping) return;
        }
        if (owners.has(name)) {
          // The route of a port with passwordEnv looks its value up as a target does at a reconnect, with credentials of
          // its own, inside ctrlCCancels; the way out of a refused value goes to the command first.
          const signal = signals.signal();
          const fresh = credentialsOf({ name }, signal, send);
          const again = {
            lookup: fresh.lookup, say: (text) => send({ error: text }), name: firstServerLabel(`${FORWARD_KEY}:${name}`),
          };
          let answer;
          try {
            answer = await terminal.ctrlCCancels(() => owners.reconnect(name, signal, again), { stop: signal, beforeBlock: fresh.tell });
          } finally {
            if (web !== null) tellSecrets(() => fresh.origins());
            fresh.clear();
            signals.drop(signal);
          }
          writeSessionFiles({ kinds: [] });
          for (const message of answer) send(message);
          return;
        }
        const slot = requestedSlot(name, send);
        if (slot === null) return;
        const { kind, target: t } = slot;
        const { hold, calling } = beginReconnect(slot);
        // The calls entry whose calls endCalls has not ended yet, for failedInside.
        let unended = calling;
        let said;
        try {
          writeSessionFiles({ kinds: [] });
          if (calling !== undefined) await endCalls(calling);
          unended = undefined;
          // A cluster ends the proxy of its forwards first, and opens it again once it is open again.
          const forwarded = kind.key === 'kubernetes' && await masters.closeCluster(t.name);
          await closeHeld(kind, hold);
          if (stopping) {
            // A stop came while the calls or the close were awaited: nothing is opened, and nothing stays open.
            leave(slot);
            said = `SKIPPED ${STOPPED_WHY}`;
          } else {
            said = await openAgain(slot, hold, send);
            if (forwarded && slot.state === 'open') {
              // The proxy of the forwards needs a kubeconfig from a source looked up again, as the target just did.
              const fresh = credentialsOf(t, slot.signal, send);
              const again = { lookup: fresh.lookup };
              try {
                const opened = await terminal.ctrlCCancels(() => masters.openAgain(clusterHost(t.name), undefined, slot.signal, again), { stop: slot.signal, beforeBlock: fresh.tell });
                said = forwardsAgain(slot.earlier, said, opened);
              } finally {
                fresh.clear();
              }
            }
            writeSessionFiles({ kinds: [kind] });
          }
        } catch {
          said = await failedInside(slot, hold, unended);
        }
        // A target left open: each WARN line of its open but the result (the earlier counted ones and the warnings of short
        // secrets) goes to the command first, as an error, in the order written, so that none is kept from it.
        if (slot.state === 'open') {
          for (const text of slot.earlier) send({ error: clip(`${kind.label} ${t.name} WARN ${text}`, RESULT_MAX) });
        }
        // The result line, then the end, last. A command that left gets neither: the reconnect is done all the same. At a
        // stop the connection is gone already, so neither reaches the command.
        send({ line: clip(`${kind.label} ${t.name} ${said}`, RESULT_MAX) });
        send({ end: slot.state === 'open' ? 0 : 1 });
      };
      // The handle of the control server: each reconnect is kept in reconnects while it runs, so that a stop waits for it.
      const reconnectRequest = (name, send) => {
        const going = reconnect(name, send);
        reconnects.add(going);
        const forget = () => reconnects.delete(going);
        going.then(forget, forget);
        return going;
      };
      // The control socket of the owner's reconnect requests, once the session is ready. When it cannot be opened, start
      // says so and runs on without it.
      // The screen of --interactive reconnects through the same handle, and reads the validated target of a slot to show it.
      host.screen?.register({
        project: ownProject,
        reconnect: reconnectRequest,
        vault,
        ruleText: ruleLookup(startEnv),
        item: (name) => {
          const slot = byName.get(name);
          return slot === undefined ? null : { kind: slot.kind.key, target: slot.target, raw: slot.target };
        },
      });
      controlStart = Promise.resolve().then(() => openControl({ socket: controlSocketPath(env), handle: reconnectRequest }));
      if (!(await controlStart.then(() => true, () => false))) say(CONTROL_OFF);
      // startMany starts its listener once every session it runs has come this far, its last lines printed.
      await lastLines;
      // A start of its own opens the screen of --interactive now; startMany opens it once every project is ready.
      if (host.several !== true) host.screen?.connect({ local: connectCommand({ project }) });
      if (host.everyReady === undefined) host.screen?.open();
      if (host.ready !== undefined) host.ready();
      await stopRequested;
      announceClosing();
      await cleanup();
      announceClosed();
      return exitCode;
    } catch (err) {
      exitCode = 1;
      if (!closingShown) closeReason = `error: ${err?.message ?? err}`;
      announceClosing();
      await cleanup();
      announceClosed();
      return 1;
    }
  };

  const mainRun = run().finally(() => {
    held.clear();
    kept.clear();
    reviewerKeys.clear();
    sources?.clear();
    return cleanup();
  });
  mainRun.catch(() => {});
  try {
    return await Promise.race([
      mainRun,
      fatalArrived.then(async () => {
        await fatalFlow;
        return 1;
      }),
    ]);
  } finally {
    unregisterTester();
    if (ownsWeb) web?.close();
    await cleanup();
    proc.off('SIGINT', onSigint);
    proc.off('SIGTERM', onSigterm);
    proc.off('SIGHUP', onSighup);
    proc.off('uncaughtException', onFatal);
    proc.off('unhandledRejection', onFatal);
    proc.stdout.off('error', onStdoutError);
    proc.stderr.off('error', onStderrError);
  }
}
