import fs from 'node:fs';
import path from 'node:path';
import { sanitizeForTerminal } from './audit.js';
import { routeKnownHosts } from './inventory.js';
import { knownHostsFiles } from './kinds/ssh/master.js';
import { inventoryPath, withProject } from './paths.js';

// Who can change the inventory files, checked before ksproxy opens anything, as ssh checks its key files with
// StrictModes. A file that another user can change is a file that decides what ksproxy runs, written by that user: so
// the inventory file and every folder above it must belong to the user who runs ksproxy or to root, and neither group
// nor others may write them. A folder that others may write but that is root's and has the sticky bit (such as /tmp)
// may stand above the file: in it no other user can rename or replace what is not theirs. Both the path as given and
// its real path are checked, so that a link in the path takes nothing out of the check. The file system and the user id
// come in as arguments, so that a test can give its own.

const GROUP_WRITE = 0o020;
const OTHER_WRITE = 0o002;
const STICKY = 0o1000;
// The errors of a path that is not there: the file is not an inventory yet, and loadInventory says so.
const MISSING = ['ENOENT', 'ENOTDIR'];

// The user id of this process, or null where there is none (Windows): no mode bits to check then.
export function ownUid(proc = process) {
  return typeof proc.getuid === 'function' ? proc.getuid() : null;
}

// The group id of this process, or null.
export function ownGid(proc = process) {
  return typeof proc.getgid === 'function' ? proc.getgid() : null;
}

// The lines of a text file as lists of the fields between colons, or null when it cannot be read. A line that starts with +
// or - (a compat entry that pulls in another source) makes the file null: it cannot tell who is in a group.
function colonLines(file, fsModule) {
  try {
    const lines = fsModule.readFileSync(file, 'utf8').split('\n');
    if (lines.some((line) => /^[+-]/.test(line))) return null;
    return lines.map((line) => line.split(':')).filter((fields) => fields.length >= 4);
  } catch {
    return null;
  }
}

// The places that /etc/nsswitch.conf reads users and groups from that ksproxy can see in /etc/passwd and /etc/group.
const LOCAL_SOURCES = ['files', 'compat', 'systemd'];

// Whether /etc/nsswitch.conf takes users and groups from the local files only. A source such as ldap or sssd could give
// another user the group, and is not in the files. A file that cannot be read, or a line that is not there, says no.
function localOnly(fsModule) {
  let text;
  try {
    text = fsModule.readFileSync('/etc/nsswitch.conf', 'utf8');
  } catch {
    return false;
  }
  return ['passwd', 'group'].every((database) => {
    const line = text.split('\n').find((one) => one.startsWith(`${database}:`));
    if (line === undefined) return false;
    const sources = line.slice(database.length + 1).split('#')[0].replace(/\[[^\]]*\]/g, ' ').split(/\s+/).filter(Boolean);
    return sources.every((source) => LOCAL_SOURCES.includes(source));
  });
}

const ID_RE = /^\d+$/;
const idOf = (field) => (ID_RE.test(field) ? Number(field) : null);

// Whether gid is a private group of the user uid, as Debian and Ubuntu give each user: /etc/group has that gid once, with
// the name of the user and no member but the user, and /etc/passwd has the user and no other user with it as the primary
// group; users and groups come from the local files only. A group that cannot be found, or a file that cannot be read, is
// not private. On macOS the group staff lists root, so it never is.
export function isPrivateGroup(uid, gid, fsModule) {
  const users = colonLines('/etc/passwd', fsModule);
  const groups = colonLines('/etc/group', fsModule);
  if (users === null || groups === null || gid === null || !localOnly(fsModule)) return false;
  const me = users.find((fields) => idOf(fields[2]) === uid);
  const named = groups.filter((fields) => idOf(fields[2]) === gid);
  if (me === undefined || named.length !== 1 || named[0][0] !== me[0]) return false;
  if (users.some((fields) => idOf(fields[3]) === gid && idOf(fields[2]) !== uid)) return false;
  return named[0][3].split(',').filter((member) => member !== '').every((member) => member === me[0]);
}

// Every folder above a path, and the path itself, first the path.
function prefixes(file) {
  const out = [];
  for (let at = file; !out.includes(at); at = path.dirname(at)) out.push(at);
  return out;
}

// A path as a shell takes it in a command that is shown to the owner: as it is, or in single quotes.
function shellWord(text) {
  return /^[\w@%+=:,./-]+$/.test(text) ? text : `'${text.replaceAll("'", "'\\''")}'`;
}

