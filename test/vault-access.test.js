import test, { afterEach } from 'node:test';
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { seal, itemFile, unseal } from '../src/vault.js';
import {
  STORE_NOT_MADE, STORE_NOT_READ, STORE_NOT_WRITTEN, ASK_AGAIN, ASK_NEW_PASSPHRASE, ASK_PASSPHRASE, LOCKED, LOCKED_BAD_FILE, LOCKED_NO_KEY, LOCKED_NO_TERMINAL,
  LOCKED_UNREACHABLE, NEEDS_PASSPHRASE, PASSPHRASES_DIFFER, SCRYPT, WRONG_PASSPHRASE, vaultAccess,
} from '../src/vault-access.js';
import { EventEmitter } from 'node:events';
import { run } from '../src/exec.js';
import { makeTerminal } from '../src/terminal.js';
import { tempDir } from './temp.js';

const STATE_KEY = ['KSPROXY', 'STATE', 'DIR'].join('_');
const SECURITY_KEY = ['KSPROXY', 'SECURITY'].join('_');
const SECRET_TOOL_KEY = ['KSPROXY', 'SECRET', 'TOOL'].join('_');
const fakeSecurity = fileURLToPath(new URL('./fixtures/fake-security.js', import.meta.url));
const fakeSecretTool = fileURLToPath(new URL('./fixtures/fake-secret-tool.js', import.meta.url));
const FAST = { N: 1024, r: 8, p: 1 };
const NOW = new Date('2026-12-04T10:00:00Z');
const NAME = 'CLOUDFLARE_API_TOKEN';
const BUS = 'unix:path=/run/user/1000/bus';

// A state folder of its own, and the two keychain programs pointed at the stand-ins with a fresh items file and log.
function setup(more = {}) {
  const dir = tempDir('ksp-vault-');
  return {
    PATH: process.env.PATH,
    [STATE_KEY]: path.join(dir, 'state'),
    [SECURITY_KEY]: fakeSecurity,
    [SECRET_TOOL_KEY]: fakeSecretTool,
    FAKE_KEYCHAIN_FILE: path.join(dir, 'items.json'),
    FAKE_KEYCHAIN_LOG: path.join(dir, 'log'),
    ...more,
  };
}
const keyFile = (env) => path.join(env[STATE_KEY], 'vault', 'key.json');
const readKeyJson = (env) => JSON.parse(fs.readFileSync(keyFile(env), 'utf8'));
const writeKeyJson = (env, record) => fs.writeFileSync(keyFile(env), typeof record === 'string' ? record : JSON.stringify(record));
const logOf = (env) => (fs.existsSync(env.FAKE_KEYCHAIN_LOG)
  ? fs.readFileSync(env.FAKE_KEYCHAIN_LOG, 'utf8').split('\n').filter(Boolean).map((line) => JSON.parse(line)) : []);
const itemsOf = (env) => JSON.parse(fs.readFileSync(env.FAKE_KEYCHAIN_FILE, 'utf8'));
const writeItems = (env, items) => fs.writeFileSync(env.FAKE_KEYCHAIN_FILE, JSON.stringify(items));

// A fake terminal: canAsk, a queue of answers for ask (a string is typed, null is a cancel), the prompts and notes
// recorded, and exclusive that just calls. An ask beyond the queue is counted in extra and rejects; the shared check
// after each test fails it when any fake terminal of that test was asked more than its queue holds.
const terminals = [];
afterEach(() => {
  const extra = terminals.reduce((sum, t) => sum + t.extra, 0);
  terminals.length = 0;
  assert.equal(extra, 0, 'a fake terminal was asked more often than the test expects');
});

function fakeTerminal(answers = [], canAsk = true) {
  const t = {
    canAsk,
    asked: [],
    notes: [],
    extra: 0,
    exclusive: (fn) => fn(),
    async ask(prompt) {
      t.asked.push(prompt);
      if (answers.length === 0) {
        t.extra += 1;
        throw new Error(`no answer left for ${prompt}`);
      }
      const answer = answers.shift();
      return answer === null ? { cancelled: true } : { value: answer };
    },
    note(text) { t.notes.push(text); },
  };
  terminals.push(t);
  return t;
}

const access = (env, platform, terminal = fakeTerminal(), more = {}) => vaultAccess({
  env, terminal, platform, now: () => NOW, scrypt: FAST, ...more,
});

// A store made with the passphrase pw on linux without a session bus.
async function passphraseStore(value = 'v1') {
  const env = setup();
  const terminal = fakeTerminal(['pw', 'pw']);
  assert.deepEqual(await access(env, 'linux', terminal).write('secret', NAME, value), { ok: true });
  return env;
}

// A store made with the keychain of platform.
async function keychainStore(platform) {
  const env = setup(platform === 'linux' ? { DBUS_SESSION_BUS_ADDRESS: BUS } : {});
  assert.deepEqual(await access(env, platform).write('secret', NAME, 'v1'), { ok: true });
  return env;
}

test('the texts and the scrypt numbers', () => {
  assert.equal(LOCKED, 'the store is locked');
  assert.equal(LOCKED_NO_TERMINAL, 'the store is locked: no terminal to ask for the passphrase');
  assert.equal(LOCKED_UNREACHABLE, 'the store is locked: the keychain cannot be reached here');
  assert.equal(LOCKED_NO_KEY, 'the store is locked: the keychain does not hold its key');
  assert.equal(LOCKED_BAD_FILE, 'the store is locked: vault/key.json cannot be read');
  assert.equal(ASK_PASSPHRASE, 'passphrase of the ksproxy store (hidden): ');
  assert.equal(WRONG_PASSPHRASE, 'wrong passphrase');
  assert.equal(ASK_NEW_PASSPHRASE, 'new passphrase for the ksproxy store (hidden): ');
  assert.equal(ASK_AGAIN, 'the same passphrase again (hidden): ');
  assert.equal(PASSPHRASES_DIFFER, 'the two passphrases differ');
  assert.equal(NEEDS_PASSPHRASE, 'the store needs a passphrase');
  assert.deepEqual(SCRYPT, { N: 2 ** 17, r: 8, p: 1 });
});

for (const [platform, program] of [['darwin', 'security'], ['linux', 'secret-tool']]) {
  test(`keychain on ${platform}: the first write makes key.json with ${program}, and a second object reads it back`, async () => {
    const env = setup(platform === 'linux' ? { DBUS_SESSION_BUS_ADDRESS: BUS } : {});
    const terminal = fakeTerminal();
    const vault = access(env, platform, terminal);
    assert.equal(vault.exists(), false);
    assert.deepEqual(await vault.write('secret', NAME, 'v1'), { ok: true });
    assert.equal(vault.exists(), true);
    const record = readKeyJson(env);
    assert.deepEqual(Object.keys(record).sort(), ['account', 'check', 'program', 'unlock', 'version']);
    assert.equal(record.version, 1);
    assert.equal(record.unlock, 'keychain');
    assert.equal(record.program, program);
    assert.match(record.account, /^store-[0-9a-f]{16}$/);
    assert.equal(record.check.file, 'check');
    const key = Buffer.from(itemsOf(env)[`ksproxy ${record.account}`], 'base64');
    assert.equal(key.length, 32);
    assert.deepEqual(unseal(key, record.check), Buffer.alloc(0), 'the check is a seal of an empty text');
    assert.deepEqual(terminal.asked, [], 'no question asked');
    assert.equal((fs.statSync(keyFile(env)).mode & 0o777), 0o600);
    assert.equal((fs.statSync(path.dirname(keyFile(env))).mode & 0o777), 0o700);
    assert.deepEqual(fs.readdirSync(path.dirname(keyFile(env))).filter((n) => n.includes('.tmp')), [], 'no temporary file left');
    const again = access(env, platform);
    assert.deepEqual(await again.read('secret', NAME), { value: 'v1', written: NOW.toISOString() });
    assert.deepEqual(await again.read('secret', 'JIRA_TOKEN'), { missing: true });
  });

  test(`keychain on ${platform}: the key reaches the keychain on stdin only`, async () => {
    const env = await keychainStore(platform);
    await access(env, platform).read('secret', NAME);
    const keyText = itemsOf(env)[`ksproxy ${readKeyJson(env).account}`];
    const log = logOf(env);
    assert.ok(log.length >= 3, 'a save, a load to check it, and a load to unlock');
    for (const call of log) {
      assert.equal(call.program, program);
      for (const arg of call.args) assert.equal(arg.includes(keyText), false, 'the key is in no argument');
    }
    const saves = log.filter((call) => call.stdin !== '');
    assert.equal(saves.length, 1);
    assert.ok(saves[0].stdin.includes(keyText), 'the key is on the standard input of the save');
    assert.equal(fs.readFileSync(keyFile(env), 'utf8').includes(keyText), false, 'the key is not in key.json');
  });

  test(`keychain on ${platform}: unreachable, missing item, and a wrong key are locked`, async () => {
    const env = await keychainStore(platform);
    const unreachable = { ...env, FAKE_KEYCHAIN_MODE: 'unreachable' };
    const vault = access(unreachable, platform);
    assert.deepEqual(await vault.read('secret', NAME), { error: LOCKED_UNREACHABLE });
    assert.deepEqual(await access(unreachable, platform).write('secret', NAME, 'v2'), { error: LOCKED_UNREACHABLE });

    const items = itemsOf(env);
    const account = `ksproxy ${readKeyJson(env).account}`;
    writeItems(env, { ...items, [account]: Buffer.alloc(32, 9).toString('base64') });
    assert.deepEqual(await access(env, platform).read('secret', NAME), { error: LOCKED_NO_KEY }, 'a key that fails the check');
    writeItems(env, { ...items, [account]: Buffer.alloc(16, 9).toString('base64') });
    assert.deepEqual(await access(env, platform).read('secret', NAME), { error: LOCKED_NO_KEY }, 'a key that is not 32 bytes');
    writeItems(env, {});
    assert.deepEqual(await access(env, platform).read('secret', NAME), { error: LOCKED_NO_KEY }, 'the item is gone');
  });
}

