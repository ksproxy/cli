import test, { after, afterEach } from 'node:test';
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { main } from '../src/cli/cli.js';
import { run } from '../src/server/exec.js';
import { openStream } from '../src/kinds/engines/tunnel.js';
import { connectStdio } from '../src/kinds/engines/mcp-client.js';
import { openCluster, closeCluster } from '../src/kinds/kubernetes/cluster.js';
import { openForwardProxy, closeForwardProxy } from '../src/kinds/kubernetes/forward.js';
import localKind from '../src/kinds/local/index.js';
import { localFolderProblem } from '../src/kinds/local/folder.js';
import { closeMaster, openMaster } from '../src/kinds/ssh/master.js';
import { openBrowser } from '../src/kinds/mcp/browser-login.js';
import {
  bornOf, commandLine, machineMark, processStartTime,
} from '../src/server/session.js';
import {
  endLeftovers, endListed, noted, openList,
} from '../src/start/started.js';
import {
  alive, cleanupAll, fakeKubectl, fakeProcess, fakeSsh, freePorts, launch, makeWorld, ready, stillRuns, stopWith, waitFor,
} from './start-helpers.js';
import { tempDir } from './temp.js';

const BIN = fileURLToPath(new URL('../bin/ksproxy.js', import.meta.url));
const STARTED = fileURLToPath(new URL('../src/start/started.js', import.meta.url));
const STAND_IN = fileURLToPath(new URL('./fixtures/mcp-server.js', import.meta.url));
const STATE_KEY = ['KSPROXY', 'STATE', 'DIR'].join('_');
const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const MASTER_KEY = ['KSPROXY', 'FAKE', 'SSH', 'MASTER', 'PROCESS'].join('_');

// Every program that a test started or that was started for it, killed at the end when a test left one.
const pids = new Set();
afterEach(() => endListed());
after(() => {
  for (const pid of pids) {
    try {
      process.kill(pid, 'SIGKILL');
    } catch {
      // gone
    }
  }
  cleanupAll();
});

const newEnv = () => ({ ...process.env, [STATE_KEY]: path.join(fs.realpathSync(tempDir('ks-started-')), 'st') });
const startedDir = (env) => path.join(env[STATE_KEY], 'started');
const files = (env) => (fs.existsSync(startedDir(env)) ? fs.readdirSync(startedDir(env)).sort() : []);
const listed = (env) => files(env).flatMap((name) => JSON.parse(fs.readFileSync(path.join(startedDir(env), name), 'utf8')).programs);
const deadPid = () => spawnSync(process.execPath, ['-e', '']).pid;
// Numbers for a program that a test only notes. No system gives them to a process (Linux stops at 4194304, macOS at
// 99999), so the SIGKILL of endListed reaches nothing.
const FIRST = 2 ** 30;
const SECOND = FIRST + 1;

// A program that waits. group: it leads a process group. ignore: SIGTERM does not end it. words: the end of its command
// line. Gives its pid once it runs.
async function sleeper({ group = true, ignore = false, words = [] } = {}) {
  const code = `${ignore ? "process.on('SIGTERM', () => {});" : ''}process.stdout.write('up\\n'); setTimeout(() => {}, 600000);`;
  const child = spawn(process.execPath, ['-e', code, '--', ...words], { detached: group, stdio: ['ignore', 'pipe', 'ignore'] });
  pids.add(child.pid);
  await new Promise((resolve) => { child.stdout.once('data', resolve); });
  child.stdout.destroy();
  child.unref();
  return child.pid;
}

const entry = (pid, extra = {}) => ({
  pid, startedAt: processStartTime(pid), program: 'node', group: true, ...extra,
});

// The list that a ksproxy which is gone left behind.
function leftover(env, programs, {
  owner = deadPid(), version = 1, text, mark = machineMark(), extra = {},
} = {}) {
  fs.mkdirSync(startedDir(env), { recursive: true, mode: 0o700 });
  const file = path.join(startedDir(env), `${owner}-0a1b2c3d.json`);
  fs.writeFileSync(file, text ?? JSON.stringify({
    version, mark, pid: owner, processStartedAt: processStartTime(owner), programs, ...extra,
  }));
  return file;
}

// The born of a program as a record holds it: left out where it cannot be read, as on macOS.
const born = (pid) => (bornOf(pid) === null ? {} : { born: bornOf(pid) });
// Whether this system gives a born: Linux.
const HAS_BORN = bornOf(process.pid) !== null;

const gone = (pid) => waitFor(() => !stillRuns(pid), 10000, `program ${pid} to be gone`);

test('without a list, as when a test calls main in its own process, noted writes nothing', () => {
  const env = newEnv();
  const forget = noted(process.pid, { program: 'node', group: true });
  forget();
  endListed();
  assert.equal(fs.existsSync(env[STATE_KEY]), false);
});

test('the list of this process: written only while a program is in it, the base name only, folder 0700 and file 0600', () => {
  const env = newEnv();
  const proc = fakeProcess();
  openList(env, proc);
  assert.equal(fs.existsSync(env[STATE_KEY]), false, 'no file before the first program');
  const one = noted(FIRST, { program: '/usr/local/bin/node', group: true, startedAt: 1000 });
  const two = noted(SECOND, {
    program: 'ssh', group: false, startedAt: 2000, socket: '/tmp/x/s/ssh-web1',
  });
  const [name] = files(env);
  assert.match(name, new RegExp(`^${process.pid}-[0-9a-f]{8}\\.json$`));
  assert.deepEqual(JSON.parse(fs.readFileSync(path.join(startedDir(env), name), 'utf8')), {
    version: 1,
    mark: machineMark(),
    pid: process.pid,
    processStartedAt: HAS_BORN ? null : processStartTime(process.pid),
    ...born(process.pid),
    programs: [
      { pid: FIRST, startedAt: 1000, ...born(FIRST), program: 'node', group: true },
      { pid: SECOND, startedAt: 2000, ...born(SECOND), program: 'ssh', group: false, socket: '/tmp/x/s/ssh-web1' },
    ],
  });
  assert.equal(fs.statSync(startedDir(env)).mode & 0o777, 0o700);
  assert.equal(fs.statSync(path.join(startedDir(env), name)).mode & 0o777, 0o600);
  one();
  one();
  assert.deepEqual(listed(env).map((p) => p.pid), [SECOND]);
  two();
  assert.deepEqual(files(env), []);
  // A spawn that failed has no pid, and is not listed.
  noted(undefined, { program: 'node', group: true })();
  assert.deepEqual(files(env), []);
});

