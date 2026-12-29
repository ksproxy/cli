import fs from 'node:fs';
import path from 'node:path';
import { withCaseGroups } from '../rules/allowlist.js';
import { isObject } from './checks.js';
import {
  credentialFiles, credentialVariables, loadInventory, routeKeyFiles, validateInventory,
} from './inventory.js';
import { KINDS, secretFilesOf } from '../kinds/index.js';
import { isSecretRef } from '../secrets/secret-file.js';
import { knownHostsFiles } from '../kinds/ssh/master.js';
import { FORWARD_KINDS } from '../ports/portforward.js';
import {
  PROJECT_DEFAULT, PROJECT_RE, expandHome, inventoryPath, projectOf, projectsDir, rootStateDir, sessionDir as sessionDirOf,
  withProject,
} from './paths.js';
import { forwardItems, rawItems, repeatedKeyProblem } from './raw-inventory.js';
import { liveSession } from '../server/session.js';
import { FileProblem, readLimitedFile } from './trust.js';
import { sayText } from '../texts/say.js';

// Where a port comes from, in a message: a project, the default, or projects/default.json, which no command uses as a
// project.
function whereOf(project) {
  if (project === null) return sayText('invDefaultInventory');
  return project === PROJECT_DEFAULT ? 'projects/default.json' : sayText('invProject', { name: project });
}

// The errors of a projects folder that hold no project file: it is missing, or it is a file.
const NO_FOLDER = ['ENOENT', 'ENOTDIR'];

// The names of the project files in projects/, sorted: each file NAME.json whose NAME passes the project rule, but not
// default, which means inventory.json. problem is a text when the folder cannot be read, else null; a folder that is
// missing, or is a file, holds no project.
export function projectFileNames(env) {
  const folder = projectsDir(env);
  try {
    const names = fs.readdirSync(folder).filter((name) => name.endsWith('.json')).map((name) => name.slice(0, -'.json'.length))
      .filter((name) => PROJECT_RE.test(name) && name !== PROJECT_DEFAULT).sort();
    return { names, problem: null };
  } catch (e) {
    return { names: [], problem: NO_FOLDER.includes(e.code) ? null : sayText('invFolderNotRead', { folder, why: e.message }) };
  }
}

// The projects that have an inventory file, as projectFileNames gives them, with null, the default, first in names when
// inventory.json exists. The project of env does not matter.
export function projectNames(env) {
  const { names, problem } = projectFileNames(env);
  return { names: fs.existsSync(inventoryPath(withProject(env, null))) ? [null, ...names] : names, problem };
}

// Whether a project is the default, null, or has a state folder of its own: root/p/NAME is a folder itself, not a link
// (a link is never followed). default and a name that breaks the project rule are never a project, as in liveSessions.
export function isProjectFolder(env, project) {
  if (project === null) return true;
  if (!PROJECT_RE.test(project) || project === PROJECT_DEFAULT) return false;
  try {
    return fs.lstatSync(path.join(rootStateDir(env), 'p', project)).isDirectory();
  } catch {
    return false;
  }
}

// The projects that have a state folder, sorted: the entries of root/p that are folders themselves, by the type readdir
// gives as lstat would (a link is never followed), and whose name passes the project rule and is not default, which is
// never a project. None when root/p cannot be read.
export function projectFolders(env) {
  try {
    return fs.readdirSync(path.join(rootStateDir(env), 'p'), { withFileTypes: true })
      .filter((entry) => entry.isDirectory() && PROJECT_RE.test(entry.name) && entry.name !== PROJECT_DEFAULT)
      .map((entry) => entry.name).sort();
  } catch {
    return [];
  }
}

// Every live session: the default first, then each project of projectFolders, each with the env of its own project.
export function liveSessions(env) {
  const out = [];
  for (const project of [null, ...projectFolders(env)]) {
    const own = withProject(env, project);
    const session = liveSession(sessionDirOf(own));
    if (session !== null && Array.isArray(session.targets)) out.push({ project, session, env: own });
  }
  return out;
}

// Every inventory file but the one of this command, read as JSON and not checked: the default inventory.json, then each
// projects/NAME.json whose NAME passes the project rule, in name order. A missing file is left out.
// projects/default.json is one of them: no command uses it as a project, since the name default means inventory.json,
// but the secret files and the ports it names are still kept from every command. Each file is read by readLimitedFile
// without pipes, so any pipe or a device is refused at once and a file is read up to 4 MiB. unreadable is the first
// file, or the projects folder, that exists but cannot be read, is not JSON or has a key twice, so that a part of it is
// lost (repeatedKeyProblem); the files after it are not read. reason is what readLimitedFile says of that file, is not a
// regular file or is larger than 4 MiB, or what repeatedKeyProblem says of it, else null.
export function otherInventories(env) {
  return readOthers(env, true);
}

