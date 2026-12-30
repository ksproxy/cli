import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import postgres from '../src/kinds/postgres/index.js';
import mysql from '../src/kinds/mysql/index.js';
import sqlite from '../src/kinds/sqlite/index.js';
import { blockWarnings } from '../src/rules/block.js';
import {
  blockedStatement, blockRuleWarnings, checkSqlBlock,
} from '../src/kinds/engines/sql-service.js';
import {
  CAPITALS_WARNING, MODULE_HOLE_WARNING, NAME_HOLE_WARNING, NUMBER_NAME_WARNING, SQLITE_RULE_NAME_WARNING, STAR_WARNING, WIDE_WARNING,
  matchSqlWords, matchStatementRule, namedStatementWords, patternCapitals, patternNumberName, readStatement, splitRule, statementTokens,
} from '../src/kinds/engines/sql.js';
import { InventoryError, validateInventory } from '../src/inventory/inventory.js';
import { reviewRoute } from '../src/server/tools.js';
import { main } from '../src/cli/cli.js';
import { fakeProcess } from './start-helpers.js';
import { CONFIG_KEY, sqliteWorld } from './sqlite-helpers.js';
import { steady } from './steady.js';

// The block list of the three SQL kinds: a statement that a block rule matches is refused right after the reader, before
// the fixed lists, read-only and the rules, and never goes to a reviewer. A block rule sees the words that an allow rule
// sees, and matches them as an allow rule does; it names nothing.

const REVIEWERS = { r1: { baseUrl: 'https://review.example.com/v1', model: 'm' } };
const world = sqliteWorld('ks-sql-block-');
const ENTRIES = {
  postgres: {
    name: 'shop', host: 'db.internal', database: 'shop', user: 'agent_ro', passwordEnv: 'SHOP_DB_PASSWORD',
  },
  mysql: {
    name: 'shop', host: 'db.internal', database: 'shop', user: 'agent_ro', passwordEnv: 'SHOP_DB_PASSWORD',
  },
  sqlite: { name: 'shop', file: world.file },
};
const KIND = { postgres, mysql, sqlite };
const DIALECTS = ['postgres', 'mysql', 'sqlite'];
// The target of a kind, as start records it: a sqlite file of this machine gets its protected list.
function target(dialect, extra) {
  const entry = { ...ENTRIES[dialect], ...extra };
  if (entry.block === undefined) delete entry.block;
  const validated = validateInventory({ reviewers: REVIEWERS, [dialect]: [entry] })[dialect][0];
  return dialect === 'sqlite' ? { ...validated, protected: [] } : validated;
}
const decideOnce = (dialect, extra, text) => KIND[dialect].decide(target(dialect, extra), text, world.env);
const decideOn = (dialect, extra, text) => steady(() => decideOnce(dialect, extra, text));
const decideReady = (dialect, ready, text) => steady(() => KIND[dialect].decide(ready, text, world.env));
const label = (dialect) => `${dialect} "shop"`;
const fails = (dialect, extra, message) => assert.throws(() => target(dialect, extra), (err) => {
  assert.ok(err instanceof InventoryError, err.message);
  assert.equal(err.message, message);
  return true;
});
const blockedBy = (n, rule) => ({
  allowed: false, blocked: true, reason: `refused for this target by the rule block[${n}]: ${rule}`, short: 'blocked',
});
// A decision without argv, the words that every decision of these kinds carries but a blocked one.
const bare = (decision) => {
  const { argv, ...rest } = decision;
  return rest;
};
// A regex rule that takes longer than the match limit of 100 ms on SLOW_TEXT.
const SLOW = 'regex(select .*.*.*.*.*.*.*.*.*.*.*.*x)';
const SLOW_TEXT = `select '${'a'.repeat(990)}'`;

test('validate: block is a list of rules on the target, [] when left out; a rule the reader refuses is an inventory error', () => {
  for (const dialect of DIALECTS) {
    assert.deepEqual(target(dialect, {}).block, []);
    assert.deepEqual(target(dialect, { block: [] }).block, []);
    assert.deepEqual(target(dialect, { block: ['delete ...', 'regex(.*orders.*)'] }).block, ['delete ...', 'regex(.*orders.*)']);
    for (const value of ['any', 'delete ...', null, {}, 3]) fails(dialect, { block: value }, `${label(dialect)}: block: must be a list of rules`);
    fails(dialect, { block: ['delete ...', 7] }, `${label(dialect)}: block[1]: a rule must be a string`);
    // A word rule is split by the reader of the kind, as an allow rule is: what it refuses there is refused here too,
    // so that no block rule silently matches nothing.
    const reader = [
      ['delete from orders -- all', `a comment is refused in a ${dialect} statement`],
      ['delete /* x */ from orders', `a comment is refused in a ${dialect} statement`],
      ['select \\d', 'a backslash is refused outside a quoted string: the database client reads it as its own command'],
      ['select $1', '"$" is refused outside a quoted string'],
      ['... delete', '"..." must be the last word of the rule: ... delete'],
      ['delete from t; drop table t', 'only one statement is allowed: ";" can only be at the end'],
      ["select 'a", "the quote ' is not closed"],
    ];
    for (const [rule, message] of reader) fails(dialect, { block: ['select ...', rule] }, `${label(dialect)}: block[1]: ${message}`);
    // The same text as an allow rule gives the same message after block[N] as after allow[N].
    for (const [rule] of reader) {
      let allowMessage;
      try {
        target(dialect, { allow: [rule] });
      } catch (err) {
        allowMessage = err.message;
      }
      assert.ok(allowMessage.startsWith(`${label(dialect)}: allow[0]: `), allowMessage);
      fails(dialect, { block: [rule] }, allowMessage.replace('allow[0]', 'block[0]'));
    }
    // A regex rule is checked as every regex rule is.
    fails(dialect, { block: ['regex(a(b)'] }, `${label(dialect)}: block[0]: regex does not compile: Invalid regular expression: /a(b/: Unterminated group`);
  }
  // Each dialect refuses its own forms: an escape string in postgres, a # comment in mysql.
  fails('postgres', { block: ["select E'x'"] }, `${label('postgres')}: block[0]: an escape string (E'...') is refused; write a plain quoted string`);
  fails('mysql', { block: ['delete from t # x'] }, `${label('mysql')}: block[0]: a comment is refused in a mysql statement`);
  assert.deepEqual(target('postgres', { block: ['delete from t # x'] }).block, ['delete from t # x'], '# is a word in postgres');
  // checkSqlBlock gives the list as checkBlock does.
  assert.deepEqual(checkSqlBlock({}, 'x', 'postgres'), []);
  assert.deepEqual(checkSqlBlock({ block: ['regex(.*)', 'delete ...'] }, 'x', 'sqlite'), ['regex(.*)', 'delete ...']);
});

