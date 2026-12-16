import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { main } from '../src/cli.js';
import { readProjects } from '../src/interactive/data.js';
import {
  InventoryError, credentialVariables, routeKeyFiles, sampleInventory, tunnelRoute, validateInventory,
} from '../src/inventory.js';
import { KINDS } from '../src/kinds/index.js';
import { FOLDER_HOLDS_PROTECTED as HOLDS } from '../src/kinds/local/folder.js';
import { withProject } from '../src/paths.js';
import {
  everyCredential, everySecretFile, otherInventories, usedPorts,
} from '../src/projects.js';
import { placesOfForms, rawItems } from '../src/raw-inventory.js';
import { FULL, MINIMAL } from './interactive-fixtures.js';
import {
  ENTER, choose, closeScreens, openScreen, showing, shown, type,
} from './interactive-run.js';
import { rowRe } from './start-rows.js';
import {
  cleanupAll, escaped, fakeProcess, launch, makeWorld, ready, registerRun, stopWith,
} from './start-helpers.js';

// The two forms of an inventory file: the kinds under "targets", as ksproxy init writes them, and the kinds at the top
// level, the older form. Both give the same inventory, and a file that mixes them is refused. The readers of the files
// of other projects, which take them as JSON and not checked, find what both forms name, also in a file that mixes
// them: else a local target could reach a key file of another project without a message.

after(async () => {
  await closeScreens();
  cleanupAll();
});

const SETTINGS = ['reviewers', 'extraCaFiles', 'secrets'];

// A file of the older form in the new one: each kind under "targets", each setting where it was.
function moved(raw) {
  const entries = Object.entries(raw);
  return {
    ...Object.fromEntries(entries.filter(([key]) => SETTINGS.includes(key))),
    targets: Object.fromEntries(entries.filter(([key]) => !SETTINGS.includes(key))),
  };
}

// The text that validateInventory refuses a file with, or null for a valid one.
function messageOf(raw) {
  try {
    validateInventory(raw);
  } catch (err) {
    assert.ok(err instanceof InventoryError, String(err.stack));
    return err.message;
  }
  return null;
}

// Everything that the rest of ksproxy takes from an inventory, its routes too, which are kept outside it.
function everythingOf(raw) {
  const inventory = validateInventory(raw);
  return {
    inventory,
    keys: Object.keys(inventory),
    routes: KINDS.flatMap((kind) => inventory[kind.key].map((target) => [kind.key, target.name, tunnelRoute(inventory, kind.key, target.name)])),
    routeFiles: routeKeyFiles(inventory),
    credentials: credentialVariables(inventory),
  };
}

// Both forms.

test('the sample of every kind gives the same inventory in both forms', () => {
  for (const kind of KINDS) {
    const entries = kind.sample.length > 0 ? kind.sample : MINIMAL[kind.key];
    const older = everythingOf({ [kind.key]: entries });
    assert.equal(older.inventory[kind.key].length, entries.length, kind.key);
    assert.deepEqual(everythingOf({ targets: { [kind.key]: entries } }), older, kind.key);
  }
});

test('a file with every kind and all the settings gives the same inventory in both forms, its routes and their files too', () => {
  const full = { ...FULL, extraCaFiles: ['/certs/a.pem', '~/certs/b.pem'] };
  for (const raw of [full, MINIMAL, {}]) assert.deepEqual(everythingOf(moved(raw)), everythingOf(raw));
  const { inventory, routes, routeFiles, credentials } = everythingOf(moved(full));
  assert.deepEqual(inventory.extraCaFiles.map((file) => file.written), ['/certs/a.pem', '~/certs/b.pem']);
  assert.deepEqual(Object.keys(inventory.reviewers), ['rev1']);
  assert.deepEqual(Object.keys(inventory.secrets), ['PG_PASS', 'REVIEW_KEY']);
  assert.deepEqual(inventory.ssh[0].fileRoots, ['/srv/data', '/srv/more']);
  assert.ok(routes.some(([, , route]) => route !== null && route.host === 'bastion1'));
  assert.ok(routeFiles.length > 0);
  assert.ok(credentials.includes('REVIEW_KEY') && credentials.includes('PG_PASS'));
  assert.equal(Object.hasOwn(inventory, 'targets'), false);
});

test('the order of the keys in the file plays no part, and the file that was read is not changed', () => {
  const file = moved(FULL);
  const turned = { targets: Object.fromEntries(Object.entries(file.targets).reverse()), secrets: file.secrets, reviewers: file.reviewers };
  const before = JSON.stringify(turned);
  assert.deepEqual(everythingOf(turned), everythingOf(FULL));
  assert.equal(JSON.stringify(turned), before);
});

