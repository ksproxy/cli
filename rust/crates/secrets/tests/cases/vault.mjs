// What src/secrets/vault.js writes and reads, for tests/vault_node.rs: random entries as Node seals them, and files that were
// changed, cut, swapped or made by hand, from their raw text, with what Node answers. All values are made up.
//   cd rust/crates/secrets/tests/cases && node vault.mjs ../../../../../src/secrets/vault.js | gzip -9n > vault.jsonl.gz
// A second argument makes that many times more cases, with another start, for a run that is not kept.
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const vault = await import(pathToFileURL(path.resolve(process.argv[2])).href);
const { itemFile, listItems, readItem, seal, unseal, writeItem } = vault;

// Numbers of a fixed start, so that the choice of the cases is the same each time (keys and nonces are not).
const times = Number(process.argv[3] ?? 1);
let state = times === 1 ? 20261223 : Date.now() | 0;
const next = () => {
  state = (state + 0x6d2b79f5) | 0;
  let t = Math.imul(state ^ (state >>> 15), 1 | state);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 2 ** 32;
};
const below = (n) => Math.floor(next() * n);
const pick = (list) => list[below(list.length)];
const some = (n, make) => Array.from({ length: below(n) }, make);

const SIGNS = ['a', 'Z', '7', '_', '-', '/', ' ', '\n', '\r', '\t', '"', '\\', '\u0000', '\u001f', '\u007f', '\u00e9', '\u2028', '\ufeff', '\uffff', '\u{1f600}', '<', '='];
const text = (n = 12) => some(n, () => pick(SIGNS)).join('');
const NUMBERS = [0, 1, -1, 1.5, 1e21, 1e-7, 123456789012345680000, 5e-324, 1.7976931348623157e308, 2 ** 53, -0.1];
function value(depth = 0) {
  switch (below(depth > 3 ? 4 : 6)) {
    case 0: return text(30);
    case 1: return pick(NUMBERS);
    case 2: return pick([true, false, null, '']);
    case 3: return text(5);
    case 4: return some(4, () => value(depth + 1));
    default: return Object.fromEntries(some(5, () => [pick(['url', 'b', '10', '2', '__proto__', 'value', text(4)]), value(depth + 1)]));
  }
}

const root = fs.mkdtempSync(path.join(os.tmpdir(), 'ks-vault-'));
let count = 0;
const b64 = (bytes) => Buffer.from(bytes).toString('base64');
const say = (line) => process.stdout.write(`${JSON.stringify(line)}\n`);
const tried = (fn) => {
  try {
    return { r: fn() };
  } catch (err) {
    if (err.name !== 'VaultError') throw err;
    return { e: err.message };
  }
};

// Sealed texts of every kind of file and many lengths.
for (let i = 0; i < 160 * times; i += 1) {
  const key = crypto.randomBytes(32);
  const file = pick(['item', 'key', 'check']);
  const plain = crypto.randomBytes(i < 70 ? i : below(400));
  say({ t: 'seal', key: b64(key), file, plain: b64(plain), sealed: seal(key, file, plain) });
}

// Entries that writeItem wrote.
for (let i = 0; i < 500 * times; i += 1) {
  const key = crypto.randomBytes(32);
  const dir = path.join(root, String(count += 1), 'vault');
  const item = { type: pick(['secret', 'login']), name: text(), value: value() };
  const at = below(4e12);
  writeItem(dir, key, item, new Date(at));
  const name = itemFile(key, item.type, item.name);
  say({ t: 'write', key: b64(key), ...item, at, file: name, text: fs.readFileSync(path.join(dir, name), 'utf8') });
}

// What Node answers to the bytes at the place of an entry. `strict`: Node takes it, and Rust refuses it with this text
// (DIFFERENCES.md: half of a surrogate pair, a number that no f64 holds, 128 levels).
function read(key, type, name, bytes, strict) {
  const dir = path.join(root, String(count += 1));
  fs.mkdirSync(dir);
  const file = itemFile(key, type, name);
  fs.writeFileSync(path.join(dir, file), bytes);
  const one = tried(() => readItem(dir, key, type, name));
  const all = listItems(dir, key);
  if (strict !== undefined && one.e !== undefined) throw new Error(`not strict: ${one.e}`);
  say({ t: 'read', key: b64(key), type, name, bytes: b64(bytes), ...(strict === undefined ? one : {}), listed: all.items.length, damaged: all.damaged.length, strict });
}

