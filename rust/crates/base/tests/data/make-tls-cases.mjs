// Makes certificates for tests (names under example.com only; the keys are of no use elsewhere), starts a TLS server
// with each case on 127.0.0.1 and records what Node says to it, with the CAs of the case as extra CAs. Needs openssl.
//
//   node rust/crates/base/tests/data/make-tls-cases.mjs
//
// With a count, a seed and a file it writes that many random mixes of the same certificates instead, for the test that
// KSP_TLS_CASES names them to:
//
//   node rust/crates/base/tests/data/make-tls-cases.mjs 4000 7 /tmp/chains.json
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import tls from 'node:tls';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const work = fs.mkdtempSync(path.join(os.tmpdir(), 'ksp-tls-'));
const at = (name) => path.join(work, name);
const openssl = (...args) => execFileSync('openssl', args, { cwd: work, stdio: ['ignore', 'pipe', 'pipe'] });
const LONG = ['20200101000000Z', '21200101000000Z'];
const PAST = ['20200101000000Z', '20210101000000Z'];
const LATER = ['21100101000000Z', '21200101000000Z'];
const HOST = 'web1.example.com';

fs.writeFileSync(at('index'), '');
let serial = 1;
const certs = {};

// A certificate `name` with these extensions, signed by `issuer` or by itself.
function make(name, { issuer, ext = [], dates = LONG, bits, subject = `/CN=${name} for tests`, keyOf, printable = false, long = false }) {
  const key = bits === undefined ? ['ec', '-pkeyopt', 'ec_paramgen_curve:P-256'] : [`rsa:${bits}`];
  // The string type of the names: UTF8String as a rule, PrintableString with `printable`.
  fs.writeFileSync(at('req.cnf'), `[req]\ndistinguished_name = dn\nstring_mask = ${printable ? 'default' : 'utf8only'}\n[dn]\n`);
  if (keyOf === undefined) {
    openssl('req', '-config', 'req.cnf', '-new', '-newkey', ...key, '-nodes', '-keyout', `${name}.key`, '-out', `${name}.csr`, '-subj', subject);
  } else {
    fs.copyFileSync(at(`${keyOf}.key`), at(`${name}.key`));
    openssl('req', '-config', 'req.cnf', '-new', '-key', `${name}.key`, '-out', `${name}.csr`, '-subj', subject);
  }
  serial += 1;
  // With `long`, a serial number of 40 bytes: longer than the standard allows, and than the reading of ksproxy takes.
  const number = serial.toString(16).padStart(4, '0');
  fs.writeFileSync(at('serial'), `${long ? '7f'.repeat(38) : ''}${number}\n`);
  fs.writeFileSync(at('ca.cnf'), [
    '[ca]', 'default_ca = one', '[one]', 'database = index', 'serial = serial', 'new_certs_dir = .', 'default_md = sha256',
    'policy = any', 'unique_subject = no', 'email_in_dn = no', 'preserve = yes', `string_mask = ${printable ? 'default' : 'utf8only'}`, '[any]', 'commonName = supplied', '[ext]',
    'subjectKeyIdentifier = hash', ...ext, '',
  ].join('\n'));
  const signer = issuer === undefined ? ['-selfsign', '-keyfile', `${name}.key`] : ['-keyfile', `${issuer}.key`, '-cert', `${issuer}.pem`];
  openssl('ca', '-batch', '-notext', '-config', 'ca.cnf', '-extensions', 'ext', ...signer,
    '-startdate', dates[0], '-enddate', dates[1], '-in', `${name}.csr`, '-out', `${name}.pem`);
  certs[name] = { pem: fs.readFileSync(at(`${name}.pem`), 'utf8'), key: fs.readFileSync(at(`${name}.key`), 'utf8') };
}

const CA = ['basicConstraints = critical,CA:TRUE', 'keyUsage = critical,keyCertSign,cRLSign'];
const names = (...list) => [`subjectAltName = ${list.join(',')}`];
const LEAF = ['basicConstraints = CA:FALSE', 'extendedKeyUsage = serverAuth', ...names(`DNS:${HOST}`)];