test('keychain: a key.json of security read on linux, or with no session bus, cannot be reached here', async () => {
  const env = await keychainStore('darwin');
  assert.deepEqual(await access({ ...env, DBUS_SESSION_BUS_ADDRESS: BUS }, 'linux').read('secret', NAME), { error: LOCKED_UNREACHABLE });
  const linux = await keychainStore('linux');
  assert.deepEqual(await access({ ...linux, DBUS_SESSION_BUS_ADDRESS: '' }, 'linux').read('secret', NAME), { error: LOCKED_UNREACHABLE });
});

test('keychain: a key.json whose check is a sealed file of another kind cannot be read', async () => {
  const env = await keychainStore('darwin');
  const record = readKeyJson(env);
  writeKeyJson(env, { ...record, check: { ...record.check, file: 'key' } });
  assert.deepEqual(await access(env, 'darwin').read('secret', NAME), { error: LOCKED_BAD_FILE });
});

test('a keychain that does not answer while the store is made gives a passphrase store', async () => {
  const env = setup({ FAKE_KEYCHAIN_MODE: 'unreachable' });
  const terminal = fakeTerminal(['pw', 'pw']);
  assert.deepEqual(await access(env, 'darwin', terminal).write('secret', NAME, 'v1'), { ok: true });
  assert.equal(readKeyJson(env).unlock, 'passphrase');
  assert.deepEqual(terminal.asked, [ASK_NEW_PASSPHRASE, ASK_AGAIN]);
  assert.deepEqual(await access(env, 'darwin', fakeTerminal(['pw'])).read('secret', NAME), { value: 'v1', written: NOW.toISOString() });
});

test('a keychain that gives back another text than the one saved gives a passphrase store', async () => {
  const env = setup();
  const runner = async (file, args) => (args[0] === '-i' ? { exitCode: 0, stdout: '' } : { exitCode: 0, stdout: 'other\n' });
  const terminal = fakeTerminal(['pw', 'pw']);
  assert.deepEqual(await access(env, 'darwin', terminal, { runner }).write('secret', NAME, 'v1'), { ok: true });
  assert.equal(readKeyJson(env).unlock, 'passphrase');
});

// A value too long to appear by chance in the base64 text of an encrypted file.
const VALUE = 'a-made-up-value-0123456789';

test('passphrase: making asks twice, an empty answer is refused once, and key.json holds no passphrase and no key', async () => {
  const env = setup();
  const terminal = fakeTerminal(['', 'pw-of-shop', 'pw-of-shop']);
  const vault = access(env, 'linux', terminal);
  assert.deepEqual(await vault.write('secret', NAME, VALUE), { ok: true });
  assert.deepEqual(terminal.asked, [ASK_NEW_PASSPHRASE, ASK_NEW_PASSPHRASE, ASK_AGAIN]);
  assert.deepEqual(terminal.notes, [NEEDS_PASSPHRASE]);
  assert.deepEqual(logOf(env), [], 'no keychain program ran');
  const text = fs.readFileSync(keyFile(env), 'utf8');
  const record = JSON.parse(text);
  assert.deepEqual(Object.keys(record).sort(), ['key', 'scrypt', 'unlock', 'version']);
  assert.equal(record.version, 1);
  assert.equal(record.unlock, 'passphrase');
  assert.deepEqual(Object.keys(record.scrypt).sort(), ['N', 'p', 'r', 'salt']);
  assert.equal(record.scrypt.N, 1024);
  assert.equal(record.scrypt.r, 8);
  assert.equal(record.scrypt.p, 1);
  assert.equal(Buffer.from(record.scrypt.salt, 'base64').length, 16);
  assert.equal(record.key.file, 'key');
  assert.equal(text.includes('pw-of-shop'), false);
  assert.equal(text.includes(Buffer.from('pw-of-shop').toString('base64')), false);
  // The same object goes on with the key it made: no more questions.
  assert.deepEqual(await vault.read('secret', NAME), { value: VALUE, written: NOW.toISOString() });
  assert.equal(terminal.asked.length, 3);
  const items = fs.readdirSync(path.dirname(keyFile(env))).filter((n) => n !== 'key.json');
  assert.equal(items.length, 1);
  assert.equal(fs.readFileSync(path.join(path.dirname(keyFile(env)), items[0]), 'utf8').includes(VALUE), false);
});

test('passphrase: two different answers three times lock the store and make no key.json', async () => {
  const env = setup();
  const terminal = fakeTerminal(['a', 'b', 'a', 'b', 'a', 'b']);
  const vault = access(env, 'linux', terminal);
  assert.deepEqual(await vault.write('secret', NAME, 'v1'), { error: LOCKED });
  assert.deepEqual(terminal.notes, [PASSPHRASES_DIFFER, PASSPHRASES_DIFFER, PASSPHRASES_DIFFER]);
  assert.deepEqual(terminal.asked, [ASK_NEW_PASSPHRASE, ASK_AGAIN, ASK_NEW_PASSPHRASE, ASK_AGAIN, ASK_NEW_PASSPHRASE, ASK_AGAIN]);
  assert.equal(fs.existsSync(keyFile(env)), false);
  assert.equal(vault.exists(), false);
  assert.deepEqual(await vault.write('secret', NAME, 'v1'), { error: LOCKED }, 'the failure is kept, nothing more is asked');
  assert.equal(terminal.asked.length, 6);
  assert.deepEqual(await vault.read('secret', NAME), { missing: true }, 'without a store a read is still missing');
});

test('passphrase: three empty answers, or a cancel at either prompt, lock the store', async () => {
  let terminal = fakeTerminal(['', '', '']);
  assert.deepEqual(await access(setup(), 'linux', terminal).write('secret', NAME, 'v1'), { error: LOCKED });
  assert.deepEqual(terminal.notes, [NEEDS_PASSPHRASE, NEEDS_PASSPHRASE, NEEDS_PASSPHRASE]);
  terminal = fakeTerminal([null]);
  assert.deepEqual(await access(setup(), 'linux', terminal).write('secret', NAME, 'v1'), { error: LOCKED });
  terminal = fakeTerminal(['pw', null]);
  assert.deepEqual(await access(setup(), 'linux', terminal).write('secret', NAME, 'v1'), { error: LOCKED });
  assert.deepEqual(terminal.notes, []);
});

test('passphrase: making without a terminal is locked without a question', async () => {
  const env = setup();
  const terminal = fakeTerminal([], false);
  assert.deepEqual(await access(env, 'linux', terminal).write('secret', NAME, 'v1'), { error: LOCKED_NO_TERMINAL });
  assert.deepEqual(terminal.asked, []);
  assert.equal(fs.existsSync(keyFile(env)), false);
});

