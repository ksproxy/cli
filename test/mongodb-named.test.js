import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import mongodb from '../src/kinds/mongodb/index.js';
import {
  FORBIDDEN_KEYS, FORBIDDEN_STAGES, JOIN_STAGES, NEVER_COMMANDS, WRITE_COMMANDS, boundCommand, closedRefusal, judgeCommand,
} from '../src/kinds/mongodb/document.js';
import { InventoryError, validateInventory } from '../src/inventory/inventory.js';
import { cleanupAll, trackDir } from './start-helpers.js';
import { steady } from './steady.js';

// A word that a rule writes opens a closed thing of the mongodb kind: a command by its command word, a key or a stage
// by the ending +key:NAME. A wildcard, a part of a regex that is not written out, and no rule at all open nothing.

after(() => cleanupAll());

const URI = 'mongodb://appuser:Pw-NAMED-4c1@web1.example.com:27017/';
const URI_VAR = 'MGO_TEST_NAMED_URI';
const fake = fileURLToPath(new URL('./fixtures/fake-mongosh.js', import.meta.url));

const target = (allow, extra = {}) => ({
  kind: 'mongodb', name: 'orders', uriEnv: URI_VAR, database: 'shop', writes: false, joins: false, description: '', allow, ...extra,
});
const mongoDecide = (t, input) => steady(() => mongodb.decide(t, input));
const decideWith = (allow, command, extra = {}) => mongoDecide(target(allow, extra), { command });
const allowedBy = (allow, command, rule, extra = {}) => {
  const decision = decideWith(allow, command, extra);
  assert.equal(decision.allowed, true, JSON.stringify(decision));
  assert.equal(decision.rule, rule);
};
const fixedRefusal = (decision, short) => {
  assert.equal(decision.allowed, false, JSON.stringify(decision));
  assert.equal(decision.short, short, JSON.stringify(decision));
  assert.equal(decision.unmatched, undefined, 'a refusal of a closed thing is never sent to the reviewer');
};
const one = (allow, extra = {}) => validateInventory({ mongodb: [{ name: 'o', uriEnv: 'ORDERS_URI', database: 'shop', allow, ...extra }] }).mongodb[0];
const fails = (allow, message) => assert.throws(() => one(allow), (err) => {
  assert.ok(err instanceof InventoryError, err.message);
  assert.equal(err.message, message);
  return true;
});

const W = { writes: true };
const NEEDS_WRITES = 'set "writes": true on the target';
const NAMES_TEXT = '$where, $function, $accumulator, $out, $merge, $code, $scope, $currentOp, $listSessions, $listLocalSessions, $changeStream';

test('a rule may end with +key:NAME endings; a wrong ending is an inventory error that shows the form', () => {
  assert.deepEqual(one(['aggregate orders +key:$out']).allow, ['aggregate orders +key:$out']);
  assert.deepEqual(one(['aggregate ... +key:$out +key:$merge', '* * +key:$where']).allow, ['aggregate ... +key:$out +key:$merge', '* * +key:$where']);
  for (const name of [...FORBIDDEN_KEYS, ...FORBIDDEN_STAGES]) assert.ok(one([`aggregate orders +key:${name}`]), name);
  const after = 'an ending +key:NAME must come after the words of the rule, for example "aggregate orders +key:$out"';
  fails(['+key:$out aggregate orders'], `mongodb "o": allow[0]: ${after}`);
  fails(['find', '+key:$out'], `mongodb "o": allow[1]: ${after}`);
  fails(['aggregate +key:$out orders'], `mongodb "o": allow[0]: ${after}`);
  fails(['aggregate orders +key:'], 'mongodb "o": allow[0]: an ending +key:NAME needs a key name, for example "aggregate orders +key:$out"');
  fails(['aggregate orders +key:$out +key:$out'], 'mongodb "o": allow[0]: the ending +key:$out is written twice; write each +key:NAME once');
  // The NAME is exactly one of the closed keys and stages: anything else could never open anything.
  for (const name of ['$Out', 'where', '$o', '$', '$outx', 'k'.repeat(300), '$where2']) {
    fails([`find orders +key:${name}`], `mongodb "o": allow[0]: the NAME of an ending +key:NAME must be one of ${NAMES_TEXT}, written exactly; not ${name}`);
  }
  for (const stage of JOIN_STAGES) {
    fails([`aggregate orders +key:${stage}`], `mongodb "o": allow[0]: the stage ${stage} is opened by the field "joins": true of the target, not by an ending +key:NAME`);
  }
  for (const token of ['+KEY:$out', '+Key:$out', '+kEy:']) {
    fails([`aggregate orders ${token}`], `mongodb "o": allow[0]: an ending is written +key:NAME, not ${token}`);
  }
  fails(['regex(aggregate .*) +key:$out'], 'mongodb "o": allow[0]: regex(...) must be the whole rule');
  assert.ok(one(['regex(find \\+KEY:x)']), 'a regex rule has no endings');
  fails(['find ... x +key:$out'], 'mongodb "o": allow[0]: "..." must be the last word of the rule: find ... x');
  fails([5], 'mongodb "o": allow[0]: a rule must be a string');
  fails(['  '], 'mongodb "o": allow[0]: rule is empty');
  // A collection token that starts with +key: is an ending now.
  assert.equal(decideWith(['find +key:$where'], { find: 1, filter: { $where: '1' } }).rule, 'find +key:$where');
});

