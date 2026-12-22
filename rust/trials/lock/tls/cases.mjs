// Connects Node, rustls with ring and rustls with aws-lc-rs to the same servers, one per case, and prints one table.
// Usage: node cases.mjs TLS-PROGRAM [WORD], node being the version to compare with. Needs openssl 3.
import childProcess from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import tls from 'node:tls';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';

const run = promisify(childProcess.execFile);
const [program, only = ''] = process.argv.slice(2);
const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'tls-'));
const at = (name) => path.join(dir, name);
const env = { PATH: process.env.PATH, OPENSSL_CONF: '/dev/null' };
const openssl = (...args) => run('openssl', args, { env, cwd: dir });
const probe = fileURLToPath(new URL('./node-probe.mjs', import.meta.url));

const KEYS = {
  'rsa:1024': ['RSA', 'rsa_keygen_bits:1024'], 'rsa:2047': ['RSA', 'rsa_keygen_bits:2047'], 'rsa:2048': ['RSA', 'rsa_keygen_bits:2048'],
  'rsa:3072': ['RSA', 'rsa_keygen_bits:3072'], 'rsa:4096': ['RSA', 'rsa_keygen_bits:4096'], 'rsa:8192': ['RSA', 'rsa_keygen_bits:8192'],
  'rsa-pss': ['RSA-PSS', 'rsa_keygen_bits:2048'], p256: ['EC', 'ec_paramgen_curve:P-256'], p384: ['EC', 'ec_paramgen_curve:P-384'],
  p521: ['EC', 'ec_paramgen_curve:P-521'], k256: ['EC', 'ec_paramgen_curve:secp256k1'], ed25519: ['ED25519'], ed448: ['ED448'],
};
const made = new Map();
function key(kind) {
  if (!made.has(kind)) {
    const [algorithm, ...options] = KEYS[kind];
    const file = `${kind.replace(':', '')}.key`;
    made.set(kind, openssl('genpkey', '-algorithm', algorithm, ...options.flatMap((o) => ['-pkeyopt', o]), '-out', file).then(() => file));
  }
  return made.get(kind);
}
let count = 0;
const CA = ['basicConstraints=critical,CA:TRUE', 'keyUsage=critical,keyCertSign,cRLSign'];
const LEAF = ['subjectAltName=DNS:web1.example.com', 'basicConstraints=critical,CA:FALSE', 'keyUsage=critical,digitalSignature,keyEncipherment', 'extendedKeyUsage=serverAuth'];
// A certificate: { crt, key }. by null: signed by its own key. ext null: version 1. from and to are days from now.
async function cert(cn, { by = null, kind = 'p256', ext = LEAF, digest = null, from = -1, to = 30 } = {}) {
  count += 1;
  const n = `c${count}`;
  const keyFile = await key(kind);
  const own = by ?? { crt: null, key: keyFile };
  const day = (days) => new Date(Date.now() + days * 86400000).toISOString().replace(/[-:T]/g, '').slice(0, 14).concat('Z');
  await openssl('req', '-new', '-key', keyFile, '-subj', `/CN=${cn}`, '-out', `${n}.csr`);
  fs.mkdirSync(at(n));
  fs.writeFileSync(at(`${n}/index`), '');
  fs.writeFileSync(at(`${n}/index.attr`), 'unique_subject = no\n');
  fs.writeFileSync(at(`${n}/conf`), `[ca]\ndefault_ca=d\n[d]\ndatabase=${n}/index\nnew_certs_dir=${n}\nrand_serial=yes\npolicy=p\nemail_in_dn=no\n[p]\ncommonName=supplied\n[x]\n${(ext ?? []).join('\n')}\n`);
  await openssl('ca', '-batch', '-notext', '-config', `${n}/conf`, '-in', `${n}.csr`, '-out', `${n}.crt`, '-startdate', day(from), '-enddate', day(to),
    ...(digest === null ? (['ed25519', 'ed448'].includes((by?.kind) ?? kind) ? ['-md', 'null'] : ['-md', 'sha256']) : ['-md', digest]),
    ...(own.crt === null ? ['-selfsign', '-keyfile', keyFile] : ['-cert', own.crt, '-keyfile', own.key]),
    ...(ext === null ? [] : ['-extensions', 'x']));
  return { crt: `${n}.crt`, key: keyFile, kind };
}

