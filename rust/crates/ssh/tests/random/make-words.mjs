// Random connections and lines for connection-words.js, with the answers of the Node version.
//
//   node make-words.mjs OUT.jsonl.gz SEED COUNT
import { connectionMask, connectionNames } from '../../../../../src/kinds/ssh/connection-words.js';
import { random as seeded, write } from './seeded.mjs';

const [out, seed = 'seed', count = '4000'] = process.argv.slice(2);
const { chance, pick, some } = seeded(seed);

const NAMES = ['web1', 'web1.example.com', 'WEB1', 'db1', 'bastion1', 'deploy', 'alice', 'İstanbul', 'straße', 'ΟΔΟΣ', 'x', 'é', '😀a', '22', '2222',
  '192.0.2.5', '2001:db8::1', '::1', 'a.b', 'nc', 'ssh', '-x', '%h', '%', 'fe80'];
const SIGNS = ['@', ':', ',', '/', '=', '[', ']', ' ', '\t', '\n', '\u2028', '-', '.', '%', '', '//', '@@', 'ssh://', '\ufeff', '\r'];
const word = () => Array.from({ length: 1 + Math.floor(some([1, 1, 1, 1], 4).length) }, () => pick(NAMES) + (chance(0.6) ? pick(SIGNS) : '')).join('');
const KEYS = ['HostName', 'user', 'User', 'PORT', 'ProxyJump', 'proxycommand', 'LocalForward', 'RemoteForward', 'DynamicForward', 'Compression', '', 'Us er', 'U1'];
const BETWEEN = ['=', ' ', ' = ', '\t', ' \t', '\t =', '  ', '==', '', '=\n', '\n=', '\u00a0=', '= \r '];
const setting = () => pick(['', '', '', ' ', '\n']) + pick(KEYS) + pick(BETWEEN) + (chance(0.95) ? word() : '');
const FLAGS = ['-p', '-l', '-J', '-L', '-R', '-D', '-W', '-Z', '-o'];
const BITS = ['1.2.3.4', '1.2.3.4.5', '1234.1.1.1', '1.1.1.1234', '01.2.3.004', '::', ':::', '1::2', 'a:b:c', 'abcde:1:2', '1:2:3:4:5:6:7:8', '1:2:3:4:5:6:7:8:9',
  'FE80::1%eth0', '::ffff:192.0.2.9', '12:34', '12:34:56', 'g::1', '1::g', '[::1]:22', 'port', 'sent', '_', '.22', '22.', '22x', '(', ')', "'", '\u212a', 'ſ', ' ', ' ', ' '];

const lines = [];
for (let i = 0; i < Number(count); i += 1) {
  const connection = {
    host: word(),
    extra: Array.from({ length: some([1, 1, 1, 1, 1, 1], 6).length }, () => (chance(0.5) ? pick(FLAGS) : word())),
    options: Array.from({ length: some([1, 1, 1], 3).length }, setting),
  };
  const names = connectionNames(connection);
  const known = names.map(([text]) => text);
  const text = Array.from({ length: 1 + some([1, 1, 1, 1, 1, 1, 1, 1], 8).length }, () => {
    const bit = known.length > 0 && chance(0.45) ? pick(known) : pick([...BITS, ...NAMES]);
    return (chance(0.2) ? bit.toUpperCase() : bit) + pick(['', ' ', ' ', '.', ':', ',']);
  }).join('');
  lines.push({ ...connection, names, text, shown: connectionMask(connection)(text) });
}
write(out, lines);
