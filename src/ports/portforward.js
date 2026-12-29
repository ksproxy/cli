import path from 'node:path';
import {
  InventoryError, absolutePath, checkCommon, checkKeys, checkPort, isObject,
} from '../inventory/checks.js';
import { checkTo } from '../kinds/engines/tunnel.js';
import { KUBE_CONNECTION_KEYS, checkKubeconfigPath, kubeConnection } from '../kinds/kubernetes/index.js';
import { SSH_CONNECTION_KEYS, sshConnection } from '../kinds/ssh/index.js';
import { knownHostsFiles } from '../kinds/ssh/master.js';
import { notSetName } from '../secrets/secret-sources.js';
import { sayText } from '../texts/say.js';
import { forwardAbout } from '../secrets/credentials.js';

// The section of the port forwards: "portforwards" at the top level of an inventory file, beside "targets" or the kinds,
// with a list for each kind that a port forward goes through. An entry goes through an existing target of its kind
// ("target"), or through a new server or cluster, written with the connection fields of a target of that kind, which
// the same function of the kind checks (sshConnection, kubeConnection). An entry is a way to one service: a target
// names it with its field portforward, and an entry with localPort is a port of the owner. The entries, their routes
// and their new clusters are kept beside the inventory, never in it: no spread, JSON or listing of the inventory carries
// one, and no agent gets one.

export const SECTION_KEY = 'portforwards';
// The field of a target that names an entry, the flag of start that names the ports of the owner, and the prefix of the
// key of the route of an entry.
export const FORWARD_KEY = 'portforward';
// The kinds of the section, in the order of KINDS: the order in which the entries are checked.
export const FORWARD_KINDS = Object.freeze(['ssh', 'kubernetes']);
// The fields of an entry of either kind: target names an existing target, the other way is a new server or cluster.
export const OWN_KEYS = Object.freeze(['name', 'to', 'localPort', 'description', 'target']);
// The fields of a new server or cluster: the connection fields of a target of the kind.
export const CONNECTION_KEYS = Object.freeze({ ssh: SSH_CONNECTION_KEYS, kubernetes: KUBE_CONNECTION_KEYS });
// The fields of a target that are for the agent: refused in an entry with a text of their own, never ignored.
export const AGENT_KEYS = Object.freeze(['allow', 'block', 'review', 'init', 'manifestRoots', 'proxyPort', 'fileRoots', 'maxOutputKiB']);
// The kind of a list with its article, in a text.
const A_KIND = { ssh: 'an ssh', kubernetes: 'a kubernetes' };
const WAYS = {
  ssh: 'either "target", the name of an ssh target of this file, or a new server: "host", with optional "credentials", "options" and "jumps"',
  kubernetes: 'either "target", the name of a kubernetes target of this file, or a new cluster: "credentials" with a "kubeconfig", and an optional "tunnel"',
};
const agentText = (key) => (key === 'proxyPort'
  ? 'a port forward needs none, since no agent uses it'
  : 'a port forward has no rules, since the agent cannot use it');

// The kinds that take their host and port from "to", unless a connection string (uriEnv) names the server; every other
// kind that takes a portforward keeps its address. An address of the target must be the one of "to".
const ADDRESS_KINDS = ['postgres', 'mysql', 'redis', 'oracle', 'cassandra', 'mssql'];

// The host of the route through a cluster: no ssh host has a ":" (HOST_RE), so none is ever taken for one.
export const CLUSTER_HOST = 'kubernetes:';
export const clusterHost = (name) => `${CLUSTER_HOST}${name}`;
export const BAD_CLUSTER_TO = 'through a cluster it must be SERVICE.NAMESPACE.svc:PORT or POD.SERVICE.NAMESPACE.svc:PORT';

// A part of a name in a cluster (an RFC 1123 label): small letters, digits and "-", not at either end, at most 63. So
// no part can become an option, another path or a part of a URL.
const LABEL = /^[a-z0-9](?:[-a-z0-9]{0,61}[a-z0-9])?$/;
const CLUSTER_PORT = /^[1-9][0-9]{0,4}$/;

