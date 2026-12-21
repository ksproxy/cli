import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { main } from '../src/cli.js';
import { CAN_CHANGE } from '../src/inventory-access.js';
import { PROJECT_KEY, withProject } from '../src/paths.js';
import { callTool } from '../src/tools.js';
import { FOLDER_HOLDS_PROTECTED as HOLDS } from '../src/kinds/local/folder.js';
import { caOf, fakeTls } from './trust-helpers.js';
import {
  cleanupAll, escaped, fakeProcess, launch, makeWorld, ready, stopWith, waitFor,
} from './start-helpers.js';
import { rowRe } from './start-rows.js';
import { tempDir } from './temp.js';

// The extra CA files in ksproxy start and ksproxy start --all: trusted once by the process, before anything opens,
// protected from local targets, and never shown to the agent. Every test gives its own tls module, so the real list of
// CAs of this process is never touched. The home folder of this process is a temporary one, so that a path written
// with ~/ never names the real one.
const savedHome = process.env.HOME;
const home = fs.realpathSync(tempDir('ks-trust-start-home-'));
process.env.HOME = home;
fs.mkdirSync(path.join(home, 'certs'));

const active = new Set();
after(async () => {
  for (const run of active) run.proc.emit('SIGINT');
  await Promise.allSettled([...active].map((run) => run.done));
  cleanupAll();
  if (savedHome === undefined) delete process.env.HOME;
  else process.env.HOME = savedHome;
});

const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const STATE_KEY = ['KSPROXY', 'STATE', 'DIR'].join('_');
const trustLine = (name, written) => `[trust] extra CA: ${name}, until 2049-12-31 (from ${written})`;
// The line of a start that the user can change the inventory of: the first line of stderr, before any [trust] line.
const WARN_LINE = `WARN ${CAN_CHANGE}`;
const OFF_LIMITS = "REFUSED (local infra): ksproxy's own files are off limits";

const inventoryFile = (w, project = null) => (project === null
  ? path.join(w.env[CONFIG_KEY], 'inventory.json')
  : path.join(w.env[CONFIG_KEY], 'projects', `${project}.json`));

function writeInventory(w, project, inventory) {
  fs.mkdirSync(path.dirname(inventoryFile(w, project)), { recursive: true, mode: 0o700 });
  fs.writeFileSync(inventoryFile(w, project), JSON.stringify(inventory));
}

// The world of makeWorld with one local folder, infra, and no ssh server; certs is a folder outside it for CA files.
async function caWorld() {
  const w = await makeWorld({ ssh: [], local: [{}], extraEnv: { NO_COLOR: '1' } });
  delete w.env[PROJECT_KEY];
  w.certs = path.join(w.base, 'certs');
  fs.mkdirSync(w.certs);
  return w;
}

// Adds extraCaFiles to the default inventory of the world.
function nameCas(w, extraCaFiles) {
  const inventory = JSON.parse(fs.readFileSync(inventoryFile(w), 'utf8'));
  writeInventory(w, null, { ...inventory, extraCaFiles });
}

// A CA file with one certificate of the name given: its path and its PEM text.
function caFile(file, name) {
  const pem = caOf(name);
  fs.writeFileSync(file, pem);
  return pem;
}

function startCli(args, w, host = {}) {
  const proc = host.process ?? fakeProcess();
  const run = { proc, done: main(['start', ...args], w.env, { limits: { followMs: 50 }, ...host, process: proc }) };
  active.add(run);
  run.done.then(() => active.delete(run), () => active.delete(run));
  return run;
}

const stateOf = (w, project) => (project === null ? w.env[STATE_KEY] : path.join(w.env[STATE_KEY], 'p', project));
const sessionFolder = (w, project = null) => path.join(stateOf(w, project), 'session');
const readSession = (w, project = null) => JSON.parse(fs.readFileSync(path.join(sessionFolder(w, project), 'session.json'), 'utf8'));

