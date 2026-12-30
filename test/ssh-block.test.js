import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { InventoryError, validateInventory } from '../src/inventory/inventory.js';
import sshKind from '../src/kinds/ssh/index.js';
import { writeSession } from '../src/server/session.js';
import { agentMdText } from '../src/cli/agent-md.js';
import { callTool, reviewRoute } from '../src/server/tools.js';
import { steady } from './steady.js';
import { tempDir } from './temp.js';

// The field block of an ssh target: a command that a block rule matches is refused, whatever allow holds. Made-up values only.

const fakeSsh = fileURLToPath(new URL('./fixtures/fake-ssh.js', import.meta.url));
const JUMP = 'ssh deploy@192.0.2.20';
const PREFIX = 'ssh -T -e none -o BatchMode=yes -o ConnectTimeout=10 deploy@192.0.2.20 --';
const ALLOW = ['uptime', 'ls ...', 'cat *', 'rm *', 'sudo ...', 'regex(echo .*)'];
const target = (extra = {}) => ({ allow: ALLOW, ...extra });
const sshDecide = (t, command, world) => steady(() => sshKind.decide(t, command, world));
const decideOnce = (command, extra = {}) => sshKind.decide(target(extra), command, {});
const decide = (command, extra = {}) => steady(() => decideOnce(command, extra));
const one = (entry) => validateInventory({ ssh: [{ name: 'web1', host: 'web1.example.com', allow: ['uptime'], ...entry }] }).ssh[0];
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
const SLOW = 'regex(cat .*.*.*.*.*.*.*.*.*.*.*.*x)';

test('block is a key of the kind: a missing list and [] give [], a list is copied, anything else is an error', () => {
  assert.deepEqual(one({}).block, []);
  assert.deepEqual(one({ block: [] }).block, []);
  const rules = ['rm ...', 'regex(.*shutdown.*)', '* ...'];
  const checked = one({ block: rules });
  assert.deepEqual(checked.block, rules);
  assert.notEqual(checked.block, rules);
  fails({ block: 'any' }, 'ssh "web1": block: must be a list of rules');
  fails({ block: ['rm ... x'] }, 'ssh "web1": block[0]: "..." must be the last word of the rule: rm ... x');
  fails({ block: ['rm', 'regex((a)'] }, 'ssh "web1": block[1]: regex does not compile: Invalid regular expression: /(a/: Unterminated group');
  fails({ block: [5] }, 'ssh "web1": block[0]: a rule must be a string');
  // "any" stays valid for allow on a target without jumps and init, and block may go with it.
  assert.deepEqual(one({ allow: 'any', block: ['rm ...'] }).block, ['rm ...']);
});

test('block wins over a matching rule, a regex rule, a rule that names a word and "any"', () => {
  isBlocked(decide('rm a', { block: ['rm a'] }), blockedText(0, 'rm a'));
  isBlocked(decide('rm a', { block: ['ls ...', 'rm *'] }), blockedText(1, 'rm *'));
  isBlocked(decide('echo hi', { block: ['regex(echo .*)'] }), blockedText(0, 'regex(echo .*)'));
  isBlocked(decide('uptime', { block: ['regex(.*time)'] }), blockedText(0, 'regex(.*time)'));
  // A rule that writes a word that is not plain out, on a target with init, so that the word is named.
  const named = { allow: ["echo 'a b'"], init: ['sudo su'] };
  assert.equal(decide("echo 'a b'", named).allowed, true);
  isBlocked(decide("echo 'a b'", { ...named, block: ['echo ...'] }), blockedText(0, 'echo ...'));
  isBlocked(decide("echo 'a b'", { ...named, block: ["regex(.*'a.*)"] }), blockedText(0, "regex(.*'a.*)"));
  // "any": the raw command is split on spaces and tabs for the block rules, and is otherwise sent as written.
  assert.deepEqual(decide('rm a', { allow: 'any' }), { allowed: true, rule: 'any', command: 'rm a' });
  isBlocked(decide('rm a', { allow: 'any', block: ['rm ...'] }), blockedText(0, 'rm ...'));
  isBlocked(decide("echo 'a b' | rm x", { allow: 'any', block: ['regex(.*rm.*)'] }), blockedText(0, 'regex(.*rm.*)'));
  isBlocked(decide('rm\t\ta', { allow: 'any', block: ['rm *'] }), blockedText(0, 'rm *'));
  assert.equal(decide('df -h', { allow: 'any', block: ['rm ...'] }).allowed, true);
});

test('block wins on a target with jumps and with init, and the command is not sent', () => {
  const jumped = { jumps: [JUMP], allow: ['ls ...', 'cat *'] };
  const sent = decide('cat a', jumped);
  assert.deepEqual(sent, {
    allowed: true, rule: 'cat *', command: 'cat a', prefix: PREFIX,
  });
  isBlocked(decide('cat a', { ...jumped, block: ['cat ...'] }), blockedText(0, 'cat ...'));
  const init = { init: ['sudo su'], allow: ['ls ...'] };
  assert.equal(decide('ls a', init).allowed, true);
  isBlocked(decide('ls a', { ...init, block: ['ls ...'] }), blockedText(0, 'ls ...'));
  const both = { init: ['sudo su'], jumps: [JUMP], allow: ['ls ...'], block: ['ls -l ...'] };
  isBlocked(decide('ls -l a', both), blockedText(0, 'ls -l ...'));
  assert.equal(decide('ls a', both).allowed, true);
});

