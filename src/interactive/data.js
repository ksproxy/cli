import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { PORT_KIND, rotatedLogs } from '../audit.js';
import { NAME_RE, isObject } from '../checks.js';
import { loadInventory, tunnelRoute } from '../inventory.js';
import { KINDS, kindByKey } from '../kinds/index.js';
import { routeAsks } from '../kinds/kubernetes/routes.js';
import { MAX_JSON_DEPTH, tooDeep } from '../kinds/shared.js';
import { isCall, lineSubjects } from '../log-read.js';
import {
  auditLogPath, controlSocketPath, initCommand, inventoryPath, sessionDir, withProject,
} from '../paths.js';
import { forwardOfTarget, forwardsOf } from '../portforward.js';
import { projectNames } from '../projects.js';
import { placesOfForms, rawItems } from '../raw-inventory.js';
import { SESSION_FILE, pidAlive } from '../session.js';
import { startFollower } from '../log-follow.js';
import { clip } from '../text.js';
import { readLimitedFile } from '../trust.js';

// The data of the interactive screen: what it shows, never text. No function here starts a program: whether a
// process lives is asked with signal 0 (pidAlive), never with ps or ssh, and the control socket of a start is asked
// without a request that does anything. Every value of a file is untrusted: the views clean each text before it is
// shown.
//
// readProjects(env, last) gives { projects, problem }; the caller asks again every 2 seconds.
//   problem   null, or the text of a projects folder that cannot be read (inventory.json is still read)
//   projects  one Project for inventory.json (name null, the default) when it exists, then one for each
//             projects/NAME.json, in name order:
//     { name, file, logFile, stamp, error, targets, ports }
//     name      the project, null for the default
//     file      its inventory file; logFile, the logs/audit.log of its state folder
//     stamp     what stat said of the file (device, inode, size, times), or null when stat failed
//     error     null, or the text that ksproxy list prints for the file, after "project NAME: "
//     targets   Target[], in the order of the kinds, then of the file:
//       { kind, name, target, raw, tunnel, forward }
//       kind      the key of its kind, such as ssh or kubernetes
//       name      its name; for a raw entry the name clipped to 64, or null when it is no text
//       target    the target as validateInventory gave it, or null when the file is not valid
//       raw       null, or the entry as the file has it when the file is JSON but not a valid inventory (at most
//                 MAX_TARGETS of them; error then says why the file is not valid)
//       tunnel    whether the target opens through a first server, that of a portforward too; false for a route through
//                 a cluster, which no start waits for before it opens the target, and for a raw entry. Never where the
//                 tunnel leads
//       forward   the name of the portforward entry that the target uses, or null; not there for a raw entry
//     ports     the names of the ports of the owner (the portforward entries with a localPort), which are no targets:
//               only for the columns of the log; none for a file that is not valid
//   With last, the result of the call before, a file whose stamp did not change keeps its Project object, and when
//   nothing changed last itself is given: the caller compares with ===.
//
// sessionView(env, project, { here, last, waitMs, askOnce }) gives a promise of a View; the caller asks every 2 seconds.
//   project   a Project of readProjects
//   here      the Set of the names of the projects that run in this screen
//   last      the View of the call before for this project: then only what is new in the log is read
//   waitMs    how long the control socket may take to answer, CONTROL_WAIT_MS
//   askOnce   true: the control socket is asked again only when the session file changed since last; while it did
//             not, the answer of last counts. The socket takes 8 connections, and agents need them
//   tally     a tally of newLogTally that the caller feeds with feedLogTally from every line of the log, in order:
//             then the log is not read here
//   { project, word, pid, startedAt, targets, moreTargets, calls, lastCall }
//     project   its name; word, one of WORDS
//     pid, startedAt   of the session file while the session runs, else null (startedAt clipped to 64)
//     targets   TargetView[] while the session runs, else none; at most MAX_TARGETS, and moreTargets says how many
//               more the file has:
//       { kind, name, state, otherRules }
//       state     up, down, connecting or skipped: the word only, never a reason, which can name a host, a port or a
//                 file; the DOWN and SKIPPED lines of the log have it
//       otherRules  true when the running session has other allow or block rules than the file: also when the file
//                   no longer has that target or is not valid; false for a skipped target, which runs no rules
//     calls     the calls since the last session_start of the log, each once; lastCall, the ts of the last, or null
//
// followLogs(projects, onEntry, { intervalMs, onError }) reads the log of each Project once, then follows it every 0.5
// seconds. It gives { of(name), all(), add(project), stop() }:
//   of        a copy of the Items kept for one project, its last KEPT_ENTRIES
//   all       the Items of every project, by time
//   add       follows one more Project; stop ends every follower, and nothing is followed, kept or given after it
//   Item: { project, entry, time }: the project's name, the entry as the log has it, and its time in ms (the time of
//   the Item before it when the entry has none). onEntry gets each Item that comes after the first read. An error that
//   onEntry throws goes to onError; without one it is thrown again outside the follower, as an uncaught error.
//
// Of a log file at most the last MAX_READ_BYTES are read at a time; the lines before them are left out.