make('root', { ext: CA });
make('middle', { issuer: 'root', ext: CA });
make('leaf', { issuer: 'middle', ext: LEAF });
make('direct', { issuer: 'root', ext: LEAF });
make('own-ca', { ext: ['basicConstraints = CA:TRUE', ...names(`DNS:${HOST}`)] });
make('own-leaf', { ext: LEAF });
make('own-ca-past', { ext: ['basicConstraints = CA:TRUE', ...names(`DNS:${HOST}`)], dates: PAST });
make('past', { issuer: 'root', ext: LEAF, dates: PAST });
make('later', { issuer: 'root', ext: LEAF, dates: LATER });
make('root-past', { ext: CA, dates: PAST });
make('under-past', { issuer: 'root-past', ext: LEAF });
make('root-no-ca', { ext: ['keyUsage = keyCertSign'] });
make('under-no-ca', { issuer: 'root-no-ca', ext: LEAF });
make('root-not-ca', { ext: ['basicConstraints = CA:FALSE'] });
make('under-not-ca', { issuer: 'root-not-ca', ext: LEAF });
make('root-short', { ext: ['basicConstraints = critical,CA:TRUE,pathlen:0', 'keyUsage = keyCertSign'] });
make('middle-short', { issuer: 'root-short', ext: CA });
make('leaf-short', { issuer: 'middle-short', ext: LEAF });
make('direct-short', { issuer: 'root-short', ext: LEAF });
make('root-no-sign', { ext: ['basicConstraints = critical,CA:TRUE', 'keyUsage = critical,digitalSignature'] });
make('under-no-sign', { issuer: 'root-no-sign', ext: LEAF });
make('root-client', { ext: [...CA, 'extendedKeyUsage = clientAuth'] });
make('under-client', { issuer: 'root-client', ext: LEAF });
make('for-clients', { issuer: 'root', ext: ['extendedKeyUsage = clientAuth', ...names(`DNS:${HOST}`)] });
make('address', { issuer: 'root', ext: names('IP:127.0.0.1', 'IP:0:0:0:0:0:0:0:1') });
make('cn-only', { issuer: 'root', ext: ['basicConstraints = CA:FALSE'], subject: `/CN=${HOST}` });
make('star-com', { issuer: 'root', ext: names('DNS:*.com') });
make('star', { issuer: 'root', ext: names('DNS:*.example.com') });
make('part-star', { issuer: 'root', ext: names('DNS:w*.example.com') });
make('root-bound', { ext: [...CA, 'nameConstraints = critical,permitted;DNS:example.org'] });
make('outside-bound', { issuer: 'root-bound', ext: LEAF });
make('small-key', { issuer: 'root', ext: LEAF, bits: 1024 });
make('ca-as-leaf', { issuer: 'root', ext: ['basicConstraints = CA:TRUE', ...names(`DNS:${HOST}`)] });
make('middle-no-sign', { issuer: 'root', ext: ['basicConstraints = critical,CA:TRUE', 'keyUsage = critical,digitalSignature'] });
make('leaf-no-sign', { issuer: 'middle-no-sign', ext: LEAF });
make('for-crl', { issuer: 'root', ext: ['keyUsage = critical,cRLSign', ...names(`DNS:${HOST}`)] });
make('for-any', { issuer: 'root', ext: ['extendedKeyUsage = anyExtendedKeyUsage', ...names(`DNS:${HOST}`)] });
make('root-bare', { ext: [] });
make('under-bare', { issuer: 'root-bare', ext: LEAF });
make('own-client', { ext: ['basicConstraints = CA:TRUE', 'extendedKeyUsage = clientAuth', ...names(`DNS:${HOST}`)] });
make('own-crl', { ext: ['keyUsage = critical,cRLSign', ...names(`DNS:${HOST}`)] });
make('mail-type', { issuer: 'root', ext: ['nsCertType = email', ...names(`DNS:${HOST}`)] });
make('own-odd', { ext: ['basicConstraints = CA:TRUE', '1.3.6.1.4.1.55555.1 = critical,ASN1:UTF8String:x', ...names(`DNS:${HOST}`)] });
make('odd', { issuer: 'root', ext: ['1.3.6.1.4.1.55555.1 = critical,ASN1:UTF8String:x', ...names(`DNS:${HOST}`)] });

