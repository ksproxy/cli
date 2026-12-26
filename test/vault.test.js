import test from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { rootStateDir, vaultDir, withProject } from '../src/inventory/paths.js';
import {
  VaultError, itemFile, listItems, readItem, removeItem, seal, unseal, writeItem,
} from '../src/secrets/vault.js';
import { tempDir } from './temp.js';

const STATE_KEY = ['KSPROXY', 'STATE', 'DIR'].join('_');
const NOW = new Date('2026-12-04T10:00:00Z');
const LATER = new Date('2026-12-05T11:30:00Z');
const MIB = 1024 * 1024;

const newKey = () => crypto.randomBytes(32);
// A store folder that does not exist yet, in a folder of its own.
const storeDir = () => path.join(tempDir('ksp-vault-'), 'vault');
const cloudflare = { type: 'secret', name: 'CLOUDFLARE_API_TOKEN', value: 's3cret-value-1' };
const jira = { type: 'secret', name: 'JIRA_TOKEN', value: 's3cret-value-2' };

const fileOf = (dir, key, item) => path.join(dir, itemFile(key, item.type, item.name));
const readJson = (file) => JSON.parse(fs.readFileSync(file, 'utf8'));
const writeJson = (file, value) => fs.writeFileSync(file, JSON.stringify(value));
// Every file under dir, as bytes, with its path.
function allFiles(dir) {
  return fs.readdirSync(dir, { recursive: true, withFileTypes: true }).filter((e) => e.isFile())
    .map((e) => path.join(e.parentPath, e.name));
}
// The base64 text with one bit of its first byte changed.
const flipBit = (text) => {
  const bytes = Buffer.from(text, 'base64');
  bytes[0] ^= 1;
  return bytes.toString('base64');
};

test('vaultDir is the folder vault of the root state folder, for every project', () => {
  const env = { [STATE_KEY]: '/st' };
  assert.equal(vaultDir(env), '/st/vault');
  assert.equal(vaultDir(withProject(env, 'shop')), '/st/vault');
  assert.equal(vaultDir({}), path.join(rootStateDir({}), 'vault'));
});

test('a round trip: write, read, replace, another name, remove', () => {
  const dir = storeDir();
  const key = newKey();
  writeItem(dir, key, cloudflare, NOW);
  assert.deepEqual(readItem(dir, key, 'secret', 'CLOUDFLARE_API_TOKEN'),
    { type: 'secret', name: 'CLOUDFLARE_API_TOKEN', value: 's3cret-value-1', written: '2026-12-04T10:00:00.000Z' });
  writeItem(dir, key, { ...cloudflare, value: 's3cret-value-3' }, LATER);
  assert.deepEqual(readItem(dir, key, 'secret', 'CLOUDFLARE_API_TOKEN'),
    { type: 'secret', name: 'CLOUDFLARE_API_TOKEN', value: 's3cret-value-3', written: '2026-12-05T11:30:00.000Z' });
  assert.equal(fs.readdirSync(dir).length, 1, 'the second write replaced the file and left no temporary file');
  assert.equal(readItem(dir, key, 'secret', 'JIRA_TOKEN'), null);
  assert.equal(readItem(dir, key, 'login', 'CLOUDFLARE_API_TOKEN'), null, 'the type is part of the file name');
  assert.equal(removeItem(dir, key, 'secret', 'CLOUDFLARE_API_TOKEN'), true);
  assert.equal(removeItem(dir, key, 'secret', 'CLOUDFLARE_API_TOKEN'), false);
  assert.equal(readItem(dir, key, 'secret', 'CLOUDFLARE_API_TOKEN'), null);
  assert.deepEqual(fs.readdirSync(dir), []);
});

test('a value is any JSON value: a login keeps its object', () => {
  const dir = storeDir();
  const key = newKey();
  const login = { type: 'login', name: 'shop/jira', value: { url: 'https://web1.example.com/mcp', n: [1, 2] } };
  writeItem(dir, key, login, NOW);
  assert.deepEqual(readItem(dir, key, 'login', 'shop/jira'), { ...login, written: '2026-12-04T10:00:00.000Z' });
});

