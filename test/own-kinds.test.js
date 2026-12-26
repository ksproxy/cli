import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import commandKind from '../src/kinds/command/index.js';
import {
  KINDS, cliName, flaggedKinds, kindByCliName, kindByKey, kindByTool,
} from '../src/kinds/index.js';
import {
  OWN_LABEL, OWN_NAME, baseOf, keepKinds, kindsOf, kindsOfSession, ownKind, ownNameOfTool, rawKinds, sessionKinds,
} from '../src/kinds/own.js';
import { InventoryError } from '../src/inventory/inventory.js';
import { checkKind } from './kind-contract.js';
import { tempDir } from './temp.js';

const definition = (more = {}) => ({
  name: 'shop', program: 'shopctl', args: ['--region', 'eu'], ...more,
});
const shop = ownKind(definition());
const entry = (more = {}) => ({ name: 'shop-eu', allow: ['orders list', 'orders show *', 'regex(.*)'], ...more });
const validate = (kind, one) => kind.validate(one, `${kind.key} "${one.name}"`, { reviewers: {}, seenPorts: new Set() });
const refusal = (message) => (err) => {
  assert.ok(err instanceof InventoryError);
  assert.equal(err.message, message);
  return true;
};

test('an own kind takes its names from the definition and has no flag', () => {
  assert.equal(shop.key, 'shop');
  assert.equal(shop.word, 'shop');
  assert.equal(shop.label, 'shop');
  assert.equal(shop.noun, 'shop target');
  assert.equal(shop.countNoun, 'shop target(s)');
  assert.equal(shop.base, 'command');
  assert.equal(Object.hasOwn(shop, 'flag'), false);
  assert.equal(cliName(shop), 'shop');
  assert.equal(shop.brokered, true);
  assert.deepEqual(shop.sample, []);
  assert.equal(shop.reapStale, undefined);
  assert.equal(ownKind(definition({ name: 'warehouse' })).label, 'ware');
  assert.equal(ownKind(definition({ name: 'warehouse', label: 'wh' })).label, 'wh');
});

test('the command kind stays what it was: its names, its tool and no base', () => {
  assert.equal(commandKind.key, 'command');
  assert.equal(commandKind.flag, 'command');
  assert.equal(commandKind.label, 'cmd');
  assert.equal(commandKind.base, undefined);
  assert.equal(commandKind.tool.name, 'command_exec');
  assert.equal(typeof commandKind.reapStale, 'function');
  assert.equal(commandKind.sample.length, 1);
});

test('the tool of an own kind is NAME_exec, with the arguments of command_exec', () => {
  assert.equal(shop.tool.name, 'shop_exec');
  assert.equal(shop.tool.definition.name, 'shop_exec');
  assert.equal(shop.tool.nameKey, 'target');
  assert.equal(shop.tool.detailKey, 'command');
  assert.equal(shop.tool.detailIsArray, false);
  assert.deepEqual(shop.tool.definition.inputSchema, commandKind.tool.definition.inputSchema);
});

test('the text of the tool is the text of the owner, else that of command_exec', () => {
  assert.equal(shop.tool.definition.description, commandKind.tool.definition.description);
  assert.equal(shop.toolBullet, `- \`shop_exec { target, command, timeout_seconds? }\` - ${commandKind.tool.definition.description}`);
  const text = 'Read the orders of the shop.\nNo writes.';
  const said = ownKind(definition({ description: text }));
  assert.equal(said.tool.definition.description, text);
  assert.equal(said.toolBullet, '- `shop_exec { target, command, timeout_seconds? }` - Read the orders of the shop. No writes.');
  assert.equal(commandKind.toolBullet, '- `command_exec { target, command, timeout_seconds? }` - run one allowlisted command of a command target.');
});

test('an own kind meets the contract of a kind beside those of ksproxy', () => {
  const own = ownKind(definition({ name: 'inkit' }));
  KINDS.push(own);
  try {
    checkKind(own, KINDS, [entry()]);
  } finally {
    KINDS.splice(KINDS.indexOf(own), 1);
  }
});

