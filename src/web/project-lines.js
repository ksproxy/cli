import { PROJECT_DEFAULT } from '../inventory/paths.js';
import { isSecretRef } from '../secrets/secret-file.js';
import { WORDS, inventoryOf, writtenOf } from './data.js';
import { tunnelRoute } from '../inventory/inventory.js';
import {
  FORWARD_KEY, forwardCluster, forwardsOf, newClusters,
} from '../ports/portforward.js';
import { fieldsOf, jsonOf, rulesOf } from './fields.js';
import { kindByKey } from '../kinds/index.js';
import { PORT_KIND } from '../log/audit.js';
import {
  forwardLine, projectLine, secretsLine, targetLine,
} from './lines.js';
import { secretNameOf } from '../secrets/credentials.js';
import { PROJECT_ERRORS, WORDS as PAGE } from './page/words.js';

// The lines of one project for the web page, from what the state holds of it (a Watched, see src/web/state.js) and what
// start told: never from a raw entry of a file. Settings, rules and the JSON view come only from fieldsOf, rulesOf and jsonOf of
// src/web/fields.js, the state of a target from session.json or the lines of the log, never a reason.

// The words of a session that runs.
const RUNNING = new Set([WORDS.here, WORDS.elsewhere, WORDS.noRequests, WORDS.closing]);
// The text of a project whose inventory file cannot be read, and of one that is not valid: the error itself can name a
// path or a value of the file.
export const CANNOT_READ = PROJECT_ERRORS.unreadable;
export const NOT_VALID = PROJECT_ERRORS.notValid;
// The state of a secret: the page compares what it gets with the same words.
export const SECRET_STATES = Object.freeze({ set: PAGE.secret.set, missing: PAGE.secret.missing, notUsed: PAGE.secret.notUsed });

export const outName = (name) => name ?? PROJECT_DEFAULT;
// The label of the kind of a Target or a TargetView: that of an own kind is on it.
export const labelOf = (item) => item.label ?? kindByKey(item.kind).label;
export const keyOf = (kind, name) => `${kind}:${name}`;

// What fieldsOf, rulesOf and jsonOf give for a Target of readProjects, made once for each. jsonOf gets the entry as the
// file has it (writtenOf; the raw entry of a file that is not valid), else it falls back to the validated target.
const MADE = new WeakMap();
export function settingsOf(item) {
  if (!MADE.has(item)) MADE.set(item, { fields: fieldsOf(item), rules: rulesOf(item), json: jsonOf(item, writtenOf(item) ?? item.raw) });
  return MADE.get(item);
}

// The text of the error of a Project. unreadable: the file could not be read (the flag of the InventoryError).
export function errorText(error, unreadable) {
  if (error === null) return null;
  return unreadable === true ? CANNOT_READ : NOT_VALID;
}

// The Targets of the inventory of a watched project, by KIND LABEL:NAME; a raw entry without a name is left out.
export function itemsOf(project) {
  return new Map(project.targets.filter((t) => typeof t.name === 'string').map((t) => [keyOf(labelOf(t), t.name), t]));
}

// How the state of a target is known: from session.json while the session runs, from the lines of the log while it
// opens (here, or elsewhere) and has no session.json yet, else not at all.
function sourcesOf(w) {
  const view = w.view ?? { word: null, pid: null, targets: [], startedAt: null };
  const runs = view.pid !== null;
  return {
    view, runs, fromLog: !runs && (view.word === WORDS.here || view.word === WORDS.opening), running: RUNNING.has(view.word),
  };
}

// The state of one target or port and its time: since is the ts of its last line when that line gave this state, else
// the start of the session.
function stateOf(w, key, fromFile, src) {
  const line = w.tally.states.get(key);
  let state = null;
  if (src.runs) state = fromFile;
  else if (src.fromLog) state = line?.state ?? null;
  const since = line !== undefined && line.state === state ? line.at : null;
  return { state, since: since ?? (state !== null && src.runs ? src.view.startedAt : null) };
}

// The target lines of a watched project: each target of its inventory, then each of the session that the file has not.
export function targetLines(w) {
  const src = sourcesOf(w);
  const live = new Map(src.view.targets.map((t) => [keyOf(labelOf(t), t.name), t]));
  const running = new Map();
  if (src.running) {
    for (const call of w.tally.running.values()) running.set(call.key, (running.get(call.key) ?? 0) + 1);
  }
  const lineOf = (key, kind, name, item) => {
    const shown = live.get(key);
    const { fields, rules, json } = item === null ? { fields: [], rules: null, json: null } : settingsOf(item);
    const description = item?.target === null ? null : fields.find((row) => row.name === 'description')?.value ?? null;
    const base = (item ?? shown).base;
    return targetLine({
      project: outName(w.name),
      ...(base === undefined ? {} : { like: kindByKey(base).label }),
      kind,
      name,
      description,
      ...stateOf(w, key, shown?.state ?? null, src),
      otherRules: shown?.otherRules === true,
      running: running.get(key) ?? 0,
      fields,
      rules,
      json,
    });
  };
  const lines = [...w.items].map(([key, item]) => lineOf(key, labelOf(item), item.name, item));
  for (const [key, t] of live) {
    if (!w.items.has(key)) lines.push(lineOf(key, labelOf(t), t.name, null));
  }
  return lines;
}

