// Random file systems and what Node's check says of them.
//   node access.mjs made COUNT SEED out.jsonl.gz   made-up file systems (the standIn of the JavaScript tests)
//   node access.mjs real COUNT SEED out.jsonl.gz   folders made on this machine, with modes and links
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const src = path.join(here, '../../../../../src');
const access = await import(path.join(src, 'inventory-access.js'));

const [mode, count, seed, out] = process.argv.slice(2);
let state = (Number(seed) % 2147483646) + 1;
const next = (n) => {
  state = (state * 48271) % 2147483647;
  return state % n;
};
const pick = (list) => list[next(list.length)];

// standIn of test/inventory-access.test.js, word for word in what it does.
function standIn(tree, failures, files) {
  const inodes = new Map(Object.keys(tree).map((name, i) => [name, i + 1]));
  const fail = (code) => Object.assign(new Error(''), { code });
  const given = (call, name) => {
    const failure = failures[call]?.[name];
    if (failure !== undefined) throw Object.assign(new Error(failure.message ?? ''), failure.code === undefined ? {} : { code: failure.code });
  };
  const resolve = (name, seen = 0) => {
    if (seen > 8) throw fail('ELOOP');
    const parts = name.split('/').filter(Boolean);
    let at = '';
    for (const [i, part] of parts.entries()) {
      at = `${at}/${part}`;
      const node = tree[at];
      if (node === undefined) throw fail('ENOENT');
      if (node.to !== undefined) return resolve(path.join(path.resolve(path.dirname(at), node.to), ...parts.slice(i + 1)), seen + 1);
    }
    return at === '' ? '/' : at;
  };
  const nodeOf = (name) => {
    const real = path.join(resolve(path.dirname(name)), path.basename(name));
    return tree[name] === undefined ? real : name;
  };
  const statOf = (name) => {
    const node = tree[name];
    if (node === undefined) throw fail('ENOENT');
    return {
      uid: node.uid, gid: node.gid ?? 1000, mode: node.mode, dev: 1, ino: inodes.get(name) ?? 0,
      isDirectory: () => node.dir === true, isSymbolicLink: () => node.to !== undefined,
    };
  };
  return {
    readFileSync: (name) => {
      if (files[name] === undefined) throw fail('ENOENT');
      return files[name];
    },
    realpathSync: (name) => (given('realpath', name), resolve(name)),
    lstatSync: (name) => (given('lstat', name), statOf(nodeOf(name))),
    statSync: (name) => (given('stat', name), statOf(resolve(name))),
    readlinkSync: (name) => {
      given('readlink', name);
      const to = tree[nodeOf(name)]?.to;
      if (to === undefined) throw fail('EINVAL');
      return to;
    },
  };
}

const NAMES = ['a', 'b', 'c', 'home', 'tmp', "it's", 'a b', 'é', 'x+y'];
const MODES = [0o600, 0o700, 0o755, 0o644, 0o660, 0o770, 0o775, 0o664, 0o666, 0o777, 0o606, 0o1777, 0o1775, 0o1666, 0o2770, 0o1700, 0o620, 0o602];
const relative = () => Array.from({ length: next(3) + 1 }, () => pick([...NAMES.slice(0, 4), '..', '..', '.'])).join('/');

function madeTree() {
  const tree = { '/': { uid: pick([0, 0, 0, 1000, 1001]), mode: pick([0o755, 0o755, 0o777, 0o1777]), dir: true } };
  const paths = ['/'];
  for (let i = next(14) + 2; i > 0; i -= 1) {
    const parent = pick(paths.filter((p) => tree[p].dir));
    const name = path.join(parent, pick(NAMES));
    if (tree[name] !== undefined) continue;
    const node = { uid: pick([0, 0, 1000, 1000, 1001]) };
    if (next(3) === 0) node.gid = pick([0, 50, 1000, 1001]);
    node.mode = next(3) === 0 ? pick(MODES) : pick([0o600, 0o755, 0o700, 0o644]);
    const kind = next(10);
    if (kind < 5) node.dir = true;
    else if (kind < 7) {
      node.mode = 0o777;
      node.to = next(2) === 0 ? pick(paths) : relative();
    }
    tree[name] = node;
    paths.push(name);
  }
  return { tree, paths };
}

const PASSWD = 'root:x:0:0::/root:/bin/sh\nalice:x:1000:1000::/home/alice:/bin/sh\nbob:x:1001:1001::/home/bob:/bin/sh\n';
const GROUP = 'root:x:0:\nalice:x:1000:\nbob:x:1001:\nstaff:x:50:alice\n';
const NSS = 'passwd:         files systemd\ngroup:          files [SUCCESS=merge] systemd # local\nhosts: files dns\n';

// A text of /etc with one change, or as it is.
const changed = (text) => {
  if (next(5) !== 0) return text;
  const lines = text.split('\n');
  const at = next(lines.length);
  const change = next(4);
  if (change === 0) lines.splice(at, 0, pick(['+::::::', '-x', 'alice:x:1000:1000', 'evil:x:1000:bob', 'x:y:1000', 'carol:x:1002:1000::/c:/bin/sh', 'group: sss', 'passwd: files ldap', 'group:files', '# c', 'alice:x:1000:alice,,bob', 'alice:x:01000:alice', '']));
  else if (change === 1) lines.splice(at, 1);
  else if (change === 2) lines[at] = lines[at].replace(pick(['alice', '1000', 'files', ':', '[', ']', 'systemd']), pick(['bob', '1001', 'sss', '', '[x', '] ldap', '+', '#']));
  else lines[at] += pick([',bob', ',alice', ' ldap', '\r', ' [NOTFOUND=return]', ':', ' #ldap', '\u00a0sss']);
  return lines.join('\n');
};