test('a target of an own kind has its kind, the program of the kind and the args of both, the kind first', () => {
  const kind = ownKind(definition({ args: ['--region', 'eu', '~/x'], ping: 'status', pingEvery: 60 }));
  const target = validate(kind, entry({ args: ['--json'], description: 'd' }));
  assert.equal(target.kind, 'shop');
  assert.equal(target.program, 'shopctl');
  assert.deepEqual(target.args, ['--region', 'eu', path.join(process.env.HOME, 'x'), '--json']);
  assert.equal(target.ping, 'status');
  assert.equal(target.pingEvery, 60);
  assert.equal(target.description, 'd');
  const bare = validate(ownKind({ name: 'shop', program: 'shopctl' }), entry());
  assert.deepEqual(bare.args, []);
  assert.equal(Object.hasOwn(bare, 'ping'), false);
});

test('a target may not set program, ping or pingEvery, and its args must be a list of at most 50 with those of the kind', () => {
  for (const key of ['program', 'ping', 'pingEvery']) {
    assert.throws(() => validate(shop, entry({ [key]: 'x' })), refusal(`shop "shop-eu": unknown key "${key}"`));
  }
  const args = 'shop "shop-eu": args: must be a list of at most 50 strings, each at most 1024 bytes and without control characters';
  assert.throws(() => validate(shop, entry({ args: '--json' })), refusal(args));
  assert.throws(() => validate(shop, entry({ args: null })), refusal(args));
  assert.equal(validate(shop, entry({ args: Array(48).fill('a') })).args.length, 50);
  assert.throws(() => validate(shop, entry({ args: Array(49).fill('a') })), refusal(args));
});

test('the refusals that name the kind of command targets name the own kind', () => {
  assert.throws(() => validate(shop, { name: 'shop-eu', allow: 'any' }), refusal('shop "shop-eu": allow: "any" is not supported for shop targets; list the commands'));
  assert.throws(
    () => validate(shop, entry({ allow: ['regex(a(?=b))'] })),
    refusal('shop "shop-eu": allow[0]: a regex rule of a shop target may not use a lookaround, (?= (?! (?<= or (?<!, because ksproxy could not tell which options the rule allows'),
  );
  assert.throws(() => validate(commandKind, { name: 'c', program: 'x', allow: 'any' }), refusal('command "c": allow: "any" is not supported for command targets; list the commands'));
});

test('an own kind decides as the command kind does, and no option of the kind or of the target can be repeated', () => {
  const dir = tempDir('ks-own-');
  const env = { KSPROXY_CONFIG_DIR: path.join(dir, 'cfg'), KSPROXY_STATE_DIR: path.join(dir, 'st'), HOME: dir };
  const allow = ['orders list', 'orders show *', 'list ...', 'regex(orders (\\S+ )?\\S+)', 'run --long *'];
  const block = ['orders show secret', 'list --all'];
  const target = validate(shop, { name: 'shop-eu', args: ['--json'], allow, block });
  const same = validate(commandKind, {
    name: 'shop-eu', program: 'shopctl', args: ['--region', 'eu', '--json'], allow, block,
  });
  const calls = [
    'orders list', 'orders show 4', 'orders show secret', 'orders show -x', 'list a b', 'list --all', 'run --long x', 'orders --region', 'orders --json',
    'orders delete 4', 'orders a|b', '-v', '', 'orders list\u0007', `orders ${'x'.repeat(5000)}`, `orders show ${dir}`, 'orders show /proc/1',
  ];
  const verdicts = new Set();
  for (const call of calls) {
    const decision = shop.decide(target, call, env);
    assert.deepEqual(decision, commandKind.decide(same, call, env), call);
    verdicts.add(decision.allowed ? 'allowed' : decision.short);
  }
  assert.ok(verdicts.size > 4, [...verdicts].join(', '));
  // The option of the kind and that of the target are both fixed, so a wide rule cannot repeat either.
  for (const flag of ['--region', '--json']) {
    assert.equal(shop.decide(target, `orders ${flag}`, env).short, 'repeats a fixed option', flag);
  }
});

