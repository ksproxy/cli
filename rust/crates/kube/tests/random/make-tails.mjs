// Random logs of a kubectl proxy with what logTail of forward.js says of them. The function is not exported: its own
// source is taken from the file and run here.
//
//   node make-tails.mjs OUT.jsonl.gz SEED COUNT
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { random as seeded, write } from './seeded.mjs';

const [out, seed = 'seed', count = '3000'] = process.argv.slice(2);
const { next, chance, pick } = seeded(seed);

const source = fs.readFileSync(new URL('../../../../../src/kinds/kubernetes/forward.js', import.meta.url), 'utf8');
const part = source.slice(source.indexOf('const TAIL_BYTES'), source.indexOf('// Stops the proxy of the forwards'));
const logTail = new Function('fs', `${part}\nreturn logTail;`)(fs);

const WORDS = ['error', 'the', 'server', 'server:', 'Server', 'host', 'hostname', 'lookup', 'for', 'not', 'user', 'username', 'context', 'cluster', 'match', 'via', 'at', 'get', 'post',
  'Get', 'token', 'Token:', 'password', 'passwd', 'pwd', 'secret', 'client-secret', 'apikey', 'key', 'monkey', 'bearer', 'Basic', 'Authorization:', 'credential', 'credentials',
  'refused', 'Unable', 'to', 'connect', 'dial', 'tcp', 'invalid', 'configuration', 'web1', 'bastion1', 'db1.example.com', '192.0.2.7', '192.0.2.7:6443', '2001:db8::1',
  'https://example.com/api', '/home/x/.kube/config', 'api.internal', 'a-b', 'ops-admin', 'abc123', '"quoted"', "'x'", '=', ':', ',', '.', '...', '(see', 'above)', '[info]',
  '{', '<', '>', ';', '!', '?', '-', '--', 'x,', 'alpha,', 'beta,', 'é', 'straße', '😀', 'ſ', '\u212a', 'a\tb', '\u00a0', 'x'.repeat(20), 'x'.repeat(21), 'word:)', '((([[[word]]]).,;:!?', '\u0000'];

const line = () => Array.from({ length: Math.floor(next() * next() * 14) }, () => pick(WORDS)).join(pick([' ', ' ', ' ', '  ']));
const BREAKS = ['\n', '\n', '\n', '\r\n', '\r', '\n\n'];
const lines = [];
const file = path.join(fs.mkdtempSync(path.join(os.tmpdir(), 'ksp-tail-')), 'log');
for (let i = 0; i < Number(count); i += 1) {
  let log = '';
  const many = Math.floor(next() * 7);
  for (let k = 0; k < many; k += 1) log += line() + (chance(0.95) ? pick(BREAKS) : '');
  // Over the 4096 bytes that are read, cut in the middle of a word or of a character.
  if (chance(0.03)) log = `${pick(['é', '😀', 'token ', 'server ']).repeat(1500)}${log}`;
  if (chance(0.03)) log += `${'word '.repeat(60)}${pick(WORDS)}`;
  fs.writeFileSync(file, log);
  lines.push({ f: 'logTail', raw: [JSON.stringify(log)], want: logTail(file) });
}
write(out, lines);
fs.rmSync(path.dirname(file), { recursive: true, force: true });
