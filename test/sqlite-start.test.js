import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { main } from '../src/cli.js';
import { NO_CERTIFICATE_WHY } from '../src/start.js';
import { callTool } from '../src/tools.js';
import { CAPITALS_WARNING } from '../src/kinds/engines/sql.js';
import {
  alive, cleanupAll, escaped, fakeProcess, launch, makeWorld, ready, stopWith, waitFor,
} from './start-helpers.js';
import { NO_LATE_OPENING, openingsOf, rowRe } from './start-rows.js';
import {
  FIXED, SQLITE3_KEY, STATE_KEY, CONFIG_KEY, VERSION_ARGS, steering, writeWrapper,
} from './sqlite-helpers.js';

// A real start, and a real doctor, of sqlite targets: a file on this machine read by the stand-in sqlite3, and a file
// on a server read through the fake ssh in run mode, which runs a second stand-in in place of the word sqlite3. Each
// stand-in records its arguments and its standard input in its own folder.

const key = (name) => ['KSPROXY', name].join('_');
const LOG_KEY = key('FAKE_SSH_LOG');
const PID_KEY = key('FAKE_SSH_PID_LOG');
const PROGRAM_KEY = key('FAKE_SSH_RUN_PROGRAM');
const HEALTH_KEY = key('HEALTH_MS');
const PROJECT_KEY = key('PROJECT');

after(() => cleanupAll());

const JUMP = 'ssh -i .ssh/app_key opsuser@192.0.2.10';
const ROUTE_PARTS = ['bastion1', 'app_key', 'opsuser', '192.0.2.10'];
const REMOTE_FILE = '/srv/shop/shop.db';
const ALLOW = ['select count(\\*) from orders', 'select 1', 'regex(select .*)'];
const there = (extra = {}) => ({
  name: 'there', file: REMOTE_FILE, description: 'shop data on web1', allow: ALLOW, tunnel: { host: 'bastion1', jumps: [JUMP] }, ...extra,
});

// A world with two stand-ins: server (run by the fake ssh) and here (the sqlite3 of this machine), and a database file
// of this machine.
async function sqliteWorld(sqlite) {
  const w = await makeWorld({ ssh: [], extraEnv: { [HEALTH_KEY]: '600000', NO_COLOR: '1' } });
  w.server = steering(path.join(w.base, 'server-ctl'));
  w.here = steering(path.join(w.base, 'here-ctl'));
  w.env[PROGRAM_KEY] = writeWrapper(path.join(w.base, 'server-bin', 'sqlite3'), w.server.ctl);
  w.env[SQLITE3_KEY] = writeWrapper(path.join(w.base, 'bin', 'sqlite3'), w.here.ctl);
  w.log = path.join(w.base, 'ssh.log');
  w.env[LOG_KEY] = w.log;
  w.env[PID_KEY] = path.join(w.base, 'pids');
  w.file = path.join(w.base, 'data', 'local.db');
  fs.mkdirSync(path.dirname(w.file));
  fs.writeFileSync(w.file, 'made-up database bytes\n');
  writeInventory(w, sqlite(w));
  return w;
}

function writeInventory(w, sqlite) {
  const file = path.join(w.env[CONFIG_KEY], 'inventory.json');
  const raw = JSON.parse(fs.readFileSync(file, 'utf8'));
  fs.writeFileSync(file, JSON.stringify({ ...raw, sqlite }));
}

const logged = (w) => (fs.existsSync(w.log) ? fs.readFileSync(w.log, 'utf8').trim().split('\n').map((l) => JSON.parse(l)) : []);
const runLines = (w) => logged(w).filter((argv) => argv[0] === '-F' && argv[1] === '/dev/null');
const auditEntries = (w) => fs.readFileSync(w.auditLog, 'utf8').trim().split('\n').map((l) => JSON.parse(l));
const said = (w, event) => auditEntries(w).filter((e) => e.event === event).map((e) => `${e.target} ${e.message ?? ''}`.trim());
const pids = (w) => (fs.existsSync(w.env[PID_KEY]) ? fs.readFileSync(w.env[PID_KEY], 'utf8').trim().split('\n').filter(Boolean).map(Number) : []);
const noChildLeft = (w) => waitFor(() => pids(w).every((pid) => !alive(pid)), 10000, 'every run to end');

function filesUnder(dir) {
  return fs.readdirSync(dir, { withFileTypes: true }).flatMap((item) => {
    const full = path.join(dir, item.name);
    if (item.isDirectory()) return filesUnder(full);
    return item.isFile() ? [full] : [];
  });
}

