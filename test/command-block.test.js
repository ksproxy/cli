import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { InventoryError, validateInventory } from '../src/inventory/inventory.js';
import commandKind from '../src/kinds/command/index.js';
import { agentMdText } from '../src/cli/agent-md.js';
import { answerCall, reviewRoute } from '../src/server/tools.js';
import { steady } from './steady.js';
import { tempDir } from './temp.js';

// The field block of a command target: a command that a block rule matches is refused, whatever allow holds. A block
// rule sees the words that the agent gives, which come after the program and its fixed arguments: neither is among them.
// Made-up values only.

const PROGRAM = '/usr/local/bin/report';
const ALLOW = ['usage *', 'summary', 'report --format json', 'regex(usage (daily|weekly))', 'stats ...', '--version'];
const target = (extra = {}) => ({
  kind: 'command', name: 'disk-report', program: PROGRAM, args: ['--format', 'text'], env: {}, allow: ALLOW, ...extra,
});
const decideRaw = (command, extra = {}) => commandKind.decide(target(extra), command);
const decide = (command, extra = {}) => steady(() => decideRaw(command, extra));
const one = (entry) => validateInventory({
  command: [{
    name: 'disk-report', program: PROGRAM, allow: ['summary'], ...entry,
  }],
}).command[0];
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
const SLOW = 'regex(usage .*.*.*.*.*.*.*.*.*.*.*.*x)';

test('block is a key of the kind: a missing list and [] give [], a list is copied, anything else is an error', () => {
  assert.deepEqual(one({}).block, []);
  assert.deepEqual(one({ block: [] }).block, []);
  const rules = ['usage secrets', 'regex(.*audit.*)', '* ...'];
  const checked = one({ block: rules });
  assert.deepEqual(checked.block, rules);
  assert.notEqual(checked.block, rules);
  fails({ block: 'any' }, 'command "disk-report": block: must be a list of rules');
  fails({ block: ['usage ... x'] }, 'command "disk-report": block[0]: "..." must be the last word of the rule: usage ... x');
  fails({ block: ['summary', 'regex((a)'] }, 'command "disk-report": block[1]: regex does not compile: Invalid regular expression: /(a/: Unterminated group');
  fails({ block: [5] }, 'command "disk-report": block[0]: a rule must be a string');
  // A lookaround is refused in allow of a command target, and a block rule may use one: it opens nothing.
  assert.deepEqual(one({ block: ['regex(usage (?!x).*)'] }).block, ['regex(usage (?!x).*)']);
  fails({ allow: 'any', block: ['usage ...'] }, 'command "disk-report": allow: "any" is not supported for command targets; list the commands');
});

test('block wins over a matching rule, a regex rule, a rule that names a word and a wide rule', () => {
  isBlocked(decide('usage disk', { block: ['usage disk'] }), blockedText(0, 'usage disk'));
  isBlocked(decide('usage disk', { block: ['stats ...', 'usage *'] }), blockedText(1, 'usage *'));
  isBlocked(decide('usage daily', { block: ['regex(usage (daily|weekly))'] }), blockedText(0, 'regex(usage (daily|weekly))'));
  isBlocked(decide('summary', { block: ['regex(.*ary)'] }), blockedText(0, 'regex(.*ary)'));
  // A rule that writes a word out: a first word with "-", a word that repeats a fixed option, a word that is not plain.
  const named = { allow: ['--version', 'report --format json', 'run a"b'] };
  assert.equal(decide('--version', named).allowed, true);
  isBlocked(decide('--version', { ...named, block: ['--version'] }), blockedText(0, '--version'));
  assert.equal(decide('report --format json', named).allowed, true);
  isBlocked(decide('report --format json', { ...named, block: ['report ...'] }), blockedText(0, 'report ...'));
  assert.equal(decide('run a"b', named).allowed, true);
  isBlocked(decide('run a"b', { ...named, block: ['run ...'] }), blockedText(0, 'run ...'));
  for (const allow of [['regex(.*)'], ['* ...'], ['...'], ['usage ...']]) {
    isBlocked(decide('usage disk', { allow, block: ['usage disk'] }), blockedText(0, 'usage disk'));
  }
});

test('a blocked command is never sent to a reviewer: no unmatched mark, and reviewRoute gives null', () => {
  const reviewed = { allow: ['summary'] };
  const open = decide('usage disk', reviewed);
  assert.equal(open.unmatched, true);
  assert.deepEqual(reviewRoute('command', open, true), { argv: ['usage', 'disk'] });
  const refused = decide('usage disk', { ...reviewed, block: ['usage disk'] });
  isBlocked(refused, blockedText(0, 'usage disk'));
  assert.equal(Object.hasOwn(refused, 'unmatched'), false);
  assert.equal(reviewRoute('command', refused, true), null);
});

