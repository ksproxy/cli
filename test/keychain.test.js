import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { secretToolBin, securityBin } from '../src/inventory/paths.js';
import {
  KEYCHAIN_MS, KEYCHAIN_SERVICE, keychainLoad, keychainProgram, keychainSave,
} from '../src/secrets/keychain.js';
import { tempDir } from './temp.js';

const SECURITY_KEY = ['KSPROXY', 'SECURITY'].join('_');
const SECRET_TOOL_KEY = ['KSPROXY', 'SECRET', 'TOOL'].join('_');
const fakeSecurity = fileURLToPath(new URL('./fixtures/fake-security.js', import.meta.url));
const fakeSecretTool = fileURLToPath(new URL('./fixtures/fake-secret-tool.js', import.meta.url));
const ACCOUNT = 'store-0123456789abcdef';
const KEY_TEXT = Buffer.alloc(32, 7).toString('base64');

// An environment that points both keychain programs at the stand-ins, with a fresh items file and a log.
function fakeEnv(more = {}) {
  const dir = tempDir('ksp-vault-');
  return {
    PATH: process.env.PATH,
    [SECURITY_KEY]: fakeSecurity,
    [SECRET_TOOL_KEY]: fakeSecretTool,
    FAKE_KEYCHAIN_FILE: path.join(dir, 'items.json'),
    FAKE_KEYCHAIN_LOG: path.join(dir, 'log'),
    ...more,
  };
}
const logOf = (env) => (fs.existsSync(env.FAKE_KEYCHAIN_LOG)
  ? fs.readFileSync(env.FAKE_KEYCHAIN_LOG, 'utf8').split('\n').filter(Boolean).map((line) => JSON.parse(line)) : []);
const itemsOf = (env) => JSON.parse(fs.readFileSync(env.FAKE_KEYCHAIN_FILE, 'utf8'));

// A runner that records its calls and gives the result made by answer.
function stubRunner(answer) {
  const calls = [];
  const runner = async (file, args, options) => {
    calls.push({ file, args, options });
    return { exitCode: null, stdout: '', stderr: '', ...answer };
  };
  return { calls, runner };
}

test('securityBin and secretToolBin: the override for tests, else the program name', () => {
  assert.equal(securityBin({}), 'security');
  assert.equal(securityBin({ [SECURITY_KEY]: '/x/security' }), '/x/security');
  assert.equal(secretToolBin({}), 'secret-tool');
  assert.equal(secretToolBin({ [SECRET_TOOL_KEY]: '/x/secret-tool' }), '/x/secret-tool');
  assert.equal(typeof securityBin(), 'string');
  assert.equal(typeof secretToolBin(), 'string');
});

test('the service is ksproxy and the time limit is 10 seconds', () => {
  assert.equal(KEYCHAIN_SERVICE, 'ksproxy');
  assert.equal(KEYCHAIN_MS, 10000);
});

test('keychainProgram: security on macOS, secret-tool on Linux with a session bus, else none', () => {
  assert.equal(keychainProgram({}, 'darwin'), 'security');
  assert.equal(keychainProgram({ DBUS_SESSION_BUS_ADDRESS: 'unix:path=/run/user/1000/bus' }, 'linux'), 'secret-tool');
  assert.equal(keychainProgram({ DBUS_SESSION_BUS_ADDRESS: '' }, 'linux'), null);
  assert.equal(keychainProgram({}, 'linux'), null);
  assert.equal(keychainProgram({ DBUS_SESSION_BUS_ADDRESS: 'unix:path=/run/user/1000/bus' }, 'win32'), null);
});

for (const program of ['security', 'secret-tool']) {
  test(`${program}: a saved key is loaded back, a missing one is missing`, async () => {
    const env = fakeEnv();
    assert.deepEqual(await keychainLoad(program, ACCOUNT, { env }), { missing: true });
    await keychainSave(program, ACCOUNT, KEY_TEXT, { env });
    assert.deepEqual(itemsOf(env), { [`ksproxy ${ACCOUNT}`]: KEY_TEXT });
    assert.deepEqual(await keychainLoad(program, ACCOUNT, { env }), { text: KEY_TEXT });
    assert.deepEqual(await keychainLoad(program, 'store-ffffffffffffffff', { env }), { missing: true });
  });

  test(`${program}: a keychain that cannot be reached is unreachable, and a save there does not throw`, async () => {
    const env = fakeEnv({ FAKE_KEYCHAIN_MODE: 'unreachable' });
    await keychainSave(program, ACCOUNT, KEY_TEXT, { env });
    assert.deepEqual(await keychainLoad(program, ACCOUNT, { env }), { unreachable: true });
  });

  test(`${program}: a program that is not there is unreachable`, async () => {
    const env = fakeEnv({ [SECURITY_KEY]: '/nonexistent/security', [SECRET_TOOL_KEY]: '/nonexistent/secret-tool' });
    await keychainSave(program, ACCOUNT, KEY_TEXT, { env });
    assert.deepEqual(await keychainLoad(program, ACCOUNT, { env }), { unreachable: true });
  });
}