test('a mistake in an entry or in a setting has the same text in both forms', () => {
  const web1 = { name: 'web1', host: 'web1.example.com' };
  const lab = { name: 'lab', kubeconfig: '/k/lab.yaml', proxyPort: 18001 };
  const cases = [
    [{ ssh: [5] }, 'ssh #0: must be an object'],
    [{ ssh: [{ ...web1, hots: 'x' }] }, 'ssh "web1": unknown key "hots"'],
    [{ ssh: [web1], redis: [{ name: 'web1', host: 'cache.example.com' }] }, 'redis "web1": name: duplicate name: "ssh" already has a target of this name'],
    [{ kubernetes: [lab, { ...lab, name: 'lab2' }] }, 'kubernetes "lab2": proxyPort: port 18001 is already used elsewhere in the inventory'],
    [{ ssh: [web1], secrets: { SHOP_TOKEN: { command: ['getkey'] } } }, 'inventory: secrets: SHOP_TOKEN: no target or reviewer uses it'],
    [{ ssh: [web1], reviewers: [] }, 'inventory: reviewers: must be an object'],
    [{ ssh: [web1], extraCaFiles: 'a.pem' }, 'inventory: extraCaFiles: must be a list of paths'],
  ];
  for (const [raw, text] of cases) {
    assert.equal(messageOf(raw), text);
    assert.equal(messageOf(moved(raw)), text);
  }
});

// The refusals.

const named = (keys) => keys.map((key) => `"${key}"`).join(', ');
const LEFT = (...keys) => (keys.length === 1
  ? `${named(keys)} is at the top level, but this file has "targets": move it into "targets"`
  : `${named(keys)} are at the top level, but this file has "targets": move them into "targets"`);
const TWO_PLACES = (...keys) => (keys.length === 1
  ? `${named(keys)} is at the top level and in "targets": put its entries into the list in "targets"`
  : `${named(keys)} are at the top level and in "targets": put their entries into the lists in "targets"`);
const UNDER = (...keys) => `inventory: ${LEFT(...keys)}`;
const BOTH = (...keys) => `inventory: ${TWO_PLACES(...keys)}`;
const SETTING = (key) => `inventory: "${key}" is in "targets", but it is a setting of the whole file: move it to the top level`;
const NO_OBJECT = 'inventory: targets: must be an object';

test('every refusal about "targets", word for word', () => {
  const web1 = { name: 'web1', host: 'web1.example.com' };
  for (const targets of [[], [{ ssh: [web1] }], 'ssh', '', null, 0, 7, true, false]) assert.equal(messageOf({ targets }), NO_OBJECT, JSON.stringify(targets));
  for (const { key } of KINDS) {
    for (const list of [{ name: 'a' }, 'a', null, 5, false]) assert.equal(messageOf({ targets: { [key]: list } }), `inventory: targets: ${key}: must be an array`);
    // Both forms in one file, also when one of them holds nothing. A kind at both places is not to be moved: two lists
    // under one key would drop the first.
    assert.equal(messageOf({ targets: {}, [key]: [] }), UNDER(key));
    assert.equal(messageOf({ [key]: MINIMAL[key], targets: { [key]: MINIMAL[key] } }), BOTH(key));
    assert.equal(messageOf({ targets: { [key]: null }, [key]: 5 }), BOTH(key));
  }
  // Every kind that is left is named in one text, in the order of the file.
  assert.equal(messageOf({ redis: [], targets: {}, secrets: {}, ssh: [], mcp: [] }), UNDER('redis', 'ssh', 'mcp'));
  assert.equal(messageOf({ redis: [], targets: { ssh: [], redis: [] }, ssh: [] }), BOTH('redis', 'ssh'));
  assert.equal(
    messageOf({ redis: [], ssh: [], mcp: [], http: [], targets: { ssh: [], http: [], kafka: [] } }),
    `inventory: ${TWO_PLACES('ssh', 'http')}; ${LEFT('redis', 'mcp')}`,
  );
  assert.equal(messageOf({ redis: [], ssh: [], targets: { ssh: [] } }), `inventory: ${TWO_PLACES('ssh')}; ${LEFT('redis')}`);
  for (const key of SETTINGS) {
    assert.equal(messageOf({ targets: { [key]: FULL[key] ?? [] } }), SETTING(key));
    assert.equal(messageOf({ [key]: undefined, targets: { ssh: [web1], [key]: {} } }), SETTING(key));
  }
  for (const key of ['shh', 'SSH', 'targets', 'target', 'name', '']) {
    assert.equal(messageOf({ targets: { [key]: [] } }), `inventory: targets: unknown key "${key}"`);
  }
  // At the top level an unknown key, and a kind that is no list, have the text of before.
  assert.equal(messageOf({ target: { ssh: [web1] } }), 'inventory: unknown key "target"');
  assert.equal(messageOf({ targets: {}, shh: [] }), 'inventory: unknown key "shh"');
  assert.equal(messageOf({ ssh: web1 }), 'inventory: ssh: must be an array');
});