// What the agent can see of a session never holds any of the texts: session.json less the protected lists of its
// local targets, AGENT.md, the list of targets, an answer, and the audit log.
async function assertHidden(w, texts, project = null) {
  const session = readSession(w, project);
  const shown = { ...session, targets: session.targets.map(({ protected: _, ...rest }) => rest) };
  const env = withProject(w.env, project);
  const listed = await callTool('list_targets', {}, env);
  const answer = await callTool('local_exec', { target: 'infra', command: 'cat a.txt' }, env);
  assert.equal(answer.isError, false, answer.text);
  const seen = {
    session: JSON.stringify(shown),
    agentMd: fs.readFileSync(path.join(sessionFolder(w, project), 'AGENT.md'), 'utf8'),
    listed: listed.text,
    answer: answer.text,
    log: fs.readFileSync(path.join(stateOf(w, project), 'logs', 'audit.log'), 'utf8'),
  };
  for (const [where, text] of Object.entries(seen)) {
    for (const hidden of texts) assert.ok(!text.includes(hidden), `${where} shows ${hidden}`);
  }
}

// A link in the folder of infra to the file, which a call through it is refused.
async function assertRefusedThroughLink(w, file, name, env = w.env) {
  fs.symlinkSync(file, path.join(w.proj, name));
  const denied = await callTool('local_exec', { target: 'infra', command: `cat ${name}` }, env);
  assert.equal(denied.isError, true);
  assert.equal(denied.text, OFF_LIMITS);
}

test('start trusts the extra CA files of the inventory once, says so before anything opens, and keeps them from the agent', async () => {
  const w = await caWorld();
  const root = path.join(w.certs, 'proxy-root.pem');
  const pems = { root: caFile(root, 'Proxy Root CA'), home: caFile(path.join(home, 'certs', 'start-root.pem'), 'Home Root CA') };
  nameCas(w, [root, '~/certs/start-root.pem']);
  const fake = fakeTls();
  const run = launch(w, { local: ['infra'] }, { tlsModule: fake });
  await ready(run);

  const err = run.proc.stderr.text;
  const first = `${WARN_LINE}\n${trustLine('Proxy Root CA', root)}\n${trustLine('Home Root CA', '~/certs/start-root.pem')}\n`;
  assert.ok(err.startsWith(first), err);
  assert.ok(err.indexOf('KIND  STATUS') === first.length, err);
  assert.ok(err.search(rowRe('loc', 'UP', 'infra', '.*')) > first.length, err);
  assert.deepEqual(fake.sets, [['DEFAULT CA', pems.root, pems.home]]);
  assert.equal(fake.gets, 1);
  // The system's CAs are read once, for the bundle of psql and mysql, and never set: the default list holds only
  // what it held and the extra CAs.
  assert.equal(fake.systemGets, 1);

  // The files are protected from the local target, and only there may the session name them.
  const homeRoot = path.join(home, 'certs', 'start-root.pem');
  assert.deepEqual(readSession(w).targets[0].protected.slice(0, 2), [root, homeRoot]);
  await assertHidden(w, [root, homeRoot, 'proxy-root', 'start-root', 'Proxy Root CA', 'Home Root CA']);
  await assertRefusedThroughLink(w, root, 'ca-link');
  await assertRefusedThroughLink(w, homeRoot, 'home-link');
  assert.equal(await stopWith(run), 0);
  assert.equal(fake.sets.length, 1);
});

test('start with --extra-ca-file trusts its files after those of the inventory, a file named in both once, and protects them', async () => {
  const w = await caWorld();
  const root = path.join(w.certs, 'proxy-root.pem');
  const flag = path.join(w.certs, 'flag-root.pem');
  const pems = { root: caFile(root, 'Proxy Root CA'), flag: caFile(flag, 'Flag Root CA') };
  nameCas(w, [root]);
  const fake = fakeTls();
  const run = startCli(['--local', 'infra', '--extra-ca-file', flag, `--extra-ca-file=${w.certs}/./proxy-root.pem`], w, { tlsModule: fake });
  await ready(run);
  assert.ok(run.proc.stderr.text.startsWith(`${WARN_LINE}\n${trustLine('Proxy Root CA', root)}\n${trustLine('Flag Root CA', flag)}\n`), run.proc.stderr.text);
  assert.deepEqual(fake.sets, [['DEFAULT CA', pems.root, pems.flag]]);
  // The file of the flag is protected as the inventory's own are, and is never shown to the agent.
  assert.ok(readSession(w).targets[0].protected.includes(flag));
  await assertHidden(w, [root, flag, 'flag-root', 'Flag Root CA']);
  await assertRefusedThroughLink(w, flag, 'flag-link');
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  assert.equal(fake.sets.length, 1);
});