test('a list that cannot be written never breaks the call', () => {
  const env = newEnv();
  fs.writeFileSync(env[STATE_KEY], 'a file where the folder should be');
  openList(env, fakeProcess());
  const forget = noted(FIRST, { program: 'node', group: true });
  forget();
  endListed();
  assert.equal(fs.readFileSync(env[STATE_KEY], 'utf8'), 'a file where the folder should be');
});

test('endListed kills what is still listed, and removes the file', async () => {
  const env = newEnv();
  openList(env, fakeProcess());
  const led = await sleeper();
  const alone = await sleeper({ group: false });
  const socket = `${env[STATE_KEY]}/s/ssh-web1`;
  const master = await sleeper({ words: [`ControlPath=${socket}`] });
  const other = await sleeper();
  noted(led, { program: 'node', group: true });
  noted(alone, { program: 'node', group: false });
  noted(master, { program: 'ssh', group: false, socket });
  // A shared connection is not a child of ksproxy: a number that is another program now is left alone.
  noted(other, { program: 'ssh', group: false, socket });
  endListed();
  await gone(led);
  await gone(alone);
  await gone(master);
  assert.equal(stillRuns(other), true);
  assert.deepEqual(files(env), []);
});

for (const [how, end] of [['process.exit', 'process.exit(0)'], ['an error that nothing caught', "setImmediate(() => { throw new Error('x'); })"]]) {
  test(`the programs of the list are killed when the process ends by ${how}`, async () => {
    const env = newEnv();
    const code = `import { spawn } from 'node:child_process';
import { noted, openList } from ${JSON.stringify(STARTED)};
openList(process.env, process);
const child = spawn('sleep', ['300'], { detached: true, stdio: 'ignore' });
child.unref();
noted(child.pid, { program: 'sleep', group: true });
process.stdout.write(String(child.pid));
${end};`;
    const out = spawnSync(process.execPath, ['--input-type=module', '-e', code], { env, encoding: 'utf8' });
    const pid = Number(out.stdout);
    pids.add(pid);
    assert.ok(pid > 0, out.stderr);
    await gone(pid);
    assert.deepEqual(files(env), []);
  });
}

test('the leftovers of a ksproxy that is gone are ended, and said in one line; the file is removed', async () => {
  const env = newEnv();
  const one = await sleeper();
  const two = await sleeper({ ignore: true });
  leftover(env, [entry(one), entry(two, { program: 'a\u001bb' })]);
  const lines = await endLeftovers(env, process.pid, { graceMs: 300 });
  assert.deepEqual(lines, [`stopped 2 programs that an earlier session left: node (pid ${one}), a\\u001bb (pid ${two})`]);
  await gone(one);
  await gone(two);
  assert.deepEqual(files(env), []);
  assert.deepEqual(await endLeftovers(env, process.pid), []);
});

test('a kubectl proxy of a plain start and a shared ssh connection get the signal alone, each proved by its command line', async () => {
  const env = newEnv();
  const socket = `${env[STATE_KEY]}/s/ssh-web1`;
  const proxy = await sleeper({ words: ['x', 'proxy', '--port=1'] });
  const master = await sleeper({ words: [`ControlPath=${socket}`] });
  const notProxy = await sleeper();
  const notMaster = await sleeper({ words: [`ControlPath=${socket}x`] });
  leftover(env, [
    entry(proxy, { program: 'kubectl', group: false }),
    entry(master, { program: 'ssh', group: false, socket }),
    entry(notProxy, { program: 'kubectl', group: false }),
    entry(notMaster, { program: 'ssh', group: false, socket }),
  ]);
  assert.deepEqual(await endLeftovers(env, process.pid), [
    `stopped 2 programs that an earlier session left: kubectl (pid ${proxy}), ssh (pid ${master})`,
  ]);
  await gone(proxy);
  await gone(master);
  assert.equal(stillRuns(notProxy), true);
  assert.equal(stillRuns(notMaster), true);
});

test('a list whose owner lives is left alone', async () => {
  const env = newEnv();
  const pid = await sleeper();
  const file = leftover(env, [entry(pid)], { owner: process.pid });
  const before = fs.readFileSync(file, 'utf8');
  assert.deepEqual(await endLeftovers(env, process.pid), []);
  assert.equal(stillRuns(pid), true);
  assert.equal(fs.readFileSync(file, 'utf8'), before);
});

test('a number that is another program now is left alone: a start time that does not fit, or no group leader', async () => {
  const env = newEnv();
  const later = await sleeper();
  const member = await sleeper({ group: false });
  const self = process.pid;
  leftover(env, [
    entry(later, { startedAt: processStartTime(later) - 60000 }),
    entry(member),
    entry(later, { startedAt: null }),
    entry(self, { group: false }),
    { pid: 1, startedAt: processStartTime(1), program: 'init', group: true },
    { pid: -1, startedAt: 0, program: 'all', group: true },
    { pid: '4', startedAt: 0, program: 'text', group: true },
    null,
  ]);
  assert.deepEqual(await endLeftovers(env, process.pid), []);
  assert.equal(stillRuns(later), true);
  assert.equal(stillRuns(member), true);
  assert.deepEqual(files(env), []);
});

// A group whose leader is gone and that still has a member.
async function orphanGroup() {
  const code = "const c = require('node:child_process').spawn('sleep', ['300'], { stdio: 'ignore' }); c.unref(); process.stdout.write(String(c.pid));";
  const leader = spawn(process.execPath, ['-e', code], { detached: true, stdio: ['ignore', 'pipe', 'ignore'] });
  let out = '';
  leader.stdout.on('data', (chunk) => { out += chunk; });
  await new Promise((resolve) => { leader.once('close', resolve); });
  const helper = Number(out);
  pids.add(helper);
  return { leader: leader.pid, helper };
}

