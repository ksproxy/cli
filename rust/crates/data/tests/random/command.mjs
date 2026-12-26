// Random calls of the command kind with what Node answers, for tests/command_random.rs:
//   node tests/random/command.mjs OUT.jsonl[.gz] SEED COUNT
// The targets are often broken: each field missing or of a wrong type, as in a session file that was edited by hand.
// The words name files in and around a state folder, which is made for the run and again for the test.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';
import kind from '../../../../../src/kinds/command/index.js';
import { marked } from '../../../../../src/rules/allowlist.js';

const [out, seedText, countText] = process.argv.slice(2);
let state = [...seedText].reduce((h, c) => Math.imul(h ^ c.charCodeAt(0), 16777619) >>> 0, 2166136261) || 1;
function random() {
  state ^= state << 13; state >>>= 0;
  state ^= state >>> 17;
  state ^= state << 5; state >>>= 0;
  return state / 4294967296;
}
const pick = (list) => list[Math.floor(random() * list.length)];
const chance = (p) => random() < p;
const some = (min, max, make) => Array.from({ length: min + Math.floor(random() * (max - min + 1)) }, make);

const FOLDER = {
  dirs: ['st', 'st/keys', 'st/run', 'st/run/call', 'cfg', 'data', 'data/deep'],
  files: ['st/keys/id', 'data/a.txt', 'data/deep/b'],
  links: [['data/to-state', '@B/st'], ['data/to-keys', '../st/keys'], ['data/to-data', '.'], ['data/loop', 'loop'],
    ['data/to-proc', '/proc/self'], ['data/deep/up', '../..'], ['data/key', '@B/st/keys/id'], ['data/dangling', '@B/st/none'],
    ['to-st', 'st']],
};
// A name long enough that the test can make a folder of the same length under its own name.
const base = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'ksp-command-random-of-the-data-part-')));
for (const dir of FOLDER.dirs) fs.mkdirSync(path.join(base, dir), { recursive: true });
for (const file of FOLDER.files) fs.writeFileSync(path.join(base, file), 'x\n');
for (const [at, to] of FOLDER.links) fs.symlinkSync(to.replace('@B', base), path.join(base, at));
// `~/` of an entry is under this folder, which the test puts its own home in place of.
process.env.HOME = `${base}/home`;
const here = (text) => text.replaceAll('@B', base);
const back = (text) => text.replaceAll(base, '@B');
const env = { KSPROXY_STATE_DIR: '@B/st', KSPROXY_CONFIG_DIR: '@B/cfg', HOME: '@B', PATH: '/usr/bin:/bin' };

const PARTS = ['..', '.', 'st', 'keys', 'id', 'run', 'call', 'data', 'deep', 'b', 'a.txt', 'to-state', 'to-keys', 'to-data', 'loop',
  'to-proc', 'up', 'key', 'dangling', 'to-st', 'none', 'proc', 'sys', 'dev', 'fd', 'self', '%2e%2e', '', 'x'.repeat(300), 'cfg'];
const PREFIX = ['', '', '', '/', '@B/', '@B/data/', '@B/st/', '../', '../../', '--file=', '-f', '@', 'a=', 'a:', 'a,', 'file:', 'file://',
  'file:///', 'FILE:', 'file://localhost@B/', 'key=@', '--x=file://@B/', 'http://h/', '~/'];
function filePath() {
  if (chance(0.05)) return pick(['/proc', '/proc/self/environ', '/dev/fd/3', '/sys/class', '/dev/null', '/', '@B', '@B/', '..', '../..',
    '/etc/hosts', 'file:c:/x', 'file:%2e%2e/x', 'file:\\..\\keys', 'file:..\t/st']);
  const head = pick(PREFIX);
  const tail = some(1, 4, () => pick(PARTS)).join(chance(0.95) ? '/' : pick(['//', '=', '%2F', '\\']));
  return head + tail + (chance(0.05) ? pick(['/', '?x', '#y', '=..']) : '');
}

const FLAGS = ['-r', '--force', '--format', 'text', '-x', '-w', '--file=a', '-', '--', '--a=../st'];
const PLAIN = ['list', 'show', 'usage', 'daily', 'a.txt', 'x', 'r', 'v:1', 'a+b', 'é', 'a"b', '*', '...', '\\*', 'a;b', '$x', 'a\u0001', ' '];
const word = () => (chance(0.45) ? filePath() : chance(0.3) ? pick(FLAGS) : pick(PLAIN));
const command = () => {
  if (chance(0.02)) return pick([1, null, true, ['list'], {}, '', '  \t', 'a'.repeat(4097), some(65, 70, () => 'a').join(' '), 'a\nb', '-x y']);
  return some(1, 5, word).join(chance(0.92) ? ' ' : ' \t ');
};

