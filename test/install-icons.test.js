import './guard.js';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import { syncBuiltinESMExports } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  fontsFolder, iconBytes, installIcons, ICON_ASSET, ICON_FILE,
} from '../src/start/screen/install-icons.js';
import { tempDir } from './temp.js';

// ksproxy start --interactive copies its font of icons into the fonts folder of the user. Every home here is a folder of
// the test: nothing is written into a real one.

const FONT = fs.readFileSync(path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'src', 'start-screen', 'icons.ttf'));
const BYTES = Buffer.from('a made-up font');

const world = () => {
  const home = tempDir('ksp-font-');
  return { home, env: { HOME: home } };
};
const linuxPath = (home) => path.join(home, '.local', 'share', 'fonts', ICON_FILE);
const install = (env, platform = 'linux', bytes = BYTES) => installIcons({ env, platform, bytes });
const listing = (dir) => fs.readdirSync(dir, { recursive: true }).sort();

test('the name of the file, and the bytes of the font of ksproxy by default, from the folder or from a program file', () => {
  assert.equal(ICON_FILE, 'ksproxy-icons.ttf');
  assert.deepEqual(iconBytes(), FONT);
  const assets = { getAsset: (key) => { assert.equal(key, ICON_ASSET); return Uint8Array.from(BYTES).buffer; } };
  assert.deepEqual(iconBytes(true, assets), BYTES);
});

test('macOS: ~/Library/Fonts, also with XDG_DATA_HOME set', () => {
  const { home, env } = world();
  const file = path.join(home, 'Library', 'Fonts', ICON_FILE);
  assert.equal(install({ ...env, XDG_DATA_HOME: path.join(home, 'data') }, 'darwin'), file);
  assert.deepEqual(fs.readFileSync(file), BYTES);
});

test('Linux: ~/.local/share/fonts, or $XDG_DATA_HOME/fonts when that is absolute', () => {
  const plain = world();
  assert.equal(install(plain.env), linuxPath(plain.home));
  const xdg = world();
  const data = path.join(xdg.home, 'data');
  assert.equal(install({ ...xdg.env, XDG_DATA_HOME: data }), path.join(data, 'fonts', ICON_FILE));
  for (const value of ['', 'data', './data']) {
    const w = world();
    assert.equal(install({ ...w.env, XDG_DATA_HOME: value }), linuxPath(w.home), value);
  }
});

test('the file has mode 0644 and a folder that was missing 0755, also under a tight umask, and no other file is left', () => {
  const { home, env } = world();
  const before = process.umask(0o077);
  try {
    install(env);
  } finally {
    process.umask(before);
  }
  const file = linuxPath(home);
  assert.equal(fs.statSync(file).mode & 0o777, 0o644);
  assert.equal(fs.statSync(path.dirname(file)).mode & 0o777, 0o755);
  assert.deepEqual(fs.readdirSync(path.dirname(file)), [ICON_FILE]);
});

test('a folder that exists keeps its mode', () => {
  const { home, env } = world();
  const folder = path.dirname(linuxPath(home));
  fs.mkdirSync(folder, { recursive: true });
  fs.chmodSync(folder, 0o700);
  assert.equal(install(env), linuxPath(home));
  assert.equal(fs.statSync(folder).mode & 0o777, 0o700);
});

test('another platform: nothing is done', () => {
  for (const platform of ['win32', 'freebsd']) {
    const { home, env } = world();
    assert.equal(install(env, platform), null);
    assert.equal(fontsFolder(platform, env), null);
    assert.deepEqual(listing(home), []);
  }
});

test('no home: nothing is done, on macOS and on Linux, but an absolute XDG_DATA_HOME needs none', () => {
  for (const env of [{}, { HOME: '' }, { HOME: 'home' }]) {
    assert.equal(fontsFolder('darwin', env), null);
    assert.equal(fontsFolder('linux', env), null);
    assert.equal(install(env), null);
    assert.equal(install(env, 'darwin'), null);
  }
  assert.equal(fontsFolder('linux', { XDG_DATA_HOME: '/data' }), '/data/fonts');
});

test('already there with the same bytes: not written again, and nothing is said', () => {
  const { home, env } = world();
  install(env);
  const file = linuxPath(home);
  const before = fs.statSync(file);
  fs.utimesSync(file, new Date(0), new Date(0));
  assert.equal(install(env), null);
  assert.equal(fs.statSync(file).mtimeMs, 0);
  assert.equal(fs.statSync(file).ino, before.ino);
});

test('a file of that name with other bytes is replaced', () => {
  const { home, env } = world();
  install(env, 'linux', Buffer.from('an older font'));
  assert.equal(install(env), linuxPath(home));
  assert.deepEqual(fs.readFileSync(linuxPath(home)), BYTES);
});

test('a symlink at the target, to a file or to nothing, and a folder there, stay as they are', () => {
  for (const make of [
    (file, home) => { fs.writeFileSync(path.join(home, 'other'), 'keep me'); fs.symlinkSync(path.join(home, 'other'), file); },
    (file, home) => fs.symlinkSync(path.join(home, 'gone'), file),
    (file) => fs.mkdirSync(file),
  ]) {
    const { home, env } = world();
    const file = linuxPath(home);
    fs.mkdirSync(path.dirname(file), { recursive: true });
    make(file, home);
    const was = listing(home);
    const link = fs.lstatSync(file).isSymbolicLink() ? fs.readlinkSync(file) : null;
    assert.equal(install(env), null);
    assert.deepEqual(listing(home), was);
    if (link !== null) assert.equal(fs.readlinkSync(file), link);
    if (fs.existsSync(path.join(home, 'other'))) assert.equal(fs.readFileSync(path.join(home, 'other'), 'utf8'), 'keep me');
  }
});

