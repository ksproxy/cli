import test from 'node:test';
import assert from 'node:assert/strict';
import { AllowError } from '../src/rules/allowlist.js';
import {
  CAPITALS_WARNING, CQLSH_LINE_WORDS, NUMBER_NAME_WARNING, ORACLE_LINE_BYTES, ORACLE_SERVER_STARTS, SQLCMD_COMMANDS, forUpdateAt, inlineRoutineAt, matchStatementRule, namedStatementWords, patternCapitals, patternNumberName, plainName,
  TSQL_STATEMENT_PAIRS, TSQL_STATEMENT_WORDS, firstInBrackets, readStatement, sequenceNextAt, splitRule, sqlBlockRuleWarnings, sqlRuleWarnings, tsqlStatementsAt, valueLength, wordStarts,
} from '../src/kinds/engines/sql.js';
import { CQL } from './fixtures/sql-cql.js';
import { ORACLE } from './fixtures/sql-oracle.js';
import { TSQL } from './fixtures/sql-tsql.js';

// The dialects cql, tsql and oracle of the SQL reader, by the reader alone.

const ID = '123e4567-e89b-12d3-a456-426655440000';
const FIXTURES = { cql: CQL, tsql: TSQL, oracle: ORACLE };
const DIALECTS = Object.keys(FIXTURES);

// The refusal of a text, { short, message, at }, or undefined when the reader takes it.
function refusalOf(text, dialect, read = readStatement) {
  try {
    read(text, dialect);
    return undefined;
  } catch (err) {
    assert.ok(err instanceof AllowError, `${dialect} ${JSON.stringify(text)}: ${err.stack}`);
    return { short: err.short, message: err.message, at: err.at };
  }
}
const allows = (dialect, rule, text) => matchStatementRule(readStatement(text, dialect), rule, dialect);

for (const dialect of DIALECTS) {
  test(`${dialect}: the texts of the fixture, 200 or more, give the words or the refusal written there`, () => {
    const texts = FIXTURES[dialect];
    assert.ok(texts.length >= 200);
    assert.equal(new Set(texts.map(([text]) => text)).size, texts.length, 'no text twice');
    for (const [text, wanted] of texts) {
      const label = `${dialect} ${JSON.stringify(text)}`;
      if (wanted.refused !== undefined) {
        assert.equal(refusalOf(text, dialect)?.short, wanted.refused, label);
        continue;
      }
      assert.equal(refusalOf(text, dialect), undefined, label);
      const words = typeof wanted === 'string' ? wanted.split(' ') : wanted;
      assert.deepEqual(readStatement(text, dialect), words, label);
      // Each word stands in the text where wordStarts says, in the letter case that the text has.
      const starts = wordStarts(text, dialect);
      words.forEach((word, i) => assert.equal(text.slice(starts[i], starts[i] + word.length).toLowerCase(), word.toLowerCase(), label));
    }
  });
}

test('the new dialects never throw anything but AllowError, and their words hold every character of the text but blanks', () => {
  let seed = 20261224;
  const random = () => {
    seed = (seed * 48271) % 2147483647;
    return seed / 2147483647;
  };
  const alphabet = [..."abcxnqSELECT_0189 \t\n\r'\"`\\$-/*#;().,=<>+%!|&^~:[]{}?@", '\u0000', '\u00e9', '\u00a0'];
  const pieces = ['select', 'from', ' ', "'", '"', '--', '//', '/*', '$$', "N'", "q'[", '$(', '&&', '@@', '...', '\\*', ';', "''", '""', ']]', '0x', '1e', '-\n', ID];
  const pick = (list) => list[Math.floor(random() * list.length)];
  for (let n = 0; n < 6000; n += 1) {
    const text = Array.from({ length: Math.floor(random() * 30) }, () => pick(random() < 0.3 ? pieces : alphabet)).join('');
    for (const dialect of DIALECTS) {
      refusalOf(text, dialect, splitRule);
      if (refusalOf(text, dialect) !== undefined) continue;
      const bare = (part) => part.replace(/[ \t\r\n]/g, '').toLowerCase();
      assert.equal(bare(readStatement(text, dialect).join('')), bare(text.replace(/;[ \t\r\n]*$/, '')), `${dialect} ${JSON.stringify(text)}`);
    }
  }
});

