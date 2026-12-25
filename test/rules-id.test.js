// The version id of the rules of a target and the place of the rule that decided a call (src/rules/rules-id.js): fixed
// vectors, so that ksproxy mcp, start and the readers that hash the same lists always get the same id.
import test from 'node:test';
import assert from 'node:assert/strict';
import {
  ID_RE, blockList, canonicalJson, ruleAtOf, ruleAtPlace, rulesId, targetRulesId,
} from '../src/rules/rules-id.js';

test('canonicalJson: keys sorted at every depth, nothing cut, a value with no JSON text written null', () => {
  assert.equal(canonicalJson({ b: 1, a: { d: [true, null], c: 'x' } }), '{"a":{"c":"x","d":[true,null]},"b":1}');
  assert.equal(canonicalJson([undefined, () => 1]), '[null,null]');
  assert.equal(canonicalJson(undefined), 'null');
  const long = 'x'.repeat(5000);
  assert.equal(canonicalJson([long]), `["${long}"]`);
});

test('rulesId: fixed vectors, the first 16 hex of the sha256 of [kind, allow, block]', () => {
  // printf '%s' '["ssh",["uptime","ls *"],[]]' | sha256sum
  assert.equal(rulesId('ssh', ['uptime', 'ls *'], []), '2e6b9305782fadf2');
  // printf '%s' '["ssh","any",[]]' | sha256sum
  assert.equal(rulesId('ssh', 'any', undefined), '92a04917fb8afd96');
  const mcp = ['get_issue', { tool: 'add_comment', arguments: { issue_key: 'regex(SHOP-[0-9]+)', body: '*' } }];
  assert.equal(rulesId('mcp', mcp, []), '3d012477f0b13c19');
  // The order of the keys of a rule object does not count; the order of the rules does.
  assert.equal(rulesId('mcp', ['get_issue', { arguments: { body: '*', issue_key: 'regex(SHOP-[0-9]+)' }, tool: 'add_comment' }], []), '3d012477f0b13c19');
  assert.notEqual(rulesId('ssh', ['ls *', 'uptime'], []), '2e6b9305782fadf2');
  // A block that is left out is an empty one; a block rule, the kind and allow each change the id.
  assert.equal(rulesId('ssh', ['uptime', 'ls *']), rulesId('ssh', ['uptime', 'ls *'], []));
  assert.notEqual(rulesId('ssh', ['uptime', 'ls *'], ['rm *']), '2e6b9305782fadf2');
  assert.notEqual(rulesId('local', ['uptime', 'ls *'], []), '2e6b9305782fadf2');
  assert.match(rulesId('http', ['GET /x'], []), ID_RE);
  assert.deepEqual(blockList(null), []);
  assert.deepEqual(blockList(['a']), ['a']);
});

test('targetRulesId: the id of the lists of a target object, worked out once for the object', () => {
  const target = { allow: ['uptime', 'ls *'] };
  assert.equal(targetRulesId('ssh', target), '2e6b9305782fadf2');
  target.allow = ['other'];
  assert.equal(targetRulesId('ssh', target), '2e6b9305782fadf2', 'kept by the object');
  assert.equal(targetRulesId('ssh', { allow: ['other'] }), rulesId('ssh', ['other'], []));
});

test('ruleAtOf: each form from the trace of a marked decision', () => {
  const traced = (by, at = null, allowed = false) => ({ allowed, trace: { by, at, marks: [] } });
  assert.equal(ruleAtOf(traced('allow', 3, true)), 'allow[3]');
  assert.equal(ruleAtOf(traced('block', 0)), 'block[0]');
  assert.equal(ruleAtOf(traced('check', 2)), 'check allow[2]');
  assert.equal(ruleAtOf(traced('check')), 'check');
  for (const by of ['any', 'programs', 'none', 'reader']) assert.equal(ruleAtOf(traced(by)), by);
  // A trace that fits no form gives null: an unknown by, or allow or block without an index.
  assert.equal(ruleAtOf(traced('other')), null);
  assert.equal(ruleAtOf(traced('allow', null, true)), null);
  assert.equal(ruleAtOf(traced('block', -1)), null);
  assert.equal(ruleAtOf(traced('allow', 1.5, true)), null);
});

test('ruleAtOf: a decision without a trace, by its rule in allow, any, or check for a refusal', () => {
  assert.equal(ruleAtOf({ allowed: true, rule: 'b' }, ['a', 'b']), 'allow[1]');
  assert.equal(ruleAtOf({ allowed: true, rule: 'any' }, 'any'), 'any');
  assert.equal(ruleAtOf({ allowed: true, rule: 'c' }, ['a', 'b']), null);
  assert.equal(ruleAtOf({ allowed: true, rule: 'c' }, 'any'), null);
  assert.equal(ruleAtOf({ allowed: false, reason: 'x', short: 'y' }, ['a']), 'check');
  assert.equal(ruleAtOf({ allowed: true, rule: 'a', trace: null }, ['a']), 'allow[0]');
});

test('ruleAtPlace: the list and index a ruleAt names, null for every other form', () => {
  assert.deepEqual(ruleAtPlace('allow[3]'), { list: 'allow', index: 3 });
  assert.deepEqual(ruleAtPlace('block[12]'), { list: 'block', index: 12 });
  assert.deepEqual(ruleAtPlace('check allow[0]'), { list: 'allow', index: 0 });
  for (const other of ['check block[1]', 'allow[]', 'allow[-1]', 'allow[1234567]', ' allow[1]', 'any', 'check', 'review', 7, null, undefined]) {
    assert.equal(ruleAtPlace(other), null, String(other));
  }
});
