// Entries made at random, with what `credentialRefs` of src/credentials.js does with them: credentials/cases.json.gz.
// node tests/data/make-credential-cases.mjs tests/data/credential-cases.json.gz   (from crates/base)
import fs from 'node:fs';
import os from 'node:os';
import zlib from 'node:zlib';
import { credentialRefs } from '../../../../../src/secrets/credentials.js';
import { InventoryError } from '../../../../../src/inventory/checks.js';

let seed = 11;
const rnd = (n) => (seed = (seed * 48271) % 2147483647) % n;
const pick = (list) => list[rnd(list.length)];
const maybe = (make, odds = 3) => (rnd(odds) === 0 ? make() : undefined);
const clean = (object) => Object.fromEntries(Object.entries(object).filter(([, value]) => value !== undefined));
const name = () => pick(['P', 'Q', 'WEB1_PASSWORD', 'PATH', 'KSPROXY_X', 'lower', '']);
const source = () => pick([
  () => ({ from: 'secret', key: name() }), () => ({ from: 'env', key: name() }),
  () => ({ from: 'file', key: pick(['/k/a', '/k/b', '~/k', 'rel', '/a\u0001']) }),
  () => ({ from: 'bash', args: pick(['pass show a', 'pass show b', ' ', 'a\nb']) }),
  () => 'text', () => '', () => 7, () => null, () => ({ from: 'x', key: 'P' }), () => ({ from: 'secret' }),
  () => ({ from: 'secret', key: 'P', more: 1 }), () => 'x'.repeat(257), () => 'é \u{1F600}', () => 'a\u007f',
])();
const KEYS = ['uri', 'user', 'password', 'token', 'scheme', 'apiKey', 'kubeconfig', 'identityFile', 'clientConfig', 'headers', 'other'];
const creds = () => {
  const out = {};
  for (let i = rnd(4); i > 0; i -= 1) {
    const key = pick(KEYS);
    if (key === 'headers') out[key] = pick([{ 'X-A': source(), 'bad name': source() }, { 'X-A': source() }, 3]);
    else if (key === 'scheme') out[key] = pick(['Bearer', 'basic', 'Token', 4]);
    else out[key] = source();
  }
  return out;
};
const entry = () => clean({
  name: 't',
  passwordEnv: maybe(name, 5),
  userEnv: maybe(name, 6),
  uriEnv: maybe(name, 7),
  tokenEnv: maybe(name, 8),
  user: maybe(() => pick(['report', 3]), 6),
  identityFile: maybe(() => '/k/id', 7),
  kubeconfig: maybe(() => '/k/kube', 8),
  auth: maybe(() => pick([{ bearerEnv: 'P' }, { basicUserEnv: 'U', basicPasswordEnv: 'P' }, { scheme: 'T', tokenEnv: 'P' }, { headerEnv: 'P' }, 'x']), 7),
  secretHeaders: maybe(() => ({ 'X-A': 'P', 'X-B': 'Q' }), 8),
  env: maybe(() => pick([{ A: source(), B: { fromEnv: 'P' }, 'bad name': source(), C: 'plain' }, { A: source() }, 'x']), 4),
  tunnel: maybe(() => clean({
    host: 'b1', passwordEnv: maybe(name), identityFile: maybe(() => '/k/t'),
    credentials: maybe(() => pick([{ password: source() }, { identityFile: source() }, { other: 1 }, 'x', { password: source(), identityFile: source() }]), 2),
  }), 4),
  credentials: maybe(() => pick([creds(), creds(), creds(), 'x', null]), 1),
});
const KINDS = ['ssh', 'kubernetes', 'postgres', 'mysql', 'redis', 'mongodb', 'elasticsearch', 'rabbitmq', 'kafka', 'mcp', 'http', 'command', 'reviewer', 'sqlite'];
const WORDS = ['passwordEnv', 'userEnv', 'uriEnv', 'identityFile', 'kubeconfig', 'auth.bearerEnv', 'auth.basicUserEnv', 'auth.scheme', 'tunnel.passwordEnv', 'secretHeaders', 'basicPasswordEnv', 'user', 'keyEnv', 'apiKeyEnv', 'clientConfig', 'tokenEnv'];
const tail = () => pick([': must be the name of an environment variable (capitals)', ': is wrong', ' and user too', '', '\nuser', ': xpasswordEnv passwordEnvx a.userEnv']);

const refs = credentialRefs({ WEB1_PASSWORD: 'x' });
const cases = [];
for (let i = 0; i < 6000; i += 1) {
  const kind = pick(KINDS);
  const raw = JSON.parse(JSON.stringify(entry()));
  const where = `${kind} "t${i % 7}"`;
  const about = pick(['a', 'b', 'portforward f']);
  const one = { kind, raw, where, about };
  try {
    const taken = refs.take(kind, raw, where, about);
    one.entry = taken.entry;
    one.warnings = taken.warnings;
    one.restored = taken.restore(structuredClone(taken.entry));
    one.route = taken.restore(structuredClone(taken.entry.tunnel ?? {}), { route: true });
    one.renamed = [0, 1, 2].map(() => {
      const text = `${where}: ${pick(WORDS)}${tail()} ${pick(WORDS)}`;
      return [text, taken.rename(new InventoryError(text)).message];
    });
  } catch (err) {
    if (!(err instanceof InventoryError)) continue;
    one.error = err.message;
  }
  cases.push(JSON.parse(JSON.stringify(one)));
}
const all = {
  cases,
  refs: [...refs.refs].map(([ref, r]) => [ref, r.source, r.field, [...r.fields], r.whole === true]),
  files: refs.files,
};
// `~` was read as the home folder of this machine: the file holds a placeholder in its place, which the test fills.
const text = JSON.stringify(all).replaceAll(JSON.stringify(os.homedir()).slice(1, -1), '<HOME>');
fs.writeFileSync(process.argv[2], zlib.gzipSync(text, { level: 9 }));
console.log(cases.length, cases.filter((c) => c.error === undefined).length, all.refs.length);