// The service or pod that "to" names through a cluster: SERVICE.NAMESPACE.svc:PORT or POD.SERVICE.NAMESPACE.svc:PORT,
// each also with .cluster.local after svc. Gives { namespace, service, port } or { namespace, service, pod, port }.
// Throws Error(BAD_CLUSTER_TO) for anything else; the message never repeats the value.
export function clusterTo(to) {
  if (typeof to !== 'string') throw new Error(BAD_CLUSTER_TO);
  const at = to.lastIndexOf(':');
  const port = to.slice(at + 1);
  let parts = to.slice(0, at).split('.');
  if (at < 1 || !CLUSTER_PORT.test(port) || Number(port) > 65535) throw new Error(BAD_CLUSTER_TO);
  if (parts.length > 2 && parts.slice(-2).join('.') === 'cluster.local') parts = parts.slice(0, -2);
  if (parts.pop() !== 'svc' || parts.length < 2 || parts.length > 3 || !parts.every((part) => LABEL.test(part))) {
    throw new Error(BAD_CLUSTER_TO);
  }
  const [namespace, service, pod] = parts.reverse();
  return {
    namespace, service, ...(pod === undefined ? {} : { pod }), port: Number(port),
  };
}

// What the targets of a file hold, before they are checked, since the entries come first: names maps the name of each
// target to the key of its kind, ports holds the ports of the kubernetes targets (proxyPort and tunnel.localPort), and
// kubeconfigs maps the kubeconfig file of each kubernetes target with a name and a path there to that name. An entry
// whose name or port a target has is refused as the entry, at that field, and a new cluster with the kubeconfig of a
// target before its ports. lists is the object that holds the list of each kind, each a list or absent (kindLists of
// src/inventory/inventory.js: the file, or its "targets"), and keys are the keys of the kinds.
export function heldByTargets(lists, keys) {
  const names = new Map(keys.flatMap((key) => (lists[key] ?? []).filter(isObject).map((entry) => [entry.name, key])));
  const kubernetes = (lists.kubernetes ?? []).filter(isObject);
  const ports = new Set(kubernetes.flatMap((entry) => [entry.proxyPort, entry.tunnel?.localPort]));
  const kubeconfigs = new Map();
  for (const entry of kubernetes.filter((one) => typeof one.name === 'string')) {
    const cluster = clusterKey(entry);
    if (cluster !== null) kubeconfigs.set(cluster, entry.name);
  }
  const written = new Map((lists.ssh ?? []).filter(isObject).map((entry) => [entry.name, entry]));
  return {
    names, ports, kubeconfigs, written,
  };
}

// What tells which cluster an entry is, as it is written: the resolved file of its kubeconfig, or the source of
// credentials that gives its content, the same for the same source. null when it holds neither.
function clusterKey(entry) {
  const source = entry.credentials?.kubeconfig;
  if (entry.kubeconfig !== undefined || !isObject(source) || source.from === 'file') {
    return fileOf(entry.kubeconfig ?? source?.key);
  }
  return JSON.stringify([source.from, source.key ?? source.args]);
}

// The file of a path as absolutePath takes it, resolved, or null when it is no such path.
function fileOf(value) {
  try {
    return path.resolve(absolutePath(value, 'kubeconfig'));
  } catch {
    return null;
  }
}

// The ports of a file as an entry sees them: those of the entries and targets checked before it (seen), and those of
// the targets, which come later (held). One that is taken is refused at the field of the entry. but is the tunnel
// port of the first entry of the same cluster, which a second entry gives again: no port of its own.
const portsOf = (seen, held, but) => ({
  has: (port) => port !== but && (seen.has(port) || held.has(port)),
  add: (port) => seen.add(port),
});

// The "to" of an entry through ssh: host:port, or [IPv6]:port without jumps (checkTo).
function checkSshTo(to, where, jumped) {
  try {
    checkTo(to, jumped);
  } catch (err) {
    throw new InventoryError(`${where}: to: ${err.message}`);
  }
}

