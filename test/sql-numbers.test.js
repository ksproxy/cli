import test from 'node:test';
import assert from 'node:assert/strict';
import postgres from '../src/kinds/postgres/index.js';
import mysql, { mysqlFindings } from '../src/kinds/mysql/index.js';
import { AllowError } from '../src/rules/allowlist.js';
import { validateInventory } from '../src/inventory/inventory.js';
import {
  MAX_STATEMENT_BYTES, headWords, heldStart, judgeFindings, readStatement, splitRule, wordStarts,
} from '../src/kinds/engines/sql.js';

// A number that touches a word: the servers end the number and read the word, the reader took both as one word. The
// reader refuses such a statement, and such a rule, in every dialect.

const DIALECTS = ['postgres', 'mysql', 'sqlite'];
const SHORT = 'number touches a word';
const QUOTE = { postgres: '"..."', mysql: 'backticks', sqlite: '"...", backticks or [...]' };
const reason = (shown, dialect) => `a number that touches a word is not allowed (${shown}): write a space after the number, or, when it is a name, quote it with ${QUOTE[dialect]}`;

// What the reader refuses a text with, or null when it reads it.
function refusal(text, dialect, read = readStatement) {
  try {
    read(text, dialect);
    return null;
  } catch (err) {
    assert.ok(err instanceof AllowError, `${text}: ${err}`);
    return err;
  }
}

// How the servers read a number N with a keyword right after it: K when they end the number and read the keyword, N
// when the keyword is a part of a plain name. Each answer is from reading, not from a run: for MySQL 8.4 and MariaDB
// 11.4 the lexer of both, which read a number the same way (MY_LEX_NUMBER_IDENT, MY_LEX_REAL, MY_LEX_IDENT_SEP and
// MY_LEX_HOSTNAME of sql/sql_lex.cc), and for PostgreSQL before 15 its scan.l and the note of its release 15, which
// splits a number from the letters after it. So digits and letters, hexadecimal and "_" make one name in MySQL; a
// number with a "." or an exponent ends before the letters; and after a name and a ".", or after "@", MySQL reads a
// name. Every other server gives an error for each of these texts: PostgreSQL from 15 ("trailing junk after numeric
// literal", from its release notes) and SQLite ("unrecognized token", from a run of node:sqlite, 3.53.4). For a text
// such as t.1.into the error comes from their grammar only: their lexers give .1, "." and INTO.
// The columns: the number; MySQL where a value stands; MySQL after a name and "."; PostgreSQL in the same two places.
const READINGS = [
  ['42', 'N', 'N', 'K', 'K'],
  ['007', 'N', 'N', 'K', 'K'],
  ['1.5', 'K', 'N', 'K', 'K'],
  ['.5', 'K', 'K', 'K', 'K'],
  ['1.', 'K', 'N', 'K', 'K'],
  ['1e5', 'K', 'N', 'K', 'K'],
  ['1E5', 'K', 'N', 'K', 'K'],
  ['1e+5', 'K', 'N', 'K', 'K'],
  ['1E-5', 'K', 'N', 'K', 'K'],
  ['1.e5', 'K', 'N', 'K', 'N'],
  ['1.E5', 'K', 'N', 'K', 'N'],
  ['1.e+5', 'K', 'N', 'K', 'K'],
  ['1.5e3', 'K', 'N', 'K', 'K'],
  ['1.5e-3', 'K', 'N', 'K', 'K'],
  ['.5e3', 'K', 'K', 'K', 'K'],
  ['.5E+3', 'K', 'K', 'K', 'K'],
  ['1.5.5', 'K', 'N', 'K', 'K'],
  ['1e5.5', 'K', 'N', 'K', 'K'],
  ['0x1', 'N', 'N', 'N', 'N'],
  ['0x1F', 'N', 'N', 'N', 'N'],
  ['0X1f', 'N', 'N', 'N', 'N'],
  ['0x1_F', 'N', 'N', 'N', 'N'],
  ['0b101', 'N', 'N', 'N', 'N'],
  ['0o17', 'N', 'N', 'N', 'N'],
  ['1_000', 'N', 'N', 'N', 'N'],
  ['1_000.5', 'N', 'N', 'K', 'K'],
  ['1_000.e5', 'N', 'N', 'N', 'N'],
  ['1_000e5', 'N', 'N', 'N', 'N'],
];
const KEYWORDS = ['into', 'for', 'union', 'or', 'from', 'INTO', 'For'];
const VALUE_PLACES = ['select ', 'select (', 'select a=', 'select 1,', 'select @a:=', 'select -', 'select +', "select 'a'"];