test('a command outside the read list needs writes and, unless it changes data, a rule that names its command word', () => {
  allowedBy(['renameCollection *'], { renameCollection: 'shop.orders', to: 'shop.logs-old' }, 'renameCollection *', W);
  fixedRefusal(decideWith(['* *'], { renameCollection: 'shop.orders' }, W), 'command not allowed');
  assert.equal(decideWith(['* *'], { renameCollection: 'shop.orders' }, W).reason,
    'the command renameCollection is neither a read command nor one of the commands that change data (insert, update, delete, findAndModify, createIndexes, dropIndexes, create, drop), and no rule of this target names it');
  allowedBy(['getMore ...'], { getMore: 7, collection: 'orders' }, 'getMore ...', W);
  fixedRefusal(decideWith(['...'], { getMore: 7, collection: 'orders' }, W), 'command never allowed');
  assert.equal(decideWith(['...'], { getMore: 7 }, W).reason, 'the command getMore is not allowed here: no rule of this target names it');
  assert.equal(decideWith(['...'], { getMore: 7 }).reason, 'the command getMore is not allowed here: it needs "writes": true on the target, and no rule of this target names it');
  allowedBy(['find orders', 'regex(eval|getMore)'], { eval: 1 }, 'regex(eval|getMore)', W);
  allowedBy(['replSetGetStatus'], { replSetGetStatus: 1 }, 'replSetGetStatus', W);
  allowedBy(['explain getMore'], { explain: { getMore: 7 } }, 'explain getMore', W);
  allowedBy(['applyOps', 'bulkWrite'], { bulkWrite: 1, ops: [] }, 'bulkWrite', W);
  fixedRefusal(decideWith(['explain *'], { explain: { getMore: 7 } }, W), 'command never allowed');
  fixedRefusal(decideWith(['* getMore'], { getMore: 'getMore' }, W), 'command never allowed');
  fixedRefusal(decideWith(['getMore'], { explain: { getMore: 7 } }, W), 'command never allowed');
  // A later rule may name what an earlier matching rule does not.
  allowedBy(['* *', 'dropDatabase', 'mapReduce orders'], { mapReduce: 'orders' }, 'mapReduce orders', W);
  // A spelling of a write command in other letters needs writes; with writes it runs only when named.
  fixedRefusal(decideWith(['* *'], { Insert: 'orders' }, W), 'command not allowed');
  allowedBy(['Insert orders'], { Insert: 'orders' }, 'Insert orders', W);
});

