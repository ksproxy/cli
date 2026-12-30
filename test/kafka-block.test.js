import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { InventoryError, validateInventory } from '../src/inventory/inventory.js';
import kafkaKind from '../src/kinds/kafka/index.js';
import { agentMdText } from '../src/cli/agent-md.js';
import { answerCall, reviewRoute } from '../src/server/tools.js';
import { steady } from './steady.js';
import { tempDir } from './temp.js';

// The field block of a kafka target: a command that a block rule matches is refused, whatever allow holds. A block rule
// sees the words of the command as an allow rule does: the first word is the client name (topics, groups), and the
// server, the client file and every other thing that ksproxy gives to the client are not among them. Made-up values only.

const BIN = '/opt/kafka/bin';
const programs = {
  topics: `${BIN}/kafka-topics`,
  groups: `${BIN}/kafka-consumer-groups`,
  configs: `${BIN}/kafka-configs`,
  acls: `${BIN}/kafka-acls`,
  'log-dirs': `${BIN}/kafka-log-dirs`,
  'broker-api-versions': `${BIN}/kafka-broker-api-versions`,
  'console-consumer': `${BIN}/kafka-console-consumer`,
  'run-class': `${BIN}/kafka-run-class`,
};
const ALLOW = ['topics --list', 'topics --describe --topic *', 'groups --list', 'topics --create --topic orders-retry --partitions 6', 'topics ...'];
const target = (extra = {}) => ({
  kind: 'kafka', name: 'kafka-prod', bootstrap: 'broker1.example.com:9093', clientConfig: null, binDir: null, writes: false, allow: ALLOW, programs, ...extra,
});
const decideOnce = (command, extra = {}) => kafkaKind.decide(target(extra), command, {});
const steadyDecide = (t, command, world) => steady(() => kafkaKind.decide(t, command, world));
const decide = (command, extra = {}) => steady(() => decideOnce(command, extra));
const one = (entry) => validateInventory({
  kafka: [{
    name: 'kafka-prod', bootstrap: 'broker1.example.com:9093', allow: ['topics --list'], ...entry,
  }],
}).kafka[0];
const fails = (entry, message) => assert.throws(() => one(entry), (err) => {
  assert.ok(err instanceof InventoryError, err.message);
  assert.equal(err.message, message);
  return true;
});
const blockedText = (n, rule) => `refused for this target by the rule block[${n}]: ${rule}`;
const isBlocked = (decision, reason) => {
  assert.deepEqual(decision, {
    allowed: false, blocked: true, reason, short: 'blocked',
  });
};
const SLOW = 'regex(topics .*.*.*.*.*.*.*.*.*.*.*.*x)';

test('block is a key of the kind: a missing list and [] give [], a list is copied, anything else is an error', () => {
  assert.deepEqual(one({}).block, []);
  assert.deepEqual(one({ block: [] }).block, []);
  const rules = ['topics --delete ...', 'regex(.*orders.*)', '* ...'];
  const checked = one({ block: rules });
  assert.deepEqual(checked.block, rules);
  assert.notEqual(checked.block, rules);
  fails({ block: 'any' }, 'kafka "kafka-prod": block: must be a list of rules');
  fails({ block: ['topics ... x'] }, 'kafka "kafka-prod": block[0]: "..." must be the last word of the rule: topics ... x');
  fails({ block: ['topics', 'regex((a)'] }, 'kafka "kafka-prod": block[1]: regex does not compile: Invalid regular expression: /(a/: Unterminated group');
  fails({ block: [5] }, 'kafka "kafka-prod": block[0]: a rule must be a string');
  // "any" is still refused for allow, whatever block holds.
  fails({ allow: 'any', block: ['topics ...'] }, 'kafka "kafka-prod": allow: "any" is not supported for kafka targets; list the commands');
});

test('block wins over a matching rule, a regex rule, a rule that names a word and a wide rule', () => {
  isBlocked(decide('topics --list', { block: ['topics --list'] }), blockedText(0, 'topics --list'));
  isBlocked(decide('topics --describe --topic orders', { block: ['groups ...', 'topics --describe --topic *'] }), blockedText(1, 'topics --describe --topic *'));
  isBlocked(decide('topics --describe --topic orders', { block: ['regex(.*orders.*)'] }), blockedText(0, 'regex(.*orders.*)'));
  // A rule that writes a word out, which passes the built-in refusals: a write flag with writes on, a client outside the table.
  const writes = { writes: true, allow: ['topics --delete --topic logs-old', 'console-consumer --topic * --max-messages 1'] };
  assert.equal(decide('topics --delete --topic logs-old', writes).allowed, true);
  isBlocked(decide('topics --delete --topic logs-old', { ...writes, block: ['topics --delete ...'] }), blockedText(0, 'topics --delete ...'));
  assert.equal(decide('console-consumer --topic orders --max-messages 1', writes).allowed, true);
  isBlocked(decide('console-consumer --topic orders --max-messages 1', { ...writes, block: ['console-consumer ...'] }), blockedText(0, 'console-consumer ...'));
  // The widest allow rules do not help.
  for (const allow of [['...'], ['regex(.*)'], ['* ...'], ['topics ...']]) {
    isBlocked(decide('topics --list', { allow, block: ['topics --list'] }), blockedText(0, 'topics --list'));
  }
});

test('a blocked command is never sent to a reviewer: no unmatched mark, and reviewRoute gives null', () => {
  const reviewed = { review: true, allow: ['groups --list'] };
  const open = decide('topics --list', reviewed);
  assert.equal(open.unmatched, true);
  assert.deepEqual(reviewRoute('kafka', open, true), { argv: ['topics', '--list'] });
  const refused = decide('topics --list', { ...reviewed, block: ['topics --list'] });
  isBlocked(refused, blockedText(0, 'topics --list'));
  assert.equal(Object.hasOwn(refused, 'unmatched'), false);
  assert.equal(reviewRoute('kafka', refused, true), null);
});

