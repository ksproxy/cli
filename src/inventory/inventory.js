import path from 'node:path';
import {
  DEFAULT_OUTPUT_KIB, InventoryError, MAX_OUTPUT_KIB, NAME_RE, SECRET_VARIABLE_RE, absolutePath, checkCommon, checkFileRoots,
  checkInteger, checkKeys, checkSecretVariable, checkServiceUrl, isObject,
} from './checks.js';
import { credentialRefs, reviewerAbout, secretNameOf } from '../secrets/credentials.js';
import { isSecretRef } from '../secrets/secret-file.js';
import { jsonErrorPlace } from './json-place.js';
import { sanitizeForTerminal } from '../cli/text.js';
import { KINDS } from '../kinds/index.js';
import {
  baseOf, checkedKind, keepKinds, kindsOf,
} from '../kinds/own.js';
import { checkTunnel } from '../kinds/engines/tunnel.js';
import { knownHostsFiles } from '../kinds/ssh/master.js';
import {
  FORWARD_KINDS, FORWARD_KEY, SECTION_KEY, checkForwardAddress, checkSection, checkSharedRoute, forwardCluster, heldByTargets,
  keepForwards, newClusterFiles, newClusters, settleForwards, takeForward, sharedNames, validateForwarded,
} from '../ports/portforward.js';
import { repeatedKeyProblem } from './raw-inventory.js';
import { readLimitedFile } from './trust.js';

export { InventoryError };

// The old fields of a sample that name a variable, by the key of credentials that replaces each.
const SAMPLE_KEYS = {
  uriEnv: 'uri', userEnv: 'user', passwordEnv: 'password', apiKeyEnv: 'apiKey', tokenEnv: 'token',
};
const SAMPLE_FILES = ['kubeconfig', 'clientConfig'];

// The sample entry of a kind in the form of credentials: each value from a source object. The sample of a kind keeps the
// fields that its validate reads.
function inNewForm(entry) {
  const out = {};
  const credentials = {};
  const secret = (key) => ({ from: 'secret', key });
  // The object stands where the first field that it replaces stood.
  const put = (key, value) => {
    out.credentials = credentials;
    credentials[key] = value;
  };
  for (const [field, value] of Object.entries(entry)) {
    if (Object.hasOwn(SAMPLE_KEYS, field)) put(SAMPLE_KEYS[field], secret(value));
    else if (field === 'user') put('user', value);
    else if (SAMPLE_FILES.includes(field)) put(field, { from: 'file', key: value });
    else if (field === 'auth') put('token', secret(value.bearerEnv));
    else if (field === 'env') {
      out.env = Object.fromEntries(Object.entries(value).map(([name, one]) => [name, isObject(one) ? secret(one.fromEnv) : one]));
    } else out[field] = value;
  }
  return out;
}

// What ksproxy init writes: under "targets", the sample of each kind in list order, from freeSample of the ports in taken
// for a kind that has it, in the form of credentials. A kind whose sample is empty (sqlite) is left out, so that init
// writes nothing for it.
export function sampleInventory(taken = new Set()) {
  return {
    targets: Object.fromEntries(KINDS.filter((kind) => kind.sample.length > 0)
      .map((kind) => [kind.key, (kind.freeSample === undefined ? kind.sample : kind.freeSample(taken)).map(inNewForm)])),
  };
}

const REVIEWER_KEYS = ['baseUrl', 'model', 'keyEnv', 'timeoutSeconds', 'maxCalls'];
const MODEL_RE = /^[\x21-\x7e]{1,200}$/;
const LONE_STAR_ESCAPE = /(?<!\\)\\\*/;

