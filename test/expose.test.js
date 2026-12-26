import test from 'node:test';
import assert from 'node:assert/strict';
import { countText, exposedOf, exposeProblem, parseExpose } from '../src/server/expose.js';

const entry = (text, project, kind = null, name = null) => ({
  text, project, kind, name,
});
const entriesOf = (...words) => parseExpose(words).entries;

const INVENTORY = {
  ssh: [{ name: 'dev' }, { name: 'web1' }],
  local: [{ name: 'work' }],
  kubernetes: [{ name: 'lab' }],
  postgres: [{ name: 'db1' }],
  mcp: [{ name: 'notes' }],
};

test('parseExpose reads a project, a kind of a project and one target', () => {
  assert.deepEqual(entriesOf('default/local,default/ssh/dev,staging'), [
    entry('default/local', null, 'local'),
    entry('default/ssh/dev', null, 'ssh', 'dev'),
    entry('staging', 'staging'),
  ]);
  assert.deepEqual(entriesOf('staging/*', 'default/local/*', 'default'), [
    entry('staging/*', 'staging'),
    entry('default/local/*', null, 'local'),
    entry('default', null),
  ]);
});

test('parseExpose takes a kind by its key or by its flag of start', () => {
  assert.deepEqual(entriesOf('default/pg/db1,a/kube,b/postgres,c/kubernetes/lab,d/sqlite,e/mcp/notes'), [
    entry('default/pg/db1', null, 'postgres', 'db1'),
    entry('a/kube', 'a', 'kubernetes'),
    entry('b/postgres', 'b', 'postgres'),
    entry('c/kubernetes/lab', 'c', 'kubernetes', 'lab'),
    entry('d/sqlite', 'd', 'sqlite'),
    entry('e/mcp/notes', 'e', 'mcp', 'notes'),
  ]);
});

test('parseExpose counts an entry given twice once, however it is written', () => {
  assert.deepEqual(entriesOf('a,a/*', 'a', 'default/pg,default/postgres/*'), [
    entry('a', 'a'),
    entry('default/pg', null, 'postgres'),
  ]);
});

test('parseExpose names a word that is no kind of target', () => {
  assert.deepEqual(parseExpose(['default/s/dev']), { error: 'default/s/dev: s is no kind of target' });
});

test('parseExpose refuses every other form', () => {
  const form = 'write PROJECT, PROJECT/KIND or PROJECT/KIND/NAME';
  for (const text of [
    '*', '*/ssh', 'a/*/dev', 'a/ssh/*/x', 'a/*/*', 'a/ssh/de*', 'a/ss*', 'st*', 'a/', '/ssh', 'a//dev', 'a/ssh/', 'a/ssh/dev/x', 'a/ssh/dev/*', 'e/mcp/notes/*', 'a/ssh/*/*',
    'e/mcp/notes/tool', 'A', 'a/ssh/Dev', 'a b',
  ]) {
    assert.deepEqual(parseExpose([text]), { error: `${text}: ${form}` }, text);
  }
  assert.deepEqual(parseExpose(['a,']), { error: `"": ${form}` });
  assert.deepEqual(parseExpose(['a', '']), { error: `"": ${form}` });
  assert.deepEqual(parseExpose([]), { error: `nothing is named: ${form}` });
});

const inventories = new Map([[null, INVENTORY], ['staging', { ssh: [{ name: 'web1' }] }], ['empty', {}]]);

test('exposeProblem is null when every entry matches a target', () => {
  assert.equal(exposeProblem(entriesOf('default,staging/*,default/local,default/ssh/dev,default/mcp/notes'), inventories), null);
});

test('exposeProblem names the first entry that matches nothing', () => {
  const problem = (word) => exposeProblem(entriesOf(word), inventories);
  assert.equal(problem('default/ssh/dve'), 'default/ssh/dve: the project default has no ssh target dve');
  assert.equal(problem('prod'), 'prod: there is no project prod');
  assert.equal(problem('prod/ssh/dev'), 'prod/ssh/dev: there is no project prod');
  assert.equal(problem('staging/local'), 'staging/local: the project staging has no local target');
  assert.equal(problem('empty'), 'empty: the project empty has no target');
  assert.equal(problem('staging,default/redis,prod'), 'default/redis: the project default has no redis target');
  assert.equal(exposeProblem(entriesOf('default'), new Map()), 'default: there is no project default');
});

test('exposedOf is null for a project of which nothing is named', () => {
  assert.equal(exposedOf(entriesOf('staging'), null), null);
  assert.equal(exposedOf(entriesOf('default/local'), 'staging'), null);
});

test('exposedOf says for each target of a project whether it is named', () => {
  const only = exposedOf(entriesOf('default/local,default/ssh/dev,staging'), null);
  assert.equal(only('local', 'work'), true);
  assert.equal(only('local', 'other'), true);
  assert.equal(only('ssh', 'dev'), true);
  assert.equal(only('ssh', 'web1'), false);
  assert.equal(only('kubernetes', 'dev'), false);
  const whole = exposedOf(entriesOf('default/local,staging'), 'staging');
  assert.equal(whole('ssh', 'web1'), true);
});

test('exposedOf with entries null, for --all-projects --all, gives everything', () => {
  assert.equal(exposedOf(null, null)('ssh', 'web1'), true);
  assert.equal(exposedOf(null, 'staging')('mcp', 'notes'), true);
});

test('countText counts the exposed targets of an inventory and names them', () => {
  assert.equal(countText(exposedOf(entriesOf('default/ssh/dev,default/local'), null), INVENTORY), '2 of 6 targets: local/work, ssh/dev');
  assert.equal(countText(exposedOf(entriesOf('default'), null), INVENTORY), 'all 6 targets');
  assert.equal(countText(exposedOf(null, null), { ssh: [{ name: 'dev' }] }), 'all 1 target');
  assert.equal(countText(() => false, INVENTORY), '0 of 6 targets');
});
