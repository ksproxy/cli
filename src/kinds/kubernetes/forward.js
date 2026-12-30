import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { setTimeout as sleep } from 'node:timers/promises';
import {
  ensureDir, kubectlBin, socketDir as socketDirOf, socketPath, writeFileAtomic,
} from '../../inventory/paths.js';
import { fetchPrivate } from '../../secrets/secret-file.js';
import { processStartTime } from '../../server/session.js';
import { noted } from '../../start/started.js';
import { closeMaster, openMaster } from '../ssh/master.js';
import { keyAloneText, lookedUpLogin } from '../ssh/password-login.js';
import { portHeld, portListening, tunnelPortInUse } from './cluster.js';
import { sayText } from '../../texts/say.js';
import { REASONS, apiGet } from '../engines/pod-stream.js';

// The second kubectl proxy of a cluster: the one of its port forwards. It listens on a socket file in the private
// folder of the session, not on a port, and lets through only what the pod streams need (forwardAcceptPaths): the
// named services, the pods of their namespaces and their port-forward, and nothing that writes.

// The limit of a close: SIGTERM to its process group, then SIGKILL, all within it.
export const FORWARD_CLOSE_MS = 5000;
const KILL_MS = 1000;
// The limit of the start: the socket file, then the first answer of the API.
export const FORWARD_START_MS = 10000;
const PROBE_MS = 4000;
// The signal of a start that nothing stops.
const NEVER = new AbortController().signal;
export const FORWARD_REJECT_METHODS = '^(POST|PUT|PATCH|DELETE)$';
// A pod name, as a service may pick any pod of its namespace.
const POD_NAME = '[a-z0-9]([-a-z0-9.]*[a-z0-9])?';

// The path of the version of the cluster, which the proxy of a cluster that is open for the port forwards only lets
// through too, for the check of its version, as the proxy of a kubernetes target does.
export const VERSION_PATH = '/version';

// The --accept-paths of the forwards of one cluster, each a place { namespace, service, pod? } of an entry, whose
// labels the inventory checked (letters, digits and "-"): for a service, GET of it, the list of the pods of its
// namespace and the port-forward of any pod there, since its selector may pick any; for a pod, GET of that pod and
// its port-forward only. Each once, in the order of the places. With version, the path of the version first.
export function forwardAcceptPaths(places, version = false) {
  const paths = version ? [`^${VERSION_PATH}$`] : [];
  for (const place of places) {
    const ns = `^/api/v1/namespaces/${place.namespace}`;
    const pod = place.pod ?? POD_NAME;
    if (place.pod === undefined) paths.push(`${ns}/services/${place.service}$`, `${ns}/pods$`);
    else paths.push(`${ns}/pods/${pod}$`);
    paths.push(`${ns}/pods/${pod}/portforward$`);
  }
  return [...new Set(paths)].join(',');
}

// The path that the start and the health check ask for: the service, or the pod, of a place.
export function probePath(place) {
  const ns = `/api/v1/namespaces/${place.namespace}`;
  return place.pod === undefined ? `${ns}/services/${place.service}` : `${ns}/pods/${place.pod}`;
}

export function forwardProxyArgs(kubeconfig, socket, places, version = false) {
  return ['--kubeconfig', kubeconfig, 'proxy', `--unix-socket=${socket}`, `--accept-paths=${forwardAcceptPaths(places, version)}`,
    `--reject-methods=${FORWARD_REJECT_METHODS}`];
}

// The version of the cluster that the proxy at socket reaches: { version }, the gitVersion of GET /version clipped and
// with no control character, or { problem }, a fixed reason of REASONS: answer for an answer that has no version.
const CONTROL_RUN = /[\u0000-\u001f\u007f]+/g;
async function versionOf(socket, timeoutMs, signal) {
  let answer;
  try {
    answer = await apiGet(socket, VERSION_PATH, timeoutMs, signal);
  } catch (err) {
    return { problem: err.message };
  }
  const { gitVersion } = answer ?? {};
  if (typeof gitVersion !== 'string' || gitVersion === '') return { problem: REASONS.answer };
  return { version: gitVersion.replace(CONTROL_RUN, ' ').slice(0, 64) };
}

// Whether something answers on the socket file.
function socketAnswers(socket) {
  return new Promise((resolve) => {
    const s = net.connect(socket);
    s.once('connect', () => {
      s.destroy();
      resolve(true);
    });
    s.once('error', () => resolve(false));
  });
}

