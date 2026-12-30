// The "kinds" of an inventory: what is accepted, what is refused with which text, and what the commands do with them.
import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { InventoryError, credentialVariables, loadInventory, sampleInventory, validateInventory } from '../src/inventory/inventory.js';
import { kindsOf } from '../src/kinds/own.js';
import { everyCredential } from '../src/inventory/projects.js';
import { chooseTargets } from '../src/start/start.js';
import { LEAVE_RUNNING } from '../src/cli/portforward-cli.js';
import { main } from '../src/cli/cli.js';
import { startService } from './fixtures/kind-tunnelled.js';
import { forwardWorld } from './portforward-world.js';
import {
  cleanupAll, fakeProcess, makeWorld, ready, registerRun, stopWith, waitFor,
} from './start-helpers.js';
import { NO_LATE_OPENING } from './start-rows.js';
import { tempDir } from './temp.js';

const service = await startService();
after(async () => {
  cleanupAll();
  await service.close();
});

const target = (more = {}) => ({ name: 'shop-eu', allow: ['orders list'], ...more });
const inventoryOf = (kind = {}, targets = [target()], name = 'shop') => ({
  kinds: { [name]: { program: 'shopctl', ...kind } }, targets: { [name]: targets },
});
const refused = (raw, message) => assert.throws(() => validateInventory(raw), (err) => {
  assert.ok(err instanceof InventoryError, String(err));
  assert.equal(err.message, message);
  return true;
}, JSON.stringify(raw));

test('an inventory with a kind of its own loads, with its targets under "targets" or at the top level', () => {
  const kind = {
    label: 'sh', description: 'the shop', program: 'shopctl', args: ['--region', 'eu'], ping: 'status', pingEvery: 60,
  };
  for (const raw of [
    { kinds: { shop: kind }, targets: { ssh: [], shop: [target({ args: ['--json'] })] } },
    { kinds: { shop: kind }, shop: [target({ args: ['--json'] })] },
  ]) {
    const inventory = validateInventory(raw);
    assert.deepEqual(inventory.shop, [{
      kind: 'shop', name: 'shop-eu', program: 'shopctl', args: ['--region', 'eu', '--json'], env: {}, plainEnv: {}, description: '',
      allow: ['orders list'], block: [], ping: 'status', pingEvery: 60,
    }]);
    assert.equal(kindsOf(inventory).at(-1).key, 'shop');
    assert.equal(kindsOf(inventory).at(-1).label, 'sh');
    assert.equal(Object.hasOwn(inventory, 'kinds'), false);
  }
  const bare = validateInventory({ kinds: { shop: { program: 'shopctl' }, dns: { program: 'dig' } } });
  assert.deepEqual([bare.shop, bare.dns], [[], []]);
  assert.deepEqual(kindsOf(bare).slice(-2).map((kind_) => kind_.key), ['shop', 'dns']);
  assert.equal(Object.hasOwn(sampleInventory().targets, 'shop'), false);
  // Two own kinds may have one label.
  assert.doesNotThrow(() => validateInventory({ kinds: { shopeu: { program: 'x' }, shopus: { program: 'x' } } }));
});

test('"kinds" and each of its entries must be objects', () => {
  for (const kinds of [null, [], 'shop', 7]) refused({ kinds }, 'inventory: kinds: must be an object');
  for (const entry of [null, [], 'shopctl']) refused({ kinds: { shop: entry } }, 'inventory: kinds: shop: must be an object');
});

test('a mistake in a definition names the kind, also when it has no target', () => {
  const wrong = (kind, text) => refused({ kinds: { shop: { program: 'shopctl', ...kind } } }, `inventory: kinds: shop: ${text}`);
  refused({ kinds: { shop: {} } }, 'inventory: kinds: shop: program: must be an absolute path, a path that starts with "~/", or a program name of letters, digits and _ . + - that is looked up on PATH');
  wrong({ env: {} }, 'unknown field "env"');
  wrong({ allow: [] }, 'unknown field "allow"');
  wrong({ args: 'x' }, 'args: must be a list of at most 50 strings, each at most 1024 bytes and without control characters');
  wrong({ ping: '' }, 'ping: must be the words of a command: a text of at most 4096 bytes, not empty, without control characters');
  wrong({ pingEvery: 30 }, 'pingEvery: needs "ping"');
  wrong({ description: 7 }, 'description: must be a string');
});

