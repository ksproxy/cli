// Random calls of `decide` and `validate` of the kind local, with the answers of the Node version.
//
//   node make.mjs OUT.jsonl SEED COUNT
//
// KSPROXY_PLATFORM=darwin (or linux) adds what differs between systems: names in another letter case, other
// spellings of a folder, composed and decomposed names, and calls of record, open and forCheck. Such a file holds for
// the machine that made it. Without it the calls are for linux and hold on every machine.
//
// The first line is the folder that both sides build. In it and after it "@B" stands for the real path of the folder,
// "@T" for its path through /tmp, "@D" and "@E" for these two behind /System/Volumes/Data. Every other line is
// {"f", "raw": [argument texts], "marked", "want"} or "threw" in place of "want".
import fs from 'node:fs';
import path from 'node:path';
import { marked } from '../../../../../src/rules/allowlist.js';
import localKind from '../../../../../src/kinds/local/index.js';

const [out, seedText = 'seed', countText = '4000'] = process.argv.slice(2);
const platform = process.env.KSPROXY_PLATFORM || 'linux';
const variants = Boolean(process.env.KSPROXY_PLATFORM);
const DATA = '/System/Volumes/Data';
// The same name composed and decomposed.
const NFC = 'caf\u00e9';
const NFD = 'cafe\u0301';
const ONLY_NFD = 'ne\u0301e';

let state = [...seedText].reduce((h, c) => Math.imul(h ^ c.charCodeAt(0), 16777619) >>> 0, 2166136261);
const random = () => {
  state = (state + 0x6d2b79f5) >>> 0;
  let t = state;
  t = Math.imul(t ^ (t >>> 15), t | 1);
  t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};
const chance = (p) => random() < p;
const pick = (list) => list[Math.floor(random() * list.length)];
const some = (list, max) => Array.from({ length: Math.floor(random() * (max + 1)) }, () => pick(list));

const FOLDER = {
  dirs: ['work/sub', 'work/docs/private', 'work/.hidden', 'work/venv/bin', 'st/session', 'cfg', 'home', 'outdir'],
  files: ['work/a.txt', 'work/sub/b.txt', 'work/docs/a.md', 'work/docs/private/x.md', 'work/docs/server.pem', 'work/.env',
    'work/prod+creds', 'work/a:b', 'work/-n', 'work/keep.txt', 'outside.txt', 'kube.yaml', 'st/session/session.json'],
  links: [['work/link', '@B/outside.txt'], ['work/dirlink', '@B/outdir'], ['work/dangling', '@B/nothing'],
    ['work/stlink', '@B/st'], ['work/kubelink', '@B/kube.yaml'], ['work/self', '.'], ['work/loop', 'loop'],
    ['work/docs/tosub', '@B/work/sub'], ['cwdlink', '@B/work']],
};

if (variants) {
  FOLDER.dirs.push(`work/${NFC}`, 'work/Mixed', 'work/sub/state');
  FOLDER.files.push(`work/${NFC}/x.txt`, `work/${ONLY_NFD}`, 'work/Mixed/Id_RSA', 'work/sub/kube.yaml');
  FOLDER.links.push(['work/tmplink', '@T/st'], ['work/datalink', '@D/st'], ['work/datatmp', '@E/outside.txt'],
    ['work/inlink', '@D/work/sub'], ['work/uni', NFD], ['homelink', '@B/HOME']);
}

const made = fs.mkdtempSync('/tmp/ks-rnd-');
const base = fs.realpathSync(made);
const byTmp = base.startsWith('/private/tmp/') ? base.slice('/private'.length) : base;
const SPELLINGS = [['@E', DATA + byTmp], ['@D', DATA + base], ['@B', base], ['@T', byTmp]];
const here = (text) => SPELLINGS.reduce((t, [name, at]) => t.replaceAll(name, at), text);
// The longest first; where /tmp is no link, "@T" and "@B" are one folder, which is written "@B".
const back = (text) => SPELLINGS.reduce((t, [name, at]) => t.replaceAll(at, name), text);
for (const dir of FOLDER.dirs) fs.mkdirSync(path.join(base, dir), { recursive: true });
for (const file of FOLDER.files) fs.writeFileSync(path.join(base, file), 'x\n');
for (const [link, to] of FOLDER.links) fs.symlinkSync(here(to), path.join(base, link));

const PROGRAMS = ['cat', 'ls', 'grep', 'sed', 'gsed', 'find', 'tar', 'bsdtar', 'sort', 'zip', 'unzip', 'cpio', 'split', 'install',
  'diff3', 'git', 'sh', 'python3', './run.sh', 'venv/bin/run', '/bin/cat', 'echo', 'cp', 'CAT', 'docker-compose', '-x'];
