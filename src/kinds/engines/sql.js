import {
  AllowError, isRegexRule, matchNamed, regexSource, ruleWarning, withAt,
} from '../../rules/allowlist.js';

// The SQL reader: one statement of plain SQL turned into words, or an AllowError for what it cannot judge.
// dialect is 'postgres', 'mysql', 'sqlite', 'cql' (Cassandra, through cqlsh), 'tsql' (SQL Server, through sqlcmd) or
// 'oracle' (through sqlplus); it decides the quotes, the comments, the signs of a name and the client words.

export const MAX_STATEMENT_BYTES = 16384;
export const STAR_WARNING = '"*" matches one value here (a number or a quoted string); write \\* for the SQL star';
export const NAME_HOLE_WARNING = '"*" after FROM, JOIN, INTO, UPDATE, TABLE or DESCRIBE matches one value, never a name, so this rule can never match; write the name, or use a regex(...) rule';
export const SQLITE_RULE_NAME_WARNING = 'a single-quoted text in this rule stands where sqlite reads a name (a table, a column or an alias), and the reader refuses a statement with it, so this rule can never match; quote the name with "...", backticks or [...]';
export const MODULE_HOLE_WARNING = '"*" in the brackets after USING of CREATE VIRTUAL TABLE matches one value, but the module reads its arguments its own way and may take a quoted text there as a name (fts5 reads content = \'users\' as a table); write each argument, or use a regex(...) rule';
// The words after which only a name can stand.
const NAME_PLACES = ['from', 'join', 'into', 'update', 'table', 'describe'];
export const WIDE_WARNING = 'this pattern can match more than one word: a part that can match a quote, or a space and other characters (".", "\\S", "\\W", "[\\s\\S]", "[a-z ]" or a group holding one), repeated with no upper bound ("*", "+", "{n,}"), and a "[^...]" class that does not leave out \', also match spaces and quotes, so \'.*\' can match a string and the SQL after it; write \'[^\']*\' for one quoted string';
export const CAPITALS_WARNING = 'the statement is matched in lower case outside quotes, so the capital letters of this pattern match only inside a quoted text; write the words in lower case';
export const NUMBER_NAME_WARNING = 'this pattern writes a name that starts with digits and then letters, which a statement can hold only in quotes; write the quotes, or a class that holds them, right beside the name; with ".*" on both sides it needs no change';
export const LITERAL_STAR = '\\*';
export const REST = '...';

