import test, { after, before } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { spawn, spawnSync } from 'node:child_process';
import { KINDS } from '../src/kinds/index.js';
import { InventoryError, sampleInventory, validateInventory } from '../src/inventory/inventory.js';
import { checkFileRoots } from '../src/inventory/checks.js';
import { fileRootsRefusal } from '../src/kinds/engines/file-roots.js';
import { FOLDER_HOLDS_PROTECTED } from '../src/kinds/local/folder.js';
import { tempDir } from './temp.js';

// fileRoots: the folders a command may read data files from, a key of every kind of target, and the one check of a
// path against them. Everything lives in a temporary folder with its own home, state and config folders.
const STATE_KEY = ['KSPROXY', 'STATE', 'DIR'].join('_');
const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const FLAG = '--from-file';

// sqlite has no sample: an entry of the test stands in for it.
const SAMPLE = { ...sampleInventory().targets, sqlite: [{ name: 'shop', file: '/srv/shop/shop.db' }] };

let base;
let home;
let data;
let env;
let savedHome;
let server;

before(async () => {
  savedHome = process.env.HOME;
  base = fs.realpathSync(tempDir('ks-fr-'));
  home = path.join(base, 'home');
  data = path.join(base, 'data');
  fs.mkdirSync(home);
  fs.mkdirSync(path.join(base, 'st'));
  fs.mkdirSync(path.join(base, 'cfg'));
  fs.mkdirSync(path.join(data, 'root', 'sub', 'deep'), { recursive: true });
  fs.mkdirSync(path.join(data, 'other'));
  fs.writeFileSync(path.join(data, 'root', 'app.properties'), 'a=1\n');
  fs.writeFileSync(path.join(data, 'root', 'sub', 'b.txt'), 'b\n');
  fs.writeFileSync(path.join(data, 'root', 'sub', 'deep', 'c.txt'), 'c\n');
  fs.writeFileSync(path.join(data, 'other', 'x.txt'), 'x\n');
  fs.writeFileSync(path.join(home, 'h.txt'), 'h\n');
  process.env.HOME = home;
  env = { [STATE_KEY]: path.join(base, 'st'), [CONFIG_KEY]: path.join(base, 'cfg') };
});

after(async () => {
  if (server !== undefined) await new Promise((resolve) => server.close(resolve));
  if (savedHome === undefined) delete process.env.HOME;
  else process.env.HOME = savedHome;
  fs.rmSync(base, { recursive: true, force: true });
});

const at = (...parts) => path.join(data, ...parts);
const check = (given, roots, options = {}) => fileRootsRefusal(FLAG, given, roots, { protectedList: [], env, ...options });

const NO_ROOTS = { reason: '--from-file is refused: this target has no "fileRoots"', short: 'no fileRoots' };
const UNKNOWN = { reason: '--from-file is refused: the files that ksproxy protects could not be worked out', short: '--from-file: protection unknown' };
const OUTSIDE = { reason: '--from-file path is outside the "fileRoots" of this target', short: '--from-file: outside fileRoots' };
const NEITHER = { reason: '--from-file must name a file or a folder inside the "fileRoots" of this target', short: '--from-file: not a file or folder' };
const LINKED = { reason: '--from-file is refused: the folder has a symbolic link directly in it', short: '--from-file: link in folder' };
const NOT_ABSOLUTE = { reason: '--from-file needs an absolute path without a ".." part', short: '--from-file: not an absolute path' };
const secretName = (name) => ({ reason: `--from-file is refused: "${name}" looks like a file that holds secrets`, short: '--from-file: secret-looking name' });
const PSEUDO = { reason: '--from-file path must not pass through "/proc", "/dev" or "/sys"', short: '--from-file: /proc, /dev or /sys' };
const missing = (given) => ({ reason: `--from-file path not found: "${given}"`, short: '--from-file: not found' });
const unusable = (problem) => ({
  reason: `--from-file is refused: the "fileRoots" folder that holds this path cannot be used: ${problem}`, short: '--from-file: unusable fileRoots',
});

test('the test home is the temporary one', () => {
  assert.equal(os.homedir(), home);
});

test('checkFileRoots: none, a list, ~/ expanded, empty and repeated lists, and the four errors', () => {
  assert.equal(checkFileRoots(undefined, 'ssh "web1"'), undefined);
  assert.deepEqual(checkFileRoots([], 'ssh "web1"'), []);
  assert.deepEqual(checkFileRoots(['/srv/a', '~/b', '/srv/a'], 'ssh "web1"'), ['/srv/a', path.join(home, 'b'), '/srv/a']);
  const many = Array.from({ length: 300 }, (_, i) => `/srv/r${i}`);
  assert.deepEqual(checkFileRoots(many, 'ssh "web1"'), many);
  const rows = [
    ['/srv/a', 'ssh "web1": fileRoots: must be an array'],
    [{ a: '/srv' }, 'ssh "web1": fileRoots: must be an array'],
    [null, 'ssh "web1": fileRoots: must be an array'],
    [['/srv/a', 5], 'ssh "web1": fileRoots[1]: must be a non-empty path'],
    [[''], 'ssh "web1": fileRoots[0]: must be a non-empty path'],
    [['/srv/a', '/srv/b', 'rel/dir'], 'ssh "web1": fileRoots[2]: must be an absolute path or start with "~/"'],
    [['~shop/x'], 'ssh "web1": fileRoots[0]: must be an absolute path or start with "~/"'],
  ];
  for (const [value, message] of rows) {
    assert.throws(() => checkFileRoots(value, 'ssh "web1"'), (err) => err instanceof InventoryError && err.message === message, message);
  }
});