// A made-up name with a C1 control and a bidi override in it, which a terminal would act on, and the same name as the
// [trust] line shows it, each of the two written as its code.
const TRICKY = 'Proxy\u009b Root‮ CA';
const TRICKY_SHOWN = 'Proxy\\u009b Root\\u202e CA';
const UNSAFE = /[\u009b‮]/;

test('start cleans each [trust] line for the terminal: a control character in the name of a certificate is shown as its code', async () => {
  const w = await caWorld();
  const root = path.join(w.certs, 'proxy-root.pem');
  caFile(root, TRICKY);
  nameCas(w, [root]);
  const run = launch(w, { local: ['infra'] }, { tlsModule: fakeTls() });
  await ready(run);
  const err = run.proc.stderr.text;
  assert.ok(err.startsWith(`${WARN_LINE}\n${trustLine(TRICKY_SHOWN, root)}\n`), err);
  assert.equal(UNSAFE.test(err), false, err);
  assert.equal(await stopWith(run), 0);
});

test('a bad extra CA file stops start before anything opens, with its text', async () => {
  const w = await caWorld();
  const missing = path.join(w.certs, 'missing.pem');
  nameCas(w, [missing]);
  const fake = fakeTls();
  const run = launch(w, { local: ['infra'] }, { tlsModule: fake });
  assert.equal(await run.done, 1);
  assert.equal(run.proc.stderr.text, `${WARN_LINE}\nextra CA file ${missing}: cannot be read\n`);
  assert.equal(run.proc.stdout.text, '');
  assert.equal(fs.existsSync(w.env[STATE_KEY]), false, 'nothing of a session is written');
  assert.deepEqual(fake.sets, []);

  // The same for a file of the flag, with the inventory's own file good.
  const good = path.join(w.certs, 'proxy-root.pem');
  caFile(good, 'Proxy Root CA');
  nameCas(w, [good]);
  const empty = path.join(w.certs, 'empty.pem');
  fs.writeFileSync(empty, '');
  const flagged = startCli(['--local', 'infra', '--extra-ca-file', empty], w, { tlsModule: fake });
  assert.equal(await flagged.done, 1);
  assert.equal(flagged.proc.stderr.text, `${WARN_LINE}\nextra CA file ${empty}: holds no certificate\n`);
  assert.equal(fs.existsSync(w.env[STATE_KEY]), false);
  assert.deepEqual(fake.sets, []);
});

test('a Node without setDefaultCACertificates stops start before anything opens, after the lines of the files', async () => {
  const w = await caWorld();
  const root = path.join(w.certs, 'proxy-root.pem');
  caFile(root, 'Proxy Root CA');
  nameCas(w, [root]);
  const run = launch(w, { local: ['infra'] }, { tlsModule: { getCACertificates: () => [] } });
  assert.equal(await run.done, 1);
  assert.equal(run.proc.stderr.text, `${WARN_LINE}\n${trustLine('Proxy Root CA', root)}\nextra CA files need Node 24.5 or later\n`);
  assert.equal(fs.existsSync(w.env[STATE_KEY]), false);
});

test('a system store that cannot be read stops start before anything opens, after the lines of the files, with its reason', async () => {
  const w = await caWorld();
  const root = path.join(w.certs, 'proxy-root.pem');
  caFile(root, 'Proxy Root CA');
  nameCas(w, [root]);
  const fake = fakeTls();
  const read = fake.getCACertificates;
  fake.getCACertificates = (type) => {
    if (type === 'system') throw new Error('the trust store could not be opened');
    return read(type);
  };
  const run = launch(w, { local: ['infra'] }, { tlsModule: fake });
  assert.equal(await run.done, 1);
  assert.equal(
    run.proc.stderr.text,
    `${WARN_LINE}\n${trustLine('Proxy Root CA', root)}\nthe system's CAs could not be read for the bundle of psql and mysql: the trust store could not be opened\n`,
  );
  assert.equal(run.proc.stdout.text, '');
  assert.equal(fs.existsSync(w.env[STATE_KEY]), false, 'nothing of a session is written');
});

test('an error of the tls module that is not a TrustError is not hidden: start rejects with it, nothing opened', async () => {
  const w = await caWorld();
  const root = path.join(w.certs, 'proxy-root.pem');
  caFile(root, 'Proxy Root CA');
  nameCas(w, [root]);
  const broken = {
    getCACertificates: () => [],
    setDefaultCACertificates: () => {
      throw new Error('the list was refused');
    },
  };
  const run = launch(w, { local: ['infra'] }, { tlsModule: broken });
  await assert.rejects(run.done, { message: 'the list was refused' });
  assert.equal(fs.existsSync(w.env[STATE_KEY]), false);
});

