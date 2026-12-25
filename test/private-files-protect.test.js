import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { validateInventory } from '../src/inventory/inventory.js';
import { kindByKey } from '../src/kinds/index.js';
import { offLimits } from '../src/secrets/secret-file.js';
import { sessionProtected } from '../src/kinds/local/folder.js';
import { tempDir } from './temp.js';
import './guard.js';

// The private files of keys and kubeconfigs (<session>/private/) are closed to fileRoots and to every rule of every
// kind that reads a file on this machine, also through a link.

function world() {
  const base = fs.realpathSync(tempDir('ksp-'));
  const state = path.join(base, 'st');
  const folder = path.join(state, 'session', 'private');
  fs.mkdirSync(folder, { recursive: true });
  const key = path.join(folder, 'web1.identityFile');
  fs.writeFileSync(key, 'made-up\n');
  const proj = path.join(base, 'proj');
  fs.mkdirSync(proj);
  fs.writeFileSync(path.join(proj, 'plain.txt'), 'a\n');
  fs.symlinkSync(key, path.join(proj, 'link'));
  fs.symlinkSync(folder, path.join(proj, 'dirlink'));
  const env = { ...process.env, KSPROXY_STATE_DIR: state, KSPROXY_CONFIG_DIR: path.join(base, 'cfg') };
  return {
    base, state, folder, key, proj, env, protected: sessionProtected([], env),
  };
}
const one = (kind, entry) => validateInventory({ targets: { [kind]: [entry] } })[kind][0];
const allowed = (kind, target, input, env) => kindByKey(kind).decide(target, input, env).allowed === true;
const spellings = (w) => [w.key, path.join(w.proj, 'link'), path.join(w.proj, 'dirlink', 'web1.identityFile')];

test('a local target refuses the private files, by path and by link', () => {
  const w = world();
  for (const cwd of [w.proj, w.base]) {
    const target = { ...one('local', { name: 'l', cwd, allow: ['cat *'] }), protected: w.protected };
    for (const word of ['link', 'dirlink/web1.identityFile', w.key]) {
      assert.equal(allowed('local', target, `cat ${word}`, w.env), false, `${cwd} ${word}`);
    }
  }
});

test('a kubernetes target refuses them in --from-file and -f, whatever its fileRoots and manifestRoots', () => {
  const w = world();
  for (const root of [w.proj, w.base, w.state, '/']) {
    const target = {
      ...one('kubernetes', {
        name: 'k', kubeconfig: '/k', proxyPort: 18001, fileRoots: [root], manifestRoots: [root], allow: ['create ...', 'apply ...'],
      }),
      protected: w.protected,
    };
    for (const file of spellings(w)) {
      assert.equal(allowed('kubernetes', target, ['create', 'configmap', 'x', `--from-file=${file}`], w.env), false, `${root} from-file ${file}`);
      assert.equal(allowed('kubernetes', target, ['apply', '-f', file], w.env), false, `${root} -f ${file}`);
      assert.equal(allowed('kubernetes', target, ['apply', `--filename=${file}`], w.env), false, `${root} --filename ${file}`);
    }
  }
  const target = one('kubernetes', {
    name: 'k', kubeconfig: '/k', proxyPort: 18001, manifestRoots: [w.base], allow: ['apply ...'],
  });
  assert.equal(allowed('kubernetes', target, ['apply', '-f', path.join(w.proj, 'plain.txt')], w.env), true);
});

test('a command target refuses a word into the state folder unless a rule writes it', () => {
  const w = world();
  const target = one('command', { name: 'c', program: 'cat', allow: ['*', '* *'] });
  const up = `../../session/private/web1.identityFile`;
  const url = `file://${w.key.replace('/session/', '/%73ession/')}`;
  for (const word of [...spellings(w), `file=${w.key}`, `@${w.key}`, `x:${w.key}`, `x,${w.key}`, `file://${w.key}`, url, up, w.base, '/', w.state]) {
    const got = kindByKey('command').decide(target, word, w.env);
    assert.deepEqual([got.allowed, got.short], [false, 'ksproxy files'], word);
  }
  for (const word of [path.join(w.proj, 'plain.txt'), 'plain.txt', 'a=b', 'file:%zz', 'http://web1.example.com/a', '../../../../../../../../../../etc/hostname']) {
    assert.equal(kindByKey('command').decide(target, word, w.env).short === 'ksproxy files', false, word);
  }
  const written = one('command', { name: 'c', program: 'cat', allow: [w.key] });
  assert.equal(allowed('command', written, w.key, w.env), true);
});