test('every kind accepts fileRoots, expands ~/, keeps the list on the target, and keeps no such field without the key', () => {
  const kinds = KINDS.map((kind) => kind.key);
  const raw = (fileRoots) => Object.fromEntries(kinds.map((key) => [key, SAMPLE[key].map((entry) => ({ ...entry, fileRoots }))]));
  const roots = ['/srv/shop/config', '~/shop/data'];
  const validated = validateInventory(raw(roots));
  const plain = validateInventory(Object.fromEntries(kinds.map((key) => [key, SAMPLE[key]])));
  const empty = validateInventory(raw([]));
  for (const key of kinds) {
    assert.ok(validated[key].length > 0, key);
    for (const target of validated[key]) assert.deepEqual(target.fileRoots, ['/srv/shop/config', path.join(home, 'shop', 'data')], key);
    for (const target of plain[key]) assert.equal(Object.hasOwn(target, 'fileRoots'), false, key);
    for (const target of empty[key]) assert.deepEqual(target.fileRoots, [], key);
  }
});

test('every kind refuses a fileRoots that is not a list of absolute paths with the same texts', () => {
  for (const kind of KINDS) {
    const entry = SAMPLE[kind.key][0];
    const where = `${kind.key} "${entry.name}"`;
    const rows = [
      ['/srv', `${where}: fileRoots: must be an array`],
      [['/srv', 7], `${where}: fileRoots[1]: must be a non-empty path`],
      [[''], `${where}: fileRoots[0]: must be a non-empty path`],
      [['relative/dir'], `${where}: fileRoots[0]: must be an absolute path or start with "~/"`],
    ];
    for (const [fileRoots, message] of rows) {
      assert.throws(
        () => validateInventory({ [kind.key]: [{ ...entry, fileRoots }] }),
        (err) => err instanceof InventoryError && err.message === message,
        message,
      );
    }
  }
});

test('fileRootsRefusal: no roots, then the protected files, come first', () => {
  const file = at('root', 'app.properties');
  for (const roots of [undefined, null, '/srv', []]) assert.deepEqual(check(file, roots), NO_ROOTS, `${roots}`);
  assert.deepEqual(fileRootsRefusal('--from_file', file, []), {
    reason: '--from_file is refused: this target has no "fileRoots"', short: 'no fileRoots',
  });
  assert.deepEqual(check(file, [at('root')], { protectedList: undefined }), UNKNOWN);
  assert.deepEqual(check(file, [at('root')], { protectedList: 'x' }), UNKNOWN);
  assert.deepEqual(check(file, [at('root')], { protectedProblem: true }), UNKNOWN);
  assert.deepEqual(check(at('root', 'missing'), [at('root')], { protectedProblem: true }), UNKNOWN);
  assert.deepEqual(check(file, [at('root')], { protectedProblem: false }), null);
});

test('fileRootsRefusal: a file, a folder, the root itself and a file under a subfolder are accepted', () => {
  const roots = [at('root')];
  assert.equal(check(at('root', 'app.properties'), roots), null);
  assert.equal(check(at('root', 'sub'), roots), null);
  assert.equal(check(at('root'), roots), null);
  assert.equal(check(`${at('root')}/`, roots), null);
  assert.equal(check(at('root', 'sub', 'deep', 'c.txt'), roots), null);
  assert.deepEqual(check(`${at('root')}/sub/../app.properties`, roots), NOT_ABSOLUTE);
});

test('fileRootsRefusal: a path that does not exist, and a path outside every root', () => {
  const roots = [at('root')];
  assert.deepEqual(check(at('root', 'nope.txt'), roots), missing(at('root', 'nope.txt')));
  assert.deepEqual(check('nope-ks/x.txt', roots), NOT_ABSOLUTE);
  assert.deepEqual(check(at('other', 'x.txt'), roots), OUTSIDE);
  assert.deepEqual(check(`${at('root')}/../other/x.txt`, roots), NOT_ABSOLUTE);
  assert.deepEqual(check(data, roots), OUTSIDE);
  // A folder whose name only starts with the root's name is not inside it.
  fs.mkdirSync(at('root-more'), { recursive: true });
  fs.writeFileSync(at('root-more', 'y.txt'), 'y\n');
  assert.deepEqual(check(at('root-more', 'y.txt'), roots), OUTSIDE);
});

