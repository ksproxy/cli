import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import {
  CAN_CHANGE, checkAccess, filesOf, inspectFiles, ownUid, refusalLines, refusalText, unwritableText,
} from '../src/inventory-access.js';
import './guard.js';

// A file system of stand-ins: tree maps a path to { uid, mode, dir, to }; to makes it a link. Each node has its own inode.
function standIn(tree, failures = {}) {
  const inodes = new Map(Object.keys(tree).map((name, i) => [name, i + 1]));
  const resolve = (name, seen = 0) => {
    if (seen > 8) throw Object.assign(new Error('loop'), { code: 'ELOOP' });
    const parts = name.split('/').filter(Boolean);
    let at = '';
    for (const [i, part] of parts.entries()) {
      at = `${at}/${part}`;
      const node = tree[at];
      if (node === undefined) throw Object.assign(new Error('missing'), { code: 'ENOENT' });
      if (node.to !== undefined) return resolve(path.join(node.to, ...parts.slice(i + 1)), seen + 1);
    }
    return at === '' ? '/' : at;
  };
  const statOf = (name) => {
    const node = tree[name];
    return {
      uid: node.uid,
      mode: node.mode,
      dev: 1,
      ino: inodes.get(name),
      isDirectory: () => node.dir === true,
      isSymbolicLink: () => node.to !== undefined,
    };
  };
  return {
    readlinkSync: (name) => {
      if (failures.readlink?.[name] !== undefined) throw failures.readlink[name];
      return tree[name].to;
    },
    realpathSync: (name) => {
      if (failures.realpath?.[name] !== undefined) throw failures.realpath[name];
      return resolve(name);
    },
    lstatSync: (name) => {
      if (failures.lstat?.[name] !== undefined) throw failures.lstat[name];
      // lstat follows the links of the folders above, as the real one does.
      const real = path.join(resolve(path.dirname(name)), path.basename(name));
      return statOf(tree[name] === undefined ? real : name);
    },
  };
}

const dir = (uid, mode) => ({ uid, mode, dir: true });
const file = (uid, mode) => ({ uid, mode });
const home = {
  '/': dir(0, 0o755),
  '/home': dir(0, 0o755),
  '/home/alice': dir(1000, 0o755),
  '/home/alice/.config': dir(1000, 0o755),
  '/home/alice/.config/ksproxy': dir(1000, 0o700),
  '/home/alice/.config/ksproxy/inventory.json': file(1000, 0o600),
  '/etc': dir(0, 0o755),
  '/etc/ksproxy': dir(0, 0o755),
  '/etc/ksproxy/inventory.json': file(0, 0o640),
  '/tmp': dir(0, 0o1777),
};
const INVENTORY = '/home/alice/.config/ksproxy/inventory.json';
const ROOT_INVENTORY = '/etc/ksproxy/inventory.json';
const check = (tree, files, failures) => inspectFiles(files, { fsModule: standIn(tree, failures), uid: 1000 });
const texts = (result) => result.problems.map(({ path: name, reasons }) => `${name}: ${reasons.join('; ')}`);

test('a file in your own home is fine, and you can change it: warn', () => {
  assert.deepEqual(check(home, [INVENTORY]), { problems: [], warn: true });
});

test('a file and folders of root that others cannot write are fine, and you cannot change them: no warn', () => {
  assert.deepEqual(check(home, [ROOT_INVENTORY]), { problems: [], warn: false });
});

test('a file that is not there is left out, as is a path under a file', () => {
  assert.deepEqual(check(home, ['/etc/ksproxy/none.json']), { problems: [], warn: false });
  assert.deepEqual(check(home, [`${ROOT_INVENTORY}/x`]), { problems: [], warn: false });
});

test('a file that the group or others can write fails, with the fix', () => {
  for (const [mode, why] of [[0o660, 'its group'], [0o606, 'others'], [0o666, 'its group and others']]) {
    const result = check({ ...home, [INVENTORY]: file(1000, mode) }, [INVENTORY]);
    assert.deepEqual(result.problems, [{ path: INVENTORY, reasons: [`writable by ${why}`], fixes: [`chmod go-w ${INVENTORY}`] }]);
  }
});