test('a file with several mistakes is refused for the first of them in a fixed order', () => {
  const steps = [
    // Each mistake, and the file once the mistakes before it are corrected.
    ['inventory: unknown key "shh"', { shh: [], targets: [], redis: 5, ssh: [] }],
    [NO_OBJECT, { targets: [], redis: 5, ssh: [] }],
    // Every kind that is left, in the order of the file, not of the list of kinds.
    [UNDER('redis', 'ssh'), { redis: 5, ssh: [], targets: { secrets: {}, shh: [] } }],
    [SETTING('secrets'), { targets: { shh: [], redis: 5, secrets: {}, reviewers: {} }, reviewers: 5 }],
    [SETTING('reviewers'), { targets: { shh: [], redis: 5, reviewers: {} }, reviewers: 5 }],
    ['inventory: targets: unknown key "shh"', { targets: { redis: 5, shh: [] }, reviewers: 5 }],
    // Of two kinds that are no list, the first of the list of kinds.
    ['inventory: targets: ssh: must be an array', { targets: { redis: 5, ssh: 5 }, reviewers: 5 }],
    ['inventory: targets: redis: must be an array', { targets: { redis: 5, ssh: [5] }, reviewers: 5 }],
    ['inventory: reviewers: must be an object', { targets: { ssh: [5] }, reviewers: 5, extraCaFiles: 5 }],
    ['inventory: extraCaFiles: must be a list of paths', { targets: { ssh: [5] }, extraCaFiles: 5, secrets: 5 }],
    ['ssh #0: must be an object', { targets: { ssh: [5] }, secrets: 5 }],
    ['inventory: secrets: must be an object', { targets: { ssh: [] }, secrets: 5 }],
    [null, { targets: { ssh: [] }, secrets: {} }],
  ];
  for (const [text, raw] of steps) assert.equal(messageOf(raw), text, JSON.stringify(raw));
});

// The raw reading.

const deep = (levels, open, middle, end) => `${open.repeat(levels)}${middle}${end.repeat(levels)}`;
const TOP = 'inventory: top level must be an object';

// JSON that no inventory should hold: the text of the file, what rawItems gives of it for ssh, the refusal, or null for a
// valid file, and what rawItems gives for ssh at the places of the two forms alone, when that is something else.
const ODD = [
  ['null', [], TOP], ['7', [], TOP], ['true', [], TOP], ['"ssh"', [], TOP], ['[]', [], TOP], ['[{"ssh": [1]}]', [], TOP],
  ['{}', [], null], ['{"targets": {}}', [], null],
  ['{"targets": null}', [], NO_OBJECT], ['{"targets": 7}', [], NO_OBJECT], ['{"targets": true}', [], NO_OBJECT],
  ['{"targets": "ssh"}', [], NO_OBJECT], ['{"targets": []}', [], NO_OBJECT], ['{"targets": [{"ssh": [1]}]}', [], NO_OBJECT],
  ['{"ssh": [1, null], "targets": null}', [1, null], NO_OBJECT],
  ['{"targets": {"ssh": {"name": "a"}}}', [], 'inventory: targets: ssh: must be an array'],
  ['{"targets": {"ssh": null}}', [], 'inventory: targets: ssh: must be an array'],
  ['{"ssh": {"name": "a"}, "targets": {"ssh": "a"}}', [], BOTH('ssh')],
  ['{"ssh": 5, "targets": {"ssh": [2, "x"]}}', [2, 'x'], BOTH('ssh')],
  // The top level comes first, whatever the order in the file.
  ['{"targets": {"ssh": [3]}, "ssh": [1, 2]}', [1, 2, 3], BOTH('ssh')],
  // A misspelled "targets", or the kinds in another object of the file: found, but not at the places of the two forms.
  ['{"target": {"ssh": [1]}}', [1], 'inventory: unknown key "target"', []],
  ['{"Targets": {"ssh": [1]}, "targets": {"ssh": [2]}, "x": {"ssh": 3}}', [1, 2], 'inventory: unknown key "Targets"', [2]],
  ['{"target": {"ssh": [1]}, "ssh": [2]}', [2, 1], 'inventory: unknown key "target"', [2]],
  ['{"target": {"target": {"ssh": [1]}}, "x": [{"ssh": [1]}]}', [], 'inventory: unknown key "target"'],
  ['{"targets": {"targets": {"ssh": [1]}}}', [], 'inventory: targets: unknown key "targets"'],
  ['{"targets": {"__proto__": {"ssh": [1]}}}', [], 'inventory: targets: unknown key "__proto__"'],
  ['{"targets": {"constructor": [{"name": "a"}]}}', [], 'inventory: targets: unknown key "constructor"'],
  ['{"targets": {"toString": []}}', [], 'inventory: targets: unknown key "toString"'],
  ['{"__proto__": {"ssh": [1], "targets": {"ssh": [1]}}}', [1], 'inventory: unknown key "__proto__"', []],
  ['{"constructor": [], "targets": {}}', [], 'inventory: unknown key "constructor"'],
  [`{"targets": ${deep(20000, '{"targets":', '1', '}')}}`, [], 'inventory: targets: unknown key "targets"'],
  [`{"targets": {"kafka": ${deep(20000, '[', '1', ']')}}}`, [], 'kafka #0: must be an object'],
  [`{"targets": ${deep(20000, '[', '1', ']')}}`, [], NO_OBJECT],
];