test('a helper of a group whose leader is gone is not ended: a WARN line says it', async () => {
  const env = newEnv();
  const { leader, helper } = await orphanGroup();
  leftover(env, [{
    pid: leader, startedAt: Date.now(), program: 'node', group: true,
  }]);
  assert.deepEqual(await endLeftovers(env, process.pid), [`WARN a helper of an earlier session may still be running: sleep (pid ${helper})`]);
  assert.equal(stillRuns(helper), true);
  assert.deepEqual(files(env), []);
});

test('a leader that SIGTERM ends and whose helper stays: ended once, and the helper is said', async () => {
  const env = newEnv();
  const code = `const c = require('node:child_process').spawn('sh', ['-c', "trap '' TERM; echo; sleep 300"], { stdio: ['ignore', 'pipe', 'ignore'] });
c.stdout.once('data', () => process.stdout.write(String(c.pid))); setTimeout(() => {}, 600000);`;
  const leader = spawn(process.execPath, ['-e', code], { detached: true, stdio: ['ignore', 'pipe', 'ignore'] });
  pids.add(leader.pid);
  const helper = await new Promise((resolve) => { leader.stdout.once('data', (chunk) => resolve(Number(chunk))); });
  leader.stdout.destroy();
  leader.unref();
  pids.add(helper);
  leftover(env, [entry(leader.pid)]);
  const lines = await endLeftovers(env, process.pid, { graceMs: 500 });
  assert.equal(lines.length, 2, lines.join('\n'));
  assert.equal(lines[0], `stopped 1 program that an earlier session left: node (pid ${leader.pid})`);
  assert.match(lines[1], /^WARN a helper of an earlier session may still be running: /);
  assert.match(lines[1], new RegExp(`sh \\(pid ${helper}\\)`));
  process.kill(-leader.pid, 'SIGKILL');
});

test('a broken file ends nothing and is removed; another version is left alone; what is no list is passed over', async () => {
  const env = newEnv();
  const pid = await sleeper();
  for (const text of ['not json', '[]', 'null', '{"version":1,"programs":"all"}']) {
    const file = leftover(env, [], { text });
    assert.deepEqual(await endLeftovers(env, process.pid), [], text);
    assert.equal(fs.existsSync(file), false, text);
  }
  const newer = leftover(env, [entry(pid)], { version: 2 });
  // A temporary file of a write that a kill cut short, a link and a folder.
  fs.writeFileSync(path.join(startedDir(env), `${deadPid()}-0a1b2c3d.json.1.ab.tmp`), '');
  fs.writeFileSync(path.join(startedDir(env), `${process.pid}-0a1b2c3d.json.1.ab.tmp`), '');
  const elsewhere = path.join(env[STATE_KEY], 'elsewhere.json');
  fs.writeFileSync(elsewhere, JSON.stringify({ version: 1, pid: deadPid(), programs: [entry(pid)] }));
  fs.symlinkSync(elsewhere, path.join(startedDir(env), '1-00000000.json'));
  fs.mkdirSync(path.join(startedDir(env), '2-00000000.json'));
  assert.deepEqual(await endLeftovers(env, process.pid), []);
  assert.equal(stillRuns(pid), true);
  assert.equal(fs.existsSync(elsewhere), true);
  assert.deepEqual(files(env), [
    '1-00000000.json', '2-00000000.json', path.basename(newer), `${process.pid}-0a1b2c3d.json.1.ab.tmp`,
  ].sort());
});

test('a file that cannot be taken over is left, and so are its programs', async () => {
  const env = newEnv();
  const pid = await sleeper();
  const file = leftover(env, [entry(pid)]);
  // A temporary file that cannot be removed either is left.
  const temporary = path.join(startedDir(env), `${deadPid()}-0a1b2c3d.json.1.ab.tmp`);
  fs.writeFileSync(temporary, '');
  fs.chmodSync(startedDir(env), 0o500);
  try {
    assert.deepEqual(await endLeftovers(env, process.pid), []);
    assert.equal(stillRuns(pid), true);
    assert.equal(fs.existsSync(file), true);
    assert.equal(fs.existsSync(temporary), true);
  } finally {
    fs.chmodSync(startedDir(env), 0o700);
  }
});

test('a helper that ps cannot list is not said, and nothing is signalled', async () => {
  const env = newEnv();
  const { leader, helper } = await orphanGroup();
  leftover(env, [{
    pid: leader, startedAt: Date.now(), program: 'node', group: true,
  }]);
  const dir = tempDir('ks-started-ps-');
  fs.writeFileSync(path.join(dir, 'ps'), '#!/bin/sh\nexit 1\n', { mode: 0o755 });
  const saved = process.env.PATH;
  process.env.PATH = dir;
  try {
    assert.deepEqual(await endLeftovers(env, process.pid), []);
  } finally {
    process.env.PATH = saved;
  }
  assert.equal(stillRuns(helper), true);
});

test('when ps cannot tell, nothing is ended', async () => {
  const env = newEnv();
  const led = await sleeper();
  const proxy = await sleeper({ words: ['x', 'proxy', 'y'] });
  leftover(env, [entry(led), entry(proxy, { group: false, program: 'kubectl' })]);
  const saved = process.env.PATH;
  process.env.PATH = tempDir('ks-started-nops-');
  try {
    assert.deepEqual(await endLeftovers(env, process.pid), []);
  } finally {
    process.env.PATH = saved;
  }
  assert.equal(stillRuns(led), true);
  assert.equal(stillRuns(proxy), true);
});

