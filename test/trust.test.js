import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import tls from 'node:tls';
import * as tlsNamespace from 'node:tls';
import {
  FileProblem, MAX_CA_FILE_BYTES, MAX_FILE_BYTES, TrustError, applyExtraCas, bundleText, hasExpired, readCaText, readExtraCas,
  readLimitedFile, trustExtraCas, trustLines,
} from '../src/trust.js';
import { selfSigned, testCertificate } from './fixtures/self-signed.js';
import { importOf, inBash } from './substitution.js';
import { tempDir } from './temp.js';
import { fakeTls } from './trust-helpers.js';

// One test below changes Node's default CA list for real: it is put back after the file.
const originalCAs = tls.getCACertificates('default');
after(() => tls.setDefaultCACertificates(originalCAs));

const NOW = new Date('2026-12-01T00:00:00Z');
const DAY_MS = 86400000;
const at = (days, ms = 0) => new Date(NOW.getTime() + days * DAY_MS + ms);
const PROXY_ROOT = [['O', 'Example Proxy'], ['CN', 'Proxy Root CA']];
const certOf = (subject, notAfter = new Date('2027-05-01T00:00:00Z')) => testCertificate({
  subject, notBefore: new Date('2026-01-01T00:00:00Z'), notAfter,
}).cert;

// A folder that holds the files given by name, and the entry of one of them as validateInventory gives it.
function folder(files) {
  const dir = tempDir('ksproxy-trust-');
  for (const [name, text] of Object.entries(files)) fs.writeFileSync(path.join(dir, name), text);
  return dir;
}
const entry = (dir, name, written = `~/certs/${name}`) => ({ written, path: path.join(dir, name) });

function refuses(fn, message) {
  assert.throws(fn, (err) => {
    assert.ok(err instanceof TrustError, err.stack);
    assert.equal(err.message, message);
    // A refusal comes before any CA is added: it is not marked added.
    assert.equal(err.added, undefined);
    return true;
  });
}

test('readExtraCas gives every certificate of a file in order, with its common name, end date and the path as written', () => {
  const root = certOf(PROXY_ROOT);
  const second = certOf([['CN', 'Proxy Second CA']], new Date('2028-02-29T12:00:00Z'));
  const dir = folder({ 'proxy-root.pem': `subject=O=Example Proxy, CN=Proxy Root CA\n${root}\n# the second\n${second}` });
  const certificates = readExtraCas([entry(dir, 'proxy-root.pem')]);
  assert.deepEqual(certificates, [
    { pem: root, name: 'Proxy Root CA', notAfter: new Date('2027-05-01T00:00:00Z'), written: '~/certs/proxy-root.pem' },
    { pem: second, name: 'Proxy Second CA', notAfter: new Date('2028-02-29T12:00:00Z'), written: '~/certs/proxy-root.pem' },
  ]);
  assert.ok(certificates[0].notAfter instanceof Date);
});

test('readExtraCas gives each certificate as clean PEM text, whatever the line ends of the file', () => {
  const root = certOf(PROXY_ROOT);
  const dir = folder({ 'windows.pem': root.replaceAll('\n', '\r\n') });
  const [certificate] = readExtraCas([entry(dir, 'windows.pem')]);
  assert.equal(certificate.pem, root);
});

test('readExtraCas reads two files in order, and a file named twice only once, under the path first written', () => {
  const root = certOf(PROXY_ROOT);
  const other = certOf([['CN', 'Other Proxy CA']]);
  const dir = folder({ 'a.pem': root, 'b.pem': other });
  const reads = [];
  const read = (file) => {
    reads.push(file);
    return fs.readFileSync(file, 'utf8');
  };
  const certificates = readExtraCas([
    entry(dir, 'a.pem'), entry(dir, 'b.pem'), entry(dir, 'a.pem', path.join(dir, 'a.pem')),
  ], { read });
  assert.deepEqual(reads, [path.join(dir, 'a.pem'), path.join(dir, 'b.pem')]);
  assert.deepEqual(certificates.map((c) => [c.name, c.written]), [['Proxy Root CA', '~/certs/a.pem'], ['Other Proxy CA', '~/certs/b.pem']]);
  assert.deepEqual(readExtraCas([]), []);
});

test('a subject without a common name is named by the whole subject on one line', () => {
  const dir = folder({ 'ops.pem': certOf([['O', 'Example Proxy'], ['OU', 'Ops']]) });
  assert.equal(readExtraCas([entry(dir, 'ops.pem')])[0].name, 'O=Example Proxy, OU=Ops');
});

test('a certificate with an empty subject is named by the first 16 hex digits of its SHA-256 fingerprint', () => {
  const cert = certOf([]);
  assert.equal(new crypto.X509Certificate(cert).subject, '');
  const hex = new crypto.X509Certificate(cert).fingerprint256.replaceAll(':', '').slice(0, 16);
  assert.match(hex, /^[0-9A-F]{16}$/);
  const dir = folder({ 'blank.pem': cert });
  const certificates = readExtraCas([entry(dir, 'blank.pem')]);
  assert.equal(certificates[0].name, `certificate ${hex}`);
  assert.deepEqual(trustLines(certificates, NOW), [`extra CA: certificate ${hex}, until 2027-05-01 (from ~/certs/blank.pem)`]);
});