// Each text of the list: { text, keyword, mysql, postgres }, the two readings.
function glued() {
  return READINGS.flatMap(([number, myValue, myName, pgValue, pgName]) => KEYWORDS.flatMap((keyword) => [
    ...VALUE_PLACES.map((place) => ({ text: `${place}${number}${keyword} x`, keyword, mysql: myValue, postgres: pgValue })),
    { text: `select t.${number}${keyword} x`, keyword, mysql: myName, postgres: pgName },
    // After "@" MySQL and MariaDB read letters, digits, "." and "_" as the name of a variable or a host.
    { text: `select @${number}${keyword} x`, keyword, mysql: 'N', postgres: pgValue },
  ]));
}

test('each text in which a server ends a number and reads a keyword is refused, in all the forms of a number and places', () => {
  const texts = glued();
  assert.equal(texts.length, READINGS.length * KEYWORDS.length * (VALUE_PLACES.length + 2));
  assert.ok(texts.length >= 300, `${texts.length} texts`);
  const plain = { mysql: new Set(), postgres: new Set() };
  for (const { text, keyword, ...readings } of texts) {
    for (const dialect of ['mysql', 'postgres']) {
      const found = refusal(text, dialect);
      // Also where the server reads a plain name, as a name that starts with a digit needs quotes.
      assert.equal(found?.short, SHORT, `${dialect}: ${text}`);
      if (readings[dialect] === 'N') plain[dialect].add(text);
    }
    // sqlite reads no "@", and no server of its dialect reads a keyword in any of these.
    assert.equal(refusal(text, 'sqlite')?.short, text.includes('@') ? 'character not allowed' : SHORT, `sqlite: ${text}`);
    // A space after the number is enough, but for .0x1 and the like, which is .0 and a name for PostgreSQL before 15.
    const spaced = text.replace(new RegExp(`${keyword} x$`), ` ${keyword} x`);
    assert.equal(refusal(spaced, 'mysql')?.short, /\.0[xbo]/i.test(text) ? SHORT : undefined, spaced);
  }
  assert.ok(plain.mysql.size > 0 && plain.postgres.size > 0, 'the list holds the texts that are refused although a server reads a name');
});

test('a "." that ends a number with "_" touches no word: MySQL reads a name, a "." and a name', () => {
  // PostgreSQL before 15 reads INTO in the second one, and it is a word of its own here too.
  assert.deepEqual(readStatement('select * from 2024_01.sales', 'mysql').slice(3), ['2024_01', '.', 'sales']);
  assert.deepEqual(readStatement('select 2024_01.into', 'mysql').slice(1), ['2024_01', '.', 'into']);
  assert.deepEqual(readStatement('select 2024_01.e, 2024_01.e1 from t', 'mysql').slice(1, 8), ['2024_01', '.', 'e', ',', '2024_01', '.', 'e1']);
  assert.equal(refusal('select 2024_01.e1into x', 'mysql').short, SHORT);
});