// The most targets kept of one session file, and of one inventory file that is not valid.
export const MAX_TARGETS = 1000;
// The entries of the log kept for each project.
export const KEPT_ENTRIES = 2000;
// How long the control socket may take to answer, and how often a log is read again, in ms.
export const CONTROL_WAIT_MS = 1000;
export const FOLLOW_MS = 500;
// The most bytes read of one log file at a time: rotation keeps a log at 5 MiB.
export const MAX_READ_BYTES = 8 * 1024 * 1024;
// The words of a session.
export const WORDS = Object.freeze({
  here: 'running here',
  elsewhere: 'running elsewhere',
  noRequests: 'running, takes no requests',
  closing: 'closing',
  opening: 'opening elsewhere',
  stopped: 'stopped',
});

const MAX_NAME = 64;
// The events that tell how a start goes: OPENING, READY, CLOSING and CLOSED.
const MARKERS = new Set(['target_opening', 'session_start', 'session_closing', 'session_end']);
// The state a line of a target gives it.
export const LINE_STATES = new Map([
  ['target_down', 'down'], ['target_recovered', 'up'], ['target_up', 'up'], ['target_skipped', 'skipped'],
  ['target_reconnect', 'connecting'],
]);
const CONNECTING = Object.freeze({ state: 'connecting' });
// The rules of a record too deep to be made into text: never the same as the rules of a valid file.
const TOO_DEEP = 'too deep';
// Opened without waiting: a named pipe that no program writes never blocks.
const OPEN_FLAGS = fs.constants.O_RDONLY | fs.constants.O_NONBLOCK;
// The inventory of each valid Project, for inventoryOf.
const INVENTORIES = new WeakMap();
// What each View read, for the next call. Weak, so that a View that the caller dropped takes it along.
const CACHES = new WeakMap();

// What stat says of a file, as one text: its device, inode, size and the times of its last change.
const stampOf = (st) => `${st.dev}:${st.ino}:${st.size}:${st.mtimeMs}:${st.ctimeMs}`;

function statOf(file) {
  try {
    return fs.statSync(file);
  } catch {
    return null;
  }
}

// The entries of a file that is JSON but no valid inventory, as they are: the objects of the lists of each kind, at the
// top level and under "targets" (rawItems with placesOfForms), at most MAX_TARGETS; of a list that stands twice, the last
// one. None when the file cannot be read or is not JSON.
function rawTargets(file) {
  let raw;
  try {
    raw = JSON.parse(readLimitedFile(file).toString('utf8'));
  } catch {
    return [];
  }
  const nameOf = (entry) => (typeof entry.name === 'string' ? clip(entry.name, MAX_NAME) : null);
  return KINDS.flatMap((kind) => rawItems(raw, kind.key, placesOfForms).slice(0, MAX_TARGETS).filter(isObject).map((entry) => ({
    kind: kind.key, name: nameOf(entry), target: null, raw: entry, tunnel: false,
  }))).slice(0, MAX_TARGETS);
}

// The entry of a valid Target as the file has it, by Target: never part of the Target, as the validated inventory is not
// (inventoryOf), so that nothing that shows a Target whole can show it. Only jsonOf of src/interactive/fields.js reads it.
const WRITTEN = new WeakMap();
const writtenKey = (kind, name) => `${kind}\u0000${name}`;
// The entry of a Target as the file has it, or null when it is not known (a raw entry has it as raw).
export const writtenOf = (item) => WRITTEN.get(item) ?? null;

