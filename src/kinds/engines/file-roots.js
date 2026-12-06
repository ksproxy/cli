import fs from 'node:fs';
import path from 'node:path';
import { localFolderProblem, looksSecret } from '../local/folder.js';

// The real path of p as the kernel sees it, or null when it cannot be found. p is used as it is: no ".." is folded
// before a link is followed.
function realOrNull(p) {
  try {
    return fs.realpathSync.native(p);
  } catch {
    return null;
  }
}

// True when the real path real is the real folder root or lies under it.
function holds(root, real) {
  return real === root || real.startsWith(root.endsWith(path.sep) ? root : root + path.sep);
}

const PSEUDO_ROOTS = ['/proc', '/dev', '/sys'];

// The most links the kernel follows while it resolves one path.
const MAX_HOPS = 40;

// The most lstat calls of one walk. Each one makes the kernel walk the whole path so far, so links that send the walk
// over long stretches again would otherwise cost the square of the length of the path.
const MAX_STEPS = 4096;

// True when p is /proc, /dev or /sys, or lies under one of them.
function inPseudoFs(p) {
  return PSEUDO_ROOTS.some((root) => p === root || p.startsWith(`${root}/`));
}

// Walks given part by part, following each link one hop at a time as the kernel does. Gives { pseudo: true } when the
// walk stands in or steps to /proc, /dev or /sys, or meets a link whose target text lies under one of them: there one
// path can mean one file to ksproxy and another to the program that opens it, such as /proc/self/fd/N. Gives
// { pseudo: false, places: null } when the walk fails first (a part that does not exist, a name under a file, a link
// loop, more than 40 links, more than 4,096 lstat calls): the path is then not found. Else { pseudo: false, places },
// with each part of given and the real place the walk stands in after it, so a part that is not a link costs one lstat.
function walkPath(given) {
  const places = [];
  let current = '/';
  let folder = true;
  let hops = 0;
  let steps = 0;
  for (const written of given.split('/')) {
    const pending = [written];
    while (pending.length > 0) {
      const part = pending.pop();
      if (!folder) return { pseudo: false, places: null };
      if (part === '' || part === '.') continue;
      const next = part === '..' ? path.dirname(current) : path.join(current, part);
      if (inPseudoFs(next)) return { pseudo: true };
      steps += 1;
      if (steps > MAX_STEPS) return { pseudo: false, places: null };
      let link;
      try {
        const stat = fs.lstatSync(next);
        if (!stat.isSymbolicLink()) {
          current = next;
          folder = stat.isDirectory();
          continue;
        }
        link = fs.readlinkSync(next);
      } catch {
        return { pseudo: false, places: null };
      }
      hops += 1;
      if (hops > MAX_HOPS) return { pseudo: false, places: null };
      if (inPseudoFs(path.resolve(current, link))) return { pseudo: true };
      if (path.isAbsolute(link)) current = '/';
      pending.push(...link.split('/').reverse());
    }
    places.push({ part: written, place: current });
  }
  return { pseudo: false, places };
}

// True when given is an absolute path and none of its parts is exactly "..".
function plainAbsolute(given) {
  return path.isAbsolute(given) && !given.split('/').includes('..');
}

// The kind of the real path: 'file', 'folder', or null for anything else, or when statSync throws.
function kindOf(real, statSync) {
  try {
    const stat = statSync(real);
    if (stat.isFile()) return 'file';
    return stat.isDirectory() ? 'folder' : null;
  } catch {
    return null;
  }
}

// The entries directly in the folder, with their types, or null when it cannot be listed.
function entriesOf(real, readdirSync) {
  try {
    return readdirSync(real, { withFileTypes: true });
  } catch {
    return null;
  }
}

// The parts of the path as given that lie below the root: a part counts when the real place the walk stands in after
// it lies strictly below the real root. "." and empty parts are skipped.
function givenPartsBelow(places, rootReal) {
  return places.filter(({ part, place }) => part !== '' && part !== '.' && place !== rootReal && holds(rootReal, place))
    .map(({ part }) => part);
}

