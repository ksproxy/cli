import test from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { InventoryError, checkIdentityFile } from '../src/inventory/checks.js';
import { InventoryError as LoadError, tunnelRoute, validateInventory } from '../src/inventory/inventory.js';
import { checkTunnel, sharedMasters } from '../src/kinds/engines/tunnel.js';
import { openCluster, closeCluster } from '../src/kinds/kubernetes/cluster.js';
import sshKind from '../src/kinds/ssh/index.js';
import {
  JUMP_SETTINGS, OPTION_SETTINGS, checkSshOptions, masterArgs, openMaster,
} from '../src/kinds/ssh/master.js';
import { socketDir } from '../src/inventory/paths.js';
import { freePorts } from './start-helpers.js';
import { tempDir } from './temp.js';

// The optional identityFile and options of the ssh connections that start opens: the checks at inventory load, the
// words on the command line of the ssh that opens the connection, and the check of the file when it opens.

const fakeSsh = fileURLToPath(new URL('./fixtures/fake-ssh.js', import.meta.url));
const SSH_KEY = ['KSPROXY', 'SSH'].join('_');
const LOG_KEY = ['KSPROXY', 'FAKE', 'SSH', 'LOG'].join('_');
const STATE_KEY = ['KSPROXY', 'STATE', 'DIR'].join('_');

const refusal = (fn) => {
  try {
    fn();
  } catch (err) {
    assert.ok(err instanceof InventoryError, err.message);
    return err.message;
  }
  return assert.fail('was accepted');
};

// The fake ssh with its argument log, and the lines of that log.
function sshWorld(prefix) {
  const dir = tempDir(prefix);
  const log = path.join(dir, 'ssh.log');
  const env = { ...process.env, [SSH_KEY]: fakeSsh, [LOG_KEY]: log, [STATE_KEY]: dir };
  fs.mkdirSync(socketDir(env), { recursive: true, mode: 0o700 });
  const lines = () => (fs.existsSync(log) ? fs.readFileSync(log, 'utf8').trim().split('\n').map((l) => JSON.parse(l)) : []);
  return { dir, env, lines };
}

const BASE_HEAD = ['-M', '-N', '-f', '-o', 'ControlPath=/s/x', '-o', 'ControlPersist=no', '-o', 'ExitOnForwardFailure=yes'];
const ALIVE = ['-o', 'ServerAliveInterval=30', '-o', 'ServerAliveCountMax=3'];

test('checkIdentityFile: left out gives undefined; ~/ is expanded; a path with a space is kept whole', () => {
  assert.equal(checkIdentityFile(undefined, 'ssh "web1": identityFile'), undefined);
  assert.equal(checkIdentityFile('~/.ssh/shop_key', 'x'), path.join(os.homedir(), '.ssh/shop_key'));
  assert.equal(checkIdentityFile('/keys/shop key', 'x'), '/keys/shop key');
});

test('checkIdentityFile: every refusal with its exact text', () => {
  const at = 'ssh "web1": identityFile';
  assert.equal(refusal(() => checkIdentityFile(7, at)), `${at}: must be a non-empty path`);
  assert.equal(refusal(() => checkIdentityFile('', at)), `${at}: must be a non-empty path`);
  assert.equal(refusal(() => checkIdentityFile('keys/shop', at)), `${at}: must be an absolute path or start with "~/"`);
  const bad = `${at}: must not contain "%", "$" or a control character`;
  for (const value of ['/keys/shop %h', '/keys/${HOME}', '/keys/$x', '/keys/a\nb', '/keys/a\u0000b', '/keys/a\u001fb', '/keys/a\u007fb', '/keys/\tx']) {
    assert.equal(refusal(() => checkIdentityFile(value, at)), bad, JSON.stringify(value));
  }
  // The characters next to the refused ones are allowed.
  assert.equal(checkIdentityFile('/keys/a b~#&', at), '/keys/a b~#&');
});

