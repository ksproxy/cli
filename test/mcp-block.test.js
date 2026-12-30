import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { InventoryError } from '../src/inventory/checks.js';
import { validateInventory } from '../src/inventory/inventory.js';
import { callTool } from '../src/server/tools.js';
import { writeSession } from '../src/server/session.js';
import mcp from '../src/kinds/mcp/index.js';
import {
  allowingRule, blockedCall as blockedCallOnce, blocksTool, checkMcpAllow, checkMcpBlock, decideCall as decideCallOnce, describeRule, mcpBlockWarnings,
} from '../src/kinds/mcp/rules.js';
import { exportTools, indexTools } from '../src/kinds/mcp/export.js';
import { steady } from './steady.js';
import { tempDir } from './temp.js';

// A quick regex rule can run past 100 ms on a busy machine, so these go through steady. The slow tests call the Once
// forms.
const blockedCall = (...args) => steady(() => blockedCallOnce(...args));
const decideCall = (...args) => steady(() => decideCallOnce(...args));

const W = 'mcp "jira"';
const allowOf = (allow) => checkMcpAllow({ allow }, W);
const blockOf = (block) => checkMcpBlock({ block }, W);
const refusedWith = (fn, text) => assert.throws(fn, (err) => err instanceof InventoryError && err.message === text);
const blocked = (reason) => ({
  allowed: false, blocked: true, reason, short: 'blocked',
});
const byRule = (n, rule) => `refused for this target by the rule block[${n}]: ${rule}`;
// A target as decideCall sees it; block left out when it is undefined.
const targetOf = (allow, block, pinned = {}) => ({
  allow: allowOf(allow), ...(block === undefined ? {} : { block: blockOf(block) }), arguments: pinned,
});
const decide = (target, tool, args) => decideCall(target, { tool, arguments: args });
// A regex value that takes longer than the match limit of 100 ms on SLOW_TEXT, as in test/block.test.js.
const SLOW = 'regex(.*.*.*.*.*.*.*.*.*.*.*.*x)';
const SLOW_TEXT = 'a'.repeat(995);

function validated(entry) {
  return validateInventory({ mcp: [{ name: 'jira', command: ['server'], allow: ['get_issue'], ...entry }] }).mcp[0];
}

test('checkMcpBlock: the forms of an allow rule, and every refusal of the inventory', () => {
  assert.deepEqual(checkMcpBlock({}, W), []);
  assert.deepEqual(blockOf([]), []);
  assert.deepEqual(blockOf(['delete_issue', { tool: 'x' }, { tool: 'y', arguments: { n: 1, b: false, s: '*', re: 'regex(SHOP-.*)' } }]), [
    'delete_issue', { tool: 'x', arguments: {} }, { tool: 'y', arguments: { n: 1, b: false, s: '*', re: 'regex(SHOP-.*)' } },
  ]);
  const list = `${W}: block: must be a list of rules: a tool name, or {"tool": NAME, "arguments": {...}}`;
  for (const bad of ['any', 'delete_issue', { tool: 'x' }, 42, null, true]) refusedWith(() => blockOf(bad), list);
  // A rule the kind could not use is an error, never a rule that blocks nothing: a name with spaces, a regex tool name.
  const name = (n) => `${W}: block[${n}]: must be a tool name of letters, digits and _ . - (at most 128 characters), or {"tool": NAME, "arguments": {...}}`;
  for (const bad of ['', ' delete_issue', 'delete_issue ', 'delete issue', 'regex(delete_.*)', 'x'.repeat(129), 42, null, ['x']]) {
    refusedWith(() => blockOf([bad]), name(0));
  }
  refusedWith(() => blockOf(['get_issue', 'a b']), name(1));
  refusedWith(() => blockOf([{ tool: 'x', extra: 1 }]), `${W}: block[0]: unknown field "extra"`);
  refusedWith(() => blockOf([{ tool: ' x' }]), `${W}: block[0]: tool: must be a tool name of letters, digits and _ . - (at most 128 characters)`);
  refusedWith(() => blockOf([{ tool: 'x', arguments: [] }]), `${W}: block[0]: arguments: must be an object of at most 50 arguments`);
  refusedWith(() => blockOf([{ tool: 'x', arguments: { k: null } }]), `${W}: block[0]: arguments.k: must be a string of at most 1000 characters, a number, true or false`);
  refusedWith(() => blockOf([{ tool: 'x', arguments: { k: 'regex(abc' } }]), `${W}: block[0]: arguments.k: regex(...) must be the whole value`);
  assert.throws(() => blockOf([{ tool: 'x', arguments: { k: 'regex(a[)' } }]), /^Error: mcp "jira": block\[0\]: arguments.k: the regex does not compile: /);
  // Through the inventory: the field is taken, kept as checked, and [] when it is left out.
  assert.deepEqual(validated({ block: ['delete_issue'] }).block, ['delete_issue']);
  assert.deepEqual(validated({}).block, []);
  assert.throws(() => validated({ block: 'any' }), /block: must be a list of rules/);
});