test('two clean-ups at once: the first takes the file over, the second leaves it; a killed clean-up is done by the next', async () => {
  const env = newEnv();
  const pid = await sleeper();
  leftover(env, [entry(pid)]);
  assert.deepEqual(await Promise.all([endLeftovers(env, process.pid), endLeftovers(env, process.pid)]), [
    [`stopped 1 program that an earlier session left: node (pid ${pid})`], [],
  ]);
  // No root state folder: nothing to clean, and none is made.
  const none = newEnv();
  assert.deepEqual(await endLeftovers(none, process.pid), []);
  assert.equal(fs.existsSync(none[STATE_KEY]), false);
  // A clean-up that was killed left the file with its own pid as the owner.
  const again = await sleeper();
  const killedCleaner = deadPid();
  leftover(env, [entry(again)], { owner: killedCleaner });
  assert.equal((await endLeftovers(env, process.pid)).length, 1);
  await gone(again);
});

test('run of exec lists the group that it made, and forgets it once the group is killed; a run in this group is not listed', async () => {
  const env = newEnv();
  openList(env, fakeProcess());
  const wait = `const fs = require('node:fs'); const dir = ${JSON.stringify(startedDir(env))};
const look = () => { try { const [f] = fs.readdirSync(dir).filter((n) => n.endsWith('.json')); process.stdout.write(fs.readFileSync(dir + '/' + f, 'utf8')); } catch { setTimeout(look, 20); } };
look();`;
  const result = await run(process.execPath, ['-e', wait, '--', 'a-secret-word'], { env, timeoutMs: 10000 });
  const { programs } = JSON.parse(result.stdout);
  assert.deepEqual(programs.map((p) => ({ program: p.program, group: p.group })), [{ program: path.basename(process.execPath), group: true }]);
  assert.equal(result.stdout.includes('a-secret-word'), false);
  assert.deepEqual(files(env), []);
  await run(process.execPath, ['-e', ''], { env, terminal: true });
  assert.deepEqual(files(env), []);
  const failed = await run('/no/such/program', [], { env });
  assert.ok(failed.spawnError);
  assert.deepEqual(files(env), []);
});

test('a stream of a service tunnel and a stdio MCP server are listed while they run', async () => {
  const env = { ...newEnv(), KSPROXY_SSH: path.join(tempDir('ks-started-ssh-'), 'ssh') };
  fs.writeFileSync(env.KSPROXY_SSH, '#!/bin/sh\nexec sleep 300\n', { mode: 0o755 });
  openList(env, fakeProcess());
  const stream = openStream(['-W', '192.0.2.1:80'], env);
  stream.on('error', () => {});
  assert.deepEqual(listed(env).map((p) => [p.program, p.group]), [['ssh', true]]);
  stream.destroy();
  await new Promise((resolve) => { stream.once('close', resolve); });
  assert.deepEqual(files(env), []);

  const client = await connectStdio({ argv: [process.execPath, STAND_IN, '{}'], env: { PATH: process.env.PATH } });
  assert.deepEqual(listed(env).map((p) => [p.program, p.group]), [[path.basename(process.execPath), true]]);
  await client.close();
  assert.deepEqual(files(env), []);
});

test('a shared ssh connection is listed once its pid is known, with the start time of that process and its socket', async () => {
  const env = { ...newEnv(), KSPROXY_SSH: fakeSsh, [MASTER_KEY]: '1' };
  const socket = path.join(fs.realpathSync(tempDir('ks-started-m-')), 'ssh-web1');
  openList(env, fakeProcess());
  const opened = await openMaster({ socket, host: 'web1' }, env);
  assert.equal(opened.ok, true);
  pids.add(opened.pid);
  assert.deepEqual(listed(env), [{
    pid: opened.pid, startedAt: processStartTime(opened.pid), ...born(opened.pid), program: path.basename(fakeSsh), group: false, socket,
  }]);
  await closeMaster({ socket, host: 'web1', pid: opened.pid }, env);
  assert.deepEqual(files(env), []);
});

test('the proxy of a cluster and the proxy of the port forwards are listed while they run', async () => {
  const w = await makeWorld({ kubernetes: [{}] });
  const env = { ...w.env, KSPROXY_KUBECTL: fakeKubectl };
  openList(env, fakeProcess());
  const [proxyPort] = await freePorts(1);
  const target = { ...w.kube[0], proxyPort };
  const dir = fs.realpathSync(tempDir('ks-started-k-'));
  const plain = await openCluster(target, { sessionDir: dir }, env);
  assert.equal(plain.ok, true, plain.error);
  assert.deepEqual(listed(env).map((p) => [p.pid, p.program, p.group]), [[plain.child.pid, path.basename(fakeKubectl), false]]);
  await closeCluster(plain, env);
  assert.deepEqual(files(env), []);
  const forward = await openForwardProxy(target, [{ namespace: 'billing', kind: 'service', name: 'orders' }], { sessionDir: dir }, env);
  assert.equal(forward.ok, true, forward.error);
  assert.deepEqual(listed(env).map((p) => [p.pid, p.program, p.group]), [[forward.handle.child.pid, path.basename(fakeKubectl), true]]);
  await closeForwardProxy(forward.handle, {}, env);
  assert.deepEqual(files(env), []);
});

test('the browser of a login is not listed: it is the owner\'s', () => {
  const env = newEnv();
  openList(env, fakeProcess());
  let child;
  const spawnImpl = () => {
    child = spawn('sleep', ['300'], { stdio: 'ignore' });
    pids.add(child.pid);
    return child;
  };
  assert.equal(openBrowser('https://example.com/authorize', { platform: 'darwin', spawnImpl }), true);
  assert.deepEqual(files(env), []);
  child.kill('SIGKILL');
});

test('a local target cannot reach the folder of the lists', () => {
  const env = newEnv();
  const dir = startedDir(env);
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, '1-0a1b2c3d.json'), '{}');
  assert.equal(localFolderProblem(dir, env), "folder overlaps ksproxy's own files");
  const cwd = fs.realpathSync(tempDir('ks-started-local-'));
  fs.symlinkSync(dir, path.join(cwd, 'lists'));
  const target = {
    name: 'infra', cwd, description: 'a repo', allow: ['cat *', 'ls ...'],
  };
  for (const command of [`cat ${path.join(dir, '1-0a1b2c3d.json')}`, 'cat lists/1-0a1b2c3d.json', 'ls lists']) {
    assert.equal(localKind.decide(target, command, env).allowed, false, command);
  }
});