test('a name that ksproxy uses, or of another form, is no name of a kind', () => {
  const name = (one, text) => refused({ kinds: { [one]: { program: 'x' } } }, `inventory: kinds: "${one}" ${text}`);
  for (const one of ['secrets', 'reviewers', 'reviewer', 'portforward', 'portforwards', 'targets', 'kinds', 'constructor', 'fwd']) {
    name(one, 'is a word that ksproxy uses itself; choose another name');
  }
  for (const one of ['ssh', 'kubernetes', 'kube', 'local', 'loc', 'http', 'command', 'cmd', 'es', 'mq', 'rds', 'pg', 'my', 'sqlt', 'mongo', 'mgo', 'kfk', 'mcp']) {
    name(one, 'is a kind of ksproxy itself; choose another name');
  }
  for (const one of ['a', 'a2345678901234567', 'Shop', '2shop', 'my-shop', '__proto__']) {
    refused(JSON.parse(`{"kinds":{"${one}":{"program":"x"}}}`), `inventory: kinds: "${one}": name: must be 2 to 16 lower-case letters and digits, starting with a letter`);
  }
  for (const one of ['ab', 'a234567890123456']) assert.doesNotThrow(() => validateInventory({ kinds: { [one]: { program: 'x' } } }));
});

test('a label of ksproxy is refused, written or by default', () => {
  const taken = (name, kind, label) => refused(
    { kinds: { [name]: { program: 'x', ...kind } } },
    `inventory: kinds: "${name}": label: "${label}" is the label of a kind of ksproxy itself; write another "label"`,
  );
  taken('httpie', {}, 'http');
  taken('kubectl', {}, 'kube');
  taken('shop', { label: 'cmd' }, 'cmd');
  taken('shop', { label: 'fwd' }, 'fwd');
  assert.doesNotThrow(() => validateInventory({ kinds: { httpie: { program: 'x', label: 'hpie' } } }));
  for (const label of ['', 'shops', 'A', '1a', 7]) {
    refused({ kinds: { shop: { program: 'x', label } } }, 'inventory: kinds: "shop": label: must be 1 to 4 lower-case letters, digits and "-", starting with a letter');
  }
});

test('"kinds" in "targets", a list without its kind, a kind at both places and a name used twice are refused', () => {
  refused({ targets: { kinds: {} } }, 'inventory: "kinds" is in "targets", but it is a field of the whole file; move it to the top level');
  refused({ targets: { shop: [] } }, 'inventory: targets: unknown field "shop"');
  refused({ shop: [] }, 'inventory: unknown field "shop"');
  refused(
    { kinds: { shop: { program: 'x' } }, targets: {}, shop: [] },
    'inventory: "shop" is at the top level, but this file has "targets"; move it into "targets"',
  );
  refused({ kinds: { shop: { program: 'x' } }, targets: { shop: 'x' } }, 'inventory: targets: shop: must be an array');
  refused(
    { kinds: { shop: { program: 'x' } }, targets: { ssh: [{ name: 'shop-eu', host: 'web1.example.com' }], shop: [target()] } },
    'shop "shop-eu": name: duplicate name: "ssh" already has a target of this name',
  );
});

test('a key written twice in "kinds" is refused', () => {
  const file = path.join(tempDir('ks-own-'), 'inventory.json');
  fs.writeFileSync(file, '{"kinds":{"shop":{"program":"a"},\n"shop":{"program":"b"}}}', { mode: 0o600 });
  assert.throws(() => loadInventory(file), { message: `inventory "${file}": "shop" is written twice in "kinds", again at line 2, column 1; put both into one` });
});

test('a target of an own kind takes no tunnel and no portforward', () => {
  refused(inventoryOf({}, [target({ tunnel: { host: 'web1' } })]), 'shop "shop-eu": this kind cannot use a tunnel');
  refused(inventoryOf({}, [target({ portforward: 'x' })]), 'shop "shop-eu": this kind cannot use a portforward');
});