// One entry of the list of kindKey, after checkCommon: { name, description, kind, to, localPort, target, connection,
// place, where }. target is the name of the existing target, or null; connection what sshConnection or kubeConnection
// gives for a new server or cluster, or null; place the service through a cluster (clusterTo), or null. The fields of the
// agent come first, each with its own text, then the fields that no entry has. The new clusters of the section are
// gathered in clusters: a second entry with the same kubeconfig is no new cluster, and must give the same tunnel.
function checkEntry(kindKey, entry, where, {
  seenPorts, held, clusters, credentials,
}) {
  const agent = AGENT_KEYS.find((key) => Object.hasOwn(entry, key));
  if (agent !== undefined) throw new InventoryError(`${where}: ${agent}: ${agentText(agent)}`);
  const connectionKeys = CONNECTION_KEYS[kindKey];
  checkKeys(entry, [...OWN_KEYS, ...connectionKeys], where);
  const existing = entry.target !== undefined;
  if (existing && connectionKeys.some((key) => entry[key] !== undefined)) {
    throw new InventoryError(`${where}: give one way, not both: ${WAYS[kindKey]}`);
  }
  if (!existing && connectionKeys.every((key) => entry[key] === undefined)) {
    throw new InventoryError(`${where}: needed: ${WAYS[kindKey]}`);
  }
  let place = null;
  if (kindKey === 'kubernetes') {
    try {
      place = clusterTo(entry.to);
    } catch (err) {
      throw new InventoryError(`${where}: to: ${err.message}`);
    }
  }
  // A new server or cluster takes credentials as a target of its kind does: check gets the entry with them written
  // into its fields.
  const taken = () => {
    const own = credentials.take(kindKey, entry, where, forwardAbout(entry.name));
    credentials.keep(`portforward:${entry.name}`, own.warnings);
    return own;
  };
  const connect = (own, check) => {
    try {
      return own.restore(check(own.entry));
    } catch (err) {
      throw own.rename(err);
    }
  };
  let connection = null;
  if (existing) {
    if (typeof entry.target !== 'string') throw new InventoryError(`${where}: target: must be the name of ${A_KIND[kindKey]} target of this file`);
    const holder = held.names.get(entry.target);
    if (holder === undefined) throw new InventoryError(`${where}: target: there is no ${kindKey} target "${entry.target}" in this file`);
    if (holder !== kindKey) throw new InventoryError(`${where}: target: "${entry.target}" is not ${A_KIND[kindKey]} target: its kind is ${holder}`);
    // The jumps of the target are not known yet: an IPv6 address with them is refused once they are (settleForwards).
    if (kindKey === 'ssh') checkSshTo(entry.to, where, false);
  } else if (kindKey === 'ssh') {
    connection = connect(taken(), (own) => sshConnection(own, where));
    checkSshTo(entry.to, where, connection.jumps !== undefined);
  } else {
    // The kubeconfig says which cluster it is, so it is read first, from either place.
    const written = taken();
    checkKubeconfigPath(written.entry.kubeconfig, where);
    const file = clusterKey(entry);
    // That cluster is a kubernetes target of the file, whatever its tunnel: the entry goes through it.
    const same = held.kubeconfigs.get(file);
    if (same !== undefined) throw new InventoryError(`${where}: kubeconfig: it is the one of the kubernetes target "${same}": write "target": "${same}"`);
    const first = clusters.get(file);
    connection = connect(written, (own) => kubeConnection(own, where, portsOf(seenPorts, held.ports, first?.tunnel?.localPort)));
    if (first === undefined) clusters.set(file, { name: entry.name, file, ...connection });
    else if (JSON.stringify(first.tunnel) !== JSON.stringify(connection.tunnel)) {
      throw new InventoryError(`${where}: tunnel: must be the one of portforwards.kubernetes "${first.name}", which has the same kubeconfig: they share one cluster`);
    }
  }
  if (entry.localPort !== undefined) checkPort(entry.localPort, `${where}: localPort`, portsOf(seenPorts, held.ports));
  const localPort = entry.localPort ?? null;
  return {
    name: entry.name,
    written: entry,
    description: entry.description ?? '',
    kind: kindKey,
    to: entry.to,
    localPort,
    target: existing ? entry.target : null,
    cluster: kindKey === 'kubernetes' && !existing ? clusterKey(entry) : null,
    connection,
    place,
    where,
  };
}

