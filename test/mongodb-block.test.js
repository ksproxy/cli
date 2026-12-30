import test from 'node:test';
import assert from 'node:assert/strict';
import mongodb from '../src/kinds/mongodb/index.js';
import { judgeCommand, readCommand } from '../src/kinds/mongodb/document.js';
import { matchNamed, matchRule } from '../src/rules/allowlist.js';
import { InventoryError, validateInventory } from '../src/inventory/inventory.js';
import { reviewRoute } from '../src/server/tools.js';
import { agentMdText } from '../src/cli/agent-md.js';
import { steady } from './steady.js';

const ALLOW = ['find orders', 'count *', 'aggregate orders', 'listCollections', 'explain find orders', 'insert orders'];

const one = (entry) => validateInventory({ mongodb: [{ name: 'o', uriEnv: 'ORDERS_URI', database: 'shop', ...entry }] }).mongodb[0];
const fails = (entry, message) => assert.throws(() => one(entry), (err) => {
  assert.ok(err instanceof InventoryError, err.message);
  assert.equal(err.message, message);
  return true;
});
const target = (extra = {}) => ({
  kind: 'mongodb', name: 'orders', uriEnv: 'ORDERS_URI', database: 'shop', writes: false, joins: false, description: '', allow: ALLOW, ...extra,
});
const decide = (command, extra = {}) => steady(() => mongodb.decide(target(extra), { command }));
const blockedText = (n, rule) => `refused for this target by the rule block[${n}]: ${rule}`;
const isBlocked = (decision, reason) => {
  assert.deepEqual(decision, { allowed: false, blocked: true, reason, short: 'blocked' });
};
const SLOW = 'regex(find .*.*.*.*.*.*.*.*.*.*.*.*x)';
const SLOW_COLLECTION = 'a'.repeat(250);

test('block is a key of the kind: a missing list and [] give [], a list is copied, anything else is an error', () => {
  assert.deepEqual(one({}).block, []);
  assert.deepEqual(one({ block: [] }).block, []);
  const rules = ['delete ...', 'regex(.*secrets.*)'];
  const checked = one({ block: rules });
  assert.deepEqual(checked.block, rules);
  assert.notEqual(checked.block, rules);
  fails({ block: 'any' }, 'mongodb "o": block: must be a list of rules');
  fails({ block: 'find' }, 'mongodb "o": block: must be a list of rules');
  fails({ block: ['find ... x'] }, 'mongodb "o": block[0]: "..." must be the last word of the rule: find ... x');
  fails({ block: ['find orders', 'regex((a)'] }, 'mongodb "o": block[1]: regex does not compile: Invalid regular expression: /(a/: Unterminated group');
  fails({ block: [5] }, 'mongodb "o": block[0]: a rule must be a string');
});

test('a block rule with an ending +key:NAME is an inventory error, whatever the NAME and the case of the word', () => {
  const message = (n) => `mongodb "o": block[${n}]: a block rule takes no ending: it refuses the command whatever comes with it`;
  fails({ block: ['find orders +key:$where'] }, message(0));
  fails({ block: ['find orders', 'aggregate orders +key:$out +key:$merge'] }, message(1));
  fails({ block: ['aggregate +key:$out'] }, message(0));
  fails({ block: ['find orders +key:nothing'] }, message(0));
  fails({ block: ['find orders +KEY:$where'] }, message(0));
  fails({ block: ['find orders +Key:'] }, message(0));
  // The ending is judged on the words of a word rule only. A bare +key is an ordinary word, which no collection name needs.
  assert.deepEqual(one({ block: ['find +key'] }).block, ['find +key']);
  assert.equal(decide({ find: '+key' }, { allow: ['find ...'], block: ['find +key'] }).blocked, true);
});