test('the record, the agent notes and the check of an own target name its kind', () => {
  const dir = tempDir('ks-own-');
  const program = path.join(dir, 'shopctl');
  fs.writeFileSync(program, '#!/bin/sh\n', { mode: 0o755 });
  const env = {
    PATH: dir, KSPROXY_CONFIG_DIR: path.join(dir, 'cfg'), KSPROXY_STATE_DIR: path.join(dir, 'st'),
  };
  const target = validate(shop, entry({ description: 'the shop' }));
  assert.equal(shop.forCheck(target, { env }).target.program, program);
  const record = shop.record({ kind: 'shop', target, program }, { reviewed: false });
  assert.equal(record.kind, 'shop');
  assert.deepEqual(record.args, ['--region', 'eu']);
  const notes = shop.agentSection(record);
  assert.ok(notes.startsWith('### shop target `shop-eu` - the shop\n\n- Tool: `shop_exec` with `target: "shop-eu"`.'), notes);
});

test('the ping of an own kind runs the program of the target with the args of the kind and of the target', async () => {
  const dir = tempDir('ks-own-');
  const program = path.join(dir, 'shopctl');
  fs.writeFileSync(program, '#!/bin/sh\n[ "$*" = "--region eu --json status" ] && exit 0\necho "got $*" >&2\nexit 1\n', { mode: 0o755 });
  const env = { PATH: `${dir}:/usr/bin:/bin`, KSPROXY_CONFIG_DIR: path.join(dir, 'cfg'), KSPROXY_STATE_DIR: path.join(dir, 'st') };
  const kind = ownKind(definition({ program, ping: 'status' }));
  const target = validate(kind, entry({ args: ['--json'] }));
  const { signal } = new AbortController();
  assert.deepEqual(await kind.open(target, { env, secrets: {}, signal }), { ok: true, extras: { program } });
  const other = validate(kind, entry({ name: 'shop-us' }));
  assert.deepEqual(await kind.open(other, { env, secrets: {}, signal }), { ok: false, error: 'got --region eu status' });
});

test('the lookups take the list of kinds to look in', () => {
  const kinds = [...KINDS, shop];
  assert.equal(kindByKey('shop'), undefined);
  assert.equal(kindByTool('shop_exec'), undefined);
  assert.equal(kindByCliName('shop'), undefined);
  assert.equal(kindByKey('shop', kinds), shop);
  assert.equal(kindByTool('shop_exec', kinds), shop);
  assert.equal(kindByCliName('shop', kinds), shop);
  assert.equal(kindByKey('command', kinds), commandKind);
  assert.equal(flaggedKinds().includes(shop), false);
});

test('the kinds of an inventory are those of ksproxy, then its own, and only those of ksproxy for any other object', () => {
  const inventory = {};
  assert.deepEqual(kindsOf(inventory), KINDS);
  keepKinds(inventory, [shop]);
  assert.deepEqual(kindsOf(inventory), [...KINDS, shop]);
  assert.equal(kindsOf(inventory).at(-1), shop);
  assert.deepEqual(kindsOf({ ...inventory }), KINDS);
  assert.deepEqual(kindsOf(null), KINDS);
  assert.deepEqual(kindsOf(undefined), KINDS);
  kindsOf(inventory).push('x');
  assert.deepEqual(kindsOf(inventory), [...KINDS, shop]);
});

test('the patterns of an own name and label', () => {
  for (const name of ['ab', 'shop', 'shop2', 'a234567890123456']) assert.ok(OWN_NAME.test(name), name);
  for (const name of ['a', 'a2345678901234567', 'Shop', '2shop', 'my-shop', 'my_shop', '']) assert.ok(!OWN_NAME.test(name), name);
  for (const label of ['a', 'shop', 'sh-1']) assert.ok(OWN_LABEL.test(label), label);
  for (const label of ['', 'shops', '1ab', '-a', 'Ab', 'a b']) assert.ok(!OWN_LABEL.test(label), label);
});

test('the kinds of a session are made from name, label and description', () => {
  const session = { kinds: [{ name: 'shop', label: 'sh', description: 'the shop' }, { name: 'dns', label: 'dns' }] };
  const kinds = kindsOfSession(session);
  assert.deepEqual(kinds.slice(0, KINDS.length), KINDS);
  const [first, second] = kinds.slice(KINDS.length);
  assert.deepEqual([first.key, first.label, first.tool.name, first.tool.definition.description], ['shop', 'sh', 'shop_exec', 'the shop']);
  assert.equal(second.tool.definition.description, commandKind.tool.definition.description);
});

