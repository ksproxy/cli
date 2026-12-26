import fs from 'node:fs';
import { createHash, randomBytes } from 'node:crypto';
import path from 'node:path';
import { isObject } from '../inventory/checks.js';
import { secretNameOf } from './credentials.js';
import { run } from '../server/exec.js';
import { isInside, realish } from '../kinds/local/folder.js';
import {
  DATA_VOLUME, dropDataVolume, kubectlBin, MAC_STARTS, rootStateDir,
} from '../inventory/paths.js';

// The private files of a secret that is a whole file: a kubeconfig, an ssh key or the client file of Kafka. They stand
// in one folder of their own, private, inside a folder that the caller gives (the session folder of the project), so
// that removing them removes nothing else. The folder is 0700 and each file 0600, both from the moment they exist. No
// text of this module holds a value, a path, or anything that kubectl printed: the errors name the secret.
export const PRIVATE_FOLDER = 'private';
export const KUBECTL_VIEW_MS = 30000;
// kubectl prints a few times more than it reads; a kubeconfig is at most 64 KiB.
const VIEW_MAX_BYTES = 2 * 1024 * 1024;
const KEYS = ['kubeconfig', 'identityFile', 'clientConfig', 'tunnel.identityFile'];
// A target's name that can stand in a file name as it is.
const PLAIN_TARGET = /^[A-Za-z0-9][A-Za-z0-9-]{0,30}$/;
// ssh expands these in the path of a key file.
const SSH_EXPANDS = /%|\$\{/;

// The file name for the key of a target: only letters, digits, ".", "-" and "_". Another target name (a space, "%")
// is made safe, with a part of its hash so that two names never share a file.
function fileName(target, key) {
  if (!KEYS.includes(key)) throw new TypeError(`no private file for the key ${key}`);
  if (PLAIN_TARGET.test(target)) return `${target}.${key}`;
  const safe = target.replace(/[^A-Za-z0-9-]/g, '_').slice(0, 31);
  return `${safe}_${createHash('sha256').update(target).digest('hex').slice(0, 8)}.${key}`;
}

// The content of the file: the value with one line end at its end, and for an ssh key every CR LF as LF. OpenSSH
// refuses a key without its last line end or with CR LF.
function contentOf(key, value) {
  const unified = key.endsWith('identityFile') ? value.replace(/\r\n?/g, '\n') : value;
  // A loop, not a regular expression: one with "+$" takes seconds for many line ends that do not stand at the end.
  let end = unified.length;
  while (unified[end - 1] === '\n') end -= unified[end - 2] === '\r' ? 2 : 1;
  return `${unified.slice(0, end)}\n`;
}

// Whether dir is a folder of this user that no one else can write: in another one, someone could swap the folder of
// the private files.
function safeParent(dir) {
  const stat = fs.statSync(dir);
  return stat.uid === process.getuid() && (stat.mode & 0o022) === 0;
}

// Makes the folder, or takes the one that is there when it is a folder (never a link) of this user, and closes it to
// everyone else. A umask can only take bits away, so the folder is never more open than 0700.
function ownFolder(folder) {
  fs.mkdirSync(path.dirname(folder), { recursive: true, mode: 0o700 });
  try {
    fs.mkdirSync(folder, { mode: 0o700 });
  } catch (err) {
    if (err.code !== 'EEXIST') throw err;
  }
  const stat = fs.lstatSync(folder);
  if (!stat.isDirectory() || stat.uid !== process.getuid() || !safeParent(path.dirname(folder))) return false;
  fs.chmodSync(folder, 0o700);
  return true;
}

// Writes text to a new file of mode 0600: "wx" never opens a file or a link that is there, and the file is never more
// open than 0600. fchmod only gives the owner back a bit that the umask took.
function createFile(file, text) {
  const fd = fs.openSync(file, 'wx', 0o600);
  try {
    fs.fchmodSync(fd, 0o600);
    fs.writeFileSync(fd, text);
  } finally {
    fs.closeSync(fd);
  }
}

function removeQuietly(target, options) {
  try {
    fs.rmSync(target, { force: true, ...options });
    return true;
  } catch {
    return false;
  }
}

// The names of the private files that stand in dir now, for doctor: after a crash of start they stay until the next
// start.
export function leftSecretFiles(dir) {
  const folder = path.join(dir, PRIVATE_FOLDER);
  try {
    // A link or a file in the place of the folder is itself left over; a link is not followed.
    if (!fs.lstatSync(folder).isDirectory()) return [PRIVATE_FOLDER];
    return fs.readdirSync(folder).sort();
  } catch (err) {
    return err.code === 'ENOENT' ? [] : [PRIVATE_FOLDER];
  }
}

// Removes every private file in dir, at the next start and at the end of start. Gives false when something stayed.
export function removeSecretFiles(dir) {
  return removeQuietly(path.join(dir, PRIVATE_FOLDER), { recursive: true });
}

const relative = (value) => typeof value === 'string' && value !== '' && !path.isAbsolute(value);
const literal = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
const list = (value) => (Array.isArray(value) ? value.filter(isObject) : []);

// Whether the field kubeconfig, identityFile or clientConfig of a validated entry holds the reference of a source
// (src/secrets/credentials.js), not a path: a path there is always absolute, and no reference starts with "/".
export const isSecretRef = (value) => typeof value === 'string' && !path.isAbsolute(value);

// What a text calls the secret of a reference: its variable or secret, else the reference itself, such as
// bash (kubeconfig).
const labelOf = (ref) => secretNameOf(ref) ?? ref;

// What is wrong with the kubeconfig that kubectl config view gave as config, or null. The text names the place and
// never a value. inside is the folder of the private files: a kubectl that resolves a relative path would give a path
// into it.
function kubeconfigProblem(config, inside) {
  const isRelative = (value) => relative(value) || (typeof value === 'string' && value.startsWith(`${inside}${path.sep}`));
  const clusters = list(config.clusters);
  const users = list(config.users);
  for (const [i, { cluster }] of clusters.entries()) {
    if (isRelative(cluster?.['certificate-authority'])) {
      return `clusters[${i}].cluster.certificate-authority is a relative path; use certificate-authority-data or an absolute path`;
    }
  }
  for (const [i, { user }] of users.entries()) {
    for (const [field, instead] of [['client-certificate', 'client-certificate-data'], ['client-key', 'client-key-data'], ['tokenFile', 'token']]) {
      if (isRelative(user?.[field])) return `users[${i}].user.${field} is a relative path; use ${instead} or an absolute path`;
    }
    // The oidc provider reads this file relative to the working folder of kubectl.
    if (isRelative(user?.['auth-provider']?.config?.['idp-certificate-authority'])) {
      return `users[${i}].user.auth-provider.config.idp-certificate-authority is a relative path; use idp-certificate-authority-data or an absolute path`;
    }
    const command = user?.exec?.command;
    if (typeof command === 'string' && (/^\.\.?\//.test(command) || (command.includes('/') && isRelative(command)))) {
      return `users[${i}].user.exec.command is a relative path; use a program name or an absolute path`;
    }
  }
  const current = config['current-context'];
  if (typeof current !== 'string' || current === '') return 'it has no current-context';
  const context = list(config.contexts).find((one) => one.name === current)?.context;
  if (!isObject(context)) return 'its current-context names no context';
  const cluster = clusters.find((one) => one.name === context.cluster)?.cluster;
  if (!isObject(cluster)) return 'the cluster of its current context is missing';
  // Without a server, as without a cluster, kubectl goes to 127.0.0.1:8080.
  if (!cluster.server) return 'the cluster of its current context has no server';
  if (!users.some((one) => one.name === context.user)) return 'the user of its current context is missing';
  return null;
}

// Checks the kubeconfig in file with kubectl config view, without --raw. Gives null, or the text of what is wrong,
// which starts with name. What kubectl prints is a secret too (the arguments and variables of an exec command, the
// tokens of an auth provider, a password in a URL): it stays here, in memory. Its error text quotes parts of the file,
// so it is never passed on. env is the environment of kubectl, without the credential variables; without it run would
// give it the whole environment of ksproxy. A kuberc of the owner is switched off (KUBERC=off; KUBECTL_KUBERC alone
// does not do it), and the three flags are given, so that no default of one adds --raw or leaves a user out.
export async function checkKubeconfig({
  file, name, env, signal, runner = run, timeoutMs = KUBECTL_VIEW_MS,
}) {
  if (!isObject(env)) throw new TypeError('checkKubeconfig needs env');
  const result = await runner(kubectlBin(env), ['config', 'view', '-o', 'json', '--raw=false', '--minify=false', '--flatten=false', '--kubeconfig', file], {
    env: { ...env, KUBERC: 'off', KUBECTL_KUBERC: 'false' }, signal, timeoutMs, maxBytes: VIEW_MAX_BYTES, stopAtLimit: true,
  });
  if (signal?.aborted) return `${name}: stopped before the kubeconfig was checked`;
  if (result.spawnError !== null) return `${name}: kubectl could not start, so the kubeconfig was not checked`;
  if (result.timedOut) return `${name}: kubectl took too long, so the kubeconfig was not checked`;
  const unreadable = `${name}: kubectl cannot read it as a kubeconfig`;
  if (result.exitCode !== 0 || result.truncated) return unreadable;
  let config;
  try {
    config = JSON.parse(result.stdout);
  } catch {
    return unreadable;
  }
  if (!isObject(config)) return unreadable;
  const problem = kubeconfigProblem(config, path.dirname(file));
  return problem === null ? null : `${name}: ${problem}`;
}

// Folders whose files are those of one process or of the machine, not of this user's folders: a path through them
// names another file in each program that opens it.
const SYSTEM_ROOTS = ['/proc', '/dev/fd', '/sys'];
// The most links followed in one path.
const MAX_HOPS = 40;

// The most names that are walked for the words of one command.
const MAX_STEPS = 30000;

// What a file, a folder or a link is to the system: the same for every name that leads to it.
const identityOf = ({ dev, ino }) => `${dev}:${ino}`;

// The same for a path, or null when nothing is there.
function identityAt(file) {
  try {
    return identityOf(fs.lstatSync(file, { bigint: true }));
  } catch {
    return null;
  }
}

// The identity of each of these paths and of every folder above it, with the first path that has it. "/" has one name.
function knownNames(paths) {
  const known = new Map();
  for (const file of paths) {
    for (let at = file; at !== path.dirname(at); at = path.dirname(at)) {
      const identity = identityAt(at);
      if (identity !== null && !known.has(identity)) known.set(identity, at);
    }
  }
  return known;
}

// The path of each "file:" URL that starts somewhere in word, without its host, decoded: as a URL parser gives it, and
// as written, since a parser reads ".." as text.
function urlPaths(word) {
  const decoded = (text) => {
    try {
      return decodeURIComponent(text);
    } catch {
      return text;
    }
  };
  return [...word.matchAll(/file:/gi)].flatMap(({ index }) => {
    const url = word.slice(index);
    const written = url.slice('file:'.length).replace(/^\/\/[^/]*/, '').replace(/[?#].*$/s, '');
    const parsed = URL.canParse(url) ? [new URL(url).pathname] : [];
    return [...parsed, written].map(decoded);
  });
}

// A function for the words of one command, which gives what a word reaches that no word may, unless a rule writes it:
// 'system', a path through SYSTEM_ROOTS or, on macOS, MAC_STARTS; 'state', a path into the root state folder of
// ksproxy, where the private files of keys and kubeconfigs stand while they are open; 'many', once more than MAX_STEPS
// names were walked, so that the word could not be checked; else null. A "=", "@", ":" or "," of a word may separate
// its parts or be part of a name, so a path is read from the start of the word and after each of them, and may end at
// the end of the word or at any later one. Each path of a file: URL in the word is read too. A path counts when it is
// absolute or holds "..", read from the folder from that the program runs in; with relative true every path does. Each
// is read name by name, as written and with each link followed before the names after it, and counts as soon as it
// enters the state folder. With parents true a path that ends at a folder that holds the state folder counts as 'state'
// too, since a program may read a whole folder. macOS takes several names for one folder, such as one in other letters:
// there a folder that the check knows is found by its identity, whatever name leads to it.
export function limitsChecker({
  from, env, relative = false, parents = false, platform = process.platform,
}) {
  const root = rootStateDir(env);
  const mac = platform === 'darwin';
  // On macOS every folder of the disk has a second path, below DATA_VOLUME.
  const state = [realish(root, undefined, platform), path.resolve(root)].filter(Boolean)
    .flatMap((dir) => (mac ? [dir, `${DATA_VOLUME}${dir}`] : [dir]));
  const known = mac ? knownNames([...state, ...SYSTEM_ROOTS]) : null;
  // The name to compare, and to go on from, for what macOS found at file. A folder of the system that is also one of the
  // disk has its path without DATA_VOLUME, since its ".." leads to the parent of that one.
  const nameOf = (file, stat) => {
    const identity = identityOf(stat);
    const first = dropDataVolume(file, platform);
    return known.get(identity) ?? (first === file || identityAt(first) !== identity ? file : first);
  };
  // The positions are resolved paths, so their starts tell what holds what, without reading a long path again.
  const under = (file, dir) => file === dir || file.startsWith(dir === '/' ? dir : `${dir}/`);
  const systemRoots = mac ? [...SYSTEM_ROOTS, ...MAC_STARTS] : SYSTEM_ROOTS;
  const inSystem = (file) => systemRoots.some((dir) => under(file, dir));
  const inState = (file) => state.some((dir) => under(file, dir));
  const holds = (file) => parents && state.some((dir) => under(dir, file));
  // The positions that are not there: nothing below one is, so it needs no look.
  const gone = new Set();
  const join = (dir, name) => (dir === '/' ? `/${name}` : `${dir}/${name}`);
  const written = path.resolve(from);
  const real = realish(written, undefined, platform) ?? written;
  let left = MAX_STEPS;

  // One name from the folder at, the links it leads through followed: { at, found }.
  function step(at, name) {
    const pending = [name];
    let current = at;
    let found = null;
    for (let hops = 0; pending.length > 0;) {
      const part = pending.pop();
      if (part === '' || part === '.') continue;
      if (left === 0) return { at: current, found: 'many' };
      left -= 1;
      let next = part === '..' ? path.dirname(current) : join(current, part);
      let link = null;
      if (part !== '..' && gone.has(current)) gone.add(next);
      else {
        try {
          const stat = fs.lstatSync(next, { bigint: true });
          if (stat.isSymbolicLink()) link = fs.readlinkSync(next);
          if (mac) next = nameOf(next, stat);
        } catch {
          // Not there: the name as written.
          gone.add(next);
        }
      }
      if (inSystem(next)) return { at: next, found: 'system' };
      if (inState(next) && !inState(current)) found = 'state';
      if (link === null || hops === MAX_HOPS) {
        current = next;
        continue;
      }
      hops += 1;
      if (path.isAbsolute(link)) current = '/';
      pending.push(...link.split('/').reverse());
    }
    return { at: current, found };
  }

  // The paths of text from its start: each ends at its end or, with cut, at a separator.
  function scan(text, cut) {
    const absolute = text.startsWith('/');
    let counts = relative || absolute;
    // A program may also take ".." as text: then the folders as written are walked beside those that links lead to.
    const both = text.includes('..');
    if (!counts && !both) return null;
    let walked = absolute ? '/' : real;
    const asText = [{ text: absolute ? '/' : written, at: absolute ? '/' : real }];
    for (let start = 0; start <= text.length;) {
      const slash = text.indexOf('/', start);
      const name = text.slice(start, slash === -1 ? text.length : slash);
      const ends = cut ? [...name.matchAll(/[=@:,]/g)].map((found) => found.index) : [];
      if (slash === -1) ends.push(name.length);
      else ends.push(-1);
      for (const end of ends) {
        // -1: the whole name, after which the path goes on.
        const part = end === -1 ? name : name.slice(0, end);
        counts ||= part === '..';
        if (start + part.length === 0 && end !== -1) continue;
        if (end !== -1 && part.length > 255) continue;
        const next = step(walked, part);
        const top = asText.at(-1);
        let other = null;
        if (both) {
          if (part === '..') {
            const up = path.dirname(top.text);
            other = asText.length > 1 ? asText.at(-2) : { text: up, at: realish(up, undefined, platform) ?? up };
          } else {
            const moved = step(top.at, part);
            other = { text: part === '' || part === '.' ? top.text : join(top.text, part), at: moved.at, found: moved.found };
          }
        }
        if (counts) {
          if (next.found === 'many' || other?.found === 'many') return 'many';
          if (next.found !== null) return next.found;
          if (other !== null) {
            if (other.found === 'system' || inSystem(other.text)) return 'system';
            if (other.found === 'state' || (inState(other.text) && !inState(top.text))) return 'state';
          }
          const places = [next.at, ...(other === null ? [] : [other.text, other.at])];
          if (end !== -1 && places.some((place) => inState(place) || holds(place))) return 'state';
        }
        if (end === -1) {
          walked = next.at;
          if (other !== null) {
            if (part === '..') {
              if (asText.length > 1) asText.pop();
              else asText[0] = other;
            } else if (part !== '' && part !== '.') asText.push(other);
          }
        }
      }
      if (slash === -1) break;
      start = slash + 1;
    }
    return null;
  }

  return (word) => {
    const starts = [0, ...[...word.matchAll(/[=@:,]/g)].map((found) => found.index + 1)];
    for (const from of starts) {
      const found = scan(word.slice(from), true);
      if (found !== null) return found;
    }
    for (const file of urlPaths(word)) {
      const found = scan(file, false);
      if (found !== null) return found;
    }
    return null;
  };
}

// limitsChecker for one word.
export const offLimits = (word, options) => limitsChecker(options)(word);

// The private files of one folder dir, the session folder of a project. name is what a text calls the secret, such as
// LAB_KUBECONFIG. write and writeKubeconfig give { path } or { error }, and writing the same target and key again, at a
// reconnect, replaces the file in one step. remove and removeAll give false when the file stayed. hide puts
// [secret NAME] in place of every private path that this object made, also of a file that is gone, for the text of
// another program. A writeKubeconfig that was overtaken, by remove, removeAll, a newer write or a stop, writes
// nothing.
export function secretFiles(dir, { env, runner } = {}) {
  let closed = false;
  const folder = path.resolve(dir, PRIVATE_FOLDER);
  // The name of the secret, by the path of its file, as given and with the links of the folder resolved.
  const made = new Map();
  // The copy that may still become the file, by the path of the file.
  const latest = new Map();

  // Writes a new file beside the final one, under a name of its own: { draft, file }, or { error }.
  function writeDraft({
    target, key, name, value,
  }) {
    const file = path.join(folder, fileName(target, key));
    const content = typeof value === 'string' ? contentOf(key, value) : '\n';
    if (content === '\n') return { error: `${name} is empty` };
    if (closed) return { error: `${name}: not written, since the run is ending` };
    if (key.endsWith('identityFile') && SSH_EXPANDS.test(folder)) {
      return { error: `${name}: the path of the folder for private files holds % or \${, which ssh reads as special; set KSPROXY_STATE_DIR to another folder` };
    }
    const draft = `${file}.${randomBytes(6).toString('hex')}.tmp`;
    made.set(file, name);
    try {
      if (!ownFolder(folder)) return { error: `${name}: the folder for private files is not a folder of this user` };
      createFile(draft, content);
      made.set(path.join(fs.realpathSync(folder), path.basename(file)), name);
    } catch (err) {
      removeQuietly(draft);
      return { error: `${name}: the private file cannot be written (${err.code})` };
    }
    latest.set(file, draft);
    return { draft, file };
  }

  function keep({ draft, file }, name, signal) {
    if (signal?.aborted || latest.get(file) !== draft) {
      removeQuietly(draft);
      return { error: `${name}: not written, since it was stopped, removed or written again meanwhile` };
    }
    try {
      fs.renameSync(draft, file);
    } catch (err) {
      removeQuietly(draft);
      return { error: `${name}: the private file cannot be written (${err.code})` };
    }
    return { path: file };
  }

  const files = {
    folder,
    write(one) {
      const written = writeDraft(one);
      return written.error === undefined ? keep(written, one.name) : written;
    },
    // Checks a first private copy, and only the copy that passed becomes the file: a file of before stays when the
    // new value fails. options are those of checkKubeconfig.
    async writeKubeconfig({
      target, name, value, ...options
    }) {
      const written = writeDraft({
        target, key: 'kubeconfig', name, value,
      });
      if (written.error !== undefined) return written;
      let problem;
      try {
        problem = await checkKubeconfig({ ...options, file: written.draft, name });
      } catch (err) {
        removeQuietly(written.draft);
        throw err;
      }
      if (problem === null) return keep(written, name, options.signal);
      removeQuietly(written.draft);
      return { error: problem };
    },
    // The path to give a program for value, a field of target: a path as it is, else the private file of the value that
    // secrets holds for the reference. A kubeconfig is checked first, with the env of secretFiles; then the result is a
    // promise. { path } or { error }; a value of undefined (no such field) gives { path: undefined }.
    place({
      target, key, value, secrets, signal,
    }) {
      if (!isSecretRef(value)) return { path: value };
      const one = {
        target, key, name: labelOf(value), value: secrets?.[value],
      };
      return key === 'kubeconfig' ? files.writeKubeconfig({
        ...one, env, signal, runner,
      }) : files.write(one);
    },
    remove(target, key) {
      const file = path.join(folder, fileName(target, key));
      latest.delete(file);
      return removeQuietly(file);
    },
    // Every private file of a target, once it is closed or did not open.
    removeTarget(target) {
      return KEYS.map((key) => files.remove(target, key)).every(Boolean);
    },
    removeAll() {
      latest.clear();
      return removeSecretFiles(dir);
    },
    // The end of the run: removes everything, and nothing is written from now on.
    close() {
      closed = true;
      return files.removeAll();
    },
    // Every private path that this object made, as given and with the links of the folder resolved.
    paths() {
      return [...made.keys()];
    },
    hide(text) {
      // The longest first: one spelling of the folder may be the end of the other (/var and /private/var on macOS).
      // A path may be that of a draft, the file with 12 characters and .tmp after it.
      return [...made.keys()].sort((a, b) => b.length - a.length).reduce(
        (out, file) => out.replace(new RegExp(`${literal(file)}(\\.[0-9a-f]{12}\\.tmp)?`, 'g'), () => `[secret ${made.get(file)}]`),
        text,
      );
    },
  };
  return files;
}

// place for a connection that start does not open as a target, whose secrets were not looked up: lookup(reference) gives
// { value } or { error } first, and nothing is written once signal is aborted. files is the secretFiles of the run.
export async function fetchPrivate(files, {
  target, key, value, lookup, signal,
}) {
  if (!isSecretRef(value)) return { path: value };
  if (files === undefined || lookup === undefined) return { error: `${labelOf(value)} was not looked up for this connection` };
  const got = await lookup(value);
  if (got.error !== undefined) return { error: got.error };
  if (signal?.aborted) return { error: 'stopped' };
  return files.place({
    target, key, value, secrets: { [value]: got.value }, signal,
  });
}
