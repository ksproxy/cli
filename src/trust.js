import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import tls from 'node:tls';
import { writeFileAtomic } from './paths.js';

// The extra CA files of the inventory: the certificates of a proxy that signs TLS with its own root CA, trusted by
// every TLS connection of this process on top of the usual CAs. Nothing here imports a kind; the file read and the
// tls module come in as arguments, so that a test can give its own and leave the real list of CAs alone.

export class TrustError extends Error {}

// One certificate block of a PEM text, of any sort that ends in CERTIFICATE, such as TRUSTED CERTIFICATE: from its
// begin line up to its end line, or, when no end line comes first, up to the next begin line of any sort or the end of
// the text. Only a plain CERTIFICATE block is read; any other is refused, never skipped, and so is a block cut short,
// which fails to parse. A block never runs past another begin line, so a block with no end line cannot hide the
// certificate after it.
const BLOCK_RE = /-----BEGIN [^-\r\n]*CERTIFICATE-----(?:(?:(?!-----BEGIN )[\s\S])*?-----END [^-\r\n]*CERTIFICATE-----|(?:(?!-----BEGIN )[\s\S])*)/g;
const PLAIN_BEGIN = '-----BEGIN CERTIFICATE-----';
const SOON_MS = 30 * 86400000;
// The name of the bundle file in a session folder: start writes it in its own, doctor in that of its temporary folder.
export const BUNDLE_FILE = 'extra-ca-bundle.pem';

// The most bytes that readLimitedFile reads from a file: the inventory, the inventory of another project, the TLS files
// of --listen and the extra CA files. A bundle of every CA of a system is about 220 KB.
export const MAX_FILE_BYTES = 4 * 1024 * 1024;
// The most bytes an extra CA file may hold.
export const MAX_CA_FILE_BYTES = MAX_FILE_BYTES;

// Why a file of ksproxy's own is not read, as a refusal says it after the file's name: thrown by readLimitedFile, and for
// an inventory file of another project with a key twice (src/projects.js).
export class FileProblem extends Error {}

// The paths that a process substitution, <(...), gives on Linux and macOS: /dev/fd/N, and /proc/self/fd/N on Linux.
const SUBSTITUTION_RE = /^\/(?:dev|proc\/self)\/fd\/\d+$/;

// The bytes of a file of ksproxy's own. Only a regular file is read: a folder, a socket, a device such as /dev/zero or a
// named pipe throws a FileProblem before anything is read. With pipes, a pipe is read too when the path is one that a
// process substitution gives, as in --tls-key <(pass show ...): such a pipe has a program that writes it. Any other
// path is opened without waiting, so a named pipe that no program writes never blocks (a blocked open would also keep
// Ctrl-C from running). The read stops one byte past MAX_FILE_BYTES, whatever size the file says it has (a file that
// grows while it is read, a file of /proc that says it has no size, a pipe), and a file that gives that byte throws a
// FileProblem. It is closed in every case. Any other failure, such as a missing file, throws as it is. fsModule is
// node:fs unless a test gives its own.
export function readLimitedFile(file, { pipes = false, fsModule = fs } = {}) {
  const pipe = pipes && SUBSTITUTION_RE.test(file) && fsModule.statSync(file).isFIFO();
  const fd = fsModule.openSync(file, fsModule.constants.O_RDONLY | (pipe ? 0 : fsModule.constants.O_NONBLOCK));
  try {
    const stat = fsModule.fstatSync(fd);
    if (!stat.isFile() && !(pipe && stat.isFIFO())) throw new FileProblem('is not a regular file');
    const buffer = Buffer.alloc(MAX_FILE_BYTES + 1);
    let length = 0;
    for (;;) {
      const n = fsModule.readSync(fd, buffer, length, buffer.length - length, null);
      if (n === 0) return Buffer.from(buffer.subarray(0, length));
      length += n;
      if (length > MAX_FILE_BYTES) throw new FileProblem('is larger than 4 MiB');
    }
  } finally {
    fsModule.closeSync(fd);
  }
}

// The text of an extra CA file, as UTF-8, read by readLimitedFile without pipes: an extra CA file is never a pipe.
export function readCaText(file, { fsModule = fs } = {}) {
  return readLimitedFile(file, { fsModule }).toString('utf8');
}