test('matchStatementRule: the plain matcher of a word rule, which matches exactly when the allow matcher matches', () => {
  const texts = [
    'select * from orders where id = 42', 'select * from orders where id = -1.5', "select * from orders where id = 'a b'",
    'select * from orders where id = id', 'delete from orders', 'DELETE FROM Orders where id = 1', 'select count(*) from orders',
  ];
  const rules = [
    'select \\* from orders where id = *', 'select \\* ...', 'delete from orders ...', 'delete from orders', 'select count(\\*) from orders',
    'select * ...', '...', 'select \\* from orders where id = * ...',
  ];
  for (const dialect of DIALECTS) {
    for (const text of texts) {
      const words = readStatement(text, dialect);
      for (const rule of rules) {
        assert.equal(matchStatementRule(words, rule, dialect), namedStatementWords(words, rule, dialect) !== null, `${dialect}: ${rule} on ${text}`);
      }
    }
  }
  assert.equal(matchStatementRule(readStatement('select * from orders where id = 42', 'postgres'), 'select \\* from orders where id = *', 'postgres'), true);
  assert.equal(matchStatementRule(readStatement('select * from orders where id = id', 'postgres'), 'select \\* from orders where id = *', 'postgres'), false);
});

test('block wins: over a matching rule, a rule that names a word, a write on a read-write target, and review; never reviewed', () => {
  for (const dialect of DIALECTS) {
    // A matching rule.
    assert.deepEqual(decideOn(dialect, { allow: ['select ...'] }, 'select * from orders').allowed, true);
    const matching = decideOn(dialect, { allow: ['select ...'], block: ['select \\* from orders'] }, 'select * from orders');
    // Exactly the refusal of the block list: no argv, which only a call that may go to a reviewer needs.
    assert.deepEqual(matching, blockedBy(0, 'select \\* from orders'));
    assert.equal(Object.hasOwn(matching, 'unmatched'), false);
    assert.equal(Object.hasOwn(matching, 'run'), false);
    // A read-write target with a rule that allows a delete.
    const rw = { readOnly: false, allow: ['delete from orders where id = *'] };
    assert.equal(decideOn(dialect, rw, 'delete from orders where id = 5').allowed, true);
    assert.deepEqual(bare(decideOn(dialect, { ...rw, block: ['regex(.*orders.*)', 'delete ...'] }, 'delete from orders where id = 5')), blockedBy(0, 'regex(.*orders.*)'));
    // The block list comes before read-only: a blocked write gets the block text.
    assert.deepEqual(bare(decideOn(dialect, { allow: ['delete ...'], block: ['delete ...'] }, 'delete from orders')), blockedBy(0, 'delete ...'));
    // Review: a statement that no rule allows goes to the reviewer, but not when a block rule matches it.
    const reviewed = { allow: ['select 1'], review: { reviewer: 'r1', policy: 'reads only' } };
    const unmatched = decideOn(dialect, reviewed, 'select 2');
    assert.deepEqual(reviewRoute(dialect, unmatched, true), { argv: ['select', '2'] });
    const blocked = decideOn(dialect, { ...reviewed, block: ['select *'] }, 'select 2');
    assert.deepEqual(bare(blocked), blockedBy(0, 'select *'));
    assert.equal(reviewRoute(dialect, blocked, true), null);
  }
  // A rule that names a word of the fixed list passes it; a block rule still refuses the statement first.
  const named = [
    ['postgres', 'select pg_sleep(*)', 'select pg_sleep(1)'],
    ['mysql', 'select sleep(*)', 'select sleep(1)'],
    ['sqlite', 'pragma user_version = *', 'pragma user_version = 1'],
  ];
  for (const [dialect, rule, text] of named) {
    const extra = { readOnly: false, allow: [rule] };
    assert.equal(decideOn(dialect, extra, text).allowed, true, `${dialect}: ${text}`);
    assert.deepEqual(bare(decideOn(dialect, { ...extra, block: ['regex(.*sleep.*)', rule] }, text)), blockedBy(dialect === 'sqlite' ? 1 : 0, dialect === 'sqlite' ? rule : 'regex(.*sleep.*)'));
  }
  // What the run would need is never given to a blocked statement: LOCAL INFILE in mysql, no -safe in sqlite.
  const load = { readOnly: false, allow: ["load data local infile 'a.csv' into table t"] };
  assert.deepEqual(decideOn('mysql', load, "load data local infile 'a.csv' into table t").run, { localInfile: true });
  const loadBlocked = decideOn('mysql', { ...load, block: ['load ...'] }, "load data local infile 'a.csv' into table t");
  assert.deepEqual(bare(loadBlocked), blockedBy(0, 'load ...'));
  const vacuum = { readOnly: false, allow: ['vacuum'] };
  assert.deepEqual(decideOn('sqlite', vacuum, 'vacuum').run, { withoutSafe: true });
  assert.deepEqual(bare(decideOn('sqlite', { ...vacuum, block: ['vacuum ...'] }, 'vacuum')), blockedBy(0, 'vacuum ...'));
});

test('order: the reader, the one line of a sqlite dot command and the guard of a sqlite file come before the block list', () => {
  const all = { allow: ['select ...'], block: ['...'] };
  for (const dialect of DIALECTS) {
    assert.deepEqual(decideOn(dialect, all, 'select 1 -- x'), { allowed: false, reason: `a comment is refused in a ${dialect} statement`, short: 'comment' });
    assert.deepEqual(decideOn(dialect, all, 'select 1; select 2'), { allowed: false, reason: 'only one statement is allowed: ";" can only be at the end', short: 'more than one statement' });
    assert.deepEqual(bare(decideOn(dialect, all, 'select 1;')), blockedBy(0, '...'));
  }
  assert.equal(decideOn('sqlite', all, 'select 1\n.tables').short, 'dot command');
  assert.deepEqual(bare(decideOn('sqlite', all, '.tables')), blockedBy(0, '...'));
  const guarded = { ...target('sqlite', all), protected: [world.data] };
  assert.equal(steady(() => sqlite.decide(guarded, 'select 1', world.env)).short, 'ksproxy files');
});