test('the block list comes after the shape checks of the words and before every other check', () => {
  const every = { block: ['...', '* ...', 'regex(.*)', 'regex()'] };
  assert.equal(decide('', every).short, 'empty command');
  assert.equal(decide('   ', every).short, 'empty command');
  assert.equal(decide('usage\u0001a', every).short, 'character U+0001 refused');
  assert.equal(decide(`usage ${'a'.repeat(5000)}`, every).short, 'command too long');
  const cases = ['usage $x', 'usage a|b', '-x', 'usage -q', 'usage --format x', 'report --format --format', 'nosuch a', 'usage disk extra'];
  for (const command of cases) {
    assert.notEqual(decide(command).blocked, true, command);
    isBlocked(decide(command, { block: ['regex(.*)'] }), blockedText(0, 'regex(.*)'));
  }
  isBlocked(decide('usage a|b', { block: ['usage ...'] }), blockedText(0, 'usage ...'));
  isBlocked(decide('-x', { block: ['-x'] }), blockedText(0, '-x'));
  isBlocked(decide('report --format --format', { block: ['report ...'] }), blockedText(0, 'report ...'));
});

test('a block rule sees the words that follow the program and its fixed arguments, and nothing else', () => {
  // The program and the fixed arguments are not among the words.
  assert.equal(decide('usage disk', { block: ['report ...'] }).allowed, true);
  assert.equal(decide('usage disk', { block: ['/usr/local/bin/report ...'] }).allowed, true);
  assert.equal(decide('usage disk', { block: ['--format ...'] }).allowed, true);
  assert.equal(decide('usage disk', { block: ['--format text usage disk'] }).allowed, true);
  assert.equal(decide('usage disk', { block: ['regex(.*format.*)'] }).allowed, true);
  assert.equal(decide('usage disk', { block: ['regex(.*report.*)'] }).allowed, true);
  assert.equal(decide('usage disk', { block: ['regex(.*text.*)'] }).allowed, true);
  isBlocked(decide('usage disk', { block: ['usage disk'] }), blockedText(0, 'usage disk'));
  // * is one word that does not start with a minus; ... takes the rest, flags too; a regex rule sees the words joined by one space.
  assert.equal(decide('usage -x', { allow: ['usage -x'], block: ['usage *'] }).allowed, true);
  isBlocked(decide('usage -x', { allow: ['usage -x'], block: ['usage ...'] }), blockedText(0, 'usage ...'));
  isBlocked(decide('usage   disk', { block: ['regex(usage disk)'] }), blockedText(0, 'regex(usage disk)'));
  isBlocked(decide('usage\tdisk', { block: ['usage disk'] }), blockedText(0, 'usage disk'));
  // A literal \* is the word *.
  assert.equal(decide('usage disk', { block: ['usage \\*'] }).allowed, true);
  isBlocked(decide('usage *', { allow: ['usage \\*'], block: ['usage \\*'] }), blockedText(0, 'usage \\*'));
});

test('a slow regex block rule counts as matching, with the text that says why; a command over 1000 characters too', () => {
  const slow = decideRaw(`usage ${'a'.repeat(30)}`, { block: [SLOW] });
  isBlocked(slow, `refused for this target: the rule block[0] "${SLOW}" timed out after 100 milliseconds on this command, so it counts as matching`);
  assert.equal(decide('usage disk', { block: [SLOW] }).allowed, true);
  const long = `usage ${'a'.repeat(1100)}`;
  const text = decide(long, { block: ['regex(nosuch .*)'] });
  assert.equal(text.blocked, true);
  assert.equal(text.reason, 'refused for this target: the command is longer than 1000 characters, so the rule block[0] "regex(nosuch .*)" counts as matching');
  assert.deepEqual(decide(long, { block: ['nosuch ...'] }), decide(long));
});