// CAs of one name with other keys (review 41b of the engines): the walk up must not be content with any of them.
const SAME = '/CN=one name for tests';
const ODD = '1.3.6.1.4.1.55555.1 = critical,ASN1:UTF8String:x';
make('same-good', { ext: CA, subject: SAME });
make('same-past', { ext: CA, subject: SAME, dates: PAST });
make('same-no-ca', { ext: ['basicConstraints = CA:FALSE'], subject: SAME });
make('same-no-sign', { ext: ['basicConstraints = critical,CA:TRUE', 'keyUsage = critical,digitalSignature'], subject: SAME });
make('same-client', { ext: [...CA, 'extendedKeyUsage = clientAuth'], subject: SAME });
make('same-short', { ext: ['basicConstraints = critical,CA:TRUE,pathlen:0'], subject: SAME });
make('same-odd', { ext: [...CA, ODD], subject: SAME });
for (const kind of ['good', 'no-ca', 'no-sign', 'client', 'odd']) make(`leaf-of-${kind}`, { issuer: `same-${kind}`, ext: LEAF });
make('middle-of-short', { issuer: 'same-short', ext: CA });
make('leaf-of-short-middle', { issuer: 'middle-of-short', ext: LEAF });
make('root-bare-odd', { ext: [...CA, ODD] });
make('under-odd-root', { issuer: 'root-bare-odd', ext: LEAF });
// Two middles of one name and key: one under a good root, one under a CA that may not sign.
make('twin-good', { issuer: 'root', ext: CA, subject: '/CN=twin for tests' });
make('twin-bad', { issuer: 'middle-no-sign', ext: CA, subject: '/CN=twin for tests', keyOf: 'twin-good' });
make('leaf-of-twin', { issuer: 'twin-good', ext: LEAF });
// The same CA name written as PrintableString in the issuer of the leaf and as UTF8String in the root.
make('root-utf8', { ext: CA, subject: '/CN=Company Root for tests' });
make('root-printable', { ext: CA, subject: '/CN=Company Root for tests', keyOf: 'root-utf8', printable: true });
make('leaf-of-printable', { issuer: 'root-printable', ext: LEAF, printable: true });

// Middles that the reading of ksproxy cannot read and the TLS library can (review 41e of the engines).
make('long-no-sign', { issuer: 'root', ext: ['basicConstraints = critical,CA:TRUE', 'keyUsage = critical,digitalSignature'], long: true });
make('leaf-under-long-no-sign', { issuer: 'long-no-sign', ext: LEAF });
make('long-good', { issuer: 'root', ext: CA, long: true });
make('leaf-under-long-good', { issuer: 'long-good', ext: LEAF });

