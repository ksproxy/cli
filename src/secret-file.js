import fs from 'node:fs';
import { createHash, randomBytes } from 'node:crypto';
import path from 'node:path';
import { isObject } from './checks.js';
import { run } from './exec.js';
import { kubectlBin } from './paths.js';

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
  return `${unified.replace(/(?:\r?\n)+$/, '')}\n`;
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
  if (!stat.isDirectory() || stat.uid !== process.getuid()) return false;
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
  try {
    return fs.readdirSync(path.join(dir, PRIVATE_FOLDER)).sort();
  } catch {
    return [];
  }
}

// Removes every private file in dir, at the next start and at the end of start. Gives false when something stayed.
export function removeSecretFiles(dir) {
  return removeQuietly(path.join(dir, PRIVATE_FOLDER), { recursive: true });
}

const relative = (value) => typeof value === 'string' && value !== '' && !path.isAbsolute(value);
const list = (value) => (Array.isArray(value) ? value.filter(isObject) : []);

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
// give it the whole environment of ksproxy. A kuberc of the owner is left out, so that it adds no flag.
export async function checkKubeconfig({
  file, name, env, signal, runner = run, timeoutMs = KUBECTL_VIEW_MS,
}) {
  if (!isObject(env)) throw new TypeError('checkKubeconfig needs env');
  const result = await runner(kubectlBin(env), ['config', 'view', '-o', 'json', '--kubeconfig', file], {
    env: { ...env, KUBECTL_KUBERC: 'false' }, signal, timeoutMs, maxBytes: VIEW_MAX_BYTES, stopAtLimit: true,
  });
  if (result.spawnError !== null) return `${name}: kubectl could not start, so the kubeconfig was not checked`;
  if (result.timedOut) return `${name}: kubectl took too long, so the kubeconfig was not checked`;
  const unreadable = `${name}: kubectl cannot read it as a kubeconfig`;
  if (result.exitCode !== 0 || result.truncated || result.cutOff) return unreadable;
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

// The private files of one folder dir, the session folder of a project. name is what a text calls the secret, such as
// LAB_KUBECONFIG. write and writeKubeconfig give { path } or { error }, and writing the same target and key again, at a
// reconnect, replaces the file in one step. remove and removeAll give false when the file stayed. hide puts
// [secret NAME] in place of every private path that this object made, also of a file that is gone, for the text of
// another program.
export function secretFiles(dir) {
  const folder = path.resolve(dir, PRIVATE_FOLDER);
  // The name of the secret, by path.
  const made = new Map();

  // Writes a new file beside the final one, under a name of its own: { draft, file }, or { error }.
  function writeDraft({
    target, key, name, value,
  }) {
    const file = path.join(folder, fileName(target, key));
    const content = typeof value === 'string' ? contentOf(key, value) : '\n';
    if (content === '\n') return { error: `${name} is empty` };
    if (key.endsWith('identityFile') && SSH_EXPANDS.test(folder)) {
      return { error: `${name}: the path of the folder for private files holds % or \${, which ssh reads as special; set KSPROXY_STATE_DIR to another folder` };
    }
    const draft = `${file}.${randomBytes(6).toString('hex')}.tmp`;
    made.set(file, name);
    made.set(draft, name);
    try {
      if (!ownFolder(folder)) return { error: `${name}: the folder for private files is not a folder of this user` };
      createFile(draft, content);
    } catch (err) {
      removeQuietly(draft);
      return { error: `${name}: the private file cannot be written (${err.code})` };
    }
    return { draft, file };
  }

  function keep({ draft, file }, name) {
    try {
      fs.renameSync(draft, file);
    } catch (err) {
      removeQuietly(draft);
      return { error: `${name}: the private file cannot be written (${err.code})` };
    }
    return { path: file };
  }

  return {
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
      if (problem === null) return keep(written, name);
      removeQuietly(written.draft);
      return { error: problem };
    },
    remove(target, key) {
      return removeQuietly(path.join(folder, fileName(target, key)));
    },
    removeAll() {
      return removeSecretFiles(dir);
    },
    hide(text) {
      // The longest first: the name of a draft starts with the name of its file.
      return [...made.keys()].sort((a, b) => b.length - a.length)
        .reduce((out, file) => out.replaceAll(file, () => `[secret ${made.get(file)}]`), text);
    },
  };
}