const WORD_CHAR = /[A-Za-z0-9_]/;
const WORD_FIRST = /[A-Za-z0-9_]/y;
// The signs of a name in the dialects that have more of them: first what a word may start with, then what it may hold.
// In tsql @a is a variable, #a a temporary table and $action a column of its own. In oracle $ and # stand only inside a
// name (v$session, serial#).
const NAME_SIGNS = {
  tsql: { first: /[a-z0-9_@#]|\$(?=[a-z_])/iy, sign: /[A-Za-z0-9_@#$]/ },
  oracle: { first: WORD_FIRST, sign: /[A-Za-z0-9_$#]/ },
};
const DIGIT = /[0-9]/;
const SPACES = [' ', '\t', '\n', '\r'];
const PUNCTUATION = [...'(),.=<>+-*/%!|&^~:;[]{}?@#'];
const CONTROL = /[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f-\u009f]/;
const DOLLAR_QUOTE = /^\$(?:[A-Za-z_][A-Za-z0-9_]*)?\$/;
const QUOTES = { postgres: ["'", '"'], mysql: ["'", '"', '`'], sqlite: ["'", '"', '`', '['], cql: ["'", '"'], tsql: ["'", '"', '['], oracle: ["'", '"'] };
// The mark around a text of cql in which a quote is a character like any other.
const DOLLARS = '$$';
const NAME_QUOTES = ['"', '`'];
// A number at its longest, as any server of these dialects reads one: in hexadecimal, binary or octal, or digits with
// a "." and an exponent, with "_" between the digits. A "." with no digit after it belongs to the number (1.), but to
// one with "_" only before an exponent: 2024_01.sales is a name, "." and a name. Each part is read once, with no way
// back.
const DIGIT_RUN = '[0-9]+(?:_[0-9]+)*';
const EXPONENT = `e[+-]?${DIGIT_RUN}`;
const NUMBER = new RegExp(
  '0x_?[0-9a-f]+(?:_[0-9a-f]+)*|0b_?[01]+(?:_[01]+)*|0o_?[0-7]+(?:_[0-7]+)*'
  + `|(?:\\.${DIGIT_RUN}|[0-9]+(?:\\.(?:${DIGIT_RUN})?|(?:_[0-9]+)*(?:\\.(?:${DIGIT_RUN}|(?=${EXPONENT})))?))(?:${EXPONENT})?`,
  'iy',
);
// What may come right after a number: no letter and no digit, as no keyword starts with "_" (2024_sales), or one letter
// and nothing after it, as no keyword has one letter (sample by 1h), unless it starts a U&'..' of postgres.
const AFTER_NUMBER = /(?![a-z0-9])|[a-z](?![a-z0-9_]|&['"])/iy;
const WORD_AT = /[a-z0-9_]*/iy;
// The numbers of a dialect whose server is known to read exactly these, and what may come right after one: nothing that
// can stand in a name. word is the rest of the word that touches it. cql: a blob, a duration (1h30m) or a number. tsql: a
// blob or a number. oracle: a number, with an f or a d after it for its type.
const OWN_NUMBERS = {
  cql: {
    number: /0x[0-9a-f]*|(?:[0-9]+(?:mo|ms|us|ns|[ywdhms]))+|(?:\.[0-9]+|[0-9]+(?:\.[0-9]*)?)(?:e[+-]?[0-9]+)?/iy,
    after: /(?![a-z0-9_])/iy,
    word: WORD_AT,
  },
  tsql: {
    number: /0x[0-9a-f]*|(?:\.[0-9]+|[0-9]+(?:\.[0-9]*)?)(?:e[+-]?[0-9]+)?/iy,
    after: /(?![a-z0-9_@#$])/iy,
    word: /[a-z0-9_@#$]*/iy,
  },
  oracle: {
    number: /(?:\.[0-9]+|[0-9]+(?:\.[0-9]*)?)(?:e[+-]?[0-9]+)?(?:[fd](?![a-z0-9_$#]))?/iy,
    after: /(?![a-z0-9_$#])/iy,
    word: /[a-z0-9_$#]*/iy,
  },
};
// A uuid of cql, one word though it stands without quotes.
const UUID = '[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}';
const UUID_AT = new RegExp(UUID, 'iy');
const UUID_WORD = new RegExp(`^${UUID}$`);
const BLOB_WORD = /^0x[0-9a-f]*$/;
// A "." right after a name, quoted or not: it joins the two names and is no part of the second one (shop.2fa).
const NAME_DOT = /(?<=[a-z0-9_"`\]])\./iy;
const SHOWN_PART = 20;
// Marks that start a parameter in sqlite. Its name(...) form takes every character up to ")" or a blank, a quote too.
const SQLITE_PARAMETER_MARKS = ['@', ':', '#'];
// A line the sqlite3 client takes as the end of a statement, as if it were ";".
const SQLITE_END_LINE = /^[ \t\r]*(?:go|\/)[ \t\r]*$/i;
// The ends of a line, for the client commands of mysql and sqlite: LF, and CR, taken as one too.
export const LINE_ENDS = /[\r\n]/;
// The dialects whose statement is one line, with the name of such a statement, and the ends of a line there: the line and
// paragraph separators of Unicode too. Their client programs read line by line, also inside a quoted text, and may take
// a later line as a command of their own: cqlsh ends such a command at the line break, sqlcmd takes GO and its commands
// at the start of every line, and sqlplus ends a statement at a blank line, at "/" and after a ";".
const ONE_LINE = { cql: 'a cql statement', tsql: 'a tsql statement', oracle: 'an oracle statement' };
const ALL_LINE_ENDS = /[\r\n\u2028\u2029]/;
// Words the mysql client, or that of MariaDB, takes as its own command at the start of a line when no statement is
// pending; it reads the rest of the line as their arguments.
export const MYSQL_CLIENT_WORDS = [
  'system', 'source', 'delimiter', 'tee', 'notee', 'pager', 'nopager', 'edit', 'use', 'connect', 'charset', 'warnings',
  'nowarning', 'prompt', 'rehash', 'status', 'help', 'quit', 'exit', 'go', 'ego', 'print', 'resetconnection',
  'query_attributes', 'ssl_session_data_print', 'clear', 'costs', 'sandbox', '?',
];
// The words that cqlsh takes as its own command at the start of a statement, and ends at a line break. For the kind.
export const CQLSH_LINE_WORDS = [
  'help', '?', 'consistency', 'serial', 'describe', 'desc', 'show', 'source', 'capture', 'login', 'debug', 'tracing', 'expand', 'paging', 'exit',
  'quit', 'clear', 'cls', 'history',
];
// The words that each command of sqlcmd starts with, at the start of a line, blanks before them or not: the first words of
// the reader. Later on the line they are SQL. The list is for the kind; the reader refuses none of them.
export const SQLCMD_COMMANDS = [[':'], ['!', '!'], ['exit'], ['quit'], ['go'], ['reset'], ['ed'], ['on', 'error']];
// The words that a statement starts with which sqlplus sends to the server, as the reader gives them; sqlplus takes many
// other first words as its own commands. For the kind.
export const ORACLE_SERVER_STARTS = [
  ['select'], ['with'], ['insert'], ['update'], ['delete'], ['merge'], ['create'], ['alter'], ['drop'], ['truncate'], ['grant'], ['revoke'],
  ['commit'], ['rollback'], ['savepoint'], ['set', 'transaction'], ['set', 'role'], ['set', 'constraint'], ['set', 'constraints'], ['explain'], ['lock'], ['comment'],
  ['analyze'], ['rename'], ['audit'], ['noaudit'], ['associate'], ['disassociate'], ['flashback'], ['purge'], ['call'], ['validate'], ['('],
];
// The most bytes of the line that sqlplus gets, the statement with its ";": it drops a line of 4999 bytes or more with
// exit code 0, and cuts one over 14999 bytes and reads the rest as a new line. For the kind, which checks it.
export const ORACLE_LINE_BYTES = 4000;
// A block of PL/SQL, by its first words: sqlplus reads it up to a line with only "/".
const PLSQL_START = /^(?:begin|declare|with (?:function|procedure)|create (?:or replace )?(?:(?:(?:non)?editionable )?(?:procedure|function|type|trigger|package|library)|(?:and (?:resolve|compile) )?(?:noforce )?java))(?: |$)/;
// A later line that starts with delimiter in any letter case, also inside a quoted text or as the start of a longer
// name: the mysql client reads such a line in its own way. A blank or a CR alone before the word makes it no such line.
// The first line too when another one follows it, with or without a blank before the word.
const DELIMITER_LINE = /^\s*delimiter[^\n]*\n|\ndelimiter/i;

function describeChar(ch) {
  const code = ch.codePointAt(0);
  if (code > 0x7e) return `U+${code.toString(16).toUpperCase().padStart(4, '0')}`;
  return `"${ch}"`;
}

// Why a backslash inside a quoted text is refused. In a dialect that is not here the server and its client read it as a
// plain character, and so does the reader. T-SQL joins two lines at a backslash, but its statements are one line.
const BACKSLASH_WHY = {
  postgres: 'postgres reads it as an escape when standard_conforming_strings is off',
  mysql: 'mysql reads it as an escape',
  sqlite: 'sqlite reads it as a plain character, but postgres and mysql read it as an escape, so a rule could not tell which is meant',
};

// The end of the quoted text that starts at i: a doubled quote is the only escape, in tsql also a doubled "]" in a name in
// square brackets; a backslash inside is refused by BACKSLASH_WHY. A name of oracle has no escape either, so a doubled
// quote there is refused.
// A sqlite name in square brackets ends at the first "]" and has no escape, so a "]]" there is refused.
function quotedEnd(text, i, dialect) {
  const quote = text[i];
  const close = quote === '[' ? ']' : quote;
  let j = i + 1;
  while (j < text.length) {
    if (text[j] === close) {
      if (text[j + 1] !== close) return j + 1;
      if (dialect === 'sqlite' && quote === '[') {
        throw new AllowError('a "]" inside a name in square brackets is not allowed: sqlite has no escape for it and ends the name at the first "]"', 'bracket in name');
      }
      if (dialect === 'oracle' && quote === '"') {
        throw new AllowError('a \'""\' inside a name in double quotes is not allowed: oracle has no escape for a double quote in a name', 'quote in name');
      }
      j += 2;
    } else {
      if (text[j] === '\\' && BACKSLASH_WHY[dialect] !== undefined) {
        throw new AllowError(`a backslash inside a quoted text is not allowed: ${BACKSLASH_WHY[dialect]}`, 'backslash');
      }
      j += 1;
    }
  }
  throw new AllowError(`the quote ${quote} is not closed`, 'unterminated quote');
}

// The end of the text of cql that starts at i with $$: the next $$ ends it, and nothing in it is an escape.
function dollarEnd(text, i) {
  const close = text.indexOf(DOLLARS, i + DOLLARS.length);
  if (close === -1) throw new AllowError(`the quote ${DOLLARS} is not closed`, 'unterminated quote');
  return close + DOLLARS.length;
}

// A word that touches a quote is a prefixed string: E'..', U&'..', B'..', X'..', N'..', _utf8'..'. In sqlite, x and a
// single quote start a blob literal, one word with the quoted text, and so does N'..' in tsql and oracle, a plain text of
// Unicode. The end of the word, which starts before j.
function checkPrefix(text, word, j, dialect) {
  const next = text[j];
  if (dialect === 'sqlite' && word === 'x' && next === "'") return quotedEnd(text, j, dialect);
  if (dialect === 'cql' && text.startsWith(DOLLARS, j)) {
    throw new AllowError(`a prefixed string (${word}${DOLLARS}...) is not allowed: write a plain quoted string`, 'prefixed string');
  }
  if (['tsql', 'oracle'].includes(dialect) && word === 'n' && next === "'") return quotedEnd(text, j, dialect);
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

const QUOTE_A_NAME = { postgres: '"..."', mysql: 'backticks', sqlite: '"...", backticks or [...]', cql: '"..."', tsql: '[...] or "..."', oracle: '"..."' };

// The text that a sticky pattern matches at i, or undefined.
function matchAt(pattern, text, i) {
  pattern.lastIndex = i;
  return pattern.exec(text)?.[0];
}

// A number starts at i, at a digit or at a "." before one. The number and the word that touches it, or undefined when
// none does. A server ends a number where its form ends, and reads the letters after it as a word of their own, which
// the run of letters and digits that the reader takes would hide. An e after a "." that starts no exponent (1.e, 1.5e+)
// counts too: MySQL, and older MariaDB servers, drop such a number and read on, so that a name before it touches what
// comes after it. A dialect of OWN_NUMBERS has its own forms.
function touchedNumber(text, i, dialect) {
  const forms = OWN_NUMBERS[dialect] ?? { number: NUMBER, after: AFTER_NUMBER, word: WORD_AT };
  const number = matchAt(forms.number, text, i);
  const end = i + number.length;
  const after = matchAt(forms.after, text, end);
  if (after !== undefined && !(number.includes('.') && after.toLowerCase() === 'e')) return undefined;
  return { number, word: matchAt(forms.word, text, end) };
}

// Refuses a statement in which the number at i touches a word. The text shows the end of a long number and the start of
// a long word, so the place where they touch is always seen.
function checkNumber(text, i, dialect) {
  const found = touchedNumber(text, i, dialect);
  if (found === undefined) return;
  refuseTouching(text, i, found, dialect);
}

function refuseTouching(text, i, found, dialect) {
  const number = found.number.slice(matchAt(NAME_DOT, text, i) === undefined ? 0 : 1);
  const shown = number.slice(-SHOWN_PART) + found.word.slice(0, SHOWN_PART);
  throw new AllowError(`a number that touches a word is not allowed (${shown}): write a space after the number, or, when it is a name, quote it with ${QUOTE_A_NAME[dialect]}`, 'number touches a word');
}

// The uuid of cql that starts at i, or undefined. Right after a "-" the server may read the sign and the first digits as
// one number, and the rest as other words, so there it is refused, as is one that touches a word.
function uuidAt(text, i, dialect) {
  const uuid = dialect === 'cql' ? matchAt(UUID_AT, text, i) : undefined;
  if (uuid === undefined) return undefined;
  if (text[i - 1] === '-') {
    throw new AllowError('a "-" right before a uuid is not allowed: the server may read the sign and the first digits as one number; write a space between them', 'sign touches a uuid');
  }
  const word = matchAt(WORD_AT, text, i + uuid.length);
  if (word !== '') refuseTouching(text, i, { number: uuid, word }, dialect);
  return uuid;
}

function refuseComment(dialect, versioned) {
  if (versioned) {
    throw new AllowError('a comment is not allowed; mysql runs the text of a /*! comment as SQL', 'comment');
  }
  throw new AllowError(`a comment is not allowed in ${ONE_LINE[dialect] ?? `a ${dialect} statement`}`, 'comment');
}

// The words of text. rule is true for a rule of the allow list, where \* and ... are rule words. starts, when given,
// gets the place in text where each word starts. A refusal gets at, the place where the word that it refuses starts:
// the last place in starts, as each word gets its place before it is read.
function scan(text, dialect, rule, starts = []) {
  try {
    return scanWords(text, dialect, rule, starts);
  } catch (err) {
    if (err instanceof AllowError && err.at === undefined) err.at = starts[starts.length - 1];
    throw err;
  }
}

// The words of text, for scan.
function scanWords(text, dialect, rule, starts) {
  const words = [];
  const signs = NAME_SIGNS[dialect] ?? { first: WORD_FIRST, sign: WORD_CHAR };
  let i = 0;
  while (i < text.length) {
    const ch = text[i];
    const next = text[i + 1];
    if (!SPACES.includes(ch)) starts[words.length] = i;
    const uuid = uuidAt(text, i, dialect);
    if (uuid === undefined && (DIGIT.test(ch) || (ch === '.' && DIGIT.test(next)))) checkNumber(text, i, dialect);
    if (SPACES.includes(ch)) {
      i += 1;
    } else if (QUOTES[dialect].includes(ch)) {
      const end = quotedEnd(text, i, dialect);
      words.push(text.slice(i, end));
      i = end;
    } else if (matchAt(signs.first, text, i) !== undefined) {
      let j = i + (uuid?.length ?? 0);
      while (j < text.length && signs.sign.test(text[j])) j += 1;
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
    } else if (dialect === 'cql' && text.startsWith(DOLLARS, i)) {
      const end = dollarEnd(text, i);
      words.push(text.slice(i, end));
      i = end;
    } else if (ch === '$' && dialect === 'tsql') {
      // The mark of money ($5), or the start of a variable of sqlcmd, $(NAME): a word that a rule can see.
      words.push(ch);
      i += 1;
    } else if (dialect === 'oracle' && (ch === '$' || ch === '#')) {
      throw new AllowError(`"${ch}" is allowed only inside a name or a quoted text`, 'sign outside a name');
    } else if (ch === '$') {
      if (dialect === 'postgres' && DOLLAR_QUOTE.test(text.slice(i))) {
        throw new AllowError('dollar-quoted text is not allowed: write a plain quoted string', 'dollar quote');
      }
      throw new AllowError('"$" is not allowed outside a quoted string', 'dollar sign');
    } else if ((ch === '-' && next === '-') || (ch === '/' && next === '*') || (ch === '#' && dialect === 'mysql') || (ch === '/' && next === '/' && dialect === 'cql')) {
      refuseComment(dialect, ch === '/' && dialect === 'mysql' && text[i + 2] === '!');
    } else if (rule && text.startsWith(REST, i)) {
      words.push(REST);
      i += REST.length;
    } else if (ch === '[' && dialect === 'mysql') {
      throw new AllowError('"[" is not allowed outside a quoted text: a MariaDB server with MSSQL in its sql_mode reads [...] as one quoted name; write a name in backticks', 'square bracket');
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
  if (CONTROL.test(text)) throw new AllowError('the statement contains a control character', 'control character', text.search(CONTROL));
  const words = scan(text, dialect, rule);
  const semicolon = words.indexOf(';');
  if (semicolon !== -1 && semicolon !== words.length - 1) {
    throw new AllowError('only one statement is allowed: ";" may only end it', 'more than one statement');
  }
  if (semicolon !== -1) words.pop();
  if (words.length === 0) throw new AllowError('the statement is empty', 'empty statement');
  return words;
}

// Refuses what a client program of ONE_LINE would cut in another way than the reader, or would never run: a line break
// anywhere; a batch of cql that does not end with APPLY BATCH, for which cqlsh waits; and for sqlplus a "-" at the end,
// which joins the next line, and a block of PL/SQL.
function checkOneLine(text, words, dialect) {
  if (ALL_LINE_ENDS.test(text)) {
    throw new AllowError(`${ONE_LINE[dialect]} is one line: write it without a line break`, 'line break', text.search(ALL_LINE_ENDS));
  }
  if (dialect === 'cql' && words[0] === 'begin' && words.slice(-2).join(' ') !== 'apply batch') {
    throw new AllowError('a statement that starts with BEGIN must end with APPLY BATCH: cqlsh waits for the end of the batch and runs nothing', 'unfinished batch');
  }
  if (dialect === 'oracle' && words.at(-1) === '-') {
    throw new AllowError('an oracle statement may not end with "-": sqlplus reads such a line as one that goes on', 'line continuation');
  }
  if (dialect === 'oracle' && PLSQL_START.test(words.slice(0, 7).join(' '))) {
    throw new AllowError('a PL/SQL block (BEGIN, DECLARE, CREATE of a procedure, function, type, trigger, package, library or Java source, WITH FUNCTION or WITH PROCEDURE) is not allowed: sqlplus runs one only after a line with "/", so nothing would run', 'plsql block');
  }
}

// The words of one statement: unquoted words lower-cased, a quoted string or name one word as written, each
// punctuation mark one word. Throws AllowError for what the reader refuses. A command of the mysql client is one line,
// and the client reads the rest of the line as its arguments: a mysql statement whose first word is a client word may
// hold no line break, whatever the rules say, so that a rule that names the word (use ...) covers no second line. On
// one line the fixed list of the mysql kind judges the word, and a rule that names it passes it. A client word at the
// start of a later line of another statement is judged as before: the client reads it there as part of the pending
// statement. Only a line that starts with delimiter is refused (DELIMITER_LINE). The other checks of a client program are
// those of checkOneLine.
export function readStatement(text, dialect) {
  const words = readWords(text, dialect, false);
  if (dialect === 'mysql' && MYSQL_CLIENT_WORDS.includes(words[0]) && LINE_ENDS.test(text)) {
    throw new AllowError(`a statement that starts with a word of the mysql client ("${words[0]}") is one line: write it without a line break`, 'client command line');
  }
  if (dialect === 'mysql' && DELIMITER_LINE.test(text)) {
    throw new AllowError('a line of a mysql statement may not start with "delimiter": the mysql client reads such a line in its own way; write a space before it', 'client command line', text.search(DELIMITER_LINE) + DELIMITER_LINE.exec(text)[0].search(/d/i));
  }
  if (Object.hasOwn(ONE_LINE, dialect)) checkOneLine(text, words, dialect);
  if (dialect === 'sqlite' && text.split('\n').some((line) => SQLITE_END_LINE.test(line))) {
    throw new AllowError('only one statement is allowed: the sqlite3 client ends a statement at a line of only "go" or "/"', 'more than one statement');
  }
  if (dialect === 'sqlite' && sqliteNameAt(words) !== -1) throw new AllowError(SQLITE_NAME_TEXT, 'string as name');
  return words;
}

// The place in text where each word of readStatement starts, for a text that it read.
export function wordStarts(text, dialect) {
  const starts = [];
  scan(text, dialect, false, starts);
  return starts;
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

// How many words of the statement one value takes from at: a single-quoted string, a sqlite blob x'..', a text of cql in
// $$, a uuid, an N'..' of tsql and oracle or, with the dialect cql, a blob 0x.. is 1 (no other dialect gives such a word); a
// number is an optional sign (see signStarts), digits, and an optional "." with digits, 1 to 4 words, the longest that
// fits. 0 when no value starts there: a name, a keyword, a quoted name, a punctuation mark, a word such as 1e5 or 0x1f.
export function valueLength(words, at, dialect) {
  const word = words[at];
  if (word === undefined) return 0;
  if (["'", "x'", "n'", DOLLARS].some((mark) => word.startsWith(mark)) || UUID_WORD.test(word)) return 1;
  if (dialect === 'cql' && BLOB_WORD.test(word)) return 1;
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
// nothing may be left over. null when the rule does not match, else for each word whether a rule word other than * and
// ... took it: such a word is named by the rule.
export function matchSqlWords(words, ruleWords, dialect) {
  const open = ruleWords[ruleWords.length - 1] === REST;
  const fixed = open ? ruleWords.slice(0, -1) : ruleWords;
  const named = words.map(() => false);
  let at = 0;
  for (const ruleWord of fixed) {
    if (ruleWord === '*') {
      const size = valueLength(words, at, dialect);
      if (size === 0) return null;
      at += size;
    } else {
      if (words[at] !== (ruleWord === LITERAL_STAR ? '*' : ruleWord)) return null;
      named[at] = true;
      at += 1;
    }
  }
  return open || at === words.length ? named : null;
}

// One rule against the words of a statement, by way number way of matching it: null when it does not match or has no
// such way, else for each word whether that way names it. A regex rule is tried on the words joined by single spaces
// and names a word that its pattern writes out (matchNamed, way by way); a word rule goes through matchSqlWords, where
// * is one value, and has only way 0.
export function namedStatementWords(words, rule, dialect, way = 0) {
  if (isRegexRule(rule)) return matchNamed(words, rule, way);
  return way === 0 ? matchSqlWords(words, splitRule(rule, dialect), dialect) : null;
}

// A word rule against the words of a statement, as namedStatementWords matches it, without the naming: true when it
// matches. The plain matcher of a block rule, which names nothing; blockRefusal never gives it a regex rule.
export function matchStatementRule(words, rule, dialect) {
  return matchSqlWords(words, splitRule(rule, dialect), dialect) !== null;
}

// What a * of a rule is in the test of cover (ruleCovers of src/rules/block.js): one value, which no word of the reader is,
// so that only another * covers it, and a * never covers a literal word.
const VALUE_TOKEN = '* value';

// The tokens of a word rule for the test of cover: the words of splitRule, with each * as VALUE_TOKEN; null for a regex
// rule, which that test does not judge.
export function statementTokens(rule, dialect) {
  if (isRegexRule(rule)) return null;
  return splitRule(rule, dialect).map((word) => (word === '*' ? VALUE_TOKEN : word));
}


// The first refusal of the fixed lists of a SQL kind that the rule does not pass, and the findings it passed. A
// finding is { at, reason, short }: at holds the indexes of the words that its check tests, and it is passed when the
// rule names every one of them. With nothing named the first finding is the refusal, as before there were rules that
// name words. { refusal: null or { reason, short }, passed }.
export function judgeFindings(findings, named) {
  const passed = [];
  for (const finding of findings) {
    if (!finding.at.every((i) => named[i] === true)) return { refusal: withAt({ reason: finding.reason, short: finding.short }, finding.at), passed };
    passed.push(finding);
  }
  return { refusal: null, passed };
}

// The warnings of an allow list of a SQL kind, by index: a slow pattern, a pattern that can match more than one
// word, a bare star, or a hole where only a name can stand.
export function sqlRuleWarnings(allow, dialect) {
  return allow.flatMap((rule, i) => sqlRuleWarning(rule, dialect).map((warning) => `allow[${i}]: ${warning}`));
}

// The warnings of a block list, by index, for rules that block less than they seem to or nothing: a word rule with a
// bare star or a hole where only a name can stand, and a regex rule with a capital letter that only a quoted text can
// match (patternCapitals), or with a name that only quotes can hold (patternNumberName). A regex block rule gets its
// slow warning from blockWarnings, and no wide warning: a wide pattern only blocks more.
export function sqlBlockRuleWarnings(block, dialect) {
  const warningsOf = (rule) => {
    if (!isRegexRule(rule)) return sqlRuleWarning(rule, dialect);
    const source = regexSource(rule);
    return [...(patternCapitals(source, dialect) ? [CAPITALS_WARNING] : []), ...(patternNumberName(source, dialect) ? [NUMBER_NAME_WARNING] : [])];
  };
  return block.flatMap((rule, i) => warningsOf(rule).map((warning) => `block[${i}]: ${warning}`));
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

// The words of a rule as a statement: a hole is a value (0), the SQL star "*", the rest nothing. For the name check
// of sqlite, and as the simplest statement a rule allows.
export function ruleStatement(ruleWords) {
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

// A letter that has a small form other than itself.
const isCapital = (ch) => ch !== ch.toLowerCase();
// The escapes that stand for a class or a place, never for a letter as written, outside a class and inside one (there
// \b is a backspace and \B the letter B): with no flag u, any other escaped capital, such as \P or \A, matches that letter.
const CLASS_ESCAPES = { outside: 'SWDBswdb', inside: 'SWDswdb' };

// The end of the escape of a pattern that starts at i, and the character it matches as written, or null for a class, a
// place, a backreference, a control or octal code and \u{...}, which with no flag u is u repeated. \xHH and \uHHHH give
// their character; \k<name> is a backreference when the pattern has a named group, else k and the text after it.
function escapeAt(source, i, inside, named) {
  const rest = source.slice(i + 1);
  const code = /^(?:x[0-9A-Fa-f]{2}|u[0-9A-Fa-f]{4})/.exec(rest);
  if (code !== null) return { end: i + 1 + code[0].length, ch: String.fromCharCode(parseInt(code[0].slice(1), 16)) };
  const other = /^(?:c[A-Za-z]|[0-9]+|u\{[0-9A-Fa-f]*\}?)/.exec(rest);
  if (other !== null) return { end: i + 1 + other[0].length, ch: null };
  if (rest[0] === 'k' && named && !inside) return { end: source.indexOf('>', i) + 1, ch: null };
  const ch = rest[0];
  return { end: i + 2, ch: CLASS_ESCAPES[inside ? 'inside' : 'outside'].includes(ch) ? null : ch };
}

// Whether the class "[body]" (not negated) holds a capital as written, a letter or a range that holds one, whose small
// letter it does not hold.
function classCapitals(body, named) {
  const items = [];
  let j = 0;
  while (j < body.length) {
    if (body[j] === '\\') {
      const escape = escapeAt(body, j, true, named);
      items.push({ ch: escape.ch });
      j = escape.end;
    } else {
      items.push({ ch: body[j], dash: body[j] === '-' });
      j += 1;
    }
  }
  const written = [];
  for (let k = 0; k < items.length; k += 1) {
    const [low, dash, high] = items.slice(k, k + 3);
    if (dash?.dash === true && high !== undefined && low.ch !== null && high.ch !== null) {
      for (let code = low.ch.charCodeAt(0); code <= high.ch.charCodeAt(0); code += 1) written.push(String.fromCharCode(code));
      k += 2;
    } else if (low.ch !== null) written.push(low.ch);
  }
  const holds = RegExp(`[${body}]`);
  return written.some((ch) => isCapital(ch) && !holds.test(ch.toLowerCase()));
}

// The marks that open a quoted text of a statement in a pattern, with the mark that closes it: the quotes of the
// dialect, and in sqlite and tsql an escaped "[" that ends at "]". PAIR_MARK stands for the $$ of cql, or for the "]]"
// inside a name of tsql, which ends nothing (patternMarks).
const PAIR_MARK = '\uE000';
const PATTERN_QUOTES = {
  postgres: { "'": "'", '"': '"' },
  mysql: { "'": "'", '"': '"', '`': '`' },
  sqlite: { "'": "'", '"': '"', '`': '`', '[': ']' },
  cql: { "'": "'", '"': '"', [PAIR_MARK]: PAIR_MARK },
  tsql: { "'": "'", '"': '"', '[': ']' },
  oracle: { "'": "'", '"': '"' },
};

// A character class of a pattern.
const CLASS = /\[(?:\\.|[^\]\\])*\]/.source;
// The two characters of a pattern that are one mark in a dialect, among the parts that a pattern has.
const PATTERN_PAIRS = {
  cql: new RegExp(`(\\\\\\$\\\\\\$)|${CLASS}|\\\\.`, 'gs'),
  tsql: new RegExp(`(\\\\?\\]\\\\?\\])|${CLASS}|\\\\.`, 'gs'),
};

// The source of a pattern with one character, PAIR_MARK, for each mark of two characters of the dialect.
function patternMarks(source, dialect) {
  const pairs = PATTERN_PAIRS[dialect];
  return pairs === undefined ? source : source.replace(pairs, (part, pair) => (pair === undefined ? part : PAIR_MARK));
}

// Whether a regex rule's pattern writes a capital letter that only a quoted text can match: the reader makes every word
// outside quotes lower case, and a pattern is matched with the letter case it writes. A capital counts outside a quoted
// part that the pattern writes (from a quote mark of the dialect to the next one; "|" ends it), outside a group that
// turns on the flag i, such as "(?i:", and outside a negated class "[^...]"; a class counts when it holds a capital and
// not its small letter. An escape that stands for a class or a place, such as \S, \W, \D or \B, is no letter.
export function patternCapitals(pattern, dialect) {
  const source = patternMarks(pattern, dialect);
  const named = /\(\?<[^=!]/.test(source);
  const quotes = PATTERN_QUOTES[dialect];
  const folded = [false];
  let quote = null;
  // A character the pattern matches as written: it opens or closes a quoted part, or it is a capital that counts.
  const literal = (ch) => {
    if (quote === null && Object.hasOwn(quotes, ch)) {
      quote = quotes[ch];
      return false;
    }
    if (quote !== null) {
      if (ch === quote) quote = null;
      return false;
    }
    return isCapital(ch) && folded.at(-1) === false;
  };
  let i = 0;
  while (i < source.length) {
    const ch = source[i];
    let found = false;
    if (ch === '\\') {
      const escape = escapeAt(source, i, false, named);
      found = escape.ch !== null && literal(escape.ch);
      i = escape.end;
    } else if (ch === '[') {
      const close = classEnd(source, i);
      const body = source.slice(i + 1, close);
      found = quote === null && folded.at(-1) === false && !body.startsWith('^') && classCapitals(body, named);
      i = close + 1;
    } else if (ch === '(') {
      const flags = /^\(\?([a-z]*)(?:-([a-z]*))?:/.exec(source.slice(i));
      const name = /^\(\?<([A-Za-z_$][\w$]*)>/.exec(source.slice(i));
      let fold = folded.at(-1);
      if (flags !== null && flags[1].includes('i')) fold = true;
      else if (flags !== null && (flags[2] ?? '').includes('i')) fold = false;
      folded.push(fold);
      i += flags?.[0].length ?? name?.[0].length ?? 1;
    } else {
      if (ch === ')') folded.pop();
      if (ch === '|') quote = null;
      found = !'^$.*+?(){}|'.includes(ch) && literal(ch);
      i += 1;
    }
    if (found) return true;
  }
  return false;
}

// A quoted part that a pattern writes, with the mark that opens it and the one that closes it, each escaped or not; "|"
// ends it. An open "[" is always escaped, or it opens a class.
const quotedPart = ([open, close]) => `\\\\${open === '[' ? '' : '?'}\\${open}(?:${CLASS}|\\\\(?!\\${close}).|[^\\${close}|\\\\])*(?:\\\\?\\${close})?`;
// The parts of a pattern for patternNumberName, for each dialect: a quoted part; a letter, a class or an escape that
// may stand for a letter or a quote, with the characters right after it; any other escape; a count; and, as a group, a
// run that starts with a digit, without a last character that may be left out.
const NUMBER_NAME_PARTS = Object.fromEntries(Object.entries(PATTERN_QUOTES).map(([dialect, quotes]) => [dialect, new RegExp([
  ...Object.entries(quotes).map(quotedPart),
  ...(dialect === 'cql' ? [`${UUID}(?![0-9a-z_])`] : []),
  `(?:${CLASS}|\\\\[^\\Wbfnrstv]|[A-Za-z_])(?:[\\w*+?)]|\\{[0-9,]*\\})*`,
  '\\\\.',
  '\\{[0-9,]*\\}',
  '([0-9]\\w*)(?![?*{])',
].join('|'), 'gs')]));

// Whether a regex rule's pattern writes a name that the reader takes only in quotes, as its number touches a word
// (touchedNumber): digits and then letters as plain characters, outside a quoted part that the pattern writes. With a
// letter, a digit, a class or an escape such as \S right before them, they are the rest of a longer name, or a quote
// may stand there. A "." is no such sign, so regex(.*2fa_codes.*) counts, though it matches the quoted name too.
export function patternNumberName(source, dialect) {
  return [...patternMarks(source, dialect).matchAll(NUMBER_NAME_PARTS[dialect])]
    .some(([, run]) => run !== undefined && touchedNumber(run, 0, dialect) !== undefined);
}

// The name a word stands for: a quoted name without its quotes, a doubled quote made single, lower case. A tsql name in
// square brackets has "]]" for "]"; a sqlite one has no escape and never holds it. A lone "[" is a mark, not a name.
export function plainName(word) {
  if (word[0] === '[' && word.length > 1) return word.slice(1, -1).replaceAll(']]', ']').toLowerCase();
  if (!NAME_QUOTES.includes(word[0])) return word;
  return word.slice(1, -1).replaceAll(word[0] + word[0], word[0]).toLowerCase();
}

// Whether the word at i is a name because it comes after "@" or ".", a variable, a host or a column, and no keyword.
const nameAfterMark = (words, i) => words[i - 1] === '@' || words[i - 1] === '.';

// The users of a DEFINER that may have an empty pair of brackets: CURRENT_USER(), and CURRENT_ROLE() of MariaDB.
const DEFINER_CALLS = ['current_user', 'current_role'];
// Whether the "(" at i opens that pair: DEFINER = CURRENT_USER ( ).
const definerBracket = (words, i) => words[i - 3] === 'definer' && words[i - 2] === '=' && DEFINER_CALLS.includes(words[i - 1]) && words[i + 1] === ')';

// The words of a create, alter or drop up to the first "(" or "as": where the kind of object is named. The user of a
// DEFINER comes before the kind, so its empty brackets (definerBracket) and a host named as (user@as) end nothing.
export function headWords(words) {
  const end = words.findIndex((word, i) => (word === '(' && !definerBracket(words, i)) || (word === 'as' && !nameAfterMark(words, i)));
  return end === -1 ? words : words.slice(0, end);
}

// The indexes [0, i] of each word i of words for which fn(word) is true: the first word, a verb, and that word.
export function withFirst(words, fn) {
  return words.flatMap((word, i) => (fn(word) ? [[0, i]] : []));
}

// How a statement after FOR begins: with a keyword, which is letters alone, or with "(", a SELECT in brackets. None of
// MariaDB begins otherwise, a BEGIN NOT ATOMIC, an IF or a loop neither (directly_executable_statement of its grammar).
const STATEMENT_HEAD = /^(?:[a-z]+|\()$/;

// SET STATEMENT name = value [, ...] FOR statement, of MariaDB and Percona Server, runs the statement after FOR with
// the settings before it. The index of the first word of that statement; -1 when the words are no SET STATEMENT; null
// when its FOR cannot be found for certain: a bracket comes before the first FOR (a value in brackets can hold a FOR
// of its own, as in FOR UPDATE or SUBSTRING(a FROM 1 FOR 2)), that FOR follows VALUE (NEXT VALUE FOR and PREVIOUS VALUE
// FOR name a sequence in a value), "@" or "." (a variable or a column of that name), or what follows it begins no
// statement (STATEMENT_HEAD): nothing, a "." (this for then starts a name, for.x), a sign, a number or a quoted text.
// Read in sql/sql_lex.cc and sql/sql_yacc.yy of MariaDB 10.6 and 11.4: the word for is a name only after "@" or ".", or
// right before a "." and a letter, and the two VALUE FOR are the only FOR of a value outside brackets.
export function heldStart(words) {
  if (words[0] !== 'set' || words[1] !== 'statement') return -1;
  const at = words.indexOf('for');
  if (at === -1 || words[at - 1] === 'value' || nameAfterMark(words, at) || !STATEMENT_HEAD.test(words[at + 1] ?? '')) return null;
  return words.slice(0, at).some((word) => word === '(' || word === ')') ? null : at + 1;
}

// The indexes [i, i + 1] of each word of firsts that a word of seconds directly follows.
export function pairsAt(words, firsts, seconds) {
  return words.flatMap((word, i) => (firsts.includes(word) && seconds.includes(words[i + 1]) ? [[i, i + 1]] : []));
}

const ROW_WORDS = ['row', 'rows'];
// The words that begin a statement of T-SQL which is not a plain read, or that run or open something inside one.
export const TSQL_STATEMENT_WORDS = [
  'insert', 'update', 'delete', 'merge', 'into', 'exec', 'execute', 'drop', 'create', 'alter', 'truncate', 'use', 'set', 'declare', 'begin', 'commit',
  'rollback', 'save', 'shutdown', 'kill', 'dbcc', 'backup', 'restore', 'deny', 'grant', 'revoke', 'waitfor', 'enable', 'disable', 'throw', 'raiserror',
  'print', 'if', 'while', 'goto', 'return', 'open', 'close', 'fetch', 'bulk', 'reconfigure', 'checkpoint', 'openrowset', 'openquery', 'opendatasource',
  'writetext', 'updatetext', 'send', 'receive', 'setuser', 'dump', 'load', 'add', 'revert', 'deallocate', 'disk',
];
// The statements of T-SQL that only their first two words show: END also closes a CASE, and GET, MOVE and RENAME are
// plain names. {call p} is the call of a procedure as ODBC writes it, beside the {fn ...} of an expression.
export const TSQL_STATEMENT_PAIRS = [
  ['end', 'conversation'], ['get', 'conversation'], ['move', 'conversation'], ['rename', 'object'], ['rename', 'database'], ['{', 'call'],
];

// Whether the FETCH at i is that of a page, OFFSET n ROWS FETCH NEXT m ROWS ONLY, and no statement: it stands right after
// ROW or ROWS, NEXT or FIRST and one word or one pair of brackets follow, and then ROW or ROWS and ONLY. The FETCH of a
// cursor has no ONLY at that place.
function pageFetch(words, i, closes) {
  if (!ROW_WORDS.includes(words[i - 1]) || !['next', 'first'].includes(words[i + 1])) return false;
  const end = (words[i + 2] === '(' ? closes[i + 2] : i + 2) + 1;
  return ROW_WORDS.includes(words[end]) && words[end + 1] === 'only';
}

// The indexes of the words of a tsql statement that may begin a statement, a list [i] for each, at any place outside
// quotes, as T-SQL needs no ";" between two statements; [i, i + 1] for each of TSQL_STATEMENT_PAIRS; and [i, i + 1, i + 2] for each NEXT VALUE FOR, which moves a
// sequence inside a SELECT. A word that is only a part of its statement (the SET of UPDATE) or a column counts too, also
// after a ".": in "select 1. kill 5" the "." belongs to the number. Only the FETCH of a page (pageFetch) does not.
export function tsqlStatementsAt(words) {
  const closes = closesOf(words);
  return words.flatMap((word, i) => {
    if (word === 'next' && words[i + 1] === 'value' && words[i + 2] === 'for') return [[i, i + 1, i + 2]];
    if (TSQL_STATEMENT_PAIRS.some(([first, second]) => word === first && words[i + 1] === second)) return [[i, i + 1]];
    return TSQL_STATEMENT_WORDS.includes(word) && !(word === 'fetch' && pageFetch(words, i, closes)) ? [[i]] : [];
  });
}

// The first word of a statement that is no "(", or undefined: the SELECT of (select 1) union (select 2).
export function firstInBrackets(words) {
  return words.find((word) => word !== '(');
}

// The indexes [i, i + 1] of each FOR UPDATE of an oracle statement, which locks the rows that it reads.
export function forUpdateAt(words) {
  return pairsAt(words, ['for'], ['update']);
}

// The index [i] of each NEXTVAL of an oracle statement, which moves a sequence inside a SELECT: right after a ".", also
// in double quotes. CURRVAL only reads.
export function sequenceNextAt(words) {
  return words.flatMap((word, i) => (words[i - 1] === '.' && plainName(word) === 'nextval' ? [[i]] : []));
}

// The indexes [i, i + 1] of each WITH FUNCTION or WITH PROCEDURE of an oracle statement, PL/SQL code that the statement
// brings with it. At its start the reader refuses it (PLSQL_START); this finds it anywhere, as in a query in brackets.
export function inlineRoutineAt(words) {
  return pairsAt(words, ['with'], ['function', 'procedure']);
}

// Each function called (a word followed by "(") whose plain name, alone or after its schema and a dot, is one of names
// or starts with one of prefixes, in order: { name, at }, name with its schema when it has one, at the index of the
// name, and of the schema too when only the name with its schema is listed (cron.schedule by the prefix cron.).
// With columns, a listed name after a dot counts as a call without the "(" too, unless it is one of columns.
export function calledFunctions(words, names, prefixes, columns) {
  const listed = (name) => names.includes(name) || prefixes.some((prefix) => name.startsWith(prefix));
  const called = [];
  for (const [i, word] of words.entries()) {
    if (words[i + 1] === '(') {
      const name = plainName(word);
      const schema = words[i - 1] === '.' ? words[i - 2] : undefined;
      const qualified = schema === undefined ? name : `${plainName(schema)}.${name}`;
      if (listed(name)) called.push({ name: qualified, at: [i] });
      else if (listed(qualified)) called.push({ name: qualified, at: [i - 2, i] });
    } else if (columns !== undefined && words[i - 1] === '.') {
      const name = plainName(word);
      if (listed(name) && !columns.includes(name)) called.push({ name, at: [i] });
    }
  }
  return called;
}

// The first function of calledFunctions with its schema when it has one, or undefined.
export function calledFunction(words, names, prefixes) {
  return calledFunctions(words, names, prefixes)[0]?.name;
}