test('without writes only the read list runs, whatever the rules name; a refusal that writes would lift says so', () => {
  const named = [
    [['getMore ...'], { getMore: 7 }], [['eval'], { eval: 1 }], [['dropDatabase'], { dropDatabase: 1 }], [['applyOps'], { applyOps: [] }],
    [['renameCollection *'], { renameCollection: 'shop.orders' }], [['bulkWrite'], { bulkWrite: 1 }], [['Insert orders'], { Insert: 'orders' }],
    [['insert orders'], { insert: 'orders' }], [['deleteIndexes orders'], { deleteIndexes: 'orders', index: '*' }],
    [['regex(eval|getMore)'], { eval: 1 }], [['explain getMore'], { explain: { getMore: 7 } }],
  ];
  for (const [allow, command] of named) {
    const decision = decideWith(allow, command);
    fixedRefusal(decision, 'not a read command');
    assert.equal(decision.needs, NEEDS_WRITES, JSON.stringify(allow));
    assert.match(decision.reason, /^the command \S+ is not a read command, and this target does not allow writes$/);
  }
  const out = { aggregate: 'orders', pipeline: [{ $out: 'logs-old' }] };
  for (const [allow, command] of [[['aggregate orders +key:$out'], out], [['aggregate orders +key:$merge'], { aggregate: 'orders', pipeline: [{ $merge: { into: 'x' } }] }]]) {
    const decision = decideWith(allow, command);
    fixedRefusal(decision, 'forbidden key');
    assert.equal(decision.needs, NEEDS_WRITES);
  }
  assert.equal(decideWith(['aggregate orders +key:$out'], out).reason, 'the key $out writes to a collection, and this target does not allow writes');
  // The other keys and stages need only their ending.
  allowedBy(['find orders +key:$where'], { find: 'orders', filter: { $where: '1' } }, 'find orders +key:$where');
  allowedBy(['aggregate +key:$currentOp'], { aggregate: 1, pipeline: [{ $currentOp: {} }] }, 'aggregate +key:$currentOp');
  // An unnamed command keeps the text of before, with no needs: writes alone would not open it.
  const plain = decideWith(['* *'], { renameCollection: 'shop.orders' });
  assert.deepEqual([plain.reason, plain.short, plain.needs], ['the command renameCollection is not a read command, and this target does not allow writes', 'not a read command', undefined]);
});

// Decisions of main (0.13.0) on a target with writes and without joins, recorded from that code: each is the same
// now, with no rule that names anything closed.
const MAIN_ROWS = [
  [['insert orders'], { insert: 'orders', documents: [{ viewOn: 'x' }] }, true, null],
  [['update orders'], { update: 'orders', updates: [{ q: { viewOn: 1 }, u: { $set: { viewOn: 'users' } } }] }, true, null],
  [['delete orders'], { delete: 'orders', deletes: [{ q: { viewOn: 'x' }, limit: 0 }] }, true, null],
  [['findAndModify orders'], { findAndModify: 'orders', query: { viewOn: 1 }, update: { viewOn: 2 } }, true, null],
  [['createIndexes orders'], { createIndexes: 'orders', indexes: [{ key: { viewOn: 1 }, name: 'v' }] }, true, null],
  [['create *'], { create: 'v', viewOn: 'users' }, false, 'view refused'],
  [['create *'], { create: 'c', validator: { viewOn: { $exists: true } } }, true, null],
  [['insert orders'], { insert: 'orders', documents: [{ a: { pipeline: [], viewOn: 'x' } }] }, true, null],
  ...['* *', '*', '...', '* ...', 'regex(.*)', 'regex(\\S+)', 'regex(\\S+ \\S+)'].flatMap((rule) => [
    [[rule], { deleteIndexes: 'orders', index: '*' }, false, 'command not allowed'],
    [[rule, 'find orders'], { deleteIndexes: 'orders', index: '*' }, false, 'command not allowed'],
  ]),
];

test('never wider: rows recorded from main decide as on main', () => {
  for (const [allow, command, allowed, short] of MAIN_ROWS) {
    const decision = decideWith(allow, command, W);
    assert.equal(decision.allowed, allowed, JSON.stringify([allow, command, decision]));
    if (!allowed) fixedRefusal(decision, short);
  }
});

test('deleteIndexes is a command on no list: it needs writes and a rule that names it', () => {
  allowedBy(['deleteIndexes orders'], { deleteIndexes: 'orders', index: '*' }, 'deleteIndexes orders', W);
  allowedBy(['deleteIndexes *'], { deleteIndexes: 'orders', index: '*' }, 'deleteIndexes *', W);
  const plain = decideWith(['find orders'], { deleteIndexes: 'orders', index: '*' }, W);
  fixedRefusal(plain, 'command not allowed');
  assert.equal(plain.reason, 'the command deleteIndexes is neither a read command nor one of the commands that change data (insert, update, delete, findAndModify, createIndexes, dropIndexes, create, drop), and no rule of this target names it');
  for (const allow of [['deleteIndexes *'], ['* *']]) fixedRefusal(decideWith(allow, { deleteIndexes: 'orders', index: '*' }), 'not a read command');
  assert.equal(judgeCommand({ deleteIndexes: 'orders' }).write, false);
});