// Why a node is not safe, as texts, and the commands that fix it. isFile: the node is the inventory file itself, which
// has no sticky exemption.
function reasonsOf(st, uid, isFile, file, link, groupOk) {
  // groupOk is asked only for a group-writable node.
  const reasons = [];
  const fixes = [];
  const word = shellWord(file);
  if (st.uid !== uid && st.uid !== 0) {
    reasons.push(`owned by user ${st.uid}, not by you or root`);
    // As root, chown to root's own name would hand a folder of another user to root: run ksproxy as that user instead.
    if (uid !== 0) fixes.push(`sudo chown $(id -un) ${word}`);
  }
  if (link) return { reasons, fixes };
  // A sticky folder of root is a folder of the system: it is no fix to change its mode, even when it is used as the file.
  const system = st.isDirectory() && st.uid === 0 && (st.mode & STICKY) !== 0;
  const sticky = !isFile && system;
  const group = !sticky && (st.mode & GROUP_WRITE) !== 0 && !groupOk();
  const others = !sticky && (st.mode & OTHER_WRITE) !== 0;
  if (group || others) {
    reasons.push(`writable by ${group ? `its group${others ? ' and ' : ''}` : ''}${others ? 'others' : ''}`);
    if (!system) fixes.push(`${st.uid === uid ? '' : 'sudo '}chmod ${group && others ? 'go' : (group ? 'g' : 'o')}-w ${word}`);
  }
  return { reasons, fixes };
}

// The nearest folder above a path that is there, or the root.
function nearestFolder(file, fsModule) {
  let dir = path.dirname(file);
  for (;;) {
    try {
      fsModule.lstatSync(dir);
      return dir;
    } catch {
      // not there
    }
    const up = path.dirname(dir);
    if (up === dir) return dir;
    dir = up;
  }
}

// Checks inventory files. files: the paths of the files; a file that is not there is left out. Gives { problems, warn }:
// problems, one for each file or folder that fails, once whatever the number of files it stands above: { path, reasons,
// fixes }, the path as the first file that has it names it; warn, true when the user can change one of the files, that is
// when this user owns the file or a folder above it. warn is only meaningful with no problem: a file that others can
// change is refused, not warned about. missing: a file that is not there has its nearest folder checked (for files that the inventory names); fsModule: node:fs unless a test gives its own; uid and gid:
// the user id, null for no check.
export function inspectFiles(files, {
  fsModule = fs, uid = ownUid(), gid = ownGid(), missing = false,
} = {}) {
  const problems = new Map();
  let warn = false;
  if (uid === null) return { problems: [], warn };
  const seen = new Set();
  // A node of this user whose group is a private group of this user may be group-writable: no other user is in it.
  let privateGroup;
  const groupOk = (st) => {
    if (st.uid !== uid || st.gid !== gid) return false;
    privateGroup ??= isPrivateGroup(uid, gid, fsModule);
    return privateGroup;
  };
  // A node is told once, under the first name and the first reasons that were found for it.
  const refuse = (key, name, reasons, fixes) => problems.set(key, problems.get(key) ?? { path: name, reasons, fixes });
  for (const file of files) {
    let given = path.resolve(file);
    let real;
    let standsIn = false;
    try {
      real = fsModule.realpathSync(given);
    } catch (err) {
      if (!MISSING.includes(err.code)) {
        refuse(given, given, [`cannot be checked: ${err.code ?? err.message}`], []);
        continue;
      }
      if (!missing) continue;
      // A file that is not there yet can be made by whoever can write its folder: the nearest folder that is there is held
      // to the rule, with no sticky exemption, since a new name is not an entry that is protected.
      given = nearestFolder(given, fsModule);
      standsIn = true;
      try {
        real = fsModule.realpathSync(given);
      } catch (inner) {
        refuse(given, given, [`cannot be checked: ${inner.code ?? inner.message}`], []);
        continue;
      }
    }
    // The paths to walk: the path as given, its real path, and the target of every link met on the way, so that the folder
    // of a link in a chain of links is checked too. Each is walked up to the root.
    // Only the file itself (or the folder that stands in for it, or the target of a link that is the file) is checked strictly;
    // the target of a folder link met on the way is a folder above the file, as /private/tmp is for /tmp on macOS.
    const queue = [{ file: given, strict: true }, { file: real, strict: true }];
    for (let at = 0; at < queue.length; at += 1) {
      for (const [i, name] of prefixes(queue[at].file).entries()) {
        const strictNode = i === 0 && queue[at].strict;
        let st;
        try {
          st = fsModule.lstatSync(name);
        } catch (err) {
          refuse(name, name, [`cannot be checked: ${err.code ?? err.message}`], []);
          continue;
        }
        // A node that is checked strictly (the file, or the folder that stands in for it) is told apart from the same node
        // met as a folder above another file, where a sticky folder of root is fine.
        const key = `${st.dev}:${st.ino}`;
        if (seen.has(`${key}:${strictNode}`)) continue;
        seen.add(`${key}:${strictNode}`);
        // A link has no mode that counts, but its owner can point it elsewhere, and so can whoever can write its folder
        // (checked as a folder above). Its target is walked too.
        const link = st.isSymbolicLink();
        const { reasons, fixes } = reasonsOf(st, uid, strictNode, name, link, () => groupOk(st));
        if (reasons.length > 0 && standsIn && strictNode && at < 2) {
          // The folder is not the file: its mode is not ours to fix, so the advice is to name another file.
          refuse(key, name, [...reasons, 'the inventory names a file in it that is not there yet: name a file in a folder that only you can write'], []);
        } else if (reasons.length > 0) {
          refuse(key, name, reasons, fixes);
        }
        if (st.uid === uid) warn = true;
        if (link) {
          try {
            queue.push({ file: path.resolve(path.dirname(name), fsModule.readlinkSync(name)), strict: strictNode });
          } catch (err) {
            refuse(name, name, [`cannot be checked: ${err.code ?? err.message}`], []);
          }
        }
      }
    }
  }
  return { problems: [...problems.values()], warn };
}


