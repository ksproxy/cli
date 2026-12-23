// Random texts of the SQL reader with the answers of the Node version.
//
//   node reader.mjs SEED COUNT > OUT.jsonl
//
// COUNT statements for each of the three dialects, and beside them rules against their words and patterns for the
// warnings. A line is [function, arguments as JSON texts, answer as a JSON text].
import { once } from 'node:events';
import { isRegexRule, regexSource } from '../../../../../src/allowlist.js';
import {
  matchSqlWords, namedStatementWords, patternCapitals, patternNumberName, readStatement, splitRule, sqlBlockRuleWarnings,
  sqlRuleWarnings, statementTokens, widePattern, wordStarts,
} from '../../../../../src/kinds/engines/sql.js';

const [seedText = 'seed', countText = '1000'] = process.argv.slice(2);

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
const many = (max) => 1 + Math.floor(random() * max);

const KEYWORDS = ('select from where insert into values delete update set drop table create view index virtual using with '
  + 'recursive as like by not in is distinct over window order group partition having limit offset rows range groups '
  + 'match glob regexp between escape returning default on unique primary foreign key references attach detach vacuum '
  + 'explain query plan join case when then else and or all union except intersect collate asc desc autoincrement temp '
  + 'temporary exists use system source exit go help status connect statement for value').split(' ');
const PUNCT = [...'(),.=<>+-*/%!|&^~:;[]{}?@#'];
const QUOTES = ["'", '"', '`', '[', ']', "''", '""', '``', ']]'];
const STRINGS = ["'a'", "'it''s'", '"T"', '`n`', '[c d]', "'users'", "';'", "'--'", "'é😀'", "x'1F'", "'a\\b'", "''", '""'];
const NUMBERS = ['0', '1', '42', '1.5', '.5', '1.', '1e5', '1e+', '1.e', '1.5e+3', '1_000', '0x1f', '0X_F', '0b10', '0o17',
  '2024_01', '2fa', '1h', '1by', "1u&'", '1_', '1__0', '007', '1.2.3', '3.14abc', '0x', '1ee', '1._5', '1.0_1', '9e_1'];
const SPACES = [' ', ' ', ' ', ' ', '\t', '\n', '\r', '\r\n', '  '];
const ODD = ['\\', '\\*', '$', '$$', '$tag$', '$1', '--', '/*', '*/', '/*!', '#', '...', '\u0000', '\u0001', '\u000b', '\u007f',
  '\u0085', '\u00a0', '\u2028', '\ufeff', 'é', 'İ', 'ſ', 'K', '😀', 'ｓ', '𝐀', '\n/\n', '\ngo\n', '\n  GO \r\n', 'e\'x\'',
  'E"', "u&'a'", "U&\"a\"", "n'x'", "_utf8'a'", "B'0'", "X'", 'x"', 'x`', 'x['];
// The forms of main 0.26.0: a line that starts with delimiter, and the client words of MariaDB 11.4.
const LINES = ['delimiter', 'DeLiMiTeR', 'delimiters', 'delimiter_1', 'delimite', 'costs', 'sandbox', 'clear', '?'];
const BREAKS = ['', '', ' ', '\n', '\n', '\r\n', '\r', '\t', '\n ', '\n\t', '\n\n', ' \n', "'\n", '"\n', '`\n', '/*\n', '-- x\n', '#\n', ';\n'];
const NAMES = ['a', 't', 'users', 'T1', '_x', 'shop', 'load_extension', 'current_user', 'definer', 'cron', 'schedule'];

function piece(dialect) {
  const at = random();
  if (at < 0.34) {
    const word = pick(KEYWORDS);
    return chance(0.2) ? word.toUpperCase() : word;
  }
  if (at < 0.52) return pick(PUNCT);
  if (at < 0.62) return pick(STRINGS);
  if (at < 0.70) return pick(NAMES);
  if (at < 0.78) return pick(NUMBERS);
  if (at < 0.83) return pick(QUOTES);
  if (at < 0.90) return pick(ODD);
  return dialect === 'sqlite' ? pick(["'a'", '(', ',', ')', 'with', 'from', 'select']) : pick(STRINGS);
}

