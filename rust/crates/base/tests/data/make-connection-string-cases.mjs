// Writes connection-string-cases.json.gz: every call that test/connection-string.test.js makes of the reader, with what it
// gave. The recorded answers leave out the calls that take a function (check, printedForms), so those functions are
// recorded here as tables of what they were given and what they said.
//
//   node rust/crates/base/tests/data/make-connection-string-cases.mjs
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, '../../../../..');
const out = path.join(here, 'connection-string-cases.json.gz');
const work = fs.mkdtempSync(path.join(os.tmpdir(), 'ksp-cases-'));
const real = path.join(root, 'src/kinds/engines/connection-string.js');

const WRAPPED = ['readConnectionString', 'hiddenParts', 'tlsAsked', 'channelBinding', 'unusedOptions', 'unusedNote'];
fs.writeFileSync(path.join(work, 'wrapper.mjs'), `
import fs from 'node:fs';
import zlib from 'node:zlib';
import * as real from ${JSON.stringify(real)};
export const {
  MAX_STRING_BYTES, MYSQL_STRINGS, POSTGRES_STRINGS, REDIS_STRINGS, STRING_TEXTS, describe, isTlsOption, laterForm,
  optionKey, optionRefused, otherScheme,
} = real;
const calls = new Map();
const note = (call) => calls.set(JSON.stringify([call.f, call.a, call.checks, call.forms]), call);
export function readConnectionString(text, kind) {
  const checks = [];
  const check = kind.check === undefined ? undefined : Object.fromEntries(Object.entries(kind.check).map(([part, run]) => [part, (value) => {
    try { run(value); checks.push([part, value, null]); } catch (e) { checks.push([part, value, e.message]); throw e; }
  }]));
  const r = real.readConnectionString(text, check === undefined ? kind : { ...kind, check });
  const { schemes, drivers = [], jdbc = false } = kind;
  if (typeof text === 'string') note({ f: 'readConnectionString', a: [text, { schemes, drivers, jdbc }], checks, r });
  return r;
}
export function hiddenParts(text, printed) {
  const forms = [];
  const r = printed === undefined ? real.hiddenParts(text) : real.hiddenParts(text, (value) => {
    const given = printed(value);
    forms.push([value, given]);
    return given;
  });
  if (typeof text === 'string') note({ f: 'hiddenParts', a: [text], forms: printed === undefined ? null : forms, r });
  return r;
}
const plain = (name) => (...a) => { const r = real[name](...a); note({ f: name, a, r }); return r; };
export const tlsAsked = plain('tlsAsked');
export const channelBinding = plain('channelBinding');
export const unusedOptions = plain('unusedOptions');
export const unusedNote = plain('unusedNote');
// Half of a surrogate pair cannot be Rust text (rust/DIFFERENCES.md).
process.on('exit', () => fs.writeFileSync(${JSON.stringify(out)}, zlib.gzipSync([...calls.values()].map((c) => JSON.stringify(c)).filter((line) => !/\\\\ud[89a-f][0-9a-f]{2}/i.test(line)).join('\\n') + '\\n', { level: 9 })));
`);

const source = fs.readFileSync(path.join(root, 'test/connection-string.test.js'), 'utf8')
  .replace('\'../src/kinds/engines/connection-string.js\'', '\'./wrapper.mjs\'')
  .replaceAll('\'../src/', `'${root}/src/`);
fs.writeFileSync(path.join(work, 'test.mjs'), source);
execFileSync(process.execPath, ['--test', path.join(work, 'test.mjs')], { stdio: 'inherit' });
fs.rmSync(work, { recursive: true, force: true });
if (WRAPPED.some((name) => !zlib.gunzipSync(fs.readFileSync(out)).toString().includes(`"f":"${name}"`))) throw new Error('a function was not recorded');
