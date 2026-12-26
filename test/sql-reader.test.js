import test from 'node:test';
import assert from 'node:assert/strict';
import { AllowError } from '../src/rules/allowlist.js';
import {
  LITERAL_STAR, MAX_STATEMENT_BYTES, MYSQL_CLIENT_WORDS, MODULE_HOLE_WARNING, NAME_HOLE_WARNING, REST, SQLITE_NAME_TEXT, SQLITE_RULE_NAME_WARNING, STAR_WARNING, WIDE_WARNING,
  calledFunction, calledFunctions, pairsAt,
  headWords, judgeFindings, moduleHole, namedStatementWords, nameHole, plainName, readStatement, splitRule, sqlRuleWarnings, starWarning,
} from '../src/kinds/engines/sql.js';
import mysql, { mysqlFindings } from '../src/kinds/mysql/index.js';
import { validateInventory } from '../src/inventory/inventory.js';

const pg = (text) => readStatement(text, 'postgres');
// Whether one rule matches the words of a statement.
const matchStatementRule = (words, rule, dialect) => namedStatementWords(words, rule, dialect) !== null;
const mysqlRefusal = (words) => judgeFindings(mysqlFindings(words), []).refusal;
const my = (text) => readStatement(text, 'mysql');

function refused(read, text, short, message) {
  assert.throws(() => read(text), (err) => {
    assert.ok(err instanceof AllowError, `${JSON.stringify(text)}: ${err}`);
    assert.equal(err.short, short, JSON.stringify(text));
    if (message !== undefined) assert.equal(err.message, message);
    return true;
  });
}

test('the words of a statement: lower-cased words, quoted words as written, each mark its own word', () => {
  const both = [
    ['SELECT * FROM Orders WHERE id = 5', ['select', '*', 'from', 'orders', 'where', 'id', '=', '5']],
    ["select 'it''s', 'A b' from t;", ['select', "'it''s'", ',', "'A b'", 'from', 't']],
    ['select a.b, 1.5, 1e3, .5 from s.t', ['select', 'a', '.', 'b', ',', '1', '.', '5', ',', '1e3', ',', '.', '5', 'from', 's', '.', 't']],
    ['select a<>b,a>=b,c::int,x||y,a%b,!x,~x,a^b,a&b,a|b,arr],?,@x,{},a/b,a+b,a-b', [
      'select', 'a', '<', '>', 'b', ',', 'a', '>', '=', 'b', ',', 'c', ':', ':', 'int', ',', 'x', '|', '|', 'y', ',', 'a', '%', 'b', ',',
      '!', 'x', ',', '~', 'x', ',', 'a', '^', 'b', ',', 'a', '&', 'b', ',', 'a', '|', 'b', ',', 'arr', ']', ',', '?', ',', '@', 'x',
      ',', '{', '}', ',', 'a', '/', 'b', ',', 'a', '+', 'b', ',', 'a', '-', 'b']],
    ['\t select\n1\r\n ;  ', ['select', '1']],
    ["select 'line\nbreak\ttab', 'héllo ünïcode'", ['select', "'line\nbreak\ttab'", ',', "'héllo ünïcode'"]],
    ['select count(*) from t group by 1 order by 2 desc limit 10', ['select', 'count', '(', '*', ')', 'from', 't', 'group', 'by', '1', 'order', 'by', '2', 'desc', 'limit', '10']],
    ["select 'a;b', '--', '/*', '$$', '#'", ['select', "'a;b'", ',', "'--'", ',', "'/*'", ',', "'$$'", ',', "'#'"]],
    ['select 1 - -1, a * b', ['select', '1', '-', '-', '1', ',', 'a', '*', 'b']],
  ];
  for (const [text, words] of both) {
    assert.deepEqual(pg(text), words, text);
    assert.deepEqual(my(text), words, text);
  }
  assert.deepEqual(pg('select "Name""x", "a_b" from "T"'), ['select', '"Name""x"', ',', '"a_b"', 'from', '"T"']);
  assert.deepEqual(pg('select 1 # 2'), ['select', '1', '#', '2']);
  assert.deepEqual(my('select "str ""x""", `Col``x` from t'), ['select', '"str ""x"""', ',', '`Col``x`', 'from', 't']);
  assert.deepEqual(my("select \"it's\""), ['select', "\"it's\""]);
  const exact = `select '${'x'.repeat(MAX_STATEMENT_BYTES - 9)}'`;
  assert.equal(Buffer.byteLength(exact), MAX_STATEMENT_BYTES);
  assert.equal(pg(exact).length, 2);
});

test('every refusal of the reader, with its short text, in both dialects', () => {
  for (const read of [pg, my]) {
    refused(read, 5, 'invalid statement', 'the statement must be a string');
    refused(read, undefined, 'invalid statement');
    refused(read, `select '${'x'.repeat(MAX_STATEMENT_BYTES)}'`, 'statement too long', `the statement is longer than ${MAX_STATEMENT_BYTES} bytes`);
    refused(read, `select '${'é'.repeat(8200)}'`, 'statement too long');
    for (const ch of ['\u0000', '\u0001', '\u0008', '\u000b', '\u000c', '\u000e', '\u001f', '\u007f', '\u0085', '\u009f']) {
      refused(read, `select '${ch}'`, 'control character', 'the statement contains a control character');
      refused(read, `select 1${ch}`, 'control character');
    }
    refused(read, '\\! id', 'backslash', 'a backslash is not allowed outside a quoted string: the database client reads it as its own command');
    refused(read, 'select 1 \\g', 'backslash');
    refused(read, 'select 1 \\*', 'backslash');
    refused(read, 'select 1 -- x', 'comment');
    refused(read, 'select 1--x', 'comment');
    refused(read, 'select /* x */ 1', 'comment');
    refused(read, 'select 2/*3', 'comment');
    refused(read, 'select $1', 'dollar sign', '"$" is not allowed outside a quoted string');
    refused(read, 'select a$', 'dollar sign');
    refused(read, "select 'abc", 'unterminated quote', "the quote ' is not closed");
    refused(read, "select 'abc''", 'unterminated quote');
    refused(read, 'select "abc', 'unterminated quote');
    for (const prefix of ['B', 'b', 'X', 'x', 'N', '_utf8', '1']) refused(read, `select ${prefix}'1'`, 'prefixed string');
    refused(read, 'select 1; select 2', 'more than one statement', 'only one statement is allowed: ";" may only end it');
    refused(read, 'select 1;;', 'more than one statement');
    refused(read, '; select 1', 'more than one statement');
    for (const text of ['', '   ', ';', ' \n ; ']) refused(read, text, 'empty statement', 'the statement is empty');
    refused(read, 'select é', 'character not allowed', 'character U+00E9 is not allowed outside a quoted text');
    refused(read, 'select a b', 'character not allowed');
    refused(read, 'select 1', 'character not allowed');
  }
  refused(pg, "select E'\\x41'", 'escape string', "an escape string (E'...') is not allowed: write a plain quoted string");
  refused(pg, "select e'a'", 'escape string');
  refused(pg, "select U&'d\\0061t'", 'prefixed string', "a unicode escape string (U&'...') is not allowed: write a plain quoted string");
  refused(pg, 'select u&"x"', 'prefixed string');
  refused(pg, 'select abc"x"', 'prefixed string', 'a prefixed string (abc"...) is not allowed: write a plain quoted string');
  assert.deepEqual(pg('select u & 1'), ['select', 'u', '&', '1']);
  assert.deepEqual(pg('select u&x'), ['select', 'u', '&', 'x']);
  refused(pg, 'select $$x$$', 'dollar quote', 'dollar-quoted text is not allowed: write a plain quoted string');
  refused(pg, 'select $tag$x$tag$', 'dollar quote');
  refused(pg, 'select `a`', 'character not allowed', 'character "`" is not allowed outside a quoted text');

  refused(my, "select 'a\\'b'", 'backslash', 'a backslash inside a quoted text is not allowed: mysql reads it as an escape');
  const pgBackslash = 'a backslash inside a quoted text is not allowed: postgres reads it as an escape when standard_conforming_strings is off';
  refused(pg, "select '\\''; delete from orders; -- '", 'backslash', pgBackslash);
  refused(pg, "select 'a\\b'", 'backslash', pgBackslash);
  refused(pg, 'select "a\\b"', 'backslash', pgBackslash);
  refused(my, 'select "a\\"', 'backslash');
  refused(my, 'select `a\\b`', 'backslash');
  refused(my, 'select 1 # c', 'comment', 'a comment is not allowed in a mysql statement');
  refused(my, 'select /*!50000 1*/', 'comment', 'a comment is not allowed; mysql runs the text of a /*! comment as SQL');
  refused(pg, 'select /*!50000 1*/', 'comment', 'a comment is not allowed in a postgres statement');
  refused(my, "select E'a'", 'prefixed string');
  refused(my, 'select $$x$$', 'dollar sign');
  refused(my, 'select `abc', 'unterminated quote', 'the quote ` is not closed');
  refused(my, 'select x`a`', 'prefixed string');
});

