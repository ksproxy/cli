import fs from 'node:fs';
import path from 'node:path';
import { logOptionsFor } from '../log/audit.js';
import {
  checkAccess, checkNamed, refusalText,
} from '../inventory/inventory-access.js';
import {
  credentialVariables, oldFieldWarnings, referencesOf, tunnelRoute,
} from '../inventory/inventory.js';
import { baseOf, kindsOf } from '../kinds/own.js';
import { sshPasswordProblem } from '../kinds/ssh/askpass.js';
import { makeLogPrinter, parseLogFormat } from '../log/log-format.js';
import { OWNER_LABEL } from '../ports/owner-ports.js';
import {
  FORWARD_KEY, forwardCluster, forwardsOf, newClusters,
} from '../ports/portforward.js';
import { isSecretRef } from '../secrets/secret-file.js';
import { everyCredential } from '../inventory/projects.js';
import { secretSources } from '../secrets/secret-sources.js';
import { loadProject, nameOf } from '../start/start-many.js';
import { stopSignals, withoutVariables } from '../start/start.js';
import { makeTerminal } from './terminal.js';
import { vaultAccess } from '../secrets/vault-access.js';
import { forwardAbout, reviewerAbout } from '../secrets/credentials.js';
import { sayText } from '../texts/say.js';

// ksproxy validate: whether every value from a secret or a variable is provided and the inventory file is well formed,
// without contacting anything, without running a program of the inventory and without reading a file of a credential.
// The inventory of each project (an error is one FAIL line with the text of start), then every credential of every
// target, reviewer, tunnel and new port forward: a secret remembered, an env variable set. A file, a bash source and a
// command of secrets are only named: start and doctor use them. It writes nothing, asks for no missing value, and no
// line holds a value, a path of a file source or the args of a bash source.

// The holes of the columns are the fields of the log, so each is filled with itself.
const COLUMNS = Object.fromEntries(['kind', 'name', 'status', 'command'].map((field) => [field, `{${field}}`]));
const FORMAT = parseLogFormat(sayText('validateColumns', COLUMNS)).format;
// A line is never clipped: the reason can be long.
const NO_CLIP = Number.MAX_SAFE_INTEGER;
const SIGNALS = { SIGINT: sayText('stopCtrlC'), SIGTERM: sayText('stopSigterm'), SIGHUP: sayText('stopTerminal') };
const EVENTS = { OK: 'doctor_ok', FAIL: 'doctor_fail', WARN: 'target_warn' };
// The keys of a validated target that name a credential, by the word of credentials that fills them.
const NAMED = [['userEnv', 'user'], ['uriEnv', 'uri'], ['passwordEnv', 'password'], ['apiKeyEnv', 'apiKey'], ['tokenEnv', 'token'], ['keyEnv', 'apiKey']];
const AUTH = [['basicUserEnv', 'user'], ['bearerEnv', 'token'], ['basicPasswordEnv', 'password'], ['tokenEnv', 'token'], ['apiKeyEnv', 'apiKey'], ['headerEnv', 'headers']];
// The keys that hold a whole file.
const PATHS = ['identityFile', 'kubeconfig', 'clientConfig'];

// A whole file: the path of one that the program reads itself, or the reference of its source.
const fileItem = (label, value) => (isSecretRef(value) ? { label, name: value } : { label, path: value });

// The password of an ssh login and the path of its key, of a tunnel or a route.
const loginItems = (way, prefix) => [
  ...(way.passwordEnv === undefined ? [] : [{ label: `${prefix}password`, name: way.passwordEnv, ssh: true }]),
  ...(way.identityFile === undefined ? [] : [fileItem(`${prefix}identityFile`, way.identityFile)]),
];

// The variables of env of a command target (each value a name) or of a local mcp server ({ fromEnv }).
function envItems(kind, env = {}) {
  return Object.entries(env).flatMap(([variable, value]) => {
    const name = kind === 'command' ? value : value.fromEnv;
    return name === undefined ? [] : [{ label: `env.${variable}`, name }];
  });
}

