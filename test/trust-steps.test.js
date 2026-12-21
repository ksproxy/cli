import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import tls from 'node:tls';
import {
  TrustError, applyExtraCas, readExtraCas, trustExtraCas,
} from '../src/trust.js';
import { testCertificate } from './fixtures/self-signed.js';
import { tempDir } from './temp.js';

// The extra CAs in more than one step, on the real tls module of this process, as a host that runs starts in one process sets them:
// each start of a project adds the CAs of its files to those that are there. This file changes Node's default CA list
// for real, in a process of its own, and puts it back at the end.
const originalCAs = tls.getCACertificates('default');
after(() => tls.setDefaultCACertificates(originalCAs));

const DAY_MS = 86400000;
const fingerprints = (pems) => pems.map((pem) => new crypto.X509Certificate(pem).fingerprint256).sort();

// A server certificate for localhost that is its own CA, with the organisation given, so that two of them have two
// names: { cert, key }.
function ownCa(organisation) {
  const now = Date.now();
  return testCertificate({
    subject: [['O', organisation], ['CN', 'localhost']],
    notBefore: new Date(now - DAY_MS),
    notAfter: new Date(now + DAY_MS),
    dnsName: 'localhost',
  });
}

// Whether a plain tls.connect, which names no CA, trusts a TLS server on 127.0.0.1 with the certificate given: true, or
// the code of the error.
async function connects({ cert, key }) {
  const server = tls.createServer({ cert, key }, (socket) => socket.end());
  await new Promise((resolve) => {
    server.listen(0, '127.0.0.1', resolve);
  });
  try {
    return await new Promise((resolve) => {
      const socket = tls.connect({ host: '127.0.0.1', port: server.address().port, servername: 'localhost' });
      socket.once('secureConnect', () => {
        resolve(socket.authorized);
        socket.destroy();
      });
      socket.once('error', (err) => resolve(err.code));
    });
  } finally {
    await new Promise((resolve) => {
      server.close(resolve);
    });
  }
}

test('the real tls module takes extra CAs in more than one step: a later step adds and keeps the first, adds no CA twice, and a bad file changes nothing', async () => {
  const shop = ownCa('Shop Proxy');
  const ops = ownCa('Ops Proxy');
  const dir = tempDir('ks-trust-steps-');
  fs.writeFileSync(path.join(dir, 'shop.pem'), shop.cert);
  fs.writeFileSync(path.join(dir, 'ops.pem'), ops.cert);
  fs.writeFileSync(path.join(dir, 'empty.pem'), '');
  const entry = (name) => ({ written: `~/certs/${name}`, path: path.join(dir, name) });
  const step = (names) => applyExtraCas(names.map(entry), { say: () => {}, now: new Date(), more: true });
  const unknown = 'DEPTH_ZERO_SELF_SIGNED_CERT';
  assert.equal(await connects(shop), unknown);
  assert.equal(await connects(ops), unknown);

  const first = step(['shop.pem']);
  assert.deepEqual(first.before, originalCAs);
  assert.equal(await connects(shop), true);
  assert.equal(await connects(ops), unknown);

  const second = step(['shop.pem', 'ops.pem']);
  // The CAs of before the first step, for a bundle that holds what Node trusts without the extra CAs.
  assert.deepEqual(second.before, originalCAs);
  assert.deepEqual(fingerprints(second.certificates.map((certificate) => certificate.pem)), fingerprints([shop.cert, ops.cert]));
  assert.equal(await connects(shop), true);
  assert.equal(await connects(ops), true);
  const both = fingerprints(tls.getCACertificates('default'));
  assert.deepEqual(both, fingerprints([...originalCAs, shop.cert, ops.cert]));

  // A bad file and a file whose CA is there already change nothing.
  assert.throws(() => step(['ops.pem', 'empty.pem']), (err) => err instanceof TrustError && err.message === 'extra CA file ~/certs/empty.pem: holds no certificate');
  assert.deepEqual(step(['ops.pem']).before, originalCAs);
  assert.deepEqual(fingerprints(tls.getCACertificates('default')), both);
  // Without more, a later step is still refused, and changes nothing.
  assert.throws(() => trustExtraCas(readExtraCas([entry('ops.pem')])), (err) => err instanceof TrustError && err.message === 'extra CAs were already set');
  assert.deepEqual(fingerprints(tls.getCACertificates('default')), both);
  assert.equal(await connects(shop), true);
  assert.equal(await connects(ops), true);
});
