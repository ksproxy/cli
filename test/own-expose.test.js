// The list of ksproxy expose with the own kinds of a project (src/kinds/own.js). A word that could be the name of one is
// read before any file is, so the project says whether it is a kind, once its inventory is loaded.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { countText, exposedOf, exposeProblem, parseExpose, unknownKind } from '../src/server/expose.js';
import { exposeCommand } from '../src/cli/expose-cli.js';
import { KINDS } from '../src/kinds/index.js';
import { keepKinds, ownKind } from '../src/kinds/own.js';
import { tempDir } from './temp.js';

const entriesOf = (...words) => parseExpose(words).entries;

const inventory = () => {
  const made = Object.fromEntries(KINDS.map(({ key }) => [key, []]));
  made.shop = [{ name: 'shop-eu' }];
  made.command = [{ name: 'report' }];
  keepKinds(made, [ownKind({ name: 'shop', program: 'shopctl' })]);
  return made;
};
const inventories = () => new Map([[null, inventory()]]);

test('a word that could be the name of an own kind is kept until the project is loaded', () => {
  assert.deepEqual(entriesOf('default/shop/shop-eu'), [{
    text: 'default/shop/shop-eu', project: null, kind: 'shop', name: 'shop-eu',
  }]);
  assert.deepEqual(parseExpose(['default/targets']), { error: 'default/targets: targets is no kind of target' });
});

test('an own kind and its targets are exposed as any other, and command does not hold them', () => {
  const given = (...words) => {
    const only = exposedOf(entriesOf(...words), null);
    return countText(only, inventory());
  };
  for (const word of ['default/shop', 'default/shop/shop-eu']) {
    assert.equal(exposeProblem(entriesOf(word), inventories()), null);
    assert.equal(given(word), '1 of 2 targets: shop/shop-eu');
  }
  assert.equal(given('default/command'), '1 of 2 targets: command/report');
  assert.equal(given('default'), 'all 2 targets');
});

test('a word that is no kind of the project is named once the project is loaded', () => {
  const problem = 'default/dns: dns is no kind of target';
  assert.equal(exposeProblem(entriesOf('default/dns'), inventories()), problem);
  assert.equal(unknownKind(entriesOf('default', 'default/dns'), inventories()), problem);
  assert.equal(unknownKind(entriesOf('default', 'default/shop', 'nope/dns'), inventories()), null);
  assert.equal(exposeProblem(entriesOf('default/shop/x'), inventories()), 'default/shop/x: the project default has no shop target x');
});

test('expose gives such a word to the usage, and without one says it and gives 2', async () => {
  const base = fs.realpathSync(tempDir('ks-ox-'));
  const env = { HOME: base, [['KSPROXY', 'STATE', 'DIR'].join('_')]: path.join(base, 'st'), [['KSPROXY', 'CONFIG', 'DIR'].join('_')]: path.join(base, 'cfg') };
  fs.mkdirSync(path.join(base, 'cfg'), { mode: 0o700 });
  fs.writeFileSync(path.join(base, 'cfg', 'inventory.json'), '{}', { mode: 0o600 });
  const said = [];
  const run = (host) => exposeCommand({ entries: entriesOf('default/dns') }, { listen: ['127.0.0.1:1'], tls: null }, env, {
    process: { stdout: { write: () => {} }, stderr: { write: (text) => said.push(text) } }, ...host,
  });
  const given = [];
  assert.equal(await run({ usage: (message) => { given.push(message); return 7; } }), 7);
  assert.deepEqual(given, ['default/dns: dns is no kind of target']);
  assert.equal(await run({}), 2);
  assert.deepEqual(said, ['default/dns: dns is no kind of target\n']);
});
