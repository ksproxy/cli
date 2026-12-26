// Random calls of the kind ssh, whole targets and broken ones, with the answers of the Node version.
//
//   node make-calls.mjs OUT.jsonl.gz SEED COUNT
//
// A line is {"f", "raw": [argument texts], "marked", "want"}, or "threw" in place of "want".
import { marked } from '../../../../../src/rules/allowlist.js';
import kind from '../../../../../src/kinds/ssh/index.js';
import { random as seeded, write } from './seeded.mjs';

const [out, seed = 'seed', count = '4000'] = process.argv.slice(2);
const { chance, pick, some } = seeded(seed);

// The home folder of the process: the test puts its own in its place.
process.env.HOME = '/home/of/node';
const PROGRAMS = ['uptime', 'cat', 'ls', 'systemctl', '/bin/df', 'git', 'sh', 'sudo', 'env', 'A=1', '-x', '=x', 'x==y', 'echo'];
const WORDS = ['a', 'b', '/etc/hosts', '-n', '--all', '*', '...', '=ls', 'a==b', 'x:=y', 'a=b', ';', '|', '&&', '$(id)', '`id`', "'a'", '"b c"', 'a;b', '~', '~/x',
  '{a,b}', '-oProxyCommand=x', '--', '-', '>', 'é', '😀', '\\', '#', '!x', '\u00a0', '\u0085', 'x\u0001', '\r', 'a\nb', '\\*', '5', '😀;', '[a]', '%h', '@', ',', '😀\ufeff'];
const RULE_WORDS = ['*', '...', 'a', 'b', '-n', '--all', '/etc/hosts', ';', '|', "'a'", '=ls', 'a==b', 'x:=y', '\\*', '$(id)', '-oProxyCommand=x', 'x\u0001', 'a\u007f', '\u0085', '"b', 'é', '\n', '\t'];
const PATTERNS = ['.*', '\\S+', 'a', '(a|b)', '(?:a )?b', '[a-z]+', '=ls', 'a==b', ';', '\\|', '\\$\\(id\\)', "'a'", '(?<x>;) b', '(?=a)a', '(?!;).*', '(?<!a);', '(?s:;)', '(?m-s:;)', '(?-m:a)',
  ' ', '  ', ' {2}', ' {0,3}', ' {1,}', ' +', ' +?', ' *', '\\ ', '(?: a)', '( )', '( | )', '(a )', '(a ){0}', '(?= )', '\\t', '\\n', '\\r', '[ ]', '[\\]] ', '\\x20', '\\u0020', '\\cA', '\\k<x>', 'a$', '^a', '$', '^',
  '\\d{3}', 'x{2}', '{a}', 'a{,2}', '[^;]', '[^]]', '\\;', '\\=', 'a\\.b', '.', '~', '#x', '&&', 'é', '\\é', '(((a )))', '((?:a)+ )', '\t', '\\\\', '(?<=a) ', '\\/', '"', '[\\\\]"', 'a|b'];
const JUNK = [null, 5, true, false, '', 'x', 'any', {}, [], [5], [null], { a: 1 }, ['a', 5], ['', 'a'], 0];
const JUMPS = ['ssh bastion1', 'ssh  -i .ssh/key user@192.0.2.10', 'ssh -p 22 -o User=x web1', 'ssh -J a,b web1', 'ssh -J a,-b web1', 'ssh -o ProxyCommand=x web1', 'ssh -o ProxyJump=-x web1', 'ssh -o Port=1 -l me db1',
  'ssh', 'scp web1', 'ssh -A web1', 'ssh ~web1', 'ssh web1;ls', 'ssh -oX web1', 'ssh web1 uptime', 'ssh =web1', '', ' ', 'ssh -web1', 'ssh -p -x web1', 'ssh -i ~/k web1', 'ssh -o PROXYJUMP=a//-b web1', 'ssh -o IdentityFile=k web1', 5, null];