test('no value or name in the clear on disk', () => {
  const dir = storeDir();
  const key = newKey();
  writeItem(dir, key, cloudflare, NOW);
  writeItem(dir, key, jira, NOW);
  writeItem(dir, key, { ...cloudflare, value: 's3cret-value-1' }, LATER);
  const files = allFiles(path.dirname(dir));
  assert.equal(files.length, 2);
  for (const file of files) {
    const bytes = fs.readFileSync(file);
    for (const text of ['s3cret-value-1', 's3cret-value-2', 'CLOUDFLARE_API_TOKEN', 'JIRA_TOKEN', key.toString('base64'), key.toString('hex')]) {
      assert.equal(bytes.includes(text), false, 'a value, a name or the key is in a file in the clear');
    }
    assert.match(path.basename(file), /^[0-9a-f]{64}\.json$/);
    assert.equal(fs.statSync(file).mode & 0o777, 0o600);
  }
  assert.equal(fs.statSync(dir).mode & 0o777, 0o700);
  assert.equal(fs.statSync(path.dirname(dir)).mode & 0o777, 0o700, 'the root state folder is made private too');
});

test('the file name is the HMAC of type and name, with a key derived from the store key', () => {
  const key = newKey();
  const nameKey = crypto.createHmac('sha256', key).update('ksproxy vault names').digest();
  const expected = crypto.createHmac('sha256', nameKey).update('secret\nCLOUDFLARE_API_TOKEN').digest('hex');
  assert.equal(itemFile(key, 'secret', 'CLOUDFLARE_API_TOKEN'), `${expected}.json`);
  assert.notEqual(itemFile(key, 'login', 'CLOUDFLARE_API_TOKEN'), itemFile(key, 'secret', 'CLOUDFLARE_API_TOKEN'));
  assert.notEqual(itemFile(newKey(), 'secret', 'CLOUDFLARE_API_TOKEN'), itemFile(key, 'secret', 'CLOUDFLARE_API_TOKEN'));
});

test('a file holds exactly format, file, nonce, data and tag, and every write has a fresh nonce', () => {
  const dir = storeDir();
  const key = newKey();
  const file = fileOf(dir, key, cloudflare);
  writeItem(dir, key, cloudflare, NOW);
  const first = readJson(file);
  writeItem(dir, key, cloudflare, NOW);
  const second = readJson(file);
  for (const sealed of [first, second]) {
    assert.deepEqual(Object.keys(sealed).sort(), ['data', 'file', 'format', 'nonce', 'tag']);
    assert.equal(sealed.format, 1);
    assert.equal(sealed.file, 'item');
    assert.equal(Buffer.from(sealed.nonce, 'base64').length, 12);
    assert.equal(Buffer.from(sealed.tag, 'base64').length, 16);
  }
  assert.notEqual(first.nonce, second.nonce);
  assert.notEqual(first.data, second.data);
});

test('seal and unseal: the header is authenticated and every problem is a VaultError', () => {
  const key = newKey();
  const plain = Buffer.from('a check text');
  for (const file of ['item', 'key', 'check']) {
    const sealed = seal(key, file, plain);
    assert.deepEqual(Object.keys(sealed), ['format', 'file', 'nonce', 'data', 'tag']);
    assert.equal(sealed.file, file);
    assert.deepEqual(unseal(key, sealed), plain);
  }
  assert.deepEqual(unseal(key, seal(key, 'check', Buffer.alloc(0))), Buffer.alloc(0), 'an empty text');
  assert.throws(() => seal(key, 'other', plain), VaultError);
  const good = seal(key, 'key', plain);
  const bad = [
    null, 'text', [good], 7,
    { ...good, format: 2 }, { ...good, format: '1' },
    { ...good, file: 'check' }, { ...good, file: 'other' },
    { ...good, nonce: 12 }, { ...good, nonce: 'not base64!' }, { ...good, nonce: 'abc' },
    { ...good, nonce: crypto.randomBytes(16).toString('base64') }, { ...good, nonce: flipBit(good.nonce) },
    { ...good, data: undefined }, { ...good, data: flipBit(good.data) },
    { ...good, tag: null }, { ...good, tag: good.tag.slice(0, 12) }, { ...good, tag: flipBit(good.tag) },
  ];
  for (const sealed of bad) assert.throws(() => unseal(key, sealed), VaultError, JSON.stringify(sealed));
  assert.throws(() => unseal(newKey(), good), VaultError, 'another key');
  assert.throws(() => unseal(Buffer.alloc(16), good), VaultError, 'a key of the wrong length');
  const err = (() => { try { unseal(newKey(), good); } catch (e) { return e; } })();
  assert.ok(err instanceof Error);
  assert.equal(err.name, 'VaultError');
  assert.equal(err.message.includes(plain.toString()), false);
});