test('every source of env works on an own kind, and its variables are those of the credentials', () => {
  const env = {
    A_TOKEN: { from: 'secret', key: 'SHOP_A_TOKEN' },
    B_TOKEN: { from: 'env', key: 'SHOP_B_TOKEN' },
    C_TOKEN: { from: 'file', key: '/tmp/shop-token' },
    D_TOKEN: { from: 'bash', args: 'echo x' },
    E_TOKEN: { fromEnv: 'SHOP_E_TOKEN' },
  };
  const inventory = validateInventory(inventoryOf({}, [target({ env })]));
  assert.equal(inventory.shop[0].env.E_TOKEN, 'SHOP_E_TOKEN');
  assert.deepEqual(credentialVariables(inventory).sort(), ['SHOP_A_TOKEN', 'SHOP_B_TOKEN', 'SHOP_E_TOKEN']);

  const base = tempDir('ks-own-');
  const config = path.join(base, 'cfg');
  fs.mkdirSync(path.join(config, 'projects'), { recursive: true, mode: 0o700 });
  fs.writeFileSync(path.join(config, 'projects', 'other.json'), JSON.stringify(inventoryOf({}, [target({ env })])), { mode: 0o600 });
  const names = everyCredential({ KSPROXY_CONFIG_DIR: config, KSPROXY_STATE_DIR: path.join(base, 'st') });
  for (const name of ['SHOP_A_TOKEN', 'SHOP_B_TOKEN', 'SHOP_E_TOKEN']) assert.ok(names.includes(name), name);
});

const SECRET_VAR = 'OWN_INVENTORY_TEST_TOKEN';
const SHOP = {
  kinds: { shop: { program: 'shopctl', label: 'sh', ping: 'status' } },
  targets: {
    ssh: [{ name: 'web1', host: 'web1.example.com', allow: ['uptime'] }],
    shop: [{ name: 'shop-eu', description: 'europe', env: { SHOP_TOKEN: { fromEnv: SECRET_VAR } }, allow: ['orders list'] }],
  },
};

function writeInventory(world, raw, file = 'inventory.json') {
  fs.writeFileSync(path.join(world.env.KSPROXY_CONFIG_DIR, file), JSON.stringify(raw), { mode: 0o600 });
}

async function shopWorld(raw = SHOP) {
  const world = await makeWorld();
  const bin = path.join(path.dirname(world.env.KSPROXY_CONFIG_DIR), 'bin');
  fs.mkdirSync(bin);
  fs.writeFileSync(path.join(bin, 'shopctl'), '#!/bin/sh\nexit 0\n', { mode: 0o755 });
  world.env.PATH = `${bin}:${world.env.PATH}`;
  world.env[SECRET_VAR] = 'a-value-long-enough';
  writeInventory(world, raw);
  return world;
}

async function run(world, argv, host = {}) {
  const proc = fakeProcess();
  const code = await main(argv, world.env, { ...host, process: proc });
  return { code, out: proc.stdout.text, err: proc.stderr.text };
}

test('the picker shows a group for an own kind, --all takes it, and there is no flag for it', async () => {
  const inventory = validateInventory(SHOP);
  const asked = [];
  const pick = async ({ title, items }) => {
    asked.push({ title, items: items.map((item) => `${item.label} ${item.hint}`) });
    return title === 'Which kinds of target?' ? [1] : [0];
  };
  const picked = await chooseTargets(inventory, { all: false }, { stdin: { isTTY: true } }, pick);
  assert.deepEqual(asked, [
    { title: 'Which kinds of target?', items: ['ssh 1 server', 'shop 1 shop target'] },
    { title: 'Which shop targets?', items: ['shop-eu europe'] },
  ]);
  assert.deepEqual(picked.selection.shop.map((t) => t.name), ['shop-eu']);
  assert.deepEqual(picked.selection.ssh, []);
  const all = await chooseTargets(inventory, { all: true }, {}, null);
  assert.deepEqual(all.selection.shop.map((t) => t.name), ['shop-eu']);
  const world = await shopWorld();
  const flag = await run(world, ['start', '--shop', 'shop-eu']);
  assert.equal(flag.code, 2);
});

