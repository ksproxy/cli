#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';

// A stand-in for sqlite3. FAKE_SQLITE3_DIR names the folder of one test's stand-in (the wrapper that sqliteWorld of
// test/sqlite-helpers.js writes sets it). Each start reads its standard input to the end, then appends one JSON line to
// calls.log in that folder: its arguments, every byte it read, what its standard input was, its HOME and its working
// folder. reply.json in that folder, when there is one, says what it does next: { version, run }, each
// { stdout, stderr, code }, version for a start with --version and run for any other. Either may also have hold: true:
// it writes its pid to the file pid, prints its stdout, if it has one, and waits until it is killed, so that a test
// never kills it while it ends (and writes its coverage). Without a reply, --version prints the version 3.45.1 and a
// run prints 1, each with the exit code 0.
const DEFAULT_VERSION = '3.45.1 2024-01-30 16:01:20 0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef (64-bit)\n';
const dir = process.env.FAKE_SQLITE3_DIR;
const argv = process.argv.slice(2);

function stdinKind() {
  const stat = fs.fstatSync(0);
  if (stat.isFIFO() || stat.isSocket()) return 'pipe';
  return stat.isCharacterDevice() ? 'character device' : 'other';
}

function reply() {
  const file = path.join(dir, 'reply.json');
  return fs.existsSync(file) ? JSON.parse(fs.readFileSync(file, 'utf8')) : {};
}

const kind = stdinKind();
const chunks = [];
process.stdin.on('data', (chunk) => chunks.push(chunk));
process.stdin.on('end', () => {
  const stdin = Buffer.concat(chunks).toString('utf8');
  fs.appendFileSync(path.join(dir, 'calls.log'), `${JSON.stringify({
    argv, stdin, stdinKind: kind, home: process.env.HOME, cwd: process.cwd(),
  })}\n`);
  const isVersion = argv.includes('--version');
  const steer = (isVersion ? reply().version : reply().run) ?? {};
  if (steer.hold === true) {
    // The pid first: on Linux a write to a full pipe blocks until the reader reads it.
    fs.writeFileSync(path.join(dir, 'pid.part'), String(process.pid));
    fs.renameSync(path.join(dir, 'pid.part'), path.join(dir, 'pid'));
    if (steer.stdout !== undefined) process.stdout.write(steer.stdout);
    setInterval(() => {}, 60000);
    return;
  }
  process.stdout.write(steer.stdout ?? (isVersion ? DEFAULT_VERSION : '1\n'));
  process.stderr.write(steer.stderr ?? '');
  process.exitCode = steer.code ?? 0;
});
