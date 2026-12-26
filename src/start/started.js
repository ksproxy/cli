import fs from 'node:fs';
import path from 'node:path';
import { randomBytes } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { ensureDir, rootStateDir, writeFileAtomic } from '../inventory/paths.js';
import {
  bornOf, commandLine, holdsSocket, isLive, isProxyCommand, machineMark, pidAlive, pidGone, processStartTime, psEnv,
} from '../server/session.js';
import { sanitizeForTerminal } from '../cli/text.js';
import { sayText } from '../texts/say.js';

// The programs that this ksproxy started, so that none stays when it ends. While a program runs, it is in the list of
// this process, one file started/PID-RANDOM.json in the root state folder, and endListed kills what is still in it when
// the process ends. What a ksproxy that was killed could not end is ended by the next start, doctor or portforward, of
// any project (endLeftovers). The list holds no argument, environment or credential: only the pid of a program, its
// start time and born, the base name of its program, whether it leads a process group, and for a shared ssh connection
// its socket path, and of its owner the same start time and born with the mark of the computer. Only runEntry (src/cli/entry.js) opens a list, so a call of main in a test has none.
//
// On Linux a program and the owner of a list are known by their born (bornOf of src/server/session.js), which no step of the
// clock changes; elsewhere by their start time, as ps gives it. The mark of a list (machineMark) says where its pids mean
// something: a list with another mark is left alone.

const FOLDER = 'started';
const VERSION = 1;
const NAME_RE = /^\d+-[0-9a-f]{8}\.json$/;
// The same margin for a start time as isLive of src/server/session.js.
const START_MS = 5000;
const LOOK_MS = 50;
// A list of another computer or container is removed, with no signal, once its file is this old: a reboot gives a new
// mark too, and its programs are gone then.
const OTHER_MS = 30 * 24 * 60 * 60 * 1000;
const SIGNALS = ['SIGINT', 'SIGTERM', 'SIGHUP'];

// The list of this process, or null: { file, proc, pid, born, processStartedAt, programs: a Set of the records, heard:
// the listeners for SIGNALS once a program was in it, else null }.
let list = null;
let machine;

// machineMark, read once.
function markHere() {
  machine ??= machineMark();
  return machine;
}

// The field born of a list or a record: left out when it is not known.
const bornField = (born) => (born === null ? {} : { born });

const listName = (dir, pid) => path.join(dir, `${pid}-${randomBytes(4).toString('hex')}.json`);

function signal(target, name) {
  try {
    process.kill(target, name);
    return true;
  } catch {
    return false;
  }
}

// What is signalled for a program: its process group when it leads one, else the program alone.
const targetOf = ({ pid, group }) => (group === true ? -pid : pid);

// Writes the file of one list.
function writeList(file, {
  pid, born, processStartedAt, programs,
}) {
  writeFileAtomic(file, `${JSON.stringify({
    version: VERSION, mark: markHere(), pid, processStartedAt, ...bornField(born), programs,
  })}\n`);
}

// Takes a terminal out of raw mode, which a question for a hidden value leaves on until it is answered.
function rawOff(stdin) {
  try {
    if (stdin?.isTTY === true && stdin.isRaw === true) stdin.setRawMode(false);
  } catch {
    // the terminal is gone
  }
}

// Listens for SIGNALS from the first program of the list on: without a listener a signal ends the process at once, so
// that no 'exit' comes. The listeners stay when the list is empty again, as taking them away would lose a signal that is
// on its way, and would put the default of the system in the place of the handler of Node, which resets the terminal.
// With them a Ctrl-C waits until a spawnSync is over; ksproxy runs only ps that way. A signal that no other part of the
// process hears ends the programs and the raw mode of the terminal, and is then sent again, so that the process ends by
// it as before. Where another listens, that part ends in its own way. A signal of the system comes with its name; one
// that a part emits by hand for a typed Ctrl-C has none, and is not taken. The listener is the first one, so that it
// counts a listener of once before that one takes itself away.
function watch(held) {
  if (held.heard !== null || held.programs.size === 0) return;
  held.heard = SIGNALS.map((name) => [name, (signalName) => {
    if (signalName !== name || held.proc.listenerCount(name) > 1) return;
    endListed();
    rawOff(held.proc.stdin);
    // Only now, so that the signal that is sent again ends the process.
    for (const [other, listener] of held.heard) held.proc.removeListener(other, listener);
    process.kill(held.pid, name);
  }]);
  for (const [name, listener] of held.heard) held.proc.prependListener(name, listener);
}