test('a block of another sort of certificate, such as TRUSTED CERTIFICATE or X509 CERTIFICATE, is refused, not skipped', () => {
  const root = certOf(PROXY_ROOT);
  const body = root.replace('-----BEGIN CERTIFICATE-----', '').replace('-----END CERTIFICATE-----\n', '');
  const other = (label) => `-----BEGIN ${label}-----${body}-----END ${label}-----\n`;
  const dir = folder({
    'trusted.pem': `${root}${other('TRUSTED CERTIFICATE')}`,
    'x509.pem': `${other('X509 CERTIFICATE')}${root}`,
    'only-trusted.pem': other('TRUSTED CERTIFICATE'),
    'with-request.pem': `${root}${other('CERTIFICATE REQUEST')}`,
  });
  for (const name of ['trusted.pem', 'x509.pem', 'only-trusted.pem']) {
    refuses(() => readExtraCas([entry(dir, name)]), `extra CA file ~/certs/${name}: holds a certificate that cannot be read`);
  }
  // A block that is not a certificate at all, such as a request, is not a certificate block and is left out.
  assert.deepEqual(readExtraCas([entry(dir, 'with-request.pem')]).map((c) => c.pem), [root]);
});

test('a file that cannot be read, holds no certificate, or holds one that cannot be read stops readExtraCas', () => {
  const root = certOf(PROXY_ROOT);
  const { key } = selfSigned();
  const dir = folder({
    'good.pem': root,
    'empty.pem': '',
    'key.pem': key,
    'text.pem': 'not a certificate\n',
    'broken.pem': '-----BEGIN CERTIFICATE-----\nbm90IGEgY2VydGlmaWNhdGU=\n-----END CERTIFICATE-----\n',
    'cut.pem': `${root}${root.slice(0, 120)}`,
    'second-broken.pem': `${root}-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n`,
  });
  const one = (name) => () => readExtraCas([entry(dir, 'good.pem'), entry(dir, name)]);
  refuses(one('missing.pem'), 'extra CA file ~/certs/missing.pem: cannot be read');
  for (const name of ['empty.pem', 'key.pem', 'text.pem']) refuses(one(name), `extra CA file ~/certs/${name}: holds no certificate`);
  for (const name of ['broken.pem', 'cut.pem', 'second-broken.pem']) {
    refuses(one(name), `extra CA file ~/certs/${name}: holds a certificate that cannot be read`);
  }
  // The first file that fails is the one named, and a read that throws anything is a file that cannot be read.
  refuses(() => readExtraCas([entry(dir, 'empty.pem'), entry(dir, 'missing.pem')]), 'extra CA file ~/certs/empty.pem: holds no certificate');
  const read = () => {
    throw new Error('no');
  };
  refuses(() => readExtraCas([entry(dir, 'good.pem')], { read }), 'extra CA file ~/certs/good.pem: cannot be read');
});

// readExtraCas of one entry in a child process with a time limit: what it printed, its message or read. A read that
// blocks, as the open of a named pipe without O_NONBLOCK would, fails the test instead of hanging the whole run.
function readInChild(file, written) {
  const script = [
    `import { readExtraCas } from ${JSON.stringify(new URL('../src/trust.js', import.meta.url).href)};`,
    `try { readExtraCas([{ written: ${JSON.stringify(written)}, path: ${JSON.stringify(file)} }]); console.log('read'); }`,
    'catch (err) { console.log(err.message); }',
  ].join('\n');
  const child = spawnSync(process.execPath, ['--input-type=module', '-e', script], { encoding: 'utf8', timeout: 10000 });
  assert.equal(child.signal, null, `the read of ${written} did not end`);
  return child.stdout.trim();
}

test('an extra CA file must be a regular file of at most 4 MiB: a folder, a named pipe or a device is refused at once, and a larger file after 4 MiB and one byte', () => {
  assert.equal(MAX_CA_FILE_BYTES, 4 * 1024 * 1024);
  const dir = folder({ 'good.pem': certOf(PROXY_ROOT) });
  fs.mkdirSync(path.join(dir, 'a-folder.pem'));
  // A named pipe that no program writes: opening it to read would wait for a writer, and Ctrl-C could not stop start.
  assert.equal(spawnSync('mkfifo', [path.join(dir, 'pipe.pem')]).status, 0);
  // Sparse files: what they hold counts, read up to one byte past the limit. One at the limit is read (and holds no
  // certificate), one byte more is refused.
  const sized = (name, size) => {
    fs.writeFileSync(path.join(dir, name), '');
    fs.truncateSync(path.join(dir, name), size);
  };
  sized('at-limit.pem', MAX_CA_FILE_BYTES);
  sized('over.pem', MAX_CA_FILE_BYTES + 1);
  const one = (second) => () => readExtraCas([entry(dir, 'good.pem'), second]);
  refuses(one(entry(dir, 'a-folder.pem')), 'extra CA file ~/certs/a-folder.pem: is not a regular file');
  assert.equal(readInChild(path.join(dir, 'pipe.pem'), '~/certs/pipe.pem'), 'extra CA file ~/certs/pipe.pem: is not a regular file');
  // A device that never ends: read whole, it would fill the memory.
  refuses(one({ written: '/dev/zero', path: '/dev/zero' }), 'extra CA file /dev/zero: is not a regular file');
  refuses(one(entry(dir, 'over.pem')), 'extra CA file ~/certs/over.pem: is larger than 4 MiB');
  refuses(one(entry(dir, 'at-limit.pem')), 'extra CA file ~/certs/at-limit.pem: holds no certificate');
});