test('the refusal says what to write, with the quotes of the dialect, and shows at most 20 characters of the number and of the word', () => {
  for (const dialect of DIALECTS) {
    for (const [text, shown] of [
      ['select 1e1into x', '1e1into'], ['select .5INTO x', '.5INTO'], ['select * from 2fa_codes where a = 1', '2fa_codes'],
      ['select 1.5union select 2', '1.5union'], ['select 1.e+1into x', '1.e+1into'], ['select 0x1into x', '0x1into'],
      ['select 1_000into x', '1_000into'], ['select 1.e (2)', '1.e'], [`select 1${'x'.repeat(99)}`, `1${'x'.repeat(20)}`],
      // A long number shows its end, beside the word that touches it.
      [`select ${'1'.repeat(45)}into x`, `${'1'.repeat(20)}into`], [`select 0.${'12345'.repeat(9)}into x`, `${'12345'.repeat(4)}into`],
      // A "." right after a name is no part of the name that needs quotes; any other one is shown.
      ['select * from shop.2fa', '2fa'], ['select * from "shop".2fa_codes', '2fa_codes'], ['select * from shop .2fa', '.2fa'], ['select (.5into)', '.5into'],
    ]) {
      const found = refusal(text, dialect);
      assert.equal(found.message, reason(shown, dialect), `${dialect}: ${text}`);
      assert.equal(found.short, SHORT);
    }
  }
  assert.equal(refusal('select * from `shop`.2fa', 'mysql').message, reason('2fa', 'mysql'));
  assert.equal(refusal('select * from [shop].2fa', 'sqlite').message, reason('2fa', 'sqlite'));
});

test('whole numbers, one letter after a number, and names with digits are read as before', () => {
  const numbers = ['42', '0', '007', '1.5', '.5', '1.', '1e5', '1E+5', '1e-5', '1.e5', '1.5e-3', '.5e3', '0x1F', '0X1f', '0x_1f', '0x1_F', '0xa', '0x509', '0b101', '0o17', '1_000',
    '1_000.5', '1_000.5e1_0', '1.5.2', '1..2'];
  const places = [['select ', ''], ['select (', ')'], ['select a=', ' from t'], ['select 1,', ',2'], ['select -', ';'], ['select ', '\n'], ['select ', '+1'], ['select ', '*2']];
  for (const dialect of DIALECTS) {
    for (const number of numbers) {
      for (const [before, after] of places) assert.equal(refusal(`${before}${number}${after}`, dialect), null, `${dialect}: ${before}${number}${after}`);
      assert.equal(refusal(`select ${number}`, dialect, splitRule), null, `${dialect}: a rule with ${number}`);
    }
    // No keyword has one letter: an interval of QuestDB, a size, an unfinished exponent of plain digits.
    for (const text of ['select a from t sample by 1h', 'select a from t sample by 15m align to calendar', 'select a from t sample by 1M;', 'select (1h)', 'select 1e5h',
      'select 0x1h', 'select 1_000h', 'select 1.h', 'select 1e', 'select 1e+x', 'select 1h.a', 'select 1h&a']) {
      assert.equal(refusal(text, dialect), null, `${dialect}: ${text}`);
    }
    // No keyword starts with "_", and a word that starts with a letter or "_" holds no number.
    for (const text of ['select * from 2024_sales', 'select a from 2024_01_sales', 'select a.2024_q1 from a', 'select 1e5_x', 'select 0x1_x', 'select 1.5_x', 'select 1__0x',
      'select t1, utf8mb4, a1b2, e1, _1into, t1into from t', 'select t.c1, t.e1, db1.t2, t1.e1into, t.e1into, t. e1into, t .e1into', 'select t1e1into']) {
      assert.equal(refusal(text, dialect), null, `${dialect}: ${text}`);
    }
    // What is in quotes is no number.
    for (const text of ['select "1into", "2fa_codes"."1e1into"', "select '1into' = '.5union'"]) assert.equal(refusal(text, dialect), null, `${dialect}: ${text}`);
  }
  assert.equal(refusal('select * from `2fa_codes` where `1into` = 1', 'mysql'), null);
  assert.equal(refusal('select * from [2fa_codes] where `1into` = 1', 'sqlite'), null);
  // The words are those of before.
  assert.deepEqual(readStatement('select 1.5e-3, .5, 1.e5, 1E+5, 2024_sales, 0x1F', 'mysql'), [
    'select', '1', '.', '5e', '-', '3', ',', '.', '5', ',', '1', '.', 'e5', ',', '1e', '+', '5', ',', '2024_sales', ',', '0x1f']);
  assert.deepEqual(readStatement('select 1.5h sample by 1h', 'postgres'), ['select', '1', '.', '5h', 'sample', 'by', '1h']);
  assert.deepEqual(wordStarts('select 1.5, 2h', 'sqlite'), [0, 7, 8, 9, 10, 12]);
});

