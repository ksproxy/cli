import test, { after, before } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import localKind from '../src/kinds/local/index.js';
import { InventoryError, validateInventory } from '../src/inventory.js';
import { reviewRoute } from '../src/tools.js';
import { agentMdText } from '../src/agent-md.js';
import { steady } from './steady.js';
import { tempDir } from './temp.js';

let base;
let cwd;
let env;
let savedHome;

before(() => {
  savedHome = process.env.HOME;
  base = fs.realpathSync(tempDir('ks-lb-'));
  cwd = path.join(base, 'work');
  fs.mkdirSync(path.join(cwd, 'x'), { recursive: true });
  fs.mkdirSync(path.join(cwd, 'sub'), { recursive: true });
  fs.writeFileSync(path.join(cwd, 'a'), 'a\n');
  fs.writeFileSync(path.join(cwd, 'x', 'a'), 'a\n');
  fs.writeFileSync(path.join(cwd, 'sub', 'b.txt'), 'b\n');
  fs.symlinkSync(path.join(cwd, 'a'), path.join(cwd, 'alias'));
  fs.mkdirSync(path.join(base, 'home'));
  process.env.HOME = path.join(base, 'home');
  fs.mkdirSync(path.join(base, 'st', 'session'), { recursive: true });
  fs.writeFileSync(path.join(base, 'st', 'session', 'session.json'), '{}\n');
  env = { KSPROXY_STATE_DIR: path.join(base, 'st'), KSPROXY_CONFIG_DIR: path.join(base, 'cfg') };
});

after(() => {
  if (savedHome === undefined) delete process.env.HOME;
  else process.env.HOME = savedHome;
  fs.rmSync(base, { recursive: true, force: true });
});

const ALLOW = ['cat *', 'ls ...', 'rm *', 'git status', 'git log ...', './run.sh', '/bin/cat *', 'env ...', 'xargs ...'];
const target = (extra = {}) => ({
  kind: 'local', name: 'infra', cwd, allow: ALLOW, protected: [], ...extra,
});
const localDecide = (...args) => steady(() => localKind.decide(...args));
const decideOnce = (command, extra = {}) => localKind.decide(target(extra), command, env);
const decide = (command, extra = {}) => steady(() => decideOnce(command, extra));
const one = (entry) => validateInventory({ local: [{ name: 'infra', cwd, allow: ['cat *'], ...entry }] }).local[0];
const fails = (entry, message) => assert.throws(() => one(entry), (err) => {
  assert.ok(err instanceof InventoryError, err.message);
  assert.equal(err.message, message);
  return true;
});
const blockedText = (n, rule) => `blocked for this target by the rule block[${n}]: ${rule}`;
const isBlocked = (decision, reason) => {
  assert.deepEqual(decision, { allowed: false, blocked: true, reason, short: 'blocked' });
};
const SLOW = 'regex(cat .*.*.*.*.*.*.*.*.*.*.*.*x)';

test('block is a key of the kind: a missing list and [] give [], a list is copied, anything else is an error', () => {
  assert.deepEqual(one({}).block, []);
  assert.deepEqual(one({ block: [] }).block, []);
  const rules = ['rm ...', 'regex(.*secret.*)', '* ...'];
  const checked = one({ block: rules });
  assert.deepEqual(checked.block, rules);
  assert.notEqual(checked.block, rules);
  fails({ block: 'any' }, 'local "infra": block: must be an array of rule strings');
  fails({ block: ['rm ... x'] }, 'local "infra": block[0]: "..." is only allowed as the last token: rm ... x');
  fails({ block: ['cat', 'regex((a)'] }, 'local "infra": block[1]: regex does not compile: Invalid regular expression: /(a/: Unterminated group');
  fails({ block: [5] }, 'local "infra": block[0]: rule must be a string');
});

test('a block rule may start with a wildcard or be a regex that names no program: it opens nothing', () => {
  assert.deepEqual(one({ block: ['*', '...', 'regex(.*x.*)', 'regex(.*)'] }).block, ['*', '...', 'regex(.*x.*)', 'regex(.*)']);
  // The same rules as allow rules are still refused.
  assert.throws(() => one({ allow: ['* ...'] }), InventoryError);
  assert.throws(() => one({ allow: ['regex(.*x.*)'] }), InventoryError);
  isBlocked(decide('cat a', { block: ['* a'] }), blockedText(0, '* a'));
  isBlocked(decide('cat a', { block: ['...'] }), blockedText(0, '...'));
  isBlocked(decide('cat a', { block: ['regex(.*a)'] }), blockedText(0, 'regex(.*a)'));
});