test('the block list comes after the shape checks of the words and before every other check', () => {
  // The shape checks keep their texts: an empty command, a control character, a command over 4096 bytes.
  const every = { block: ['...', '* ...', 'regex(.*)', 'regex()'] };
  assert.equal(decide('', every).short, 'empty command');
  assert.equal(decide('   ', every).short, 'empty command');
  assert.equal(decide('topics\u0001--list', every).short, 'character U+0001 refused');
  assert.equal(decide(`topics ${'a'.repeat(5000)}`, every).short, 'command too long');
  // Every other refusal is replaced by the block text when a block rule matches.
  const cases = [
    'topics --list|x', 'topics --bootstrap-server broker2.example.com:9092 --list', 'topics --bootstrap broker2.example.com:9092 --list',
    'topics --zookeeper zk1.example.com:2181 --list', 'topics --describe --topic /etc/passwd', 'topics --describe --topic @file',
    'topics --delete --topic logs-old', 'Topics --list', '-x --list', 'dump-log x', 'topics --list --verbose',
  ];
  for (const command of cases) {
    assert.notEqual(decide(command).blocked, true, command);
    isBlocked(decide(command, { block: ['regex(.*)'] }), blockedText(0, 'regex(.*)'));
  }
  isBlocked(decide('topics --list|x', { block: ['topics ...'] }), blockedText(0, 'topics ...'));
  isBlocked(decide('topics --bootstrap-server broker2.example.com:9092 --list', { block: ['topics ...'] }), blockedText(0, 'topics ...'));
  isBlocked(decide('topics --delete --topic logs-old', { block: ['topics --delete ...'] }), blockedText(0, 'topics --delete ...'));
});

test('a block rule sees the words as an allow rule does: the client name is the first word, ksproxy options are not there', () => {
  // The client name, not the program name.
  isBlocked(decide('topics --list', { block: ['topics ...'] }), blockedText(0, 'topics ...'));
  assert.equal(decide('topics --list', { block: ['kafka-topics ...'] }).allowed, true);
  assert.equal(decide('topics --list', { block: ['kafka-topics.sh ...'] }).allowed, true);
  assert.equal(decide('topics --list', { block: ['regex(kafka-topics.*)'] }).allowed, true);
  // The server and the client file that ksproxy adds are not among the words.
  assert.equal(decide('topics --list', { block: ['regex(.*broker1.*)'] }).allowed, true);
  assert.equal(decide('topics --list', { block: ['regex(.*bootstrap.*)'] }).allowed, true);
  assert.equal(decide('topics --list', { block: ['topics --bootstrap-server ...'] }).allowed, true);
  // * is one word that does not start with a minus; ... takes the rest, flags too; a regex rule sees the words joined by one space.
  assert.equal(decide('topics --list', { block: ['topics *'] }).allowed, true);
  isBlocked(decide('topics orders', { allow: ['topics *'], block: ['topics *'] }), blockedText(0, 'topics *'));
  isBlocked(decide('topics --list', { block: ['* ...'] }), blockedText(0, '* ...'));
  isBlocked(decide('topics   --list', { block: ['regex(topics --list)'] }), blockedText(0, 'regex(topics --list)'));
  isBlocked(decide('topics\t--list', { block: ['topics --list'] }), blockedText(0, 'topics --list'));
  // A literal \* is the word *.
  assert.equal(decide('topics --list', { block: ['topics \\*'] }).allowed, true);
  isBlocked(decide('topics *', { allow: ['topics \\*'], block: ['topics \\*'] }), blockedText(0, 'topics \\*'));
});

test('a slow regex block rule counts as matching, with the text that says why; a command over 1000 characters too', () => {
  const slow = decideOnce(`topics ${'a'.repeat(30)}`, { block: [SLOW] });
  isBlocked(slow, `refused for this target: the rule block[0] "${SLOW}" timed out after 100 milliseconds on this command, so it counts as matching`);
  assert.equal(decide('topics --list', { block: [SLOW] }).allowed, true);
  const long = `topics ${'a'.repeat(1100)}`;
  const text = decide(long, { block: ['regex(nosuch .*)'] });
  assert.equal(text.blocked, true);
  assert.equal(text.reason, 'refused for this target: the command is longer than 1000 characters, so the rule block[0] "regex(nosuch .*)" counts as matching');
  // A word rule is not affected by the length.
  assert.deepEqual(decide(long, { block: ['nosuch ...'] }), decide(long));
});