test('a kafka target refuses a path to them unless a rule writes it', () => {
  const w = world();
  const target = { ...one('kafka', { name: 'f', bootstrap: 'kafka1:9092', allow: ['topics ...', 'topics --describe --topic *'] }), programs: { topics: '/bin/true' } };
  for (const file of spellings(w)) {
    assert.equal(allowed('kafka', target, `topics ${file}`, w.env), false, file);
    assert.equal(allowed('kafka', target, `topics --command-config ${file}`, w.env), false, file);
  }
});

test('a kubernetes target refuses a path into the state folder for every flag that no rule names', () => {
  const w = world();
  const target = one('kubernetes', {
    name: 'k', kubeconfig: '/k', proxyPort: 18001, allow: ['create configmap * --from-env-file *', 'create secret tls * --cert * --key *'],
  });
  for (const file of spellings(w)) {
    for (const args of [['create', 'configmap', 'x', '--from-env-file', file], ['create', 'configmap', 'x', `--from-env-file=${file}`], ['create', 'secret', 'tls', 'x', '--cert', file, '--key', file]]) {
      const got = kindByKey('kubernetes').decide(target, args, w.env);
      assert.equal(got.allowed, false, args.join(' '));
    }
  }
  const up = path.relative(process.cwd(), w.key);
  assert.equal(kindByKey('kubernetes').decide(target, ['create', 'configmap', 'x', '--from-env-file', up], w.env).short, 'ksproxy files');
  assert.equal(allowed('kubernetes', target, ['create', 'configmap', 'x', '--from-env-file', path.join(w.proj, 'plain.txt')], w.env), true);
});

// Spellings that reach the folder only once links are followed one part at a time, and file: URLs with a host.
const linked = (w) => [
  `${w.proj}/dirlink/../private/web1.identityFile`,
  `file://localhost${w.key}`,
  `file:${w.key}`,
  `x=file://localhost${w.key}`,
  `file://localhost${w.proj}/dirlink/../private/web1.identityFile`,
];
const SYSTEM = ['/proc', '/proc/meminfo', '/proc/self/root/etc/hostname', '/dev/fd/3', '/dev/stdin', '/sys/class', 'file:///proc/meminfo', 'a=/sys/x', `${'../'.repeat(40)}proc/meminfo`];

test('a command target follows links one part at a time, and reads the path of a file: URL', () => {
  const w = world();
  const target = one('command', { name: 'c', program: 'cat', allow: ['*'] });
  for (const word of linked(w)) {
    const got = kindByKey('command').decide(target, word, w.env);
    assert.deepEqual([got.allowed, got.short], [false, 'ksproxy files'], word);
  }
  for (const word of ['file://localhost/etc/hostname', `${w.proj}/nothing/../plain.txt`, '/dev/null', 'http://web1.example.com/proc/x']) {
    assert.equal(allowed('command', target, word, w.env), true, word);
  }
});

test('a command target refuses a word with a part in /proc, /dev/fd or /sys unless a rule writes it', () => {
  const w = world();
  const target = one('command', { name: 'c', program: 'cat', allow: ['*', '/proc/meminfo'] });
  for (const word of SYSTEM.filter((one) => one !== '/proc/meminfo')) {
    const got = kindByKey('command').decide(target, word, w.env);
    assert.deepEqual([got.allowed, got.short], [false, 'system path'], word);
  }
  assert.equal(allowed('command', target, '/proc/meminfo', w.env), true);
});