test('a number with a "." that ends in an unfinished exponent is refused: MySQL, and older MariaDB servers, drop it and read on', () => {
  // From reading their lexer, not from a run: after an e with no digit, MY_LEX_REAL gives the next character alone, in
  // MySQL 8.0 and 8.4 too; MariaDB 10.6 and 11.4 stop with an error. The others read load_file and "(" here, a call that
  // the fixed list did not see.
  for (const text of ['select load_file 1.e(2)', 'select load_file .5e(2)', 'select load_file 1.5E+(2)', 'select a from mysql 1.e.user', 'select 1.e5e(2)', 'select 1.e', 'select .5e-']) {
    for (const dialect of DIALECTS) assert.equal(refusal(text, dialect)?.short, SHORT, `${dialect}: ${text}`);
  }
});

test('a letter after a number is no prefix of a quoted text either', () => {
  for (const dialect of DIALECTS) {
    for (const text of ['select 1u&"x"', "select 1u&'x'", 'select 1.5U&"x"']) assert.equal(refusal(text, dialect)?.short, SHORT, `${dialect}: ${text}`);
    for (const text of ["select 1'x'", "select 1e'x'", "select 1x'41'", 'select 1x"a"', "select 1.5n'x'"]) {
      assert.equal(refusal(text, dialect)?.short, 'prefixed string', `${dialect}: ${text}`);
    }
  }
});

test('sqlite: the number of a parameter ends before the letters after it, so they are refused too', () => {
  // SQLite reads ?1 and UNION here (a run of node:sqlite, 3.53.4).
  assert.equal(refusal('select ?1union select 2', 'sqlite').short, SHORT);
  assert.equal(refusal('select ?1 union select ?2', 'sqlite'), null);
});

const target = (allow, readOnly, block = []) => ({ allow, readOnly, block });

test('a word that a number hid from the fixed refusals, read-only and the block list is refused by the reader, whatever the rules say', () => {
  const numbers = ['1', '1.5', '.5', '1.', '1e1', '1e+1', '1.e1', '1.e+1', '1.5e-1', '.5e1', '0x1', '0b1', '0o1', '1_0', '1_0.5'];
  for (const number of numbers) {
    const texts = [
      `select ${number}into outfile '/srv/x.txt'`, `select a, ${number}into dumpfile '/srv/x.txt' from t`, `select (${number}),${number}INTO outfile '/srv/x.txt'`,
      `set statement long_query_time=${number}for delete from t`, `set statement long_query_time=${number}for select 1 for update`,
      `set statement a=1,b=-${number}For kill 5`, `select ${number}union select a from secrets`, `select a from t where a=${number}or 1=1`,
      `select next ${number}values from s`, `select * from t limit ${number}into @x`,
    ];
    for (const text of texts) {
      for (const rule of ['...', `${text.split(' ')[0]} ...`, 'regex(.*)']) {
        for (const kind of [mysql, postgres]) {
          for (const readOnly of [true, false]) {
            const decision = kind.decide(target([rule], readOnly, ['select a from secrets ...']), text);
            assert.deepEqual([decision.allowed, decision.short, decision.blocked, decision.argv], [false, SHORT, undefined, undefined], `${kind.key}: ${text}`);
          }
        }
      }
    }
  }
  // An import id of QuestDB that starts with a digit needs quotes; the fixed refusal stands then, as before.
  assert.equal(postgres.decide(target(['...'], false), 'copy 55ca24e5ba328050 cancel').short, SHORT);
  // With a space the fixed refusals see the word.
  assert.equal(mysql.decide(target(['...'], false), "select 1e1 into outfile '/srv/x.txt'").short, 'server file');
  assert.equal(mysql.decide(target(['...'], true), 'set statement long_query_time=1e1 for delete from t').short, 'read-only target');
});