test('checkSshOptions: left out gives an empty list; a list is kept in its order, a key in any case', () => {
  assert.deepEqual(checkSshOptions(undefined, 'x: options'), []);
  const list = ['Port=2222', 'stricthostkeychecking=accept-new', 'User=deploy'];
  const kept = checkSshOptions(list, 'x: options');
  assert.deepEqual(kept, ['Port=2222', 'stricthostkeychecking=accept-new', 'User=deploy']);
  assert.notEqual(kept, list);
  // The value is not checked further: StrictHostKeyChecking=no is allowed, as in a jump; a value may hold "=".
  assert.deepEqual(checkSshOptions(['StrictHostKeyChecking=no', 'HostKeyAlias=a=b'], 'x: options'), ['StrictHostKeyChecking=no', 'HostKeyAlias=a=b']);
  const sixteen = JUMP_SETTINGS.filter((s) => s !== 'IdentityFile').slice(0, 16).map((s) => `${s}=1`);
  assert.deepEqual(checkSshOptions(sixteen, 'x'), sixteen);
});

test('OPTION_SETTINGS is exactly the listed settings: those of a jump but IdentityFile, and WarnWeakCrypto last', () => {
  assert.deepEqual(OPTION_SETTINGS, [
    'Port', 'User', 'IdentitiesOnly', 'StrictHostKeyChecking', 'UserKnownHostsFile', 'HostKeyAlias', 'ConnectTimeout',
    'AddressFamily', 'LogLevel', 'ServerAliveInterval', 'ServerAliveCountMax', 'ProxyJump', 'Compression',
    'HostKeyAlgorithms', 'PubkeyAcceptedAlgorithms', 'KexAlgorithms', 'Ciphers', 'MACs', 'PreferredAuthentications',
    'WarnWeakCrypto',
  ]);
});

test('checkSshOptions: WarnWeakCrypto is kept in any letter case and in order, and its value is not checked', () => {
  assert.deepEqual(checkSshOptions(['WarnWeakCrypto=no-pq-kex'], 'x: options'), ['WarnWeakCrypto=no-pq-kex']);
  assert.deepEqual(checkSshOptions(['warnweakcrypto=no', 'Port=2222'], 'x: options'), ['warnweakcrypto=no', 'Port=2222']);
  assert.deepEqual(checkSshOptions(['WarnWeakCrypto=yes'], 'x: options'), ['WarnWeakCrypto=yes']);
  assert.deepEqual(checkSshOptions(['WarnWeakCrypto=later-value'], 'x: options'), ['WarnWeakCrypto=later-value']);
});

test('checkSshOptions: WarnWeakCrypto follows the common rules, with their exact text', () => {
  const at = 'ssh "web1": options';
  assert.equal(refusal(() => checkSshOptions(['WarnWeakCrypto=no', 'warnweakcrypto=yes'], at)), `${at}[1]: names "warnweakcrypto" twice`);
  const zsh = `${at}[%]: a word must not start with "=" or contain "==" or ":="`;
  assert.equal(refusal(() => checkSshOptions(['WarnWeakCrypto==no'], at)), zsh.replace('%', '0'));
  assert.equal(refusal(() => checkSshOptions(['User=a', 'WarnWeakCrypto=a:=b'], at)), zsh.replace('%', '1'));
  assert.equal(refusal(() => checkSshOptions(['WarnWeakCrypto=-x'], at)), `${at}[0]: the value of "WarnWeakCrypto" must not start with "-"`);
});