test('a local folder that holds an extra CA file of the inventory or of the flag is not opened', async () => {
  const w = await caWorld();
  const inside = path.join(w.proj, 'proxy-root.pem');
  caFile(inside, 'Proxy Root CA');
  nameCas(w, [inside]);
  const run = launch(w, { local: ['infra'] }, { tlsModule: fakeTls() });
  assert.equal(await run.done, 1);
  assert.match(run.proc.stderr.text, rowRe('loc', 'SKIPPED', 'infra', `a repo +${escaped(HOLDS)}`));
  assert.match(run.proc.stderr.text, /nothing could be opened\n$/);

  nameCas(w, undefined);
  const flagged = startCli(['--local', 'infra', `--extra-ca-file=${inside}`], w, { tlsModule: fakeTls() });
  assert.equal(await flagged.done, 1);
  assert.match(flagged.proc.stderr.text, rowRe('loc', 'SKIPPED', 'infra', `a repo +${escaped(HOLDS)}`));
});

// Two projects, shop and ops, each with a local folder infra of its own, in the world given.
function twoProjects(w, cas) {
  for (const who of ['shop', 'ops']) {
    const cwd = path.join(w.base, `proj-${who}`);
    fs.mkdirSync(cwd);
    fs.writeFileSync(path.join(cwd, 'a.txt'), `${who} files\n`);
    writeInventory(w, who, { local: [{ name: 'infra', cwd, allow: ['cat *'] }], extraCaFiles: cas[who] });
  }
}

// A host that runs starts in one process runs the start of each project in it, at different times, with host.extraCasMore:
// each adds the CAs of its own files to those that are there, which then count for every project that runs in it.
const SCREEN_LINE = '[trust] these CAs count for every project that runs in this screen';
const screenStart = (w, project, fake) => launch({ env: withProject(w.env, project) }, { local: ['infra'] }, { tlsModule: fake, extraCasMore: true });
const bundleOf = (w, project) => fs.readFileSync(path.join(sessionFolder(w, project), 'extra-ca-bundle.pem'), 'utf8');
const lines = (...texts) => texts.map((text) => (text.endsWith('\n') ? text : `${text}\n`)).join('');

test('starts in one process with host.extraCasMore: a later start adds its CAs after those of the earlier one, says so, and writes the bundle of its own CAs', async () => {
  const w = await caWorld();
  const files = Object.fromEntries(['shared', 'shop', 'ops'].map((name) => [name, path.join(w.certs, `${name}-root.pem`)]));
  const pems = Object.fromEntries(Object.entries(files).map(([name, file]) => [name, caFile(file, `${name} CA`)]));
  twoProjects(w, { shop: [files.shared, files.shop], ops: [`${w.certs}/./shared-root.pem`, files.ops] });
  const fake = fakeTls();
  const shop = screenStart(w, 'shop', fake);
  await ready(shop);
  assert.ok(shop.proc.stderr.text.startsWith(lines(WARN_LINE, trustLine('shared CA', files.shared), trustLine('shop CA', files.shop), SCREEN_LINE)), shop.proc.stderr.text);
  const ops = screenStart(w, 'ops', fake);
  await ready(ops);
  assert.ok(ops.proc.stderr.text.startsWith(lines(WARN_LINE, trustLine('shared CA', `${w.certs}/./shared-root.pem`), trustLine('ops CA', files.ops), SCREEN_LINE)), ops.proc.stderr.text);
  // The shared CA is not added again, and that of ops comes after those of shop: both count for both projects now.
  assert.deepEqual(fake.sets, [['DEFAULT CA', pems.shared, pems.shop], ['DEFAULT CA', pems.shared, pems.shop, pems.ops]]);
  // Each bundle for psql and mysql is the one that a start of its project alone writes: the default CAs of before the
  // first step, the system's CAs and the CAs of its own files.
  assert.equal(bundleOf(w, 'shop'), lines('DEFAULT CA', 'SYSTEM CA', pems.shared, pems.shop));
  assert.equal(bundleOf(w, 'ops'), lines('DEFAULT CA', 'SYSTEM CA', pems.shared, pems.ops));
  assert.equal(await stopWith(ops), 0);
  assert.equal(await stopWith(shop), 0);
  assert.equal(fake.sets.length, 2);
});