test('a folder above the file that the group or others can write fails, whoever owns it, and a root folder asks for sudo', () => {
  const result = check({ ...home, '/home/alice': dir(1000, 0o775), '/home': dir(0, 0o757) }, [INVENTORY]);
  assert.deepEqual(result.problems.map(({ path: name, fixes }) => [name, fixes]), [
    ['/home/alice', ['chmod go-w /home/alice']],
    ['/home', ['sudo chmod go-w /home']],
  ]);
});

test('a node of another user fails: owner, and the fix is chown; both reasons come with both fixes', () => {
  const result = check({ ...home, '/home/alice/.config': dir(1001, 0o777) }, [INVENTORY]);
  assert.deepEqual(result.problems, [{
    path: '/home/alice/.config',
    reasons: ['owned by user 1001, not by you or root', 'writable by its group and others'],
    fixes: ['sudo chown $(id -un) /home/alice/.config', 'sudo chmod go-w /home/alice/.config'],
  }]);
});

test('a folder that others can write passes only when root owns it and it has the sticky bit', () => {
  const under = (tmp) => ({
    ...home, '/tmp/ksp': dir(1000, 0o700), '/tmp/ksp/inventory.json': file(1000, 0o600), '/tmp': tmp,
  });
  const at = ['/tmp/ksp/inventory.json'];
  assert.deepEqual(check(under(dir(0, 0o1777)), at), { problems: [], warn: true });
  assert.deepEqual(check(under(dir(0, 0o1775)), at), { problems: [], warn: true });
  assert.deepEqual(texts(check(under(dir(0, 0o777)), at)), ['/tmp: writable by its group and others']);
  assert.deepEqual(texts(check(under(dir(1001, 0o1777)), at)), ['/tmp: owned by user 1001, not by you or root; writable by its group and others']);
  const sticky = { ...home, '/tmp/inventory.json': file(1000, 0o1666) };
  assert.deepEqual(texts(check(sticky, ['/tmp/inventory.json'])), ['/tmp/inventory.json: writable by its group and others']);
});

test('the sticky exemption is for folders: a file with the bit is not exempt, nor a root folder without it', () => {
  const result = check({ ...home, '/tmp/inventory.json': file(0, 0o1666) }, ['/tmp/inventory.json']);
  assert.deepEqual(texts(result), ['/tmp/inventory.json: writable by its group and others']);
});

test('a link in the path: its target is checked as the real path, and the link itself by its owner', () => {
  const tree = {
    ...home,
    '/home/alice/etc': { uid: 1000, mode: 0o777, to: '/etc/ksproxy' },
    '/srv': dir(0, 0o755),
    '/srv/ksproxy': { uid: 0, mode: 0o777, to: '/etc/ksproxy' },
    '/tmp/ksp': { uid: 1001, mode: 0o777, to: '/etc/ksproxy' },
    '/tmp/mine': { uid: 1000, mode: 0o777, to: '/etc/ksproxy' },
  };
  assert.deepEqual(check(tree, ['/home/alice/etc/inventory.json']), { problems: [], warn: true });
  assert.deepEqual(check(tree, ['/srv/ksproxy/inventory.json']), { problems: [], warn: false });
  // A link in a sticky folder of root: its owner can still point it elsewhere, so the owner counts.
  assert.deepEqual(texts(check(tree, ['/tmp/ksp/inventory.json'])), ['/tmp/ksp: owned by user 1001, not by you or root']);
  assert.deepEqual(check(tree, ['/tmp/mine/inventory.json']), { problems: [], warn: true });
});