const WORDS = ['a.txt', 'sub', 'sub/b.txt', 'docs', 'docs/a.md', 'docs/', 'docs/private', 'docs/private/x.md', 'docs/server.pem',
  '.env', '.hidden', '.', '..', '../x', 'sub/../a.txt', 'link', 'link/', 'dirlink/x', 'dangling', 'stlink', 'stlink/session',
  'kubelink', 'self', 'self/a.txt', 'loop', 'docs/tosub/b.txt', 'prod+creds', 'a:b', 'keep.txt', 'new', 'no/where',
  '/etc/hosts', '~', '~/x', '-n', '-l', '-la', '--all', '--color=auto', '--file=a.txt', '--file=link', '--output=docs/x',
  '-oout', '-osub/b.txt', '-f', '--', '-', '---', '-exec', '-I', '-C', 'xf', 'xIf', '-xPf', '--to-command=sh', '--checkpoint=1',
  '--use=gzip', '-TT', '-:', 'web1:x', '--compress-prog=sh', '--filter', '--strip', '1e', '-e', '-ne', 's,a,b,', 's,a,b,e', 's:a:b:w',
  '-i', '-l', '5', '/x/e', '1,5p', 'a=b', 'a=.env', 'k@sub', 'x,y', 'a%b', 'main..dev', 'TODO', 'é', '😀', 'a;b', '$(id)', '"q"', '*',
  '...', 'a\\ b', 'file:x', 'a'.repeat(520), 'sub/'.repeat(3)];
const RULE_WORDS = ['*', '...', 'a.txt', 'sub', '-n', '-l', '--all', '/etc/hosts', '../x', '.env', 'link', 'keep.txt', 'docs/a.md', '\\*',
  '-exec', '$(id)', '"q"', 'stlink', 'a=b', 'docs', '-o', '--file=a.txt'];
const PATTERNS = ['.*', '\\S+', '-n \\S+', 'a\\.txt', '(a\\.txt|link)', '[a-z/.]+', '-oout', '-fa\\.txt|x', '--file=link', '--file=a\\.txt',
  '\\.env', 'keep\\.txt', '-n -v', '\\.\\./x', '/etc/hosts', '~/x', 'k@sub', 'stlink', 'docs/a\\.md', '(?:-l )?sub', 'x=~/y'];
const PATHS = ['.', 'docs', 'docs/*.md', 'sub', 'a.txt', '**', '**/*.md', 'DOCS', 'docs/private', 'new', 'link', '*.txt', 'no/**'];
const PROTECT = ['keep.txt', 'docs/private', 'sub', 'prod+creds', 'a.txt', 'gone', 'link'];
const CWDS = ['@B/cwdlink', '@B', '@B/st', '@B/st/session', '@B/cfg', '@B/gone', '@B/work/a.txt', '/', '@B/work/dangling', '@B/work/sub', ''];
const PROTECTED = ['@B/kube.yaml', '@B/work/sub/kube.yaml', '@B/work/a.txt', '@B/elsewhere'];
const STATE = ['@B/st'];
const CONFIG = ['@B/cfg'];
if (variants) {
  WORDS.push('A.TXT', 'Sub', 'SUB/b.txt', 'DOCS', 'Docs/Private', 'DOCS/PRIVATE/x.md', '.ENV', '.Env', 'KEEP.TXT', 'Keep.txt', 'LINK',
    'StLink', 'STLINK/session', 'KUBELINK', 'Mixed', 'mixed/id_rsa', 'Mixed/Id_RSA', 'tmplink', 'tmplink/session', 'datalink',
    'datalink/session', 'datatmp', 'inlink', 'inlink/b.txt', 'sub/kube.yaml', 'SUB/KUBE.YAML', 'sub/state', NFC, NFD, `${NFC}/x.txt`,
    `${NFD}/x.txt`, ONLY_NFD, 'n\u00e9e', 'uni/x.txt', '.SSH', 'ID_RSA', 'SERVER.PEM');
  RULE_WORDS.push('A.TXT', 'Sub', 'KEEP.TXT', '.ENV', 'STLINK', NFC, NFD, `${NFC}/x.txt`, `${NFD}/x.txt`, 'tmplink', 'datalink',
    'SUB/kube.yaml', `${DATA}/private/etc/hosts`, '/private/etc/hosts');
  PATTERNS.push('A\\.TXT', 'SUB/b\\.txt', '\\.ENV', 'Keep\\.TXT', `${NFC}/x\\.txt`, `${NFD}/x\\.txt`, `${NFC}|${NFD}`, ONLY_NFD,
    'n\u00e9e', 'tmplink|datalink', '[A-Za-z/._]+', '\\S+/x\\.txt', 'StLink/session');
  PATHS.push('Docs', 'SUB', 'A.TXT', NFC, NFD, 'mixed', 'inlink', 'd*/PRIVATE');
  PROTECT.push('KEEP.TXT', 'Docs/Private', 'SUB', NFC, NFD, 'mixed', 'inlink', 'sub/state');
  CWDS.push('@T/work', '@D/work', '@E/work', '@B/WORK', '@B/Work/sub', '@T', '@D', '@E/st', '@B/ST', '@B/Cfg', '@B/home', '@B/HOME',
    '@D/home', '@B/homelink', `@B/work/${NFC}`, `@B/work/${NFD}`, '@B/work/Mixed', '@D/work/SUB', `${DATA}/private/etc`, '/private/tmp', '/tmp',
    `${DATA}/private/tmp`, DATA, '/System', '/private', '/etc', '/dev', '@B/work/datalink', '@B/work/tmplink');
  PROTECTED.push('@T/kube.yaml', '@D/kube.yaml', '@E/kube.yaml', '@B/KUBE.YAML', '@B/work/SUB/kube.yaml', `@B/work/${NFD}/x.txt`,
    `@B/work/${NFC}/x.txt`, '@D/work/sub/kube.yaml', '@T/work/Mixed/Id_RSA', `@B/work/${ONLY_NFD}`);
  STATE.push('@B/ST', '@T/st', '@D/st', '@E/st', '@B/work/sub/state', '@D/work/SUB/state', '@B/work/Sub/State', `@B/work/${NFD}/st`,
    '@B/work/tmplink');
  CONFIG.push('@B/CFG', '@T/cfg', '@D/cfg', '@E/cfg', '@B/work/sub/state', '@D/work/Mixed');
}
const JUNK = [null, 5, true, 'x', {}, [], [5], [null], { a: 1 }, ['a', 5]];