test('a blocked command is never sent to a reviewer: no unmatched mark, and reviewRoute gives null', () => {
  const unmatched = decide('df -h', { review: true });
  assert.equal(unmatched.unmatched, true);
  const blocked = decide('df -h', { review: true, block: ['df ...'] });
  isBlocked(blocked, blockedText(0, 'df ...'));
  assert.equal(Object.hasOwn(blocked, 'unmatched'), false);
  assert.equal(Object.hasOwn(blocked, 'argv'), false);
  assert.equal(reviewRoute('ssh', blocked, true), null);
  assert.notEqual(reviewRoute('ssh', unmatched, true), null);
});

test('block is tried after the words are read and the target is judged usable, and before every other check', () => {
  const all = { allow: ['...'], block: ['...', 'regex(.*)'] };
  assert.equal(decide('', all).short, 'empty command');
  assert.equal(decide('   ', all).short, 'empty command');
  assert.equal(decide('cat\u0001a', all).short, 'character U+0001 refused');
  assert.equal(decide(`cat ${'a'.repeat(5000)}`, all).short, 'command too long');
  // The same for "any", whose command is read by checkRawSshCommand.
  const any = { allow: 'any', block: ['...'] };
  assert.equal(decide('', any).short, 'empty command');
  assert.equal(decide('cat\u0001a', any).short, 'control character');
  assert.equal(decide('-x', any).short, 'starts with "-"');
  assert.equal(decide(`cat ${'a'.repeat(5000)}`, any).short, 'command too long');
  // After the words: a character that is not plain, a first word with a minus, a word that zsh may rewrite, a word that
  // needs init, and a command that no rule matches. Each gets the block text when a block rule matches it.
  const jumped = { jumps: [JUMP], allow: ['ls ...'], block: ['...'] };
  for (const command of ['cat a|b', "echo 'x'", '-x', 'df -h']) {
    isBlocked(decide(command, { allow: ['ls ...'], block: ['...'] }), blockedText(0, '...'));
    isBlocked(decide(command, jumped), blockedText(0, '...'));
    assert.equal(decide(command, { allow: ['ls ...'] }).allowed, false);
  }
  assert.equal(decide('ls =a', { jumps: [JUMP], allow: ['ls ...'] }).short, 'unsafe "=" word');
  isBlocked(decide('ls =a', jumped), blockedText(0, '...'));
  isBlocked(decide('ls a|b', { jumps: [JUMP], allow: ['ls ...'], block: ['ls ...'] }), blockedText(0, 'ls ...'));
  // Before the block list: a target whose jumps or init are not usable, and "any" with jumps or init.
  assert.equal(sshDecide({ allow: ['ls ...'], jumps: 'x', block: ['...'] }, 'ls', {}).short, 'jumps not usable');
  assert.equal(sshDecide({ allow: ['ls ...'], init: 'x', block: ['...'] }, 'ls', {}).short, 'init not usable');
  assert.equal(sshDecide({ allow: 'any', jumps: [JUMP], block: ['...'] }, 'ls', {}).short, 'allowlist is "any"');
  assert.equal(sshDecide({ allow: 'any', init: ['sh'], block: ['...'] }, 'ls', {}).short, 'allowlist is "any"');
});

test('the plain matcher of a block rule is matchRule on the words, a literal \\* is a word', () => {
  isBlocked(decide('cat *', { allow: ['cat \\*'], block: ['cat \\*'] }), blockedText(0, 'cat \\*'));
  assert.equal(decide('cat a', { block: ['cat \\*'] }).allowed, true);
  // * is one word that does not start with a minus; ... ends the rule.
  assert.equal(decide('ls -l a', { block: ['ls *'] }).allowed, true);
  isBlocked(decide('ls -l a', { block: ['ls ...'] }), blockedText(0, 'ls ...'));
  isBlocked(decide('ls -l a', { block: ['ls -l *'] }), blockedText(0, 'ls -l *'));
  assert.equal(decide('ls -l a', { block: ['ls -l'] }).allowed, true);
  // The words are split on runs of spaces and tabs, and a regex rule sees them joined by one space.
  isBlocked(decide('rm   a', { block: ['regex(rm a)'] }), blockedText(0, 'regex(rm a)'));
  isBlocked(decide('rm\ta', { block: ['rm a'] }), blockedText(0, 'rm a'));
});

test('a slow regex block rule counts as matching, with the text that says why; a command over 1000 characters too', () => {
  const slow = decideOnce(`cat ${'a'.repeat(30)}`, { block: [SLOW] });
  isBlocked(slow, `refused for this target: the rule block[0] "${SLOW}" timed out after 100 milliseconds on this command, so it counts as matching`);
  assert.equal(decide('cat a', { block: [SLOW] }).allowed, true);
  const long = `cat ${'a'.repeat(1100)}`;
  const text = decide(long, { allow: ['cat ...'], block: ['regex(nosuch .*)'] });
  assert.equal(text.blocked, true);
  assert.equal(text.reason, 'refused for this target: the command is longer than 1000 characters, so the rule block[0] "regex(nosuch .*)" counts as matching');
  // A word rule is not affected by the length.
  assert.deepEqual(decide(long, { allow: ['cat ...'], block: ['nosuch ...'] }), decide(long, { allow: ['cat ...'] }));
  // Also under "any".
  isBlocked(decideOnce(`cat ${'a'.repeat(30)}`, { allow: 'any', block: [SLOW] }), slow.reason);
});

