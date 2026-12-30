import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {
  blockRefusal as blockRefusalOnce, blockWarnings, describeBlock, ruleCovers,
} from '../src/rules/block.js';
import {
  TOO_SLOW_SHORT, decide as decideOnce, matchRule, ruleTokens,
} from '../src/rules/allowlist.js';
import { InventoryError, checkBlock } from '../src/inventory/checks.js';
import { callTool, reviewRoute } from '../src/server/tools.js';
import { validateInventory } from '../src/inventory/inventory.js';
import { writeSession } from '../src/server/session.js';
import { steady } from './steady.js';
import { tempDir } from './temp.js';

// Both go through steady: a busy machine can hold a quick regex rule past the limit of 100 ms. The slow tests call the
// Once forms.
const blockRefusal = (...args) => steady(() => blockRefusalOnce(...args));
const decide = (...args) => steady(() => decideOnce(...args));

// A regex rule that takes longer than the match limit of 100 ms on SLOW_ARGS, as in test/allowlist-named.test.js.
const SLOW = 'regex(get .*.*.*.*.*.*.*.*.*.*.*.*x)';
const SLOW_ARGS = ['get', 'a'.repeat(995)];
// A slow rule longer than 64 characters, so the refusal clips it.
const LONG_SLOW = `regex(get ${'.*'.repeat(30)}x)`;

const blocked = (reason) => ({
  allowed: false, blocked: true, reason, short: 'blocked',
});

test('allowlist exports the short text of a slow rule and the tokens of a word rule', () => {
  assert.equal(TOO_SLOW_SHORT, 'regex rule too slow');
  assert.deepEqual(ruleTokens('  get   pods ... '), ['get', 'pods', '...']);
});

test('blockRefusal: no list, an empty list, and a list where no rule matches give null', () => {
  assert.equal(blockRefusal(['get', 'pods'], undefined), null);
  assert.equal(blockRefusal(['get', 'pods'], []), null);
  assert.equal(blockRefusal(['get', 'pods'], ['delete ...', 'get secrets ...', 'regex(.*kube-system.*)']), null);
});

test('blockRefusal: the first rule that matches gives the refusal, named by its index as written', () => {
  const block = ['delete ...', 'get secrets ...', 'regex(.*kube-system.*)', 'get ...'];
  assert.deepEqual(
    blockRefusal(['get', 'secrets', '-n', 'shop'], block),
    blocked('refused for this target by the rule block[1]: get secrets ...'),
  );
  assert.deepEqual(
    blockRefusal(['get', 'pods', '-n', 'kube-system'], block),
    blocked('refused for this target by the rule block[2]: regex(.*kube-system.*)'),
  );
  const refusal = blockRefusal(['delete', 'pod', 'web1'], block);
  assert.equal(Object.hasOwn(refusal, 'unmatched'), false);
  assert.deepEqual(Object.keys(refusal).sort(), ['allowed', 'blocked', 'reason', 'short']);
});

test('blockRefusal: a regex rule that runs out of time counts as matching, and the text says why', () => {
  assert.deepEqual(
    blockRefusalOnce(SLOW_ARGS, ['put', SLOW, 'get ...']),
    blocked(`refused for this target: the rule block[1] "${SLOW}" timed out after 100 milliseconds on this command, so it counts as matching`),
  );
  const long = blockRefusalOnce(SLOW_ARGS, [LONG_SLOW]);
  assert.equal(long.reason, `refused for this target: the rule block[0] "${LONG_SLOW.slice(0, 63)}…" timed out after 100 milliseconds on this command, so it counts as matching`);
  // The same rule on a short command matches or not in time, and is decided as usual.
  assert.equal(blockRefusal(['get', 'ax'], [SLOW]).reason, `refused for this target by the rule block[0]: ${SLOW}`);
  assert.equal(blockRefusal(['get', 'a'], [SLOW]), null);
});

test('blockRefusal: a slow rule after a rule that matches is never tried', () => {
  assert.deepEqual(
    blockRefusal(SLOW_ARGS, ['get *', SLOW]),
    blocked('refused for this target by the rule block[0]: get *'),
  );
});