test('cql: the texts of its refusals, with their place', () => {
  assert.deepEqual(refusalOf('select 1 // x', 'cql'), { short: 'comment', message: 'a comment is not allowed in a cql statement', at: 9 });
  assert.deepEqual(refusalOf('select $$a', 'cql'), { short: 'unterminated quote', message: 'the quote $$ is not closed', at: 7 });
  assert.equal(refusalOf('select a$$b$$', 'cql').message, 'a prefixed string (a$$...) is not allowed: write a plain quoted string');
  assert.deepEqual(refusalOf('select a from 2fa', 'cql'), {
    short: 'number touches a word', message: 'a number that touches a word is not allowed (2fa): write a space after the number, or, when it is a name, quote it with "..."', at: 14,
  });
  assert.equal(refusalOf(`select ${ID}and`, 'cql').message, 'a number that touches a word is not allowed (d3-a456-426655440000and): write a space after the number, or, when it is a name, quote it with "..."');
  assert.deepEqual(refusalOf(`select -${ID}`, 'cql'), {
    short: 'sign touches a uuid', message: 'a "-" right before a uuid is not allowed: the server may read the sign and the first digits as one number; write a space between them', at: 8,
  });
});

test('cql, tsql and oracle: a statement is one line, inside a quoted text too', () => {
  const ARTICLE = { cql: 'a cql', tsql: 'a tsql', oracle: 'an oracle' };
  for (const dialect of DIALECTS) {
    for (const ch of ['\n', '\r', '\u2028', '\u2029']) {
      assert.deepEqual(refusalOf(`select 'a${ch}b'`, dialect), { short: 'line break', message: `${ARTICLE[dialect]} statement is one line: write it without a line break`, at: 9 });
    }
    for (const text of ['select 1\n', '\nselect 1', 'select\r\n1', 'select 1;\n']) assert.equal(refusalOf(text, dialect).short, 'line break');
    for (const ch of ['\u000b', '\u000c', '\u0085']) assert.equal(refusalOf(`select 'a${ch}b'`, dialect).short, 'control character');
    for (const text of ['\ufeffselect 1', 're\u017fet', 'select 1\u2028', '\u3000select 1']) assert.equal(refusalOf(text, dialect).short, 'character not allowed', text);
  }
});

test('cql: CQLSH_LINE_WORDS holds the words that cqlsh takes as its own command, and the reader gives them as words', () => {
  assert.deepEqual(CQLSH_LINE_WORDS, [
    'help', '?', 'consistency', 'serial', 'describe', 'desc', 'show', 'source', 'capture', 'login', 'debug', 'tracing', 'expand', 'paging', 'exit',
    'quit', 'clear', 'cls', 'history',
  ]);
  for (const word of CQLSH_LINE_WORDS) assert.deepEqual(readStatement(`${word.toUpperCase()} x;`, 'cql'), [word, 'x']);
});

