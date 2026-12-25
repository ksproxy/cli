import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { rotateAudit } from '../src/log/audit.js';
import {
  MAX_LINE_BYTES, READ_BYTES, eachLine, renamedFile, startFollower,
} from '../src/log/log-follow.js';
import { waitFor } from './start-helpers.js';
import { tempDir } from './temp.js';

// The follower of a log, as the web page uses it: places, a file renamed by another process, long lines.

const line = (n, pad = 0) => `${JSON.stringify({ n, pad: 'x'.repeat(pad) })}\n`;

function follow(file, from, intervalMs = 20) {
  const got = [];
  const follower = startFollower(file, (entry, place) => got.push({ n: entry.n, place }), from, intervalMs);
  return { got, follower };
}

test('each entry comes with its place: device, inode and the byte where its line begins', async () => {
  const dir = tempDir('ks-follow-');
  const file = path.join(dir, 'audit.log');
  fs.writeFileSync(file, line(0));
  const st = fs.statSync(file);
  const { got, follower } = follow(file, { dev: st.dev, ino: st.ino, offset: st.size });
  try {
    fs.appendFileSync(file, line(1) + line(2, READ_BYTES));
    await waitFor(() => got.length === 2, 10000, 'the entries');
    assert.deepEqual(got.map((g) => g.n), [1, 2]);
    assert.deepEqual(got[0].place, { dev: st.dev, ino: st.ino, offset: st.size });
    assert.equal(got[1].place.offset, st.size + line(1).length);
  } finally {
    follower.stop();
  }
});

test('a file renamed by another process between two reads: its rest is read first, then the new file', async () => {
  const dir = tempDir('ks-follow-');
  const file = path.join(dir, 'audit.log');
  fs.writeFileSync(file, line(0));
  const st = fs.statSync(file);
  const { got, follower } = follow(file, { dev: st.dev, ino: st.ino, offset: st.size }, 100);
  try {
    fs.appendFileSync(file, line(1));
    fs.renameSync(file, path.join(dir, 'audit-20261216-000000.log'));
    fs.writeFileSync(file, line(2));
    await waitFor(() => got.length === 2, 10000, 'both');
    assert.deepEqual(got.map((g) => g.n), [1, 2]);
    assert.equal(got[0].place.ino, st.ino);
    assert.notEqual(got[1].place.ino, st.ino);
    assert.equal(got[1].place.offset, 0);
  } finally {
    follower.stop();
  }
});

test('a renamed file that cannot be read, or is gone, is left; the new file is read', { skip: typeof process.getuid === 'function' && process.getuid() === 0 }, async () => {
  const dir = tempDir('ks-follow-');
  const file = path.join(dir, 'audit.log');
  fs.writeFileSync(file, line(0));
  const { got, follower } = follow(file, fs.statSync(file).size, 100);
  try {
    fs.appendFileSync(file, line(1));
    const rotated = path.join(dir, 'audit-20261216-000000.log');
    fs.renameSync(file, rotated);
    fs.chmodSync(rotated, 0o000);
    fs.writeFileSync(file, line(2));
    await waitFor(() => got.length === 1, 10000, 'the new file');
    assert.deepEqual(got.map((g) => g.n), [2]);
  } finally {
    follower.stop();
  }
});

test('renamedFile: a link that leads nowhere is passed over', () => {
  const dir = tempDir('ks-follow-');
  fs.symlinkSync(path.join(dir, 'nothing'), path.join(dir, 'audit-20261216-000000.log'));
  fs.writeFileSync(path.join(dir, 'audit-20261215-000000.log'), '');
  const st = fs.statSync(path.join(dir, 'audit-20261215-000000.log'));
  assert.equal(renamedFile(dir, st.dev, st.ino), path.join(dir, 'audit-20261215-000000.log'));
  assert.equal(renamedFile(dir, st.dev, st.ino + 1), null);
});

test('a line longer than MAX_LINE_BYTES is dropped whole, and eachLine gives the end of the last whole line', () => {
  const dir = tempDir('ks-follow-');
  const file = path.join(dir, 'audit.log');
  const text = `${line(1)}${'y'.repeat(MAX_LINE_BYTES + 10)}\n${'z'.repeat(2 * MAX_LINE_BYTES)}\n${line(2)}{"n":3`;
  fs.writeFileSync(file, text);
  const fd = fs.openSync(file, 'r');
  try {
    const lines = [];
    const end = eachLine(fd, 0, fs.fstatSync(fd).size, (one, at) => lines.push([JSON.parse(one).n, at]));
    assert.deepEqual(lines, [[1, 0], [2, text.lastIndexOf(line(2))]]);
    assert.equal(end, text.length - '{"n":3'.length);
    // A size past the end of the file, as when it was cut meanwhile: the read ends there.
    assert.equal(eachLine(fd, 0, text.length + 100, () => {}), end);
  } finally {
    fs.closeSync(fd);
  }
});

test('a file renamed by another process with no new file yet: its rest is read, then the new file when it comes', async () => {
  const dir = tempDir('ks-follow-');
  const file = path.join(dir, 'audit.log');
  fs.writeFileSync(file, line(0));
  const { got, follower } = follow(file, 0, 30);
  try {
    await waitFor(() => got.length === 1, 10000, 'the first');
    fs.appendFileSync(file, line(1) + line(2));
    rotateAudit(file, 1);
    await new Promise((resolve) => { setTimeout(resolve, 150); });
    fs.appendFileSync(file, line(3));
    await waitFor(() => got.length === 4, 10000, 'all');
    assert.deepEqual(got.map((g) => g.n), [0, 1, 2, 3]);
  } finally {
    follower.stop();
  }
});

test('stop(false) reads nothing more and closes the renamed files it holds', async () => {
  const dir = tempDir('ks-follow-');
  const file = path.join(dir, 'audit.log');
  fs.writeFileSync(file, '');
  const got = [];
  const follower = startFollower(file, (entry) => got.push(entry.n), 0, 20, 300);
  fs.appendFileSync(file, line(1, 400));
  await waitFor(() => got.length === 1 && !fs.existsSync(file), 10000, 'the rotation');
  const [rotated] = fs.readdirSync(dir);
  fs.appendFileSync(path.join(dir, rotated), line(2));
  fs.writeFileSync(file, line(3));
  follower.stop(false);
  await new Promise((resolve) => { setTimeout(resolve, 80); });
  assert.deepEqual(got, [1]);
});