// MariaDB with MSSQL in its sql_mode reads [...] as one quoted name, with any character in it, so the reader would see
// other words than the server. From reading sql/sql_lex.cc of 10.6 and 11.4, not from a run. No statement of MySQL,
// MariaDB, TiDB or Vitess has a "[" outside quotes and comments (from reading their grammars).
test('mysql: an open square bracket outside quotes is refused, in a statement and in a rule; postgres and sqlite read it as before', () => {
  const message = '"[" is not allowed outside a quoted text: a MariaDB server with MSSQL in its sql_mode reads [...] as one quoted name; write a name in backticks';
  for (const text of ['set statement a=[x for y] for kill 5', "select 1 as [a '], sleep(9), 1 as [b ']", 'select [a] from t', 'select a[1] from t', 'select [', 'select * from t where a = 1 [', '[a]']) {
    refused(my, text, 'square bracket', message);
    for (const readOnly of [true, false]) {
      for (const rule of ['...', 'regex(.*)']) {
        const decision = mysql.decide({ allow: [rule], block: [], readOnly }, text);
        assert.deepEqual([decision.allowed, decision.short], [false, 'square bracket'], text);
      }
    }
  }
  // In quotes it is a character like any other, and a "]" alone opens nothing.
  for (const text of ["select json_extract(a, '$[0]') from t", "select a->>'$[*].b' from t", 'select "[1, 2]"', 'select `[a]` from t', "select vec_fromtext('[1,2]')", "select a regexp '^[a-z]+$' from t", 'select a ] 1']) {
    assert.ok(my(text).length > 1, text);
  }
  // A word rule with one is an inventory error that names the rule; a regex rule is a pattern, where it opens a class.
  const entry = { name: 'shop', host: 'db.internal', database: 'shop', user: 'agent_ro', passwordEnv: 'SHOP_DB_PASSWORD' };
  const inventory = (extra) => validateInventory({ mysql: [{ ...entry, allow: ['select 1'], ...extra }] });
  assert.throws(() => inventory({ allow: ['select 1', 'select \\* from [orders] where id = *'] }), { message: `mysql "shop": allow[1]: ${message}` });
  assert.throws(() => inventory({ block: ['select \\* from [orders] ...'] }), { message: `mysql "shop": block[0]: ${message}` });
  assert.doesNotThrow(() => inventory({ allow: ["select json_extract(a, '$[0]') from t", 'regex(select [a-z]+ from orders)'] }));
  // An array of postgres and a name of sqlite.
  assert.deepEqual(pg("select arr[1], array[1, 2], '{}'::int[] from t").slice(0, 12), ['select', 'arr', '[', '1', ']', ',', 'array', '[', '1', ',', '2', ']']);
  assert.deepEqual(splitRule('select arr[*] from t', 'postgres'), ['select', 'arr', '[', '*', ']', 'from', 't']);
  assert.deepEqual(readStatement('select [a b] from [t]', 'sqlite'), ['select', '[a b]', 'from', '[t]']);
  assert.deepEqual(splitRule('select [a b] from [t] where id = *', 'sqlite').slice(0, 4), ['select', '[a b]', 'from', '[t]']);
});

test('the words of the mysql client at the start of a statement are left to the fixed list of the mysql kind, in any case', () => {
  const words = [
    'system', 'source', 'delimiter', 'tee', 'notee', 'pager', 'nopager', 'edit', 'use', 'connect', 'charset', 'warnings',
    'nowarning', 'prompt', 'rehash', 'status', 'help', 'quit', 'exit', 'go', 'ego', 'print', 'resetconnection',
    'query_attributes', 'ssl_session_data_print', 'clear', 'costs', 'sandbox',
  ];
  const client = (text) => mysqlRefusal(my(text));
  for (const word of words) {
    assert.deepEqual(client(`${word.toUpperCase()} x`), { reason: `"${word}" is a command of the mysql client, not SQL`, short: 'client command' });
    assert.equal(client(`  ${word};`).short, 'client command');
    // A client command is one line: with a line break the reader refuses it, on any line and for every rule.
    // A statement that starts with a client word is one line: with a line break the reader refuses it, for every rule.
    refused(my, `\n  ${word};`, 'client command line', `a statement that starts with a word of the mysql client ("${word}") is one line: write it without a line break`);
    refused(my, `${word.toUpperCase()} x\r`, 'client command line');
    // On a later line of another statement it is a word of that statement, as before. Only delimiter needs a space before
    // it there: see the next test.
    assert.deepEqual(my(`select 1\n${word === 'delimiter' ? ' ' : ''}${word} x`).slice(0, 2), ['select', '1']);
  }
  assert.deepEqual(MYSQL_CLIENT_WORDS, [...words, '?']);
  assert.equal(client('? contents').short, 'client command');
  assert.equal(client('select system from t'), null);
  assert.deepEqual(my('select system from t'), ['select', 'system', 'from', 't']);
  assert.deepEqual(pg('status'), ['status'], 'postgres has no such client words');
});

test('a line of a mysql statement may not start with delimiter, which the mysql client reads in its own way', () => {
  const reason = 'a line of a mysql statement may not start with "delimiter": the mysql client reads such a line in its own way; write a space before it';
  const lines = [
    'select 1\ndelimiter , 2', 'select 1\nDeLiMiTeR , 2\n, 3', 'select 1\r\ndelimiter , 2\r\n, 3', 'select 1\n\n\ndelimiter',
    'select 1\ndelimiter_1 , 2', 'select 1\ndelimiters', "select 'a\ndelimiter' , 2\n, 3", 'select "a\nDELIMITER" , 2', 'select `a\ndelimiter` , 2',
    'explain select a\ndelimiter from t',
    // The first line too, when another one follows it; there a blank before the word changes nothing.
    'delimiters\nx', ' delimiter_a : select 1\nas b', '\n\t DELIMITERS\r\nx',
  ];
  for (const text of lines) refused(my, text, 'client command line', reason);
  const at = (text) => {
    try {
      return my(text);
    } catch (err) {
      return err.at;
    }
  };
  assert.deepEqual(['select 1\ndelimiter , 2', 'delimiters\nx', ' \n delimiters\nx'].map(at), [9, 0, 3]);
  for (const text of ['select 1\n delimiter , 2', 'select 1\n\tdelimiter , 2', 'select 1 , delimiter\n, 2', 'select 1\n`delimiter` , 2', 'select 1\rdelimiter , 2', 'select 1\n, delimiter', "select 'a\n delimiter'", 'select 1\ndelimite , 2', 'delimiters', 'delimiters x\r']) {
    assert.doesNotThrow(() => my(text), text);
  }
  for (const reader of [pg, (text) => readStatement(text, 'sqlite')]) assert.deepEqual(reader('select a\ndelimiter , 2'), ['select', 'a', 'delimiter', ',', '2']);
});

test('the reader never throws anything but AllowError, and gives words that are non-empty strings', () => {
  let seed = 20261121;
  const random = () => {
    seed = (seed * 48271) % 2147483647;
    return seed / 2147483647;
  };
  const alphabet = [..."abcSELECT_019 \t\n\r'\"`\\$-/*#;().,=<>+%!|&^~:[]{}?@", '\u0000', '\u0007', '\u007f', '\u0085', 'é', ' ', '😀', 'Ω'];
  const pieces = ['select', 'from', ' ', "'", '"', '`', '--', '/*', '/*!', '$$', '$a$', "E'", "U&'", '...', '\\*', ';', "''", '``', '""'];
  for (let n = 0; n < 6000; n += 1) {
    let text = '';
    const length = Math.floor(random() * 40);
    for (let i = 0; i < length; i += 1) {
      text += random() < 0.3 ? pieces[Math.floor(random() * pieces.length)] : alphabet[Math.floor(random() * alphabet.length)];
    }
    for (const dialect of ['postgres', 'mysql']) {
      for (const read of [readStatement, splitRule]) {
        let words;
        try {
          words = read(text, dialect);
        } catch (err) {
          assert.ok(err instanceof AllowError, `${read.name} ${dialect} ${JSON.stringify(text)}: ${err}`);
          assert.equal(typeof err.short, 'string');
          continue;
        }
        assert.ok(Array.isArray(words) && words.length > 0, JSON.stringify(text));
        for (const word of words) {
          assert.equal(typeof word, 'string');
          assert.ok(word.length > 0);
          assert.ok(!/[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f-\u009f]/.test(word));
        }
        assert.ok(!words.includes(';'), JSON.stringify(text));
      }
    }
  }
});

test('a rule is split by the same reader: * one word, \\* the SQL star, ... the rest and only last', () => {
  const rule = (text, dialect = 'postgres') => splitRule(text, dialect);
  assert.deepEqual(rule('select \\* from orders where id = *'), ['select', LITERAL_STAR, 'from', 'orders', 'where', 'id', '=', '*']);
  assert.deepEqual(rule('SELECT count(\\*) FROM *'), ['select', 'count', '(', LITERAL_STAR, ')', 'from', '*']);
  assert.deepEqual(rule('select count(*) from t'), ['select', 'count', '(', '*', ')', 'from', 't']);
  assert.deepEqual(rule('select ...'), ['select', REST]);
  assert.deepEqual(rule("select * from t where name = 'A b';"), ['select', '*', 'from', 't', 'where', 'name', '=', "'A b'"]);
  assert.deepEqual(rule('show `T`', 'mysql'), ['show', '`T`']);
  assert.deepEqual(rule('status'), ['status']);
  assert.deepEqual(rule('status', 'mysql'), ['status'], 'a rule is never refused as a client word; the statement is');
  for (const text of ['select ... from t', 'select count(...)', '... x']) {
    assert.throws(() => rule(text), (err) => err instanceof AllowError && err.short === 'rest not last' && err.message === '"..." is only allowed as the last word');
  }
  assert.throws(() => rule('select \\d'), (err) => err.short === 'backslash');
  assert.throws(() => rule('select 1 -- all'), (err) => err.short === 'comment');
  assert.throws(() => rule(''), (err) => err.short === 'empty statement');
});

