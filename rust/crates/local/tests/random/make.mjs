// Random calls of `decide` and `validate` of the kind local, with the answers of the Node version.
//
//   node make.mjs OUT.jsonl SEED COUNT
//
// The first line is the folder that both sides build; "@B" stands for where it is. Every other line is
// {"f", "raw": [argument texts], "marked", "want"} or "threw" in place of "want".
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { marked } from '../../../../../src/allowlist.js';
import localKind from '../../../../../src/kinds/local/index.js';

const [out, seedText = 'seed', countText = '4000'] = process.argv.slice(2);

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

const base = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'ks-rnd-')));
for (const dir of FOLDER.dirs) fs.mkdirSync(path.join(base, dir), { recursive: true });
for (const file of FOLDER.files) fs.writeFileSync(path.join(base, file), 'x\n');
for (const [link, to] of FOLDER.links) fs.symlinkSync(to.replace('@B', base), path.join(base, link));
const here = (text) => text.replaceAll('@B', base);
const back = (text) => text.replaceAll(base, '@B');

const PROGRAMS = ['cat', 'ls', 'grep', 'sed', 'gsed', 'find', 'tar', 'bsdtar', 'sort', 'zip', 'unzip', 'cpio', 'split', 'install',
  'diff3', 'git', 'sh', 'python3', './run.sh', 'venv/bin/run', '/bin/cat', 'echo', 'cp', 'CAT', 'docker-compose', '-x'];
const WORDS = ['a.txt', 'sub', 'sub/b.txt', 'docs', 'docs/a.md', 'docs/', 'docs/private', 'docs/private/x.md', 'docs/server.pem',
  '.env', '.hidden', '.', '..', '../x', 'sub/../a.txt', 'link', 'link/', 'dirlink/x', 'dangling', 'stlink', 'stlink/session',
  'kubelink', 'self', 'self/a.txt', 'loop', 'docs/tosub/b.txt', 'prod+creds', 'a:b', 'keep.txt', 'KEEP.TXT', 'new', 'no/where',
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
    cwd: chance(0.85) ? '@B/work' : pick(['@B/cwdlink', '@B', '@B/st', '@B/st/session', '@B/cfg', '@B/gone', '@B/work/a.txt', '/', '@B/work/dangling', '@B/work/sub', '']),
    allow: chance(0.9) ? [rule(), ...some([null], 0), ...Array.from({ length: Math.floor(random() * 3) }, rule)] : [],
  };
  if (chance(0.25)) t.block = [rule()];
  if (chance(0.35)) t.paths = [pick(PATHS), ...some(PATHS, 2)];
  if (chance(0.45)) t.listedPrograms = [...some(PROGRAMS, 6), 'sed', 'cat'];
  if (chance(0.3)) t.protect = [pick(PROTECT), ...some(PROTECT, 1)];
  if (chance(0.4)) t.protected = chance(0.7) ? [] : [pick(['@B/kube.yaml', '@B/work/sub/kube.yaml', '@B/work/a.txt', '@B/elsewhere'])];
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
const env = { KSPROXY_STATE_DIR: '@B/st', KSPROXY_CONFIG_DIR: '@B/cfg' };
const lines = [JSON.stringify({ folder: FOLDER })];
for (let i = 0; i < Number(countText); i += 1) {
  const isValidate = chance(0.15);
  const marking = !isValidate && chance(0.3);
  let raw;
  if (isValidate) {
    raw = [JSON.stringify(entry())];
  } else {
    const t = target();
    raw = [JSON.stringify(t), JSON.stringify(command(t)), JSON.stringify(env)];
  }
  const args = raw.map((text) => JSON.parse(here(text)));
  const line = { f: isValidate ? 'validate' : 'decide', raw, marked: marking };
  try {
    const run = isValidate
      ? () => localKind.validate(args[0], 'local "infra"', { reviewers: {} })
      : () => localKind.decide(args[0], args[1], args[2]);
    line.want = JSON.parse(back(JSON.stringify(marking ? marked(run) : run())));
  } catch (err) {
    line.threw = back(String(err.message));
  }
  lines.push(JSON.stringify(line));
}
fs.writeFileSync(out, `${lines.join('\n')}\n`);
fs.rmSync(base, { recursive: true, force: true });
