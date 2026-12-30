import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {
  PRIVATE_FOLDER, checkKubeconfig, fetchPrivate, isSecretRef, leftSecretFiles, removeSecretFiles, secretFiles,
} from '../src/secrets/secret-file.js';
import { run } from '../src/server/exec.js';

// A stand-in for kubectl config view -o json: it prints the file that --kubeconfig names, so a test gives the JSON as
// the value. FAKE_VIEW_EXIT makes it fail as kubectl does, quoting the file and its path; FAKE_VIEW_SLEEP waits that
// many ms; FAKE_VIEW_OUT is printed in place of the file; FAKE_VIEW_BIG prints more than the limit; FAKE_VIEW_LOG gets
// its arguments, the mode of the file and of its folder, and KUBECTL_KUBERC.
const FAKE = `#!${process.execPath}
const fs = require('node:fs');
const path = require('node:path');
const argv = process.argv.slice(2);
const file = argv[argv.indexOf('--kubeconfig') + 1];
const env = process.env;
if (env.FAKE_VIEW_LOG) {
  fs.writeFileSync(env.FAKE_VIEW_LOG, JSON.stringify({
    argv, kuberc: [env.KUBERC, env.KUBECTL_KUBERC],
    mode: fs.statSync(file).mode & 0o777, folderMode: fs.statSync(path.dirname(file)).mode & 0o777,
  }));
}
if (env.FAKE_VIEW_EXIT) {
  process.stderr.write('error loading config file "' + file + '": ' + fs.readFileSync(file, 'utf8'));
  process.exit(Number(env.FAKE_VIEW_EXIT));
}
if (env.FAKE_VIEW_SLEEP) setTimeout(() => {}, Number(env.FAKE_VIEW_SLEEP));
else if (env.FAKE_VIEW_BIG) process.stdout.write('x'.repeat(3 * 1024 * 1024));
else process.stdout.write(env.FAKE_VIEW_OUT ?? fs.readFileSync(file, 'utf8'));
`;

function setup(t) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'ksf-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const bin = path.join(root, 'kubectl');
  fs.writeFileSync(bin, FAKE, { mode: 0o755 });
  const dir = path.join(root, 'session');
  return {
    root, dir, files: secretFiles(dir), env: { PATH: process.env.PATH, KSPROXY_KUBECTL: bin },
  };
}

const modeOf = (file) => fs.statSync(file).mode & 0o777;
const key = (value) => ({
  target: 'web1', key: 'identityFile', name: 'WEB1_KEY', value,
});

const good = () => ({
  'current-context': 'lab',
  contexts: [{ name: 'lab', context: { cluster: 'lab', user: 'lab' } }],
  clusters: [{ name: 'lab', cluster: { server: 'https://192.0.2.1:6443', 'certificate-authority': '/etc/ca.crt' } }],
  users: [{ name: 'lab', user: { token: 'REDACTED', exec: { command: 'aws' } } }],
});

test('write makes a folder 0700 and a file 0600 with one line end, whatever the umask', (t) => {
  const { dir, files } = setup(t);
  for (const mask of [0o000, 0o277]) {
    const before = process.umask(mask);
    let got;
    try {
      got = files.write(key('line one\r\nline two'));
    } finally {
      process.umask(before);
    }
    assert.equal(got.path, path.join(dir, PRIVATE_FOLDER, 'web1.identityFile'));
    assert.equal(fs.readFileSync(got.path, 'utf8'), 'line one\nline two\n');
    assert.equal(modeOf(got.path), 0o600);
    assert.equal(modeOf(files.folder), 0o700);
    assert.equal(files.removeAll(), true);
  }
});

test('one line end at the end; CR LF becomes LF in an ssh key only', (t) => {
  const { files } = setup(t);
  const text = (one) => fs.readFileSync(files.write(one).path, 'utf8');
  assert.equal(text(key('a\n\n')), 'a\n');
  assert.equal(text(key('a\r')), 'a\n');
  assert.equal(text({ ...key('a\r\nb'), key: 'tunnel.identityFile' }), 'a\nb\n');
  assert.equal(text({ ...key('a\r\nb\r\n'), key: 'clientConfig' }), 'a\r\nb\n');
});