test('passphrase: unlocking with the right passphrase, after two wrong ones, and three wrong ones', async () => {
  const env = await passphraseStore();
  let terminal = fakeTerminal(['pw']);
  assert.deepEqual(await access(env, 'linux', terminal).read('secret', NAME), { value: 'v1', written: NOW.toISOString() });
  assert.deepEqual(terminal.asked, [ASK_PASSPHRASE]);
  assert.deepEqual(terminal.notes, []);

  terminal = fakeTerminal(['wrong', 'wrong', 'pw']);
  assert.deepEqual(await access(env, 'linux', terminal).read('secret', NAME), { value: 'v1', written: NOW.toISOString() });
  assert.deepEqual(terminal.notes, [WRONG_PASSPHRASE, WRONG_PASSPHRASE]);

  terminal = fakeTerminal(['wrong', '', 'wrong']);
  const vault = access(env, 'linux', terminal);
  assert.deepEqual(await vault.read('secret', NAME), { error: LOCKED });
  assert.deepEqual(terminal.notes, [WRONG_PASSPHRASE, WRONG_PASSPHRASE, WRONG_PASSPHRASE]);
  assert.deepEqual(await vault.read('secret', NAME), { error: LOCKED }, 'later calls ask nothing more');
  assert.deepEqual(await vault.write('secret', NAME, 'v2'), { error: LOCKED });
  assert.deepEqual(await vault.remove('secret', NAME), { error: LOCKED });
  assert.deepEqual(await vault.list(), { error: LOCKED });
  assert.deepEqual(await vault.itemPath('secret', NAME), { error: LOCKED });
  assert.equal(terminal.asked.length, 3);
});

test('passphrase: a cancelled question locks, and no terminal locks without a question', async () => {
  const env = await passphraseStore();
  let terminal = fakeTerminal([null]);
  assert.deepEqual(await access(env, 'linux', terminal).read('secret', NAME), { error: LOCKED });
  assert.deepEqual(terminal.notes, []);
  terminal = fakeTerminal(['wrong', null]);
  assert.deepEqual(await access(env, 'linux', terminal).read('secret', NAME), { error: LOCKED });
  terminal = fakeTerminal([], false);
  assert.deepEqual(await access(env, 'linux', terminal).read('secret', NAME), { error: LOCKED_NO_TERMINAL });
  assert.deepEqual(terminal.asked, []);
});

test('passphrase: two reads at once ask once, inside one exclusive', async () => {
  const env = await passphraseStore();
  const terminal = fakeTerminal(['pw']);
  let held = 0;
  terminal.exclusive = async (fn) => {
    held += 1;
    return fn();
  };
  const vault = access(env, 'linux', terminal);
  const [a, b] = await Promise.all([vault.read('secret', NAME), vault.read('secret', NAME)]);
  assert.deepEqual(a, { value: 'v1', written: NOW.toISOString() });
  assert.deepEqual(b, a);
  assert.deepEqual(terminal.asked, [ASK_PASSPHRASE]);
  assert.equal(held, 1);
});

test('passphrase: a key wrapped with the right passphrase that is not 32 bytes cannot be read', async () => {
  const env = await passphraseStore();
  const record = readKeyJson(env);
  const { scrypt } = await import('node:crypto');
  const derived = await new Promise((resolve, reject) => {
    scrypt('pw', Buffer.from(record.scrypt.salt, 'base64'), 32, { N: 1024, r: 8, p: 1 }, (err, d) => (err ? reject(err) : resolve(d)));
  });
  writeKeyJson(env, { ...record, key: seal(derived, 'key', Buffer.alloc(16)) });
  assert.deepEqual(await access(env, 'linux', fakeTerminal(['pw'])).read('secret', NAME), { error: LOCKED_BAD_FILE });
});

test('a key.json that cannot be read is locked with its own text', async () => {
  const env = await passphraseStore();
  const good = readKeyJson(env);
  const bad = [
    'not json',
    'null',
    '7',
    '[]',
    { ...good, version: 2 },
    { ...good, unlock: 'other' },
    { ...good, scrypt: null },
    { ...good, scrypt: 'fast' },
    { ...good, scrypt: { ...good.scrypt, N: 3 * 1024 } },
    { ...good, scrypt: { ...good.scrypt, N: 3 } },
    { ...good, scrypt: { ...good.scrypt, N: 512 } },
    { ...good, scrypt: { ...good.scrypt, N: 2 ** 21 } },
    { ...good, scrypt: { ...good.scrypt, N: 2 ** 19 } },
    { ...good, scrypt: { ...good.scrypt, N: 2 ** 20, r: 16, p: 4 } },
    { ...good, scrypt: { ...good.scrypt, r: 9 } },
    { ...good, scrypt: { ...good.scrypt, p: 3 } },
    { ...good, scrypt: { ...good.scrypt, N: 1024.5 } },
    { ...good, scrypt: { ...good.scrypt, r: 0 } },
    { ...good, scrypt: { ...good.scrypt, r: 17 } },
    { ...good, scrypt: { ...good.scrypt, p: 0 } },
    { ...good, scrypt: { ...good.scrypt, p: 5 } },
    { ...good, scrypt: { ...good.scrypt, salt: Buffer.alloc(8).toString('base64') } },
    { ...good, scrypt: { ...good.scrypt, salt: 'not base64!' } },
    { ...good, scrypt: { ...good.scrypt, salt: 16 } },
    { ...good, key: null },
    { ...good, key: 'sealed' },
    { ...good, key: { ...good.key, file: 'check' } },
    { ...good, key: { ...good.key, format: 2 } },
    { ...good, key: { ...good.key, tag: 7 } },
    { version: 1, unlock: 'keychain', program: 'other', account: 'store-0123456789abcdef', check: good.key },
    { version: 1, unlock: 'keychain', program: 'security', account: 'store-0123', check: { ...good.key, file: 'check' } },
    { version: 1, unlock: 'keychain', program: 'security', account: 7, check: { ...good.key, file: 'check' } },
  ];
  for (const record of bad) {
    writeKeyJson(env, record);
    const terminal = fakeTerminal(['pw']);
    assert.deepEqual(await access(env, 'linux', terminal).read('secret', NAME), { error: LOCKED_BAD_FILE }, JSON.stringify(record));
    assert.deepEqual(terminal.asked, [], 'nothing is asked for a key.json that cannot be read');
  }
  fs.rmSync(keyFile(env));
  fs.mkdirSync(keyFile(env));
  assert.deepEqual(await access(env, 'linux', fakeTerminal(['pw'])).read('secret', NAME), { error: LOCKED_BAD_FILE }, 'a folder');
});

test('a key.json whose sealed key does not open with the right passphrase is a wrong passphrase', async () => {
  const env = await passphraseStore();
  const good = readKeyJson(env);
  writeKeyJson(env, { ...good, key: { ...good.key, nonce: 'AAAA' } });
  const terminal = fakeTerminal(['pw', 'pw', 'pw']);
  assert.deepEqual(await access(env, 'linux', terminal).read('secret', NAME), { error: LOCKED });
  assert.deepEqual(terminal.notes, [WRONG_PASSPHRASE, WRONG_PASSPHRASE, WRONG_PASSPHRASE]);
});

test('only when needed: without key.json nothing runs and nothing is asked', async () => {
  const env = setup({ DBUS_SESSION_BUS_ADDRESS: BUS });
  for (const platform of ['darwin', 'linux']) {
    const terminal = fakeTerminal();
    const vault = access(env, platform, terminal);
    assert.equal(vault.exists(), false);
    assert.deepEqual(await vault.read('secret', NAME), { missing: true });
    assert.deepEqual(await vault.remove('secret', NAME), { removed: false });
    assert.deepEqual(await vault.list(), { items: [], damaged: [] });
    assert.deepEqual(terminal.asked, []);
    assert.deepEqual(logOf(env), [], 'no keychain program ran');
    assert.equal(fs.existsSync(env[STATE_KEY]), false, 'no folder was made');
  }
});

