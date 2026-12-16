import {
  InventoryError, checkCommon, checkKeys, checkPort, isObject, portUsed,
} from './checks.js';
import { checkTo, checkTunnel } from './kinds/engines/tunnel.js';

// The portforward section of an inventory: each entry is a way to one service, through ssh (a tunnel as a target's
// tunnel) or through a kubernetes target of the same file, which targets name with their field portforward. The
// entries are kept beside the inventory, as the routes are, never in it: no spread, JSON or listing of the inventory
// carries one.

export const FORWARD_KEY = 'portforward';
const FORWARD_KEYS = ['name', 'to', 'tunnel', 'localPort', 'description'];
// The kinds that take their host and port from "to", unless a connection string (uriEnv) names the server; every other
// kind that takes a portforward keeps its address. An address of the target must be the one of "to".
const ADDRESS_KINDS = ['postgres', 'mysql', 'redis'];

const NEEDS_TUNNEL = 'tunnel: needed: {"kubernetes": NAME}, or "host" with optional "jumps", "identityFile" and "options"';
const KUBE_ALONE = 'tunnel: "kubernetes" stands alone: the route to the cluster is in the tunnel of its kubernetes target';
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
// target to the key of its kind, and ports holds the ports of the kubernetes targets (proxyPort and tunnel.localPort). An
// entry whose name or localPort a target has is refused as the entry, at that field. lists is the object that holds the
// list of each kind, each a list or absent (kindLists of src/inventory.js: the file, or its "targets"), and keys are the
// keys of the kinds.
export function heldByTargets(lists, keys) {
  const names = new Map(keys.flatMap((key) => (lists[key] ?? []).filter(isObject).map((entry) => [entry.name, key])));
  const ports = new Set((lists.kubernetes ?? []).filter(isObject).flatMap((entry) => [entry.proxyPort, entry.tunnel?.localPort]));
  return { names, ports };
}

// One entry, after checkCommon: { name, description, to, localPort, cluster, route }. cluster is the name of the
// kubernetes target and its place ({ kubernetes, namespace, service, pod?, port }), or null; route is the ssh route that
// checkTunnel gives or, through a cluster, the place with the host clusterHost(NAME) and no jumps. clusters holds the
// names of the kubernetes targets of the file, held what heldByTargets gives.
function checkEntry(entry, where, { clusters, seenPorts, held }) {
  checkKeys(entry, FORWARD_KEYS, where);
  const { tunnel } = entry;
  if (!isObject(tunnel)) throw new InventoryError(`${where}: ${NEEDS_TUNNEL}`);
  const localPort = entry.localPort === undefined ? null : entry.localPort;
  let cluster = null;
  let route = null;
  if (tunnel.kubernetes !== undefined) {
    if (Object.keys(tunnel).length > 1) throw new InventoryError(`${where}: ${KUBE_ALONE}`);
    if (typeof tunnel.kubernetes !== 'string') {
      throw new InventoryError(`${where}: tunnel.kubernetes: must be the name of a kubernetes target of this file`);
    }
    if (!clusters.includes(tunnel.kubernetes)) {
      throw new InventoryError(`${where}: tunnel.kubernetes: there is no kubernetes target "${tunnel.kubernetes}" in this file`);
    }
    try {
      cluster = { kubernetes: tunnel.kubernetes, ...clusterTo(entry.to) };
    } catch (err) {
      throw new InventoryError(`${where}: to: ${err.message}`);
    }
    route = { host: clusterHost(tunnel.kubernetes), jumps: [], ...cluster };
  } else {
    route = checkTunnel(tunnel, where);
    try {
      checkTo(entry.to, route.jumps.length > 0);
    } catch (err) {
      throw new InventoryError(`${where}: to: ${err.message}`);
    }
  }
  if (localPort !== null) {
    checkPort(localPort, `${where}: localPort`, seenPorts);
    if (held.ports.has(localPort)) throw portUsed(`${where}: localPort`, localPort);
  }
  return {
    name: entry.name, description: entry.description ?? '', to: entry.to, localPort, cluster, route,
  };
}