const inventory = (dir, name, value) => {
  fs.mkdirSync(path.dirname(path.join(dir, name)), { recursive: true });
  fs.writeFileSync(path.join(dir, name), JSON.stringify(value));
};
const SECRET = 'S3cr3t-started-value-0042';
const web1 = {
  name: 'web1', host: 'web1.example.com', description: 'web box', allow: ['uptime'],
};

// A world whose default project has one MCP server that stays after the end of its input and ignores SIGTERM, and whose
// project b has one ssh target.
async function runsWorld() {
  const w = await makeWorld({ extraEnv: { NO_COLOR: '1', STARTED_TOKEN: SECRET } });
  inventory(w.env[CONFIG_KEY], 'inventory.json', {
    mcp: [{
      name: 'jira',
      command: [process.execPath, STAND_IN, JSON.stringify({ onStdinEnd: 'stay', onTerm: 'ignore' })],
      env: { TOKEN_OF_SERVER: { fromEnv: 'STARTED_TOKEN' } },
      description: 'a server',
      allow: ['tool_1'],
    }],
  });
  inventory(w.env[CONFIG_KEY], 'projects/b.json', { ssh: [web1] });
  return w;
}

// Runs bin/ksproxy.js start as a process of its own, and gives it once it is ready, with its list.
async function realStart(w, argv) {
  const child = spawn(process.execPath, [BIN, 'start', ...argv], { env: w.env, stdio: ['ignore', 'pipe', 'pipe'] });
  pids.add(child.pid);
  const out = { child, stdout: '', stderr: '' };
  child.stdout.on('data', (chunk) => { out.stdout += chunk; });
  child.stderr.on('data', (chunk) => { out.stderr += chunk; });
  out.exited = new Promise((resolve) => { child.once('exit', (code, signal) => resolve(signal ?? code)); });
  await waitFor(() => out.stdout.includes('Leave this running'), 30000, `the start to be ready\n${out.stderr}`);
  return out;
}

test('a start killed with SIGKILL leaves its MCP server; the next start, of another project, ends it and says so', async () => {
  const w = await runsWorld();
  const first = await realStart(w, ['--all']);
  const list = listed(w.env);
  assert.deepEqual(list.map((p) => [p.program, p.group]), [[path.basename(process.execPath), true]]);
  const [{ pid }] = list;
  pids.add(pid);
  const text = fs.readFileSync(path.join(startedDir(w.env), files(w.env)[0]), 'utf8');
  for (const word of [SECRET, 'mcp-server.js', 'TOKEN_OF_SERVER', 'onStdinEnd']) assert.equal(text.includes(word), false, word);
  first.child.kill('SIGKILL');
  assert.equal(await first.exited, 'SIGKILL');
  assert.equal(stillRuns(pid), true, 'the server stays when the start is killed');
  const second = await realStart(w, ['--project', 'b', '--all']);
  assert.match(second.stderr, new RegExp(`^stopped 1 program that an earlier session left: ${path.basename(process.execPath)} \\(pid ${pid}\\)$`, 'm'));
  await gone(pid);
  second.child.kill('SIGINT');
  assert.equal(await second.exited, 0, second.stderr);
});

test('Ctrl-C leaves no program and no file', async () => {
  const w = await runsWorld();
  const started = await realStart(w, ['--all']);
  const [{ pid }] = listed(w.env);
  pids.add(pid);
  started.child.kill('SIGINT');
  assert.equal(await started.exited, 0, started.stderr);
  await gone(pid);
  assert.deepEqual(files(w.env), []);
});

test('doctor says what it ended of an earlier run, and warns of a helper', async () => {
  const w = await makeWorld({ extraEnv: { NO_COLOR: '1' } });
  const pid = await sleeper();
  const { leader, helper } = await orphanGroup();
  leftover(w.env, [entry(pid), {
    pid: leader, startedAt: Date.now(), program: 'node', group: true,
  }]);
  const proc = fakeProcess();
  assert.equal(await main(['doctor', '--ssh', 'web1'], w.env, { process: proc }), 0, proc.stdout.text);
  assert.match(proc.stdout.text, new RegExp(`leftovers +OK +stopped 1 program that an earlier session left: node \\(pid ${pid}\\)`));
  assert.match(proc.stdout.text, new RegExp(`leftovers +WARN +a helper of an earlier session may still be running: sleep \\(pid ${helper}\\)`));
  await gone(pid);
});

test('start of several projects ends what was left once; portforward ends it too', async () => {
  const w = await makeWorld({ extraEnv: { NO_COLOR: '1' } });
  inventory(w.env[CONFIG_KEY], 'projects/b.json', { ssh: [{ ...web1, name: 'db1', host: 'db1.example.com' }] });
  const pid = await sleeper();
  leftover(w.env, [entry(pid)]);
  const proc = fakeProcess();
  const done = main(['start', '--all-projects', '--all'], w.env, { process: proc });
  await waitFor(() => proc.stdout.text.includes('Leave this running'), 20000, 'both projects');
  assert.equal(proc.stderr.text.split('stopped 1 program that an earlier session left').length, 2, proc.stderr.text);
  await gone(pid);
  proc.emit('SIGINT');
  assert.equal(await done, 0);

  const again = await sleeper();
  leftover(w.env, [entry(again)]);
  inventory(w.env[CONFIG_KEY], 'inventory.json', {
    ssh: [web1],
    portforwards: {
      ssh: [{
        name: 'cache', target: 'web1', to: '127.0.0.1:6379', localPort: (await freePorts(1))[0],
      }],
    },
  });
  const opened = fakeProcess({ stdin: { isTTY: true } });
  const ending = main(['portforward', '--all'], w.env, { process: opened });
  await waitFor(() => opened.stderr.text.includes('stopped 1 program'), 20000, 'the line of portforward');
  await gone(again);
  opened.emit('SIGINT');
  await ending;
});