const NAME = 'web1.example.com';
const cases = [];
const add = (group, label, make, extra = {}) => { if (`${group} ${label}`.includes(only)) cases.push({ group, label, make, ...extra }); };
const usual = {};
const plain = (args) => async () => ({ leaf: usual.leaf, ca: usual.ca, args });
const plainRsa = (args) => async () => ({ leaf: usual.rsa, ca: usual.ca, args });

for (const [label, flag] of [['1.0', '-tls1'], ['1.1', '-tls1_1'], ['1.2', '-tls1_2'], ['1.3', '-tls1_3']]) {
  add('version', `TLS ${label} only`, plainRsa([flag, '-cipher', 'ALL:@SECLEVEL=0']));
}
for (const name of ['ECDHE-RSA-AES128-GCM-SHA256', 'ECDHE-RSA-CHACHA20-POLY1305', 'ECDHE-RSA-AES256-SHA384', 'ECDHE-RSA-AES128-SHA', 'DHE-RSA-AES256-GCM-SHA384',
  'DHE-RSA-AES128-SHA', 'AES256-GCM-SHA384', 'AES128-SHA256', 'AES128-SHA', 'AES128-CCM', 'ECDHE-ARIA128-GCM-SHA256', 'ECDHE-RSA-CAMELLIA128-SHA256']) {
  add('cipher (TLS 1.2)', name, plainRsa(['-tls1_2', '-cipher', `${name}:@SECLEVEL=0`]));
}
for (const bits of [1024, 2048]) {
  add('key exchange', `DHE with a ${bits} bit group (TLS 1.2)`, async () => {
    const file = `dh${bits}.pem`;
    if (bits === 1024) {
      await openssl('genpkey', '-genparam', '-algorithm', 'DH', '-pkeyopt', 'dh_rfc5114:1', '-out', file);
    } else await openssl('genpkey', '-genparam', '-algorithm', 'DH', '-pkeyopt', 'group:ffdhe2048', '-out', file);
    return { leaf: usual.rsa, ca: usual.ca, args: ['-tls1_2', '-cipher', 'DHE-RSA-AES256-GCM-SHA384:@SECLEVEL=0', '-dhparam', file] };
  });
}
for (const group of ['X25519', 'P-256', 'P-384', 'P-521', 'X448', 'ffdhe2048']) add('key exchange', `${group} only (TLS 1.3)`, plain(['-tls1_3', '-groups', group]));
add('key exchange', 'P-521 only (TLS 1.2)', plain(['-tls1_2', '-groups', 'P-521']));
for (const group of ['X25519MLKEM768', 'SecP256r1MLKEM768']) add('key exchange', `${group} only (server is Node)`, plain([]), { node: { ecdhCurve: group } });

for (const kind of Object.keys(KEYS)) add('key of the certificate', kind, async () => ({ leaf: await cert(NAME, { by: usual.root, kind }), ca: usual.ca, args: ['-cipher', 'ALL:@SECLEVEL=0'] }));
for (const kind of ['rsa:1024', 'rsa:2048', 'p521', 'ed25519', 'rsa-pss']) {
  add('key of the CA', kind, async () => {
    const root = await cert('Example CA', { kind, ext: CA });
    return { leaf: await cert(NAME, { by: root }), ca: root.crt, args: ['-cipher', 'ALL:@SECLEVEL=0'] };
  });
}
for (const digest of ['md5', 'sha1', 'sha224', 'sha384', 'sha512']) {
  add('signature', `RSA with ${digest}`, async () => ({ leaf: await cert(NAME, { by: usual.rsaRoot, digest }), ca: usual.rsaRoot.crt, args: ['-cipher', 'ALL:@SECLEVEL=0'] }));
}
add('signature', 'ECDSA P-256 with sha384', async () => ({ leaf: await cert(NAME, { by: usual.root, digest: 'sha384' }), ca: usual.ca }));
add('signature', 'ECDSA P-256 with sha512', async () => ({ leaf: await cert(NAME, { by: usual.root, digest: 'sha512' }), ca: usual.ca }));
add('signature', 'ECDSA P-384 with sha256', async () => {
  const root = await cert('Example CA', { kind: 'p384', ext: CA });
  return { leaf: await cert(NAME, { by: root }), ca: root.crt };
});
add('signature', 'ECDSA P-256 with sha1', async () => ({ leaf: await cert(NAME, { by: usual.root, digest: 'sha1' }), ca: usual.ca, args: ['-cipher', 'ALL:@SECLEVEL=0'] }));
add('signature', 'the CA itself is signed with sha1', async () => {
  const root = await cert('Example CA', { kind: 'rsa:2048', ext: CA, digest: 'sha1' });
  return { leaf: await cert(NAME, { by: root }), ca: root.crt, args: ['-cipher', 'ALL:@SECLEVEL=0'] };
});