test('a kubernetes target refuses the same spellings for a word that no rule writes', () => {
  const w = world();
  const target = one('kubernetes', { name: 'k', kubeconfig: '/k', proxyPort: 18001, allow: ['create configmap * --from-env-file *'] });
  const args = (file) => ['create', 'configmap', 'x', '--from-env-file', file];
  for (const word of [...linked(w), ...SYSTEM]) assert.equal(allowed('kubernetes', target, args(word), w.env), false, word);
  assert.equal(kindByKey('kubernetes').decide(target, args('/proc/meminfo'), w.env).short, 'system path');
});

test('a file: word that is no URL is still read as a path', () => {
  const w = world();
  assert.equal(offLimits(`file://[bad]${w.key}`, { from: w.proj, env: w.env }), 'state');
  assert.equal(offLimits('file://[bad]/etc/hostname', { from: w.proj, env: w.env }), null);
});

// A path that itself holds "=", "@", ":" or ",", which also separate the parts of a word.
function separatorWords(w) {
  const shop = path.join(w.base, '@shop');
  fs.mkdirSync(shop);
  const words = [
    `${shop}/../st/session/private/web1.identityFile`,
    // As many .. as shop is deep: the temp folder is deeper on macOS, under /private.
    `${shop}${'/..'.repeat(shop.split('/').length - 1)}/proc/meminfo`,
  ];
  for (const sign of ['@', ':', ',', '=']) {
    const link = path.join(w.proj, `s${sign}l`);
    fs.symlinkSync(w.folder, link);
    words.push(`${link}/web1.identityFile`);
  }
  return words;
}
const decorated = (word) => [word, `k=${word}`, `@${word}`, `a:${word}`, `/etc/hostname,${word}`, `${word}:/etc/hostname`];
const kubeArgs = (word) => ['create', 'configmap', 'x', '--from-env-file', word];
const envFile = () => one('kubernetes', { name: 'k', kubeconfig: '/k', proxyPort: 18001, allow: ['create configmap * --from-env-file *'] });
const everyWord = () => one('command', { name: 'c', program: 'cat', allow: ['*'] });

test('a path that holds a separator is checked whole, and as a part of a word', () => {
  const w = world();
  for (const word of separatorWords(w).flatMap(decorated)) {
    assert.equal(allowed('command', everyWord(), word, w.env), false, word);
    assert.equal(allowed('kubernetes', envFile(), kubeArgs(word), w.env), false, word);
  }
});

test('a state folder whose own path holds a separator is checked the same way', () => {
  for (const sign of ['@', ':', ',', '=']) {
    const base = fs.realpathSync(tempDir('ksp-'));
    const state = path.join(base, `u${sign}example.com`, 'st');
    const folder = path.join(state, 'session', 'private');
    fs.mkdirSync(folder, { recursive: true });
    const key = path.join(folder, 'web1.identityFile');
    fs.writeFileSync(key, 'made-up\n');
    const env = { ...process.env, KSPROXY_STATE_DIR: state, KSPROXY_CONFIG_DIR: path.join(base, 'cfg') };
    for (const word of decorated(key)) {
      assert.equal(allowed('command', everyWord(), word, env), false, word);
      assert.equal(allowed('kubernetes', envFile(), kubeArgs(word), env), false, word);
    }
  }
});

test('a word of very many parts is checked in time', () => {
  const w = world();
  const started = Date.now();
  offLimits(`${'a:'.repeat(4000)}${w.key}`, { from: w.proj, env: w.env, relative: true });
  assert.equal(offLimits(`${'a:'.repeat(4000)}${w.key}`, { from: w.proj, env: w.env }), 'state');
  assert.ok(Date.now() - started < 5000);
});

test('a run of very many parts is checked, whatever stands after it', () => {
  const w = world();
  fs.mkdirSync(path.join(w.base, '@shop'));
  fs.symlinkSync(w.state, path.join(w.base, 'lnk'));
  for (const sign of [':', ',']) {
    const word = `${w.base}${'/@shop/..'.repeat(18)}/lnk/session/private/web1.identityFile${sign}x${'/..'.repeat(12)}/tmp`;
    assert.equal(allowed('command', everyWord(), word, w.env), false, word);
    assert.equal(allowed('kubernetes', envFile(), kubeArgs(word), w.env), false, word);
  }
});