test('runEntry opens the list for the part cli: bin/ksproxy.js ends its programs by it', () => {
  const text = fs.readFileSync(fileURLToPath(new URL('../src/cli/entry.js', import.meta.url)), 'utf8');
  assert.match(text, /openList\(proc\.env, proc\)/);
});

test('bornOf is field 22 of the stat of /proc on Linux, and null elsewhere or when it cannot be read', () => {
  const stat = `7 (a) b) S ${Array.from({ length: 30 }, (_, i) => i + 4).join(' ')}`;
  assert.equal(bornOf(7, { platform: 'linux', read: () => stat }), '22');
  assert.equal(bornOf(7, { platform: 'linux', read: () => { throw new Error('ENOENT'); } }), null);
  assert.equal(bornOf(7, { platform: 'linux', read: () => '7 (a) S' }), null);
  assert.equal(bornOf(7, { platform: 'darwin', read: () => stat }), null);
});

test('the mark of this machine is the boot id and the pid namespace on Linux, else the platform', () => {
  const read = () => 'boot-1\n';
  const link = () => 'pid:[5]';
  assert.equal(machineMark({ platform: 'linux', read, link }), 'boot-1 pid:[5]');
  const none = () => { throw new Error('ENOENT'); };
  assert.equal(machineMark({ platform: 'linux', read: none, link }), 'linux');
  assert.equal(machineMark({ platform: 'linux', read, link: none }), 'linux');
  assert.equal(machineMark({ platform: 'darwin', read, link }), 'darwin');
});

test('with a born, a step of the clock neither ends the programs of a live owner nor keeps those of a dead one', async () => {
  const env = newEnv();
  const kept = await sleeper();
  const off = (pid) => processStartTime(pid) - 60000;
  leftover(env, [entry(kept, born(kept))], { owner: process.pid, extra: { processStartedAt: off(process.pid), ...born(process.pid) } });
  const lines = await endLeftovers(env, process.pid);
  // Without a born, as on macOS, the start time alone speaks: the owner is taken for gone.
  assert.equal(lines.length, HAS_BORN ? 0 : 1);
  assert.equal(stillRuns(kept), HAS_BORN);

  const other = newEnv();
  const left = await sleeper();
  leftover(other, [entry(left, { startedAt: off(left), ...born(left) })]);
  assert.equal((await endLeftovers(other, process.pid)).length, HAS_BORN ? 1 : 0);
});

test('a born that is another one is another program: the program is left, and an owner with it is gone', async () => {
  const env = newEnv();
  const pid = await sleeper();
  // The same without a born of the system, as on macOS: what cannot be proven is left.
  leftover(env, [entry(pid, { born: '1' })]);
  assert.deepEqual(await endLeftovers(env, process.pid), []);
  assert.equal(stillRuns(pid), true);

  const other = newEnv();
  const left = await sleeper();
  leftover(other, [entry(left)], { owner: process.pid, extra: { born: '1' } });
  assert.equal((await endLeftovers(other, process.pid)).length, 1);
});

test('a list of another computer or container is left alone, and removed without a signal once it is 30 days old', async () => {
  const env = newEnv();
  const pid = await sleeper();
  const file = leftover(env, [entry(pid)], { mark: 'another' });
  const before = fs.readFileSync(file, 'utf8');
  assert.deepEqual(await endLeftovers(env, process.pid), []);
  assert.equal(fs.readFileSync(file, 'utf8'), before);
  const then = Date.now() / 1000 - 31 * 24 * 3600;
  fs.utimesSync(file, then, then);
  assert.deepEqual(await endLeftovers(env, process.pid), []);
  assert.deepEqual(files(env), []);
  assert.equal(stillRuns(pid), true);
});

// Runs work with process.kill taking down what it would send, and gives it: nothing is signalled. Signal 0 goes through.
async function signalsOf(work) {
  const sent = [];
  const real = process.kill;
  process.kill = (pid, name) => (name === 0 ? real.call(process, pid, name) : sent.push([pid, name]));
  try {
    await work();
  } finally {
    process.kill = real;
  }
  return sent;
}

test('never the first process and never this one, whatever a list says', async () => {
  const env = newEnv();
  // Records that every proof would pass: a program without a group whose command line is its program name.
  const record = (pid) => ({
    pid, startedAt: processStartTime(pid), ...born(pid), program: commandLine(pid), group: false,
  });
  leftover(env, [record(1), record(process.pid)]);
  assert.deepEqual(await signalsOf(() => endLeftovers(env, process.pid, { graceMs: 0 })), []);
});

test('a list is taken over before its programs are ended: a new file of this process holds them, the old one is gone', async () => {
  const env = newEnv();
  const pid = await sleeper({ ignore: true });
  const old = leftover(env, [entry(pid)]);
  const done = endLeftovers(env, process.pid, { graceMs: 1500 });
  await waitFor(() => !fs.existsSync(old), 1000, 'the old list to be gone');
  assert.equal(stillRuns(pid), true);
  const [name] = files(env);
  assert.match(name, new RegExp(`^${process.pid}-[0-9a-f]{8}\\.json$`));
  const taken = JSON.parse(fs.readFileSync(path.join(startedDir(env), name), 'utf8'));
  assert.equal(taken.pid, process.pid);
  assert.deepEqual(taken.programs.map((p) => p.pid), [pid]);
  await done;
  assert.deepEqual(files(env), []);
});

test('the one that removes the old list has it: another process that comes too late takes nothing', async () => {
  const env = newEnv();
  const pid = await sleeper();
  const file = leftover(env, [entry(pid)]);
  const real = fs.unlinkSync;
  fs.unlinkSync = (target) => {
    real(target);
    if (target === file) throw Object.assign(new Error('gone'), { code: 'ENOENT' });
  };
  try {
    assert.deepEqual(await endLeftovers(env, process.pid), []);
  } finally {
    fs.unlinkSync = real;
  }
  assert.equal(stillRuns(pid), true);
  assert.deepEqual(files(env), []);
});