const HEAD_COMMAND = {
  args: [
    ["usage disk", "A usage * | usage disk"],
    ["usage", "R not on allowlist unmatched"],
    ["usage disk extra", "R not on allowlist unmatched"],
    ["summary", "A summary | summary"],
    ["summary x", "R not on allowlist unmatched"],
    ["usage daily", "A usage * | usage daily"],
    ["usage -x", "R not on allowlist unmatched"],
    ["report --format json", "A report --format json | report --format json"],
    ["report --format text", "R repeats a fixed option"],
    ["report --format --format", "R repeats a fixed option"],
    ["stats -a -b", "R not on allowlist unmatched"],
    ["run --tag=v1.2", "A regex(run --tag=v1\\.2) | run --tag=v1.2"],
    ["--version", "A --version | --version"],
    ["-q", "R starts with \"-\""],
    ["usage -q", "R repeats a fixed option"],
    ["usage $x", "R character \"$\" refused"],
    ["usage a|b", "R character \"|\" refused"],
    ["", "R empty command"],
    ["usage\u0001a", "R character U+0001 refused"],
    ["usage  disk", "A usage * | usage disk"],
    ["usage\tdisk", "A usage * | usage disk"],
    ["Usage disk", "R not on allowlist unmatched"],
    ["report usage", "R not on allowlist unmatched"],
    ["x --format text", "R repeats a fixed option"],
  ],
  none: [
    ["usage disk", "R allowlist is empty unmatched"],
    ["usage", "R allowlist is empty unmatched"],
    ["usage disk extra", "R allowlist is empty unmatched"],
    ["summary", "R allowlist is empty unmatched"],
    ["summary x", "R allowlist is empty unmatched"],
    ["usage daily", "R allowlist is empty unmatched"],
    ["usage -x", "R allowlist is empty unmatched"],
    ["report --format json", "R allowlist is empty unmatched"],
    ["report --format text", "R allowlist is empty unmatched"],
    ["report --format --format", "R allowlist is empty unmatched"],
    ["stats -a -b", "R allowlist is empty unmatched"],
    ["run --tag=v1.2", "R allowlist is empty unmatched"],
    ["--version", "R starts with \"-\""],
    ["-q", "R starts with \"-\""],
    ["usage -q", "R allowlist is empty unmatched"],
    ["usage $x", "R character \"$\" refused"],
    ["usage a|b", "R character \"|\" refused"],
    ["", "R empty command"],
    ["usage\u0001a", "R character U+0001 refused"],
    ["usage  disk", "R allowlist is empty unmatched"],
    ["usage\tdisk", "R allowlist is empty unmatched"],
    ["Usage disk", "R allowlist is empty unmatched"],
    ["report usage", "R allowlist is empty unmatched"],
    ["x --format text", "R allowlist is empty unmatched"],
  ],
  wide: [
    ["usage disk", "A ... | usage disk"],
    ["usage", "A ... | usage"],
    ["usage disk extra", "A ... | usage disk extra"],
    ["summary", "A ... | summary"],
    ["summary x", "A ... | summary x"],
    ["usage daily", "A ... | usage daily"],
    ["usage -x", "R not on allowlist unmatched"],
    ["report --format json", "R repeats a fixed option"],
    ["report --format text", "R repeats a fixed option"],
    ["report --format --format", "R repeats a fixed option"],
    ["stats -a -b", "R not on allowlist unmatched"],
    ["run --tag=v1.2", "R not on allowlist unmatched"],
    ["--version", "R starts with \"-\""],
    ["-q", "R starts with \"-\""],
    ["usage -q", "R not on allowlist unmatched"],
    ["usage $x", "R character \"$\" refused"],
    ["usage a|b", "R character \"|\" refused"],
    ["", "R empty command"],
    ["usage\u0001a", "R character U+0001 refused"],
    ["usage  disk", "A ... | usage disk"],
    ["usage\tdisk", "A ... | usage disk"],
    ["Usage disk", "A ... | Usage disk"],
    ["report usage", "A ... | report usage"],
    ["x --format text", "R repeats a fixed option"],
  ],
};
const COMMAND_TARGETS = {
  args: { args: ['--format', 'text', '-q'], allow: ['usage *', 'summary', 'report --format json', 'regex(usage (daily|weekly))', 'stats ...', 'regex(run --tag=v1\\.2)', '--version'] },
  none: { args: [], allow: [] },
  wide: { args: ['--format', 'text'], allow: ['...', 'regex(.*)', '* ...'] },
};
const summary = (d) => (d.allowed ? `A ${d.rule} | ${d.argv.join(' ')}` : `R ${d.short}${d.unmatched ? ' unmatched' : ''}${d.needs ? ` needs ${d.needs}` : ''}`);
const command = (name, extra = {}) => target({ ...COMMAND_TARGETS[name], ...extra });

test('only narrower (a): no block, a missing block and [] decide as the head did, every field the same', () => {
  let rows = 0;
  for (const [name, table] of Object.entries(HEAD_COMMAND)) {
    for (const [input, want] of table) {
      const plain = steady(() => commandKind.decide(command(name), input));
      assert.equal(summary(plain), want, `${name}: ${input}`);
      assert.deepEqual(steady(() => commandKind.decide(command(name, { block: [] }), input)), plain, `${name} []: ${input}`);
      assert.deepEqual(steady(() => commandKind.decide(command(name, { block: undefined }), input)), plain, `${name} undefined: ${input}`);
      rows += 1;
    }
  }
  assert.ok(rows > 60, `${rows} rows`);
});

