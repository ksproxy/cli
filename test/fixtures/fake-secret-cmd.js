#!/usr/bin/env node
import { spawn } from 'node:child_process';
import fs from 'node:fs';

// A stand-in for a credential command, such as a password manager's read command. It is steered by its environment:
// FAKE_SECRET_PID_FILE, when set, gets its pid first, in one step (a rename), so that a test which sees the file can
// always read the pid and kill it while it runs. FAKE_SECRET_ENV_FILE, when set, gets the names of its own environment
// as a JSON list. Then it prints the bytes of FAKE_SECRET_OUT (base64, so that a test can send any bytes) on standard
// output, FAKE_SECRET_REPEAT times when set (one variable cannot hold more than 128 KiB), and the word asked on
// standard error, as a password manager writes its question there. FAKE_SECRET_LEFT_CHILD_MS, when set, leaves a
// child that holds standard output and prints -second-half there after that many milliseconds, then ends by itself;
// its pid goes to FAKE_SECRET_CHILD_PID_FILE. Last, it sleeps FAKE_SECRET_SLEEP_MS when set, or exits with
// FAKE_SECRET_EXIT (0 by default).
// Two more, for a test that changes the value between two runs and looks at the input of the command:
// FAKE_SECRET_OUT_FILE, when set, is a file whose bytes it prints in place of FAKE_SECRET_OUT, read again at each run;
// FAKE_SECRET_STDIN_FILE, when set, gets what its standard input is, from fs.fstatSync(0), as JSON: dev, ino, rdev
// and whether it is a character device, a FIFO, a socket or a file. FAKE_SECRET_WAIT_FILE, when set, makes it wait,
// after its pid file, while that file exists (it looks every 20 ms), so that a test holds a run in the middle.
const env = process.env;

if (env.FAKE_SECRET_STDIN_FILE) {
  const stat = fs.fstatSync(0);
  fs.writeFileSync(env.FAKE_SECRET_STDIN_FILE, JSON.stringify({
    dev: stat.dev,
    ino: stat.ino,
    rdev: stat.rdev,
    characterDevice: stat.isCharacterDevice(),
    fifo: stat.isFIFO(),
    socket: stat.isSocket(),
    file: stat.isFile(),
  }));
}

if (env.FAKE_SECRET_PID_FILE) {
  fs.writeFileSync(`${env.FAKE_SECRET_PID_FILE}.part`, String(process.pid));
  fs.renameSync(`${env.FAKE_SECRET_PID_FILE}.part`, env.FAKE_SECRET_PID_FILE);
}
while (env.FAKE_SECRET_WAIT_FILE && fs.existsSync(env.FAKE_SECRET_WAIT_FILE)) {
  await new Promise((resolve) => { setTimeout(resolve, 20); });
}
if (env.FAKE_SECRET_ENV_FILE) fs.writeFileSync(env.FAKE_SECRET_ENV_FILE, JSON.stringify(Object.keys(env)));

const once = env.FAKE_SECRET_OUT_FILE
  ? fs.readFileSync(env.FAKE_SECRET_OUT_FILE)
  : Buffer.from(env.FAKE_SECRET_OUT ?? '', 'base64');
const out = Buffer.concat(Array(Number(env.FAKE_SECRET_REPEAT ?? 1)).fill(once));
for (let at = 0; at < out.length;) at += fs.writeSync(1, out, at);
fs.writeSync(2, 'asked\n');

if (env.FAKE_SECRET_LEFT_CHILD_MS) {
  const late = `setTimeout(() => process.stdout.write('-second-half'), ${Number(env.FAKE_SECRET_LEFT_CHILD_MS)})`;
  const child = spawn(process.execPath, ['-e', late], { stdio: ['ignore', 'inherit', 'ignore'] });
  fs.writeFileSync(env.FAKE_SECRET_CHILD_PID_FILE, String(child.pid));
  child.unref();
}

if (env.FAKE_SECRET_SLEEP_MS) setTimeout(() => {}, Number(env.FAKE_SECRET_SLEEP_MS));
else process.exitCode = Number(env.FAKE_SECRET_EXIT ?? 0);