test('a later start with host.extraCasMore whose extra CA file is bad stops before anything opens, and the CAs of the earlier start stay as they were', async () => {
  const w = await caWorld();
  const good = path.join(w.certs, 'proxy-root.pem');
  const pem = caFile(good, 'Proxy Root CA');
  const missing = path.join(w.certs, 'missing.pem');
  twoProjects(w, { shop: [good], ops: [missing] });
  const fake = fakeTls();
  const shop = screenStart(w, 'shop', fake);
  await ready(shop);
  const ops = screenStart(w, 'ops', fake);
  assert.equal(await ops.done, 1);
  assert.equal(ops.proc.stderr.text, `${WARN_LINE}\nextra CA file ${missing}: cannot be read\n`);
  assert.equal(fs.existsSync(stateOf(w, 'ops')), false);
  assert.deepEqual(fake.sets, [['DEFAULT CA', pem]]);
  assert.deepEqual(fake.current, ['DEFAULT CA', pem]);
  assert.equal(await stopWith(shop), 0);
});

test('a start with host.extraCasMore whose read of the system CAs fails after its CAs were added says the [trust] line of such a host, then the reason, and stops', async () => {
  const w = await caWorld();
  const files = Object.fromEntries(['shop', 'ops'].map((name) => [name, path.join(w.certs, `${name}-root.pem`)]));
  const pems = Object.fromEntries(Object.entries(files).map(([name, file]) => [name, caFile(file, `${name} CA`)]));
  twoProjects(w, { shop: [files.shop], ops: [files.ops] });
  const fake = fakeTls();
  const read = fake.getCACertificates;
  fake.getCACertificates = (type) => {
    if (type === 'system') throw new Error('the trust store could not be opened');
    return read(type);
  };
  const failed = "the system's CAs could not be read for the bundle of psql and mysql: the trust store could not be opened";
  // The first step: its CAs are in the list, so they count for every project that runs in this screen, though the
  // start stops.
  const shop = screenStart(w, 'shop', fake);
  assert.equal(await shop.done, 1);
  assert.equal(shop.proc.stderr.text, lines(WARN_LINE, trustLine('shop CA', files.shop), SCREEN_LINE, failed));
  assert.equal(fs.existsSync(stateOf(w, 'shop')), false);
  // A later step: the same, with its CAs added after those of the first.
  const ops = screenStart(w, 'ops', fake);
  assert.equal(await ops.done, 1);
  assert.equal(ops.proc.stderr.text, lines(WARN_LINE, trustLine('ops CA', files.ops), SCREEN_LINE, failed));
  assert.equal(fs.existsSync(stateOf(w, 'ops')), false);
  assert.deepEqual(fake.sets, [['DEFAULT CA', pems.shop], ['DEFAULT CA', pems.shop, pems.ops]]);
});

test('a start with host.extraCasMore and no extra CA file trusts nothing and says no [trust] line', async () => {
  const w = await caWorld();
  twoProjects(w, { shop: undefined, ops: undefined });
  const fake = fakeTls();
  const shop = screenStart(w, 'shop', fake);
  await ready(shop);
  assert.ok(!shop.proc.stderr.text.includes('[trust]'), shop.proc.stderr.text);
  assert.equal(fs.existsSync(path.join(sessionFolder(w, 'shop'), 'extra-ca-bundle.pem')), false);
  assert.deepEqual(fake.sets, []);
  assert.equal(await stopWith(shop), 0);
});

test('without host.extraCasMore a second start in one process still refuses a second set of extra CAs, as before', async () => {
  const w = await caWorld();
  const files = Object.fromEntries(['shop', 'ops'].map((name) => [name, path.join(w.certs, `${name}-root.pem`)]));
  const pems = Object.fromEntries(Object.entries(files).map(([name, file]) => [name, caFile(file, `${name} CA`)]));
  twoProjects(w, { shop: [files.shop], ops: [files.ops] });
  const fake = fakeTls();
  const shop = launch({ env: withProject(w.env, 'shop') }, { local: ['infra'] }, { tlsModule: fake });
  await ready(shop);
  assert.ok(!shop.proc.stderr.text.includes(SCREEN_LINE), shop.proc.stderr.text);
  const ops = launch({ env: withProject(w.env, 'ops') }, { local: ['infra'] }, { tlsModule: fake });
  assert.equal(await ops.done, 1);
  assert.equal(ops.proc.stderr.text, lines(WARN_LINE, trustLine('ops CA', files.ops), 'extra CAs were already set'));
  assert.equal(fs.existsSync(stateOf(w, 'ops')), false);
  assert.deepEqual(fake.sets, [['DEFAULT CA', pems.shop]]);
  assert.equal(await stopWith(shop), 0);
});