test('a word of many paths is answered quickly, and a long list of columns still passes', () => {
  const w = world();
  for (const word of ['/a:'.repeat(1300), '/a:'.repeat(4000), 'file:'.repeat(2000), 'a:'.repeat(4000)]) {
    for (const [kind, target, input] of [['command', everyWord(), word], ['kubernetes', envFile(), kubeArgs(word)]]) {
      const started = Date.now();
      allowed(kind, target, input, w.env);
      assert.ok(Date.now() - started < 900, `${kind} ${word.slice(0, 12)}: ${Date.now() - started} ms`);
    }
  }
  const many = kindByKey('command').decide(everyWord(), '/a:'.repeat(1300), w.env);
  assert.deepEqual([many.allowed, many.short], [false, 'too many paths']);
  const columns = `custom-columns=${Array.from({ length: 100 }, (_, i) => `C${i}:.metadata.name`).join(',')}`;
  assert.equal(allowed('kubernetes', envFile(), kubeArgs(columns), w.env), true);
  assert.equal(allowed('command', everyWord(), columns, w.env), true);
});

test('a state folder written with a trailing slash is the same folder', () => {
  const w = world();
  assert.equal(offLimits(w.key, { from: w.proj, env: { ...w.env, KSPROXY_STATE_DIR: `${w.state}/` } }), 'state');
});

test('a folder to read from that cannot be resolved is taken as written', () => {
  const w = world();
  const loop = path.join(w.base, 'loop');
  fs.symlinkSync(loop, loop);
  assert.equal(offLimits('/etc/hostname', { from: loop, env: w.env }), null);
  assert.equal(offLimits(w.key, { from: loop, env: w.env }), 'state');
});

test('a long JSON patch of a kubectl call is no path, and passes', () => {
  const w = world();
  const target = one('kubernetes', { name: 'k', kubeconfig: '/k', proxyPort: 18001, allow: ['patch deployment web -p *'] });
  for (const count of [60, 80]) {
    const vars = Array.from({ length: count }, (_, i) => ({ name: `V${i}`, value: `x${i}` }));
    const patch = JSON.stringify({ spec: { template: { spec: { containers: [{ name: 'web', env: vars }] } } } });
    const got = kindByKey('kubernetes').decide(target, ['patch', 'deployment', 'web', '-p', patch], w.env);
    assert.equal(got.allowed, true, `${count}: ${got.short}`);
  }
});

// A Mac opens the same folder under several names: in other letters, with an accent in one or two parts, through
// /System/Volumes/Data, and behind /.nofollow. On another system the look-ups of fs are those of such a volume.
function macVolume(t, base) {
  const here = process.platform;
  if (here === 'darwin') return;
  Object.defineProperty(process, 'platform', { value: 'darwin' });
  t.after(() => Object.defineProperty(process, 'platform', { value: here }));
  const { lstatSync, readlinkSync, realpathSync } = fs;
  const { native } = realpathSync;
  const same = (a, b) => a.normalize('NFC').toLowerCase() === b.normalize('NFC').toLowerCase();
  const system = path.join(base, 'system');
  // etc is a folder of its own there, another one than /etc, and dev is not there.
  const data = path.join(system, 'Volumes', 'Data');
  fs.mkdirSync(path.join(data, 'etc'), { recursive: true });
  const found = (file) => {
    let at = '/';
    let names = file.replace(/^\/\.nofollow(?=\/)/, '').split('/').filter((name) => name !== '');
    if (names.length > 3 && same(names.slice(0, 3).join('/'), 'System/Volumes/Data')) {
      names = names.slice(3);
      if (['etc', 'dev'].includes(names[0])) at = data;
    }
    if (at === '/' && same(names[0] ?? '', 'System')) [at, names] = [system, names.slice(1)];
    for (const name of names) {
      const listed = fs.readdirSync(at).find((one) => same(one, name));
      at = path.join(at, listed ?? name);
      if (listed === undefined) break;
    }
    return at;
  };
  t.mock.method(fs, 'lstatSync', (file, options) => lstatSync(found(file), options));
  t.mock.method(fs, 'readlinkSync', (file) => readlinkSync(found(file)));
  // This one keeps the start of a second path of the same file.
  t.mock.method(realpathSync, 'native', (file) => `${/^(\/\.nofollow|\/System\/Volumes\/Data)(?=\/)/.exec(file)?.[0] ?? ''}${native(found(file))}`);
  // This one gives the letters as they were written.
  t.mock.method(fs, 'realpathSync', (file) => {
    const real = native(found(file));
    return same(real, file) ? file : real;
  });
}