test('a slow regex block rule counts as matching, and so does a regex block rule on a statement longer than 1000 characters', () => {
  for (const dialect of DIALECTS) {
    const slow = decideOnce(dialect, { allow: ['select ...'], block: ['delete ...', SLOW] }, SLOW_TEXT);
    assert.deepEqual(bare(slow), {
      allowed: false, blocked: true, reason: `refused for this target: the rule block[1] "${SLOW}" timed out after 100 milliseconds on this command, so it counts as matching`, short: 'blocked',
    });
    const long = `select '${'a'.repeat(1000)}'`;
    assert.deepEqual(bare(decideOn(dialect, { allow: ['select ...'], block: ['regex(delete .*)'] }, long)), {
      allowed: false, blocked: true, reason: 'refused for this target: the command is longer than 1000 characters, so the rule block[0] "regex(delete .*)" counts as matching', short: 'blocked',
    });
    // A word rule is tried on a statement of any length.
    assert.equal(decideOn(dialect, { allow: ['select ...'], block: ['delete ...'] }, long).allowed, true);
  }
});

// The statements, allow lists and block lists of the table, by dialect.
const STATEMENTS = [
  'select * from orders where id = 42', 'select * from orders where id = id', 'SELECT count(*) FROM Orders', 'delete from orders',
  'delete from orders where id = -1', "update orders set status = 'paid' where id = 7", 'select 2', 'show tables', 'drop table orders',
  'with x as (delete from orders returning *) select * from x', 'select pg_sleep(1)', 'select sleep(1)', 'pragma user_version = 1', 'vacuum',
  "load data local infile 'a.csv' into table t", "copy orders to '/tmp/x'", 'select 1 -- x', '', SLOW_TEXT,
];
const ALLOWS = [
  [], ['select ...'], ['select \\* from orders where id = *', 'delete from orders where id = *', 'regex(.*)'],
  ['select pg_sleep(*)', 'select sleep(*)', 'pragma user_version = *', 'vacuum', "load data local infile 'a.csv' into table t", "copy orders to '/tmp/x'"],
  ['regex(update .*)', 'drop table orders', 'show tables', 'with ...'],
];
const BLOCKS = [
  ['delete ...', 'regex(.*orders.*)'], ['...'], ['select \\* from orders where id = *'], ['regex(drop .*)', 'regex(.*sleep.*)'], ['select *', 'vacuum'],
];

test('only narrower: without block, or with [], every decision, warning and note is as before; with it, blocked or the same', () => {
  for (const dialect of DIALECTS) {
    for (const readOnly of [true, false]) {
      for (const allow of ALLOWS) {
        for (const review of [undefined, { reviewer: 'r1', policy: 'p' }]) {
          const base = { allow, readOnly, review };
          const without = target(dialect, base);
          const { block, ...withoutBlock } = without;
          assert.deepEqual(block, []);
          // (a) no list, an empty list and a missing key decide, warn and tell the agent the same.
          const unset = { ...withoutBlock };
          for (const other of [unset, { ...without, block: [] }]) {
            assert.deepEqual(KIND[dialect].ruleWarnings(other), KIND[dialect].ruleWarnings(without));
            assert.equal(KIND[dialect].agentSection(other), KIND[dialect].agentSection(without));
          }
          for (const text of STATEMENTS) {
            const before = decideReady(dialect, unset, text);
            assert.deepEqual(decideReady(dialect, without, text), before);
            for (const blockList of BLOCKS) {
              const after = decideReady(dialect, { ...without, block: blockList }, text);
              // (b) refused with the block text and never reviewed, or decided exactly as without the list.
              if (after.blocked === true) {
                assert.equal(after.allowed, false);
                assert.equal(after.short, 'blocked');
                assert.match(after.reason, /^refused for this target/);
                assert.equal(Object.hasOwn(after, 'unmatched'), false);
                assert.equal(Object.hasOwn(after, 'run'), false);
                assert.equal(reviewRoute(dialect, after, true), null);
              } else {
                assert.deepEqual(after, before, `${dialect}: ${text} with ${JSON.stringify(blockList)}`);
              }
            }
          }
        }
      }
    }
  }
});

test('only narrower: the rule ... blocks every statement that the reader reads, whatever allow holds', () => {
  // The rule ... blocks every statement that the reader reads, whatever allow holds.
  for (const dialect of DIALECTS) {
    for (const text of STATEMENTS) {
      const decision = decideOn(dialect, { allow: [], block: ['...'] }, text);
      const read = (() => {
        try {
          readStatement(text, dialect);
          return true;
        } catch {
          return false;
        }
      })();
      assert.equal(decision.blocked === true, read, `${dialect}: ${text}`);
    }
  }
});

test('the notes for the agent: one line after the allowed statements, only for a list that is not empty', () => {
  for (const dialect of DIALECTS) {
    const notes = KIND[dialect].agentSection(target(dialect, { allow: ['select ...'], block: ['delete ...', 'regex(.*orders.*)'] }));
    const lines = notes.split('\n');
    const at = lines.indexOf('- Allowed statements: select ...');
    assert.ok(at > 0, notes);
    assert.equal(lines[at + 1], '- Block rules: delete ...; regex(.*orders.*) (a statement that matches one is refused whatever is allowed, and is never sent to a reviewer)');
    assert.equal(KIND[dialect].agentSection(target(dialect, { allow: ['select ...'] })).includes('Blocked'), false);
    assert.equal(KIND[dialect].agentSection(target(dialect, { allow: ['select ...'], block: [] })).includes('Blocked'), false);
  }
});

