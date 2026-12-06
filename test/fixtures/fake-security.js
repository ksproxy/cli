#!/usr/bin/env node
import fs from 'node:fs';

// A stand-in for the macOS program security, for the keychain of the store. It is steered by its environment:
// FAKE_KEYCHAIN_FILE is a JSON file of the items it holds, { "SERVICE ACCOUNT": "VALUE" }, and FAKE_KEYCHAIN_LOG, when
// set, gets one JSON line per call with its arguments and its standard input. FAKE_KEYCHAIN_ENV_LOG, when set, gets one
// JSON line per call with the names of its own environment. With FAKE_KEYCHAIN_MODE=unreachable it
// exits 36, as security does without a desktop session. It answers two calls:
//   find-generic-password -s S -a A -w   prints the item and a line end, or exits 44 when there is none;
//   -i                                   reads lines add-generic-password -U -s S -a A -w VALUE from standard input.
// The items file is changed under a lock file, so that two calls at once never lose an item.
const env = process.env;
const args = process.argv.slice(2);
const stdin = args[0] === '-i' ? fs.readFileSync(0, 'utf8') : '';
if (env.FAKE_KEYCHAIN_ENV_LOG) fs.appendFileSync(env.FAKE_KEYCHAIN_ENV_LOG, `${JSON.stringify(Object.keys(env))}\n`);
if (env.FAKE_KEYCHAIN_LOG) fs.appendFileSync(env.FAKE_KEYCHAIN_LOG, `${JSON.stringify({ program: 'security', args, stdin })}\n`);
if (env.FAKE_KEYCHAIN_MODE === 'unreachable') process.exit(36);

const file = env.FAKE_KEYCHAIN_FILE;
const items = () => (fs.existsSync(file) ? JSON.parse(fs.readFileSync(file, 'utf8')) : {});
const option = (words, flag) => words[words.indexOf(flag) + 1];

function locked(fn) {
  const lock = `${file}.lock`;
  const deadline = Date.now() + 10000;
  for (;;) {
    try {
      fs.writeFileSync(lock, '', { flag: 'wx' });
      break;
    } catch {
      if (Date.now() > deadline) process.exit(5);
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 5);
    }
  }
  try {
    fn();
  } finally {
    fs.rmSync(lock, { force: true });
  }
}

if (args[0] === 'find-generic-password') {
  const value = items()[`${option(args, '-s')} ${option(args, '-a')}`];
  if (value === undefined) process.exit(44);
  process.stdout.write(`${value}\n`);
} else if (args[0] === '-i') {
  locked(() => {
    const all = items();
    for (const line of stdin.split('\n').filter(Boolean)) {
      const words = line.split(' ');
      all[`${option(words, '-s')} ${option(words, '-a')}`] = option(words, '-w');
    }
    fs.writeFileSync(`${file}.part`, JSON.stringify(all));
    fs.renameSync(`${file}.part`, file);
  });
} else {
  process.exit(2);
}