test('viewOn at any depth needs joins only in a command that only a naming rule opens', () => {
  const text = 'the key viewOn makes a view that reads another collection than the one the rules see, and this target does not set "joins": true';
  for (const [allow, command] of [
    [['collMod *'], { collMod: 'v', viewOn: 'users', pipeline: [] }],
    [['Insert orders'], { Insert: 'orders', documents: [{ viewOn: 'x' }] }],
  ]) {
    const decision = decideWith(allow, command, W);
    fixedRefusal(decision, 'view refused');
    assert.equal(decision.reason, text);
  }
  allowedBy(['insert orders'], { insert: 'orders', documents: [{ viewOn: 'x' }] }, 'insert orders', W);
});

test('two words a check tests together: the regex names the command word only on its own way', () => {
  // No check of the mongodb kind tests two words together: the command word alone opens a command, and keys are
  // named by endings. So pin that an alternative names the command word only when the command is the written one.
  const rule = ['regex((renameCollection|\\S+) \\S+)'];
  allowedBy(rule, { renameCollection: 'shop.orders', to: 'shop.logs-old' }, rule[0], W);
  fixedRefusal(decideWith(rule, { getMore: 'orders' }, W), 'command never allowed');
  fixedRefusal(decideWith(rule, { usersInfo: 'orders' }, W), 'command not allowed');
  allowedBy(rule, { find: 'orders' }, rule[0], W);
});

test('ruleWarnings: an ending +key:$out or +key:$merge on a target without writes never opens anything', () => {
  const warnings = (allow, extra = {}) => mongodb.ruleWarnings(target(allow, extra));
  assert.deepEqual(warnings(['aggregate orders +key:$out', 'find orders +key:$where', 'aggregate * +key:$where +key:$merge +key:$out']), [
    'allow[0]: the ending +key:$out never allows anything: set "writes": true on the target',
    'allow[2]: the ending +key:$merge never allows anything: set "writes": true on the target',
    'allow[2]: the ending +key:$out never allows anything: set "writes": true on the target',
  ]);
  assert.deepEqual(warnings(['aggregate orders +key:$out', 'aggregate orders +key:$merge'], W), []);
  // In the order of the rules; for one rule, the rule's own warning first.
  assert.deepEqual(warnings(['find orders +key:$out', 'insert orders +key:$out', 'getMore']), [
    'allow[0]: the ending +key:$out never allows anything: set "writes": true on the target',
    'allow[1]: this rule never allows anything: set "writes": true on the target',
    'allow[1]: the ending +key:$out never allows anything: set "writes": true on the target',
    'allow[2]: this rule never allows anything: set "writes": true on the target',
  ]);
});