// [case, what the server shows (the first has the key), the extra CAs, the host asked for]
const CASES = [
  ['a chain to an extra root', ['leaf', 'middle'], ['root'], HOST],
  ['a leaf under an extra root', ['direct'], ['root'], HOST],
  ['another name', ['direct'], ['root'], 'db1.example.com'],
  ['no CA, the leaf alone', ['direct'], [], HOST],
  ['no CA, the leaf and the middle', ['leaf', 'middle'], [], HOST],
  ['no CA, the whole chain', ['leaf', 'middle', 'root'], [], HOST],
  ['the middle is missing', ['leaf'], ['root'], HOST],
  ['the middle is an extra CA beside the root', ['leaf'], ['middle', 'root'], HOST],
  ['only the middle is an extra CA', ['leaf'], ['middle'], HOST],
  ['only the middle is an extra CA, sent too', ['leaf', 'middle'], ['middle'], HOST],
  ['a certificate that signed itself, no CA', ['own-leaf'], [], HOST],
  ['a certificate that signed itself, as extra CA', ['own-leaf'], ['own-leaf'], HOST],
  ['a self-signed CA certificate, as extra CA', ['own-ca'], ['own-ca'], HOST],
  ['a self-signed CA certificate, no CA', ['own-ca'], [], HOST],
  ['a self-signed CA certificate, another name', ['own-ca'], ['own-ca'], 'db1.example.com'],
  ['an expired self-signed CA certificate, as extra CA', ['own-ca-past'], ['own-ca-past'], HOST],
  ['an expired leaf', ['past'], ['root'], HOST],
  ['a leaf that is not valid yet', ['later'], ['root'], HOST],
  ['an expired extra root', ['under-past'], ['root-past'], HOST],
  ['a root that does not say it is a CA', ['under-no-ca'], ['root-no-ca'], HOST],
  ['a root that says it is none', ['under-not-ca'], ['root-not-ca'], HOST],
  ['a root of path length 0, a middle below', ['leaf-short', 'middle-short'], ['root-short'], HOST],
  ['a root of path length 0, a leaf below', ['direct-short'], ['root-short'], HOST],
  ['a root that may not sign certificates', ['under-no-sign'], ['root-no-sign'], HOST],
  ['a root for clients only', ['under-client'], ['root-client'], HOST],
  ['a leaf for clients only', ['for-clients'], ['root'], HOST],
  ['an IPv4 address', ['address'], ['root'], '127.0.0.1'],
  ['an IPv6 address', ['address'], ['root'], '::1'],
  ['another address', ['address'], ['root'], '192.0.2.7'],
  ['an address for a certificate of names', ['direct'], ['root'], '127.0.0.1'],
  ['only a common name', ['cn-only'], ['root'], HOST],
  ['a star over a top name', ['star-com'], ['root'], 'example.com'],
  ['a star', ['star'], ['root'], HOST],
  ['a part of a label as star', ['part-star'], ['root'], HOST],
  ['a name outside what the root may sign', ['outside-bound'], ['root-bound'], HOST],
  ['an RSA key of 1024 bits', ['small-key'], ['root'], HOST],
  ['a CA certificate as leaf under a root', ['ca-as-leaf'], ['root'], HOST],
  ['a middle that may not sign certificates', ['leaf-no-sign', 'middle-no-sign'], ['root'], HOST],
  ['a leaf that may only sign lists', ['for-crl'], ['root'], HOST],
  ['a leaf for any use', ['for-any'], ['root'], HOST],
  ['a root that says nothing of itself', ['under-bare'], ['root-bare'], HOST],
  ['a self-signed certificate for clients only, as extra CA', ['own-client'], ['own-client'], HOST],
  ['a self-signed certificate that may only sign lists, as extra CA', ['own-crl'], ['own-crl'], HOST],
  ['a leaf of another kind of use', ['mail-type'], ['root'], HOST],
  ['an extension that has to be understood and is not', ['odd'], ['root'], HOST],
  ['the same in a self-signed certificate given as extra CA', ['own-odd'], ['own-odd'], HOST],
  ['a given root with an extension that has to be understood', ['under-odd-root'], ['root-bare-odd'], HOST],
  ['two CAs of one name, a leaf under the good one', ['leaf-of-good'], ['same-good', 'same-no-ca'], HOST],
  ['two CAs of one name, the good one second', ['leaf-of-good'], ['same-no-ca', 'same-good'], HOST],
  ['two CAs of one name, the signer says it is none', ['leaf-of-no-ca'], ['same-good', 'same-no-ca'], HOST],
  ['two CAs of one name, the signer may not sign', ['leaf-of-no-sign'], ['same-good', 'same-no-sign'], HOST],
  ['two CAs of one name, the signer is for clients', ['leaf-of-client'], ['same-good', 'same-client'], HOST],
  ['two CAs of one name, the signer has path length 0', ['leaf-of-short-middle', 'middle-of-short'], ['same-good', 'same-short'], HOST],
  ['two CAs of one name, the signer has an odd extension', ['leaf-of-odd'], ['same-good', 'same-odd'], HOST],
  ['an expired CA of the name of a signer that says it is none', ['leaf-of-no-ca'], ['same-past', 'same-no-ca'], HOST],
  ['an expired CA of the name of a signer that may not sign', ['leaf-of-no-sign'], ['same-past', 'same-no-sign'], HOST],
  ['an expired CA of the name of a signer for clients', ['leaf-of-client'], ['same-past', 'same-client'], HOST],
  ['an expired CA of the name of a signer of path length 0', ['leaf-of-short-middle', 'middle-of-short'], ['same-past', 'same-short'], HOST],
  ['two middles of one name, the good one first', ['leaf-of-twin', 'twin-good', 'twin-bad', 'middle-no-sign'], ['root'], HOST],
  ['two middles of one name, the bad one first', ['leaf-of-twin', 'twin-bad', 'twin-good', 'middle-no-sign'], ['root'], HOST],
  ['a middle with a serial number of 40 bytes that may not sign', ['leaf-under-long-no-sign', 'long-no-sign'], ['root'], HOST],
  ['a middle with a serial number of 40 bytes', ['leaf-under-long-good', 'long-good'], ['root'], HOST],
  ['the name of the CA in another string type', ['leaf-of-printable'], ['root-utf8'], HOST],
];