// Each case changes the file of CLOUDFLARE_API_TOKEN; readItem throws a VaultError and listItems names the file.
const TAMPERS = {
  'one bit of data': (file) => { const s = readJson(file); writeJson(file, { ...s, data: flipBit(s.data) }); },
  'the tag': (file) => { const s = readJson(file); writeJson(file, { ...s, tag: flipBit(s.tag) }); },
  'file changed to key': (file) => { const s = readJson(file); writeJson(file, { ...s, file: 'key' }); },
  'format changed to 2': (file) => { const s = readJson(file); writeJson(file, { ...s, format: 2 }); },
  'not JSON': (file) => fs.writeFileSync(file, 'not JSON'),
  'larger than 1 MiB': (file) => { const text = fs.readFileSync(file, 'utf8'); fs.writeFileSync(file, text + ' '.repeat(MIB + 1 - text.length)); },
  'another key': (file, dir) => {
    const other = newKey();
    writeItem(dir, other, cloudflare, NOW);
    fs.renameSync(fileOf(dir, other, cloudflare), file);
  },
  'the file of JIRA_TOKEN copied over it': (file, dir, key) => fs.copyFileSync(fileOf(dir, key, jira), file),
  'a sealed key file in its place': (file, dir, key) => writeJson(file, seal(key, 'key', Buffer.from(JSON.stringify({ ...cloudflare, written: 'x' })))),
  'a folder in its place': (file) => { fs.rmSync(file); fs.mkdirSync(file); },
  'a link to itself in its place': (file) => { fs.rmSync(file); fs.symlinkSync(path.basename(file), file); },
};
// Sealed texts that are not an entry of the store.
const INNER = {
  'sealed text not JSON': 'not JSON',
  'sealed JSON null': 'null',
  'sealed JSON array': '[]',
  'no value': JSON.stringify({ type: 'secret', name: 'CLOUDFLARE_API_TOKEN', written: 'x' }),
  'type not a string': JSON.stringify({ type: 1, name: 'CLOUDFLARE_API_TOKEN', value: 'v', written: 'x' }),
  'name not a string': JSON.stringify({ type: 'secret', name: null, value: 'v', written: 'x' }),
  'written not a string': JSON.stringify({ type: 'secret', name: 'CLOUDFLARE_API_TOKEN', value: 'v', written: 5 }),
  'another name inside': JSON.stringify({ type: 'secret', name: 'JIRA_TOKEN', value: 'v', written: 'x' }),
  'another type inside': JSON.stringify({ type: 'login', name: 'CLOUDFLARE_API_TOKEN', value: 'v', written: 'x' }),
};
for (const [what, text] of Object.entries(INNER)) {
  TAMPERS[what] = (file, dir, key) => writeJson(file, seal(key, 'item', Buffer.from(text)));
}

for (const [what, tamper] of Object.entries(TAMPERS)) {
  test(`a damaged file: ${what}`, () => {
    const dir = storeDir();
    const key = newKey();
    writeItem(dir, key, cloudflare, NOW);
    writeItem(dir, key, jira, NOW);
    const file = fileOf(dir, key, cloudflare);
    tamper(file, dir, key);
    assert.throws(() => readItem(dir, key, 'secret', 'CLOUDFLARE_API_TOKEN'), (err) => {
      assert.ok(err instanceof VaultError);
      for (const text of ['s3cret', 'CLOUDFLARE', 'JIRA', dir]) assert.equal(err.message.includes(text), false);
      return true;
    });
    assert.deepEqual(listItems(dir, key), {
      items: [{ ...jira, written: '2026-12-04T10:00:00.000Z' }],
      damaged: [path.basename(file)],
    });
  });
}