test('blockRefusal: a regex rule is not tried on a command longer than 1000 characters, and counts as matching', () => {
  const long = ['get', 'pods', '-n', 'kube-system', `--selector=${'x'.repeat(1000)}`];
  assert.deepEqual(
    blockRefusal(long, ['regex(.*kube-system.*)']),
    blocked('refused for this target: the command is longer than 1000 characters, so the rule block[0] "regex(.*kube-system.*)" counts as matching'),
  );
  // Also a pattern that could never match it, and a pattern longer than 64 characters, which is clipped.
  assert.equal(
    blockRefusal(['a'.repeat(1001)], ['put', 'regex(b)']).reason,
    'refused for this target: the command is longer than 1000 characters, so the rule block[1] "regex(b)" counts as matching',
  );
  assert.equal(
    blockRefusal(['a'.repeat(1001)], [LONG_SLOW]).reason,
    `refused for this target: the command is longer than 1000 characters, so the rule block[0] "${LONG_SLOW.slice(0, 63)}…" counts as matching`,
  );
  assert.equal(Object.hasOwn(blockRefusal(['a'.repeat(1001)], ['regex(a.*)']), 'unmatched'), false);
  // 1000 characters exactly are tried as usual.
  assert.equal(blockRefusal(['a'.repeat(1000)], ['regex(b)']), null);
  assert.equal(blockRefusal(['a'.repeat(998), 'b'], ['regex(a* b)']).reason, 'refused for this target by the rule block[0]: regex(a* b)');
  // A word rule is tried on a command of any length; the first rule of the list that matches, or is not tried, wins.
  assert.equal(blockRefusal(['a'.repeat(5000)], ['b']), null);
  assert.equal(blockRefusal(['get', 'x'.repeat(5000)], ['get *', 'regex(b)']).reason, 'refused for this target by the rule block[0]: get *');
  assert.equal(blockRefusal(['get', 'x'.repeat(5000)], ['put', 'regex(b)', 'get *']).reason.includes('block[1]'), true);
});

test('blockRefusal: the length is of the words given, so a kind gives the words it matches a regex rule on', () => {
  // A kind that tries a call in two forms, here with a body added, calls blockRefusal once for each form.
  const body = 'x'.repeat(995);
  const withBody = (args) => [...args, body];
  const byForm = (args, block) => blockRefusal(args, block) ?? blockRefusal(withBody(args), block);
  assert.equal(blockRefusal(['GET', '/orders'], ['regex(GET /logs-old.*)']), null);
  assert.match(byForm(['GET', '/orders'], ['regex(GET /logs-old.*)']).reason, /^refused for this target: the command is longer than 1000 characters/);
  // Only the joining spaces push this command over the limit.
  assert.deepEqual(
    blockRefusal(['a'.repeat(500), 'b'.repeat(500)], ['regex(.*b.*)']),
    blocked('refused for this target: the command is longer than 1000 characters, so the rule block[0] "regex(.*b.*)" counts as matching'),
  );
});