test('decideCall: a block rule wins over a rule that allows the call and over an empty list; the form checks come first', () => {
  const target = targetOf(['delete_issue', 'get_issue', { tool: 'add', arguments: { k: '*' } }], ['delete_issue', { tool: 'add', arguments: { k: 'HR-1' } }]);
  const refusal = decide(target, 'delete_issue', { issue_key: 'SHOP-1' });
  assert.deepEqual(refusal, blocked(byRule(0, 'delete_issue')));
  // No unmatched key: a reviewer is never asked about it (and an mcp target takes no review at all).
  assert.equal(Object.hasOwn(refusal, 'unmatched'), false);
  assert.deepEqual(decide(target, 'add', { k: 'HR-1' }), blocked(byRule(1, 'add {"k":"HR-1"}')));
  assert.deepEqual(decide(target, 'add', { k: 'SHOP-1' }), { allowed: true, rule: 'add {"k":"*"}' });
  assert.deepEqual(decide(target, 'get_issue', {}), { allowed: true, rule: 'get_issue' });
  // The first block rule that matches names the refusal.
  assert.deepEqual(decide(targetOf(['x'], ['other', { tool: 'x', arguments: { a: 1 } }, 'x']), 'x', { a: 1 }), blocked(byRule(1, 'x {"a":1}')));
  // Before the empty allowlist, and before no rule allows.
  const empty = targetOf([], ['delete_issue']);
  assert.deepEqual(decide(empty, 'delete_issue', {}), blocked(byRule(0, 'delete_issue')));
  assert.equal(decide(empty, 'get_issue', {}).short, 'allowlist is empty');
  assert.deepEqual(decide(targetOf(['get_issue'], ['delete_issue']), 'delete_issue', {}), blocked(byRule(0, 'delete_issue')));
  // The checks of the call's form come first, with their own texts.
  assert.equal(decideCall(target, { tool: 'delete issue' }).short, 'invalid tool name');
  assert.equal(decideCall(target, { tool: ' delete_issue' }).short, 'invalid tool name');
  assert.equal(decideCall(target, { tool: 'delete_issue', extra: 1 }).short, 'invalid call');
  // The block list comes before the check of a pinned argument given another value.
  const pinned = targetOf(['delete_issue', 'get_issue'], ['delete_issue'], { cloudId: 'c1' });
  assert.deepEqual(decide(pinned, 'delete_issue', { cloudId: 'c2' }), blocked(byRule(0, 'delete_issue')));
  assert.deepEqual(decide(pinned, 'delete_issue', { cloudId: 'c1' }), blocked(byRule(0, 'delete_issue')));
  assert.equal(decide(pinned, 'get_issue', { cloudId: 'c2' }).short, 'fixed argument differs');
});

test('decideCall: a block rule wins over a pinned argument given another value, judged on the arguments that would be sent', () => {
  const sandbox = (block) => targetOf(['delete_issue'], block, { project: 'SANDBOX' });
  assert.deepEqual(decide(sandbox(['delete_issue']), 'delete_issue', { project: 'PROD' }), blocked(byRule(0, 'delete_issue')));
  // The rule sees the pinned value, which is what would be sent, never the value the call gave.
  assert.deepEqual(decide(sandbox([{ tool: 'delete_issue', arguments: { project: 'SANDBOX' } }]), 'delete_issue', { project: 'PROD' }), blocked(byRule(0, 'delete_issue {"project":"SANDBOX"}')));
  assert.deepEqual(decide(sandbox([{ tool: 'delete_issue', arguments: { project: 'PROD' } }]), 'delete_issue', { project: 'PROD' }), {
    allowed: false, reason: 'the argument "project" is fixed to "SANDBOX" for this target; leave it out', short: 'fixed argument differs',
  });
  // A null for the pinned argument is another value, so it is refused, by the block rule first.
  assert.deepEqual(decide(sandbox(['delete_issue']), 'delete_issue', { project: null }), blocked(byRule(0, 'delete_issue')));
  assert.equal(decide(sandbox(['other']), 'delete_issue', { project: null }).short, 'fixed argument differs');
});