test('a file of exactly 1 MiB is still read', () => {
  const dir = storeDir();
  const key = newKey();
  writeItem(dir, key, cloudflare, NOW);
  const file = fileOf(dir, key, cloudflare);
  const text = fs.readFileSync(file, 'utf8');
  fs.writeFileSync(file, text + ' '.repeat(MIB - text.length));
  assert.equal(readItem(dir, key, 'secret', 'CLOUDFLARE_API_TOKEN').value, 's3cret-value-1');
});

test('listItems sorts by type then name and ignores every other file', () => {
  const dir = storeDir();
  const key = newKey();
  writeItem(dir, key, jira, NOW);
  writeItem(dir, key, cloudflare, NOW);
  writeItem(dir, key, { type: 'login', name: 'shop/jira', value: { url: 'https://web1.example.com/mcp' } }, LATER);
  writeItem(dir, key, { type: 'secret', name: 'JIRA_TOKEN_2', value: 'x' }, NOW);
  const name = itemFile(key, 'secret', 'CLOUDFLARE_API_TOKEN');
  fs.writeFileSync(path.join(dir, 'key.json'), 'not an item');
  fs.writeFileSync(path.join(dir, `${name}.123.0a1b2c3d4e5f.tmp`), 'a temporary file of writeFileAtomic');
  fs.writeFileSync(path.join(dir, 'notes.txt'), 'other');
  fs.writeFileSync(path.join(dir, `${'A'.repeat(64)}.json`), 'upper case');
  fs.writeFileSync(path.join(dir, `a${name}`), 'too long');
  const listed = listItems(dir, key);
  assert.deepEqual(listed.damaged, []);
  assert.deepEqual(listed.items.map((i) => `${i.type} ${i.name}`),
    ['login shop/jira', 'secret CLOUDFLARE_API_TOKEN', 'secret JIRA_TOKEN', 'secret JIRA_TOKEN_2']);
  assert.deepEqual(listed.items[0], {
    type: 'login', name: 'shop/jira', value: { url: 'https://web1.example.com/mcp' }, written: '2026-12-05T11:30:00.000Z',
  });
});

test('a link to nothing in place of a file counts as no file', () => {
  const dir = storeDir();
  const key = newKey();
  writeItem(dir, key, jira, NOW);
  fs.symlinkSync('nothing-here', fileOf(dir, key, cloudflare));
  assert.equal(readItem(dir, key, 'secret', 'CLOUDFLARE_API_TOKEN'), null);
  assert.deepEqual(listItems(dir, key), { items: [{ ...jira, written: '2026-12-04T10:00:00.000Z' }], damaged: [] });
  assert.equal(removeItem(dir, key, 'secret', 'CLOUDFLARE_API_TOKEN'), true, 'the link itself is removed');
  assert.equal(fs.lstatSync(fileOf(dir, key, cloudflare), { throwIfNoEntry: false }), undefined);
});

test('listItems of a missing folder is empty and makes nothing; a file in place of the folder throws', () => {
  const dir = storeDir();
  assert.deepEqual(listItems(dir, newKey()), { items: [], damaged: [] });
  assert.equal(fs.existsSync(dir), false);
  assert.equal(readItem(dir, newKey(), 'secret', 'JIRA_TOKEN'), null);
  assert.equal(removeItem(dir, newKey(), 'secret', 'JIRA_TOKEN'), false);
  assert.equal(fs.existsSync(dir), false);
  fs.writeFileSync(dir, 'a file');
  assert.throws(() => listItems(dir, newKey()), { code: 'ENOTDIR' });
});

// Fix round 1 of the review.

const isVaultError = (text) => (err) => {
  assert.ok(err instanceof VaultError, String(err));
  assert.equal(err.message, text);
  return true;
};
const KEY_TEXT = 'the key of the store is not 32 bytes';
const TYPE_TEXT = 'an unknown type of entry';
const NOT_REGULAR_TEXT = 'the file is not a regular file';
const NOT_ENTRY_TEXT = 'the file is not an entry of the store';