// Every credential of a validated target, in the order of the lines: { label, name } for a name of a variable or a
// reference of credentials, or { label, path } for a file.
function itemsOf(kind, target) {
  const { auth, tunnel } = target;
  return [
    ...(typeof target.user === 'string' ? [{ label: 'user', plain: true }] : []),
    ...NAMED.flatMap(([key, label]) => (typeof target[key] === 'string' ? [{ label, name: target[key], ssh: kind === 'ssh' }] : [])),
    ...AUTH.flatMap(([key, label]) => (typeof auth?.[key] === 'string' ? [{ label, name: auth[key] }] : [])),
    ...Object.values(target.secretHeaders ?? {}).map((name, n) => ({ label: `headers[#${n + 1}]`, name })),
    ...envItems(kind, ['command', 'mcp'].includes(kind) ? target.env : {}),
    ...PATHS.flatMap((key) => (typeof target[key] === 'string' ? [fileItem(key, target[key])] : [])),
    ...(tunnel === undefined || tunnel === null ? [] : loginItems(tunnel, 'tunnel.')),
  ];
}

// Whether a bash that this user may run is in a folder of PATH.
function hasBash(searched = '') {
  return searched.split(path.delimiter).filter((dir) => dir !== '').some((dir) => {
    const file = path.join(dir, 'bash');
    try {
      fs.accessSync(file, fs.constants.X_OK);
      return fs.statSync(file).isFile();
    } catch {
      return false;
    }
  });
}

// A source that only a program gives, or a file: not used here, so there is no value to check.
const notRun = (label, what) => ({ text: sayText('sourceNotRun', { label, what }) });
const notRead = (label) => ({ text: sayText('sourceNotRead', { label }) });

// What a value that was read is, without the value: its source and name.
function sourceText(got, name) {
  if (got.from === 'env') return sayText('valueFromVariable', { name });
  return got.from === 'store' ? sayText('valueRemembered', { name }) : 'plain';
}

// One credential: { text } or { error }, each with its label in front.
async function checkItem(item, {
  sources, refs, about, commands, held, searched,
}) {
  const { label } = item;
  if (item.plain) return { text: sayText('valuePlain', { label }) };
  if (item.path !== undefined) return notRead(label);
  const ref = refs.get(item.name);
  if (ref?.source.from === 'file') return notRead(label);
  if (ref?.source.from === 'bash') return hasBash(searched) ? notRun(label, 'bash') : { error: sayText('bashNotFound', { label }) };
  // An old field: its variable comes before its command, as at start.
  if (ref === undefined && !held.get(item.name) && Object.hasOwn(commands, item.name)) return notRun(label, sayText('sourceCommand', { name: item.name }));
  const got = ref === undefined ? await sources.lookup(item.name, about) : await sources.read(ref.source, about, ref.whole);
  if (got.error !== undefined) return { error: `${label}: ${got.error}` };
  const name = ref === undefined ? item.name : ref.source.key;
  // ssh takes one line: start refuses another value at the login.
  const problem = item.ssh ? sshPasswordProblem(item.name, got.value) : null;
  if (problem !== null) return { error: `${label}: ${problem}` };
  // kubectl is not run here: only an open reads what a kubeconfig holds.
  const later = label === 'kubeconfig' ? sayText('checkedAtStart') : '';
  return { text: `${label}: ${sourceText(got, name)}${later}`, value: got.value };
}