test('a session that was changed gives no kind of ksproxy a new meaning and throws nothing', () => {
  for (const session of [null, undefined, 'x', {}, { kinds: null }, { kinds: 'shop' }, { kinds: {} }]) {
    assert.deepEqual(kindsOfSession(session), KINDS);
  }
  const wrong = [
    null, 'shop', [], {}, { name: 7 }, { name: 'Shop' }, { name: 'ssh' }, { name: 'kube' }, { name: 'loc' }, { name: 'fwd' },
    { name: 'secrets' }, { name: 'constructor' }, { name: 'a1', label: 'http' }, { name: 'a2', label: 'cmd' }, { name: 'a3', label: 'ssh' },
    { name: 'a4', label: 7 }, { name: 'a5', label: 'much too long' }, { name: 'a6', label: '\u001b[2J' }, { name: 'a7', description: 7 },
    { name: 'httpie' },
  ];
  assert.deepEqual(kindsOfSession({ kinds: wrong }), KINDS);
  const twice = kindsOfSession({ kinds: [{ name: 'shop', label: 'one' }, { name: 'shop', label: 'two' }, ...Array(10000).fill({ name: 'dns' })] });
  assert.deepEqual(twice.slice(KINDS.length).map((kind) => [kind.key, kind.label]), [['shop', 'one'], ['dns', 'dns']]);
});

test('the kinds of a file that is not valid are those of raw.kinds with a name and a label that are usable', () => {
  for (const raw of [null, [], {}, { kinds: null }, { kinds: [] }, { kinds: 'x' }]) assert.deepEqual(rawKinds(raw), KINDS);
  const kinds = rawKinds({ kinds: { shop: { program: 7, description: 'the shop' }, dns: 'x', ssh: {}, Bad: {}, httpie: {} } });
  assert.deepEqual(kinds.slice(KINDS.length).map((kind) => [kind.key, kind.label, kind.tool.definition.description]), [
    ['shop', 'shop', 'the shop'], ['dns', 'dns', commandKind.tool.definition.description],
  ]);
});

test('the value of session.kinds holds the own kinds of the selection, by name, label and description', () => {
  const dns = ownKind({ name: 'dns', program: 'dig', description: 'names' });
  const warehouse = ownKind({ name: 'warehouse', program: 'w' });
  const kinds = [...KINDS, shop, dns, warehouse];
  const selected = [{ kind: 'ssh', name: 'web1' }, { kind: 'warehouse', name: 'w1' }, { kind: 'dns', name: 'd1' }, { kind: 'dns', name: 'd2' }];
  assert.deepEqual(sessionKinds(kinds, selected), [{ name: 'dns', label: 'dns', description: 'names' }, { name: 'warehouse', label: 'ware' }]);
  assert.equal(sessionKinds(kinds, [{ kind: 'ssh', name: 'web1' }]), undefined);
  assert.equal(sessionKinds(KINDS, selected), undefined);
  const again = kindsOfSession({ kinds: sessionKinds(kinds, selected) });
  assert.deepEqual(again.slice(KINDS.length).map((kind) => [kind.key, kind.label]), [['dns', 'dns'], ['warehouse', 'ware']]);
});

test('the tool name of an own kind gives its name, and no other text does', () => {
  assert.equal(ownNameOfTool('shop_exec'), 'shop');
  for (const tool of [
    'ssh_exec', 'local_exec', 'command_exec', 'kafka_exec', 'kube_exec', 'secrets_exec', 'constructor_exec', 'shop', 'shop_exec_exec',
    'Shop_exec', 'a_exec', '_exec', 'shop__exec', 'list_targets', 'kubectl', '', undefined, null, 7,
  ]) assert.equal(ownNameOfTool(tool), null, String(tool));
});

test('the base of a kind is that of its own kind, else its key', () => {
  assert.equal(baseOf(shop), 'command');
  assert.equal(baseOf(commandKind), 'command');
  assert.equal(baseOf(kindByKey('ssh')), 'ssh');
});