function checkReviewers(raw, credentials) {
  if (raw === undefined) return {};
  if (!isObject(raw)) throw new InventoryError('inventory: reviewers: must be an object');
  const out = {};
  for (const [name, entry] of Object.entries(raw)) {
    const where = `reviewer "${name}"`;
    if (!NAME_RE.test(name)) throw new InventoryError(`${where}: name: must match ${NAME_RE}`);
    if (!isObject(entry)) throw new InventoryError(`${where}: must be an object`);
    const taken = credentials.take('reviewer', entry, where, reviewerAbout(name));
    credentials.keep(`reviewer:${name}`, taken.warnings);
    checkKeys(taken.entry, REVIEWER_KEYS, where);
    const url = checkServiceUrl(entry.baseUrl, `${where}: baseUrl`);
    if (typeof entry.model !== 'string' || !MODEL_RE.test(entry.model)) {
      throw new InventoryError(`${where}: model: must be 1 to 200 printable characters without spaces`);
    }
    const { keyEnv } = taken.entry;
    if (keyEnv !== undefined) checkSecretVariable(keyEnv, `${where}: keyEnv`, 'the key');
    out[name] = taken.restore({
      name,
      baseUrl: url.href.endsWith('/') ? url.href : `${url.href}/`,
      model: entry.model,
      keyEnv: keyEnv ?? null,
      timeoutSeconds: checkInteger(entry.timeoutSeconds, 10, 1, 60, `${where}: timeoutSeconds`),
      maxCalls: checkInteger(entry.maxCalls, 200, 1, 100000, `${where}: maxCalls`),
    });
  }
  return out;
}

// The extra CA files that every TLS connection of ksproxy trusts on top of the usual CAs, for a proxy that signs with
// its own root CA: [] when left out, else one or more paths, each absolute or after ~/, as caFile, and no two that name
// the same file once expanded and normalised. Each is { written, path }: the text as written, for the messages, and
// the absolute path.
function checkExtraCaFiles(raw) {
  if (raw === undefined) return [];
  if (!Array.isArray(raw)) throw new InventoryError('inventory: extraCaFiles: must be a list of paths');
  if (raw.length === 0) throw new InventoryError('inventory: extraCaFiles: must name at least one file');
  const seen = new Map();
  return raw.map((written, i) => {
    const where = `inventory: extraCaFiles[${i}]`;
    const file = path.resolve(absolutePath(written, where));
    if (seen.has(file)) throw new InventoryError(`${where}: names the same file as extraCaFiles[${seen.get(file)}]`);
    seen.set(file, i);
    return { written, path: file };
  });
}

// Every variable that holds a credential, for the environment of the programs that ksproxy runs: the name of each
// old field, and the key of each source from "secret" or "env". The other sources name no variable. See
// namedSecrets for what is read.
export function credentialVariables(inventory, connections = undefined) {
  return namedSecrets(inventory, connections).map(secretNameOf).filter((name) => name !== null);
}

// What holds a credential, each a variable's name or a reference of credentials: the key of each reviewer that names
// one, then what a kind with secrets names for each of its inventory entries, selected or not, then the saved password
// (passwordEnv) and a key file from a source of each connection of the file that no target opens itself: each route of a
// service tunnel or a port forward, then the tunnel of each new cluster of the port forwards, and the kubeconfig of each
// new cluster when it comes from a source. validateInventory gives those connections
// (connections), as the routes are not kept yet when it calls this; every other caller leaves it out, and the routes
// of the inventory are read, so that it throws for an inventory that validateInventory did not give, as tunnelRoute
// does: a name that is missed quietly would leave its variable in the environment of kubectl proxy and of every other
// program.
// kinds are those of the inventory: validateInventory gives them, as it keeps them only once it is done.
function namedSecrets(inventory, connections, kinds = kindsOf(inventory)) {
  const ways = connections ?? connectionsOf(inventory);
  const names = Object.values(inventory.reviewers).map((r) => r.keyEnv).filter((name) => name !== null);
  for (const kind of kinds) {
    if (kind.secrets === undefined) continue;
    for (const t of inventory[kind.key]) names.push(...kind.secrets(t).env);
  }
  for (const way of ways) {
    if (way.passwordEnv !== undefined) names.push(way.passwordEnv);
    names.push(...[way.identityFile, way.kubeconfig].filter(isSecretRef));
  }
  return names;
}

// What validateInventory kept of the credentials of an inventory that it gave; any other object throws.
function credentialsOf(inventory) {
  const kept = CREDENTIALS.get(inventory);
  if (kept === undefined) throw new Error('credentials: not an inventory that validateInventory gave');
  return kept;
}

// The references of an inventory that validateInventory gave, for lookup of src/secrets/secret-sources.js.
export const referencesOf = (inventory) => credentialsOf(inventory).refs;