test('a program in two lists, as a clean-up killed while it took one over leaves them, is ended and said once', async () => {
  const env = newEnv();
  const pid = await sleeper({ ignore: true });
  leftover(env, [entry(pid)]);
  leftover(env, [entry(pid)], { owner: deadPid() });
  assert.equal(files(env).length, 2);
  assert.deepEqual(await endLeftovers(env, process.pid, { graceMs: 300 }), [`stopped 1 program that an earlier session left: node (pid ${pid})`]);
});

test('a second call in one process waits until the first has ended its programs, and says nothing', async () => {
  const env = newEnv();
  const pid = await sleeper({ ignore: true });
  leftover(env, [entry(pid)]);
  const first = endLeftovers(env, process.pid, { graceMs: 400 });
  assert.deepEqual(await endLeftovers(env, process.pid), []);
  assert.equal(stillRuns(pid), false);
  assert.equal((await first).length, 1);
});

// A process of its own with a list that holds one program, and before that list, what setup says. Gives it once it is up.
async function listed1(env, setup = '') {
  const code = `import { spawn } from 'node:child_process';
import { noted, openList } from ${JSON.stringify(STARTED)};
openList(process.env, process);
${setup}
const child = spawn('sleep', ['300'], { detached: true, stdio: 'ignore' });
child.unref();
globalThis.forget = noted(child.pid, { program: 'sleep', group: true });
process.on('SIGUSR2', () => { globalThis.forget(); process.stdout.write('forgot\\n'); });
process.stdout.write(child.pid + '\\n');
setTimeout(() => {}, 600000);`;
  const child = spawn(process.execPath, ['--input-type=module', '-e', code], { env, stdio: ['ignore', 'pipe', 'inherit'] });
  pids.add(child.pid);
  const run = { child, out: '' };
  run.exited = new Promise((resolve) => { child.once('exit', (status, signal) => resolve(signal ?? status)); });
  child.stdout.on('data', (chunk) => { run.out += chunk; });
  await waitFor(() => run.out.includes('\n'), 10000, 'the list');
  run.pid = Number(run.out.split('\n')[0]);
  pids.add(run.pid);
  return run;
}

for (const name of ['SIGINT', 'SIGTERM', 'SIGHUP']) {
  test(`${name} with no listener but that of the list: the programs are ended, and the process ends by the signal`, async () => {
    const env = newEnv();
    const run = await listed1(env);
    run.child.kill(name);
    assert.equal(await run.exited, name);
    await gone(run.pid);
    assert.deepEqual(files(env), []);
  });
}

for (const how of ['on', 'once']) {
  test(`a signal that another part hears (${how}) is left to it`, async () => {
    const env = newEnv();
    const run = await listed1(env, `process.${how}('SIGTERM', () => process.stdout.write('heard\\n'));`);
    run.child.kill('SIGTERM');
    await waitFor(() => run.out.includes('heard'), 5000, 'the other listener');
    await new Promise((resolve) => { setTimeout(resolve, 200); });
    assert.equal(stillRuns(run.pid), true);
    assert.equal(run.child.exitCode, null);
    run.child.kill('SIGKILL');
    await run.exited;
  });
}

const heardBy = (proc) => ['SIGINT', 'SIGTERM', 'SIGHUP'].map((name) => proc.listenerCount(name));

test('the list listens for signals from its first program on, and goes on when it is empty again', () => {
  const env = newEnv();
  const proc = fakeProcess();
  openList(env, proc);
  assert.deepEqual(heardBy(proc), [0, 0, 0]);
  const one = noted(FIRST, { program: 'node', group: true });
  assert.deepEqual(heardBy(proc), [1, 1, 1]);
  one();
  noted(SECOND, { program: 'node', group: true })();
  assert.deepEqual(heardBy(proc), [1, 1, 1]);
});

test('a signal after the last listed program ended takes the terminal out of raw mode, then ends the process', async () => {
  const modes = [];
  for (const [stdin, expected] of [
    [{ isTTY: true, isRaw: true, setRawMode: (raw) => modes.push(raw) }, [false]],
    [{ isTTY: true, isRaw: false, setRawMode: (raw) => modes.push(raw) }, []],
    [{ isTTY: true, isRaw: true, setRawMode: () => { modes.push('gone'); throw new Error('EIO'); } }, ['gone']],
    [{ isTTY: false }, []],
  ]) {
    modes.length = 0;
    const proc = fakeProcess({ stdin });
    openList(newEnv(), proc);
    noted(FIRST, { program: 'node', group: true })();
    assert.deepEqual(await signalsOf(() => proc.emit('SIGINT', 'SIGINT')), [[process.pid, 'SIGINT']]);
    assert.deepEqual(modes, expected);
    assert.deepEqual(heardBy(proc), [0, 0, 0]);
  }
});

test('a signal that a part emits by hand, without its name, is not taken for one of the system', async () => {
  const env = newEnv();
  const proc = fakeProcess();
  openList(env, proc);
  noted(FIRST, { program: 'node', group: true });
  assert.deepEqual(await signalsOf(() => proc.emit('SIGINT')), []);
  assert.deepEqual(listed(env).map((p) => p.pid), [FIRST]);
  assert.deepEqual(heardBy(proc), [1, 1, 1]);
});

test('a signal that is on its way when the last program ends is not lost: the process ends by it', async () => {
  const env = newEnv();
  const code = `import { noted, openList } from ${JSON.stringify(STARTED)};
openList(process.env, process);
const forget = noted(${FIRST}, { program: 'sleep', group: true });
setTimeout(() => { process.stdout.write('still here'); process.exit(0); }, 2000);
setImmediate(() => { process.kill(process.pid, 'SIGINT'); forget(); });`;
  const child = spawn(process.execPath, ['--input-type=module', '-e', code], { env, stdio: ['ignore', 'pipe', 'inherit'] });
  pids.add(child.pid);
  let out = '';
  child.stdout.on('data', (chunk) => { out += chunk; });
  const ended = await new Promise((resolve) => { child.once('close', (status, signal) => resolve(signal ?? status)); });
  assert.deepEqual([ended, out], ['SIGINT', '']);
});