test('start --all trusts the files of every project and of the flag once, before any session, and no start sets them again', async () => {
  const w = await caWorld();
  const files = Object.fromEntries(['shared', 'shop', 'ops', 'flag'].map((name) => [name, path.join(w.certs, `${name}-root.pem`)]));
  const pems = Object.fromEntries(Object.entries(files).map(([name, file]) => [name, caFile(file, `${name} CA`)]));
  twoProjects(w, { shop: [files.shared, files.shop], ops: [`${w.certs}/./shared-root.pem`, files.ops] });
  const fake = fakeTls();
  const run = startCli(['--project', 'shop,ops', '--all', '--extra-ca-file', files.flag], w, { tlsModule: fake });
  await waitFor(() => ['shop', 'ops'].every((name) => run.proc.stdout.text.includes(`[${name}] Leave this running`)), 20000, 'both sessions');

  assert.deepEqual(fake.sets, [['DEFAULT CA', pems.shared, pems.shop, pems.ops, pems.flag]]);
  assert.equal(fake.gets, 1);
  assert.equal(fake.systemGets, 1);
  const lines = run.proc.stderr.text.split('\n');
  const said = [
    trustLine('shared CA', files.shared), trustLine('shop CA', files.shop), trustLine('ops CA', files.ops), trustLine('flag CA', files.flag),
  ];
  assert.equal(lines[0], WARN_LINE);
  assert.equal(lines.filter((l) => l === WARN_LINE).length, 1, 'the WARN line is said once for the whole start');
  assert.deepEqual(lines.slice(1, 5), said);
  for (const line of said) assert.equal(lines.filter((l) => l.endsWith(line.slice('[trust] '.length))).length, 1, line);

  // Each project protects the files of both projects and of the flag, and shows none of them to the agent.
  for (const project of ['shop', 'ops']) {
    const { protected: kept } = readSession(w, project).targets[0];
    for (const file of Object.values(files)) assert.ok(kept.includes(file), `${project} protects ${file}`);
    await assertHidden(w, [...Object.values(files), 'shared-root', 'flag CA'], project);
  }
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  assert.equal(fake.sets.length, 1);
});

test('a start of several projects cleans each [trust] line for the terminal as start does', async () => {
  const w = await caWorld();
  const root = path.join(w.certs, 'proxy-root.pem');
  caFile(root, TRICKY);
  twoProjects(w, { shop: [root], ops: undefined });
  const run = startCli(['--project', 'shop,ops', '--all'], w, { tlsModule: fakeTls() });
  await waitFor(() => ['shop', 'ops'].every((name) => run.proc.stdout.text.includes(`[${name}] Leave this running`)), 20000, 'both sessions');
  const err = run.proc.stderr.text;
  assert.ok(err.startsWith(`${WARN_LINE}\n${trustLine(TRICKY_SHOWN, root)}\n`), err);
  assert.equal(UNSAFE.test(err), false, err);
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
});

test('a bad extra CA file of one project stops start --all before any session opens', async () => {
  const w = await caWorld();
  const good = path.join(w.certs, 'proxy-root.pem');
  caFile(good, 'Proxy Root CA');
  const missing = path.join(w.certs, 'missing.pem');
  twoProjects(w, { shop: [good], ops: [missing] });
  const fake = fakeTls();
  const run = startCli(['--project', 'shop,ops', '--all'], w, { tlsModule: fake });
  assert.equal(await run.done, 1);
  assert.equal(run.proc.stderr.text, `${WARN_LINE}\nextra CA file ${missing}: cannot be read\n`);
  assert.equal(run.proc.stdout.text, '');
  assert.deepEqual(fake.sets, []);
  for (const project of ['shop', 'ops']) assert.equal(fs.existsSync(stateOf(w, project)), false, project);
});