test('blockRefusal: in a regex block rule a dot also matches a line break, and the texts show the rule as written', () => {
  const kube = 'regex(.*kube-system.*)';
  assert.deepEqual(blockRefusal(['get', 'pods', 'a\nkube-system'], [kube]), blocked(`refused for this target by the rule block[0]: ${kube}`));
  assert.deepEqual(blockRefusal(['x\r\ny', 'kube-system'], [kube]), blocked(`refused for this target by the rule block[0]: ${kube}`));
  assert.equal(blockRefusal(['drop', 'a b'], ['regex(drop .*)']).reason, 'refused for this target by the rule block[0]: regex(drop .*)');
  assert.equal(blockRefusal(['drop', 'a\nb'], [' regex(drop .*) ']).reason, 'refused for this target by the rule block[0]:  regex(drop .*) ');
  // allow is untouched: the same pattern does not match the line break there.
  assert.equal(decide(['get', 'pods', 'a\nkube-system'], [kube]).allowed, false);
  assert.equal(decide(['drop', 'a\nb'], ['regex(drop .*)']).allowed, false);
  // A top-level | means the same inside the group.
  assert.notEqual(blockRefusal(['b'], ['regex(a .*|b)']), null);
  assert.notEqual(blockRefusal(['a', 'x\ny'], ['regex(a .*|b)']), null);
  assert.equal(blockRefusal(['a', 'b'], ['regex(a|b)']), null);
  assert.equal(blockRefusal(['c'], ['regex(a .*|b)']), null);
  // The owner's own choice inside the pattern stays.
  assert.equal(blockRefusal(['x\ny'], ['regex(x(?-s:.)y)']), null);
  assert.notEqual(blockRefusal(['x\ny'], ['regex(x(?s:.)y)']), null);
  // The slow rule and the long command show the rule as written too.
  assert.equal(blockRefusalOnce(SLOW_ARGS, [SLOW]).reason, `refused for this target: the rule block[0] "${SLOW}" timed out after 100 milliseconds on this command, so it counts as matching`);
  assert.equal(blockRefusal(['a\n'.repeat(600)], [kube]).reason, `refused for this target: the command is longer than 1000 characters, so the rule block[0] "${kube}" counts as matching`);
});

test('blockRefusal: a regex rule that cannot be tried counts as matching', () => {
  assert.deepEqual(
    blockRefusal(['x'], ['put', 'regex(()']),
    blocked('refused for this target: the rule block[1] "regex(()" cannot be tried, so it counts as matching'),
  );
  assert.equal(blockRefusal(['x'], [`regex((${'a'.repeat(70)})`]).reason, `refused for this target: the rule block[0] "regex((${'a'.repeat(56)}…" cannot be tried, so it counts as matching`);
});

test('blockRefusal: a regex block rule is tried by the base, and the matcher of a kind gets only word rules', () => {
  const seen = [];
  const never = (args, rule) => {
    seen.push(rule);
    return false;
  };
  const block = ['delete ...', 'regex(.*--delete.*)', 'regex(a.b)', 'get *'];
  // A slow answer is asked again, and what the matcher saw is noted again from the start.
  const refusalOf = (args) => steady(() => {
    seen.length = 0;
    return blockRefusalOnce(args, block, never);
  });
  assert.deepEqual(
    refusalOf(['kafka-topics', '--delete', '--topic', 't']),
    blocked('refused for this target by the rule block[1]: regex(.*--delete.*)'),
  );
  assert.deepEqual(seen, ['delete ...']);
  assert.equal(refusalOf(['x']), null);
  assert.deepEqual(seen, ['delete ...', 'get *']);
  // The slow rule is noted by the base too, whatever the matcher.
  assert.equal(blockRefusalOnce(SLOW_ARGS, [SLOW], never).reason, `refused for this target: the rule block[0] "${SLOW}" timed out after 100 milliseconds on this command, so it counts as matching`);
});

test('blockRefusal: a star is one word that does not start with "-", so a block rule ends in ... to block whatever follows', () => {
  assert.equal(blockRefusal(['delete', 'namespace', '--all'], ['delete namespace *']), null);
  assert.equal(blockRefusal(['rm', '-rf'], ['rm *']), null);
  assert.equal(blockRefusal(['delete', 'namespace', '--all'], ['delete namespace ...']).reason, 'refused for this target by the rule block[0]: delete namespace ...');
  assert.equal(blockRefusal(['rm', '-rf'], ['rm ...']).reason, 'refused for this target by the rule block[0]: rm ...');
});

test('blockRefusal: a rule that is not a string throws before any matcher is called', () => {
  let called = false;
  const kind = () => {
    called = true;
    return false;
  };
  for (const rule of [{ tool: 'x' }, 7, null]) {
    assert.throws(() => blockRefusal(['x'], [rule]), (err) => err instanceof TypeError && err.message === 'a block rule must be a string');
    assert.throws(() => blockRefusal(['x'], ['get *', rule], kind), (err) => err instanceof TypeError && err.message === 'a block rule must be a string');
  }
  assert.equal(called, false);
});