test('checkSshOptions: every refusal with its exact text', () => {
  const at = 'ssh "web1": options';
  const list = `${at}: must be a list of 1 to 16 ssh settings, each "Key=Value"`;
  for (const value of ['Port=2222', [], {}, null, Array.from({ length: 17 }, (_, i) => `Port=${i + 1}`)]) {
    assert.equal(refusal(() => checkSshOptions(value, at)), list, JSON.stringify(value));
  }
  const form = (j) => `${at}[${j}]: must have the form Key=Value, with only letters, digits and _ @ % + = : , . / -`;
  for (const item of [7, null, 'Port', '=2222', 'Port=', 'Port=2 2', 'Port="22"', "Port='22'", 'Port=22;x', '', 'Port=a\nb']) {
    assert.equal(refusal(() => checkSshOptions(['User=deploy', item], at)), form(1), JSON.stringify(item));
  }
  const supported = OPTION_SETTINGS.join(' ');
  assert.ok(supported.endsWith(' PreferredAuthentications WarnWeakCrypto'));
  assert.equal(refusal(() => checkSshOptions(['ProxyCommand=/bin/false'], at)), `${at}[0]: the setting "ProxyCommand" is not supported; supported: ${supported}`);
  assert.equal(refusal(() => checkSshOptions(['LocalCommand=x'], at)), `${at}[0]: the setting "LocalCommand" is not supported; supported: ${supported}`);
  for (const key of ['IdentityFile', 'identityfile', 'IDENTITYFILE']) {
    assert.equal(refusal(() => checkSshOptions([`${key}=/k`], at)), `${at}[0]: the setting IdentityFile is not supported here; use "credentials": { "identityFile": ... }`);
  }
  assert.equal(refusal(() => checkSshOptions(['Port=22', 'User=a', 'port=2222'], at)), `${at}[2]: names "port" twice`);
  // The zsh rule of a jump: ssh runs ProxyJump through the user's shell, so a word that zsh may rewrite is refused.
  const zsh = (j) => `${at}[${j}]: a word must not start with "=" or contain "==" or ":="`;
  assert.equal(refusal(() => checkSshOptions(['Port==22'], at)), zsh(0));
  assert.equal(refusal(() => checkSshOptions(['User=a', 'ProxyJump==ls'], at)), zsh(1));
  assert.equal(refusal(() => checkSshOptions(['ProxyJump=a:=b'], at)), zsh(0));
  // A value must not start with "-", for every key, named as the owner wrote it.
  assert.equal(refusal(() => checkSshOptions(['ProxyJump=-oProxyCommand=/x/run'], at)), `${at}[0]: the value of "ProxyJump" must not start with "-"`);
  assert.equal(refusal(() => checkSshOptions(['User=a', 'port=-1'], at)), `${at}[1]: the value of "port" must not start with "-"`);
  assert.deepEqual(checkSshOptions(['User=a-b', 'HostKeyAlias=x-'], at), ['User=a-b', 'HostKeyAlias=x-']);
  // A ProxyJump value is a list of hops: no hop may start with "-".
  assert.equal(refusal(() => checkSshOptions(['ProxyJump=bastion1,-oProxyCommand=/x/run'], at)), `${at}[0]: a hop of "ProxyJump" must not start with "-"`);
  assert.equal(refusal(() => checkSshOptions(['proxyjump=-x,bastion1'], at)), `${at}[0]: the value of "proxyjump" must not start with "-"`);
  assert.deepEqual(checkSshOptions(['ProxyJump=bastion1,bastion2'], at), ['ProxyJump=bastion1,bastion2']);
  assert.deepEqual(checkSshOptions(['ProxyJump=deploy@bastion1:2222,bastion2'], at), ['ProxyJump=deploy@bastion1:2222,bastion2']);
  assert.deepEqual(checkSshOptions(['User=a,-b'], at), ['User=a,-b']);
  // ssh takes ssh:// and user@ off each hop: the host part must not start with "-" either.
  for (const item of ['ProxyJump=ssh://-oProxyCommand=x', 'ProxyJump=bastion1,ssh://-x', 'ProxyJump=a@-x']) {
    assert.equal(refusal(() => checkSshOptions([item], at)), `${at}[0]: a hop of "ProxyJump" must not start with "-"`, item);
  }
  // ssh replaces % tokens in a ProxyJump value after this check, so a ProxyJump may not hold "%"; other keys may.
  assert.equal(refusal(() => checkSshOptions(['ProxyJump=%k,bastion1'], at)), `${at}[0]: the value of "ProxyJump" must not contain "%"`);
  assert.equal(refusal(() => checkSshOptions(['User=a', 'proxyjump=bastion1,%h'], at)), `${at}[1]: the value of "proxyjump" must not contain "%"`);
  assert.deepEqual(checkSshOptions(['UserKnownHostsFile=/x/%h'], at), ['UserKnownHostsFile=/x/%h']);
  for (const item of ['ProxyJump=deploy@bastion1:2222,ssh://ops@bastion2:22', 'ProxyJump=a-b@bastion-1']) {
    assert.deepEqual(checkSshOptions([item], at), [item]);
  }
});