test('a chain of links: the folder of each link on the way is checked, and a link that cannot be read fails', () => {
  const tree = {
    ...home,
    '/opt': dir(0, 0o755),
    '/opt/shared': dir(1001, 0o777),
    '/opt/shared/l2': { uid: 0, mode: 0o777, to: '/etc/ksproxy' },
    '/home/alice/l1': { uid: 1000, mode: 0o777, to: '/opt/shared/l2' },
  };
  assert.deepEqual(texts(check(tree, ['/home/alice/l1/inventory.json'])), ['/opt/shared: owned by user 1001, not by you or root; writable by its group and others']);
  const denied = Object.assign(new Error('no'), { code: 'EACCES' });
  assert.deepEqual(texts(check(tree, ['/home/alice/l1/inventory.json'], { readlink: { '/home/alice/l1': denied } })), ['/home/alice/l1: cannot be checked: EACCES']);
});

test('the inventory file itself a link: its owner counts, and its target is checked', () => {
  const tree = {
    ...home,
    '/home/alice/inv.json': { uid: 1000, mode: 0o777, to: ROOT_INVENTORY },
    '/home/alice/bad.json': { uid: 1001, mode: 0o777, to: ROOT_INVENTORY },
  };
  assert.deepEqual(check(tree, ['/home/alice/inv.json']), { problems: [], warn: true });
  assert.deepEqual(texts(check(tree, ['/home/alice/bad.json'])), ['/home/alice/bad.json: owned by user 1001, not by you or root']);
});

test('as root, a node of another user is refused with no chown fix', () => {
  const result = inspectFiles([INVENTORY], { fsModule: standIn(home), uid: 0 });
  assert.deepEqual(result.problems.map(({ path: name, fixes }) => [name, fixes]), [
    [INVENTORY, []], ['/home/alice/.config/ksproxy', []], ['/home/alice/.config', []], ['/home/alice', []],
  ]);
});

test('a link to a folder of another user is checked at its real path, and named as the path as given first', () => {
  const tree = {
    ...home,
    '/data': dir(1001, 0o755),
    '/data/cfg': dir(1001, 0o755),
    '/data/cfg/inventory.json': file(1001, 0o600),
    '/home/alice/cfg': { uid: 1000, mode: 0o777, to: '/data/cfg' },
  };
  assert.deepEqual(texts(check(tree, ['/home/alice/cfg/inventory.json'])), [
    '/home/alice/cfg/inventory.json: owned by user 1001, not by you or root',
    '/data/cfg: owned by user 1001, not by you or root',
    '/data: owned by user 1001, not by you or root',
  ]);
});

test('a file named twice, or two files in one folder, name the failing folder once', () => {
  const tree = {
    ...home,
    '/home/alice/.config': dir(1001, 0o755),
    '/home/alice/.config/ksproxy/two.json': file(1000, 0o600),
  };
  const result = check(tree, [INVENTORY, INVENTORY, '/home/alice/.config/ksproxy/two.json']);
  assert.deepEqual(texts(result), ['/home/alice/.config: owned by user 1001, not by you or root']);
});

test('a path that cannot be checked fails with its code: realpath, lstat, and an error with no code', () => {
  const denied = Object.assign(new Error('no'), { code: 'EACCES' });
  assert.deepEqual(texts(check(home, [INVENTORY], { realpath: { [INVENTORY]: denied } })), [`${INVENTORY}: cannot be checked: EACCES`]);
  assert.deepEqual(texts(check(home, [INVENTORY], { lstat: { '/home': denied } })), ['/home: cannot be checked: EACCES']);
  assert.deepEqual(texts(check(home, [INVENTORY], { lstat: { '/home': new Error('odd') } })), ['/home: cannot be checked: odd']);
  assert.deepEqual(texts(check(home, [INVENTORY], { realpath: { [INVENTORY]: new Error('odd') } })), [`${INVENTORY}: cannot be checked: odd`]);
  assert.deepEqual(check(home, [INVENTORY], { lstat: { '/home': denied } }).problems[0].fixes, []);
});

test('no user id, as on Windows: nothing is checked', () => {
  assert.deepEqual(inspectFiles([INVENTORY], { fsModule: standIn({}), uid: null }), { problems: [], warn: false });
});

test('ownUid is the id of the process, or null without getuid', () => {
  assert.equal(ownUid({ getuid: () => 7 }), 7);
  assert.equal(ownUid({}), null);
  assert.equal(ownUid(), process.getuid?.() ?? null);
});