// One Project: previous, the Project of the same name of the last result, when the stamp of its file is the same.
function readProject(env, name, previous) {
  const own = withProject(env, name);
  const file = inventoryPath(own);
  const st = statOf(file);
  const stamp = st === null ? null : stampOf(st);
  if (stamp !== null && previous !== undefined && previous.stamp === stamp) return previous;
  const base = {
    name, file, logFile: auditLogPath(own), stamp,
  };
  let inventory;
  try {
    inventory = loadInventory(file, initCommand(own));
  } catch (err) {
    return {
      ...base, error: err.message, targets: rawTargets(file), ports: [],
    };
  }
  // The file is read once more for the entries as they are written (for the JSON view of the web page); an entry that is
  // not found there, as when the file changed in between, is none, and the page falls back to the validated target.
  const entries = new Map(rawTargets(file).map((one) => [writtenKey(one.kind, one.name), one.raw]));
  const targets = KINDS.flatMap((kind) => inventory[kind.key].map((target) => {
    const route = tunnelRoute(inventory, kind.key, target.name);
    const item = {
      kind: kind.key,
      name: target.name,
      target,
      raw: null,
      tunnel: route !== null && routeAsks(route),
      forward: forwardOfTarget(inventory, kind.key, target.name),
    };
    WRITTEN.set(item, entries.get(writtenKey(kind.key, target.name)));
    return item;
  }));
  const ports = forwardsOf(inventory).filter((forward) => forward.localPort !== null).map((forward) => forward.name);
  const project = {
    ...base, error: null, targets, ports,
  };
  INVENTORIES.set(project, inventory);
  return project;
}

// The valid inventory that a Project was made of, or null for one whose file is not valid: never part of the Project,
// so that nothing that shows a Project whole can show it. The web page reads the port forwards of it.
export const inventoryOf = (project) => INVENTORIES.get(project) ?? null;

export function readProjects(env, last = null) {
  const { names, problem } = projectNames(env);
  const before = new Map(last === null ? [] : last.projects.map((project) => [project.name, project]));
  const projects = names.map((name) => readProject(env, name, before.get(name)));
  const same = last !== null && last.problem === problem && last.projects.length === projects.length
    && projects.every((project, i) => project === last.projects[i]);
  return same ? last : { projects, problem };
}

// The entries of the lines of a file that end in a newline, from the byte from up to the size that fstat gives:
// { dev, ino, size, end, cut, entries }, end the byte after the last whole line. An entry is a line that is a JSON
// object. At most the last MAX_READ_BYTES are read: cut says that bytes after from were left out, and the line that
// the cut falls in is left out too. null when the file cannot be opened, is no regular file or cannot be read; it is
// opened without waiting, so a pipe never blocks.
function readLines(file, from) {
  let fd;
  try {
    fd = fs.openSync(file, OPEN_FLAGS);
  } catch {
    return null;
  }
  try {
    const st = fs.fstatSync(fd);
    if (!st.isFile()) return null;
    const start = Math.max(from, st.size - MAX_READ_BYTES);
    const buffer = Buffer.alloc(Math.max(0, st.size - start));
    const read = buffer.subarray(0, fs.readSync(fd, buffer, 0, buffer.length, start));
    const cut = start > from;
    const first = cut ? read.indexOf(10) + 1 : 0;
    const whole = read.lastIndexOf(10) + 1;
    const entries = [];
    for (const line of read.subarray(first, whole).toString('utf8').split('\n')) {
      try {
        const entry = JSON.parse(line);
        if (isObject(entry)) entries.push(entry);
      } catch {
        // an empty line, or no entry
      }
    }
    return {
      dev: st.dev, ino: st.ino, size: st.size, end: start + whole, cut, entries,
    };
  } catch {
    // an error of the system while the file is read: as a file that cannot be opened
  } finally {
    fs.closeSync(fd);
  }
  return null;
}

// Whether two reads, or a read and a stat, are of the same file: the same device and inode.
const sameFile = (a, b) => a !== null && b !== null && a.dev === b.dev && a.ino === b.ino;

// The time of an entry in ms: its ts when that is a text, else NaN, as for a ts that is no time.
const timeOf = (entry) => (typeof entry.ts === 'string' ? Date.parse(entry.ts) : Number.NaN);

// What the log says since its last session_start: marker, the last of OPENING, READY, CLOSING and CLOSED; pid, the
// pid of that session_start, null after CLOSED; the calls and the ts of the last; for each target, by KIND LABEL:NAME,
// what its lines say (see targetLine); and attempt, the targets of the last run of OPENING lines (see attemptLine).
const freshTally = () => ({
  marker: null, pid: null, calls: 0, lastCall: null, targets: new Map(), attempt: new Map(),
});