const san = (value) => LEAF.map((line) => (line.startsWith('subjectAltName') ? `subjectAltName=${value}` : line));
const noSan = LEAF.slice(1);
const named = (label, name, ext, cn = NAME) => add('name', label, async () => ({ leaf: await cert(cn, { by: usual.root, ext }), ca: usual.ca, name }));
named('no subjectAltName, the CN fits', NAME, noSan);
named('the subjectAltName is another host, the CN fits', NAME, san('DNS:web2.example.com'));
named('wildcard *.example.com', NAME, san('DNS:*.example.com'));
named('wildcard w*.example.com', NAME, san('DNS:w*.example.com'));
named('wildcard *.example.com for a.b.example.com', 'a.b.example.com', san('DNS:*.example.com'));
named('short name db', 'db', san('DNS:db'));
named('name with an underscore', 'my_db.example.com', san('DNS:my_db.example.com'));
named('upper case in the certificate', NAME, san('DNS:WEB1.Example.com'));
named('address 192.0.2.10, IP in the subjectAltName', '192.0.2.10', san('IP:192.0.2.10'));
named('address 192.0.2.10, only as DNS in the subjectAltName', '192.0.2.10', san('DNS:192.0.2.10'));
named('address 192.0.2.10, only in the CN', '192.0.2.10', noSan, '192.0.2.10');
named('address 192.0.2.10, no IP in the certificate', '192.0.2.10', LEAF);
named('address 2001:db8::10, IP in the subjectAltName', '2001:db8::10', san('IP:2001:db8::10'));