// Every other inventory file that otherInventories can read, with a file that it would stop at skipped and the files
// after it still read: { where, raw } each. Nothing of a skipped file is kept.
export function readableInventories(env) {
  return readOthers(env, false).others;
}

// The reading of otherInventories, which stops at the first file that cannot be read when stopAtFirst is true.
function readOthers(env, stopAtFirst) {
  const own = projectOf(env);
  const folder = projectsDir(env);
  let names = [];
  try {
    names = fs.readdirSync(folder).filter((name) => name.endsWith('.json')).map((name) => name.slice(0, -'.json'.length))
      .filter((name) => PROJECT_RE.test(name)).sort();
  } catch (err) {
    // When the reading goes on past a bad file, a projects folder that cannot be listed holds no file to read.
    if (!NO_FOLDER.includes(err.code) && stopAtFirst) return { others: [], unreadable: folder, reason: null };
  }
  const others = [];
  for (const project of [null, ...names]) {
    if (project === own) continue;
    const file = project === null ? inventoryPath(withProject(env, null)) : path.join(folder, `${project}.json`);
    let raw;
    try {
      const text = readLimitedFile(file).toString('utf8');
      raw = JSON.parse(text);
      const problem = repeatedKeyProblem(text);
      if (problem !== null) throw new FileProblem(problem);
    } catch (err) {
      if (err.code === 'ENOENT' || !stopAtFirst) continue;
      return { others, unreadable: file, reason: err instanceof FileProblem ? err.message : null };
    }
    others.push({ where: whereOf(project), raw });
  }
  return { others, unreadable: null, reason: null };
}

// The credential variables that every valid inventory file names: the file of env's own project, read as loadInventory
// reads it, then the others, each checked as loadInventory checks it. inventories is what otherInventories gave for env;
// when it stopped at a file that cannot be read, every other file is read again with readableInventories. A file that
// cannot be read, is not JSON, has a key twice or is not a valid inventory names none, and the files after it are still
// read. A rule that only this Node.js cannot match right (caseGroupProblem) does not make a file one of these. A
// credential command and a keychain program never get any of these variables, of this project or of another one.
export function everyCredential(env, inventories = otherInventories(env)) {
  const readable = inventories.unreadable === null ? inventories.others : readableInventories(env);
  const namesOf = (read) => {
    try {
      return credentialVariables(withCaseGroups(read));
    } catch {
      return [];
    }
  };
  return [...namesOf(() => loadInventory(inventoryPath(env))), ...readable.flatMap(({ raw }) => namesOf(() => validateInventory(raw)))];
}

// The entries of one kind in an inventory read as JSON: the objects in its lists, at the top level and in every object
// of the file, "targets" or another one, and in its port forwards (rawItems), or none.
const entriesOf = (raw, key) => rawItems(raw, key).filter(isObject);

// The ports that the other inventory files and the live sessions of the other projects, or of the default, name, by
// the ports of each kind that has them (the tunnel of a new cluster of the port forwards too), then the localPort of
// each port forward of those files and the ports that those sessions hold for their port forwards (forwardPorts of
// session.json): used maps each integer port to where it is named first. unreadable and reason are passed on.
export function usedPorts(env, inventories = otherInventories(env)) {
  const own = projectOf(env);
  const sessions = liveSessions(env).filter((live) => live.project !== own);
  const used = new Map();
  for (const kind of KINDS) {
    if (kind.ports === undefined) continue;
    const sources = [
      ...inventories.others.map(({ where, raw }) => ({ where, entries: entriesOf(raw, kind.key) })),
      ...sessions.map(({ project, session }) => ({
        where: whereOf(project), entries: session.targets.filter((t) => isObject(t) && t.kind === kind.key),
      })),
    ];
    for (const { where, entries } of sources) {
      for (const port of kind.ports(entries)) {
        if (Number.isInteger(port) && !used.has(port)) used.set(port, where);
      }
    }
  }
  const forwardSources = [
    ...inventories.others.map(({ where, raw }) => ({
      where, ports: FORWARD_KINDS.flatMap((key) => forwardItems(raw, key)).filter(isObject).map((entry) => entry.localPort),
    })),
    ...sessions.map(({ project, session }) => ({
      where: whereOf(project), ports: Array.isArray(session.forwardPorts) ? session.forwardPorts : [],
    })),
  ];
  for (const { where, ports } of forwardSources) {
    for (const port of ports) {
      if (Number.isInteger(port) && !used.has(port)) used.set(port, where);
    }
  }
  return { used, unreadable: inventories.unreadable, reason: inventories.reason };
}

