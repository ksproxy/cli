import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { ensureDir, writeFileAtomic } from '../inventory/paths.js';

// The encrypted files of the store, in the folder vaultDir of src/inventory/paths.js: one small file for each remembered thing.
// Every function here is synchronous and takes the store's key, 32 bytes, from its caller. A value, a name or the key is
// never in an error text, and never written anywhere but in the encrypted part of a file.

const FORMAT = 1;
// What a sealed file is: a remembered thing, the wrapped key of key.json, or the check value of key.json.
const FILES = ['item', 'key', 'check'];
// The types of a remembered thing: a secret, or the browser login of a later plan.
const TYPES = ['secret', 'login'];
const KEY_BYTES = 32;
const NONCE_BYTES = 12;
const TAG_BYTES = 16;
// The most bytes a file of the store may hold; a larger one is damaged.
const MAX_FILE_BYTES = 1024 * 1024;
// The name of the file of a remembered thing: 64 lower-case hex digits and .json. key.json, the temporary files of
// writeFileAtomic and any other name do not match.
const ITEM_FILE_RE = /^[0-9a-f]{64}\.json$/;

// The fixed texts of a VaultError: none holds a value, a name, a path or a part of the key.
const NOT_SEALED = 'not a sealed file of the store';
const NOT_OPENED = 'the file does not open with the key of the store';
const NOT_JSON = 'the file is not JSON';
const NOT_ENTRY = 'the file is not an entry of the store';
const NOT_REGULAR = 'the file is not a regular file';
const TOO_LARGE = 'the file is larger than 1 MiB';
// Exported for src/secrets/vault-access.js: an item file that the file system does not let it open is no damaged entry there.
export const UNREADABLE = 'the file cannot be read';
const UNKNOWN_FILE = 'an unknown kind of sealed file';
const BAD_KEY = 'the key of the store is not 32 bytes';
const UNKNOWN_TYPE = 'an unknown type of entry';

// Any problem of a file of the store: damaged, changed, of another key, or unreadable.
export class VaultError extends Error {
  constructor(message) {
    super(message);
    this.name = 'VaultError';
  }
}

// Throws a VaultError unless key is a Buffer of exactly 32 bytes.
function checkKey(key) {
  if (!Buffer.isBuffer(key) || key.length !== KEY_BYTES) throw new VaultError(BAD_KEY);
}

// Throws a VaultError unless type is secret or login.
function checkType(type) {
  if (!TYPES.includes(type)) throw new VaultError(UNKNOWN_TYPE);
}

// The additional data of a sealed file: its header, so that a changed format or kind does not open.
const header = (format, file) => Buffer.from(`ksproxy vault ${format} ${file}`);

// True for a text that is base64 as Buffer writes it, and nothing else. src/secrets/vault-access.js uses it too.
export const isBase64 = (text) => typeof text === 'string' && Buffer.from(text, 'base64').toString('base64') === text;

// Encrypts plain with AES-256-GCM under key, with a fresh random 12-byte nonce and the header of file as additional data.
export function seal(key, file, plain) {
  checkKey(key);
  if (!FILES.includes(file)) throw new VaultError(UNKNOWN_FILE);
  const nonce = crypto.randomBytes(NONCE_BYTES);
  const cipher = crypto.createCipheriv('aes-256-gcm', key, nonce, { authTagLength: TAG_BYTES });
  cipher.setAAD(header(FORMAT, file));
  const data = Buffer.concat([cipher.update(plain), cipher.final()]);
  return {
    format: FORMAT, file, nonce: nonce.toString('base64'), data: data.toString('base64'), tag: cipher.getAuthTag().toString('base64'),
  };
}

// The plain bytes of sealed. The format and the kind are checked first, and the header is built from them; nothing
// decrypted is given before final has checked the tag. Any problem throws a VaultError.
export function unseal(key, sealed) {
  checkKey(key);
  if (sealed === null || typeof sealed !== 'object') throw new VaultError(NOT_SEALED);
  const { format, file, nonce, data, tag } = sealed;
  if (format !== FORMAT || !FILES.includes(file) || ![nonce, data, tag].every(isBase64)) throw new VaultError(NOT_SEALED);
  const iv = Buffer.from(nonce, 'base64');
  const authTag = Buffer.from(tag, 'base64');
  if (iv.length !== NONCE_BYTES || authTag.length !== TAG_BYTES) throw new VaultError(NOT_SEALED);
  try {
    const decipher = crypto.createDecipheriv('aes-256-gcm', key, iv, { authTagLength: TAG_BYTES });
    decipher.setAAD(header(format, file));
    decipher.setAuthTag(authTag);
    return Buffer.concat([decipher.update(Buffer.from(data, 'base64')), decipher.final()]);
  } catch {
    throw new VaultError(NOT_OPENED);
  }
}