const HEAD_KAFKA = {
  reads: [
    ["topics --list", "A topics --list | topics --list"],
    ["topics --describe --topic orders", "A topics --describe --topic * | topics --describe --topic orders"],
    ["topics --describe --topic=orders", "R not on allowlist unmatched"],
    ["topics --delete --topic logs-old", "R writes are off"],
    ["topics --create --topic orders-retry --partitions 6", "R writes are off"],
    ["topics --list --verbose", "R not on allowlist unmatched"],
    ["groups --describe --group billing", "A groups --describe --group * | groups --describe --group billing"],
    ["groups --reset-offsets --group billing --topic orders --to-latest --execute", "R writes are off"],
    ["acls --list", "A regex(acls --list( --principal [A-Za-z:]+)?) | acls --list"],
    ["acls --list --principal User:shop", "A regex(acls --list( --principal [A-Za-z:]+)?) | acls --list --principal User:shop"],
    ["console-consumer --topic orders --max-messages 1", "R unknown kafka command"],
    ["console-consumer --topic orders --offset earliest", "R unknown kafka command"],
    ["kafka-topics --list", "R unknown kafka command"],
    ["topics --bootstrap-server broker1.example.com:9092 --list", "R set by ksproxy"],
    ["topics --bootstrap broker1.example.com:9092 --list", "R set by ksproxy"],
    ["topics --zookeeper zk1:2181 --list", "R fixed option refused"],
    ["topics --describe --topic /etc/passwd", "A topics --describe --topic * | topics --describe --topic /etc/passwd"],
    ["topics --describe --topic @file", "R path refused"],
    ["topics --list|x", "R character \"|\" refused"],
    ["Topics --list", "R unknown kafka command"],
    ["dump-log x", "R unknown kafka command"],
    ["--help", "R starts with \"-\""],
    ["", "R empty command"],
    ["topics\u0001--list", "R character U+0001 refused"],
    ["topics   --list", "A topics --list | topics --list"],
    ["topics\t--list", "A topics --list | topics --list"],
    ["run-class foo", "R unknown kafka command"],
    ["topics --del --topic x", "R writes are off"],
    ["topics -list", "R not on allowlist unmatched"],
  ],
  writes: [
    ["topics --list", "A topics --list | topics --list"],
    ["topics --describe --topic orders", "R not on allowlist unmatched"],
    ["topics --describe --topic=orders", "R not on allowlist unmatched"],
    ["topics --delete --topic logs-old", "A topics --delete --topic logs-old | topics --delete --topic logs-old"],
    ["topics --create --topic orders-retry --partitions 6", "A topics --create --topic orders-retry --partitions 6 | topics --create --topic orders-retry --partitions 6"],
    ["topics --list --verbose", "R not on allowlist unmatched"],
    ["groups --describe --group billing", "R not on allowlist unmatched"],
    ["groups --reset-offsets --group billing --topic orders --to-latest --execute", "A groups --reset-offsets --group billing --topic orders --to-latest --execute | groups --reset-offsets --group billing --topic orders --to-latest --execute"],
    ["acls --list", "R not on allowlist unmatched"],
    ["acls --list --principal User:shop", "R not on allowlist unmatched"],
    ["console-consumer --topic orders --max-messages 1", "A console-consumer --topic * --max-messages 1 | console-consumer --topic orders --max-messages 1"],
    ["console-consumer --topic orders --offset earliest", "R unknown kafka command"],
    ["kafka-topics --list", "R unknown kafka command"],
    ["topics --bootstrap-server broker1.example.com:9092 --list", "R set by ksproxy"],
    ["topics --bootstrap broker1.example.com:9092 --list", "R set by ksproxy"],
    ["topics --zookeeper zk1:2181 --list", "R fixed option refused"],
    ["topics --describe --topic /etc/passwd", "R not on allowlist unmatched"],
    ["topics --describe --topic @file", "R path refused"],
    ["topics --list|x", "R character \"|\" refused"],
    ["Topics --list", "R unknown kafka command"],
    ["dump-log x", "R unknown kafka command"],
    ["--help", "R starts with \"-\""],
    ["", "R empty command"],
    ["topics\u0001--list", "R character U+0001 refused"],
    ["topics   --list", "A topics --list | topics --list"],
    ["topics\t--list", "A topics --list | topics --list"],
    ["run-class foo", "R unknown kafka command"],
    ["topics --del --topic x", "R write needs a rule"],
    ["topics -list", "R not on allowlist unmatched"],
  ],
  none: [
    ["topics --list", "R allowlist is empty unmatched"],
    ["topics --describe --topic orders", "R allowlist is empty unmatched"],
    ["topics --describe --topic=orders", "R allowlist is empty unmatched"],
    ["topics --delete --topic logs-old", "R writes are off"],
    ["topics --create --topic orders-retry --partitions 6", "R writes are off"],
    ["topics --list --verbose", "R allowlist is empty unmatched"],
    ["groups --describe --group billing", "R allowlist is empty unmatched"],
    ["groups --reset-offsets --group billing --topic orders --to-latest --execute", "R writes are off"],
    ["acls --list", "R allowlist is empty unmatched"],
    ["acls --list --principal User:shop", "R allowlist is empty unmatched"],
    ["console-consumer --topic orders --max-messages 1", "R unknown kafka command"],
    ["console-consumer --topic orders --offset earliest", "R unknown kafka command"],
    ["kafka-topics --list", "R unknown kafka command"],
    ["topics --bootstrap-server broker1.example.com:9092 --list", "R set by ksproxy"],
    ["topics --bootstrap broker1.example.com:9092 --list", "R set by ksproxy"],
    ["topics --zookeeper zk1:2181 --list", "R fixed option refused"],
    ["topics --describe --topic /etc/passwd", "R allowlist is empty unmatched"],
    ["topics --describe --topic @file", "R path refused"],
    ["topics --list|x", "R character \"|\" refused"],
    ["Topics --list", "R unknown kafka command"],
    ["dump-log x", "R unknown kafka command"],
    ["--help", "R starts with \"-\""],
    ["", "R empty command"],
    ["topics\u0001--list", "R character U+0001 refused"],
    ["topics   --list", "R allowlist is empty unmatched"],
    ["topics\t--list", "R allowlist is empty unmatched"],
    ["run-class foo", "R unknown kafka command"],
    ["topics --del --topic x", "R writes are off"],
    ["topics -list", "R allowlist is empty unmatched"],
  ],
  wide: [
    ["topics --list", "R not on allowlist unmatched"],
    ["topics --describe --topic orders", "R not on allowlist unmatched"],
    ["topics --describe --topic=orders", "R not on allowlist unmatched"],
    ["topics --delete --topic logs-old", "R writes are off"],
    ["topics --create --topic orders-retry --partitions 6", "R writes are off"],
    ["topics --list --verbose", "R not on allowlist unmatched"],
    ["groups --describe --group billing", "R not on allowlist unmatched"],
    ["groups --reset-offsets --group billing --topic orders --to-latest --execute", "R writes are off"],
    ["acls --list", "R not on allowlist unmatched"],
    ["acls --list --principal User:shop", "R not on allowlist unmatched"],
    ["console-consumer --topic orders --max-messages 1", "R unknown kafka command"],
    ["console-consumer --topic orders --offset earliest", "R unknown kafka command"],
    ["kafka-topics --list", "R unknown kafka command"],
    ["topics --bootstrap-server broker1.example.com:9092 --list", "R set by ksproxy"],
    ["topics --bootstrap broker1.example.com:9092 --list", "R set by ksproxy"],
    ["topics --zookeeper zk1:2181 --list", "R fixed option refused"],
    ["topics --describe --topic /etc/passwd", "R not on allowlist unmatched"],
    ["topics --describe --topic @file", "R path refused"],
    ["topics --list|x", "R character \"|\" refused"],
    ["Topics --list", "R unknown kafka command"],
    ["dump-log x", "R unknown kafka command"],
    ["--help", "R starts with \"-\""],
    ["", "R empty command"],
    ["topics\u0001--list", "R character U+0001 refused"],
    ["topics   --list", "R not on allowlist unmatched"],
    ["topics\t--list", "R not on allowlist unmatched"],
    ["run-class foo", "R unknown kafka command"],
    ["topics --del --topic x", "R writes are off"],
    ["topics -list", "R not on allowlist unmatched"],
  ],
};
const KAFKA_TARGETS = {
  reads: { writes: false, allow: ['topics --list', 'topics --describe --topic *', 'groups --list', 'groups --describe --group *', 'regex(acls --list( --principal [A-Za-z:]+)?)'] },
  writes: {
    writes: true,
    allow: ['topics --list', 'topics --create --topic orders-retry --partitions 6', 'topics --delete --topic logs-old', 'console-consumer --topic * --max-messages 1',
      'groups --reset-offsets --group billing --topic orders --to-latest --execute'],
  },
  none: { writes: false, allow: [] },
  wide: { writes: false, allow: ['topics ...', 'groups ...', 'regex(.*)'] },
};
const summary = (d) => (d.allowed ? `A ${d.rule} | ${d.argv.join(' ')}` : `R ${d.short}${d.unmatched ? ' unmatched' : ''}${d.needs ? ` needs ${d.needs}` : ''}`);
const kafka = (name, extra = {}) => target({ ...KAFKA_TARGETS[name], ...extra });

