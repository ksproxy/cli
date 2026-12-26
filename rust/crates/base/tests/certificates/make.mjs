// Makes certificates with names of many shapes, and texts around them, and writes what readExtraCas of src/trust.js
// makes of each, for trust::the_certificates_of_a_file_are_read_as_node_reads_them. Needs `openssl`.
//   node make.mjs OUT.json SEED COUNT
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { readExtraCas } from '../../../../../src/inventory/trust.js';

const [out, seed, count] = process.argv.slice(2);
let state = [...seed].reduce((n, c) => Math.imul(n ^ c.charCodeAt(0), 0x01000193), 0x811c9dc5) >>> 0;
const next = () => {
  state = (state + 0x6d2b79f5) >>> 0;
  let n = Math.imul(state ^ (state >>> 15), state | 1);
  n ^= n + Math.imul(n ^ (n >>> 7), n | 61);
  return (n ^ (n >>> 14)) >>> 0;
};
const below = (n) => next() % n;
const one = (list) => list[below(list.length)];

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'ksp-certs-'));
const key = path.join(dir, 'key.pem');
execFileSync('openssl', ['genpkey', '-algorithm', 'ed25519', '-out', key]);

const NAMES = ['CN', 'CN', 'CN', 'O', 'OU', 'C', 'L', 'ST', 'street', 'SN', 'GN', 'title', 'serialNumber', 'emailAddress', 'DC', 'UID', 'name', 'initials', 'generationQualifier', 'dnQualifier', 'pseudonym', 'description', 'businessCategory', 'postalCode', 'postalAddress', 'postOfficeBox', 'telephoneNumber', 'organizationIdentifier', 'unstructuredName', 'unstructuredAddress', 'jurisdictionC', 'jurisdictionST', 'jurisdictionL', '1.2.3.4', '2.5.4.45', '2.5.4.51', '2.5.4.51', '2.5.4.51'];
const PIECES = ['a', 'Root', 'CA', ' ', ',', '+', '"', '\\', '<', '>', ';', '#', '=', '/', '\t', '\u0001', '\u007f', 'é', '中', '😀', '\u00a0', '\u2028', 'x y', '.', '-', '0', '*', '(', ')', "'"];
const value = () => {
  const text = Array.from({ length: 1 + below(6) }, () => one(PIECES)).join('');
  return below(8) === 0 ? one([' ', '#']) + text : below(8) === 0 ? `${text} ` : text;
};
// In the text of -subj, "/" and "+" part the names and "\" escapes.
const escaped = (text) => text.replace(/[\\/+]/g, '\\$&');
// Two letters for a country.
const valueOf = (name) => (name === 'C' || name === 'jurisdictionC' ? one(['DE', 'US', 'VN']) : escaped(value()));

function certificate() {
  const rdns = Array.from({ length: below(5) }, () => {
    const first = one(NAMES);
    let rdn = `/${first}=${valueOf(first)}`;
    if (below(6) === 0) {
      const second = one(NAMES);
      rdn += `+${second}=${valueOf(second)}`;
    }
    return rdn;
  }).join('') || '/';
  const config = path.join(dir, 'c.cnf');
  const mask = one(['utf8only', 'default', 'nombstr', 'MASK:0x0800', 'MASK:0x0100', 'MASK:0x2002']);
  fs.writeFileSync(config, `[req]\ndistinguished_name=d\nstring_mask=${mask}\nprompt=no\n[d]\nCN=x\n`);
  try {
    return execFileSync('openssl', ['req', '-x509', '-new', '-key', key, '-config', config, '-utf8', '-multivalue-rdn',
      '-subj', rdns, '-days', String(one([1, 20, 29, 30, 31, 365, 3650, 9000, 20000]))], { stdio: ['ignore', 'pipe', 'ignore'] }).toString();
  } catch {
    return null;
  }
}

// What a file can hold around and in its blocks.
function mutated(pem, other) {
  const lines = pem.trimEnd().split('\n');
  const body = lines.slice(1, -1).join('');
  return one([
    () => `text before\n${pem}text after\n${other}`,
    () => pem.replaceAll('\n', '\r\n'),
    () => pem.trimEnd(),
    () => pem + pem,
    () => `-----BEGIN CERTIFICATE-----\n${body}\n-----END CERTIFICATE-----\n`,
    () => pem.replaceAll('CERTIFICATE', 'TRUSTED CERTIFICATE'),
    () => pem.replaceAll('CERTIFICATE', 'X509 CERTIFICATE'),
    () => lines.slice(0, -1).join('\n'),
    () => lines.slice(0, -1).join('\n') + '\n' + other,
    () => lines.slice(0, 3).join('\n') + '\n-----END CERTIFICATE-----\n',
    () => `${lines[0]}\n-----END CERTIFICATE-----\n`,
    () => `${lines[0]}\n!!!!\n${lines.slice(1).join('\n')}\n`,
    () => `${lines[0]}\nProc-Type: 4,ENCRYPTED\n\n${lines.slice(1).join('\n')}\n`,
    () => `${lines[0]}\n\n${lines.slice(1).join('\n')}\n`,
    () => `${lines[0]}\n  ${lines.slice(1, -1).join('\n  ')}\n${lines.at(-1)}\n`,
    () => ` ${pem}`,
    () => `${lines[0]} \n${lines.slice(1).join('\n')} \n`,
    () => `x${pem}`,
    () => `${lines[0]}${body}${lines.at(-1)}`,
    () => `${lines[0]}\n${Buffer.concat([Buffer.from(body, 'base64'), Buffer.from([0, 1, 2])]).toString('base64')}\n${lines.at(-1)}\n`,
    () => `${lines[0]}\n${body.slice(0, -4)}\n${lines.at(-1)}\n`,
    () => pem.replace('-----END CERTIFICATE-----', '-----END TRUSTED CERTIFICATE-----'),
    () => `-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n${pem}`,
    () => `${lines[0]}\n${body.slice(0, 40)}\n\n${body.slice(40)}\n${lines.at(-1)}\n`,
    () => `${lines[0]}\n${body}\n\n${lines.at(-1)}\n`,
    () => `${lines[0]}\n${body}\n \t\n${lines.at(-1)}\n`,
    () => `${lines[0]}\n\n\n${body}\n${lines.at(-1)}\n`,
    () => {
      const sign = one(['\v', '\f', '\0', '\t', ' ', '\r', '\u0001', '\u001b', '\u007f', '\u00a0']);
      const at = below(body.length + 1);
      return `${lines[0]}\n${body.slice(0, at)}${sign}${body.slice(at)}\n${lines.at(-1)}\n`;
    },
    () => 'no certificate\n',
    () => '',
  ])();
}

const cases = [];
let last = '';
while (cases.length < Number(count)) {
  const pem = certificate();
  if (pem === null) continue;
  const text = below(4) === 0 ? mutated(pem, last || pem) : pem;
  last = pem;
  let result;
  try {
    result = readExtraCas([{ written: 'ca.pem', path: '/ca.pem' }], { read: () => text })
      .map((c) => ({ pem: c.pem, name: c.name, notAfter: c.notAfter.getTime() }));
  } catch (err) {
    result = { error: err.message };
  }
  cases.push({ text, result });
}
fs.rmSync(dir, { recursive: true, force: true });
fs.writeFileSync(out, `${JSON.stringify(cases)}\n`);
