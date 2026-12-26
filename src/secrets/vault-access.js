import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { promisify } from 'node:util';
import { isObject } from '../inventory/checks.js';
import { run } from '../server/exec.js';
import { keychainLoad, keychainProgram, keychainSave } from './keychain.js';
import { ensureDir, rootStateDir, vaultDir } from '../inventory/paths.js';
import {
  UNREADABLE, VaultError, isBase64, itemFile, listItems, readFileOfStore, readItem, removeItem, seal, unseal, writeItem,
} from './vault.js';

// Making and unlocking the store: its key comes from the keychain or from a passphrase, and is made or unlocked at most
// once per vaultAccess. vault/key.json says which way. The passphrase, the key and anything made from them are never
// shown, written in the clear, put in an error text or given to a program as an argument.

export const LOCKED = 'the store is locked';
export const LOCKED_NO_TERMINAL = 'the store is locked: no terminal to ask for the passphrase';
export const LOCKED_UNREACHABLE = 'the store is locked: the keychain cannot be reached here';
export const LOCKED_NO_KEY = 'the store is locked: the keychain does not hold its key';
export const LOCKED_BAD_FILE = 'the store is locked: could not read "vault/key.json"';
export const ASK_PASSPHRASE = 'passphrase of the ksproxy store (hidden): ';
export const WRONG_PASSPHRASE = 'wrong passphrase';
export const ASK_NEW_PASSPHRASE = 'new passphrase for the ksproxy store (hidden): ';
export const ASK_AGAIN = 'the same passphrase again (hidden): ';
export const PASSPHRASES_DIFFER = 'the two passphrases differ';
export const NEEDS_PASSPHRASE = 'the store needs a passphrase';
export const STORE_NOT_MADE = 'the store cannot be made: vault/key.json cannot be written';
export const STORE_NOT_WRITTEN = 'the store cannot be written';
export const STORE_NOT_READ = 'could not read the store';

// The numbers of scrypt for a new store. They are written in key.json, so that they can be raised later.
export const SCRYPT = { N: 2 ** 17, r: 8, p: 1 };

const VERSION = 1;
const KEY_BYTES = 32;
const SALT_BYTES = 16;
const ACCOUNT_BYTES = 8;
// The tries of a passphrase, and the rounds of the two questions when the store is made.
const TRIES = 3;
const ACCOUNT_RE = /^store-[0-9a-f]{16}$/;
const PROGRAMS = ['security', 'secret-tool'];
const scryptAsync = promisify(crypto.scrypt);

const inRange = (n, low, high) => Number.isInteger(n) && n >= low && n <= high;

// True when sealed has the shape that seal gives, for the kind file.
const isSealed = (sealed, file) => isObject(sealed) && sealed.format === 1 && sealed.file === file
  && ['nonce', 'data', 'tag'].every((part) => typeof sealed[part] === 'string');

// True for the numbers of scrypt that a key.json may hold: N a power of two from 2^10 to 2^18, r 1 to 8, p 1 to 2,
// and a salt of 16 bytes in base64. The upper limits keep one try of a passphrase to about two seconds and 256 MiB, so
// that a key.json written by someone else cannot make start wait or run out of memory.
const isScrypt = (s) => isObject(s) && inRange(s.N, 2 ** 10, 2 ** 18) && (s.N & (s.N - 1)) === 0 && inRange(s.r, 1, 8)
  && inRange(s.p, 1, 2) && isBase64(s.salt) && Buffer.from(s.salt, 'base64').length === SALT_BYTES;

// True for a key.json that this version can unlock: a keychain record or a passphrase record.
function isRecord(record) {
  if (!isObject(record) || record.version !== VERSION) return false;
  if (record.unlock === 'keychain') {
    return PROGRAMS.includes(record.program) && ACCOUNT_RE.test(record.account) && isSealed(record.check, 'check');
  }
  return record.unlock === 'passphrase' && isScrypt(record.scrypt) && isSealed(record.key, 'key');
}