test('only narrower (a): no block, a missing block and [] decide as the head did, every field the same', () => {
  let rows = 0;
  for (const [name, table] of Object.entries(HEAD_KAFKA)) {
    for (const [command, want] of table) {
      const plain = steadyDecide(kafka(name), command, {});
      assert.equal(summary(plain), want, `${name}: ${command}`);
      assert.deepEqual(steadyDecide(kafka(name, { block: [] }), command, {}), plain, `${name} []: ${command}`);
      assert.deepEqual(steadyDecide(kafka(name, { block: undefined }), command, {}), plain, `${name} undefined: ${command}`);
      rows += 1;
    }
  }
  assert.ok(rows > 100, `${rows} rows`);
});

test('only narrower (b): with block a command is refused with the block text, or decided exactly as without the field', () => {
  const blocks = [['topics --list'], ['topics --delete ...', 'groups --list'], ['regex(.*orders.*)'], ['regex(nosuch .*)', 'acls ...'], ['*'], ['topics ...'], ['console-consumer ...']];
  let refused = 0;
  let same = 0;
  for (const [name, table] of Object.entries(HEAD_KAFKA)) {
    for (const block of blocks) {
      for (const [command] of table) {
        const without = steadyDecide(kafka(name), command, {});
        const withBlock = steadyDecide(kafka(name, { block }), command, {});
        if (withBlock.blocked === true) {
          refused += 1;
          assert.equal(withBlock.allowed, false);
          assert.equal(withBlock.short, 'blocked');
          assert.match(withBlock.reason, /^refused for this target by the rule block\[\d\]: /);
          assert.deepEqual(Object.keys(withBlock), ['allowed', 'blocked', 'reason', 'short']);
          // A command whose words could not be read was refused with its own text before.
          assert.ok(!['empty command', 'character U+0001 refused'].includes(without.short), command);
        } else {
          same += 1;
          assert.deepEqual(withBlock, without, `${name} ${JSON.stringify(block)}: ${command}`);
        }
      }
    }
  }
  assert.ok(refused > 40 && same > 200, `${refused} refused, ${same} the same`);
});

test('block opens nothing: a command that no rule allows is not allowed by a block rule, and the first matching rule is named', () => {
  const d = decide('groups --describe --group billing', { block: ['topics ...'] });
  assert.equal(d.allowed, false);
  assert.equal(d.unmatched, true);
  isBlocked(decide('topics --list', { block: ['groups ...', 'topics ...', 'topics --list'] }), blockedText(1, 'topics ...'));
});

test('forms a block rule does not see: --x=v, the order of flags, a short form, one dash, letter case, a file, another client', () => {
  const writes = (allow, block) => target({ writes: true, allow, block });
  const run = (allow, block, command) => steadyDecide(writes(allow, block), command, {});
  const sees = (allow, block, command) => isBlocked(run(allow, block, command), blockedText(0, block[0]));
  const passes = (allow, block, command) => {
    const decision = run(allow, block, command);
    assert.equal(decision.allowed, true, `${command}: ${decision.reason}`);
    assert.deepEqual(decision, run(allow, [], command));
  };
  // A flag as --x=v against --x v.
  const describe = ['topics --describe --topic orders'];
  sees(describe, describe, describe[0]);
  passes(['topics --describe --topic=orders'], describe, 'topics --describe --topic=orders');
  sees(['topics --describe --topic=orders'], ['topics --describe --topic=orders'], 'topics --describe --topic=orders');
  passes(['topics --describe --topic *'], ['topics --describe --topic=orders'], 'topics --describe --topic orders');
  // The order of flags.
  passes(['topics --topic * --describe'], describe, 'topics --topic orders --describe');
  // A shortened flag: a client takes --del for --delete. And one dash against two.
  const drop = ['topics --delete --topic logs-old'];
  sees(drop, ['topics --delete ...'], drop[0]);
  passes(['topics --del --topic *'], ['topics --delete ...'], 'topics --del --topic logs-old');
  passes(['topics -delete --topic *'], ['topics --delete ...'], 'topics -delete --topic logs-old');
  passes(['topics -d --topic *'], ['topics --delete ...'], 'topics -d --topic logs-old');
  // Letter case: the words are compared as written.
  passes(['topics --DELETE --topic *'], ['topics --delete ...'], 'topics --DELETE --topic logs-old');
  passes(['topics --DELETE --topic *'], ['regex(.*delete.*)'], 'topics --DELETE --topic logs-old');
  // A value in a file: the words name the file, never what it holds.
  const alter = 'configs --alter --entity-type topics --entity-name orders --add-config-file props.txt';
  passes([alter], ['regex(.*retention.*)'], alter);
  passes([alter], ['configs --alter --entity-type topics --entity-name orders --add-config retention.ms=1'], alter);
  // Another client that does the same thing.
  const viaClass = 'run-class kafka.admin.TopicCommand --delete --topic logs-old';
  passes([viaClass], ['topics --delete ...'], viaClass);
  sees([viaClass], ['regex(.*--delete.*)'], viaClass);
  sees([viaClass], ['run-class ...'], viaClass);
  // A star is one word that does not start with a minus: it does not see a flag.
  passes(['topics --delete --topic logs-old'], ['topics --delete *'], 'topics --delete --topic logs-old');
  sees(['topics --delete --topic logs-old'], ['topics --delete ...'], 'topics --delete --topic logs-old');
  // The name of a topic with another spelling is another word.
  passes(['topics --describe --topic *'], ['topics --describe --topic orders'], 'topics --describe --topic Orders');
});

