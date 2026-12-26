// Random rules and calls with the answers of the Node version, for tests/rules_random.rs: one JSON line for each call,
// in the form of rust/answers. Run it with the Node version that rust/answers/README.md names.
//   make.mjs OUT.jsonl.gz SEED COUNT [RECORDED.jsonl.gz ...]
// With files of recorded answers, a part of the rules and commands is taken from them and changed a little.
import fs from 'node:fs';
import { gzipSync, gunzipSync } from 'node:zlib';
import {
  checkRawSshCommand, decide, decideNamed, isRegexRule, marked, matchNamed, matchRule, matchRuleDetail, namedInPattern, plainWordsRefusal,
  regexSource, ruleSample, ruleTokens, ruleWarning, runWays, splitCommand, tokenizeSshCommand, validateRule, writtenInPattern,
} from '../../../../../src/rules/allowlist.js';
import { blockRefusal, blockWarnings, negativeLook, ruleCovers } from '../../../../../src/rules/block.js';
import { neverBlocksText } from '../../../../../src/kinds/command/block-words.js';
import { argsPlaces, commandPlaces, requestPlaces, spansOf } from '../../../../../src/rules/spans.js';

const [out, seed, count, ...recorded] = process.argv.slice(2);

// Numbers that look random and are the same in every run.
let state = [...seed].reduce((n, c) => Math.imul(n ^ c.charCodeAt(0), 0x01000193), 0x811c9dc5) >>> 0;
const next = () => {
  state = (state + 0x6d2b79f5) >>> 0;
  let t = Math.imul(state ^ (state >>> 15), 1 | state);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 2 ** 32;
};
const below = (n) => Math.floor(next() * n);
const pick = (list) => list[below(list.length)];
const chance = (p) => next() < p;
const times = (n, make) => Array.from({ length: n }, make);

// Words that rules and commands share, plain ones and those where the two languages could differ.
const PLAIN = ['get', 'pods', 'secrets', 'web1', 'a', 'b', 'ab', 'aa', 'x', '-x', '-n', '--force', '--all', 'delete', '/', '/etc/hosts', 'a.b', 'a=1', '..', '.', '-', '--', '1', '42'];
const ODD = ['*', '\\*', '...', '....', '$(id)', ';', '|', '||', '&&', '"a', "b'", '`x`', '\\', '\\\\', 'a\\b', '(', ')', '[a]', '{2}', 'a+b', '^', '$', '?', 'é', 'É', 'ſ', 'K', 'ß', 'İ', 'ı', 'Σ', 'ς', '😀', '𝒜', 'a😀b', '\u00a0', 'a\u00a0b', '\ufeff', '\u0085', '\u180e', '\u2028', '\u200b', '\u0001', '\u007f', '\u009b', 'a\nb', 'a\rb', 'a\tb', '', ' ', 'regex(a)', 'regex(', 'x)', '\uffff', '\ufffd', 'GET', 'Delete', 'DROP'];
const SPACES = [' ', ' ', ' ', ' ', '  ', '\t', '\n', '\u00a0', '\u2003', '\ufeff', '\u3000', '\u0085', '\u180e', '\u200b', '\v'];
const word = () => (chance(0.75) ? pick(PLAIN) : pick(ODD));
const escape = (text) => text.replace(/[\\^$.*+?()[\]{}|]/g, (c) => `\\${c}`);

const wordRule = () => {
  const words = times(below(5) + (chance(0.95) ? 1 : 0), () => {
    const kind = next();
    if (kind < 0.2) return '*';
    if (kind < 0.25) return '\\*';
    if (kind < 0.27) return '...';
    return word();
  });
  if (chance(0.3)) words.push('...');
  let rule = words.reduce((text, w, i) => text + (i === 0 ? '' : (chance(0.9) ? ' ' : pick(SPACES))) + w, '');
  if (chance(0.1)) rule = pick(SPACES) + rule;
  if (chance(0.1)) rule += pick(SPACES);
  return rule;
};
const commandOf = (rule) => ruleTokens(rule).flatMap((t) => (t === '...' ? times(below(3), word) : [t === '*' && chance(0.9) ? word() : t === '\\*' && chance(0.8) ? '*' : t]));

