import {
  AllowError, isRegexRule, matchRuleDetail, regexSource, ruleWarning,
} from '../../allowlist.js';

// The SQL reader: one statement of plain SQL turned into words, or an AllowError for what it cannot judge.
// dialect is 'postgres', 'mysql' or 'sqlite'; it decides the quotes, the comments and the client words.

export const MAX_STATEMENT_BYTES = 16384;
export const STAR_WARNING = '"*" matches one value here (a number or a quoted string); write \\* for the SQL star';
export const NAME_HOLE_WARNING = '"*" after FROM, JOIN, INTO, UPDATE, TABLE or DESCRIBE matches one value, never a name, so this rule can never match; write the name, or use a regex(...) rule';
export const SQLITE_RULE_NAME_WARNING = 'a single-quoted text in this rule stands where sqlite reads a name (a table, a column or an alias), and the reader refuses a statement with it, so this rule can never match; quote the name with "...", backticks or [...]';
export const MODULE_HOLE_WARNING = '"*" in the brackets after USING of CREATE VIRTUAL TABLE matches one value, but the module reads its arguments its own way and may take a quoted text there as a name (fts5 reads content = \'users\' as a table); write each argument, or use a regex(...) rule';
// The words after which only a name can stand.
const NAME_PLACES = ['from', 'join', 'into', 'update', 'table', 'describe'];
export const WIDE_WARNING = 'this pattern can match more than one word: a part that can match a quote, or a space and other characters (".", "\\S", "\\W", "[\\s\\S]", "[a-z ]" or a group holding one), repeated with no upper bound ("*", "+", "{n,}"), and a "[^...]" class that does not leave out \', also match spaces and quotes, so \'.*\' can match a string and the SQL after it; write \'[^\']*\' for one quoted string';
export const LITERAL_STAR = '\\*';
export const REST = '...';

const WORD_CHAR = /[A-Za-z0-9_]/;
const SPACES = [' ', '\t', '\n', '\r'];
const PUNCTUATION = [...'(),.=<>+-*/%!|&^~:;[]{}?@#'];
const CONTROL = /[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f-\u009f]/;
const DOLLAR_QUOTE = /^\$(?:[A-Za-z_][A-Za-z0-9_]*)?\$/;
const QUOTES = { postgres: ["'", '"'], mysql: ["'", '"', '`'], sqlite: ["'", '"', '`', '['] };
const NAME_QUOTES = ['"', '`'];
// Marks that start a parameter in sqlite. Its name(...) form takes every character up to ")" or a blank, a quote too.
const SQLITE_PARAMETER_MARKS = ['@', ':', '#'];
// A line the sqlite3 client takes as the end of a statement, as if it were ";".
const SQLITE_END_LINE = /^[ \t\r]*(?:go|\/)[ \t\r]*$/i;
// Words the mysql client takes as its own command when they start a statement.
const MYSQL_CLIENT_WORDS = [
  'system', 'source', 'delimiter', 'tee', 'notee', 'pager', 'nopager', 'edit', 'use', 'connect', 'charset', 'warnings',
  'nowarning', 'prompt', 'rehash', 'status', 'help', 'quit', 'exit', 'go', 'ego', 'print', 'resetconnection',
  'query_attributes', 'ssl_session_data_print', 'clear', '?',
];

function describeChar(ch) {
  const code = ch.codePointAt(0);
  if (code > 0x7e) return `U+${code.toString(16).toUpperCase().padStart(4, '0')}`;
  return `"${ch}"`;
}

const BACKSLASH_WHY = {
  postgres: 'postgres reads it as an escape when standard_conforming_strings is off',
  mysql: 'mysql reads it as an escape',
  sqlite: 'sqlite reads it as a plain character, but postgres and mysql read it as an escape, so a rule could not tell which is meant',
};

// The end of the quoted text that starts at i: a doubled quote is the only escape; a backslash inside is refused.
// A sqlite name in square brackets ends at the first "]" and has no escape, so a "]]" there is refused.
function quotedEnd(text, i, dialect) {
  const quote = text[i];
  const close = quote === '[' ? ']' : quote;
  let j = i + 1;
  while (j < text.length) {
    if (text[j] === close) {
      if (text[j + 1] !== close) return j + 1;
      if (quote === '[') {
        throw new AllowError('a "]" inside a name in square brackets is not allowed: sqlite has no escape for it and ends the name at the first "]"', 'bracket in name');
      }
      j += 2;
    } else {
      if (text[j] === '\\') {
        throw new AllowError(`a backslash inside a quoted text is not allowed: ${BACKSLASH_WHY[dialect]}`, 'backslash');
      }
      j += 1;
    }
  }
  throw new AllowError(`the quote ${quote} is not closed`, 'unterminated quote');
}