test('the same words: an empty word is never there, and one word never holds a space', () => {
  isBlocked(decide('topics    --list', { block: ['regex(topics --list)'] }), blockedText(0, 'regex(topics --list)'));
  assert.equal(decide('topics --list', { block: ['regex(topics  --list)'] }).allowed, true);
  assert.equal(decide('topics --list', { block: ['regex( topics --list)'] }).allowed, true);
  assert.equal(decide('topics --list', { block: ['regex(topics --list )'] }).allowed, true);
});

// The patterns that surely never match, with the text of the warning of each.
const LIMIT = ' (a command whose words joined are over 1000 characters is refused by every regex rule anyway)';
const SPACE_START = `this pattern starts with a space, which never matches: the words of a command never start with a space${LIMIT}`;
const SPACE_END = `this pattern ends with a space, which never matches: the words of a command never end with a space${LIMIT}`;
const SPACE_TWO = `this pattern writes two spaces in a row, which never match: the words of a command are joined by single spaces${LIMIT}`;
const TAB = `this pattern writes a tab, which never matches: the words of a command hold no tab and are joined by single spaces${LIMIT}`;
const BREAK = `this pattern writes a line break, which never matches: the words of a command hold no line break${LIMIT}`;
const NEVER = [
  ['regex( topics.*)', SPACE_START], ['regex(^ topics.*)', SPACE_START], ['regex(\\ topics.*)', SPACE_START], ['regex(( )topics.*)', SPACE_START],
  ['regex(topics.* )', SPACE_END], ['regex(topics.* $)', SPACE_END], ['regex(topics --list\\ )', SPACE_END],
  ['regex(topics  --list)', SPACE_TWO], ['regex(topics --list +? x)', SPACE_TWO], ['regex(topics {1,2}? x)', SPACE_TWO], ['regex(topics\\ \\ x)', SPACE_TWO],
  ['regex(topics {2}x)', SPACE_TWO], ['regex(x(?: a  b)y)', SPACE_TWO],
  ['regex(topics\\t--list)', TAB], ['regex(topics\t--list)', TAB], ['regex(x(?:\\t)y.*)', TAB],
  ['regex(topics\\n--list)', BREAK], ['regex(topics\\r--list.*)', BREAK], ['regex(topics\n--list)', BREAK],
];
// Patterns that do match a command, or that may: no warning.
const SILENT = [
  'regex(topics .*)', 'regex(.*orders.*)', 'regex(topics --list)', 'regex(topics  *--list)', 'regex(topics( |x)--list)', 'regex(( |x)topics.*)', 'regex( ?topics.*)',
  'regex(topics.* ?)', 'regex(topics( )?--list)', 'regex(topics[ ]{2}--list)', 'regex(topics --list|topics  x)', 'regex((?: a)?topics.*)', 'regex(topics(?= ) --list)',
  'regex(topics +--list)', 'regex(topics\\s+--list)', 'regex(topics\\\\t)', 'regex(topics\\.x)', 'regex(topics\\x20\\x20x)', 'regex(topics\\ --list)', 'regex([\\t]topics)',
  'regex(topics(\\t)?--list)', 'regex(topics(?:\\n)*--list)', 'topics \\ta', 'topics --list', 'regex(topics\\ {0,2}--list)', 'regex(( x  )?topics.*)', 'regex(topics --list+?)',
  'regex(x(?:  |y)z.*)', 'regex(topics(  )?.*)', 'regex(topics(?!  ).*)', 'regex(topics [^ ]+)', 'regex(topics [^\\]]+)',
];

test('the warning of a regex block rule that surely never matches: a space at the start or end, two spaces, a tab, a line break', () => {
  const warn = (rule) => kafkaKind.ruleWarnings(target({ allow: ['acls --list'], block: [rule] }));
  for (const [rule, text] of NEVER) assert.deepEqual(warn(rule), [`block[0]: ${text}`], rule);
  for (const rule of SILENT) assert.deepEqual(warn(rule), [], rule);
  assert.deepEqual(kafkaKind.ruleWarnings(target({ allow: ['acls --list'], block: ['topics ...', 'regex(topics  x)'] })), [`block[1]: ${SPACE_TWO}`]);
  // One warning for a rule with several faults: the first of the order start, end, two spaces, tab, line break.
  assert.deepEqual(warn('regex( topics  x )'), [`block[0]: ${SPACE_START}`]);
  assert.deepEqual(warn('regex(topics\\t\\n)'), [`block[0]: ${TAB}`]);
});

test('every "never matches" text is true: a command whose words joined are over 1000 characters is blocked by the warned rule', () => {
  const long = `topics ${'a'.repeat(1100)}`;
  for (const [rule] of NEVER) assert.equal(decide(long, { block: [rule] }).blocked, true, rule);
});

test('no warned pattern matches any command of a table, and the silent patterns that can match do', () => {
  const words = ['topics', '--list', 'orders', 'x', 'a.b', 'Topics', 'x=1', '-x'];
  const commands = [];
  for (const one of words) {
    commands.push(one);
    for (const two of words) {
      commands.push(`${one} ${two}`);
      for (const three of ['a', '-x']) commands.push(`${one} ${two} ${three}`);
    }
  }
  commands.push('topics  --list', ' topics --list', 'topics --list ', 'topics\t--list', 'topics --list\t');
  const wide = { writes: true, allow: ['...', 'regex(.*)', '* ...', 'topics ...'] };
  for (const [rule] of NEVER) {
    for (const command of commands) {
      assert.equal(decide(command, { ...wide, block: [rule] }).blocked, undefined, `${rule} on ${JSON.stringify(command)}`);
    }
  }
  for (const rule of ['regex(topics .*)', 'regex(topics --list)', 'regex(.*list.*)']) {
    assert.equal(decide('topics --list', { block: [rule] }).blocked, true, rule);
  }
});