test('a regex block rule that looks for +key: is accepted and warned about; a word rule is split on white space like the matcher', () => {
  const warning = (n) => `block[${n}]: this pattern looks for +key, which is part of a rule and never of the words of a command; the part that looks for +key: matches only a collection whose name holds it`;
  const warn = (block) => mongodb.ruleWarnings(target({ allow: ['find ...'], block }));
  // Accepted: a collection may be named with a plus sign, so the pattern can match.
  const rule = 'regex(find a\\+key.*)';
  assert.deepEqual(one({ block: [rule] }).block, [rule]);
  assert.deepEqual(one({ block: ['regex(find a\\+key:.*)'] }).block, ['regex(find a\\+key:.*)']);
  // Another part of the pattern may match without the plus sign: only the part that looks for +key: needs it in the name.
  assert.equal(decide({ find: 'orders' }, { allow: ['find ...'], block: ['regex(find .*|.*\\+key:.*)'] }).blocked, true);
  assert.deepEqual(warn(['regex(find .*|.*\\+key:.*)']), [warning(0)]);
  isBlocked(decide({ find: 'a+key:x' }, { allow: ['find ...'], block: [rule] }), blockedText(0, rule));
  assert.equal(decide({ find: 'orders' }, { allow: ['find ...'], block: [rule] }).allowed, true);
  // The test: the pattern holds \+key: or [+]key:, in any letter case. Other spellings of a plus sign are not seen.
  for (const text of ['find a\\+key:.*', 'find a[+]key:.*', 'find a\\+KEY:.*', 'find a[+]Key:.*', '.*\\+key:.*']) {
    assert.deepEqual(warn([`regex(${text})`]), [warning(0)], text);
  }
  for (const text of ['find a\\+keys', 'find a\\+key', 'find a\\x2bkey:.*', 'find a[+]key', 'find a+key:.*', 'find orders']) {
    assert.deepEqual(warn([`regex(${text})`]), [], text);
  }
  assert.deepEqual(warn(['find orders', 'regex(find \\+key:x)']), [warning(1)]);
  // With a slow pattern of the same rule, the two warnings of one rule keep the order of the rules.
  const slowKey = 'regex(find .*.*.*.*.*.*.*.*.*.*.*.*\\+key:)';
  assert.deepEqual(warn(['regex(find \\+key:a)', slowKey]), [
    warning(0), mongodb.ruleWarnings(target({ allow: [slowKey] }))[0].replace('allow[0]', 'block[1]'), warning(1),
  ]);
  // A word rule: a word that starts with +key: is an error, split on white space as the matcher does.
  const message = (n) => `mongodb "o": block[${n}]: a block rule takes no ending: it refuses the command whatever comes with it`;
  fails({ block: ['find orders\t+key:$where'] }, message(0));
  fails({ block: ['find orders', '  find\t\u000b+Key:$out'] }, message(1));
  fails({ block: ['find  orders +key:'] }, message(0));
});

test('the plain matcher of a block rule decides as matchNamed of an allow rule on the words of every kind of command', () => {
  const words = [
    ['find'], ['find', 'orders'], ['find', 'x.y'], ['find', '*'], ['find', '-x'], ['explain', 'find', 'orders'], ['explain', 'ping'], ['Find', 'orders'],
    ['listCollections'], ['count', 'orders'], ['aggregate', 'orders', 'x'],
  ];
  const rules = [
    'find', 'find orders', 'find *', 'find ...', '...', '*', '* *', '* ...', 'find \\*', 'explain ...', 'explain find *', 'explain *',
    'listCollections', 'listCollections ...', 'Find ...', 'regex(find.*)', 'regex(find (orders|x.y))', 'regex(.*orders.*)', 'regex(find .)',
    'regex(explain find orders)', 'regex(Find orders)',
  ];
  for (const args of words) {
    for (const rule of rules) {
      assert.equal(matchRule(args, rule), matchNamed(args, rule) !== null, `${args.join(' ')} against ${rule}`);
    }
  }
});