test('only narrower (b): with block a command is refused with the block text, or decided exactly as without the field', () => {
  const blocks = [['usage disk'], ['stats ...', 'summary'], ['regex(.*daily.*)'], ['regex(nosuch .*)', 'report ...'], ['*'], ['usage ...'], ['--version']];
  let refused = 0;
  let same = 0;
  for (const [name, table] of Object.entries(HEAD_COMMAND)) {
    for (const block of blocks) {
      for (const [input] of table) {
        const without = steady(() => commandKind.decide(command(name), input));
        const withBlock = steady(() => commandKind.decide(command(name, { block }), input));
        if (withBlock.blocked === true) {
          refused += 1;
          assert.equal(withBlock.allowed, false);
          assert.equal(withBlock.short, 'blocked');
          assert.match(withBlock.reason, /^refused for this target by the rule block\[\d\]: /);
          assert.deepEqual(Object.keys(withBlock), ['allowed', 'blocked', 'reason', 'short']);
          assert.ok(!['empty command', 'character U+0001 refused'].includes(without.short), input);
        } else {
          same += 1;
          assert.deepEqual(withBlock, without, `${name} ${JSON.stringify(block)}: ${input}`);
        }
      }
    }
  }
  assert.ok(refused > 20 && same > 100, `${refused} refused, ${same} the same`);
});

test('block opens nothing: a command that no rule allows is not allowed by a block rule, and the first matching rule is named', () => {
  const d = decide('nosuch a', { block: ['usage ...'] });
  assert.equal(d.allowed, false);
  assert.equal(d.unmatched, true);
  isBlocked(decide('usage disk', { block: ['summary', 'usage ...', 'usage disk'] }), blockedText(1, 'usage ...'));
});

test('forms a block rule does not see: --x=v, the order of flags, a short form, one dash, letter case, a file, another command', () => {
  const run = (allow, block, input) => steady(() => commandKind.decide(target({ allow, block }), input));
  const sees = (allow, block, input) => isBlocked(run(allow, block, input), blockedText(0, block[0]));
  const passes = (allow, block, input) => {
    const decision = run(allow, block, input);
    assert.equal(decision.allowed, true, `${input}: ${decision.reason}`);
    assert.deepEqual(decision, run(allow, [], input));
  };
  // A flag as --x=v against --x v.
  const period = ['usage --period daily'];
  sees(period, period, period[0]);
  passes(['usage --period=daily'], period, 'usage --period=daily');
  passes(['usage --period daily'], ['usage --period=daily'], 'usage --period daily');
  // The order of flags.
  passes(['usage --all --period daily'], period, 'usage --all --period daily');
  passes(['usage --period daily --all'], ['usage --all ...'], 'usage --period daily --all');
  // A short form of a flag, one dash against two.
  passes(['usage -p daily'], ['usage --period daily'], 'usage -p daily');
  passes(['usage -period daily'], ['usage --period daily'], 'usage -period daily');
  // Letter case.
  passes(['usage --PERIOD daily'], ['usage --period daily'], 'usage --PERIOD daily');
  passes(['usage --PERIOD daily'], ['regex(.*period.*)'], 'usage --PERIOD daily');
  // A value in a file: the words name the file, never what it holds.
  passes(['usage *'], ['regex(.*secret.*)'], 'usage @list.txt');
  passes(['usage *'], ['usage secret'], 'usage list.txt');
  // Another command of the program that does the same thing.
  passes(['summary'], ['usage ...'], 'summary');
  // A star is one word that does not start with a minus: it does not see a flag.
  passes(['usage --all x'], ['usage *'], 'usage --all x');
  sees(['usage --all x'], ['usage ...'], 'usage --all x');
  // Another spelling of a name.
  passes(['usage *'], ['usage disk'], 'usage Disk');
  // A word that equals a fixed argument is a word as any other.
  sees(['report --format json'], ['report --format json'], 'report --format json');
});

test('the same words: an empty word is never there, and one word never holds a space', () => {
  isBlocked(decide('usage    disk', { block: ['regex(usage disk)'] }), blockedText(0, 'regex(usage disk)'));
  assert.equal(decide('usage disk', { block: ['regex(usage  disk)'] }).allowed, true);
  assert.equal(decide('usage disk', { block: ['regex( usage disk)'] }).allowed, true);
  assert.equal(decide('usage disk', { block: ['regex(usage disk )'] }).allowed, true);
});