test('the refusal: a line that says why, then one line for each file or folder; or all as one line', () => {
  const problems = [
    { path: '/a b/x', reasons: ['writable by others'], fixes: ["chmod go-w '/a b/x'"] },
    { path: '/c\u001b[31m', reasons: ['cannot be checked: EACCES'], fixes: [] },
  ];
  assert.deepEqual(refusalLines(problems), [
    'the inventory can be changed by other users, so it is not used:',
    "  /a b/x: writable by others; fix: chmod go-w '/a b/x'",
    '  /c\\u001b[31m: cannot be checked: EACCES',
  ]);
  assert.ok(!refusalLines(problems)[2].includes('\u001b'));
  assert.match(refusalText(problems), /^the inventory can be changed by other users, so it is not used: \/a b\/x: .* \| \/c.*EACCES$/);
});

test('a path with a quote is quoted for the fix', () => {
  const tree = { ...home, [`/home/alice/it's`]: file(1000, 0o666) };
  assert.deepEqual(check(tree, ["/home/alice/it's"]).problems[0].fixes, ["chmod go-w '/home/alice/it'\\''s'"]);
});

test('real files: a file only you can write is fine and warns; one that others can write is refused with its path', () => {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'ksp-access-'));
  try {
    const env = { KSPROXY_CONFIG_DIR: folder };
    const file = path.join(folder, 'inventory.json');
    assert.deepEqual(filesOf([null, 'web'], env), [file, path.join(folder, 'projects', 'web.json')]);
    assert.deepEqual(checkAccess([null], env), { refusal: null, problems: [], warn: false });
    fs.writeFileSync(file, '{}', { mode: 0o600 });
    assert.deepEqual(checkAccess([null], env), { refusal: null, problems: [], warn: true });
    fs.chmodSync(file, 0o666);
    const refused = checkAccess([null], env);
    assert.equal(refused.warn, false);
    assert.deepEqual(refused.refusal, [
      'the inventory can be changed by other users, so it is not used:',
      `  ${file}: writable by its group and others; fix: chmod go-w ${file}`,
    ]);
  } finally {
    fs.rmSync(folder, { recursive: true, force: true });
  }
});

test('the line of a start that you can change the inventory is one line', () => {
  assert.ok(!CAN_CHANGE.includes('\n'));
});

// A file system of stand-ins that answers statSync for the folders in owners (path to user id) and fails for any other.
const owners = (table) => ({
  statSync: (name) => {
    if (table[name] === undefined) throw Object.assign(new Error('missing'), { code: 'ENOENT' });
    return { uid: table[name] };
  },
});

test('init that cannot write: a folder of root needs sudo, and the text never advises sudo ksproxy', () => {
  const denied = Object.assign(new Error('no'), { code: 'EACCES' });
  const text = unwritableText('/etc/ksproxy/inventory.json', denied, owners({ '/etc': 0 }));
  assert.match(text, /^cannot write \/etc\/ksproxy\/inventory\.json: \/etc is owned by root and you cannot write there, so it needs sudo to change/);
  assert.ok(text.includes('not sudo ksproxy'));
  assert.equal(unwritableText('/etc/ksproxy/inventory.json', denied, owners({ '/etc/ksproxy': 0, '/etc': 0 })).includes('/etc/ksproxy is owned by root'), true);
});

test('init that cannot write: a folder of another user, a folder that cannot be read at all, and an error that is not a refusal', () => {
  const readonly = Object.assign(new Error('no'), { code: 'EROFS' });
  assert.equal(unwritableText('/srv/a/inventory.json', readonly, owners({ '/srv': 1001 })), 'cannot write /srv/a/inventory.json: no permission to write in /srv (EROFS)');
  assert.equal(unwritableText('/srv/a/inventory.json', readonly, owners({})), 'cannot write /srv/a/inventory.json: no permission to write in / (EROFS)');
  assert.equal(unwritableText('/srv/a/inventory.json', Object.assign(new Error('x'), { code: 'ENOTDIR' })), null);
});