test('a rule matches the lower-cased words: the SQL star, one word, the rest, brackets and regex', () => {
  const allows = (rule, text, dialect = 'postgres') => matchStatementRule(readStatement(text, dialect), rule, dialect);
  assert.equal(allows('select \\* from orders where id = *', 'select * from orders where id = 5'), true);
  assert.equal(allows('select \\* from orders where id = *', 'SELECT * FROM ORDERS WHERE ID = 5'), true);
  assert.equal(allows('select \\* from orders where id = *', 'select id from orders where id = 5'), false);
  assert.equal(allows('select \\* from orders where id = *', "select * from orders where id = 'x y'"), true);
  assert.equal(allows('select \\* from orders where id = *', 'select * from orders where id = 5 or 1 = 1'), false);
  assert.equal(allows('select * from orders', 'select password from orders'), false, 'a hole takes a value, never a name');
  assert.equal(allows('select * from orders', 'select 1 from orders'), true);
  assert.equal(allows('select * from orders', 'select * from orders'), false, 'nor the SQL star');
  assert.equal(allows('select * from orders', 'select - from orders'), false, 'nor a punctuation mark');
  assert.equal(allows('select ...', 'select 1'), true);
  assert.equal(allows('select ...', 'select'), true);
  assert.equal(allows('select ...', 'show tables'), false);
  assert.equal(allows('select count(\\*) from t', 'select count(*) from t'), true);
  assert.equal(allows('select count(\\*) from t', 'select count(id) from t'), false);
  assert.equal(allows('select count(\\*) from *', 'select count(*) from t'), false, 'a hole after from can never match');
  assert.equal(allows('select count(*) from t', 'select count(id) from t'), false);
  assert.equal(allows('select count(*) from t', 'select count(1) from t'), true);
  assert.equal(allows('select count(*) from t', 'select count(*) from t'), false);
  assert.equal(allows('select count( * ) from t', 'select count(1) from t'), true);
  assert.equal(allows('select "Name" from t', 'select "Name" from t'), true);
  assert.equal(allows('select "name" from t', 'select "Name" from t'), false);
  assert.equal(allows("select * from t where a = 'Bob'", "select 'x' from t where a = 'Bob'"), true);
  assert.equal(allows("select * from t where a = 'Bob'", "select 'x' from t where a = 'bob'"), false);
  assert.equal(allows('select a.b from t', 'select a . b from t'), true);
  assert.equal(allows('select 1.5', 'select 1.5'), true);
  const regex = 'regex(select \\* from orders where id = \\d+)';
  assert.equal(allows(regex, 'SELECT * FROM orders WHERE id = 42'), true);
  assert.equal(allows(regex, 'select * from orders where id = 4.2'), false);
  assert.equal(allows(regex, 'select * from orders where id = 4 or 1=1'), false);
  assert.equal(allows("regex(select name from t where name = 'Bob')", "select name from t where name = 'Bob'"), true);
  assert.equal(allows("regex(select name from t where name = 'Bob')", "select name from t where name = 'bob'"), false);
  assert.equal(allows('regex(select .*)', 'select a.b from t'), true);
  assert.equal(allows('regex(select a . b from t)', 'select a.b from t'), true);
  assert.equal(allows('show `T`', 'SHOW `T`', 'mysql'), true);
  assert.equal(allows('show `t`', 'SHOW `T`', 'mysql'), false);
});

test('a * hole in a SQL rule matches one value: a number or one single-quoted string, never a name', () => {
  for (const dialect of ['postgres', 'mysql']) {
    const allows = (rule, text) => matchStatementRule(readStatement(text, dialect), rule, dialect);
    const byId = (value) => allows('select \\* from orders where id = *', `select * from orders where id = ${value}`);
    for (const value of ['42', '-1', '+7', '1.5', '-0.25', '0', "'a b'", "'it''s'", "''", '- 1', '1 . 5']) {
      assert.equal(byId(value), true, `${dialect}: ${value}`);
    }
    for (const value of ['id', '"id"', 'null', 'true', 'default', 'current_user', '1 or 1=1', '(select 1)', 'f(x)', '1e5', '0x1F', '1_000',
      '- - 1', '-(1)', '5 - 1', '1.', '.5', '1.5.2', '-', '(1)', '*', "'a' 'b'", '']) {
      assert.equal(byId(value), false, `${dialect}: ${value}`);
    }
    if (dialect === 'mysql') assert.equal(byId('`id`'), false, 'a backtick name');
    assert.equal(allows('select \\* from t limit *', 'select * from t limit all'), false, `${dialect}: limit all`);
    assert.equal(allows('select \\* from t limit *', 'select * from t limit 10'), true);
    assert.equal(allows('select \\* from t where id in ( * , * )', 'select * from t where id in (1, -2)'), true);
    assert.equal(allows('select \\* from t where id in ( * , * )', "select * from t where id in ('a', 2.5)"), true);
    assert.equal(allows('select \\* from t where id in ( * , * )', 'select * from t where id in (1, id)'), false);
    assert.equal(allows('select \\* from t where id in ( * , * )', 'select * from t where id in (1, 2, 3)'), false);
    assert.equal(allows('select \\* from t where id in ( * , * )', 'select * from t where id in (1)'), false);
    assert.equal(allows('select \\* from t where id = * ...', 'select * from t where id = -1 order by id'), true, 'the rest after a value');
    assert.equal(allows('select \\* from t where id = * ...', 'select * from t where id = id order by id'), false);
  }
});

test('a hole next to rule words that look like part of a number takes the longest number, so it never allows more', () => {
  const allows = (rule, text) => matchStatementRule(readStatement(text, 'postgres'), rule, 'postgres');
  assert.equal(allows('select \\* from t where a = * - 1', 'select * from t where a = 5 - 1'), true);
  assert.equal(allows('select \\* from t where a = * - 1', 'select * from t where a = 5-1'), true);
  assert.equal(allows('select \\* from t where a = * - 1', 'select * from t where a = -5 - 1'), true);
  assert.equal(allows('select \\* from t where a = * - 1', 'select * from t where a = 5 - 2'), false);
  assert.equal(allows('select \\* from t limit * . *', 'select * from t limit 1.5'), false, 'the longest number is 1.5, and the rule then wants more');
  assert.equal(allows('select \\* from t limit * . *', 'select * from t limit 1 . 5'), false, 'the same words');
  assert.equal(allows('select \\* from t where a = * . 5', 'select * from t where a = 1.5'), false);
  assert.equal(allows('select \\* from t where a = *', 'select * from t where a = 1.5'), true);
});

test('a sign belongs to a number only after a punctuation mark that is not a closing bracket, or at the start', () => {
  const allows = (rule, text) => matchStatementRule(readStatement(text, 'postgres'), rule, 'postgres');
  assert.equal(allows('select a *', 'select a - 1'), false, 'after a name, - is the minus sign');
  assert.equal(allows('select 2 *', 'select 2 - 1'), false, 'after a value too');
  assert.equal(allows("select 'x' *", "select 'x' - 1"), false, 'after a string too');
  assert.equal(allows('select ( 2 ) *', 'select (2) - 1'), false, 'after a closing bracket too');
  assert.equal(allows('select 2 \\* *', 'select 2 * -1'), true, 'after another operator it is a sign');
  assert.equal(allows('select ( *', 'select (-1'), true);
  assert.equal(allows('select , *', 'select , -1'), true);
  assert.equal(allows('*', '-1'), true, 'at the start');
  assert.equal(allows('select a - *', 'select a - 1'), true, 'the minus sign written into the rule');
});

test('the bare star warning, and the warnings of an allow list by index', () => {
  assert.equal(starWarning(['select', '*', 'from', 't']), true);
  assert.equal(starWarning(['select', 'count', '(', '*', ')']), true);
  assert.equal(starWarning(['select', LITERAL_STAR, 'from', 't']), false);
  assert.equal(starWarning(['select', 'a', 'from', 't', 'where', 'id', '=', '*']), false);
  assert.equal(starWarning(['select', 'a', ',', '*']), false);
  assert.equal(starWarning(['*']), false);
  assert.equal(STAR_WARNING, '"*" matches one value here (a number or a quoted string); write \\* for the SQL star');
  assert.deepEqual(sqlRuleWarnings([
    'select * from orders', 'select \\* from t', 'regex((a+)+)', 'select count(*) from t', 'regex(select a . b)', 'select ...',
  ], 'postgres'), [
    'allow[0]: "*" matches one value here (a number or a quoted string); write \\* for the SQL star',
    'allow[2]: this pattern can be very slow on some inputs',
    'allow[3]: "*" matches one value here (a number or a quoted string); write \\* for the SQL star',
  ]);
  assert.deepEqual(sqlRuleWarnings([], 'mysql'), []);
});