// The first name that looksSecret, of the parts of the real path below the root, then of the parts of the path as
// given below the root; null when there is none.
function secretPart(real, rootReal, places) {
  const below = path.relative(rootReal, real).split(path.sep).filter((part) => part !== '');
  return [...below, ...givenPartsBelow(places, rootReal)].find((name) => looksSecret(name)) ?? null;
}

// Why `given` may not be read through the file roots of a target, as { reason, short }, or null when it may.
// label is the flag as the user wrote its name. given must be absolute, without a ".." part, may not pass through
// /proc, /dev or /sys, and is resolved as the kernel resolves it. A root holds what its real path holds, and it may be
// used only when the folder rule of a local target (localFolderProblem) finds nothing wrong with it; a root that cannot
// be resolved holds nothing. Below the deepest usable root that holds the path, no part of the real path or of the
// path as given, and no regular file directly in a folder that is named, may look like a file that holds secrets
// (looksSecret). Nothing of a file's content is read here.
export function fileRootsRefusal(label, given, roots, {
  protectedList, protectedProblem = false, env = process.env, platform = process.platform, statSync = fs.statSync,
  readdirSync = fs.readdirSync,
} = {}) {
  if (!Array.isArray(roots) || roots.length === 0) {
    return { reason: `${label} is refused because this target has no fileRoots configured`, short: 'no fileRoots' };
  }
  if (protectedProblem === true || !Array.isArray(protectedList)) {
    return {
      reason: `${label} is refused: the files that ksproxy protects could not be worked out`,
      short: `${label}: protection unknown`,
    };
  }
  if (!plainAbsolute(given)) {
    return { reason: `${label} needs an absolute path without a ".." part`, short: `${label}: not an absolute path` };
  }
  const walked = walkPath(given);
  if (walked.pseudo) return { reason: `${label} path may not pass through /proc, /dev or /sys`, short: `${label}: /proc, /dev or /sys` };
  // The walk and the kernel agree on what exists; should they not (a change in between), the path is not found.
  const real = walked.places === null ? null : realOrNull(given);
  if (real === null) return { reason: `${label} path does not exist: ${given}`, short: `${label}: not found` };
  const holding = roots.map((root) => ({ root, real: realOrNull(root) }))
    .filter((entry) => entry.real !== null && holds(entry.real, real));
  if (holding.length === 0) {
    return { reason: `${label} path is outside the configured fileRoots`, short: `${label}: outside fileRoots` };
  }
  const problems = holding.map((entry) => localFolderProblem(entry.root, env, protectedList, platform));
  // Of the usable roots that hold the path, the deepest counts, so that the order of the roots changes nothing.
  const usable = holding.filter((entry, i) => problems[i] === null)
    .reduce((deepest, entry) => (deepest === undefined || entry.real.length > deepest.real.length ? entry : deepest), undefined);
  if (usable === undefined) {
    return {
      reason: `${label} is refused: the fileRoots folder that holds this path cannot be used: ${problems[0]}`,
      short: `${label}: unusable fileRoots`,
    };
  }
  const secret = (name) => ({
    reason: `${label} is refused: ${name} looks like a file that holds secrets`,
    short: `${label}: secret-looking name`,
  });
  const named = secretPart(real, usable.real, walked.places);
  if (named !== null) return secret(named);
  const neither = {
    reason: `${label} must name a file or a folder inside the configured fileRoots`,
    short: `${label}: not a file or folder`,
  };
  const kind = kindOf(real, statSync);
  if (kind === null) return neither;
  if (kind === 'file') return null;
  const entries = entriesOf(real, readdirSync);
  if (entries === null) return neither;
  if (entries.some((entry) => entry.isSymbolicLink())) {
    return {
      reason: `${label} is refused: the folder has a symbolic link directly in it`,
      short: `${label}: link in folder`,
    };
  }
  const inside = entries.filter((entry) => entry.isFile()).map((entry) => entry.name).sort()
    .find((name) => looksSecret(name));
  return inside === undefined ? null : secret(inside);
}