test('decideCall: the block list sees the pinned arguments added', () => {
  const rule = { tool: 'site', arguments: { cloudId: 'c1' } };
  assert.deepEqual(decide(targetOf(['site'], [rule], { cloudId: 'c1' }), 'site', {}), blocked(byRule(0, 'site {"cloudId":"c1"}')));
  assert.deepEqual(decide(targetOf(['site'], [{ ...rule, arguments: { cloudId: 'c2' } }], { cloudId: 'c1' }), 'site', {}), { allowed: true, rule: 'site' });
});

// Values of the brute-force check: every form a rule value takes, and call values of every type around them.
const RULE_VALUES = ['*', '\\*', 'v', '5', 5, 0, true, false, 'true', '', 'regex(v.*)', 'regex(\\{"a":1,"b":2\\})', 'regex(\\["v"\\])', 'regex(a.b)'];
const CALL_VALUES = [undefined, 'v', 'V', 'vx', ' v', 5, '5', ' 5 ', '5.0', 6, 0, '0', '', true, false, 'true', 'TRUE', 'false', 1, '1', '*', 'x',
  { b: 2, a: 1 }, ['v'], null, 'a\nb', 'axb'];

test('a block rule matches every call that the same rule matches as an allow rule', () => {
  const rules = allowOf([
    't',
    ...RULE_VALUES.map((value) => ({ tool: 't', arguments: { k: value } })),
    ...RULE_VALUES.flatMap((one) => ['*', 'v', 5].map((two) => ({ tool: 't', arguments: { k: one, m: two } }))),
  ]);
  let allowed = 0;
  for (const rule of rules) {
    for (const tool of ['t', 'T', 'u']) {
      for (const k of CALL_VALUES) {
        for (const m of [undefined, 'v', 5, '5']) {
          const args = Object.fromEntries([['k', k], ['m', m]].filter(([, value]) => value !== undefined));
          if (allowingRule([rule], tool, args) === undefined) continue;
          allowed += 1;
          assert.notEqual(blockedCall([rule], tool, args), null, `${describeRule(rule)} on ${tool} ${JSON.stringify(args)}`);
        }
      }
    }
  }
  assert.ok(allowed > 100);
});

test('which side a block rule takes for each form of an argument', () => {
  const blocks = (value, args, tool = 'x') => blockedCall(blockOf([{ tool: 'x', arguments: { k: value } }]), tool, args) !== null;
  // More arguments than the rule names: matched, as for allow.
  assert.equal(blocks('v', { k: 'v', other: 1 }), true);
  // An argument the rule names and the call leaves out: matched, as the server then uses a value of its own.
  for (const value of ['v', 5, true, '*', '\\*', 'regex(v)']) assert.equal(blocks(value, {}), true, value);
  assert.equal(blocks('v', { other: 'v' }), true);
  // An argument sent as null counts as left out: a server may read it so and use a value of its own.
  for (const value of ['v', 5, true, false, '', '*', '\\*', 'regex(v)', 'regex(null)', 'regex(x)']) {
    assert.equal(blocks(value, { k: null }), true, JSON.stringify(value));
    assert.deepEqual(blockedCall(blockOf([{ tool: 'x', arguments: { k: value } }]), 'x', { k: null }), blocked(byRule(0, describeRule({ tool: 'x', arguments: { k: value } }))));
  }
  // allow does not change: null is a value there, which only * and a regex that matches null allow.
  const allows = (value) => allowingRule(allowOf([{ tool: 'x', arguments: { k: value } }]), 'x', { k: null }) !== undefined;
  assert.deepEqual(['v', 5, true, '*', '\\*', 'regex(null)', 'regex(x)'].map(allows), [false, false, false, true, false, true, false]);
  // Another type: a text read as a number, a number or a boolean as its text, true as 1 and false as 0.
  for (const given of [5, '5', ' 5 ', '5.0', '05', '5e0']) assert.equal(blocks(5, { k: given }), true, given);
  for (const given of [6, '6', '', ' ', 'five', [5], { k: 5 }]) assert.equal(blocks(5, { k: given }), false, JSON.stringify(given));
  for (const given of [5, 5.0, '5']) assert.equal(blocks('5', { k: given }), true, given);
  // Two texts are compared as they are: spaces around one, or another letter case, is another value.
  for (const given of [' 5 ', '05', '5.0']) assert.equal(blocks('5', { k: given }), false, given);
  for (const given of [true, 'true', 'TRUE', ' True ', 1, '1']) assert.equal(blocks(true, { k: given }), true, given);
  for (const given of [false, 'yes', 'on', 2, '']) assert.equal(blocks(true, { k: given }), false, given);
  for (const given of [false, 'false', 'False', 0, '0']) assert.equal(blocks(false, { k: given }), true, given);
  assert.equal(blocks('false', { k: false }), true);
  assert.equal(blocks(1, { k: true }), true);
  assert.equal(blocks(0, { k: '' }), false);
  // The literal star is the text *, here too.
  assert.equal(blocks('\\*', { k: '*' }), true);
  assert.equal(blocks('\\*', { k: 'x' }), false);
  // A nested value: a literal never matches a list or an object, as for allow; a regex sees compact JSON with the keys
  // sorted, so the order of the keys does not matter, and regex(.*v.*) sees a value anywhere inside.
  assert.equal(blocks('v', { k: ['v'] }), false);
  assert.equal(blocks('v', { k: { a: 'v' } }), false);
  assert.equal(blocks('regex(.*"v".*)', { k: ['x', ['v']] }), true);
  assert.equal(blocks('regex(.*"v".*)', { k: { a: { b: 'v' } } }), true);
  assert.equal(blocks('regex(\\{"a":1,"b":2\\})', { k: { b: 2, a: 1 } }), true);
  // A dot also matches a line break, which an allow value does not.
  assert.equal(blocks('regex(a.b)', { k: 'a\nb' }), true);
  assert.equal(allowingRule(allowOf([{ tool: 'x', arguments: { k: 'regex(a.b)' } }]), 'x', { k: 'a\nb' }), undefined);
  // The tool name in any letter case: a server may find its tools so.
  for (const tool of ['DELETE_ISSUE', 'Delete_Issue', 'delete_issue']) assert.notEqual(blockedCall(['delete_issue'], tool, {}), null, tool);
  assert.equal(blockedCall(['Delete_Issue'], 'delete_issue', {}).reason, byRule(0, 'Delete_Issue'));
  // Every argument the rule names must match.
  assert.equal(blockedCall(blockOf([{ tool: 'x', arguments: { k: 'v', m: 'w' } }]), 'x', { k: 'v', m: 'z' }), null);
  assert.equal(blockedCall(undefined, 'x', {}), null);
  assert.equal(blockedCall([], 'x', {}), null);
});