test('a key or a stage is open only where an ending of the matching rule names it, at any depth', () => {
  const out = { aggregate: 'orders', pipeline: [{ $match: {} }, { $out: 'logs-old' }] };
  allowedBy(['aggregate orders +key:$out'], out, 'aggregate orders +key:$out', W);
  fixedRefusal(decideWith(['aggregate orders'], out, W), 'forbidden key');
  fixedRefusal(decideWith(['aggregate orders +key:$merge'], out, W), 'forbidden key');
  assert.equal(decideWith(['aggregate orders'], out, W).reason,
    'the key $out is not allowed here: it runs JavaScript on the server or writes to a collection, and no rule of this target names it');
  fixedRefusal(decideWith(['aggregate orders +key:$out'], { aggregate: 'orders', pipeline: [{ $merge: { into: 'x' } }] }, W), 'forbidden key');
  fixedRefusal(decideWith(['aggregate orders +key:$out'], { aggregate: 'orders', pipeline: [{ $out: 'x' }, { $merge: 'y' }] }, W), 'forbidden key');
  allowedBy(['aggregate orders +key:$merge +key:$out'], { aggregate: 'orders', pipeline: [{ $out: 'x' }, { $merge: 'y' }] }, 'aggregate orders +key:$merge +key:$out', W);
  // A rule that does not match names nothing: the closed key is refused, not left to the reviewer.
  fixedRefusal(decideWith(['aggregate customers +key:$out'], out, W), 'forbidden key');

  // An ending opens its own name only, compared whole and exactly.
  const judged = judgeCommand(out);
  for (const endings of [[], ['$o'], ['$'], ['$outx'], ['$Out'], ['$merge'], ['$where', '$merge']]) {
    assert.equal(closedRefusal(judged, W, [true, true], endings)?.short, 'forbidden key', JSON.stringify(endings));
  }
  assert.equal(closedRefusal(judged, W, [false, false], ['$out']), null);

  const deep = { find: 'orders', filter: { a: { b: { c: { $where: 'this.x == 1' } } } } };
  allowedBy(['find orders +key:$where'], deep, 'find orders +key:$where');
  fixedRefusal(decideWith(['find orders'], deep), 'forbidden key');
  allowedBy(['find * +key:$where'], deep, 'find * +key:$where');

  const stage = { aggregate: 1, pipeline: [{ $currentOp: { allUsers: false } }] };
  allowedBy(['aggregate +key:$currentOp'], stage, 'aggregate +key:$currentOp');
  fixedRefusal(decideWith(['aggregate'], stage), 'forbidden stage');
  assert.equal(decideWith(['aggregate'], stage).reason, 'the stage $currentOp is not allowed here: no rule of this target names it');
  fixedRefusal(decideWith(['regex(aggregate)'], stage), 'forbidden stage');
  // Both a key and a stage: each must be named.
  const both = { aggregate: 'orders', pipeline: [{ $changeStream: {} }, { $out: 'x' }] };
  fixedRefusal(decideWith(['aggregate orders +key:$out'], both, W), 'forbidden stage');
  allowedBy(['aggregate orders +key:$out +key:$changeStream'], both, 'aggregate orders +key:$out +key:$changeStream', W);
});

test('the fields stay: a write needs writes, a join or a view needs joins, each refusal says which field', () => {
  const insert = decideWith(['insert orders'], { insert: 'orders', documents: [{ a: 1 }] });
  assert.deepEqual(insert, {
    allowed: false,
    reason: 'the command insert is not a read command, and this target does not allow writes',
    short: 'not a read command',
    needs: NEEDS_WRITES,
    argv: ['insert', 'orders'],
  });
  allowedBy(['insert orders'], { insert: 'orders', documents: [] }, 'insert orders', W);
  const join = decideWith(['aggregate orders'], { aggregate: 'orders', pipeline: [{ $unionWith: { coll: 'users' } }] });
  fixedRefusal(join, 'join stage');
  assert.equal(join.needs, 'set "joins": true on the target');
  const view = decideWith(['create *'], { create: 'v', viewOn: 'users' }, W);
  fixedRefusal(view, 'view refused');
  assert.equal(view.needs, 'set "joins": true on the target');
  fixedRefusal(decideWith(['Create *'], { Create: 'v', viewOn: 'users' }, W), 'view refused');
  // viewOn at any depth of a command outside the read list makes a view: it needs joins, whatever the command.
  const viewText = 'the key viewOn makes a view that reads another collection than the one the rules see, and this target does not set "joins": true';
  for (const [allow, command] of [
    [['collMod *'], { collMod: 'v', viewOn: 'users', pipeline: [] }],
    [['applyOps'], { applyOps: [{ op: 'c', ns: 'shop.$cmd', o: { create: 'v', viewOn: 'users', pipeline: [] } }] }],
    [['bulkWrite'], { bulkWrite: 1, ops: [{ insert: 0, document: { nested: [{ create: 'v', viewOn: 'users' }] } }] }],
    [['explain collMod *'], { explain: { collMod: 'v', viewOn: 'users' } }],
  ]) {
    const decision = decideWith(allow, command, W);
    fixedRefusal(decision, 'view refused');
    assert.deepEqual([decision.reason, decision.needs], [viewText, 'set "joins": true on the target']);
    assert.equal(decideWith(allow, command, { writes: true, joins: true }).allowed, true);
  }
  // In a command of the read list viewOn is an ordinary field, as before.
  for (const command of [{ find: 'orders', filter: { a: { viewOn: 1 } } }, { find: 'orders', viewOn: 'x', pipeline: [] },
    { aggregate: 'orders', pipeline: [{ $match: { viewOn: 'users' } }] }, { explain: { find: 'orders', filter: { viewOn: 1 } } }]) {
    allowedBy(['find orders', 'aggregate orders', 'explain find orders'], command, Object.hasOwn(command, 'explain') ? 'explain find orders' : `${Object.keys(command)[0]} orders`);
  }
  // An ending never opens a join stage or a view.
  fixedRefusal(decideWith(['aggregate orders'], { aggregate: 'orders', pipeline: [{ $lookup: { from: 'users' } }] }), 'join stage');
});

