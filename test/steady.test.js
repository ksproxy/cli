import test from 'node:test';
import assert from 'node:assert/strict';
import { TOO_SLOW_SHORT } from '../src/rules/allowlist.js';
import { blockRefusal } from '../src/rules/block.js';
import { blockedCall } from '../src/kinds/mcp/rules.js';
import { steady, tooSlow } from './steady.js';

// steady decides again while the answer is that a regex rule was too slow, at most five times in all, and gives the
// last answer: a slow answer that stays is given back as it is, so the test that expects another answer fails.

const SLOW = { allowed: false, reason: 'not on the allowlist for this target. Allowed: x', short: TOO_SLOW_SHORT };
const SLOW_RULE = 'regex(get .*.*.*.*.*.*.*.*.*.*.*.*x)';
const SLOW_ARGS = ['get', 'a'.repeat(995)];

function answers(...list) {
  let asked = 0;
  return {
    next: () => {
      const answer = list[Math.min(asked, list.length - 1)];
      asked += 1;
      return answer;
    },
    asked: () => asked,
  };
}

test('tooSlow knows the answers of a slow regex rule, in an allow rule and in a block rule', () => {
  assert.equal(tooSlow(SLOW), true);
  assert.equal(tooSlow(blockRefusal(SLOW_ARGS, [SLOW_RULE])), true);
  assert.equal(tooSlow(blockedCall([{ tool: 'get', arguments: { q: SLOW_RULE } }], 'get', { q: SLOW_ARGS.join(' ') })), true);
  for (const other of [null, undefined, 'x', { allowed: true, rule: 'x' }, { allowed: false, short: 'blocked', blocked: true, reason: 'refused for this target by the rule block[0]: x' }]) {
    assert.equal(tooSlow(other), false, JSON.stringify(other));
  }
  // A text that says so, in a refusal that is no block, is not taken.
  assert.equal(tooSlow({ allowed: false, short: 'x', reason: 'timed out after 100 milliseconds on this command, so it counts as matching' }), false);
});

test('steady asks again while the answer is too slow, and gives the first other answer', () => {
  const done = { allowed: false, short: 'server object' };
  const once = answers(done);
  assert.equal(steady(once.next), done);
  assert.equal(once.asked(), 1);
  const late = answers(SLOW, SLOW, done);
  assert.equal(steady(late.next), done);
  assert.equal(late.asked(), 3);
});

test('steady stops after five answers and gives the slow one back', () => {
  const stays = answers(SLOW);
  assert.equal(steady(stays.next), SLOW);
  assert.equal(stays.asked(), 5);
});
