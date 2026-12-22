#!/usr/bin/env -S node --disable-sigusr1
// Finds the program file in the package of this platform and becomes it, so that no node process stays beside it.
// Where process.execve is missing, it runs the program as a child and passes signals and the exit code on.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';

const NAME = '@example/tool';
const PASSED = ['SIGINT', 'SIGTERM', 'SIGHUP', 'SIGQUIT', 'SIGUSR2'];
process.on('SIGUSR1', () => {});

function fail(text) {
  process.stderr.write(`ksptrial: ${text}\n`);
  process.exitCode = 1;
}

function programFile() {
  const platform = `${process.platform}-${process.arch}`;
  try {
    const file = createRequire(import.meta.url).resolve(`${NAME}-${platform}/bin/ksproxy`);
    fs.accessSync(file, fs.constants.X_OK);
    return file;
  } catch {
    fail(`the program file for ${platform} is missing: run npm install -g ${NAME} without --omit=optional, or use install.sh`);
    return undefined;
  }
}

function asChild(file, args) {
  const child = spawn(file, args, { stdio: 'inherit' });
  const pass = PASSED.map((signal) => [signal, () => child.kill(signal)]);
  for (const [signal, handler] of pass) process.on(signal, handler);
  child.on('error', (error) => fail(`cannot start ${file}: ${error.message}`));
  child.on('exit', (code, signal) => {
    for (const [name, handler] of pass) process.off(name, handler);
    if (signal === null) {
      process.exitCode = code;
      return;
    }
    // Ends the same way as the program did; the number is for a signal that node ignores.
    process.exitCode = 128 + os.constants.signals[signal];
    process.removeAllListeners(signal);
    process.kill(process.pid, signal);
  });
}

const file = programFile();
if (file !== undefined) {
  const args = process.argv.slice(2);
  if (typeof process.execve === 'function') process.execve(file, [file, ...args], process.env);
  else asChild(file, args);
}