// What the head 71bf524 decided for each of these commands: A rule | sent command | prefix, or R short.
const HEAD = {
  plain: [
    ['uptime', 'A uptime | uptime'], ['ls -l /var', 'A ls ... | ls -l /var'], ['cat a', 'A cat * | cat a'],
    ['cat -n', 'R not on allowlist unmatched'], ['rm a', 'A rm * | rm a'], ['rm -rf x', 'R not on allowlist unmatched'],
    ['sudo rm a', 'A sudo ... | sudo rm a'], ['/bin/rm a', 'R not on allowlist unmatched'],
    ['echo hi; rm a', 'R character ";" refused'], ["echo 'a b'", 'R character "\'" refused'],
    ['ls a|b', 'R character "|" refused'], ['df -h', 'R not on allowlist unmatched'], ['', 'R empty command'],
    ['cat\u0001a', 'R character U+0001 refused'], ['-x', 'R starts with "-"'], ['ls =a', 'A ls ... | ls =a'],
    ['sh -c ls', 'R not on allowlist unmatched'],
  ],
  any: [
    ['uptime', 'A any | uptime'], ['rm -rf x', 'A any | rm -rf x'], ['sudo rm a', 'A any | sudo rm a'],
    ['/bin/rm a', 'A any | /bin/rm a'], ['echo hi; rm a', 'A any | echo hi; rm a'], ["echo 'a b'", "A any | echo 'a b'"],
    ['ls a|b', 'A any | ls a|b'], ['sh -c ls', 'A any | sh -c ls'], ['', 'R empty command'],
    ['cat\u0001a', 'R control character'], ['-x', 'R starts with "-"'],
  ],
  none: [
    ['uptime', 'R allowlist is empty unmatched'], ['rm a', 'R allowlist is empty unmatched'],
    ['echo hi; rm a', 'R character ";" refused'], ['', 'R empty command'], ['-x', 'R starts with "-"'],
  ],
  jumped: [
    ['uptime', 'R not on allowlist unmatched'], ['ls -l /var', `A ls ... | ls -l /var | ${PREFIX}`],
    ['cat a', `A cat * | cat a | ${PREFIX}`], ['rm a', 'R not on allowlist unmatched'],
    ["echo 'a b'", 'R character "\'" refused'], ['ls =a', 'R unsafe "=" word'], ['', 'R empty command'],
  ],
  init: [
    ['uptime', 'R not on allowlist unmatched'], ['ls -l /var', 'A ls ... | ls -l /var'],
    ['cat a', 'R not on allowlist unmatched'], ['echo hi; rm a', 'R character ";" refused'],
    ["echo 'a b'", "A echo 'a b' | echo 'a b'"], ['ls =a', 'R unsafe "=" word'], ['-x', 'R starts with "-"'],
  ],
};
const TARGETS = {
  plain: { allow: ALLOW },
  any: { allow: 'any' },
  none: { allow: [] },
  jumped: { allow: ['ls ...', 'cat *'], jumps: [JUMP] },
  init: { allow: ['ls ...', 'regex(echo .*)', "echo 'a b'"], init: ['sudo su'] },
};
const summary = (d) => {
  if (d.allowed) return `A ${d.rule} | ${d.command}${d.prefix ? ` | ${d.prefix}` : ''}`;
  return `R ${d.short}${d.unmatched ? ' unmatched' : ''}`;
};

test('only narrower (a): no block, a missing block and [] decide as the head did, every field the same', () => {
  for (const [name, rows] of Object.entries(HEAD)) {
    for (const [command, want] of rows) {
      const plain = sshDecide(TARGETS[name], command, {});
      assert.equal(summary(plain), want, `${name}: ${command}`);
      assert.deepEqual(sshDecide({ ...TARGETS[name], block: [] }, command, {}), plain, `${name} []: ${command}`);
      assert.deepEqual(sshDecide({ ...TARGETS[name], block: undefined }, command, {}), plain, `${name} undefined: ${command}`);
    }
  }
});

test('only narrower (b): with block a command is refused with the block text, or decided exactly as without the field', () => {
  const blocks = [['rm ...'], ['sudo ...', 'cat -n'], ['regex(.*rm.*)'], ['regex(nosuch .*)', 'df ...'], ['*'], ['ls -l ...']];
  let refused = 0;
  let same = 0;
  for (const [name, rows] of Object.entries(HEAD)) {
    for (const block of blocks) {
      for (const [command] of rows) {
        const without = sshDecide(TARGETS[name], command, {});
        const withBlock = sshDecide({ ...TARGETS[name], block }, command, {});
        if (withBlock.blocked === true) {
          refused += 1;
          assert.equal(withBlock.allowed, false);
          assert.equal(withBlock.short, 'blocked');
          assert.match(withBlock.reason, /^refused for this target by the rule block\[\d\]: /);
          assert.deepEqual(Object.keys(withBlock), ['allowed', 'blocked', 'reason', 'short']);
          // A command the words of which could not be read was refused with its own text before.
          assert.notEqual(without.short, 'empty command');
        } else {
          same += 1;
          assert.deepEqual(withBlock, without, `${name} ${JSON.stringify(block)}: ${command}`);
        }
      }
    }
  }
  assert.ok(refused > 20 && same > 100, `${refused} refused, ${same} the same`);
});