test('fileRootsRefusal: links are judged by their real path', () => {
  const dir = at('links');
  fs.mkdirSync(path.join(dir, 'root'), { recursive: true });
  fs.writeFileSync(path.join(dir, 'root', 'real.txt'), 'r\n');
  fs.writeFileSync(path.join(dir, 'away.txt'), 'w\n');
  // In the root a link to a file in the root, and a link that leaves the roots: each a file that stands alone.
  fs.mkdirSync(path.join(dir, 'root', 'in'));
  fs.symlinkSync(path.join(dir, 'root', 'real.txt'), path.join(dir, 'root', 'in', 'inner.txt'));
  fs.mkdirSync(path.join(dir, 'root', 'out'));
  fs.symlinkSync(path.join(dir, 'away.txt'), path.join(dir, 'root', 'out', 'leak.txt'));
  fs.symlinkSync(path.join(dir, 'root'), path.join(dir, 'rootlink'));
  const roots = [path.join(dir, 'root')];
  assert.equal(check(path.join(dir, 'root', 'in', 'inner.txt'), roots), null);
  assert.deepEqual(check(path.join(dir, 'root', 'out', 'leak.txt'), roots), OUTSIDE);
  // A root that is a link holds what its real folder holds, by either name.
  assert.equal(check(path.join(dir, 'root', 'real.txt'), [path.join(dir, 'rootlink')]), null);
  assert.equal(check(path.join(dir, 'rootlink', 'real.txt'), [path.join(dir, 'rootlink')]), null);
  assert.equal(check(path.join(dir, 'rootlink', 'real.txt'), roots), null);
  // A dangling link does not exist.
  fs.symlinkSync(path.join(dir, 'gone.txt'), path.join(dir, 'root', 'in', 'dangling.txt'));
  assert.deepEqual(check(path.join(dir, 'root', 'in', 'dangling.txt'), roots), missing(path.join(dir, 'root', 'in', 'dangling.txt')));
});

test('fileRootsRefusal: two roots, a root that does not exist, and nested roots where only the inner one is usable', () => {
  const file = at('root', 'app.properties');
  assert.equal(check(file, [at('other'), at('root')]), null);
  assert.equal(check(at('other', 'x.txt'), [at('other'), at('root')]), null);
  assert.deepEqual(check(file, [at('nowhere')]), OUTSIDE);
  assert.equal(check(file, [at('nowhere'), at('root')]), null);
  // The outer root holds a protected file, so only the inner root may be used.
  const kept = at('other', 'x.txt');
  const outer = data;
  assert.deepEqual(check(file, [outer], { protectedList: [kept] }), unusable(FOLDER_HOLDS_PROTECTED));
  assert.equal(check(file, [outer, at('root')], { protectedList: [kept] }), null);
  assert.equal(check(file, [at('root'), outer], { protectedList: [kept] }), null);
  assert.deepEqual(check(kept, [outer, at('root')], { protectedList: [kept] }), unusable(FOLDER_HOLDS_PROTECTED));
});

test('fileRootsRefusal: a root that the folder rule of a local target refuses holds nothing the agent may send', () => {
  const file = at('root', 'app.properties');
  // The filesystem root, the home folder and a folder above home are too broad.
  assert.deepEqual(check(file, ['/']), unusable('folder is too broad: choose a project folder, not "/"'));
  assert.deepEqual(check(path.join(home, 'h.txt'), [home]), unusable(`folder is too broad: choose a project folder, not "${home}"`));
  assert.deepEqual(check(file, [base]), unusable(`folder is too broad: choose a project folder, not "${base}"`));
  // The first root that holds the path names the problem.
  assert.deepEqual(check(file, [base, '/']), unusable(`folder is too broad: choose a project folder, not "${base}"`));
  assert.deepEqual(check(file, ['/', base]), unusable('folder is too broad: choose a project folder, not "/"'));
  // A root inside ksproxy's own folders, or one that holds them.
  const own = path.join(env[STATE_KEY], 'files');
  fs.mkdirSync(own);
  fs.writeFileSync(path.join(own, 'f.txt'), 'f\n');
  assert.deepEqual(check(path.join(own, 'f.txt'), [own]), unusable("folder overlaps ksproxy's own files"));
  const holder = path.join(base, 'holder');
  fs.mkdirSync(holder);
  fs.writeFileSync(path.join(holder, 'f.txt'), 'f\n');
  assert.deepEqual(
    check(path.join(holder, 'f.txt'), [holder], { env: { [STATE_KEY]: path.join(holder, 'st'), [CONFIG_KEY]: env[CONFIG_KEY] } }),
    unusable("folder overlaps ksproxy's own files"),
  );
  // A root that holds a file that ksproxy protects, named in the list as written or by a link to it.
  assert.deepEqual(check(file, [at('root')], { protectedList: [at('root', 'sub', 'b.txt')] }), unusable(FOLDER_HOLDS_PROTECTED));
  fs.symlinkSync(at('root', 'sub', 'b.txt'), path.join(base, 'kept-link'));
  assert.deepEqual(check(file, [at('root')], { protectedList: [path.join(base, 'kept-link')] }), unusable(FOLDER_HOLDS_PROTECTED));
  assert.equal(check(file, [at('root')], { protectedList: [at('other', 'x.txt')] }), null);
});

test('fileRootsRefusal: only a regular file or a folder may be named', async () => {
  const dir = at('odd');
  fs.mkdirSync(dir);
  const fifo = path.join(dir, 'pipe');
  assert.equal(spawnSync('mkfifo', [fifo]).status, 0);
  assert.deepEqual(check(fifo, [dir]), NEITHER);
  const socket = path.join(dir, 's.sock');
  server = net.createServer();
  await new Promise((resolve) => server.listen(socket, resolve));
  assert.deepEqual(check(socket, [dir]), NEITHER);
  // A file whose type cannot be read counts as neither.
  const file = at('root', 'app.properties');
  assert.deepEqual(check(file, [at('root')], { statSync: () => { throw new Error('stat failed'); } }), NEITHER);
});