// The name of a certificate for the owner: the common name of its subject as crypto gives it, one ATTRIBUTE=value a
// line with control characters escaped; else the whole subject on one line; else, for an empty subject, certificate
// and the first 16 hex digits of its SHA-256 fingerprint.
function nameOf(certificate) {
  const { subject } = certificate;
  if (subject === '') return `certificate ${certificate.fingerprint256.replaceAll(':', '').slice(0, 16)}`;
  const lines = subject.split('\n');
  const commonName = lines.find((line) => line.startsWith('CN='));
  return commonName === undefined ? lines.join(', ') : commonName.slice('CN='.length);
}

// The certificates of the files, in order, a file named twice read once: [{ pem, name, notAfter, written }], pem the
// clean PEM text of crypto, name what nameOf gives (the common name, else the whole subject, else a name made from the
// fingerprint), notAfter its end date, written the path as the inventory gives it.
// entries are { written, path } as validateInventory gives them. A file that is not a regular file, is larger than
// MAX_CA_FILE_BYTES, cannot be read, holds no certificate, or holds one that cannot be read throws a TrustError that
// names it as written.
export function readExtraCas(entries, { read = readCaText } = {}) {
  const seen = new Set();
  const certificates = [];
  for (const { written, path } of entries) {
    if (seen.has(path)) continue;
    seen.add(path);
    let text;
    try {
      text = read(path);
    } catch (err) {
      throw new TrustError(`extra CA file ${written}: ${err instanceof FileProblem ? err.message : 'cannot be read'}`);
    }
    const blocks = text.match(BLOCK_RE) ?? [];
    if (blocks.length === 0) throw new TrustError(`extra CA file ${written}: holds no certificate`);
    const unreadable = `extra CA file ${written}: holds a certificate that cannot be read`;
    for (const block of blocks) {
      if (!block.startsWith(PLAIN_BEGIN)) throw new TrustError(unreadable);
      let certificate;
      try {
        certificate = new crypto.X509Certificate(block);
      } catch {
        throw new TrustError(unreadable);
      }
      certificates.push({
        pem: certificate.toString(), name: nameOf(certificate), notAfter: certificate.validToDate, written,
      });
    }
  }
  return certificates;
}

// The setDefaultCACertificates functions this module has called, each with the default CAs of before its first call.
// The guard is the function, not the object that holds it, so the default import of node:tls, a namespace import and
// any copy of either are one list of the process, while a test's own function is a list of its own.
const done = new WeakMap();

// A PEM text that ends with a newline: two texts are the same CA when they are equal so.
const withNewline = (pem) => (pem.endsWith('\n') ? pem : `${pem}\n`);

// Adds the certificates to the default CAs of tlsModule, the real one unless a test gives its own, after the CAs that
// are already there: Node's own, those of NODE_EXTRA_CA_CERTS, and the system's with --use-system-ca. With no
// certificate nothing is called and it gives null; else it gives the default CAs of before, for the bundle of psql and
// mysql. A Node without setDefaultCACertificates throws a TrustError, and so does a second call, unless it has more:
// the interactive screen runs the starts of several projects in one process, and each adds the CAs of its own (addMore).
// An error of getCACertificates or of setDefaultCACertificates is not caught: it passes through as it is, and the list
// is then not marked as set.
export function trustExtraCas(certificates, tlsModule = tls, { more = false } = {}) {
  if (certificates.length === 0) return null;
  const set = tlsModule.setDefaultCACertificates;
  if (typeof set !== 'function') throw new TrustError('extra CA files need Node 24.5 or later');
  if (done.has(set)) {
    if (!more) throw new TrustError('extra CAs were already set');
    return addMore(certificates, tlsModule, done.get(set));
  }
  const before = tlsModule.getCACertificates('default');
  tlsModule.setDefaultCACertificates([...before, ...certificates.map((certificate) => certificate.pem)]);
  done.set(set, before);
  return before;
}

// A later call of trustExtraCas with more: the certificates that the default list does not hold yet, each once, are
// added after the CAs that are there, the extra CAs of the earlier calls among them; with none, nothing is set. Gives
// first, the default CAs of before the first call, not the list as it is now: the bundle of psql and mysql of a project
// is then the one that a start of that project alone writes, its own extra CAs included, also one that was there.
function addMore(certificates, tlsModule, first) {
  const current = tlsModule.getCACertificates('default');
  const there = new Set(current.map(withNewline));
  const added = [];
  for (const { pem } of certificates) {
    if (there.has(withNewline(pem))) continue;
    there.add(withNewline(pem));
    added.push(pem);
  }
  if (added.length > 0) tlsModule.setDefaultCACertificates([...current, ...added]);
  return first;
}