// The lines of a target: last, the state of its last line; reconnectAt, the time of its last target_reconnect or null;
// after, the state of its last line after that reconnect, or null. Each line sets a new object, so that a copy of the
// map is enough to keep a tally as it was.
function targetLine(tally, entry, state) {
  const key = `${entry.kind}:${entry.target}`;
  const seen = { state };
  if (entry.event === 'target_reconnect') {
    tally.targets.set(key, { last: seen, reconnectAt: timeOf(entry), after: null });
    return;
  }
  const reconnectAt = tally.targets.get(key)?.reconnectAt ?? null;
  tally.targets.set(key, { last: seen, reconnectAt, after: reconnectAt === null ? null : seen });
}

// The targets of a start that opens, by KIND LABEL:NAME: opening from its OPENING line, then skipped after its SKIPPED
// line, or opened after any other line about it (UP, a WARN). A start opens its targets one after the other, each
// once, and writes the end of one before the OPENING of the next. So an OPENING begins a new attempt, the start of
// another process, when it comes after READY, CLOSING, CLOSED or none, for a target that the attempt has already, or
// while a target of the attempt has no end, as one of a start that was killed. Such an OPENING also clears pid, unless
// it is the OPENING of a reconnect, whose target's last line is its target_reconnect: the READY before it was of a
// session that was killed.
function attemptLine(tally, entry, key) {
  if (entry.event !== 'target_opening') {
    if (tally.attempt.has(key)) tally.attempt.set(key, entry.event === 'target_skipped' ? 'skipped' : 'opened');
    return;
  }
  const fresh = tally.marker !== 'target_opening' || tally.attempt.has(key)
    || [...tally.attempt.values()].includes('opening');
  if (fresh) {
    tally.attempt = new Map();
    if (tally.targets.get(key)?.last.state !== 'connecting') tally.pid = null;
  }
  tally.attempt.set(key, 'opening');
}

// Whether the start of the last OPENING lines ended without READY: every target it opened was SKIPPED. start then says
// nothing could be opened, and writes no CLOSING and no CLOSED.
const attemptEnded = (tally) => tally.attempt.size > 0 && [...tally.attempt.values()].every((state) => state === 'skipped');

// Whether a start whose targets were all SKIPPED so far may still open a target with a tunnel: before the first of
// them it connects to the first servers of the tunnels, which can wait long, such as at a passphrase, and writes no
// line. So when no target of the attempt has a tunnel and the inventory file has one, or is not valid and may have had
// one when the start read it. Not once the attempt has a port of the owner: those open after every target, each right
// after the one before it, with a line of its own before it connects.
function mayTunnelLater(tally, project) {
  if ([...tally.attempt.keys()].some((key) => key.startsWith(`${PORT_KIND}:`))) return false;
  const tunnelled = project.targets.filter((t) => t.tunnel).map((t) => `${kindByKey(t.kind).label}:${t.name}`);
  if (project.error === null && tunnelled.length === 0) return false;
  return !tunnelled.some((key) => tally.attempt.has(key));
}

// One entry of the log into the tally: a session_start begins it again. The web page keeps a tally of its own with
// newLogTally and feedLogTally, from the lines that it reads anyway, and gives it to sessionView.
function feed(tally, entry) {
  const { event } = entry;
  if (event === 'session_start') Object.assign(tally, freshTally(), { pid: entry.pid });
  const about = typeof entry.kind === 'string' && typeof entry.target === 'string';
  if (about) attemptLine(tally, entry, `${entry.kind}:${entry.target}`);
  if (MARKERS.has(event)) tally.marker = event;
  if (event === 'session_end') tally.pid = null;
  if (isCall(entry)) {
    tally.calls += 1;
    tally.lastCall = typeof entry.ts === 'string' ? clip(entry.ts, MAX_NAME) : null;
  }
  const state = LINE_STATES.get(event);
  if (state !== undefined && about) targetLine(tally, entry, state);
}

export const newLogTally = freshTally;
export const feedLogTally = feed;