test('block wins over a matching rule, a rule that writes the flags out, a regex rule, programs mode and review', () => {
  isBlocked(decide('cat a', { block: ['cat a'] }), blockedText(0, 'cat a'));
  isBlocked(decide('cat a', { block: ['ls ...', 'cat *'] }), blockedText(1, 'cat *'));
  isBlocked(decide('ls -l sub', { block: ['ls -l ...'] }), blockedText(0, 'ls -l ...'));
  isBlocked(decide('git log --oneline', { allow: ['git log --oneline'], block: ['git log ...'] }), blockedText(0, 'git log ...'));
  isBlocked(decide('grep -E error|warn a', { allow: ['grep -E error|warn *'], block: ['grep ...'] }), blockedText(0, 'grep ...'));
  isBlocked(decide('cat a', { allow: ['regex(cat .*)'], block: ['cat a'] }), blockedText(0, 'cat a'));
  // The command is not plain: the block text still comes first when a block rule matches it.
  isBlocked(decide('cat a|b', { block: ['cat ...'] }), blockedText(0, 'cat ...'));
  isBlocked(decide('cat a|b', { block: ['regex(.*[|].*)'] }), blockedText(0, 'regex(.*[|].*)'));
  // Programs mode.
  const listed = { allow: ['git status'], paths: ['.'], listedPrograms: ['cat', 'grep'] };
  assert.equal(decide('cat a', listed).allowed, true);
  isBlocked(decide('cat a', { ...listed, block: ['cat a'] }), blockedText(0, 'cat a'));
  isBlocked(decide('grep x sub/b.txt', { ...listed, block: ['grep ...'] }), blockedText(0, 'grep ...'));
  assert.equal(decide('cat sub/b.txt', { ...listed, block: ['grep ...'] }).allowed, true);
  // Review on: a blocked command is never sent to the reviewer.
  const reviewed = decide('cat nothing-matches', { allow: ['git status'], review: true });
  assert.equal(reviewed.unmatched, true);
  const blocked = decide('cat nothing-matches', { allow: ['git status'], review: true, block: ['cat ...'] });
  isBlocked(blocked, blockedText(0, 'cat ...'));
  assert.equal(reviewRoute('local', blocked, true), null);
});

test('block is tried after the words are read, and before every other check', () => {
  const all = { allow: ['...'], block: ['...', 'regex(.*)'] };
  assert.equal(decide('', all).short, 'empty command');
  assert.equal(decide('cat\u0001a', all).short.startsWith('character'), true);
  assert.equal(decide(`cat ${'a'.repeat(5000)}`, all).short, 'command too long');
  // After the words: a path outside the folder, a secret name, an argument over 512 bytes, a program not found.
  for (const command of ['cat /etc/hostname', 'cat ../x', 'cat .env', `cat ${'a'.repeat(600)}`, 'cat a|b', 'nosuch a']) {
    isBlocked(decide(command, { allow: ['cat *'], block: ['...'] }), blockedText(0, '...'));
    assert.equal(decide(command, { allow: ['cat *'] }).allowed, false);
  }
});

test('the plain matcher of a block rule is matchRule on the tokens, a literal \\* is a word', () => {
  isBlocked(decide('cat *', { allow: ['cat \\*'], block: ['cat \\*'] }), blockedText(0, 'cat \\*'));
  assert.equal(decide('cat a', { block: ['cat \\*'] }).allowed, true);
  // * is one word that does not start with a minus; ... ends the rule.
  assert.equal(decide('ls -l sub', { allow: ['ls -l ...'], block: ['ls *'] }).allowed, true);
  isBlocked(decide('ls -l sub', { allow: ['ls -l ...'], block: ['ls ...'] }), blockedText(0, 'ls ...'));
  isBlocked(decide('ls -l sub', { allow: ['ls -l ...'], block: ['ls -l *'] }), blockedText(0, 'ls -l *'));
  assert.equal(decide('rm a', { allow: ['rm ...'], block: ['rm'] }).allowed, true);
  assert.equal(decide('rm', { allow: ['rm ...'], block: ['rm a'] }).allowed, true);
});