test('ruleWarnings: a word rule that writes stops gets a warning, with the slow regex warnings', () => {
  const warnings = (allow, extra = {}) => mongodb.ruleWarnings(target(allow, extra));
  const warn = (i) => `allow[${i}]: this rule never allows anything: set "writes": true on the target`;
  assert.deepEqual(warnings(['insert orders', 'find orders', 'explain update *', 'delete ... +key:$where', '* orders', 'regex(insert .*)',
    'getMore', 'renameCollection *', 'eval', 'deleteIndexes *', 'explain getMore']), [warn(0), warn(2), warn(3), warn(6), warn(7), warn(8), warn(9), warn(10)]);
  assert.deepEqual(warnings(['insert orders', 'getMore', 'renameCollection *'], W), []);
  assert.deepEqual(warnings(['...', 'aggregate orders', 'explain', 'explain ...', '\\* x', '* *', 'aggregate orders +key:$where']), []);
  assert.deepEqual(warnings(['regex((a+)+)']), ['allow[0]: this pattern can be very slow on some inputs']);
});

test('never wider: a closed thing that no rule names is refused as on the base commit, under every rule form', () => {
  const wild = [['*'], ['* *'], ['...'], ['* ...'], ['regex(.*)'], ['regex(\\S+)'], ['regex(\\S+ \\S+)'], ['regex(\\S+ \\S+ \\S+)'],
    ['regex([a-zA-Z]+( \\S+)*)'], ['explain ...'], ['explain * *'], ['explain * ...'], ['* * +key:$Out +key:$WHERE'], ['... +key:$lookup +key:$unionWith']];
  wild.push(wild.flat());
  const cases = [];
  for (const key of FORBIDDEN_KEYS) {
    cases.push([{ find: 'orders', filter: { a: { b: { [key]: 1 } } } }, 'forbidden key']);
    cases.push([{ explain: { aggregate: 'orders', pipeline: [{ $match: { [key]: 1 } }] } }, 'forbidden key']);
  }
  for (const stage of FORBIDDEN_STAGES) cases.push([{ aggregate: 'orders', pipeline: [{ $facet: { a: [{ [stage]: {} }] } }] }, 'forbidden stage']);
  for (const name of [...NEVER_COMMANDS, 'replSetGetStatus', 'MapReduce', 'EVAL', 'replsetreconfig']) {
    cases.push([{ [name]: 1 }, 'command never allowed'], [{ [name]: 'orders' }, 'command never allowed']);
  }
  cases.push([{ explain: { getMore: 1 } }, 'command never allowed'], [{ explain: { killCursors: 'orders' } }, 'command never allowed']);
  const unlisted = ['renameCollection', 'usersInfo', 'currentOp', 'dataSize', 'findandmodify', 'Insert', 'bulkWrite', 'profile'];
  const results = [];
  for (const writes of [false, true]) {
    const here = [...cases];
    for (const name of unlisted) {
      here.push([{ [name]: 'orders' }, writes ? 'command not allowed' : 'not a read command']);
      here.push([{ explain: { [name]: 1 } }, writes ? 'command not allowed' : 'not a read command']);
    }
    if (!writes) for (const name of WRITE_COMMANDS) here.push([{ [name]: 'orders' }, 'not a read command']);
    for (const stage of JOIN_STAGES) here.push([{ aggregate: 'orders', pipeline: [{ [stage]: { from: 'users' } }] }, 'join stage']);
    if (writes) here.push([{ create: 'v', viewOn: 'users' }, 'view refused']);
    here.push([{ find: 'orders', $db: 'admin' }, 'protocol key'], [{ aggregate: 'orders', pipeline: {} }, 'bad pipeline']);
    for (const allow of wild) {
      for (const [command, short] of here) {
        const decision = decideWith(allow, command, { writes });
        fixedRefusal(decision, short);
        results.push(decision.reason);
      }
    }
  }
  assert.ok(results.length > 1000);
  assert.deepEqual(results.filter((text) => text.includes('never')), [], 'no refusal says never');

  // The same commands, each named, do run on a target with writes: the table refuses for the right reason.
  allowedBy(['find orders +key:$where'], { find: 'orders', filter: { a: { b: { $where: 1 } } } }, 'find orders +key:$where');
  allowedBy(['shutdown'], { shutdown: 1 }, 'shutdown', W);
  allowedBy(['explain killCursors orders'], { explain: { killCursors: 'orders' } }, 'explain killCursors orders', W);
});