test('the warnings: a slow block rule, a block word rule that can never match, and an allow rule that a block rule makes dead', () => {
  for (const dialect of DIALECTS) {
    const warnings = (allow, block) => KIND[dialect].ruleWarnings(target(dialect, { allow, block, readOnly: false }));
    assert.deepEqual(warnings(['select 1'], [SLOW]), ['block[0]: this pattern can be very slow on some inputs']);
    // A block rule with a bare star after select, or a star where only a name stands, never blocks what it seems to.
    assert.deepEqual(warnings(['select 1'], ['select * from orders', 'delete from * ...']), [`block[0]: ${STAR_WARNING}`, `block[1]: ${NAME_HOLE_WARNING}`]);
    // A wide pattern only blocks more: no warning for a block rule.
    assert.deepEqual(warnings(['select 1'], ['regex(.*orders.*)']), []);
    assert.deepEqual(warnings(['select 1'], ['regex(.*orders.*)']).includes(`block[0]: ${WIDE_WARNING}`), false);
    // A dead allow rule.
    assert.deepEqual(warnings(['delete from orders where id = *', 'select 1'], ['drop ...', 'delete ...']), [
      'allow[0]: this rule never allows anything: block[1] refuses every command it matches',
    ]);
    assert.deepEqual(warnings(['select \\* from orders where id = *'], ['select \\* from orders where id = *']), [
      'allow[0]: this rule never allows anything: block[0] refuses every command it matches',
    ]);
    assert.deepEqual(warnings(['select \\* from orders where id = *'], ['select \\* from orders where id = * ...', 'select \\* from * ...']), [
      `block[1]: ${NAME_HOLE_WARNING}`,
      'allow[0]: this rule never allows anything: block[0] refuses every command it matches',
    ]);
    assert.deepEqual(warnings(['regex(select .*)'], ['regex(select .*)']), [
      `allow[0]: ${WIDE_WARNING}`,
      'allow[0]: this rule never allows anything: block[0] refuses every command it matches',
    ]);
    // A star of a block rule is one value, never a name: select * does not block select a, so no warning there.
    assert.deepEqual(warnings(['select a', 'select a from t'], ['select *', 'select * ...']), [`block[0]: ${STAR_WARNING}`, `block[1]: ${STAR_WARNING}`]);
    // A star never covers a literal value either, however sure it looks: no warning when not sure.
    assert.deepEqual(warnings(['select 1 from t'], ['select * from t']), [`block[0]: ${STAR_WARNING}`]);
    // A regex block rule covers nothing in the test of words.
    assert.deepEqual(warnings(['delete from orders'], ['regex(delete .*)']), []);
  }
  // The warnings of sqlite only: a single-quoted text where sqlite reads a name, a star in the arguments of a module.
  const lite = (block) => sqlite.ruleWarnings(target('sqlite', { allow: ['select 1'], block, readOnly: false }));
  assert.deepEqual(lite(["drop table 'orders'"]), [`block[0]: ${SQLITE_RULE_NAME_WARNING}`]);
  assert.deepEqual(lite(['create virtual table t using fts5(a, *)']), [`block[0]: ${MODULE_HOLE_WARNING}`]);
  // The warnings of allow come first, as before; then those of block.
  assert.deepEqual(postgres.ruleWarnings(target('postgres', { allow: ['select * from t', 'delete from t'], block: [SLOW, 'select * ...'] })), [
    `allow[0]: ${STAR_WARNING}`,
    'allow[1]: this rule never allows anything: set "readOnly": false on the target',
    `block[1]: ${STAR_WARNING}`,
    'block[0]: this pattern can be very slow on some inputs',
    'allow[0]: this rule never allows anything: block[1] refuses every command it matches',
  ]);
  assert.deepEqual(blockRuleWarnings({ allow: ['select 1'], block: [] }, 'postgres'), []);
});

// The case of the owner's report: a regex block rule with capitals blocks no bare word, and start and check warn.
test('the capitals warning: a regex block rule with DELETE in capitals blocks nothing bare, and start and check warn', async () => {
  const extra = {
    readOnly: false, allow: ['select ...', 'delete from orders where id = *'], block: ['regex(DELETE FROM orders.*)', 'regex(.*DROP.*)'],
  };
  for (const dialect of DIALECTS) {
    assert.equal(decideOn(dialect, extra, 'DELETE FROM orders where id = 1').allowed, true, dialect);
    assert.deepEqual(KIND[dialect].ruleWarnings(target(dialect, extra)), [`block[0]: ${CAPITALS_WARNING}`, `block[1]: ${CAPITALS_WARNING}`]);
    // Written in lower case, the same rules block, with no warning.
    const lower = { ...extra, block: ['regex(delete from orders.*)', 'regex(.*drop.*)'] };
    assert.deepEqual(bare(decideOn(dialect, lower, 'DELETE FROM orders where id = 1')), blockedBy(0, 'regex(delete from orders.*)'));
    assert.deepEqual(KIND[dialect].ruleWarnings(target(dialect, lower)), []);
  }
  // A capital still matches a quoted text, which is why it is a warning and not an inventory error.
  assert.equal(decideOn('postgres', { allow: ['select ...'], block: ['regex(.*SECRET.*)'] }, "select 'SECRET'").blocked, true);
  assert.equal(CAPITALS_WARNING, 'the statement is matched in lower case outside quotes, so the capital letters of this pattern match only inside a quoted text; write the words in lower case');
  // ksproxy check prints it, as start does (both print ruleWarnings of the kind).
  const file = path.join(world.env[CONFIG_KEY], 'inventory.json');
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, JSON.stringify({ postgres: [{ ...ENTRIES.postgres, ...extra }] }));
  const proc = fakeProcess();
  const code = await main(['check', 'pg', 'shop', 'DELETE FROM orders where id = 1'], world.env, { process: proc });
  assert.equal(code, 0);
  assert.equal(proc.stdout.text, 'ALLOWED by rule: delete from orders where id = *\n');
  assert.equal(proc.stderr.text, [0, 1].map((n) => `WARN postgres "shop": block[${n}]: ${CAPITALS_WARNING}\n`).join(''));
});

test('patternCapitals: a capital letter written outside a quoted part and outside a (?i: group, as a literal or in a class that leaves out its small letter', () => {
  const warned = [
    'DELETE FROM orders.*', '.*DROP.*', 'delete from Orders', '.*[A-Z]+.*', '.*[A-Z0-9_]+.*', '.*[ABC].*', '.*[A-Za-ce-z].*', '.*[\\x41-Z].*',
    // A letter written as a code.
    '.*\\x41.*', '\\x44elete .*', '.*\\u0044rop.*',
    // An escape that is not a class: with no flag u, \P, \A and \p{Lu} match the letters as written.
    '.*\\P{L}.*', '\\Abc', '\\p{Lu}', '\\k<Name>', '[\\B]',
    // After a quoted part, after an alternation, outside a (?i: group, in a (?-i: group, a letter that is not ASCII.
    "select 'a' , B", "select 'a|B", '(?i:drop) TABLE', '(?i:(?-i:DROP))', '(?s-m:DROP)', '(?i:x)DROP', '.*É.*',
    // A quote of another dialect: a backtick or a square bracket is no quote in postgres.
    '.*`Orders`.*', '.*\\[Orders\\].*',
    // With no flag u, [] is an empty class, and the A after it a literal.
    '[]A]',
  ];
  const quiet = [
    'delete from orders.*', '.*\\S+\\W\\D\\B.*', '.*\\d\\w\\s\\b.*', "select 'SECRET'", '.*"Orders".*', "select .* where a = 'X'",
    '(?i:.*DROP.*)', '(?:delete|drop) .*', '(?<=x)y', '(?i-s:DROP)', '(?im:DROP)', '.*[A-Za-z_]+.*', '[a-zA-Z0-9]+', '.*[^A-Z].*', '[^A-Za-z ]+', '.*[A-z].*', '[Aa]', '.*\\cJ.*', '.*\\u00e9.*',
    '(?<Name>x)\\k<Name>', '.*\\x61.*', '\\101', "'[A-Z]+'", "'A'|'B'", '.*\\u{41}.*',
  ];
  for (const source of warned) assert.equal(patternCapitals(source, 'postgres'), true, source);
  for (const source of quiet) assert.equal(patternCapitals(source, 'postgres'), false, source);
  // The quotes of each dialect: a backtick in mysql and sqlite, a square bracket in sqlite.
  assert.equal(patternCapitals('.*`Orders`.*', 'mysql'), false);
  assert.equal(patternCapitals('.*`Orders`.*', 'sqlite'), false);
  assert.equal(patternCapitals('.*\\[Orders\\].*', 'sqlite'), false);
  assert.equal(patternCapitals('.*\\[Orders\\].*', 'mysql'), true);
  assert.equal(patternCapitals('.*\\[x\\] Orders.*', 'sqlite'), true);
  assert.equal(patternCapitals('.*\\[x] Orders.*', 'sqlite'), true);
  // What the warning claims: a capital outside a quoted part never meets a bare word, inside one it may.
  for (const dialect of DIALECTS) {
    const sees = (block, text) => decideOn(dialect, { readOnly: false, allow: ['...'], block }, text).blocked === true;
    assert.equal(sees(['regex(.*[A-Z]+.*)'], 'DROP TABLE orders'), false);
    assert.equal(sees(['regex(.*[A-Z]+.*)'], 'select "Orders"'), true);
    assert.equal(sees(['regex(.*\\P{L}.*)'], "select 'P{L}'"), true);
    assert.equal(sees(['regex(.*\\P{L}.*)'], 'select 1'), false);
  }
  // No warning for a word rule: its words are made lower case as the statement's are.
  assert.deepEqual(postgres.ruleWarnings(target('postgres', { allow: ['select 1'], block: ['DELETE FROM orders ...'] })), []);
});