test('odd JSON: rawItems gives the items of its places and never throws, and validateInventory refuses it clearly', () => {
  for (const [text, items, refusal, atForms = items] of ODD) {
    const raw = JSON.parse(text);
    assert.deepEqual(rawItems(raw, 'ssh'), items, text.slice(0, 80));
    assert.deepEqual(rawItems(raw, 'ssh', placesOfForms), atForms, text.slice(0, 80));
    for (const key of ['extraCaFiles', 'constructor', '__proto__', 'length']) {
      assert.ok(Array.isArray(rawItems(raw, key)), `${key}: ${text.slice(0, 80)}`);
      assert.ok(Array.isArray(rawItems(raw, key, placesOfForms)), `${key}: ${text.slice(0, 80)}`);
    }
    assert.equal(messageOf(raw), refusal, text.slice(0, 80));
  }
  assert.deepEqual(rawItems(undefined, 'ssh'), []);
  // The list is a new one, for a file in one form too: a caller that changes it changes nothing of the file.
  for (const raw of [{ ssh: [1], targets: { ssh: [2] } }, { ssh: [1] }, { targets: { ssh: [2] } }]) {
    const before = structuredClone(raw);
    rawItems(raw, 'ssh').push(3);
    rawItems(raw, 'ssh', placesOfForms).push(3);
    assert.deepEqual(raw, before);
  }
});

test('for a valid file both ways of rawItems give the same items', () => {
  for (const raw of [FULL, MINIMAL, inFolder('/k')]) {
    for (const form of [raw, moved(raw)]) {
      assert.equal(messageOf(form), null);
      for (const { key } of KINDS) {
        assert.deepEqual(rawItems(form, key), raw[key] ?? [], key);
        assert.deepEqual(rawItems(form, key, placesOfForms), raw[key] ?? [], key);
      }
      assert.deepEqual(rawItems(form, 'extraCaFiles'), raw.extraCaFiles ?? []);
    }
  }
});

// The readers of the files of other projects. Every world is a temporary folder with its own config, state and home.

async function world(extraEnv = {}) {
  const w = await makeWorld({ extraEnv: { KSPROXY_HEALTH_MS: '60000', ...extraEnv } });
  delete w.env.KSPROXY_PROJECT;
  w.cfg = w.env.KSPROXY_CONFIG_DIR;
  w.repo = path.join(w.base, 'repo');
  fs.mkdirSync(path.join(w.repo, 'keys'), { recursive: true });
  fs.writeFileSync(path.join(w.repo, 'a.txt'), 'a\n');
  fs.rmSync(path.join(w.cfg, 'inventory.json'));
  return w;
}

const fileOf = (w, project) => (project === null ? path.join(w.cfg, 'inventory.json') : path.join(w.cfg, 'projects', `${project}.json`));

function writeText(w, project, text) {
  fs.mkdirSync(path.dirname(fileOf(w, project)), { recursive: true });
  fs.writeFileSync(fileOf(w, project), text);
}

const writeInventory = (w, project, inventory) => writeText(w, project, JSON.stringify(inventory));

async function cli(w, args) {
  const proc = fakeProcess();
  const code = await main(args, w.env, { process: proc });
  return { code, out: proc.stdout.text, err: proc.stderr.text };
}

const local = (cwd) => ({ name: 'infra', cwd, allow: ['cat *'] });
const knownHosts = (file) => [`UserKnownHostsFile=${file}`];