test('a file is bound to exactly the type and name asked for', () => {
  const dir = storeDir();
  const key = newKey();
  // An entry whose type and name join into the same HMAC input as another pair, written straight to that file.
  const file = path.join(dir, itemFile(key, 'secret', 'x\nJIRA_TOKEN'));
  writeItem(dir, key, jira, NOW);
  writeJson(file, seal(key, 'item', Buffer.from(JSON.stringify({ type: 'secret\nx', name: 'JIRA_TOKEN', value: 'v', written: 'x' }))));
  assert.throws(() => readItem(dir, key, 'secret', 'x\nJIRA_TOKEN'), isVaultError('the file is not an entry of the store'));
  assert.deepEqual(listItems(dir, key), { items: [{ ...jira, written: '2026-12-04T10:00:00.000Z' }], damaged: [path.basename(file)] });
});

test('the reviewer probe: a type with a line end does not answer for another pair', () => {
  const dir = storeDir();
  const key = newKey();
  assert.throws(() => writeItem(dir, key, { type: 'a\nb', name: 'c', value: 'v' }, NOW), isVaultError(TYPE_TEXT));
  assert.equal(fs.existsSync(dir), false, 'nothing is written');
  // The same file made by hand is not read for a, b and c, and a is no type.
  const file = path.join(dir, itemFile(key, 'secret', 'b\nc'));
  fs.mkdirSync(dir, { recursive: true });
  writeJson(file, seal(key, 'item', Buffer.from(JSON.stringify({ type: 'secret\nb', name: 'c', value: 'v', written: 'x' }))));
  assert.throws(() => readItem(dir, key, 'secret', 'b\nc'), isVaultError('the file is not an entry of the store'));
  assert.throws(() => readItem(dir, key, 'a', 'b\nc'), isVaultError(TYPE_TEXT));
});

test('a type other than secret or login is refused, and listed as damaged', () => {
  const dir = storeDir();
  const key = newKey();
  for (const type of ['other', '', undefined, 'Secret']) {
    assert.throws(() => writeItem(dir, key, { type, name: 'JIRA_TOKEN', value: 'v' }, NOW), isVaultError(TYPE_TEXT));
    assert.throws(() => readItem(dir, key, type, 'JIRA_TOKEN'), isVaultError(TYPE_TEXT));
    assert.throws(() => removeItem(dir, key, type, 'JIRA_TOKEN'), isVaultError(TYPE_TEXT));
    assert.throws(() => itemFile(key, type, 'JIRA_TOKEN'), isVaultError(TYPE_TEXT));
  }
  fs.mkdirSync(dir, { recursive: true });
  // Made by hand: an entry of the type other, at the file name the HMAC gives it.
  const nameKey = crypto.createHmac('sha256', key).update('ksproxy vault names').digest();
  const fileName = `${crypto.createHmac('sha256', nameKey).update('other\nJIRA_TOKEN').digest('hex')}.json`;
  writeJson(path.join(dir, fileName), seal(key, 'item', Buffer.from(JSON.stringify({ type: 'other', name: 'JIRA_TOKEN', value: 'v', written: 'x' }))));
  assert.deepEqual(listItems(dir, key), { items: [], damaged: [fileName] });
});

test('every function that takes the key refuses one that is not a Buffer of 32 bytes', () => {
  const dir = storeDir();
  const good = seal(newKey(), 'item', Buffer.from('x'));
  const bad = [Buffer.alloc(16), Buffer.alloc(31), Buffer.alloc(33), 'k'.repeat(32), undefined];
  for (const key of bad) {
    const calls = {
      seal: () => seal(key, 'item', Buffer.from('x')),
      unseal: () => unseal(key, good),
      itemFile: () => itemFile(key, 'secret', 'JIRA_TOKEN'),
      writeItem: () => writeItem(dir, key, jira, NOW),
      readItem: () => readItem(dir, key, 'secret', 'JIRA_TOKEN'),
      removeItem: () => removeItem(dir, key, 'secret', 'JIRA_TOKEN'),
      listItems: () => listItems(dir, key),
    };
    for (const [name, call] of Object.entries(calls)) assert.throws(call, isVaultError(KEY_TEXT), `${name} of ${String(key?.length)}`);
  }
  assert.equal(fs.existsSync(dir), false);
});