test('a * hole where only a name can stand gets a warning, as it can never match', () => {
  assert.equal(NAME_HOLE_WARNING, '"*" after FROM, JOIN, INTO, UPDATE, TABLE or DESCRIBE matches one value, never a name, so this rule can never match; write the name, or use a regex(...) rule');
  for (const dialect of ['postgres', 'mysql']) {
    assert.deepEqual(sqlRuleWarnings([
      'select count(\\*) from *', 'select \\* from orders join * on ...', 'insert into * ...', 'update * set ...', 'truncate table *', 'describe *',
      'select \\* from orders where id = *', 'select \\* from * where id = *', 'select from_x , *',
    ], dialect), [
      `allow[0]: ${NAME_HOLE_WARNING}`,
      `allow[1]: ${NAME_HOLE_WARNING}`,
      `allow[2]: ${NAME_HOLE_WARNING}`,
      `allow[3]: ${NAME_HOLE_WARNING}`,
      `allow[4]: ${NAME_HOLE_WARNING}`,
      `allow[5]: ${NAME_HOLE_WARNING}`,
      `allow[7]: ${NAME_HOLE_WARNING}`,
    ], dialect);
  }
  assert.deepEqual(sqlRuleWarnings(['select * from *'], 'postgres'), [`allow[0]: ${STAR_WARNING}`, `allow[0]: ${NAME_HOLE_WARNING}`], 'both');
});

test('a regex rule that can match more than one word gets a warning: a wide part repeated with no upper bound, a [^...] that keeps the quote', () => {
  assert.equal(WIDE_WARNING, 'this pattern can match more than one word: a part that can match a quote, or a space and other characters (".", "\\S", "\\W", "[\\s\\S]", "[a-z ]" or a group holding one), repeated with no upper bound ("*", "+", "{n,}"), and a "[^...]" class that does not leave out \', also match spaces and quotes, so \'.*\' can match a string and the SQL after it; write \'[^\']*\' for one quoted string');
  const wide = (rule) => sqlRuleWarnings([rule], 'postgres');
  const allows = (rule, text) => matchStatementRule(readStatement(text, 'postgres'), rule, 'postgres');
  for (const rule of ["regex(select \\* from orders where name = '.*')", 'regex(select a.+)', 'regex(.*)', 'regex(select [^ ]+)', 'regex(select [^]*)',
    'regex(select \\. [^\\]x]*)', "regex(where n = '.{0,}')", "regex(where n = '.{1,}')", "regex(where n = '[\\s\\S]*')",
    "regex(where n = '[\\s\\S]+')", "regex(where n = '(.)*')", "regex(where n = '(.)+')", 'regex(a \\S+)',
    'regex(a \\W*)', 'regex(a \\D{2,})', "regex(a [a-z ]+)", "regex(a [ -~]+)", "regex(a ['a]+)", "regex(a (b(.)c)+)"]) {
    assert.deepEqual(wide(rule), [`allow[0]: ${WIDE_WARNING}`], rule);
  }
  for (const rule of ["regex(select \\* from orders where name = '[^']*')", 'regex(select \\.*)', 'regex(select [.]*)', 'regex(select a.b)', 'regex(a.?)',
    "regex(select [^\\]']+)", 'regex(select [a-z]+)', "regex(select [^x']+ .)", 'regex(select\\s+\\*\\s+from t)', 'regex(a [ ]+ b)',
    'regex(a [\\s]* b)', 'regex(a .{0,3})', 'regex(a \\w+ \\d+)', 'regex(a (.))', 'regex(a (\\w)+)', 'regex(a [a-z0-9_]{1,})', 'regex(a ) b)', 'regex(a [a-]+)', 'regex(a [!-&]+)',
    'regex(a [(-\\)]+)', 'regex(a [ -\\ ]+)', 'regex(a [\\d ]{2})']) {
    assert.deepEqual(wide(rule), [], rule);
  }
  assert.deepEqual(wide('regex((.+)+)'), ['allow[0]: this pattern can be very slow on some inputs', `allow[0]: ${WIDE_WARNING}`], 'both warnings');
  assert.deepEqual(wide('regex(a (.?)*)'), ['allow[0]: this pattern can be very slow on some inputs', `allow[0]: ${WIDE_WARNING}`], 'a group of an optional dot');
  assert.deepEqual(wide("regex(where n = '(?:.|x)+')"), ['allow[0]: this pattern can be very slow on some inputs', `allow[0]: ${WIDE_WARNING}`], 'a group');
  assert.equal(allows("regex(select \\* from orders where name = '.*')", "select * from orders where name = 'a' or name <> 'b'"), true, 'why it warns');
  assert.equal(allows("regex(select \\* from orders where name = '[^']*')", "select * from orders where name = 'a' or name <> 'b'"), false);
  assert.equal(allows("regex(select \\* from orders where name = '[^']*')", "select * from orders where name = 'a b'"), true);
});

test('the helpers of the fixed refusals: plainName, calledFunction, headWords and pairsAt', () => {
  assert.equal(plainName('"Pg_Read_File"'), 'pg_read_file');
  assert.equal(plainName('"a""b"'), 'a"b');
  assert.equal(plainName('`Load``File`'), 'load`file');
  assert.equal(plainName("'x'"), "'x'");
  assert.equal(plainName('abc'), 'abc');
  const words = pg('select pg_catalog."pg_read_file" (\'/etc/passwd\'), dblink_exec(1), x(1)');
  assert.equal(calledFunction(words, ['pg_read_file'], []), 'pg_catalog.pg_read_file', 'the name with its schema');
  assert.equal(calledFunction(words, ['pg_catalog.pg_read_file'], []), 'pg_catalog.pg_read_file', 'compared with its schema');
  assert.equal(calledFunction(pg('select "Cron" . "Schedule"(1)'), [], ['cron.']), 'cron.schedule');
  assert.equal(calledFunction(pg('select schedule(1)'), ['schedule'], []), 'schedule', 'compared without a schema');
  assert.equal(calledFunction(pg('select schedule(1)'), [], ['cron.']), undefined);
  assert.equal(calledFunction(pg('. schedule(1)'), ['schedule'], []), 'schedule', 'a dot with nothing before it is no schema');
  assert.equal(calledFunction(words, ['nothing'], ['dblink']), 'dblink_exec');
  assert.equal(calledFunction(words, ['nothing'], ['zz']), undefined);
  assert.equal(calledFunction(pg('select pg_read_file from t'), ['pg_read_file'], []), undefined, 'a column of that name is no call');
  // With the names of columns given, a listed name after a dot is a call too, unless it is one of them.
  const dotted = (text, columns) => calledFunctions(pg(text), ['pg_read_file', 'schedule'], ['cron.', 'lo_'], columns);
  assert.deepEqual(dotted('select (a).pg_read_file, a."LO_import" . b, a.schedule, cron.job', ['schedule']), [
    { name: 'pg_read_file', at: [5] }, { name: 'lo_import', at: [9] },
  ]);
  assert.deepEqual(dotted('select a.pg_read_file', undefined), [], 'without columns only a bracket makes a call');
  assert.deepEqual(dotted('select pg_read_file, pg_read_file.a from pg_read_file', []), []);
  assert.deepEqual(dotted('select a.schedule(1), b.pg_read_file(1)', ['schedule']), [{ name: 'a.schedule', at: [3] }, { name: 'b.pg_read_file', at: [10] }], 'with brackets it is a call as before');
  assert.deepEqual(headWords(pg('create table t (a int)')), ['create', 'table', 't']);
  assert.deepEqual(headWords(pg('create view v as select user')), ['create', 'view', 'v']);
  assert.deepEqual(headWords(pg('drop role x')), ['drop', 'role', 'x']);
  assert.deepEqual(pairsAt(my('select 1 into outfile x'), ['into'], ['outfile']), [[2, 3]]);
  assert.deepEqual(pairsAt(my('select into'), ['into'], ['outfile']), []);
  assert.deepEqual(pairsAt(my('select outfile into'), ['into'], ['outfile']), []);
  assert.deepEqual(pairsAt(my('select 1 into outfile x into dumpfile'), ['into'], ['outfile', 'dumpfile']), [[2, 3], [5, 6]]);
});

const lite = (text) => readStatement(text, 'sqlite');
const SQLITE_BACKSLASH = 'a backslash inside a quoted text is not allowed: sqlite reads it as a plain character, but postgres and mysql read it as an escape, so a rule could not tell which is meant';
const SQLITE_END_LINE = 'only one statement is allowed: the sqlite3 client ends a statement at a line of only "go" or "/"';