test('a rule of the inventory with a number that touches a word is an error that names the rule; numbers beside * and ... are not', () => {
  const entry = (extra) => ({ name: 'shop', host: 'db.internal', database: 'shop', user: 'agent_ro', passwordEnv: 'SHOP_DB_PASSWORD', allow: ['select 1'], ...extra });
  const entries = {
    postgres: (extra) => ({ postgres: [entry(extra)] }),
    mysql: (extra) => ({ mysql: [entry(extra)] }),
    sqlite: (extra) => ({ sqlite: [{ name: 'shop', file: '/srv/shop.db', allow: ['select 1'], ...extra }] }),
  };
  for (const dialect of DIALECTS) {
    const problem = (extra) => {
      try {
        validateInventory(entries[dialect](extra));
        return null;
      } catch (err) {
        return err.message;
      }
    };
    const rule = 'select \\* from 2fa_codes where id = *';
    assert.equal(problem({ allow: ['select 1', rule] }), `${dialect} "shop": allow[1]: ${reason('2fa_codes', dialect)}`);
    assert.equal(problem({ block: [rule] }), `${dialect} "shop": block[0]: ${reason('2fa_codes', dialect)}`);
    assert.equal(problem({ allow: ['select \\* from "2fa_codes" where id = *', 'select 1...', 'select 1.5...', 'select .5 ...', 'select \\* from t limit *', 'select (1,*)', 'select 5*3'] }), null);
  }
  const quoted = 'select \\* from `2fa_codes` where id = *';
  assert.equal(mysql.decide(target([quoted], true), 'select * from `2fa_codes` where id = 7').allowed, true);
});

test('SET STATEMENT: a for that is the name of a variable or a column is not the FOR that ends the settings', () => {
  const held = (text) => heldStart(readStatement(text, 'mysql'));
  // MySQL and MariaDB read a name after "@" and after "." (from reading, not from a run), also with more than one ".".
  for (const text of ['set statement a=@for for delete from t', 'set statement a=@b.for for delete from t', 'set statement a=@b.for.c for delete from t',
    'set statement a=@@for for delete from t', 'set statement a=b.for for delete from t', 'set statement a=@ for delete from t', 'set statement a=1. for delete from t']) {
    assert.equal(held(text), null, text);
    assert.equal(mysql.decide(target(['set ...'], false), text).short, 'set statement', text);
    assert.equal(mysql.decide(target([text], true), text).short, 'read-only target', text);
  }
  assert.equal(held('set statement a=@b, c=d.e for delete from t'), 13);
  assert.equal(held('set statement a=@`for` for delete from t'), 7);
  assert.equal(mysql.decide(target(['set ...'], true), 'set statement a=@b for select c.for, @for from t').allowed, true, 'after FOR they are words of the statement');
});

// What each of these statements is refused for on its own, behind a FOR that is found.
const HELD = [
  ['kill 5', 'server command'], ['shutdown', 'server command'], ['grant all on *.* to a@b', 'server command'], ['set global x = 1', 'server setting'],
  ['delete from t', undefined], ['create definer = current_user() procedure p() select 1', 'server object'],
];