test('writing again replaces the file in one step, and a wider folder is closed', (t) => {
  const { files } = setup(t);
  const first = files.write(key('old')).path;
  const inode = fs.statSync(first).ino;
  fs.chmodSync(files.folder, 0o755);
  assert.equal(files.write(key('new')).path, first);
  assert.equal(fs.readFileSync(first, 'utf8'), 'new\n');
  assert.notEqual(fs.statSync(first).ino, inode);
  assert.equal(modeOf(files.folder), 0o700);
  assert.deepEqual(fs.readdirSync(files.folder), ['web1.identityFile']);
});

test('a link in the place of the file is replaced, never followed', (t) => {
  const { root, files } = setup(t);
  const other = path.join(root, 'other');
  fs.writeFileSync(other, 'kept');
  fs.mkdirSync(files.folder, { recursive: true, mode: 0o700 });
  fs.symlinkSync(other, path.join(files.folder, 'web1.identityFile'));
  const got = files.write(key('secret'));
  assert.equal(fs.readFileSync(other, 'utf8'), 'kept');
  assert.equal(fs.lstatSync(got.path).isSymbolicLink(), false);
});

test('the name holds nothing that ssh or a shell reads as special, and two targets never share it', (t) => {
  const { files } = setup(t);
  const nameOf = (target) => path.basename(files.write({ ...key('x'), target }).path);
  const odd = nameOf('a %h $x/..');
  assert.match(odd, /^[A-Za-z0-9_-]+\.identityFile$/);
  assert.notEqual(nameOf('a %h $x_..'), odd);
  assert.match(nameOf('..'), /^__/);
  assert.throws(() => files.write({ ...key('x'), key: '../x' }), TypeError);
});

test('an empty value is refused and writes nothing', (t) => {
  const { files } = setup(t);
  for (const value of ['', '\n', '\r\n', undefined]) {
    assert.deepEqual(files.write(key(value)), { error: 'WEB1_KEY is empty' });
  }
  assert.equal(fs.existsSync(files.folder), false);
});