// The patterns that surely never match, with the text of the warning of each.
const LIMIT = ' (a command whose words joined are over 1000 characters is refused by every regex rule anyway)';
const SPACE_START = `this pattern starts with a space, which never matches: the words of a command never start with a space${LIMIT}`;
const SPACE_END = `this pattern ends with a space, which never matches: the words of a command never end with a space${LIMIT}`;
const SPACE_TWO = `this pattern writes two spaces in a row, which never match: the words of a command are joined by single spaces${LIMIT}`;
const TAB = `this pattern writes a tab, which never matches: the words of a command hold no tab and are joined by single spaces${LIMIT}`;
const BREAK = `this pattern writes a line break, which never matches: the words of a command hold no line break${LIMIT}`;
const NEVER = [
  ['regex( usage.*)', SPACE_START], ['regex(^ usage.*)', SPACE_START], ['regex(\\ usage.*)', SPACE_START], ['regex(( )usage.*)', SPACE_START],
  ['regex(usage.* )', SPACE_END], ['regex(usage.* $)', SPACE_END], ['regex(usage disk\\ )', SPACE_END],
  ['regex(usage  disk)', SPACE_TWO], ['regex(usage disk +? x)', SPACE_TWO], ['regex(usage {1,2}? x)', SPACE_TWO], ['regex(usage\\ \\ x)', SPACE_TWO],
  ['regex(usage {2}x)', SPACE_TWO], ['regex(x(?: a  b)y)', SPACE_TWO],
  ['regex(usage\\tdisk)', TAB], ['regex(usage\tdisk)', TAB], ['regex(x(?:\\t)y.*)', TAB],
  ['regex(usage\\ndisk)', BREAK], ['regex(usage\\rdisk.*)', BREAK], ['regex(usage\ndisk)', BREAK],
];
// Patterns that do match a command, or that may: no warning.
const SILENT = [
  'regex(usage .*)', 'regex(.*orders.*)', 'regex(usage disk)', 'regex(usage  *disk)', 'regex(usage( |x)disk)', 'regex(( |x)usage.*)', 'regex( ?usage.*)',
  'regex(usage.* ?)', 'regex(usage( )?disk)', 'regex(usage[ ]{2}disk)', 'regex(usage disk|usage  x)', 'regex((?: a)?usage.*)', 'regex(usage(?= ) disk)',
  'regex(usage +disk)', 'regex(usage\\s+disk)', 'regex(usage\\\\t)', 'regex(usage\\.x)', 'regex(usage\\x20\\x20x)', 'regex(usage\\ disk)', 'regex([\\t]usage)',
  'regex(usage(\\t)?disk)', 'regex(usage(?:\\n)*disk)', 'usage \\ta', 'usage disk', 'regex(usage\\ {0,2}disk)', 'regex(( x  )?usage.*)', 'regex(usage disk+?)',
  'regex(x(?:  |y)z.*)', 'regex(usage(  )?.*)', 'regex(usage(?!  ).*)', 'regex(usage [^ ]+)', 'regex(usage [^\\]]+)',
];
test('the warning of a regex block rule that surely never matches: a space at the start or end, two spaces, a tab, a line break', () => {
  const warn = (rule) => commandKind.ruleWarnings(target({ allow: ['summary'], block: [rule] }));
  for (const [rule, text] of NEVER) assert.deepEqual(warn(rule), [`block[0]: ${text}`], rule);
  for (const rule of SILENT) assert.deepEqual(warn(rule), [], rule);
  assert.deepEqual(commandKind.ruleWarnings(target({ allow: ['summary'], block: ['usage ...', 'regex(usage  x)'] })), [`block[1]: ${SPACE_TWO}`]);
  assert.deepEqual(warn('regex( usage  x )'), [`block[0]: ${SPACE_START}`]);
  assert.deepEqual(warn('regex(usage\\t\\n)'), [`block[0]: ${TAB}`]);
});

test('every "never matches" text is true: a command whose words joined are over 1000 characters is blocked by the warned rule', () => {
  const long = `usage ${'a'.repeat(1100)}`;
  for (const [rule] of NEVER) assert.equal(decide(long, { block: [rule] }).blocked, true, rule);
});

test('no warned pattern matches any command of a table, and the silent patterns that can match do', () => {
  const words = ['usage', 'disk', 'summary', 'x', 'a.b', 'Usage', 'x=1', '-x'];
  const commands = [];
  for (const one of words) {
    commands.push(one);
    for (const two of words) {
      commands.push(`${one} ${two}`);
      for (const three of ['a', '-x']) commands.push(`${one} ${two} ${three}`);
    }
  }
  commands.push('usage  disk', ' usage disk', 'usage disk ', 'usage\tdisk', 'usage disk\t');
  const wide = { allow: ['...', 'regex(.*)', '* ...', 'usage ...'] };
  for (const [rule] of NEVER) {
    for (const command of commands) {
      assert.equal(decide(command, { ...wide, block: [rule] }).blocked, undefined, `${rule} on ${JSON.stringify(command)}`);
    }
  }
  for (const rule of ['regex(usage .*)', 'regex(usage disk)', 'regex(.*disk.*)']) {
    assert.equal(decide('usage disk', { block: [rule] }).blocked, true, rule);
  }
});

const PROGRAM_TEXT = (word) => `the first word of this rule is "${word}", the name of the program: the words of a command come after the program and its fixed arguments, so this rule only sees a command whose first word is "${word}"`;