test('cql: a * takes one text, number, blob or uuid, never a name', () => {
  const byId = (value) => allows('cql', 'select \\* from t where id = *', `select * from t where id = ${value}`);
  for (const value of ['5', '-1.5', "'a b'", '$$a b$$', '$$$$', '0x00ff', '0x', ID, ID.toUpperCase()]) assert.equal(byId(value), true, value);
  for (const value of ['a', '"a"', 'null', '1e5', '1h', '? ', '[1]', '(1)', `- ${ID}`]) assert.equal(byId(value), false, value);
  assert.equal(valueLength(['0x00ff'], 0), 0, 'a blob without quotes is a value only in cql');
  assert.equal(valueLength(['0x00ff'], 0, 'cql'), 1);
  // Named words, and a rule that writes such a value.
  assert.deepEqual(namedStatementWords(readStatement('select a from t where b = 0x01', 'cql'), 'select a from t where b = *', 'cql').at(-1), false);
  assert.equal(allows('cql', `select a from t where id = ${ID}`, `select a from t where id = ${ID.toUpperCase()}`), true);
  assert.equal(allows('cql', 'select $$A$$ ...', 'select $$a$$ from t'), false, 'a text keeps its letter case');
  assert.deepEqual(sqlRuleWarnings(['select * from *'], 'cql').length, 2);
  assert.equal(plainName('"My""Table"'), 'my"table');
});

test('cql: the warnings of a pattern know its quotes, $$ too, its uuids and its numbers', () => {
  for (const source of ["'Abc'", '"Abc"', '\\$\\$Abc\\$\\$', '\\$\\$a\\$Abc\\$\\$', "\\$\\$a'\\$\\$ , 'Abc'"]) assert.equal(patternCapitals(source, 'cql'), false, source);
  for (const source of ['Abc', '\\$\\$a\\$\\$ Abc', '\\$Abc', '`Abc`', '\\\\\\$\\$a\\$\\$ B']) assert.equal(patternCapitals(source, 'cql'), true, source);
  for (const source of [ID, `id = ${ID}.*`, `(${ID}|x)`, '\\$\\$2fa\\$\\$', "'2fa'", '"2fa"', '1h30m', '0x00ff', '1e5', '[0-9a-f]+']) assert.equal(patternNumberName(source, 'cql'), false, source);
  for (const source of ['2fa', '2024_sales', '1hour', '\\$\\$a\\$\\$ 2fa', `${ID} 2fa`]) assert.equal(patternNumberName(source, 'cql'), true, source);
  assert.deepEqual(sqlBlockRuleWarnings(['regex(.*DROP.*)', 'regex(.* 2fa)'], 'cql'), [`block[0]: ${CAPITALS_WARNING}`, `block[1]: ${NUMBER_NAME_WARNING}`]);
});

test('a backslash in a quoted text is a plain character in the new dialects, and refused outside one', () => {
  for (const dialect of DIALECTS) {
    for (const text of ["'DOMAIN\\user'", "'\\'", "'\\\\'", "'\\'''", '"a\\b"']) assert.deepEqual(readStatement(`select ${text}`, dialect), ['select', text], dialect);
    for (const text of ['select 1 \\', 'select a\\b', "select 'a' \\", '\\! id']) {
      assert.equal(refusalOf(text, dialect).message, 'a backslash is not allowed outside a quoted string: the database client reads it as its own command');
    }
    // A rule writes it as the statement has it.
    assert.equal(allows(dialect, "select 'a\\*b' , *", "select 'a\\*b', 1"), true);
  }
  assert.equal(refusalOf("select 'a\\b'", 'sqlite').short, 'backslash', 'sqlite as before');
});

test('tsql: the texts of its refusals, with their place', () => {
  assert.deepEqual(refusalOf('select 1 /* a', 'tsql'), { short: 'comment', message: 'a comment is not allowed in a tsql statement', at: 9 });
  assert.deepEqual(refusalOf('select 1\n, 2', 'tsql'), { short: 'line break', message: 'a tsql statement is one line: write it without a line break', at: 8 });
  // T-SQL joins two lines at a backslash: no statement of more than one line passes, so none is joined.
  assert.equal(refusalOf("select 'a\\\nb'", 'tsql').short, 'line break');
  assert.deepEqual(refusalOf('select 1@x', 'tsql'), {
    short: 'number touches a word', message: 'a number that touches a word is not allowed (1@x): write a space after the number, or, when it is a name, quote it with [...] or "..."', at: 7,
  });
  assert.equal(refusalOf('select [a', 'tsql').message, 'the quote [ is not closed');
  assert.equal(refusalOf('select a[b]', 'tsql').message, 'a prefixed string (a[...) is not allowed: write a plain quoted string');
});