const WRONG = ['null', 'true', '0', '1', '1.0', '1e0', '"1"', '2', '""', '[]', '{}', '"item"', '["item"]', '"key"', '"secret"', '"login"', '"a\\nb"', '"Secret"', '-0'];
const BASE64 = [
  (s) => s.replace(/=+$/, ''), (s) => `${s}=`, (s) => `${s}\n`, (s) => ` ${s}`, (s) => s.replaceAll('+', '-').replaceAll('/', '_'),
  (s) => s.slice(0, -1), (s) => s.slice(4), (s) => `${s}AAAA`, () => '', () => 'AAAA', () => '====', (s) => `${s}\u00e9`,
  (s) => { const b = Buffer.from(s, 'base64'); if (b.length > 0) b[below(b.length)] ^= 1 << below(8); return b.toString('base64'); },
];

for (let i = 0; i < 2000 * times; i += 1) {
  const key = crypto.randomBytes(32);
  const type = pick(['secret', 'login']);
  const name = pick(['JIRA_TOKEN', 'x\nJIRA_TOKEN', text()]);
  const entry = { type, name, value: value(), written: '2026-12-04T10:00:00.000Z' };
  // The entry inside, as raw text: whole, with a field that is missing, wrong, or there twice, or cut.
  const fields = Object.entries(entry).map(([k, v]) => [JSON.stringify(k), JSON.stringify(v)]);
  const inside = below(10);
  if (inside === 0) fields.splice(below(4), 1);
  if (inside === 1) pick(fields)[1] = pick(WRONG);
  if (inside === 2) fields.splice(below(5), 0, [pick(fields)[0], pick(WRONG)]);
  if (inside === 3) fields.push([pick(['"more"', '"__proto__"', '"constructor"']), pick(WRONG)]);
  let plain = Buffer.from(`{${fields.map((pair) => pair.join(pick([':', ' : ', ':\n']))).join(',')}}`);
  if (inside === 4) plain = plain.subarray(0, below(plain.length));
  if (inside === 5) plain = Buffer.from(pick(WRONG));
  if (inside === 6) plain = Buffer.concat([plain, Buffer.from(pick([' ', '\n', '\u00a0', '\ufeff', 'x', '\u0000', ',']))]);
  if (inside === 7) plain[below(plain.length)] = below(256);
  // The sealed file around it, the same way.
  const sealed = seal(key, pick(['item', 'item', 'item', 'item', 'item', 'item', 'key', 'check']), plain);
  const outer = Object.entries(sealed).map(([k, v]) => [JSON.stringify(k), JSON.stringify(v)]);
  const outside = below(16);
  if (outside === 0) outer.splice(below(5), 1);
  if (outside === 1) pick(outer)[1] = pick(WRONG);
  if (outside === 2) outer.splice(below(6), 0, [pick(outer)[0], pick(WRONG)]);
  if (outside === 3 || outside === 4) {
    const part = pick(['nonce', 'data', 'tag']);
    outer.find(([k]) => k === JSON.stringify(part))[1] = JSON.stringify(pick(BASE64)(sealed[part]));
  }
  if (outside === 5) outer.reverse();
  let bytes = Buffer.from(`{${outer.map((pair) => pair.join(':')).join(',')}}\n`);
  if (outside === 6) bytes = bytes.subarray(0, below(bytes.length));
  if (outside === 7) bytes[below(bytes.length)] = below(256);
  if (outside === 8) bytes = Buffer.concat([Buffer.from(pick(['\ufeff', ' ', '\u00a0', 'x'])), bytes]);
  if (outside === 9) bytes = Buffer.from(pick(WRONG));
  read(key, type, name, bytes);
}

// What Node takes and Rust does not.
for (const [one, wrong] of [
  ['"\\ud800"', 'the file is not an entry of the store'], ['1e400', 'the file is not an entry of the store'],
  [`${'['.repeat(127)}${']'.repeat(127)}`, 'the file is not an entry of the store'],
]) {
  const key = crypto.randomBytes(32);
  const plain = `{"type":"secret","name":"JIRA_TOKEN","value":${one},"written":"x"}`;
  read(key, 'secret', 'JIRA_TOKEN', Buffer.from(JSON.stringify(seal(key, 'item', Buffer.from(plain)))), wrong);
}

// unseal on any value.
for (let i = 0; i < 700 * times; i += 1) {
  const key = crypto.randomBytes(pick([32, 32, 32, 32, 32, 32, 32, 32, 31, 0]));
  const good = seal(key.length === 32 ? key : crypto.randomBytes(32), pick(['item', 'key', 'check']), crypto.randomBytes(below(40)));
  const outer = Object.entries(good).map(([k, v]) => [JSON.stringify(k), JSON.stringify(v)]);
  if (below(3) > 0) pick(outer)[1] = pick(WRONG);
  const raw = below(12) === 0 ? pick(WRONG) : `{${outer.map((pair) => pair.join(':')).join(',')}}`;
  const got = tried(() => b64(unseal(key, JSON.parse(raw))));
  say({ t: 'unseal', key: b64(key), raw, ...got });
}
fs.rmSync(root, { recursive: true });