// The first word of a word rule that no command can have and run.
const NOT_CLIENT = (word) => `this rule never refuses a command that runs: its first word "${word}" is not a client name (a client name is small letters, digits and "-", and starts with a letter or a digit)`;
const PROGRAM_WORD = '; the first word of a kafka command is the client name without "kafka-", such as topics';
const PROGRAM = (word) => `this rule only sees a command that starts with "${word}", which would run the client kafka-${word}: the first word of a kafka command is the client name without "kafka-", such as topics`;

test('the warning of a block rule whose first word no command can have: a program name with .sh, a capital, a dash, a character that is not plain', () => {
  const warn = (...block) => kafkaKind.ruleWarnings(target({ allow: ['regex(acls --list)'], block }));
  assert.deepEqual(warn('kafka-topics.sh --list'), [`block[0]: ${NOT_CLIENT('kafka-topics.sh')}${PROGRAM_WORD}`]);
  assert.deepEqual(warn('kafka-consumer-groups.sh ...'), [`block[0]: ${NOT_CLIENT('kafka-consumer-groups.sh')}${PROGRAM_WORD}`]);
  assert.deepEqual(warn('Topics ...'), [`block[0]: ${NOT_CLIENT('Topics')}`]);
  assert.deepEqual(warn('--help'), [`block[0]: ${NOT_CLIENT('--help')}`]);
  assert.deepEqual(warn('\\* ...'), [`block[0]: ${NOT_CLIENT('\\*')}`]);
  assert.deepEqual(warn("'topics' ..."), [`block[0]: ${NOT_CLIENT("'topics'")}`]);
  assert.deepEqual(warn('topics ...', '  Groups  x'), [`block[1]: ${NOT_CLIENT('Groups')}`]);
  // The program name without .sh is a client name, so a command that starts with it can run (the client kafka-kafka-topics).
  assert.deepEqual(warn('kafka-topics --list'), [`block[0]: ${PROGRAM('kafka-topics')}`]);
  // Silent: a client name, a star, three dots, a client outside the table, a regex rule.
  for (const rule of ['topics ...', 'groups --list', '* ...', '*', '...', 'console-consumer ...', 'run-class x', '9x ...', 'regex(Topics.*)', 'regex(kafka-topics.*)']) {
    assert.deepEqual(warn(rule), [], rule);
  }
});

test('the first-word warnings are true: no command that starts with the word runs, with any allow list', () => {
  const wide = { writes: true, allow: ['...', 'regex(.*)', '* ...', 'kafka-topics.sh ...', 'Topics ...', '--help', '\\* ...', "'topics' ..."] };
  for (const command of ['kafka-topics.sh --list', 'kafka-consumer-groups.sh --list', 'Topics --list', '--help', '* --list', "'topics' --list", 'Groups x']) {
    const decision = decide(command, wide);
    assert.equal(decision.allowed, false, command);
    assert.equal(decision.unmatched === undefined || decision.unmatched === true, true);
  }
  // A command that starts with a program name without .sh can run, when a rule names it and the client is there.
  const named = { writes: true, allow: ['kafka-topics --list'], programs: { ...programs, 'kafka-topics': '/opt/kafka/bin/kafka-kafka-topics' } };
  assert.equal(decide('kafka-topics --list', named).allowed, true);
  isBlocked(decide('kafka-topics --list', { ...named, block: ['kafka-topics ...'] }), blockedText(0, 'kafka-topics ...'));
});

test('the warning of a block rule with a control character in a word: it never matches', () => {
  const warn = (...block) => kafkaKind.ruleWarnings(target({ allow: ['acls --list'], block }));
  const text = (i) => `block[${i}]: this rule never refuses anything: it holds a control character, and a command with a control character is refused`;
  assert.deepEqual(warn('topics \u0001a'), [text(0)]);
  assert.deepEqual(warn('topics --list', 'topics \u001b[0m ...', 'regex(.*\u0001.*)'), [text(1)]);
  // A line break only cuts the rule, as it does for allow.
  assert.deepEqual(warn('topics\n--list'), []);
  assert.equal(decide('topics \u0001a', { block: ['topics \u0001a'] }).short, 'character U+0001 refused');
});

test('the warnings: a slow or never matching block rule first, then the old warnings, then an allow rule that a block rule makes dead', () => {
  const warn = (extra) => kafkaKind.ruleWarnings(target(extra));
  assert.deepEqual(warn({ allow: ['topics --list'], block: [] }), []);
  assert.deepEqual(warn({ allow: ['topics --list'], block: undefined }), []);
  const dead = (n, m) => `allow[${n}]: this rule never allows anything: block[${m}] refuses every command it matches`;
  assert.deepEqual(warn({ allow: ['topics --list'], block: ['topics ...'] }), [dead(0, 0)]);
  assert.deepEqual(warn({ allow: ['topics --list', 'groups *'], block: ['groups ...', 'topics --list'] }), [dead(0, 1), dead(1, 0)]);
  assert.deepEqual(warn({ allow: ['topics ...'], block: ['topics ...'] }), [dead(0, 0)]);
  // No warning when it is not sure.
  assert.deepEqual(warn({ allow: ['topics ...'], block: ['topics --list'] }), []);
  assert.deepEqual(warn({ allow: ['topics --list'], block: ['topics *'] }), []);
  assert.deepEqual(warn({ allow: ['topics *'], block: ['topics --list'] }), []);
  assert.deepEqual(warn({ allow: ['regex(topics .*)'], block: ['topics ...'] }), []);
  assert.deepEqual(warn({ allow: ['topics --list'], block: ['regex(topics .*)'] }), []);
  // A block rule that matches is silent, also one with a character that is not plain: block comes before that check.
  assert.deepEqual(warn({ allow: ['topics --list'], block: ["topics 'a b'", 'topics a|b', 'regex(.*;.*)'] }), []);
  // The slow warning of block comes before the warnings of allow, and block[N] is never read as allow[N].
  const slowAllow = 'regex(topics .*.*.*.*.*.*.*.*.*.*.*.*y)';
  assert.deepEqual(warn({ allow: ['topics --list', slowAllow], block: [SLOW, 'topics --list'] }), [
    'block[0]: this pattern can be very slow on some inputs',
    'allow[1]: this pattern can be very slow on some inputs',
    dead(0, 1),
  ]);
});