test("tsql: a * takes one text, N'...' too, or one number, never a name or a variable", () => {
  const byId = (value) => allows('tsql', 'select \\* from t where id = *', `select * from t where id = ${value}`);
  for (const value of ['5', '-1.5', "'a b'", "N'a b'", "n''"]) assert.equal(byId(value), true, value);
  for (const value of ['a', '[a]', '"a"', '@a', '@@version', '$5', '0x01', '$(a)', "N'a' 'b'"]) assert.equal(byId(value), false, value);
  assert.equal(allows('tsql', "select a from t where b = N'X'", "select a from t where b = n'X'"), true);
  assert.equal(allows('tsql', "select a from t where b = N'X'", "select a from t where b = 'X'"), false);
  assert.equal(allows('tsql', 'select a from t where b = $ ( name )', 'select a from t where b = $(NAME)'), true, 'a rule sees a variable of sqlcmd');
  assert.equal(plainName('[My]]Table]'), 'my]table');
  assert.equal(plainName('[]'), '');
});

test('tsql: the warnings of a pattern know its quotes, ]] in a name too, and its numbers', () => {
  for (const source of ["'Abc'", "n'Abc'", '"Abc"', '\\[Abc\\]', '\\[Abc]', '\\[a\\]\\]Bc\\]', '\\[a]]Bc]', "\\[a'\\] , 'Abc'"]) assert.equal(patternCapitals(source, 'tsql'), false, source);
  for (const source of ['Abc', "N'abc'", '\\[a\\] Abc', '\\[a\\]\\]b\\] Abc', '`Abc`', '\\\\] A', '[\\]]] A']) assert.equal(patternCapitals(source, 'tsql'), true, source);
  for (const source of ['\\[2fa\\]', '\\[a\\]\\]2fa\\]', "'2fa'", '"2fa"', '0x00ff', '1e5', '2024']) assert.equal(patternNumberName(source, 'tsql'), false, source);
  for (const source of ['2fa', '2024_sales', '1h', '\\[a\\] 2fa']) assert.equal(patternNumberName(source, 'tsql'), true, source);
});

test('tsqlStatementsAt: every word that begins a statement, at any place outside quotes, as T-SQL needs no ; before it', () => {
  assert.deepEqual(TSQL_STATEMENT_WORDS, [
    'insert', 'update', 'delete', 'merge', 'into', 'exec', 'execute', 'drop', 'create', 'alter', 'truncate', 'use', 'set', 'declare', 'begin', 'commit',
    'rollback', 'save', 'shutdown', 'kill', 'dbcc', 'backup', 'restore', 'deny', 'grant', 'revoke', 'waitfor', 'enable', 'disable', 'throw', 'raiserror',
    'print', 'if', 'while', 'goto', 'return', 'open', 'close', 'fetch', 'bulk', 'reconfigure', 'checkpoint', 'openrowset', 'openquery', 'opendatasource',
    'writetext', 'updatetext', 'send', 'receive', 'setuser', 'dump', 'load', 'add', 'revert', 'deallocate', 'disk',
  ]);
  const at = (text) => tsqlStatementsAt(readStatement(text, 'tsql'));
  for (const word of TSQL_STATEMENT_WORDS) {
    assert.deepEqual(at(`select 1 ${word.toUpperCase()} x`), [[2]], word);
    assert.deepEqual(at(`${word} x`), [[0]], word);
    assert.deepEqual(at(`select '${word}', N' ${word} ', "${word}", [${word}], @${word}, #${word}, ${word}_1 from t`), [], word);
  }
  assert.deepEqual(at('select a from t'), []);
  assert.deepEqual(at("select a from t exec xp_cmdshell 'dir'"), [[4]]);
  assert.deepEqual(at("select 'a'drop table t"), [[2]], 'a text needs no blank after it');
  assert.deepEqual(at('select [a]drop table t'), [[2]]);
  assert.deepEqual(at('select (1)delete t'), [[4]]);
  assert.deepEqual(at('update t set a = 1'), [[0], [2]], 'also a word that is a part of its statement');
  // After a "." too: "1." is a number, and the server reads the word after it as the next statement.
  assert.deepEqual(at('select 1. kill 5'), [[3]]);
  assert.deepEqual(at('select t.open from t'), [[3]]);
  assert.deepEqual(at('select 1 select 2'), [], 'a second select is one text with the first, which a rule sees whole');
});

