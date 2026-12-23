import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { logOptionsFor } from './audit.js';
import { makeDoctorFolder, reapDoctorFolders } from './doctor-folder.js';
import { endLeftovers } from './started.js';
import { isPlainUser } from './credentials.js';
import { hideSecrets } from './kinds/engines/http.js';
import {
  CAN_CHANGE, checkAccess, checkNamed, refusalText,
} from './inventory-access.js';
import {
  credentialVariables, oldFieldWarnings, referencesOf, sharedOldFieldWarnings, tunnelRoute,
} from './inventory.js';
import { DEFAULT_FORMAT, makeLogPrinter } from './log-format.js';
import { leftSecretFiles, secretFiles } from './secret-file.js';
import { secretSources } from './secret-sources.js';
import { KINDS } from './kinds/index.js';
import {
  STATE_FOLDER, ensureDir, inventoryPath, projectOf, sessionDir, socketDir, withProject,
} from './paths.js';
import {
  listenerProblem, parseAddresses, readTls, tokenProblem,
} from './listener-lines.js';
import {
  everyCredential, everySecretFile, otherInventories, portTaken, usedPorts,
} from './projects.js';
import {
  EVERY_RUNNING, loadProject, nameOf, notRunning, runningSession,
} from './start-many.js';
import { sharedMasters } from './kinds/engines/tunnel.js';
import { clusterForwards, placesThrough, routeMasters } from './kinds/kubernetes/routes.js';
import { OWNER_LABEL } from './owner-ports.js';
import {
  FORWARD_KEY, forwardCluster, forwardsOf, hideRoute, newClusters,
} from './portforward.js';
import {
  checkRouteSockets, chooseTargets, chosenNames, closeTarget, clustersOf, namesByKind, openAskpass, openFirstServers, openTarget,
  prepareTargets, routesOf, stopSignals, trustCas, withoutVariables,
} from './start.js';
import { makeTerminal } from './terminal.js';
import { holdTunnel } from './tools.js';
import { clip } from './text.js';
import { tokenState } from './token.js';
import { hasExpired, writeBundle } from './trust.js';
import { vaultAccess } from './vault-access.js';

// ksproxy doctor: the pre-checks of start, each one reported, then every target that start would open with the same
// arguments, opened as start opens it, checked by the doctor hook of its kind when it has one, and closed again, one
// after another. It writes no session file, no agent file, no call socket and no audit entry: the targets open with a
// temporary state folder inside the root state folder, removed when the project is done, also after a stop. What a
// killed doctor left there is cleaned up first, see src/doctor-folder.js.

const CHECK_MS = 30000;
const DETAIL_MAX = 200;
// A line is not clipped to the width of the terminal: a reason that start gives can be long, and is shown whole.
const NO_CLIP = Number.MAX_SAFE_INTEGER;
// The lines of start that doctor prints while it opens a target; OPENING and UP give way to OK or FAIL.
const SHOWN = ['target_warn', 'target_skipped'];
const SIGNALS = { SIGINT: 'Ctrl-C', SIGTERM: 'terminated', SIGHUP: 'terminal closed' };
const FATAL = ['uncaughtException', 'unhandledRejection'];

// The name of a line that belongs to the whole run, not to a project: the printers give each line of a target its own name.
const RUN = Symbol('run');
// The name of the check of the permissions of the inventory files: the one of a project's inventory.
const PERMISSIONS = 'inventory';

const LEFT_PRIVATE = 'private files of an earlier ksproxy start are left in its session folder; the next ksproxy start removes them';

const runningText = (project, pid) => `a session of project ${nameOf(project)} is running (pid ${pid}): start would stop here; see ksproxy status`;

// Binds one parsed --listen address for a moment and closes it again, serving nothing: null once that worked, else
// why it could not listen. A connection that arrives meanwhile is closed at once, so that close does not wait for it.
function bindOnce(address, text) {
  return new Promise((resolve) => {
    const server = net.createServer((socket) => socket.destroy());
    server.once('error', (err) => resolve(`cannot listen on ${text}: ${err.message}`));
    server.listen({ host: address.host, port: address.port }, () => server.close(() => resolve(null)));
  });
}