test('block opens nothing: a command that no rule allows is not allowed by a block rule, and the first matching rule is named', () => {
  const d = decide('df -h', { block: ['rm ...'] });
  assert.equal(d.allowed, false);
  assert.equal(d.unmatched, true);
  isBlocked(decide('rm a', { block: ['cat *', 'rm ...', 'rm *'] }), blockedText(1, 'rm ...'));
});

test('forms a block rule does not see: sudo, a full path, a shell, xargs and env, case, a flag after a star', () => {
  const allow = ['sudo ...', '/bin/rm *', 'sh ...', 'xargs ...', 'env ...', 'RM *', 'rm ...', 'rm -rf *', 'cat *'];
  const block = ['rm ...'];
  const see = (command) => decide(command, { allow, block });
  // Seen: the program first.
  isBlocked(see('rm a'), blockedText(0, 'rm ...'));
  isBlocked(see('rm -rf x'), blockedText(0, 'rm ...'));
  // Not seen: the words are compared as written, from the first one.
  assert.equal(see('sudo rm a').allowed, true);
  assert.equal(see('/bin/rm a').allowed, true);
  assert.equal(see('sh -c rm').allowed, true);
  assert.equal(see('xargs rm a').allowed, true);
  assert.equal(see('env rm a').allowed, true);
  assert.equal(see('RM a').allowed, true);
  // The same commands are seen by a regex rule that looks at the words anywhere.
  for (const command of ['sudo rm a', '/bin/rm a', 'sh -c rm', 'xargs rm a', 'env rm a']) {
    isBlocked(decide(command, { allow, block: ['regex(.*rm.*)'] }), blockedText(0, 'regex(.*rm.*)'));
  }
  assert.equal(decide('RM a', { allow, block: ['regex(.*rm.*)'] }).allowed, true);
  // A star is one word that does not start with a minus.
  assert.equal(decide('rm -rf x', { allow, block: ['rm *'] }).allowed, true);
  isBlocked(decide('rm x', { allow, block: ['rm *'] }), blockedText(0, 'rm *'));
  // The same file by another path.
  assert.equal(decide('cat ./a', { allow, block: ['cat a'] }).allowed, true);
});

test('on a target with init the block rules see the words of the whole line: a second command after ; or | is not seen', () => {
  const allow = ['echo hi ; rm *', 'ps aux | grep *', 'ls ...'];
  const init = ['sudo su'];
  assert.equal(decide('echo hi ; rm a', { allow, init }).allowed, true);
  // The words are echo, hi, ;, rm and a: rm is not the first.
  assert.equal(decide('echo hi ; rm a', { allow, init, block: ['rm ...'] }).allowed, true);
  assert.equal(decide('echo hi ; rm a', { allow, init, block: ['regex(rm .*)'] }).allowed, true);
  isBlocked(decide('echo hi ; rm a', { allow, init, block: ['echo ...'] }), blockedText(0, 'echo ...'));
  isBlocked(decide('echo hi ; rm a', { allow, init, block: ['regex(.*rm.*)'] }), blockedText(0, 'regex(.*rm.*)'));
  isBlocked(decide('echo hi ; rm a', { allow, init, block: ['* hi ; ...'] }), blockedText(0, '* hi ; ...'));
  assert.equal(decide('ps aux | grep java', { allow, init, block: ['grep ...'] }).allowed, true);
  isBlocked(decide('ps aux | grep java', { allow, init, block: ['ps aux | grep java'] }), blockedText(0, 'ps aux | grep java'));
  // A word that holds a ; is one word: it is not split.
  assert.equal(decide('ls a;rm', { allow: ['ls ...', 'regex(ls .*)'], init, block: ['rm ...'] }).short, 'character ";" refused');
  // Under "any" the line goes to the shell of the server as written, and the first word is echo.
  assert.equal(decide("echo hi; rm a", { allow: "any", block: ["rm ..."] }).allowed, true);
  isBlocked(decide("echo hi; rm a", { allow: "any", block: ["regex(.*rm.*)"] }), blockedText(0, "regex(.*rm.*)"));
  // The same without init: a second command is not plain, and gets the block text only when a rule matches the words.
  assert.equal(decide('echo hi ; rm a', { allow, block: ['rm ...'] }).allowed, true);
});