// The reader takes a name such as 2fa_codes only in quotes, so a pattern that writes it without them may be dead.
test('the warning for a name that starts with digits and letters: a regex block rule that writes it without quotes, at start and check', async () => {
  const NAME = { postgres: '"2fa_codes"', mysql: '`2fa_codes`', sqlite: '[2fa_codes]' };
  const rule = 'regex(select .* from 2fa_codes.*)';
  for (const dialect of DIALECTS) {
    const extra = { allow: ['select ...'], block: [rule, 'regex(.*2fa_codes.*)', 'regex(select .* from 2FA_codes.*)'] };
    const text = `select * from ${NAME[dialect]} where a = 1`;
    // The first rule does not see the name in quotes, the second one does: why this is a warning and not an inventory error.
    assert.equal(decideOn(dialect, { ...extra, block: [rule] }, text).allowed, true, dialect);
    assert.equal(decideOn(dialect, extra, text).reason, 'refused for this target by the rule block[1]: regex(.*2fa_codes.*)', dialect);
    assert.deepEqual(KIND[dialect].ruleWarnings(target(dialect, extra)), [
      `block[0]: ${NUMBER_NAME_WARNING}`, `block[1]: ${NUMBER_NAME_WARNING}`, `block[2]: ${CAPITALS_WARNING}`, `block[2]: ${NUMBER_NAME_WARNING}`,
    ], dialect);
    // With the quotes, or with a class that holds them, the rule blocks and there is no warning.
    const written = `regex(select .* from ${NAME[dialect].replace('[', '\\[').replace(']', '\\]')}.*)`;
    for (const block of [written, 'regex(select .* from ["`\\[]?2fa_codes["`\\]]?.*)']) {
      assert.deepEqual(bare(decideOn(dialect, { ...extra, block: [block] }, text)), blockedBy(0, block), dialect);
      assert.deepEqual(KIND[dialect].ruleWarnings(target(dialect, { ...extra, block: [block] })), [], `${dialect}: ${block}`);
    }
    // An allow rule gets none: one that never matches lets nothing through.
    assert.deepEqual(KIND[dialect].ruleWarnings(target(dialect, { allow: ['regex(select a from 2fa_codes)'], block: [] })), []);
  }
  assert.equal(NUMBER_NAME_WARNING, 'this pattern writes a name that starts with digits and then letters, which a statement can hold only in quotes; write the quotes, or a class that holds them, right beside the name; with ".*" on both sides it needs no change');
  // ksproxy check prints it, as start does (both print ruleWarnings of the kind).
  const file = path.join(world.env[CONFIG_KEY], 'inventory.json');
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, JSON.stringify({ postgres: [{ ...ENTRIES.postgres, allow: ['select ...'], block: [rule] }] }));
  const proc = fakeProcess();
  assert.equal(await main(['check', 'pg', 'shop', 'select 1'], world.env, { process: proc }), 0);
  assert.equal(proc.stdout.text, 'ALLOWED by rule: select ...\n');
  assert.equal(proc.stderr.text, `WARN postgres "shop": block[0]: ${NUMBER_NAME_WARNING}\n`);
});

test('patternNumberName: what the reader refuses as a number that touches a word, written as plain characters outside a quoted part', () => {
  const warned = [
    '2fa_codes', '.*2fa_codes.*', 'select .* from 2fa.*', '.*from (users|2fa_codes).*', '(?:2fa|x)', '.*\\b2fa\\b.*', 'from\\s+2fa', 'from\\s*2fa', '^2fa$', '\\(2fa\\)',
    '.* shop \\. 2fa.*', '.{2}2fa', '2FA', '2fa+', '2fab*', '1into', '1e5into', '0x1into', '1h2', "2fa|'x'", "'a' 2fa", "'[^']*' 2fa.*", "'a|2fa", '"[^"]*" , 2fa', "'\\d' 2fa",
    '\\n2fa', '[a-z]+ 2fa', '\\d+ 2fa', '(?i:2fa)', '(?=2fa).*', '{2fa}', '(from |join )2fa',
  ];
  const quiet = [
    // What is no name: a class, an escape, a count, whole numbers, and the names that the reader takes without quotes.
    '[0-9a-f]+', '[2fa]+', '[\\]2fa]', '[0-9]{2}ab', '\\d{4}ab', '\\d+days', '\\d\\d', 'a{2}bc', '.{2}bc', '(a){2}bc', '.{2,10}bc', '\\s{2}bc', '2024_sales', '.*2024_sales.*', '2024', '1h', '15m',
    '0xff', '0xdeadbeef', '0x1f', '1e5', '1_000', '1_000_x', '\\x412fa', '\\u00412fa', '\\101fa', '(a)\\1fa', '(?<a>x)\\k<a>', '(?<n2fa>x)', 'select 1', '',
    // A part of a longer name.
    't2fa', 'x_2fa', 'a12bc', 'T2fa', '[a-z]2fa', '[a-z]*2fa', '\\w+2fa', '\\S*2fa', '\\B2fa', '\\d2fa', '(a|b)2fa', 't_?2fa', '[^ ]+2fa',
    // A letter that may be left out.
    '2fa?', '2fa*', '2fa{0,1}', '2f?a', '10{2}ab',
    // In quotes, or after a class that holds them.
    "'2fa'", '"2fa"', '.*"2fa_codes".*', '\\"2fa\\"', "select '1st'", "'a[|']2fa'", "'\\d2fa'", '["`]?2fa["`]?', '(["`]?)2fa\\1', "'2fa",
  ];
  for (const dialect of DIALECTS) {
    for (const source of warned) assert.equal(patternNumberName(source, dialect), true, `${dialect}: ${source}`);
    for (const source of quiet) assert.equal(patternNumberName(source, dialect), false, `${dialect}: ${source}`);
    for (const source of [...warned, ...quiet]) assert.doesNotThrow(() => RegExp(source));
  }
  // The quotes of each dialect, as for capitals.
  assert.deepEqual(DIALECTS.map((dialect) => patternNumberName('.*`2fa`.*', dialect)), [true, false, false]);
  assert.deepEqual(DIALECTS.map((dialect) => patternNumberName('.*\\[2fa\\].*', dialect)), [true, true, false]);
  assert.equal(patternNumberName('.*\\[2fa].*', 'sqlite'), false);
  assert.equal(patternNumberName('\\[a\\] 2fa', 'sqlite'), true);
  // What the warning claims: no statement that the reader takes holds such a name outside quotes.
  for (const name of ['2fa_codes', '1h2', '1e5into', '0x1into']) assert.throws(() => readStatement(`select * from ${name}`, 'mysql'), { short: 'number touches a word' });
});