test('SET STATEMENT: a for that starts a name with a "." is not the FOR that ends the settings either, whatever follows it', () => {
  const held = (text) => heldStart(readStatement(text, 'mysql'));
  for (const [statement, short] of HELD) {
    // MySQL and MariaDB read the word before a "." and a letter as a name (scan_ident_middle of sql/sql_lex.cc of MariaDB
    // 10.6 and 11.4, from reading, not from a run), in a value and in the name of a setting.
    for (const settings of ['sql_mode=for.ansi', 'a=for.b', 'for.x=1', 'a=1,for.x=1', 'for.x = for.y', 'a=-for.b', 'a=FOR.b+1', 'a=for.b.c', 'a=for.for', "a='b',c=for.d"]) {
      const text = `set statement ${settings} for ${statement}`;
      assert.equal(held(text), null, text);
      for (const rule of ['set ...', 'set statement ...', 'regex(set .*)', '...']) {
        assert.equal(mysql.decide(target([rule], false), text).short, 'set statement', `${rule}: ${text}`);
        assert.equal(mysql.decide(target([rule], true), text).allowed, false, `${rule}: ${text}`);
      }
      // A rule that writes out every word passes it, but not on a read-only target.
      const written = text.replace('*.*', '\\*.\\*');
      assert.equal(mysql.decide(target([written], false), text).allowed, true, text);
      assert.equal(mysql.decide(target([written], true), text).short, 'read-only target', text);
    }
    // A value that names no for is judged as before, by the statement after FOR.
    assert.equal(mysql.decide(target(['set ...'], false), `set statement a=f.b,c=b.\`for\` for ${statement}`).short, short, statement);
  }
});

test('SET STATEMENT: the statement after FOR begins with a word of letters or with "(", as every statement does, else the FOR is none', () => {
  const held = (text) => heldStart(readStatement(text, 'mysql'));
  for (const after of ['. ansi', '.5', '=', '= 1', ', b = 1', '+ 1', '- 1', '* 2', '/ 2', '%', '!', '|| 1', '& 1', '^ 1', '~ 1', ': x', ':= 1', ']', '{ x }', '}', '?', '@ x', '@@x', '< 1', '> 1',
    '5', '0x1', '2024_sales', '1h', 't1', 'a_b', '_x', "'x'", '"x"', '`x`', ')']) {
    for (const tail of ['', ' for kill 5']) assert.equal(held(`set statement a=1 for ${after}${tail}`), null, after + tail);
    assert.equal(mysql.decide(target(['set ...'], false), `set statement a=1 for ${after} for kill 5`).short, 'set statement', after);
  }
  // Every way to start a statement in MariaDB still gives the place after FOR.
  for (const after of ['select 1', 'SELECT * from t for update', '(select 1) union (select 2)', '((select 1))', '(\nselect 1)', 'with x as (select 1) select * from x', 'values (1)', 'table t',
    'insert into t values (1)', 'update t set a = 1', 'delete from t', 'replace t values (1)', 'show tables', 'explain select 1', 'analyze table t', 'call p()', 'do 1', 'set @a = 1',
    'set statement b=2 for select 1', 'begin not atomic end', 'case 1 when 1 then end case', 'if 1 then end if', 'load data infile \'x\' into table t', 'signal sqlstate \'45000\'']) {
    const words = readStatement(`set statement a=1, b='x' for ${after}`, 'mysql');
    assert.equal(heldStart(words), 10, after);
    assert.equal(words[9], 'for');
  }
  assert.equal(mysql.decide(target(['set statement sql_mode = * for ...'], true), "set statement sql_mode='' for (select a from t)").allowed, true);
});

test('CREATE: an as that is the host of a DEFINER is not the AS that ends the kind of the object', () => {
  const object = (text) => judgeFindings(mysqlFindings(readStatement(text, 'mysql')), []).refusal?.short;
  for (const host of ['as', 'b.as', 'as.b', 'b']) {
    assert.equal(object(`create definer=a@${host} procedure p() select 1`), 'server object', host);
    assert.equal(object(`create definer=a@${host} view v as select user from t`), undefined, host);
  }
  assert.deepEqual(headWords(readStatement('create definer=a@as view v as select user', 'mysql')), ['create', 'definer', '=', 'a', '@', 'as', 'view', 'v']);
});

