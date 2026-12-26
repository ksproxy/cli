// What src/secrets/secret-file.js answers to random input, for src/secret_file/tests.rs: the name and the content of a private
// file, the texts that hide its path, and what is wrong with a kubeconfig, from the raw text that kubectl printed. All
// values are made up, and no program runs.
//   cd rust/crates/secrets/tests/cases && node secret_file.mjs ../../../../../src/secrets/secret-file.js | gzip -9n > secret_file.jsonl.gz
// A second argument makes that many times more cases, with another start, for a run that is not kept.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const { checkKubeconfig, secretFiles } = await import(pathToFileURL(path.resolve(process.argv[2])).href);
const times = Number(process.argv[3] ?? 1);
let state = times === 1 ? 20261225 : Date.now() | 0;
const next = () => {
  state = (state + 0x6d2b79f5) | 0;
  let t = Math.imul(state ^ (state >>> 15), 1 | state);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 2 ** 32;
};
const below = (n) => Math.floor(next() * n);
const pick = (list) => list[below(list.length)];
const text = (signs, n) => Array.from({ length: below(n) }, () => pick(signs)).join('');
const say = (line) => process.stdout.write(`${JSON.stringify(line)}\n`);

const root = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'ks-file-')));
const files = secretFiles(root);
const KEYS = ['identityFile', 'clientConfig', 'tunnel.identityFile', 'kubeconfig'];
for (let i = 0; i < 1500 * times; i += 1) {
  const target = pick([text(['a', 'Z', '0', '-'], 40), text(['a', 'B', '-', '_', '.', ' ', '%', '/', '\n', '\u00e9', '\u{1f600}', '$'], 40)]);
  const key = pick(KEYS);
  const value = pick([undefined, text(['a', '\n', '\r', '\r\n'], 8), text(['a', 'b\u00e9', '\n', '\n\n', '\r', '\r\n', ' '], 20)]);
  const got = files.write({ target, key, name: 'NAME', value });
  say({
    t: 'write', target, key, value, error: got.error, file: got.path && path.basename(got.path), content: got.path && fs.readFileSync(got.path, 'utf8'),
  });
  files.removeAll();
}

// Texts with whole and broken paths of files that were made, U+0001 being the folder.
const one = secretFiles(path.join(root, 'one'));
for (const [target, name] of [['web1', 'WEB1_KEY'], ['web', 'KAFKA_$&'], ['a b', 'bash (clientConfig)']]) {
  for (const key of ['identityFile', 'clientConfig']) one.write({ target, key, name, value: 'x' });
}
const made = one.paths();
const PARTS = [...made, ...made, ...made.map((file) => file.slice(0, -1)), '.0123456789ab.tmp', '.0123456789ab.tm', '.0123456789AB.tmp', 'x', '/', ' ', '.', '\u00e9', root];
for (let i = 0; i < 1500 * times; i += 1) {
  const shown = text(PARTS, 8);
  say({ t: 'hide', text: shown.replaceAll(root, '\u0001'), hidden: one.hide(shown).replaceAll(root, '\u0001') });
}
fs.rmSync(root, { recursive: true });

// A kubeconfig as `kubectl config view -o json` prints it, with random changes in its raw text.
const base = () => ({
  'current-context': 'lab',
  contexts: [{ name: 'other', context: { cluster: 'other', user: 'other' } }, { name: 'lab', context: { cluster: 'lab', user: 'lab' } }],
  clusters: [{ name: 'other', cluster: { server: 'https://192.0.2.2', 'certificate-authority': '/etc/ca.crt' } }, { name: 'lab', cluster: { server: 'https://192.0.2.1:6443' } }],
  users: [{ name: 'other', user: { 'client-certificate': '/etc/c.pem', 'client-key': '/etc/k.pem' } },
    { name: 'lab', user: { tokenFile: '/run/token', exec: { command: 'aws', args: ['x'] }, 'auth-provider': { name: 'oidc', config: { 'idp-certificate-authority': '/etc/idp.pem' } } } }],
});
const WRONG = ['null', 'true', 'false', '0', '1', '1.0', '""', '"lab"', '"other"', '[]', '{}', '["lab"]', '[{}]', '[null]', '{"name":"lab"}', '"ca.crt"', '"./get"', '"../get"', '"bin/get"', '"/x"',
  '"/private/of/this/ca.crt"', '"/private/of/thisca.crt"', '"/private/of/this"', '"~/x"', '".../x"', '"..x"', '" "', '"\\n/x"'];
function changed(value) {
  const parts = Array.isArray(value) ? value.map((v) => [null, v]) : Object.entries(value);
  const at = below(parts.length);
  const raw = parts.map(([k, v]) => [k === null ? null : JSON.stringify(k), JSON.stringify(v)]);
  const inner = parts[at]?.[1];
  if (inner !== null && typeof inner === 'object' && below(5) > 0) raw[at][1] = changed(inner);
  else if (raw.length > 0) {
    switch (below(5)) {
      case 0: raw.splice(at, 1); break;
      case 1: raw.splice(below(raw.length + 1), 0, [raw[at][0], pick(WRONG)]); break;
      default: raw[at][1] = pick(WRONG);
    }
  }
  const [open, close] = Array.isArray(value) ? '[]' : '{}';
  return open + raw.map(([k, v]) => (k === null ? v : `${k}:${v}`)).join(',') + close;
}
for (let i = 0; i < 5000 * times; i += 1) {
  let printed = i === 0 ? JSON.stringify(base()) : changed(base());
  // A second change in what the first one left.
  if (i > 0 && below(3) === 0) {
    const again = JSON.parse(printed);
    if (Object.keys(again).length > 0) printed = changed(again);
  }
  if (below(30) === 0) printed = pick([printed.slice(0, below(printed.length)), pick(WRONG), `\ufeff${printed}`, ` ${printed}\n`]);
  const runner = async () => ({ spawnError: null, timedOut: false, exitCode: 0, truncated: false, stdout: printed });
  const problem = await checkKubeconfig({ file: '/private/of/this/lab.kubeconfig', name: 'LAB', env: {}, runner });
  say({ t: 'view', printed, problem });
}