test('block wins over a matching rule, a rule that names the command, writes, joins and review: blocked, with no unmatched', () => {
  isBlocked(decide({ find: 'orders' }, { block: ['find orders'] }), blockedText(0, 'find orders'));
  isBlocked(decide({ find: 'orders' }, { block: ['listCollections', 'find *'] }), blockedText(1, 'find *'));
  isBlocked(decide({ find: 'orders' }, { allow: ['...'], block: ['find ...'] }), blockedText(0, 'find ...'));
  // A rule that names a command of the closed list opens it; block still wins.
  const naming = target({ writes: true, allow: ['eval ...', 'applyOps', 'getMore'], block: ['eval ...', 'regex(getMore|applyOps)'] });
  isBlocked(steady(() => mongodb.decide(naming, { command: { eval: 'x' } })), blockedText(0, 'eval ...'));
  isBlocked(steady(() => mongodb.decide(naming, { command: { applyOps: [] } })), blockedText(1, 'regex(getMore|applyOps)'));
  isBlocked(steady(() => mongodb.decide(naming, { command: { getMore: 5, collection: 'x' } })), blockedText(1, 'regex(getMore|applyOps)'));
  // A rule with an ending that opens a key: block wins, and the key is never looked at.
  const opening = target({ writes: true, allow: ['aggregate orders +key:$out'], block: ['aggregate orders'] });
  isBlocked(steady(() => mongodb.decide(opening, { command: { aggregate: 'orders', pipeline: [{ $out: 'x' }] } })), blockedText(0, 'aggregate orders'));
  // A target with writes and joins, and review on.
  const wide = target({
    writes: true, joins: true, review: true, allow: ['...'], block: ['delete ...', 'regex(.*)'],
  });
  isBlocked(steady(() => mongodb.decide({ ...wide, block: ['delete ...'] }, { command: { delete: 'orders', deletes: [] } })), blockedText(0, 'delete ...'));
  isBlocked(steady(() => mongodb.decide(wide, { command: { find: 'orders' } })), blockedText(1, 'regex(.*)'));
  assert.equal(reviewRoute('mongodb', steady(() => mongodb.decide(wide, { command: { find: 'orders' } })), true), null);
  // The same command without the block field goes to the reviewer: unmatched on a target whose rule does not match.
  const reviewed = decide({ find: 'secrets' }, { review: true });
  assert.equal(reviewed.unmatched, true);
  const blocked = decide({ find: 'secrets' }, { review: true, block: ['find secrets'] });
  isBlocked(blocked, blockedText(0, 'find secrets'));
  assert.equal(reviewRoute('mongodb', blocked, true), null);
});

test('block is tried after the reader and before every field, built-in list and ending', () => {
  // The reader comes first: a shape that is refused whatever the rules say gives its own text, never the block text.
  const all = ['...', 'regex(.*)'];
  assert.equal(decide({ find: '' }, { allow: all, block: all }).short, 'bad collection name');
  assert.equal(decide({}, { allow: all, block: all }).short, 'empty command');
  assert.equal(decide({ find: 'orders', $db: 'x' }, { allow: all, block: all }).short, 'protocol field');
  assert.equal(decide({ aggregate: 'orders', pipeline: 5 }, { allow: all, block: all }).short, 'bad pipeline');
  // After it, a blocked command is refused with the block text, not the text of a field, a closed key, a closed stage, a view, a join or a closed command.
  const wide = { allow: all, block: ['...'] };
  for (const command of [
    { find: 'orders', filter: { $where: '1' } },
    { aggregate: 'orders', pipeline: [{ $out: 'x' }] },
    { aggregate: 'orders', pipeline: [{ $lookup: { from: 'users' } }] },
    { create: 'v', viewOn: 'users' },
    { insert: 'orders', documents: [] },
    { eval: 'x' },
    { dropDatabase: 1 },
    { usersInfo: 1 },
    { Find: 'orders' },
  ]) isBlocked(steady(() => mongodb.decide(target(wide), { command })), blockedText(0, '...'));
  // Without the block, the same commands are refused by the field or list.
  assert.equal(steady(() => mongodb.decide(target({ allow: all }), { command: { find: 'orders', filter: { $where: '1' } } })).short, 'refused field');
  assert.equal(steady(() => mongodb.decide(target({ allow: all }), { command: { eval: 'x' } })).short, 'command refused');
});

