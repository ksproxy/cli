import test from 'node:test';
import assert from 'node:assert/strict';
import { directName, fullName, parseName } from '../src/inventory/all-projects.js';
import { KINDS } from '../src/kinds/index.js';
import { MAX_NAME } from '../src/kinds/mcp/export.js';
import { toolDefinitions } from '../src/server/tools.js';

test('parseName takes PROJECT/TARGET, and default is the default project', () => {
  assert.deepEqual(parseName('shop/web1'), { project: 'shop', target: 'web1' });
  assert.deepEqual(parseName('default/web1'), { project: null, target: 'web1' });
  assert.deepEqual(parseName('a_b-1/orders-db'), { project: 'a_b-1', target: 'orders-db' });
  assert.deepEqual(parseName('shop/default'), { project: 'shop', target: 'default' });
});

test('parseName takes the longest names of both rules, and nothing longer', () => {
  const [project, target] = ['p'.repeat(24), 't'.repeat(31)];
  assert.deepEqual(parseName(`${project}/${target}`), { project, target });
  assert.equal(parseName(`${project}p/${target}`), null);
  assert.equal(parseName(`${project}/${target}t`), null);
});

test('parseName gives null for anything that is not PROJECT/TARGET by both name rules', () => {
  for (const text of [
    'web1', 'a/b/c', '/web1', 'shop/', '/', '', 'shop//web1', '/shop/web1', 'shop/web1/', 'Shop/web1', 'shop/Web1', 'shop/web_1',
    '-shop/web1', '_shop/web1', 'shop/-web1', '../web1', 'shop/..', './web1', 'shop /web1', 'shop/ web1', ' shop/web1',
    'shop/web1\n', 'shop\n/web1', 'shop\\web1', 'shop%2Fweb1', 'shop/web1\u0000', 'shop∕web1',
  ]) {
    assert.equal(parseName(text), null, JSON.stringify(text));
  }
  for (const value of [5, undefined, null, true, {}, ['shop/web1'], { toString: () => 'shop/web1' }, new String('shop/web1')]) {
    assert.equal(parseName(value), null, String(value));
  }
});

test('parseName makes no long list of a long text with many slashes', (t) => {
  const split = t.mock.method(String.prototype, 'split');
  assert.equal(parseName('/'.repeat(100000)), null);
  assert.equal(parseName(`shop/web1${'/x'.repeat(100000)}`), null);
  assert.deepEqual(parseName('shop/web1'), { project: 'shop', target: 'web1' });
  const sizes = split.mock.calls.map((call) => call.result.length);
  assert.ok(sizes.every((size) => size <= 3), `lists of ${sizes} parts`);
});

test('fullName writes the name that parseName reads', () => {
  assert.equal(fullName(null, 'web1'), 'default/web1');
  assert.equal(fullName('shop', 'web1'), 'shop/web1');
  for (const project of [null, 'shop', 'a__b']) {
    assert.deepEqual(parseName(fullName(project, 'web1')), { project, target: 'web1' });
  }
});

test('directName gives PROJECT__TARGET__TOOL, with default for the default project', () => {
  assert.equal(directName('shop', 'jira', 'get_issue'), 'shop__jira__get_issue');
  assert.equal(directName(null, 'jira', 'get_issue'), 'default__jira__get_issue');
  assert.equal(directName('a_b', 'jira', 'get__issue'), 'a_b__jira__get__issue');
});

// The hashes were computed outside the code: sha256 of the JSON text of the project, the target and the tool.
test('directName gives a name of 50 characters as it is, and shortens a longer one to at most 50', () => {
  assert.equal(MAX_NAME, 50);
  const plain = `shop__jira__${'t'.repeat(38)}`;
  assert.equal(plain.length, 50);
  assert.equal(directName('shop', 'jira', 't'.repeat(38)), plain);
  for (const [project, tool, want] of [
    ['shop', 't'.repeat(39), `shop_jira_${'t'.repeat(31)}_289f6f85`],
    [null, 't'.repeat(36), `default_jira_${'t'.repeat(28)}_a2ad4403`],
  ]) {
    const name = directName(project, 'jira', tool);
    assert.equal(`${project ?? 'default'}__jira__${tool}`.length, 51);
    assert.equal(name, want);
    assert.equal(name.length, 50);
    assert.match(name, /^[A-Za-z0-9_-]+$/);
  }
  // Two long names that start with the same 41 characters stay apart.
  assert.notEqual(directName('shop', 'jira', `${'t'.repeat(39)}a`), directName('shop', 'jira', `${'t'.repeat(39)}b`));
});