test('the words of a sqlite statement: every quote form, a name in square brackets and a blob literal', () => {
  assert.deepEqual(lite("SELECT 'it''s', \"Na\"\"me\", `Co``l`, [My Col] FROM [T];"),
    ['select', "'it''s'", ',', '"Na""me"', ',', '`Co``l`', ',', '[My Col]', 'from', '[T]']);
  assert.deepEqual(lite("select [a\"b'c`d;e--f/*g#h@i$j[k] from t"), ['select', "[a\"b'c`d;e--f/*g#h@i$j[k]", 'from', 't'], 'a name in square brackets ends at the first ]');
  assert.deepEqual(lite('select 1 as []'), ['select', '1', 'as', '[]']);
  assert.deepEqual(lite('select [a] ] from t'), ['select', '[a]', ']', 'from', 't'], 'a ] apart from the name is a mark, which sqlite refuses');
  assert.deepEqual(lite("select X'00ff', x'AB', x'', X'00''ab'"), ['select', "x'00ff'", ',', "x'AB'", ',', "x''", ',', "x'00''ab'"], 'a blob is one word, read like a string');
  assert.deepEqual(lite("select x, x'0'x from t"), ['select', 'x', ',', "x'0'", 'x', 'from', 't']);
  assert.deepEqual(lite("select a->>'$.b', a||b, a<<1, ?1, ?, u&'x' from t"), [
    'select', 'a', '-', '>', '>', "'$.b'", ',', 'a', '|', '|', 'b', ',', 'a', '<', '<', '1', ',', '?', '1', ',', '?', ',', 'u', '&', "'x'", 'from', 't']);
  assert.deepEqual(lite('\t select\n1\r\n ;  '), ['select', '1']);
  assert.deepEqual(lite("select 'line\nbreak\ttab', 'héllo ünïcode', 'a;b', '--', '/*', '$$', '#', '@a(', '[', ']]'"), [
    'select', "'line\nbreak\ttab'", ',', "'héllo ünïcode'", ',', "'a;b'", ',', "'--'", ',', "'/*'", ',', "'$$'", ',', "'#'", ',', "'@a('", ',', "'['", ',', "']]'"]);
  assert.deepEqual(lite('status'), ['status'], 'the words of the mysql client are not refused in sqlite');
  assert.deepEqual(lite('select 1 as go'), ['select', '1', 'as', 'go']);
  for (const text of ['select 1\ngo x', 'select 1\ngone', 'select 4\n/ 2', 'select 4 /\n2', "select 'go'", 'select 1\r go \rselect 2']) {
    assert.ok(lite(text).length > 1, JSON.stringify(text));
  }
  const exact = `select '${'x'.repeat(MAX_STATEMENT_BYTES - 9)}'`;
  assert.equal(Buffer.byteLength(exact), MAX_STATEMENT_BYTES);
  assert.equal(lite(exact).length, 2);
  refused(lite, `select '${'x'.repeat(MAX_STATEMENT_BYTES - 8)}'`, 'statement too long', `the statement is longer than ${MAX_STATEMENT_BYTES} bytes`);
});

test('every refusal of the reader in sqlite, with its short text', () => {
  refused(lite, 5, 'invalid statement', 'the statement must be a string');
  refused(lite, `select '${'é'.repeat(8200)}'`, 'statement too long');
  for (const ch of ['\u0000', '\u0001', '\u0008', '\u000b', '\u000c', '\u000e', '\u001f', '\u007f', '\u0085', '\u009f']) {
    refused(lite, `select '${ch}'`, 'control character', 'the statement contains a control character');
    refused(lite, `select [${ch}]`, 'control character');
    refused(lite, `select 1${ch}`, 'control character');
  }
  refused(lite, '\\! id', 'backslash', 'a backslash is not allowed outside a quoted string: the database client reads it as its own command');
  refused(lite, 'select 1 \\*', 'backslash');
  for (const text of ["select 'a\\b'", "select '\\''; delete from t; select '", 'select "a\\b"', 'select `a\\b`', 'select [a\\b]', "select x'0\\0'"]) {
    refused(lite, text, 'backslash', SQLITE_BACKSLASH);
  }
  for (const text of ['select 1 -- x', 'select 1--x', 'select /* x */ 1', 'select 2/*3', 'select /*!50000 1*/']) {
    refused(lite, text, 'comment', 'a comment is not allowed in a sqlite statement');
  }
  refused(lite, 'select $1', 'dollar sign', '"$" is not allowed outside a quoted string');
  refused(lite, 'select $$x$$', 'dollar sign');
  refused(lite, "select $a(') ; delete from t; select (')", 'dollar sign');
  for (const mark of ['@', ':', '#']) {
    refused(lite, `select ${mark}a`, 'character not allowed', `character "${mark}" is not allowed outside a quoted text`);
    refused(lite, `select ${mark}a(') ; delete from t; select (')`, 'character not allowed');
    refused(lite, `${mark}'\ndelete from t; select '`, 'character not allowed');
  }
  refused(lite, 'select é', 'character not allowed', 'character U+00E9 is not allowed outside a quoted text');
  refused(lite, "select 'abc", 'unterminated quote', "the quote ' is not closed");
  refused(lite, "select 'abc''", 'unterminated quote');
  refused(lite, 'select "abc', 'unterminated quote', 'the quote " is not closed');
  refused(lite, 'select `abc', 'unterminated quote', 'the quote ` is not closed');
  refused(lite, 'select [abc', 'unterminated quote', 'the quote [ is not closed');
  refused(lite, 'select [a; delete from t', 'unterminated quote');
  refused(lite, "select x'00", 'unterminated quote', "the quote ' is not closed");
  const bracket = 'a "]" inside a name in square brackets is not allowed: sqlite has no escape for it and ends the name at the first "]"';
  refused(lite, 'select [a]]', 'bracket in name', bracket);
  refused(lite, 'select [a]]b] from t', 'bracket in name');
  refused(lite, 'select []]', 'bracket in name');
  for (const prefix of ['B', 'b', 'N', 'E', 'e', '_utf8', '1', 'xx', '0x', 'ax']) refused(lite, `select ${prefix}'1'`, 'prefixed string');
  for (const text of ['select x"a"', 'select x`a`', 'select x[a]', 'select N[a]']) refused(lite, text, 'prefixed string');
  refused(lite, 'select a[b]', 'prefixed string', 'a prefixed string (a[...) is not allowed: write a plain quoted string');
  refused(lite, 'select 1; select 2', 'more than one statement', 'only one statement is allowed: ";" may only end it');
  refused(lite, 'select 1;;', 'more than one statement');
  refused(lite, '; select 1', 'more than one statement');
  for (const text of ['select 1\ngo\ndelete from t', 'select 1\n \tGo \r\nselect 2', 'select 1\nGO', 'go\nselect 1', 'go',
    'select 1\n/\ndelete from t', 'select 4\n\t/ \r\n2', '/\nselect 1', "select '\ngo\n'", 'select [\n/\n]']) {
    refused(lite, text, 'more than one statement', SQLITE_END_LINE);
  }
  for (const text of ['', '   ', ';', ' \n ; ']) refused(lite, text, 'empty statement', 'the statement is empty');
});

test('the sqlite reader never throws anything but AllowError, and lets no parameter mark or client end line through', () => {
  let seed = 20261201;
  const random = () => {
    seed = (seed * 48271) % 2147483647;
    return seed / 2147483647;
  };
  const alphabet = [..."abxXgoGO_019 \t\n\r'\"`[]\\$@:#?-/*;().,=<>+%!|&^~{}", '\u0000', '\u007f', 'é', '😀'];
  const pieces = ['select', 'from', ' ', "'", '"', '`', '[', ']', ']]', '[]', "x'", "X'", '--', '/*', '\ngo\n', '\nGO', '\n/\n', '@a(', ':a(', '#a(',
    '...', '\\*', ';', "''", '``', '""'];
  const endLine = /^[ \t\r]*(?:go|\/)[ \t\r]*$/i;
  for (let n = 0; n < 6000; n += 1) {
    let text = '';
    const length = Math.floor(random() * 40);
    for (let i = 0; i < length; i += 1) {
      text += random() < 0.3 ? pieces[Math.floor(random() * pieces.length)] : alphabet[Math.floor(random() * alphabet.length)];
    }
    for (const read of [readStatement, splitRule]) {
      let words;
      try {
        words = read(text, 'sqlite');
      } catch (err) {
        assert.ok(err instanceof AllowError, `${read.name} ${JSON.stringify(text)}: ${err}`);
        assert.equal(typeof err.short, 'string');
        continue;
      }
      assert.ok(Array.isArray(words) && words.length > 0, JSON.stringify(text));
      for (const word of words) {
        assert.equal(typeof word, 'string');
        assert.ok(word.length > 0);
        assert.ok(!/[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f-\u009f]/.test(word));
        assert.ok(!['@', ':', '#', '[', ';'].includes(word), `${JSON.stringify(text)}: ${word}`);
      }
      if (read === readStatement) assert.ok(!text.split('\n').some((line) => endLine.test(line)), JSON.stringify(text));
    }
  }
});