const trust = (label, make) => add('trust', label, make);
trust('no CA given', async () => ({ leaf: usual.leaf, ca: null }));
trust('self-signed, CA:TRUE (openssl req -x509), given as CA', async () => {
  const leaf = await cert(NAME, { ext: ['subjectAltName=DNS:web1.example.com', 'basicConstraints=critical,CA:TRUE'] });
  return { leaf, ca: leaf.crt };
});
trust('the same, for another host', async () => {
  const leaf = await cert(NAME, { ext: ['subjectAltName=DNS:web2.example.com', 'basicConstraints=critical,CA:TRUE'] });
  return { leaf, ca: leaf.crt };
});
trust('the same, expired', async () => {
  const leaf = await cert(NAME, { ext: ['subjectAltName=DNS:web1.example.com', 'basicConstraints=critical,CA:TRUE'], from: -30, to: -1 });
  return { leaf, ca: leaf.crt };
});
trust('the same, not given as CA', async () => ({ leaf: await cert(NAME, { ext: ['subjectAltName=DNS:web1.example.com', 'basicConstraints=critical,CA:TRUE'] }), ca: null }));
trust('self-signed, CA:FALSE, given as CA', async () => { const leaf = await cert(NAME); return { leaf, ca: leaf.crt }; });
trust('self-signed, no basicConstraints, given as CA', async () => { const leaf = await cert(NAME, { ext: ['subjectAltName=DNS:web1.example.com'] }); return { leaf, ca: leaf.crt }; });
trust('self-signed, version 1, no extension, given as CA', async () => { const leaf = await cert(NAME, { ext: null }); return { leaf, ca: leaf.crt }; });
trust('a leaf of a CA, the leaf given as CA', async () => ({ leaf: usual.leaf, ca: usual.leaf.crt }));
trust('version 1 certificate of the server', async () => ({ leaf: await cert(NAME, { by: usual.root, ext: null }), ca: usual.ca }));
trust('version 1 CA', async () => { const root = await cert('Example CA', { ext: null }); return { leaf: await cert(NAME, { by: root }), ca: root.crt }; });
trust('CA without basicConstraints', async () => { const root = await cert('Example CA', { ext: ['subjectKeyIdentifier=hash'] }); return { leaf: await cert(NAME, { by: root }), ca: root.crt }; });
trust('CA with CA:FALSE', async () => { const root = await cert('Example CA', { ext: ['basicConstraints=critical,CA:FALSE'] }); return { leaf: await cert(NAME, { by: root }), ca: root.crt }; });
trust('CA expired', async () => { const root = await cert('Example CA', { ext: CA, from: -30, to: -1 }); return { leaf: await cert(NAME, { by: root }), ca: root.crt }; });
trust('certificate expired', async () => ({ leaf: await cert(NAME, { by: usual.root, from: -30, to: -1 }), ca: usual.ca }));
trust('certificate not valid yet', async () => ({ leaf: await cert(NAME, { by: usual.root, from: 5 }), ca: usual.ca }));
const middle = async () => {
  const inter = await cert('Example intermediate', { by: usual.root, ext: CA });
  return { inter, leaf: await cert(NAME, { by: inter }) };
};
trust('intermediate sent by the server', async () => { const { inter, leaf } = await middle(); return { leaf, ca: usual.ca, args: ['-cert_chain', inter.crt] }; });
trust('intermediate not sent', async () => { const { leaf } = await middle(); return { leaf, ca: usual.ca }; });
trust('only the intermediate given as CA', async () => { const { inter, leaf } = await middle(); return { leaf, ca: inter.crt }; });
trust('no extendedKeyUsage', async () => ({ leaf: await cert(NAME, { by: usual.root, ext: LEAF.slice(0, 3) }), ca: usual.ca }));
trust('extendedKeyUsage clientAuth only', async () => ({ leaf: await cert(NAME, { by: usual.root, ext: [...LEAF.slice(0, 3), 'extendedKeyUsage=clientAuth'] }), ca: usual.ca }));
trust('an unknown critical extension', async () => ({ leaf: await cert(NAME, { by: usual.root, ext: [...LEAF, '1.2.3.4=critical,ASN1:NULL'] }), ca: usual.ca }));
trust('CA limited to example.com, host inside', async () => { const root = await cert('Example CA', { ext: [...CA, 'nameConstraints=critical,permitted;DNS:example.com'] }); return { leaf: await cert(NAME, { by: root }), ca: root.crt }; });
trust('CA limited to example.org, host outside', async () => { const root = await cert('Example CA', { ext: [...CA, 'nameConstraints=critical,permitted;DNS:example.org'] }); return { leaf: await cert(NAME, { by: root }), ca: root.crt }; });

add('server', 'asks for a client certificate, takes none', plain(['-verify', '1', '-CAfile', 'ROOT']));
add('server', 'needs a client certificate', plain(['-Verify', '1', '-CAfile', 'ROOT', '-verify_return_error']));
add('server', 'needs a client certificate (TLS 1.2)', plain(['-tls1_2', '-Verify', '1', '-CAfile', 'ROOT', '-verify_return_error']));
add('server', 'no extended master secret (TLS 1.2, server is Node)', plain([]), { node: { secureOptions: 1, maxVersion: 'TLSv1.2' } });
add('server', 'offers only the protocol h2 (ALPN)', plain(['-alpn', 'h2']));
add('server', 'ends the connection without close_notify (server is Node)', plain([]), { node: { cut: true } });
add('server', 'the same with TLS 1.2 (server is Node)', plain([]), { node: { cut: true, maxVersion: 'TLSv1.2' } });
add('server', 'speaks plain HTTP', plain([]), { http: true });