// The forward lines of a watched project: the port forwards of its inventory that have a local port.
export function forwardLines(w) {
  const src = sourcesOf(w);
  return w.forwards.map((f) => {
    const key = keyOf(PORT_KIND, f.name);
    const shown = stateOf(w, key, w.session?.states.get(f.name) ?? null, src);
    return forwardLine({
      project: outName(w.name),
      name: f.name,
      description: f.description,
      port: f.localPort,
      state: shown.state,
    });
  });
}

// The project line of a watched project, with the list of its target lines.
export function projectLineOf(w, own, targets) {
  const view = w.view ?? {};
  return projectLine({
    project: outName(w.name),
    word: view.word ?? null,
    own,
    error: errorText(w.project.error, w.project.unreadable),
    startedAt: view.startedAt ?? null,
    calls: view.calls ?? 0,
    lastCall: view.lastCall ?? null,
    more: view.moreTargets ?? 0,
    targets: targets.map((t) => ({ kind: t.kind, name: t.name })),
    forwards: w.forwards.map((f) => f.name),
  });
}

// The saved passwords of the connections that kind.secrets does not name, as { name, kind, by } with by the name of the
// target or port forward that uses it (kind the label that the log uses): the tunnel of a service target and the route
// of a target or port forward through an ssh server (the route of tunnelRoute), and the tunnel of a new cluster of the
// port forwards, used by the entries that go through it. Names and pairs only: never a host, a jump or a file.
function routePasswords(inventory, items) {
  const found = [];
  // The saved password of a connection, and its files that come from a source.
  const take = (way, kind, by) => {
    if (way?.passwordEnv !== undefined) found.push({ name: way.passwordEnv, kind, by });
    for (const name of [way?.identityFile, way?.kubeconfig].filter(isSecretRef)) {
      found.push({
        name, kind, by, whole: true,
      });
    }
  };
  for (const item of items) take(tunnelRoute(inventory, item.kind, item.name), labelOf(item), item.name);
  const entries = forwardsOf(inventory);
  for (const entry of entries) take(tunnelRoute(inventory, FORWARD_KEY, entry.name), PORT_KIND, entry.name);
  for (const cluster of newClusters(inventory)) {
    const { kubeconfig, tunnel } = forwardCluster(inventory, cluster);
    for (const entry of entries.filter((e) => e.cluster === cluster)) {
      take(tunnel, PORT_KIND, entry.name);
      take({ kubeconfig }, PORT_KIND, entry.name);
    }
  }
  return found;
}

// The secrets of a watched project: the names that its targets read (kind.secrets(target).env, never files or values),
// with the targets that use each; those that start told, with their source and date; and those that a line of the log
// says are not set. own: start told that this project runs here; only then are source, date and set known.
export function secretsLineOf(w, own, told) {
  const items = new Map();
  // forms: how the name is read, "env" for a variable of "from": "env", else "other"; whole: it gives a whole file.
  const itemOf = (name, ref = null, whole = false) => {
    if (!items.has(name)) items.set(name, {
      name, usedBy: [], told: null, forms: new Set(), whole: false,
    });
    const item = items.get(name);
    if (ref !== null) item.forms.add(ref.startsWith('env ') ? 'env' : 'other');
    if (whole) item.whole = true;
    return item;
  };
  for (const item of w.items.values()) {
    if (item.target === null) continue;
    const kind = kindByKey(item.base ?? item.kind);
    const own = kind.secrets === undefined ? { env: [] } : kind.secrets(item.target);
    // A user-name variable holds no secret: start leaves it out of the pipe, so it is no secret here.
    for (const ref of own.env.filter((one) => !(own.users ?? []).includes(one))) {
      // A source of credentials that names no variable (a file, a command of bash) is no secret by name.
      const name = secretNameOf(ref);
      const { target } = item;
      const whole = [target.identityFile, target.kubeconfig, target.clientConfig, target.tunnel?.identityFile].includes(ref);
      if (name !== null) itemOf(name, ref, whole).usedBy.push({ kind: labelOf(item), name: item.name });
    }
  }
  const inventory = inventoryOf(w.project);
  if (inventory !== null) {
    for (const {
      name: ref, kind, by, whole,
    } of routePasswords(inventory, w.items.values())) {
      const name = secretNameOf(ref);
      if (name !== null) itemOf(name, ref, whole).usedBy.push({ kind, name: by });
    }
  }
  for (const one of told ?? []) itemOf(one.name).told = one;
  const missing = new Set();
  for (const text of w.tally.missing.values()) {
    const whole = text.startsWith('file ');
    const ref = whole ? text.slice('file '.length) : text;
    const name = secretNameOf(ref);
    missing.add(name);
    itemOf(name, ref, whole);
  }
  const stateOfSecret = (item) => {
    if (missing.has(item.name)) return SECRET_STATES.missing;
    if (!own) return null;
    return item.told === null ? SECRET_STATES.notUsed : SECRET_STATES.set;
  };
  return secretsLine({
    project: outName(w.name),
    known: own,
    items: [...items.values()].sort((a, b) => a.name.localeCompare(b.name)).map((item) => ({
      name: item.name,
      // Only a variable of env: the store cannot give it.
      ...(item.forms.size === 1 && item.forms.has('env') ? { env: true } : {}),
      // A whole file: set with --from-file.
      ...(item.whole ? { file: true } : {}),
      source: item.told?.source ?? null,
      since: item.told?.since ?? null,
      state: stateOfSecret(item),
      usedBy: item.usedBy,
    })),
  });
}