const said = (run) => {
  try {
    return run();
  } catch (err) {
    return { error: err.message };
  }
};

function outcome(files, options, what) {
  const { problems, warn } = access.inspectFiles(files, options);
  return { problems, warn, lines: access.refusalLines(problems, what), line: access.refusalText(problems, what) };
}

function made() {
  const { tree, paths } = madeTree();
  const somewhere = () => {
    const at = next(3) === 0 ? path.join(pick(paths), pick(NAMES), next(2) === 0 ? pick(NAMES) : '') : pick(paths);
    return next(12) === 0 ? `${at}/../${pick(NAMES)}` : at;
  };
  const failures = {};
  if (next(5) === 0) {
    const call = pick(['realpath', 'lstat', 'readlink', 'stat']);
    failures[call] = { [pick(paths)]: pick([{ code: 'EACCES' }, { code: 'ENOENT' }, { code: 'ENOTDIR' }, { message: 'odd' }]) };
  }
  const etc = {};
  for (const [name, text] of [['/etc/passwd', PASSWD], ['/etc/group', GROUP], ['/etc/nsswitch.conf', NSS]]) {
    if (next(30) !== 0) etc[name] = changed(text);
  }
  const files = Array.from({ length: next(3) + 1 }, somewhere);
  const uid = pick([1000, 1000, 1000, 0, 1001]);
  const gid = pick([1000, 1000, 0, 1001, 50]);
  const missing = next(2) === 0;
  const fsModule = standIn(tree, failures, etc);
  const code = pick(['EACCES', 'EPERM', 'EROFS', 'ENOTDIR', undefined]);
  const file = somewhere();
  const result = outcome(files, { fsModule, uid, gid, missing }, pick(['the inventory', 'a file that the inventory names']));
  const what = result.lines[0]?.startsWith('the inventory') ? 'the inventory' : 'a file that the inventory names';
  return {
    tree, failures, etc, files, uid, gid, missing, what, code: code ?? null, file,
    out: JSON.stringify({
      ...result, private: access.isPrivateGroup(uid, gid, fsModule), unwritable: access.unwritableText(file, { code }, fsModule),
    }),
  };
}

// Folders and links on this machine, all of who runs this: who owns a node, and so the sticky bit, which counts only
// for root, is the matter of the made-up trees.
function real() {
  const root = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'ksp-real-')));
  const nodes = [];
  const folders = [''];
  const all = [''];
  for (let i = next(12) + 2; i > 0; i -= 1) {
    const name = `${pick(folders)}/${pick(NAMES)}`.replace(/^\//, '');
    if (all.includes(name)) continue;
    const kind = next(10);
    if (kind < 5) {
      nodes.push(['d', name, (next(3) === 0 ? pick(MODES) : 0o700) & ~0o1000]);
      fs.mkdirSync(path.join(root, name));
      folders.push(name);
    } else if (kind < 7) {
      const to = next(3) === 0 ? `@R/${pick(all)}` : relative();
      nodes.push(['l', name, to]);
      fs.symlinkSync(to.replace('@R', root), path.join(root, name));
    } else {
      nodes.push(['f', name, (next(3) === 0 ? pick(MODES) : 0o600) & ~0o1000]);
      fs.writeFileSync(path.join(root, name), 'x');
    }
    all.push(name);
  }
  // Modes last, and after the entries: the umask plays no part.
  for (const [type, name, m] of [...nodes].reverse()) if (type !== 'l') fs.chmodSync(path.join(root, name), m | (type === 'd' ? 0o700 : 0o400));
  fs.chmodSync(root, 0o700);
  const somewhere = () => {
    const at = path.join(root, next(3) === 0 ? `${pick(all)}/${pick(NAMES)}` : pick(all));
    return next(8) === 0 ? `${at}/../${pick(NAMES)}` : at;
  };
  const files = Array.from({ length: next(3) + 1 }, somewhere);
  const missing = next(2) === 0;
  // A group that no file has: whether a group of this machine is private plays no part.
  const walked = [];
  const fsModule = { ...fs, lstatSync: (name) => (walked.push(name), fs.lstatSync(name)) };
  const result = outcome(files, { fsModule, uid: process.getuid(), gid: 4242, missing }, 'the inventory');
  // A case that leads out of the folder says something of what is above it, which is not the same on every system and
  // for every user who runs the test: it is made anew. So is one that warns only by who owns that.
  const inside = (name) => name === root || name.startsWith(`${root}/`);
  const target = ([, name, to]) => path.resolve(root, path.dirname(name), to.replace('@R', root));
  const leaves = !files.every((file) => inside(path.resolve(file))) || !nodes.filter(([type]) => type === 'l').every((node) => inside(target(node)))
    || !result.problems.every((problem) => inside(problem.path));
  if (leaves || (walked.length > 0 && !walked.some(inside))) {
    fs.rmSync(root, { recursive: true, force: true });
    return real();
  }
  const line = {
    nodes, files, missing, out: JSON.stringify(result),
  };
  fs.rmSync(root, { recursive: true, force: true });
  return JSON.parse(JSON.stringify(line).replaceAll(root, '@R'));
}

const gzip = zlib.createGzip({ level: 9 });
const done = new Promise((resolve) => gzip.pipe(fs.createWriteStream(out)).on('finish', resolve));
for (let i = 0; i < Number(count); i += 1) {
  if (!gzip.write(`${JSON.stringify(mode === 'real' ? real() : made())}\n`)) await new Promise((resolve) => gzip.once('drain', resolve));
}
gzip.end();
await done;
console.log(`${count} lines`);