// A word that touches a quote is a prefixed string: E'..', U&'..', B'..', X'..', N'..', _utf8'..'. In sqlite, x and a
// single quote start a blob literal, one word with the quoted text. The end of the word, which starts before j.
function checkPrefix(text, word, j, dialect) {
  const next = text[j];
  if (dialect === 'sqlite' && word === 'x' && next === "'") return quotedEnd(text, j, dialect);
  if (QUOTES[dialect].includes(next)) {
    if (dialect === 'postgres' && word === 'e' && next === "'") {
      throw new AllowError('an escape string (E\'...\') is not allowed: write a plain quoted string', 'escape string');
    }
    throw new AllowError(`a prefixed string (${word}${next}...) is not allowed: write a plain quoted string`, 'prefixed string');
  }
  if (dialect === 'postgres' && word === 'u' && next === '&' && QUOTES.postgres.includes(text[j + 1])) {
    throw new AllowError('a unicode escape string (U&\'...\') is not allowed: write a plain quoted string', 'prefixed string');
  }
  return j;
}

function refuseComment(dialect, versioned) {
  if (versioned) {
    throw new AllowError('a comment is not allowed; mysql runs the text of a /*! comment as SQL', 'comment');
  }
  throw new AllowError(`a comment is not allowed in a ${dialect} statement`, 'comment');
}

// The words of text. rule is true for a rule of the allow list, where \* and ... are rule words.
function scan(text, dialect, rule) {
  const words = [];
  let i = 0;
  while (i < text.length) {
    const ch = text[i];
    const next = text[i + 1];
    if (SPACES.includes(ch)) {
      i += 1;
    } else if (QUOTES[dialect].includes(ch)) {
      const end = quotedEnd(text, i, dialect);
      words.push(text.slice(i, end));
      i = end;
    } else if (WORD_CHAR.test(ch)) {
      let j = i;
      while (j < text.length && WORD_CHAR.test(text[j])) j += 1;
      const word = text.slice(i, j).toLowerCase();
      const end = checkPrefix(text, word, j, dialect);
      words.push(word + text.slice(j, end));
      i = end;
    } else if (ch === '\\') {
      if (!rule || next !== '*') {
        throw new AllowError('a backslash is not allowed outside a quoted string: the database client reads it as its own command', 'backslash');
      }
      words.push(LITERAL_STAR);
      i += 2;
    } else if (ch === '$') {
      if (dialect === 'postgres' && DOLLAR_QUOTE.test(text.slice(i))) {
        throw new AllowError('dollar-quoted text is not allowed: write a plain quoted string', 'dollar quote');
      }
      throw new AllowError('"$" is not allowed outside a quoted string', 'dollar sign');
    } else if ((ch === '-' && next === '-') || (ch === '/' && next === '*') || (ch === '#' && dialect === 'mysql')) {
      refuseComment(dialect, ch === '/' && dialect === 'mysql' && text[i + 2] === '!');
    } else if (rule && text.startsWith(REST, i)) {
      words.push(REST);
      i += REST.length;
    } else if (PUNCTUATION.includes(ch) && !(dialect === 'sqlite' && SQLITE_PARAMETER_MARKS.includes(ch))) {
      words.push(ch);
      i += 1;
    } else {
      throw new AllowError(`character ${describeChar(ch)} is not allowed outside a quoted text`, 'character not allowed');
    }
  }
  return words;
}