test('the read of an extra CA file stops one byte past the limit, whatever size the file says it has, and the file is closed in every case', () => {
  // A regular file whose size says little and that gives more and more, as a file that grows while it is read, or a file
  // of /proc that says it has no size.
  const calls = [];
  const growing = {
    constants: fs.constants,
    openSync: () => 7,
    fstatSync: () => ({ isFile: () => true, size: 10 }),
    readSync: (fd, buffer, offset, length) => {
      calls.push(length);
      const n = Math.min(length, 65536);
      buffer.fill(0x41, offset, offset + n);
      return n;
    },
    closeSync: (fd) => calls.push(`close ${fd}`),
  };
  const read = (file) => readCaText(file, { fsModule: growing });
  refuses(() => readExtraCas([{ written: 'grows.pem', path: '/x/grows.pem' }], { read }), 'extra CA file grows.pem: is larger than 4 MiB');
  const asked = calls.filter((call) => typeof call === 'number');
  assert.ok(asked.every((length) => length > 0));
  assert.equal(asked.reduce((sum, length) => sum + Math.min(length, 65536), 0), MAX_CA_FILE_BYTES + 1);
  assert.equal(calls.at(-1), 'close 7');
  // A failure after the open (the check of the file, or the read) closes the file and passes through as it is, so the
  // refusal says that the file cannot be read.
  for (const broken of [{ fstatSync: () => { throw new Error('EIO'); } }, { readSync: () => { throw new Error('EIO'); } }]) {
    calls.length = 0;
    const fsModule = { ...growing, ...broken };
    refuses(() => readExtraCas([{ written: 'bad.pem', path: '/x/bad.pem' }], { read: (file) => readCaText(file, { fsModule }) }), 'extra CA file bad.pem: cannot be read');
    assert.deepEqual(calls.filter((call) => typeof call === 'string'), ['close 7']);
  }
  // Short reads that end: the text comes back whole and in order, as UTF-8 also where a character is split between two
  // reads, and the file is closed once.
  const text = 'é-Proxy Root CA-ü\n'.repeat(3);
  const bytes = Buffer.from(text);
  let at = 0;
  calls.length = 0;
  const chunked = {
    ...growing,
    readSync: (fd, buffer, offset, length) => {
      const n = Math.min(length, 1 + (at % 3), bytes.length - at);
      bytes.copy(buffer, offset, at, at + n);
      at += n;
      return n;
    },
  };
  assert.equal(readCaText('/x/short.pem', { fsModule: chunked }), text);
  assert.deepEqual(calls, ['close 7']);
  // A file that is not a regular file is closed too, before anything is read.
  calls.length = 0;
  assert.throws(() => readCaText('/x/folder', { fsModule: { ...growing, fstatSync: () => ({ isFile: () => false }) } }), /^Error: is not a regular file$/);
  assert.deepEqual(calls, ['close 7']);
  // A small file is read whole, as UTF-8.
  const pem = certOf(PROXY_ROOT);
  const dir = folder({ 'good.pem': pem });
  assert.equal(readCaText(path.join(dir, 'good.pem')), pem);
});

// A script for inBash that reads each of its arguments with readLimitedFile, pipes allowed or not, and prints the text
// or the error message of each, as a JSON list.
const readEach = (pipes) => [
  importOf(['readLimitedFile'], 'trust.js'),
  'const out = [];',
  `for (const file of process.argv.slice(1)) { try { out.push(readLimitedFile(file, { pipes: ${pipes} }).toString()); } catch (err) { out.push(err.message); } }`,
  'console.log(JSON.stringify(out));',
].join('\n');

test('readLimitedFile takes a pipe of a process substitution, <(...), only when pipes are allowed, with the same 4 MiB limit', () => {
  assert.equal(MAX_FILE_BYTES, 4 * 1024 * 1024);
  assert.equal(MAX_CA_FILE_BYTES, MAX_FILE_BYTES);
  const env = { ONE: 'first é text\n', TWO: 'second text' };
  const words = '<(printf %s "$ONE") <(printf %s "$TWO") <(head -c 5000000 /dev/zero)';
  assert.deepEqual(JSON.parse(inBash(readEach(true), words, { env })), ['first é text\n', 'second text', 'is larger than 4 MiB']);
  // Pipes not allowed, as for the extra CA files: the same pipe is refused before anything is read.
  assert.deepEqual(JSON.parse(inBash(readEach(false), words, { env })), Array(3).fill('is not a regular file'));
  // readCaText keeps that: an extra CA file never comes from a pipe.
  const ca = [importOf(['readCaText'], 'trust.js'), 'try { readCaText(process.argv[1]); } catch (err) { console.log(err.message); }'].join('\n');
  assert.equal(inBash(ca, '<(printf %s "$ONE")', { env }), 'is not a regular file');
});

test('readLimitedFile refuses a named pipe at once, pipes allowed or not, and a device; /dev/fd/N of a regular file is read', () => {
  const dir = folder({ 'plain.json': '{"a": 1}' });
  // A named pipe that no program writes: opening it to read would wait for a writer, and Ctrl-C could not stop start.
  assert.equal(spawnSync('mkfifo', [path.join(dir, 'pipe.json')]).status, 0);
  const env = { FIFO: path.join(dir, 'pipe.json'), PLAIN: path.join(dir, 'plain.json') };
  for (const pipes of [true, false]) {
    assert.deepEqual(JSON.parse(inBash(readEach(pipes), '"$FIFO" /dev/zero /dev/fd/9', { before: 'exec 9< "$PLAIN"', env })), [
      'is not a regular file', 'is not a regular file', '{"a": 1}',
    ]);
  }
});