// The paths of the file sources of an inventory, which no local target may reach.
export const credentialFiles = (inventory) => credentialsOf(inventory).files;

// The warnings for the old fields of one entry: kind a kind key, "portforward" or "reviewer".
export const oldFieldWarnings = (inventory, kind, name) => credentialsOf(inventory).warnings.get(`${kind}:${name}`) ?? [];

// The warnings for old fields that stand on no target: those of the reviewers that the targets given use, then those
// of the port forwards given, each with its name in front.
export function sharedOldFieldWarnings(inventory, targets, forwards) {
  const reviewers = [...new Set(targets.flatMap((target) => (target.review ? [target.review.reviewer] : [])))];
  const of = (kind, label, name) => oldFieldWarnings(inventory, kind, name).map((text) => `${label} "${name}": ${text}`);
  return [
    ...reviewers.flatMap((name) => of('reviewer', 'reviewer', name)),
    ...forwards.flatMap((forward) => of('portforward', 'portforward', forward.name)),
  ];
}

// What the new clusters of the port forwards open with: the tunnel of each that has one, and its kubeconfig.
const clusterWays = (clusters) => clusters.flatMap((c) => [...(c.tunnel === null ? [] : [c.tunnel]), { kubeconfig: c.kubeconfig }]);

// The connections of an inventory that validateInventory gave which may name a saved password: its routes, then the
// tunnel of each new cluster of the port forwards. Any other object throws.
function connectionsOf(inventory) {
  const routes = ROUTES.get(inventory);
  if (routes === undefined) throw new Error('credentialVariables: not an inventory that validateInventory gave');
  return [...routes.values(), ...clusterWays(newClusters(inventory).map((name) => forwardCluster(inventory, name)))];
}

// The key secrets: for a variable name, the command that gives its value: { NAME: { command: [program, ...words] } },
// {} when left out. A name is a variable name as tokenEnv is, and must be one of used, the names that a target or a
// reviewer uses. The program is a name found on PATH (no "/") or an absolute path; there is no shell. The text of a
// key mistake never repeats the key, which may be a mistyped secret.
function checkSecrets(raw, used) {
  if (raw === undefined) return {};
  if (!isObject(raw)) throw new InventoryError('inventory: secrets: must be an object');
  const out = {};
  for (const [name, entry] of Object.entries(raw)) {
    if (!SECRET_VARIABLE_RE.test(name) || name.startsWith('KSPROXY_')) {
      throw new InventoryError('inventory: secrets: a key must be the name of an environment variable (capitals, digits and "_") that does not start with KSPROXY_');
    }
    const where = `inventory: secrets: ${name}`;
    checkSecretVariable(name, where);
    if (!isObject(entry)) throw new InventoryError(`${where}: must be an object`);
    checkKeys(entry, ['command'], where);
    const { command } = entry;
    if (!Array.isArray(command) || command.length < 1 || command.length > 32
      || command.some((word) => typeof word !== 'string' || word === '' || word.includes('\0'))) {
      throw new InventoryError(`${where}: command: must be a list of 1 to 32 non-empty strings`);
    }
    if (command[0].includes('/') && !path.isAbsolute(command[0])) {
      throw new InventoryError(`${where}: command: the program must be a name found on PATH or an absolute path`);
    }
    if (!used.includes(name)) throw new InventoryError(`${where}: no target or reviewer uses it`);
    out[name] = { command: [...command] };
  }
  return out;
}

// The routes of the service tunnels, per inventory that validateInventory gave: "KIND:NAME" to a frozen
// { host, jumps }. They are kept here, outside the inventory and its targets, so that no spread, JSON.stringify,
// structuredClone or inspect of either can carry a route (jump commands with key paths) into session.json, AGENT.md,
// list_targets or any other output. Neither a kind key nor a target name holds a ":".
const ROUTES = new WeakMap();

// The references, the files and the warnings for old fields, per inventory that validateInventory gave.
const CREDENTIALS = new WeakMap();