// The port forwards that doctor tests: each one with a new server or a new cluster, as { name, description, route }. One
// that goes through a target is tested with that target.
const newForwards = (inventory) => forwardsOf(inventory).filter((f) => f.target === null).map((f) => ({
  name: f.name, description: f.description, route: tunnelRoute(inventory, FORWARD_KEY, f.name),
}));

// The selection of one project as start makes it from the options, without the picker: the names of the kind flags,
// by kind key, and each plain name added to the kind that holds the target of that name, a kind without a flag too (a
// name is used once in one inventory file, so a plain name means at most one target); with neither a kind flag nor a
// name every target is chosen, and every port forward with a new server or cluster (newForwards) under FORWARD_KEY.
// Gives { selection } or { error }.
async function selectionOf(inventory, options, names, proc) {
  const named = namesByKind(options);
  for (const name of names) {
    const kinds = KINDS.filter((kind) => inventory[kind.key].some((t) => t.name === name));
    if (kinds.length === 0) {
      const known = [...new Set(KINDS.flatMap((kind) => inventory[kind.key].map((t) => t.name)))];
      return { error: `unknown target "${name}"; known targets: ${known.join(', ') || 'none'}` };
    }
    for (const kind of kinds) named[kind.key] = [...(named[kind.key] ?? []), name];
  }
  const merged = { ...options, named };
  const some = KINDS.some((kind) => named[kind.key]);
  const chosen = await chooseTargets(inventory, options.all || some ? merged : { ...merged, all: true }, proc, null);
  // No port of the owner is opened: only the new server or cluster of a port forward is tested.
  if (chosen.error !== undefined) return chosen;
  return { selection: { ...chosen.selection, [FORWARD_KEY]: some ? [] : newForwards(inventory) } };
}

// The forms of a target's secrets that its kind hides, as start finds the short ones: none for a kind without
// hiddenForms, or when it throws.
function formsOf(kind, target, secrets) {
  if (kind.hiddenForms === undefined) return [];
  try {
    return kind.hiddenForms(target, secrets);
  } catch {
    return [];
  }
}

// The doctor hook of an opened target, doctor(opened, { env, secrets, timeoutMs, signal }): { ok, detail }, within ms
// and until a stop, which gives null; the signal fires at either. A kind without the hook passes once the target is
// open. A hook that throws or gives another shape than a boolean ok and a text detail fails with the check failed.
async function runCheck(kind, opened, ctx, ms, stopped) {
  if (kind.doctor === undefined) return { ok: true, detail: 'opened' };
  const controller = new AbortController();
  let timer;
  const late = new Promise((resolve) => {
    timer = setTimeout(() => resolve({ ok: false, detail: `the check did not finish within ${ms / 1000} seconds` }), ms);
  });
  const failed = { ok: false, detail: 'the check failed' };
  const checked = Promise.resolve()
    .then(() => kind.doctor(opened, { ...ctx, timeoutMs: ms, signal: controller.signal }))
    .then(
      (r) => (r !== null && typeof r === 'object' && typeof r.ok === 'boolean' && typeof r.detail === 'string'
        ? { ok: r.ok, detail: r.detail }
        : failed),
      () => failed,
    );
  try {
    return await Promise.race([stopped.then(() => null), checked, late]);
  } finally {
    clearTimeout(timer);
    controller.abort();
  }
}