test('statementTokens: the words of a word rule with * as a value, which only another * covers; null for a regex rule', () => {
  assert.equal(statementTokens('regex(.*)', 'postgres'), null);
  const tokens = statementTokens('SELECT \\* FROM orders where id = * ...', 'postgres');
  assert.deepEqual(tokens.filter((t) => t !== tokens[7]), ['select', '\\*', 'from', 'orders', 'where', 'id', '=', '...']);
  assert.notEqual(tokens[7], '*');
  assert.deepEqual(statementTokens('select count(\\*)', 'sqlite'), ['select', 'count', '(', '\\*', ')']);
});

test('the dead-rule warning is never untrue: every statement of up to 4 words that the allow rule matches, the block rule blocks', () => {
  for (const dialect of DIALECTS) {
    const ruleWords = ['x', '1', '-', '*', '\\*', '.'];
    const rules = ['...'];
    const grow = (prefix) => {
      if (prefix.length > 0) rules.push(prefix.join(' '), `${prefix.join(' ')} ...`);
      if (prefix.length < 3) for (const w of ruleWords) grow([...prefix, w]);
    };
    grow([]);
    const words = ['x', '1', '-', '.', '2', '*', "'a'"];
    const statements = [];
    const add = (prefix) => {
      if (prefix.length > 0) statements.push(prefix);
      if (prefix.length < 4) for (const w of words) add([...prefix, w]);
    };
    add([]);
    const tokens = new Map(rules.map((rule) => [rule, statementTokens(rule, dialect)]));
    const split = new Map(rules.map((rule) => [rule, splitRule(rule, dialect)]));
    let said = 0;
    for (const allowRule of rules) {
      // namedStatementWords of a word rule is matchSqlWords of its split words.
      const allowed = statements.filter((s) => matchSqlWords(s, split.get(allowRule)) !== null);
      for (const blockRule of rules) {
        if (blockWarnings([allowRule], [blockRule], (rule) => tokens.get(rule)).length === 0) continue;
        said += 1;
        for (const s of allowed) {
          assert.notEqual(blockedStatement(s, { block: [blockRule] }, dialect), null, `${dialect}: block ${blockRule} said to cover allow ${allowRule}, not on ${s.join(' ')}`);
        }
      }
    }
    assert.ok(said > 300, `${dialect}: ${said}`);
  }
});

test('blockedStatement: null without a list, the refusal of the first rule that matches, a regex rule on the words joined by spaces', () => {
  const words = readStatement('DELETE   FROM\n  orders', 'postgres');
  assert.equal(blockedStatement(words, {}, 'postgres'), null);
  assert.equal(blockedStatement(words, { block: [] }, 'postgres'), null);
  assert.deepEqual(blockedStatement(words, { block: ['select ...', 'regex(delete from orders)', 'delete ...'] }, 'postgres'), blockedBy(1, 'regex(delete from orders)'));
});

// The forms that a block rule does not see, and the forms that it sees, each as it really decides. Every page lists them.
test('forms: a statement inside another, or a function that changes data, is not seen by a rule for its first word', () => {
  const block = ['delete ...', 'update ...'];
  const allow = ['with ...', 'select ...', 'explain ...', 'call ...'];
  const pass = (dialect, text) => assert.equal(decideOn(dialect, { readOnly: false, allow, block }, text).blocked, undefined, `${dialect}: ${text}`);
  pass('postgres', 'with x as (delete from orders returning id) select * from x');
  pass('postgres', 'explain analyze delete from orders');
  pass('postgres', 'select archive_orders()');
  pass('mysql', 'call archive_orders()');
  pass('sqlite', 'with x as (select 1) delete from orders');
  // A regex rule that writes the word anywhere sees it, as a whole word too.
  for (const dialect of DIALECTS) {
    assert.equal(decideOn(dialect, { readOnly: false, allow, block: ['regex(.*delete.*)'] }, 'with x as (select 1) select * from x where note = \'delete\'').blocked, true);
    assert.equal(decideOn(dialect, { readOnly: false, allow, block: ['regex((.* )?delete( .*)?)'] }, 'select deleted_at from t').blocked, undefined);
    assert.equal(decideOn(dialect, { readOnly: false, allow, block: ['regex((.* )?delete( .*)?)'] }, 'explain delete from t').blocked, true);
  }
});