test('write, read, remove, list and itemPath on a store', async () => {
  const env = await keychainStore('darwin');
  const vault = access(env, 'darwin');
  assert.deepEqual(await vault.write('secret', 'JIRA_TOKEN', 'v2'), { ok: true });
  assert.deepEqual(await vault.write('login', 'shop/jira', { url: 'https://web1.example.com/mcp' }), { ok: true });
  assert.deepEqual(await vault.list(), {
    items: [
      { type: 'login', name: 'shop/jira', value: { url: 'https://web1.example.com/mcp' }, written: NOW.toISOString() },
      { type: 'secret', name: NAME, value: 'v1', written: NOW.toISOString() },
      { type: 'secret', name: 'JIRA_TOKEN', value: 'v2', written: NOW.toISOString() },
    ],
    damaged: [],
  });
  const key = Buffer.from(itemsOf(env)[`ksproxy ${readKeyJson(env).account}`], 'base64');
  const { path: file } = await vault.itemPath('secret', NAME);
  assert.equal(file, path.join(env[STATE_KEY], 'vault', itemFile(key, 'secret', NAME)));
  assert.ok(path.isAbsolute(file));
  assert.equal(fs.existsSync(file), true);
  assert.deepEqual(await vault.remove('secret', 'JIRA_TOKEN'), { removed: true });
  assert.deepEqual(await vault.remove('secret', 'JIRA_TOKEN'), { removed: false });
  assert.deepEqual(await vault.read('secret', 'JIRA_TOKEN'), { missing: true });
});

test('itemPath without a store makes it, as a write does', async () => {
  const env = setup();
  const vault = access(env, 'darwin');
  const { path: file } = await vault.itemPath('secret', NAME);
  assert.equal(vault.exists(), true);
  assert.equal(path.dirname(file), path.join(env[STATE_KEY], 'vault'));
  assert.equal(fs.existsSync(file), false);
});

test('a damaged item: the fixed text of a secret, and of a login, and the place in list', async () => {
  const env = await keychainStore('darwin');
  const vault = access(env, 'darwin');
  assert.deepEqual(await vault.write('login', 'shop/jira', { url: 'https://web1.example.com/mcp' }), { ok: true });
  const { path: secretFile } = await vault.itemPath('secret', NAME);
  const { path: loginFile } = await vault.itemPath('login', 'shop/jira');
  fs.writeFileSync(secretFile, 'damaged');
  fs.writeFileSync(loginFile, 'damaged');
  assert.deepEqual(await vault.read('secret', NAME), {
    error: `${NAME}: the remembered value cannot be read; replace it with ksproxy secrets set ${NAME}`,
  });
  assert.deepEqual(await vault.read('login', 'shop/jira'), {
    error: 'the remembered login of shop/jira cannot be read; the next login replaces it', damaged: true,
  });
  // An entry of an unknown type keeps the text without a type.
  assert.deepEqual(await vault.read('other', 'shop/jira'), { error: 'shop/jira: the remembered value cannot be read' });
  assert.deepEqual(await vault.list(), { items: [], damaged: [path.basename(loginFile), path.basename(secretFile)].sort() });
});

test('a folder at the place of an item: write and remove give the fixed text of the store', async () => {
  const env = await keychainStore('darwin');
  const vault = access(env, 'darwin');
  const { path: file } = await vault.itemPath('secret', 'JIRA_TOKEN');
  fs.mkdirSync(file);
  assert.deepEqual(await vault.write('secret', 'JIRA_TOKEN', 'v2'), { error: 'the file is not a regular file' });
  assert.deepEqual(await vault.remove('secret', 'JIRA_TOKEN'), { error: 'the file is not a regular file' });
});

test('an error of the store is its fixed text, and any other error of a file is a fixed text too', async () => {
  const env = await keychainStore('darwin');
  const vault = access(env, 'darwin');
  assert.deepEqual(await vault.write('other', NAME, 'v'), { error: 'an unknown type of entry' });
  assert.deepEqual(await vault.remove('other', NAME), { error: 'an unknown type of entry' });
  assert.deepEqual(await vault.itemPath('other', NAME), { error: 'an unknown type of entry' });
  assert.deepEqual(await vault.read('secret', NAME), { value: 'v1', written: NOW.toISOString() });
  const dir = path.join(env[STATE_KEY], 'vault');
  const moved = `${dir}.moved`;
  fs.renameSync(dir, moved);
  fs.writeFileSync(dir, 'not a folder');
  assert.deepEqual(await vault.write('secret', NAME, 'v2'), { error: STORE_NOT_WRITTEN });
  assert.deepEqual(await vault.remove('secret', NAME), { error: STORE_NOT_WRITTEN });
  assert.deepEqual(await vault.list(), { error: STORE_NOT_READ });
  fs.rmSync(dir);
  fs.renameSync(moved, dir);
  fs.chmodSync(dir, 0o000);
  try {
    if (process.getuid() !== 0) {
      assert.deepEqual(await vault.list(), { error: STORE_NOT_READ });
      const fresh = access(env, 'darwin');
      assert.equal(fresh.exists(), true, 'a key.json that cannot be looked at counts as there');
      assert.deepEqual(await fresh.read('secret', NAME), { error: LOCKED_BAD_FILE });
    }
  } finally {
    fs.chmodSync(dir, 0o700);
  }
});

test('two makers at once: one key.json, and both values readable through either object', async () => {
  for (const platform of ['darwin', 'linux']) {
    const env = setup();
    const one = access(env, platform, fakeTerminal(['pw', 'pw', 'pw']));
    const two = access(env, platform, fakeTerminal(['pw', 'pw', 'pw']));
    const [a, b] = await Promise.all([one.write('secret', NAME, 'v1'), two.write('secret', 'JIRA_TOKEN', 'v2')]);
    assert.deepEqual([a, b], [{ ok: true }, { ok: true }]);
    assert.equal(fs.readdirSync(path.dirname(keyFile(env))).filter((n) => n.startsWith('key.json')).length, 1);
    for (const vault of [one, two]) {
      assert.deepEqual(await vault.read('secret', NAME), { value: 'v1', written: NOW.toISOString() });
      assert.deepEqual(await vault.read('secret', 'JIRA_TOKEN'), { value: 'v2', written: NOW.toISOString() });
    }
  }
});

test('a key.json made by another maker first is unlocked, and this key is dropped', async () => {
  const env = setup();
  const first = access(env, 'darwin');
  const second = access(env, 'darwin');
  // second decides to make the store before first has written key.json, so it loses the race at the link.
  const runner = async (file, args, options) => {
    if (args[0] === '-i' && !fs.existsSync(keyFile(env))) await first.write('secret', NAME, 'v1');
    const { run } = await import('../src/exec.js');
    return run(file, args, options);
  };
  const late = access(env, 'darwin', fakeTerminal(), { runner });
  assert.deepEqual(await late.write('secret', 'JIRA_TOKEN', 'v2'), { ok: true });
  assert.equal(Object.keys(itemsOf(env)).length, 2, 'the loser saved a key that stays unused');
  assert.deepEqual(await second.read('secret', 'JIRA_TOKEN'), { value: 'v2', written: NOW.toISOString() });
  assert.deepEqual(await late.read('secret', NAME), { value: 'v1', written: NOW.toISOString() });
});

test('a hard link that fails for another reason than an existing key.json: the store is not made, no temporary file', async () => {
  const env = setup();
  const linkSync = fs.linkSync;
  fs.linkSync = () => {
    throw Object.assign(new Error('operation not permitted'), { code: 'EPERM' });
  };
  const vault = access(env, 'darwin');
  try {
    assert.deepEqual(await vault.write('secret', NAME, 'v1'), { error: STORE_NOT_MADE });
  } finally {
    fs.linkSync = linkSync;
  }
  assert.deepEqual(fs.readdirSync(path.join(env[STATE_KEY], 'vault')), []);
  assert.deepEqual(await vault.write('secret', NAME, 'v1'), { error: STORE_NOT_MADE }, 'the failure is kept');
});