test('a signal after the last listed program ended ends the process by it', async () => {
  const env = newEnv();
  const run = await listed1(env);
  run.child.kill('SIGUSR2');
  await waitFor(() => run.out.includes('forgot'), 5000, 'the program to be forgotten');
  run.child.kill('SIGTERM');
  assert.equal(await run.exited, 'SIGTERM');
  process.kill(-run.pid, 'SIGKILL');
});

// A kubectl proxy of start -i, in a group of its own, whose login opened a browser in that group.
async function proxyWithBrowser() {
  const w = await makeWorld({ kubernetes: [{}] });
  const browsers = path.join(w.base, 'browsers');
  const env = { ...w.env, KSPROXY_KUBECTL: fakeKubectl, KSPROXY_FAKE_KUBECTL_BROWSER: browsers };
  const [proxyPort] = await freePorts(1);
  const target = { ...w.kube[0], proxyPort };
  const sessionDir = fs.realpathSync(tempDir('ks-started-b-'));
  const browser = async () => {
    await waitFor(() => fs.existsSync(browsers), 10000, 'the browser of the login');
    const pid = Number(fs.readFileSync(browsers, 'utf8').trim());
    pids.add(pid);
    return pid;
  };
  return {
    env, target, sessionDir, browser,
  };
}

test('the browser that a kubectl login opened lives on: after a kill of the start, the clean-up ends the proxy alone', async () => {
  const { env, target, sessionDir, browser } = await proxyWithBrowser();
  const code = `import { openCluster } from ${JSON.stringify(fileURLToPath(new URL('../src/kinds/kubernetes/cluster.js', import.meta.url)))};
import { openList } from ${JSON.stringify(STARTED)};
openList(process.env, process);
const opened = await openCluster(${JSON.stringify(target)}, { sessionDir: ${JSON.stringify(sessionDir)}, group: true }, process.env);
process.stdout.write(opened.child.pid + '\\n');`;
  const child = spawn(process.execPath, ['--input-type=module', '-e', code], { env, stdio: ['ignore', 'pipe', 'inherit'] });
  pids.add(child.pid);
  const exited = new Promise((resolve) => { child.once('exit', resolve); });
  const proxy = Number(await new Promise((resolve) => { child.stdout.once('data', resolve); }));
  pids.add(proxy);
  const opened = await browser();
  child.kill('SIGKILL');
  await exited;
  assert.deepEqual(await endLeftovers(env, process.pid), [`stopped 1 program that an earlier session left: ${path.basename(fakeKubectl)} (pid ${proxy})`]);
  await gone(proxy);
  assert.equal(stillRuns(opened), true);
});

test('the browser that a kubectl login opened lives on: at the exit of the start too', async () => {
  const { env, target, sessionDir, browser } = await proxyWithBrowser();
  openList(env, fakeProcess());
  const opened = await openCluster(target, { sessionDir, group: true }, env);
  assert.equal(opened.ok, true, opened.error);
  pids.add(opened.child.pid);
  const other = await browser();
  endListed();
  await gone(opened.child.pid);
  assert.equal(stillRuns(other), true);
});

test('the ssh that opens a shared connection is listed while it runs: a start killed then, and another project ends it', async () => {
  const w = await runsWorld();
  inventory(w.env[CONFIG_KEY], 'inventory.json', { ssh: [web1] });
  const hold = path.join(w.base, 'hold');
  const log = path.join(w.base, 'pids');
  fs.writeFileSync(hold, '');
  const env = { ...w.env, KSPROXY_FAKE_SSH_MASTER_WAIT: hold, KSPROXY_FAKE_SSH_PID_LOG: log };
  const child = spawn(process.execPath, [BIN, 'start', '--all'], { env, stdio: 'ignore' });
  pids.add(child.pid);
  const exited = new Promise((resolve) => { child.once('exit', resolve); });
  await waitFor(() => fs.existsSync(log) && fs.readFileSync(log, 'utf8').includes('\n'), 20000, 'the ssh to wait');
  const ssh = Number(fs.readFileSync(log, 'utf8').split('\n')[0]);
  pids.add(ssh);
  const [record] = listed(w.env);
  assert.deepEqual([record.pid, record.group, path.basename(record.socket)], [ssh, false, 'ssh-web1']);
  child.kill('SIGKILL');
  await exited;
  assert.equal(stillRuns(ssh), true);
  const second = await realStart(w, ['--project', 'b', '--all']);
  assert.match(second.stderr, new RegExp(`stopped 1 program that an earlier session left: ${path.basename(fakeSsh)} \\(pid ${ssh}\\)`));
  await gone(ssh);
  second.child.kill('SIGINT');
  await second.exited;
});

test('where no born can be read, as on macOS, the start time speaks for the list, its records and a take-over', async () => {
  const env = newEnv();
  const pid = await sleeper({ ignore: true });
  const real = fs.readFileSync;
  fs.readFileSync = (file, ...rest) => {
    if (typeof file === 'string' && /^\/proc\/\d+\/stat$/.test(file)) throw new Error('no /proc');
    return real(file, ...rest);
  };
  const read = (name) => JSON.parse(real(path.join(startedDir(env), name), 'utf8'));
  try {
    openList(env, fakeProcess());
    const forget = noted(pid, { program: 'node', group: true });
    const [own] = files(env);
    assert.equal(read(own).processStartedAt, processStartTime(process.pid));
    assert.equal(read(own).born, undefined);
    assert.equal(read(own).programs[0].born, undefined);
    forget();
    const old = leftover(env, [entry(pid)]);
    const done = endLeftovers(env, process.pid, { graceMs: 500 });
    await waitFor(() => !fs.existsSync(old), 1000, 'the old list to be gone');
    const [taken] = files(env);
    assert.equal(read(taken).processStartedAt, processStartTime(process.pid));
    assert.equal(read(taken).born, undefined);
    assert.equal((await done).length, 1);
  } finally {
    fs.readFileSync = real;
  }
});
