import fs from 'node:fs';
import path from 'node:path';
import { sanitizeForTerminal } from './audit.js';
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
function reasonsOf(st, uid, isFile, file, link = false) {
  const reasons = [];
  const fixes = [];
  const word = shellWord(file);
  if (st.uid !== uid && st.uid !== 0) {
    reasons.push(`owned by user ${st.uid}, not by you or root`);
    // As root, chown to root's own name would hand a folder of another user to root: run ksproxy as that user instead.
    if (uid !== 0) fixes.push(`sudo chown $(id -un) ${word}`);
  }
  if (link) return { reasons, fixes };
  const sticky = !isFile && st.isDirectory() && st.uid === 0 && (st.mode & STICKY) !== 0;
  const group = !sticky && (st.mode & GROUP_WRITE) !== 0;
  const others = !sticky && (st.mode & OTHER_WRITE) !== 0;
  if (group || others) {
    reasons.push(`writable by ${group ? `its group${others ? ' and ' : ''}` : ''}${others ? 'others' : ''}`);
    fixes.push(`${st.uid === uid ? '' : 'sudo '}chmod go-w ${word}`);
  }
  return { reasons, fixes };
}

// Checks inventory files. files: the paths of the files; a file that is not there is left out. Gives { problems, warn }:
// problems, one for each file or folder that fails, once whatever the number of files it stands above: { path, reasons,
// fixes }, the path as the first file that has it names it; warn, true when the user can change one of the files, that is
// when this user owns the file or a folder above it. warn is only meaningful with no problem: a file that others can
// change is refused, not warned about. fsModule: lstatSync and realpathSync of node:fs unless a test gives its own; uid:
// the user id, null for no check.
export function inspectFiles(files, { fsModule = fs, uid = ownUid() } = {}) {
  const problems = new Map();
  let warn = false;
  if (uid === null) return { problems: [], warn };
  const seen = new Set();
  const refuse = (key, name, reasons, fixes) => problems.set(key, { path: name, reasons, fixes });
  for (const file of files) {
    const given = path.resolve(file);
    let real;
    try {
      real = fsModule.realpathSync(given);
    } catch (err) {
      if (!MISSING.includes(err.code)) refuse(given, given, [`cannot be checked: ${err.code ?? err.message}`], []);
      continue;
    }
    // The paths to walk: the path as given, its real path, and the target of every link met on the way, so that the folder
    // of a link in a chain of links is checked too. Each is walked up to the root.
    const queue = [given, real];
    for (let at = 0; at < queue.length; at += 1) {
      for (const [i, name] of prefixes(queue[at]).entries()) {
        let st;
        try {
          st = fsModule.lstatSync(name);
        } catch (err) {
          refuse(name, name, [`cannot be checked: ${err.code ?? err.message}`], []);
          continue;
        }
        const key = `${st.dev}:${st.ino}`;
        if (seen.has(key)) continue;
        seen.add(key);
        // A link has no mode that counts, but its owner can point it elsewhere, and so can whoever can write its folder
        // (checked as a folder above). Its target is walked too.
        const link = st.isSymbolicLink();
        const { reasons, fixes } = reasonsOf(st, uid, i === 0, name, link);
        if (reasons.length > 0) refuse(key, name, reasons, fixes);
        if (st.uid === uid) warn = true;
        if (link) {
          try {
            queue.push(path.resolve(path.dirname(name), fsModule.readlinkSync(name)));
          } catch (err) {
            refuse(name, name, [`cannot be checked: ${err.code ?? err.message}`], []);
          }
        }
      }
    }
  }
  return { problems: [...problems.values()], warn };
}

const REFUSED = 'the inventory can be changed by other users, so it is not used';

// One file or folder that fails, with its reasons and its fix.
function describe({ path: name, reasons, fixes }) {
  return sanitizeForTerminal(`${name}: ${reasons.join('; ')}${fixes.length === 0 ? '' : `; fix: ${fixes.join('; ')}`}`);
}

// The lines of a refusal: one that says what is wrong, then one for each file or folder.
export function refusalLines(problems) {
  return [`${REFUSED}:`, ...problems.map((problem) => `  ${describe(problem)}`)];
}

// The refusal as one line, for a line of doctor.
export function refusalText(problems) {
  return `${REFUSED}: ${problems.map(describe).join(' | ')}`;
}

// The one line of a start that the user can change the inventory of.
export const CAN_CHANGE = 'you can change the inventory, so an agent that runs as you could change the rules before your next start; see SECURITY.md, Inventory permissions';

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
    return `cannot write ${file}: ${dir} is owned by root and you cannot write there, so it needs sudo to change (not sudo ksproxy: its home folder would be the one of root); see SECURITY.md, Inventory permissions`;
  }
  return `cannot write ${file}: no permission to write in ${dir} (${err.code})`;
}