// The file name of a remembered thing: an HMAC of its type and name, with a key derived from the store's key, so that a
// name cannot be guessed from the folder. A name that is not a text is a VaultError with the text that openItem gives
// for an entry whose name is not a text.
export function itemFile(key, type, name) {
  checkKey(key);
  checkType(type);
  if (typeof name !== 'string') throw new VaultError(NOT_ENTRY);
  const nameKey = crypto.createHmac('sha256', key).update('ksproxy vault names').digest();
  return `${crypto.createHmac('sha256', nameKey).update(`${type}\n${name}`).digest('hex')}.json`;
}

// The bytes of a file of the store, or null when it is not there. Only a regular file is read, without waiting on a
// named pipe, and the read stops one byte past MAX_FILE_BYTES; any other problem of the open throws a VaultError.
export function readFileOfStore(file) {
  let fd;
  try {
    fd = fs.openSync(file, fs.constants.O_RDONLY | fs.constants.O_NONBLOCK | fs.constants.O_NOCTTY);
  } catch (err) {
    if (err.code === 'ENOENT') return null;
    throw new VaultError(UNREADABLE);
  }
  try {
    if (!fs.fstatSync(fd).isFile()) throw new VaultError(NOT_REGULAR);
    const buffer = Buffer.alloc(MAX_FILE_BYTES + 1);
    let length = 0;
    for (;;) {
      const n = fs.readSync(fd, buffer, length, buffer.length - length, null);
      if (n === 0) return buffer.subarray(0, length);
      length += n;
      if (length > MAX_FILE_BYTES) throw new VaultError(TOO_LARGE);
    }
  } finally {
    fs.closeSync(fd);
  }
}

// The entry in the bytes of the file fileName: a sealed item of a known type whose type and name give that file name.
// want, when given, is the type and name asked for: the entry must have exactly those.
function openItem(key, fileName, bytes, want = null) {
  let sealed;
  try {
    sealed = JSON.parse(bytes.toString('utf8'));
  } catch {
    throw new VaultError(NOT_JSON);
  }
  if (sealed?.file !== 'item') throw new VaultError(NOT_SEALED);
  const plain = unseal(key, sealed);
  let entry;
  try {
    entry = JSON.parse(plain.toString('utf8'));
  } catch {
    throw new VaultError(NOT_ENTRY);
  }
  if (entry === null || typeof entry !== 'object' || !Object.hasOwn(entry, 'value') || !TYPES.includes(entry.type)
    || typeof entry.name !== 'string' || typeof entry.written !== 'string' || itemFile(key, entry.type, entry.name) !== fileName
    || (want !== null && (entry.type !== want.type || entry.name !== want.name))) {
    throw new VaultError(NOT_ENTRY);
  }
  return { type: entry.type, name: entry.name, value: entry.value, written: entry.written };
}

// Throws a VaultError when something other than a file or a link is at file, such as a folder: nothing is written or
// removed there, and no error text holds its path.
function checkPlace(file) {
  const stat = fs.lstatSync(file, { throwIfNoEntry: false });
  if (stat !== undefined && !stat.isFile() && !stat.isSymbolicLink()) throw new VaultError(NOT_REGULAR);
  return stat;
}

// Writes one remembered thing, replacing the one of the same type and name: the root state folder and dir are made
// private first, and the file is written through a temporary file and a rename.
export function writeItem(dir, key, { type, name, value }, now) {
  const file = path.join(dir, itemFile(key, type, name));
  const sealed = seal(key, 'item', Buffer.from(JSON.stringify({ type, name, value, written: now.toISOString() })));
  ensureDir(path.dirname(dir));
  ensureDir(dir);
  checkPlace(file);
  writeFileAtomic(file, `${JSON.stringify(sealed)}\n`);
}

// The remembered thing of this type and name, or null when its file is not there. A damaged file throws a VaultError.
export function readItem(dir, key, type, name) {
  const fileName = itemFile(key, type, name);
  const bytes = readFileOfStore(path.join(dir, fileName));
  return bytes === null ? null : openItem(key, fileName, bytes, { type, name });
}

// Removes the file of this type and name. True when there was one.
export function removeItem(dir, key, type, name) {
  const file = path.join(dir, itemFile(key, type, name));
  if (checkPlace(file) === undefined) return false;
  fs.rmSync(file, { force: true });
  return true;
}

// x before y: -1, else 1. The entries never have the same type and name, as their file names differ.
const before = (x, y) => (x < y ? -1 : 1);

// Every remembered thing, sorted by type then name, and the names of the damaged files. Only the names of item files
// are read; a missing folder is an empty store.
export function listItems(dir, key) {
  checkKey(key);
  let names;
  try {
    names = fs.readdirSync(dir);
  } catch (err) {
    if (err.code === 'ENOENT') return { items: [], damaged: [] };
    throw err;
  }
  const items = [];
  const damaged = [];
  for (const fileName of names.filter((n) => ITEM_FILE_RE.test(n)).sort()) {
    try {
      const bytes = readFileOfStore(path.join(dir, fileName));
      if (bytes !== null) items.push(openItem(key, fileName, bytes));
    } catch {
      damaged.push(fileName);
    }
  }
  items.sort((a, b) => (a.type === b.type ? before(a.name, b.name) : before(a.type, b.type)));
  return { items, damaged };
}