// The checks on the whole text, the words, then: a ";" only as the very last word, which is dropped; not empty.
function readWords(text, dialect, rule) {
  if (typeof text !== 'string') throw new AllowError('the statement must be a string', 'invalid statement');
  if (Buffer.byteLength(text) > MAX_STATEMENT_BYTES) {
    throw new AllowError(`the statement is longer than ${MAX_STATEMENT_BYTES} bytes`, 'statement too long');
  }
  if (CONTROL.test(text)) throw new AllowError('the statement contains a control character', 'control character');
  const words = scan(text, dialect, rule);
  const semicolon = words.indexOf(';');
  if (semicolon !== -1 && semicolon !== words.length - 1) {
    throw new AllowError('only one statement is allowed: ";" may only end it', 'more than one statement');
  }
  if (semicolon !== -1) words.pop();
  if (words.length === 0) throw new AllowError('the statement is empty', 'empty statement');
  return words;
}

// The words of one statement: unquoted words lower-cased, a quoted string or name one word as written, each
// punctuation mark one word. Throws AllowError for what the reader refuses.
export function readStatement(text, dialect) {
  const words = readWords(text, dialect, false);
  if (dialect === 'mysql' && MYSQL_CLIENT_WORDS.includes(words[0])) {
    throw new AllowError(`"${words[0]}" is a command of the mysql client, not SQL`, 'client command');
  }
  if (dialect === 'sqlite' && text.split('\n').some((line) => SQLITE_END_LINE.test(line))) {
    throw new AllowError('only one statement is allowed: the sqlite3 client ends a statement at a line of only "go" or "/"', 'more than one statement');
  }
  if (dialect === 'sqlite' && sqliteNameAt(words) !== -1) throw new AllowError(SQLITE_NAME_TEXT, 'string as name');
  return words;
}

// sqlite reads a single-quoted text as a name wherever its grammar wants a name: select * from 'users' reads the table
// users, and select 1 'n' names the column n. So the reader allows a single-quoted text only where sqlite reads a
// value, and refuses it anywhere else.
export const SQLITE_NAME_TEXT = 'a single-quoted text is allowed only where sqlite reads a value: here sqlite reads it as a name, such as a table, a column or an alias, or refuses it; quote a name with "...", backticks or [...]';
// The marks of an operator, after which a value starts.
const SQLITE_OPERATORS = ['=', '<', '>', '!', '+', '-', '*', '/', '%', '|', '&', '~'];
// The words after which a value starts.
const SQLITE_VALUE_WORDS = [
  'select', 'distinct', 'all', 'where', 'having', 'on', 'limit', 'when', 'then', 'else', 'case', 'and', 'or', 'not', 'is',
  'between', 'escape', 'default', 'returning',
];
// Words after which a value starts too, but which sqlite also takes as the name of a column or a table: select like 'x'
// from t names the column like x. keywordAt tells the two apart.
const SQLITE_EITHER = ['by', 'like', 'glob', 'regexp', 'match', 'offset', 'rows', 'range', 'groups'];
const SQLITE_LIKE = ['like', 'glob', 'regexp', 'match'];
const SQLITE_FRAMES = ['rows', 'range', 'groups'];
// The words that start a part of a statement; a comma of FROM, SET, WITH or WINDOW separates names.
const SQLITE_CLAUSES = [
  'select', 'from', 'where', 'group', 'having', 'order', 'limit', 'window', 'values', 'set', 'returning', 'with', 'union',
  'intersect', 'except',
];
const SQLITE_NAME_CLAUSES = ['from', 'set', 'with', 'window'];
// What may follow a column alone in a list of keys.
const SQLITE_KEY_ENDS = [',', ')', 'collate', 'asc', 'desc', 'autoincrement'];

// The first word of the command, after EXPLAIN or EXPLAIN QUERY PLAN, and for CREATE the kind of object it makes.
function statementOf(words) {
  let head = words;
  if (head[0] === 'explain') head = head.slice(head[1] === 'query' && head[2] === 'plan' ? 3 : 1);
  const object = head[0] === 'create' ? head.slice(1).find((word) => !['temp', 'temporary', 'unique'].includes(word)) : undefined;
  return { command: head[0], object };
}

// The index of the ")" that closes each "(", by the index of the "(": none for a bracket that is not closed. Found once,
// so that a statement of many brackets is read in one pass.
function closesOf(words) {
  const closes = [];
  const open = [];
  for (const [i, word] of words.entries()) {
    if (word === '(') open.push(i);
    else if (word === ')' && open.length > 0) closes[open.pop()] = i;
  }
  return closes;
}

// Whether the bracket is in a list of tables: after FROM, or in a bracket of tables before any clause word.
function tableList(frame) {
  return frame.clause === 'from' || (frame.kind === 'tables' && frame.clause === undefined);
}