const INITS = ['sudo su', 'sh', 'cd /var/log', 'su - app', 'sudo  -i', '/bin/sh', 'env A=1', 'cd a;b', '', ' ', '\t', '=x', 'a==b', 'export A=1', '-x', '. ./env', 'x/', 'time ls', 5, null, 'bash\n'];
const OPTIONS = ['Port=22', 'User=me', 'port=23', 'StrictHostKeyChecking=no', 'stricthostkeychecking=ASK', 'StrictHostKeyChecking=accept-new', 'UserKnownHostsFile=/k/%h', 'UserKnownHostsFile=~/k', 'userknownhostsfile=/k/x',
  'ProxyJump=a', 'ProxyJump=a@-b', 'ProxyJump=a%h', 'IdentityFile=/k', 'ProxyCommand=x', 'WarnWeakCrypto=no', 'X', '=x', 'Port=', 'Port==2', 'Port=-1', 'Compression=yes', 5, null, 'UserKnownHostsFile=rel'];
const HOSTS = ['web1', 'me@web1', '-x', '-oProxyCommand=x', 'web1;ls', '', 'a b', '192.0.2.5', 5, null, 'é', 'web1\n'];
const NAMES = ['PW', 'WEB1_PASSWORD', 'secret PW', 'env PW', 'pw', '1A', '', 5, null, 'PATH', 'KSPROXY_X', 'LD_PRELOAD'];
const FILES = ['/k/key', '~/k', 'secret KEY', 'env KEY', 'rel', '', 5, null, '~x', '/k/../key'];

function rule() {
  const program = pick(PROGRAMS);
  if (chance(0.5)) return [program, ...some(RULE_WORDS, 3)].join(' ');
  const pattern = Array.from({ length: 1 + Math.floor(some([1, 1, 1], 3).length) }, () => pick(PATTERNS)).join(pick(['', '', ' ']));
  if (chance(0.9)) return pick(['', ' ']) + `regex(${chance(0.7) ? `${program} ` : ''}${pattern})`;
  return pick(['* ...', '...', '*', '', '  ', 'regex(.*)', 'regex(cat', 'regex()', 'regex((?:.* )?;.*)', program]);
}
const several = (make, max) => Array.from({ length: 1 + Math.floor(some([1, 1, 1, 1, 1], max - 1).length) }, make);

function target() {
  const t = {
    kind: 'ssh', name: 'web1', description: pick(['', 'web box']), allow: chance(0.12) ? 'any' : several(rule, 4), host: 'web1.example.com',
  };
  if (chance(0.3)) t.block = several(rule, 2);
  if (chance(0.3)) t.jumps = several(() => pick(chance(0.9) ? JUMPS.slice(0, 4) : JUMPS), 3);
  if (chance(0.3)) t.init = several(() => pick(chance(0.8) ? INITS.slice(0, 3) : INITS), 3);
  if (chance(0.2)) t.review = pick([true, true, false, 'x']);
  if (chance(0.15)) {
    const key = pick(['allow', 'allow', 'block', 'jumps', 'init', 'name', 'host', 'description', 'review']);
    if (chance(0.2)) delete t[key];
    else t[key] = chance(0.5) && Array.isArray(t[key]) ? [...t[key], pick(JUNK), ...some(['uptime', '*'], 1)] : pick(JUNK);
  }
  return t;
}

function command(t) {
  if (chance(0.02)) return pick([...JUNK, ' ', '\u0000', 'x'.repeat(9000), '-', ' -x', 'cat\0a']);
  const rules = Array.isArray(t.allow) ? [...t.allow, ...(Array.isArray(t.block) ? t.block : [])].filter((r) => typeof r === 'string' && r !== '') : [];
  let words;
  if (rules.length > 0 && chance(0.6)) {
    const r = pick(rules).trim();
    words = r.startsWith('regex(')
      ? [...r.slice(6, -1).replace(/\(\?[:=!<][=!]?|[()^]|\{[^}]*\}|\$$/g, '').replace(/\\(.)/g, '$1').replace(/\.\*|\[[^\]]*\]\+?/g, () => pick(WORDS)).split('|').slice(0, 1), ...some(WORDS, 1)]
      : r.split(' ').flatMap((w) => (w === '*' ? [pick(WORDS)] : w === '...' ? some(WORDS, 3) : [w]));
  } else words = [pick(PROGRAMS), ...some(WORDS, 4)];
  return words.join(chance(0.95) ? ' ' : pick(['  ', '\t', '\n', '\u00a0']));
}