test('cql: a batch that starts with BEGIN ends with APPLY BATCH, else cqlsh waits for the rest and runs nothing', () => {
  const message = 'a statement that starts with BEGIN must end with APPLY BATCH: cqlsh waits for the end of the batch and runs nothing';
  for (const text of ['begin batch', 'begin', 'BEGIN BATCH insert into t (a) values (1)', 'begin batch insert into t (a) values (1) apply', 'begin unlogged batch delete from t where a = 1;',
    'begin batch apply batch insert into t (a) values (1)', "begin batch insert into t (a) values ('apply batch')"]) {
    assert.deepEqual(refusalOf(text, 'cql'), { short: 'unfinished batch', message, at: undefined }, text);
  }
  for (const text of ['BEGIN BATCH insert into t (a) values (1) APPLY BATCH', 'begin unlogged batch delete from t where a = 1 apply batch;', 'select begin from t']) {
    assert.equal(refusalOf(text, 'cql'), undefined, text);
  }
  assert.doesNotThrow(() => splitRule('begin batch ...', 'cql'), 'a rule may leave the end to its last word');
  assert.equal(refusalOf('begin transaction', 'postgres'), undefined);
});

test('tsql: SQLCMD_COMMANDS holds the first words of each command of sqlcmd, as the reader gives them', () => {
  assert.deepEqual(SQLCMD_COMMANDS, [[':'], ['!', '!'], ['exit'], ['quit'], ['go'], ['reset'], ['ed'], ['on', 'error']]);
  const command = (text) => {
    const words = readStatement(text, 'tsql');
    return SQLCMD_COMMANDS.some((first) => first.every((word, i) => words[i] === word));
  };
  for (const text of [':r file', ' \t:connect db1', ':!!ls', '!!ls', 'EXIT', 'exit(select 7)', 'Quit;', 'GO 5', 'RESET', 'ed', 'on error exit']) assert.equal(command(text), true, text);
  for (const text of ['select 1', 'select 1 exit', 'exits', "select ':r'", '[go]', 'on x', '! a']) assert.equal(command(text), false, text);
});

test('oracle: the texts of its refusals, with their place', () => {
  assert.deepEqual(refusalOf('select 1 -- a', 'oracle'), { short: 'comment', message: 'a comment is not allowed in an oracle statement', at: 9 });
  assert.deepEqual(refusalOf('select $a from t', 'oracle'), { short: 'sign outside a name', message: '"$" is allowed only inside a name or a quoted text', at: 7 });
  assert.equal(refusalOf('#a', 'oracle').message, '"#" is allowed only inside a name or a quoted text');
  assert.deepEqual(refusalOf('select "a""b" from t', 'oracle'), {
    short: 'quote in name', message: 'a \'""\' inside a name in double quotes is not allowed: oracle has no escape for a double quote in a name', at: 7,
  });
  assert.equal(refusalOf("select q'[a]' from dual", 'oracle').message, "a prefixed string (q'...) is not allowed: write a plain quoted string");
  assert.equal(refusalOf('select 1$ from t', 'oracle').message, 'a number that touches a word is not allowed (1$): write a space after the number, or, when it is a name, quote it with "..."');
  assert.deepEqual(refusalOf('select 1 -', 'oracle'), {
    short: 'line continuation', message: 'an oracle statement may not end with "-": sqlplus reads such a line as one that goes on', at: undefined,
  });
});

