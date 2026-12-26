// What src/secrets/vault-access.js answers to a key.json, for src/vault_access/tests.rs: records that Node made with a
// passphrase, and changed ones from raw text. No keychain program runs, and all values are made up.
//   cd rust/crates/secrets/tests/cases && node vault_access.mjs ../../../../../src/secrets/vault-access.js | gzip -9n > vault_access.jsonl.gz
// A second argument makes that many times more cases, with another start, for a run that is not kept.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const { vaultAccess } = await import(pathToFileURL(path.resolve(process.argv[2])).href);
const times = Number(process.argv[3] ?? 1);
let state = times === 1 ? 20261224 : Date.now() | 0;
const next = () => {
  state = (state + 0x6d2b79f5) | 0;
  let t = Math.imul(state ^ (state >>> 15), 1 | state);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 2 ** 32;
};
const below = (n) => Math.floor(next() * n);
const pick = (list) => list[below(list.length)];
const say = (line) => process.stdout.write(`${JSON.stringify(line)}\n`);
const root = fs.mkdtempSync(path.join(os.tmpdir(), 'ks-access-'));

const STATE = 'KSPROXY_STATE_DIR';
let count = 0;
function terminal(passphrase) {
  return {
    canAsk: passphrase !== null,
    exclusive: (fn) => fn(),
    ask: async () => (passphrase === null ? { cancelled: true } : { value: passphrase }),
    note() {},
  };
}
const access = (dir, passphrase, scrypt) => vaultAccess({
  env: { [STATE]: dir }, terminal: terminal(passphrase), platform: 'linux', now: () => new Date(0), scrypt,
});

// Stores that open, each with the entry of one secret: a passphrase of any text, and the numbers in their limits.
const SIGNS = ['a', 'B', '9', ' ', '-', '\t', '\u00e9', 'e\u0301', '\u00df', '\ufeff', '\u4e2d', '\u{1f600}', '\u0000', '\\', '"'];
const NUMBERS = [[1024, 8, 1], [1024, 1, 1], [2048, 3, 2], [4096, 8, 2], [1024, 7, 2], [8192, 1, 1]];
const records = [];
for (let i = 0; i < 40 * times; i += 1) {
  const dir = path.join(root, String(count += 1));
  const passphrase = Array.from({ length: 1 + below(i === 0 ? 300 : 20) }, () => pick(SIGNS)).join('');
  const [N, r, p] = i < NUMBERS.length ? NUMBERS[i] : NUMBERS[below(2)];
  const got = await access(dir, passphrase, { N, r, p }).write('secret', 'JIRA_TOKEN', `value ${i}`);
  if (got.ok !== true) throw new Error(got.error);
  const files = Object.fromEntries(fs.readdirSync(path.join(dir, 'vault')).map((name) => [name, fs.readFileSync(path.join(dir, 'vault', name), 'utf8')]));
  records.push(files['key.json']);
  say({ t: 'open', passphrase, value: `value ${i}`, files });
}

// Changed records. Without a terminal and without a session bus nothing is derived and nothing runs: the text says
// whether Node takes the record, and as what.
const seal = JSON.parse(records[0]).key;
const keychain = JSON.stringify({
  version: 1, unlock: 'keychain', program: 'secret-tool', account: 'store-0123456789abcdef', check: { ...seal, file: 'check' },
});
const WRONG = ['null', 'true', '0', '1', '1.0', '10e-1', '"1"', '2', '""', '[]', '{}', '[1]', '"key"', '"check"', '"keychain"', '"passphrase"',
  '"security"', '"secret-tool"', '"store-0123456789abcdef"', '["store-0123456789abcdef"]', '[["store-0123456789abcdef"]]', '"store-0123456789ABCDEF"',
  '"store-0123456789abcdef\\n"', '"store-0123456789abcde"', '1024', '1024.0', '1.024e3', '1024.5', '512', '262144', '524288', '3072', '8', '9', '3', '-1', '-0', '1e30',
  '"AAAAAAAAAAAAAAAAAAAAAA=="', '"AAAAAAAAAAAAAAAAAAAAAA"', '"AAAAAAAAAAAAAAAAAAAAAB=="', '"AAAAAAAAAAAAAAAAAAAAAA==\\n"', '"____________________-w=="', '"AAAA"'];
// The value as raw text, with one field somewhere in it missing, wrong, or there twice.
function changed(value, depth) {
  const entries = Object.entries(value);
  const at = below(entries.length);
  const inner = entries[at][1];
  const go = inner !== null && typeof inner === 'object' && !Array.isArray(inner) && below(3) > 0;
  const parts = entries.map(([k, v]) => [JSON.stringify(k), JSON.stringify(v)]);
  if (go) parts[at][1] = changed(inner, depth + 1);
  else {
    switch (below(6)) {
      case 0: parts.splice(at, 1); break;
      case 1: parts.splice(below(parts.length + 1), 0, [parts[at][0], pick(WRONG)]); break;
      case 2: parts.push([pick(['"more"', '"__proto__"', '"constructor"']), pick(WRONG)]); break;
      default: parts[at][1] = pick(WRONG);
    }
  }
  return `{${parts.map((pair) => pair.join(':')).join(',')}}`;
}
const dir = path.join(root, 'changed');
fs.mkdirSync(path.join(dir, 'vault'), { recursive: true });
for (let i = 0; i < 4000 * times; i += 1) {
  const good = below(2) === 0 ? keychain : pick(records.slice(0, 5));
  let raw = i < 2 ? [keychain, records[0]][i] : changed(JSON.parse(good), 0);
  if (below(20) === 0) raw = raw.slice(0, below(raw.length));
  if (below(20) === 0) raw = pick(WRONG);
  if (below(20) === 0) raw = pick(['\ufeff', '\n ', '\u00a0', 'x']) + raw;
  fs.writeFileSync(path.join(dir, 'vault', 'key.json'), raw);
  const vault = access(dir, null, { N: 1024, r: 8, p: 1 });
  const needs = vault.needsPassphrase();
  const { error } = await vault.read('secret', 'JIRA_TOKEN');
  say({ t: 'record', raw, needs, error });
}
fs.rmSync(root, { recursive: true });