// The route of one target of an inventory that validateInventory gave: { host, jumps }, frozen, jumps a list of jump
// texts, or null when the target has no tunnel. Any other object, a copy of such an inventory included, throws: a
// lost route must never look like a target without one, which would connect straight from this machine.
export function tunnelRoute(inventory, kindKey, name) {
  const routes = ROUTES.get(inventory);
  if (routes === undefined) throw new Error('tunnelRoute: not an inventory that validateInventory gave');
  return routes.get(`${kindKey}:${name}`) ?? null;
}

// The files of the service tunnels and of the port forwards of an inventory that validateInventory gave, which no local
// target may reach: the identityFile of each route that names one, then the known hosts files of its options
// (knownHostsFiles), in the order of the routes, then the files of each new cluster of the port forwards
// (newClusterFiles). Any other object, a copy included, throws: a lost route must never look like one without files,
// which would leave them open to local targets.
export function routeKeyFiles(inventory) {
  const routes = ROUTES.get(inventory);
  if (routes === undefined) throw new Error('routeKeyFiles: not an inventory that validateInventory gave');
  return [...[...routes.values()].flatMap((route) => [
    ...(route.identityFile === undefined ? [] : [route.identityFile]), ...knownHostsFiles(route.options),
  ]), ...newClusterFiles(inventory)];
}

// The known hosts files that the options of the routes of an inventory name (knownHostsFiles), or none for a value that
// validateInventory did not give.
export function routeKnownHosts(inventory) {
  return [...(ROUTES.get(inventory)?.values() ?? [])].flatMap((route) => knownHostsFiles(route.options));
}

// The tunnel of one entry. Only a brokered kind is concerned; ssh and local refuse it as an unknown key, and the
// kubernetes kind checks its own tunnel. A brokered kind gets the entry without tunnel; with a tunnel, a kind with
// tunnelTo (a service behind the route) or tunnelRuns (a client on the last server of the route) gets the route that
// checkTunnel gives, any other brokered kind is refused.
function takeTunnel(kind, entry, where) {
  if (kind.brokered !== true) return { own: entry, route: null };
  const { tunnel, ...own } = entry;
  if (tunnel === undefined) return { own, route: null };
  if (kind.tunnelTo === undefined && kind.tunnelRuns !== true) throw new InventoryError(`${where}: this kind cannot use a tunnel`);
  return { own, route: checkTunnel(tunnel, where) };
}

// The refusal of the same-server rule (checkSharedRoute of src/ports/portforward.js) for the tunnel of a target: the targets
// and port forwards behind one first server share one connection.
const TUNNEL_SHARED = (host) => (where, old) => {
  const [identityFile, options, password] = sharedNames(old, 'tunnel.');
  return `${where}: tunnel: every target behind ${host} must give the same ${identityFile}, ${options} and ${password}, or none (they share one connection)`;
};

// The frozen route that tunnelRoute gives: host and jumps, and identityFile, options and passwordEnv only when they are given. For
// a target that uses a portforward entry, forward, the name of the entry, and expect, its "to", which the connector
// compares with the address of the target; through a cluster also its place: kubernetes, namespace, service, pod and
// port.
function frozenRoute(route, forward = null) {
  const { cluster = null } = forward ?? {};
  return Object.freeze({
    host: route.host,
    jumps: Object.freeze([...route.jumps]),
    ...(route.identityFile === undefined ? {} : { identityFile: route.identityFile }),
    ...(route.options === undefined ? {} : { options: Object.freeze([...route.options]) }),
    ...(route.passwordEnv === undefined ? {} : { passwordEnv: route.passwordEnv }),
    ...(forward === null ? {} : { forward: forward.name, expect: forward.to }),
    ...cluster,
  });
}

// The keys that hold a setting of the whole file. They stand at the top level in both forms, as the section of the port
// forwards does.
const SETTINGS = ['reviewers', 'extraCaFiles', 'secrets', 'kinds'];