// The word before the name that the bracket at open follows, NAME ( or SCHEMA . NAME (.
function nameLead(words, open) {
  return words[words[open - 2] === '.' ? open - 4 : open - 2];
}

// What the bracket opened at open holds, by the words before it: 'tables' (right after FROM or JOIN, after a comma of
// FROM, or right after "(" in a list of tables: a table, a join or a query), 'names' (the columns of INSERT, of USING,
// REFERENCES, FOREIGN KEY, SET, a view or a common table), 'columns' (the definitions of CREATE TABLE), 'keys' (PRIMARY
// KEY, UNIQUE and the columns of CREATE INDEX, where a column alone may be a quoted text, also a whole item in a bracket
// of its own), 'window' (whose first word may name another window), or 'values'. frame is the bracket around it,
// statement what statementOf gave, with closes.
function groupKind(words, open, frame, statement) {
  const before = words[open - 1];
  if ((before === 'from' && words[open - 2] !== 'distinct') || before === 'join') return 'tables';
  if ((before === ',' || before === '(') && tableList(frame)) return 'tables';
  if ((before === ',' || before === '(') && frame.kind === 'keys') {
    const close = statement.closes[open];
    return close !== undefined && SQLITE_KEY_ENDS.includes(words[close + 1]) ? 'keys' : 'values';
  }
  if (before === 'using' || before === 'set' || (before === 'key' && words[open - 2] === 'foreign')) return 'names';
  if (before === 'unique' || (before === 'key' && words[open - 2] === 'primary')) return 'keys';
  if (before === 'over' || (before === 'as' && frame.clause === 'window')) return 'window';
  const lead = nameLead(words, open);
  if (['into', 'references', 'with', 'recursive'].includes(lead) || (lead === ',' && frame.clause === 'with')) return 'names';
  if (lead === 'as' && nameLead(words, open - 2) === 'into') return 'names';
  if (lead === 'view' || (lead === 'exists' && statement.object === 'view')) return 'names';
  if (lead === 'table' || (lead === 'exists' && statement.object === 'table')) return 'columns';
  return lead === 'on' && statement.object === 'index' ? 'keys' : 'values';
}

// Whether the word at at, one of SQLITE_EITHER, is the keyword and not a name: never right after "." (t.like is a
// column); BY after ORDER, GROUP or PARTITION; ROWS, RANGE or GROUPS right after "("; LIKE, GLOB, REGEXP or MATCH after
// a NOT that follows the end of a value; any of them right after the end of a value.
function keywordAt(words, at) {
  const word = words[at];
  const before = words[at - 1];
  if (before === '.') return false;
  if (word === 'by') return ['order', 'group', 'partition'].includes(before);
  if (before === '(' && SQLITE_FRAMES.includes(word)) return true;
  if (before === 'not' && SQLITE_LIKE.includes(word)) return endsValue(words, at - 2);
  return endsValue(words, at - 1);
}

// Whether the word at at can end a value or a name, so that an operator may follow it: not the start, "(", ",", an
// operator, a word after which a value starts, FROM, JOIN or IN, after which a table starts, COLLATE, AS or the OVER
// of a window after ")", after which a collation, an alias, a type or a window starts, or a word of SQLITE_EITHER that
// is the keyword there.
function endsValue(words, at) {
  const word = words[at];
  if (word === undefined || word === '(' || word === ',' || SQLITE_OPERATORS.includes(word)) return false;
  if (SQLITE_VALUE_WORDS.includes(word) || ['from', 'join', 'in', 'collate', 'as'].includes(word)) return false;
  if (word === 'over' && words[at - 1] === ')') return false;
  return !SQLITE_EITHER.includes(word) || !keywordAt(words, at);
}

// Whether the word at i starts a part of a statement: a word of SQLITE_CLAUSES, but not the FROM of IS DISTINCT FROM, a
// WITH that NAME AS or NAME (...) AS does not follow, after the word RECURSIVE when it comes next, as every WITH clause
// starts so (also the WITH of a query inside INSERT), or a WINDOW that NAME AS does not follow: sqlite takes such a WITH
// or WINDOW as a column name, a table or an alias (from t as with, u; from with recursive, u, a table named with, with
// the alias recursive).
function clauseAt(words, i, statement) {
  const word = words[i];
  if (word === 'from') return words[i - 1] !== 'distinct';
  if (word === 'with') {
    const name = words[i + 1] === 'recursive' ? i + 2 : i + 1;
    return words[words[name + 1] === '(' ? statement.closes[name + 1] + 1 : name + 1] === 'as';
  }
  if (word === 'window') return words[i + 2] === 'as';
  return SQLITE_CLAUSES.includes(word);
}

