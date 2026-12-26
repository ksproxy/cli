import fs from 'node:fs';
import path from 'node:path';
import { rotatedLogs } from '../log/audit.js';
import { isObject } from '../inventory/checks.js';
import { isCall } from '../log/log-read.js';
import { READ_BYTES, eachLine } from '../log/log-follow.js';
import { TOKEN_FILE_BYTES, tokenPath, tokenState } from '../server/token.js';
import { readLimitedFile } from '../inventory/trust.js';

// What the web page reads of the log files and the session file of a project: the first read, older lines and one
// record, by a place (device:inode:offset) that stays right when the log is renamed, and the states of the port
// forwards of a running session. A log is read in pieces of READ_BYTES, line by line; every file is opened without
// waiting, so a pipe never blocks, and a file that is no regular file is not read.

// The bytes of one record at most: no audit entry comes near it.
export const MAX_RECORD_BYTES = 1024 * 1024;
const OPEN_FLAGS = fs.constants.O_RDONLY | fs.constants.O_NONBLOCK;
const PLACE_RE = /^(\d+):(\d+):(\d+)$/;
const NEWLINE = 10;
// The bytes of a session_start entry, looked for before a file is read whole.
const SESSION_START = Buffer.from('"session_start"');

export const placeText = ({ dev, ino, offset }) => `${dev}:${ino}:${offset}`;

// The log files of a project: the current one, then the rotated ones, newest first.
export function logFiles(file) {
  const dir = path.dirname(file);
  return [file, ...rotatedLogs(dir).map((name) => path.join(dir, name))];
}

// An open regular file: { fd, st }, or null.
function openFile(file) {
  let fd;
  try {
    fd = fs.openSync(file, OPEN_FLAGS);
  } catch {
    return null;
  }
  const st = fs.fstatSync(fd);
  if (st.isFile()) return { fd, st };
  fs.closeSync(fd);
  return null;
}

// Whether the bytes of a file up to size hold needle, read in pieces that overlap by its length.
function holds(fd, size, needle) {
  for (let at = 0; at < size; at += READ_BYTES) {
    const buffer = Buffer.alloc(Math.min(READ_BYTES + needle.length, size - at));
    const read = fs.readSync(fd, buffer, 0, buffer.length, at);
    if (buffer.subarray(0, read).includes(needle)) return true;
  }
  return false;
}

// Each entry of the lines of an open file from the byte from up to size, to onEntry(entry, place): a line that is a JSON
// object. Gives the byte after the last whole line.
function readEntries(opened, from, size, onEntry) {
  const { dev, ino } = opened.st;
  return eachLine(opened.fd, from, size, (line, offset) => {
    let entry;
    try {
      entry = JSON.parse(line);
    } catch {
      return;
    }
    if (isObject(entry)) onEntry(entry, { dev, ino, offset });
  });
}

// The first read of a log: the files changed since the ms since, the current one always, and older ones until one holds
// a session_start, so that the lines of the session that runs are all read; then each, oldest first, to onEntry. Gives
// where the follower starts: { dev, ino, offset } of the current file, or offset 0 without one.
export function firstRead(file, since, onEntry) {
  const chosen = [];
  try {
    let started = false;
    for (const [i, name] of logFiles(file).entries()) {
      const opened = openFile(name);
      if (opened === null) continue;
      if (i > 0 && started && opened.st.mtimeMs < since) {
        fs.closeSync(opened.fd);
        break;
      }
      chosen.push({ ...opened, current: i === 0 });
      started = started || holds(opened.fd, opened.st.size, SESSION_START);
    }
    let from = { dev: null, ino: null, offset: 0 };
    for (const opened of chosen.reverse()) {
      const end = readEntries(opened, 0, opened.st.size, onEntry);
      if (opened.current) from = { dev: opened.st.dev, ino: opened.st.ino, offset: end };
    }
    return from;
  } finally {
    for (const opened of chosen) fs.closeSync(opened.fd);
  }
}

// The log file of a place among the files of the log now, open: { fd, st, offset, rest }, rest the older files after
// it. null when the place is no place, no file has its device and inode, or its offset is not where a line begins.
function openPlace(file, at) {
  const match = PLACE_RE.exec(at);
  if (match === null) return null;
  const files = logFiles(file);
  for (const [i, name] of files.entries()) {
    const opened = openFile(name);
    if (opened === null) continue;
    const offset = Number(match[3]);
    if (String(opened.st.dev) === match[1] && String(opened.st.ino) === match[2] && offset <= opened.st.size) {
      const before = Buffer.alloc(1);
      if (offset === 0 || (fs.readSync(opened.fd, before, 0, 1, offset - 1) === 1 && before[0] === NEWLINE)) {
        return { ...opened, offset, rest: files.slice(i + 1) };
      }
    }
    fs.closeSync(opened.fd);
  }
  return null;
}

