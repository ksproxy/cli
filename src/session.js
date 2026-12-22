import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { ensureDir, writeFileAtomic } from './paths.js';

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