// Writes the list, or removes its file when no program is in it. A failure never breaks a call.
function save(held) {
  watch(held);
  try {
    if (held.programs.size === 0) {
      fs.rmSync(held.file, { force: true });
      return;
    }
    ensureDir(path.dirname(held.file));
    if (held.born === null) held.processStartedAt ??= processStartTime(held.pid);
    writeList(held.file, { ...held, programs: [...held.programs] });
  } catch {
    // the programs are still ended by this process; only a killed one would leave them
  }
}

// Opens the list of this process, and ends what is in it at the exit of proc, after process.exit and after an error that
// nothing caught too.
export function openList(env, proc) {
  list = {
    file: listName(path.join(rootStateDir(env), FOLDER), proc.pid),
    proc,
    pid: proc.pid,
    born: bornOf(proc.pid),
    processStartedAt: null,
    programs: new Set(),
    heard: null,
  };
  proc.on('exit', endListed);
}

// Notes that the program pid was started: group true when it leads a process group, startedAt the time of the spawn,
// socket the socket path of a shared ssh connection. Gives forget(), to call when the program is gone. Without a list, or
// without a pid (a spawn that failed), nothing is noted.
export function noted(pid, {
  program, group, startedAt = Date.now(), socket,
}) {
  const held = list;
  if (held === null || !Number.isInteger(pid)) return () => {};
  const record = {
    pid, startedAt, ...bornField(bornOf(pid)), program: path.basename(program), group, ...(socket === undefined ? {} : { socket }),
  };
  held.programs.add(record);
  save(held);
  return () => {
    if (held.programs.delete(record)) save(held);
  };
}

// SIGKILL to each program that is still in the list, then the list is closed. Synchronous, for the exit of the process. A
// shared ssh connection is no child of this process, so its pid may be another program's by now: it is signalled only
// while its command line holds its socket path.
export function endListed() {
  if (list === null) return;
  for (const program of list.programs) {
    if (program.socket !== undefined && !holdsSocket(commandLine(program.pid), program.socket)) continue;
    signal(targetOf(program), 'SIGKILL');
  }
  list.programs.clear();
  save(list);
  list = null;
}

function ps(args) {
  const out = spawnSync('ps', args, { encoding: 'utf8', env: psEnv(), timeout: 2000 });
  return out.status === 0 ? out.stdout : null;
}

// The process group and the state of pid, or null when ps does not show it or fails.
function row(pid) {
  const out = ps(['-o', 'pgid=', '-o', 'stat=', '-p', String(pid)]);
  if (out === null) return null;
  const [pgid, stat] = out.trim().split(/\s+/);
  return { pgid: Number(pgid), stat };
}

// A zombie ended: its parent has not asked for it yet.
const ended = (stat) => stat.startsWith('Z');

// The proof, before each signal, that the number of a program of an earlier run is still that program, as the system
// gives a number to another program again: its born is the same, or without one its start time fits, and a group leader
// still leads its group; a program without a group is a kubectl proxy by its command line, or a shared ssh connection
// that holds its socket path.
function proven({
  pid, startedAt, born, program, group, socket,
}) {
  if (typeof born === 'string') {
    if (bornOf(pid) !== born) return false;
  } else {
    if (!Number.isFinite(startedAt)) return false;
    const started = processStartTime(pid);
    if (started === null || Math.abs(started - startedAt) > START_MS) return false;
  }
  if (group === true) {
    const found = row(pid);
    return found !== null && found.pgid === pid && !ended(found.stat);
  }
  const command = commandLine(pid);
  if (socket !== undefined) return holdsSocket(command, socket);
  return command !== null && isProxyCommand(command, program);
}

// The programs that still run in the group of a leader that is gone, as { pid, name }.
function helpersOf({ pid, group }) {
  if (group !== true) return [];
  if (!pidGone(pid, process.kill.bind(process))) {
    const found = row(pid);
    if (found === null || !ended(found.stat)) return [];
  }
  const out = ps(['-A', '-o', 'pid=', '-o', 'pgid=', '-o', 'stat=', '-o', 'comm=']) ?? '';
  return out.split('\n').flatMap((line) => {
    const [member, pgid, stat, ...comm] = line.trim().split(/\s+/);
    return Number(pgid) === pid && !ended(stat) ? [{ pid: Number(member), name: path.basename(comm.join(' ')) }] : [];
  });
}

// Ends one program of an earlier run: SIGTERM, up to graceMs, SIGKILL, each only with the proof. Gives { program, sent:
// a signal reached it, helpers: what stays of its group after its leader is gone }.
async function endProgram(program, graceMs) {
  const target = targetOf(program);
  const sent = proven(program) && signal(target, 'SIGTERM');
  if (sent) {
    const deadline = Date.now() + graceMs;
    while (signal(target, 0) && Date.now() < deadline) await new Promise((resolve) => { setTimeout(resolve, LOOK_MS); });
    if (signal(target, 0) && proven(program)) {
      signal(target, 'SIGKILL');
      return { program, sent, helpers: [] };
    }
  }
  return { program, sent, helpers: helpersOf(program) };
}