// What is wrong with the kinds in left, at least one, which stand at the top level beside "targets": one text that names
// them all. A kind that is in "targets" too is not to be moved, since two lists under one key would lose one of them.
function leftText(left, targets) {
  const say = (keys, one, more) => (keys.length === 0 ? []
    : [`${keys.map((key) => `"${key}"`).join(', ')} ${keys.length === 1 ? one : more}`]);
  return [
    ...say(
      left.filter((key) => Object.hasOwn(targets, key)),
      'is at the top level and in "targets": put its entries into the list in "targets"',
      'are at the top level and in "targets": put their entries into the lists in "targets"',
    ),
    ...say(
      left.filter((key) => !Object.hasOwn(targets, key)),
      'is at the top level, but this file has "targets": move it into "targets"',
      'are at the top level, but this file has "targets": move them into "targets"',
    ),
  ].join('; ');
}

// The kinds that the file defines, the key kinds: none when left out. Each is checked, also one without a target.
function checkKinds(raw) {
  if (raw === undefined) return [];
  if (!isObject(raw)) throw new InventoryError('inventory: kinds: must be an object');
  return Object.entries(raw).map(([name, definition]) => checkedKind(name, definition));
}

// The object of a file that holds the list of each kind, with its keys and lists checked: the file itself (the older
// form), or its "targets" (the form that ksproxy init writes). One file has one form: a kind at the top level beside
// "targets", and a setting inside it, are refused with the place where the key belongs.
function kindLists(raw, all) {
  const kinds = all.map((kind) => kind.key);
  checkKeys(raw, ['targets', ...kinds, ...SETTINGS, SECTION_KEY], 'inventory');
  const { targets = raw } = raw;
  const where = targets === raw ? 'inventory' : 'inventory: targets';
  if (targets !== raw) {
    if (!isObject(targets)) throw new InventoryError(`${where}: must be an object`);
    const left = Object.keys(raw).filter((key) => kinds.includes(key));
    if (left.length > 0) throw new InventoryError(`inventory: ${leftText(left, targets)}`);
    if (Object.hasOwn(targets, SECTION_KEY)) {
      throw new InventoryError(`inventory: "${SECTION_KEY}" is in "targets", but the port forwards are a section of their own, beside "targets": move it to the top level`);
    }
    const setting = Object.keys(targets).find((key) => SETTINGS.includes(key));
    if (setting !== undefined) {
      throw new InventoryError(`inventory: "${setting}" is in "targets", but it is a setting of the whole file: move it to the top level`);
    }
    checkKeys(targets, kinds, where);
  }
  for (const key of kinds) {
    if (targets[key] !== undefined && !Array.isArray(targets[key])) throw new InventoryError(`${where}: ${key}: must be an array`);
  }
  return targets;
}