test('a sqlite rule: every rule form, a star that takes a blob, and the warnings', () => {
  const allows = (rule, text) => matchStatementRule(lite(text), rule, 'sqlite');
  const rule = (text) => splitRule(text, 'sqlite');
  assert.deepEqual(rule('select \\* from [Orders] where id = * ...'), ['select', LITERAL_STAR, 'from', '[Orders]', 'where', 'id', '=', '*', REST]);
  assert.deepEqual(rule("select X'0A', `a`, \"b\";"), ['select', "x'0A'", ',', '`a`', ',', '"b"']);
  assert.deepEqual(rule('select 1\ngo'), ['select', '1', 'go'], 'a rule is never refused for a client end line; the statement is');
  assert.throws(() => rule('select ... from t'), (err) => err.short === 'rest not last');
  assert.throws(() => rule('select 1 -- all'), (err) => err.short === 'comment' && err.message === 'a comment is not allowed in a sqlite statement');
  assert.throws(() => rule('select @a'), (err) => err.short === 'character not allowed');
  assert.throws(() => rule('select [a]]'), (err) => err.short === 'bracket in name');

  const byId = (value) => allows('select \\* from orders where id = *', `select * from orders where id = ${value}`);
  for (const value of ['42', '-1', '+7', '1.5', "'a b'", "'it''s'", "''", "x'00ff'", "X'00FF'", "x''"]) assert.equal(byId(value), true, value);
  for (const value of ['id', '"id"', '`id`', '[id]', '[1]', 'x', 'null', '?', '?1', '1e5', '0x1F', "x'00' or 1 = 1", '(1)', '*']) assert.equal(byId(value), false, value);
  assert.equal(allows('select \\* from orders where id = *', 'select * from orders where id = 5'), true);
  assert.equal(allows('select \\* from orders where id = *', 'select id from orders where id = 5'), false);
  assert.equal(allows("select \\* from t where b = x'0a'", "select * from t where b = X'0a'"), true, 'the x of a blob in any case');
  assert.equal(allows("select \\* from t where b = x'0a'", "select * from t where b = x'0A'"), false, 'the quoted text as written');
  assert.equal(allows('select [Name] from t', 'select [Name] from t'), true);
  assert.equal(allows('select [name] from t', 'select [Name] from t'), false);
  assert.equal(allows('select name from t', 'select [name] from t'), false);
  assert.equal(allows('select ...', 'select [a] from [b]'), true);
  assert.equal(allows('select ...', 'pragma table_info(t)'), false);
  assert.equal(allows('select count(\\*) from t', 'select count(*) from t'), true);
  assert.equal(allows('select a - *', 'select a - 1'), true);
  assert.equal(allows('select [a] *', 'select [a] - 1'), false, 'after a name in square brackets, - is the minus sign');
  assert.equal(allows('regex(select \\[name\\] from t where b = x\'[0-9a-f]*\')', "select [name] from t where b = x'00ff'"), true);
  assert.equal(allows('regex(select \\[name\\] from t)', 'select [Name] from t'), false);

  assert.equal(nameHole(rule('select \\* from * where id = *')), true);
  assert.equal(nameHole(rule('select \\* from [t] where id = *')), false);
  assert.deepEqual(sqlRuleWarnings([
    'select * from orders', 'select \\* from [t] where id = *', 'regex((a+)+)', "regex(select \\* from t where n = '.*')", 'select count(\\*) from *',
    "regex(select [^']*)", 'select ...',
  ], 'sqlite'), [
    `allow[0]: ${STAR_WARNING}`,
    'allow[2]: this pattern can be very slow on some inputs',
    `allow[3]: ${WIDE_WARNING}`,
    `allow[4]: ${NAME_HOLE_WARNING}`,
  ]);
});

test('plainName and calledFunction read a sqlite name in square brackets, which has no escape', () => {
  assert.equal(plainName('[Load_Extension]'), 'load_extension');
  assert.equal(plainName('[a""b]'), 'a""b');
  assert.equal(plainName('[[a]'), '[a');
  assert.equal(plainName('[]'), '');
  assert.equal(plainName('['), '[', 'the postgres mark');
  assert.equal(plainName(']'), ']');
  assert.equal(calledFunction(lite("select [Load_Extension]('x')"), ['load_extension'], []), 'load_extension');
  assert.equal(calledFunction(lite("select [Main] . [ReadFile]('x')"), ['readfile'], []), 'main.readfile');
  assert.equal(calledFunction(lite("select \"ReadFile\"('x'), `Edit`(1)"), ['edit'], []), 'edit');
  assert.equal(calledFunction(lite("select x'00'(1)"), ["x'00'"], []), "x'00'", 'a blob is never a quoted name');
  assert.equal(calledFunction(pg('select arr[(1)]'), [''], []), undefined, 'a lone [ is no name');
});

// Each place below was run on node:sqlite (SQLite 3.54.1, an in-memory database) on 2026-12-02, the forms with WITH
// RECURSIVE on 2026-12-03: sqlite read the single-quoted text as a name there (from 'users' gave the rows of users,
// select 1 'x' named the column x), or refused the statement.
const NAME_PLACES_SQLITE = [
  // Right after a word where a name stands.
  "select * from 'users'", "delete from 'users'", "select * from notes join 'users' on 1 = 1", "select * from notes natural join 'users'",
  "insert into 'notes' values (2)", "replace into 'notes' values (2)", "insert or ignore into 'notes' values (2)", "update 'users' set done = 1",
  "update or ignore 'users' set done = 1", "update or replace 'users' set done = 1", "create table 't2'(a)", "create temp table 't2' (a)",
  "drop table 'users'", "alter table 'users' add column z", "create table if not exists 't2' (a)", "drop table if exists 'users'",
  "create index 'i2' on notes(done)", "drop index 'notes_done'", "create index i2 on 'notes'(done)", "create view 'v2' as select 1",
  "drop view 'v'", "create view if not exists 'v2' as select 1", "drop trigger 'tr'", "drop trigger if exists 'tr'",
  "alter table users rename to 'people'", "alter table users rename column 'done' to finished", "alter table users rename 'done' to finished",
  "alter table users rename column done to 'finished'", "alter table users add 'z' int", "alter table users add column 'z' int",
  "alter table users drop column 'secret'", "alter table users drop 'secret'", "select 1 as 'x'", "select u.id from users as 'u'",
  "select typeof(cast(1 as 'text'))", "select 'a' = 'A' collate 'nocase'", "select 1 in 'one'", "select 5 not in 'one'",
  "select * from notes indexed by 'notes_done'", "with 'c' as (select 1) select * from c", "with recursive 'c'(n) as (select 1) select * from c",
  "select sum(id) over 'w' from users window w as ()", "select sum(id) over w from users window 'w' as ()", "savepoint 'sp'", "release 'sp'",
  "release savepoint 'sp'", "rollback to 'sp'", "rollback to savepoint 'sp'", "begin transaction 'x'", "commit transaction 'x'",
  "end transaction 'x'", "pragma 'user_version'", "reindex 'notes'", "analyze 'notes'", "vacuum 'main'", "create virtual table t3 using 'fts5'(a)",
  "explain query plan select * from 'users'", "explain select * from 'users'", "create table t2(a primary key) without 'rowid'",
  "update users set done = 1 from 'one'", "select * from 'users' where id = 1",
  // Next to a dot, or right before "(".
  "select users.'secret' from users", "select 'users'.secret from users", "select 'users'.* from users", "select * from main.'users'",
  "select * from 'main'.users", "pragma main.'user_version'", "pragma 'main'.user_version", "select * from 'json_each'('[1]')", "select 'abs'(1)",
  "select 1 in 'json_each'('[1,2]')", "with 'b'(n) as (select 2) select * from b", "create table t2(a 'varchar'(10))",
  // An item of a list of names.
  "insert into notes('done') values (5)", "insert into notes(done, 'body') values (5, 'x')", "replace into notes('id', 'done') values (1, 7)",
  "insert into main.notes('done') values (5)", "insert into notes as n('done') values (5)", "insert into main.notes as n('done') values (5)",
  "update users set ('done', 'secret') = (2, 'y')", "select * from notes join users using ('id')", "select * from notes join users using (id, 'done')",
  "create table t2(a references users('id'))", "create table t2(a, foreign key('a') references users(id))", "create view v2('a') as select 1",
  "create view if not exists v2('a') as select 1", "create view main.v2('a') as select 1", "with c('n') as (select 1) select n from c",
  "with c(m, 'n') as (select 1, 2) select n from c", "with a as (select 1), b('n') as (select 2) select n from b",
  // The definitions of CREATE TABLE: a column and its type.
  "create table t2('a' int, 'b')", "create table t2(a int, 'b')", "create table t2(a 'varchar')", "create table if not exists t2('a')",
  "create table main.t2('a')", "create temp table t2('a')", "create table t2(a 'text' not null default 'x')",
  "create table t2(a int constraint 'c' not null)", "create table t2(a int, constraint 'c' unique (a))", "create table t2(a text collate 'nocase')",
  "create table t2(a references 'users'(id))", "alter table users add column z 'text'",
  // Keys: a column alone.
  "create table t2(a, b, primary key('a'))", "create table t2(a, b, primary key('a' collate nocase))", "create table t2(a, unique('a'))",
  "create table t2(a, unique(a, 'b' desc))", "create index i2 on notes('done')", "create index i2 on notes(id, 'done')",
  "create index i2 on notes('body' collate nocase)", "create index i2 on notes('body' desc)", "create index i2 on notes('body' asc)",
  "create unique index i2 on notes('done')", "create index if not exists i2 on notes('done')", "create index i2 on main.notes('done')",
  // A comma of FROM, SET, WITH or WINDOW.
  "select * from notes, 'users'", "update users set done = 1 from notes, 'one'", "select id from users where id in (select v from one, 'two')",
  "with c as (select 1) select * from c, 'users'", "update users set 'done' = 1", "update users set done = 1, 'secret' = 'x'",
  "insert into users(id) values (1) on conflict(id) do update set 'done' = 3", "insert into users(id) values (1) on conflict(id) do update set done = 5, 'secret' = 'z'",
  "with a as (select 1), 'b' as (select 2) select * from b", "with a as (select 1), 'b' as materialized (select 2) select * from b",
  "select sum(id) over b from users window a as (), 'b' as ()",
  // The first word of a window.
  "select sum(id) over ('w') from users window 'w' as (order by id)", "select sum(id) over ('w' rows 1 preceding) from users window 'w' as ()",
  "select sum(id) over x from users window w as (order by id), x as ('w')",
  // An alias with no AS: after a number, a string, a blob, a name, a quoted name, ")", NULL, END, a keyword that ends a value, "?".
  "select 1 'x'", "select 'a' 'x'", "select x'00' 'x'", "select id 'x' from users", "select \"id\" 'x' from users", "select [id] 'x' from users",
  "select `id` 'x' from users", "select count(*) 'n' from users", "select null 'x'", "select case when 1 then 2 end 'x'", "select current_date 'x'",
  "select id isnull 'x' from users", "select ? 'x'", "select 1 is null 'x'", "select * from users 'u'", "select * from (select 1 as a) 'q'",
  "select * from 'users' 'u'", "insert into notes(done) values (1) returning id 'x'", "insert into notes(done) values (1) returning id as 'x'",
  "select 1 'x', 2 'y'", "select users.id 'x' from users", "select (select 1) 'x'", "select 1 in (1) 'x'", "select 'a' collate nocase 'x'",
  "select n.body from users natural join notes 'n'", "delete from users as 'u' where u.id = 1", "update users as 'u' set done = 1",
  // A word that sqlite also takes as a column or table name, used as one, then an alias.
  "select like 'x' from fb", "select glob 'x' from fb", "select regexp 'x' from fb", "select match 'x' from fb", "select by 'x' from fb",
  "select offset 'x' from fb", "select rows 'x' from fb", "select range 'x' from fb", "select groups 'x' from fb", "select * from like 'x'",
  "select * from rows 'x'", "select * from fb join like 'x'", "select * from fb, like 'x'", "select not like 'x' from fb", "select 1 + like 'x' from fb",
  "select a, like 'x' from fb", "select a is not like 'x' from fb", "like 'x'",
  // A WITH or WINDOW that is a column name, then an alias: no clause starts there.
  "select with 'x' from t", "select window 'x' from t",
  // A bracket of tables: right after FROM or JOIN, after a comma of FROM, or right after "(" inside such a bracket. A
  // text right after "(" there is a table, and so is one after a comma, until a clause word other than FROM starts.
  "select * from ('users')", "select * from (('users'))", "select * from notes, ('users')", "select * from (notes, 'users')",
  "select * from ('users', notes)", "select * from notes join ('users') on 1", "select * from notes left join ('users') on 1",
  "select * from notes natural join ('users')", "select * from notes cross join ('users')", "select * from ('users') as x",
  "select * from ('users' x)", "select * from (notes join one on 1, 'users')", "select * from (notes, ('users'))",
  "select id from users where id in (select id from ('users'))", "with c as (select * from ('users')) select * from c",
  "select (select 1 from ('users'))", "update users set done = 1 from ('one')", "insert into notes(body) select secret from ('users')",
  "select * from (select 1), ('users')", "select * from notes join one on 1 join ('users') on 1", "select * from ('users' join notes using (id))",
  "delete from notes where id in (select id from ('users'))", "select * from (select v from one, 'users')", "select * from ((select 1), 'users')",
  "select * from main.notes, ('users')",
  // A common table after a WITH that does not start the statement, and an alias after IN LIKE or COLLATE LIKE, where
  // like is the name of a table or a collation.
  "insert into notes with c as (select 1, 2, 3), 'd' as (select 7, 8, 9) select * from d",
  "insert into notes(id, done, body) with recursive 'd'(a, b, c) as (select 7, 8, 9) select * from d", "select 1 in like 'x'",
  "select 'a' collate like 'x'", "select 1 not in like 'x'", "select typeof(cast(1 as like 'x'))", "select sum(id) over like 'x' from users window like as ()",
  "select 1 as like 'x'", "insert into notes with c(a, b, d) as (select 1, 2, 3), 'd' as (select 7, 8, 9) select * from d",
  // An alias named with starts no WITH clause: the FROM list goes on, and a bracket after its comma holds tables.
  "select * from notes as with, one, ('users')", "select * from notes as with, (one), ('users')", "select * from (notes as with, one, ('users'))",
  "select * from notes as WITH, one, ('users')", "select * from notes as\nwith ,\tone ,\r\n( 'users' )", "select * from plan with, one, ('users')",
  "select * from notes natural join one as with, notes as v, ('users')", "update users set done = 1 from one as with, notes as x, ('one')",
  "select (select 1 from notes as with, one, ('users'))",
  // A table named with with the alias recursive starts no WITH clause either, wherever it stands in the FROM list.
  "select * from with recursive, orders, ('users')", "select * from with recursive, orders, notes, ('users')",
  "select * from with recursive, ('users')", "select * from with as recursive, orders, ('users')",
  "select * from orders, with recursive, notes, ('users')",
  // A WITH RECURSIVE clause, with or without a list of columns, also inside INSERT: the names of its common tables are
  // names, and so is a quoted one.
  "with recursive a as (select 1), 'b' as (select 2) select * from b", "with recursive a(n) as (select 1), 'b' as (select 2) select * from b",
  "insert into notes with recursive a as (select 1, 2, 3), 'd' as (select 7, 8, 9) select * from d",
  "with recursive 'x' as (select 1) select * from x",
  // A word right after a dot is a name, never a keyword: the text after it is an alias.
  "select * from main.like 'x'", "select fb.like 'x' from fb", "select fb.glob 'x' from fb",
  // A key column alone in a bracket of its own: sqlite drops the brackets.
  "create index i2 on notes(('done'))", "create index i2 on notes((('done')))", "create index i2 on notes(('body') collate nocase)",
  "create index i2 on notes(id, ('done'))", "create index i2 on notes(('done'), id)", "create index i2 on notes(('done') desc)",
  "create table t2(a, b, unique(('b')))", "create table t2(a, b, primary key(('b')))", "create table t2(a, b, unique(a, ('b')))",
  "create table t2(a, b, unique(('b') collate nocase))", "create table t2(a, b integer, primary key('b' autoincrement))",
  "create table t2(a, b integer, primary key(('b') autoincrement))",
  // Where sqlite refuses a quoted text at all.
  "'x'", "select 1 where 1 'x'", "values ('a') 'x'", "select id from users order by 1 'x'", "select 1 limit 1 'x'",
  "create table t2(a int default 'x' 'y')", "create table t2(a int) 'strict'", "select (like 'x') from fb", "select a from fb order by by 'x'",
  "select 1)'x'",
];