// The entries of the current log file, then those of each older file, newest first, put before them while enough
// gives false for the entries so far: { current, entries }, current what readLines gave for the current file. A file
// that was cut ends it, as the lines before it are not all there; an older file that is the current one under its new
// name, renamed after the current file was read, is not read twice.
function readBack(file, enough) {
  const current = readLines(file, 0);
  const dir = path.dirname(file);
  let entries = current === null ? [] : current.entries;
  let cut = current !== null && current.cut;
  for (const name of rotatedLogs(dir)) {
    if (cut || enough(entries)) break;
    const older = readLines(path.join(dir, name), 0);
    if (older === null || sameFile(older, current)) continue;
    entries = [...older.entries, ...entries];
    ({ cut } = older);
  }
  return { current, entries };
}

// The whole log again, back to the file that holds the last session_start, or all of it when none does.
// { dev, ino, offset, tally }: the current file and the byte after its last whole line, dev and ino null without one.
function fullScan(file) {
  const { current, entries } = readBack(file, (read) => read.some((entry) => entry.event === 'session_start'));
  const tally = freshTally();
  for (const entry of entries) feed(tally, entry);
  if (current === null) {
    return {
      dev: null, ino: null, offset: 0, tally,
    };
  }
  return {
    dev: current.dev, ino: current.ino, offset: current.end, tally,
  };
}

// The tally of the log: previous, what the last View read, goes on with the lines that came after it while the
// current file is the same one and did not get shorter; with no file then and none now, it stays. Anything else, a
// renamed, new, cut or missing file, is read whole again. previous is never changed: a View asked twice with the same
// last counts nothing twice.
function scanLog(file, previous) {
  if (previous === null) return fullScan(file);
  const more = readLines(file, previous.offset);
  if (more === null && previous.ino === null) return previous;
  if (more !== null && more.dev === previous.dev && more.ino === previous.ino && more.size >= previous.offset) {
    const tally = {
      ...previous.tally, targets: new Map(previous.tally.targets), attempt: new Map(previous.tally.attempt),
    };
    for (const entry of more.entries) feed(tally, entry);
    return {
      dev: more.dev, ino: more.ino, offset: more.end, tally,
    };
  }
  return fullScan(file);
}

// The allow and block rules of a target or a record, as one text: a missing or empty block list is none. Rules more
// than MAX_JSON_DEPTH levels deep, which no valid file has, are TOO_DEEP: JSON.stringify would overflow the stack.
function rulesOf(target) {
  const rules = [target.allow ?? null, Array.isArray(target.block) && target.block.length > 0 ? target.block : null];
  return tooDeep(rules, MAX_JSON_DEPTH) ? TOO_DEEP : JSON.stringify(rules);
}

// The state of a record of the file: up and connecting as they are, any other value is down (such as auth or fail
// of a cluster that did not answer at its open).
const fileState = (value) => (value === 'up' || value === 'connecting' ? value : 'down');

// A record that can be shown: an object of a known kind with a name that passes NAME_RE.
const goodRecord = (record) => isObject(record) && kindByKey(record.kind) !== undefined
  && typeof record.name === 'string' && NAME_RE.test(record.name);

// What the file says of one target: key, by the label of its kind as the log names it; its state, never the reason of
// a record; rules, the text of rulesOf, or null for a selected target without a record, which is skipped.
function subjectOf(item) {
  const { kind, name } = item.target ?? item.skipped;
  const key = `${kindByKey(kind).label}:${name}`;
  if (item.target === undefined) {
    return {
      key, kind, name, state: 'skipped', rules: null,
    };
  }
  const { target: record } = item;
  return {
    key,
    kind,
    name,
    state: fileState(record.state),
    rules: rulesOf(record),
  };
}

// The targets of a session file in the order of status: lineSubjects of src/log-read.js, given only the records that
// goodRecord keeps, as values of the file are never trusted. At most MAX_TARGETS, and more, the number of the others.
function subjectsOf(session) {
  const targets = Array.isArray(session.targets) ? session.targets.filter(goodRecord) : [];
  const all = lineSubjects({ selected: session.selected, targets });
  return { list: all.slice(0, MAX_TARGETS).map(subjectOf), more: Math.max(0, all.length - MAX_TARGETS) };
}