async function verdict([, shown, extra, host]) {
  let server;
  try {
    server = tls.createServer({
      cert: shown.map((name) => certs[name].pem).join(''), key: certs[shown[0]].key, ciphers: 'DEFAULT@SECLEVEL=0',
    }, (socket) => socket.on('error', () => {}).end());
  } catch (err) {
    return err.code;
  }
  server.on('tlsClientError', () => {});
  await new Promise((resolve) => { server.listen(0, '127.0.0.1', resolve); });
  const said = await new Promise((resolve) => {
    const socket = tls.connect({
      port: server.address().port, host: '127.0.0.1', ca: extra.length === 0 ? undefined : extra.map((name) => certs[name].pem),
      ...(net.isIP(host) === 0 ? { servername: host } : {}),
      checkServerIdentity: (_, cert) => tls.checkServerIdentity(host, cert),
    }, () => { resolve('ok'); socket.destroy(); });
    socket.on('error', (err) => resolve(err.code));
  });
  server.close();
  return said;
}

const [count, start, file] = process.argv.slice(2);
if (count !== undefined) {
  let seed = Number(start);
  const random = (below) => {
    seed = (seed * 48271) % 2147483647;
    return seed % below;
  };
  const some = (list, most) => [...new Set(Array.from({ length: random(most + 1) }, () => list[random(list.length)]))];
  // Each leaf with what may stand above it.
  const families = [
    ['leaf-of-good', 'leaf-of-no-ca', 'leaf-of-no-sign', 'leaf-of-client', 'leaf-of-odd', 'leaf-of-short-middle'],
    ['same-good', 'same-past', 'same-no-ca', 'same-no-sign', 'same-client', 'same-short', 'same-odd', 'middle-of-short'],
  ];
  const others = [
    ['leaf', 'direct', 'leaf-of-twin', 'leaf-short', 'leaf-no-sign', 'under-past', 'own-leaf', 'own-ca', 'leaf-of-printable'],
    ['root', 'middle', 'twin-good', 'twin-bad', 'middle-no-sign', 'root-past', 'root-short', 'middle-short', 'own-leaf',
      'own-ca', 'root-utf8', 'root-printable'],
  ];
  CASES.length = 0;
  for (let i = 0; i < Number(count); i += 1) {
    const [leaves, above] = random(2) === 0 ? families : others;
    CASES.push([`${i}`, [leaves[random(leaves.length)], ...some(above, 3)], some(above, 3), HOST]);
  }
}

const cases = [];
for (const one of CASES) {
  const [name, shown, extra, host] = one;
  cases.push({ name, shown, extra, host, node: await verdict(one) });
}
const used = new Set(CASES.flatMap(([, shown, extra]) => [...shown, ...extra]));
const keyed = new Set(CASES.map(([, shown]) => shown[0]));
const out = Object.fromEntries([...used].sort().map((name) => [name, keyed.has(name) ? certs[name] : { pem: certs[name].pem }]));
fs.writeFileSync(file ?? path.join(here, 'tls-cases.json'), `${JSON.stringify({ certificates: out, cases }, null, 1)}\n`);
fs.rmSync(work, { recursive: true });
if (count === undefined) for (const one of cases) console.log(`${one.node.padEnd(36)} ${one.name}`);