test('a slow regex block rule counts as matching, with the text that says why; a command over 1000 characters too', () => {
  const slow = mongodb.decide(target({ allow: ['find ...'], block: [SLOW] }), { command: { find: SLOW_COLLECTION } });
  isBlocked(slow, `refused for this target: the rule block[0] "${SLOW}" timed out after 100 milliseconds on this command, so it counts as matching`);
  assert.equal(steady(() => mongodb.decide(target({ allow: ['find ...'], block: [SLOW] }), { command: { find: 'orders' } })).allowed, true);
  // The longest words: explain, a name of 64 characters and a collection of 255 characters of two units each, 583 units.
  const name = 'c'.repeat(64);
  const widest = { explain: { [name]: '\u{1F600}'.repeat(255) } };
  const words = judgeCommand(readCommand({ command: widest })).words;
  assert.equal(words.join(' ').length, 583);
  const wide = steady(() => mongodb.decide(target({ allow: ['...'], writes: true, block: ['regex(explain .*)'] }), { command: widest }));
  isBlocked(wide, blockedText(0, 'regex(explain .*)'));
  // A value that is not a string leaves the command name alone as the words.
  assert.deepEqual(judgeCommand(readCommand({ command: { find: 5 } })).words, ['find']);
  assert.deepEqual(judgeCommand(readCommand({ command: { find: { a: 1 } } })).words, ['find']);
});

test('only narrower (a): no block, a missing block and [] decide the same, and every decision of the table is as without the field', () => {
  const commands = [
    { find: 'orders' }, { find: 'secrets' }, { count: 'x' }, { listCollections: 1 }, { explain: { find: 'orders' } }, { explain: { find: 'x' } },
    { insert: 'orders', documents: [] }, { ping: 1 }, { find: 'orders', filter: { $where: '1' } }, { aggregate: 'orders', pipeline: [{ $out: 'x' }] },
    { eval: 'x' }, { find: '' }, { $db: 1 }, 'text', { create: 'v', viewOn: 'u' }, { aggregate: 'orders', pipeline: [{ $lookup: {} }] },
  ];
  for (const extra of [{}, { writes: true }, { joins: true }, { writes: true, joins: true, review: true }, { allow: [] }, { allow: ['...'], writes: true }]) {
    for (const command of commands) {
      const base = steady(() => mongodb.decide(target(extra), { command }));
      assert.deepEqual(steady(() => mongodb.decide(target({ ...extra, block: [] }), { command })), base, JSON.stringify([extra, command]));
      assert.deepEqual(steady(() => mongodb.decide({ ...target(extra), block: undefined }, { command })), base);
    }
  }
});

test('only narrower (b): with block, a command is refused with the block text, or decided exactly as without the field', () => {
  const commands = [
    { find: 'orders' }, { find: 'secrets' }, { count: 'x' }, { listCollections: 1 }, { explain: { find: 'orders' } }, { explain: { find: 'x' } },
    { insert: 'orders', documents: [] }, { ping: 1 }, { find: 'orders', filter: { $where: '1' } }, { aggregate: 'orders', pipeline: [{ $out: 'x' }] },
    { eval: 'x' }, { find: '' }, { $db: 1 }, { create: 'v', viewOn: 'u' }, { aggregate: 'orders', pipeline: [{ $lookup: {} }] }, { Find: 'orders' },
  ];
  const lists = [
    ['find orders'], ['find ...'], ['regex(find.*)'], ['regex(.*orders.*)'], ['explain ...'], ['count *', 'ping'], ['nothing'], ['regex(.*)'], ['...'],
    ['insert ...', 'eval ...', 'regex(.*secrets.*)'], ['regex(find orders[+])'],
  ];
  let blockedCount = 0;
  let sameCount = 0;
  for (const extra of [{}, { writes: true, joins: true }, { allow: ['...'], writes: true }, { allow: ['...'], writes: true, review: true }]) {
    for (const block of lists) {
      for (const command of commands) {
        const base = steady(() => mongodb.decide(target(extra), { command }));
        const got = steady(() => mongodb.decide(target({ ...extra, block }), { command }));
        if (got.blocked === true) {
          blockedCount += 1;
          assert.equal(got.allowed, false);
          assert.equal(got.short, 'blocked');
          assert.equal(got.unmatched, undefined);
          assert.equal(got.argv, undefined);
          assert.match(got.reason, /^refused for this target by the rule block\[\d+\]: /);
          // It is blocked only when the reader let the command through.
          assert.ok(base.short !== 'bad collection name' && base.short !== 'empty command' && base.short !== 'protocol field' && base.short !== 'not an object');
        } else {
          sameCount += 1;
          assert.deepEqual(got, base, JSON.stringify([extra, block, command]));
        }
      }
    }
  }
  assert.ok(blockedCount > 100 && sameCount > 100, `${blockedCount} blocked, ${sameCount} the same`);
});