test('the warning of a block rule that starts with the program name, which the words do not hold', () => {
  const warn = (extra, ...block) => commandKind.ruleWarnings(target({ allow: ['regex(summary)'], ...extra, block }));
  assert.deepEqual(warn({}, 'report usage ...'), [`block[0]: ${PROGRAM_TEXT('report')}`]);
  assert.deepEqual(warn({}, 'usage ...', 'report'), [`block[1]: ${PROGRAM_TEXT('report')}`]);
  assert.deepEqual(warn({}, '/usr/local/bin/report usage ...'), [`block[0]: ${PROGRAM_TEXT('/usr/local/bin/report')}`]);
  assert.deepEqual(warn({ program: 'gh' }, 'gh issue ...'), [`block[0]: ${PROGRAM_TEXT('gh')}`]);
  // The warning is true: the rule sees only a command whose first word is the name.
  assert.equal(decide('usage disk', { block: ['report usage ...'] }).allowed, true);
  assert.equal(decide('report --format json', { block: ['report usage ...'] }).allowed, true);
  // Silent: another first word, a regex rule, a star, and a rule of allow that starts with the same word (a subcommand of that name).
  for (const rule of ['usage ...', 'regex(report.*)', '* ...', 'reports ...', 'Report ...']) assert.deepEqual(warn({}, rule), [], rule);
  assert.deepEqual(warn({ allow: ['report --format json', 'regex(summary)'] }, 'report ...'), ['allow[0]: this rule never allows anything: block[0] refuses every command it matches']);
  assert.deepEqual(warn({ allow: ['regex(report .*)'] }, 'report ...'), [`block[0]: ${PROGRAM_TEXT('report')}`]);
});

test('the warning of a block rule with a control character in a word: it never matches', () => {
  const warn = (...block) => commandKind.ruleWarnings(target({ allow: ['summary'], block }));
  const text = (i) => `block[${i}]: this rule never refuses anything: it holds a control character, and a command with a control character is refused`;
  assert.deepEqual(warn('usage \u0001a'), [text(0)]);
  assert.deepEqual(warn('usage disk', 'usage \u001b[0m ...', 'regex(.*\u0001.*)'), [text(1)]);
  assert.deepEqual(warn('usage\ndisk'), []);
  assert.equal(decide('usage \u0001a', { block: ['usage \u0001a'] }).short, 'character U+0001 refused');
});

test('the warnings: a slow or never matching block rule first, then the old warnings, then an allow rule that a block rule makes dead', () => {
  const warn = (extra) => commandKind.ruleWarnings(target(extra));
  assert.deepEqual(warn({ allow: ['summary'], block: [] }), []);
  assert.deepEqual(warn({ allow: ['summary'], block: undefined }), []);
  const dead = (n, m) => `allow[${n}]: this rule never allows anything: block[${m}] refuses every command it matches`;
  assert.deepEqual(warn({ allow: ['usage disk'], block: ['usage ...'] }), [dead(0, 0)]);
  assert.deepEqual(warn({ allow: ['usage disk', 'stats *'], block: ['stats ...', 'usage disk'] }), [dead(0, 1), dead(1, 0)]);
  assert.deepEqual(warn({ allow: ['usage ...'], block: ['usage ...'] }), [dead(0, 0)]);
  // No warning when it is not sure.
  assert.deepEqual(warn({ allow: ['usage ...'], block: ['usage disk'] }), []);
  assert.deepEqual(warn({ allow: ['usage disk'], block: ['usage *'] }), [dead(0, 0)]);
  assert.deepEqual(warn({ allow: ['usage -x'], block: ['usage *'] }), []);
  assert.deepEqual(warn({ allow: ['usage *'], block: ['usage disk'] }), []);
  assert.deepEqual(warn({ allow: ['regex(usage .*)'], block: ['usage ...'] }), []);
  assert.deepEqual(warn({ allow: ['usage disk'], block: ['regex(usage .*)'] }), []);
  // A block rule that matches is silent, also one with a character that is not plain: block comes before that check.
  assert.deepEqual(warn({ allow: ['summary'], block: ["usage 'a b'", 'usage a|b', 'regex(.*;.*)'] }), []);
  // The slow warning of block comes before the warnings of allow, and block[N] is never read as allow[N].
  const slowAllow = 'regex(usage .*.*.*.*.*.*.*.*.*.*.*.*y)';
  assert.deepEqual(warn({ allow: ['usage disk', slowAllow], block: [SLOW, 'usage disk'] }), [
    'block[0]: this pattern can be very slow on some inputs',
    'allow[1]: this pattern can be very slow on some inputs',
    dead(0, 1),
  ]);
});