test('the warnings of the block list come in the order of the rules: slow, never matching and first word together', () => {
  const warn = (...block) => kafkaKind.ruleWarnings(target({ allow: ['regex(topics.*)'], block }));
  const found = warn(SLOW, 'topics \u0001a', 'kafka-topics.sh --list', 'regex(topics  x)', SLOW);
  assert.deepEqual(found.map((text) => /^block\[(\d)\]/.exec(text)[1]), ['0', '1', '2', '3', '4']);
  assert.equal(found[0], 'block[0]: this pattern can be very slow on some inputs');
  assert.equal(found[4], 'block[4]: this pattern can be very slow on some inputs');
  assert.match(found[1], /^block\[1\]: this rule never refuses anything: it holds a control character/);
  assert.match(found[3], /^block\[3\]: this pattern writes two spaces in a row/);
});

test('the warnings of allow stay as before for a target without block', () => {
  const allow = ['topics --list', 'topics --describe --zookeeper *', 'regex(topics .*.*.*.*.*.*.*.*.*.*.*.*y)', 'Topics --list', 'topics --create --topic x'];
  const before = kafkaKind.ruleWarnings(target({ allow }));
  assert.deepEqual(before, [
    'allow[2]: this pattern can be very slow on some inputs',
    'allow[3]: this rule never allows anything: the first word of a kafka rule is a client name of small letters, digits and "-" that starts with a letter or a digit',
    'allow[1]: this rule never allows anything: write the value of "--zookeeper" in the rule',
    'allow[4]: this rule never allows anything: set "writes": true on the target',
  ].sort((a, b) => before.indexOf(a) - before.indexOf(b)));
  assert.deepEqual(kafkaKind.ruleWarnings(target({ allow, block: [] })), before);
});

test('the agent notes: one line after the allowed line for a target with a block list, none without', () => {
  const session = (extra) => ({
    kind: 'kafka', name: 'kafka-prod', description: '', bootstrap: 'broker1.example.com:9093', clientConfig: null, writes: false, binDir: null, programs, state: 'up', allow: ['topics --list'], ...extra,
  });
  const plain = kafkaKind.agentSection(session({}));
  assert.ok(!plain.includes('Block rules'));
  assert.equal(kafkaKind.agentSection(session({ block: [] })), plain);
  assert.equal(kafkaKind.agentSection(session({ block: undefined })), plain);
  const lines = kafkaKind.agentSection(session({ block: ['topics --delete ...', 'regex(.*orders.*)'] })).split('\n');
  const at = lines.findIndex((line) => line.startsWith('- Allowed commands: '));
  assert.equal(lines[at + 1], '- Block rules: topics --delete ...; regex(.*orders.*) (a command that matches one is refused whatever is allowed, and is never sent to a reviewer)');
  assert.deepEqual(lines.filter((line) => !line.includes('Block rules')), plain.split('\n'));
  const reviewed = kafkaKind.agentSection(session({ review: true, block: ['topics ...'] })).split('\n');
  assert.equal(reviewed[reviewed.findIndex((line) => line.startsWith('- Allowed commands: ')) + 1], '- Block rules: topics ... (a command that matches one is refused whatever is allowed, and is never sent to a reviewer)');
  assert.ok(agentMdText({ targets: [session({ block: ['topics ...'] })] }).includes('- Block rules: topics ...'));
});

test('the record carries block only when it is not empty, and the session target decides with it', () => {
  const record = (entry) => kafkaKind.record({ target: one(entry), programs }, { reviewed: false });
  assert.equal(Object.hasOwn(record({}), 'block'), false);
  assert.equal(Object.hasOwn(record({ block: [] }), 'block'), false);
  assert.deepEqual(record({ block: ['topics ...'] }).block, ['topics ...']);
  assert.deepEqual(Object.keys(record({ block: ['topics ...'] })), [
    'kind', 'name', 'description', 'allow', 'block', 'bootstrap', 'clientConfig', 'writes', 'binDir', 'programs', 'state',
  ]);
  assert.deepEqual(Object.keys(record({})), ['kind', 'name', 'description', 'allow', 'bootstrap', 'clientConfig', 'writes', 'binDir', 'programs', 'state']);
  const session = record({ allow: ['topics --list'], block: ['topics --list'] });
  isBlocked(steadyDecide(session, 'topics --list', {}), blockedText(0, 'topics --list'));
  assert.equal(steadyDecide({ ...session, block: undefined }, 'topics --list', {}).allowed, true);
});

// The tool: a blocked call never reaches the client, and an allowed one does.
const base = fs.realpathSync(tempDir('ks-kb-'));
fs.mkdirSync(path.join(base, 'st', 'logs'), { recursive: true, mode: 0o700 });
fs.mkdirSync(path.join(base, 'cfg'), { recursive: true, mode: 0o700 });
after(() => fs.rmSync(base, { recursive: true, force: true }));

test('kafka_exec: a blocked call is refused and no client runs, also with review; other calls run as before', async () => {
  const calls = path.join(base, 'calls.log');
  const client = path.join(base, 'kafka-topics');
  fs.writeFileSync(client, `#!/bin/sh\necho "$*" >> '${calls}'\n`, { mode: 0o755 });
  const env = {
    PATH: process.env.PATH, HOME: base, KSPROXY_STATE_DIR: path.join(base, 'st'), KSPROXY_CONFIG_DIR: path.join(base, 'cfg'),
  };
  const make = (name, extra) => ({
    kind: 'kafka', name, description: '', allow: ['topics --list', 'topics --describe --topic *'], bootstrap: 'broker1.example.com:9093', clientConfig: null, writes: false, binDir: null, programs: { topics: client }, state: 'up', ...extra,
  });
  const targets = [
    make('fenced', { block: ['topics --describe ...'] }),
    make('reviewed', { review: true, allow: ['groups --list'], block: ['topics --list'] }),
  ];
  const open = new Map(targets.map((target) => [`kafka:${target.name}`, { target, secrets: {} }]));
  const count = () => (fs.existsSync(calls) ? fs.readFileSync(calls, 'utf8').trim().split('\n').filter(Boolean).length : 0);
  let asked = 0;
  const review = async () => {
    asked += 1;
    return { allowed: true, certainty: 'sure', reason: 'fine' };
  };
  const ask = (name, input) => answerCall({
    kind: 'kafka', name, input, timeoutSeconds: 30,
  }, {
    calls: open, session: { targets }, env, signal: new AbortController().signal, review, stderr: process.stderr,
  });
  for (const [name, command] of [['fenced', 'topics --describe --topic orders'], ['reviewed', 'topics --list']]) {
    const r = await ask(name, command);
    assert.equal(r.isError, true, r.text);
    assert.match(r.text, /refused for this target by the rule block\[0\]: topics --(describe \.\.\.|list)/);
  }
  assert.equal(count(), 0);
  assert.equal(asked, 0);
  const ok = await ask('fenced', 'topics --list');
  assert.equal(ok.isError, false, ok.text);
  assert.equal(count(), 1);
  // A reviewed command that no rule matches still goes to the reviewer, unless a block rule matches it.
  const viaReview = await ask('reviewed', 'topics --describe --topic orders');
  assert.equal(viaReview.isError, false, viaReview.text);
  assert.equal(asked, 1);
  assert.equal(count(), 2);
});

