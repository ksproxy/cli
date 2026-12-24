import test from 'node:test';
import assert from 'node:assert/strict';
import { AllowError } from '../src/allowlist.js';
import {
  CAPITALS_WARNING, CQLSH_LINE_WORDS, NUMBER_NAME_WARNING, SQLCMD_COMMANDS, matchStatementRule, namedStatementWords, patternCapitals, patternNumberName, plainName,
  TSQL_STATEMENT_WORDS, readStatement, splitRule, sqlBlockRuleWarnings, sqlRuleWarnings, tsqlStatementsAt, valueLength, wordStarts,
} from '../src/kinds/engines/sql.js';
import { CQL } from './fixtures/sql-cql.js';
import { TSQL } from './fixtures/sql-tsql.js';

// The dialects cql, tsql and oracle of the SQL reader, which no kind uses yet.

const ID = '123e4567-e89b-12d3-a456-426655440000';
const FIXTURES = { cql: CQL, tsql: TSQL };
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
  test(`${dialect}: the 200 texts of the fixture give the words or the refusal written there`, () => {
    const texts = FIXTURES[dialect];
    assert.equal(texts.length, 200);
    assert.equal(new Set(texts.map(([text]) => text)).size, 200, 'no text twice');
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

test('cql: a statement that starts with a word of cqlsh is one line, as cqlsh ends such a command at the line break', () => {
  assert.deepEqual(CQLSH_LINE_WORDS, [
    'help', '?', 'consistency', 'serial', 'describe', 'desc', 'show', 'source', 'capture', 'login', 'debug', 'tracing', 'expand', 'paging', 'exit',
    'quit', 'clear', 'cls', 'history',
  ]);
  for (const word of CQLSH_LINE_WORDS) {
    assert.deepEqual(readStatement(`${word.toUpperCase()} x;`, 'cql'), [word, 'x']);
    const refusal = refusalOf(`${word} x\ndrop table t`, 'cql');
    assert.equal(refusal.short, 'client command line');
    assert.equal(refusal.message, `a statement that starts with a word of cqlsh ("${word}") is one line: write it without a line break`);
    assert.deepEqual(readStatement(`select 1\n${word}`, 'cql'), ['select', '1', word], 'on a later line it is a word of the statement');
  }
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
    'writetext', 'updatetext', 'send', 'receive', 'setuser', 'dump', 'load',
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

test('tsql: the other marks of a line end, and a character beyond ASCII outside quotes, which sqlcmd may read as a letter', () => {
  for (const ch of ['\u2028', '\u2029']) assert.deepEqual(refusalOf(`select 'a${ch}b'`, 'tsql'), { short: 'line break', message: 'a tsql statement is one line: write it without a line break', at: 9 });
  for (const ch of ['\u000b', '\u000c', '\u0085']) assert.equal(refusalOf(`select 'a${ch}b'`, 'tsql').short, 'control character');
  // Go folds the letter case of all letters: U+017F is an s, and U+212A a k.
  for (const text of ['\ufeffselect 1', 're\u017fet', '\u212aill 5', 'select 1\u2028', '\u3000select 1']) assert.equal(refusalOf(text, 'tsql').short, 'character not allowed', text);
  assert.deepEqual(readStatement("select 'a\u2028b'", 'cql'), ['select', "'a\u2028b'"], 'no line end for cqlsh');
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