test('the warnings of the block list come in the order of the rules: slow, never matching and first word together', () => {
  const warn = (...block) => commandKind.ruleWarnings(target({ allow: ['regex(usage.*)'], block }));
  const found = warn(SLOW, 'usage \u0001a', 'report usage', 'regex(usage  x)', SLOW);
  assert.deepEqual(found.map((text) => /^block\[(\d)\]/.exec(text)[1]), ['0', '1', '2', '3', '4']);
  assert.equal(found[0], 'block[0]: this pattern can be very slow on some inputs');
  assert.equal(found[4], 'block[4]: this pattern can be very slow on some inputs');
  assert.match(found[1], /^block\[1\]: this rule never refuses anything: it holds a control character/);
  assert.match(found[3], /^block\[3\]: this pattern writes two spaces in a row/);
});

test('the warnings of allow stay as before for a target without block', () => {
  const allow = ['summary', 'regex(usage .*.*.*.*.*.*.*.*.*.*.*.*y)'];
  assert.deepEqual(commandKind.ruleWarnings(target({ allow })), ['allow[1]: this pattern can be very slow on some inputs']);
  assert.deepEqual(commandKind.ruleWarnings(target({ allow, block: [] })), ['allow[1]: this pattern can be very slow on some inputs']);
});

test('the agent notes: one line after the allowed line for a target with a block list, none without', () => {
  const session = (extra) => ({
    kind: 'command', name: 'disk-report', description: '', program: PROGRAM, args: ['--format', 'text'], env: {}, state: 'up', allow: ['summary'], ...extra,
  });
  const plain = commandKind.agentSection(session({}));
  assert.ok(!plain.includes('Block rules'));
  assert.equal(commandKind.agentSection(session({ block: [] })), plain);
  assert.equal(commandKind.agentSection(session({ block: undefined })), plain);
  const lines = commandKind.agentSection(session({ block: ['usage secrets', 'regex(.*audit.*)'] })).split('\n');
  const at = lines.findIndex((line) => line.startsWith('- Allowed commands: '));
  assert.equal(lines[at + 1], '- Block rules: usage secrets; regex(.*audit.*) (a command that matches one is refused whatever is allowed, and is never sent to a reviewer)');
  assert.deepEqual(lines.filter((line) => !line.includes('Block rules')), plain.split('\n'));
  const reviewed = commandKind.agentSection(session({ review: true, block: ['usage ...'] })).split('\n');
  assert.equal(reviewed[reviewed.findIndex((line) => line.startsWith('- Allowed commands: ')) + 1], '- Block rules: usage ... (a command that matches one is refused whatever is allowed, and is never sent to a reviewer)');
  assert.ok(agentMdText({ targets: [session({ block: ['usage ...'] })] }).includes('- Block rules: usage ...'));
});

test('the record carries block only when it is not empty, and the session target decides with it', () => {
  const record = (entry) => commandKind.record({ target: one(entry), program: PROGRAM }, { reviewed: false });
  assert.equal(Object.hasOwn(record({}), 'block'), false);
  assert.equal(Object.hasOwn(record({ block: [] }), 'block'), false);
  assert.deepEqual(record({ block: ['usage ...'] }).block, ['usage ...']);
  assert.deepEqual(Object.keys(record({ block: ['usage ...'] })), ['kind', 'name', 'description', 'allow', 'block', 'program', 'args', 'env', 'state']);
  assert.deepEqual(Object.keys(record({})), ['kind', 'name', 'description', 'allow', 'program', 'args', 'env', 'state']);
  const session = record({ allow: ['usage *'], block: ['usage disk'] });
  isBlocked(steady(() => commandKind.decide(session, 'usage disk')), blockedText(0, 'usage disk'));
  assert.equal(steady(() => commandKind.decide({ ...session, block: undefined }, 'usage disk')).allowed, true);
});

// The tool: a blocked call never reaches the program, and an allowed one does.
const base = fs.realpathSync(tempDir('ks-cb-'));
fs.mkdirSync(path.join(base, 'st', 'logs'), { recursive: true, mode: 0o700 });
fs.mkdirSync(path.join(base, 'cfg'), { recursive: true, mode: 0o700 });
after(() => fs.rmSync(base, { recursive: true, force: true }));