function entry() {
  const e = { name: 'web1', host: chance(0.9) ? 'web1.example.com' : pick(HOSTS), allow: chance(0.15) ? 'any' : several(rule, 2) };
  if (chance(0.1)) delete e.host;
  if (chance(0.2)) e.identityFile = pick(FILES);
  if (chance(0.3)) e.options = chance(0.9) ? several(() => pick(chance(0.6) ? OPTIONS.slice(0, 4) : OPTIONS), 3) : pick([...JUNK, Array(17).fill('Port=1')]);
  if (chance(0.3)) e.jumps = chance(0.9) ? several(() => pick(chance(0.8) ? JUMPS.slice(0, 4) : JUMPS), 6) : pick(JUNK);
  if (chance(0.3)) e.init = chance(0.9) ? several(() => pick(chance(0.8) ? INITS.slice(0, 3) : INITS), 3) : pick([...JUNK, Array(11).fill('cd x')]);
  if (chance(0.2)) e.passwordEnv = pick(NAMES);
  if (chance(0.2)) e.block = chance(0.9) ? several(rule, 2) : pick(JUNK);
  if (chance(0.2)) e.description = pick(['d', '', null, 5]);
  if (chance(0.1)) e.review = pick([{ reviewer: 'r', policy: 'p' }, { reviewer: 'none' }, ...JUNK]);
  if (chance(0.05)) e.allow = pick(JUNK);
  if (chance(0.03)) e[pick(['user', 'tunnel', 'credentials', 'kind'])] = 'x';
  return e;
}

const env = { KSPROXY_STATE_DIR: '/run/st', HOME: '/home/user', PATH: '/bin', LANG: 'C', KSPROXY_SSH: '/opt/my ssh/ssh', SECRET: 'no' };
const session = { dir: '/run/st/session', env: { ...env } };
const decision = () => ({ allowed: true, rule: 'x', command: pick(['uptime', 'cat /etc/hosts', 'echo ;']), ...(chance(0.4) ? { prefix: 'ssh -T bastion1 --' } : {}) });
const opened = () => {
  const t = target();
  return { kind: 'ssh', target: t, socket: '/run/st/s/ssh-web1', pid: pick([null, 5]) };
};
const FUNCTIONS = {
  decide: () => { const t = target(); return [t, command(t), env]; },
  validate: () => [entry(), 'ssh "web1"', { reviewers: { r: {} } }],
  ruleWarnings: () => { const t = target(); return [t]; },
  agentSection: () => [target()],
  record: () => [opened(), { reviewed: chance(0.3) }],
  command: () => [target(), decision(), session],
  checkExtra: () => [target(), decision()],
  // start gives these the checked target: the name is a text there.
  secrets: () => [{ ...entry(), ...(chance(0.5) ? { passwordEnv: pick(['PW', 'secret PW']) } : { passwordEnv: undefined }) }],
  passwordWay: () => [entry()],
  secretFiles: () => [several(entry, 3)],
  openingMessage: () => [{ host: 'web1', ...(chance(0.7) ? { jumps: several(() => pick(JUMPS.slice(0, 4)), 3) } : {}) }],
  wordsNotForReview: () => [several(() => pick(WORDS), 3)],
  sessionFiles: () => [several(opened, 2).slice(chance(0.1) ? 9 : 0)],
};
const others = Object.keys(FUNCTIONS).slice(1);

const lines = [];
// First the warnings of each pattern alone.
const each = PATTERNS.map((pattern) => ({ allow: [`regex(cat ${pattern})`], block: [`regex(${pattern})`, `regex(cat ${pattern}x)`], jumps: ['ssh bastion1'] }));
for (let i = 0; i < Number(count); i += 1) {
  const f = i < each.length ? 'ruleWarnings' : chance(0.6) ? 'decide' : pick(others);
  const marking = f === 'decide' && chance(0.3);
  const raw = (i < each.length ? [each[i]] : FUNCTIONS[f]()).map((a) => JSON.stringify(a));
  const args = raw.map((text) => JSON.parse(text));
  const line = { f, raw, marked: marking };
  try {
    const got = marking ? marked(() => kind[f](...args)) : kind[f](...args);
    line.want = got === undefined ? { $: 'undefined' } : got;
  } catch (err) {
    line.threw = String(err.message);
  }
  lines.push(line);
}
write(out, lines);