test('directName always shortens the name of a project that holds __, so it never reads as the name of another project', () => {
  assert.equal(directName('a__b', 'c', 'd'), 'a_b_c_d_8ef441ff');
  assert.equal(directName('a', 'b', 'c__d'), 'a__b__c__d');
  assert.notEqual(directName('a__b', 'c', 'd'), directName('a', 'b', 'c__d'));
  // One _ at the end of a project gives three in the name: a target never starts with _, so no other project gives it.
  assert.equal(directName('a_', 'b', 'c'), 'a___b__c');
  assert.equal(directName('a__b', 'jira', 't'.repeat(60)), `a_b_jira_${'t'.repeat(32)}_fc258a44`);
});

test('directName: a shortened name never holds __ and a plain one always does, so the two are never equal', () => {
  // A tool that a server names after the shortened name of another project keeps a name of its own.
  assert.equal(directName('a', 'b', 'c__d_8ef441ff'), 'a__b__c__d_8ef441ff');
  assert.notEqual(directName('a__b', 'c', 'd'), directName('a', 'b', 'c__d_8ef441ff'));
  assert.notEqual(directName('a__b', 'c', 'd'), directName('a_b', 'c', 'd_8ef441ff'));
  const shortened = [
    [['a__b', 'c', 'd'], 'a_b_c_d_8ef441ff'],
    // A _ at the place of the cut, and one at the end of a short name, are left out before the hash.
    [['shop', 'jira', `${'t'.repeat(30)}_${'u'.repeat(20)}`], `shop_jira_${'t'.repeat(30)}_57c3fa08`],
    [['a__b', 'c', '__d__'], 'a_b_c_d_0c6d1c51'],
    // Nothing but _ in the tool.
    [['shop', 'jira', '_'.repeat(60)], 'shop_jira_ee6f5aac'],
  ];
  for (const [parts, want] of shortened) assert.equal(directName(...parts), want);
  const long = [
    ['shop', 'jira', 't'.repeat(39)], [null, 'jira', 'get__issue__'.repeat(6)], ['a_', 'jira', '_t'.repeat(40)], ['a____b', 'c', 'd'],
    ['a__', 'c', '_'], ['a__b', 'jira', 'get_issue'], ['p'.repeat(24), 't'.repeat(31), 'x'], [`${'p'.repeat(22)}__`, 't'.repeat(31), '__'],
    // A _ at each place from before the cut to after it, alone and in a run.
    ...Array.from({ length: 12 }, (_, i) => ['shop', 'jira', `${'t'.repeat(24 + i)}_${'u'.repeat(30)}`]),
    ...Array.from({ length: 12 }, (_, i) => ['shop', 'jira', `${'t'.repeat(24 + i)}____${'u'.repeat(30)}`]),
  ];
  for (const parts of [...shortened.map(([given]) => given), ...long]) {
    const name = directName(...parts);
    assert.ok(!name.includes('__'), name);
    assert.match(name, /^[A-Za-z0-9_-]+_[0-9a-f]{8}$/);
    assert.ok(name.length <= MAX_NAME, name);
  }
  for (const parts of [['shop', 'jira', 'get_issue'], [null, 'jira', 'x'], ['a_', 'b', 'c'], ['a', 'b', '_']]) {
    assert.ok(directName(...parts).includes('__'), directName(...parts));
  }
});

test('directName never gives the name of a fixed tool', () => {
  const fixed = [...toolDefinitions(null).map((tool) => tool.name), ...KINDS.map((kind) => kind.tool.name)];
  assert.ok(fixed.includes('list_targets') && fixed.includes('mcp_call'));
  // A plain name holds __ and a shortened one ends in _ and 8 hex characters: no fixed tool has either.
  for (const name of fixed) assert.doesNotMatch(name, /__|_[0-9a-f]{8}$/, name);
});

test('directName gives the same name each time, and another one for another project, target or tool', () => {
  const long = 't'.repeat(60);
  assert.equal(directName('shop', 'jira', long), directName('shop', 'jira', long));
  assert.equal(directName('a__b', 'c', 'd'), directName('a__b', 'c', 'd'));
  const names = [
    ['shop', 'jira', long], [null, 'jira', long], ['ops', 'jira', long], ['shop', 'wiki', long], ['shop', 'jira', `${long}t`],
    ['a__b', 'c', 'd'], ['a__b', 'c', 'e'], ['a__b', 'd', 'c'],
    // The same start once each run of _ is one _: the hash keeps them apart.
    ['a___b', 'c', 'd'], ['a__b', 'c', '_d'], ['a__b', 'c', 'd_'],
  ].map((parts) => directName(...parts));
  assert.equal(new Set(names).size, names.length);
});