test('words that cannot be told apart by a block rule: no word is empty, none holds a space, a quote is part of a word', () => {
  // The command is split on runs of spaces and tabs, so a quote never joins words.
  const words = ['rm', "'a", "b'"];
  assert.deepEqual(sshDecide({ allow: ['regex(.*)'], block: ['regex(rm .*)'] }, "rm 'a b'", {}).reason, blockedText(0, 'regex(rm .*)'));
  isBlocked(decide("rm 'a b'", { block: ['rm ...'] }), blockedText(0, 'rm ...'));
  isBlocked(decide("rm 'a b'", { block: ["rm 'a b'"] }), blockedText(0, "rm 'a b'"));
  assert.equal(words.length, 3);
  assert.equal(decide('rm a', { block: ['regex(rm  a)'] }).allowed, true);
  // Letter case.
  assert.equal(decide('rm a', { block: ['regex(.*RM.*)'] }).allowed, true);
});

test('the warnings: a slow or never matching block rule first, then the old warnings, then an allow rule that a block rule makes dead', () => {
  const warn = (extra) => sshKind.ruleWarnings(target(extra));
  assert.deepEqual(warn({ block: [] }), []);
  assert.deepEqual(warn({ block: undefined }), []);
  assert.deepEqual(warn({ allow: ['cat a'], block: ['cat ...'] }), ['allow[0]: this rule never allows anything: block[0] refuses every command it matches']);
  assert.deepEqual(warn({ allow: ['cat a', 'ls *'], block: ['ls ...', 'cat *'] }), [
    'allow[0]: this rule never allows anything: block[1] refuses every command it matches',
    'allow[1]: this rule never allows anything: block[0] refuses every command it matches',
  ]);
  // No warning when it is not sure.
  assert.deepEqual(warn({ allow: ['cat ...'], block: ['cat a'] }), []);
  assert.deepEqual(warn({ allow: ['regex(cat .*)'], block: ['cat ...'] }), []);
  assert.deepEqual(warn({ allow: ['cat a'], block: ['regex(cat .*)'] }), []);
  // A block rule that matches is silent, also one with a character that is not plain: block comes before that check.
  assert.deepEqual(warn({ allow: ['uptime'], block: ["rm 'a b'", 'rm a|b', 'regex(.*;.*)'] }), []);
  // "any" gives no warning of a dead rule, but the slow warning of a block rule.
  assert.deepEqual(warn({ allow: 'any', block: ['rm ...'] }), []);
  assert.deepEqual(warn({ allow: 'any', block: ['rm ...', SLOW] }), ['block[1]: this pattern can be very slow on some inputs']);
  // The slow warning of block comes before the warnings of allow.
  const slowAllow = 'regex(cat .*.*.*.*.*.*.*.*.*.*.*.*y)';
  assert.deepEqual(warn({ allow: ['rm a', slowAllow], block: [SLOW, 'rm ...'] }), [
    'block[0]: this pattern can be very slow on some inputs',
    'allow[1]: this pattern can be very slow on some inputs',
    'allow[0]: this rule never allows anything: block[1] refuses every command it matches',
  ]);
});

test('the warning of a block rule that never matches: a token with a control character', () => {
  const warn = (block) => sshKind.ruleWarnings(target({ allow: ['uptime'], block }));
  const text = (i) => `block[${i}]: this rule never refuses anything: it holds a control character, and a command with a control character is refused`;
  assert.deepEqual(warn(['rm \u0001a']), [text(0)]);
  assert.deepEqual(warn(['rm a', 'rm \u001b[0m ...', 'regex(.*\u0001.*)']), [text(1)]);
  // A line break only cuts the rule, as it does for allow.
  assert.deepEqual(warn(['rm\na']), []);
  // In order of the block rules, with the slow warning of the same list.
  assert.deepEqual(warn([SLOW, 'rm \u0001a', SLOW]), [
    'block[0]: this pattern can be very slow on some inputs', text(1), 'block[2]: this pattern can be very slow on some inputs',
  ]);
  assert.deepEqual(sshKind.ruleWarnings({ allow: 'any', block: ['rm \u0001a'] }), [text(0)]);
  // And indeed such a command is refused before any block rule.
  assert.equal(decide('rm \u0001a', { block: ['rm \u0001a'] }).short, 'character U+0001 refused');
});

test('the warnings of allow stay as before for a target without block', () => {
  const jumped = { allow: ['echo "a b"', 'ls ...'], jumps: [JUMP] };
  const before = [
    'allow[0]: this rule never allows anything: a word with characters other than letters, digits and _ @ % + = : , . / - needs "init" on a target with jumps, '
    + 'for example "init": ["sh"], because each server on the way would read it',
  ];
  assert.deepEqual(sshKind.ruleWarnings(jumped), before);
  assert.deepEqual(sshKind.ruleWarnings({ ...jumped, block: [] }), before);
  assert.deepEqual(sshKind.ruleWarnings({ allow: 'any' }), []);
});