// Whether a single-quoted text right after "(" or "," is a value, by the bracket around it: a name in a list of names,
// in the definitions of a table and as the first word of a window; a name in a list of keys when it is the whole item;
// in a bracket of tables a name, but after a comma once a clause word other than FROM, SET, WITH or WINDOW started a
// query there (select a, 'b'); else a value, but after a comma of FROM, SET, WITH or WINDOW, which separates names.
function itemValue(words, i, frame) {
  if (frame.kind === 'names' || frame.kind === 'columns') return false;
  if (frame.kind === 'tables') return words[i - 1] === ',' && frame.clause !== undefined && !SQLITE_NAME_CLAUSES.includes(frame.clause);
  if (frame.kind === 'keys') return !SQLITE_KEY_ENDS.includes(words[i + 1]);
  if (frame.kind === 'window' && words[i - 1] === '(') return false;
  return words[i - 1] === '(' || !SQLITE_NAME_CLAUSES.includes(frame.clause);
}

// Whether sqlite reads the single-quoted text at i as a value. Next to a "." or right before "(" it is a name, or not
// SQL; after "(" or "," itemValue says; else a value starts after an operator, a word of SQLITE_VALUE_WORDS, the FROM
// of IS DISTINCT FROM, the INTO of VACUUM INTO and a word of SQLITE_EITHER that is the keyword. Anywhere else sqlite
// reads it as a name (an alias after a value or a name, a table, a type) or refuses it.
function quotedValue(words, i, frame, statement) {
  const before = words[i - 1];
  if (before === '.' || words[i + 1] === '.' || words[i + 1] === '(') return false;
  if (before === '(' || before === ',') return itemValue(words, i, frame);
  if (SQLITE_OPERATORS.includes(before) || SQLITE_VALUE_WORDS.includes(before)) return true;
  if (before === 'from') return words[i - 2] === 'distinct';
  if (before === 'into') return statement.command === 'vacuum';
  return SQLITE_EITHER.includes(before) && keywordAt(words, i - 1);
}

// The index of the first single-quoted text of the words of a sqlite statement that sqlite does not read as a value,
// or -1. A stack holds each open bracket: what it holds (groupKind) and the last clause word inside it. ATTACH and
// DETACH take only values.
export function sqliteNameAt(words) {
  const statement = { ...statementOf(words), closes: closesOf(words) };
  if (statement.command === 'attach' || statement.command === 'detach') return -1;
  const frames = [{ kind: 'values' }];
  for (const [i, word] of words.entries()) {
    const frame = frames[frames.length - 1];
    if (word === '(') frames.push({ kind: groupKind(words, i, frame, statement) });
    else if (word === ')' && frames.length > 1) frames.pop();
    else if (clauseAt(words, i, statement)) frame.clause = word;
    else if (word.startsWith("'") && !quotedValue(words, i, frame, statement)) return i;
  }
  return -1;
}

// A word rule split by the same reader: * is one word, \* the SQL star, ... the rest, only as the last word.
export function splitRule(rule, dialect) {
  const words = readWords(rule, dialect, true);
  const rest = words.indexOf(REST);
  if (rest !== -1 && rest !== words.length - 1) {
    throw new AllowError('"..." is only allowed as the last word', 'rest not last');
  }
  return words;
}

// A bare * rule word right after select or "(" is almost always meant as \*.
export function starWarning(ruleWords) {
  return ruleWords.some((word, i) => word === '*' && (ruleWords[i - 1] === 'select' || ruleWords[i - 1] === '('));
}

const DIGITS = /^[0-9]+$/;
const SIGNS = ['-', '+'];
const CLOSERS = [')', ']', '}'];

// Whether a sign at words[at] may start a number: at the start, or after a punctuation mark that is not a closing
// bracket. After a name, a value, a string or a closing bracket it is the operator: "a - 1" is never "a" and "-1".
function signStarts(words, at) {
  const before = words[at - 1];
  return before === undefined || (PUNCTUATION.includes(before) && !CLOSERS.includes(before));
}