// A record of a list that may be signalled at all: never the first process, a group of a number below 2, or this one.
const usable = (record) => record !== null && typeof record === 'object' && Number.isInteger(record.pid) && record.pid > 1
  && record.pid !== process.pid && typeof record.program === 'string';

// Whether the owner of a list of this machine runs.
function ownerLives(found) {
  if (typeof found.born !== 'string') return isLive(found);
  return pidAlive(found.pid) && bornOf(found.pid) === found.born;
}

// Takes the list in file over for pid when its owner is gone: its programs are written into a new list of this process,
// and then the old file is removed. Of two processes that take over the same list, the one whose removal succeeds has it;
// the other one removes its own file again. A clean-up that is killed is done by the next one. Gives { file, programs },
// the new file and what it holds that may be signalled, or null. A file that is no list is removed; one of another
// version is left alone, and one of another mark too, until it is OTHER_MS old.
function takeOver(file, pid) {
  try {
    const text = fs.readFileSync(file, 'utf8');
    let found = null;
    try {
      found = JSON.parse(text);
    } catch {
      // a broken file
    }
    const version = found?.version;
    if (version !== undefined && version !== VERSION) return null;
    if (version !== VERSION || !Array.isArray(found.programs)) {
      fs.rmSync(file, { force: true });
      return null;
    }
    if (found.mark !== markHere()) {
      if (Date.now() - fs.statSync(file).mtimeMs > OTHER_MS) fs.rmSync(file, { force: true });
      return null;
    }
    if (ownerLives(found)) return null;
    const own = listName(path.dirname(file), pid);
    const born = bornOf(pid);
    writeList(own, {
      pid, born, processStartedAt: born === null ? processStartTime(pid) : null, programs: found.programs,
    });
    try {
      fs.unlinkSync(file);
    } catch {
      remove(own);
      return null;
    }
    return { file: own, programs: found.programs.filter(usable) };
  } catch {
    return null;
  }
}

function remove(file) {
  try {
    fs.rmSync(file, { force: true });
  } catch {
    // left for the next run
  }
}

const named = ({ name, pid }) => sayText('program', { name: sanitizeForTerminal(name), pid });

// One look at the lists: those of a ksproxy that is gone are taken over, their programs ended at the same time, and the
// new lists removed. A program that two lists name, as a clean-up that was killed while it took one over leaves them, is
// ended once.
async function endEach(env, pid, { graceMs = 2000 } = {}) {
  const dir = path.join(rootStateDir(env), FOLDER);
  let entries;
  try {
    entries = fs.readdirSync(dir, { withFileTypes: true });
  } catch {
    return [];
  }
  const files = [];
  const programs = new Map();
  for (const entry of entries) {
    if (!entry.isFile()) continue;
    const file = path.join(dir, entry.name);
    if (NAME_RE.test(entry.name)) {
      const taken = takeOver(file, pid);
      if (taken === null) continue;
      files.push(taken.file);
      for (const program of taken.programs) programs.set(`${program.pid} ${program.born ?? program.startedAt}`, program);
    } else if (entry.name.endsWith('.tmp') && !pidAlive(Number.parseInt(entry.name, 10))) {
      // what a ksproxy that was killed while it wrote its list left
      remove(file);
    }
  }
  const results = await Promise.all([...programs.values()].map((program) => endProgram(program, graceMs)));
  files.forEach(remove);
  const stopped = results.filter((result) => result.sent).map(({ program }) => named({ name: program.program, pid: program.pid }));
  const lines = [];
  if (stopped.length > 0) {
    lines.push(sayText('programsStopped', { n: stopped.length, programs: stopped.join(', ') }));
  }
  for (const { helpers } of results) {
    if (helpers.length > 0) lines.push(sayText('helperMayRun', { programs: helpers.map(named).join(', ') }));
  }
  return lines;
}

// The end of the call before, so that the calls of one process go one after the other.
let before = Promise.resolve();
const whatever = () => {};

// Ends what each ksproxy that is gone left, of every project (endEach). A call waits until the one before it in this
// process has ended, then looks itself: so of several projects run at once, none opens anything while the programs of an
// earlier run still run. Gives the lines to show.
export function endLeftovers(env, pid, options) {
  const look = before.then(() => endEach(env, pid, options));
  before = look.then(whatever, whatever);
  return look;
}