function rule() {
  const program = pick(PROGRAMS);
  const kind = random();
  if (kind < 0.55) return [program, ...some(RULE_WORDS, 3)].join(' ');
  if (kind < 0.85) return `regex(${program.replaceAll('.', '\\.')} ${pick(PATTERNS)})`;
  if (kind < 0.9) return pick(['* ...', '...', '*', '', '  ', 'regex(.*)', 'regex(cat', 'regex()', 'regex(^uptime$)', 'regex(cat|rm a)', `regex(^${program}$)`]);
  return program;
}

function target() {
  const t = {
    kind: 'local',
    name: 'infra',
    cwd: chance(variants ? 0.7 : 0.85) ? '@B/work' : pick(CWDS),
    allow: chance(0.9) ? [rule(), ...some([null], 0), ...Array.from({ length: Math.floor(random() * 3) }, rule)] : [],
  };
  if (chance(0.25)) t.block = [rule()];
  if (chance(0.35)) t.paths = [pick(PATHS), ...some(PATHS, 2)];
  if (chance(0.45)) t.listedPrograms = [...some(PROGRAMS, 6), 'sed', 'cat'];
  if (chance(0.3)) t.protect = [pick(PROTECT), ...some(PROTECT, 1)];
  if (chance(0.4)) t.protected = chance(variants ? 0.4 : 0.7) ? [] : [pick(PROTECTED)];
  if (chance(0.3)) {
    t.review = chance(0.9) ? true : pick(['yes', 1, false]);
    t.programs = some(PROGRAMS, 4);
  }
  // As an edited session file.
  if (chance(0.12)) {
    const key = pick(['allow', 'block', 'paths', 'listedPrograms', 'protect', 'protected', 'review', 'programs', 'cwd', 'name']);
    if (chance(0.25)) delete t[key];
    else t[key] = chance(0.5) && Array.isArray(t[key]) ? [...t[key], pick(JUNK)] : pick(JUNK);
  }
  return t;
}

function command(t) {
  if (chance(0.01)) return pick(JUNK);
  const rules = Array.isArray(t.allow) ? t.allow.filter((r) => typeof r === 'string' && r !== '') : [];
  let words;
  if (rules.length > 0 && chance(0.55)) {
    const r = pick(rules);
    words = r.startsWith('regex(')
      ? [r.slice(6).split(' ')[0].replace(/[\\^$)]/g, ''), ...some(WORDS, 3)]
      : r.split(' ').flatMap((w) => (w === '*' ? [pick(WORDS)] : w === '...' ? some(WORDS, 3) : [w]));
  } else {
    const listed = Array.isArray(t.listedPrograms) && chance(0.8) ? t.listedPrograms : PROGRAMS;
    words = [pick(listed.length > 0 ? listed : PROGRAMS), ...some(WORDS, 4)];
  }
  return words.join(chance(0.97) ? ' ' : pick(['  ', '\t', '\n']));
}