// Runs ksproxy doctor. plan is what parseStartArgs gave, with the projects: options, listen, newToken, tls, the
// plain target names and the extraCaFiles of --extra-ca-file; everyProject is true with --all-projects: then a project
// that runs is skipped, as start skips it, which is no failure. env is the root env, without a project. host.process is
// the real process; host.limits may name checkMs and the close limits of the kinds; host.now is the clock of the token
// check and of the extra CA lines; host.tlsModule is the tls module of a test. Gives 0 when every line is OK, else 1.
export async function doctor(plan, env, host) {
  const {
    options, listen, names, everyProject = false,
  } = plan;
  const { process: proc } = host;
  const now = host.now ?? (() => new Date());
  const limits = { checkMs: CHECK_MS, ...host.limits };
  const several = everyProject || plan.projects.length > 1;
  // One printer per project, as start makes them, and one for the lines of the whole run: the lines of every project have
  // the same columns, from the same list of names, set when every inventory is loaded and every target chosen. The lines
  // are never cut, so the name column has no upper width: a long name stays whole and two names that start alike stay apart.
  const printers = new Map(plan.projects.map((project) => [project, makeLogPrinter({
    format: DEFAULT_FORMAT, project, several, maxName: Infinity,
  })]));
  const runPrinter = makeLogPrinter({ format: DEFAULT_FORMAT, several, maxName: Infinity });
  const setNames = (list) => {
    for (const printer of [runPrinter, ...printers.values()]) printer.setNames(list);
  };
  const printerOf = (who) => (who === RUN ? runPrinter : printers.get(who));
  // The name of a check: the check alone for the whole run and for one project; with several projects a check of a
  // project is the project, a space and the check, which keeps it apart from a target of the same name.
  const checkName = (who, check) => (who === RUN || !several ? check : `${nameOf(who)} ${check}`);
  // startMany protects the TLS key file of its listener from every local target: so does doctor, and the files of
  // --extra-ca-file as start does.
  const tlsKey = plan.tls === null ? [] : [path.resolve(plan.tls.key)];
  const flagCas = plan.extraCaFiles.map((entry) => entry.path);
  // forwardsOk, forwards: the port forwards that doctor tests, which are no targets.
  const counts = {
    ok: 0, total: 0, failed: 0, forwardsOk: 0, forwards: 0,
  };
  let stopping = false;
  let reason = null;
  let wake;
  const stopped = new Promise((resolve) => { wake = resolve; });
  // ctx.signal of each open, as start gives it: it fires when a stop is asked.
  const signals = stopSignals();
  // One terminal for the run: doctor asks no question for a secret, only the passphrase of the store, and only on a
  // terminal.
  const terminal = makeTerminal({ input: proc.stdin, output: proc.stderr, signals: proc });
  const requestStop = (why) => {
    if (stopping) return;
    stopping = true;
    reason = why;
    signals.fire();
    wake();
  };
  let alive = true;
  const write = (text) => {
    if (!alive) return;
    try {
      proc.stdout.write(text);
    } catch {
      alive = false;
      requestStop('output closed');
    }
  };
  // One line in the format of the log, with every value of hide in its message replaced by [hidden]. who is a project, or
  // RUN: the line of a check has the name that checkName gives for the check; a line of a target has the name that its
  // printer builds.
  const show = (who, entry, hide, check) => {
    const message = hideSecrets(String(entry.message), hide);
    const options = { ...logOptionsFor(proc.stdout, env), width: NO_CLIP };
    if (check !== undefined) options.name = checkName(who, check);
    write(`${printerOf(who).line({ ts: new Date().toISOString(), ...entry, message }, options)}\n`);
  };
  const report = (who, ok, entry, hide, check) => {
    if (!ok) counts.failed += 1;
    show(who, { event: ok ? 'doctor_ok' : 'doctor_fail', ...entry }, hide, check);
  };
  const precheck = (who, check, problem, fine) => report(who, problem === null, { message: problem ?? fine }, [], check);

  const handlers = [
    ...Object.entries(SIGNALS).map(([name, why]) => [name, () => requestStop(why)]),
    ...FATAL.map((name) => [name, (err) => requestStop(`error: ${err instanceof Error ? err.message : err}`)]),
  ];
  const onOutputError = () => {
    alive = false;
    requestStop('output closed');
  };

  // Pre-checks 3 to 7 of start with --listen, each reported: every address parses and can be bound, the TLS files,
  // no other listener, the token. No token is made and none is changed.
  const checkListener = async () => {
    for (const text of listen) {
      const parsed = parseAddresses([text]);
      const problem = parsed.error ?? await bindOnce(parsed.addresses[0], text);
      precheck(RUN, 'listen', problem, text);
    }
    if (plan.tls !== null) precheck(RUN, 'tls', readTls(plan.tls).error ?? null, 'the certificate and the key work together');
    precheck(RUN, 'listener', listenerProblem(env), 'no other listener is running');
    const { state } = tokenState(env, now());
    const fine = plan.newToken || state !== 'ok' ? 'start would make a new token' : 'the token can be used';
    precheck(RUN, 'token', tokenProblem(plan, env, now, proc.stdout.isTTY === true), fine);
  };

  // One target: opened as start opens it, with start's WARN and SKIPPED lines, then its check, OK or FAIL, then closed.
  // Every credential of the project, the target's own secrets and their hidden forms are hidden in each line, also in
  // a line the kind says through ctx.say, which goes with the other lines of the target, never clipped.
  const checkTarget = async (kind, t, {
    project, lookup, heldValues, ports, context, tunnel, oldFields,
  }) => {
    const { env: openEnv } = context;
    let hide = heldValues;
    const lifecycle = (entry) => {
      if (SHOWN.includes(entry.event)) show(project, entry, hide);
    };
    const say = (text) => write(`${printerOf(project).said({
      ts: new Date().toISOString(), kind: kind.label, target: t.name, text: hideSecrets(String(text), hide),
    })}\n`);
    // The secrets are hidden from the moment they are read, before the tunnel's trial. A kind with close is closed
    // again when a stop arrived while it opened, as start does.
    const onSecrets = (secrets) => {
      const values = Object.entries(secrets).filter(([name]) => !isPlainUser(name)).map(([, value]) => value);
      hide = [...heldValues, ...values, ...formsOf(kind, t, secrets)];
    };
    const open = async (call) => {
      const r = await call();
      if (!r.ok || !stopping || kind.close === undefined) return r;
      await closeTarget(kind, { kind: kind.key, target: t, ...r.extras }, openEnv, limits, context.privateFiles);
      return { ok: false, late: true };
    };
    const result = await openTarget(kind, t, {
      lookup: (name) => lookup(name, t.name), ports, context: { ...context, signal: signals.signal(), say }, lifecycle, open, onOpened: () => {}, onSecrets, tunnel, oldFields,
    });
    if (result.skipped !== undefined) {
      // A failure of a first server says so, without its host: the text of ssh alone does not say which layer failed.
      const message = result.firstFailed === true ? `its first server failed: ${result.skipped}` : result.skipped;
      report(project, false, { kind: kind.label, target: t.name, message }, hide);
      return;
    }
    if (result.late) return;
    // The listener of a tunnel accepts connections while the check runs.
    const release = holdTunnel(result.opened);
    let check = null;
    try {
      if (!stopping) check = await runCheck(kind, result.opened, { env: openEnv, secrets: result.secrets }, limits.checkMs, stopped);
    } finally {
      release();
    }
    if (check !== null) {
      if (check.ok) counts.ok += 1;
      const detail = clip(hideSecrets(context.privateFiles.hide(check.detail), hide), DETAIL_MAX);
      report(project, check.ok, { kind: kind.label, target: t.name, message: detail }, hide);
    }
    await closeTarget(kind, result.opened, openEnv, limits, context.privateFiles);
  };

  // One port forward with a new server or cluster: OK with "connected", or the version of a new cluster, or FAIL with
  // what its route said, without a host, an address or a path (hideRoute). The line has its description only in OPENING
  // of the log of start, never here: as for a target, only its name.
  const checkForward = async (project, { name, route }, masters) => {
    const result = await masters.open(route.host, route);
    if (stopping) return;
    if (result.ok) counts.forwardsOk += 1;
    const message = result.ok ? (result.version === undefined ? 'connected' : `server ${result.version}`) : hideRoute(result.error);
    report(project, result.ok, { kind: OWNER_LABEL, target: name, message }, []);
  };

  // One project with a loaded inventory and no live session, and its selection, chosen before anything is printed: the
  // socket paths of start, then each selected target in a temporary state folder, removed at the end. credentials are
  // the variables of every loaded inventory: no target gets any of them in its env. extraCas is what trustCas trusted,
  // null without any extra CA: its bundle for psql and mysql, the default CAs of before, the system's CAs and the extra
  // ones, is written in the session folder of the temporary folder, and goes with it. vault is the store of the run: it
  // is read, never made.
  const checkProject = async (project, inventory, picked, credentials, extraCas, vault) => {
    const own = withProject(env, project);
    const held = new Map(credentialVariables(inventory).map((name) => [name, env[name]]));
    const heldValues = [...held.values()].filter((value) => typeof value === 'string');
    if (picked.error !== undefined) {
      report(project, false, { message: picked.error }, heldValues, 'targets');
      return;
    }
    const { selection } = picked;
    const chosen = KINDS.flatMap((kind) => selection[kind.key].map((t) => ({ kind, t })));
    const forwards = selection[FORWARD_KEY];
    if (chosen.length === 0 && forwards.length === 0) {
      report(project, false, { message: 'nothing selected' }, heldValues, 'targets');
      return;
    }
    counts.total += chosen.length;
    counts.forwards += forwards.length;
    const inventories = otherInventories(own);
    const { files, problem: secretFilesProblem } = everySecretFile(inventory, inventories);
    const ports = usedPorts(own, inventories);
    const bare = withoutVariables(own, credentials);
    // A variable, the command of the inventory, then the store; never a question. A value found is hidden in every
    // line of the project from then on, as a variable's value is. doctor never calls remember, the only user of say,
    // so it gives none: it writes nothing to the store. The command gets no credential variable of any valid inventory
    // file, of this project or of another one.
    const commandEnv = withoutVariables(bare, everyCredential(own, inventories));
    const sources = secretSources({
      held, commands: inventory.secrets, commandEnv, vault, terminal, ask: false, signal: signals.signal(), refs: referencesOf(inventory),
    });
    const lookup = async (name, about) => {
      const got = await sources.lookup(name, about);
      if (got.value !== undefined && got.from !== 'plain') heldValues.push(got.value);
      return got;
    };
    const routes = routesOf(inventory, selection);
    for (const text of sharedOldFieldWarnings(inventory, chosen.map((one) => one.t), forwards)) {
      show(project, { event: 'target_warn', message: text }, [], 'inventory');
    }
    try {
      prepareTargets(selection, bare);
    } catch (err) {
      report(project, false, { message: err.message }, heldValues, 'sockets');
    }
    const places = (name) => placesThrough(routes, name);
    // A new cluster of the port forwards checks its version too, as doctor checks that of a kubernetes target, and its
    // tunnel needs a port that no other project names, as start says it.
    const cluster = (name) => {
      const target = forwardCluster(inventory, name);
      const own = newClusters(inventory).includes(name);
      return {
        target, open: true, own, problem: own ? portTaken(target.tunnel?.localPort, ports) ?? undefined : undefined,
      };
    };
    // The shared connection of a first server, in the state folder that start will use: opens nothing here.
    try {
      checkRouteSockets(routes, routeMasters(sharedMasters(bare), clusterForwards({
        env: bare, sessionDir: sessionDir(bare), places, cluster,
      })));
    } catch (err) {
      report(project, false, { message: err.message }, heldValues, 'sockets');
    }
    // What a ksproxy start that did not end left of the private files of keys and kubeconfigs; the next start removes them.
    if (leftSecretFiles(sessionDir(bare)).length > 0) {
      show(project, { event: 'target_warn', message: LEFT_PRIVATE }, [], 'session');
    }
    const folder = makeDoctorFolder(env, proc.pid);
    const openEnv = { ...bare, [STATE_FOLDER]: folder };
    // The private files of this run stand in its temporary folder, and go with it.
    const privateFiles = secretFiles(sessionDir(openEnv), { env: commandEnv });
    let askpassRun = null;
    // The saved passwords of the first servers and of the tunnels of the clusters: looked up as a target's, never
    // remembered; the way out of a refused one is a line of the project, named by the label of that login (the tunnel
    // of a target, a port forward), with every value hidden.
    const passwords = {
      privateFiles,
      askpass: () => askpassRun?.askpass ?? null,
      lookup,
      remember: async () => {},
      say: (text, label) => write(`${printerOf(project).said({
        ts: new Date().toISOString(), kind: 'ssh', target: label, text: hideSecrets(String(text), heldValues),
      })}\n`),
      stopped: () => stopping,
    };
    // A route through a cluster opens only the ssh tunnel of that cluster and the proxy of its forwards.
    const masters = routeMasters(sharedMasters(openEnv, passwords), clusterForwards({
      env: openEnv,
      sessionDir: sessionDir(openEnv),
      ownTunnel: true,
      places,
      cluster,
      passwords,
    }));
    try {
      ensureDir(socketDir(openEnv));
      ensureDir(sessionDir(openEnv));
      const extraCaBundle = writeBundle(sessionDir(openEnv), extraCas);
      let prepared;
      try {
        prepared = prepareTargets(selection, openEnv);
        checkRouteSockets(routes, masters);
      } catch (err) {
        report(project, false, { message: err.message }, heldValues, 'sockets');
        return;
      }
      // The helper of the saved ssh passwords, in the folders of this doctor run, only when a login of the project would
      // use one (passwordWanted).
      try {
        askpassRun = await (host.openAskpass ?? openAskpass)({
          env: openEnv, sessionDir: sessionDir(openEnv), terminal, selection, routes, clusters: clustersOf(inventory, routes),
        });
      } catch (err) {
        report(project, false, { message: `the ssh helper could not start: ${err.message}` }, heldValues, 'sockets');
        return;
      }
      let firstServers = false;
      for (const { kind, t } of chosen) {
        if (stopping) break;
        const route = routes.get(`${kind.key}:${t.name}`);
        // Before the first target with a route, every first server of this project, once, as start does.
        if (route !== undefined && !firstServers) {
          firstServers = true;
          await openFirstServers(routes, masters, () => stopping);
          if (stopping) break;
        }
        const context = {
          env: openEnv,
          sessionDir: sessionDir(openEnv),
          privateFiles,
          secretFiles: [...files, ...tlsKey, ...flagCas],
          secretFilesProblem,
          extraCaBundle,
          prepared: prepared.get(kind.key).get(t.name),
          // ctx.login of a kind that logs in through the browser: the store and the terminal of the run, and no
          // browser: doctor uses a remembered login, renews it, and never makes a new one.
          login: {
            vault, terminal, project: projectOf(own), browser: false, openBrowser: null,
          },
          ...(askpassRun === null ? {} : { askpass: askpassRun.askpass }),
        };
        await checkTarget(kind, t, {
          project, lookup, heldValues, ports, context, tunnel: route === undefined ? undefined : { route, masters, stepMs: limits.tunnelStepMs },
          oldFields: oldFieldWarnings(inventory, kind.key, t.name),
        });
      }
      // Then each new server or cluster of the port forwards: its connection is made, as for the route of a target,
      // and a new cluster gives its version. Every first server is open by then, or failed.
      if (!firstServers && forwards.length > 0) await openFirstServers(routes, masters, () => stopping);
      for (const forward of forwards) {
        if (stopping) break;
        await checkForward(project, forward, masters);
      }
    } finally {
      // The shared connections of this project live for its run: closed before its temporary folder is removed.
      await masters.closeAll();
      if (askpassRun !== null) await askpassRun.close();
      privateFiles.close();
      fs.rmSync(folder, { recursive: true, force: true });
    }
  };

  for (const [name, handler] of handlers) proc.on(name, handler);
  proc.stdout.on('error', onOutputError);
  try {
    // Who can change the inventory files, before anything is read or opened: a file that others can change fails the run.
    const access = checkAccess(plan.projects, env, host.access);
    if (access.refusal !== null) {
      setNames([{ name: PERMISSIONS }]);
      report(RUN, false, { message: refusalText(access.problems) }, [], PERMISSIONS);
      return 1;
    }
    let { projects } = plan;
    const skipped = [];
    if (everyProject) {
      projects = notRunning(projects, env, (project, pid) => skipped.push({ project, pid }));
      if (projects.length === 0) {
        write(`${EVERY_RUNNING}: nothing to check\n`);
        return 0;
      }
    }
    // Everything the lines name is read before the first line, so that every line has the width of the longest name:
    // the inventories, the sessions and the targets of the projects that will be checked. The names of the checks of the
    // whole run are never longer than the smallest width, and the checks `session`, `targets` and `sockets` of a project
    // never longer than its check `inventory`, so they do not count.
    const loaded = projects.map((project) => loadProject(project, env));
    const sessions = projects.map((project) => runningSession(project, env));
    const picks = [];
    for (const [i, { inventory }] of loaded.entries()) {
      picks.push(inventory !== undefined && sessions[i] === null ? await selectionOf(inventory, options, names, proc) : null);
    }
    setNames([
      ...skipped.map(({ project }) => ({ name: checkName(project, 'session') })),
      ...projects.flatMap((project, i) => [
        { name: checkName(project, 'inventory') },
        ...(picks[i]?.selection === undefined ? [] : chosenNames(project, picks[i].selection)),
      ]),
    ]);
    if (access.warn) show(RUN, { event: 'target_warn', message: CAN_CHANGE }, [], PERMISSIONS);
    for (const { project, pid } of skipped) {
      show(project, { event: 'target_skipped', message: `already running (pid ${pid})` }, [], 'session');
    }
    const inventories = projects.map((project, i) => {
      precheck(project, 'inventory', loaded[i].error ?? null, `loaded ${inventoryPath(withProject(env, project))}`);
      return loaded[i].inventory ?? null;
    });
    const live = projects.map((project, i) => {
      precheck(project, 'session', sessions[i] === null ? null : runningText(project, sessions[i].pid), 'no session is running');
      return sessions[i] !== null;
    });
    const loadedInventories = inventories.filter((inventory) => inventory !== null);
    const named = checkNamed(loadedInventories, host.access);
    if (named.refusal !== null) {
      report(RUN, false, { message: refusalText(named.problems, 'a file that the inventory names') }, [], PERMISSIONS);
      return 1;
    }
    const credentials = loadedInventories.flatMap((inventory) => credentialVariables(inventory));
    // The store, and the keychain program it may run, get no credential variable of any valid inventory file.
    const vault = vaultAccess({ env: withoutVariables(env, [...credentials, ...everyCredential(env)]), terminal });
    // The extra CA files of every loaded inventory and of --extra-ca-file, trusted once by the whole process, as a
    // start of several projects does. With any, one line on stdout with no project prefix: OK with the lines of what
    // is trusted, or FAIL with the error, which has no result (undefined, so not null), and then no target is checked.
    // Without any the result is null, and there is no line. An error that is not a TrustError is thrown by trustCas.
    const lines = [];
    const at = now();
    const trusted = trustCas([...loadedInventories.flatMap((inventory) => inventory.extraCaFiles), ...plan.extraCaFiles], {
      tlsModule: host.tlsModule, say: (line) => lines.push(line), now: at,
    });
    if (trusted.result !== null) {
      // A certificate that has expired at the same now fails the line too, with the same text, which names it
      // expired: the CAs were set, so every target is still checked, and the FAIL alone makes doctor give 1.
      const text = lines.join('; ');
      const expired = trusted.error === undefined && trusted.result.certificates.some((certificate) => hasExpired(certificate, at));
      precheck(RUN, 'extra CAs', trusted.error ?? (expired ? text : null), text);
    }
    // What a killed ksproxy left, before anything opens: first the programs it started (src/started.js).
    for (const line of await endLeftovers(env, proc.pid)) {
      if (line.startsWith('WARN ')) show(RUN, { event: 'target_warn', message: line.slice(5) }, [], 'leftovers');
      else precheck(RUN, 'leftovers', null, line);
    }
    // What a killed doctor left, before anything opens: its proxies and ssh masters are stopped, its folder removed.
    for (const line of await reapDoctorFolders(withoutVariables(env, credentials), proc.pid)) precheck(RUN, 'leftovers', null, line);
    if (listen.length > 0) await checkListener();
    for (const [i, project] of projects.entries()) {
      if (stopping) break;
      if (inventories[i] !== null && !live[i] && trusted.error === undefined) {
        await checkProject(project, inventories[i], picks[i], credentials, trusted.result, vault);
      }
    }
    if (stopping) report(RUN, false, { message: `stopped: ${reason}` }, [], 'doctor');
    const ports = counts.forwards === 0 ? '' : `; ${counts.forwardsOk} of ${counts.forwards} port forwards OK`;
    write(`${counts.ok} of ${counts.total} targets OK${ports}\n`);
    return counts.failed === 0 ? 0 : 1;
  } finally {
    for (const [name, handler] of handlers) proc.off(name, handler);
    proc.stdout.off('error', onOutputError);
  }
}