test('security: the exact arguments and standard input, the key on standard input only', async () => {
  const env = fakeEnv();
  await keychainSave('security', ACCOUNT, KEY_TEXT, { env });
  await keychainLoad('security', ACCOUNT, { env });
  assert.deepEqual(logOf(env), [
    { program: 'security', args: ['-i'], stdin: `add-generic-password -U -s ksproxy -a ${ACCOUNT} -w ${KEY_TEXT}\n` },
    { program: 'security', args: ['find-generic-password', '-s', 'ksproxy', '-a', ACCOUNT, '-w'], stdin: '' },
  ]);
});

test('secret-tool: the exact arguments and standard input, the key on standard input only', async () => {
  const env = fakeEnv();
  await keychainSave('secret-tool', ACCOUNT, KEY_TEXT, { env });
  await keychainLoad('secret-tool', ACCOUNT, { env });
  assert.deepEqual(logOf(env), [
    { program: 'secret-tool', args: ['store', '--label=ksproxy store key', 'service', 'ksproxy', 'account', ACCOUNT], stdin: KEY_TEXT },
    { program: 'secret-tool', args: ['lookup', 'service', 'ksproxy', 'account', ACCOUNT], stdin: '' },
  ]);
});

test('every call has the time limit and the env given, and the program of the env', async () => {
  const env = { [SECURITY_KEY]: '/x/security', [SECRET_TOOL_KEY]: '/x/secret-tool' };
  const { calls, runner } = stubRunner({ exitCode: 0, stdout: 'abc\n' });
  await keychainSave('security', ACCOUNT, KEY_TEXT, { env, runner });
  await keychainLoad('security', ACCOUNT, { env, runner });
  await keychainSave('secret-tool', ACCOUNT, KEY_TEXT, { env, runner });
  await keychainLoad('secret-tool', ACCOUNT, { env, runner });
  assert.deepEqual(calls.map((c) => c.file), ['/x/security', '/x/security', '/x/secret-tool', '/x/secret-tool']);
  for (const call of calls) {
    assert.equal(call.options.timeoutMs, 10000);
    assert.equal(call.options.env, env);
  }
  assert.equal(calls[1].options.input, undefined, 'a load sends nothing on standard input');
  assert.equal(calls[3].options.input, undefined);
});

test('the answers of the programs: one line end taken off, exit codes, empty text', async () => {
  const env = {};
  const load = (program, answer) => keychainLoad(program, ACCOUNT, { env, runner: stubRunner(answer).runner });
  assert.deepEqual(await load('security', { exitCode: 0, stdout: 'abc\n' }), { text: 'abc' });
  assert.deepEqual(await load('security', { exitCode: 0, stdout: 'abc' }), { text: 'abc' });
  assert.deepEqual(await load('security', { exitCode: 0, stdout: '' }), { text: '' });
  assert.deepEqual(await load('security', { exitCode: 44 }), { missing: true });
  assert.deepEqual(await load('security', { exitCode: 36 }), { unreachable: true });
  assert.deepEqual(await load('security', { exitCode: null, timedOut: true }), { unreachable: true });
  assert.deepEqual(await load('secret-tool', { exitCode: 0, stdout: 'abc' }), { text: 'abc' });
  assert.deepEqual(await load('secret-tool', { exitCode: 0, stdout: 'abc\n' }), { text: 'abc' });
  assert.deepEqual(await load('secret-tool', { exitCode: 0, stdout: '' }), { unreachable: true });
  assert.deepEqual(await load('secret-tool', { exitCode: 0, stdout: '\n' }), { unreachable: true });
  assert.deepEqual(await load('secret-tool', { exitCode: 1 }), { missing: true }, 'exit 1 and nothing printed');
  assert.deepEqual(await load('secret-tool', { exitCode: 1, stderr: 'no bus\n' }), { unreachable: true });
  assert.deepEqual(await load('secret-tool', { exitCode: 1, stdout: 'abc' }), { unreachable: true });
  assert.deepEqual(await load('secret-tool', { exitCode: 2 }), { unreachable: true });
  assert.deepEqual(await load('secret-tool', { exitCode: null, timedOut: true }), { unreachable: true });
});