test('a slow pattern, a value longer than 1000 characters and a pattern that cannot be tried count as matching', () => {
  const rule = (value) => [{ tool: 'x', arguments: { k: value } }];
  assert.deepEqual(blockedCallOnce(rule(SLOW), 'x', { k: SLOW_TEXT }), blocked(
    `refused for this target: the rule block[0] x {"k":"${SLOW}"} timed out after 100 milliseconds on the argument "k", so it counts as matching`,
  ));
  // The same rule on a short value matches or not in time.
  assert.deepEqual(blockedCall(rule(SLOW), 'x', { k: 'ax' }), blocked(byRule(0, `x {"k":"${SLOW}"}`)));
  assert.equal(blockedCall(rule(SLOW), 'x', { k: 'a' }), null);
  // A slow value counts only when the other arguments of the rule match too.
  assert.equal(blockedCall([{ tool: 'x', arguments: { k: SLOW, m: 'v' } }], 'x', { k: SLOW_TEXT, m: 'w' }), null);
  // The rule is clipped to 64 characters in these texts.
  const long = `regex(${'.*'.repeat(12)}x${'y?'.repeat(30)})`;
  const clipped = `x {"k":"${long}"}`.slice(0, 63);
  assert.equal(blockedCallOnce(rule(long), 'x', { k: SLOW_TEXT }).reason, `refused for this target: the rule block[0] ${clipped}… timed out after 100 milliseconds on the argument "k", so it counts as matching`);
  // A value longer than 1000 characters, as a text or as compact JSON, is not tried and counts as matching.
  assert.deepEqual(blockedCall(rule('regex(b)'), 'x', { k: 'a'.repeat(1001) }), blocked(
    'refused for this target: the argument "k" is longer than 1000 characters, so the rule block[0] x {"k":"regex(b)"} counts as matching',
  ));
  assert.equal(blockedCall(rule('regex(b)'), 'x', { k: ['a'.repeat(999)] }).short, 'blocked');
  assert.equal(blockedCall(rule('regex(b)'), 'x', { k: 'a'.repeat(1000) }), null);
  assert.equal(blockedCall(rule('regex(.*)'), 'x', { k: `${'a'.repeat(5000)}` }).reason.includes('longer than 1000 characters'), true);
  // A pattern that cannot be tried.
  assert.deepEqual(blockedCall(rule('regex(\\)'), 'x', { k: 'v' }), blocked(
    'refused for this target: the rule block[0] x {"k":"regex(\\\\)"} cannot be tried, so it counts as matching',
  ));
  // A rule with two values that count as matching: the text of the first one the rule names.
  const two = [{ tool: 'x', arguments: { k: 'regex(b)', m: SLOW } }];
  assert.equal(blockedCall(two, 'x', { k: 'a'.repeat(1001), m: SLOW_TEXT }).reason, 'refused for this target: the argument "k" is longer than 1000 characters, so the rule block[0] x {"k":"regex(b)","m":"regex(.*.*.*.*.*.*.*.*.*.*.*.*x)"} counts as matching');
  const both = [{ tool: 'x', arguments: { m: SLOW, k: 'regex(b)' } }];
  assert.equal(blockedCallOnce(both, 'x', { k: 'a'.repeat(1001), m: SLOW_TEXT }).reason, 'refused for this target: the rule block[0] x {"m":"regex(.*.*.*.*.*.*.*.*.*.*.*.*x)","k":"regex(b)"} timed out after 100 milliseconds on the argument "m", so it counts as matching');
});

