import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { validateInventory } from '../src/inventory.js';
import { kindByKey } from '../src/kinds/index.js';
import { offLimits } from '../src/secret-file.js';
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
