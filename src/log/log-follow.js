import fs from 'node:fs';
import path from 'node:path';
import { rotateAudit, rotatedLogs } from './audit.js';

// The follower of a log file that grows: start shows each new line of its log, and the web page of start --view reads
// the logs of every project with it. It reads in pieces of READ_BYTES, line by line, and gives each entry with its
// place in the file: { dev, ino, offset }, the device and inode of the file and the byte where its line begins. A file
// renamed by another process between two reads is not lost: its rest is read from the rotated file of the same device
// and inode first, then the new file from its start. Only start passes maxBytes, and so renames the file itself.

export const FOLLOW_INTERVAL_MS = 500;
// A piece read at a time.
export const READ_BYTES = 64 * 1024;
// A line longer than this is dropped whole: no audit entry comes near it.
export const MAX_LINE_BYTES = 1024 * 1024;
const RETIRE_MS = 2000;
const NEWLINE = 10;

// A place to read from: the file (dev and ino, null while not known), the byte after what was read, and the bytes of
// a line not yet ended.
function newSource(offset, dev = null, ino = null) {
  return {
    offset, dev, ino, pending: Buffer.alloc(0), skipping: false,
  };
}

// Gives each whole line of bytes, read at source.offset, to onLine(text, at), at the byte where the line begins. The
// end of the last line waits in pending for the next piece; a line longer than MAX_LINE_BYTES is dropped whole.
function takeLines(source, bytes, onLine) {
  const buffer = source.pending.length === 0 ? bytes : Buffer.concat([source.pending, bytes]);
  const base = source.offset - source.pending.length;
  source.offset += bytes.length;
  let start = 0;
  for (let nl = buffer.indexOf(NEWLINE); nl !== -1; nl = buffer.indexOf(NEWLINE, start)) {
    if (source.skipping) source.skipping = false;
    else if (nl - start <= MAX_LINE_BYTES) onLine(buffer.toString('utf8', start, nl), base + start);
    start = nl + 1;
  }
  source.pending = buffer.subarray(start);
  if (source.pending.length > MAX_LINE_BYTES) {
    source.pending = Buffer.alloc(0);
    source.skipping = true;
  }
}

// Reads fd from source.offset up to size, in pieces of READ_BYTES, and gives each whole line to onLine.
function readPieces(fd, source, size, onLine) {
  while (source.offset < size) {
    const buffer = Buffer.alloc(Math.min(READ_BYTES, size - source.offset));
    const read = fs.readSync(fd, buffer, 0, buffer.length, source.offset);
    if (read === 0) return;
    takeLines(source, buffer.subarray(0, read), onLine);
  }
}

// The whole lines of a file from the byte from up to size, each to onLine(text, at); gives the byte after the last
// whole line.
export function eachLine(fd, from, size, onLine) {
  const source = newSource(from);
  readPieces(fd, source, size, onLine);
  return source.offset - source.pending.length;
}

// The rotated file of dir that is the file of dev and ino, or null: a log renamed by another process.
export function renamedFile(dir, dev, ino) {
  for (const name of rotatedLogs(dir)) {
    const file = path.join(dir, name);
    try {
      const st = fs.statSync(file);
      if (st.dev === dev && st.ino === ino) return file;
    } catch {
      // gone meanwhile
    }
  }
  return null;
}

// Follows auditFile from the byte fromOffset: a number for the file now at the path, or { dev, ino, offset } for the
// file that was read up to there, which may have been renamed since. onEntry(entry, place) gets each line that is JSON.
// With maxBytes, a file over it is renamed by rotateAudit after it was read. stop() reads a last time; stop(false)
// does not.
export function startFollower(auditFile, onEntry, fromOffset, intervalMs = FOLLOW_INTERVAL_MS, maxBytes = Infinity) {
  const given = typeof fromOffset === 'number' ? { offset: fromOffset, dev: null, ino: null } : fromOffset;
  let current = newSource(given.offset, given.dev, given.ino);
  if (current.ino === null) {
    try {
      const st = fs.statSync(auditFile);
      current.dev = st.dev;
      current.ino = st.ino;
    } catch {
      current.offset = 0;
    }
  }

  const feed = (source, fd, size) => {
    if (size <= source.offset) return;
    readPieces(fd, source, size, (line, at) => {
      if (line.trim() === '') return;
      try {
        onEntry(JSON.parse(line), { dev: source.dev, ino: source.ino, offset: at });
      } catch {
        // not an audit entry
      }
    });
  };

  // The rest of a file that another process renamed since the last read, found by its device and inode.
  const readRenamed = (source) => {
    const file = renamedFile(path.dirname(auditFile), source.dev, source.ino);
    if (file === null) return;
    let fd;
    try {
      fd = fs.openSync(file, 'r');
    } catch {
      // cannot be read: its rest is lost
      return;
    }
    try {
      feed(source, fd, fs.fstatSync(fd).size);
    } finally {
      fs.closeSync(fd);
    }
  };

  // A writer that opened the file just before the rename can still write into the renamed file.
  // That file stays open for a while and is read again on each tick before it is closed.
  let retired = [];
  const drainRetired = (force) => {
    const now = Date.now();
    const items = retired;
    retired = [];
    for (const item of items) {
      const last = force || now >= item.until;
      if (!last) retired.push(item);
      try {
        feed(item.source, item.fd, fs.fstatSync(item.fd).size);
      } catch {
        // best effort
      }
      if (last) fs.closeSync(item.fd);
    }
  };

  const poll = (limit) => {
    drainRetired(false);
    let st;
    try {
      st = fs.statSync(auditFile);
      if (!st.isFile()) throw new Error('not a file');
    } catch {
      // Gone, or not a file: the rest of a file that another process renamed is read first, then whatever appears here
      // next is read from its start. Inode numbers are reused on Linux, so the inode alone cannot tell.
      if (current.ino !== null) readRenamed(current);
      current = newSource(0);
      return;
    }
    const { size, dev, ino } = st;
    if (current.ino !== null && (ino !== current.ino || dev !== current.dev)) {
      readRenamed(current);
      current = newSource(0);
    }
    if (size < current.offset) current = newSource(0);
    current.dev = dev;
    current.ino = ino;
    if (size === current.offset && size <= limit) return;
    const fd = fs.openSync(auditFile, 'r');
    let handedOver = false;
    try {
      feed(current, fd, size);
      if (size > limit) {
        rotateAudit(auditFile, limit, undefined, () => {
          try {
            feed(current, fd, fs.fstatSync(fd).size);
            retired.push({ fd, source: current, until: Date.now() + RETIRE_MS });
            handedOver = true;
          } finally {
            current = newSource(0);
          }
        });
      }
    } finally {
      if (!handedOver) fs.closeSync(fd);
    }
  };

  const timer = setInterval(() => {
    try {
      poll(maxBytes);
    } catch {
      // a failed read is retried on the next tick
    }
  }, intervalMs);
  return {
    // read false: nothing is read any more, the renamed files held are closed.
    stop(read = true) {
      clearInterval(timer);
      if (!read) {
        for (const item of retired.splice(0)) fs.closeSync(item.fd);
        return;
      }
      try {
        poll(Infinity);
      } catch {
        // best effort
      }
      drainRetired(true);
    },
  };
}