// How many words of the statement one value takes from at: a single-quoted string or a sqlite blob x'..' is 1; a
// number is an optional sign (see signStarts), digits, and an optional "." with digits, 1 to 4 words, the longest that
// fits. 0 when no value starts there: a name, a keyword, a quoted name, a punctuation mark, a word such as 1e5 or 0x1f.
export function valueLength(words, at) {
  const word = words[at];
  if (word === undefined) return 0;
  if (word.startsWith("'") || word.startsWith("x'")) return 1;
  let next = at;
  if (SIGNS.includes(word)) {
    if (!signStarts(words, at)) return 0;
    next += 1;
  }
  if (!DIGITS.test(words[next] ?? '')) return 0;
  next += 1;
  if (words[next] === '.' && DIGITS.test(words[next + 1] ?? '')) next += 2;
  return next - at;
}

// A word rule against the words of a statement: each * takes one value (valueLength, the longest number, never
// tried shorter), \* the SQL star, any other rule word that word; ... at the end takes the rest, and without it
// nothing may be left over.
export function matchSqlWords(words, ruleWords) {
  const open = ruleWords[ruleWords.length - 1] === REST;
  const fixed = open ? ruleWords.slice(0, -1) : ruleWords;
  let at = 0;
  for (const ruleWord of fixed) {
    if (ruleWord === '*') {
      const size = valueLength(words, at);
      if (size === 0) return false;
      at += size;
    } else {
      if (words[at] !== (ruleWord === LITERAL_STAR ? '*' : ruleWord)) return false;
      at += 1;
    }
  }
  return open || at === words.length;
}

// One rule against the words of a statement: a regex rule on the words joined by single spaces, a word rule by
// matchSqlWords, where * is one value.
export function matchStatementRule(words, rule, dialect) {
  if (isRegexRule(rule)) return matchRuleDetail(words, rule) !== null;
  return matchSqlWords(words, splitRule(rule, dialect));
}

// The warnings of an allow list of a SQL kind, by index: a slow pattern, a pattern that can match more than one
// word, a bare star, or a hole where only a name can stand.
export function sqlRuleWarnings(allow, dialect) {
  return allow.flatMap((rule, i) => sqlRuleWarning(rule, dialect).map((warning) => `allow[${i}]: ${warning}`));
}

// Whether a * hole stands right after a word of NAME_PLACES, where only a name can stand and a value never fits.
export function nameHole(ruleWords) {
  return ruleWords.some((word, i) => word === '*' && NAME_PLACES.includes(ruleWords[i - 1]));
}

// Whether a * hole stands after USING NAME "(", in the arguments of a sqlite virtual table, which its module reads its
// own way: there the reader cannot tell a value from a name.
export function moduleHole(ruleWords) {
  const at = ruleWords.findIndex((word, i) => word === 'using' && ruleWords[i + 2] === '(');
  return at !== -1 && ruleWords.slice(at + 3).includes('*');
}

// The words of a sqlite rule as a statement, for the name check: a hole is a value (0), the SQL star "*", the rest
// nothing.
function ruleStatement(ruleWords) {
  return ruleWords.filter((word) => word !== REST).map((word) => {
    if (word === '*') return '0';
    return word === LITERAL_STAR ? '*' : word;
  });
}

function sqlRuleWarning(rule, dialect) {
  if (!isRegexRule(rule)) {
    const words = splitRule(rule, dialect);
    const sqlite = dialect === 'sqlite';
    return [...(starWarning(words) ? [STAR_WARNING] : []), ...(nameHole(words) ? [NAME_HOLE_WARNING] : []),
      ...(sqlite && moduleHole(words) ? [MODULE_HOLE_WARNING] : []),
      ...(sqlite && sqliteNameAt(ruleStatement(words)) !== -1 ? [SQLITE_RULE_NAME_WARNING] : [])];
  }
  const slow = ruleWarning(rule);
  return [...(slow === null ? [] : [slow]), ...(widePattern(regexSource(rule)) ? [WIDE_WARNING] : [])];
}

