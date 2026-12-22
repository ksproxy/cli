import test, { after, afterEach } from 'node:test';
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { main } from '../src/cli.js';
import { run } from '../src/exec.js';
import { openStream } from '../src/kinds/engines/tunnel.js';
import { connectStdio } from '../src/kinds/engines/mcp-client.js';
import { openCluster, closeCluster } from '../src/kinds/kubernetes/cluster.js';
import { openForwardProxy, closeForwardProxy } from '../src/kinds/kubernetes/forward.js';
import localKind from '../src/kinds/local/index.js';
import { localFolderProblem } from '../src/kinds/local/folder.js';
import { closeMaster, openMaster } from '../src/kinds/ssh/master.js';
import { openBrowser } from '../src/kinds/mcp/browser-login.js';
import { processStartTime } from '../src/session.js';
import {
  endLeftovers, endListed, noted, openList,
} from '../src/started.js';
import {
  alive, cleanupAll, fakeKubectl, fakeProcess, fakeSsh, freePorts, launch, makeWorld, ready, stillRuns, stopWith, waitFor,
} from './start-helpers.js';
import { tempDir } from './temp.js';

const BIN = fileURLToPath(new URL('../bin/ksproxy.js', import.meta.url));
const STARTED = fileURLToPath(new URL('../src/started.js', import.meta.url));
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
function leftover(env, programs, { owner = deadPid(), version = 1, text } = {}) {
  fs.mkdirSync(startedDir(env), { recursive: true, mode: 0o700 });
  const file = path.join(startedDir(env), `${owner}-0a1b2c3d.json`);
  fs.writeFileSync(file, text ?? JSON.stringify({
    version, pid: owner, processStartedAt: processStartTime(owner), programs,
  }));
  return file;
}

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
  const one = noted(4100, { program: '/usr/local/bin/node', group: true, startedAt: 1000 });
  const two = noted(4200, {
    program: 'ssh', group: false, startedAt: 2000, socket: '/tmp/x/s/ssh-web1',
  });
  const [name] = files(env);
  assert.match(name, new RegExp(`^${process.pid}-[0-9a-f]{8}\\.json$`));
  assert.deepEqual(JSON.parse(fs.readFileSync(path.join(startedDir(env), name), 'utf8')), {
    version: 1,
    pid: process.pid,
    processStartedAt: processStartTime(process.pid),
    programs: [
      { pid: 4100, startedAt: 1000, program: 'node', group: true },
      { pid: 4200, startedAt: 2000, program: 'ssh', group: false, socket: '/tmp/x/s/ssh-web1' },
    ],
  });
  assert.equal(fs.statSync(startedDir(env)).mode & 0o777, 0o700);
  assert.equal(fs.statSync(path.join(startedDir(env), name)).mode & 0o777, 0o600);
  one();
  one();
  assert.deepEqual(listed(env).map((p) => p.pid), [4200]);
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
  const forget = noted(4100, { program: 'node', group: true });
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
  assert.deepEqual(lines, [`ended 2 programs that an earlier run left: node (pid ${one}), a\\u001bb (pid ${two})`]);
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
    `ended 2 programs that an earlier run left: kubectl (pid ${proxy}), ssh (pid ${master})`,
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
  assert.deepEqual(await endLeftovers(env, process.pid), [`WARN a helper of an earlier run may still run: sleep (pid ${helper})`]);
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
  assert.equal(lines[0], `ended 1 program that an earlier run left: node (pid ${leader.pid})`);
  assert.match(lines[1], /^WARN a helper of an earlier run may still run: /);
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
    [`ended 1 program that an earlier run left: node (pid ${pid})`], [],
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
    pid: opened.pid, startedAt: processStartTime(opened.pid), program: path.basename(fakeSsh), group: false, socket,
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
  assert.match(second.stderr, new RegExp(`^ended 1 program that an earlier run left: ${path.basename(process.execPath)} \\(pid ${pid}\\)$`, 'm'));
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
  assert.match(proc.stdout.text, new RegExp(`leftovers +OK +ended 1 program that an earlier run left: node \\(pid ${pid}\\)`));
  assert.match(proc.stdout.text, new RegExp(`leftovers +WARN +a helper of an earlier run may still run: sleep \\(pid ${helper}\\)`));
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
  assert.equal(proc.stderr.text.split('ended 1 program that an earlier run left').length, 2, proc.stderr.text);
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
  await waitFor(() => opened.stderr.text.includes('ended 1 program'), 20000, 'the line of portforward');
  await gone(again);
  opened.emit('SIGINT');
  await ending;
});

test('runEntry opens the list for the part cli: bin/ksproxy.js ends its programs by it', () => {
  const text = fs.readFileSync(fileURLToPath(new URL('../src/entry.js', import.meta.url)), 'utf8');
  assert.match(text, /openList\(proc\.env, proc\)/);
});