test('blockRefusal: the empty command', () => {
  assert.deepEqual(blockRefusal([], ['...']), blocked('refused for this target by the rule block[0]: ...'));
  assert.equal(blockRefusal([], ['*']), null);
});

test('blockRefusal: a matcher of a kind that gives a truthy value matches a word rule', () => {
  // A kind that matches its words in capitals, and gives an object for a match, as a kind's matcher may.
  const upper = (args, rule) => (matchRule(args.map((w) => w.toUpperCase()), rule) ? { how: 'upper' } : null);
  assert.deepEqual(
    blockRefusal(['flushall'], ['GET *', 'FLUSHALL'], upper),
    blocked('refused for this target by the rule block[1]: FLUSHALL'),
  );
  assert.equal(blockRefusal(['get', 'k'], ['FLUSHALL'], upper), null);
  // A matcher that gives 1 or 0.
  assert.equal(blockRefusal(['x'], ['a', 'b'], (args, rule) => (rule === 'b' ? 1 : 0)).reason, 'refused for this target by the rule block[1]: b');
});

test('blockRefusal: a refusal of a block is never sent to a reviewer', () => {
  const refusal = blockRefusal(['get', 'secrets'], ['get secrets ...']);
  for (const kind of ['ssh', 'kubernetes', 'local', 'http', 'postgres']) {
    assert.equal(reviewRoute(kind, { ...refusal, argv: ['get', 'secrets'] }, true), null, kind);
  }
  const slow = blockRefusalOnce(SLOW_ARGS, [SLOW]);
  assert.equal(reviewRoute('kubernetes', { ...slow, argv: SLOW_ARGS }, true), null);
  // The same command refused because no allow rule matched does go to the reviewer.
  const unmatched = decide(['get', 'secrets'], ['get pods']);
  assert.deepEqual(reviewRoute('kubernetes', { ...unmatched, argv: ['get', 'secrets'] }, true), { argv: ['get', 'secrets'] });
});

test('block wins, and block only narrows: the table of the two lists', () => {
  // decided is how a kind puts the two together: the block list first, then the decision of today.
  const decided = (args, allow, block) => blockRefusal(args, block) ?? decide(args, allow);
  const commands = [
    ['get', 'pods'], ['get', 'secrets'], ['get', 'secrets', '-n', 'shop'], ['delete', 'pod', 'web1'],
    ['get', 'pods', '-n', 'kube-system'], ['logs', 'web1'], ['rollout', 'restart', 'deployment', 'orders'], [],
  ];
  const allows = [[], 'any', ['get ...', 'logs ...', 'rollout restart deployment *'], ['get secrets ...'], ['regex(.*)']];
  const blocks = [undefined, [], ['get secrets ...', 'regex(.*kube-system.*)'], ['...'], ['delete ...', SLOW]];
  for (const allow of allows) {
    for (const args of commands) {
      const before = decide(args, allow);
      // (a) no list, or an empty one, changes nothing.
      assert.deepEqual(decided(args, allow, undefined), before);
      assert.deepEqual(decided(args, allow, []), before);
      for (const block of blocks) {
        const after = decided(args, allow, block);
        // (b) refused with the block text, or decided exactly as without the list.
        if (after.blocked === true) {
          assert.equal(after.allowed, false);
          assert.equal(after.short, 'blocked');
          assert.match(after.reason, /^refused for this target/);
          assert.equal(Object.hasOwn(after, 'unmatched'), false);
        } else {
          assert.deepEqual(after, before, `${args.join(' ')} with ${JSON.stringify(block)}`);
        }
      }
    }
  }
  // Block wins over a rule that matches, and over any.
  assert.equal(decided(['get', 'secrets'], ['get secrets ...'], ['get secrets']).blocked, true);
  assert.equal(decided(['get', 'secrets'], 'any', ['get secrets']).blocked, true);
  assert.equal(decided(['delete', 'pod', 'web1'], 'any', ['...']).blocked, true);
});