// Whether a certificate has expired at now: its end date, notAfter, is before now. The one test of it, for the
// warning of trustLines and the FAIL line of doctor.
export function hasExpired({ notAfter }, now) {
  return notAfter.getTime() < now.getTime();
}

// One line per certificate for the owner: its name, its end date in UTC, the file as written, and a warning when it
// has expired or ends within 30 days of now, since Node refuses an expired root.
export function trustLines(certificates, now) {
  return certificates.map((certificate) => {
    const { name, notAfter, written } = certificate;
    const line = `extra CA: ${name}, until ${notAfter.toISOString().slice(0, 10)} (from ${written})`;
    if (hasExpired(certificate, now)) return `${line}, expired`;
    if (notAfter.getTime() <= now.getTime() + SOON_MS) return `${line}, expires within 30 days`;
    return line;
  });
}

// The CAs of the operating system's store, such as the macOS keychain or /etc/ssl/certs, as tlsModule gives them. A
// failure to read them throws a TrustError with its reason, since a bundle without them could trust less than psql
// and mysql trust without the extra CAs. applyExtraCas reads them after it added the extra CAs, so the error is marked
// added: those CAs are in the default list all the same.
function systemCas(tlsModule) {
  try {
    return tlsModule.getCACertificates('system');
  } catch (err) {
    const text = `the system's CAs could not be read for the bundle of psql and mysql: ${err.message}`;
    const error = new TrustError(text, { cause: err });
    error.added = true;
    throw error;
  }
}

// The one place that changes what the process trusts, for start, startMany and doctor: reads the files of entries,
// { written, path } in order, a file named twice read once; gives each line of trustLines to say; adds the
// certificates to the default CAs of tlsModule, the real one unless a test gives its own; then reads the system's
// CAs of tlsModule once. With no entry nothing is read, said or set, and it gives null. Else it gives
// { before, system, certificates }: the default CAs of before, the system's CAs and the certificates added, for the
// bundle of psql and mysql. The bundle so holds the CAs that Node reads from the operating system's store; a CA that
// is only in the CA file of the client's own TLS library, such as that of a Homebrew OpenSSL on macOS, is not in it.
// Every refusal is a TrustError: a bad file before anything is said, a Node too old or a second call after the lines,
// and a system store that cannot be read after the default list was set. Any other error of tlsModule, from the read
// of the default list or from the set, is thrown as it is. With more, a later call adds its certificates to those that
// are there (trustExtraCas), and before is that of the first call; a bad file of it leaves the list as it was.
export function applyExtraCas(entries, {
  read, tlsModule = tls, say, now, more = false,
}) {
  if (entries.length === 0) return null;
  const certificates = readExtraCas(entries, { read });
  for (const line of trustLines(certificates, now)) say(line);
  const before = trustExtraCas(certificates, tlsModule, { more });
  return { before, system: systemCas(tlsModule), certificates };
}

// The text of a bundle file for a client that takes a CA file, from what applyExtraCas gave: the PEM texts of before,
// then those of system, then those of the certificates, each ending with a newline. A text that is already there,
// once each ends with a newline, is left out, so it stays at its first place: under --use-system-ca the system's CAs
// are in before as well, and the system may hold an extra CA too.
export function bundleText({ before, system, certificates }) {
  const texts = [...before, ...system, ...certificates.map((certificate) => certificate.pem)].map(withNewline);
  return [...new Set(texts)].join('');
}

// Writes the bundle of result, what applyExtraCas gave, into the folder dir as BUNDLE_FILE, mode 0600 through
// writeFileAtomic, and gives its path, for psql and mysql. With no result, null or undefined, nothing is written and it
// gives null.
export function writeBundle(dir, result) {
  if (result == null) return null;
  const file = path.join(dir, BUNDLE_FILE);
  writeFileAtomic(file, bundleText(result));
  return file;
}

// Removes the bundle from the folder dir when it is there. A failure is left: the next start empties its session
// folder before anything opens, and doctor removes its whole temporary folder.
export function removeBundle(dir) {
  try {
    fs.rmSync(path.join(dir, BUNDLE_FILE), { force: true });
  } catch {
    // best effort
  }
}