test('the agent notes: one line after the allowed line for a target with a block list, none without', () => {
  const session = (extra) => ({
    kind: 'ssh', name: 'web1', description: '', host: 'web1.example.com', state: 'up', allow: ['uptime'], ...extra,
  });
  const plain = sshKind.agentSection(session({}));
  assert.ok(!plain.includes('Block rules'));
  assert.equal(sshKind.agentSection(session({ block: [] })), plain);
  assert.equal(sshKind.agentSection(session({ block: undefined })), plain);
  const lines = sshKind.agentSection(session({ block: ['rm ...', 'regex(.*shutdown.*)'] })).split('\n');
  const at = lines.findIndex((line) => line.startsWith('- Allowed commands: '));
  assert.equal(lines[at + 1], '- Block rules: rm ...; regex(.*shutdown.*) (a command that matches one is refused whatever is allowed, and is never sent to a reviewer)');
  assert.deepEqual(lines.filter((line) => !line.includes('Block rules')), plain.split('\n'));
  // "any", jumps, init and review keep their lines.
  const anyLines = sshKind.agentSection(session({ allow: 'any', block: ['rm ...'] })).split('\n');
  assert.equal(anyLines[anyLines.findIndex((line) => line.startsWith('- Allowed commands: ')) + 1],
    '- Block rules: rm ... (a command that matches one is refused whatever is allowed, and is never sent to a reviewer)');
  assert.ok(agentMdText({ targets: [session({ block: ['rm ...'] })] }).includes('- Block rules: rm ...'));
});

test('the record carries block only when it is not empty, and the session target decides with it', () => {
  const record = (entry) => sshKind.record({ target: one(entry), socket: '/s/ssh-web1' }, { reviewed: false });
  assert.equal(Object.hasOwn(record({}), 'block'), false);
  assert.equal(Object.hasOwn(record({ block: [] }), 'block'), false);
  assert.deepEqual(record({ block: ['rm ...'] }).block, ['rm ...']);
  const keys = Object.keys(record({ block: ['rm ...'] }));
  assert.deepEqual(keys, ['kind', 'name', 'description', 'allow', 'block', 'host', 'socket', 'state']);
  assert.deepEqual(Object.keys(record({})), ['kind', 'name', 'description', 'allow', 'host', 'socket', 'state']);
  const session = record({ allow: ['rm *'], block: ['rm a'] });
  isBlocked(sshDecide(session, 'rm a', {}), blockedText(0, 'rm a'));
  assert.equal(sshDecide({ ...session, block: undefined }, 'rm a', {}).allowed, true);
});

// The tool: a blocked call never reaches the program, and an allowed one does.
const base = fs.realpathSync(tempDir('ks-sb-'));
after(() => fs.rmSync(base, { recursive: true, force: true }));

test('ssh_exec: a blocked call is refused and no ssh runs, also with "any" and review; other calls run as before', async () => {
  const sessionDir = path.join(base, 'session');
  fs.mkdirSync(path.join(base, 's'));
  fs.mkdirSync(path.join(base, 'logs'));
  fs.mkdirSync(sessionDir, { recursive: true });
  fs.writeFileSync(path.join(sessionDir, 'ssh_config'), '');
  fs.writeFileSync(path.join(base, 's', 'ssh-x'), '');
  const inputLog = path.join(base, 'input.log');
  const env = {
    ...process.env, KSPROXY_STATE_DIR: base, KSPROXY_SSH: fakeSsh, KSPROXY_FAKE_SSH_INPUT_LOG: inputLog,
  };
  const make = (name, extra) => ({
    kind: 'ssh', name, description: '', allow: ['rm *', 'uptime'], host: `h-${name}`, socket: path.join(base, 's', 'ssh-x'), state: 'up', ...extra,
  });
  writeSession(sessionDir, {
    version: 1,
    pid: process.pid,
    startedAt: '2026-12-07T00:00:00.000Z',
    targets: [
      make('fenced', { block: ['rm ...'] }),
      make('anything', { allow: 'any', block: ['rm ...'] }),
      make('reviewed', { review: true, block: ['df ...'] }),
    ],
  });
  const calls = () => (fs.existsSync(inputLog) ? fs.readFileSync(inputLog, 'utf8').trim().split('\n').filter(Boolean).length : 0);
  let asked = 0;
  const review = async () => {
    asked += 1;
    return { allowed: true, certainty: 'sure', reason: 'fine' };
  };
  for (const [server, command] of [['fenced', 'rm a'], ['anything', 'rm a'], ['anything', 'rm -rf x'], ['reviewed', 'df -h']]) {
    const r = await callTool('ssh_exec', { server, command }, env, { review });
    assert.equal(r.isError, true, r.text);
    assert.match(r.text, /refused for this target by the rule block\[0\]: (rm|df) \.\.\./);
  }
  assert.equal(calls(), 0);
  assert.equal(asked, 0);
  const ok = await callTool('ssh_exec', { server: 'fenced', command: 'uptime' }, env, { review });
  assert.equal(ok.isError, false, ok.text);
  assert.equal(calls(), 1);
  const raw = await callTool('ssh_exec', { server: 'anything', command: 'df -h' }, env, { review });
  assert.equal(raw.isError, false, raw.text);
  assert.equal(calls(), 2);
  // A reviewed command that no rule matches still goes to the reviewer, unless a block rule matches it.
  const viaReview = await callTool('ssh_exec', { server: 'reviewed', command: 'free -m' }, env, { review });
  assert.equal(viaReview.isError, false, viaReview.text);
  assert.equal(asked, 1);
});

// Fix round 1.

const ANY_BLOCK = ['rm ...'];
const ANY_REGEX = ['rm ...', 'regex(.*rm.*)'];
const SHELL_FORMS = ['\\rm -rf x', '"rm" -rf x', "'rm' -rf x", 'ls;rm -rf x', 'x=1 rm -rf x', '$(echo rm) -rf x'];
const SHELL_FORMS_REGEX = ["r''m -rf x", 'r\\m -rf x'];

