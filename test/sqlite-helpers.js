import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { tempDir } from './temp.js';

// A world for the sqlite kind: a temporary folder with the stand-in sqlite3 behind a wrapper of its own (bin/sqlite3),
// its steering and record folder (ctl), a home, a state and a configuration folder, and a database file of made-up
// bytes. The variable that names the program is built from parts.

export const fakeSqlite3 = fileURLToPath(new URL('./fixtures/fake-sqlite3.js', import.meta.url));
export const SQLITE3_KEY = ['KSPROXY', 'SQLITE3'].join('_');
export const STATE_KEY = ['KSPROXY', 'STATE', 'DIR'].join('_');
export const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
export const FIXED = ['-init', '/dev/null', '-safe', '-bail', '-batch'];
export const VERSION_ARGS = ['-init', '/dev/null', '--version'];

// The wrapper that runs the stand-in with its folder: a test can write several, one per folder.
export function writeWrapper(program, ctl) {
  fs.mkdirSync(path.dirname(program), { recursive: true });
  fs.mkdirSync(ctl, { recursive: true });
  fs.writeFileSync(program, `#!/bin/sh\nexport FAKE_SQLITE3_DIR='${ctl}'\nexec '${process.execPath}' '${fakeSqlite3}' "$@"\n`, { mode: 0o755 });
  return program;
}

// What the stand-in of a folder recorded, and how to steer it.
export function steering(ctl) {
  return {
    ctl,
    reply(value) {
      fs.writeFileSync(path.join(ctl, 'reply.json'), JSON.stringify(value));
    },
    calls() {
      const file = path.join(ctl, 'calls.log');
      return fs.existsSync(file) ? fs.readFileSync(file, 'utf8').trim().split('\n').map((line) => JSON.parse(line)) : [];
    },
    pid() {
      const file = path.join(ctl, 'pid');
      return fs.existsSync(file) ? Number(fs.readFileSync(file, 'utf8')) : null;
    },
  };
}

export function sqliteWorld(prefix = 'ks-sqlite-') {
  const base = fs.realpathSync(tempDir(prefix));
  const ctl = path.join(base, 'ctl');
  const program = writeWrapper(path.join(base, 'bin', 'sqlite3'), ctl);
  const home = path.join(base, 'home');
  fs.mkdirSync(home);
  const data = path.join(base, 'data');
  fs.mkdirSync(data);
  const file = path.join(data, 'shop.db');
  fs.writeFileSync(file, 'made-up database bytes\n');
  const env = {
    PATH: `${path.dirname(program)}:${process.env.PATH}`,
    HOME: home,
    [STATE_KEY]: path.join(base, 'st'),
    [CONFIG_KEY]: path.join(base, 'cfg'),
  };
  return {
    base, program, home, data, file, env, ...steering(ctl),
  };
}