// A valid inventory, in the older form, that names a file at every place that names one: of gives the path for each
// name of NAMED.
const naming = (of) => ({
  ssh: [{
    name: 'web1', host: 'web1.example.com', identityFile: of('ssh'), options: knownHosts(of('ssh-hosts')),
  }],
  kubernetes: [{
    name: 'lab',
    kubeconfig: of('kube-config'),
    proxyPort: 18001,
    tunnel: {
      host: 'bastion1', localPort: 18443, remote: '127.0.0.1:6443', identityFile: of('kube'), options: knownHosts(of('kube-hosts')),
    },
  }],
  redis: [{
    name: 'cache', host: 'cache.example.com', allow: ['GET *'], tunnel: { host: 'bastion1', identityFile: of('redis'), options: knownHosts(of('redis-hosts')) },
  }],
  postgres: [{
    name: 'billing-db', host: 'db.example.com', database: 'billing', user: 'agent_ro', passwordEnv: 'BILLING_DB_PASSWORD', tls: 'verify', caFile: of('pg-ca'),
  }],
  mysql: [{
    name: 'crm-db', host: 'crm.example.com', database: 'crm', user: 'agent_ro', passwordEnv: 'CRM_DB_PASSWORD', tls: 'verify', caFile: of('my-ca'),
  }],
  kafka: [{ name: 'events', bootstrap: 'kafka1.example.com:9093', clientConfig: of('client') }],
  extraCaFiles: [of('ca')],
});
const NAMED = ['ssh', 'ssh-hosts', 'kube-config', 'kube', 'kube-hosts', 'redis', 'redis-hosts', 'pg-ca', 'my-ca', 'client', 'ca'];
const inFolder = (folder) => naming((name) => `${folder}/${name}`);
const NAMING_KINDS = Object.keys(inFolder('/k')).filter((key) => !SETTINGS.includes(key));
const namedIn = (folder) => NAMED.map((name) => `${folder}/${name}`);

test('every file that another project names is kept from local targets: older form, new form, and a file that mixes them', async () => {
  // A new kind with secretFiles needs an entry in naming.
  for (const kind of KINDS.filter((item) => item.secretFiles !== undefined)) assert.ok(Object.hasOwn(inFolder('/k'), kind.key), kind.key);
  const w = await world();
  const own = validateInventory({ targets: { local: [local(w.repo)] } });
  const filesOf = () => everySecretFile(own, otherInventories(withProject(w.env, 'shop'))).files.sort();
  const sorted = (...folders) => folders.flatMap(namedIn).sort();
  writeInventory(w, 'shop', { targets: { local: [local(w.repo)] } });
  assert.deepEqual(filesOf(), []);
  for (const raw of [inFolder('/k'), moved(inFolder('/k'))]) {
    assert.equal(messageOf(raw), null);
    writeInventory(w, 'ops', raw);
    assert.deepEqual(filesOf(), sorted('/k'));
  }
  // The default inventory and projects/default.json, which no command uses as a project, in the new form.
  writeInventory(w, null, moved(inFolder('/d')));
  writeInventory(w, 'default', moved(inFolder('/e')));
  assert.deepEqual(filesOf(), sorted('/d', '/e', '/k'));
  fs.rmSync(fileOf(w, null));
  fs.rmSync(fileOf(w, 'default'));
  // A file that mixes both forms is not valid, and what it names is kept all the same: at both places, the CA files too.
  const mixed = { ...inFolder('/top'), targets: inFolder('/under') };
  assert.equal(messageOf(mixed), BOTH(...NAMING_KINDS));
  writeInventory(w, 'ops', mixed);
  assert.deepEqual(filesOf(), sorted('/top', '/under'));
  // Odd JSON names none and stops no reader: the file after it is still read.
  writeInventory(w, 'web', moved(inFolder('~/k')));
  for (const [text] of ODD) {
    writeText(w, 'ops', text);
    assert.deepEqual(filesOf(), sorted(path.join(os.homedir(), 'k')), text.slice(0, 80));
  }
});

test('ksproxy check refuses a local folder that holds one file that another project names, each file alone, in each form', async () => {
  const w = await world();
  const call = ['check', '--project', 'shop', 'local', 'infra', 'cat', 'a.txt'];
  const refused = { code: 1, out: `DENIED: ${HOLDS}\n`, err: '' };
  const file = path.join(w.repo, 'keys', 'named');
  fs.writeFileSync(file, 'made up\n');
  writeInventory(w, 'shop', { targets: { local: [local(w.repo)] } });
  writeInventory(w, 'ops', moved(inFolder('/k')));
  assert.deepEqual(await cli(w, call), { code: 0, out: 'ALLOWED by rule: cat *\n', err: '' });
  for (const name of NAMED) {
    const raw = naming((one) => (one === name ? file : `/k/${one}`));
    // The new form, then a file that mixes the forms, with the file named under "targets" and at the top level.
    const forms = [moved(raw), { ssh: [], targets: raw }, { ...raw, targets: {} }];
    assert.deepEqual(forms.map(messageOf), [null, BOTH('ssh'), UNDER(...NAMING_KINDS)]);
    for (const form of forms) {
      writeInventory(w, 'ops', form);
      assert.deepEqual(await cli(w, call), refused, `${name}: ${JSON.stringify(form)}`);
    }
  }
});