// One file or folder that fails, with its reasons and its fix.
const refused = (what) => `${what} can be changed by other users, so it is not used`;

function describe({ path: name, reasons, fixes }) {
  return sanitizeForTerminal(`${name}: ${reasons.join('; ')}${fixes.length === 0 ? '' : `; fix: ${fixes.join('; ')}`}`);
}

// The lines of a refusal: one that says what is wrong, then one for each file or folder.
export function refusalLines(problems, what = 'the inventory') {
  return [`${refused(what)}:`, ...problems.map((problem) => `  ${describe(problem)}`)];
}

// The refusal as one line, for a line of doctor.
export function refusalText(problems, what = 'the inventory') {
  return `${refused(what)}: ${problems.map(describe).join(' | ')}`;
}

// The one line of a start that the user can change the inventory of.
export const CAN_CHANGE = 'you can change the inventory, so an agent that runs as you could change the rules before your next start; see Inventory permissions in the README';

// The inventory files of projects (null is the default inventory), for env.
export function filesOf(projects, env) {
  return projects.map((project) => inventoryPath(withProject(env, project)));
}

// The check for projects of env: { refusal, warn }, refusal a list of lines, or null when every file is fine. With a
// refusal there is no warn.
export function checkAccess(projects, env, options) {
  const { problems, warn } = inspectFiles(filesOf(projects, env), options);
  return problems.length > 0 ? { refusal: refusalLines(problems), problems, warn: false } : { refusal: null, problems, warn };
}

// The errors of a write that the user may not make.
const NOT_ALLOWED = ['EACCES', 'EPERM', 'EROFS'];

// The folder that holds a file to write, or the nearest folder above it that is there, and its owner (null when none can
// be read).
function blockingFolder(file, fsModule) {
  let dir = path.dirname(file);
  for (;;) {
    try {
      return { dir, uid: fsModule.statSync(dir).uid };
    } catch {
      // not there: the folder above it is the one that refused
    }
    const up = path.dirname(dir);
    if (up === dir) return { dir, uid: null };
    dir = up;
  }
}

// What to tell the owner when a write of an inventory file failed with err: a text for a refused write, null for any
// other error. A folder that root owns is said to need sudo; the text never advises to run ksproxy with sudo, since its
// home folder would be the one of root.
export function unwritableText(file, err, fsModule = fs) {
  if (!NOT_ALLOWED.includes(err.code)) return null;
  const { dir, uid } = blockingFolder(file, fsModule);
  if (uid === 0) {
    return `cannot write ${file}: ${dir} is owned by root and you cannot write there, so it needs sudo to change (not sudo ksproxy: its home folder would be the one of root); see Inventory permissions in the README`;
  }
  return `cannot write ${file}: no permission to write in ${dir} (${err.code})`;
}

// The files that inventories name and that ksproxy trusts or hands to ssh: the extra CA files (a CA there makes every TLS
// target trust it) and the known hosts files of the options of ssh targets, of the tunnels of kubernetes targets and of
// the routes of service targets and port forwards. Not the key files of ssh, which ssh checks itself, and not kubeconfigs,
// sqlite files or programs.
export function namedFiles(inventories) {
  // /dev/null is the usual value that switches known hosts off: no one can change what it holds.
  return [...new Set(inventories.flatMap((inventory) => [
    ...inventory.extraCaFiles.map((entry) => entry.path),
    ...inventory.ssh.flatMap((target) => knownHostsFiles(target.options)),
    ...inventory.kubernetes.flatMap((target) => knownHostsFiles(target.tunnel?.options)),
    ...routeKnownHosts(inventory),
  ]))].filter((file) => file !== '/dev/null');
}

// The check of namedFiles(inventories): { refusal, problems }, refusal a list of lines or null. There is no warn.
export function checkNamed(inventories, options) {
  const { problems } = inspectFiles(namedFiles(inventories), { ...options, missing: true });
  return { refusal: problems.length > 0 ? refusalLines(problems, 'a file that the inventory names') : null, problems };
}