// The section of a file, raw[SECTION_KEY], before the targets are checked: { entries, clusters }. entries maps the name
// of each entry to what checkEntry gives, the ssh entries first, each list in the order of the file; clusters maps the
// kubeconfig file of each new cluster to { name, file, kubeconfig, tunnel }, name that of the first entry that has it.
// The names share seenNames with the targets of the file, and the ports share seenPorts with theirs; held is what
// heldByTargets gives.
export function checkSection(raw, {
  seenNames, seenPorts, held, credentials,
}) {
  const entries = new Map();
  const clusters = new Map();
  // The ssh targets as the file holds them, by name, for a refusal that names one.
  const written = held.written;
  if (raw === undefined) return { entries, clusters, written };
  if (!isObject(raw)) throw new InventoryError(sayText('invForwardsShape', { section: SECTION_KEY, lists: FORWARD_KINDS.join(' and ') }));
  checkKeys(raw, FORWARD_KINDS, `inventory: ${SECTION_KEY}`);
  for (const kindKey of FORWARD_KINDS) {
    const list = raw[kindKey];
    if (list === undefined) continue;
    const label = `${SECTION_KEY}.${kindKey}`;
    if (!Array.isArray(list)) throw new InventoryError(sayText('invMustArray', { where: `inventory: ${label}` }));
    list.forEach((entry, i) => {
      // An entry of the other list with the same name: said here, as checkCommon would call it a target.
      const other = isObject(entry) ? seenNames.get(entry.name) : undefined;
      if (other !== undefined && other !== label) {
        throw new InventoryError(`${label} "${entry.name}": name: duplicate name: ${other} already has an entry of this name`);
      }
      const where = checkCommon(label, entry, i, seenNames);
      const holder = held.names.get(entry.name);
      if (holder !== undefined) throw new InventoryError(`${where}: name: duplicate name: "${holder}" already has a target of this name`);
      entries.set(entry.name, checkEntry(kindKey, entry, where, {
        seenPorts, held, clusters, credentials,
      }));
    });
  }
  return { entries, clusters, written };
}

// The route of an entry through ssh: the connection of the server, its own or that of its target, with no jumps as [],
// and its saved password (passwordEnv) when it has one.
const sshRoute = (server) => ({
  host: server.host,
  jumps: server.jumps ?? [],
  ...(server.identityFile === undefined ? {} : { identityFile: server.identityFile }),
  ...(server.options === undefined ? {} : { options: server.options }),
  ...(server.passwordEnv === undefined ? {} : { passwordEnv: server.passwordEnv }),
});

// Whether an entry or a tunnel, as written, holds an old field of a shared connection.
const wroteOld = (written) => written?.identityFile !== undefined || written?.passwordEnv !== undefined;

// The settings of a shared connection as a refusal names them: the old fields where one side of the connection wrote one,
// else the keys of credentials. prefix is "tunnel." for a tunnel.
export const sharedNames = (old, prefix = '') => (old
  ? ['identityFile', 'options', 'passwordEnv']
  : ['credentials.identityFile', 'options', 'credentials.password'].map((name) => `${prefix}${name}`));