// Each was run on node:sqlite as above: sqlite read the single-quoted text as a value, or as the expression of ATTACH,
// DETACH or VACUUM INTO, which the sqlite kind refuses on its own, or as the expression of a PRAGMA, where a value and
// a name give the same. Two are not values: the arguments of a virtual table (fts5('a') makes the column a, and
// content = 'users' names the table users), which the module reads its own way and the reader cannot tell apart; a *
// there gets MODULE_HOLE_WARNING.
const VALUE_PLACES_SQLITE = [
  "select 'a'", "select * from users where secret = 'users'", "select * from notes join users on 'a' = users.secret", "pragma table_info('users')",
  "pragma user_version = 'x'", "select 'a' is distinct from 'users'", "select 'a' is not distinct from 'a'", "select id from users order by 'secret'",
  "select count(*) from users group by 'done'", "select sum(id) over (partition by 'done') from users", "select 'a' like 'a'", "select 'a' glob 'a'",
  "select 'a' like 'a' escape 'x'", "select 'b' between 'a' and 'c'", "select case 'x' when 'x' then 'y' else 'z' end", "select 1 limit '1'",
  "select 1 limit 1 offset '0'", "select 'users' in ('users')", "select upper('users')", "select distinct 'users'", "select all 'users'",
  "select count(distinct 'users')", "select not 'users'", "select 'a' is 'users'", "select 'a' is not 'users'", "select 'a' || 'users'",
  "select -'1'", "select +'1'", "select ~'1'", "select '{\"a\":1}' ->> '$.a'", "select 1 * '2' / '3' % '4'", "select 1 & '2', 1 | '3'",
  "select 1 <> '2', 1 != '3', 1 <= '4', 1 >= '5', 1 < '6', 1 > '7'", "select count(*) from users having 'users'", "select id from users where 'users'",
  "insert into notes(done) values (1) returning 'users'", "update users set secret = 'users'", "insert into notes(body) values ('users')",
  "select 1 from (values ('a'), ('b'))", "select 1 union select 'users'", "select 1 union all select 'x' intersect select 'y' except select 'z'",
  "select sum(id) over (order by id rows '1' preceding) from users", "select sum(id) over (order by id range '1' preceding) from users",
  "select sum(id) over (order by id groups '1' preceding) from users", "select sum(id) over (rows '1' preceding) from users",
  "select sum(id) over (order by id rows between '1' preceding and current row) from users", "select count(*) filter (where secret = 'users') from users",
  "vacuum into ':memory:'", "vacuum main into 'copy.db'", "explain vacuum into 'copy.db'", "attach 'x.db' as 'aux'", "attach database 'x.db' as 'aux' key 'k'",
  "explain attach 'x' as 'y'", "explain query plan attach 'x' as 'y'", "detach 'aux'", "detach database 'aux'", "select * from json_each('[1]')",
  "select * from main.json_each('[1]')", "create virtual table t3 using fts5('a')", "create virtual table t3 using fts5(a, content = 'users')",
  "select 1, 'x'", "select count(*) from users group by done, 'x'", "select id from users order by done, 'x'", "select id from users limit 0, '1'",
  "select coalesce(null, 'x')", "values (1, 'x')", "select 'x' in ('a', 'x')", "select sum(id) over (partition by done, 'x') from users",
  "select sum(id) over (order by done, 'x') from users", "select case when 1 then 'a' end", "select 2 between 1 and '3'", "select 2 not between '1' and '3'",
  "select \"like\" like 'x' from fb", "select a not like 'x' from fb", "select like like 'x' from fb", "select a from fb where like like 'x'",
  "select a between like and 'x' from fb", "select a match 'x' from fb", "select a regexp 'x' from fb", "select a not glob 'x' from fb",
  "select a not regexp 'x' from fb", "select a not match 'x' from fb", "select abs(rows 'x') from fb", "insert into notes(body) select 'users'",
  "create table t2 as select 'users' as a", "create view v2 as select 'users' as a", "create index i2 on notes(done) where body = 'x'",
  "create index i2 on notes('x' || body)", "insert into users(id) values (1) on conflict(id) do update set done = 5 where secret = 's3cr3t'",
  "insert into users(id) values (1) on conflict('id') do nothing", "insert into notes(done) values (1) returning id, 'x'",
  "create table t2(a default 'x')", "create table t2(a default - 'x')", "create table t2(a, check ('x' = 'x'))", "create table t2(a, b as ('x'))",
  "create table t2(a, b generated always as ('x') stored)", "create table t2(a text check (a > 'x'), b default 'y')", "create table t2 (a varchar(10) default '')",
  "alter table users add column z text default 'x'", "create table t2(a references users(id) on delete set default, b default 'x')",
  "select replace(body, 'a', 'b') from notes", "select date('now', '-1 day')", "select iif(a = 'x', 'y', 'z') from fb",
  "select * from t where (a, b) = ('x', 'y')", "update users set (done, secret) = (2, 'y')", "insert into notes as n(done) values ('x')",
  "insert into notes select 'x', 'y'", "select (select 'a')", "select exists (select 1 where 'a' = 'a')", "with c as (select 'x') select * from c",
  "with c as materialized (select 'x', 'y') select * from c", "with recursive c(n) as (select 'x') select * from c", "select with, 'x' from t",
  "select window, 'x' from t", "select a from t window w as (partition by 'x')", "select 'a' from t window w as (), v as (order by 'x')",
  "select group_concat(a, ', ' order by b) from t", "select * from users where id = 1 and secret = 'x' or done = 'y'", "select json_extract(a, '$.b') from t",
  "select 'a' collate nocase", "select 1 where 1 = 1 order by 'x' collate nocase",
  // Brackets after FROM that hold a query or values, an ON in brackets, the FROM of IS DISTINCT FROM, and index expressions.
  "select 'a' is distinct from ('b')", "select 'a' is not distinct from ('a')", "select * from (select 'a', 'b')", "select * from (values ('a'))",
  "select * from (values ('a', 'b'), ('c', 'd'))", "select * from ((select 'a'))", "select * from (select a from t where b in ('x', 'y'))",
  "select * from (select a from t group by a, 'x')", "select * from notes join users on (users.secret = 'x')", "select * from notes, json_each('[1]', '$')",
  "update users set done = 1 from (select 'x')", "select * from (select 1 as a) where a in ('x')", "create index i2 on notes(('x' || body))",
  "create index i2 on notes(('x') || body)", "create index i2 on notes(lower('B'))", "create index i2 on notes(id, ('x') || body)",
  // A WITH that starts a query inside INSERT, and a column named with.
  "insert into notes with c as (select 7, 8, 'x') select * from c", "insert into notes with c(a, b, d) as (select 7, 8, 'x') select * from c",
  "select over like 'x' from (select 'x' as over, 1 as x)", "select (over) like 'x' from (select 'x' as over, 1 as x)",
  "select upper(a) as with, 'window' from t", "select fb.like like 'like' from fb", "select * from fb as x where x.like glob 'like'",
];