// Statements of the grammar of sqlite, with a slot wherever a text may stand as a value or as a name.
const TEMPLATES = [
  'select $ $ from $ as $ where $ = $ group by $ having $ order by $ limit $ offset $',
  'select $ , $ from $ , $ join $ on $ = $ using ( $ , $ )',
  'select $ from ( $ , $ join $ ) , ( select $ , $ from $ ) $',
  'select $ from ( ( $ ) , ( $ , $ ) ) where $ in ( $ , $ ) and $ not like $ escape $',
  'with $ ( $ , $ ) as ( select $ ) , $ as ( values ( $ , $ ) ) select $ from $',
  'with recursive $ as ( select $ ) insert into $ ( $ , $ ) values ( $ , $ ) returning $ , $',
  'insert into $ . $ as $ ( $ ) select $ on conflict ( $ ) do update set $ = $ , ( $ , $ ) = ( $ , $ )',
  'update $ set $ = $ , $ = $ from $ where $ is distinct from $',
  'create table $ ( $ $ primary key , $ $ default $ , unique ( $ , $ collate $ desc ) , foreign key ( $ ) references $ ( $ ) )',
  'create temp table if not exists $ ( $ , primary key ( ( $ ) , ( $ + $ ) ) )',
  'create unique index if not exists $ on $ ( $ , ( $ ) asc , $ ( $ ) ) where $',
  'create view if not exists $ ( $ , $ ) as select $ , $',
  'create virtual table $ using $ ( $ , content = $ )',
  'select count ( $ ) over ( $ partition by $ order by $ rows between $ preceding and $ following ) from $ window $ as ( $ order by $ )',
  'select $ like $ , $ not glob $ , $ match $ , $ regexp $ , by $ , rows $ , range $ , groups $ , offset $',
  'select case $ when $ then $ else $ end , $ collate $ , cast ( $ as $ ) , $ -> $ , $ | $ & ~ $',
  'explain query plan select $ from $ union select $ intersect select $ except select $',
  'vacuum $ into $',
  'attach database $ as $',
  'delete from $ where exists ( select $ ) order by $ limit $ , $',
  'insert into $ as $ . $ ( $ ) values ( $ )',
  'insert into $ . $ as $ . $ ( $ , $ ) select $',
  '$ into $ as $ ( $ ) as ( $ )',
];
const SLOTS = ["'a'", "'b'", "'c d'", 't', 'a', '"q"', '`n`', '[c]', '1', 'null', 'like', 'by', 'rows', 'range', 'groups',
  'offset', 'match', 'glob', 'regexp', 'with', 'window', 'over', 'as', 'not', 'from', 'set', 'key', 'distinct', 'recursive',
  '( \'a\' )', '( )', '( select \'x\' )', 'x\'1F\'', '.', ','];

function sqliteStatement() {
  const words = pick(TEMPLATES).split(' ').map((w) => {
    if (w === '$') return chance(0.55) ? pick(["'a'", "'b'"]) : pick(SLOTS);
    return w;
  });
  if (chance(0.3)) words.splice(Math.floor(random() * words.length), 0, pick([...SLOTS, ...KEYWORDS]));
  if (chance(0.3)) words.splice(Math.floor(random() * words.length), 1);
  if (chance(0.1)) words.splice(Math.floor(random() * words.length));
  return words.join(chance(0.9) ? ' ' : pick(['\n', '\t', '']));
}

function lineStatement(dialect) {
  let text = '';
  for (let i = many(6); i > 0; i -= 1) {
    text += pick(BREAKS);
    text += chance(0.45) ? pick(LINES) : chance(0.7) ? pick(['select', '1', 'a', ',', 'x', "'a'", '.']) : piece(dialect);
    if (chance(0.3)) text += pick(BREAKS);
  }
  return text;
}

function statement(dialect) {
  if (chance(0.12)) return lineStatement(dialect);
  if (dialect === 'sqlite' && chance(0.5)) return sqliteStatement();
  // Half of the texts are of pieces that a reader takes, so that most of them are read to their end.
  const clean = chance(0.5);
  let text = '';
  const length = chance(0.02) ? many(80) : many(14);
  for (let i = 0; i < length; i += 1) {
    if (i > 0 && (clean || chance(0.8))) text += pick(SPACES);
    if (!clean) text += piece(dialect);
    else {
      const at = random();
      if (at < 0.45) text += pick(KEYWORDS);
      else if (at < 0.62) text += pick(["'a'", "'b c'", '"T"', 'a', 't', '1', '2.5']);
      else text += pick(['(', ')', ',', '.', '=', '+', '*', '(', ',']);
    }
  }
  if (chance(0.03)) text += ';';
  if (chance(0.001)) text = text.padEnd(16380 + Math.floor(random() * 10), pick([' ', 'é', 'a ']));
  return text;
}