test('a folder at the file name of an item: write and remove give a VaultError without a path, and leave no temporary file', () => {
  const dir = storeDir();
  const key = newKey();
  writeItem(dir, key, jira, NOW);
  const file = fileOf(dir, key, cloudflare);
  fs.mkdirSync(file);
  for (const call of [() => writeItem(dir, key, cloudflare, NOW), () => removeItem(dir, key, 'secret', 'CLOUDFLARE_API_TOKEN')]) {
    assert.throws(call, (err) => {
      isVaultError(NOT_REGULAR_TEXT)(err);
      assert.equal(err.message.includes(dir), false);
      return true;
    });
  }
  assert.deepEqual(fs.readdirSync(dir).sort(), [path.basename(file), path.basename(fileOf(dir, key, jira))].sort());
  assert.equal(fs.statSync(file).isDirectory(), true, 'the folder is left as it was');
});

test('a named pipe at the file name of an item: write and remove give a VaultError at once and leave it as it was', () => {
  const dir = storeDir();
  const key = newKey();
  writeItem(dir, key, jira, NOW);
  const file = fileOf(dir, key, cloudflare);
  execFileSync('mkfifo', [file]);
  assert.throws(() => writeItem(dir, key, cloudflare, NOW), isVaultError(NOT_REGULAR_TEXT));
  assert.throws(() => removeItem(dir, key, 'secret', 'CLOUDFLARE_API_TOKEN'), isVaultError(NOT_REGULAR_TEXT));
  assert.equal(fs.lstatSync(file).isFIFO(), true, 'the pipe is left as it was');
  assert.deepEqual(listItems(dir, key), { items: [{ ...jira, written: NOW.toISOString() }], damaged: [path.basename(file)] });
});

test('a name that is not a text is refused with a VaultError, never a TypeError, and nothing is written', () => {
  const dir = storeDir();
  const key = newKey();
  for (const name of [Symbol('JIRA_TOKEN'), 5, null, undefined, { toString: () => 'JIRA_TOKEN' }]) {
    assert.throws(() => writeItem(dir, key, { type: 'secret', name, value: 'v' }, NOW), isVaultError(NOT_ENTRY_TEXT));
    assert.throws(() => itemFile(key, 'secret', name), isVaultError(NOT_ENTRY_TEXT));
  }
  assert.equal(fs.existsSync(dir), false);
});

// A made-up name with its number padded to six digits, so that the names sort as their numbers do: SHOP_KEY_000009
// before SHOP_KEY_000010.
const shopKey = (i) => `SHOP_KEY_${String(i).padStart(6, '0')}`;

// Two entries in one folder, whose file names sort in the order of want, true (the same as the entries) or false (the
// opposite): the first such pair from made-up names, for this key. The name of the first always sorts before the name
// of the second.
function pairIn(key, types, want) {
  for (let i = 0; ; i += 1) {
    const one = { type: types[0], name: shopKey(i), value: 'v1' };
    const two = { type: types[1], name: shopKey(i + 1), value: 'v2' };
    assert.ok(one.name < two.name, `${one.name} before ${two.name}`);
    if ((itemFile(key, one.type, one.name) < itemFile(key, two.type, two.name)) === want) return [one, two];
  }
}

test('listItems sorts two entries whatever order their file names give: by name, and by type first', () => {
  // A list of two entries is compared once; the read order is the order of the file names, which the key decides.
  // So each case is written in both file orders, and the comparison takes both answers in every run, whatever the key.
  const key = newKey();
  for (const types of [['secret', 'secret'], ['secret', 'login']]) {
    for (const want of [true, false]) {
      const dir = storeDir();
      const [one, two] = pairIn(key, types, want);
      writeItem(dir, key, one, NOW);
      writeItem(dir, key, two, NOW);
      // Of two secrets, the name decides: one before two. Of a secret and a login, the type decides: login, two, first.
      const expected = types[1] === 'login' ? [two, one] : [one, two];
      assert.deepEqual(listItems(dir, key), {
        items: expected.map((item) => ({ ...item, written: NOW.toISOString() })), damaged: [],
      }, `${types.join(' and ')}, file names in ${want ? 'the same' : 'the opposite'} order`);
    }
  }
});