test('block opens nothing: a command that no rule allows is not allowed by a block rule, and the first matching rule is named', () => {
  assert.equal(decide({ find: 'secrets' }, { block: ['find orders'] }).allowed, false);
  assert.equal(decide({ find: 'secrets' }, { block: ['find orders'] }).unmatched, true);
  isBlocked(decide({ find: 'orders' }, { block: ['find orders', 'find *', 'regex(find.*)'] }), blockedText(0, 'find orders'));
  isBlocked(decide({ find: 'orders' }, { block: ['count *', 'regex(find\\s.*)'] }), blockedText(1, 'regex(find\\s.*)'));
});

test('a regex block rule sees the words joined by single spaces; a word never holds a line break, so the dot of the base is not needed', () => {
  const all = { allow: ['...'], block: ['regex(find a.b)'] };
  assert.equal(decide({ find: 'a\nb' }, all).short, 'bad collection name');
  assert.equal(decide({ find: 'a\u2028b' }, all).short, 'bad collection name');
  isBlocked(decide({ find: 'a.b' }, all), blockedText(0, 'regex(find a.b)'));
  isBlocked(decide({ explain: { find: 'orders' } }, { allow: ['...'], block: ['regex(explain find orders)'] }), blockedText(0, 'regex(explain find orders)'));
  assert.equal(decide({ explain: { find: 'orders' } }, { allow: ['...'], block: ['regex(explain  find orders)', 'regex(explain\\sfind\\sorders ?x)'] }).allowed, true);
});

test('forms a block rule does not see: a command inside applyOps or bulkWrite, a stage, a join, a name inside the document', () => {
  const rw = { writes: true, allow: ['...', 'applyOps', 'bulkWrite', 'getMore', 'renameCollection *', 'Find ...', 'DROP ...', 'Drop ...'] };
  const under = (block, command, extra = {}) => steady(() => mongodb.decide(target({ ...rw, ...extra, block }), { command }));
  // applyOps and bulkWrite: the words are the command name, so a rule on delete or insert does not see what they carry.
  const apply = { applyOps: [{ op: 'd', ns: 'shop.orders', o: { _id: 1 } }] };
  const bulk = { bulkWrite: 1, ops: [{ deleteOne: { filter: {} } }], nsInfo: [{ ns: 'shop.orders' }] };
  assert.deepEqual(judgeCommand(readCommand({ command: apply })).words, ['applyOps']);
  assert.deepEqual(judgeCommand(readCommand({ command: bulk })).words, ['bulkWrite']);
  for (const block of [['delete ...', 'delete orders', 'regex(.*delete.*)', 'regex(.*orders.*)', 'regex(.*shop\\.orders.*)']]) {
    assert.equal(under(block, apply).allowed, true);
    assert.equal(under(block, bulk).allowed, true);
  }
  isBlocked(under(['applyOps'], apply), blockedText(0, 'applyOps'));
  isBlocked(under(['bulkWrite'], bulk), blockedText(0, 'bulkWrite'));
  // A stage of a pipeline: the words stop at the collection.
  const out = { aggregate: 'orders', pipeline: [{ $match: {} }, { $out: 'copy' }] };
  const outAllow = { allow: ['aggregate orders +key:$out'] };
  assert.equal(under(['regex(.*\\$out.*)', 'regex(.*copy.*)', '$out', 'regex(.*merge.*)'], out, outAllow).allowed, true);
  isBlocked(under(['aggregate orders'], out, outAllow), blockedText(0, 'aggregate orders'));
  // A collection reached by $lookup, $unionWith, or named inside the document, not in the words.
  const lookup = { aggregate: 'orders', pipeline: [{ $lookup: { from: 'secrets', as: 'x', pipeline: [] } }] };
  assert.equal(under(['find secrets', 'aggregate secrets', 'regex(.*secrets.*)'], lookup, { joins: true }).allowed, true);
  isBlocked(under(['aggregate orders'], lookup, { joins: true }), blockedText(0, 'aggregate orders'));
  const inside = { insert: 'orders', documents: [{ to: 'secrets' }] };
  assert.equal(under(['insert secrets', 'regex(.*secrets.*)'], inside).allowed, true);
  const renamed = { renameCollection: 'shop.orders', to: 'shop.secrets' };
  assert.deepEqual(judgeCommand(readCommand({ command: renamed })).words, ['renameCollection', 'shop.orders']);
  assert.equal(under(['regex(.*secrets.*)', 'renameCollection shop.secrets'], renamed).allowed, true);
  isBlocked(under(['renameCollection shop.orders'], renamed), blockedText(0, 'renameCollection shop.orders'));
  // A command with a value that is not a string has no collection word at all.
  const cursor = { getMore: 123, collection: 'orders' };
  assert.deepEqual(judgeCommand(readCommand({ command: cursor })).words, ['getMore']);
  assert.equal(under(['getMore orders', 'find orders', 'regex(.*orders.*)'], cursor).allowed, true);
  isBlocked(under(['getMore'], cursor), blockedText(0, 'getMore'));
  // The buckets of a time-series collection hold its data under a name of their own.
  const buckets = { find: 'system.buckets.readings' };
  assert.equal(under(['find readings', '* readings'], buckets).allowed, true);
  isBlocked(under(['regex(.*readings.*)'], buckets), blockedText(0, 'regex(.*readings.*)'));
  // A view: a find on the view reads the collection under it, which the words never show.
  const view = { create: 'v', viewOn: 'secrets', pipeline: [] };
  assert.equal(under(['find secrets', 'regex(.*secrets.*)'], view, { joins: true }).allowed, true);
  assert.equal(under(['find secrets'], { find: 'v' }, { joins: true }).allowed, true);
});