test('command_exec: a blocked call is refused and no program runs, also with review; other calls run as before', async () => {
  const calls = path.join(base, 'calls.log');
  const program = path.join(base, 'report');
  fs.writeFileSync(program, `#!/bin/sh\necho "$*" >> '${calls}'\n`, { mode: 0o755 });
  const env = {
    PATH: process.env.PATH, HOME: base, KSPROXY_STATE_DIR: path.join(base, 'st'), KSPROXY_CONFIG_DIR: path.join(base, 'cfg'),
  };
  const make = (name, extra) => ({
    kind: 'command', name, description: '', program, args: ['--format', 'text'], env: {}, allow: ['usage *', 'summary'], state: 'up', ...extra,
  });
  const targets = [make('fenced', { block: ['usage secrets'] }), make('reviewed', { review: true, allow: ['summary'], block: ['usage disk'] })];
  const open = new Map(targets.map((one) => [`command:${one.name}`, { target: one, secrets: {} }]));
  const count = () => (fs.existsSync(calls) ? fs.readFileSync(calls, 'utf8').trim().split('\n').filter(Boolean).length : 0);
  let asked = 0;
  const review = async () => {
    asked += 1;
    return { allowed: true, certainty: 'sure', reason: 'fine' };
  };
  const ask = (name, input) => answerCall({
    kind: 'command', name, input, timeoutSeconds: 30,
  }, {
    calls: open, session: { targets }, env, signal: new AbortController().signal, review, stderr: process.stderr,
  });
  for (const [name, input] of [['fenced', 'usage secrets'], ['reviewed', 'usage disk']]) {
    const r = await ask(name, input);
    assert.equal(r.isError, true, r.text);
    assert.match(r.text, /refused for this target by the rule block\[0\]: usage (secrets|disk)/);
  }
  assert.equal(count(), 0);
  assert.equal(asked, 0);
  const ok = await ask('fenced', 'usage disk');
  assert.equal(ok.isError, false, ok.text);
  assert.equal(count(), 1);
  const viaReview = await ask('reviewed', 'usage logs');
  assert.equal(viaReview.isError, false, viaReview.text);
  assert.equal(asked, 1);
  assert.equal(count(), 2);
});

test('the example of the page loads without a warning, and does what the page says', () => {
  const page = fs.readFileSync(fileURLToPath(new URL('../docs/kinds/command.md', import.meta.url)), 'utf8');
  const section = page.slice(page.indexOf('## Block rules'));
  const entry = JSON.parse(/```json\n([\s\S]*?)\n```/.exec(section)[1]);
  const t = one(entry);
  assert.deepEqual(commandKind.ruleWarnings(t), []);
  const at = (input) => steady(() => commandKind.decide(t, input));
  assert.equal(at('usage disk').allowed, true);
  assert.equal(at('usage daily').allowed, true);
  assert.equal(at('summary').allowed, true);
  isBlocked(at('usage secrets'), blockedText(0, entry.block[0]));
  isBlocked(at('usage audit-log'), blockedText(1, entry.block[1]));
  isBlocked(at('summary audit'), blockedText(1, entry.block[1]));
  // Another spelling is not seen, and the program and its fixed arguments are not among the words.
  assert.equal(at('usage Secrets').allowed, true);
  assert.equal(at('usage Audit-Log').allowed, true);
  assert.equal(steady(() => commandKind.decide({ ...t, args: ['--audit', 'text'] }, 'usage disk')).allowed, true);
});

test('the sentences of the page about the words and about rules that stop nothing you meant are true', () => {
  const page = fs.readFileSync(fileURLToPath(new URL('../docs/kinds/command.md', import.meta.url)), 'utf8');
  const section = page.slice(page.indexOf('## Block rules'), page.indexOf('## Examples'));
  assert.ok(section.includes('`report ...` and `--format ...` match only a command whose first word is `report` or `--format`, never the program or its fixed arguments'));
  assert.ok(!section.includes('never match a command of this target'));
  const never = section.slice(section.indexOf('- **A rule that never blocks.**'), section.indexOf('- **A rule that only sees a command you did not mean.**'));
  const only = section.slice(section.indexOf('- **A rule that only sees a command you did not mean.**'), section.indexOf('- **A rule that allows nothing.**'));
  assert.ok(never.includes('control character') && never.includes('surely never matches') && !never.includes('name of the program'));
  assert.ok(only.includes('name of the program') && only.includes('regex(report .*)'));
  assert.ok(!/\bnever\b/.test(only), only);
  // A rule that starts with the program name does block a command whose first word is that name.
  isBlocked(decide('report x', { allow: ['regex(.*)'], block: ['report ...'] }), blockedText(0, 'report ...'));
  assert.equal(decide('usage disk', { allow: ['regex(.*)'], block: ['report ...'] }).allowed, true);
  assert.equal(decide('report', { block: ['report ...'] }).blocked, true);
  isBlocked(decide('--format x', { allow: ['regex(.*)'], block: ['--format ...'] }), blockedText(0, '--format ...'));
  assert.equal(decide('usage disk', { block: ['--format ...'] }).allowed, true);
  // The program name inside a pattern: no warning, it sees only a command whose first word is report.
  assert.deepEqual(commandKind.ruleWarnings(target({ allow: ['regex(summary)'], block: ['regex(report .*)'] })), []);
  assert.equal(decide('usage disk', { block: ['regex(report .*)'] }).allowed, true);
  isBlocked(decide('report x', { allow: ['regex(.*)'], block: ['regex(report .*)'] }), blockedText(0, 'regex(report .*)'));
});