// The key that scrypt derives from the passphrase, salt and numbers. maxmem leaves room above what N, r and p take.
const derive = (passphrase, { N, r, p }, salt) => scryptAsync(passphrase, salt, KEY_BYTES, {
  N, r, p, maxmem: 128 * N * r * p + 1024 * 1024,
});

// An error of the file system as the fixed text given, which holds no path and no code. Any other error, such as a
// TypeError of ksproxy's own code, is thrown on: Node gives an error of the file system a code such as ENOENT, or one
// that starts with ERR_FS_, such as ERR_FS_EISDIR, and its other own errors a code that starts with ERR_.
function fileSystemError(err, text) {
  const code = err?.code;
  if (typeof code === 'string' && (!code.startsWith('ERR_') || code.startsWith('ERR_FS_'))) return { error: text };
  throw err;
}

// The error of a write or a remove as a fixed text, which holds no value, name, path or code: the text of a
// VaultError, else STORE_NOT_WRITTEN for an error of the file system. Any other error is thrown on.
function storeError(err) {
  return err instanceof VaultError ? { error: err.message } : fileSystemError(err, STORE_NOT_WRITTEN);
}

// What a failing ask or note of the terminal throws inside askSafely, so that it is told apart from an error of ksproxy.
const TERMINAL_FAILED = Symbol('the terminal failed');