function macWorld(t, name = 'Stàte') {
  const base = fs.realpathSync(tempDir('ksp-'));
  const state = path.join(base, name);
  const key = path.join(state, 'session', 'private', 'web1.identityFile');
  fs.mkdirSync(path.dirname(key), { recursive: true });
  fs.writeFileSync(key, 'made-up\n');
  const proj = path.join(base, 'proj');
  fs.mkdirSync(path.join(base, `${name}2`));
  fs.mkdirSync(proj);
  fs.writeFileSync(path.join(proj, 'plain.txt'), 'a\n');
  fs.symlinkSync(key.replace(name, name.toUpperCase()), path.join(proj, 'link'));
  fs.symlinkSync(state, path.join(base, 'to-state'));
  macVolume(t, base);
  return {
    base, state, key, proj, env: { ...process.env, KSPROXY_STATE_DIR: state, KSPROXY_CONFIG_DIR: path.join(base, 'cfg') },
  };
}

test('a Mac finds the state folder under every name that the system takes for it', (t) => {
  const w = macWorld(t);
  const reach = (word, options) => offLimits(word, { from: w.proj, env: w.env, platform: 'darwin', ...options });
  const names = [
    w.key,
    w.key.replace('Stàte', 'stàte'),
    w.key.replace('Stàte', 'Sta\u0300te'),
    w.key.toUpperCase(),
    `/System/Volumes/Data${w.key}`,
    `/system/volumes/data${w.key.toLowerCase()}`,
    path.join(w.proj, 'link'),
    `${w.proj}/../STÀTE/session`,
    '../sta\u0300te/session/private',
  ];
  for (const word of names) {
    for (const given of [word, `--file=${word}`, `k:${word}`]) assert.equal(reach(given), 'state', given);
  }
  for (const word of [`file://${w.key.toUpperCase()}`, `file://${encodeURI(w.key.replace('à', 'a\u0300'))}`]) assert.equal(reach(word), 'state', word);
  const from = path.join(w.state, 'work', 'call');
  for (const word of ['../../SESSION/private', '../../../STÀTE/session/private', '../..', '../../../stàte']) {
    assert.equal(reach(word, { from }), 'state', word);
  }
  for (const word of [path.join(w.base, 'STÀTE2', 'x'), path.join(w.proj, 'PLAIN.txt'), '../PROJ/plain.txt', '/System/Library', w.base.toUpperCase()]) {
    assert.equal(reach(word), null, word);
  }
  // The state folder as the owner may write it.
  for (const dir of [w.state.toUpperCase(), `/System/Volumes/Data${w.state}`, `/system/volumes/DATA${w.state}`, path.join(w.base, 'TO-state')]) {
    const env = { ...w.env, KSPROXY_STATE_DIR: dir };
    for (const word of [w.key, w.key.toLowerCase(), `/System/Volumes/Data${w.key}`]) assert.equal(reach(word, { env }), 'state', `${dir} ${word}`);
  }
  assert.equal(reach(w.key, { env: { ...w.env, KSPROXY_STATE_DIR: path.join(w.base, 'not', 'there') } }), null);
});

test('a Mac finds it behind the starts that the system takes off a path, and by a number', (t) => {
  const w = macWorld(t);
  const reach = (word, platform = 'darwin') => offLimits(word, { from: w.proj, env: w.env, platform });
  const { dev, ino } = fs.lstatSync(w.key);
  for (const word of [`/.nofollow${w.key}`, `/.resolve/1${w.key}`, `/.vol/${dev}/2${w.key}`, `/.vol/${dev}/${ino}`, '/.nofollow/dev/fd/3']) {
    for (const given of [word, `--file=${word}`, `file://${word}`, `/dev/..${word}`]) {
      assert.equal(reach(given), 'system', given);
      assert.equal(reach(given, 'linux'), null, given);
    }
  }
  assert.equal(reach('/.nofollower/x'), null);
  assert.equal(reach(`/System/Volumes/Data${w.key}`, 'linux'), null);
});

