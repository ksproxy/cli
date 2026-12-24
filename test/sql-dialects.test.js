import test from 'node:test';
import assert from 'node:assert/strict';
import { AllowError } from '../src/allowlist.js';
import {
  CAPITALS_WARNING, CQLSH_LINE_WORDS, NUMBER_NAME_WARNING, matchStatementRule, namedStatementWords, patternCapitals, patternNumberName, plainName,
  readStatement, splitRule, sqlBlockRuleWarnings, sqlRuleWarnings, valueLength, wordStarts,
} from '../src/kinds/engines/sql.js';
import { CQL } from './fixtures/sql-cql.js';

// The dialects cql, tsql and oracle of the SQL reader, which no kind uses yet.

const ID = '123e4567-e89b-12d3-a456-426655440000';
const FIXTURES = { cql: CQL };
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
  assert.deepEqual(refusalOf("select 'a\\b'", 'cql'), {
    short: 'backslash', message: 'a backslash inside a quoted text is not allowed: cassandra reads it as a plain character, but postgres and mysql read it as an escape, so a rule could not tell which is meant', at: 7,
  });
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