// The key file that the tunnel of a raw entry names, whatever it is, and the known hosts files of its options, or none.
const tunnelKeyOf = (entry) => (isObject(entry.tunnel)
  ? [entry.tunnel.identityFile, ...knownHostsFiles(entry.tunnel.options)] : []);

// The keys of every { "from": "file" } source anywhere in a file read as JSON, valid or not: the files of credentials.
function sourceFiles(raw) {
  const found = [];
  // A list of what is left to read, never a recursion: the file may be nested as deep as it likes.
  const left = [raw];
  while (left.length > 0) {
    const item = left.pop();
    if (item === null || typeof item !== 'object') continue;
    if (item.from === 'file') found.push(item.key);
    for (const child of Object.values(item)) left.push(child);
  }
  return found;
}

// The files that local targets may never reach in the other inventory files: what secretFiles of each kind gives for
// its entries there, the new servers and clusters of the port forwards among them (rawItems), then tunnelKeyOf of the
// entries of every kind, then the extra CA files of each file, each kept when it is a text that is an absolute path once
// a leading ~ is expanded, normalised, and kept once. A CA file is kept from them since a local target that could
// replace it could read the traffic of every TLS target. rawItems gives the port forwards and the CA files too, so that
// a file that has them under "targets", which is not valid, keeps them as well.
export function otherSecretFiles(inventories) {
  return [...new Set([
    ...KINDS.flatMap((kind) => (kind.secretFiles === undefined ? []
      : inventories.others.flatMap(({ raw }) => kind.secretFiles(entriesOf(raw, kind.key))))),
    ...KINDS.flatMap((kind) => inventories.others.flatMap(({ raw }) => entriesOf(raw, kind.key).flatMap(tunnelKeyOf))),
    ...inventories.others.flatMap(({ raw }) => rawItems(raw, 'extraCaFiles')),
    ...inventories.others.flatMap(({ raw }) => sourceFiles(raw)),
  ].filter((file) => typeof file === 'string').map(expandHome).filter((file) => path.isAbsolute(file))
    .map((file) => path.resolve(file)))];
}

// The end of a refusal for a file that could not be read: the reason of otherInventories after a colon, or nothing.
const reasonOf = ({ reason }) => (reason === null ? '' : `: ${reason}`);

// The files that local targets may never reach: those of this command's inventory (secretFiles of each kind, then the
// key and known hosts files of its service tunnels, routeKeyFiles, which throws for an inventory that validateInventory
// did not give), its extra CA files, then those of every other inventory file. problem says why no local target may
// open, when another file could not be read, else it is null.
export function everySecretFile(inventory, inventories) {
  return {
    files: [
      ...secretFilesOf(inventory), ...routeKeyFiles(inventory), ...inventory.extraCaFiles.map((entry) => entry.path),
      ...credentialFiles(inventory),
      ...otherSecretFiles(inventories),
    ].filter((file) => !isSecretRef(file)),
    problem: inventories.unreadable === null ? null : sayText('invProtect', { file: inventories.unreadable, why: reasonOf(inventories) }),
  };
}

// The refusal of a port that another file or live session names, ports what usedPorts gave.
const usedText = (port, ports) => sayText('invPortUsed', { port, where: ports.used.get(port) });
const unreadableText = (ports) => sayText('invCheckPorts', { file: ports.unreadable, why: reasonOf(ports) });

// Why a target may not open because of its ports, or null. Only a kind that has ports is checked: when another file
// could not be read every such target is refused, else one whose port another file or live session names.
export function portProblem(kind, target, ports) {
  if (kind.ports === undefined) return null;
  if (ports.unreadable !== null) return unreadableText(ports);
  const port = kind.ports([target]).find((p) => ports.used.has(p));
  return port === undefined ? null : usedText(port, ports);
}

// Why one port of a port forward may not open, as portProblem says it of a target, or null; also null for no port
// (undefined).
export function portTaken(port, ports) {
  if (port === undefined) return null;
  if (ports.unreadable !== null) return unreadableText(ports);
  return ports.used.has(port) ? usedText(port, ports) : null;
}