const RULE_PIECES = ['*', '*', '*', '...', '\\*', 'select', 'from', 'where', 'id', '=', '1', '.', ',', '(', ')', '-', '+', "'a'",
  'join', 'into', 'update', 'table', 'describe', 'using', 'x', "x'1F'", 'regex(.*)', '"T"', '$', '\\', ';'];

// A rule that often matches: the words of the statement, some of them holes.
function ruleFor(words) {
  if (chance(0.3)) return Array.from({ length: many(8) }, () => pick(RULE_PIECES)).join(pick([' ', ' ', '']));
  const out = words.map((w) => {
    if (w === '*') return chance(0.8) ? '\\*' : '*';
    return chance(0.2) ? '*' : w;
  });
  if (chance(0.2)) out.splice(Math.floor(random() * out.length), out.length, '...');
  if (chance(0.1)) out.splice(Math.floor(random() * out.length), 1);
  return out.join(' ');
}

const PATTERN = ['select', 'DROP', 'a', 'B', ' ', '.', '*', '+', '?', '{2,}', '{3}', '{,}', '(', ')', '(?:', '(?i:', '(?-i:',
  '(?<n>', '(?<a', '(?=', '(?<!', '[', ']', '[^', '-', '^', '$', '|', '\\', '\\s', '\\S', '\\w', '\\W', '\\d', '\\D', '\\b',
  '\\B', '\\x41', '\\u0041', '\\u{41}', '\\cA', '\\101', '\\k<n>', '\\P', '\\A', "'", '"', '`', "\\'", '\\[', '\\]', '\\(',
  '2fa', '1', '24_x', 'x', 'A-Z', 'a-z', 'É', 'İ', 'é', ' -~', "0-9'", ',', '{', '}', '\\-', '\\.', '1e5', '0x1f', '9z'];
const pattern = () => Array.from({ length: many(10) }, () => pick(PATTERN)).join('');

// The JSON text of a value, at times with every unit of a string written as an escape.
function raw(value) {
  if (typeof value === 'string' && chance(0.05)) {
    return `"${[...Array(value.length).keys()].map((i) => `\\u${value.charCodeAt(i).toString(16).padStart(4, '0')}`).join('')}"`;
  }
  return JSON.stringify(value);
}

function compiles(source) {
  try {
    RegExp(source);
    return true;
  } catch {
    return false;
  }
}

let pending = [];
function add(f, args, run) {
  let answer;
  try {
    answer = { r: run() };
  } catch (err) {
    answer = { e: [err.message, err.short ?? null, err.at ?? null] };
  }
  pending.push(JSON.stringify([f, args.map(raw), JSON.stringify(answer)]));
}

for (let n = 0; n < Number(countText); n += 1) {
  for (const d of ['postgres', 'mysql', 'sqlite']) {
    const text = statement(d);
    let words;
    add('readStatement', [text, d], () => {
      words = readStatement(text, d);
      return words;
    });
    if (words !== undefined && chance(0.5)) {
      const rule = ruleFor(words);
      add('namedStatementWords', [words, rule, d], () => namedStatementWords(words, rule, d));
      add('wordStarts', [text, d], () => wordStarts(text, d));
      add('splitRule', [rule, d], () => splitRule(rule, d));
    }
    if (chance(0.1)) {
      const rule = chance(0.5) ? statement(d) : ruleFor((words ?? ['select', '*']));
      add('splitRule', [rule, d], () => splitRule(rule, d));
      add('statementTokens', [rule, d], () => statementTokens(rule, d));
      // The warnings are of rules that the inventory took: a pattern that compiles.
      if (!isRegexRule(rule) || compiles(regexSource(rule))) {
        add('sqlRuleWarnings', [[rule], d], () => sqlRuleWarnings([rule], d));
        add('sqlBlockRuleWarnings', [[rule], d], () => sqlBlockRuleWarnings([rule], d));
      }
      if (words !== undefined) {
        const split = [];
        try {
          split.push(...splitRule(rule, d));
        } catch {
          continue;
        }
        add('matchSqlWords', [words, split], () => matchSqlWords(words, split));
      }
    }
    if (chance(0.15)) {
      const source = pattern();
      add('widePattern', [source], () => widePattern(source));
      add('patternNumberName', [source, d], () => patternNumberName(source, d));
      // The warnings run only on a pattern that compiles.
      try {
        RegExp(source);
      } catch {
        continue;
      }
      add('patternCapitals', [source, d], () => patternCapitals(source, d));
    }
  }
  if (pending.length > 500) {
    if (!process.stdout.write(`${pending.join('\n')}\n`)) await once(process.stdout, 'drain');
    pending = [];
  }
}
process.stdout.write(`${pending.join('\n')}\n`);
