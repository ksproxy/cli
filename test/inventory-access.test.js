import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import {
  CAN_CHANGE, checkAccess, checkNamed, filesOf, inspectFiles, isPrivateGroup, namedFiles, ownGid, ownUid, refusalLines, refusalText,
  unwritableText,
} from '../src/inventory-access.js';
import './guard.js';

// A file system of stand-ins: tree maps a path to { uid, mode, dir, to }; to makes it a link. Each node has its own inode.
function standIn(tree, failures = {}, files = {}) {
  const inodes = new Map(Object.keys(tree).map((name, i) => [name, i + 1]));
  const resolve = (name, seen = 0) => {
    if (seen > 8) throw Object.assign(new Error('loop'), { code: 'ELOOP' });
    const parts = name.split('/').filter(Boolean);
    let at = '';
    for (const [i, part] of parts.entries()) {
      at = `${at}/${part}`;
      const node = tree[at];
      if (node === undefined) throw Object.assign(new Error('missing'), { code: 'ENOENT' });
      if (node.to !== undefined) return resolve(path.join(path.resolve(path.dirname(at), node.to), ...parts.slice(i + 1)), seen + 1);
    }
    return at === '' ? '/' : at;
  };
  const statOf = (name) => {
    const node = tree[name];
    return {
      uid: node.uid,
      gid: node.gid ?? 1000,
      mode: node.mode,
      dev: 1,
      ino: inodes.get(name),
      isDirectory: () => node.dir === true,
      isSymbolicLink: () => node.to !== undefined,
    };
  };
  return {
    readFileSync: (name) => {
      if (files[name] === undefined) throw Object.assign(new Error('missing'), { code: 'ENOENT' });
      return files[name];
    },
    readlinkSync: (name) => {
      if (failures.readlink?.[name] !== undefined) throw failures.readlink[name];
      return tree[tree[name] === undefined ? path.join(resolve(path.dirname(name)), path.basename(name)) : name].to;
    },
    realpathSync: (name) => {
      if (failures.realpath?.[name] !== undefined) throw failures.realpath[name];
      return resolve(name);
    },
    lstatSync: (name) => {
      if (failures.lstat?.[name] !== undefined) throw failures.lstat[name];
      // lstat follows the links of the folders above, as the real one does.
      const real = path.join(resolve(path.dirname(name)), path.basename(name));
      const found = tree[name] === undefined ? real : name;
      if (tree[found] === undefined) throw Object.assign(new Error('missing'), { code: 'ENOENT' });
      return statOf(found);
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
// A Debian-like machine: alice, uid 1000, has the private group alice, gid 1000.
const NSS = 'passwd:         files systemd\ngroup:          files [SUCCESS=merge] systemd # local\nhosts: files dns\n';
const DEBIAN = { '/etc/nsswitch.conf': NSS, '/etc/passwd': 'root:x:0:0::/root:/bin/sh\nalice:x:1000:1000::/home/alice:/bin/sh\nbob:x:1001:1001::/home/bob:/bin/sh\n', '/etc/group': 'root:x:0:\nalice:x:1000:\nbob:x:1001:\nstaff:x:50:alice\n' };
const check = (tree, files, failures, etc = DEBIAN) => inspectFiles(files, { fsModule: standIn(tree, failures, etc), uid: 1000, gid: 1000 });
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
  // Group 50 is not the private group of alice: the group bit counts.
  for (const [mode, why, fix] of [[0o660, 'its group', 'g'], [0o606, 'others', 'o'], [0o666, 'its group and others', 'go']]) {
    const result = check({ ...home, [INVENTORY]: { ...file(1000, mode), gid: 50 } }, [INVENTORY]);
    assert.deepEqual(result.problems, [{ path: INVENTORY, reasons: [`writable by ${why}`], fixes: [`chmod ${fix}-w ${INVENTORY}`] }]);
  }
});

test('a folder above the file that the group or others can write fails, whoever owns it, and a root folder asks for sudo', () => {
  const result = check({ ...home, '/home/alice': { ...dir(1000, 0o775), gid: 50 }, '/home': dir(0, 0o757) }, [INVENTORY]);
  assert.deepEqual(result.problems.map(({ path: name, fixes }) => [name, fixes]), [
    ['/home/alice', ['chmod g-w /home/alice']],
    ['/home', ['sudo chmod o-w /home']],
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
  assert.deepEqual(texts(check(sticky, ['/tmp/inventory.json'])), ['/tmp/inventory.json: writable by others']);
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
  assert.deepEqual(texts(check(tree, ['/home/alice/l1/inventory.json'], { readlink: { '/home/alice/l1': new Error('odd') } })), ['/home/alice/l1: cannot be checked: odd']);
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
  assert.deepEqual(check(tree, ["/home/alice/it's"]).problems[0].fixes, ["chmod o-w '/home/alice/it'\\''s'"]);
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
    fs.chmodSync(file, 0o606);
    const refused = checkAccess([null], env);
    assert.equal(refused.warn, false);
    assert.deepEqual(refused.refusal, [
      'the inventory can be changed by other users, so it is not used:',
      `  ${file}: writable by others; fix: chmod o-w ${file}`,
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

test('a group-writable node of yours passes only when its group is your private group', () => {
  const mine = { ...home, [INVENTORY]: file(1000, 0o660), '/home/alice/.config': dir(1000, 0o775) };
  assert.deepEqual(check(mine, [INVENTORY]), { problems: [], warn: true });
  const others = (etc, extra = {}) => check({ ...mine, ...extra }, [INVENTORY], undefined, etc);
  const refused = ['/home/alice/.config: writable by its group', `${INVENTORY}: writable by its group`];
  // Not owned by you: the group bit counts, whatever the group.
  assert.deepEqual(texts(check({ ...mine, [INVENTORY]: file(0, 0o660) }, [INVENTORY])), [`${INVENTORY}: writable by its group`]);
  // Another group than yours.
  assert.deepEqual(texts(check({ ...mine, [INVENTORY]: { ...file(1000, 0o660), gid: 50 } }, [INVENTORY])), [`${INVENTORY}: writable by its group`]);
  // The group has another member, another name, another primary user, or is not there; the files cannot be read.
  const group = (line) => ({ ...DEBIAN, '/etc/group': line });
  assert.deepEqual(texts(others(group('alice:x:1000:alice,bob\n'))).sort(), refused.sort());
  assert.deepEqual(others(group('alice:x:1000:alice\n')).problems, []);
  assert.deepEqual(texts(others(group('team:x:1000:\n'))).sort(), refused.sort());
  assert.deepEqual(texts(others(group('root:x:0:\n'))).sort(), refused.sort());
  assert.deepEqual(texts(others({ ...DEBIAN, '/etc/passwd': `${DEBIAN['/etc/passwd']}carol:x:1002:1000::/home/carol:/bin/sh\n` })).sort(), refused.sort());
  assert.deepEqual(texts(others({ '/etc/group': DEBIAN['/etc/group'] })).sort(), refused.sort());
  assert.deepEqual(texts(others({ '/etc/passwd': DEBIAN['/etc/passwd'] })).sort(), refused.sort());
  assert.deepEqual(texts(others({ ...DEBIAN, '/etc/passwd': 'bob:x:1001:1001::/home/bob:/bin/sh\n' })).sort(), refused.sort());
  // Short or odd lines are ignored.
  assert.deepEqual(others({ ...DEBIAN, '/etc/group': `# comment\n${DEBIAN['/etc/group']}` }).problems, []);
});

test('on macOS the group staff lists root and every user: a group-writable file is refused', () => {
  const mac = {
    '/etc/passwd': 'root:*:0:0::/var/root:/bin/sh\nalice:*:501:20::/Users/alice:/bin/sh\n_www:*:70:70::/var/empty:/usr/bin/false\n',
    '/etc/group': 'wheel:*:0:root\nstaff:*:20:root\nadmin:*:80:root,alice\n',
  };
  const tree = { '/': dir(0, 0o755), '/Users': dir(0, 0o755), '/Users/alice': { ...dir(501, 0o755), gid: 20 }, '/Users/alice/inventory.json': { ...file(501, 0o660), gid: 20 } };
  const result = inspectFiles(['/Users/alice/inventory.json'], { fsModule: standIn(tree, {}, mac), uid: 501, gid: 20 });
  assert.deepEqual(texts(result), ['/Users/alice/inventory.json: writable by its group']);
  assert.deepEqual(isPrivateGroup(501, 20, standIn(tree, {}, mac)), false);
  assert.equal(isPrivateGroup(501, null, standIn(tree, {}, mac)), false);
});

test('ownGid is the group id of the process, or null without getgid', () => {
  assert.equal(ownGid({ getgid: () => 9 }), 9);
  assert.equal(ownGid({}), null);
  assert.equal(ownGid(), process.getgid?.() ?? null);
});

test('root runs ksproxy on a file of root: the WARN, since root can change it, and no problem', () => {
  const result = inspectFiles([ROOT_INVENTORY], { fsModule: standIn(home, {}, DEBIAN), uid: 0, gid: 0 });
  assert.deepEqual(result, { problems: [], warn: true });
});

test('the files that inventories name: extra CA files and known hosts files, never key files', () => {
  const inventories = [
    {
      extraCaFiles: [{ path: '/etc/ca.pem' }],
      ssh: [{ options: ['UserKnownHostsFile=/etc/known_hosts'], identityFile: '/home/alice/key' }, { options: [] }],
      kubernetes: [{ tunnel: { options: ['UserKnownHostsFile=/etc/kube_hosts'] } }, {}],
    },
    {
      extraCaFiles: [{ path: '/etc/ca.pem' }], ssh: [], kubernetes: [],
    },
  ];
  assert.deepEqual(namedFiles(inventories), ['/etc/ca.pem', '/etc/known_hosts', '/etc/kube_hosts']);
  const fsModule = standIn({
    ...home, '/etc/ca.pem': file(0, 0o644), '/etc/known_hosts': file(1001, 0o644), '/etc/kube_hosts': file(0, 0o666),
  }, {}, DEBIAN);
  const refused = checkNamed(inventories, { fsModule, uid: 1000, gid: 1000 });
  assert.deepEqual(refused.refusal, [
    'a file that the inventory names can be changed by other users, so it is not used:',
    '  /etc/known_hosts: owned by user 1001, not by you or root; fix: sudo chown $(id -un) /etc/known_hosts',
    '  /etc/kube_hosts: writable by its group and others; fix: sudo chmod go-w /etc/kube_hosts',
  ]);
  assert.match(refusalText(refused.problems, 'a file that the inventory names'), /^a file that the inventory names can be changed/);
  assert.deepEqual(checkNamed([{ extraCaFiles: [], ssh: [], kubernetes: [] }], { fsModule, uid: 1000, gid: 1000 }), { refusal: null, problems: [] });
});

test('the private group needs one line of its gid, local sources only and plain numbers', () => {
  const fsOf = (files) => standIn({}, {}, { ...DEBIAN, ...files });
  assert.equal(isPrivateGroup(1000, 1000, fsOf({})), true);
  // The gid twice, in another name or with another member; a compat line that pulls in more.
  assert.equal(isPrivateGroup(1000, 1000, fsOf({ '/etc/group': 'alice:x:1000:\nevil:x:1000:bob\n' })), false);
  assert.equal(isPrivateGroup(1000, 1000, fsOf({ '/etc/group': 'alice:x:1000:\n+::::\n' })), false);
  assert.equal(isPrivateGroup(1000, 1000, fsOf({ '/etc/passwd': `+::::::\n${DEBIAN['/etc/passwd']}` })), false);
  // Ids that are not plain numbers do not match.
  assert.equal(isPrivateGroup(0, 0, fsOf({ '/etc/passwd': 'alice:x::0::/home/alice:/bin/sh\n', '/etc/group': 'alice:x::\n' })), false);
  assert.equal(isPrivateGroup(1000, 1000, fsOf({ '/etc/passwd': 'alice:x:0x3e8:1000::/h:/bin/sh\n' })), false);
  // Users and groups from ldap or sssd, or no nsswitch.conf, or none for a database: not private.
  assert.equal(isPrivateGroup(1000, 1000, fsOf({ '/etc/nsswitch.conf': 'passwd: files sssd\ngroup: files\n' })), false);
  assert.equal(isPrivateGroup(1000, 1000, fsOf({ '/etc/nsswitch.conf': 'passwd: files\ngroup: files ldap\n' })), false);
  assert.equal(isPrivateGroup(1000, 1000, fsOf({ '/etc/nsswitch.conf': 'passwd: compat\n' })), false);
  assert.equal(isPrivateGroup(1000, 1000, standIn({}, {}, { '/etc/passwd': DEBIAN['/etc/passwd'], '/etc/group': DEBIAN['/etc/group'] })), false);
});

test('a private group with others writing too: only the others are named; a file of root with group 0 is not exempt', () => {
  const tree = { ...home, [INVENTORY]: file(1000, 0o666) };
  assert.deepEqual(check(tree, [INVENTORY]).problems, [{ path: INVENTORY, reasons: ['writable by others'], fixes: [`chmod o-w ${INVENTORY}`] }]);
  const root = inspectFiles([ROOT_INVENTORY], { fsModule: standIn({ ...home, [ROOT_INVENTORY]: { ...file(0, 0o660), gid: 0 } }, {}, { ...DEBIAN, '/etc/passwd': 'root:x:0:0::/root:/bin/sh\n', '/etc/group': 'root:x:0:\n' }), uid: 0, gid: 0 });
  assert.deepEqual(root, { problems: [], warn: true });
});

test('a file that the inventory names and that is not there yet: its nearest folder is held to the rule, with no sticky exemption', () => {
  const tree = { ...home, '/tmp/kh-dir': dir(1000, 0o700) };
  const inventory = (path_) => [{ extraCaFiles: [], ssh: [{ options: [`UserKnownHostsFile=${path_}`] }], kubernetes: [] }];
  const run = (path_, failures) => checkNamed(inventory(path_), { fsModule: standIn(tree, failures, DEBIAN), uid: 1000, gid: 1000 });
  // A new name in /tmp can be made by anyone: refused.
  assert.deepEqual(run('/tmp/kh', undefined).refusal, [
    'a file that the inventory names can be changed by other users, so it is not used:',
    '  /tmp: writable by its group and others; the inventory names a file in it that is not there yet: name a file in a folder that only you can write',
  ]);
  // The same folder met above a file that is there, where the sticky bit is fine, does not hide it.
  const both = checkNamed([{ extraCaFiles: [{ path: '/tmp/kh-dir/ca.pem' }], ssh: [{ options: ['UserKnownHostsFile=/tmp/kh'] }], kubernetes: [] }], { fsModule: standIn({ ...tree, '/tmp/kh-dir/ca.pem': file(1000, 0o600) }, {}, DEBIAN), uid: 1000, gid: 1000 });
  assert.deepEqual(both.problems.map(({ path: name }) => name), ['/tmp']);
  // In a folder of yours it is fine, also when several folders are missing.
  assert.deepEqual(run('/tmp/kh-dir/a/b/kh', undefined), { refusal: null, problems: [] });
  // A folder that cannot be resolved is a problem.
  const denied = Object.assign(new Error('no'), { code: 'EACCES' });
  assert.deepEqual(run('/tmp/kh-dir/kh', { realpath: { '/tmp/kh-dir': denied } }).problems.map(({ path: name }) => name), ['/tmp/kh-dir']);
  assert.deepEqual(run('/tmp/kh-dir/kh', { realpath: { '/tmp/kh-dir': new Error('odd') } }).problems[0].reasons, ['cannot be checked: odd']);
  assert.deepEqual(namedFiles([{ extraCaFiles: [], ssh: [{ options: ['UserKnownHostsFile=/dev/null'] }], kubernetes: [] }]), []);
});

test('the nearest folder of a missing file is the root when nothing above it is there', () => {
  const result = inspectFiles(['/nowhere/at/all'], { fsModule: standIn({ '/': dir(0, 0o755) }, {}, DEBIAN), uid: 1000, gid: 1000, missing: true });
  assert.deepEqual(result, { problems: [], warn: false });
});

test('the known hosts files of the routes of a real inventory are named too', async () => {
  const { validateInventory } = await import('../src/inventory.js');
  const inventory = validateInventory({
    targets: {
      postgres: [{
        name: 'db1', host: 'db1.example.com', database: 'shop', userEnv: 'DB1_USER', passwordEnv: 'DB1_PASSWORD', allow: ['select 1'], description: 'd',
        tunnel: { host: 'bastion1.example.com', options: ['UserKnownHostsFile=/etc/route_hosts'] },
      }],
    },
  });
  assert.deepEqual(namedFiles([inventory]), ['/etc/route_hosts']);
});

test('nothing there at all, not even the root: the root is the folder that cannot be checked', () => {
  const result = inspectFiles(['/nowhere/at/all'], { fsModule: standIn({}, {}, DEBIAN), uid: 1000, gid: 1000, missing: true });
  assert.deepEqual(result.problems.map(({ path: name, reasons }) => [name, reasons]), [['/', ['cannot be checked: ENOENT']]]);
});

// The layout of macOS: /tmp and /var are links, with a relative target, to folders of /private that root owns.
const mac = {
  '/': dir(0, 0o755),
  '/private': dir(0, 0o755),
  '/private/tmp': dir(0, 0o1777),
  '/private/tmp/x': dir(1000, 0o700),
  '/private/tmp/x/inventory.json': file(1000, 0o600),
  '/private/var': dir(0, 0o755),
  '/private/var/folders': dir(0, 0o755),
  '/private/var/folders/zz': dir(1000, 0o700),
  '/private/var/folders/zz/inventory.json': file(1000, 0o600),
  '/tmp': { uid: 0, mode: 0o755, to: 'private/tmp' },
  '/var': { uid: 0, mode: 0o755, to: 'private/var' },
};

test('the links of macOS: an inventory in /tmp or in /var/folders passes, since /private/tmp is a sticky folder of root above it', () => {
  assert.deepEqual(check(mac, ['/tmp/x/inventory.json'], undefined, {}), { problems: [], warn: true });
  assert.deepEqual(check(mac, ['/var/folders/zz/inventory.json'], undefined, {}), { problems: [], warn: true });
  assert.deepEqual(check(mac, ['/private/tmp/x/inventory.json'], undefined, {}), { problems: [], warn: true });
});

test('a link that is the inventory file itself has its target checked strictly: a sticky folder of root is no file', () => {
  const tree = { ...mac, '/home': dir(0, 0o755), '/home/alice': dir(1000, 0o755), '/home/alice/inv.json': { uid: 1000, mode: 0o777, to: '/tmp' } };
  assert.deepEqual(texts(check(tree, ['/home/alice/inv.json'], undefined, {})), ['/private/tmp: writable by its group and others']);
  // The mode of a folder of the system is no fix.
  assert.deepEqual(check(tree, ['/home/alice/inv.json'], undefined, {}).problems[0].fixes, []);
});

test('a link to a folder that others can write and that has no sticky bit is still refused', () => {
  const tree = {
    ...mac, '/srv': dir(0, 0o777), '/srv/cfg': dir(1000, 0o700), '/srv/cfg/inventory.json': file(1000, 0o600),
    '/private/tmp/cfg': { uid: 1000, mode: 0o777, to: '/srv/cfg' },
  };
  assert.deepEqual(texts(check(tree, ['/tmp/cfg/inventory.json'], undefined, {})), ['/srv: writable by its group and others']);
});

test('a file named in the inventory and not there yet, on the layout of macOS: /tmp is refused with the note, a folder of yours is fine', () => {
  const run = (file) => checkNamed([{ extraCaFiles: [{ path: file }], ssh: [], kubernetes: [] }], { fsModule: standIn(mac, {}, {}), uid: 1000, gid: 1000 });
  assert.deepEqual(run('/tmp/new.json').problems.map(({ path: name, reasons, fixes }) => [name, reasons.at(-1), fixes]), [
    ['/private/tmp', 'the inventory names a file in it that is not there yet: name a file in a folder that only you can write', []],
  ]);
  assert.deepEqual(run('/tmp/x/new.json'), { refusal: null, problems: [] });
});