test('describeBlock: the rules joined by a semicolon and a space', () => {
  assert.equal(describeBlock(['get secrets ...', 'regex(.*kube-system.*)']), 'get secrets ...; regex(.*kube-system.*)');
  assert.equal(describeBlock(['delete ...']), 'delete ...');
});

test('ruleCovers: the cases of the plan', () => {
  const covers = (b, a) => ruleCovers(ruleTokens(b), ruleTokens(a));
  // With ... last.
  assert.equal(covers('get secrets ...', 'get secrets'), true);
  assert.equal(covers('get secrets ...', 'get secrets -n shop'), true);
  assert.equal(covers('get secrets ...', 'get secrets ...'), true);
  assert.equal(covers('get * ...', 'get secrets *'), true);
  assert.equal(covers('...', 'get ...'), true);
  assert.equal(covers('delete ...', 'delete pod web1'), true);
  assert.equal(covers('get secrets ...', 'get ...'), false, 'the allow rule has no token at the place of secrets');
  assert.equal(covers('get * ...', 'get'), false);
  assert.equal(covers('get secrets ...', 'get pods ...'), false);
  assert.equal(covers('get secrets ...', 'get * ...'), false, 'a literal does not cover a star');
  // Without ...
  assert.equal(covers('get secrets', 'get secrets'), true);
  assert.equal(covers('get *', 'get secrets'), true);
  assert.equal(covers('get *', 'get *'), true);
  assert.equal(covers('get *', 'get secrets -n'), false, 'not the same length');
  assert.equal(covers('get *', 'get ...'), false, 'the allow rule has ...');
  assert.equal(covers('get secrets', 'get *'), false);
  // A star never matches a word that starts with "-", so it does not cover the literal -n.
  assert.equal(covers('get *', 'get -n'), false);
  assert.equal(covers('get * ...', 'get -n shop'), false);
  // A literal \* is a literal: it matches only the word *, which a star also matches.
  assert.equal(covers('get \\*', 'get \\*'), true);
  assert.equal(covers('get *', 'get \\*'), true);
  assert.equal(covers('get \\*', 'get *'), false);
  assert.equal(covers('get \\*', 'get x'), false);
  // Tokens with ... in another place than the last, which no valid rule gives, are never covered there.
  assert.equal(ruleCovers(['*', '...'], ['...', 'x']), false);
});

test('ruleCovers: never yes where a command up to 4 words matches the allow rule and not the block rule', () => {
  const tokens = ['a', '-x', '*', '\\*'];
  const rules = [];
  const grow = (prefix) => {
    if (prefix.length > 0) rules.push(prefix);
    rules.push([...prefix, '...']);
    if (prefix.length < 3) for (const t of tokens) grow([...prefix, t]);
  };
  grow([]);
  const words = ['a', 'b', '-x', '-y', '*'];
  const commands = [[]];
  for (let n = 1; n <= 4; n += 1) {
    for (const c of commands.filter((x) => x.length === n - 1)) for (const w of words) commands.push([...c, w]);
  }
  const matched = rules.map((r) => commands.map((c) => matchRule(c, r.join(' '))));
  let yes = 0;
  let missed = 0;
  for (let b = 0; b < rules.length; b += 1) {
    for (let a = 0; a < rules.length; a += 1) {
      const truth = matched[a].every((m, i) => !m || matched[b][i]);
      const said = ruleCovers(rules[b], rules[a]);
      if (said) {
        yes += 1;
        assert.ok(truth, `block ${rules[b].join(' ')} said to cover allow ${rules[a].join(' ')}`);
      } else if (truth) {
        missed += 1;
      }
    }
  }
  assert.ok(yes > 500, `${yes}`);
  // The function may say no where the truth is yes; on these shapes, with the matching of matchRule, it never does.
  assert.equal(missed, 0);
});