test('CREATE and ALTER: the empty brackets of a DEFINER = CURRENT_USER() do not end the part that names the kind of the object', () => {
  const object = (text) => judgeFindings(mysqlFindings(readStatement(text, 'mysql')), []).refusal?.short;
  const kinds = ['user', 'role', 'function', 'procedure', 'event', 'trigger', 'server', 'tablespace', 'logfile', 'instance', 'resource', 'aggregate function'];
  // CURRENT_ROLE is a user of a DEFINER in MariaDB. MySQL and MariaDB take the brackets as optional, also with spaces
  // (from reading their grammar, not from a run).
  const users = ['current_user()', 'CURRENT_USER ( )', 'current_user\n(\t)', 'current_role()', 'Current_Role( )', 'current_user', 'a@as', 'a@ as', "'a'@as", "'a'@'as'",
    '`a`@`b`', '"a"@b.as', 'a'];
  const before = ['', 'or replace ', 'algorithm = merge ', 'or replace algorithm=undefined '];
  const after = ['', 'sql security definer ', 'sql security invoker '];
  for (const user of users) {
    for (const start of before) {
      for (const end of after) {
        for (const equals of ['=', ' = ']) {
          const lead = `${start}definer${equals}${user} ${end}`;
          for (const kind of kinds) {
            for (const verb of ['create', 'ALTER']) assert.equal(object(`${verb} ${lead}${kind} x (a int) returns int`), 'server object', `${verb} ${lead}${kind}`);
          }
          // A view is no such object, and the words after its AS or its bracket are not the kind of it.
          for (const view of ['view v as select user, role from t', 'view v (user, role) as select 1, 2', 'view v as (select event from t)']) {
            assert.equal(object(`create ${lead}${view}`), undefined, `create ${lead}${view}`);
          }
        }
      }
    }
  }
  assert.equal(object("set statement sql_mode = '' for create definer = current_user() event e on schedule every 1 day do select 1"), 'server object');
  // Such a rule names the kind where the statement has it, after the brackets.
  const text = 'create definer = current_user() procedure p() select 1';
  assert.equal(mysql.decide(target(['create ...'], false), text).short, 'server object');
  assert.equal(mysql.decide(target(['create definer = current_user() ...'], false), text).short, 'server object');
  assert.equal(mysql.decide(target(['create definer = current_user() procedure p ...'], false), text).allowed, true);
});

test('headWords: no other bracket is passed over, so every other statement keeps the words it had', () => {
  for (const text of [
    'create table t (a int, role int)', 'create table t (a varchar(80) default (current_user()), role int)', 'create view v as select current_user() user',
    'create view v as select 1 from t where definer = current_user() or role = 1', 'alter table t alter a set default current_user(), add column role int',
    'create definer = current_user(1) procedure p() select 1', 'create definer = current_user(() procedure p() select 1', 'create definer = user() procedure p() select 1',
    'create definer = (current_user()) procedure p() select 1', 'create definer current_user() procedure p() select 1', 'create current_user() procedure p()',
    'create x = current_user() procedure p()', 'create policy p on t to current_user () user', 'create definer = current_user(',
  ]) {
    for (const dialect of ['mysql', 'postgres']) {
      const words = readStatement(text, dialect);
      assert.deepEqual(headWords(words), words.slice(0, words.findIndex((word) => word === '(' || word === 'as')), text);
    }
  }
  assert.deepEqual(headWords(readStatement('create definer = current_user() view v (a) as select 1', 'mysql')), ['create', 'definer', '=', 'current_user', '(', ')', 'view', 'v']);
});

test('a statement of the longest length is read in one pass, whatever its numbers', () => {
  const fill = (piece, end = '') => `select ${piece.repeat(Math.floor((MAX_STATEMENT_BYTES - 7 - end.length) / piece.length))}${end}`;
  for (const piece of ['1', '1.', '.1', '1_', '1_1', '1e1.', '1.e1+', '0x1 ', '1e+', '1_1.', '0xf_', '1h.']) {
    for (const dialect of DIALECTS) {
      for (const end of ['', 'into']) {
        const found = refusal(fill(piece, end), dialect);
        assert.ok(found === null || [SHORT, 'character not allowed'].includes(found.short), `${dialect}: ${piece}...${end}: ${found}`);
      }
    }
  }
  assert.equal(refusal(fill('1', 'into'), 'mysql').message.length < 200, true);
});