// The same-server rule of the routes through ssh: every route to one first server shares one connection (sharedMasters),
// so each must give the identityFile, options and passwordEnv of the first route to that host in the file (same path
// after "~/" is expanded, same settings in the same order, same name), or leave them out as it did. seen maps a host to
// the fields of its first route. said(where) is the refusal: a port forward does not name the host, which only its own
// entry or target holds.
export function checkSharedRoute(route, where, seen, said, written) {
  const fields = JSON.stringify([route.identityFile ?? null, route.options ?? [], route.passwordEnv ?? null]);
  const first = seen.get(route.host);
  if (first === undefined) seen.set(route.host, { fields, old: wroteOld(written) });
  else if (first.fields !== fields) {
    // An old passwordEnv "P" reads the variable P, then a command, the store or a question; a secret "P" the store or a
    // question only: they can give two values for one connection, so they are not the same.
    const [a, b] = [JSON.parse(first.fields)[2], route.passwordEnv ?? null];
    const older = [a, b].find((name) => name !== null && [a, b].includes(`secret ${name}`));
    const why = older === undefined ? '' : `. The old field with "${older}" and the secret "${older}" are not the same: the old field reads the variable first`;
    throw new InventoryError(`${said(where, first.old || wroteOld(written))}${why}`);
  }
}
// The refusal of the same-server rule for an entry: one with a new server gives the fields itself; one through a target
// does not, so its text names that target. old is for sharedNames.
const FORWARD_SHARED = (where, target, old) => {
  const [identityFile, options, password] = sharedNames(old);
  return target === null
    ? `${where}: every port forward and every tunnel through one first server must give the same ${identityFile}, ${options} and ${password}, or none (they share one connection)`
    : `${where}: target: the ssh target "${target}" gives other ${identityFile}, ${options} or ${password} than another port forward or tunnel through its first server; they share one connection, so give them the same ones`;
};

// The routes of the entries once the ssh and kubernetes targets are checked (validated holds their lists): each entry
// gets its route and, through a cluster, its cluster, which are put on it. Through ssh, the route is the connection of
// its server, or of its target, whose jumps are known now; it is checked with the same-server rule (seen). Through a
// cluster, the route has the host clusterHost(NAME) and no jumps: NAME is the name of the kubernetes target, or of the
// new cluster, which is that of its first entry (a new cluster with the kubeconfig of a kubernetes target was refused
// by checkEntry).
export function settleForwards(section, validated, seen) {
  const byFile = new Map([...section.clusters.values()].map((cluster) => [cluster.file, cluster.name]));
  for (const entry of section.entries.values()) {
    const { where } = entry;
    if (entry.kind === 'ssh') {
      const server = entry.connection ?? validated.ssh.find((t) => t.name === entry.target);
      entry.route = sshRoute(server);
      if (entry.target !== null) checkSshTo(entry.to, where, entry.route.jumps.length > 0);
      const written = entry.target === null ? entry.written : section.written.get(entry.target);
      checkSharedRoute(entry.route, where, seen, (at, old) => FORWARD_SHARED(at, entry.target, old), written);
      entry.cluster = null;
      continue;
    }
    const name = entry.target ?? byFile.get(entry.cluster);
    entry.cluster = { kubernetes: name, ...entry.place };
    entry.route = { host: clusterHost(name), jumps: [], ...entry.cluster };
  }
}

// The host and port that a kind of ADDRESS_KINDS takes from "to": an IPv6 address without its brackets.
function addressOf(to) {
  const at = to.lastIndexOf(':');
  const host = to.slice(0, at);
  return { host: host.startsWith('[') ? host.slice(1, -1) : host, port: Number(to.slice(at + 1)) };
}

// The entry of a target with the field portforward, before its kind validates it: { own, forward }. own is the entry
// without the field, with host and port from "to" for a kind of ADDRESS_KINDS, but for a target with uriEnv, whose
// string names the server (its kind refuses host and port beside it); forward is the checked entry, or null when the
// field is absent. Throws for a kind that takes no portforward, a target with both portforward and tunnel,
// an unknown name, and host or port written beside it.
export function takeForward(kind, entry, where, forwards) {
  const { [FORWARD_KEY]: name, ...own } = entry;
  if (name === undefined) return { own: entry, forward: null };
  if (kind.brokered !== true || kind.tunnelTo === undefined) throw new InventoryError(`${where}: this kind cannot use a portforward`);
  if (own.tunnel !== undefined) throw new InventoryError(`${where}: portforward and tunnel cannot be used together`);
  if (typeof name !== 'string') {
    throw new InventoryError(`${where}: portforward: must be the name of an entry of the ${SECTION_KEY} section`);
  }
  const forward = forwards.get(name);
  if (forward === undefined) throw new InventoryError(`${where}: portforward: there is no entry "${name}" in the ${SECTION_KEY} section of this file`);
  if (!ADDRESS_KINDS.includes(kind.key) || own.uriEnv !== undefined) return { own, forward };
  if (own.host !== undefined || own.port !== undefined) {
    throw new InventoryError(`${where}: host and port come from portforward ${name}; leave them out`);
  }
  return { own: { ...own, ...addressOf(forward.to) }, forward };
}

