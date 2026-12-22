// Compares with Node: the built-in CAs, the files that a listener takes, and the decoders. Usage: node more.mjs TLS-PROGRAM
import childProcess from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { Readable, pipeline } from 'node:stream';
import tls from 'node:tls';
import zlib from 'node:zlib';

const [program] = process.argv.slice(2);
const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'more-'));
const at = (name) => path.join(dir, name);
const rust = (...args) => {
  const { stdout, stderr } = childProcess.spawnSync(program, args, { encoding: 'utf8', maxBuffer: 1 << 26 });
  try { return JSON.parse(stdout); } catch { return { ok: false, error: `crash: ${stderr.slice(0, 200)}` }; }
};
const openssl = (...args) => childProcess.execFileSync('openssl', args, { cwd: dir, env: { PATH: process.env.PATH, OPENSSL_CONF: '/dev/null' }, stdio: 'pipe' });

// The key of a CA as webpki-roots has it: the inside of the outer SEQUENCE.
const inside = (der) => der.subarray(der[1] < 128 ? 2 : 2 + (der[1] & 127)).toString('hex');
const ours = new Map(tls.rootCertificates.map((pem) => new crypto.X509Certificate(pem)).map((c) => [inside(c.publicKey.export({ type: 'spki', format: 'der' })), c]));
const theirs = new Set(rust('roots').map((r) => r.key));
console.log(`built-in CAs: Node ${ours.size} keys, webpki-roots ${theirs.size}`);
for (const [key, c] of ours) if (!theirs.has(key)) console.log(`  only in Node: ${c.subject.replaceAll('\n', ', ')}, until ${c.validTo}`);
console.log(`  only in webpki-roots: ${[...theirs].filter((key) => !ours.has(key)).length}\n`);

console.log('| Files of a listener | Node | rustls, ring | rustls, aws-lc-rs |\n| --- | --- | --- | --- |');
const keys = {
  'RSA 2048, PKCS#8': ['genpkey', '-algorithm', 'RSA', '-pkeyopt', 'rsa_keygen_bits:2048'],
  'RSA 2048, PKCS#1': ['rsa', '-in', '1.key', '-traditional'],
  'RSA 1024': ['genpkey', '-algorithm', 'RSA', '-pkeyopt', 'rsa_keygen_bits:1024'],
  'RSA 4096': ['genpkey', '-algorithm', 'RSA', '-pkeyopt', 'rsa_keygen_bits:4096'],
  'RSA 8192': ['genpkey', '-algorithm', 'RSA', '-pkeyopt', 'rsa_keygen_bits:8192'],
  'EC P-256, PKCS#8': ['genpkey', '-algorithm', 'EC', '-pkeyopt', 'ec_paramgen_curve:P-256'],
  'EC P-256, SEC1 with a parameters block': ['ecparam', '-name', 'prime256v1', '-genkey'],
  'EC P-384': ['genpkey', '-algorithm', 'EC', '-pkeyopt', 'ec_paramgen_curve:P-384'],
  'EC P-521': ['genpkey', '-algorithm', 'EC', '-pkeyopt', 'ec_paramgen_curve:P-521'],
  Ed25519: ['genpkey', '-algorithm', 'ED25519'],
};
const nodeTakes = (cert, key) => {
  try { tls.createSecureContext({ cert: fs.readFileSync(at(cert)), key: fs.readFileSync(at(key)) }); return { ok: true }; } catch (err) { return { ok: false, error: err.code ?? err.message }; }
};
const show = (said) => (said.ok ? 'works' : `refused: ${said.error}`);
const pair = (label, cert, key) => console.log(`| ${label} | ${show(nodeTakes(cert, key))} | ${show(rust('server', 'ring', at(cert), at(key)))} | ${show(rust('server', 'aws', at(cert), at(key)))} |`);
let n = 0;
for (const [label, words] of Object.entries(keys)) {
  n += 1;
  openssl(...words, '-out', `${n}.key`);
  openssl('req', '-x509', '-key', `${n}.key`, '-subj', '/CN=web1.example.com', '-days', '2', '-addext', 'subjectAltName=DNS:web1.example.com', '-out', `${n}.crt`);
  pair(label, `${n}.crt`, `${n}.key`);
}
openssl('pkcs8', '-topk8', '-in', '1.key', '-out', 'locked.key', '-passout', 'pass:made-up');
pair('a key with a password', '1.crt', 'locked.key');
pair('a key of another certificate', '1.crt', '4.key');
pair('a file without a certificate', '1.key', '1.key');