test('forms: a quoted name against a bare one, a name with its schema, and the letter case of a name', () => {
  const allow = ['drop ...', 'delete ...', 'select ...'];
  const decision = (dialect, block, text) => decideOn(dialect, { readOnly: false, allow, block }, text);
  const quoted = { postgres: '"orders"', mysql: '`orders`', sqlite: '[orders]' };
  const schema = { postgres: 'public.orders', mysql: 'shop.orders', sqlite: 'main.orders' };
  for (const dialect of DIALECTS) {
    // A quoted name is one word as written, so a rule with the bare name does not see it.
    assert.equal(decision(dialect, ['drop table orders'], `drop table ${quoted[dialect]}`).blocked, undefined);
    assert.equal(decision(dialect, [`drop table ${quoted[dialect]}`], `drop table ${quoted[dialect]}`).blocked, true);
    // A name with its schema is three words.
    assert.equal(decision(dialect, ['delete from orders ...'], `delete from ${schema[dialect]}`).blocked, undefined);
    assert.equal(decision(dialect, ['regex(delete from (\\S+ \\. )?orders( .*)?)'], `delete from ${schema[dialect]} where id = 1`).blocked, true);
    // A bare name is in lower case for both the rule and the statement; a quoted one is as written.
    assert.equal(decision(dialect, ['DELETE FROM Orders ...'], 'delete from ORDERS').blocked, true);
    assert.equal(decision(dialect, ['delete from orders ...'], `delete from ${quoted[dialect].replace('orders', 'Orders')}`).blocked, undefined);
    // A regex rule sees the words as the reader made them: capitals in its pattern never meet a bare word.
    assert.equal(decision(dialect, ['regex(.*ORDERS.*)'], 'select * from ORDERS').blocked, undefined);
    assert.equal(decision(dialect, ['regex(.*orders.*)'], 'select * from ORDERS').blocked, true);
  }
  // In mysql a double-quoted text is a string, not a name, and one word as written.
  assert.deepEqual(readStatement('drop table "orders"', 'mysql'), ['drop', 'table', '"orders"']);
});

test('forms: a comment is refused by the reader before any rule; white space between words is not seen at all', () => {
  for (const dialect of DIALECTS) {
    const block = ['delete from orders ...', 'regex(delete from orders.*)'];
    for (const text of ['delete/**/from orders', 'delete -- x\nfrom orders']) {
      assert.equal(decideOn(dialect, { readOnly: false, allow: ['...'], block }, text).short, 'comment', `${dialect}: ${text}`);
    }
    for (const text of ['delete   from\n\torders', ' delete from orders ;', 'DELETE FROM orders']) {
      assert.equal(decideOn(dialect, { readOnly: false, allow: ['...'], block }, text).blocked, true, `${dialect}: ${text}`);
      assert.equal(decideOn(dialect, { readOnly: false, allow: ['...'], block: [block[1]] }, text).blocked, true, `${dialect}: ${text}`);
    }
  }
  assert.equal(decideOn('mysql', { allow: ['...'], block: ['...'] }, 'select 1 # x').short, 'comment');
});

test('forms: * is one value, never a name, a keyword or a bracket; to block whatever follows, end the rule with ...', () => {
  for (const dialect of DIALECTS) {
    const decision = (block, text) => decideOn(dialect, { readOnly: false, allow: ['...'], block }, text);
    const one = ['delete from orders where id = *'];
    for (const text of ['delete from orders where id = 5', 'delete from orders where id = -1', 'delete from orders where id = 1.5', "delete from orders where id = 'a b'"]) {
      assert.equal(decision(one, text).blocked, true, `${dialect}: ${text}`);
    }
    for (const text of ['delete from orders where id = id', 'delete from orders where id = null', 'delete from orders where id = 1 or 1 = 1', 'delete from orders where id = (1)', 'delete from orders where id = 0x1f']) {
      assert.equal(decision(one, text).blocked, undefined, `${dialect}: ${text}`);
      assert.equal(decision(['delete from orders where id = ...'], text).blocked, true, `${dialect}: ${text}`);
    }
    // A sign after a name is the minus sign, so * does not take it.
    assert.equal(decision(['select a *'], 'select a - 1').blocked, undefined);
    // Other ways to write a number: * takes none of them.
    for (const value of ['.5', '1.', '-(1)', '1e0']) {
      assert.equal(decision(one, `delete from orders where id = ${value}`).blocked, undefined, `${dialect}: ${value}`);
    }
  }
  // A cast in postgres: * takes the string, and :: int is left over.
  assert.equal(decideOn('postgres', { readOnly: false, allow: ['...'], block: ['delete from orders where id = *'] }, "delete from orders where id = '1'::int").blocked, undefined);
  assert.equal(decideOn('sqlite', { readOnly: false, allow: ['...'] }, "select '1'::int").short, 'character refused');
});

test('forms: an optional or extra word, a list of names, a statement inside another; what regex(.*orders.*) blocks', () => {
  // Each statement is read by the reader of its kind and allowed by regex(.*); the block rule beside it does not see it.
  const rows = [
    ['postgres', 'delete from orders ...', 'delete from only orders'],
    ['postgres', 'truncate orders ...', 'truncate table orders'],
    ['postgres', 'truncate table orders ...', 'truncate orders'],
    ['postgres', 'drop table orders ...', 'drop table if exists orders'],
    ['postgres', 'drop table orders ...', 'drop table customers, orders'],
    ['postgres', 'delete ...', 'merge into orders using x on true when matched then delete'],
    ['postgres', 'delete ...', 'copy (delete from orders returning id) to stdout'],
    ['postgres', 'delete ...', 'create table x as with d as (delete from orders returning *) select * from d'],
    ['mysql', 'delete from orders ...', 'delete low_priority from orders'],
    ['mysql', 'delete from orders ...', 'delete ignore from orders'],
    ['mysql', 'delete from orders ...', 'delete orders from orders'],
    ['mysql', 'drop table orders ...', 'drop temporary table orders'],
    ['mysql', 'truncate orders ...', 'truncate table orders'],
    ['mysql', 'delete ...', 'with x as (select 1) delete from orders'],
    ['mysql', 'update ...', "insert into orders (id) values (1) on duplicate key update status = 'x'"],
    // On a server with ANSI_QUOTES, "orders" is the table.
    ['mysql', 'drop table orders ...', 'drop table "orders"'],
    ['sqlite', 'drop table orders ...', 'drop table if exists orders'],
  ];
  const rw = (dialect, block, text) => decideOn(dialect, { readOnly: false, allow: ['regex(.*)'], block }, text);
  for (const [dialect, rule, text] of rows) {
    assert.ok(readStatement(text, dialect).length > 0);
    const decision = rw(dialect, [rule], text);
    assert.equal(decision.allowed, true, `${dialect}: ${text}`);
    assert.equal(decision.blocked, undefined, `${dialect}: ${text}`);
    // The advice of the pages: a regex rule in lower case that looks for the name anywhere blocks each of them.
    assert.deepEqual(bare(rw(dialect, ['regex(.*orders.*)'], text)), blockedBy(0, 'regex(.*orders.*)'), `${dialect}: ${text}`);
  }
  // A quoted name keeps its letter case: regex(.*orders.*) does not see it, one with both letters does.
  for (const [dialect, text] of [['mysql', 'delete from `Orders`'], ['sqlite', 'delete from [Orders]'], ['sqlite', 'delete from "Orders"']]) {
    assert.equal(rw(dialect, ['regex(.*orders.*)'], text).allowed, true, `${dialect}: ${text}`);
    assert.equal(rw(dialect, ['regex(.*[Oo][Rr][Dd][Ee][Rr][Ss].*)'], text).blocked, true, `${dialect}: ${text}`);
  }
  // What it blocks too: a read, a name that holds the word, and a string.
  for (const dialect of DIALECTS) {
    for (const text of ['select * from orders', 'select id from orders_archive', "select 'orders'"]) {
      assert.equal(rw(dialect, ['regex(.*orders.*)'], text).blocked, true, `${dialect}: ${text}`);
    }
  }
});