test('the files and the ports of a project that misspells "targets" are kept all the same', async () => {
  const w = await world();
  const shop = withProject(w.env, 'shop');
  const file = path.join(w.repo, 'keys', 'named');
  fs.writeFileSync(file, 'made up\n');
  writeInventory(w, 'shop', { targets: { local: [local(w.repo)] } });
  const own = validateInventory({});
  const call = ['check', '--project', 'shop', 'local', 'infra', 'cat', 'a.txt'];
  const { targets, ...settings } = moved(inFolder('/k'));
  for (const key of ['target', 'Targets', 'TARGETS', 'tagrets', 'kinds']) {
    writeInventory(w, 'ops', { ...settings, [key]: targets });
    const { files, problem } = everySecretFile(own, otherInventories(shop));
    assert.deepEqual([files.sort(), problem], [namedIn('/k').sort(), null], key);
    assert.deepEqual([...usedPorts(shop).used.keys()].sort(), [18001, 18443], key);
    assert.equal((await cli(w, call)).code, 0, key);
    writeInventory(w, 'ops', { [key]: { ssh: [{ name: 'web1', host: 'web1.example.com', identityFile: file }] } });
    assert.deepEqual(await cli(w, call), { code: 1, out: `DENIED: ${HOLDS}\n`, err: '' }, key);
    // The project itself is refused, as before.
    assert.equal((await cli(w, ['list', '--project', 'ops'])).err, `inventory: unknown key "${key}"\n`);
  }
});

test('start skips and doctor fails a local target whose folder holds a file named under "targets" of another project', async () => {
  const w = await world();
  const file = path.join(w.repo, 'keys', 'named');
  fs.writeFileSync(file, 'made up\n');
  writeInventory(w, 'shop', { targets: { ssh: [{ name: 'web1', host: 'web1.example.com', allow: ['uptime'] }], local: [local(w.repo)] } });
  const ops = { ssh: [{ name: 'web2', host: 'web2.example.com', identityFile: file }] };
  for (const raw of [{ targets: ops }, { redis: [], targets: ops }]) {
    writeInventory(w, 'ops', raw);
    const run = launch({ env: withProject(w.env, 'shop') }, { all: true });
    await ready(run);
    assert.equal(await stopWith(run), 0);
    assert.match(run.proc.stderr.text, rowRe('ssh', 'UP', 'web1', '1 rule'));
    assert.match(run.proc.stderr.text, rowRe('loc', 'SKIPPED', 'infra', escaped(HOLDS)));
    const doctor = await cli(w, ['doctor', '--project', 'shop']);
    assert.equal(doctor.code, 1);
    assert.match(doctor.out, new RegExp(`loc +infra +FAIL +${escaped(HOLDS)}$`, 'm'));
  }
});

test('the ports that another project names count as used in the new form and in a file that mixes the forms', async () => {
  const w = await world();
  const shop = withProject(w.env, 'shop');
  const lab = (name, proxyPort, localPort) => ({
    name, kubeconfig: w.kubeconfig, proxyPort, allow: ['get ...'], tunnel: { host: 'bastion1', localPort, remote: '127.0.0.1:6443' },
  });
  writeInventory(w, 'ops', { targets: { kubernetes: [lab('a', 18011, 18012)] } });
  writeInventory(w, 'web', { kubernetes: [lab('b', 18013, 18014)], targets: { kubernetes: [lab('c', 18015, 18016), null, { proxyPort: 'odd' }] } });
  writeInventory(w, 'shop', { targets: { kubernetes: [lab('d', 18017, 18018)] } });
  assert.deepEqual([...usedPorts(shop).used].sort(), [
    [18011, 'project ops'], [18012, 'project ops'], [18013, 'project web'], [18014, 'project web'], [18015, 'project web'], [18016, 'project web'],
  ]);
  // start skips a cluster with one of these ports: nothing is opened.
  for (const [port, owner] of [[18011, 'ops'], [18013, 'web'], [18015, 'web']]) {
    writeInventory(w, 'shop', { targets: { kubernetes: [lab('d', port, 18018)] } });
    const run = launch({ env: shop }, { all: true });
    assert.equal(await run.done, 1);
    assert.match(run.proc.stderr.text, rowRe('kube', 'SKIPPED', 'd', `port ${port} is also used by project ${owner}; give each project its own port`));
  }
  // ksproxy init takes none of them for its sample.
  writeInventory(w, 'ops', { targets: { kubernetes: [{ proxyPort: 8001, tunnel: { localPort: 16443 } }] } });
  writeInventory(w, 'web', { kubernetes: [{ proxyPort: 8002 }], targets: { kubernetes: [{ proxyPort: 8003 }] } });
  assert.equal((await cli(w, ['init', '--project', 'fresh'])).code, 0);
  const [sample] = JSON.parse(fs.readFileSync(fileOf(w, 'fresh'), 'utf8')).targets.kubernetes;
  assert.deepEqual([sample.proxyPort, sample.tunnel.localPort], [8004, 16444]);
  // Odd JSON names no port and stops no reader.
  for (const [text] of ODD) {
    writeText(w, 'ops', text);
    assert.deepEqual([...usedPorts(shop).used.keys()], [8004, 16444, 8002, 8003], text.slice(0, 80));
  }
});