export function vaultAccess({
  env, terminal, platform = process.platform, runner = run, now = () => new Date(), scrypt = SCRYPT,
}) {
  const dir = vaultDir(env);
  const keyPath = path.join(dir, 'key.json');
  // One promise for the key or the error, given to every caller and kept for the life of this object, or until
  // forgetLock drops a kept LOCKED. settled is what that promise gave once it ended, { rejected: true } for a rejection
  // of ksproxy's own code, else null.
  let keyPromise = null;
  let settled = null;

  // True when something is at the place of key.json, also when it cannot be looked at.
  function exists() {
    try {
      fs.lstatSync(keyPath);
      return true;
    } catch (err) {
      return err.code !== 'ENOENT';
    }
  }

  // The record of key.json, or null when it is gone, not a regular file, too large, not JSON or not a record.
  function readRecord() {
    try {
      const record = JSON.parse(readFileOfStore(keyPath).toString('utf8'));
      return isRecord(record) ? record : null;
    } catch {
      return null;
    }
  }

  // fn of ask and note, run inside one exclusive use of the terminal, as one block of hidden questions: the terminal
  // keeps raw mode from the first question to the end of fn, so nothing typed while a key is computed is echoed. When
  // the terminal itself fails, its exclusive throws or rejects (also when a stop ended the block), or its ask or note
  // throws or rejects, the store is locked and nothing of the error is shown. An error of fn's own code is thrown on.
  async function askSafely(fn) {
    const ask = async (prompt) => {
      try {
        return await terminal.ask(prompt);
      } catch {
        throw TERMINAL_FAILED;
      }
    };
    const note = (text) => {
      try {
        terminal.note(text);
      } catch {
        throw TERMINAL_FAILED;
      }
    };
    let own = null;
    try {
      return await terminal.exclusive(async () => {
        try {
          return await fn(ask, note);
        } catch (err) {
          if (err !== TERMINAL_FAILED) own = { err };
          throw err;
        }
      }, { hidden: true });
    } catch {
      if (own !== null) throw own.err;
      return { error: LOCKED };
    }
  }

  async function unlockByKeychain(record) {
    if (keychainProgram(env, platform) !== record.program) return { error: LOCKED_UNREACHABLE };
    const loaded = await keychainLoad(record.program, record.account, { env, runner });
    if (loaded.unreachable) return { error: LOCKED_UNREACHABLE };
    if (loaded.missing) return { error: LOCKED_NO_KEY };
    const key = Buffer.from(loaded.text, 'base64');
    try {
      unseal(key, record.check);
      return { key };
    } catch {
      return { error: LOCKED_NO_KEY };
    }
  }

  // Up to three tries of the passphrase, the questions and notes inside one exclusive use of the terminal.
  async function unlockByPassphrase(record) {
    if (!terminal.canAsk) return { error: LOCKED_NO_TERMINAL };
    return askSafely(async (ask, note) => {
      const salt = Buffer.from(record.scrypt.salt, 'base64');
      for (let i = 0; i < TRIES; i += 1) {
        const answer = await ask(ASK_PASSPHRASE);
        if (answer.cancelled) return { error: LOCKED };
        // Only a key that does not unseal is a wrong passphrase: a failing derivation is thrown on.
        const derived = await derive(answer.value, record.scrypt, salt);
        let key;
        try {
          key = unseal(derived, record.key);
        } catch {
          note(WRONG_PASSPHRASE);
          continue;
        }
        return key.length === KEY_BYTES ? { key } : { error: LOCKED_BAD_FILE };
      }
      return { error: LOCKED };
    });
  }

  async function unlock() {
    const record = readRecord();
    if (record === null) return { error: LOCKED_BAD_FILE };
    return record.unlock === 'keychain' ? unlockByKeychain(record) : unlockByPassphrase(record);
  }

  // The new passphrase, typed twice the same, in at most three rounds inside one exclusive use of the terminal.
  async function askNewPassphrase() {
    if (!terminal.canAsk) return { error: LOCKED_NO_TERMINAL };
    return askSafely(async (ask, note) => {
      for (let i = 0; i < TRIES; i += 1) {
        const first = await ask(ASK_NEW_PASSPHRASE);
        if (first.cancelled) return { error: LOCKED };
        if (first.value === '') {
          note(NEEDS_PASSPHRASE);
          continue;
        }
        const second = await ask(ASK_AGAIN);
        if (second.cancelled) return { error: LOCKED };
        if (second.value === first.value) return { passphrase: first.value };
        note(PASSPHRASES_DIFFER);
      }
      return { error: LOCKED };
    });
  }

  // Writes record as key.json, only when there is none: through a temporary file and a hard link, which fails when
  // key.json is already there. made: key.json is this record. lost: another maker was first. failed: the folder, the
  // temporary file or the link could not be made. The temporary file is removed when it was written.
  function publish(record) {
    const tmp = path.join(dir, `key.json.${process.pid}.${crypto.randomBytes(6).toString('hex')}.tmp`);
    // Only an EEXIST of the link means another maker: mkdir gives EEXIST too, for a file at the place of the folder.
    // The temporary file is removed only when it was written, so that the clean-up never throws.
    let outcome = 'failed';
    let written = false;
    try {
      ensureDir(rootStateDir(env));
      ensureDir(dir);
      fs.writeFileSync(tmp, `${JSON.stringify(record)}\n`, { flag: 'wx', mode: 0o600 });
      written = true;
      outcome = 'lost';
      fs.linkSync(tmp, keyPath);
      outcome = 'made';
    } catch (err) {
      if (err.code !== 'EEXIST') outcome = 'failed';
    }
    if (written) fs.rmSync(tmp, { force: true });
    return outcome;
  }

  // A new key, kept by the keychain when one answers with what was saved, else a second new key wrapped with a new
  // passphrase. When another maker wrote key.json first, this key is dropped and that store is unlocked.
  async function make() {
    // A stop of start, told by the terminal, while a keychain program ran: nothing is made with its answer.
    const stopped = () => terminal.stopped === true;
    let key = crypto.randomBytes(KEY_BYTES);
    const account = `store-${crypto.randomBytes(ACCOUNT_BYTES).toString('hex')}`;
    const program = keychainProgram(env, platform);
    let record = null;
    if (program !== null) {
      const text = key.toString('base64');
      await keychainSave(program, account, text, { env, runner });
      if (stopped()) return { error: LOCKED };
      const loaded = await keychainLoad(program, account, { env, runner });
      if (stopped()) return { error: LOCKED };
      if (loaded.text === text) {
        record = {
          version: VERSION, unlock: 'keychain', program, account, check: seal(key, 'check', Buffer.alloc(0)),
        };
      }
    }
    if (record === null) {
      const asked = await askNewPassphrase();
      if (asked.error) return asked;
      // A new key: the one above may have reached the keychain, and a passphrase store must not leave its key there.
      key = crypto.randomBytes(KEY_BYTES);
      const salt = crypto.randomBytes(SALT_BYTES);
      record = {
        version: VERSION,
        unlock: 'passphrase',
        scrypt: {
          N: scrypt.N, r: scrypt.r, p: scrypt.p, salt: salt.toString('base64'),
        },
        key: seal(await derive(asked.passphrase, scrypt, salt), 'key', key),
      };
    }
    if (stopped()) return { error: LOCKED };
    const published = publish(record);
    if (published === 'made') return { key };
    return published === 'lost' ? unlock() : { error: STORE_NOT_MADE };
  }

  // The key or the error: unlocked when key.json is there, else made; once for this object.
  function getKey() {
    if (keyPromise === null) {
      const promise = exists() ? unlock() : make();
      keyPromise = promise;
      promise.then((got) => { settled = got; }, () => { settled = { rejected: true }; });
    }
    return keyPromise;
  }

  return {
    exists,
    // True when a read would ask for the passphrase: key.json is a passphrase record and this object holds neither the
    // key nor a kept failure (also while its first question waits). It reads key.json only: never an item, never the
    // keychain, and it asks nothing.
    needsPassphrase() {
      if (settled !== null) return false;
      return readRecord()?.unlock === 'passphrase';
    },
    // Drops a kept LOCKED, three wrong passphrases, a cancelled question or a terminal that failed, so that the next
    // use asks again. The key, the other texts and a rejection are kept, and so is an unlock that still runs.
    forgetLock() {
      if (settled?.error !== LOCKED) return;
      keyPromise = null;
      settled = null;
    },
    async read(type, name) {
      if (!exists()) return { missing: true };
      const got = await getKey();
      if (got.error) return { error: got.error };
      try {
        const item = readItem(dir, got.key, type, name);
        return item === null ? { missing: true } : { value: item.value, written: item.written };
      } catch (err) {
        // The folder or the file that the file system does not let it read is no damaged value.
        if (!(err instanceof VaultError)) return fileSystemError(err, STORE_NOT_READ);
        if (err.message === UNREADABLE) return { error: STORE_NOT_READ };
        if (type === 'secret') return { error: `${name}: could not read the remembered value; replace it with ksproxy secrets set ${name}` };
        // A damaged login is no login: damaged tells it from an error of the store, and the next login replaces it.
        if (type === 'login') return { error: `the remembered login of ${name} cannot be read; the next login replaces it`, damaged: true };
        return { error: `${name}: could not read the remembered value` };
      }
    },
    async write(type, name, value) {
      const got = await getKey();
      if (got.error) return { error: got.error };
      if (terminal.stopped === true) return { error: LOCKED };
      try {
        writeItem(dir, got.key, { type, name, value }, now());
        return { ok: true };
      } catch (err) {
        return storeError(err);
      }
    },
    async remove(type, name) {
      if (!exists()) return { removed: false };
      const got = await getKey();
      if (got.error) return { error: got.error };
      try {
        return { removed: removeItem(dir, got.key, type, name) };
      } catch (err) {
        return storeError(err);
      }
    },
    async list() {
      if (!exists()) return { items: [], damaged: [] };
      const got = await getKey();
      if (got.error) return { error: got.error };
      try {
        return listItems(dir, got.key);
      } catch (err) {
        return fileSystemError(err, STORE_NOT_READ);
      }
    },
    // The secrets of the store, [{ name, since }] with since the written date, sorted by name, and no value, login or
    // other type: [] when there is no store, null when this object does not hold the key (not unlocked yet, locked, a
    // key that failed) or the folder cannot be read. It never asks, never calls a program and never makes the store.
    namesIfOpen() {
      if (!exists()) return [];
      if (!settled?.key) return null;
      try {
        return listItems(dir, settled.key).items.filter((item) => item.type === 'secret')
          .map((item) => ({ name: item.name, since: item.written }));
      } catch {
        return null;
      }
    },
    async itemPath(type, name) {
      const got = await getKey();
      if (got.error) return { error: got.error };
      try {
        return { path: path.resolve(dir, itemFile(got.key, type, name)) };
      } catch (err) {
        return storeError(err);
      }
    },
  };
}
