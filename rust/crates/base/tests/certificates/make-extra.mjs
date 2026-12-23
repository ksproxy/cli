import fs from 'node:fs';
import { execFileSync } from 'node:child_process';
const N = process.execPath;
// What Node makes of a file that NODE_EXTRA_CA_CERTS names, for trust::the_file_of_node_extra_ca_certs_is_read_as_node_reads_it.
//   node make-extra.mjs
// Run it in this folder with the Node version that the answers were recorded with.
const cases = JSON.parse(fs.readFileSync(new URL('cases.json', import.meta.url), 'utf8'));
const good = [...new Set(cases.filter((c) => Array.isArray(c.result)).map((c) => c.result[0].pem))];
const [A, B] = good;
const body = (pem) => pem.trimEnd().split('\n').slice(1, -1);
const block = (label, lines) => `-----BEGIN ${label}-----\n${lines.join('\n')}${lines.length ? '\n' : ''}-----END ${label}-----\n`;
const a = body(A);
const der = Buffer.from(a.join(''), 'base64');
const wrap = (buf) => buf.toString('base64').match(/.{1,64}/g);
const files = {
  plain: A + B,
  brokenBetween: `${A}${block('CERTIFICATE', ['!!!!'])}${B}`,
  brokenFirst: block('CERTIFICATE', ['AAAA']) + A,
  otherFirst: block('X', ['AAAA']) + A,
  otherEmptyFirst: `-----BEGIN X-----\n-----END X-----\n${A}`,
  otherNoEnd: `-----BEGIN X-----\n${A}`,
  keyFirst: block('PRIVATE KEY', ['AAAA']) + A,
  emptyFirst: block('CERTIFICATE', []) + A,
  crOnly: A.replaceAll('\n', '\r'),
  crlf: A.replaceAll('\n', '\r\n'),
  bom: `\ufeff${A}`,
  x509: block('X509 CERTIFICATE', a),
  trusted: block('TRUSTED CERTIFICATE', a),
  trustedAux: block('TRUSTED CERTIFICATE', wrap(Buffer.concat([der, Buffer.from('300a0c086e616d6520686572', 'hex')]))),
  trailing: block('CERTIFICATE', wrap(Buffer.concat([der, Buffer.from([0, 1, 2])]))),
  trailingX509: block('X509 CERTIFICATE', wrap(Buffer.concat([der, Buffer.from([0, 1, 2])]))),
  text: `junk line\n${A}more junk\n${B}end`,
  indented: ` ${A}`,
  trailingSpaces: A.replaceAll('\n', '  \n'),
  leadingSpacesBody: block('CERTIFICATE', a.map((l) => `  ${l}`)),
  blankAfterBegin: block('CERTIFICATE', ['', ...a]),
  blankMiddle: block('CERTIFICATE', [a[0], '', ...a.slice(1)]),
  blankBeforeEnd: block('CERTIFICATE', [...a, '']),
  spacesLine: block('CERTIFICATE', [a[0], '   ', ...a.slice(1)]),
  twoBlankAfterBegin: block('CERTIFICATE', ['', '', ...a]),
  header: block('CERTIFICATE', ['Comment: x', '', ...a]),
  headerNoBlank: block('CERTIFICATE', ['Comment: x', ...a]),
  procType: block('CERTIFICATE', ['Proc-Type: 4,ENCRYPTED', '', ...a]),
  otherBlank: `-----BEGIN X-----\n\n-----END X-----\n${A}`,
  noFinalNewline: A.trimEnd(),
  noEnd: A.split('-----END')[0] + B,
  wrongEnd: A.replace('END CERTIFICATE', 'END X') + B,
  oneLine: block('CERTIFICATE', [a.join('')]),
  shortLines: block('CERTIFICATE', a.join('').match(/.{1,10}/g)),
  oddLines: block('CERTIFICATE', a.join('').match(/.{1,7}/g)),
  longLine: block('CERTIFICATE', [a.join('') + ' '.repeat(300)]),
  dashInside: `${A}-----BEGIN\n${B}`,
  nul: `${A}\0\n${B}`,
  empty: '',
  junk: 'nothing here\n',
  trustedFirst: block('TRUSTED CERTIFICATE', a) + B,
  keyWithHeader: block('RSA PRIVATE KEY', ['Proc-Type: 4,ENCRYPTED', 'DEK-Info: AES-128-CBC,00', '', 'AAAA']) + A,
  indentedFirst: ` ${A}${B}`,
  headerAfterGood: A + block('CERTIFICATE', ['Comment: x', '', ...body(B)]) + B,
  secondBom: `${A}\ufeff${B}`,
  blankAfterBeginOfKey: block('PRIVATE KEY', ['', 'AAAA']) + A,
  blankInKey: block('PRIVATE KEY', ['AAAA', '', 'AAAA']) + A,
  paddedShort: block('CERTIFICATE', [a.join('').slice(0, -1)]) + B,
};
for (const code of [0, 1, 8, 9, 11, 12, 13, 27, 31, 32, 127, 160]) {
  const sign = String.fromCharCode(code);
  for (const [place, at] of [['start', 0], ['middle', 10], ['end', a[0].length]]) {
    files[`sign${code}-${place}`] = block('CERTIFICATE', [a[0].slice(0, at) + sign + a[0].slice(at), ...a.slice(1)]) + B;
  }
}
const out = [];
const file = `${fs.mkdtempSync('/tmp/ksp-extra-')}/f.pem`;
for (const [name, text] of Object.entries(files)) {
  fs.writeFileSync(file, text);
  const got = JSON.parse(execFileSync(N, ['-e', 'process.stdout.write(JSON.stringify(require("tls").getCACertificates("extra")))'], { env: { NODE_EXTRA_CA_CERTS: file, PATH: process.env.PATH }, stdio: ['ignore', 'pipe', 'ignore'] }).toString());
  out.push({ name, text, got });
}
fs.rmSync(file.slice(0, -6), { recursive: true });
fs.writeFileSync(new URL('extra.json', import.meta.url), `${JSON.stringify(out)}\n`);