test('check, list, validate and doctor work with the own kind of the inventory', async () => {
  const world = await shopWorld();
  assert.deepEqual(await run(world, ['check', 'shop', 'shop-eu', 'orders', 'list']), { code: 0, out: 'ALLOWED by rule: orders list\n', err: '' });
  const denied = await run(world, ['check', 'shop', 'shop-eu', 'orders', 'delete']);
  assert.equal(denied.code, 1);
  assert.match(denied.out, /^DENIED: not on the allowlist/);
  const unknownTarget = await run(world, ['check', 'shop', 'nope', 'x']);
  assert.equal(unknownTarget.err, 'unknown shop target "nope"; known shop targets: shop-eu\n');
  const unknownKind = await run(world, ['check', 'shopp', 'shop-eu', 'x']);
  assert.equal(unknownKind.code, 2);
  assert.match(unknownKind.err, /^usage: ksproxy check /);

  const listed = await run(world, ['list', 'shop']);
  assert.equal(listed.code, 0);
  assert.equal(listed.out, 'project default\n  shop\n    shop-eu\n');
  assert.match((await run(world, ['list'])).out, /\n {2}ssh\n {4}web1\n {2}shop\n {4}shop-eu\n$/);
  const nothing = await run(world, ['list', 'shopp']);
  assert.equal(nothing.code, 2);
  assert.match(nothing.err, /^unknown kind: "shopp"\n/);

  const doctor = await run(world, ['doctor', 'shop-eu']);
  assert.equal(doctor.code, 0, doctor.out + doctor.err);
  assert.match(doctor.out, /shop-eu +OK +the ping passed/);

  delete world.env[SECRET_VAR];
  const validated = await run(world, ['validate']);
  assert.equal(validated.code, 1);
  assert.match(validated.out, new RegExp(`shop-eu .*${SECRET_VAR}`));
});

test('list of an own kind leaves out a project without it, and says when a project has none of its targets', async () => {
  const world = await shopWorld();
  fs.mkdirSync(path.join(world.env.KSPROXY_CONFIG_DIR, 'projects'), { mode: 0o700 });
  writeInventory(world, { targets: { ssh: [] } }, 'projects/plain.json');
  assert.equal((await run(world, ['list', 'shop'])).out, 'project default\n  shop\n    shop-eu\n');
  writeInventory(world, { kinds: { dns: { program: 'dig' } } });
  const empty = await run(world, ['list', 'dns']);
  assert.deepEqual([empty.code, empty.out], [0, 'no dns targets\n']);
  // A file that does not load: its error, not the usage, also for a word that no other file has.
  writeInventory(world, { kinds: 'x' }, 'projects/plain.json');
  const broken = await run(world, ['list', 'shopp']);
  assert.equal(broken.code, 1);
  assert.equal(broken.err, 'project plain: inventory: kinds: must be an object\n');
});

test('check with no inventory file, or one that does not load, keeps to the usage or says why', async () => {
  const world = await shopWorld({ kinds: 'x' });
  const broken = await run(world, ['check', 'shop', 'shop-eu', 'x']);
  assert.deepEqual([broken.code, broken.err], [2, 'inventory: kinds: must be an object\n']);
  fs.rmSync(path.join(world.env.KSPROXY_CONFIG_DIR, 'inventory.json'));
  assert.match((await run(world, ['check', 'shop', 'shop-eu', 'x'])).err, /^usage: ksproxy check /);
  assert.match((await run(world, ['list', 'shop'])).err, /^unknown kind: "shop"\n/);
});

test('start of another target runs in a project with own kinds, and portforward opens its ports there', async () => {
  const w = await forwardWorld(service.port);
  const raw = JSON.parse(fs.readFileSync(w.file, 'utf8'));
  fs.writeFileSync(w.file, JSON.stringify({ ...raw, kinds: { shop: { program: 'shopctl' } }, shop: [target()] }));
  const start = fakeProcess();
  const started = { proc: start, done: main(['start', '--ssh', 'web1'], w.env, { process: start, limits: NO_LATE_OPENING }) };
  registerRun(started);
  await ready(started);
  assert.equal(await stopWith(started), 0);

  const proc = fakeProcess({ stdin: { isTTY: true } });
  const forwarded = { proc, done: main(['portforward', '--all'], w.env, { process: proc }) };
  registerRun(forwarded);
  await waitFor(() => proc.stdout.text.includes(LEAVE_RUNNING), 20000, 'the ports to be open');
  assert.equal(await stopWith(forwarded), 0);
});