test('a store whose folder cannot be made is not made, with a text that holds no path', async (t) => {
  assert.equal(STORE_NOT_MADE, 'the store cannot be made: vault/key.json cannot be written');
  if (process.getuid() === 0) {
    t.skip('root can make a folder in a read-only folder');
    return;
  }
  const base = setup();
  const parent = path.join(path.dirname(base[STATE_KEY]), 'read-only');
  const env = { ...base, [STATE_KEY]: path.join(parent, 'state') };
  // The state folder does not exist yet, and its parent is read-only: no folder can be made there. The keychain
  // stand-in keeps its items elsewhere, so the key is saved and loaded back, and only key.json fails.
  fs.mkdirSync(parent);
  fs.chmodSync(parent, 0o500);
  try {
    const vault = access(env, 'darwin');
    assert.equal(vault.exists(), false);
    assert.deepEqual(await vault.write('secret', NAME, 'v1'), { error: STORE_NOT_MADE });
    assert.deepEqual(await vault.itemPath('secret', NAME), { error: STORE_NOT_MADE }, 'the failure is kept');
  } finally {
    fs.chmodSync(parent, 0o700);
  }
  assert.deepEqual(fs.readdirSync(parent), [], 'no folder and no temporary file');
  assert.equal(Object.keys(itemsOf(env)).length, 1, 'the keychain took the key');
});

for (const place of ['vault', 'state']) {
  test(`a file that appears at the place of the ${place} folder while the passphrase is typed: the store is not made`, async () => {
    const env = setup();
    const terminal = fakeTerminal(['pw', 'pw']);
    const ask = terminal.ask;
    terminal.ask = async (prompt) => {
      if (terminal.asked.length === 0) {
        if (place === 'vault') {
          fs.mkdirSync(env[STATE_KEY]);
          fs.writeFileSync(path.join(env[STATE_KEY], 'vault'), 'not a folder');
        } else {
          fs.writeFileSync(env[STATE_KEY], 'not a folder');
        }
      }
      return ask(prompt);
    };
    const vault = access(env, 'linux', terminal);
    assert.equal(vault.exists(), false);
    assert.deepEqual(await vault.write('secret', NAME, 'v1'), { error: STORE_NOT_MADE });
    assert.deepEqual(await vault.write('secret', NAME, 'v1'), { error: STORE_NOT_MADE }, 'the second call');
    assert.equal(terminal.asked.length, 2);
  });
}

test('remove in a store folder that cannot be changed gives a fixed text', async (t) => {
  if (process.getuid() === 0) {
    t.skip('root can change a read-only folder');
    return;
  }
  const env = await keychainStore('darwin');
  const vault = access(env, 'darwin');
  const dir = path.join(env[STATE_KEY], 'vault');
  fs.chmodSync(dir, 0o500);
  try {
    assert.deepEqual(await vault.remove('secret', NAME), { error: STORE_NOT_WRITTEN });
  } finally {
    fs.chmodSync(dir, 0o700);
  }
  assert.deepEqual(await vault.read('secret', NAME), { value: 'v1', written: NOW.toISOString() });
});

test('an error of ksproxy in a write is thrown on, not hidden as the store cannot be written', async () => {
  const env = await keychainStore('darwin');
  await assert.rejects(access(env, 'darwin').write('secret', NAME, 10n), TypeError);
});

test('the texts of a store that cannot be written or read', () => {
  assert.equal(STORE_NOT_WRITTEN, 'the store cannot be written');
  assert.equal(STORE_NOT_READ, 'the store cannot be read');
});

test('a keychain that took the key but did not give it back: the passphrase store has a new key', async () => {
  const env = setup();
  const { run } = await import('../src/exec.js');
  const runner = (file, args, options) => (args[0] === 'find-generic-password' ? { exitCode: 36, stdout: '' } : run(file, args, options));
  const vault = access(env, 'darwin', fakeTerminal(['pw', 'pw']), { runner });
  assert.deepEqual(await vault.write('secret', NAME, 'v1'), { ok: true });
  const record = readKeyJson(env);
  assert.equal(record.unlock, 'passphrase');
  const saved = Object.values(itemsOf(env));
  assert.equal(saved.length, 1, 'the save went through');
  const derived = crypto.scryptSync('pw', Buffer.from(record.scrypt.salt, 'base64'), 32, { N: 1024, r: 8, p: 1 });
  const storeKey = unseal(derived, record.key);
  assert.equal(storeKey.length, 32);
  assert.notEqual(storeKey.toString('base64'), saved[0], 'the keychain does not hold the key of the store');
  assert.deepEqual(await vault.write('secret', 'JIRA_TOKEN', 'v2'), { ok: true });
  const again = access(env, 'darwin', fakeTerminal(['pw']));
  assert.deepEqual(await again.read('secret', NAME), { value: 'v1', written: NOW.toISOString() });
  assert.deepEqual(await again.read('secret', 'JIRA_TOKEN'), { value: 'v2', written: NOW.toISOString() });
});

test('the scrypt numbers at the upper borders are accepted by the check', async () => {
  const env = await passphraseStore();
  const good = readKeyJson(env);
  for (const numbers of [{ N: 2 ** 18 }, { r: 8 }, { p: 2 }, { N: 2 ** 18, r: 8, p: 2 }]) {
    writeKeyJson(env, { ...good, scrypt: { ...good.scrypt, ...numbers } });
    // Without a terminal nothing is derived: a record that passed the check gives the text of no terminal.
    assert.deepEqual(await access(env, 'linux', fakeTerminal([], false)).read('secret', NAME), { error: LOCKED_NO_TERMINAL });
  }
});

// A terminal whose ask rejects, or whose exclusive throws, as a real one can when its input fails.
function brokenTerminal(how) {
  const t = fakeTerminal(how === 'note' ? ['wrong', 'a', 'b'] : []);
  const failure = new Error('the input failed: s3cret-detail');
  if (how === 'ask') {
    t.ask = async (prompt) => {
      t.asked.push(prompt);
      throw failure;
    };
  } else if (how === 'note') {
    t.note = () => {
      throw failure;
    };
  } else if (how === 'exclusive') {
    t.exclusive = () => {
      t.asked.push('exclusive');
      throw failure;
    };
  } else {
    t.exclusive = async () => {
      t.asked.push('exclusive');
      throw failure;
    };
  }
  return t;
}

test('a terminal whose note throws: unlocking and making give the store is locked', async () => {
  const env = await passphraseStore();
  const terminal = brokenTerminal('note');
  assert.deepEqual(await access(env, 'linux', terminal).read('secret', NAME), { error: LOCKED }, 'note of wrong passphrase');
  assert.deepEqual(terminal.asked, [ASK_PASSPHRASE]);
  const making = brokenTerminal('note');
  const vault = access(setup(), 'linux', making);
  assert.deepEqual(await vault.write('secret', NAME, 'v1'), { error: LOCKED }, 'note of two passphrases that differ');
  assert.deepEqual(await vault.write('secret', NAME, 'v1'), { error: LOCKED });
  assert.deepEqual(making.asked, [ASK_NEW_PASSPHRASE, ASK_AGAIN]);
});

test('an error of ksproxy inside the questions is thrown on, not hidden as the store is locked', async () => {
  const env = await passphraseStore();
  // An answer that is not a text makes the derivation fail: that is no wrong passphrase and no failing terminal.
  const odd = fakeTerminal();
  odd.ask = async (prompt) => {
    odd.asked.push(prompt);
    return { value: 42 };
  };
  const vault = access(env, 'linux', odd);
  await assert.rejects(vault.read('secret', NAME), { code: 'ERR_INVALID_ARG_TYPE' });
  await assert.rejects(vault.read('secret', NAME), { code: 'ERR_INVALID_ARG_TYPE' }, 'kept as before');
  assert.equal(odd.asked.length, 1);
  // An answer that is not an object makes a TypeError in the rounds of making the store.
  const empty = fakeTerminal();
  empty.ask = async (prompt) => {
    empty.asked.push(prompt);
    return undefined;
  };
  await assert.rejects(access(setup(), 'linux', empty).write('secret', NAME, 'v1'), TypeError);
});

for (const how of ['ask', 'exclusive', 'exclusive-async']) {
  test(`a terminal whose ${how} fails: unlocking and making give the store is locked, and ask nothing more`, async () => {
    const env = await passphraseStore();
    let terminal = brokenTerminal(how);
    let vault = access(env, 'linux', terminal);
    assert.deepEqual(await vault.read('secret', NAME), { error: LOCKED });
    assert.deepEqual(await vault.read('secret', NAME), { error: LOCKED });
    assert.deepEqual(await vault.list(), { error: LOCKED });
    assert.deepEqual(await vault.itemPath('secret', NAME), { error: LOCKED });
    assert.equal(terminal.asked.length, 1);

    terminal = brokenTerminal(how);
    vault = access(setup(), 'linux', terminal);
    assert.deepEqual(await vault.write('secret', NAME, 'v1'), { error: LOCKED });
    assert.deepEqual(await vault.write('secret', NAME, 'v1'), { error: LOCKED });
    assert.equal(terminal.asked.length, 1);
  });
}