test('fileRootsRefusal: a folder with a link directly in it is refused, a link deeper down is not looked at', () => {
  const dir = at('folders');
  fs.mkdirSync(path.join(dir, 'flat'), { recursive: true });
  fs.writeFileSync(path.join(dir, 'flat', 'a.txt'), 'a\n');
  fs.mkdirSync(path.join(dir, 'flat', 'nested', 'deeper'), { recursive: true });
  fs.symlinkSync(path.join(dir, 'flat', 'a.txt'), path.join(dir, 'flat', 'nested', 'deeper', 'l.txt'));
  fs.symlinkSync(path.join(dir, 'flat', 'a.txt'), path.join(dir, 'flat', 'nested', 'l2.txt'));
  fs.mkdirSync(path.join(dir, 'linked'));
  fs.writeFileSync(path.join(dir, 'linked', 'a.txt'), 'a\n');
  fs.symlinkSync(path.join(dir, 'linked', 'a.txt'), path.join(dir, 'linked', 'b.txt'));
  fs.mkdirSync(path.join(dir, 'dirlinked'));
  fs.symlinkSync(path.join(dir, 'flat'), path.join(dir, 'dirlinked', 'sub'));
  const roots = [dir];
  assert.equal(check(path.join(dir, 'flat'), roots), null);
  assert.deepEqual(check(path.join(dir, 'flat', 'nested', 'deeper'), roots), LINKED);
  assert.deepEqual(check(path.join(dir, 'flat', 'nested'), roots), LINKED);
  assert.deepEqual(check(path.join(dir, 'linked'), roots), LINKED);
  assert.deepEqual(check(path.join(dir, 'dirlinked'), roots), LINKED);
  // The file that a link names may still be named by itself.
  assert.equal(check(path.join(dir, 'linked', 'a.txt'), roots), null);
  // The root itself is a folder like any other.
  assert.deepEqual(check(path.join(dir, 'linked'), [path.join(dir, 'linked')]), LINKED);
});

test('fileRootsRefusal: a folder that cannot be listed is refused as neither a file nor a folder', { skip: process.getuid?.() === 0 }, () => {
  const dir = at('locked-root');
  const locked = path.join(dir, 'locked');
  fs.mkdirSync(locked, { recursive: true });
  fs.writeFileSync(path.join(locked, 'a.txt'), 'a\n');
  fs.chmodSync(locked, 0o300);
  try {
    assert.deepEqual(check(locked, [dir]), NEITHER);
  } finally {
    fs.chmodSync(locked, 0o700);
  }
});

test('fileRootsRefusal: only an absolute path without a ".." part is looked at, after the protection check', () => {
  const roots = [at('root')];
  for (const given of ['app.properties', './app.properties', 'sub/../app.properties', `${at('root')}/sub/..`, `${at('root')}/sub/../app.properties`, '..']) {
    assert.deepEqual(check(given, roots), NOT_ABSOLUTE, given);
  }
  assert.deepEqual(check('x', roots, { protectedProblem: true }), UNKNOWN);
  assert.deepEqual(check('x', []), NO_ROOTS);
  // A part that only holds two dots among other characters is a name.
  fs.mkdirSync(at('root', '..data'));
  fs.writeFileSync(at('root', '..data', 'a..b'), 'd\n');
  assert.equal(check(at('root', '..data', 'a..b'), roots), null);
  assert.equal(check(at('root', '..data'), roots), null);
});

test('fileRootsRefusal: a link below a root followed by ".." is refused before the kernel could leave the root', () => {
  const dir = at('climb');
  fs.mkdirSync(path.join(dir, 'root', 'a', 'sub'), { recursive: true });
  fs.mkdirSync(path.join(dir, 'outside', 'deep', 'dir'), { recursive: true });
  fs.writeFileSync(path.join(dir, 'outside', 'lab.yaml'), 'x\n');
  fs.symlinkSync(path.join(dir, 'outside', 'deep', 'dir'), path.join(dir, 'root', 'a', 'sub', 'lnk'));
  const roots = [path.join(dir, 'root')];
  assert.deepEqual(check(path.join(dir, 'root', 'a', 'sub', 'lnk') + '/../..', roots), NOT_ABSOLUTE);
  // The link itself is judged by where it leads.
  assert.deepEqual(check(path.join(dir, 'root', 'a', 'sub', 'lnk'), roots), OUTSIDE);
});