// Runs the validate of the kind on own for a target with a forward, so that a refusal of the host or the port, which
// come from "to", names the entry and not a field that the owner did not write.
export function validateForwarded(kind, own, where, ctx, forward) {
  if (forward === null) return kind.validate(own, where, ctx);
  try {
    return kind.validate(own, where, ctx);
  } catch (err) {
    const field = [`${where}: host`, `${where}: port`].find((start) => err.message.startsWith(start));
    if (!(err instanceof InventoryError) || field === undefined) throw err;
    throw new InventoryError(`${where}: portforward ${forward.name}: its "to" cannot be used by this kind: ${err.message.slice(where.length + 2)}`);
  }
}

// For a kind that keeps its own address: that address, when it is known without a secret, must be the one of "to", in
// any letter case. One in a secret (mongodb, and a kind of ADDRESS_KINDS with uriEnv) is compared when the connection is
// made (the expect of the route).
export function checkForwardAddress(kind, target, where, forward) {
  if (ADDRESS_KINDS.includes(kind.key)) return;
  let address;
  try {
    address = kind.tunnelTo(target, {});
  } catch {
    return;
  }
  if (typeof address === 'string' && address.toLowerCase() !== forward.to.toLowerCase()) {
    throw new InventoryError(`${where}: its address is not the one of portforward ${forward.name}`);
  }
}

// The entries of each inventory that validateInventory gave: { list, byTarget, clusters }. list holds, in the order of
// the section, what forwardsOf gives; byTarget maps "KIND:NAME" to the name of the entry that target uses; clusters maps
// the name of each new cluster to its connection.
const FORWARDS = new WeakMap();

function kept(inventory, fn) {
  const forwards = FORWARDS.get(inventory);
  if (forwards === undefined) throw new Error(`${fn}: not an inventory that validateInventory gave`);
  return forwards;
}

// Keeps the entries beside inventory: section is what checkSection gave and settleForwards completed, uses maps
// "KIND:NAME" to an entry name.
export function keepForwards(inventory, section, uses) {
  const list = [...section.entries.values()].map((f) => Object.freeze({
    name: f.name,
    description: f.description,
    localPort: f.localPort,
    kind: f.kind,
    target: f.target,
    cluster: f.cluster === null ? null : f.cluster.kubernetes,
    usedBy: Object.freeze([...uses].filter(([, name]) => name === f.name).map(([target]) => target)),
  }));
  const clusters = new Map([...section.clusters.values()].map((c) => [c.name, Object.freeze({
    name: c.name, kubeconfig: c.kubeconfig, tunnel: c.tunnel === null ? null : Object.freeze({ ...c.tunnel }),
  })]));
  FORWARDS.set(inventory, { list: Object.freeze(list), byTarget: new Map(uses), clusters });
}

// The entries of an inventory that validateInventory gave, in the order of the section, each frozen: { name,
// description, localPort (or null), kind ("ssh" or "kubernetes"), target (the name of its target, or null for a new
// server or cluster), cluster (the name of the cluster it goes through, a kubernetes target or a new cluster, or null),
// usedBy (the "KIND:NAME" of each target that uses it) }. Never "to", a host, a kubeconfig or the route. Any other
// object, a copy included, throws.
export function forwardsOf(inventory) {
  return kept(inventory, 'forwardsOf').list;
}

// The name of the entry that a target uses, or null.
export function forwardOfTarget(inventory, kindKey, name) {
  return kept(inventory, 'forwardOfTarget').byTarget.get(`${kindKey}:${name}`) ?? null;
}