test('a Mac leaves a folder of its second path to the parent of the first', (t) => {
  const w = macWorld(t);
  const reach = (word, dir = w.state) => offLimits(word, { from: w.proj, env: { ...w.env, KSPROXY_STATE_DIR: dir }, platform: 'darwin' });
  // A folder that the disk has, and that is not above the state folder.
  const other = `/System/Volumes/Data${fs.existsSync('/Library') ? '/Library' : '/usr'}`;
  assert.equal(reach(`${other}/../dev/fd/3`), 'system');
  assert.equal(reach(`${other}/..${w.key}`), 'state');
  assert.equal(reach(`${other}/../dev/fd/3`, `/system/volumes/data${w.state}`), 'system');
  assert.equal(reach(`${other}/../System/Volumes/Data${w.key}`), 'state');
  assert.equal(reach(`${other}/x`), null);
  for (const word of ['/System/Volumes/Data/not-there/x', '/System/Volumes/Data/etc/../dev/fd/3']) assert.equal(reach(word), null, word);
});

test('a Mac finds the folders above the state folder, and those of the system, under every name too', (t) => {
  const w = macWorld(t);
  const reach = (word, parents = true) => offLimits(word, {
    from: w.proj, env: w.env, platform: 'darwin', parents,
  });
  for (const word of ['/', w.base, w.base.toUpperCase(), '..', '/System', '/system', '/System/Volumes', '/SYSTEM/volumes', '/System/Volumes/Data', `/System/Volumes/Data${w.base}`]) {
    assert.equal(reach(word), 'state', word);
    assert.equal(reach(word, false), null, word);
  }
  for (const word of [w.proj.toUpperCase(), '/System/Library']) assert.equal(reach(word), null, word);
  for (const word of ['/dev/fd/3', '/DEV/fd/3', 'x=/Dev/fd', ...(fs.existsSync('/proc') ? ['/PROC/version'] : [])]) assert.equal(reach(word), 'system', word);
});

test('the rules of command and kubernetes keep every such name out', (t) => {
  const w = macWorld(t, 'State');
  const short = (kind, target, args) => {
    const decided = kindByKey(kind).decide(target, args, w.env);
    return decided.allowed ? 'yes' : decided.short;
  };
  for (const [word, wanted] of [
    [w.key.replace('State', 'STATE'), 'ksproxy files'],
    [`/System/Volumes/Data${w.key}`, 'ksproxy files'],
    [`/.nofollow${w.key}`, 'system path'],
    [path.join(w.proj, 'plain.txt'), 'yes'],
  ]) {
    assert.equal(short('command', everyWord(), word), wanted, word);
    assert.equal(short('kubernetes', envFile(), kubeArgs(word)), wanted, word);
  }
  // A program may read a whole folder.
  assert.equal(short('command', everyWord(), w.base.toUpperCase()), 'ksproxy files');
});

test('a manifest is never one of them, also when a rule writes it under another name', (t) => {
  const w = macWorld(t);
  const plain = path.join(w.proj, 'PLAIN.txt');
  const words = [w.key.replace('Stàte', 'STÀTE'), w.key.replace('Stàte', 'Sta\u0300te'), `/System/Volumes/Data${w.key}`, plain, `/.nofollow${w.key}`];
  const target = one('kubernetes', {
    name: 'k', kubeconfig: '/k', proxyPort: 18001, manifestRoots: ['/'], allow: words.map((word) => `apply -f ${word}`),
  });
  const decided = words.map((word) => kindByKey('kubernetes').decide(target, ['apply', '-f', word], w.env));
  assert.deepEqual(decided.map(({ allowed: yes, short }) => (yes ? 'yes' : short)), ['-f: ksproxy files', '-f: ksproxy files', '-f: ksproxy files', 'yes', '-f: file not found']);
});