test('the defaults: process.platform, run, the time of now and SCRYPT', async () => {
  const env = setup();
  const vault = vaultAccess({ env, terminal: fakeTerminal(['pw', 'pw']) });
  const before = Date.now();
  assert.deepEqual(await vault.write('secret', NAME, 'v1'), { ok: true });
  const { written } = await vault.read('secret', NAME);
  assert.ok(Date.parse(written) >= before - 1000);
  const record = readKeyJson(env);
  if (record.unlock === 'passphrase') assert.deepEqual([record.scrypt.N, record.scrypt.r, record.scrypt.p], [2 ** 17, 8, 1]);
});

// A stop of start, which the terminal tells through stopped, while the store is made or written: nothing is written.
const vaultFiles = (env) => (fs.existsSync(path.dirname(keyFile(env))) ? fs.readdirSync(path.dirname(keyFile(env))) : []);

for (const [when, word] of [['the save', 'store'], ['the load', 'lookup']]) {
  test(`a stop after ${when} of the keychain program makes no store and writes nothing`, async () => {
    const env = setup({ DBUS_SESSION_BUS_ADDRESS: BUS });
    const terminal = fakeTerminal();
    const runner = async (file, args, options) => {
      const result = await run(file, args, options);
      if (args[0] === word) terminal.stopped = true;
      return result;
    };
    const vault = access(env, 'linux', terminal, { runner });
    assert.deepEqual(await vault.write('secret', NAME, 'v1'), { error: LOCKED });
    assert.deepEqual(vaultFiles(env).filter((name) => !name.endsWith('.tmp')), []);
    assert.equal(fs.existsSync(keyFile(env)), false);
    assert.deepEqual(logOf(env).map((entry) => entry.args[0]), word === 'store' ? ['store'] : ['store', 'lookup']);
  });
}

test('a stop before the publish of a passphrase store makes no store', async () => {
  const env = setup();
  const terminal = fakeTerminal(['pw-new', 'pw-new']);
  const ask = terminal.ask;
  terminal.ask = async (prompt) => {
    const answer = await ask(prompt);
    if (prompt === ASK_AGAIN) terminal.stopped = true;
    return answer;
  };
  assert.deepEqual(await access(env, 'linux', terminal).write('secret', NAME, 'v1'), { error: LOCKED });
  assert.equal(fs.existsSync(keyFile(env)), false);
});

test('a stop after the store was unlocked writes no item, and a terminal without stopped counts as not stopped', async () => {
  const env = await passphraseStore();
  const terminal = fakeTerminal(['pw']);
  const vault = access(env, 'linux', terminal);
  assert.equal((await vault.read('secret', NAME)).value, 'v1');
  const before = vaultFiles(env).length;
  terminal.stopped = true;
  assert.deepEqual(await vault.write('secret', 'OTHER_TOKEN', 'v2'), { error: LOCKED });
  assert.equal(vaultFiles(env).length, before);
  terminal.stopped = undefined;
  assert.deepEqual(await vault.write('secret', 'OTHER_TOKEN', 'v2'), { ok: true });
});

// An error of the file system as Node gives it, with this code.
const fsError = (code) => Object.assign(new Error(`a made-up ${code}`), { code });

test('read gives the store cannot be read, not the damaged-value text, when the file system does not let it read', { skip: process.getuid?.() === 0 }, async () => {
  const env = await keychainStore('darwin');
  const vault = access(env, 'darwin');
  const dir = path.join(env[STATE_KEY], 'vault');
  const { path: file } = await vault.itemPath('secret', NAME);
  fs.chmodSync(file, 0o000);
  try {
    assert.deepEqual(await vault.read('secret', NAME), { error: STORE_NOT_READ });
  } finally {
    fs.chmodSync(file, 0o600);
  }
  // The key is unlocked already: then the folder cannot be read.
  fs.chmodSync(dir, 0o000);
  try {
    assert.deepEqual(await vault.read('secret', NAME), { error: STORE_NOT_READ });
  } finally {
    fs.chmodSync(dir, 0o700);
  }
  assert.deepEqual(await vault.read('secret', NAME), { value: 'v1', written: NOW.toISOString() });
});

test('an error of the file system while an item is read, ERR_FS_ codes included, is the fixed text; any other is thrown on', async (t) => {
  const env = await keychainStore('darwin');
  const vault = access(env, 'darwin');
  assert.deepEqual(await vault.read('secret', NAME), { value: 'v1', written: NOW.toISOString() });
  for (const code of ['EIO', 'ERR_FS_EISDIR']) {
    const reads = t.mock.method(fs, 'readSync', () => { throw fsError(code); });
    assert.deepEqual(await vault.read('secret', NAME), { error: STORE_NOT_READ }, code);
    reads.mock.restore();
  }
  const reads = t.mock.method(fs, 'readSync', () => { throw fsError('ERR_INVALID_ARG_TYPE'); });
  await assert.rejects(vault.read('secret', NAME), { code: 'ERR_INVALID_ARG_TYPE' });
  reads.mock.restore();
});

test('fileSystemError gives the fixed text for a code that starts with ERR_FS_, and throws any other ERR_ code on', async (t) => {
  const env = await keychainStore('darwin');
  const vault = access(env, 'darwin');
  assert.deepEqual(await vault.list(), { items: [{ type: 'secret', name: NAME, value: 'v1', written: NOW.toISOString() }], damaged: [] });
  const listing = t.mock.method(fs, 'readdirSync', () => { throw fsError('ERR_FS_EISDIR'); });
  assert.deepEqual(await vault.list(), { error: STORE_NOT_READ });
  listing.mock.restore();
  const removing = t.mock.method(fs, 'rmSync', () => { throw fsError('ERR_FS_EISDIR'); });
  assert.deepEqual(await vault.remove('secret', NAME), { error: STORE_NOT_WRITTEN });
  removing.mock.restore();
  const other = t.mock.method(fs, 'readdirSync', () => { throw fsError('ERR_SOMETHING_ELSE'); });
  await assert.rejects(vault.list(), { code: 'ERR_SOMETHING_ELSE' });
  other.mock.restore();
  assert.deepEqual(await vault.read('secret', NAME), { value: 'v1', written: NOW.toISOString() }, 'nothing was removed');
});

// Waits until check gives true, for at most ms: then it throws with what it waited for, so that a broken rule makes
// a test fail and never keeps the process alive.
async function waitFor(check, what, ms = 3000) {
  const deadline = Date.now() + ms;
  while (!check()) {
    if (Date.now() > deadline) throw new Error(`timed out waiting for ${what}`);
    await new Promise((resolve) => setImmediate(resolve));
  }
}

// needsPassphrase and forgetLock, for a reconnect: whether a read would ask for the passphrase, and a second chance
// after three wrong or a cancelled passphrase.

test('needsPassphrase: true for a passphrase store not unlocked yet, false once the key or a failure is kept', { timeout: 30000 }, async () => {
  const env = await passphraseStore();
  const terminal = fakeTerminal(['pw']);
  const vault = access(env, 'linux', terminal);
  assert.equal(vault.needsPassphrase(), true);
  assert.equal(vault.needsPassphrase(), true, 'asking does not change it');
  assert.deepEqual(terminal.asked, [], 'needsPassphrase asks nothing');
  assert.deepEqual(await vault.read('secret', NAME), { value: 'v1', written: NOW.toISOString() });
  assert.equal(vault.needsPassphrase(), false, 'the key is held');
  const locked = access(env, 'linux', fakeTerminal([null]));
  assert.equal(locked.needsPassphrase(), true);
  assert.deepEqual(await locked.read('secret', NAME), { error: LOCKED });
  assert.equal(locked.needsPassphrase(), false, 'a failure is kept');
  const noTerminal = access(env, 'linux', fakeTerminal([], false));
  assert.equal(noTerminal.needsPassphrase(), true, 'canAsk is not its business');
  assert.deepEqual(await noTerminal.read('secret', NAME), { error: LOCKED_NO_TERMINAL });
  assert.equal(noTerminal.needsPassphrase(), false);
});