// The last count items of an open file up to the byte end, oldest first: toItem(entry, place) gives { line, callId,
// start } or null for an entry that gives no line. A call takes the line of its call_start away, as ksproxy log does.
function lastItems(opened, end, count, toItem) {
  const items = [];
  readEntries(opened, 0, end, (entry, place) => {
    const item = toItem(entry, place);
    if (item === null) return;
    if (!item.start && item.callId !== null) {
      const at = items.findLastIndex((one) => one.start && one.callId === item.callId);
      if (at !== -1) items.splice(at, 1);
    }
    items.push(item);
    if (items.length > count) items.shift();
  });
  return items;
}

// The callIds of the calls in an open file from the byte from on that are among wanted.
function endedAfter(opened, from, wanted) {
  const ended = new Set();
  readEntries(opened, from, opened.st.size, (entry) => {
    if (isCall(entry) && wanted.has(entry.callId)) ended.add(entry.callId);
  });
  return ended;
}

// The count lines before a place: those of its file before it, then those of older files. A call_start whose call
// comes after the place in its file is left out too. null when the place is not found.
export function olderLines(file, at, count, toItem) {
  const found = openPlace(file, at);
  if (found === null) return null;
  let items;
  try {
    items = lastItems(found, found.offset, count, toItem);
    const ended = endedAfter(found, found.offset, new Set(items.filter((item) => item.start).map((item) => item.callId)));
    items = items.filter((item) => !item.start || !ended.has(item.callId));
  } finally {
    fs.closeSync(found.fd);
  }
  for (const name of found.rest) {
    if (items.length >= count) break;
    const opened = openFile(name);
    if (opened === null) continue;
    try {
      items = [...lastItems(opened, opened.st.size, count - items.length, toItem), ...items];
    } finally {
      fs.closeSync(opened.fd);
    }
  }
  return items.map((item) => item.line);
}

// The entry of the line at a place, or null: not found, not JSON, no object, or longer than MAX_RECORD_BYTES.
export function entryAt(file, at) {
  const found = openPlace(file, at);
  if (found === null) return null;
  const buffer = Buffer.alloc(Math.min(MAX_RECORD_BYTES, found.st.size - found.offset));
  let read;
  try {
    read = fs.readSync(found.fd, buffer, 0, buffer.length, found.offset);
  } finally {
    fs.closeSync(found.fd);
  }
  const end = buffer.subarray(0, read).indexOf(NEWLINE);
  if (end === -1) return null;
  try {
    const entry = JSON.parse(buffer.toString('utf8', 0, end));
    return isObject(entry) ? entry : null;
  } catch {
    return null;
  }
}

// The states that a port forward of a session file can have; any other value is down, as for a target.
const FORWARD_STATES = new Set(['up', 'down', 'connecting', 'skipped']);

// The states of the port forwards of a session file, by name, read again only when its stamp changed: { stamp, states }.
// null when the file is missing or no regular file; states empty when it cannot be read, is not JSON or has no list.
export function sessionForwards(file, previous) {
  let st;
  try {
    st = fs.statSync(file);
  } catch {
    return null;
  }
  if (!st.isFile()) return null;
  const stamp = `${st.dev}:${st.ino}:${st.size}:${st.mtimeMs}:${st.ctimeMs}`;
  if (previous !== null && previous.stamp === stamp) return previous;
  const states = new Map();
  try {
    const session = JSON.parse(readLimitedFile(file).toString('utf8'));
    const list = isObject(session) && Array.isArray(session.forwards) ? session.forwards : [];
    for (const forward of list) {
      if (isObject(forward) && typeof forward.name === 'string') states.set(forward.name, FORWARD_STATES.has(forward.state) ? forward.state : 'down');
    }
  } catch {
    // a broken file: no states
  }
  return { stamp, states };
}

// The state and dates of the token of the listener, never its digest: { state, created, expires }. tokenState reads
// token.json whole and waits, so only a regular file of its size is given to it; anything else there is unreadable.
export function tokenDates(env) {
  let st = null;
  try {
    st = fs.statSync(tokenPath(env));
  } catch {
    // none: tokenState says so
  }
  if (st !== null && (!st.isFile() || st.size > TOKEN_FILE_BYTES)) return { state: 'unreadable', created: null, expires: null };
  const { state, record } = tokenState(env);
  return { state, created: record === null ? null : record.created, expires: record === null ? null : record.expires };
}