test('fileRootsRefusal: a secret-looking name below the root, or in a folder that is sent, is refused', () => {
  const dir = at('secrets');
  const root = path.join(dir, 'root');
  fs.mkdirSync(path.join(root, '.ssh'), { recursive: true });
  fs.mkdirSync(path.join(root, 'plain', '.aws'), { recursive: true });
  fs.mkdirSync(path.join(root, 'holds'), { recursive: true });
  fs.mkdirSync(path.join(root, 'two'), { recursive: true });
  for (const name of ['.env', 'id_rsa', 'tls.key', 'x.pem', 'harmless.txt']) fs.writeFileSync(path.join(root, name), 'v\n');
  fs.writeFileSync(path.join(root, '.ssh', 'config'), 'v\n');
  fs.writeFileSync(path.join(root, 'plain', '.env.example'), 'v\n');
  fs.writeFileSync(path.join(root, 'plain', 'app.properties'), 'v\n');
  fs.writeFileSync(path.join(root, 'plain', '.aws', 'credentials'), 'v\n');
  fs.writeFileSync(path.join(root, 'holds', '.env'), 'v\n');
  fs.writeFileSync(path.join(root, 'holds', 'app.properties'), 'v\n');
  fs.writeFileSync(path.join(root, 'two', 'z.pem'), 'v\n');
  fs.writeFileSync(path.join(root, 'two', 'b.key'), 'v\n');
  fs.mkdirSync(path.join(root, 'links'));
  fs.symlinkSync(path.join(root, 'harmless.txt'), path.join(root, 'links', '.env'));
  const roots = [root];
  for (const name of ['.env', 'id_rsa', 'tls.key', 'x.pem']) assert.deepEqual(check(path.join(root, name), roots), secretName(name), name);
  assert.deepEqual(check(path.join(root, '.ssh', 'config'), roots), secretName('.ssh'));
  assert.deepEqual(check(path.join(root, '.ssh'), roots), secretName('.ssh'));
  assert.deepEqual(check(path.join(root, 'links', '.env'), roots), secretName('.env'));
  assert.deepEqual(check(path.join(root, 'holds'), roots), secretName('.env'));
  assert.deepEqual(check(path.join(root, 'two'), roots), secretName('b.key'));
  assert.equal(check(path.join(root, 'plain'), roots), null);
  assert.equal(check(path.join(root, 'plain', '.env.example'), roots), null);
  assert.equal(check(path.join(root, 'harmless.txt'), roots), null);
  // The root's own parts are not looked at, and the root itself is sent with what lies directly in it.
  assert.equal(check(path.join(root, 'plain'), [path.join(root, 'plain')]), null);
  assert.deepEqual(check(root, roots), secretName('.env'));
  const named = path.join(dir, '.ssh-not', 'x.pem-dir');
  fs.mkdirSync(named, { recursive: true });
  fs.writeFileSync(path.join(named, 'a.txt'), 'a\n');
  assert.equal(check(path.join(named, 'a.txt'), [named]), null);
  // The deepest usable root that holds the path decides which parts lie below it, whatever the order of the roots.
  const outer = path.join(dir, 'outer');
  fs.mkdirSync(path.join(outer, '.ssh', 'inner'), { recursive: true });
  fs.writeFileSync(path.join(outer, '.ssh', 'inner', 'a.txt'), 'a\n');
  assert.equal(check(path.join(outer, '.ssh', 'inner', 'a.txt'), [path.join(outer, '.ssh', 'inner'), outer]), null);
  assert.equal(check(path.join(outer, '.ssh', 'inner', 'a.txt'), [outer, path.join(outer, '.ssh', 'inner')]), null);
  assert.deepEqual(check(path.join(outer, '.ssh', 'inner', 'a.txt'), [outer]), secretName('.ssh'));
});

test('fileRootsRefusal: every part of the path as given below the root is tested too, so a link in the middle cannot hide a name', () => {
  const root = at('given');
  fs.mkdirSync(path.join(root, 'awsdata'), { recursive: true });
  fs.writeFileSync(path.join(root, 'awsdata', 'creds.txt'), 'c\n');
  fs.symlinkSync(path.join(root, 'awsdata'), path.join(root, '.aws'));
  fs.symlinkSync(path.join(root, 'awsdata'), path.join(root, 'plain'));
  const roots = [root];
  assert.deepEqual(check(path.join(root, '.aws', 'creds.txt'), roots), secretName('.aws'));
  assert.deepEqual(check(`${path.join(root, '.aws')}/.`, roots), secretName('.aws'));
  assert.deepEqual(check(`${path.join(root, '.aws')}//creds.txt`, roots), secretName('.aws'));
  assert.deepEqual(check(path.join(root, '.aws'), roots), secretName('.aws'));
  assert.equal(check(path.join(root, 'plain', 'creds.txt'), roots), null);
  assert.equal(check(`${path.join(root, 'plain')}/./creds.txt`, roots), null);
  assert.equal(check(path.join(root, 'awsdata', 'creds.txt'), roots), null);
  // A part above the root, or the root itself, is never tested, even when its name looks secret.
  const named = at('.kube');
  fs.mkdirSync(named);
  fs.writeFileSync(path.join(named, 'conf.txt'), 'c\n');
  assert.equal(check(path.join(named, 'conf.txt'), [named]), null);
  assert.equal(check(named, [named]), null);
});

test('fileRootsRefusal: the parts below the root are also taken from the real path, behind a harmless name', () => {
  const root = at('real-names');
  fs.mkdirSync(path.join(root, '.ssh'), { recursive: true });
  fs.writeFileSync(path.join(root, 'real.env'), 'e\n');
  fs.writeFileSync(path.join(root, '.ssh', 'notes.txt'), 'n\n');
  fs.symlinkSync(path.join(root, 'real.env'), path.join(root, 'notes'));
  fs.symlinkSync(path.join(root, '.ssh'), path.join(root, 'docs'));
  const roots = [root];
  assert.deepEqual(check(path.join(root, 'notes'), roots), secretName('real.env'));
  assert.deepEqual(check(path.join(root, 'docs', 'notes.txt'), roots), secretName('.ssh'));
  assert.deepEqual(check(path.join(root, 'docs'), roots), secretName('.ssh'));
});