test('the example of the page loads without a warning, and does what the page says', () => {
  const page = fs.readFileSync(fileURLToPath(new URL('../docs/kinds/kafka.md', import.meta.url)), 'utf8');
  const section = page.slice(page.indexOf('## Block rules'));
  const entry = JSON.parse(/```json\n([\s\S]*?)\n```/.exec(section)[1]);
  const t = one(entry);
  assert.deepEqual(kafkaKind.ruleWarnings(t), []);
  const at = (command) => steadyDecide({ ...t, programs }, command, {});
  assert.equal(at('topics --list').allowed, true);
  assert.equal(at('topics --create --topic shop-events --partitions 3').allowed, true);
  isBlocked(at('topics --create --topic orders --partitions 3'), blockedText(0, entry.block[0]));
  // Another name, another spelling and another client are not seen by the first rule.
  assert.equal(at('topics --create --topic orders-retry --partitions 3').allowed, true);
  isBlocked(at('topics --describe --topic audit-log'), blockedText(1, entry.block[1]));
  isBlocked(at('groups --describe --group audit'), blockedText(1, entry.block[1]));
  assert.equal(at('topics --describe --topic Audit-Log').allowed, true);
  assert.equal(at('topics --describe --topic orders').allowed, true);
});

test('the sentences of the page about rules that stop nothing you meant are true', () => {
  const page = fs.readFileSync(fileURLToPath(new URL('../docs/kinds/kafka.md', import.meta.url)), 'utf8');
  const section = page.slice(page.indexOf('## Block rules'), page.indexOf('## Examples'));
  const never = section.slice(section.indexOf('- **A rule that never blocks a command that runs.**'), section.indexOf('- **A rule that only sees a command you did not mean.**'));
  const only = section.slice(section.indexOf('- **A rule that only sees a command you did not mean.**'), section.indexOf('- **A rule that allows nothing.**'));
  assert.ok(never.length > 0 && only.length > 0);
  // The sure warnings stay under "never"; the others are not there and say nothing of "never".
  assert.ok(never.includes('kafka-topics.sh --list') && !never.includes('only sees a command that starts with'));
  assert.ok(only.includes('which would run the client `kafka-kafka-topics`') || only.includes('would run the client `kafka-kafka-topics`'));
  assert.ok(!/\bnever\b/.test(only), only);
  const warn = (...block) => kafkaKind.ruleWarnings(target({ allow: ['regex(topics .*)'], block }));
  // kafka-topics as a first word can block a command that runs.
  const named = { writes: true, allow: ['kafka-topics --list'], programs: { ...programs, 'kafka-topics': '/opt/kafka/bin/kafka-kafka-topics' } };
  isBlocked(decide('kafka-topics --list', { ...named, block: ['kafka-topics ...'] }), blockedText(0, 'kafka-topics ...'));
  assert.equal(decide('topics --list', { block: ['kafka-topics ...'] }).allowed, true);
  // The program name inside a pattern: no warning, and it does not see topics --list.
  assert.deepEqual(warn('regex(kafka-topics\\.sh .*)'), []);
  assert.equal(decide('topics --list', { block: ['regex(kafka-topics\\.sh .*)'] }).allowed, true);
  // A rule on an option that ksproxy adds: no warning, it sees only a command that is refused anyway.
  for (const rule of ['topics --bootstrap-server ...', 'topics --command-config ...']) {
    assert.deepEqual(warn(rule), [], rule);
    assert.equal(decide('topics --list', { block: [rule] }).allowed, true, rule);
  }
  const given = decide('topics --bootstrap-server broker2.example.com:9092 --list');
  assert.equal(given.allowed, false);
  assert.equal(given.short, 'set by ksproxy');
  assert.equal(decide('topics --command-config x.properties --list').short, 'set by ksproxy');
  isBlocked(decide('topics --bootstrap-server broker2.example.com:9092 --list', { block: ['topics --bootstrap-server ...'] }), blockedText(0, 'topics --bootstrap-server ...'));
  assert.equal(decide('topics --bootstrap-server broker2.example.com:9092 --list', { block: ['topics --bootstrap-server broker2.example.com:9092'] }).blocked, undefined);
});

test('the page says that doctor runs its own fixed check, and the code does', async () => {
  const page = fs.readFileSync(fileURLToPath(new URL('../docs/kinds/kafka.md', import.meta.url)), 'utf8');
  assert.ok(page.includes('- **`ksproxy doctor`.** It runs its own fixed check, `kafka-topics --list` with the server and the client file of the target, and does not read `allow` or `block`.'));
  const seen = path.join(base, 'doctor.log');
  const client = path.join(base, 'doctor-topics');
  fs.writeFileSync(client, `#!/bin/sh\necho "$*" >> '${seen}'\necho orders\n`, { mode: 0o755 });
  const opened = { target: target({ allow: ['groups --list'], block: ['topics ...', 'regex(.*)'], clientConfig: '/etc/kafka/client.properties' }), programs: { topics: client } };
  const result = await kafkaKind.doctor(opened, {
    env: { PATH: process.env.PATH, KSPROXY_STATE_DIR: path.join(base, 'st') }, secrets: {}, timeoutMs: 10000, signal: new AbortController().signal,
  });
  assert.equal(result.ok, true, result.detail);
  assert.equal(fs.readFileSync(seen, 'utf8').trim(), '--bootstrap-server broker1.example.com:9093 --command-config /etc/kafka/client.properties --list');
});