test('the run judges again with the rule that allowed the command, and bounds a named getMore', async () => {
  const dir = fs.realpathSync(fs.mkdtempSync(path.join('/tmp', 'ks-mgo-named-')));
  trackDir(dir);
  const log = path.join(dir, 'mongosh.log');
  const program = path.join(dir, 'mongosh-wrapper');
  fs.writeFileSync(program, `#!/bin/sh\nexport FAKE_MONGOSH_LOG='${log}'\nexec '${process.execPath}' '${fake}' "$@"\n`, { mode: 0o755 });
  const lines = () => (fs.existsSync(log) ? fs.readFileSync(log, 'utf8').trim().split('\n').map((l) => JSON.parse(l)) : []);
  const env = { PATH: process.env.PATH, HOME: path.join(dir, 'home'), KSPROXY_STATE_DIR: path.join(dir, 'st') };
  const recorded = { ...target(['find orders', 'aggregate orders +key:$out', 'getMore ...', 'regex((\\S+|renameCollection) \\S+)'], W), program };
  const run = (decision, command) => mongodb.perform(recorded, decision, {
    env, secrets: { [URI_VAR]: URI }, timeoutMs: 30000, maxBytes: 262144, signal: new AbortController().signal, input: { command },
  });

  const out = { aggregate: 'orders', pipeline: [{ $out: 'logs-old' }] };
  const decision = mongoDecide(recorded, { command: out });
  assert.equal(decision.rule, 'aggregate orders +key:$out');
  assert.equal((await run(decision, out)).exitCode, 0);
  const more = { getMore: 7, collection: 'orders', batchSize: 5000 };
  assert.equal((await run(mongoDecide(recorded, { command: more }), more)).exitCode, 0);
  assert.deepEqual(JSON.parse(lines()[1].doc), { getMore: 7, collection: 'orders', batchSize: 100 });

  // A regex rule with two ways: the run tries every way of the rule, as decide did.
  const rename = { renameCollection: 'shop.orders', to: 'shop.logs-old' };
  const renamed = mongoDecide(recorded, { command: rename });
  assert.equal(renamed.rule, 'regex((\\S+|renameCollection) \\S+)');
  assert.equal((await run(renamed, rename)).exitCode, 0);
  // A rule whose first way names only explain: decide allows by the later way, which names getMore, and so does the run.
  const later = { ...recorded, allow: ['regex(explain \\S+|\\S+ getMore)'] };
  const inner = { explain: { getMore: 1 } };
  const byLater = mongoDecide(later, { command: inner });
  assert.deepEqual(byLater, { allowed: true, rule: 'regex(explain \\S+|\\S+ getMore)', argv: ['explain', 'getMore'] });
  assert.equal((await mongodb.perform(later, byLater, {
    env, secrets: { [URI_VAR]: URI }, timeoutMs: 30000, maxBytes: 262144, signal: new AbortController().signal, input: { command: inner },
  })).exitCode, 0);
  // A decision whose rule does not name the key, or a reviewed one, never runs it.
  await assert.rejects(run({ allowed: true, rule: 'find orders', argv: ['aggregate', 'orders'] }, out), /the key \$out is not allowed here/);
  await assert.rejects(run({ allowed: true, rule: 'review', argv: ['aggregate', 'orders'] }, out), /the key \$out is not allowed here/);
  await assert.rejects(run({ allowed: true, rule: 'review', argv: ['getMore'] }, more), /the command getMore is not allowed here/);
  await assert.rejects(run({ allowed: true, rule: 'aggregate orders +key:$out', argv: ['getMore'] }, more), /the command getMore is not allowed here/);
  assert.equal(lines().length, 4, 'a refused document never starts the client');
});