// The index of the "]" that ends the character class opened at start, or the end of the source.
function classEnd(source, start) {
  let j = start + 1;
  while (j < source.length && source[j] !== ']') j += source[j] === '\\' ? 2 : 1;
  return j;
}

// What a character class can match: a quote, a space, and something else. An escape \\S, \\W or \\D matches all three,
// \\s a space, \\d and \\w something else; a range a-b holds what lies between a and b.
function classReach(body) {
  const reach = { quote: false, space: false, other: false };
  const add = (low, high) => {
    if (low <= "'" && "'" <= high) reach.quote = true;
    if (low <= ' ' && ' ' <= high) reach.space = true;
    if (low !== high || (low !== ' ' && low !== "'")) reach.other = true;
  };
  let j = 0;
  const next = () => {
    if (body[j] !== '\\') return body[j++];
    j += 2;
    return body[j - 1];
  };
  while (j < body.length) {
    const escaped = body[j] === '\\';
    const low = next();
    if (escaped && 'SWD'.includes(low)) Object.assign(reach, { quote: true, space: true, other: true });
    else if (escaped && low === 's') reach.space = true;
    else if (escaped && 'dw'.includes(low)) reach.other = true;
    else if (body[j] === '-' && j + 1 < body.length) {
      j += 1;
      add(low, next());
    } else add(low, low);
  }
  return reach;
}

// Whether an atom that ends at end is repeated with no upper bound: "*", "+" or "{n,}".
function unbounded(source, end) {
  return source[end] === '*' || source[end] === '+' || /^\{\d*,\}/.test(source.slice(end));
}

// Whether a pattern can match across words of a statement: a negated class "[^...]" that does not hold a single quote,
// or a wide atom repeated with no upper bound. An atom is wide when it can match a quote, or a space and something
// else: ".", "\\S", "\\W", "\\D", such a class, or a group that holds a wide atom. A lone "\\s" or "[ ]" is not wide.
export function widePattern(source) {
  const groups = [];
  let i = 0;
  while (i < source.length) {
    const ch = source[i];
    let end = i + 1;
    let wide = ch === '.';
    if (ch === '\\') {
      wide = 'SWD'.includes(source[i + 1]);
      end = i + 2;
    } else if (ch === '[') {
      const close = classEnd(source, i);
      const body = source.slice(i + 1, close);
      if (body.startsWith('^') && !body.includes("'")) return true;
      const reach = classReach(body.startsWith('^') ? '' : body);
      wide = reach.quote || (reach.space && reach.other);
      end = close + 1;
    } else if (ch === '(') {
      groups.push(false);
    } else if (ch === ')') {
      wide = groups.pop() === true;
    }
    if (wide) {
      if (unbounded(source, end)) return true;
      groups.fill(true);
    }
    i = end;
  }
  return false;
}

// The name a word stands for: a quoted name without its quotes, a doubled quote made single, lower case. A sqlite name
// in square brackets has no escape; a lone "[" is the postgres mark, not a name.
export function plainName(word) {
  if (word[0] === '[' && word.length > 1) return word.slice(1, -1).toLowerCase();
  if (!NAME_QUOTES.includes(word[0])) return word;
  return word.slice(1, -1).replaceAll(word[0] + word[0], word[0]).toLowerCase();
}

// The words of a create, alter or drop up to the first "(" or "as": where the kind of object is named.
export function headWords(words) {
  const end = words.findIndex((word) => word === '(' || word === 'as');
  return end === -1 ? words : words.slice(0, end);
}

// Whether a word of firsts is directly followed by a word of seconds.
export function hasPair(words, firsts, seconds) {
  return words.some((word, i) => firsts.includes(word) && seconds.includes(words[i + 1]));
}

// The first function called (a word followed by "(") whose plain name, alone or after its schema and a dot, is one of
// names or starts with one of prefixes: that name with its schema when it has one, or undefined.
export function calledFunction(words, names, prefixes) {
  const listed = (name) => names.includes(name) || prefixes.some((prefix) => name.startsWith(prefix));
  for (const [i, word] of words.entries()) {
    if (words[i + 1] === '(') {
      const name = plainName(word);
      const schema = words[i - 1] === '.' ? words[i - 2] : undefined;
      const qualified = schema === undefined ? name : `${plainName(schema)}.${name}`;
      if (listed(name) || listed(qualified)) return qualified;
    }
  }
  return undefined;
}