test('oracle: a PL/SQL block is refused, as sqlplus runs one only after a line of its own with "/"', () => {
  const message = 'a PL/SQL block (BEGIN, DECLARE, CREATE of a procedure, function, type, trigger, package, library or Java source, WITH FUNCTION or WITH PROCEDURE) is not allowed: sqlplus runs one only after a line with "/", so nothing would run';
  const blocks = ['begin', 'BEGIN null', 'declare x number', 'with function f return number is', 'WITH PROCEDURE p is',
    'create java source named x as class x', 'create or replace java class x', 'create or replace and compile java source x', 'create or replace and resolve noforce java source x'];
  for (const kind of ['procedure', 'function', 'type', 'trigger', 'package', 'library']) {
    blocks.push(`create ${kind} x`, `CREATE OR REPLACE ${kind} x`, `create or replace editionable ${kind} x`, `create noneditionable ${kind} x`);
  }
  for (const text of blocks) assert.deepEqual(refusalOf(text, 'oracle'), { short: 'plsql block', message, at: undefined }, text);
  for (const text of ['create table type (a number)', 'create or replace view v as select 1 a from dual', 'create', 'create index package on t (a)', 'create table java (a number)', 'create synonym library for x', 'drop function f', 'alter trigger t disable',
    'with a as (select 1 b from dual) select b from a', 'with', 'select begin from t', 'call p(1)']) assert.equal(refusalOf(text, 'oracle'), undefined, text);
  assert.equal(refusalOf('create function f', 'postgres'), undefined);
});

test("oracle: a * takes one text, N'...' too, or one number, never a name", () => {
  const byId = (value) => allows('oracle', 'select \\* from t where id = *', `select * from t where id = ${value}`);
  for (const value of ['5', '-1.5', "'a b'", "N'a b'"]) assert.equal(byId(value), true, value);
  for (const value of ['a', '"a"', ':a', '&a', '1f', '1e5', 'v$a']) assert.equal(byId(value), false, value);
  assert.equal(allows('oracle', 'select a from t', 'select a from t@other'), false, 'a rule sees the link to another database');
  assert.equal(allows('oracle', 'select a from t @ other', 'select a from T@Other'), true);
});

test('oracle: the warnings of a pattern know its quotes and its numbers', () => {
  for (const source of ["'Abc'", '"Abc"', 'v\\$session']) assert.equal(patternCapitals(source, 'oracle'), false, source);
  for (const source of ['Abc', '\\[Abc\\]', 'V\\$session']) assert.equal(patternCapitals(source, 'oracle'), true, source);
  for (const source of ['"2fa"', '1f', '1.5d', '1e5', '2024']) assert.equal(patternNumberName(source, 'oracle'), false, source);
  for (const source of ['2fa', '2024_sales', '1h', '0xff']) assert.equal(patternNumberName(source, 'oracle'), true, source);
});

test('oracle: ORACLE_SERVER_STARTS and ORACLE_LINE_BYTES, which the kind needs for sqlplus', () => {
  assert.deepEqual(ORACLE_SERVER_STARTS, [
    ...['select', 'with', 'insert', 'update', 'delete', 'merge', 'create', 'alter', 'drop', 'truncate', 'grant', 'revoke', 'commit', 'rollback', 'savepoint'].map((word) => [word]),
    ['set', 'transaction'], ['set', 'role'], ['set', 'constraint'], ['set', 'constraints'],
    ...['explain', 'lock', 'comment', 'analyze', 'rename', 'audit', 'noaudit', 'associate', 'disassociate', 'flashback', 'purge', 'call', 'validate', '('].map((word) => [word]),
  ]);
  const server = (text) => {
    const words = readStatement(text, 'oracle');
    return ORACLE_SERVER_STARTS.some((first) => first.every((word, i) => words[i] === word));
  };
  for (const text of ['SELECT 1 from dual', '(select 1 from dual)', 'set role x', ' \tselect 1 from dual']) assert.equal(server(text), true, text);
  for (const text of ['host;', 'host(1)', 'ho!id', '@file', '!ls', 'set define on', 'selects', '"select"', '/', 'start x', 'spool x']) assert.equal(server(text), false, text);
  assert.equal(ORACLE_LINE_BYTES, 4000);
});