test('readLimitedFile takes /proc/self/fd/N of a process substitution too, as Linux names it', { skip: !fs.existsSync('/proc/self/fd') }, () => {
  const env = { ONE: 'from proc' };
  assert.deepEqual(JSON.parse(inBash(readEach(true), '/proc/self/fd/9', { before: 'exec 9< <(printf %s "$ONE")', env })), ['from proc']);
  assert.deepEqual(JSON.parse(inBash(readEach(false), '/proc/self/fd/9', { before: 'exec 9< <(printf %s "$ONE")', env })), ['is not a regular file']);
});

test('readLimitedFile opens a pipe of a process substitution with waiting, any other file without, and checks the open file again', () => {
  const calls = [];
  const fsModule = {
    constants: fs.constants,
    statSync: (file) => {
      calls.push(`stat ${file}`);
      return { isFIFO: () => true };
    },
    openSync: (file, flags) => {
      calls.push(`open ${file} ${flags & fs.constants.O_NONBLOCK ? 'without waiting' : 'with waiting'}`);
      return 7;
    },
    // The path named a pipe, but the file opened is neither a regular file nor a pipe: it is refused and closed.
    fstatSync: () => ({ isFile: () => false, isFIFO: () => false }),
    readSync: () => { throw new Error('never read'); },
    closeSync: (fd) => calls.push(`close ${fd}`),
  };
  assert.throws(() => readLimitedFile('/dev/fd/63', { pipes: true, fsModule }), /^Error: is not a regular file$/);
  assert.deepEqual(calls, ['stat /dev/fd/63', 'open /dev/fd/63 with waiting', 'close 7']);
  // Other paths, or pipes not allowed: no stat by path, and the open never waits.
  for (const [file, pipes] of [['/dev/fd/63', false], ['/dev/fd/x', true], ['/x/dev/fd/1', true], ['/proc/1/fd/3', true], ['/dev/stdin', true]]) {
    calls.length = 0;
    assert.throws(() => readLimitedFile(file, { pipes, fsModule }), /^Error: is not a regular file$/);
    assert.deepEqual(calls, [`open ${file} without waiting`, 'close 7'], file);
  }
  // A FileProblem is what readLimitedFile throws for a file it refuses, so that a caller can tell it from a failure.
  assert.throws(() => readLimitedFile('/x/folder', { fsModule }), (err) => err instanceof FileProblem);
});

test('a block with no END line stops at the next BEGIN line, so it is refused and never hides the certificate after it', () => {
  const root = certOf(PROXY_ROOT);
  const other = certOf([['CN', 'Other Proxy CA']]);
  // The whole of the first certificate but its END line, then a whole second one: read as one block up to the END line
  // of the second, crypto would give the first and drop the second without a word.
  const noEnd = root.replace('-----END CERTIFICATE-----\n', '');
  const dir = folder({ 'no-end.pem': `${noEnd}${other}` });
  refuses(() => readExtraCas([entry(dir, 'no-end.pem')]), 'extra CA file ~/certs/no-end.pem: holds a certificate that cannot be read');
});

test('trustExtraCas with no certificate does nothing and gives null', () => {
  const touch = () => assert.fail('the tls module was called');
  assert.equal(trustExtraCas([], { getCACertificates: touch, setDefaultCACertificates: touch }), null);
  assert.equal(trustExtraCas([], {}), null);
});

test('trustExtraCas on a Node without setDefaultCACertificates says which Node it needs, and sets nothing', () => {
  const root = certOf(PROXY_ROOT);
  const old = { getCACertificates: () => ['A'] };
  refuses(() => trustExtraCas([{ pem: root }], old), 'extra CA files need Node 24.5 or later');
  old.setDefaultCACertificates = 'not a function';
  refuses(() => trustExtraCas([{ pem: root }], old), 'extra CA files need Node 24.5 or later');
  // A refused call set nothing, so it was not the one call of the module.
  const set = [];
  old.setDefaultCACertificates = (list) => set.push(list);
  assert.deepEqual(trustExtraCas([{ pem: root }], old), ['A']);
  assert.deepEqual(set, [['A', root]]);
});

test('trustExtraCas adds the certificates after the default ones, gives the default ones of before, and refuses a second call', () => {
  const root = certOf(PROXY_ROOT);
  const other = certOf([['CN', 'Other Proxy CA']]);
  const fake = fakeTls(['A', 'B'], { system: null });
  assert.deepEqual(trustExtraCas([{ pem: root }, { pem: other }], fake), ['A', 'B']);
  assert.deepEqual(fake.sets, [['A', 'B', root, other]]);
  refuses(() => trustExtraCas([{ pem: root }], fake), 'extra CAs were already set');
  assert.equal(fake.sets.length, 1);
  // With nothing to add, a later call still does nothing.
  assert.equal(trustExtraCas([], fake), null);
});