test('boundCommand: getMore returns a batch of at most 100; other commands are left as they are', () => {
  const bound = (command) => boundCommand(structuredClone(command), 60000);
  assert.deepEqual(bound({ getMore: 7, collection: 'orders' }), { getMore: 7, collection: 'orders', batchSize: 100 });
  assert.equal(bound({ getMore: 7, collection: 'orders', batchSize: 10 }).batchSize, 10);
  for (const size of [0, 101, 2.5, '5', null]) assert.equal(bound({ getMore: 7, batchSize: size }).batchSize, 100, String(size));
  assert.deepEqual(bound({ renameCollection: 'shop.orders', to: 'shop.logs-old' }), { renameCollection: 'shop.orders', to: 'shop.logs-old' });
  assert.deepEqual(bound({ explain: { getMore: 7 } }).explain, { getMore: 7, batchSize: 100 });
});

test('the agent notes say what a rule can open, and no longer say never', () => {
  const notes = mongodb.agentSection(target(['find orders']));
  assert.ok(!/never allowed|whatever the rules/i.test(notes), notes);
  for (const text of [
    '- Refused unless the rule that allows the command names them with an ending, such as `find orders +key:$where`: the keys `$where`, `$function`, `$accumulator`, `$out`, `$merge`, `$code` and `$scope` and the stages `$currentOp`, `$listSessions`, `$listLocalSessions` and `$changeStream` anywhere in the document. `$out` and `$merge` write to a collection and do not run on this target.',
    '- Writes are off: only the read and diagnostic commands (find, aggregate, count, distinct, the list and stats commands, ping, hello, explain) run on this target, when a rule allows them. The commands that change data (insert, update, delete, findAndModify, createIndexes, dropIndexes, create, drop) and every other command do not run on this target, also when a rule names them.',
    '`getMore` returns a batch of at most 100',
  ]) assert.ok(notes.includes(text), `${text}\n---\n${notes}`);
  const writer = mongodb.agentSection(target(['find orders'], W));
  for (const text of [
    '- Writes: the commands that change data (insert, update, delete, findAndModify, createIndexes, dropIndexes, create, drop) run when a rule allows them, and are never sent to the reviewer. Every other command outside the read list (eval, mapReduce, getMore, killCursors, applyOps, bulkWrite, renameCollection, deleteIndexes, the user, role, replica set and server administration commands) runs only when a rule names its command word.',
    '`$out` and `$merge` write to the collection that they name, also in another database.',
  ]) assert.ok(writer.includes(text), `${text}\n---\n${writer}`);
});

test('doctor: a ping reply with ok 1 is answered; any other reply is not', async () => {
  const dir = fs.realpathSync(fs.mkdtempSync(path.join('/tmp', 'ks-mgo-doc-')));
  trackDir(dir);
  const modeFile = path.join(dir, 'mode');
  const program = path.join(dir, 'mongosh-wrapper');
  fs.writeFileSync(program, `#!/bin/sh\nexport FAKE_MONGOSH_MODE_FILE='${modeFile}'\nexec '${process.execPath}' '${fake}' "$@"\n`, { mode: 0o755 });
  const env = { PATH: process.env.PATH, HOME: path.join(dir, 'home'), KSPROXY_STATE_DIR: path.join(dir, 'st') };
  const ask = () => mongodb.doctor({ target: target(['ping']), program }, {
    env, secrets: { [URI_VAR]: URI }, timeoutMs: 30000, signal: new AbortController().signal,
  });
  fs.writeFileSync(modeFile, 'ok');
  const answered = await ask();
  assert.equal(answered.ok, true, JSON.stringify(answered));
  assert.equal(answered.detail, 'ping answered');
  fs.writeFileSync(modeFile, 'env');
  const other = await ask();
  assert.notEqual(other.detail, 'ping answered', JSON.stringify(other));
});