test('fileRootsRefusal: the deepest usable root counts, whatever the order of the roots', () => {
  const root = at('nested');
  fs.mkdirSync(path.join(root, '.kube', 'sub'), { recursive: true });
  fs.writeFileSync(path.join(root, '.kube', 'conf.txt'), 'c\n');
  fs.writeFileSync(path.join(root, '.kube', 'sub', 'x.txt'), 'x\n');
  const inner = path.join(root, '.kube');
  for (const roots of [[inner, root], [root, inner], [root, inner, root], [`${inner}/`, root]]) {
    assert.equal(check(path.join(inner, 'conf.txt'), roots), null, JSON.stringify(roots));
    assert.equal(check(path.join(inner, 'sub', 'x.txt'), roots), null, JSON.stringify(roots));
  }
  assert.deepEqual(check(path.join(inner, 'conf.txt'), [root]), secretName('.kube'));
  const kept = path.join(inner, 'sub', 'x.txt');
  // The text of an unusable root is that of the first holding root in the order of the inventory.
  assert.deepEqual(check(kept, [inner, root], { protectedList: [kept] }), unusable(FOLDER_HOLDS_PROTECTED));
});

test('fileRootsRefusal: the order of the checks around the secret-looking names', () => {
  // After unusable fileRoots: a secret-looking name in a root that cannot be used gives the unusable text.
  fs.writeFileSync(path.join(home, '.env'), 'e\n');
  assert.deepEqual(check(path.join(home, '.env'), [home]), unusable(`folder is too broad: choose a project folder, not "${home}"`));
  // Before not a file or folder: a named pipe called id_rsa gives the secret-looking text.
  const dir = at('order');
  fs.mkdirSync(path.join(dir, 'both'), { recursive: true });
  assert.equal(spawnSync('mkfifo', [path.join(dir, 'id_rsa')]).status, 0);
  assert.deepEqual(check(path.join(dir, 'id_rsa'), [dir]), secretName('id_rsa'));
  // In a folder the link check comes before the secret-looking files.
  fs.writeFileSync(path.join(dir, 'both', 'a.pem'), 'p\n');
  fs.writeFileSync(path.join(dir, 'both', 'b.txt'), 'b\n');
  fs.symlinkSync(path.join(dir, 'both', 'b.txt'), path.join(dir, 'both', 'c-link'));
  assert.deepEqual(check(path.join(dir, 'both'), [dir]), LINKED);
});

test('fileRootsRefusal: the files of a folder are tested in name order, not in the order they are listed in', () => {
  const dir = at('many');
  fs.mkdirSync(dir);
  const names = Array.from({ length: 30 }, (_, i) => `k${String(i).padStart(2, '0')}.key`);
  // Made neither in name order nor in its reverse.
  const made = [...names.slice(15), ...names.slice(0, 15).reverse()];
  made.splice(10, 0, made.splice(made.indexOf('k00.key'), 1)[0]);
  for (const name of made) fs.writeFileSync(path.join(dir, name), 'k\n');
  fs.writeFileSync(path.join(dir, 'a.txt'), 'a\n');
  assert.deepEqual(check(dir, [dir]), secretName('k00.key'));
  // Node lists a folder in name order on Linux, so a listing in another order is given here: the made order, and its
  // reverse, each with the first name in the middle.
  for (const order of [made, [...made].reverse()]) {
    const readdirSync = (folder, options) => {
      const byName = new Map(fs.readdirSync(folder, options).map((entry) => [entry.name, entry]));
      return [...order, 'a.txt'].map((name) => byName.get(name));
    };
    assert.notEqual(order[0], 'k00.key');
    assert.deepEqual(check(dir, [dir], { readdirSync }), secretName('k00.key'));
  }
  // A folder that cannot be listed by that function is neither a file nor a folder.
  assert.deepEqual(check(dir, [dir], { readdirSync: () => { throw new Error('no list'); } }), NEITHER);
});

test('fileRootsRefusal: a path that passes through /proc, /dev or /sys is refused before it is looked up', () => {
  const roots = [at('root')];
  for (const given of ['/proc/self/fd/0', '/proc', '/dev/null', '/sys/kernel', '/proc/no-such-file-ks']) {
    assert.deepEqual(check(given, roots), PSEUDO, given);
  }
  const dir = at('pseudo');
  fs.mkdirSync(dir);
  fs.symlinkSync('/proc/self/fd/0', path.join(dir, 'fd'));
  fs.symlinkSync('/dev/null', path.join(dir, 'null'));
  fs.symlinkSync('/proc/self', path.join(dir, 'self'));
  assert.deepEqual(check(path.join(dir, 'fd'), [dir]), PSEUDO);
  assert.deepEqual(check(path.join(dir, 'null'), [dir]), PSEUDO);
  assert.deepEqual(check(path.join(dir, 'self', 'cwd', 'x'), [dir]), PSEUDO);
  // Names that only start like those folders are not under them, and the ".." check comes first.
  fs.mkdirSync(at('root', 'devices'), { recursive: true });
  fs.writeFileSync(at('root', 'devices', 'a.txt'), 'a\n');
  assert.equal(check(at('root', 'devices', 'a.txt'), roots), null);
  assert.deepEqual(check('/proc/../etc/hosts', roots), NOT_ABSOLUTE);
  assert.deepEqual(check('/procfile-ks', roots), missing('/procfile-ks'));
});