// Patterns that write words, as the owner writes them: [source, () => the words of a command that it may match].
const QUANTIFIERS = [['?', 0, 1], ['*', 0, 2], ['+', 1, 2], ['{1}', 1, 1], ['{0,2}', 0, 2], ['{00}', 0, 0], ['{2}', 2, 2], ['{1,}', 1, 2], ['{0}', 0, 0], ['{0,99999999999999999999}', 0, 2]];
const WILD = [['\\S+', word], ['[^ ]+', word], ['.*', () => times(1 + below(2), word).join(' ')], ['.+', word], ['\\w+', () => pick(['a', 'ab', 'get', 'pods'])], ['[a-z]+', () => pick(['a', 'pods'])], ['[^a]+', () => pick(['b', 'x', '--force'])], ['\\d{1,3}', () => pick(['1', '42'])], ['.', () => pick(['a', ';', '|', 'é'])], ['[\\w-]+', () => pick(['-x', '--force', 'web1'])], ['[;&|]', () => pick([';', '|'])], ['\\W', () => pick([';', '*'])], ['\\s', () => ' '], ['[-a-c\\]]', () => pick(['-', 'a', ']'])], ['\\u0061', () => 'a'], ['\\x41', () => 'A'], ['\\cA', () => '\u0001'], ['\\u{2}', () => 'uu'], ['[]', () => ''], ['[^]', () => 'a']];
const written = () => { const w = word(); return [chance(0.85) ? escape(w) : chance(0.5) ? w : w.split('').map((c) => (/[a-z]/i.test(c) ? c : `\\${c}`)).join(''), () => w]; };
const GROUPS = ['(', '(', '(?:', '(?:', '(?:', '(?<n>', '(?i:', '(?s:', '(?m:', '(?-i:', '(?is-m:', '(?=', '(?!', '(?<=', '(?<!'];
let names = 0;
const piece = (depth) => {
  const kind = next();
  if (depth > 3 || kind < 0.42) return written();
  if (kind < 0.62) return pick(WILD);
  if (kind < 0.86) {
    let open = pick(GROUPS);
    if (open === '(?<n>') { names += 1; open = `(?<n${names}>`; }
    const look = /^\(\?(?:=|!|<=|<!)/.test(open);
    const [source, make] = choice(depth + 1);
    const lead = chance(0.35) ? ' ' : '';
    const tail = chance(0.1) ? ' ' : '';
    const fold = open.startsWith('(?i');
    const words = () => { const text = `${lead}${make()}${tail}`; return look ? '' : fold && chance(0.6) ? (chance(0.5) ? text.toUpperCase() : text.toLowerCase()) : text; };
    if (look || chance(0.5)) return [`${open}${lead}${source}${tail})`, words];
    const [q, least, most] = pick(QUANTIFIERS);
    return [`${open}${lead}${source}${tail})${q}${chance(0.2) ? '?' : ''}`, () => times(least + below(most - least + 1), words).join('')];
  }
  if (kind < 0.9) return [pick(['^', '$', '\\b', '\\B', '', '\\1', '\\k<n1>', '\\ ', '\\-', '{', '}', ']', '{,2}', '\\c', '\\k']), () => ''];
  const [source, make] = written();
  const [q, least, most] = pick(QUANTIFIERS);
  return [`${chance(0.5) ? `(?:${source})` : source}${q}`, () => times(least + below(most - least + 1), make).join('')];
};
const GAPS = [[' ', ' '], [' ', ' '], [' ', ' '], [' ', ' '], [' ', ' '], [' ?', ' '], [' +', ' '], [' *', ' '], ['\\s', ' '], [' {0,1}', ''], ['[ ]', ' '], [' ??', ' '], ['', ''], ['\\x20', ' ']];
function row(depth) {
  const parts = [piece(depth)];
  for (let n = below(depth === 0 ? 5 : 3); n > 0; n -= 1) { const [gap, text] = pick(GAPS); parts.push([gap, () => text], piece(depth)); }
  return [parts.map(([s]) => s).join(''), () => parts.map(([, make]) => make()).join('')];
}
function choice(depth) {
  const rows = times(chance(0.65) ? 1 : 2 + below(2), () => row(depth));
  return [rows.map(([s]) => s).join('|'), () => pick(rows)[1]()];
}
// Everything a pattern can be broken with.
const TOKENS = [...'\\^$*+?()[]{}|ab1-,: <>=!', '(?:', '(?<a>', '\\k<a>', '(?i:', '{1}', '{2,1}', '[^', '\\u0061', '\\ud83d\\ude00', '😀', 'z-a', '(?s-i:', '(?ii:', '\\b', '\\B', '\n', '\u2028'];
const broken = (source) => { const at = below(source.length + 1); return source.slice(0, at) + pick(TOKENS) + source.slice(at + below(3)); };
// The sample as words: cut at single spaces, so that empty words come out too.
const regexRule = () => {
  names = 0;
  let [source, make] = choice(0);
  if (chance(0.12)) source = broken(source);
  const rule = `${chance(0.05) ? pick(SPACES) : ''}regex(${source})${chance(0.05) ? pick(SPACES) : ''}`;
  return [rule, () => make().split(' ')];
};

const oldRules = [];
const oldCommands = [];
for (const file of recorded) {
  const walk = (v) => { if (typeof v === 'string') { if (isRegexRule(v) && v.length < 400) oldRules.push(v); } else if (v !== null && typeof v === 'object') Object.values(v).forEach(walk); };
  for (const line of gunzipSync(fs.readFileSync(file)).toString('utf8').split('\n').filter(Boolean)) {
    const { a } = JSON.parse(line);
    walk(a);
    if (Array.isArray(a[0]) && a[0].every((w) => typeof w === 'string') && a[0].length < 20) oldCommands.push(a[0]);
  }
}
// A rule, and a maker of commands that it may match.
const anyRule = () => {
  if (oldRules.length > 0 && chance(0.25)) {
    const rule = pick(oldRules);
    const source = regexSource(rule);
    return [chance(0.5) ? rule : `regex(${broken(source)})`, () => (chance(0.6) ? pick(oldCommands) : source.replace(/\\(.)/g, '$1').split(' '))];
  }
  if (chance(0.65)) return regexRule();
  const rule = wordRule();
  return [rule, () => commandOf(rule)];
};
const changed = (words) => {
  if (chance(0.55)) return words;
  const list = [...words];
  const at = below(list.length + 1);
  const kind = next();
  if (kind < 0.35) list.splice(at, 1, word());
  else if (kind < 0.55) list.splice(at, 0, word());
  else if (kind < 0.7) list.splice(at, 1);
  else if (list[at] !== undefined) list[at] = chance(0.5) ? list[at] + pick(ODD) : pick([list[at].toUpperCase(), list[at].toLowerCase(), `${list[at]}\n`, `-${list[at]}`, list[at].slice(1)]);
  return list;
};

// The check of decideNamed that both sides make: some words are closed unless a rule names them, then the plain words.
const CLOSED = ['secrets', '--force', 'delete', ';', '$(id)', '😀', '-x'];
const checkOf = (args, named) => {
  const at = args.findIndex((arg, i) => CLOSED.includes(arg) && named[i] !== true);
  if (at !== -1) return { reason: `word ${at} is closed`, short: 'closed', needs: 'a rule that names it', at: [at] };
  return args.includes('') ? null : plainWordsRefusal(args, named);
};
const waysOf = (args, rule) => { const all = []; for (let way = 0, v = matchNamed(args, rule); v !== null; way += 1, v = matchNamed(args, rule, way)) all.push(v); return all; };
const PORTS = {
  decide: (args, allow) => decide(args, allow),
  decideNamed: (args, allow) => decideNamed(args, allow, checkOf),
  blockRefusal: (args, block) => blockRefusal(args, block),
  matchRule, matchRuleDetail, waysOf, validateRule: (rule) => { validateRule(rule); return null; }, ruleWarning, ruleTokens, isRegexRule,
  ruleSample: (rule) => ruleSample(rule), writtenInPattern, namedInPattern: (w, source) => namedInPattern(w, source, null), runWays: (source, text) => { const n = runWays(source, text); return Number.isFinite(n) ? n : 'Infinity'; },
  splitCommand, tokenizeSshCommand, checkRawSshCommand, ruleCovers: (b, a) => ruleCovers(ruleTokens(b), ruleTokens(a)), blockWarnings: (allow, block) => blockWarnings(allow, block), negativeLook, neverBlocksText,
  commandPlaces, argsPlaces, requestPlaces,
  // The spans of a decision about a command, as the rule tester gives them.
  spansOf: (command, allow) => spansOf({ wordPlaces: commandPlaces }, command, decide(command.split(/[ \t]+/).filter(Boolean), allow).trace),
};
// A pattern that Node cannot take apart without an error of its own (an infinite read, a missing group) is left out.
const lines = [];
const seen = new Set();
const left = {};
const leave = (why) => { left[why] = (left[why] ?? 0) + 1; };
const isLate = (r) => r !== null && typeof r === 'object' && /took longer than|was too slow on/.test(r.reason ?? '');
const ask = (f, a, isMarked = false) => {
  const key = JSON.stringify([f, a, isMarked]);
  if (seen.has(key)) return;
  seen.add(key);
  // Rust text cannot hold half of a pair (rust/DIFFERENCES.md).
  if (/\\ud[89a-f]/.test(key)) { leave('half of a pair'); return; }
  const call = () => PORTS[f](...structuredClone(a));
  const started = performance.now();
  const line = { f, a };
  try { line.r = isMarked ? marked(call) : call(); } catch (e) { line.e = { message: e.message, ...(e.short === undefined ? {} : { short: e.short }) }; if (e.constructor.name === 'TypeError') { leave(`TypeError in ${f}`); return; } }
  // An answer that depends on the time of this run.
  if (isLate(line.r) || performance.now() - started > 90) { leave('slow in Node'); return; }
  if (line.r === undefined) line.r = null;
  if (isMarked) line.marked = true;
  const text = JSON.stringify(line);
  if (/\\ud[89a-f]/.test(text)) { leave('half of a pair'); return; }
  lines.push(text);
};

while (lines.length < Number(count)) {
  const some = times(1 + below(3), anyRule);
  const rules = some.map(([rule]) => rule);
  const [, make] = pick(some);
  const [rule] = pick(rules.map((r) => [r]));
  const args = changed(make());
  const isMarked = chance(0.3);
  ask('validateRule', [rule]);
  ask('ruleWarning', [rule]);
  for (let n = 0; n < 3; n += 1) {
    const words = n === 0 ? args : changed(make());
    ask('decide', [words, rules], isMarked);
    ask('decideNamed', [words, chance(0.03) ? 'any' : rules], isMarked);
    ask('blockRefusal', [words, rules], isMarked);
    ask('waysOf', [words, rule]);
    ask('matchRuleDetail', [words, rule]);
  }
  const text = args.join(pick([' ', ' ', '  ', '\t']));
  ask('spansOf', [text, rules], true);
  if (isRegexRule(rule)) {
    const source = regexSource(rule);
    for (const w of new Set(args.slice(0, 4))) { ask('writtenInPattern', [w, source]); ask('namedInPattern', [w, source]); }
    ask('runWays', [source, args.join(' ')]);
    let compiles = true;
    try { RegExp(source); } catch { compiles = false; }
    if (compiles) ask('neverBlocksText', [rule]);
    if (chance(0.2)) ask('negativeLook', [rule]);
  } else {
    ask('ruleTokens', [rule]);
    ask('ruleSample', [rule]);
    ask('neverBlocksText', [rule]);
  }
  ask('isRegexRule', [rule]);
  ask('blockWarnings', [times(1 + below(3), () => anyRule()[0]), chance(0.3) ? [...rules, rule.trim()] : rules]);
  const [b, a] = [wordRule(), wordRule()];
  ask('ruleCovers', [b, a]);
  ask('ruleCovers', [b, commandOf(b).join(' ')]);
  for (const f of ['splitCommand', 'tokenizeSshCommand', 'checkRawSshCommand', 'commandPlaces']) if (chance(0.4)) ask(f, [text]);
  if (chance(0.1)) ask('argsPlaces', [args]);
  if (chance(0.1)) {
    const request = { method: pick(['GET', 'post', 'é', 'A'.repeat(25)]), path: chance(0.2) ? pick(['/', '', 'x', '//', '/a//b/']) : args.map((w) => `/${w}`).join('') };
    if (chance(0.3)) request.body = pick([null, {}, 'x']);
    ask('requestPlaces', [request, `${request.method} ${request.path}${request.body === undefined ? '' : ' +body'}`]);
  }
}
fs.writeFileSync(out, gzipSync(`${lines.join('\n')}\n`, { level: 9 }));
console.log(`${lines.length} calls, left out: ${JSON.stringify(left)}`);
