import fs from 'node:fs';
import path from 'node:path';
import { randomBytes } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { ensureDir, rootStateDir, writeFileAtomic } from './paths.js';
import {
  commandLine, holdsSocket, isLive, isProxyCommand, pidAlive, pidGone, processStartTime, psEnv,
} from './session.js';
import { sanitizeForTerminal } from './text.js';

// The programs that this ksproxy started, so that none stays when it ends. While a program runs, it is in the list of
// this process, one file started/PID-RANDOM.json in the root state folder, and endListed kills what is still in it when
// the process ends. What a ksproxy that was killed could not end is ended by the next start, doctor or portforward, of
// any project (endLeftovers). The list holds no argument, environment or credential: only the pid of a program, its
// start time, the base name of its program, whether it leads a process group, and for a shared ssh connection its
// socket path. Only runEntry (src/entry.js) opens a list, so a call of main in a test has none.

const FOLDER = 'started';
const VERSION = 1;
const NAME_RE = /^\d+-[0-9a-f]{8}\.json$/;
// The same margin for a start time as isLive of src/session.js.
const START_MS = 5000;
const LOOK_MS = 50;

// The list of this process, or null: { file, pid, processStartedAt, programs: a Set of the records }.
let list = null;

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

// Writes the list, or removes its file when no program is in it. A failure never breaks a call.
function save(held) {
  try {
    if (held.programs.size === 0) {
      fs.rmSync(held.file, { force: true });
      return;
    }
    ensureDir(path.dirname(held.file));
    held.processStartedAt ??= processStartTime(held.pid);
    const { pid, processStartedAt, programs } = held;
    writeFileAtomic(held.file, `${JSON.stringify({
      version: VERSION, pid, processStartedAt, programs: [...programs],
    })}\n`);
  } catch {
    // the programs are still ended by this process; only a killed one would leave them
  }
}

// Opens the list of this process, and ends what is in it at the exit of proc, after process.exit and after an error that
// nothing caught too.
export function openList(env, proc) {
  const file = path.join(rootStateDir(env), FOLDER, `${proc.pid}-${randomBytes(4).toString('hex')}.json`);
  list = {
    file, pid: proc.pid, processStartedAt: null, programs: new Set(),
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
    pid, startedAt, program: path.basename(program), group, ...(socket === undefined ? {} : { socket }),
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
// gives a number to another program again: its start time fits, and a group leader still leads its group; a program
// without a group is a kubectl proxy by its command line, or a shared ssh connection that holds its socket path.
function proven({
  pid, startedAt, program, group, socket,
}) {
  if (!Number.isFinite(startedAt)) return false;
  const started = processStartTime(pid);
  if (started === null || Math.abs(started - startedAt) > START_MS) return false;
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

// Takes the list in file over for pid when its owner is gone, so that no other start cleans the same one, and a clean-up
// that is killed is done by the next one. Gives its programs, or null. A file that is no list is removed; one of another
// version is left alone.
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
    if (isLive(found)) return null;
    writeFileAtomic(file, `${JSON.stringify({ ...found, pid, processStartedAt: processStartTime(pid) })}\n`);
    return found.programs.filter(usable);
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

const named = ({ name, pid }) => `${sanitizeForTerminal(name)} (pid ${pid})`;

// Ends what each ksproxy that is gone left, of every project: the programs of all its lists at the same time, then the
// lists are removed. Every list is taken over before the first await, so that another start of this process (several
// projects run at once) or of another one finds it live and leaves it. Gives the lines to show.
export async function endLeftovers(env, pid, { graceMs = 2000 } = {}) {
  const dir = path.join(rootStateDir(env), FOLDER);
  let entries;
  try {
    entries = fs.readdirSync(dir, { withFileTypes: true });
  } catch {
    return [];
  }
  const files = [];
  const programs = [];
  for (const entry of entries) {
    if (!entry.isFile()) continue;
    const file = path.join(dir, entry.name);
    if (NAME_RE.test(entry.name)) {
      const taken = takeOver(file, pid);
      if (taken === null) continue;
      files.push(file);
      programs.push(...taken);
    } else if (entry.name.endsWith('.tmp') && !pidAlive(Number.parseInt(entry.name, 10))) {
      // what a ksproxy that was killed while it wrote its list left
      remove(file);
    }
  }
  const results = await Promise.all(programs.map((program) => endProgram(program, graceMs)));
  files.forEach(remove);
  const stopped = results.filter((result) => result.sent).map(({ program }) => named({ name: program.program, pid: program.pid }));
  const lines = [];
  if (stopped.length > 0) {
    lines.push(`ended ${stopped.length} ${stopped.length === 1 ? 'program' : 'programs'} that an earlier run left: ${stopped.join(', ')}`);
  }
  for (const { helpers } of results) {
    if (helpers.length > 0) lines.push(`WARN a helper of an earlier run may still run: ${helpers.map(named).join(', ')}`);
  }
  return lines;
}
