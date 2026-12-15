import crypto from 'node:crypto';

// Certificates for the TLS stand-ins, built in the test without any program: an EC P-256 key, a certificate written in
// DER by hand and signed with node:crypto, by its own key (self-signed) or by the key of a made-up CA (caSigned).

function length(n) {
  if (n < 0x80) return Buffer.from([n]);
  const bytes = [];
  for (let v = n; v > 0; v >>= 8) bytes.unshift(v & 0xff);
  return Buffer.from([0x80 | bytes.length, ...bytes]);
}

const tlv = (tag, ...parts) => {
  const body = Buffer.concat(parts);
  return Buffer.concat([Buffer.from([tag]), length(body.length), body]);
};
const seq = (...parts) => tlv(0x30, ...parts);
const set = (...parts) => tlv(0x31, ...parts);
const oid = (...bytes) => tlv(0x06, Buffer.from(bytes));
const utf8 = (text) => tlv(0x0c, Buffer.from(text, 'utf8'));
const octets = (buffer) => tlv(0x04, buffer);
const bits = (buffer) => tlv(0x03, Buffer.from([0]), buffer);

function utcTime(date) {
  const pad = (n) => String(n).padStart(2, '0');
  const text = `${pad(date.getUTCFullYear() % 100)}${pad(date.getUTCMonth() + 1)}${pad(date.getUTCDate())}`
    + `${pad(date.getUTCHours())}${pad(date.getUTCMinutes())}${pad(date.getUTCSeconds())}Z`;
  return tlv(0x17, Buffer.from(text, 'ascii'));
}

const ECDSA_SHA256 = seq(oid(0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02));
const ATTRIBUTES = { CN: oid(0x55, 0x04, 0x03), O: oid(0x55, 0x04, 0x0a), OU: oid(0x55, 0x04, 0x0b) };
const SUBJECT_ALT_NAME = oid(0x55, 0x1d, 0x11);
const BASIC_CONSTRAINTS = oid(0x55, 0x1d, 0x13);
const DAY_MS = 86400000;

// A name in DER from a list of [attribute, text] pairs, CN, O or OU, one relative name each, in the order given.
const nameOf = (pairs) => seq(...pairs.map(([attribute, text]) => set(seq(ATTRIBUTES[attribute], utf8(text)))));

const CA_CONSTRAINTS = seq(BASIC_CONSTRAINTS, tlv(0x01, Buffer.from([0xff])), octets(seq(tlv(0x01, Buffer.from([0xff])))));
const altName = (dnsName) => seq(SUBJECT_ALT_NAME, octets(seq(tlv(0x82, Buffer.from(dnsName, 'ascii')))));
// The subject alternative name of a certificate for an IPv4 address: its four bytes.
const altIp = (ip) => seq(SUBJECT_ALT_NAME, octets(seq(tlv(0x87, Buffer.from(ip.split('.').map(Number))))));
const IPV4 = /^\d{1,3}(?:\.\d{1,3}){3}$/;

// { cert, key } as PEM texts: a new key, and a certificate for it in DER for the subject and the issuer given as
// [attribute, text] pairs, valid from notBefore to notAfter (dates from 1950 to 2049), with the extensions given,
// signed with signingKey, or with its own key when that is null.
function certificate({
  subject, issuer, notBefore, notAfter, extensions, signingKey = null,
}) {
  const { publicKey, privateKey } = crypto.generateKeyPairSync('ec', { namedCurve: 'prime256v1' });
  const tbs = seq(
    tlv(0xa0, tlv(0x02, Buffer.from([2]))),
    tlv(0x02, Buffer.concat([Buffer.from([0x01]), crypto.randomBytes(8)])),
    ECDSA_SHA256,
    nameOf(issuer),
    seq(utcTime(notBefore), utcTime(notAfter)),
    nameOf(subject),
    publicKey.export({ type: 'spki', format: 'der' }),
    tlv(0xa3, seq(...extensions)),
  );
  const signature = crypto.sign('sha256', tbs, { key: signingKey ?? privateKey, dsaEncoding: 'der' });
  const der = seq(tbs, ECDSA_SHA256, bits(signature));
  const lines = der.toString('base64').match(/.{1,64}/g).join('\n');
  return {
    cert: `-----BEGIN CERTIFICATE-----\n${lines}\n-----END CERTIFICATE-----\n`,
    key: privateKey.export({ type: 'pkcs8', format: 'pem' }),
  };
}

// { cert, key } as PEM texts: a certificate that signs itself, for the subject given as [attribute, text] pairs, valid
// from notBefore to notAfter (dates from 1950 to 2049), its basic constraints those of a CA, so it stands for a proxy's
// root CA as well as for a server, and with dnsName as its one subject alternative name when given.
export function testCertificate({ subject, notBefore, notAfter, dnsName = null }) {
  return certificate({
    subject, issuer: subject, notBefore, notAfter, extensions: dnsName === null ? [CA_CONSTRAINTS] : [CA_CONSTRAINTS, altName(dnsName)],
  });
}

// { cert, key } as PEM texts, for the DNS name given, valid from a day ago to a day from now.
export function selfSigned(dnsName = 'localhost') {
  const now = Date.now();
  return testCertificate({
    subject: [['CN', dnsName]], notBefore: new Date(now - DAY_MS), notAfter: new Date(now + DAY_MS), dnsName,
  });
}

// { caCert, cert, key } as PEM texts, as a proxy that signs TLS with its own root CA makes them: caCert a new made-up
// root CA named Proxy Root CA, cert a server certificate for the DNS name given, signed by that CA, and key the private
// key of cert. Both are valid from a day ago to a day from now. A client trusts a server that shows cert only when it
// trusts caCert. A name that is an IPv4 address becomes an address in the certificate, not a DNS name.
export function caSigned(dnsName = 'localhost') {
  const now = Date.now();
  const valid = { notBefore: new Date(now - DAY_MS), notAfter: new Date(now + DAY_MS) };
  const root = [['O', 'Example Proxy'], ['CN', 'Proxy Root CA']];
  const ca = testCertificate({ subject: root, ...valid });
  const server = certificate({
    subject: [['CN', dnsName]], issuer: root, ...valid, extensions: [IPV4.test(dnsName) ? altIp(dnsName) : altName(dnsName)], signingKey: ca.key,
  });
  return { caCert: ca.cert, ...server };
}