// As DECODERS of src/kinds/engines/http.js.
const { constants: z } = zlib;
const GZIP = { flush: z.Z_SYNC_FLUSH, finishFlush: z.Z_SYNC_FLUSH };
const NODE = {
  gzip: () => zlib.createGunzip(GZIP),
  deflate: () => zlib.createInflate(GZIP),
  br: () => zlib.createBrotliDecompress({ flush: z.BROTLI_OPERATION_FLUSH, finishFlush: z.BROTLI_OPERATION_FLUSH }),
  zstd: () => zlib.createZstdDecompress({ flush: z.ZSTD_e_continue, finishFlush: z.ZSTD_e_end }),
};
const MAX = 1 << 20;
async function nodeDecodes(coding, bytes) {
  const pieces = [];
  let size = 0;
  let error = null;
  try {
    for await (const piece of pipeline(Readable.from([bytes]), NODE[coding](), () => {})) {
      pieces.push(piece);
      size += piece.length;
      if (size >= MAX) break;
    }
  } catch (err) { error = err.code ?? err.message; }
  const all = Buffer.concat(pieces).subarray(0, MAX);
  return { ok: error === null, bytes: all.length, sum: all.reduce((sum, b) => (Math.imul(sum, 31) + b) >>> 0, 0), error };
}
const text = Buffer.from(Array.from({ length: 4000 }, (_, i) => `{"line":${i},"text":"${crypto.createHash('sha256').update(String(i)).digest('hex')}"}`).join('\n'));
const pack = {
  gzip: (b) => zlib.gzipSync(b),
  deflate: (b) => zlib.deflateSync(b),
  br: (b) => zlib.brotliCompressSync(b, { params: { [z.BROTLI_PARAM_QUALITY]: 5 } }),
  zstd: (b) => zlib.zstdCompressSync(b),
};
const zstdWith = (b, params) => zlib.zstdCompressSync(b, { params });
const inputs = (coding) => {
  const whole = pack[coding](text);
  return {
    whole, empty: pack[coding](Buffer.alloc(0)), 'no bytes at all': Buffer.alloc(0), 'cut in the middle': whole.subarray(0, whole.length >> 1),
    'cut before the last byte': whole.subarray(0, -1), 'a byte changed': Buffer.concat([whole.subarray(0, 5000), Buffer.from([whole[5000] ^ 255]), whole.subarray(5001)]),
    'other bytes after the end': Buffer.concat([whole, Buffer.from('tail')]), 'two parts, one after the other': Buffer.concat([whole, pack[coding](Buffer.from('second'))]),
    '1 GB of zeros (stops at 1 MB)': fs.readFileSync(at(`zeros.${coding}`)), 'not packed at all': Buffer.from('{"plain":true}'),
    ...(coding === 'zstd' ? {
      'with a check sum': zstdWith(text, { [z.ZSTD_c_checksumFlag]: 1 }), 'level 19': zstdWith(text, { [z.ZSTD_c_compressionLevel]: 19 }),
      'window of 128 MB': zstdWith(text, { [z.ZSTD_c_windowLog]: 27, [z.ZSTD_c_contentSizeFlag]: 0, [z.ZSTD_c_enableLongDistanceMatching]: 1 }),
      'wrong check sum': (() => { const b = zstdWith(text, { [z.ZSTD_c_checksumFlag]: 1 }); b[b.length - 1] ^= 1; return b; })(),
    } : {}),
  };
};
const zeros = Buffer.alloc(1 << 30);
await Promise.all(Object.keys(pack).map((coding) => new Promise((resolve, reject) => {
  const level = { gzip: { level: 1 }, deflate: { level: 1 }, br: { params: { [z.BROTLI_PARAM_QUALITY]: 1 } }, zstd: {} }[coding];
  zlib[{ gzip: 'gzip', deflate: 'deflate', br: 'brotliCompress', zstd: 'zstdCompress' }[coding]](zeros, level, (err, out) => {
    if (err) { reject(err); return; }
    fs.writeFileSync(at(`zeros.${coding}`), out);
    resolve();
  });
})));
console.log('\n| | Coding | Input | Node | Rust |\n| --- | --- | --- | --- | --- |');
for (const coding of Object.keys(pack)) {
  for (const [label, bytes] of Object.entries(inputs(coding))) {
    fs.writeFileSync(at('in'), bytes);
    const [node, other] = [await nodeDecodes(coding, bytes), rust('decode', coding, at('in'), String(MAX))];
    const same = node.ok === other.ok && node.bytes === other.bytes && node.sum === other.sum;
    const cell = (said) => `${said.bytes ?? 0} bytes${said.ok ? '' : `, ${said.error}`}`;
    console.log(`| ${same ? '' : 'DIFF'} | ${coding} | ${label} | ${cell(node)} | ${cell(other)} |`);
  }
}
fs.rmSync(dir, { recursive: true, force: true });