test('blockWarnings: slow block rules first in list order, then the dead allow rules in their order', () => {
  const allow = ['get secrets', 'get pods', 'delete pod web1', 'regex(.*)', 'get secrets -n shop'];
  const block = ['regex((a+)+)', 'delete ...', 'get secrets ...', 'regex(b.*.*)', 'get *'];
  assert.deepEqual(blockWarnings(allow, block), [
    'block[0]: this pattern can be very slow on some inputs',
    'block[3]: this pattern can be very slow on some inputs',
    'allow[0]: this rule never allows anything: block[2] refuses every command it matches',
    'allow[1]: this rule never allows anything: block[4] refuses every command it matches',
    'allow[2]: this rule never allows anything: block[1] refuses every command it matches',
    'allow[4]: this rule never allows anything: block[2] refuses every command it matches',
  ]);
});

test('blockWarnings: no list, an empty list, allow any, and a regex rule that is not the same text give no cover warning', () => {
  assert.deepEqual(blockWarnings(['get ...'], undefined), []);
  assert.deepEqual(blockWarnings(['get ...'], []), []);
  assert.deepEqual(blockWarnings('any', ['...', 'regex((a+)+)']), ['block[1]: this pattern can be very slow on some inputs']);
  assert.deepEqual(blockWarnings(['regex(get .*)'], ['regex(get .*|put .*)', 'regex(.*)']), []);
  assert.deepEqual(blockWarnings([], ['...']), []);
});

test('blockWarnings: a regex rule is never read as words, also where its words would be covered', () => {
  assert.deepEqual(blockWarnings(['regex(-x)'], ['*']), []);
  assert.deepEqual(blockWarnings(['regex(get)', 'regex(a b)'], ['...', '* *', 'regex(.*)']), []);
  assert.deepEqual(blockWarnings(['get'], ['regex(get)']), []);
});

test('blockWarnings: two rules with the same text always cover, also a regex rule', () => {
  assert.deepEqual(blockWarnings(['regex(get .*)', 'get pods'], ['x', ' regex(get .*) ']), [
    'allow[0]: this rule never allows anything: block[1] refuses every command it matches',
  ]);
  // Also when tokensOf will not judge them.
  assert.deepEqual(blockWarnings(['get pods'], ['get pods'], () => null), [
    'allow[0]: this rule never allows anything: block[0] refuses every command it matches',
  ]);
});

test('blockWarnings: a regex rule with a negative look-around is not covered by its same text, as a dot reads more there', () => {
  // A block rule lets a dot match a line break and U+2028 too, an allow rule does not: inside (?! or (?<! that matches
  // less, so the allow rule may allow a command that the block rule with the same text does not block.
  const rule = 'regex(get x(?!.)[\\s\\S]*)';
  assert.equal(decide(['get', 'x\u2028'], [rule]).allowed, true);
  assert.equal(blockRefusal(['get', 'x\u2028'], [rule]), null);
  for (const text of [rule, 'regex(get (?<!.)x)', 'regex(get (?!a)x)']) assert.deepEqual(blockWarnings([text], [text]), [], text);
  // Without a negative look-around, a block rule matches every command its same text allows.
  assert.deepEqual(blockWarnings(['regex(get (?=x).*)'], ['regex(get (?=x).*)']), [
    'allow[0]: this rule never allows anything: block[0] refuses every command it matches',
  ]);
});

test('blockWarnings: tokensOf gives the tokens as the kind matches them, or null to leave a rule unjudged', () => {
  const lower = (rule) => (rule.startsWith('regex(') ? null : ruleTokens(rule.toLowerCase()));
  assert.deepEqual(blockWarnings(['GET key'], ['get *'], lower), [
    'allow[0]: this rule never allows anything: block[0] refuses every command it matches',
  ]);
  assert.deepEqual(blockWarnings(['GET key'], ['get *']), []);
  assert.deepEqual(blockWarnings(['get key'], ['get *'], (rule) => (rule === 'get *' ? null : ruleTokens(rule))), []);
  assert.deepEqual(blockWarnings(['get key'], ['get *'], (rule) => (rule === 'get key' ? null : ruleTokens(rule))), []);
  // A rule that is not a string (an mcp object rule) is judged only by tokensOf.
  assert.deepEqual(blockWarnings([{ tool: 'x' }], [{ tool: 'x' }]), []);
});

