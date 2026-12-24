#!/usr/bin/env -S node --disable-sigusr1
// The bin of the npm package of the Rust version: finds the program file in the package of this platform and becomes it,
// so that no node process stays beside it. Where process.execve is missing, it starts the program as a child, passes
// signals on and ends as the program did.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';

const PASSED = ['SIGINT', 'SIGTERM', 'SIGHUP', 'SIGQUIT', 'SIGUSR2'];
process.on('SIGUSR1', () => {});

function fail(text) {
  process.stderr.write(`ksproxy: ${text}\n`);
  process.exitCode = 1;
}

function programFile(platform) {
  try {
    const manifest = createRequire(import.meta.url).resolve(`@ksproxy/cli-${platform}/package.json`);
    const file = path.join(path.dirname(manifest), 'bin', 'ksproxy');
    return fs.existsSync(file) ? file : undefined;
  } catch {
    return undefined;
  }
}

// Asked before execve, which would end node with a stack trace where the file cannot be run.
function refusal(file) {
  try {
    fs.accessSync(file, fs.constants.X_OK);
    return undefined;
  } catch (error) {
    return error.code;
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
    // The number is for a signal that node ignores.
    process.exitCode = 128 + os.constants.signals[signal];
    process.kill(process.pid, signal);
  });
}

const platform = `${process.platform}-${process.arch}`;
const file = programFile(platform);
const refused = file === undefined ? undefined : refusal(file);
if (file === undefined) {
  fail(`the program file for ${platform} is missing: run npm install -g @ksproxy/cli without --omit=optional, or use install.sh`);
} else if (refused !== undefined) {
  fail(`cannot start ${file}: it cannot be run (${refused})`);
} else if (typeof process.execve === 'function') {
  process.execve(file, [file, ...process.argv.slice(2)], process.env);
} else {
  asChild(file, process.argv.slice(2));
}