test('start opens a file here and a file on a server; each call gives the statement to sqlite3 on its standard input only', async () => {
  const w = await sqliteWorld((world) => [{ name: 'here', file: world.file, allow: ALLOW }, there()]);
  const run = launch(w, { all: true }, { limits: NO_LATE_OPENING });
  await ready(run);
  try {
    const lines = run.proc.stderr.text;
    // The file here opens fast: no OPENING row. The target with a route shows one at once, with its description and
    // not the connection, which only the audit log keeps.
    assert.deepEqual(openingsOf(w.auditLog, 'here'), [`${w.file}, read-only`]);
    assert.doesNotMatch(lines, rowRe('sqlt', 'OPENING', 'here'));
    assert.match(lines, rowRe('sqlt', 'OPENING', 'there', 'shop data on web1'));
    assert.deepEqual(openingsOf(w.auditLog, 'there'), ['/srv/shop/shop.db, read-only, through bastion1, then 1 jump']);
    assert.doesNotMatch(lines, /bastion1|\/srv\/shop/);
    assert.match(lines, rowRe('sqlt', 'UP', 'here', '3 rules'));
    assert.match(lines, rowRe('sqlt', 'UP', 'there', 'shop data on web1 +3 rules'));
    assert.equal(lines.includes(NO_CERTIFICATE_WHY), false);
    // The trial on the server: the version, then select 1, each one run of the fake ssh.
    assert.deepEqual(w.server.calls().map((c) => [c.argv, c.stdin]), [[VERSION_ARGS, ''], [[...FIXED, '-readonly', REMOTE_FILE], 'select 1']]);
    assert.equal(runLines(w).length, 2);
    // Here: the version at open.
    assert.deepEqual(w.here.calls().map((c) => c.argv), [VERSION_ARGS]);

    const statement = "select count(*) from orders\nwhere note = 'a;b $(id) `id`'";
    for (const name of ['here', 'there']) {
      const answer = await callTool('sqlite_query', { target: name, query: statement }, w.env);
      assert.equal(answer.text, 'exit code: 0\n--- stdout ---\n1', name);
    }
    const local = w.here.calls().at(-1);
    assert.deepEqual([local.argv, local.stdin, local.stdinKind], [[...FIXED, '-readonly', w.file], statement, 'pipe']);
    const remote = w.server.calls().at(-1);
    assert.deepEqual([remote.argv, remote.stdin, remote.stdinKind], [[...FIXED, '-readonly', REMOTE_FILE], statement, 'pipe']);
    // The command line of the run holds the words of the kind and of the inventory only.
    const last = runLines(w).at(-1);
    assert.equal(last.at(-1), `ssh -T -e none -o BatchMode=yes -o LogLevel=ERROR -i .ssh/app_key -o ConnectTimeout=10 opsuser@192.0.2.10 -- sqlite3 ${[...FIXED, '-readonly', REMOTE_FILE].join(' ')}`);
    for (const argv of runLines(w)) {
      for (const part of ['note', '$(id)', 'orders', 'select']) assert.equal(JSON.stringify(argv).includes(part), false, part);
    }

    // A refusal runs nothing: a second line that is a command of the client.
    const before = w.server.calls().length;
    const refused = await callTool('sqlite_query', { target: 'there', query: 'select 1\n.shell id' }, w.env);
    assert.equal(refused.isError, true);
    assert.equal(refused.text, 'REFUSED (sqlite there): a line that starts with "." is a command of the sqlite3 client, which is one line: a statement that holds one may hold no other line');
    assert.equal(w.server.calls().length, before);
    const write = await callTool('sqlite_query', { target: 'here', query: 'delete from orders' }, w.env);
    assert.equal(write.text, 'REFUSED (sqlite here): "delete" can change data or the schema, and this target is read-only');

    // Nothing of the route reaches the agent.
    const answers = [await callTool('list_targets', {}, w.env), refused, write];
    const files = filesUnder(w.sessionDir).map((name) => fs.readFileSync(name, 'utf8'));
    for (const text of [...files, ...answers.map((a) => a.text)]) {
      for (const part of [...ROUTE_PARTS, 'tunnel']) assert.ok(!text.includes(part), `${part} in ${text}`);
    }
    assert.match(answers[0].text, /"name": "there"/);
  } finally {
    await stopWith(run);
  }
  await noChildLeft(w);
});