// The session file, read again only when its stamp changed: { stamp, mtimeMs, pid, startedAt, subjects }. null when it
// is missing, no regular file, larger than 4 MiB, not JSON or not an object.
function sessionFile(own, previous) {
  const file = path.join(sessionDir(own), SESSION_FILE);
  const st = statOf(file);
  if (st === null || !st.isFile()) return null;
  const stamp = stampOf(st);
  if (previous !== null && previous.stamp === stamp) return previous;
  let session;
  try {
    session = JSON.parse(readLimitedFile(file).toString('utf8'));
  } catch {
    return null;
  }
  if (!isObject(session)) return null;
  return {
    stamp, mtimeMs: st.mtimeMs, pid: session.pid, startedAt: session.startedAt, subjects: subjectsOf(session),
  };
}

// The state of one target: the file's, unless lines of the target came after the last session_start. Then the last
// line, unless one of them was a target_reconnect: the file counts again once it is newer than that line, and the
// lines after the reconnect come on top of it; while it is older, only those lines count, else connecting.
function stateOf(subject, tally, fileTime) {
  const fromFile = { state: subject.state };
  const lines = tally.targets.get(subject.key);
  if (lines === undefined) return fromFile;
  if (lines.reconnectAt === null) return lines.last;
  if (fileTime > lines.reconnectAt) return lines.after ?? fromFile;
  return lines.after ?? CONNECTING;
}

// The TargetViews of a session file, each with otherRules against the target of the same kind and name of the valid
// inventory file: a record that such a file does not have, or any record when the file is not valid, runs with other
// rules than the file has.
function targetsOf(file, tally, project) {
  const valid = project.targets.filter((t) => t.target !== null);
  const inFile = new Map(valid.map((t) => [`${t.kind}:${t.name}`, t.target]));
  return file.subjects.list.map((subject) => {
    const target = inFile.get(`${subject.kind}:${subject.name}`);
    return {
      kind: subject.kind,
      name: subject.name,
      ...stateOf(subject, tally, file.mtimeMs),
      otherRules: subject.rules !== null && (target === undefined || rulesOf(target) !== subject.rules),
    };
  });
}

// Whether the control socket of a running start answers within waitMs. The line sent is empty, which is no request:
// the server answers that it could not read it, and does nothing. A path too long for a socket has no server.
function controlAnswers(own, waitMs) {
  let socket;
  try {
    socket = controlSocketPath(own);
  } catch {
    return false;
  }
  return new Promise((resolve) => {
    const conn = net.connect(socket);
    const finish = (answered) => {
      clearTimeout(timer);
      conn.destroy();
      resolve(answered);
    };
    const timer = setTimeout(() => finish(false), waitMs);
    // An error is always followed by the close, which ends the wait.
    conn.on('error', () => {});
    conn.on('close', () => finish(false));
    conn.on('connect', () => conn.write('\n'));
    conn.on('data', () => finish(true));
  });
}

// The word of a session: running here for a project of this screen; for a session that runs, closing after a CLOSING
// line, else running elsewhere when its control socket answers, else running, takes no requests. A session file that
// does not run is stopped. Without a session file the log tells: opening elsewhere after an OPENING line, unless every
// target of that start was SKIPPED and it cannot be at the first servers of its tunnels; closing after a CLOSING line,
// unless the pid of its READY is no process; else stopped.
async function wordOf(project, {
  here, runs, file, tally, ask,
}) {
  const { marker } = tally;
  if (here.has(project.name)) return WORDS.here;
  if (runs) {
    if (marker === 'session_closing') return WORDS.closing;
    return (await ask()) ? WORDS.elsewhere : WORDS.noRequests;
  }
  if (file !== null) return WORDS.stopped;
  if (marker === 'target_opening') return attemptEnded(tally) && !mayTunnelLater(tally, project) ? WORDS.stopped : WORDS.opening;
  if (marker !== 'session_closing') return WORDS.stopped;
  return tally.pid === null || pidAlive(tally.pid) ? WORDS.closing : WORDS.stopped;
}