test('sqlite: a single-quoted text where sqlite reads a name, or refuses it, is refused; where it reads a value, it is kept', () => {
  assert.equal(SQLITE_NAME_TEXT, 'a single-quoted text is allowed only where sqlite reads a value: here sqlite reads it as a name, such as a table, a column or an alias, or refuses it; quote a name with "...", backticks or [...]');
  for (const text of NAME_PLACES_SQLITE) refused(lite, text, 'string as name', SQLITE_NAME_TEXT);
  for (const text of VALUE_PLACES_SQLITE) assert.ok(lite(text).length > 0, text);
  // Postgres and mysql read every one of them as before: a single-quoted text there is a string.
  for (const text of ["select * from 'users'", "insert into notes('done') values (5)", "update users set 'done' = 1", "select 1 'x'"]) {
    assert.ok(pg(text).some((word) => word.startsWith("'")), text);
    assert.ok(my(text).some((word) => word.startsWith("'")), text);
  }
  // The name written in double quotes, backticks or square brackets is a name, and is kept.
  for (const text of ['select * from "users"', 'select * from `users`', 'select * from [users]', 'insert into notes("done") values (5)',
    'update users set [done] = 1', 'select 1 "x"', 'select 1 as [x]']) {
    assert.ok(lite(text).length > 0, text);
  }
});

test('sqlite: a rule with a star where a name stands never matches, as the reader refuses the quoted text there', () => {
  const allows = (rule, text) => matchStatementRule(lite(text), rule, 'sqlite');
  assert.deepEqual(sqlRuleWarnings(['select \\* from * where id = *', 'update * set done = 1 where id = *', 'insert into * values (*)'], 'sqlite'), [
    `allow[0]: ${NAME_HOLE_WARNING}`, `allow[1]: ${NAME_HOLE_WARNING}`, `allow[2]: ${STAR_WARNING}`, `allow[2]: ${NAME_HOLE_WARNING}`,
  ]);
  for (const text of ["select * from 'users' where id = 1", "update 'users' set done = 1 where id = 1", "insert into 'audit' values (1)"]) {
    refused(lite, text, 'string as name', SQLITE_NAME_TEXT);
  }
  assert.equal(allows('select \\* from users where id = *', 'select * from users where id = 1'), true);
  assert.equal(allows('select \\* from users where id = *', "select * from users where id = 'a'"), true);
  // The same rule in postgres still matches the string, as postgres reads it as a string and refuses it as a table.
  assert.equal(matchStatementRule(pg("select * from 'users' where id = 1"), 'select \\* from * where id = *', 'postgres'), true);
});

test('sqlite: a star in the arguments of a virtual table gets its own warning, as the module reads them its own way', () => {
  assert.equal(MODULE_HOLE_WARNING, '"*" in the brackets after USING of CREATE VIRTUAL TABLE matches one value, but the module reads its arguments its own way and may take a quoted text there as a name (fts5 reads content = \'users\' as a table); write each argument, or use a regex(...) rule');
  assert.deepEqual(sqlRuleWarnings(['create virtual table t using fts5(a, content = *)', 'create virtual table t using fts5(*)',
    'create virtual table t using fts5(a)', 'select \\* from t join u using (id) where id = *', 'select * from t'], 'sqlite'), [
    `allow[0]: ${MODULE_HOLE_WARNING}`, `allow[1]: ${STAR_WARNING}`, `allow[1]: ${MODULE_HOLE_WARNING}`, `allow[4]: ${STAR_WARNING}`,
  ]);
  assert.equal(moduleHole(splitRule('create virtual table t using fts5(a, content = *)', 'sqlite')), true);
  assert.equal(moduleHole(splitRule('select \\* from t join u using (id) where id = *', 'sqlite')), false);
  assert.equal(moduleHole(splitRule('create virtual table t using fts5(a)', 'sqlite')), false);
  // The warning is for sqlite only: postgres and mysql have no virtual table.
  assert.deepEqual(sqlRuleWarnings(['create virtual table t using fts5(a, content = *)'], 'postgres'), []);
  assert.deepEqual(sqlRuleWarnings(['create virtual table t using fts5(a, content = *)'], 'mysql'), []);
});

test('sqlite: a rule that holds a single-quoted text where sqlite reads a name gets a warning, as it can never match', () => {
  assert.equal(SQLITE_RULE_NAME_WARNING, 'a single-quoted text in this rule stands where sqlite reads a name (a table, a column or an alias), and the reader refuses a statement with it, so this rule can never match; quote the name with "...", backticks or [...]');
  const rules = [
    "select \\* from 'orders' where id = *", "select count(\\*) 'n' from orders", "select \\* from ('orders') where id = *",
    "insert into notes('done') values (1, *)", 'select \\* from orders where id = *', "select \\* from orders where name = 'x' and id = *",
    "select count(\\*) from orders where id in (1, *, 'x') ...", 'select \\* from * where id = *', "select \\* from orders where id = * 'x'",
  ];
  assert.deepEqual(sqlRuleWarnings(rules, 'sqlite'), [
    `allow[0]: ${SQLITE_RULE_NAME_WARNING}`, `allow[1]: ${SQLITE_RULE_NAME_WARNING}`, `allow[2]: ${SQLITE_RULE_NAME_WARNING}`,
    `allow[3]: ${SQLITE_RULE_NAME_WARNING}`, `allow[7]: ${NAME_HOLE_WARNING}`, `allow[8]: ${SQLITE_RULE_NAME_WARNING}`,
  ]);
  // A hole is a value there, as it takes one: 'x' after a hole is an alias, and the statement with it is refused.
  refused(lite, "select * from orders where id = 1 'x'", 'string as name', SQLITE_NAME_TEXT);
  // Postgres and mysql read a single-quoted text as a string: no such warning.
  assert.deepEqual(sqlRuleWarnings(rules.slice(0, 4), 'postgres'), []);
  assert.deepEqual(sqlRuleWarnings(rules.slice(0, 4), 'mysql'), []);
});