test('block: a blocked statement stops in a call here and on a server and in ksproxy check, and sqlite3 never runs for it', async () => {
  const block = ['delete ...', 'regex(.*secret.*)'];
  // On the server, a third rule with capitals, which blocks no bare word: start and check warn for it.
  const w = await sqliteWorld((world) => [{ name: 'here', file: world.file, allow: [...ALLOW, 'delete ...'], readOnly: false, block }, there({ block: [...block, 'regex(.*DROP.*)'] })]);
  const blockedText = (n) => `blocked for this target by the rule block[${n}]: ${block[n]}`;
  const check = async (name, statement) => {
    const proc = fakeProcess();
    const code = await main(['check', 'sqlite', name, statement], w.env, { process: proc });
    // The last warning line: allow[2] is a wide pattern on both targets.
    return [code, proc.stdout.text.trim(), proc.stderr.text.trim().split('\n').at(-1)];
  };
  assert.deepEqual(await check('here', 'delete from orders'), [1, `DENIED: ${blockedText(0)}`, 'WARNING: sqlite "here": allow[3]: this rule never allows anything: block[0] blocks every command it matches']);
  assert.deepEqual(await check('there', "select 'secret'"), [1, `DENIED: ${blockedText(1)}`, `WARNING: sqlite "there": block[2]: ${CAPITALS_WARNING}`]);
  assert.deepEqual((await check('there', 'select 1')).slice(0, 2), [0, 'ALLOWED by rule: select 1']);
  const run = launch(w, { all: true });
  await ready(run);
  try {
    assert.match(run.proc.stderr.text, rowRe('sqlt', 'WARN', 'there', `block\\[2\\]: ${escaped(CAPITALS_WARNING)}`));
    const here = w.here.calls().length;
    const server = w.server.calls().length;
    for (const [name, query, n] of [['here', 'DELETE FROM orders', 0], ['here', "select 'secret'", 1], ['there', 'delete from orders', 0], ['there', 'select secret from t', 1]]) {
      const answer = await callTool('sqlite_query', { target: name, query }, w.env);
      assert.deepEqual(answer, { text: `REFUSED (sqlite ${name}): ${blockedText(n)}`, isError: true }, query);
    }
    assert.equal(w.here.calls().length, here, 'sqlite3 did not run here');
    assert.equal(w.server.calls().length, server, 'sqlite3 did not run on the server');
    const notes = fs.readFileSync(path.join(w.sessionDir, 'AGENT.md'), 'utf8');
    assert.equal(notes.split('- Blocked statements: delete ...; regex(.*secret.*) (refused whatever is allowed, and never sent to a reviewer)').length, 2);
    assert.equal(notes.split('- Blocked statements: delete ...; regex(.*secret.*); regex(.*DROP.*) (refused whatever is allowed, and never sent to a reviewer)').length, 2);
  } finally {
    await stopWith(run);
  }
  assert.deepEqual(auditEntries(w).filter((e) => e.event === 'call').map((e) => e.short), ['blocked', 'blocked', 'blocked', 'blocked']);
  await noChildLeft(w);
});

test('start: a file here swapped for a link to a protected path after start is refused at the next call, and nothing runs', async () => {
  const w = await sqliteWorld((world) => [{ name: 'here', file: world.file, allow: ALLOW }]);
  const run = launch(w, { all: true });
  await ready(run);
  try {
    const first = await callTool('sqlite_query', { target: 'here', query: 'select 1' }, w.env);
    assert.equal(first.text, 'exit code: 0\n--- stdout ---\n1');
    const ran = w.here.calls().length;
    fs.rmSync(w.file);
    fs.symlinkSync(path.join(w.sessionDir, 'session.json'), w.file);
    const refused = await callTool('sqlite_query', { target: 'here', query: 'select 1' }, w.env);
    assert.equal(refused.isError, true);
    assert.equal(refused.text, "REFUSED (sqlite here): ksproxy's own files are off limits");
    assert.equal(w.here.calls().length, ran, 'sqlite3 did not run');
    const entry = auditEntries(w).filter((e) => e.event === 'call').at(-1);
    assert.deepEqual([entry.decision, entry.reason, entry.short], ['refused', "ksproxy's own files are off limits", 'ksproxy files']);
  } finally {
    await stopWith(run);
  }
});