export function validateInventory(raw) {
  if (!isObject(raw)) throw new InventoryError('inventory: top level must be an object');
  const own = checkKinds(raw.kinds);
  const kinds = [...KINDS, ...own];
  const lists = kindLists(raw, kinds);

  const credentials = credentialRefs(isObject(raw.secrets) ? raw.secrets : {});
  const ctx = { reviewers: checkReviewers(raw.reviewers, credentials), seenPorts: new Set() };
  const extraCaFiles = checkExtraCaFiles(raw.extraCaFiles);
  const validated = {};
  const routes = new Map();
  const shared = new Map();
  // One map for the whole file: a name is used once, whatever the kind, the entries of the port forwards included. It
  // gives the key of the kind that holds a name, or the list of the section.
  const seenNames = new Map();
  // The port forwards come first, so that a target can name one; their routes once the ssh and kubernetes targets are
  // checked, as an entry may go through one of them. The route of each entry is kept as "portforward:NAME", for its key
  // files, the port of the owner and, through ssh, the same-server rule, which the routes of the entries meet first.
  const section = checkSection(raw[SECTION_KEY], {
    seenNames, seenPorts: ctx.seenPorts, held: heldByTargets(lists, kinds.map((kind) => kind.key)), credentials,
  });
  const forwards = section.entries;
  let settled = false;
  const settle = () => {
    settled = true;
    settleForwards(section, validated, shared);
    for (const forward of forwards.values()) routes.set(`${FORWARD_KEY}:${forward.name}`, frozenRoute(forward.route, forward));
  };
  const uses = new Map();
  for (const kind of kinds) {
    if (!settled && !FORWARD_KINDS.includes(kind.key)) settle();
    validated[kind.key] = (lists[kind.key] ?? []).map((entry, i) => {
      const where = checkCommon(kind.key, entry, i, seenNames);
      // maxOutputKiB, fileRoots and the tunnel are checked here, the same for every kind, and the kind checks the rest
      // of the entry. Each of the first two is put on the target only when the entry has it.
      const { maxOutputKiB, fileRoots, ...rest } = entry;
      const limit = checkInteger(maxOutputKiB, undefined, DEFAULT_OUTPUT_KIB, MAX_OUTPUT_KIB, `${where}: maxOutputKiB`);
      const roots = checkFileRoots(fileRoots, where);
      // The object credentials, written into the fields of the kind; its references are put back after the check.
      const taken = credentials.take(baseOf(kind), rest, where, entry.name);
      credentials.keep(`${kind.key}:${entry.name}`, taken.warnings);
      try {
        const { own: unforwarded, forward } = takeForward(kind, taken.entry, where, forwards);
        const { own, route: written } = takeTunnel(kind, unforwarded, where);
        const route = forward === null ? taken.restore(written, { route: true }) : forward.route;
        const checked = taken.restore(validateForwarded(kind, own, where, ctx, forward));
        const limited = limit === undefined ? checked : { ...checked, maxOutputKiB: limit };
        const target = roots === undefined ? limited : { ...limited, fileRoots: roots };
        if (forward !== null) {
          checkForwardAddress(kind, target, where, forward);
          uses.set(`${kind.key}:${target.name}`, forward.name);
        }
        if (route !== null) {
          // tunnelProblem is pure and sees no secret: a text it gives refuses the route of this target.
          const problem = kind.tunnelProblem === undefined ? null : kind.tunnelProblem(target);
          if (typeof problem === 'string') throw new InventoryError(`${where}: tunnel: ${problem}`);
          if (forward === null) checkSharedRoute(route, where, shared, TUNNEL_SHARED(route.host), rest.tunnel);
          routes.set(`${kind.key}:${target.name}`, frozenRoute(route, forward));
        }
        return target;
      } catch (err) {
        throw taken.rename(err);
      }
    });
  }
  const connections = [...routes.values(), ...clusterWays([...section.clusters.values()])];
  // A command of secrets is for an old field, which names a variable: a source of credentials never runs one.
  const used = namedSecrets({ ...validated, reviewers: ctx.reviewers }, connections, kinds).filter((name) => !name.includes(' '));
  const secrets = checkSecrets(raw.secrets, used);
  const inventory = { ...validated, reviewers: ctx.reviewers, extraCaFiles, secrets };
  ROUTES.set(inventory, routes);
  CREDENTIALS.set(inventory, { refs: credentials.refs, files: credentials.files, warnings: credentials.warnings });
  keepForwards(inventory, section, uses);
  keepKinds(inventory, own);
  return inventory;
}

// The error of a file that could not be read. The flag tells the web page this, so that no code reads the printed words.
const unreadable = (message) => Object.assign(new InventoryError(message), { unreadable: true });

export function loadInventory(file, initHint = 'ksproxy init') {
  let text;
  try {
    text = readLimitedFile(file).toString('utf8');
  } catch (err) {
    if (err.code === 'ENOENT') {
      throw unreadable(`inventory not found: ${file}; run: ${initHint}`);
    }
    throw unreadable(`cannot read inventory ${file}: ${err.message}`);
  }
  let raw;
  try {
    raw = JSON.parse(text);
  } catch {
    // The message of the parser repeats text of the file next to the mistake, which can be a secret: only the place is said.
    const place = jsonErrorPlace(text);
    const where = place === null ? '' : ` at line ${place.line}, column ${place.column}`;
    const hint = LONE_STAR_ESCAPE.test(text) ? '; in the inventory file a backslash is written twice: \\\\*' : '';
    throw new InventoryError(`inventory ${file} is not valid JSON${where}${hint}`);
  }
  const problem = repeatedKeyProblem(text);
  if (problem !== null) throw new InventoryError(`inventory ${file}: ${problem}`);
  try {
    return validateInventory(raw);
  } catch (err) {
    // The text can hold a key of the file, and every command prints it.
    if (err instanceof InventoryError) err.message = sanitizeForTerminal(err.message);
    throw err;
  }
}