test('checkBlock: left out gives an empty list, a list gives a copy of its rules', () => {
  assert.deepEqual(checkBlock({}, 'ssh "web1"'), []);
  const entry = { block: ['get secrets ...', 'regex(.*kube-system.*)'] };
  const rules = checkBlock(entry, 'kubernetes "shop"');
  assert.deepEqual(rules, entry.block);
  assert.notEqual(rules, entry.block);
  assert.deepEqual(checkBlock({ block: [] }, 'ssh "web1"'), []);
});

test('checkBlock: anything but an array, and a bad rule, is an inventory error', () => {
  const bad = (block, message) => assert.throws(
    () => checkBlock({ block }, 'kubernetes "shop"'),
    (err) => err instanceof InventoryError && err.message === message,
    message,
  );
  for (const value of ['any', 'get ...', null, {}, 3]) bad(value, 'kubernetes "shop": block: must be a list of rules');
  bad(['get ...', ''], 'kubernetes "shop": block[1]: rule is empty');
  bad([7], 'kubernetes "shop": block[0]: a rule must be a string');
  bad(['get ... pods'], 'kubernetes "shop": block[0]: "..." must be the last word of the rule: get ... pods');
  bad(['regex(()'], 'kubernetes "shop": block[0]: regex does not compile: Invalid regular expression: /(/: Unterminated group');
  bad(['get regex(x)'], 'kubernetes "shop": block[0]: regex(...) must be the whole rule');
});

const root = fs.realpathSync(tempDir('ks-block-', os.tmpdir()));
const stateDir = path.join(root, 'st');
const sessionDir = path.join(stateDir, 'session');
fs.mkdirSync(path.join(stateDir, 'logs'), { recursive: true, mode: 0o700 });
fs.mkdirSync(sessionDir, { recursive: true, mode: 0o700 });
fs.mkdirSync(path.join(root, 'cfg'), { recursive: true, mode: 0o700 });
fs.mkdirSync(path.join(root, 'home'), { recursive: true, mode: 0o700 });
after(() => fs.rmSync(root, { recursive: true, force: true }));
const env = {
  PATH: process.env.PATH,
  HOME: path.join(root, 'home'),
  [['KSPROXY', 'STATE', 'DIR'].join('_')]: stateDir,
  [['KSPROXY', 'CONFIG', 'DIR'].join('_')]: path.join(root, 'cfg'),
};

test('list_targets gives block only when the list of a target is not empty', async () => {
  // Targets that are being connected again: their state needs no program.
  const target = (name, extra) => ({
    kind: 'ssh', name, description: '', allow: ['uptime'], host: `${name}.example.com`, state: 'connecting', ...extra,
  });
  writeSession(sessionDir, {
    version: 1,
    pid: process.pid,
    startedAt: '2026-12-07T00:00:00.000Z',
    targets: [target('web1', {}), target('web2', { block: [] }), target('web3', { block: ['rm ...', 'regex(.*shutdown.*)'] })],
  });
  const listed = JSON.parse((await callTool('list_targets', {}, env)).text).targets;
  const plain = {
    kind: 'ssh', description: '', state: 'connecting', allow: ['uptime'],
  };
  assert.deepEqual(listed[0], { ...plain, name: 'web1' });
  assert.deepEqual(listed[1], { ...plain, name: 'web2' });
  assert.deepEqual(listed[2], { ...plain, name: 'web3', block: ['rm ...', 'regex(.*shutdown.*)'] });
  assert.deepEqual(Object.keys(listed[2]), ['kind', 'name', 'description', 'state', 'allow', 'block']);
  assert.deepEqual(Object.keys(listed[0]), ['kind', 'name', 'description', 'state', 'allow']);
});
