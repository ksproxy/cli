#!/usr/bin/env node
import fs from 'node:fs';

// A stand-in for the Linux program secret-tool, for the keychain of the store. It is steered by its environment:
// FAKE_KEYCHAIN_FILE is a JSON file of the items it holds, { "SERVICE ACCOUNT": "VALUE" }, and FAKE_KEYCHAIN_LOG, when
// set, gets one JSON line per call with its arguments and its standard input. FAKE_KEYCHAIN_ENV_LOG, when set, gets one
// JSON line per call with the names of its own environment. With FAKE_KEYCHAIN_MODE=unreachable it
// writes a message on standard error and exits 1, as secret-tool does without a session bus. It answers two calls:
//   lookup service S account A               prints the item, with no line end, or exits 1 and prints nothing
//                                            when there is none;
//   store --label=L service S account A      takes the value from standard input.
// The items file is changed under a lock file, so that two calls at once never lose an item.
const env = process.env;
const args = process.argv.slice(2);
const stdin = args[0] === 'store' ? fs.readFileSync(0, 'utf8') : '';
if (env.FAKE_KEYCHAIN_ENV_LOG) fs.appendFileSync(env.FAKE_KEYCHAIN_ENV_LOG, `${JSON.stringify(Object.keys(env))}\n`);
if (env.FAKE_KEYCHAIN_LOG) fs.appendFileSync(env.FAKE_KEYCHAIN_LOG, `${JSON.stringify({ program: 'secret-tool', args, stdin })}\n`);
if (env.FAKE_KEYCHAIN_MODE === 'unreachable') {
  process.stderr.write('secret-tool: Cannot autolaunch D-Bus without X11 $DISPLAY\n');
  process.exit(1);
}

const file = env.FAKE_KEYCHAIN_FILE;
const items = () => (fs.existsSync(file) ? JSON.parse(fs.readFileSync(file, 'utf8')) : {});
const attribute = (name) => args[args.indexOf(name) + 1];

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

if (args[0] === 'lookup') {
  const value = items()[`${attribute('service')} ${attribute('account')}`];
  if (value === undefined) process.exit(1);
  process.stdout.write(value);
} else if (args[0] === 'store') {
  locked(() => {
    const all = items();
    all[`${attribute('service')} ${attribute('account')}`] = stdin;
    fs.writeFileSync(`${file}.part`, JSON.stringify(all));
    fs.renameSync(`${file}.part`, file);
  });
} else {
  process.exit(2);
}
