import { test } from 'node:test';
import assert from 'node:assert/strict';
import { countRules } from '../src/rules/allowlist.js';
import { KINDS, countOf, kindByKey } from '../src/kinds/index.js';
import './guard.js';

test('countRules: everything allowed, no rules, one rule, several rules', () => {
  assert.equal(countRules('any'), 'everything allowed');
  assert.equal(countRules([]), 'no rules');
  assert.equal(countRules(['uptime']), '1 rule');
  assert.equal(countRules(['uptime', 'df -h', 'regex(^ls( -l)?$)']), '3 rules');
  // An MCP rule can be an object; each counts as one rule.
  assert.equal(countRules(['get_issue', { tool: 'search', arguments: { project: 'SHOP' } }]), '2 rules');
});

test('countOf: every kind without a count of its own counts the rules of its target', () => {
  for (const kind of KINDS.filter((k) => k.count === undefined)) {
    assert.equal(countOf(kind, { name: 't', allow: ['a', 'b'] }, {}), '2 rules', kind.key);
    assert.equal(countOf(kind, { name: 't', allow: [] }, {}), 'no rules', kind.key);
  }
  for (const key of ['ssh', 'redis', 'kubernetes', 'http', 'elasticsearch', 'rabbitmq']) {
    assert.equal(countOf(kindByKey(key), { name: 't', allow: 'any' }, {}), 'everything allowed', key);
  }
});

test('countOf: a local target counts its programs after its rules', () => {
  const local = kindByKey('local');
  assert.equal(countOf(local, { name: 't', allow: ['git status', 'git log ...'] }, {}), '2 rules');
  assert.equal(countOf(local, { name: 't', allow: ['git status', 'git log ...'], programs: ['jq', 'wc', 'sort'] }, {}), '2 rules, 3 programs');
  assert.equal(countOf(local, { name: 't', allow: [], programs: ['jq'] }, {}), 'no rules, 1 program');
});

test('countOf: an MCP target counts the tools it exports of the tools its server listed', () => {
  const mcp = kindByKey('mcp');
  const opened = (exported, listed) => ({
    kind: 'mcp', target: { name: 'jira' }, live: {
      exported: Array.from({ length: exported }, (_, i) => ({ tool: `t${i}`, definition: { name: `t${i}` } })), listedCount: listed,
    },
  });
  const t = { name: 'jira', allow: ['a'] };
  assert.equal(countOf(mcp, t, opened(10, 63)), '10 of 63 tools');
  assert.equal(countOf(mcp, t, opened(1, 1)), '1 of 1 tool');
  assert.equal(countOf(mcp, t, opened(0, 1)), '0 of 1 tool');
  assert.equal(countOf(mcp, t, opened(0, 0)), '0 of 0 tools');
});

test('countOf: a count of its own that throws or gives no text falls back to the rules', () => {
  const kind = { key: 'x', count: () => { throw new Error('no'); } };
  assert.equal(countOf(kind, { allow: ['a'] }, {}), '1 rule');
  assert.equal(countOf({ key: 'x', count: () => '' }, { allow: [] }, {}), 'no rules');
  assert.equal(countOf({ key: 'x', count: () => 7 }, { allow: 'any' }, {}), 'everything allowed');
  assert.equal(countOf({ key: 'x', count: () => '2 of 3 things' }, { allow: [] }, {}), '2 of 3 things');
});
