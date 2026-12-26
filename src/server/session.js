import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { ensureDir, writeFileAtomic } from '../inventory/paths.js';

export const SESSION_FILE = 'session.json';

export function writeSession(dir, session) {
  ensureDir(dir);
  writeFileAtomic(path.join(dir, SESSION_FILE), `${JSON.stringify(session, null, 2)}\n`);
}

export function readSession(dir) {
  try {
    const parsed = JSON.parse(fs.readFileSync(path.join(dir, SESSION_FILE), 'utf8'));
    return parsed !== null && typeof parsed === 'object' ? parsed : null;
  } catch {
    return null;
  }
}

// TZ: ps and Date.parse would else each take a time zone of their own when TZ is not that of the machine.
export function psEnv(env = process.env) {
  return { PATH: env.PATH ?? '/bin:/usr/bin', LC_ALL: 'C', TZ: 'UTC0' };
}

// text is the lstart of a ps run with psEnv, so a time of UTC.
export function parseLstart(text) {
  const ms = Date.parse(`${text.trim()} UTC`);
  return Number.isNaN(ms) ? null : ms;
}

// Start time of a pid in ms, or null when it cannot be determined.
export function processStartTime(pid) {
  const out = spawnSync('ps', ['-o', 'lstart=', '-p', String(pid)], {
    encoding: 'utf8', env: psEnv(), timeout: 2000,
  });
  if (out.status !== 0) return null;
  return parseLstart(out.stdout);
}

// The command line of a pid as ps shows it, whole and trimmed, or null when ps does not show the pid or fails. -ww:
// BSD ps on macOS cuts each line at about 79 columns when no stream is a terminal, so a long socket path would be
// lost; Linux ps accepts -ww too.
export function commandLine(pid) {
  const out = spawnSync('ps', ['-ww', '-o', 'command=', '-p', String(pid)], {
    encoding: 'utf8', env: psEnv(), timeout: 2000,
  });
  return out.status === 0 ? out.stdout.trim() : null;
}

// Whether a command line holds the socket path whole: after the start of the line, a space or an equals sign, and
// before the end of the line or a space. A longer path that starts or ends with it does not count.
export function holdsSocket(command, socket) {
  return command !== null && new RegExp(`(?:^|[\\s=])${RegExp.escape(String(socket))}(?:\\s|$)`).test(command);
}

// Whether a command line is the proxy a record names: it holds " proxy ", or it is only the recorded program name.
export function isProxyCommand(command, program) {
  if (command.includes(' proxy ')) return true;
  return typeof program === 'string' && program !== '' && command === program;
}

// The fork time of the process pid in ticks since the boot, a text: field 22 of /proc/PID/stat, the 20th word after the
// last ")" of the program name. It is exact, needs no clock and is the same after an exec. Null on other systems than
// Linux, and when it cannot be read.
export function bornOf(pid, { platform = process.platform, read = fs.readFileSync } = {}) {
  if (platform !== 'linux') return null;
  try {
    const text = read(`/proc/${pid}/stat`, 'utf8');
    return text.slice(text.lastIndexOf(')') + 1).trim().split(' ')[19] ?? null;
  } catch {
    return null;
  }
}

// Where the pid of a process means something: on Linux the id of this boot and the pid namespace, so that another
// computer or container that shares the home folder is told apart. The platform when either cannot be read, and on other
// systems.
export function machineMark({ platform = process.platform, read = fs.readFileSync, link = fs.readlinkSync } = {}) {
  if (platform !== 'linux') return platform;
  try {
    return `${read('/proc/sys/kernel/random/boot_id', 'utf8').trim()} ${link('/proc/self/ns/pid')}`;
  } catch {
    return platform;
  }
}

// Whether the process pid is gone: kill(pid, 0) fails with ESRCH. Any other answer, EPERM included, is not gone.
export function pidGone(pid, kill) {
  try {
    kill(pid, 0);
    return false;
  } catch (err) {
    return err.code === 'ESRCH';
  }
}

// Whether a process has this pid: a positive integer to which signal 0 can be sent, or is refused with EPERM (the
// process of another user). It does not tell a reused pid; isLive does, with the start time.
export function pidAlive(pid) {
  if (!Number.isInteger(pid) || pid <= 0) return false;
  try {
    process.kill(pid, 0);
    return true;
  } catch (err) {
    return err.code === 'EPERM';
  }
}

export function isLive(session) {
  const pid = session?.pid;
  if (!pidAlive(pid)) return false;
  if (!Number.isFinite(session.processStartedAt)) return true;
  const started = processStartTime(pid);
  return started === null || Math.abs(started - session.processStartedAt) <= 5000;
}

// live tells whether the session runs: isLive by default, which may run ps; a caller may give a check of
// signal 0 alone (pidAlive), so that it never waits for ps.
export function liveSession(dir, live = isLive) {
  const session = readSession(dir);
  return live(session) ? session : null;
}

export function clearSession(dir) {
  fs.rmSync(path.join(dir, SESSION_FILE), { force: true });
}