// Targets and calls of the two tables of "only narrower".
const ALLOWS = [
  [],
  ['get_issue'],
  ['get_issue', 'delete_issue', { tool: 'add', arguments: { k: 'regex(SHOP-[0-9]+)' } }, { tool: 'n', arguments: { v: 5, b: true, s: '*' } }],
];
const CALLS = [
  { tool: 'get_issue' }, { tool: 'delete_issue', arguments: { issue_key: 'SHOP-1' } }, { tool: 'DELETE_ISSUE' },
  { tool: 'add', arguments: { k: 'SHOP-1' } }, { tool: 'add', arguments: { k: 'HR-1' } }, { tool: 'add', arguments: {} },
  { tool: 'add', arguments: { k: ['SHOP-1'] } }, { tool: 'n', arguments: { v: 5, b: true, s: 1 } }, { tool: 'n', arguments: { v: '5', b: true, s: 1 } },
  { tool: 'n', arguments: { v: 5, b: 'true' } }, { tool: 'gone' }, { tool: 'bad name' }, { tool: 'x', extra: 1 },
  { tool: 'add', arguments: { cloudId: 'c2' } }, { tool: 'add', arguments: { cloudId: 'c1', k: 'SHOP-9' } }, 'text',
];

test('only narrower (a): without block, or with [], every decision is as before', () => {
  for (const allow of ALLOWS) {
    for (const pinned of [{}, { cloudId: 'c1' }]) {
      const without = targetOf(allow, undefined, pinned);
      for (const input of CALLS) {
        const before = decideCall(without, input);
        assert.deepEqual(decideCall(targetOf(allow, [], pinned), input), before, JSON.stringify(input));
        assert.equal(Object.hasOwn(before, 'blocked'), false);
      }
    }
  }
  // The kind's own outputs: a validated target without block holds [], and nothing it gives changes.
  const plain = validated({ allow: ['get_issue', { tool: 'add', arguments: { k: 'regex((a+)+)' } }] });
  const empty = validated({ allow: plain.allow, block: [] });
  assert.deepEqual(empty, plain);
  const { block, ...older } = plain;
  assert.deepEqual(block, []);
  for (const target of [older, plain]) {
    assert.deepEqual(mcp.ruleWarnings(target), ['allow[1].arguments.k: this pattern can be very slow on some inputs']);
    const record = mcp.record({ target, live: { toolNames: ['get_issue'] } });
    assert.equal(Object.hasOwn(record, 'block'), false);
    assert.equal(mcp.agentSection(record).includes('Block rules'), false);
    const byName = indexTools([{ name: 'get_issue', inputSchema: { type: 'object' } }, { name: 'add', inputSchema: { type: 'object' } }]);
    const exported = exportTools(target, byName, []);
    assert.deepEqual(exported.exported.map((item) => item.tool), ['get_issue', 'add']);
    assert.deepEqual(exported.notes, []);
  }
});

test('only narrower (b): with block, a call is refused with the block text or decided as without it', () => {
  const blocks = [
    ['delete_issue'],
    [{ tool: 'add', arguments: { k: 'regex(HR-.*)' } }, { tool: 'n', arguments: { v: 5 } }],
    [{ tool: 'add', arguments: { cloudId: 'c1' } }, 'gone', { tool: 'add', arguments: { k: 'regex(.*SHOP.*)' } }],
  ];
  let refusedCount = 0;
  let sameCount = 0;
  for (const allow of ALLOWS) {
    for (const pinned of [{}, { cloudId: 'c1' }]) {
      for (const block of blocks) {
        for (const input of CALLS) {
          const before = decideCall(targetOf(allow, undefined, pinned), input);
          const now = decideCall(targetOf(allow, block, pinned), input);
          if (now.blocked === true) {
            refusedCount += 1;
            assert.deepEqual(Object.keys(now), ['allowed', 'blocked', 'reason', 'short']);
            assert.equal(now.allowed, false);
            assert.equal(now.short, 'blocked');
            assert.match(now.reason, /^refused for this target by the rule block\[\d\]: /);
          } else {
            sameCount += 1;
            assert.deepEqual(now, before, JSON.stringify(input));
          }
        }
      }
    }
  }
  assert.ok(refusedCount > 20 && sameCount > 20, `${refusedCount} ${sameCount}`);
});