const REGEX = ['regex(.*)', 'regex(list .*)', 'regex(r --force *.*)', 'regex(r (-r|--force)? \\S+)', 'regex(show --format text)',
  'regex((?:--force )?\\S+)', 'regex(x -w -v)', 'regex(usage \\S+)', 'regex([^ ]+ [^ ]+)', 'regex(cat [^ ]+)', 'regex(list( -r)*)',
  'regex(\\S+ --file=a)', 'regex(', 'regex()', 'regex(a --a=../st)', 'regex((?<f>-x) \\k<f>)', 'regex(.* -x|list)'];
function rule(words) {
  if (chance(0.3)) return pick(REGEX);
  const picked = words.map((w) => (chance(0.3) ? pick(['*', 'other', '\\*']) : w));
  if (chance(0.3)) picked.push('...');
  if (chance(0.1)) picked.pop();
  if (chance(0.04)) return pick(['', '...', '*', '* ...', 'a*b']);
  return picked.join(' ');
}

const JUNK = [null, true, false, 0, 1, -1, 1.5, '', 'x', 'any', '-r --force', [], [1], ['-r'], [null], {}, { length: 1 }];
const junk = () => structuredClone(pick(JUNK));
function fill(object, key, good, wrong = 0.08, missing = 0.08) {
  const r = random();
  if (r < missing) return;
  object[key] = r < missing + wrong ? junk() : good();
}

function target(words) {
  const t = {};
  const broken = chance(0.35);
  const wrong = broken ? 0.12 : 0;
  const missing = broken ? 0.1 : 0;
  fill(t, 'kind', () => 'command', wrong, missing);
  fill(t, 'name', () => 'c', wrong, missing);
  fill(t, 'program', () => pick(['/usr/bin/report', 'cat']), wrong, missing);
  fill(t, 'args', () => (chance(0.6) ? [] : some(1, 3, () => pick(FLAGS))), wrong, missing);
  fill(t, 'env', () => (chance(0.5) ? {} : { TOKEN: 'SRC' }), wrong, missing);
  fill(t, 'plainEnv', () => (chance(0.7) ? {} : { MODE: 'a' }), wrong, missing);
  fill(t, 'description', () => pick(['', 'd']), wrong, missing);
  fill(t, 'allow', () => (chance(0.03) ? 'any' : some(0, 4, () => rule(words))), wrong, missing);
  fill(t, 'block', () => (chance(0.75) ? [] : some(1, 2, () => rule(words))), wrong, missing);
  return t;
}

const NAMES = ['TOKEN', 'token', 'Token', 'PATH', 'HOME', 'KSPROXY_X', 'LD_PRELOAD', 'DYLD_X', 'BASH_ENV', 'python_x', 'GIT_DIR', 'PAGER',
  'X_PAGER', 'MY_EDITOR', 'HTTPS_PROXY', 'PGSSLMODE', 'PGHOST', 'SSL_CERT_FILE', 'A_ENDPOINT', '__proto__', 'constructor', '1X', 'a b',
  'API_KEY', 'PASSWORD', 'R', 'x'.repeat(70), 'x'.repeat(129)];
const VALUES = ['', 'a', 'disable', 'Allow', 'require', 'ghp_abcdefghijklmnop1234', 'kJ8s9dLq2mNz4pRt6vWx', 'true', 'a\u0001', 'y'.repeat(5000),
  'https://u:p@web1.example.com/', 'Bearer abcdefghijklmnop'];
const source = () => (chance(0.55) ? pick(VALUES) : pick([{ fromEnv: pick(['SRC', 'PATH', 'lower', '', 'KSPROXY_A', 'T']) }, { fromEnv: 1 },
  { fromEnv: 'SRC', more: 1 }, { from: 'secret' }, 1, null, [], {}]));