test('trustExtraCas with more adds a later set after the CAs that are there, keeps the first, and gives the default CAs of before the first set', () => {
  const root = certOf(PROXY_ROOT);
  const other = certOf([['CN', 'Other Proxy CA']]);
  const third = certOf([['CN', 'Third Proxy CA']]);
  const fake = fakeTls(['A', 'B'], { system: null });
  // The first call with more is the call of today.
  assert.deepEqual(trustExtraCas([{ pem: root }], fake, { more: true }), ['A', 'B']);
  assert.deepEqual(trustExtraCas([{ pem: other }, { pem: third }], fake, { more: true }), ['A', 'B']);
  assert.deepEqual(fake.sets, [['A', 'B', root], ['A', 'B', root, other, third]]);
  // Without more, a later call still refuses, and sets nothing.
  refuses(() => trustExtraCas([{ pem: certOf([['CN', 'Fourth Proxy CA']]) }], fake), 'extra CAs were already set');
  refuses(() => trustExtraCas([{ pem: root }], fake, { more: false }), 'extra CAs were already set');
  assert.equal(fake.sets.length, 2);
  // With nothing to add, a later call does nothing, as before.
  assert.equal(trustExtraCas([], fake, { more: true }), null);
  assert.equal(fake.sets.length, 2);
});

test('trustExtraCas with more adds after the list as Node gives it back, in its own order, and still gives the CAs of before the first set', () => {
  const root = certOf(PROXY_ROOT);
  const other = certOf([['CN', 'Other Proxy CA']]);
  const fake = fakeTls(['A', 'B'], { system: null, reverseAfterSet: true });
  assert.deepEqual(trustExtraCas([{ pem: root }], fake, { more: true }), ['A', 'B']);
  assert.deepEqual(trustExtraCas([{ pem: other }], fake, { more: true }), ['A', 'B']);
  assert.deepEqual(fake.sets, [['A', 'B', root], [root, 'B', 'A', other]]);
});

test('trustExtraCas with more adds no certificate that is there already, each new one once, and sets nothing when all are there', () => {
  const root = certOf(PROXY_ROOT);
  const other = certOf([['CN', 'Other Proxy CA']]);
  const fake = fakeTls(['A', 'B\n'], { system: null });
  trustExtraCas([{ pem: root }], fake, { more: true });
  // root again, the default CAs with and without a newline at the end, and other twice: only other is added, once.
  const later = [{ pem: root }, { pem: 'A\n' }, { pem: 'B' }, { pem: other }, { pem: other }];
  assert.deepEqual(trustExtraCas(later, fake, { more: true }), ['A', 'B\n']);
  assert.deepEqual(fake.sets, [['A', 'B\n', root], ['A', 'B\n', root, other]]);
  const { gets } = fake;
  assert.deepEqual(trustExtraCas([{ pem: other }, { pem: root }], fake, { more: true }), ['A', 'B\n']);
  assert.equal(fake.sets.length, 2);
  assert.equal(fake.gets, gets + 1);
});

test('trustExtraCas with more passes an error of the tls module through, and leaves the CAs of the first set as they were', () => {
  const root = certOf(PROXY_ROOT);
  const other = certOf([['CN', 'Other Proxy CA']]);
  const fake = fakeTls(['A'], { system: null });
  trustExtraCas([{ pem: root }], fake, { more: true });
  const read = fake.getCACertificates;
  fake.getCACertificates = () => {
    throw new Error('the list could not be read');
  };
  assert.throws(() => trustExtraCas([{ pem: other }], fake, { more: true }), { message: 'the list could not be read' });
  fake.getCACertificates = read;
  assert.deepEqual(fake.sets, [['A', root]]);
  assert.deepEqual(fake.current, ['A', root]);
  // The next step still adds.
  assert.deepEqual(trustExtraCas([{ pem: other }], fake, { more: true }), ['A']);
  assert.deepEqual(fake.current, ['A', root, other]);
});

const fingerprints = (pems) => pems.map((pem) => new crypto.X509Certificate(pem).fingerprint256).sort();