test('mcpBlockWarnings: the slow values of block rules, then the allow rules a block rule makes dead, only when sure', () => {
  const warn = (allow, block) => mcpBlockWarnings(allowOf(allow), blockOf(block));
  const dead = (i, j) => `allow[${i}]: this rule never allows anything: block[${j}] refuses every call it matches`;
  assert.deepEqual(warn(['a'], []), []);
  assert.deepEqual(warn([], [{ tool: 'x', arguments: { k: 'regex((a+)+)' } }]), ['block[0].arguments.k: this pattern can be very slow on some inputs']);
  // A bare tool name, or a rule whose every value is *, blocks every call of the tool, in any letter case.
  assert.deepEqual(warn(['a', { tool: 'a', arguments: { k: 'v' } }, 'b', 'A'], ['a']), [dead(0, 0), dead(1, 0), dead(3, 0)]);
  assert.deepEqual(warn(['a'], [{ tool: 'x' }, { tool: 'a', arguments: { k: '*', m: '*' } }]), [dead(0, 1)]);
  // A rule with values covers an allow rule that names the same values, or more.
  assert.deepEqual(warn([{ tool: 'a', arguments: { k: 'v', m: 1 } }], [{ tool: 'a', arguments: { k: 'v' } }]), [dead(0, 0)]);
  assert.deepEqual(warn([{ tool: 'a', arguments: { k: 'regex(v.*)' } }], [{ tool: 'a', arguments: { k: 'regex(v.*)' } }]), [dead(0, 0)]);
  // Not a regex value with a negative look-around: a dot of the block copy also matches a line break, which is less there.
  const look = { tool: 'a', arguments: { k: 'regex(x(?!.)[\\s\\S]*)' } };
  assert.equal(allowingRule(allowOf([look]), 'a', { k: 'x\u2028' }) === undefined, false);
  assert.equal(blockedCall(blockOf([look]), 'a', { k: 'x\u2028' }), null);
  assert.deepEqual(warn([look], [look]), []);
  // Not when unsure: an allow rule that leaves the value out, gives another one, or a star for it.
  assert.deepEqual(warn(['a', { tool: 'a', arguments: { k: 'w' } }, { tool: 'a', arguments: { k: '*' } }, { tool: 'a', arguments: { m: 'v' } }], [{ tool: 'a', arguments: { k: 'v' } }]), []);
  assert.deepEqual(warn(['a'], ['b']), []);
  // The slow warnings first, then the dead rules, in allow order, naming the first block rule that covers.
  assert.deepEqual(warn(['b', 'a'], [{ tool: 'a', arguments: { k: 'regex((a+)+)' } }, 'a', 'b']), [
    'block[0].arguments.k: this pattern can be very slow on some inputs', dead(0, 2), dead(1, 1),
  ]);
});

test('a dead-rule warning is never given for an allow rule that a call can pass', () => {
  const values = ['*', '\\*', 'v', 5, true, 'regex(v.*)'];
  const rules = ['t', 'T', 'u', ...values.map((k) => ({ tool: 't', arguments: { k } })), ...values.map((m) => ({ tool: 't', arguments: { k: 'v', m } }))];
  for (const allowRule of allowOf(rules)) {
    for (const blockRule of blockOf(rules)) {
      if (mcpBlockWarnings([allowRule], [blockRule]).length === 0) continue;
      for (const tool of ['t', 'T', 'u']) {
        for (const k of CALL_VALUES) {
          for (const m of [undefined, 'v', 5, 'vv']) {
            const args = Object.fromEntries([['k', k], ['m', m]].filter(([, value]) => value !== undefined));
            if (allowingRule([allowRule], tool, args) === undefined) continue;
            assert.notEqual(blockedCall([blockRule], tool, args), null, `${describeRule(allowRule)} / ${describeRule(blockRule)} ${tool} ${JSON.stringify(args)}`);
          }
        }
      }
    }
  }
});