test('needsPassphrase: true while the question of an unlock waits', { timeout: 30000 }, async () => {
  const env = await passphraseStore();
  const terminal = fakeTerminal();
  let answer;
  terminal.ask = (prompt) => {
    terminal.asked.push(prompt);
    return new Promise((resolve) => { answer = resolve; });
  };
  const vault = access(env, 'linux', terminal);
  const pending = vault.read('secret', NAME);
  await waitFor(() => answer !== undefined, 'the passphrase question');
  assert.equal(vault.needsPassphrase(), true);
  answer({ value: 'pw' });
  assert.deepEqual(await pending, { value: 'v1', written: NOW.toISOString() });
  assert.equal(vault.needsPassphrase(), false);
});

test('needsPassphrase: false without key.json, for a keychain store, and for a key.json that cannot be read; it runs nothing', { timeout: 30000 }, async () => {
  const none = setup({ DBUS_SESSION_BUS_ADDRESS: BUS });
  assert.equal(access(none, 'linux').needsPassphrase(), false);
  assert.equal(fs.existsSync(none[STATE_KEY]), false, 'no folder was made');
  for (const platform of ['darwin', 'linux']) {
    const env = await keychainStore(platform);
    const before = logOf(env).length;
    const terminal = fakeTerminal();
    const vault = access(env, platform, terminal);
    assert.equal(vault.needsPassphrase(), false);
    assert.equal(logOf(env).length, before, 'no keychain program ran');
    assert.deepEqual(terminal.asked, []);
  }
  const bad = await passphraseStore();
  writeKeyJson(bad, 'not json');
  assert.equal(access(bad, 'linux').needsPassphrase(), false);
});

test('forgetLock: after three wrong passphrases or a cancel, the next read asks again', { timeout: 30000 }, async () => {
  const env = await passphraseStore();
  for (const first of [['wrong', 'wrong', 'wrong'], [null], ['wrong', null]]) {
    const terminal = fakeTerminal([...first, 'pw']);
    const vault = access(env, 'linux', terminal);
    assert.deepEqual(await vault.read('secret', NAME), { error: LOCKED });
    assert.equal(vault.needsPassphrase(), false);
    vault.forgetLock();
    assert.equal(vault.needsPassphrase(), true);
    assert.deepEqual(await vault.read('secret', NAME), { value: 'v1', written: NOW.toISOString() });
    assert.equal(terminal.asked.length, first.length + 1);
    vault.forgetLock();
    assert.equal(vault.needsPassphrase(), false, 'a held key is never forgotten');
    assert.deepEqual(await vault.read('secret', NAME), { value: 'v1', written: NOW.toISOString() });
    assert.equal(terminal.asked.length, first.length + 1, 'nothing more is asked');
  }
});

test('without forgetLock a failure stays kept, as before', { timeout: 30000 }, async () => {
  const env = await passphraseStore();
  const terminal = fakeTerminal([null]);
  const vault = access(env, 'linux', terminal);
  assert.deepEqual(await vault.read('secret', NAME), { error: LOCKED });
  assert.deepEqual(await vault.read('secret', NAME), { error: LOCKED });
  assert.equal(terminal.asked.length, 1);
});

test('forgetLock never forgets the other failures: no terminal, the keychain, its key, key.json', { timeout: 30000 }, async () => {
  const passphrase = await passphraseStore();
  const darwin = await keychainStore('darwin');
  const linux = await keychainStore('linux');
  const missingKey = await keychainStore('darwin');
  writeItems(missingKey, {});
  const badFile = await passphraseStore();
  writeKeyJson(badFile, 'not json');
  const cases = [
    [passphrase, 'linux', fakeTerminal([], false), LOCKED_NO_TERMINAL],
    [{ ...darwin, DBUS_SESSION_BUS_ADDRESS: BUS }, 'linux', fakeTerminal(), LOCKED_UNREACHABLE],
    [linux, 'darwin', fakeTerminal(), LOCKED_UNREACHABLE],
    [missingKey, 'darwin', fakeTerminal(), LOCKED_NO_KEY],
    [badFile, 'linux', fakeTerminal(), LOCKED_BAD_FILE],
  ];
  for (const [env, platform, terminal, text] of cases) {
    const vault = access(env, platform, terminal);
    assert.deepEqual(await vault.read('secret', NAME), { error: text });
    const ran = logOf(env).length;
    vault.forgetLock();
    assert.deepEqual(await vault.read('secret', NAME), { error: text }, text);
    assert.equal(logOf(env).length, ran, `no keychain program ran again: ${text}`);
    assert.deepEqual(terminal.asked, []);
  }
});

test('forgetLock never drops an unlock that is still running, nor an error of ksproxy', { timeout: 30000 }, async () => {
  const env = await passphraseStore();
  const terminal = fakeTerminal();
  let answer;
  terminal.ask = (prompt) => {
    terminal.asked.push(prompt);
    return new Promise((resolve) => { answer = resolve; });
  };
  const vault = access(env, 'linux', terminal);
  const first = vault.read('secret', NAME);
  await waitFor(() => answer !== undefined, 'the passphrase question');
  vault.forgetLock();
  const second = vault.read('secret', NAME);
  answer({ value: 'pw' });
  assert.deepEqual(await first, { value: 'v1', written: NOW.toISOString() });
  assert.deepEqual(await second, await first);
  assert.equal(terminal.asked.length, 1, 'one question for both reads');

  const odd = fakeTerminal();
  odd.ask = async (prompt) => {
    odd.asked.push(prompt);
    return { value: 42 };
  };
  const broken = access(env, 'linux', odd);
  await assert.rejects(broken.read('secret', NAME), { code: 'ERR_INVALID_ARG_TYPE' });
  assert.equal(broken.needsPassphrase(), false, 'the rejection is kept: a read asks nothing');
  broken.forgetLock();
  await assert.rejects(broken.read('secret', NAME), { code: 'ERR_INVALID_ARG_TYPE' });
  assert.equal(odd.asked.length, 1, 'the rejected promise is kept');
});

test('forgetLock after a cancelled new passphrase: the store is not made, and the next write asks again', { timeout: 30000 }, async () => {
  const env = setup();
  const terminal = fakeTerminal([null, 'pw', 'pw']);
  const vault = access(env, 'linux', terminal);
  assert.deepEqual(await vault.write('secret', NAME, 'v1'), { error: LOCKED });
  assert.equal(fs.existsSync(keyFile(env)), false);
  assert.equal(vault.needsPassphrase(), false, 'no key.json');
  vault.forgetLock();
  assert.deepEqual(await vault.write('secret', NAME, 'v1'), { ok: true });
  assert.deepEqual(terminal.asked, [ASK_NEW_PASSPHRASE, ASK_NEW_PASSPHRASE, ASK_AGAIN]);
});

test('forgetLock on an object never used does nothing, and needsPassphrase reads no item and no secret', { timeout: 30000 }, async () => {
  const env = await passphraseStore(VALUE);
  const terminal = fakeTerminal(['pw']);
  const vault = access(env, 'linux', terminal);
  vault.forgetLock();
  assert.equal(vault.needsPassphrase(), true);
  assert.deepEqual(terminal.asked, []);
  assert.deepEqual(await vault.read('secret', NAME), { value: VALUE, written: NOW.toISOString() });
});

// The real terminal of a process on fake streams: an input that is a TTY, the output text, and the SIGINTs emitted.
function streams() {
  const input = new EventEmitter();
  input.isTTY = true;
  input.rawCalls = [];
  input.setRawMode = (on) => { input.rawCalls.push(on); };
  input.resume = () => {};
  input.pause = () => {};
  const output = { text: '', write(text) { this.text += text; return true; } };
  const signals = new EventEmitter();
  signals.seen = [];
  signals.on('SIGINT', () => signals.seen.push('SIGINT'));
  return { input, output, signals };
}
// Types text once a question listens.
async function typeWhenAsked(f, text) {
  await waitFor(() => f.input.listenerCount('data') > 0, 'a question that listens');
  f.input.emit('data', text);
}