const alive = (child) => child.exitCode === null && child.signalCode === null;

function waitForExit(child, ms) {
  return new Promise((resolve) => {
    if (!alive(child)) {
      resolve();
      return;
    }
    const timer = setTimeout(resolve, ms);
    child.once('exit', () => {
      clearTimeout(timer);
      resolve();
    });
  });
}

// A signal to the process group of the proxy, or to the proxy alone when the group is gone.
function signalGroup(child, signal) {
  try {
    process.kill(-child.pid, signal);
  } catch {
    child.kill(signal);
  }
}

// What the proxy says about a place: null when it works (a service that is not there yet counts, as each stream asks
// again), else a fixed reason of REASONS.
async function placeProblem(socket, place, timeoutMs, signal) {
  try {
    await apiGet(socket, probePath(place), timeoutMs, signal);
    return null;
  } catch (err) {
    return err.message === REASONS.notFound ? null : err.message;
  }
}

// What a proxy that did not start said, for ksproxy doctor, whose folder and the log in it go when it ends: the last
// TAIL_LINES lines of the log that are not empty, each cut at TAIL_WIDTH, joined by " | ", from its last TAIL_BYTES.
// Every character that is not printable ASCII is "?", and only plain words are said, as no other text of doctor shows
// the host of a cluster: a word of PLAIN, letters with a little punctuation around them. Every other word (a link, an
// address, a path, a number, a name with a dot, a dash, a digit or a quote) is HIDDEN, and so is the word after a word
// that has a word of SECRET in its letters (apikey, client-secret), the word after a word whose letters are a word of
// NAMED (server:, context), and the words of a list that such a word begins (each one ending in a comma). A word of
// punctuation alone (= or :) between them is hidden and keeps that. Hidden words that follow each other are one HIDDEN.
const TAIL_BYTES = 4096;
const TAIL_LINES = 3;
const TAIL_WIDTH = 200;
const HIDDEN = '<hidden>';
const PLAIN = /^[-([{<]*[A-Za-z]{1,20}[)\]}>.,;:!?]*$/;
const SECRET = /token|password|passwd|pwd|secret|key|bearer|basic|authorization|credential/i;
const NAMED = /^(lookup|host|hostname|server|for|not|user|username|context|cluster|match|via|at|get|post)$/i;
const plainWords = (line) => {
  const said = [];
  let secret = false;
  let naming = false;
  for (const word of line.split(' ').filter((w) => w !== '')) {
    const hide = !PLAIN.test(word) || secret || naming;
    const letters = word.replace(/[^A-Za-z]/g, '');
    if (/[A-Za-z0-9]/.test(word)) {
      secret = SECRET.test(letters);
      naming = NAMED.test(letters) || (naming && word.endsWith(','));
    }
    if (!hide) said.push(word);
    else if (said.at(-1) !== HIDDEN) said.push(HIDDEN);
  }
  return said.join(' ');
};
function logTail(file) {
  const fd = fs.openSync(file, 'r');
  let text;
  try {
    const { size } = fs.fstatSync(fd);
    const length = Math.min(size, TAIL_BYTES);
    const buffer = Buffer.alloc(length);
    fs.readSync(fd, buffer, 0, length, size - length);
    text = buffer.toString('utf8');
  } finally {
    fs.closeSync(fd);
  }
  const lines = text.split(/[\r\n]+/)
    .map((line) => plainWords(line.replace(/[^\x20-\x7e]/g, '?')))
    .filter((line) => line !== '').slice(-TAIL_LINES).map((line) => line.slice(0, TAIL_WIDTH).trim());
  return lines.length === 0 ? sayText('kndPrintedNothing') : `: ${lines.join(' | ')}`;
}

// Stops the proxy of the forwards: SIGTERM to its process group, SIGKILL after closeMs less KILL_MS, then removes its
// socket file, which kubectl leaves, its pid file and, at the end, the private files of its handle. A group whose proxy is gone already is not signalled: its pid
// may belong to another process by then. Never throws.
export async function closeForwardProxy(handle, { closeMs = FORWARD_CLOSE_MS } = {}, env = process.env) {
  const {
    child, socket, pidFile, tunnel,
  } = handle ?? {};
  if (child && Number.isInteger(child.pid) && alive(child)) {
    signalGroup(child, 'SIGTERM');
    await waitForExit(child, closeMs - KILL_MS);
    if (alive(child)) {
      signalGroup(child, 'SIGKILL');
      await waitForExit(child, KILL_MS);
    }
  }
  for (const file of [socket, pidFile]) {
    try {
      if (file) fs.rmSync(file, { force: true });
    } catch {
      // never throws
    }
  }
  if (tunnel) await closeMaster(tunnel, env);
  handle?.cleanup?.();
}