test('fileRootsRefusal: a link to / or above a temporary folder, followed by written names, cannot reach /proc, /dev or /sys', async () => {
  const root = at('walk');
  fs.mkdirSync(root);
  fs.writeFileSync(path.join(root, 'f.txt'), 'f\n');
  const links = at('walk-links');
  fs.mkdirSync(links);
  const slash = path.join(links, 'slash');
  fs.symlinkSync('/', slash);
  for (const tail of ['proc/self/status', 'proc', 'dev/null', 'dev', 'sys', 'sys/kernel', 'proc/no-such-file-ks']) {
    assert.deepEqual(check(`${slash}/${tail}`, [root]), PSEUDO, tail);
  }
  // A live process whose working folder is the root: kubectl would open a /proc path that ends in the root. macOS has no
  // /proc, and there the path is refused by its names all the same.
  const child = spawn(process.execPath, ['-e', 'setTimeout(() => {}, 60000)'], { cwd: root, stdio: 'ignore' });
  try {
    await new Promise((resolve) => setTimeout(resolve, 200));
    if (fs.existsSync('/proc')) assert.equal(fs.realpathSync(`/proc/${child.pid}/cwd`), root);
    assert.deepEqual(check(`${slash}/proc/${child.pid}/cwd/f.txt`, [root]), PSEUDO);
  } finally {
    child.kill();
  }
  // A link to a folder above the temporary folder, then written names that come back down to a second link into /proc.
  const up = path.join(links, 'up');
  fs.symlinkSync(path.dirname(base), up);
  fs.symlinkSync('/proc/self', path.join(links, 'self'));
  const back = [up, path.basename(base), path.relative(base, links), 'self', 'cwd', 'x'].join('/');
  assert.deepEqual(check(back, [root]), PSEUDO);
  // A relative target that climbs into /proc, and a target text under /proc.
  const depth = links.split('/').filter(Boolean).length;
  fs.symlinkSync(`${'../'.repeat(depth + 2)}proc/self`, path.join(links, 'climb'));
  assert.deepEqual(check(path.join(links, 'climb', 'cwd', 'x'), [root]), PSEUDO);
  fs.symlinkSync('/proc/self/fd/0', path.join(root, 'fd0'));
  assert.deepEqual(check(path.join(root, 'fd0'), [root]), PSEUDO);
  // The target text alone counts, even where the walk would fail before it reached /proc.
  fs.symlinkSync('/no-such-folder-ks/../proc/self', path.join(root, 'text'));
  assert.deepEqual(check(path.join(root, 'text'), [root]), PSEUDO);
  // The root of this process seen through /proc.
  assert.deepEqual(check(`/proc/self/root${root}/f.txt`, [root]), PSEUDO);
  // Names that only start like those folders are not under them.
  for (const name of ['devices', 'procfile-ks', 'sysx']) {
    assert.deepEqual(check(`/${name}`, [root]), missing(`/${name}`), name);
    assert.deepEqual(check(`${slash}/${name}`, [root]), missing(`${slash}/${name}`), name);
  }
  assert.equal(check(path.join(root, 'f.txt'), [root]), null);
});

const shmUsable = (() => {
  try {
    fs.accessSync('/dev/shm', fs.constants.W_OK);
    return fs.statSync('/dev/shm').isDirectory();
  } catch {
    return false;
  }
})();

test('fileRootsRefusal: a fileRoots folder under /dev can never be used, written or reached through a link', { skip: !shmUsable }, () => {
  const shmRoot = tempDir('ks-fr-shm-', '/dev/shm');
  fs.writeFileSync(path.join(shmRoot, 'a.txt'), 'a\n');
  const slash = at('shm-slash');
  fs.symlinkSync('/', slash);
  assert.deepEqual(check(path.join(shmRoot, 'a.txt'), [shmRoot]), PSEUDO);
  assert.deepEqual(check(`${slash}${shmRoot}/a.txt`, [shmRoot]), PSEUDO);
  fs.rmSync(shmRoot, { recursive: true, force: true });
});

test('fileRootsRefusal: a path that cannot be walked is not a /proc case, it does not exist; one that can is walked as the kernel walks it', () => {
  const dir = at('broken');
  fs.mkdirSync(dir);
  const name = (n) => path.join(dir, n);
  fs.symlinkSync('lb', name('la'));
  fs.symlinkSync('la', name('lb'));
  fs.symlinkSync('self', name('self'));
  fs.symlinkSync('no-such-target', name('dangling'));
  fs.writeFileSync(name('end.txt'), 'e\n');
  fs.symlinkSync('end.txt', name('h0'));
  for (let i = 1; i <= 41; i += 1) fs.symlinkSync(`h${i - 1}`, name(`h${i}`));
  // A name under a file cannot be walked, even when ".." would lead out of it again to a link to /.
  fs.symlinkSync('/', name('slash'));
  fs.symlinkSync('end.txt/../slash/proc/self', name('under-file'));
  for (const given of [name('la'), name('la/x'), name('self'), name('dangling'), name('dangling/x'), name('h41'), name('end.txt/x'), name('under-file')]) {
    assert.deepEqual(check(given, [dir]), missing(given), given);
  }
  // A chain of 31 links, and a link whose target climbs out and back in, can be walked.
  assert.equal(check(name('h30'), [dir]), null);
  fs.symlinkSync(`../${path.basename(dir)}/end.txt`, name('up-and-back'));
  assert.equal(check(name('up-and-back'), [dir]), null);
});