export async function sessionView(env, project, {
  here = new Set(), last = null, waitMs = CONTROL_WAIT_MS, askOnce = false, tally = null,
} = {}) {
  const own = withProject(env, project.name);
  const cache = CACHES.get(last) ?? { log: null, file: null, answered: null };
  const log = tally === null ? scanLog(auditLogPath(own), cache.log) : { tally };
  const file = sessionFile(own, cache.file);
  // What the control socket answered for this very session file, kept for askOnce.
  let answered = file !== null && file === cache.file ? cache.answered : null;
  const ask = async () => {
    if (!askOnce || answered === null) answered = await controlAnswers(own, waitMs);
    return answered;
  };
  // A session runs while the process of its file lives (signal 0), unless the log says that it ended: CLOSED comes
  // after its file is removed, so such a file is left over, and its pid may be that of another process now.
  const runs = file !== null && pidAlive(file.pid) && log.tally.marker !== 'session_end';
  const word = await wordOf(project, {
    here, runs, file, tally: log.tally, ask,
  });
  const shown = runs ? {
    pid: file.pid,
    startedAt: typeof file.startedAt === 'string' ? clip(file.startedAt, MAX_NAME) : null,
    targets: targetsOf(file, log.tally, project),
    moreTargets: file.subjects.more,
  } : {
    pid: null, startedAt: null, targets: [], moreTargets: 0,
  };
  const view = {
    project: project.name, word, ...shown, calls: log.tally.calls, lastCall: log.tally.lastCall,
  };
  CACHES.set(view, { log, file, answered });
  return view;
}

// The targets of the session file of a project whose pid lives, each { kind, name, state, otherRules }, at once and
// without the log: what the web page needs before its first sessionView, to count the calls of a target that only the
// session has, and with the rules of the session. None without such a file.
export function sessionTargets(env, project) {
  const file = sessionFile(withProject(env, project.name), null);
  return file !== null && pidAlive(file.pid) ? targetsOf(file, freshTally(), project) : [];
}

// The first read of a log: the current file up to the last whole line of the size that it had, then older files,
// newest first, while fewer than KEPT_ENTRIES were read. A call_start whose end was read is left out, as ksproxy log
// leaves it out. { entries, end }: the last KEPT_ENTRIES, and where the follower starts: 0 when the file at the path
// is no longer the one that was read, as when it was renamed since.
function firstRead(file) {
  const { current, entries } = readBack(file, (read) => read.length >= KEPT_ENTRIES);
  const ends = entries.filter((entry) => isCall(entry) && typeof entry.callId === 'string');
  const ended = new Set(ends.map((entry) => entry.callId));
  const rows = entries.filter((entry) => entry.event !== 'call_start' || !ended.has(entry.callId));
  return { entries: rows.slice(-KEPT_ENTRIES), end: sameFile(current, statOf(file)) ? current.end : 0 };
}

// Keeps one entry at the end of the list of its project, as an Item, and gives it: the call_start of a call whose end
// this is goes, and the oldest Item goes once there are more than KEPT_ENTRIES.
function keep(list, project, entry) {
  if (isCall(entry) && typeof entry.callId === 'string') {
    const at = list.findLastIndex((item) => item.entry.event === 'call_start' && item.entry.callId === entry.callId);
    if (at !== -1) list.splice(at, 1);
  }
  const parsed = timeOf(entry);
  let time = 0;
  if (Number.isFinite(parsed)) time = parsed;
  else if (list.length > 0) time = list[list.length - 1].time;
  const item = { project, entry, time };
  list.push(item);
  if (list.length > KEPT_ENTRIES) list.shift();
  return item;
}

// What followLogs does by default with an error of onEntry: it throws it again outside the follower, which would
// swallow it, so that the process sees it as any error of the screen.
const throwLater = (err) => queueMicrotask(() => {
  throw err;
});

export function followLogs(projects, onEntry, { intervalMs = FOLLOW_MS, onError = throwLater } = {}) {
  const lists = new Map();
  const followers = [];
  let stopped = false;
  const add = (project) => {
    if (stopped || lists.has(project.name)) return;
    const list = [];
    lists.set(project.name, list);
    const first = firstRead(project.logFile);
    for (const entry of first.entries) keep(list, project.name, entry);
    // The follower starts where the first read ended, so no line is given twice. It gives what each line parses to, and
    // also during its stop, when it reads a last time: what comes once stop was asked is dropped.
    followers.push(startFollower(project.logFile, (entry) => {
      if (stopped || !isObject(entry)) return;
      const item = keep(list, project.name, entry);
      try {
        onEntry(item);
      } catch (err) {
        onError(err);
      }
    }, first.end, intervalMs));
  };
  for (const project of projects) add(project);
  return {
    of: (name) => [...(lists.get(name) ?? [])],
    all: () => [...lists.values()].flat().sort((a, b) => a.time - b.time),
    add,
    stop() {
      stopped = true;
      for (const follower of followers.splice(0)) follower.stop();
    },
  };
}