test('forms a block rule does not see: explain, letter case of a command name, the words are not the keys of an ending', () => {
  const rw = { writes: true, allow: ['...', 'applyOps', 'bulkWrite', 'getMore', 'renameCollection *', 'Find ...', 'DROP ...', 'Drop ...'] };
  const under = (block, command, extra = {}) => steady(() => mongodb.decide(target({ ...rw, ...extra, block }), { command }));
  const explained = { explain: { find: 'orders' } };
  // explain puts its own word first, so a rule on the inner command does not see it; a rule on explain does.
  assert.equal(under(['find orders', 'find ...'], explained).allowed, true);
  isBlocked(under(['explain find orders'], explained), blockedText(0, 'explain find orders'));
  isBlocked(under(['explain ...'], explained), blockedText(0, 'explain ...'));
  isBlocked(under(['regex(explain .*)'], explained), blockedText(0, 'regex(explain .*)'));
  // A command name is compared as written: the rules are case-sensitive, and a name in other letters is another word.
  assert.equal(under(['find ...', 'regex(find.*)'], { Find: 'orders' }, { allow: ['Find ...'] }).allowed, true);
  isBlocked(under(['Find ...'], { Find: 'orders' }, { allow: ['Find ...'] }), blockedText(0, 'Find ...'));
  assert.equal(under(['find orders'], { find: 'Orders' }).allowed, true);
  assert.equal(under(['regex(.*[Dd]rop.*)'], { DROP: 'orders' }).allowed, true);
  assert.equal(under(['regex(.*drop.*)'], { Drop: 'orders' }).allowed, true);
  isBlocked(under(['regex(.*[Dd]rop.*)'], { Drop: 'orders' }), blockedText(0, 'regex(.*[Dd]rop.*)'));
  // The endings are in the rule, never in the words, so a pattern on the ending finds nothing.
  const opened = { allow: ['find orders +key:$where'] };
  const withWhere = { find: 'orders', filter: { $where: '1' } };
  assert.equal(under(['regex(.*\\$where.*)', 'regex(.*key.*)'], withWhere, opened).allowed, true);
  assert.deepEqual(steady(() => mongodb.decide(target({ ...opened, block: [] }), { command: withWhere })).argv, ['find', 'orders']);
  isBlocked(under(['find orders'], withWhere, opened), blockedText(0, 'find orders'));
});