test('everyCredential names the variables of another project in both forms; a file that is not valid names none, as before', async () => {
  const w = await world();
  const names = ['REVIEW_KEY', 'BILLING_DB_PASSWORD', 'CRM_DB_PASSWORD'];
  const raw = { ...inFolder('/k'), reviewers: { r1: { baseUrl: 'https://review.example.com/v1', model: 'm', keyEnv: 'REVIEW_KEY' } } };
  writeInventory(w, 'shop', { targets: { mongodb: [{ name: 'orders', uriEnv: 'ORDERS_URI', database: 'shop' }] } });
  for (const one of [raw, moved(raw)]) {
    writeInventory(w, 'ops', one);
    assert.deepEqual(everyCredential(withProject(w.env, 'shop')), ['ORDERS_URI', ...names]);
    assert.deepEqual(everyCredential(withProject(w.env, 'ops')), [...names, 'ORDERS_URI']);
  }
  for (const text of [JSON.stringify({ ...raw, targets: {} }), ...ODD.map(([odd]) => odd)]) {
    writeText(w, 'bad', text);
    assert.deepEqual(everyCredential(withProject(w.env, 'shop')), ['ORDERS_URI', ...names], text.slice(0, 80));
  }
});

test('a command of "secrets" gets no credential variable of another project whose file has the new form', async () => {
  const fakeSecretCmd = fileURLToPath(new URL('./fixtures/fake-secret-cmd.js', import.meta.url));
  const others = { REVIEW_KEY: 'made-up-review', BILLING_DB_PASSWORD: 'made-up-billing', CRM_DB_PASSWORD: 'made-up-crm' };
  const w = await world({ ...others, OWN_TOKEN: 'made-up-own', FAKE_SECRET_OUT: Buffer.from('made-up-shop-token').toString('base64') });
  w.env.FAKE_SECRET_ENV_FILE = path.join(w.base, 'command-env.json');
  const api = (name, bearerEnv) => ({
    name, baseUrl: 'https://api.example.com', auth: { bearerEnv }, allow: ['GET /status'],
  });
  writeInventory(w, 'shop', {
    targets: { http: [api('status', 'SHOP_TOKEN'), api('other', 'OWN_TOKEN')] },
    secrets: { SHOP_TOKEN: { command: [process.execPath, fakeSecretCmd] } },
  });
  // The names of the environment that the command gets in one start of shop.
  const givenNames = async () => {
    const run = launch({ env: withProject(w.env, 'shop') }, { all: true });
    await ready(run);
    assert.equal(await stopWith(run), 0);
    assert.match(run.proc.stderr.text, rowRe('http', 'UP', 'status', '1 rule'));
    return JSON.parse(fs.readFileSync(w.env.FAKE_SECRET_ENV_FILE, 'utf8'));
  };
  // While no file names the three variables, the command gets them.
  const before = await givenNames();
  for (const name of Object.keys(others)) assert.ok(before.includes(name), name);
  writeInventory(w, 'ops', moved({ ...inFolder('/k'), reviewers: { r1: { baseUrl: 'https://review.example.com/v1', model: 'm', keyEnv: 'REVIEW_KEY' } } }));
  const given = await givenNames();
  assert.ok(given.includes('FAKE_SECRET_OUT'));
  for (const name of [...Object.keys(others), 'OWN_TOKEN']) assert.ok(!given.includes(name), name);
});

// The interactive screen.