test('forms: a regex block rule refuses every statement longer than 1000 characters, such as a long insert; a word rule does not', () => {
  const long = `insert into orders (note) values ('${'a'.repeat(2000)}')`;
  for (const dialect of DIALECTS) {
    assert.ok(Buffer.byteLength(long) < 16384);
    const decide = (block) => decideOn(dialect, { readOnly: false, allow: ['insert into orders (note) values (*)'], block }, long);
    assert.equal(decide([]).allowed, true);
    assert.equal(decide(['regex(.*secret.*)']).reason, 'refused for this target: the command is longer than 1000 characters, so the rule block[0] "regex(.*secret.*)" counts as matching');
    assert.equal(decide(['delete ...']).allowed, true);
  }
});

test('forms of the words: no empty word, a space only inside a quoted word, letter case and wide characters inside one', () => {
  for (const dialect of DIALECTS) {
    const decision = (block, text) => decideOn(dialect, { readOnly: false, allow: ['...'], block }, text);
    // The reader gives no empty word and no word with a space at its edge: a quoted text keeps its quotes.
    assert.deepEqual(readStatement("select '' , ' x '", dialect), ['select', "''", ',', "' x '"]);
    // One word that holds a space: a word rule with the same quoted text sees it, and so does a regex rule.
    assert.equal(decision(["select 'drop table'"], "select 'drop table'").blocked, true);
    assert.equal(decision(['regex(.*drop table.*)'], "select 'drop table'").blocked, true);
    assert.equal(decision(['select drop table'], "select 'drop table'").blocked, undefined);
    // Inside a quoted word the letter case is as written.
    assert.equal(decision(['regex(.*secret.*)'], "select 'SECRET'").blocked, undefined);
    // A dot of a regex is one UTF-16 unit: a character outside the first plane is two.
    assert.equal(decision(["regex(select '.')"], "select '😀'").blocked, undefined);
    assert.equal(decision(["regex(select '.+')"], "select '😀'").blocked, true);
    // A line break inside a quoted word: a dot of a block rule matches it.
    assert.equal(decision(["regex(select 'a.b')"], "select 'a\nb'").blocked, true);
  }
});

test('forms that only one dialect has: a row that REPLACE deletes, a blob value, the comments of mysql', () => {
  const block = ['delete ...'];
  const rw = (dialect, allow, text, extra = {}) => decideOn(dialect, {
    readOnly: false, allow, block, ...extra,
  }, text);
  assert.equal(rw('mysql', ['replace ...'], 'replace into orders values (1)').allowed, true);
  assert.equal(rw('sqlite', ['insert ...'], 'insert or replace into orders values (1)').allowed, true);
  assert.equal(rw('sqlite', ['...'], "delete from orders where id = x'00ff'", { block: ['delete from orders where id = *'] }).blocked, true);
  for (const text of ['delete from t /*! where 1 */', 'delete from t # x']) {
    assert.equal(rw('mysql', ['...'], text).short, 'comment', text);
  }
  // A regex rule with optional quotes sees a quoted name and a bare one.
  for (const [dialect, rule, quoted] of [
    ['postgres', 'regex(drop table "?orders"?)', '"orders"'], ['mysql', 'regex(drop table [`"]?orders[`"]?)', '`orders`'],
    ['mysql', 'regex(drop table [`"]?orders[`"]?)', '"orders"'],
    ['sqlite', 'regex(drop table .?orders.?)', '[orders]'],
  ]) {
    for (const text of ['drop table orders', `drop table ${quoted}`]) {
      assert.equal(rw(dialect, ['drop ...'], text, { block: [rule] }).blocked, true, `${dialect}: ${text}`);
    }
  }
});

test('the example of each page: it is a valid entry, and the statements it names are blocked or allowed as the page says', () => {
  const pages = { postgres: 'pg', mysql: 'mysql', sqlite: 'sqlite' };
  for (const [dialect, word] of Object.entries(pages)) {
    const page = fs.readFileSync(new URL(`../docs/kinds/${dialect}.md`, import.meta.url), 'utf8');
    const section = page.split('\n## Block rules\n')[1].split('\n## ')[0];
    const json = section.split('```json\n')[1].split('```')[0];
    const raw = JSON.parse(json);
    const entry = validateInventory({ [dialect]: [raw] })[dialect][0];
    const ready = dialect === 'sqlite' ? { ...entry, onServer: true } : entry;
    const decide = (text) => decideReady(dialect, ready, text);
    const table = dialect === 'mysql' ? 'customers' : 'orders';
    assert.equal(decide(`select * from ${table}`).reason, 'refused for this target by the rule block[0]: select \\* ...');
    assert.ok(section.includes(`ksproxy check ${word} ${raw.name} "select * from ${table}"`), dialect);
    assert.equal(decide('select id, password from customers').reason, 'refused for this target by the rule block[1]: regex(.*password.*)');
    assert.ok(section.includes(`\`select id from ${table}\` is allowed by \`select ...\``), dialect);
    assert.equal(decide(`select id from ${table}`).rule, 'select ...');
    assert.deepEqual(KIND[dialect].ruleWarnings(entry), []);
  }
});

test('the cover warning of the pages: the same words, or the first words and ...; a block * blocks a value but warns only for a *', () => {
  for (const dialect of DIALECTS) {
    const dead = (allow, block) => blockWarnings([allow], [block], (rule) => statementTokens(rule, dialect)).length > 0;
    assert.equal(dead('select 1', 'SELECT   1'), true);
    assert.equal(dead('select a from t where id = *', 'select a from ...'), true);
    assert.equal(dead('select a from t where id = *', 'select a from t where id = *'), true);
    assert.equal(dead('select 1', 'select *'), false);
    assert.equal(decideOn(dialect, { allow: ['select 1'], block: ['select *'] }, 'select 1').blocked, true);
  }
});