// Starts the proxy of the forwards of a cluster { name, kubeconfig, tunnel } for its places (at least one): a kubernetes
// target after its own proxy and tunnel are open, or a cluster that is open for the port forwards only. Gives { ok:
// true, handle: { child, socket, pidFile, tunnel }, problem, version } where problem is null or the fixed reason of the
// first answer (the login failed, the role is short), or { ok: false, error }: then nothing is left running, also when a
// step throws (a socket path too long, a session folder that is gone). With ownTunnel (a cluster that is open for the
// port forwards only, and ksproxy doctor, which does not keep the cluster open), the ssh tunnel of a cluster that has one
// is opened first, as openCluster opens it, and closed with the proxy; the proxy of the agent is not started, and a proxy
// that does not start is told by the last lines of its log (logTail), not by its name. With version, the proxy lets GET
// /version through too, and that is the first answer, before the one of the first place: version is then the version
// of the cluster, else null. Once signal is aborted (the stop of start), the start ends at once, with { ok: false, error
// } and nothing left running. The pid file is written at once after the spawn, with the time of the spawn, and then with
// the start time that ps gives, if it gives one. The ssh of an own tunnel gets signal too, so that a stop ends it at
// once, and with again (a reconnect) it cannot ask a question, as openCluster opens the tunnel of a target then.
// password, for an own tunnel with passwordEnv: { askpass, lookup, name }, the helper of the run, the lookup of the value
// and what its questions name. The value is looked up only once the port of the tunnel is free, and its ssh logs in
// through one login of the helper (lookedUpLogin; at a reconnect, again, it cannot ask any other question), never
// batch. The result, ok or not, then also has the fields of that login: from, and gaveSecret or unusedSecrets.
// keys, for a kubeconfig or a key of the own tunnel from a source: { files, lookup }, the secretFiles of the run and the
// lookup of the value. Each is written under the name of the forwards of this cluster, the kubeconfig checked first, and
// removed with the proxy (handle.cleanup).
export async function openForwardProxy(cluster, places, {
  sessionDir, startMs = FORWARD_START_MS, ownTunnel = false, version: checked = false, signal = NEVER, again = false, password, keys,
}, env = process.env) {
  const logName = `fwd-${cluster.name}.log`;
  const handle = {
    child: null, socket: null, pidFile: null, tunnel: null,
  };
  let login = {};
  const fileTarget = `forward ${cluster.name}`;
  handle.cleanup = () => keys?.files?.removeTarget(fileTarget);
  // The path of a field of the cluster: the private file of a value from a source.
  const made = async (key, value) => {
    const got = await fetchPrivate(keys?.files, {
      target: fileTarget, key, value, lookup: keys?.lookup, signal,
    });
    if (got.error !== undefined) throw new Error(got.error);
    return got.path;
  };
  const hide = keys?.files?.hide;
  try {
    const socket = socketPath('kfw', cluster.name, env);
    const dir = socketDirOf(env);
    ensureDir(dir);
    const kubeconfig = await made('kubeconfig', cluster.kubeconfig);
    // Said without its path, which a port forward never shows.
    if (!fs.existsSync(kubeconfig)) throw new Error('its kubeconfig file is not found');
    if (ownTunnel && cluster.tunnel) {
      // A port of the tunnel that something holds already, such as the same cluster in a start or in another ksproxy
      // portforward: said as it is, before ssh runs, whose own words would name the address. A bind tells first, so
      // the tunnel that holds it gets no connection; a connection only when the bind works.
      const { localPort } = cluster.tunnel;
      if (await portHeld(localPort) || await portListening(localPort)) throw new Error(tunnelPortInUse(localPort));
      const tunnelSocket = socketPath('tun', cluster.name, env);
      const identityFile = await made('tunnel.identityFile', cluster.tunnel.identityFile);
      const open = (askpass, batch = again) => openMaster({
        socket: tunnelSocket,
        host: cluster.tunnel.host,
        extra: ['-L', `127.0.0.1:${cluster.tunnel.localPort}:${cluster.tunnel.remote}`],
        identityFile,
        options: cluster.tunnel.options,
        signal,
        hide,
        ...(askpass === undefined ? { batch } : { askpass }),
      }, env);
      const saved = password !== undefined && cluster.tunnel.passwordEnv !== undefined;
      // A tunnel with an identityFile whose value is not found (a reconnect, or a start that cannot ask) opens with the key
      // alone, batch.
      const keyAlone = async (missing) => {
        const r = await open(undefined, true);
        return r.ok ? r : { ...r, error: keyAloneText(r.error, missing) };
      };
      const opened = saved ? await lookedUpLogin({
        askpass: password.askpass,
        way: { ...cluster.tunnel, name: password.name },
        lookup: password.lookup,
        reconnect: again,
        signal,
        ...(cluster.tunnel.identityFile !== undefined ? { withoutValue: keyAlone } : {}),
      }, open) : await open();
      const { from, gaveSecret, unusedSecrets } = opened;
      login = {
        ...(from === undefined ? {} : { from }), ...(gaveSecret === undefined ? {} : { gaveSecret }), ...(unusedSecrets === undefined ? {} : { unusedSecrets }),
      };
      if (!opened.ok) throw new Error(`ssh tunnel: ${opened.error}`);
      handle.tunnel = { host: cluster.tunnel.host, socket: tunnelSocket, pid: opened.pid };
    }
    signal.throwIfAborted();
    fs.rmSync(socket, { force: true });
    handle.socket = socket;
    const logFd = fs.openSync(path.join(sessionDir, logName), 'a', 0o600);
    const spawnedAt = Date.now();
    try {
      handle.child = spawn(kubectlBin(env), forwardProxyArgs(kubeconfig, socket, places, checked), {
        stdio: ['ignore', logFd, logFd],
        env: { ...env, KUBERC: 'off', KUBECTL_KUBERC: 'false' },
        detached: true,
      });
    } finally {
      fs.closeSync(logFd);
    }
    const { child } = handle;
    child.on('error', () => {});
    // In the list of this process (src/start/started.js) while it runs.
    child.on('exit', noted(child.pid, { program: kubectlBin(env), group: true, startedAt: spawnedAt }));
    if (Number.isInteger(child.pid)) {
      const pidFile = path.join(dir, `fwd-${cluster.name}.pid`);
      handle.pidFile = pidFile;
      // group: the proxy leads a process group, so reapStaleProxies sends its SIGKILL to the whole group.
      const record = {
        pid: child.pid, startedAt: spawnedAt, program: path.basename(kubectlBin(env)), group: true,
      };
      writeFileAtomic(pidFile, `${JSON.stringify(record)}\n`);
      record.startedAt = processStartTime(child.pid) ?? spawnedAt;
      writeFileAtomic(pidFile, `${JSON.stringify(record)}\n`);
    }
    const deadline = Date.now() + startMs;
    let up = false;
    while (!up && Number.isInteger(child.pid) && alive(child) && Date.now() < deadline) {
      up = await socketAnswers(socket);
      if (!up) await sleep(100, null, { signal });
    }
    const found = up && checked ? await versionOf(socket, PROBE_MS, signal) : { version: null };
    let problem = up ? found.problem ?? null : REASONS.proxyGone;
    if (up && problem === null) problem = await placeProblem(socket, places[0], PROBE_MS, signal);
    signal.throwIfAborted();
    if (problem === REASONS.proxyGone) {
      const told = ownTunnel ? logTail(path.join(sessionDir, logName)) : sayText('kndSeeLog', { log: logName });
      throw new Error(`the kubectl proxy of the forwards did not start${told}`);
    }
    return {
      ok: true, handle, problem, version: found.version ?? null, ...login,
    };
  } catch (err) {
    await closeForwardProxy(handle, {}, env);
    return { ok: false, error: keys?.files === undefined ? err.message : keys.files.hide(err.message), ...login };
  }
}

// The health of the proxy of the forwards: null, or a fixed reason (the proxy is gone, the login expired). Asks the
// API for the first place, as the start did, so that a login that ran out shows.
export async function forwardHealth(handle, place, { timeoutMs = PROBE_MS, signal } = {}) {
  if (!alive(handle.child)) return REASONS.proxyGone;
  return placeProblem(handle.socket, place, timeoutMs, signal);
}