function entry() {
  const e = { name: 'c' };
  fill(e, 'program', () => pick(['cat', 'report-1.2+', '/usr/bin/x', '/usr/../bin/x', '~/bin/x', 'bin/x', '~x', '-x', '.x', 'a b', 'x\u0001',
    '/a\u0085', '//a//b/', 'é', 'y'.repeat(1025)]), 0.05, 0.05);
  fill(e, 'args', () => some(0, 3, () => pick([...FLAGS, '~/r', '~', 'a~/b', '', 'é', 'a\u0001', 'z'.repeat(1025), 1, '--token=abcdefghijklmnop',
    'ghp_abcdefghijklmnop1234'])), 0.05, 0.5);
  fill(e, 'env', () => Object.fromEntries(some(0, 4, () => [pick(NAMES), source()])), 0.05, 0.4);
  if (chance(0.05)) e.env = JSON.parse('{"__proto__": "v", "A": "b"}');
  fill(e, 'allow', () => (chance(0.05) ? 'any' : some(0, 3, () => (chance(0.05) ? junk() : chance(0.1)
    ? pick(['regex((?=a)b)', 'regex([(?=]b)', 'regex(\\(?=b)', 'regex((?<!a)b)', 'regex((?<n>a))']) : rule(['list', '-r'])))), 0.04, 0.2);
  fill(e, 'block', () => some(0, 3, () => (chance(0.05) ? junk() : chance(0.2) ? pick(['cat x', '/usr/bin/x y', 'x -r', 'report-1.2+ a', 'a | b',
    'regex(a|b)', 'regex(a\\n)']) : rule(['list', '-r']))), 0.04, 0.6);
  fill(e, 'description', () => 'd', 0, 0.6);
  if (chance(0.03)) e[pick(['cwd', 'plainEnv', 'tunnel', 'fileRoots'])] = 'x';
  if (chance(0.04)) e.review = pick(['r1', 'none', true, {}]);
  return e;
}

const reviewers = { r1: { baseUrl: 'http://127.0.0.1:1/v1', model: 'm' } };
const answer = (f) => {
  try {
    const value = f();
    return { want: JSON.parse(back(JSON.stringify(value === undefined ? null : value))) };
  } catch (err) {
    return { threw: back(String(err.message)) };
  }
};

const lines = [JSON.stringify({ folder: FOLDER, length: Buffer.byteLength(base) })];
for (let i = 0; i < Number(countText); i += 1) {
  const which = random();
  let line;
  if (which < 0.75) {
    const input = command();
    const words = typeof input === 'string' ? input.split(/[ \t]+/).filter(Boolean) : [];
    const raw = [JSON.stringify(target(words.length > 0 ? words : ['list'])), JSON.stringify(input), JSON.stringify(env)];
    const [t, c, e] = raw.map((text) => JSON.parse(here(text)));
    const marking = chance(0.25);
    const run = () => kind.decide(t, c, e);
    line = { f: 'decide', raw, marked: marking, ...answer(marking ? () => marked(run) : run) };
  } else if (which < 0.9) {
    const raw = [JSON.stringify(entry())];
    line = { f: 'validate', raw, ...answer(() => kind.validate(JSON.parse(raw[0]), 'command "c"', { reviewers, seenPorts: new Set() })) };
  } else {
    const t = chance(0.5) ? target(['list']) : (() => {
      try {
        return kind.validate(entry(), 'command "c"', { reviewers, seenPorts: new Set() });
      } catch {
        return target(['list']);
      }
    })();
    const secrets = chance(0.7) ? { SRC: pick(['tok-en 1234567890', ' p"w\n', 'Token abcdef1234', 'aWQ6a2V5', '']), T: pick(['<&>/x', '']) } : {};
    const raw = [back(JSON.stringify(t)), JSON.stringify(secrets), JSON.stringify(chance(0.5))];
    const [a, b, c] = raw.map((text) => JSON.parse(here(text)));
    const f = pick(['record', 'openingMessage', 'agentSection', 'secrets', 'ruleWarnings', 'hiddenForms']);
    const calls = {
      record: () => kind.record({ target: a, program: '/usr/bin/x' }, { reviewed: c }),
      openingMessage: () => kind.openingMessage(a),
      agentSection: () => kind.agentSection(a),
      secrets: () => kind.secrets(a),
      ruleWarnings: () => kind.ruleWarnings(a),
      hiddenForms: () => kind.hiddenForms(a, b),
    };
    line = { f, raw, ...answer(calls[f]) };
  }
  lines.push(JSON.stringify(line));
}
fs.rmSync(base, { recursive: true, force: true });
const data = `${lines.join('\n')}\n`;
fs.writeFileSync(out, out.endsWith('.gz') ? zlib.gzipSync(data, { level: 9 }) : data);