test('a slow regex block rule counts as matching, with the text that says why; a command over 1000 characters too', () => {
  const slow = decideOnce(`cat ${'a'.repeat(30)}`, { allow: ['cat *'], block: [SLOW] });
  isBlocked(slow, `blocked for this target: the rule block[0] ${SLOW} took longer than 100 ms on this command, so it counts as matching`);
  assert.equal(decide('cat a', { block: [SLOW] }).allowed, true);
  const long = `cat ${'a'.repeat(1100)}`;
  const text = decide(long, { allow: ['cat ...'], block: ['regex(nosuch .*)'] });
  assert.equal(text.blocked, true);
  assert.equal(text.reason, 'blocked for this target: the command is longer than 1000 characters, so the rule block[0] regex(nosuch .*) counts as matching');
  // A word rule is not affected by the length.
  assert.deepEqual(decide(long, { allow: ['cat ...'], block: ['nosuch ...'] }), decide(long, { allow: ['cat ...'] }));
});

const COMMANDS = [
  'cat a', 'cat ./a', 'cat x/../a', 'cat alias', 'cat sub/b.txt', 'cat nothing', 'cat /etc/hostname', 'cat ../x', 'cat .env', 'cat a|b', 'cat',
  'ls', 'ls -l sub', 'ls sub', 'rm a', 'rm -rf x', 'git status', 'git log -p', 'git log', './run.sh', '/bin/cat a', 'env cat a', 'xargs rm a', 'sudo rm a',
  'cat "a"', 'grep x a', 'cat -x', '-x', 'nosuch', 'tool a',
];

test('only narrower (a): no block, a missing block and [] decide the same, and review and programs change nothing', () => {
  const extras = [
    {}, { review: true }, { allow: [] }, { allow: ['cat ...', 'ls ...'] }, { allow: ['git status'], paths: ['.'], listedPrograms: ['cat', 'grep'] },
    { allow: ['regex(cat .*)'] }, { protect: ['a'] },
  ];
  for (const extra of extras) {
    for (const command of COMMANDS) {
      const without = localDecide(target(extra), command, env);
      assert.deepEqual(localDecide(target({ ...extra, block: [] }), command, env), without, JSON.stringify([extra, command]));
      assert.deepEqual(localDecide(target({ ...extra, block: undefined }), command, env), without);
    }
  }
});

test('only narrower (b): with block, a command is refused with the block text, or decided exactly as without the field', () => {
  const lists = [
    ['cat a'], ['cat ...'], ['rm ...', 'sudo ...'], ['regex(.*a)'], ['regex(cat .*)'], ['*'], ['* ...'], ['* a'], ['nothing'], ['...'], ['regex(.*)'],
    ['git ...', 'env ...', 'xargs ...'], ['./run.sh', '/bin/cat ...'], ['regex(.*-.*)'],
  ];
  const extras = [{}, { review: true }, { allow: ['cat ...', 'ls ...', 'rm ...'] }, { allow: ['git status'], paths: ['.'], listedPrograms: ['cat', 'grep'] }];
  let blockedCount = 0;
  let sameCount = 0;
  for (const extra of extras) {
    for (const block of lists) {
      for (const command of COMMANDS) {
        const without = localDecide(target(extra), command, env);
        const got = localDecide(target({ ...extra, block }), command, env);
        if (got.blocked === true) {
          blockedCount += 1;
          assert.equal(got.allowed, false);
          assert.equal(got.short, 'blocked');
          assert.equal(got.unmatched, undefined);
          assert.equal(got.argv, undefined);
          assert.match(got.reason, /^blocked for this target by the rule block\[\d+\]: /);
        } else {
          sameCount += 1;
          assert.deepEqual(got, without, JSON.stringify([extra, block, command]));
        }
      }
    }
  }
  assert.ok(blockedCount > 200 && sameCount > 200, `${blockedCount} blocked, ${sameCount} the same`);
});

test('block opens nothing: a command that no rule allows is not allowed by a block rule, and the first matching rule is named', () => {
  assert.equal(decide('cat a', { allow: ['ls ...'], block: ['rm ...'] }).allowed, false);
  assert.equal(decide('rm a', { allow: ['cat *'], block: ['rm b'] }).allowed, false);
  isBlocked(decide('rm a', { block: ['cat *', 'rm a', 'rm *', 'regex(rm.*)'] }), blockedText(1, 'rm a'));
  isBlocked(decide('rm a', { block: ['cat *', 'regex(rm\\s.*)'] }), blockedText(1, 'regex(rm\\s.*)'));
});