const freePort = () => new Promise((resolve) => { const s = net.createServer().listen(0, '127.0.0.1', () => { const { port } = s.address(); s.close(() => resolve(port)); }); });
const up = (port) => new Promise((resolve) => {
  const again = (left) => net.connect(port, '127.0.0.1').on('connect', function on() { this.destroy(); resolve(true); })
    .on('error', () => (left === 0 ? resolve(false) : setTimeout(again, 50, left - 1)));
  again(60);
});
const REPLY = `HTTP/1.0 200 OK\r\n\r\n${'x'.repeat(1000)}`;
async function serve(one, { leaf, args = [] }) {
  const port = await freePort();
  if (one.http || one.node) {
    const server = one.http
      ? net.createServer((s) => { s.on('error', () => {}); s.once('data', () => s.end('HTTP/1.0 400 Bad Request\r\n\r\n')); })
      : tls.createServer({ ...one.node, cert: fs.readFileSync(at(leaf.crt)), key: fs.readFileSync(at(leaf.key)) }, (s) => {
        s.on('error', () => {});
        s.once('data', () => (one.node.cut ? s.write(REPLY, () => setTimeout(() => s._parent?.destroy() ?? s._handle.close(), 50)) : s.end(REPLY)));
      });
    if (one.node?.cut) server.on('connection', (raw) => { raw.on('error', () => {}); });
    await new Promise((resolve) => { server.on('tlsClientError', () => {}).listen(port, '127.0.0.1', resolve); });
    return { port, stop: () => server.close() };
  }
  const words = args.map((word) => (word === 'ROOT' ? usual.ca : word));
  const child = childProcess.spawn('openssl', ['s_server', '-accept', `127.0.0.1:${port}`, '-cert', leaf.crt, '-key', leaf.key, '-www', '-quiet', ...words],
    { cwd: dir, env, stdio: ['ignore', 'ignore', 'pipe'] });
  let errors = '';
  child.stderr.on('data', (data) => { errors += data; });
  if (!await up(port)) throw new Error(`the server did not start: ${errors.slice(0, 300)}`);
  return { port, stop: () => child.kill('SIGKILL') };
}

const ask = async (file, args) => {
  try { return JSON.parse((await run(file, args, { env: { PATH: process.env.PATH } })).stdout); } catch (err) { return { ok: false, error: `crash ${err.message.slice(0, 80)}` }; }
};
async function tryCase(one) {
  try {
    const it = await one.make();
    const { port, stop } = await serve(one, it);
    const name = it.name ?? NAME;
    const address = `127.0.0.1:${port}`;
    const ca = it.ca === null ? '-' : at(it.ca);
    const said = {
      node: await ask(process.execPath, [probe, address, name, ca]),
      ring: await ask(program, ['connect', 'ring', address, name, ca]),
      aws: await ask(program, ['connect', 'aws', address, name, ca]),
      own: await ask(program, ['connect', 'aws', address, name, ca, 'own']),
    };
    stop();
    return { ...one, said };
  } catch (err) {
    return { ...one, broken: (err.stderr ?? err.message).trim().split('\n').at(-1) };
  }
}

usual.root = await cert('Example CA', { ext: CA });
usual.rsaRoot = await cert('Example RSA CA', { ext: CA, kind: 'rsa:2048' });
usual.ca = usual.root.crt;
usual.leaf = await cert(NAME, { by: usual.root });
usual.rsa = await cert(NAME, { by: usual.root, kind: 'rsa:2048' });
const results = new Array(cases.length);
let nextCase = 0;
await Promise.all(Array.from({ length: 6 }, async () => {
  for (let i = nextCase; i < cases.length; i = nextCase) { nextCase += 1; results[i] = await tryCase(cases[i]); }
}));
const cell = (said) => {
  if (!said.ok) return `no: ${said.error.replace('invalid peer certificate: ', '').replace(/ ?[{:;,(].*/, '')}`;
  return `${said.version.replace('TLSv1_', 'TLSv1.')} ${said.cipher.replace('TLS13_', 'TLS_')} ${said.group ?? '-'}${said.end === 'closed' ? '' : `, end: ${said.end}`}${said.bytes > 0 ? '' : ', no reply'}`;
};
console.log(`Node ${process.version}, OpenSSL ${process.versions.openssl}; server: ${(await openssl('version')).stdout.trim()}\n`);
console.log('| | Case | Node | rustls, ring | rustls, aws-lc-rs | with own.rs |\n| --- | --- | --- | --- | --- | --- |');
const word = (said) => (said.ok && said.bytes > 0 ? `yes ${said.end}` : 'no');
for (const { group, label, said, broken } of results) {
  if (broken) { console.log(`| ? | ${group}: ${label} | NOT TRIED: ${broken} | | | |`); continue; }
  const mark = word(said.node) === word(said.aws) ? '' : 'DIFF';
  console.log(`| ${mark} | ${group}: ${label} | ${cell(said.node)} | ${cell(said.ring)} | ${cell(said.aws)} | ${word(said.own) === word(said.aws) ? 'same' : cell(said.own)} |`);
}
fs.rmSync(dir, { recursive: true, force: true });
process.exit(0);