test('masterArgs: the words of every mix of the two fields, in their order, and none without them', () => {
  const tail = ['-L', 'a:b', '--', 'h'];
  assert.deepEqual(masterArgs('/s/x', 'h', ['-L', 'a:b']), [...BASE_HEAD, ...ALIVE, ...tail]);
  assert.deepEqual(masterArgs('/s/x', 'h', ['-L', 'a:b'], {}), [...BASE_HEAD, ...ALIVE, ...tail]);
  assert.deepEqual(masterArgs('/s/x', 'h', ['-L', 'a:b'], { options: ['Port=2222', 'User=deploy'] }), [
    ...BASE_HEAD, '-o', 'Port=2222', '-o', 'User=deploy', ...ALIVE, ...tail,
  ]);
  assert.deepEqual(masterArgs('/s/x', 'h', ['-L', 'a:b'], { identityFile: '/keys/shop key' }), [
    ...BASE_HEAD, '-i', '/keys/shop key', '-o', 'IdentitiesOnly=yes', ...ALIVE, ...tail,
  ]);
  assert.deepEqual(masterArgs('/s/x', 'h', [], { identityFile: '/k', options: ['Port=2222'] }), [
    ...BASE_HEAD, '-o', 'Port=2222', '-i', '/k', '-o', 'IdentitiesOnly=yes', ...ALIVE, '--', 'h',
  ]);
  // ssh keeps the first value given for a setting: a ServerAliveInterval of the owner comes before ksproxy's.
  const args = masterArgs('/s/x', 'h', [], { options: ['ServerAliveInterval=5'] });
  assert.ok(args.indexOf('ServerAliveInterval=5') < args.indexOf('ServerAliveInterval=30'));
});

test('masterArgs: WarnWeakCrypto comes with the other settings of the owner, after the fixed three and before ServerAliveInterval', () => {
  const options = ['WarnWeakCrypto=no-pq-kex', 'Port=2222'];
  const words = [...BASE_HEAD, '-o', 'WarnWeakCrypto=no-pq-kex', '-o', 'Port=2222', ...ALIVE, '--', 'h'];
  assert.deepEqual(masterArgs('/s/x', 'h', [], { options }), words);
  assert.deepEqual(masterArgs('/s/x', 'h', [], { options, batch: true }), [
    '-M', '-N', '-f', '-o', 'BatchMode=yes', ...words.slice(3),
  ]);
});

test('openMaster gives the words to the ssh that opens the connection only, before --, and none without the fields', async () => {
  const { dir, env, lines } = sshWorld('ks-idf-');
  const key = path.join(dir, 'shop key');
  fs.writeFileSync(key, 'not a key\n');
  const socket = path.join(dir, 'sock');
  assert.deepEqual(await openMaster({
    socket, host: 'web1.example.com', identityFile: key, options: ['Port=2222', 'StrictHostKeyChecking=accept-new'],
  }, env), { ok: true, pid: null });
  const [exit, master, check] = lines();
  assert.deepEqual(master, [
    '-M', '-N', '-f', '-o', `ControlPath=${socket}`, '-o', 'ControlPersist=no', '-o', 'ExitOnForwardFailure=yes',
    '-o', 'Port=2222', '-o', 'StrictHostKeyChecking=accept-new', '-i', key, '-o', 'IdentitiesOnly=yes', ...ALIVE,
    '--', 'web1.example.com',
  ]);
  // -O exit and -O check use only the socket.
  assert.deepEqual(exit, ['-S', socket, '-O', 'exit', 'web1.example.com']);
  assert.deepEqual(check, ['-S', socket, '-O', 'check', 'web1.example.com']);
  const plain = path.join(dir, 'plain');
  assert.deepEqual(await openMaster({ socket: plain, host: 'web2.example.com' }, env), { ok: true, pid: null });
  assert.deepEqual(lines()[4], masterArgs(plain, 'web2.example.com'));
});