test('forms a block rule does not see: the same file by another path, a program by its full path, a program that runs another', () => {
  // The same file by another path: the words are compared as written, and the files are not looked at.
  for (const same of ['cat ./a', 'cat alias']) {
    assert.equal(decide(same, { block: ['cat a'] }).allowed, true, same);
    isBlocked(decide(same, { block: ['cat ...'] }), blockedText(0, 'cat ...'));
  }
  // x/../a is refused by allow itself, so a block rule only gives the block text where it matches the words.
  const dots = decide('cat x/../a');
  assert.equal(dots.short, 'contains ".."');
  assert.deepEqual(decide('cat x/../a', { block: ['cat a'] }), dots);
  isBlocked(decide('cat x/../a', { block: ['cat x/../a'] }), blockedText(0, 'cat x/../a'));
  assert.equal(decide('cat ./a', { block: ['regex(cat a)'] }).allowed, true);
  isBlocked(decide('cat ./a', { block: ['regex(cat .*a)'] }), blockedText(0, 'regex(cat .*a)'));
  isBlocked(decide('cat a', { block: ['cat a'] }), blockedText(0, 'cat a'));
  // A rule that is written with the other path is the rule that sees it.
  isBlocked(decide('cat ./a', { block: ['cat ./a'] }), blockedText(0, 'cat ./a'));
  assert.equal(decide('cat a', { block: ['cat ./a'] }).allowed, true);
  // A program by its full path, and the program as a bare name.
  assert.equal(decide('/bin/cat a', { block: ['cat ...', 'cat a'] }).allowed, true);
  isBlocked(decide('/bin/cat a', { block: ['/bin/cat ...'] }), blockedText(0, '/bin/cat ...'));
  assert.equal(decide('cat a', { block: ['/bin/cat ...'] }).allowed, true);
  assert.equal(decide('./run.sh', { block: ['run.sh'] }).allowed, true);
  isBlocked(decide('./run.sh', { block: ['./run.sh'] }), blockedText(0, './run.sh'));
  // A program that runs another: the words are the program and its arguments, so a rule on rm does not see rm inside env or xargs.
  assert.equal(decide('env rm a', { allow: ['cat *'], block: ['rm ...'] }).allowed, false);
  assert.equal(decide('env rm a', { allow: ['env ...'], block: ['rm ...', 'rm a', 'regex(rm.*)'] }).allowed, true);
  assert.equal(decide('xargs rm a', { allow: ['xargs ...'], block: ['rm ...', 'regex(rm.*)'] }).allowed, true);
  isBlocked(decide('xargs rm a', { allow: ['xargs ...'], block: ['regex(.*rm.*)'] }), blockedText(0, 'regex(.*rm.*)'));
  isBlocked(decide('xargs rm a', { allow: ['xargs ...'], block: ['xargs ...'] }), blockedText(0, 'xargs ...'));
  // Programs mode too: the program of the list is matched as written.
  const listed = { allow: ['git status'], paths: ['.'], listedPrograms: ['cat'] };
  assert.equal(decide('cat ./a', { ...listed, block: ['cat a'] }).allowed, true);
  assert.equal(decide('cat alias', { ...listed, block: ['cat a'] }).allowed, true);
  isBlocked(decide('cat a', { ...listed, block: ['cat a'] }), blockedText(0, 'cat a'));
});