test('under "any" the shell of the server reads quotes, backslashes, variables and $( ) after the block rules looked', () => {
  const any = (command, block) => sshDecide({ allow: 'any', block }, command, {});
  assert.equal(any('rm -rf x', ANY_BLOCK).blocked, true);
  for (const command of SHELL_FORMS) {
    assert.deepEqual(any(command, ANY_BLOCK), { allowed: true, rule: 'any', command }, command);
  }
  // A regex rule that sees the word anywhere sees it only as it is written.
  for (const command of ['\\rm -rf x', '"rm" -rf x', "'rm' -rf x", 'ls;rm -rf x', 'x=1 rm -rf x']) {
    assert.equal(any(command, ANY_REGEX).blocked, true, command);
  }
  assert.equal(any('$(echo rm) -rf x', ANY_REGEX).blocked, true);
  for (const command of SHELL_FORMS_REGEX) {
    assert.deepEqual(any(command, ANY_REGEX), { allowed: true, rule: 'any', command }, command);
  }
});

test('on a target with an allow list the same forms are refused as not plain, unless a rule writes them', () => {
  const list = { allow: ['ls ...'], block: ANY_REGEX.slice(0, 1) };
  for (const command of [...SHELL_FORMS, ...SHELL_FORMS_REGEX]) {
    const d = sshDecide(list, command, {});
    assert.equal(d.allowed, false, command);
    assert.equal(d.blocked, undefined, command);
  }
  assert.match(sshDecide(list, '\\rm -rf x', {}).short, /^character "\\" refused$/);
  assert.equal(sshDecide(list, 'x=1 rm -rf x', {}).unmatched, true);
  // A rule that writes the form out lets it through, and the block rule does not see it.
  const written = { allow: ["'rm' -rf x"], block: ANY_BLOCK };
  assert.equal(sshDecide(written, "'rm' -rf x", {}).allowed, true);
});

// The patterns that surely never match, with the text of the warning of each.
const LIMIT = ' (a command whose words joined are over 1000 characters is refused by every regex rule anyway)';
const SPACE_START = `this pattern starts with a space, which never matches: the words of a command never start with a space${LIMIT}`;
const SPACE_END = `this pattern ends with a space, which never matches: the words of a command never end with a space${LIMIT}`;
const SPACE_TWO = `this pattern writes two spaces in a row, which never match: the words of a command are joined by single spaces${LIMIT}`;
const TAB = `this pattern writes a tab, which never matches: the words of a command hold no tab and are joined by single spaces${LIMIT}`;
const BREAK = `this pattern writes a line break, which never matches: the words of a command hold no line break${LIMIT}`;
const NEVER = [
  ['regex( rm.*)', SPACE_START], ['regex(^ rm.*)', SPACE_START], ['regex(\\ rm.*)', SPACE_START], ['regex(( )rm.*)', SPACE_START],
  ['regex(rm.* )', SPACE_END], ['regex(rm.* $)', SPACE_END], ['regex(rm a\\ )', SPACE_END],
  ['regex(rm  a)', SPACE_TWO], ['regex(rm a +? b)', SPACE_TWO], ['regex(rm {1,2}? b)', SPACE_TWO], ['regex(rm\\ \\ a)', SPACE_TWO], ['regex(rm {2}a)', SPACE_TWO], ['regex(x(?: a  b)y)', SPACE_TWO],
  ['regex(rm\\ta)', TAB], ['regex(rm\ta)', TAB], ['regex(x(?:\\t)y.*)', TAB],
  ['regex(rm\\na)', BREAK], ['regex(rm\\ra.*)', BREAK], ['regex(rm\na)', BREAK],
];
// Patterns that do match a command, or that may: no warning.
const SILENT = [
  'regex(rm .*)', 'regex(.*rm.*)', 'regex(rm a)', 'regex(rm  *a)', 'regex(rm( |x)a)', 'regex( |x)rm.*', 'regex( ?rm.*)', 'regex(rm.* ?)',
  'regex(rm( )?a)', 'regex(rm[ ]{2}a)', 'regex(rm a|rm  b)', 'regex((?: a)?rm.*)', 'regex(rm(?= ) a)', 'regex(.* +)'.replace('.* +', 'rm +a'),
  'regex(rm\\s+a)', 'regex(rm\\\\ta)', 'regex(rm\\.a)', 'regex(rm\\x20\\x20a)', 'regex(rm\\ a)', 'regex([\\t]rm)', 'regex(rm(\\t)?a)', 'regex(rm(?:\\n)*a)',
  'rm \\ta', 'rm a', 'regex(rm\\ {0,2}a)', 'regex(( x  )?rm.*)', 'regex(rm a+?)', 'regex(rm  b|rm a)', 'regex(x(?:  |y)z.*)', 'regex(rm(  )?.*)', 'regex(rm(?!  ).*)', 'regex(rm(?<=m)(?:  )*a)', 'regex(rm [^ ]+)', 'regex(rm [^\\]]+)',
];