test('a folder that ssh would expand is refused for a key, not for another file', (t) => {
  const { root } = setup(t);
  for (const part of ['a%h', 'a${HOME}']) {
    const files = secretFiles(path.join(root, part));
    assert.match(files.write(key('x')).error, /^WEB1_KEY: the path of the folder .* holds % or \$\{/);
    assert.ok(files.write({ ...key('x'), key: 'clientConfig' }).path);
  }
});

test('a link or a file in the place of the folder is refused, and no text holds a path', (t) => {
  const { root, dir, files } = setup(t);
  fs.mkdirSync(dir, { mode: 0o700 });
  const elsewhere = path.join(root, 'elsewhere');
  fs.mkdirSync(elsewhere);
  fs.symlinkSync(elsewhere, files.folder);
  assert.deepEqual(files.write(key('x')), { error: 'WEB1_KEY: the folder for private files is not a folder of this user' });
  assert.deepEqual(fs.readdirSync(elsewhere), []);
  // Removing takes the link away and leaves what it names.
  fs.writeFileSync(path.join(elsewhere, 'kept'), 'x');
  assert.equal(files.removeAll(), true);
  assert.deepEqual(fs.readdirSync(elsewhere), ['kept']);
  fs.writeFileSync(files.folder, 'x');
  assert.deepEqual(files.write(key('x')), { error: 'WEB1_KEY: the folder for private files is not a folder of this user' });
});

test('a failure to write names the secret and the code only', (t) => {
  const { root } = setup(t);
  const blocked = path.join(root, 'blocked');
  fs.writeFileSync(blocked, 'x');
  assert.deepEqual(secretFiles(blocked).write(key('x')), { error: 'WEB1_KEY: could not write the private file (EEXIST)' });
  // A folder cannot be made under a file.
  assert.deepEqual(secretFiles(path.join(blocked, 'below')).write(key('x')), { error: 'WEB1_KEY: could not write the private file (ENOTDIR)' });
  const files = secretFiles(path.join(root, 'session'));
  fs.mkdirSync(path.join(files.folder, 'web1.identityFile'), { recursive: true, mode: 0o700 });
  assert.deepEqual(files.write(key('x')), { error: 'WEB1_KEY: could not write the private file (EISDIR)' });
  assert.deepEqual(fs.readdirSync(files.folder), ['web1.identityFile']);
  assert.equal(files.remove('web1', 'identityFile'), false);
});

test('a folder that cannot be made is an error', (t) => {
  const { root } = setup(t);
  const closed = path.join(root, 'closed');
  fs.mkdirSync(closed, { mode: 0o500 });
  assert.deepEqual(secretFiles(closed).write(key('x')), { error: 'WEB1_KEY: could not write the private file (EACCES)' });
});

test('remove, removeAll, leftSecretFiles and removeSecretFiles', (t) => {
  const { dir, files } = setup(t);
  assert.deepEqual(leftSecretFiles(dir), []);
  assert.equal(removeSecretFiles(dir), true);
  files.write(key('x'));
  files.write({ ...key('x'), target: 'db1' });
  fs.writeFileSync(path.join(dir, 'session.json'), '{}');
  assert.deepEqual(leftSecretFiles(dir), ['db1.identityFile', 'web1.identityFile']);
  assert.equal(files.remove('web1', 'identityFile'), true);
  assert.equal(files.remove('web1', 'identityFile'), true);
  assert.deepEqual(leftSecretFiles(dir), ['db1.identityFile']);
  assert.equal(removeSecretFiles(dir), true);
  assert.deepEqual(fs.readdirSync(dir), ['session.json']);
});

test('hide puts the name of the secret for each private path, also after the file is gone', (t) => {
  const { files } = setup(t);
  const one = files.write(key('x')).path;
  const two = files.write({
    target: 'broker', key: 'clientConfig', name: 'KAFKA_$&', value: 'x',
  }).path;
  files.removeAll();
  assert.equal(
    files.hide(`Load key "${one}": error in libcrypto; NoSuchFileException: ${two}; ${one}`),
    'Load key "[secret WEB1_KEY]": error in libcrypto; NoSuchFileException: [secret KAFKA_$&]; [secret WEB1_KEY]',
  );
  assert.equal(files.hide('nothing here'), 'nothing here');
});

test('writeKubeconfig checks a private copy with kubectl and keeps only one that passes', async (t) => {
  const { root, dir, files, env } = setup(t);
  const log = path.join(root, 'log');
  const value = JSON.stringify(good());
  const write = (text, more = {}) => files.writeKubeconfig({
    target: 'lab', name: 'LAB_KUBECONFIG', value: text, env: { ...env, ...more },
  });
  const got = await write(value, { FAKE_VIEW_LOG: log });
  assert.deepEqual(got, { path: path.join(dir, PRIVATE_FOLDER, 'lab.kubeconfig') });
  const seen = JSON.parse(fs.readFileSync(log, 'utf8'));
  assert.deepEqual(seen.argv.slice(0, -1), ['config', 'view', '-o', 'json', '--raw=false', '--minify=false', '--flatten=false', '--kubeconfig']);
  const draft = seen.argv.at(-1);
  assert.ok(draft.startsWith(`${got.path}.`));
  assert.deepEqual([seen.kuberc, seen.mode, seen.folderMode], [['off', 'false'], 0o600, 0o700]);
  assert.equal(fs.readFileSync(got.path, 'utf8'), `${value}\n`);
  assert.equal(files.hide(`${draft}: ${got.path}`), '[secret LAB_KUBECONFIG]: [secret LAB_KUBECONFIG]');

  // A new value that fails leaves the file of before, and no copy.
  assert.deepEqual(await write('{}'), { error: 'LAB_KUBECONFIG: it has no current-context' });
  assert.equal(fs.readFileSync(got.path, 'utf8'), `${value}\n`);
  assert.deepEqual(fs.readdirSync(files.folder), ['lab.kubeconfig']);
  assert.deepEqual(await write(''), { error: 'LAB_KUBECONFIG is empty' });
});

test('writeKubeconfig never passes on what kubectl printed or a path', async (t) => {
  const { files, env } = setup(t);
  const check = (more, value = 'token-value-of-the-test', options = {}) => files.writeKubeconfig({
    target: 'lab', name: 'LAB_KUBECONFIG', value, env: { ...env, ...more }, ...options,
  });
  const unreadable = { error: 'LAB_KUBECONFIG: kubectl cannot read it as a kubeconfig' };
  assert.deepEqual(await check({ FAKE_VIEW_EXIT: '1' }), unreadable);
  assert.deepEqual(await check({}), unreadable);
  assert.deepEqual(await check({ FAKE_VIEW_OUT: '[1]' }), unreadable);
  assert.deepEqual(await check({ FAKE_VIEW_BIG: '1' }), unreadable);
  assert.deepEqual(await check({ FAKE_VIEW_SLEEP: '60000' }, 'x', { timeoutMs: 200 }), { error: 'LAB_KUBECONFIG: kubectl timed out after 0.2 seconds, so the kubeconfig was not checked' });
  assert.deepEqual(await check({ KSPROXY_KUBECTL: path.join(files.folder, 'none') }), { error: 'LAB_KUBECONFIG: kubectl could not start, so the kubeconfig was not checked' });
  assert.deepEqual(fs.readdirSync(files.folder), []);
});

test('a check that throws leaves no copy; checkKubeconfig needs env', async (t) => {
  const { files, env } = setup(t);
  await assert.rejects(files.writeKubeconfig({
    target: 'lab', name: 'LAB_KUBECONFIG', value: 'x', env, runner: () => { throw new Error('boom'); },
  }), /boom/);
  assert.deepEqual(fs.readdirSync(files.folder), []);
  await assert.rejects(checkKubeconfig({ file: '/x', name: 'n' }), TypeError);
});

test('checkKubeconfig refuses relative paths and a current context that is not whole, naming the place', async (t) => {
  const { root, env } = setup(t);
  const file = path.join(root, 'config');
  const problemOf = async (change) => {
    const config = good();
    change(config);
    fs.writeFileSync(file, JSON.stringify(config));
    return checkKubeconfig({ file, name: 'LAB', env });
  };
  assert.equal(await problemOf(() => {}), null);
  const user = (fields) => (c) => { c.users.push({ name: 'more', user: fields }); };
  for (const [field, instead] of [['client-certificate', 'client-certificate-data'], ['client-key', 'client-key-data'], ['tokenFile', 'token']]) {
    for (const value of ['secret-part.pem', '../secret-part', '~/secret-part', path.join(root, 'secret-part')]) {
      assert.equal(await problemOf(user({ [field]: value })), `LAB: users[1].user.${field} is a relative path; use ${instead} or an absolute path`);
    }
  }
  for (const command of ['./get', '../get', 'bin/get']) {
    assert.equal(await problemOf(user({ exec: { command } })), 'LAB: users[1].user.exec.command is a relative path; use a program name or an absolute path');
  }
  for (const command of ['get-token', '/usr/bin/get', '']) assert.equal(await problemOf(user({ exec: { command } })), null);
  assert.equal(await problemOf(user({ 'auth-provider': { config: { 'idp-certificate-authority': '../ca.pem' } } })), 'LAB: users[1].user.auth-provider.config.idp-certificate-authority is a relative path; use idp-certificate-authority-data or an absolute path');
  assert.equal(await problemOf((c) => { c.clusters[0].cluster['certificate-authority'] = 'ca.crt'; }), 'LAB: clusters[0].cluster.certificate-authority is a relative path; use certificate-authority-data or an absolute path');
  assert.equal(await problemOf((c) => { delete c['current-context']; }), 'LAB: it has no current-context');
  assert.equal(await problemOf((c) => { c['current-context'] = 'other'; }), 'LAB: its current-context names no context');
  assert.equal(await problemOf((c) => { c.contexts = null; }), 'LAB: its current-context names no context');
  assert.equal(await problemOf((c) => { c.clusters = null; }), 'LAB: the cluster of its current context is missing');
  assert.equal(await problemOf((c) => { c.clusters[0].cluster.server = ''; }), 'LAB: the cluster of its current context has no server');
  assert.equal(await problemOf((c) => { c.users = null; }), 'LAB: the user of its current context is missing');
});

test('a check that was overtaken writes nothing', async (t) => {
  const { files, env } = setup(t);
  const value = JSON.stringify(good());
  // The real run of kubectl, then what happens before the check returns.
  const write = (meanwhile, signal) => files.writeKubeconfig({
    target: 'lab', name: 'LAB', value, env, signal,
    runner: async (...args) => {
      const result = await run(...args);
      meanwhile();
      return result;
    },
  });
  const overtaken = { error: 'LAB: not written, since it was stopped, removed or written again meanwhile' };
  assert.deepEqual(await write(() => files.remove('lab', 'kubeconfig')), overtaken);
  assert.deepEqual(await write(() => files.removeAll()), overtaken);
  const newer = () => files.write({
    target: 'lab', key: 'kubeconfig', name: 'LAB', value: 'newer',
  });
  assert.deepEqual(await write(newer), overtaken);
  assert.equal(fs.readFileSync(path.join(files.folder, 'lab.kubeconfig'), 'utf8'), 'newer\n');
  const stop = new AbortController();
  assert.deepEqual(await write(() => stop.abort(), stop.signal), { error: 'LAB: stopped before the kubeconfig was checked' });
  // A stop that comes after kubectl was looked at.
  let reads = -1;
  const late = {
    get aborted() {
      if (reads < 0) return false;
      reads += 1;
      return reads > 1;
    },
    addEventListener() {},
    removeEventListener() {},
  };
  assert.deepEqual(await write(() => { reads = 0; }, late), overtaken);
  assert.deepEqual(fs.readdirSync(files.folder), ['lab.kubeconfig']);
});

test('a folder reached through a link is hidden in both spellings', (t) => {
  const { root } = setup(t);
  const real = path.join(root, 'a-longer-real-name');
  fs.mkdirSync(real, { mode: 0o700 });
  fs.symlinkSync(real, path.join(root, 'ln'));
  const files = secretFiles(path.join(root, 'ln'));
  const got = files.write(key('x')).path;
  const other = path.join(fs.realpathSync(real), PRIVATE_FOLDER, 'web1.identityFile');
  assert.equal(files.hide(`${got} ${other}`), '[secret WEB1_KEY] [secret WEB1_KEY]');
});

test('a folder whose parent others can write is refused', (t) => {
  const { dir, files } = setup(t);
  fs.mkdirSync(dir);
  fs.chmodSync(dir, 0o777);
  assert.deepEqual(files.write(key('x')), { error: 'WEB1_KEY: the folder for private files is not a folder of this user' });
  assert.deepEqual(fs.readdirSync(files.folder), []);
});

test('many line ends that do not stand at the end take no long time', (t) => {
  const { files } = setup(t);
  const value = `${'\n'.repeat(65000)}x\r\n\n`;
  const started = Date.now();
  const got = files.write({ ...key(value), key: 'clientConfig' });
  assert.ok(Date.now() - started < 1000);
  assert.equal(fs.readFileSync(got.path, 'utf8'), `${'\n'.repeat(65000)}x\n`);
});

test('a link or a file in the place of the folder counts as left over', (t) => {
  const { dir, files } = setup(t);
  fs.mkdirSync(dir);
  fs.writeFileSync(files.folder, 'x');
  assert.deepEqual(leftSecretFiles(dir), [PRIVATE_FOLDER]);
  assert.deepEqual(leftSecretFiles(files.folder), [PRIVATE_FOLDER]);
});

test('isSecretRef tells a reference of a source from a path', () => {
  assert.equal(isSecretRef('/home/u/key'), false);
  assert.equal(isSecretRef(undefined), false);
  for (const ref of ['secret KEY', 'env KEY', 'bash (kubeconfig)']) assert.equal(isSecretRef(ref), true, ref);
});

test('place gives a path as it is, and writes the value of a reference', (t) => {
  const { files } = setup(t);
  assert.deepEqual(files.place({ target: 'web1', key: 'identityFile', value: '/home/u/key' }), { path: '/home/u/key' });
  assert.deepEqual(files.place({ target: 'web1', key: 'identityFile' }), { path: undefined });
  const got = files.place({
    target: 'web1', key: 'identityFile', value: 'env WEB1_KEY', secrets: { 'env WEB1_KEY': 'made-up key' },
  });
  assert.equal(fs.readFileSync(got.path, 'utf8'), 'made-up key\n');
  assert.equal(files.hide(`Load key "${got.path}": error`), 'Load key "[secret WEB1_KEY]": error');
  assert.ok(files.paths().includes(got.path));
  const bash = files.place({
    target: 'web1', key: 'clientConfig', value: 'bash (clientConfig)', secrets: {},
  });
  assert.deepEqual(bash, { error: 'bash (clientConfig) is empty' });
});

test('place checks a kubeconfig with the env of secretFiles', async (t) => {
  const { dir, env } = setup(t);
  const files = secretFiles(dir, { env });
  const ref = 'secret LAB_KUBECONFIG';
  const value = JSON.stringify(good());
  const got = await files.place({
    target: 'lab', key: 'kubeconfig', value: ref, secrets: { [ref]: value },
  });
  assert.equal(fs.readFileSync(got.path, 'utf8'), `${value}\n`);
  const bad = await files.place({
    target: 'lab2', key: 'kubeconfig', value: ref, secrets: { [ref]: 'not json' },
  });
  assert.deepEqual(bad, { error: 'LAB_KUBECONFIG: kubectl cannot read it as a kubeconfig' });
});

test('removeTarget removes every file of a target and only those; close ends every write', (t) => {
  const { dir, files } = setup(t);
  const a = files.write(key('one'));
  const b = files.write({
    target: 'web1', key: 'tunnel.identityFile', name: 'B', value: 'two',
  });
  const c = files.write({ ...key('three'), target: 'web2' });
  assert.equal(files.removeTarget('web1'), true);
  assert.deepEqual([a, b, c].map(({ path: file }) => fs.existsSync(file)), [false, false, true]);
  assert.equal(files.close(), true);
  assert.deepEqual(leftSecretFiles(dir), []);
  assert.deepEqual(files.write(key('four')), { error: 'WEB1_KEY: not written, since ksproxy is stopping' });
});

test('fetchPrivate looks the value up first, and writes nothing after a stop', async (t) => {
  const { dir, files } = setup(t);
  const one = { target: 'tunnel web1', key: 'tunnel.identityFile', value: 'secret KEY' };
  const lookup = async () => ({ value: 'made-up' });
  assert.deepEqual(await fetchPrivate(files, { ...one, value: '/k' }), { path: '/k' });
  assert.deepEqual(await fetchPrivate(files, one), { error: 'KEY was not looked up for this connection' });
  assert.deepEqual(await fetchPrivate(undefined, { ...one, lookup }), { error: 'KEY was not looked up for this connection' });
  assert.deepEqual(await fetchPrivate(files, { ...one, lookup: async () => ({ error: 'KEY is not set' }) }), { error: 'KEY is not set' });
  assert.deepEqual(await fetchPrivate(files, { ...one, lookup, signal: AbortSignal.abort() }), { error: 'stopped' });
  assert.deepEqual(leftSecretFiles(dir), []);
  const got = await fetchPrivate(files, { ...one, lookup });
  assert.equal(fs.readFileSync(got.path, 'utf8'), 'made-up\n');
});