test('forms of the notes: no empty word, no word with a space, one dot counts one unit, a star never takes a flag-like word', () => {
  const under = (block, command, allow = ['...']) => steady(() => mongodb.decide(target({ writes: true, allow, block }), { command }));
  // An empty word, a word with a space inside, at its start or at its end: the reader refuses them, so no rule, block or allow, can miss them.
  for (const collection of ['', ' orders', 'orders ', 'get secrets', 'a\tb']) {
    assert.equal(under(['regex(.*secrets.*)', '...'], { find: collection }).short, 'bad collection name', JSON.stringify(collection));
  }
  // Letter case: regex(.*kube-system.*) does not see KUBE-SYSTEM.
  assert.equal(under(['regex(.*logs-old.*)'], { find: 'LOGS-OLD' }).allowed, true);
  isBlocked(under(['regex(.*logs-old.*)'], { find: 'logs-old' }), blockedText(0, 'regex(.*logs-old.*)'));
  // A character outside the first plane counts as two units for a dot, so a single dot does not see it.
  assert.equal(under(['regex(find .)'], { find: '\u{1F600}' }).allowed, true);
  isBlocked(under(['regex(find ..)'], { find: '\u{1F600}' }), blockedText(0, 'regex(find ..)'));
  isBlocked(under(['find *'], { find: '\u{1F600}' }), blockedText(0, 'find *'));
  // A star is one word that does not start with a minus: it does not see a collection named -x, ... does.
  assert.equal(under(['count *'], { count: '-x' }).allowed, true);
  isBlocked(under(['count ...'], { count: '-x' }), blockedText(0, 'count ...'));
  isBlocked(under(['regex(count .*)'], { count: '-x' }), blockedText(0, 'regex(count .*)'));
  assert.equal(under(['count *'], { count: '-x' }, ['count ...']).allowed, true);
  // The rule \* is a word.
  isBlocked(under(['count \\*'], { count: '*' }), blockedText(0, 'count \\*'));
  assert.equal(under(['count \\*'], { count: 'x' }).allowed, true);
});

test('performMongo judges with the very words of decide, also inside explain, for a cursor and for a view', () => {
  const inputs = [
    { find: 'orders' }, { explain: { find: 'orders' } }, { explain: { aggregate: 'orders', pipeline: [] } }, { getMore: 5, collection: 'orders' },
    { create: 'v', viewOn: 'orders', pipeline: [] }, { find: 'v' }, { applyOps: [] }, { bulkWrite: 1, ops: [] }, { listCollections: 1 },
    { Find: 'orders' }, { count: '-x' }, { find: '\u{1F600}' },
  ];
  for (const command of inputs) {
    const input = { command };
    const seenByDecide = steady(() => mongodb.decide(target({ allow: ['...'], writes: true, joins: true }), input)).argv;
    // perform reads the very input again, with the same two functions, so the words are the same pure function of the input.
    const seenByPerform = judgeCommand(readCommand(input)).words;
    assert.deepEqual(seenByPerform, seenByDecide, JSON.stringify(command));
    // So a command that the block list lets through at decide is let through at perform, and one that it refuses never reaches perform.
    for (const block of [['find ...'], ['explain ...'], ['...'], ['regex(.*orders.*)'], ['getMore'], ['applyOps']]) {
      const decision = steady(() => mongodb.decide(target({ allow: ['...'], writes: true, joins: true, block }), input));
      const blocked = decision.blocked === true;
      const again = steady(() => mongodb.decide(target({ allow: ['...'], writes: true, joins: true, block }), { command: JSON.parse(JSON.stringify(command)) }));
      assert.deepEqual(again, decision);
      assert.equal(blocked, steady(() => mongodb.decide(target({ allow: ['...'], writes: true, joins: true, block }), input)).blocked === true);
    }
  }
});