test('a fonts folder that cannot be made: nothing is said and nothing is thrown', () => {
  const { home, env } = world();
  fs.writeFileSync(path.join(home, '.local'), 'a file where the folder would be');
  assert.equal(install(env), null);
  assert.deepEqual(listing(home), ['.local']);
});

test('a fonts folder that cannot be written: nothing is said, nothing is thrown, no temporary file is left', { skip: process.getuid?.() === 0 }, () => {
  const { home, env } = world();
  const folder = path.dirname(linuxPath(home));
  fs.mkdirSync(folder, { recursive: true });
  fs.chmodSync(folder, 0o500);
  try {
    assert.equal(install(env), null);
    assert.deepEqual(fs.readdirSync(folder), []);
  } finally {
    fs.chmodSync(folder, 0o700);
  }
});

test('a rename that fails leaves no temporary file', () => {
  const { home, env } = world();
  const folder = path.dirname(linuxPath(home));
  const rename = fs.renameSync;
  fs.renameSync = () => { throw new Error('no rename'); };
  try {
    assert.equal(install(env), null);
  } finally {
    fs.renameSync = rename;
  }
  assert.deepEqual(fs.readdirSync(folder), []);
});

test('bytes that cannot be read: nothing is said and nothing is written', () => {
  const { home, env } = world();
  const bytes = () => { throw new Error('no asset'); };
  assert.equal(installIcons({ env, platform: 'linux', read: bytes }), null);
  assert.deepEqual(listing(home), []);
});

// Runs fn with fs[name] (or crypto[name]) replaced by with(original), for the named imports of a builtin as well.
function replaced(module, name, make, fn) {
  const original = module[name];
  module[name] = make(original);
  syncBuiltinESMExports();
  try {
    return fn();
  } finally {
    module[name] = original;
    syncBuiltinESMExports();
  }
}

test('the temporary file is opened new: a symlink planted at its path is neither written through nor removed', () => {
  const { home, env } = world();
  const folder = path.dirname(linuxPath(home));
  const victim = path.join(home, 'victim');
  fs.writeFileSync(victim, 'keep me');
  fs.mkdirSync(folder, { recursive: true });
  const planted = `${linuxPath(home)}.${process.pid}.${'ab'.repeat(6)}.tmp`;
  fs.symlinkSync(victim, planted);
  assert.equal(replaced(crypto, 'randomBytes', () => (size) => Buffer.alloc(size, 0xab), () => install(env)), null);
  assert.equal(fs.readFileSync(victim, 'utf8'), 'keep me');
  assert.equal(fs.readlinkSync(planted), victim);
});

test('a write that fails halfway leaves no temporary file', () => {
  const { home, env } = world();
  const half = (write) => (file, bytes, options) => {
    write(file, bytes.subarray(0, 1), options);
    throw Object.assign(new Error('disk full'), { code: 'ENOSPC' });
  };
  assert.equal(replaced(fs, 'writeFileSync', half, () => install(env)), null);
  assert.deepEqual(fs.readdirSync(path.dirname(linuxPath(home))), []);
});

test('the temporary file has mode 0644 from the start, also under an empty umask', () => {
  const { env } = world();
  const modes = [];
  const seen = (chmod) => (file, mode) => {
    if (file.endsWith('.tmp')) modes.push(fs.statSync(file).mode & 0o777);
    chmod(file, mode);
  };
  const before = process.umask(0);
  try {
    replaced(fs, 'chmodSync', seen, () => install(env));
  } finally {
    process.umask(before);
  }
  assert.deepEqual(modes, [0o644]);
});

test('each write has a temporary name of its own', () => {
  const names = [];
  const seen = (rename) => (from, to) => { names.push(path.basename(from)); rename(from, to); };
  replaced(fs, 'renameSync', seen, () => {
    install(world().env);
    install(world().env);
  });
  assert.equal(names.length, 2);
  assert.notEqual(names[0], names[1]);
});

test('a fifo at the target stays, and is not read', () => {
  const { home, env } = world();
  const file = linuxPath(home);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  assert.equal(spawnSync('mkfifo', [file]).status, 0);
  assert.equal(install(env), null);
  assert.ok(fs.lstatSync(file).isFIFO());
});

test('a file of another size is replaced without being read', () => {
  const { home, env } = world();
  install(env, 'linux', Buffer.from('short'));
  const file = linuxPath(home);
  const unread = (read) => (name, ...rest) => {
    if (name === file) throw new Error('read');
    return read(name, ...rest);
  };
  assert.equal(replaced(fs, 'readFileSync', unread, () => install(env)), file);
  assert.deepEqual(fs.readFileSync(file), BYTES);
});

test('a file of the same size with other bytes is replaced', () => {
  const { home, env } = world();
  install(env, 'linux', Buffer.alloc(BYTES.length, 1));
  assert.equal(install(env), linuxPath(home));
  assert.deepEqual(fs.readFileSync(linuxPath(home)), BYTES);
});