test('openMaster refuses a missing file, a folder and a named pipe before anything runs, and nothing hangs', async () => {
  const { dir, env, lines } = sshWorld('ks-idm-');
  const socket = path.join(dir, 'sock');
  const missing = path.join(dir, 'no-such-key');
  assert.deepEqual(await openMaster({ socket, host: 'h', identityFile: missing }, env), {
    ok: false, error: `identity file not found: "${missing}"`,
  });
  // A path below a plain file: not "not found" for the system, but any other stat error gives the same text.
  const file = path.join(dir, 'file');
  fs.writeFileSync(file, '');
  const below = path.join(file, 'key');
  assert.deepEqual(await openMaster({ socket, host: 'h', identityFile: below }, env), {
    ok: false, error: `identity file not found: "${below}"`,
  });
  assert.deepEqual(await openMaster({ socket, host: 'h', identityFile: dir }, env), {
    ok: false, error: `identity file is not a regular file: "${dir}"`,
  });
  const pipe = path.join(dir, 'pipe');
  execFileSync('mkfifo', [pipe]);
  assert.deepEqual(await openMaster({ socket, host: 'h', identityFile: pipe }, env), {
    ok: false, error: `identity file is not a regular file: "${pipe}"`,
  });
  // Nothing ran for a refused file: no -O exit, no -M and no -O check.
  assert.deepEqual(lines(), []);
  // A link to a key is followed.
  const target = path.join(dir, 'key');
  fs.writeFileSync(target, '');
  fs.symlinkSync(target, path.join(dir, 'link'));
  assert.equal((await openMaster({ socket, host: 'h', identityFile: path.join(dir, 'link') }, env)).ok, true);
  // Only the last open ran ssh: its -O exit, its -M and its -O check.
  assert.deepEqual(lines().map((argv) => (argv.includes('-M') ? '-M' : argv[argv.indexOf('-O') + 1])), ['exit', '-M', 'check']);
});

// The file is never opened or read: a file that nobody may read still passes the check. Root may read any file, so
// the test means nothing there.
test('openMaster never reads the file: a file with mode 0000 passes the check', { skip: process.getuid?.() === 0 }, async () => {
  const { dir, env, lines } = sshWorld('ks-idr-');
  const key = path.join(dir, 'locked');
  fs.writeFileSync(key, 'secret\n');
  fs.chmodSync(key, 0o000);
  assert.throws(() => fs.readFileSync(key), { code: 'EACCES' });
  assert.equal((await openMaster({ socket: path.join(dir, 'sock'), host: 'h', identityFile: key }, env)).ok, true);
  assert.ok(lines().find((argv) => argv.includes('-M')).includes(key));
  fs.chmodSync(key, 0o600);
});