test('blocksTool, exportTools and the kind: a tool that a bare rule blocks is not exported, and the agent is told', () => {
  assert.equal(blocksTool(['delete_issue'], 'DELETE_ISSUE'), true);
  assert.equal(blocksTool(blockOf([{ tool: 'delete_issue', arguments: { k: '*' } }]), 'delete_issue'), true);
  assert.equal(blocksTool(blockOf([{ tool: 'delete_issue', arguments: { k: 'v' } }]), 'delete_issue'), false);
  assert.equal(blocksTool(undefined, 'x'), false);
  // Only the star blocks every call: a value such as true blocks some calls, so the tool stays in the tool list.
  for (const value of [true, false, 0, '', '\\*', 'regex(.*)']) {
    assert.equal(blocksTool(blockOf([{ tool: 'add', arguments: { k: value } }]), 'add'), false, JSON.stringify(value));
  }
  const forOne = validated({ allow: ['add'], block: [{ tool: 'add', arguments: { k: true } }] });
  const listedAdd = indexTools([{ name: 'add', inputSchema: { type: 'object', properties: { k: { type: 'boolean' } } } }]);
  assert.deepEqual(exportTools(forOne, listedAdd, []).exported.map((item) => item.tool), ['add']);
  assert.deepEqual(mcp.ruleWarnings(forOne), []);
  const target = validated({
    allow: ['get_issue', 'delete_issue', 'add', { tool: 'Delete_Issue', arguments: { k: 'v' } }],
    block: ['delete_issue', { tool: 'add', arguments: { k: 'HR-1' } }, 'missing', { tool: 'get_issue', arguments: { other: 'v' } }],
  });
  const tool = (name) => ({ name, inputSchema: { type: 'object', properties: { k: { type: 'string' } } } });
  const byName = indexTools([tool('get_issue'), tool('delete_issue'), tool('add'), tool('Delete_Issue')]);
  const { exported, notes } = exportTools(target, byName, []);
  assert.deepEqual(exported.map((item) => item.tool), ['get_issue', 'add']);
  assert.deepEqual(notes, ['block[2]: the MCP server does not list the tool "missing"', 'block[3]: the tool "get_issue" declares no argument "other"']);
  // A tool listed in another letter case is listed.
  for (const name of ['GET_ISSUE', 'Get_Issue', 'get_issue']) {
    assert.deepEqual(exportTools(validated({ block: [name] }), byName, []).notes, [], name);
  }
  // The same, for a server that lists the tool in capitals and a rule in small letters.
  const upper = indexTools([tool('GET_ISSUE')]);
  assert.deepEqual(exportTools(validated({ allow: [], block: ['get_issue', 'get_issues'] }), upper, []).notes, ['block[1]: the MCP server does not list the tool "get_issues"']);
  assert.deepEqual(mcp.ruleWarnings(target), [
    'allow[1]: this rule never allows anything: block[0] refuses every call it matches',
    'allow[3]: this rule never allows anything: block[0] refuses every call it matches',
  ]);
  const record = mcp.record({ target, live: { toolNames: exported.map((item) => item.tool) } });
  assert.deepEqual(Object.keys(record).slice(0, 5), ['kind', 'name', 'description', 'allow', 'block']);
  assert.deepEqual(record.block, target.block);
  assert.deepEqual(mcp.agentSection(record).split('\n').slice(2, 5), [
    '- Its allowed tools are in your tool list as `jira__TOOL`: `jira__get_issue`, `jira__add`. Call them as you would call the server itself.',
    '- Allowed tools: get_issue; delete_issue; add; Delete_Issue {"k":"v"}',
    '- Block rules: delete_issue; add {"k":"HR-1"}; missing; get_issue {"other":"v"} (a call that matches one is refused whatever is allowed, and is never sent to a reviewer)',
  ]);
  // A remote target warns the same way.
  const remote = validateInventory({ mcp: [{ name: 'jira', url: 'https://api.example.com/mcp', allow: ['a'], block: ['a', { tool: 'b', arguments: { k: 'regex((a+)+)' } }] }] }).mcp[0];
  assert.deepEqual(mcp.ruleWarnings(remote), [
    'block[1].arguments.k: this pattern can be very slow on some inputs',
    'allow[0]: this rule never allows anything: block[0] refuses every call it matches',
  ]);
});