test('forms of the notes: an empty word cannot happen, a space inside a word cannot happen, letter case, a star never takes a flag', () => {
  // The words are cut on spaces and tabs, so no word is empty and none holds a space or a tab.
  assert.equal(decide('cat  \t a', { block: ['regex(cat  a)', 'regex(cat\ta)'] }).allowed, true);
  isBlocked(decide('cat \t a', { block: ['regex(cat a)'] }), blockedText(0, 'regex(cat a)'));
  // Other control characters are refused before the block list.
  assert.equal(decide('cat\u000ba', { allow: ['...'], block: ['...'] }).short.startsWith('character'), true);
  // Letter case: a regex rule does not see a program in other letters.
  assert.equal(decide('CAT a', { allow: ['CAT *'], block: ['regex(.*cat.*)', 'cat *'] }).allowed, true);
  isBlocked(decide('CAT a', { allow: ['CAT *'], block: ['CAT *'] }), blockedText(0, 'CAT *'));
  // * is one word that does not start with a minus: rm * does not see rm -rf.
  assert.equal(decide('rm -rf x', { allow: ['rm -rf x'], block: ['rm *'] }).allowed, true);
  assert.equal(decide('rm -rf x', { allow: ['rm -rf x'], block: ['rm * x'] }).allowed, true);
  isBlocked(decide('rm -rf x', { allow: ['rm -rf x'], block: ['rm ...'] }), blockedText(0, 'rm ...'));
  isBlocked(decide('rm -rf x', { allow: ['rm -rf x'], block: ['regex(rm .*)'] }), blockedText(0, 'regex(rm .*)'));
  // A flag as --x=v against --x v, and a short flag against its long form, are other words.
  const flags = { allow: ['git log ...', 'git log --oneline -n * ...', 'git log --max-count=3', 'git log --max-count 3'] };
  assert.equal(decide('git log --max-count=3', { ...flags, block: ['git log --max-count 3'] }).allowed, true);
  assert.equal(decide('git log --max-count 3', { ...flags, block: ['git log --max-count=3'] }).allowed, true);
  assert.equal(decide('git log -n 3', { ...flags, allow: ['git log -n 3'], block: ['git log --max-count 3'] }).allowed, true);
  // A single dot counts one UTF-16 unit.
  const emoji = 'cat a\u{1F600}';
  assert.deepEqual(decide(emoji, { allow: ['regex(cat a.*)'], block: ['regex(cat a.)'] }), decide(emoji, { allow: ['regex(cat a.*)'] }));
  isBlocked(decide(emoji, { allow: ['regex(cat a.*)'], block: ['regex(cat a..)'] }), blockedText(0, 'regex(cat a..)'));
});

test('what the words do not hold cannot be blocked: the folder, the files and the symlink are never looked at', () => {
  // a is a link target of alias: the block rule on the file name does not stop the link, and the link is allowed as a path.
  assert.equal(decide('cat alias', { block: ['cat a', 'regex(.*[^s]a$)'] }).allowed, true);
  // Nothing is read from the folder: a rule for a file that does not exist blocks the words all the same.
  isBlocked(decide('cat nothing', { block: ['cat nothing'] }), blockedText(0, 'cat nothing'));
});

test('the folder check and a target without a usable allowlist come before the block list', () => {
  assert.equal(localDecide(target({ allow: 'x', block: ['...'] }), 'cat a', env).short, 'allowlist is empty');
  const gone = localDecide(target({ cwd: '/', block: ['...'] }), 'cat a', env);
  assert.equal(gone.short, 'folder not allowed');
});

test('the warnings: a slow block rule, then an allow rule that a block rule makes dead, each in order', () => {
  const warn = (extra) => localKind.ruleWarnings(target(extra));
  assert.deepEqual(warn({ allow: ['cat *'], block: [] }), []);
  assert.deepEqual(warn({ allow: ['cat *'], block: undefined }), []);
  assert.deepEqual(warn({ allow: ['cat a'], block: ['cat ...'] }), ['allow[0]: this rule never allows anything: block[0] blocks every command it matches']);
  assert.deepEqual(warn({ allow: ['cat a', 'ls *'], block: ['ls ...', 'cat *'] }), [
    'allow[0]: this rule never allows anything: block[1] blocks every command it matches',
    'allow[1]: this rule never allows anything: block[0] blocks every command it matches',
  ]);
  // A block rule that starts with a wildcard covers allow rules of every program.
  assert.deepEqual(warn({ allow: ['cat a'], block: ['* ...'] }), ['allow[0]: this rule never allows anything: block[0] blocks every command it matches']);
  // No warning when it is not sure.
  assert.deepEqual(warn({ allow: ['cat ...'], block: ['cat a'] }), []);
  assert.deepEqual(warn({ allow: ['regex(cat .*)'], block: ['cat ...'] }), []);
  assert.deepEqual(warn({ allow: ['cat a'], block: ['regex(cat .*)'] }), []);
  // The slow warnings come first, then the allow warnings in the order of the rules.
  const slowAllow = 'regex(cat .*.*.*.*.*.*.*.*.*.*.*.*y)';
  const slowText = (rule, at) => localKind.ruleWarnings(target({ allow: [rule] }))[0].replace('allow[0]', at);
  assert.deepEqual(warn({ allow: ['rm a', slowAllow, 'ls a'], block: [SLOW, 'ls *', 'rm ...'] }), [
    slowText(SLOW, 'block[0]'),
    'allow[0]: this rule never allows anything: block[2] blocks every command it matches',
    slowText(slowAllow, 'allow[1]'),
    'allow[2]: this rule never allows anything: block[1] blocks every command it matches',
  ]);
  // The line about programs that can act as the owner stays last.
  const acting = warn({ allow: ['cat a'], block: ['cat ...'], paths: ['.'], programs: ['git'] });
  assert.equal(acting.length, 2);
  assert.ok(acting[1].startsWith('programs that can act as you'));
});