// A TLS server on 127.0.0.1 with the certificate given, and whether a plain tls.connect to it, which names no CA,
// trusts it: true, or the code of the error.
async function connects(cert, key) {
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

test('trustExtraCas on the real tls module makes a plain connection trust the file, once per process', async () => {
  const { cert, key } = selfSigned('localhost');
  const dir = folder({ 'proxy-root.pem': cert });
  const before = tls.getCACertificates('default');
  assert.equal(await connects(cert, key), 'DEPTH_ZERO_SELF_SIGNED_CERT');
  try {
    const certificates = readExtraCas([entry(dir, 'proxy-root.pem')]);
    assert.deepEqual(trustExtraCas(certificates), before);
    // Node gives the list back in its own order and its own PEM text, so the certificates are compared by fingerprint.
    assert.deepEqual(fingerprints(tls.getCACertificates('default')), fingerprints([...before, cert]));
    assert.equal(await connects(cert, key), true);
    refuses(() => trustExtraCas(certificates), 'extra CAs were already set');
    refuses(() => trustExtraCas(certificates, tls), 'extra CAs were already set');
    // Any other object that holds the real function is the same process-wide list: a namespace import, or a copy.
    const other = readExtraCas([entry(folder({ 'other.pem': certOf([['CN', 'Other Proxy CA']]) }), 'other.pem')]);
    const changed = fingerprints(tls.getCACertificates('default'));
    refuses(() => trustExtraCas(other, tlsNamespace), 'extra CAs were already set');
    refuses(() => trustExtraCas(other, { ...tls }), 'extra CAs were already set');
    refuses(() => trustExtraCas(other, { getCACertificates: tls.getCACertificates, setDefaultCACertificates: tls.setDefaultCACertificates }), 'extra CAs were already set');
    assert.deepEqual(fingerprints(tls.getCACertificates('default')), changed);
  } finally {
    tls.setDefaultCACertificates(originalCAs);
  }
});

test('trustLines gives one line per certificate, with a warning when it has expired or ends within 30 days', () => {
  const line = (notAfter) => trustLines([{ name: 'Proxy Root CA', notAfter, written: '~/certs/proxy-root.pem' }], NOW)[0];
  assert.equal(line(at(-1)), 'extra CA: Proxy Root CA, until 2026-11-30 (from ~/certs/proxy-root.pem), expired');
  assert.equal(line(at(0, -1)), 'extra CA: Proxy Root CA, until 2026-11-30 (from ~/certs/proxy-root.pem), expired');
  assert.equal(line(at(0)), 'extra CA: Proxy Root CA, until 2026-12-01 (from ~/certs/proxy-root.pem), expires within 30 days');
  assert.equal(line(at(10)), 'extra CA: Proxy Root CA, until 2026-12-11 (from ~/certs/proxy-root.pem), expires within 30 days');
  assert.equal(line(at(30)), 'extra CA: Proxy Root CA, until 2026-12-31 (from ~/certs/proxy-root.pem), expires within 30 days');
  assert.equal(line(at(30, 1)), 'extra CA: Proxy Root CA, until 2026-12-31 (from ~/certs/proxy-root.pem)');
  assert.equal(line(new Date('2027-05-01T00:00:00Z')), 'extra CA: Proxy Root CA, until 2027-05-01 (from ~/certs/proxy-root.pem)');
  // The date is the UTC one, as the certificate holds it.
  assert.equal(line(new Date('2027-05-01T23:59:59Z')), 'extra CA: Proxy Root CA, until 2027-05-01 (from ~/certs/proxy-root.pem)');
  assert.deepEqual(trustLines([], NOW), []);
});

test('hasExpired, the one test of an expired certificate that trustLines and doctor use, is an end date before now', () => {
  const ended = (notAfter) => hasExpired({ notAfter }, NOW);
  assert.equal(ended(at(-1)), true);
  assert.equal(ended(at(0, -1)), true);
  assert.equal(ended(at(0)), false);
  assert.equal(ended(at(10)), false);
});

test('trustLines names each certificate of the files read, in order', () => {
  const dir = folder({ 'a.pem': `${certOf(PROXY_ROOT)}${certOf([['O', 'Example Proxy']], at(5))}` });
  assert.deepEqual(trustLines(readExtraCas([entry(dir, 'a.pem')]), NOW), [
    'extra CA: Proxy Root CA, until 2027-05-01 (from ~/certs/a.pem)',
    'extra CA: O=Example Proxy, until 2026-12-06 (from ~/certs/a.pem), expires within 30 days',
  ]);
});

const BLOCKS_RE = /-----BEGIN CERTIFICATE-----[\s\S]*?-----END CERTIFICATE-----\n/g;
const fingerprintsInOrder = (pems) => pems.map((pem) => new crypto.X509Certificate(pem).fingerprint256);

test('bundleText with no system CA gives the default certificates of before, then the extra ones, each ending with a newline', () => {
  const root = certOf(PROXY_ROOT);
  const other = certOf([['CN', 'Other Proxy CA']]);
  const before = tls.getCACertificates('bundled').slice(0, 2);
  assert.ok(before.every((pem) => !pem.endsWith('\n')), 'the bundled CAs of Node end without a newline');
  const text = bundleText({ before, system: [], certificates: [{ pem: root }, { pem: other }] });
  assert.equal(text, `${before[0]}\n${before[1]}\n${root}${other}`);
  assert.deepEqual(fingerprintsInOrder(text.match(BLOCKS_RE)), fingerprintsInOrder([...before, root, other]));
  assert.equal(bundleText({ before: ['A\n', 'B'], system: [], certificates: [{ pem: 'C' }] }), 'A\nB\nC\n');
  assert.equal(bundleText({ before: [], system: [], certificates: [] }), '');
});

test('bundleText gives before, then the system CAs, then the extra ones, each text once, at its first place', () => {
  // The order: before, system, extra.
  assert.equal(bundleText({ before: ['A', 'B'], system: ['S1', 'S2'], certificates: [{ pem: 'X' }] }), 'A\nB\nS1\nS2\nX\n');
  // A text in before and in system, as under --use-system-ca, is kept once, at its place in before.
  assert.equal(bundleText({ before: ['A', 'S1'], system: ['S1', 'S2'], certificates: [] }), 'A\nS1\nS2\n');
  // With and without its newline at the end, a text is the same one, in either list and either way round.
  assert.equal(bundleText({ before: ['A', 'S1'], system: ['S1\n', 'A\n'], certificates: [] }), 'A\nS1\n');
  assert.equal(bundleText({ before: ['A\n'], system: ['A', 'S1'], certificates: [{ pem: 'S1\n' }] }), 'A\nS1\n');
  // An extra CA that the system holds too is kept once, at its place among the system CAs.
  assert.equal(bundleText({ before: ['A'], system: ['S1', 'X\n'], certificates: [{ pem: 'X\n' }, { pem: 'Y\n' }] }), 'A\nS1\nX\nY\n');
  // A text twice in one list, too.
  assert.equal(bundleText({ before: ['A', 'A\n'], system: ['S1', 'S1'], certificates: [{ pem: 'X' }, { pem: 'X' }] }), 'A\nS1\nX\n');
  // An empty system list gives what the bundle held before the system CAs were added.
  assert.equal(bundleText({ before: ['A', 'B\n'], system: [], certificates: [{ pem: 'X' }] }), 'A\nB\nX\n');

  // With real certificates: a root of Node, one of the system that Node also has, one of the system alone, the extra.
  const [nodeRoot, both] = tls.getCACertificates('bundled');
  const systemOnly = certOf([['CN', 'System Only Root']]);
  const extra = certOf(PROXY_ROOT);
  const text = bundleText({ before: [nodeRoot, both], system: [`${both}\n`, systemOnly], certificates: [{ pem: extra }] });
  assert.equal(text, `${nodeRoot}\n${both}\n${systemOnly}${extra}`);
  assert.deepEqual(fingerprintsInOrder(text.match(BLOCKS_RE)), fingerprintsInOrder([nodeRoot, both, systemOnly, extra]));
});

test('bundleText of the real default and system lists of this process holds every system CA, after the default ones', () => {
  // Reading the system CAs changes nothing: the default list stays as it is.
  const before = tls.getCACertificates('default');
  const system = tls.getCACertificates('system');
  assert.deepEqual(fingerprints(tls.getCACertificates('default')), fingerprints(before));
  const withNewline = (pem) => (pem.endsWith('\n') ? pem : `${pem}\n`);
  const defaultsAlone = bundleText({ before, system: [], certificates: [] });
  const text = bundleText({ before, system, certificates: [] });
  assert.ok(text.startsWith(defaultsAlone), 'the default CAs come first, as they are');
  for (const pem of system) assert.ok(text.includes(withNewline(pem)), 'a system CA is missing from the bundle');
  // Each text once: the bundle has as many certificates as the two lists have different texts.
  const different = new Set([...before, ...system].map(withNewline));
  assert.equal(text.match(BLOCKS_RE)?.length ?? 0, different.size);
  // An empty system list, on a machine without one, gives the default CAs alone.
  if (system.length === 0) assert.equal(text, defaultsAlone);
});

// A tls module that records each call, in order, among what the say given beside it hears. It gives the list of the
// kind asked, default or system; system may be a function, which is called in place of giving a list.
function recordingTls(defaults, calls, system = ['S']) {
  return {
    getCACertificates: (type) => {
      calls.push(['get', type]);
      if (type === 'default') return defaults;
      assert.equal(type, 'system');
      return typeof system === 'function' ? system() : system;
    },
    setDefaultCACertificates: (list) => calls.push(['set', list]),
  };
}

test('applyExtraCas with no entry reads, says and sets nothing, the system CAs included, and gives null', () => {
  const touch = () => assert.fail('something was touched');
  assert.equal(applyExtraCas([], {
    read: touch, tlsModule: { getCACertificates: touch, setDefaultCACertificates: touch }, say: touch, now: NOW,
  }), null);
});

test('applyExtraCas reads the files, says each line of trustLines, sets them, then reads the system CAs once, and gives before, system and the certificates', () => {
  const root = certOf(PROXY_ROOT);
  const soon = certOf([['CN', 'Proxy Second CA']], at(10));
  const dir = folder({ 'proxy-root.pem': root, 'second.pem': soon });
  const calls = [];
  const say = (line) => calls.push(['say', line]);
  const reads = [];
  const read = (file) => {
    reads.push(file);
    return fs.readFileSync(file, 'utf8');
  };
  const entries = [entry(dir, 'proxy-root.pem'), entry(dir, 'second.pem', '/certs/second.pem'), entry(dir, 'proxy-root.pem', '/again.pem')];
  const result = applyExtraCas(entries, {
    read, tlsModule: recordingTls(['A'], calls, ['S', 'A']), say, now: NOW,
  });
  assert.deepEqual(reads, [path.join(dir, 'proxy-root.pem'), path.join(dir, 'second.pem')]);
  // The system CAs are read once, after the default list was set, and given as the tls module gave them.
  assert.deepEqual(calls, [
    ['say', 'extra CA: Proxy Root CA, until 2027-05-01 (from ~/certs/proxy-root.pem)'],
    ['say', 'extra CA: Proxy Second CA, until 2026-12-11 (from /certs/second.pem), expires within 30 days'],
    ['get', 'default'],
    ['set', ['A', root, soon]],
    ['get', 'system'],
  ]);
  assert.deepEqual(result, { before: ['A'], system: ['S', 'A'], certificates: readExtraCas(entries) });
  assert.deepEqual(Object.keys(result), ['before', 'system', 'certificates']);
});

test('applyExtraCas whose read of the system CAs throws gives a TrustError with the reason, after it set the default list', () => {
  const dir = folder({ 'proxy-root.pem': certOf(PROXY_ROOT) });
  const calls = [];
  const cause = new Error('the trust store could not be opened');
  const failing = () => {
    throw cause;
  };
  assert.throws(() => applyExtraCas([entry(dir, 'proxy-root.pem')], {
    tlsModule: recordingTls(['A'], calls, failing), say: (line) => calls.push(['say', line]), now: NOW,
  }), (err) => {
    assert.ok(err instanceof TrustError, err.stack);
    assert.equal(err.message, "the system's CAs could not be read for the bundle of psql and mysql: the trust store could not be opened");
    assert.equal(err.cause, cause);
    // added: the CAs were in the default list already when it came.
    assert.equal(err.added, true);
    return true;
  });
  assert.deepEqual(calls.map(([what, value]) => (what === 'set' ? [what, value.length] : [what, value])), [
    ['say', 'extra CA: Proxy Root CA, until 2027-05-01 (from ~/certs/proxy-root.pem)'],
    ['get', 'default'],
    ['set', 2],
    ['get', 'system'],
  ]);
});

test('applyExtraCas throws the TrustError of a bad file before it says or sets anything', () => {
  const dir = folder({ 'proxy-root.pem': certOf(PROXY_ROOT), 'empty.pem': '' });
  const calls = [];
  const say = (line) => calls.push(['say', line]);
  refuses(() => applyExtraCas([entry(dir, 'proxy-root.pem'), entry(dir, 'empty.pem')], {
    tlsModule: recordingTls(['A'], calls), say, now: NOW,
  }), 'extra CA file ~/certs/empty.pem: holds no certificate');
  refuses(() => applyExtraCas([entry(dir, 'missing.pem')], {
    tlsModule: recordingTls(['A'], calls), say, now: NOW,
  }), 'extra CA file ~/certs/missing.pem: cannot be read');
  assert.deepEqual(calls, []);
});

test('applyExtraCas with more on a later step says the lines of its own files and gives the default CAs of before the first step, the system CAs and every certificate of its files', () => {
  const root = certOf(PROXY_ROOT);
  const other = certOf([['CN', 'Other Proxy CA']]);
  const dir = folder({ 'proxy-root.pem': root, 'other.pem': other });
  const fake = fakeTls(['A'], { system: ['S'] });
  const said = [];
  const say = (line) => said.push(line);
  const first = applyExtraCas([entry(dir, 'proxy-root.pem')], { tlsModule: fake, say, now: NOW, more: true });
  assert.deepEqual(first, { before: ['A'], system: ['S'], certificates: readExtraCas([entry(dir, 'proxy-root.pem')]) });
  const entries = [entry(dir, 'proxy-root.pem', '/again/proxy-root.pem'), entry(dir, 'other.pem')];
  const later = applyExtraCas(entries, { tlsModule: fake, say, now: NOW, more: true });
  // The CA that is there already is said again and stays in the certificates, for the bundle of this step, but is not
  // set again.
  assert.deepEqual(later, { before: ['A'], system: ['S'], certificates: readExtraCas(entries) });
  assert.deepEqual(fake.sets, [['A', root], ['A', root, other]]);
  assert.deepEqual(said, [
    'extra CA: Proxy Root CA, until 2027-05-01 (from ~/certs/proxy-root.pem)',
    'extra CA: Proxy Root CA, until 2027-05-01 (from /again/proxy-root.pem)',
    'extra CA: Other Proxy CA, until 2027-05-01 (from ~/certs/other.pem)',
  ]);
  // The bundle of the later step is the one a start of its files alone writes: no CA of the first step but its own.
  assert.equal(bundleText(later), `A\nS\n${root}${other}`);
  assert.equal(fake.systemGets, 2);
});

test('applyExtraCas with more: a bad file of a later step says and sets nothing, and the CAs of the first step stay as they were', () => {
  const root = certOf(PROXY_ROOT);
  const dir = folder({ 'proxy-root.pem': root, 'other.pem': certOf([['CN', 'Other Proxy CA']]), 'empty.pem': '' });
  const fake = fakeTls(['A'], { system: ['S'] });
  const said = [];
  const say = (line) => said.push(line);
  applyExtraCas([entry(dir, 'proxy-root.pem')], { tlsModule: fake, say, now: NOW, more: true });
  refuses(() => applyExtraCas([entry(dir, 'other.pem'), entry(dir, 'empty.pem')], {
    tlsModule: fake, say, now: NOW, more: true,
  }), 'extra CA file ~/certs/empty.pem: holds no certificate');
  refuses(() => applyExtraCas([entry(dir, 'missing.pem')], {
    tlsModule: fake, say, now: NOW, more: true,
  }), 'extra CA file ~/certs/missing.pem: cannot be read');
  assert.deepEqual(fake.sets, [['A', root]]);
  assert.deepEqual(fake.current, ['A', root]);
  assert.deepEqual(said, ['extra CA: Proxy Root CA, until 2027-05-01 (from ~/certs/proxy-root.pem)']);
});

test('applyExtraCas on a Node without setDefaultCACertificates has said its lines, then throws, and sets nothing', () => {
  const dir = folder({ 'proxy-root.pem': certOf(PROXY_ROOT) });
  const said = [];
  refuses(() => applyExtraCas([entry(dir, 'proxy-root.pem')], {
    tlsModule: { getCACertificates: () => assert.fail('read the defaults') }, say: (line) => said.push(line), now: NOW,
  }), 'extra CA files need Node 24.5 or later');
  assert.deepEqual(said, ['extra CA: Proxy Root CA, until 2027-05-01 (from ~/certs/proxy-root.pem)']);
});