test('forms a block rule does not see', () => {
  const target = targetOf(['delete_issue', 'remove_issue', 'merge'], [
    { tool: 'delete_issue', arguments: { issue_key: 'SHOP-1' } }, { tool: 'merge', arguments: { branch: 'main' } },
  ]);
  // An argument the server reads in another spelling: the rule names issue_key, the call gives issueKey. The rule
  // counts issue_key as left out, so this call is blocked; a call that gives both is not.
  assert.equal(decide(target, 'delete_issue', { issueKey: 'SHOP-1' }).blocked, true);
  assert.deepEqual(decide(target, 'delete_issue', { issue_key: 'SHOP-2', issueKey: 'SHOP-1' }), { allowed: true, rule: 'delete_issue' });
  // A tool that does the same as the blocked one.
  assert.deepEqual(decide(target, 'remove_issue', { issue_key: 'SHOP-1' }), { allowed: true, rule: 'remove_issue' });
  // A value in another letter case, with spaces around it, or inside a list: the literal does not see it.
  for (const branch of ['MAIN', ' main', ['main'], { name: 'main' }, 'refs/heads/main']) {
    assert.deepEqual(decide(target, 'merge', { branch }), { allowed: true, rule: 'merge' }, JSON.stringify(branch));
  }
  // regex(.*main.*) with both letters sees each of them.
  const wide = targetOf(['merge'], [{ tool: 'merge', arguments: { branch: 'regex(.*[Mm][Aa][Ii][Nn].*)' } }]);
  for (const branch of ['MAIN', ' main', ['main'], { name: 'main' }, 'refs/heads/main']) {
    assert.equal(decide(wide, 'merge', { branch }).blocked, true, JSON.stringify(branch));
  }
  // A block rule knows only the spellings listed in the page; a server may read others as the same value.
  const blocks = (value, given) => blockedCall(blockOf([{ tool: 'x', arguments: { k: value } }]), 'x', { k: given }) !== null;
  const missed = [
    [true, ['yes', 'on', 'y', 't', 'enable', 2, [true]]],
    [false, ['n', 'f', '', 'no', 'off']],
    [5, [[5], '５']],
    [10, ['1_0', '１０']],
    ['5', ['05', ' 5', '5.0']],
    ['true', ['TRUE', 1]],
  ];
  for (const [value, givens] of missed) {
    for (const given of givens) assert.equal(blocks(value, given), false, `${JSON.stringify(value)} ${JSON.stringify(given)}`);
  }
  // The spellings it does know, for the same rules.
  const seen = [[true, ['True', ' true ', 1, '1']], [false, ['False', 0, '0']], [5, ['5', ' 5 ', '5.0', '05']], ['5', [5]], ['true', [true]]];
  for (const [value, givens] of seen) {
    for (const given of givens) assert.equal(blocks(value, given), true, `${JSON.stringify(value)} ${JSON.stringify(given)}`);
  }
  // The regex of the page that takes more spellings of true.
  for (const given of [true, 'true', 'TRUE', 'yes', 'On', 'y', 't', 1, '1']) assert.equal(blocks('regex([Tt][Rr][Uu][Ee]|[Yy][Ee][Ss]|[Oo][Nn]|[Yy]|[Tt]|1)', given), true, JSON.stringify(given));
  for (const given of [false, 'no', 0, 2, 'enable']) assert.equal(blocks('regex([Tt][Rr][Uu][Ee]|[Yy][Ee][Ss]|[Oo][Nn]|[Yy]|[Tt]|1)', given), false, JSON.stringify(given));
  // A tool name with spaces around it, or another character, is refused as a call before the block list.
  assert.equal(decideCall(target, { tool: 'merge ' }).short, 'invalid tool name');
});

// list_targets reads the record that start writes: block after allow, only when the list is not empty.
const root = fs.realpathSync(tempDir('ks-mcp-block-', os.tmpdir()));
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

test('list_targets gives block for an mcp target only when its list is not empty', async () => {
  const recordOf = (name, block) => ({
    ...mcp.record({ target: { ...validated({ block }), name }, live: { toolNames: ['get_issue'] } }), state: 'connecting',
  });
  writeSession(sessionDir, {
    version: 1,
    pid: process.pid,
    startedAt: '2026-12-07T00:00:00.000Z',
    targets: [recordOf('jira', undefined), recordOf('shop', []), recordOf('orders', ['delete_issue', { tool: 'add', arguments: { k: 'v' } }])],
  });
  const listed = JSON.parse((await callTool('list_targets', {}, env)).text).targets;
  assert.deepEqual(Object.keys(listed[0]), ['kind', 'name', 'description', 'state', 'allow', 'tools']);
  assert.deepEqual(Object.keys(listed[1]), ['kind', 'name', 'description', 'state', 'allow', 'tools']);
  assert.deepEqual(Object.keys(listed[2]), ['kind', 'name', 'description', 'state', 'allow', 'block', 'tools']);
  assert.deepEqual(listed[2].block, ['delete_issue', { tool: 'add', arguments: { k: 'v' } }]);
  assert.deepEqual(listed[2].tools, ['orders__get_issue']);
});