// Runs ksproxy validate for the projects of plan: { projects }, or with --all-projects also everyProject: true. env is
// the root env, without a project. host.process is the real process; host.access and host.vault are for a test. Gives
// 0 when every line is OK or WARN, else 1.
export async function validate(plan, env, host) {
  const { process: proc, access: given } = host;
  const several = plan.everyProject === true || plan.projects.length > 1;
  const printer = makeLogPrinter({ format: FORMAT, several, maxName: Infinity });
  const totals = {
    ok: 0, targets: 0, warnings: 0, failed: 0,
  };
  const signals = stopSignals();
  const stop = signals.signal();
  let reason = null;
  const terminal = makeTerminal({ input: proc.stdin, output: proc.stderr, signals: proc });
  const handlers = Object.entries(SIGNALS).map(([name, why]) => [name, () => {
    reason ??= why;
    signals.fire();
  }]);
  // A closed output, such as a pipe to head, stops the run as a signal does.
  let alive = true;
  const closed = () => {
    alive = false;
    reason ??= sayText('stopOutput');
    signals.fire();
  };
  const write = (text) => {
    if (!alive) return;
    try {
      proc.stdout.write(`${text}\n`);
    } catch {
      closed();
    }
  };
  const line = (kind, name, status, message) => {
    if (status === 'FAIL') totals.failed += 1;
    if (status === 'WARN') totals.warnings += 1;
    write(printer.line({
      ts: new Date().toISOString(), event: EVENTS[status], ...(kind === null ? {} : { kind }), message,
    }, { ...logOptionsFor(proc.stdout, env), width: NO_CLIP, name }));
  };

  // One line for one entry: FAIL with what is wrong, else WARN with the old fields, else OK with the sources. refuses
  // gives what the kind would refuse in the values read, by the names that the target uses for them, or null.
  const entry = async (kind, name, items, warnings, context, refuses = () => null) => {
    const results = [];
    for (const item of items) {
      if (stop.aborted) return false;
      results.push(await checkItem(item, context));
    }
    if (stop.aborted) return false;
    const errors = results.flatMap((r) => (r.error === undefined ? [] : [r.error]));
    // A kind judges its values only when it has all of them: one that only a program gives is not read here.
    if (errors.length === 0 && items.every((item, i) => item.plain || item.path !== undefined || results[i].value !== undefined)) {
      const values = items.flatMap((item, i) => (results[i].value === undefined ? [] : [[item.name, results[i].value]]));
      const refused = refuses(Object.fromEntries(values));
      if (refused !== null) {
        // The kind names the source; the line names the key too: that of the longest name of the text.
        const named = items.filter((item) => item.name !== undefined && refused.includes(item.name)).sort((a, b) => b.name.length - a.name.length);
        errors.push([...named.slice(0, 1).map((item) => item.label), refused].join(': '));
      }
    }
    let status = 'OK';
    let message = results.map((r) => r.text).join('; ') || sayText('noCredentials');
    if (errors.length > 0) {
      status = 'FAIL';
      message = errors.join('; ');
    } else if (warnings.length > 0) {
      status = 'WARN';
      message = warnings.join('; ');
    }
    line(kind, name, status, message);
    return status !== 'FAIL';
  };

  const checkProject = async (project, inventory, vault) => {
    const prefix = several ? `${nameOf(project)}/` : '';
    const held = new Map(credentialVariables(inventory).map((name) => [name, env[name]]));
    const refs = referencesOf(inventory);
    const sources = secretSources({
      held,
      // No command is ever run.
      commands: {},
      commandEnv: {},
      vault,
      terminal,
      ask: false,
      signal: stop,
      refs,
    });
    const context = (about) => ({
      sources, refs, about, commands: inventory.secrets, held, searched: env.PATH,
    });
    for (const [name, reviewer] of Object.entries(inventory.reviewers)) {
      const items = reviewer.keyEnv === null ? [] : [{ label: 'apiKey', name: reviewer.keyEnv }];
      await entry(null, `${prefix}${sayText('reviewerName', { name })}`, items, oldFieldWarnings(inventory, 'reviewer', name), context(reviewerAbout(name)));
    }
    for (const kind of kindsOf(inventory)) {
      for (const target of inventory[kind.key]) {
        const route = tunnelRoute(inventory, kind.key, target.name);
        // The login of a port forward is checked at the forward.
        const tunnel = route === null || route.forward !== undefined ? [] : loginItems(route, 'tunnel.');
        totals.targets += 1;
        const fine = await entry(
          kind.label,
          `${prefix}${target.name}`,
          [...itemsOf(baseOf(kind), target), ...tunnel],
          oldFieldWarnings(inventory, kind.key, target.name),
          context(target.name),
          (secrets) => kind.valueProblem?.(target, secrets, { tunnel: route !== null }) ?? null,
        );
        if (fine) totals.ok += 1;
      }
    }
    // The port forwards with a new server or a new cluster, which are no targets.
    for (const forward of forwardsOf(inventory).filter((f) => f.target === null)) {
      const cluster = newClusters(inventory).includes(forward.cluster) ? forwardCluster(inventory, forward.cluster) : null;
      const route = tunnelRoute(inventory, FORWARD_KEY, forward.name);
      const items = [
        ...loginItems(route, ''),
        ...(cluster === null ? [] : [fileItem('kubeconfig', cluster.kubeconfig), ...loginItems(cluster.tunnel ?? {}, 'tunnel.')]),
      ];
      await entry(OWNER_LABEL, `${prefix}${forward.name}`, items, oldFieldWarnings(inventory, FORWARD_KEY, forward.name), context(forwardAbout(forward.name)));
    }
  };

  // The inventory of one project: its line, then the credentials when it loaded.
  const project = async (name, loaded, vault) => {
    const check = several ? sayText('inventoryOf', { project: nameOf(name) }) : 'inventory';
    if (loaded.error !== undefined) {
      line(null, check, 'FAIL', loaded.error);
      return;
    }
    const { inventory } = loaded;
    const named = checkNamed([inventory], given);
    if (named.refusal !== null) {
      line(null, check, 'FAIL', refusalText(named.problems, sayText('namedFiles')));
      return;
    }
    const targets = kindsOf(inventory).reduce((n, kind) => n + inventory[kind.key].length, 0);
    const reviewers = Object.keys(inventory.reviewers).length;
    const more = reviewers === 0 ? '' : sayText('loadedReviewers', { reviewers });
    line(null, check, 'OK', `${sayText('loadedCounts', { targets })}${more}`);
    await checkProject(name, inventory, vault);
  };

  for (const [name, handler] of handlers) proc.on(name, handler);
  proc.stdout.on('error', closed);
  try {
    printer.setNames([{ name: several ? sayText('inventoryOf', { project: 'x'.repeat(8) }) : 'inventory' }]);
    const access = checkAccess(plan.projects, env, given);
    if (access.refusal !== null) {
      line(null, 'inventory', 'FAIL', refusalText(access.problems));
    } else {
      const loaded = plan.projects.map((name) => loadProject(name, env));
      const inventories = loaded.flatMap((one) => (one.inventory === undefined ? [] : [one.inventory]));
      printer.setNames(namesOf(plan.projects, loaded, several));
      // The store, and the keychain program it may run, get no credential variable of any valid inventory file.
      const credentials = inventories.flatMap((inventory) => credentialVariables(inventory));
      const vault = host.vault ?? vaultAccess({ env: withoutVariables(env, [...credentials, ...everyCredential(env)]), terminal });
      for (const [i, name] of plan.projects.entries()) {
        if (stop.aborted) break;
        await project(name, loaded[i], vault);
      }
    }
    if (reason !== null) line(null, 'validate', 'FAIL', sayText('stoppedRun', { why: reason }));
    const ok = sayText('targetsOk', { ok: totals.ok, total: totals.targets });
    write(`${ok}${sayText('warningCount', { warnings: totals.warnings })}`);
    return totals.failed === 0 ? 0 : 1;
  } finally {
    for (const [name, handler] of handlers) proc.off(name, handler);
    proc.stdout.off('error', closed);
  }
}

// The names of every line, for the width of the name column.
function namesOf(projects, loaded, several) {
  return projects.flatMap((project, i) => {
    const prefix = several ? `${nameOf(project)}/` : '';
    const { inventory } = loaded[i];
    const check = several ? sayText('inventoryOf', { project: nameOf(project) }) : 'inventory';
    if (inventory === undefined) return [{ name: check }];
    const names = [
      ...Object.keys(inventory.reviewers).map((name) => sayText('reviewerName', { name })),
      ...kindsOf(inventory).flatMap((kind) => inventory[kind.key].map((t) => t.name)),
      ...forwardsOf(inventory).filter((f) => f.target === null).map((f) => f.name),
    ];
    return [{ name: check }, ...names.map((name) => ({ name: `${prefix}${name}` }))];
  });
}