test('forUpdateAt and inlineRoutineAt: a lock of rows, and a function or procedure written after WITH, at any place outside quotes', () => {
  const words = (text) => readStatement(text, 'oracle');
  assert.deepEqual(forUpdateAt(words('select a from t for update')), [[4, 5]]);
  assert.deepEqual(forUpdateAt(words('select a from t FOR  UPDATE of a nowait')), [[4, 5]]);
  for (const text of ['select a from t', "select 'for update' from t", 'select "for" update from t', 'update t set a = 1', 'select a from t for updates']) assert.deepEqual(forUpdateAt(words(text)), [], text);
  assert.deepEqual(inlineRoutineAt(words('insert into t with function f return number is')), [[3, 4]]);
  assert.deepEqual(inlineRoutineAt(words('select a from (WITH procedure p is)')), [[4, 5]]);
  for (const text of ['with a as (select 1 b from dual) select b from a', 'select function from t', "select 'with function' from t", 'with "function" as (select 1 b from dual) select b from "function"']) {
    assert.deepEqual(inlineRoutineAt(words(text)), [], text);
  }
});

test('tsqlStatementsAt: the FETCH of a page is no statement, the FETCH of a cursor is one', () => {
  const at = (text) => tsqlStatementsAt(readStatement(text, 'tsql'));
  const page = 'select a from t order by a offset 10 rows';
  for (const text of [`${page} fetch next 5 rows only`, `${page} FETCH FIRST 1 ROW ONLY;`, 'select a from t order by a offset 1 row fetch next @n rows only', `${page} fetch next (select max(b) from u) rows only option (recompile)`,
    `select a from (${page} fetch next 5 rows only) x`, `${page} fetch next (@n) rows only`]) assert.deepEqual(at(text), [], text);
  const fetchOf = (text) => readStatement(text, 'tsql').lastIndexOf('fetch');
  for (const text of ['fetch next from c', 'fetch c', 'select 1 fetch next from c', `${page} fetch next from c`, `${page} fetch c`, `${page} fetch first from c into @a`, `${page} fetch prior from c`,
    `${page} fetch next`, `${page} fetch next c`, `${page} fetch next 5`, `${page} fetch next 5 rows`, `${page} fetch next 5 only`, `${page} fetch next @c into @a`, `${page} fetch next (1`, `${page} fetch next (1) rows`,
    'select a from t fetch next 5 rows only', 'select 1 as rows, 2 fetch next 5 rows only', `${page} [fetch] fetch next from c`]) assert.ok(at(text).some(([i]) => i === fetchOf(text)), text);
  // Only that FETCH is left out: a statement in its brackets or after it is found.
  assert.deepEqual(at(`${page} fetch next (exec p) rows only`).length, 1);
  assert.deepEqual(at(`${page} fetch next 5 rows only fetch next from c`).length, 1);
  assert.deepEqual(at(`${page} fetch next 5 rows only drop table t`).length, 1);
});