test('fileRootsRefusal: the real parts are tested before the parts as given', () => {
  const root = at('both-names');
  fs.mkdirSync(path.join(root, 'real.env'), { recursive: true });
  fs.writeFileSync(path.join(root, 'real.env', 'f.txt'), 'f\n');
  fs.symlinkSync(path.join(root, 'real.env'), path.join(root, '.aws'));
  assert.deepEqual(check(path.join(root, '.aws', 'f.txt'), [root]), secretName('real.env'));
});

// The number of one-letter folders of a long path: macOS opens no path of more than 1,023 bytes, Linux of 4,095.
const LONG = process.platform === 'darwin' ? 450 : 1000;

test(`fileRootsRefusal: a path of ${LONG} parts inside a root is checked quickly, and the last part is still tested`, () => {
  const root = at('long');
  const deep = path.join(root, ...Array.from({ length: LONG }, () => 'a'));
  fs.mkdirSync(deep, { recursive: true });
  fs.writeFileSync(path.join(deep, 'f.txt'), 'f\n');
  fs.writeFileSync(path.join(deep, '.env'), 'e\n');
  // A link half way down, so that a link is also walked.
  const half = path.join(root, ...Array.from({ length: LONG / 2 }, () => 'a'));
  fs.symlinkSync(path.join(half, 'a'), path.join(half, 'b'));
  const viaLink = `${half}/b/${Array.from({ length: LONG / 2 - 1 }, () => 'a').join('/')}/f.txt`;
  // One check took 16 seconds when each part was resolved from the start; it now takes well under one.
  const started = process.hrtime.bigint();
  assert.equal(check(path.join(deep, 'f.txt'), [root]), null);
  const ms = Number(process.hrtime.bigint() - started) / 1e6;
  assert.ok(ms < 2000, `took ${ms} ms`);
  assert.equal(check(viaLink, [root]), null);
  assert.deepEqual(check(path.join(deep, '.env'), [root]), secretName('.env'));
});

test('fileRootsRefusal: a walk that needs more than 4,096 lstat calls is refused as a path that does not exist', () => {
  const dir = at('steps');
  // walkPath makes one lstat for each part it steps to that is not empty and not a single dot: each folder of dir,
  // the link s itself, each a and each .. of its target, each a of the tail, and f.txt. The link s in dir points to
  // a/.. written 100 times, so one use of s costs 1 + 200 lstat calls and ends in dir again. The target of a link and
  // the path are far below the 1,023 bytes of macOS, and no path has more links than the 32 that macOS follows.
  const pairs = 100;
  const uses = 20;
  const above = dir.split('/').filter(Boolean).length;
  const viaLinks = (links, tail) => [dir, ...Array(links).fill('s'), ...Array(tail).fill('a'), 'f.txt'].join('/');
  const steps = (links, tail) => above + links * (1 + 2 * pairs) + tail + 1;
  // The uses of s, then just enough folders a: 4,096 lstat calls; one folder more: 4,097.
  const tail = 4096 - above - uses * (1 + 2 * pairs) - 1;
  assert.ok(tail > 0);
  fs.mkdirSync(path.join(dir, ...Array(tail + 1).fill('a')), { recursive: true });
  fs.writeFileSync(path.join(dir, ...Array(tail).fill('a'), 'f.txt'), 'f\n');
  fs.writeFileSync(path.join(dir, ...Array(tail + 1).fill('a'), 'f.txt'), 'f\n');
  fs.writeFileSync(path.join(dir, 'f.txt'), 'f\n');
  fs.symlinkSync(Array(pairs).fill('a/..').join('/'), path.join(dir, 's'));
  const exact = viaLinks(uses, tail);
  const over = viaLinks(uses, tail + 1);
  assert.equal(steps(uses, tail), 4096);
  assert.equal(steps(uses, tail + 1), 4097);
  assert.equal(check(exact, [dir]), null);
  assert.ok(fs.statSync(over).isFile());
  assert.deepEqual(check(over, [dir]), missing(over));
  // One use of s more, 21 x 201 calls, takes more than 4,096 on its own, though the kernel opens the path.
  const more = viaLinks(uses + 1, 0);
  assert.ok((uses + 1) * (1 + 2 * pairs) > 4096);
  assert.ok(fs.statSync(more).isFile());
  assert.deepEqual(check(more, [dir]), missing(more));
  // A place under /proc that the walk reaches before the limit is still refused as such.
  fs.symlinkSync('/proc/self', path.join(dir, 'p'));
  const late = [dir, 's', 's', 'p', 'cwd'].join('/');
  assert.deepEqual(check(late, [dir]), PSEUDO);
  // The /proc check comes before the count: a link to / in the last of the tail folders, then proc. The walk has made
  // above + 20 x 201 + tail lstat calls for DIR, each s and the a folders, and 1 for the link itself, whose target /
  // adds none: 4,096 in all, when it steps to /proc, which would be the 4,097th.
  fs.symlinkSync('/', path.join(dir, ...Array(tail).fill('a'), 'slash'));
  assert.equal(steps(uses, tail), 4096);
  const atLimit = [viaLinks(uses, tail).slice(0, -'/f.txt'.length), 'slash', 'proc', 'self'].join('/');
  assert.deepEqual(check(atLimit, [dir]), PSEUDO);
});