test('start: the health check says why the guard refuses a file here in the DOWN line, and UP once the file is plain again', async () => {
  const w = await sqliteWorld((world) => [{ name: 'here', file: world.file, allow: ALLOW }]);
  w.env[HEALTH_KEY] = '100';
  fs.mkdirSync(w.env[STATE_KEY], { recursive: true });
  const inState = path.join(w.env[STATE_KEY], 'audit.db');
  fs.writeFileSync(inState, 'x');
  const run = launch(w, { all: true });
  await ready(run);
  try {
    fs.renameSync(w.file, `${w.file}.kept`);
    fs.symlinkSync(inState, w.file);
    await waitFor(() => /sqlt +here +DOWN +ksproxy's own files are off limits\n/.test(run.proc.stderr.text), 10000, 'the DOWN line');
    fs.rmSync(w.file);
    fs.renameSync(`${w.file}.kept`, w.file);
    await waitFor(() => /sqlt +here +UP +select 1 answers again\n/.test(run.proc.stderr.text), 10000, 'the UP line');
    assert.ok(!/did not answer/.test(run.proc.stderr.text), run.proc.stderr.text);
  } finally {
    await stopWith(run);
  }
});

test('start: a call on the server that the time limit stops says so first, with no stderr, and its run ends', async () => {
  const w = await sqliteWorld(() => [there()]);
  const run = launch(w, { all: true });
  await ready(run);
  try {
    w.server.reply({ run: { hold: true } });
    const answer = await callTool('sqlite_query', { target: 'there', query: 'select 1', timeout_seconds: 1 }, w.env);
    assert.equal(answer.isError, true);
    assert.equal(answer.text, 'timed out after 1s');
    const pid = w.server.pid();
    await waitFor(() => !alive(pid), 10000, 'the stopped sqlite3 to end');
  } finally {
    await stopWith(run);
  }
  await noChildLeft(w);
});

test('start skips a server without sqlite3, a server with an old one, and a file of this machine inside the state folder', async () => {
  const inState = (world) => path.join(world.env[STATE_KEY], 'audit.db');
  const w = await sqliteWorld((world) => [there(), { name: 'mine', file: inState(world), allow: ALLOW }]);
  delete w.env[PROGRAM_KEY];
  const first = launch(w, { all: true });
  assert.equal(await first.done, 1);
  assert.deepEqual(said(w, 'target_skipped'), ['there sqlite3 was not found on the server', "mine ksproxy's own files are off limits"]);
  // Nothing ran for the file inside the state folder.
  assert.deepEqual(w.here.calls(), []);
  await noChildLeft(w);

  const old = await sqliteWorld(() => [there()]);
  old.server.reply({ version: { stdout: '3.31.1 2020-01-27 x\n' } });
  const second = launch(old, { all: true });
  assert.equal(await second.done, 1);
  assert.deepEqual(said(old, 'target_skipped'), ['there sqlite3 3.37 or later is needed for -safe (found 3.31.1)']);
  assert.deepEqual(old.server.calls().map((c) => c.argv), [VERSION_ARGS]);
  await noChildLeft(old);
});

// doctor of one project, from the command line.
async function doctorOf(w, args) {
  const proc = fakeProcess();
  const code = await main(['doctor', ...args], w.env, { process: proc });
  return { code, out: proc.stdout.text };
}

function writeProject(w, project, sqlite) {
  const dir = path.join(w.env[CONFIG_KEY], 'projects');
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  fs.writeFileSync(path.join(dir, `${project}.json`), JSON.stringify({ sqlite }));
}

test('doctor checks each sqlite target as start opens it, and says why one fails', async () => {
  const w = await sqliteWorld(() => []);
  delete w.env[PROJECT_KEY];
  const inState = path.join(w.env[STATE_KEY], 'p', 'shop', 'x.db');
  writeProject(w, 'shop', [{ name: 'here', file: w.file }, there(), { name: 'mine', file: inState }]);
  const out = await doctorOf(w, ['--project', 'shop']);
  assert.equal(out.code, 1, out.out);
  assert.match(out.out, /sqlt +here +OK +select 1 answered$/m);
  assert.match(out.out, /sqlt +there +OK +select 1 answered$/m);
  assert.match(out.out, /sqlt +mine +FAIL +ksproxy's own files are off limits$/m);
  assert.match(out.out, /2 of 3 targets OK/);
  // On the server: the trial (the version, select 1) and the check after open (the version, select 1).
  assert.deepEqual(w.server.calls().map((c) => c.argv[c.argv.length - 1]), ['--version', REMOTE_FILE, '--version', REMOTE_FILE]);
  await noChildLeft(w);

  w.server.reply({ version: { stdout: '3.36.0 2021-06-18 x\n' } });
  w.here.reply({ run: { stdout: '', stderr: 'Error: unable to open database file\n', code: 1 } });
  const failed = await doctorOf(w, ['--project', 'shop', 'here', 'there']);
  assert.equal(failed.code, 1);
  assert.match(failed.out, /sqlt +here +FAIL +Error: unable to open database file$/m);
  assert.match(failed.out, /sqlt +there +FAIL +sqlite3 3\.37 or later is needed for -safe \(found 3\.36\.0\)$/m);
  await noChildLeft(w);
});
