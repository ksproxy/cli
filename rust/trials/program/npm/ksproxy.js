#!/usr/bin/env -S node --disable-sigusr1
// Finds the program file in the package of this platform and becomes it, so that no node process stays beside it.
// Where process.execve is missing, it runs the program as a child and passes signals and the exit code on.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const NAME = '@example/tool';
const PLATFORMS = ['darwin-arm64', 'darwin-x64', 'linux-arm64', 'linux-x64'];
const PASSED = ['SIGINT', 'SIGTERM', 'SIGHUP', 'SIGQUIT', 'SIGUSR2'];
process.on('SIGUSR1', () => {});

function fail(text) {
  process.stderr.write(`ksptrial: ${text}\n`);
  process.exitCode = 1;
}

// What repairs this install, told by the folder that this script is in.
function repair() {
  const here = fileURLToPath(import.meta.url);
  // npx uses its folder again for the same words, whatever is missing in it.
  const cached = here.match(/^.*\/_npx\/[0-9a-f]+(?=\/)/);
  if (cached !== null) return `remove the folder ${cached[0]} and run npx again`;
  if (here.includes('/node_modules/.pnpm/') || here.includes('/yarn/')) return `install ${NAME} again with its optional packages`;
  if (here.includes(`/lib/node_modules/${NAME}/`)) return `run npm install -g ${NAME}`;
  return `run npm install --include=optional ${NAME} in this project`;
}

function programFile() {
  const platform = `${process.platform}-${process.arch}`;
  if (!PLATFORMS.includes(platform)) {
    fail(`no program file for ${platform}: there is one for ${PLATFORMS.slice(0, -1).join(', ')} and ${PLATFORMS.at(-1)} only`);
    return undefined;
  }
  const load = createRequire(import.meta.url);
  let manifest;
  let file;
  try {
    const where = load.resolve(`${NAME}-${platform}/package.json`);
    manifest = load(where);
    file = path.join(path.dirname(where), 'bin', 'ksproxy');
  } catch {
    // Not installed: said below.
  }
  if (file === undefined || !fs.existsSync(file)) {
    fail(`the program file for ${platform} is missing: ${repair()}, or use install.sh`);
    return undefined;
  }
  const { version } = load('../package.json');
  if (manifest.version !== version) {
    fail(`${NAME}-${platform} is version ${manifest.version} and ${NAME} is ${version}: ${repair()}, or use install.sh`);
    return undefined;
  }
  try {
    fs.accessSync(file, fs.constants.X_OK);
  } catch {
    fail(`cannot run ${file}: it has no run permission, or its disk is mounted noexec`);
    return undefined;
  }
  return file;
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
