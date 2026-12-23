// Random routes and words for streamArgs and runArgs of tunnel.js, broken types among them, and hosts for the names of
// the sockets, with the answers of the
// Node version. The arguments are kept as the JSON text that was given.
//
//   node make-tunnels.mjs OUT.jsonl.gz SEED COUNT
import { runArgs, sharedMasters, streamArgs } from '../../../../../src/kinds/engines/tunnel.js';
import { random as seeded, write } from './seeded.mjs';

const [out, seed = 'seed', count = '4000'] = process.argv.slice(2);
const { chance, pick, some } = seeded(seed);

const ODD = [' ', '\t', '\n', "'", '"', ';', '$', '`', '|', '&', '<', '(', '*', '?', '~', '\\', '#', '!', '{', '\r', '\0', 'é', '\u00a0', '\ufeff', '=', '==', ':=', '-', '--', '%', '@', '[', ']', ':', ',', '\u212a', 'ſ'];
const JUNK = [null, 5, true, '', {}, [], ['a'], { 0: 'ssh h' }, -0.5];
const HOSTS = ['web1', 'ops@bastion1', 'bastion1.example.com', '192.0.2.10', 'user2@192.0.2.20', 'a_b', '-x', 'h.', 'UPPER1'];
const FLAGS = ['-i .ssh/k1', '-p 2222', '-p2222', '-l alice', '-4', '-C', '-q', '-J bastion9', '-Jbastion9', '-o ProxyJump=bastion9', '-oProxyJump=bastion9',
  '-o ProxyJump bastion9', '-o proxyJUMP=b9', '-O ProxyJump=b9', '-oproxyjumps=b9', '-o LogLevel=INFO', '-oLogLevel=DEBUG', '-o Port=2222', '-o BatchMode=yes', '-o BatchMode=no', '-o ProxyCommand=id',
  '-o StrictHostKeyChecking=no', '-o UserKnownHostsFile=/dev/null', '-o ConnectTimeout=5', '-i proxyjump', '-i ProxyJump=x', '-W a:1', '-F x', '-A', '-tt', '--', '-o', '-i'];
const jump = () => {
  if (chance(0.03)) return pick(JUNK);
  const words = [chance(0.97) ? 'ssh' : pick(['scp', 'SSH', '/usr/bin/ssh', '']), ...some(FLAGS, 3), pick(HOSTS), ...(chance(0.04) ? [pick(['id', '--', '-p 1'])] : [])];
  const text = words.join(chance(0.9) ? ' ' : pick(['  ', '\t', '\u00a0', '\n']));
  return chance(0.05) ? text + pick(ODD) : text;
};
const jumps = () => (chance(0.04) ? pick(JUNK) : Array.from({ length: pick([0, 0, 1, 1, 1, 2, 2, 3, 5, 6]) }, jump));
const NAMES = ['db1', 'db1.example.com', '192.0.2.30', '[::1]', '[2001:db8::5]', '[::ffff:192.0.2.1]', '[:::1]', '[1::2::3]', '[fe80::1%eth0]', '::1', 'a-', '-a', 'a_b', 'a..b', 'x'.repeat(63), 'x'.repeat(64), `${'a.'.repeat(126)}a`, `${'a.'.repeat(127)}a`, '', 'é', '1', '[::]', '[1:2:3:4:5:6:7:8]', '[1:2:3:4:5:6:1.2.3.4]', '[1.2.3.4]', '[::01.2.3.4]'];
const PORTS = ['5432', '1', '65535', '65536', '99999', '0', '05432', '', ' 5432', '5432\n', '+1', '1e3', '100000', '5432:1', '\u0661'];
const to = () => {
  if (chance(0.03)) return pick(JUNK);
  const text = `${pick(NAMES)}${chance(0.95) ? ':' : ''}${chance(0.6) ? '5432' : pick(PORTS)}`;
  return chance(0.05) ? text + pick(ODD) : text;
};
const WORDS = ['sqlite3', '-init', '/dev/null', '-readonly', '/srv/shop/shop.db', 'a_b.c/d:e@f%g+h=i,j-k', '--version', 'BatchMode=yes', '--', 'A0'];
const words = () => (chance(0.05) ? pick(JUNK) : Array.from({ length: pick([0, 1, 1, 2, 3, 4]) }, () => {
  if (chance(0.02)) return pick(JUNK);
  const word = pick(WORDS);
  if (chance(0.9)) return word;
  const at = Math.floor(word.length * pick([0, 0.5, 1]));
  return word.slice(0, at) + pick(ODD) + word.slice(at);
}));

const lines = [];
for (let i = 0; i < Number(count); i += 1) {
  const f = pick(['streamArgs', 'runArgs']);
  const raw = JSON.stringify({ socket: '/state/s/tnl-0a1b2c3d', jumps: jumps(), ...(f === 'streamArgs' ? { to: to() } : { words: words() }) });
  const line = { f, raw };
  try {
    line.want = (f === 'streamArgs' ? streamArgs : runArgs)(JSON.parse(raw));
  } catch (err) {
    line.threw = err.message;
  }
  lines.push(line);
}
// The socket of a first server is named by a hash of it. Each host has its own connections, so that no two meet.
for (let i = 0; i < Number(count) / 10; i += 1) {
  const host = Array.from({ length: pick([1, 1, 2, 3, 8]) }, () => pick([...HOSTS, ...NAMES, ...ODD, 'ü', '😀', String(i)])).join(pick(['', '.', '@', ' ']));
  const raw = JSON.stringify({ host });
  lines.push({ f: 'socketFor', raw, want: sharedMasters({ KSPROXY_STATE_DIR: '/state' }).socketFor(host) });
}
write(out, lines);