test('the ssh kind accepts and keeps both fields, keeps them out of its record, and still refuses an unknown key', async () => {
  const entry = {
    name: 'web1', host: 'deploy@192.0.2.10', identityFile: '~/.ssh/shop_key', options: ['Port=2222'], allow: ['uptime'],
  };
  const [t] = validateInventory({ ssh: [entry] }).ssh;
  assert.equal(t.identityFile, path.join(os.homedir(), '.ssh/shop_key'));
  assert.deepEqual(t.options, ['Port=2222']);
  // Without them the target is as before.
  const [plain] = validateInventory({ ssh: [{ name: 'web1', host: 'web1.example.com', allow: ['uptime'] }] }).ssh;
  assert.equal(Object.hasOwn(plain, 'identityFile') || Object.hasOwn(plain, 'options'), false);
  assert.throws(() => validateInventory({ ssh: [{ ...entry, identityFiles: '/k' }] }), { message: 'ssh "web1": unknown field "identityFiles"' });
  assert.throws(() => validateInventory({ ssh: [{ ...entry, identityFile: 'k' }] }), {
    message: 'ssh "web1": identityFile: must be an absolute path or start with "~/"',
  });
  assert.throws(() => validateInventory({ ssh: [{ ...entry, options: ['Port=1', 'Port=2'] }] }), {
    message: 'ssh "web1": options[1]: names "Port" twice',
  });
  const [warn] = validateInventory({ ssh: [{ ...entry, options: ['WarnWeakCrypto=no-pq-kex'] }] }).ssh;
  assert.deepEqual(warn.options, ['WarnWeakCrypto=no-pq-kex']);
  const record = sshKind.record({ target: t, socket: '/s/ssh-web1' }, { reviewed: false });
  assert.equal(JSON.stringify(record).includes('shop_key') || JSON.stringify(record).includes('2222'), false);
  // open gives both to openMaster: a missing file is its error.
  const { dir, env } = sshWorld('ks-idk-');
  const missing = { ...t, identityFile: path.join(dir, 'gone') };
  assert.deepEqual(await sshKind.open(missing, { env, prepared: path.join(dir, 'sock') }), {
    ok: false, error: `identity file not found: "${path.join(dir, 'gone')}"`,
  });
});

test('the kubernetes tunnel accepts and keeps both fields, and still refuses an unknown key', () => {
  const kube = (tunnel) => ({
    name: 'lab', kubeconfig: '/k/lab.yaml', proxyPort: 18001, allow: ['get ...'],
    tunnel: {
      host: 'bastion1', localPort: 18443, remote: '127.0.0.1:6443', ...tunnel,
    },
  });
  const [t] = validateInventory({ kubernetes: [kube({ identityFile: '/keys/shop', options: ['User=deploy'] })] }).kubernetes;
  assert.deepEqual(t.tunnel, {
    host: 'bastion1', localPort: 18443, remote: '127.0.0.1:6443', identityFile: '/keys/shop', options: ['User=deploy'],
  });
  const [warn] = validateInventory({ kubernetes: [kube({ options: ['WarnWeakCrypto=no-pq-kex'] })] }).kubernetes;
  assert.deepEqual(warn.tunnel.options, ['WarnWeakCrypto=no-pq-kex']);
  const [plain] = validateInventory({ kubernetes: [kube({})] }).kubernetes;
  assert.deepEqual(plain.tunnel, { host: 'bastion1', localPort: 18443, remote: '127.0.0.1:6443' });
  assert.throws(() => validateInventory({ kubernetes: [kube({ identityFile: '/k', jumps: [] })] }), {
    message: 'kubernetes "lab": tunnel: unknown field "jumps"',
  });
  assert.throws(() => validateInventory({ kubernetes: [kube({ identityFile: '/k$' })] }), {
    message: 'kubernetes "lab": tunnel.identityFile: must not contain "%", "$" or a control character',
  });
  assert.throws(() => validateInventory({ kubernetes: [kube({ options: [] })] }), {
    message: 'kubernetes "lab": tunnel.options: must be a list of 1 to 16 ssh settings, each "Key=Value"',
  });
});