test('the warnings: a slow block rule, then an allow rule that a block rule makes dead, each rule in order', () => {
  const warn = (extra) => mongodb.ruleWarnings(target(extra));
  assert.deepEqual(warn({ allow: ['find orders'], block: [] }), []);
  assert.deepEqual(warn({ allow: ['find orders'], block: ['find ...'] }), ['allow[0]: this rule never allows anything: block[0] refuses every command it matches']);
  assert.deepEqual(warn({ allow: ['find orders', 'count *'], block: ['count *', 'find orders'] }), [
    'allow[0]: this rule never allows anything: block[1] refuses every command it matches',
    'allow[1]: this rule never allows anything: block[0] refuses every command it matches',
  ]);
  // The ending is not part of the rule that a block rule covers.
  assert.deepEqual(warn({ allow: ['aggregate orders +key:$out'], writes: true, block: ['aggregate ...'] }), [
    'allow[0]: this rule never allows anything: block[0] refuses every command it matches',
  ]);
  // A regex rule is not judged by its words: the star of the block rule does not cover it, and the command is allowed.
  assert.deepEqual(warn({ allow: ['regex(.*)'], block: ['*'] }), []);
  assert.equal(decide({ find: 'orders' }, { allow: ['regex(.*)'], block: ['*'] }).allowed, true);
  assert.deepEqual(warn({ allow: ['regex(find.*)'], block: ['regex(find.*)'] }), ['allow[0]: this rule never allows anything: block[0] refuses every command it matches']);
  // The endings are cut off before the cover test: a block rule of the words covers the rule with an ending.
  for (const block of ['aggregate orders', 'aggregate *', 'aggregate ...']) {
    assert.deepEqual(warn({ allow: ['aggregate orders +key:$out'], writes: true, block: [block] }), [
      'allow[0]: this rule never allows anything: block[0] refuses every command it matches',
    ], block);
  }
  // No warning when it is not sure: a regex rule on either side, a narrower block rule.
  assert.deepEqual(warn({ allow: ['find orders', 'regex(count .*)'], block: ['regex(find.*)', 'count orders'] }), []);
  assert.deepEqual(warn({ allow: ['find ...'], block: ['find orders'] }), []);
  // A slow block rule comes first, before the warnings of the allow rules, which are in the order of the rules.
  assert.deepEqual(warn({ allow: ['insert orders', 'find orders', 'regex(count .*.*.*x)'], writes: false, block: [SLOW, 'find *'] }), [
    `block[0]: ${mongodb.ruleWarnings(target({ allow: [SLOW] }))[0].replace(/^allow\[0\]: /, '')}`,
    'allow[0]: this rule never allows anything: set "writes": true on the target',
    'allow[1]: this rule never allows anything: block[1] refuses every command it matches',
    mongodb.ruleWarnings(target({ allow: ['regex(count .*.*.*x)'] }))[0].replace('allow[0]', 'allow[2]'),
  ]);
  // The warning of a field is the one of the rule alone, also when a block rule would refuse its sample.
  assert.deepEqual(warn({ allow: ['insert orders'], block: ['insert orders'] }), [
    'allow[0]: this rule never allows anything: set "writes": true on the target',
    'allow[0]: this rule never allows anything: block[0] refuses every command it matches',
  ]);
});

test('the agent notes: one line after the allowed line for a target with a block list, none without', () => {
  const plain = mongodb.agentSection(target());
  assert.ok(!plain.includes('Block rules'));
  assert.equal(mongodb.agentSection(target({ block: [] })), plain);
  assert.equal(mongodb.agentSection({ ...target(), block: undefined }), plain);
  const notes = mongodb.agentSection(target({ block: ['delete ...', 'regex(.*secrets.*)'] }));
  const lines = notes.split('\n');
  const at = lines.findIndex((line) => line.startsWith('- Allowed commands: '));
  assert.equal(lines[at + 1], '- Block rules: delete ...; regex(.*secrets.*) (a command that matches one is refused whatever is allowed, and is never sent to a reviewer)');
  assert.equal(lines.filter((line) => line.includes('Block rules')).length, 1);
  assert.deepEqual(lines.filter((line) => !line.includes('Block rules')), plain.split('\n'));
});

test('the record carries block only when it is not empty, so a session and list_targets of a target without it are unchanged', () => {
  const record = (extra) => mongodb.record({ target: target(extra), program: '/x/mongosh' }, { reviewed: false });
  assert.equal('block' in record({}), false);
  assert.equal('block' in record({ block: [] }), false);
  assert.deepEqual(record({ block: ['delete ...'] }).block, ['delete ...']);
  const text = agentMdText({ targets: [{ ...record({ block: ['delete ...'] }), state: 'up' }] });
  assert.ok(text.includes('- Block rules: delete ...'));
});