// The cluster of the routes through name: the new cluster of that name, { name, kubeconfig, tunnel }, frozen, or the
// kubernetes target of that name, or null. Only the opener of a cluster gets it: it is never shown.
export function forwardCluster(inventory, name) {
  const { clusters } = kept(inventory, 'forwardCluster');
  return clusters.get(name) ?? inventory.kubernetes.find((k) => k.name === name) ?? null;
}

// The names of the new clusters of an inventory, in the order of the section.
export function newClusters(inventory) {
  return [...kept(inventory, 'newClusters').clusters.keys()];
}

// The files of the new clusters, which no local target may reach: the kubeconfig of each, and the key file and the
// known hosts files of its tunnel. The files of a new server are those of its route (routeKeyFiles).
export function newClusterFiles(inventory) {
  return [...kept(inventory, 'newClusterFiles').clusters.values()].flatMap((c) => [
    c.kubeconfig, ...(c.tunnel?.identityFile === undefined ? [] : [c.tunnel.identityFile]), ...knownHostsFiles(c.tunnel?.options),
  ]);
}

// The warnings of ksproxy check about the section: each entry without localPort that no target uses.
export function forwardWarnings(inventory) {
  return kept(inventory, 'forwardWarnings').list.filter((f) => f.localPort === null && f.usedBy.length === 0)
    .map((f) => `${SECTION_KEY}.${f.kind} "${f.name}": no target uses it and it has no localPort, so it does nothing`);
}

// A text about the route of a port forward, such as what ssh said when its connection failed, as it may be shown: the
// screens, the log and doctor never show the host, the address, the kubeconfig or the route of a port forward. Each word
// that is not a plain word (letters, digits, "-" and "_", with a little punctuation around them) is HIDDEN, so a host
// with a dot, an address and a path are, but a page of the docs of ksproxy that a fixed reason names, the log of the
// forwards of a cluster (fwd-NAME.log) and the | between the lines of a log; so is the word after a word that may name
// a place (to, host, by, from), unless it is a small word of the fixed texts of ksproxy (is, not, the, project, check),
// and hidden words that follow each other are one HIDDEN.
const HIDDEN = '<hidden>';
const SHOWN = [
  /^[([{<"']*[A-Za-z0-9](?:[-_A-Za-z0-9]{0,62}[A-Za-z0-9])?[)\]}>.,;:!?"']*$/,
  /^docs\/(kinds\/)?[A-Z0-9a-z-]+\.md[.,;:]?$/,
  /^fwd-[A-Za-z0-9_-]+\.log[.,;:]?$/,
  /^\|$/,
];
const NAMING = /^(to|host|hostname|server|for|at|by|via|from|lookup|address|added|resolve)$/i;
const SMALL_WORD = /^(is|are|was|not|no|the|a|an|its|this|project|check|protect)$/i;
// The heads that ksproxy itself puts before the text of a missing secret of a route.
const ROUTE_HEADS = /^(?:the forwards of [A-Za-z0-9_-]+: )?(?:ssh tunnel: )?/;
export function hideRoute(text) {
  // The text of a missing secret or variable holds no part of a route, and names the key of credentials and the command
  // that sets the value: it is shown as it is.
  if (notSetName(String(text).replace(ROUTE_HEADS, '')) !== null) return String(text);
  const said = [];
  let naming = false;
  for (const word of String(text).split(/\s+/).filter((w) => w !== '')) {
    const hide = (naming && !SMALL_WORD.test(word)) || !SHOWN.some((shown) => shown.test(word));
    naming = NAMING.test(word.replace(/[^A-Za-z]/g, ''));
    if (!hide) said.push(word);
    else if (said.at(-1) !== HIDDEN) said.push(HIDDEN);
  }
  return said.join(' ');
}

// The text of route as it may be shown: hideRoute for the route of a port forward (one with forward), else as it is.
export const routeSaid = (route, text) => (route.forward === undefined ? text : hideRoute(text));