test('openCluster gives both fields of its tunnel to openMaster; the handle keeps neither', async () => {
  const { dir, env, lines } = sshWorld('ks-idc-');
  const kubeconfig = path.join(dir, 'kube.yaml');
  fs.writeFileSync(kubeconfig, 'apiVersion: v1\n');
  const [proxyPort, localPort] = await freePorts(2);
  const tunnel = {
    host: 'bastion1', localPort, remote: '127.0.0.1:6443', identityFile: path.join(dir, 'gone'), options: ['Port=2222'],
  };
  const target = {
    name: 'lab', kubeconfig, proxyPort, tunnel,
  };
  assert.deepEqual(await openCluster(target, { sessionDir: dir }, env), {
    ok: false, error: `ssh tunnel: identity file not found: "${path.join(dir, 'gone')}"`,
  });
  const key = path.join(dir, 'key');
  fs.writeFileSync(key, '');
  const kubectl = fileURLToPath(new URL('./fixtures/fake-kubectl.js', import.meta.url));
  const handle = await openCluster({ ...target, tunnel: { ...tunnel, identityFile: key } }, { sessionDir: dir }, {
    ...env, [['KSPROXY', 'KUBECTL'].join('_')]: kubectl,
  });
  try {
    assert.equal(handle.ok, true);
    assert.deepEqual(Object.keys(handle.tunnel), ['host', 'socket', 'pid']);
    const master = lines().find((argv) => argv.includes('-M'));
    assert.deepEqual(master.slice(9, 15), ['-o', 'Port=2222', '-i', key, '-o', 'IdentitiesOnly=yes']);
    assert.deepEqual(master.slice(-4), ['-L', `127.0.0.1:${localPort}:127.0.0.1:6443`, '--', 'bastion1']);
  } finally {
    await closeCluster(handle, env);
  }
});

test('checkTunnel of a service target accepts and keeps both fields, and only when they are given', () => {
  assert.deepEqual(checkTunnel({ host: 'bastion1' }, 'redis "r1"'), { host: 'bastion1', jumps: [] });
  assert.deepEqual(checkTunnel({ host: 'bastion1', identityFile: '~/k', options: ['Port=2222'] }, 'redis "r1"'), {
    host: 'bastion1', jumps: [], identityFile: path.join(os.homedir(), 'k'), options: ['Port=2222'],
  });
  assert.deepEqual(checkTunnel({ host: 'bastion1', options: ['WarnWeakCrypto=no-pq-kex'] }, 'redis "r1"'), {
    host: 'bastion1', jumps: [], options: ['WarnWeakCrypto=no-pq-kex'],
  });
  assert.throws(() => checkTunnel({ host: 'bastion1', identityFile: '/k', key: 1 }, 'redis "r1"'), {
    message: 'redis "r1": tunnel: unknown field "key"',
  });
  assert.throws(() => checkTunnel({ host: 'bastion1', identityFile: '/k%h' }, 'redis "r1"'), {
    message: 'redis "r1": tunnel.identityFile: must not contain "%", "$" or a control character',
  });
  assert.throws(() => checkTunnel({ host: 'bastion1', options: ['IdentityFile=/k'] }, 'redis "r1"'), {
    message: 'redis "r1": tunnel.options[0]: the setting IdentityFile is not supported here; use "credentials": { "identityFile": ... }',
  });
});

const redis = (name, tunnel) => ({
  name, host: 'cache.example.com', port: 6379, allow: ['GET *'], tunnel,
});
const sameServer = (where, host) => `${where}: tunnel: every target behind ${host} must give the same identityFile, options and passwordEnv, or none (they share one connection)`;