test('the agent notes: one line after the allowed line for a target with a block list, none without', () => {
  const session = (extra) => ({
    kind: 'local', name: 'infra', description: '', cwd, state: 'up', allow: ['cat *'], ...extra,
  });
  const plain = localKind.agentSection(session({}));
  assert.ok(!plain.includes('Blocked commands'));
  assert.equal(localKind.agentSection(session({ block: [] })), plain);
  assert.equal(localKind.agentSection(session({ block: undefined })), plain);
  const lines = localKind.agentSection(session({ block: ['rm ...', 'regex(.*secret.*)'] })).split('\n');
  const at = lines.findIndex((line) => line.startsWith('- Allowed commands: '));
  assert.equal(lines[at + 1], '- Blocked commands: rm ...; regex(.*secret.*) (refused whatever is allowed, and never sent to a reviewer)');
  assert.deepEqual(lines.filter((line) => !line.includes('Blocked commands')), plain.split('\n'));
  assert.ok(agentMdText({ targets: [session({ block: ['rm ...'] })] }).includes('- Blocked commands: rm ...'));
});

test('the record and forCheck carry block only when it is not empty, so the session of a target without it is unchanged', () => {
  const record = (entry) => {
    const t = one(entry);
    return localKind.record({ target: t }, {
      env: { PATH: '/usr/bin:/bin' }, selected: [t], secretFiles: [], reviewed: false,
    });
  };
  assert.equal(Object.hasOwn(record({}), 'block'), false);
  assert.equal(Object.hasOwn(record({ block: [] }), 'block'), false);
  assert.deepEqual(record({ block: ['rm ...'] }).block, ['rm ...']);
  assert.deepEqual(localKind.forCheck(one({ block: ['rm ...'] }), { env, secretFiles: [] }).target.block, ['rm ...']);
  // The session record is what the proxy decides with: the same decision as the inventory target.
  const session = { ...record({ block: ['cat a'] }), protected: [] };
  isBlocked(localDecide(session, 'cat a', env), blockedText(0, 'cat a'));
  const none = record({});
  assert.equal(localDecide({ ...none, protected: [] }, 'cat a', env).allowed, true);
});

test('the first word of a block rule: * blocks one-word commands, * ... a program word without a minus, ... every command', () => {
  const under = (rule, command) => decide(command, { allow: ['cat ...', 'ls ...'], block: [rule] });
  assert.equal(under('*', 'cat').blocked, true);
  assert.equal(under('*', 'cat a').blocked, undefined);
  assert.equal(under('* ...', 'cat').blocked, true);
  assert.equal(under('* ...', 'cat a').blocked, true);
  assert.equal(under('* ...', '-x a').blocked, undefined);
  assert.equal(under('...', 'cat').blocked, true);
  assert.equal(under('...', 'cat a').blocked, true);
  assert.equal(under('...', '-x a').blocked, true);
});

test('a regex block rule refuses a command of over 1000 characters, an emoji counting as two', () => {
  const rule = 'regex(nosuch .*)';
  const emoji = `cat ${'a\u{1F600}'.repeat(333)}`;
  assert.equal([...emoji].length, 670);
  assert.equal(emoji.length, 1003);
  const got = decide(emoji, { allow: ['cat ...'], block: [rule] });
  assert.equal(got.blocked, true);
  assert.match(got.reason, /longer than 1000 characters/);
  const shorter = `cat ${'a\u{1F600}'.repeat(332)}`;
  assert.equal(shorter.length, 1000);
  assert.equal(decide(shorter, { allow: ['cat ...'], block: [rule] }).blocked, undefined);
});