test('the screen reads a valid file in the new form as one in the older form, and the entries of a file that is not valid in each form', async () => {
  const w = await world();
  const web1 = { name: 'web1', host: 'web1.example.com', allow: ['uptime'] };
  const app1 = { name: 'app1', host: '192.0.2.11', allow: ['uptime'] };
  const { redis } = inFolder('/k');
  const item = (kind, raw) => ({
    kind, name: raw.name, target: null, raw, tunnel: false,
  });
  const read = () => Object.fromEntries(readProjects(w.env).projects.map((project) => [project.name, project]));
  writeInventory(w, 'older', { ssh: [web1], redis });
  writeInventory(w, 'newer', { targets: { ssh: [web1], redis } });
  writeInventory(w, 'bad-older', { ssh: [web1, 5], redis, shh: [] });
  writeInventory(w, 'bad-newer', { targets: { ssh: [web1, 5], redis, shh: [] } });
  writeInventory(w, 'mixed', { ssh: [web1, 5], targets: { redis, ssh: [app1, null] } });
  const projects = read();
  assert.deepEqual([projects.older.error, projects.newer.error], [null, null]);
  assert.deepEqual(projects.newer.targets, projects.older.targets);
  assert.deepEqual(projects.newer.targets.map(({ name, tunnel }) => [name, tunnel]), [['web1', false], ['cache', true]]);
  assert.equal(projects['bad-older'].error, 'inventory: unknown key "shh"');
  assert.equal(projects['bad-newer'].error, 'inventory: targets: unknown key "shh"');
  assert.deepEqual(projects['bad-older'].targets, [item('ssh', web1), item('redis', redis[0])]);
  assert.deepEqual(projects['bad-newer'].targets, projects['bad-older'].targets);
  assert.equal(projects.mixed.error, BOTH('ssh'));
  assert.deepEqual(projects.mixed.targets, [item('ssh', web1), item('ssh', app1), item('redis', redis[0])]);
  for (const [text, , refusal] of ODD) {
    writeText(w, 'mixed', text);
    const { mixed } = read();
    assert.equal(mixed.error, refusal, text.slice(0, 80));
    assert.deepEqual(mixed.targets.filter(({ raw }) => raw === null || typeof raw !== 'object'), [], text.slice(0, 80));
  }
});

test('ksproxy --interactive shows the targets of a file in the new form, and the error and the entries of one that mixes the forms', async () => {
  const w = await world();
  const ssh = (name, description) => ({
    name, host: `${name}.example.com`, description, allow: ['uptime'],
  });
  writeInventory(w, 'newer', { targets: { ssh: [ssh('web1', 'web box')] } });
  writeInventory(w, 'mixed', { ssh: [ssh('web2', 'left behind')], targets: { ssh: [ssh('web3', 'moved')] } });
  const t = openScreen(w.env, { viaMain: true, size: { columns: 160, rows: 24 } });
  await showing(t, BOTH('ssh'));
  await choose(t, 'newer');
  type(t, ENTER);
  await showing(t, 'web box');
  assert.ok(shown(t).includes('web1'), shown(t));
  type(t, '\u001b');
  await showing(t, 'PROJECT');
  await choose(t, 'mixed');
  type(t, ENTER);
  await showing(t, 'web2');
  assert.ok(shown(t).includes('web3'), shown(t));
  assert.ok(shown(t).includes(BOTH('ssh')), shown(t));
  assert.ok(!shown(t).includes('example.com'), shown(t));
  type(t, 'q');
  assert.equal(await t.done, 0);
});

// init, then the commands on what it wrote.

test('ksproxy init writes the kinds under "targets", and check, list, start and doctor work on that file', async () => {
  const w = await world();
  const file = fileOf(w, null);
  assert.deepEqual(await cli(w, ['init']), { code: 0, out: `wrote ${file} — edit it, then run: ksproxy start\n`, err: '' });
  const written = JSON.parse(fs.readFileSync(file, 'utf8'));
  assert.deepEqual(Object.keys(written), ['targets']);
  assert.deepEqual(Object.keys(written.targets), KINDS.filter((kind) => kind.sample.length > 0).map((kind) => kind.key));
  assert.deepEqual(written, JSON.parse(JSON.stringify(sampleInventory())));
  // Only the place of the kinds is new.
  assert.deepEqual(everythingOf(written), everythingOf(written.targets));

  assert.deepEqual(await cli(w, ['check', 'ssh', 'web1', 'df', '-h']), { code: 0, out: 'ALLOWED by rule: df -h\n', err: '' });
  assert.equal((await cli(w, ['check', 'ssh', 'web1', 'reboot'])).code, 1);
  const names = Object.entries(written.targets).flatMap(([key, entries]) => [`  ${key}`, ...entries.map((entry) => `    ${entry.name}`)]);
  assert.deepEqual(await cli(w, ['list']), { code: 0, out: ['project default', ...names, ''].join('\n'), err: '' });

  const proc = fakeProcess();
  const run = { proc, done: main(['start', '--ssh', 'web1'], w.env, { process: proc }) };
  registerRun(run);
  await ready(run);
  assert.match(proc.stderr.text, rowRe('ssh', 'UP', 'web1', 'production web box +3 rules'));
  const status = await cli(w, ['status']);
  assert.equal(status.code, 0);
  assert.match(status.out, /up +ssh +web1/);
  assert.equal(await stopWith(run), 0);
  const doctor = await cli(w, ['doctor', '--ssh', 'web1']);
  assert.equal(doctor.code, 0, doctor.out);
  assert.match(doctor.out, /ssh +web1 +OK/);
});
