// Writes random host names with the names of a certificate, and whether tls.checkServerIdentity of Node takes them:
// [host, DNS names, IP addresses, yes or no] in one JSON list. The same seed gives the same cases.
//
//   node rust/crates/base/tests/data/make-tls-name-cases.mjs [count] [seed] [file]
//
// Without arguments it writes the 4,000 cases of tls-name-cases.json.gz, which the tests read. To compare many more:
//
//   node rust/crates/base/tests/data/make-tls-name-cases.mjs 500000 7 /tmp/names.gz
//   KSP_TLS_NAME_CASES=/tmp/names.gz cargo test --release -p ksp-base tls::name
import fs from 'node:fs';
import path from 'node:path';
import tls from 'node:tls';
import zlib from 'node:zlib';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const count = Number(process.argv[2] ?? 4000);
let seed = Number(process.argv[3] ?? 1);
const out = process.argv[4] ?? path.join(here, 'tls-name-cases.json.gz');

const random = () => {
  seed = (seed * 48271) % 2147483647;
  return seed / 2147483647;
};
const pick = (list) => list[Math.floor(random() * list.length)];
const some = (least, most, make) => Array.from({ length: least + Math.floor(random() * (most - least + 1)) }, make);

const LABELS = ['a', 'b', 'db1', 'web1', 'A', 'Web1', 'com', 'example', '1', '127', '0', '01', '0x1f', '', 'a_b', 'a-', 'xn--bcher-kva'];
const STARS = ['*', '*', 'a*', '*1', 'w*b1', '**', 'xn--*'];
const name = (labels) => some(1, 4, () => pick(labels)).join('.') + pick(['', '', '', '', '.']);
const ADDRESSES = ['127.0.0.1', '192.0.2.7', '192.0.2.10', '::1', '2001:db8::1', '2001:DB8:0:0:0:0:0:1', '::ffff:192.0.2.7'];
const HOSTS = [...ADDRESSES, '[::1]', '[2001:db8::1]', '127.1', '0x7f.0.0.1', '192.0.2.07', '3232235521', 'fe80::1%eth0',
  '[127.0.0.1]', 'a b', 'a%41.example.com', 'a/b', 'bücher.example.com', 'a.example.com:443', ''];
// What a certificate holds for an address, as Node writes it in subjectaltname.
const SAN_ADDRESSES = ['127.0.0.1', '192.0.2.7', '192.0.2.10', '0:0:0:0:0:0:0:1', '2001:DB8:0:0:0:0:0:1', '0:0:0:0:0:FFFF:C000:0207'];

const cases = [];
while (cases.length < count) {
  const san = some(0, 3, () => {
    if (random() < 0.3) return name(STARS) .split('.').concat(some(0, 3, () => pick(LABELS))).join('.');
    return name(LABELS);
  });
  const ips = random() < 0.3 ? some(1, 2, () => pick(SAN_ADDRESSES)) : [];
  let host;
  const kind = random();
  if (kind < 0.15) host = pick(HOSTS);
  else if (kind < 0.55 && san.length > 0) {
    // Near a name of the certificate: each star filled in, sometimes a label changed or the letters' case.
    host = pick(san).replace(/\*+/g, () => pick(['', 'a', 'web', 'a.b', '1', 'xn--']));
    if (random() < 0.2) host = host.toUpperCase();
    if (random() < 0.2) host = `${host}.`;
    if (random() < 0.1) host = `${pick(LABELS)}.${host}`;
  } else host = name(LABELS);
  const altNames = [...san.map((n) => `DNS:${n}`), ...ips.map((ip) => `IP Address:${ip}`)].join(', ');
  const takes = tls.checkServerIdentity(host, { subject: {}, subjectaltname: altNames }) === undefined;
  cases.push([host, san, ips, takes]);
}
fs.writeFileSync(out, zlib.gzipSync(JSON.stringify(cases), { level: 9 }));
console.log(`${cases.length} cases, ${cases.filter((c) => c[3]).length} taken`);