test('the warning of a regex block rule that surely never matches: a space at the start or end, two spaces, a tab, a line break', () => {
  const warn = (rule) => sshKind.ruleWarnings({ allow: ['uptime'], block: [rule] });
  for (const [rule, text] of NEVER) assert.deepEqual(warn(rule), [`block[0]: ${text}`], rule);
  for (const rule of SILENT) assert.deepEqual(warn(rule), [], rule);
  // The number of the rule, with the other warnings of the list.
  assert.deepEqual(sshKind.ruleWarnings({ allow: ['uptime'], block: ['rm a', 'regex(rm  a)'] }), [`block[1]: ${SPACE_TWO}`]);
  assert.deepEqual(sshKind.ruleWarnings({ allow: 'any', block: ['regex(rm  a)'] }), [`block[0]: ${SPACE_TWO}`]);
  // One warning for a rule with several faults: the first of the order start, end, two spaces, tab, line break.
  assert.deepEqual(warn('regex( rm  a )'), [`block[0]: ${SPACE_START}`]);
  assert.deepEqual(warn('regex(rm\\t\\n)'), [`block[0]: ${TAB}`]);
});

test('the limit in the texts is true: a command whose words joined are over 1000 characters is blocked by a warned regex rule', () => {
  const long = `cat ${'a'.repeat(1100)}`;
  for (const [rule] of NEVER) assert.equal(sshDecide({ allow: 'any', block: [rule] }, long, {}).blocked, true, rule);
  // The length is that of the words joined by single spaces, not of the command as typed: 1001 characters with a double
  // space are 1000 joined, and not blocked.
  const typed = `cat  ${'a'.repeat(996)}`;
  assert.equal(typed.length, 1001);
  for (const [rule] of NEVER) assert.equal(sshDecide({ allow: 'any', block: [rule] }, typed, {}).blocked, undefined, rule);
});

test('no warned pattern matches any command of a table, and the silent patterns that can match do', () => {
  const words = ['rm', 'a', 'x', 'ls', '-l', '-rf', '/tmp/a', 'a.b', 'RM', 'a\\t', 'x=1', 'ls;rm'];
  const commands = [];
  for (const one of words) {
    commands.push(one);
    for (const two of words) {
      commands.push(`${one} ${two}`);
      for (const three of ['a', 'rm', '-x']) commands.push(`${one} ${two} ${three}`);
    }
  }
  commands.push('rm  a', ' rm a', 'rm a ', 'rm\ta', 'rm\na', 'rm\ra', 'rm a\t');
  for (const [rule] of NEVER) {
    for (const command of commands) {
      assert.equal(sshDecide({ allow: 'any', block: [rule] }, command, {}).blocked, undefined, `${rule} on ${JSON.stringify(command)}`);
      assert.equal(sshDecide({ allow: ['ls ...'], block: [rule] }, command, {}).blocked, undefined, `${rule} on ${JSON.stringify(command)}`);
    }
  }
  for (const rule of ['regex(rm .*)', 'regex(rm a)', 'regex(.*rm.*)']) {
    assert.equal(sshDecide({ allow: 'any', block: [rule] }, 'rm a', {}).blocked, true, rule);
  }
});

test('the example of the page loads without a warning, and does what the page says', () => {
  const page = fs.readFileSync(fileURLToPath(new URL('../docs/kinds/ssh.md', import.meta.url)), 'utf8');
  const section = page.slice(page.indexOf('## Block rules'));
  const entry = JSON.parse(/```json\n([\s\S]*?)\n```/.exec(section)[1]);
  const t = one(entry);
  assert.deepEqual(sshKind.ruleWarnings(t), []);
  assert.equal(sshDecide(t, 'systemctl status nginx', {}).allowed, true);
  assert.equal(sshDecide(t, 'systemctl restart nginx', {}).allowed, true);
  for (const unit of ['sshd', 'sshd.service', 'ssh', 'ssh.service']) {
    isBlocked(sshDecide(t, `systemctl restart ${unit}`, {}), blockedText(0, entry.block[0]));
  }
  // Another spelling, such as a unit alias, is not seen.
  assert.equal(sshDecide(t, 'systemctl restart openssh-server', {}).allowed, true);
  assert.equal(sshDecide(t, 'systemctl status sshd', {}).allowed, true);
  assert.equal(sshDecide(t, 'journalctl -u myapp -n 5', {}).allowed, true);
  assert.equal(sshDecide(t, 'journalctl -u myapp -n shadow', {}).blocked, true);
});

test('a rule whose first word is *, a wide regex or a rule that writes the assignment lets VAR=1 rm through, under a block rule', () => {
  for (const allow of [['* ...'], ['regex(.*)'], ['x=1 ...']]) {
    const t = { allow, block: ['rm ...'] };
    assert.deepEqual(sshDecide(t, 'x=1 rm -rf x', {}), { allowed: true, rule: allow[0], command: 'x=1 rm -rf x' }, allow[0]);
    isBlocked(sshDecide(t, 'rm -rf x', {}), blockedText(0, 'rm ...'));
  }
  // A list that holds no such rule refuses it as a command that no rule matches.
  const narrow = sshDecide({ allow: ['ls ...'], block: ['rm ...'] }, 'x=1 rm -rf x', {});
  assert.equal(narrow.allowed, false);
  assert.equal(narrow.unmatched, true);
});