// The section: a Map of the name of each entry to what checkEntry gives, in the order of the section. The names share
// seenNames with the targets of the file, and the local ports share seenPorts with their ports; held is what
// heldByTargets gives.
export function checkForwards(raw, {
  seenNames, seenPorts, clusters, held,
}) {
  if (raw === undefined) return new Map();
  if (!Array.isArray(raw)) throw new InventoryError(`inventory: ${FORWARD_KEY}: must be an array`);
  const out = new Map();
  raw.forEach((entry, i) => {
    const where = checkCommon(FORWARD_KEY, entry, i, seenNames);
    const holder = held.names.get(entry.name);
    if (holder !== undefined) throw new InventoryError(`${where}: name: duplicate name: "${holder}" already has a target of this name`);
    out.set(entry.name, checkEntry(entry, where, { clusters, seenPorts, held }));
  });
  return out;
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
  const { portforward, ...own } = entry;
  if (portforward === undefined) return { own: entry, forward: null };
  if (kind.brokered !== true || kind.tunnelTo === undefined) throw new InventoryError(`${where}: this kind cannot use a portforward`);
  if (own.tunnel !== undefined) throw new InventoryError(`${where}: portforward and tunnel cannot be used together`);
  if (typeof portforward !== 'string') {
    throw new InventoryError(`${where}: portforward: must be the name of an entry of the ${FORWARD_KEY} section`);
  }
  const forward = forwards.get(portforward);
  if (forward === undefined) throw new InventoryError(`${where}: portforward: there is no portforward "${portforward}" in this file`);
  if (!ADDRESS_KINDS.includes(kind.key) || own.uriEnv !== undefined) return { own, forward };
  if (own.host !== undefined || own.port !== undefined) {
    throw new InventoryError(`${where}: host and port come from portforward ${portforward}; leave them out`);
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

// The entries of each inventory that validateInventory gave: { list, byTarget }. list holds, in the order of the
// section, what forwardsOf gives; byTarget maps "KIND:NAME" to the name of the entry that target uses.
const FORWARDS = new WeakMap();

function kept(inventory, fn) {
  const forwards = FORWARDS.get(inventory);
  if (forwards === undefined) throw new Error(`${fn}: not an inventory that validateInventory gave`);
  return forwards;
}

// Keeps the entries beside inventory: forwards is what checkForwards gave, uses maps "KIND:NAME" to an entry name.
export function keepForwards(inventory, forwards, uses) {
  const list = [...forwards.values()].map((f) => Object.freeze({
    name: f.name,
    description: f.description,
    localPort: f.localPort,
    through: f.cluster === null ? 'ssh' : 'kubernetes',
    usedBy: Object.freeze([...uses].filter(([, name]) => name === f.name).map(([target]) => target)),
  }));
  FORWARDS.set(inventory, { list: Object.freeze(list), byTarget: new Map(uses) });
}

// The entries of an inventory that validateInventory gave, in the order of the section, each frozen: { name,
// description, localPort (or null), through ("ssh" or "kubernetes"), usedBy (the "KIND:NAME" of each target that uses
// it) }. Never "to" or the route. Any other object, a copy included, throws.
export function forwardsOf(inventory) {
  return kept(inventory, 'forwardsOf').list;
}

// The name of the entry that a target uses, or null.
export function forwardOfTarget(inventory, kindKey, name) {
  return kept(inventory, 'forwardOfTarget').byTarget.get(`${kindKey}:${name}`) ?? null;
}

// The warnings of ksproxy check about the section: each entry without localPort that no target uses.
export function forwardWarnings(inventory) {
  return kept(inventory, 'forwardWarnings').list.filter((f) => f.localPort === null && f.usedBy.length === 0)
    .map((f) => `${FORWARD_KEY} "${f.name}": no target uses it and it has no localPort, so it does nothing`);
}