const ITEMS = [...PATHS, ...PROTECT, '', '/abs', '~/x', '~', '../x', 'a/../b', 'a**', '**b/x', './docs/', 'x\u0001', 'x'.repeat(513), 'é'.repeat(257), './/.', 5, null];
const NAMES = [...PROGRAMS, '', '-x', '--', 'a b', 'a*', 'é', 'a:b', 'g++', 'x_y-z.1', 5, null];

function entry() {
  const e = { name: 'infra', cwd: chance(0.9) ? '/srv/infra' : pick(['/srv/a/', '/srv/b/../a', 'rel', '', 5, null, '//x//y/.']) };
  if (chance(0.8)) e.allow = chance(0.9) ? [rule(), ...Array.from({ length: Math.floor(random() * 2) }, rule)] : pick(JUNK);
  if (chance(0.2)) e.block = chance(0.8) ? [rule()] : pick(JUNK);
  if (chance(0.3)) e.description = pick(['d', '', null, 5]);
  if (chance(0.35)) e.protect = chance(0.85) ? [pick(ITEMS), ...some(ITEMS, 2)] : pick(JUNK);
  if (chance(0.4)) e.paths = chance(0.85) ? [pick(ITEMS), ...some(ITEMS, 2)] : pick(JUNK);
  if (chance(0.4)) e.programs = chance(0.85) ? [pick(NAMES), ...some(NAMES, 2)] : pick(JUNK);
  if (chance(0.05)) e[pick(['host', 'protect', 'paths', 'programs'])] = pick([Array.from({ length: 51 }, (_, i) => `p${i}`), 'h', []]);
  return e;
}

process.env.HOME = path.join(base, 'home');

function environment() {
  const env = {
    KSPROXY_STATE_DIR: variants && chance(0.4) ? pick(STATE) : '@B/st',
    KSPROXY_CONFIG_DIR: variants && chance(0.4) ? pick(CONFIG) : '@B/cfg',
  };
  if (variants) env.PATH = [pick(['@B/outdir', '@D/work', '@B/WORK/sub', '@T/work/sub', '/usr/bin', '.', '']), pick(['/bin', '@E/outdir', '@B/work/inlink'])].join(':');
  return env;
}

// A target as start has it, for the functions that are not decide.
function selected() {
  const t = { kind: 'local', name: 'infra', description: '', cwd: chance(0.5) ? '@B/work' : pick(CWDS.filter(Boolean)), allow: ['ls'], block: [] };
  if (chance(0.4)) t.protect = [pick(PROTECT)];
  return t;
}

const files = () => (chance(0.3) ? [] : [pick(PROTECTED), ...some(PROTECTED, 1)]);

// The call and its arguments, and how Node makes it.
function call() {
  const kind = random();
  if (variants && kind < 0.05) {
    const t = selected();
    const ctx = { env: environment(), selected: [t, ...some([selected()], 1)], secretFiles: files(), reviewed: false };
    return ['record', [t, ctx], (a) => localKind.record({ target: a[0] }, a[1])];
  }
  if (variants && kind < 0.1) {
    return ['open', [selected(), { env: environment(), secretFiles: files() }], (a) => {
      const got = localKind.open(a[0], a[1]);
      return got.ok ? { ok: true, extras: got.extras, ...(got.notes ? { notes: got.notes } : {}) } : got;
    }];
  }
  if (variants && kind < 0.15) {
    return ['forCheck', [selected(), { env: environment(), secretFiles: files() }], (a) => localKind.forCheck(a[0], a[1])];
  }
  if (!variants && kind < 0.15) {
    return ['validate', [entry()], (a) => localKind.validate(a[0], 'local "infra"', { reviewers: {} })];
  }
  const t = target();
  return ['decide', [t, command(t), environment()], (a) => localKind.decide(a[0], a[1], a[2], platform)];
}

const lines = [JSON.stringify({ folder: FOLDER, platform })];
for (let i = 0; i < Number(countText); i += 1) {
  const [f, args, run] = call();
  const marking = f === 'decide' && chance(0.3);
  const raw = args.map((arg) => JSON.stringify(arg));
  const line = { f, raw, marked: marking };
  try {
    const real = raw.map((text) => JSON.parse(here(text)));
    const answer = () => run(real);
    line.want = JSON.parse(back(JSON.stringify(marking ? marked(answer) : answer())));
  } catch (err) {
    line.threw = back(String(err.message));
  }
  lines.push(JSON.stringify(line));
}
fs.writeFileSync(out, `${lines.join('\n')}\n`);
fs.rmSync(base, { recursive: true, force: true });