test('tsqlStatementsAt: NEXT VALUE FOR moves a sequence, at any place outside quotes', () => {
  const at = (text) => tsqlStatementsAt(readStatement(text, 'tsql'));
  assert.deepEqual(at('select next value for dbo.seq'), [[1, 2, 3]]);
  assert.deepEqual(at('SELECT a, NEXT  VALUE FOR [dbo].[seq] OVER (order by a) FROM t'), [[3, 4, 5]]);
  assert.deepEqual(at('select 1 where 1 < (select next value for seq) drop table t'), [[7, 8, 9], [12]], 'in the order of the text');
  for (const text of ["select 'next value for seq'", 'select [next value for seq] from t', 'select "next" value from t', 'select next, value from t', 'select next value from t', 'select [next] value for json path', 'select a next from t for json path']) {
    assert.deepEqual(at(text), [], text);
  }
});

test('firstInBrackets: the first word that is no open bracket, for a kind that lets only some first words read', () => {
  const first = (text, dialect = 'tsql') => firstInBrackets(readStatement(text, dialect));
  assert.equal(first('(select 1) union (select 2)'), 'select');
  assert.equal(first('((SELECT 1))'), 'select');
  assert.equal(first('select (1)'), 'select');
  assert.equal(first('(exec p)'), 'exec');
  assert.equal(first('([select] 1)'), '[select]');
  assert.equal(first('(('), undefined);
  assert.equal(first('(select 1 from dual)', 'oracle'), 'select');
  // What stands after the brackets is still found.
  assert.deepEqual(tsqlStatementsAt(readStatement('(select 1) drop table t', 'tsql')), [[4]]);
});

test('sequenceNextAt: each NEXTVAL of a sequence of oracle, right after a ".", also in double quotes', () => {
  const at = (text) => sequenceNextAt(readStatement(text, 'oracle'));
  assert.deepEqual(at('select seq.nextval from dual'), [[3]]);
  assert.deepEqual(at('SELECT shop.seq . NEXTVAL, "Seq"."NEXTVAL" from dual'), [[5], [9]]);
  assert.deepEqual(at('select seq.nextval@other from dual'), [[3]]);
  assert.deepEqual(at('select a from t where b = (select seq.nextval from dual)'), [[11]]);
  for (const text of ['select seq.currval from dual', 'select nextval from t', 'select a nextval from t', "select 'seq.nextval' from dual", 'select "seq.nextval" from t', 'select seq.nextvals from dual', 'select nextval.a from t']) {
    assert.deepEqual(at(text), [], text);
  }
});

test('tsqlStatementsAt: a statement that only two words show, as the first of them also stands in an expression or is a plain name', () => {
  assert.deepEqual(TSQL_STATEMENT_PAIRS, [
    ['end', 'conversation'], ['get', 'conversation'], ['move', 'conversation'], ['rename', 'object'], ['rename', 'database'], ['{', 'call'],
  ]);
  const at = (text) => tsqlStatementsAt(readStatement(text, 'tsql'));
  for (const [first, second] of TSQL_STATEMENT_PAIRS) {
    assert.deepEqual(at(`select 1 ${first.toUpperCase()}  ${second.toUpperCase()} x`), [[2, 3]], first);
    assert.deepEqual(at(`select '${first} ${second}', [${first} ${second}], "${first}" "${second}" from t`), [], first);
    assert.deepEqual(at(`select 1 ${first} [${second}]`), [], first);
  }
  assert.deepEqual(at("select 1 end conversation '6B29FC40-CA47-1067-B31D-00DD010662DA'"), [[2, 3]]);
  assert.deepEqual(at("select 1 add signature to p by certificate c"), [[2]]);
  // END closes a CASE, and the others are plain names.
  for (const text of ['select case when a = 1 then 2 else 3 end from t', 'select case a when 1 then 2 end as conversation from t', 'select get, move, rename from t', 'select {fn now()}', "select {d '2026-01-01'}", 'select conversation from t']) {
    assert.deepEqual(at(text), [], text);
  }
  // The one name that this costs: an alias conversation right after END, without AS or brackets.
  assert.deepEqual(at('select case a when 1 then 2 end conversation from t'), [[7, 8]]);
});