test('a passphrase question inside ctrlCCancels: Ctrl-C gives the store is locked without SIGINT, and forgetLock asks again', { timeout: 30000 }, async () => {
  const env = await passphraseStore(VALUE);
  const f = streams();
  const terminal = makeTerminal(f);
  const vault = access(env, 'linux', terminal);
  const cancelled = terminal.ctrlCCancels(() => vault.read('secret', NAME));
  await typeWhenAsked(f, 'p\u0003');
  assert.deepEqual(await cancelled, { error: LOCKED });
  assert.deepEqual(f.signals.seen, []);
  assert.deepEqual(f.input.rawCalls, [true, false]);
  vault.forgetLock();
  assert.equal(vault.needsPassphrase(), true);
  const unlocked = terminal.ctrlCCancels(() => vault.read('secret', NAME));
  await typeWhenAsked(f, 'pw\r');
  assert.deepEqual(await unlocked, { value: VALUE, written: NOW.toISOString() });
  assert.equal(f.output.text, `${ASK_PASSPHRASE}\n${ASK_PASSPHRASE}\n`);
  assert.equal(f.output.text.includes('pw'), false);
  assert.equal(f.output.text.includes(VALUE), false);
});

test('a passphrase question inside ctrlCCancels ends at once when its stop fires', { timeout: 30000 }, async () => {
  const env = await passphraseStore();
  const f = streams();
  const terminal = makeTerminal(f);
  const vault = access(env, 'linux', terminal);
  const stop = new AbortController();
  const started = Date.now();
  const pending = terminal.ctrlCCancels(() => vault.read('secret', NAME), { stop: stop.signal });
  await typeWhenAsked(f, 'p');
  stop.abort();
  assert.deepEqual(await pending, { error: LOCKED });
  assert.ok(Date.now() - started < 10000);
  assert.equal(f.input.listenerCount('data'), 0, 'nothing more is read');
  assert.deepEqual(f.signals.seen, []);
  assert.deepEqual(f.input.rawCalls, [true, false]);
});

test('a passphrase question outside ctrlCCancels: Ctrl-C stops the process as before', { timeout: 30000 }, async () => {
  const env = await passphraseStore();
  const f = streams();
  const vault = access(env, 'linux', makeTerminal(f));
  const pending = vault.read('secret', NAME);
  await typeWhenAsked(f, '\u0003');
  assert.deepEqual(await pending, { error: LOCKED });
  assert.deepEqual(f.signals.seen, ['SIGINT']);
});

// The tries of one unlock are one block of hidden questions: raw mode stays on between them.

test('unlock: wrong then right keeps raw mode on between the tries, and the lender is told once', { timeout: 30000 }, async () => {
  const env = await passphraseStore(VALUE);
  const f = streams();
  const terminal = makeTerminal(f);
  const calls = [];
  terminal.lendInput({ stop() { calls.push('stop'); }, again() { calls.push('again'); } });
  const vault = access(env, 'linux', terminal);
  const pending = vault.read('secret', NAME);
  await typeWhenAsked(f, 'wrong\r');
  await waitFor(() => f.output.text.split(ASK_PASSPHRASE).length === 3, 'the second question');
  f.input.emit('data', 'pw\r');
  assert.deepEqual(await pending, { value: VALUE, written: NOW.toISOString() });
  assert.deepEqual(f.input.rawCalls, [true, false]);
  assert.deepEqual(calls, ['stop', 'again']);
  assert.equal(f.output.text, `${ASK_PASSPHRASE}\n${WRONG_PASSPHRASE}\n${ASK_PASSPHRASE}\n`);
});

for (const inScope of [false, true]) {
  test(`unlock: text typed between two tries is the next try, never echoed, and a Ctrl-C there ${inScope ? 'cancels quietly inside ctrlCCancels' : 'stops the process outside'}`, { timeout: 10000 }, async () => {
    const env = await passphraseStore(VALUE);
    const f = streams();
    const terminal = makeTerminal(f);
    const typedAhead = [];
    const note = terminal.note;
    terminal.note = (text) => {
      // Typed after the key was computed and before the next prompt.
      typedAhead.push(f.input.rawCalls.at(-1));
      f.input.emit('data', typedAhead.length === 1 ? 'pw\r' : '\u0003');
      note(text);
    };
    const run = (fn) => (inScope ? terminal.ctrlCCancels(fn) : fn());
    const vault = access(env, 'linux', terminal);
    const right = run(() => vault.read('secret', NAME));
    await typeWhenAsked(f, 'wrong\r');
    assert.deepEqual(await right, { value: VALUE, written: NOW.toISOString() });
    assert.deepEqual(typedAhead, [true], 'raw mode was on: nothing typed was echoed');
    assert.equal(f.output.text.includes('pw'), false);

    const second = access(env, 'linux', terminal);
    const cancelled = run(() => second.read('secret', NAME));
    await typeWhenAsked(f, 'wrong\r');
    assert.deepEqual(await cancelled, { error: LOCKED });
    assert.deepEqual(f.signals.seen, inScope ? [] : ['SIGINT']);
    assert.deepEqual(f.input.rawCalls, [true, false, true, false]);
    assert.equal(f.input.listenerCount('data'), 0);
  });
}

test('making a store: its questions are one block, raw mode on once', { timeout: 30000 }, async () => {
  const env = setup();
  const f = streams();
  const vault = access(env, 'linux', makeTerminal(f));
  const pending = vault.write('secret', NAME, VALUE);
  await typeWhenAsked(f, 'pw\r');
  await waitFor(() => f.output.text.includes(ASK_AGAIN), 'the second question');
  f.input.emit('data', 'pw\r');
  assert.deepEqual(await pending, { ok: true });
  assert.deepEqual(f.input.rawCalls, [true, false]);
  assert.equal(f.output.text, `${ASK_NEW_PASSPHRASE}\n${ASK_AGAIN}\n`);
});

test('namesIfOpen: no store gives [], and it never asks, calls a program or makes the store', () => {
  const env = setup();
  const terminal = fakeTerminal();
  const vault = access(env, 'linux', terminal);
  assert.deepEqual(vault.namesIfOpen(), []);
  assert.equal(vault.exists(), false);
  assert.deepEqual(terminal.asked, []);
  assert.deepEqual(logOf(env), []);
});

test('namesIfOpen: a locked store, one not opened yet and a key that failed give null, and ask nothing', async () => {
  const env = await passphraseStore();
  // Not used yet by this object: no key is held.
  const terminal = fakeTerminal();
  const vault = access(env, 'linux', terminal);
  assert.equal(vault.namesIfOpen(), null);
  assert.deepEqual(terminal.asked, []);
  // No terminal: the store is locked.
  const locked = access(env, 'linux', fakeTerminal([], false));
  assert.deepEqual(await locked.read('secret', NAME), { error: LOCKED_NO_TERMINAL });
  assert.equal(locked.namesIfOpen(), null);
  // A cancelled question.
  const cancelled = access(env, 'linux', fakeTerminal([null]));
  assert.deepEqual(await cancelled.read('secret', NAME), { error: LOCKED });
  assert.equal(cancelled.namesIfOpen(), null);
});

test('namesIfOpen: once the key is held, only the secrets, as name and written, sorted, with no value or other type', async () => {
  const env = setup({ DBUS_SESSION_BUS_ADDRESS: BUS });
  const vault = access(env, 'linux');
  const MARK = 'MARKER-store-value-77';
  assert.deepEqual(await vault.write('secret', 'ZED_TOKEN', MARK), { ok: true });
  assert.deepEqual(await vault.write('secret', NAME, MARK), { ok: true });
  assert.deepEqual(await vault.write('login', 'shop/jira', { token: MARK }), { ok: true });
  assert.deepEqual(vault.namesIfOpen(), [
    { name: NAME, since: NOW.toISOString() },
    { name: 'ZED_TOKEN', since: NOW.toISOString() },
  ]);
  assert.equal(JSON.stringify(vault.namesIfOpen()).includes(MARK), false);
  assert.equal(JSON.stringify(vault.namesIfOpen()).includes('shop/jira'), false);
});

test('namesIfOpen: an unreadable folder gives null', async () => {
  const env = setup({ DBUS_SESSION_BUS_ADDRESS: BUS });
  const vault = access(env, 'linux');
  assert.deepEqual(await vault.write('secret', NAME, 'v1'), { ok: true });
  const dir = path.join(env[STATE_KEY], 'vault');
  fs.rmSync(dir, { recursive: true });
  fs.writeFileSync(dir, 'x');
  // A file where the folder was: the folder cannot be listed, whatever the key.
  assert.equal(vault.namesIfOpen(), null);
});