test('the same-server rule of service tunnels: every target behind one first server gives the same fields, or none', () => {
  const load = (...entries) => validateInventory({ redis: entries });
  const refused = (...entries) => {
    try {
      load(...entries);
    } catch (err) {
      assert.ok(err instanceof LoadError, err.message);
      return err.message;
    }
    return assert.fail('was accepted');
  };
  const key = { host: 'bastion1', identityFile: '/keys/shop' };
  // Same path, and ~/x against its expanded form.
  const same = load(redis('r1', key), redis('r2', key));
  assert.deepEqual(tunnelRoute(same, 'redis', 'r2'), { host: 'bastion1', jumps: [], identityFile: '/keys/shop' });
  load(redis('r1', { host: 'bastion1', identityFile: '~/k' }), redis('r2', { host: 'bastion1', identityFile: path.join(os.homedir(), 'k') }));
  // One with and one without, both ways, and two different paths.
  assert.equal(refused(redis('r1', key), redis('r2', { host: 'bastion1' })), sameServer('redis "r2"', 'bastion1'));
  assert.equal(refused(redis('r1', { host: 'bastion1' }), redis('r2', key)), sameServer('redis "r2"', 'bastion1'));
  assert.equal(refused(redis('r1', key), redis('r2', { ...key, identityFile: '/keys/ops' })), sameServer('redis "r2"', 'bastion1'));
  // Different hosts with different paths.
  load(redis('r1', key), redis('r2', { host: 'bastion2', identityFile: '/keys/ops' }), redis('r3', { host: 'bastion2', identityFile: '/keys/ops' }));
  // options: the same list, another order, one without.
  const opts = { host: 'bastion1', options: ['Port=2222', 'User=deploy'] };
  const both = load(redis('r1', opts), redis('r2', opts));
  assert.deepEqual(tunnelRoute(both, 'redis', 'r1'), { host: 'bastion1', jumps: [], options: ['Port=2222', 'User=deploy'] });
  assert.ok(Object.isFrozen(tunnelRoute(both, 'redis', 'r1').options));
  // Neither side wrote an old field: the keys of credentials are named.
  const plain = 'redis "r2": tunnel: every target behind bastion1 must give the same tunnel.credentials.identityFile, tunnel.options and tunnel.credentials.password, or none (they share one connection)';
  assert.equal(refused(redis('r1', opts), redis('r2', { host: 'bastion1', options: ['User=deploy', 'Port=2222'] })), plain);
  assert.equal(refused(redis('r1', opts), redis('r2', { host: 'bastion1' })), plain);
  // Both fields together, and the jumps may differ.
  const all = { ...key, ...opts };
  load(redis('r1', all), redis('r2', { ...all, jumps: ['ssh ops@192.0.2.20'] }));
  assert.equal(refused(redis('r1', all), redis('r2', key)), sameServer('redis "r2"', 'bastion1'));
  // Across kinds of one inventory too.
  assert.throws(() => validateInventory({
    redis: [redis('r1', key)],
    postgres: [{
      name: 'p1', host: 'db.example.com', port: 5432, database: 'shop', user: 'agent_ro', passwordEnv: 'SHOP_DB_PASSWORD', allow: ['select 1'], tunnel: { host: 'bastion1' },
    }],
  }), { message: /^postgres "p1": tunnel: every target behind bastion1 must give/ });
  // An ssh target and a Kubernetes tunnel each have a connection of their own.
  validateInventory({
    redis: [redis('r1', key)],
    ssh: [{ name: 'web1', host: 'bastion1', allow: ['uptime'] }],
    kubernetes: [{
      name: 'lab', kubeconfig: '/k/lab.yaml', proxyPort: 18001, allow: ['get ...'], tunnel: { host: 'bastion1', localPort: 18443, remote: '127.0.0.1:6443' },
    }],
  });
});

test('sharedMasters opens the connection of a first server with the fields given to its first open', async () => {
  const { dir, env, lines } = sshWorld('ks-ids-');
  const key = path.join(dir, 'key');
  fs.writeFileSync(key, '');
  const masters = sharedMasters(env);
  try {
    assert.deepEqual(await masters.open('bastion1', { identityFile: key, options: ['Port=2222'] }), { ok: true });
    assert.deepEqual(await masters.open('bastion1', {}), { ok: true });
    assert.deepEqual(await masters.open('bastion2'), { ok: true });
    const opened = lines().filter((argv) => argv.includes('-M'));
    assert.equal(opened.length, 2);
    assert.deepEqual(opened[0].slice(9, 15), ['-o', 'Port=2222', '-i', key, '-o', 'IdentitiesOnly=yes']);
    assert.deepEqual(opened[1], masterArgs(masters.socketFor('bastion2'), 'bastion2'));
    const missing = sharedMasters(env);
    assert.deepEqual(await missing.open('bastion3', { identityFile: path.join(dir, 'gone') }), {
      ok: false, error: `identity file not found: "${path.join(dir, 'gone')}"`,
    });
    await missing.closeAll();
  } finally {
    await masters.closeAll();
  }
});
