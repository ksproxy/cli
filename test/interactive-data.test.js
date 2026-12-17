import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import childProcess, { spawnSync } from 'node:child_process';
import { syncBuiltinESMExports } from 'node:module';
import { main } from '../src/cli.js';
import { startControlServer } from '../src/control.js';
import {
  CONTROL_WAIT_MS, FOLLOW_MS, KEPT_ENTRIES, LINE_STATES, MAX_READ_BYTES, MAX_TARGETS, WORDS, feedLogTally, followLogs, inventoryOf, newLogTally, readProjects, sessionTargets, sessionView, writtenOf,
} from '../src/interactive/data.js';
import {
  auditLogPath, controlSocketPath, inventoryPath, logDir, sessionDir, socketDir, withProject,
} from '../src/paths.js';
import { processStartTime } from '../src/session.js';
import { waitFor } from './start-helpers.js';
import { tempDir } from './temp.js';

// The made-up targets of the inventories.
const web1 = { name: 'web1', host: 'web1.example.com', allow: ['uptime'] };
const db1 = {
  name: 'db1', host: '192.0.2.10', allow: ['uptime'], block: ['rm *'],
};
const app1 = { name: 'app1', host: '192.0.2.11', allow: ['uptime'] };
const api = {
  name: 'api',
  baseUrl: 'https://web1.example.com/',
  allow: ['GET /status'],
  tunnel: {
    host: 'bastion1', jumps: ['ssh bastion2'], identityFile: '/home/someone/.ssh/id_bastion', options: ['ServerAliveInterval=30'],
  },
};

// A config folder and a state folder of their own, with an inventory file for each project given: default is
// inventory.json, any other name projects/NAME.json; a text is written as it is.
function world(projects = { shop: { ssh: [web1] } }, state = 'state') {
  const root = tempDir('ks-data-');
  const env = { KSPROXY_CONFIG_DIR: path.join(root, 'config'), KSPROXY_STATE_DIR: path.join(root, state) };
  for (const [name, raw] of Object.entries(projects)) writeInventory(env, name === 'default' ? null : name, raw);
  return env;
}

function writeInventory(env, name, raw) {
  const file = inventoryPath(withProject(env, name));
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, typeof raw === 'string' ? raw : JSON.stringify(raw));
  return file;
}

const own = (env, name) => withProject(env, name);
const logOf = (env, name) => auditLogPath(own(env, name));

function appendLog(file, entries) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.appendFileSync(file, entries.map((entry) => (typeof entry === 'string' ? entry : `${JSON.stringify(entry)}\n`)).join(''));
}

// An older log file of a project, as the rotation names it.
const olderLog = (env, name, stamp = '20261215-090000') => path.join(logDir(own(env, name)), `audit-${stamp}.log`);

function writeSessionFile(env, name, session) {
  const dir = sessionDir(own(env, name));
  fs.mkdirSync(dir, { recursive: true });
  const file = path.join(dir, 'session.json');
  fs.writeFileSync(file, typeof session === 'string' ? session : JSON.stringify(session));
  return file;
}

// The pid of a process that has ended.
function deadPid() {
  const r = spawnSync(process.execPath, ['-e', 'process.stdout.write(String(process.pid))']);
  return Number(r.stdout.toString());
}

const ago = (ms) => new Date(Date.now() - ms).toISOString();
const ready = (ts = ago(60000)) => ({
  ts, event: 'session_start', pid: process.pid, targets: [], message: '0 targets',
});
const opening = (ts = ago(1000), target = 'web1') => ({
  ts, event: 'target_opening', kind: 'ssh', target, message: 'web1.example.com',
});
const closing = (ts = ago(500)) => ({ ts, event: 'session_closing', message: 'Ctrl-C' });
const closed = (ts = ago(400)) => ({
  ts, event: 'session_end', ok: 0, failed: 0, denied: 0, message: '0 calls: 0 ok, 0 failed, 0 denied',
});
const lineOf = (event, target, ts = ago(100), message = undefined) => ({
  ts, event, kind: 'ssh', target, ...(message === undefined ? {} : { message }),
});
const call = (ts = ago(100), extra = {}) => ({
  ts, tool: 'ssh_exec', target: 'web1', argv: ['uptime'], decision: 'allowed', exitCode: 0, ...extra,
});
const record = (name, extra = {}) => ({
  kind: 'ssh', name, description: '', allow: ['uptime'], host: 'web1.example.com', state: 'up', ...extra,
});
const liveSession = (targets, extra = {}) => ({
  version: 1, project: 'shop', pid: process.pid, startedAt: ago(60000), targets, ...extra,
});

const projectOf = (env, name) => readProjects(env).projects.find((p) => p.name === name);
const viewOf = (env, name, options) => sessionView(env, projectOf(env, name), options);
const statesOf = (view) => Object.fromEntries(view.targets.map((t) => [t.name, t.state]));

// A control socket of a running start, served by control.js on the project's path. handle records every request: the
// screen must never send one that does something.
async function controlServer(env, name) {
  fs.mkdirSync(socketDir(own(env, name)), { recursive: true });
  const asked = [];
  const server = await startControlServer({ socket: controlSocketPath(own(env, name)), handle: (request) => { asked.push(request); } });
  return { asked, close: () => server.close() };
}

// A server on the control socket that takes connections and never answers.
async function silentServer(env, name) {
  fs.mkdirSync(socketDir(own(env, name)), { recursive: true });
  const conns = new Set();
  const server = net.createServer((conn) => {
    conns.add(conn);
    conn.on('close', () => conns.delete(conn));
  });
  await new Promise((resolve) => { server.listen(controlSocketPath(own(env, name)), resolve); });
  return {
    conns,
    close: () => new Promise((resolve) => {
      for (const conn of conns) conn.destroy();
      server.close(resolve);
    }),
  };
}

// The output of ksproxy list for env, run in this process.
async function listOutput(env) {
  const text = { out: '', err: '' };
  const proc = {
    stdout: { write: (s) => { text.out += s; } },
    stderr: { write: (s) => { text.err += s; } },
  };
  await main(['list'], env, { process: proc });
  return text;
}

const timers = () => process.getActiveResourcesInfo().filter((name) => name === 'Timeout').length;

test('the limits and the words', () => {
  assert.equal(MAX_TARGETS, 1000);
  assert.equal(KEPT_ENTRIES, 2000);
  assert.equal(CONTROL_WAIT_MS, 1000);
  assert.equal(FOLLOW_MS, 500);
  assert.equal(MAX_READ_BYTES, 8 * 1024 * 1024);
  assert.deepEqual({ ...WORDS }, {
    here: 'running here',
    elsewhere: 'running elsewhere',
    noRequests: 'running, takes no requests',
    closing: 'closing',
    opening: 'opening elsewhere',
    stopped: 'stopped',
  });
  assert.ok(Object.isFrozen(WORDS));
});

test('readProjects: no project at all is a valid answer', () => {
  const env = world({});
  assert.deepEqual(readProjects(env), { projects: [], problem: null });
  fs.mkdirSync(path.join(env.KSPROXY_CONFIG_DIR, 'projects'), { recursive: true });
  assert.deepEqual(readProjects(env), { projects: [], problem: null });
});

test('readProjects: every inventory file, with its targets and whether each has a tunnel', () => {
  const env = world({ default: { ssh: [web1] }, shop: { ssh: [web1], http: [api] } });
  // default.json is no project, and a name that breaks the project rule is no project file.
  writeInventory(env, null, { ssh: [web1] });
  fs.writeFileSync(path.join(env.KSPROXY_CONFIG_DIR, 'projects', 'default.json'), '{}');
  fs.writeFileSync(path.join(env.KSPROXY_CONFIG_DIR, 'projects', 'Bad Name.json'), '{}');
  const { projects, problem } = readProjects(env);
  assert.equal(problem, null);
  assert.deepEqual(projects.map((p) => p.name), [null, 'shop']);
  const [main0, shop] = projects;
  assert.equal(main0.file, inventoryPath(own(env, null)));
  assert.equal(main0.logFile, auditLogPath(own(env, null)));
  assert.equal(shop.file, inventoryPath(own(env, 'shop')));
  assert.equal(shop.logFile, auditLogPath(own(env, 'shop')));
  assert.equal(shop.error, null);
  assert.equal(typeof shop.stamp, 'string');
  assert.deepEqual(shop.targets.map(({
    kind, name, raw, tunnel,
  }) => ({
    kind, name, raw, tunnel,
  })), [
    {
      kind: 'ssh', name: 'web1', raw: null, tunnel: false,
    },
    {
      kind: 'http', name: 'api', raw: null, tunnel: true,
    },
  ]);
  // The target as validateInventory gives it, which the screens of a target read.
  assert.equal(shop.targets[0].target.host, 'web1.example.com');
  assert.deepEqual(shop.targets[0].target.block, []);
  assert.equal(shop.targets[1].target.baseUrl, 'https://web1.example.com/');
  // Nothing of the tunnel is in the data: no server, no jump, no key file, no option.
  for (const piece of ['bastion', 'id_bastion', 'ServerAliveInterval']) assert.ok(!JSON.stringify(projects).includes(piece), piece);
});

test('writtenOf: the entry of a valid target as the file has it, never part of the target; none for another object', () => {
  const env = world({ shop: { ssh: [{ ...web1, identityFile: '/home/someone/later1' }], http: [api] } });
  const [shop] = readProjects(env).projects;
  const [ssh, http] = shop.targets;
  assert.deepEqual(writtenOf(ssh), { ...web1, identityFile: '/home/someone/later1' });
  assert.deepEqual(writtenOf(http), api);
  assert.deepEqual(Object.keys(ssh).sort(), ['forward', 'kind', 'name', 'raw', 'target', 'tunnel']);
  assert.equal(writtenOf({ kind: 'ssh', name: 'web1' }), null);
  // A file that is no valid inventory has its entries as raw, which writtenOf does not give.
  const broken = readProjects(world({ shop: { ssh: [{ name: 'web1', host: 5 }] } })).projects[0];
  assert.equal(writtenOf(broken.targets[0]), null);
});

test('readProjects: a target with a portforward has its name and a tunnel; the entries are no targets, only the names of the ports of the owner are there', () => {
  const env = world({
    shop: {
      portforwards: {
        ssh: [
          { name: 'shop-way', to: 'db7.example.com:5432', host: 'bastion7' },
          { name: 'admin-ui', to: 'web7.example.com:8080', host: 'bastion7', localPort: 18080 },
          { name: 'web-way', target: 'web1', to: 'web7.example.com:8081' },
        ],
        kubernetes: [{
          name: 'reports', kubeconfig: '~/.kube/reports7.yaml', to: 'reports.reports.svc:8080', localPort: 18081,
        }],
      },
      ssh: [web1],
      postgres: [{
        name: 'orders', portforward: 'shop-way', database: 'orders', user: 'agent_ro', passwordEnv: 'PG_PASS', allow: ['select 1'],
      }],
    },
    old: '{ broken',
  });
  const { projects } = readProjects(env);
  const [old, shop] = projects;
  assert.deepEqual(shop.targets.map((t) => [t.kind, t.name, t.tunnel, t.forward]), [['ssh', 'web1', false, null], ['postgres', 'orders', true, 'shop-way']]);
  assert.deepEqual(shop.ports, ['admin-ui', 'reports']);
  assert.deepEqual([old.targets, old.ports], [[], []]);
  for (const piece of ['bastion7', 'web7', '18080', 'reports7', 'web-way']) assert.ok(!JSON.stringify(projects).includes(piece), piece);
});

test('readProjects: a broken inventory has the error of ksproxy list in place of its targets', async () => {
  const many = Array.from({ length: MAX_TARGETS + 500 }, (_, i) => ({ name: `t${i}` }));
  const env = world({
    shop: { ssh: [web1] },
    billing: '{ "ssh": [',
    ops: {
      nope: true, ssh: [web1, 5, { name: 42 }, { name: 'x'.repeat(200) }], http: 'not a list',
    },
    lists: '[1, 2]',
    many: { ssh: many },
  });
  fs.mkdirSync(path.join(env.KSPROXY_CONFIG_DIR, 'projects', 'folder.json'));
  const locked = writeInventory(env, 'locked', { ssh: [web1] });
  fs.chmodSync(locked, 0o000);
  try {
    const { projects } = readProjects(env);
    const byName = Object.fromEntries(projects.map((p) => [p.name, p]));
    assert.deepEqual(Object.keys(byName).sort(), ['billing', 'folder', 'lists', 'locked', 'many', 'ops', 'shop']);
    assert.equal(byName.shop.error, null);
    assert.match(byName.billing.error, /is not valid JSON at line 1/);
    assert.match(byName.ops.error, /unknown key "nope"/);
    assert.match(byName.lists.error, /top level must be an object/);
    assert.match(byName.folder.error, /is not a regular file/);
    assert.match(byName.locked.error, /^cannot read inventory/);
    const { err } = await listOutput(env);
    for (const name of ['billing', 'ops', 'lists', 'folder', 'locked', 'many']) {
      assert.ok(err.includes(`project ${name}: ${byName[name].error}\n`), `${name}: ${err}`);
    }
    // A file that is JSON but not a valid inventory gives its entries as they are, never validated.
    assert.deepEqual(byName.ops.targets, [
      {
        kind: 'ssh', name: 'web1', target: null, raw: web1, tunnel: false,
      },
      {
        kind: 'ssh', name: null, target: null, raw: { name: 42 }, tunnel: false,
      },
      {
        kind: 'ssh', name: `${'x'.repeat(63)}…`, target: null, raw: { name: 'x'.repeat(200) }, tunnel: false,
      },
    ]);
    for (const name of ['billing', 'lists', 'folder', 'locked']) assert.deepEqual(byName[name].targets, [], name);
    assert.equal(byName.many.targets.length, MAX_TARGETS);
    assert.equal(byName.many.targets.at(-1).name, `t${MAX_TARGETS - 1}`);
  } finally {
    fs.chmodSync(locked, 0o600);
  }
});

test('readProjects: a projects folder that cannot be read is a problem, and the default is still read', () => {
  const env = world({ default: { ssh: [web1] }, shop: { ssh: [web1] } });
  const first = readProjects(env);
  const folder = path.join(env.KSPROXY_CONFIG_DIR, 'projects');
  fs.chmodSync(folder, 0o000);
  try {
    const second = readProjects(env, first);
    assert.notEqual(second, first);
    assert.match(second.problem, /^cannot read .*projects: /);
    assert.deepEqual(second.projects.map((p) => p.name), [null]);
    assert.equal(second.projects[0], first.projects[0]);
  } finally {
    fs.chmodSync(folder, 0o700);
  }
});

test('readProjects: with the last result, only a file that changed is read again', () => {
  const env = world({ default: { ssh: [web1] }, billing: { ssh: [web1] }, shop: { ssh: [web1] } });
  const first = readProjects(env);
  assert.equal(readProjects(env, first), first);
  writeInventory(env, 'shop', { ssh: [web1, app1] });
  const second = readProjects(env, first);
  assert.notEqual(second, first);
  assert.equal(second.projects[0], first.projects[0]);
  assert.equal(second.projects[1], first.projects[1]);
  assert.notEqual(second.projects[2], first.projects[2]);
  assert.deepEqual(second.projects[2].targets.map((t) => t.name), ['web1', 'app1']);
  assert.equal(readProjects(env, second), second);
  // A new file, then a file gone.
  writeInventory(env, 'ops', { ssh: [web1] });
  const third = readProjects(env, second);
  assert.deepEqual(third.projects.map((p) => p.name), [null, 'billing', 'ops', 'shop']);
  assert.equal(third.projects[3], second.projects[2]);
  fs.rmSync(inventoryPath(own(env, 'ops')));
  const fourth = readProjects(env, third);
  assert.deepEqual(fourth.projects.map((p) => p.name), [null, 'billing', 'shop']);
  // A link to a file that is not there has no stamp: it is read each time, and says what list says.
  fs.symlinkSync(path.join(env.KSPROXY_CONFIG_DIR, 'nowhere.json'), path.join(env.KSPROXY_CONFIG_DIR, 'projects', 'gone.json'));
  const fifth = readProjects(env, fourth);
  const gone = fifth.projects.find((p) => p.name === 'gone');
  assert.equal(gone.stamp, null);
  assert.match(gone.error, /^inventory not found: /);
  const sixth = readProjects(env, fifth);
  assert.notEqual(sixth, fifth);
  assert.deepEqual(sixth, fifth);
});

test('sessionView: a project that never ran is stopped', async () => {
  const env = world();
  const view = await viewOf(env, 'shop');
  assert.deepEqual(view, {
    project: 'shop', word: WORDS.stopped, pid: null, startedAt: null, targets: [], moreTargets: 0, calls: 0, lastCall: null,
  });
});

test('sessionView: a session that died and left its files is stopped', async () => {
  const env = world();
  const at = ago(5000);
  appendLog(logOf(env, 'shop'), [opening(), ready(), call(at)]);
  writeSessionFile(env, 'shop', liveSession([record('web1')], { pid: deadPid() }));
  const view = await viewOf(env, 'shop');
  assert.equal(view.word, WORDS.stopped);
  assert.equal(view.pid, null);
  assert.deepEqual(view.targets, []);
  // The calls are those of the log since its last session_start, whatever the word.
  assert.equal(view.calls, 1);
  assert.equal(view.lastCall, at);
});

test('sessionView: running elsewhere when the process lives and the control socket answers, which gets no request', async () => {
  const env = world();
  appendLog(logOf(env, 'shop'), [opening(), ready()]);
  const started = ago(60000);
  writeSessionFile(env, 'shop', liveSession([record('web1')], { startedAt: started }));
  const server = await controlServer(env, 'shop');
  try {
    const view = await viewOf(env, 'shop');
    assert.equal(view.word, WORDS.elsewhere);
    assert.equal(view.pid, process.pid);
    assert.equal(view.startedAt, started);
    assert.deepEqual(view.targets, [{
      kind: 'ssh', name: 'web1', state: 'up', otherRules: false,
    }]);
    assert.deepEqual(server.asked, []);
  } finally {
    await server.close();
  }
});

test('sessionView: running, takes no requests when the process lives and the control socket does not answer', async () => {
  const env = world();
  appendLog(logOf(env, 'shop'), [ready()]);
  writeSessionFile(env, 'shop', liveSession([record('web1')]));
  // No socket at all.
  assert.equal((await viewOf(env, 'shop')).word, WORDS.noRequests);
  // A socket that takes the connection and never answers: the wait ends at its limit.
  const silent = await silentServer(env, 'shop');
  try {
    const view = await viewOf(env, 'shop', { waitMs: 50 });
    assert.equal(view.word, WORDS.noRequests);
    assert.deepEqual(statesOf(view), { web1: 'up' });
  } finally {
    await silent.close();
  }
  // A state folder so long that no control socket can be made there.
  const long = world({ shop: { ssh: [web1] } }, 'x'.repeat(120));
  writeSessionFile(long, 'shop', liveSession([record('web1')]));
  assert.throws(() => controlSocketPath(own(long, 'shop')), /socket path too long/);
  assert.equal((await viewOf(long, 'shop')).word, WORDS.noRequests);
});

test('sessionView: running here for a project of this screen, the default too', async () => {
  const env = world({ default: { ssh: [web1] }, shop: { ssh: [web1] } });
  writeSessionFile(env, null, liveSession([record('web1')], { project: undefined }));
  const view = await viewOf(env, null, { here: new Set([null]) });
  assert.equal(view.project, null);
  assert.equal(view.word, WORDS.here);
  assert.deepEqual(statesOf(view), { web1: 'up' });
  // A start of this screen that has not written its session file yet.
  const opened = await viewOf(env, 'shop', { here: new Set(['shop', null]) });
  assert.equal(opened.word, WORDS.here);
  assert.deepEqual(opened.targets, []);
  assert.equal((await viewOf(env, 'shop')).word, WORDS.stopped);
});

test('sessionView: closing after a CLOSING line, and stopped after CLOSED', async () => {
  const env = world();
  appendLog(logOf(env, 'shop'), [ready(), call(), closing()]);
  writeSessionFile(env, 'shop', liveSession([record('web1')]));
  // The control socket is not asked once the session is closing.
  const server = await controlServer(env, 'shop');
  try {
    const view = await viewOf(env, 'shop');
    assert.equal(view.word, WORDS.closing);
    assert.deepEqual(statesOf(view), { web1: 'up' });
    assert.equal(view.calls, 1);
  } finally {
    await server.close();
  }
  // The session file is removed at the end of the clean-up, before CLOSED.
  fs.rmSync(path.join(sessionDir(own(env, 'shop')), 'session.json'));
  assert.equal((await viewOf(env, 'shop')).word, WORDS.closing);
  appendLog(logOf(env, 'shop'), [closed()]);
  assert.equal((await viewOf(env, 'shop')).word, WORDS.stopped);
  // A session file that is left over after CLOSED does not run, whatever process has its pid now.
  writeSessionFile(env, 'shop', liveSession([record('web1')]));
  const left = await viewOf(env, 'shop');
  assert.equal(left.word, WORDS.stopped);
  assert.equal(left.pid, null);
  assert.deepEqual(left.targets, []);
});

test('sessionView: opening elsewhere after an OPENING line without READY', async () => {
  const env = world();
  appendLog(logOf(env, 'shop'), [ready(ago(9000)), closing(ago(8000)), closed(ago(7000)), opening()]);
  const view = await viewOf(env, 'shop');
  assert.equal(view.word, WORDS.opening);
  assert.deepEqual(view.targets, []);
  // READY was written and the session file is not there yet, or was taken away: no session runs that can be seen.
  appendLog(logOf(env, 'shop'), [ready()]);
  assert.equal((await viewOf(env, 'shop')).word, WORDS.stopped);
});

test('sessionView: a start that ended without READY, every target SKIPPED, is stopped', async () => {
  const env = world({ shop: { ssh: [web1, db1] } });
  const hour = 3600000;
  appendLog(logOf(env, 'shop'), [
    ready(ago(hour + 9000)), closing(ago(hour + 8000)), closed(ago(hour + 7000)),
    // A warning of the rules before OPENING, and a WARN between OPENING and SKIPPED, as a target with a route has.
    lineOf('target_warn', 'web1', ago(hour + 3000), 'the allow list is empty'),
    opening(ago(hour + 2900), 'web1'), lineOf('target_warn', 'web1', ago(hour + 2800), 'no certificate check'),
    lineOf('target_skipped', 'web1', ago(hour + 2700), 'port 2222 is also used'),
    opening(ago(hour + 2600), 'db1'), lineOf('target_skipped', 'db1', ago(hour + 2500), 'secret not found'),
  ]);
  const project = projectOf(env, 'shop');
  const failed = await sessionView(env, project);
  assert.equal(failed.word, WORDS.stopped);
  // The next start: one target is still without an end.
  appendLog(logOf(env, 'shop'), [
    opening(ago(3000), 'web1'), lineOf('target_skipped', 'web1', ago(2900), 'port 2222 is also used'), opening(ago(2800), 'db1'),
  ]);
  const next = await sessionView(env, project, { last: failed });
  assert.equal(next.word, WORDS.opening);
  assert.equal((await sessionView(env, project)).word, WORDS.opening);
  // A target that opened, with UP or with a WARN in place of UP: READY is still to come.
  appendLog(logOf(env, 'shop'), [lineOf('target_up', 'db1', ago(2700))]);
  assert.equal((await sessionView(env, project, { last: next })).word, WORDS.opening);
  const other = world({ shop: { ssh: [web1, db1] } });
  appendLog(logOf(other, 'shop'), [
    opening(ago(3000), 'web1'), lineOf('target_warn', 'web1', ago(2900), 'the server is old'),
    opening(ago(2800), 'db1'), lineOf('target_skipped', 'db1', ago(2700), 'secret not found'),
  ]);
  assert.equal((await viewOf(other, 'shop')).word, WORDS.opening);
});

test('sessionView: a start may still connect to the first servers of its tunnels, which writes no line', async () => {
  const env = world({ shop: { ssh: [web1], http: [api] } });
  const http = (event, ts) => ({
    ts, event, kind: 'http', target: 'api', message: event === 'target_skipped' ? 'secret not found' : 'through bastion1',
  });
  appendLog(logOf(env, 'shop'), [opening(ago(3000), 'web1'), lineOf('target_skipped', 'web1', ago(2900), 'port 2222 is also used')]);
  const project = projectOf(env, 'shop');
  // Every target so far was SKIPPED, and none with a tunnel: the start may wait at a first server, at a passphrase.
  const first = await sessionView(env, project);
  assert.equal(first.word, WORDS.opening);
  appendLog(logOf(env, 'shop'), [http('target_opening', ago(2000)), http('target_skipped', ago(1900))]);
  assert.equal((await sessionView(env, project, { last: first })).word, WORDS.stopped);
  // A file that is not valid may have had one when the start read it.
  const broken = world({ shop: '{ broken' });
  appendLog(logOf(broken, 'shop'), [opening(ago(3000), 'web1'), lineOf('target_skipped', 'web1', ago(2900), 'secret not found')]);
  assert.equal((await viewOf(broken, 'shop')).word, WORDS.opening);
});

test('sessionView: the ports of the owner open last, so a start whose ports were all SKIPPED is stopped, also with a tunnel in its file', async () => {
  const env = world({
    shop: {
      portforwards: {
        ssh: [{
          name: 'admin-ui', to: 'web7.example.com:8080', host: 'bastion7', localPort: 18080,
        }],
      },
      http: [api],
    },
  });
  const port = (event, ts) => ({ ts, event, kind: 'fwd', target: 'admin-ui', ...(event === 'target_skipped' ? { message: 'port 18080 could not be opened: EADDRINUSE' } : {}) });
  appendLog(logOf(env, 'shop'), [port('target_opening', ago(2000))]);
  const project = projectOf(env, 'shop');
  const first = await sessionView(env, project);
  assert.equal(first.word, WORDS.opening);
  appendLog(logOf(env, 'shop'), [port('target_skipped', ago(1900))]);
  assert.equal((await sessionView(env, project, { last: first })).word, WORDS.stopped);
  // A session with only ports open has no target, and its lines make none.
  appendLog(logOf(env, 'shop'), [port('target_opening', ago(900)), port('target_up', ago(800)), ready(ago(700))]);
  writeSessionFile(env, 'shop', { ...liveSession([]), selected: [], forwards: [{ name: 'admin-ui', state: 'up' }] });
  const running = await sessionView(env, project);
  assert.deepEqual([running.word, running.targets, running.moreTargets], [WORDS.noRequests, [], 0]);
});

test('sessionView: a target through a cluster makes no start wait: its cluster was SKIPPED and it was not picked, so the start is stopped', async () => {
  const env = world({
    shop: {
      kubernetes: [{
        name: 'k8s-dev', kubeconfig: '~/k8s-dev.yaml', proxyPort: 18001, allow: ['get ...'],
      }],
      portforwards: { kubernetes: [{ name: 'orders-way', target: 'k8s-dev', to: 'orders.shop.svc:5432' }] },
      postgres: [{
        name: 'orders', portforward: 'orders-way', database: 'orders', user: 'agent_ro', passwordEnv: 'PG_PASS', allow: ['select 1'],
      }],
    },
  });
  const project = projectOf(env, 'shop');
  assert.deepEqual(project.targets.map((t) => [t.name, t.tunnel, t.forward]), [['k8s-dev', false, null], ['orders', false, 'orders-way']]);
  const cluster = (event, ts) => ({ ts, event, kind: 'kubernetes', target: 'k8s-dev', ...(event === 'target_skipped' ? { message: 'port 18001 is also used' } : {}) });
  appendLog(logOf(env, 'shop'), [cluster('target_opening', ago(2000)), cluster('target_skipped', ago(1900))]);
  assert.equal((await sessionView(env, project)).word, WORDS.stopped);
});

test('sessionView: a start killed while it opened does not keep a later failed start opening', async () => {
  const env = world({ shop: { ssh: [web1, db1] } });
  // Killed with SIGKILL at the open of web1: its OPENING has no end. A later start opens only db1, which is SKIPPED.
  appendLog(logOf(env, 'shop'), [
    opening(ago(9000), 'web1'),
    opening(ago(3000), 'db1'), lineOf('target_skipped', 'db1', ago(2900), 'secret not found'),
  ]);
  const project = projectOf(env, 'shop');
  const first = await sessionView(env, project);
  assert.equal(first.word, WORDS.stopped);
  // Killed after web1 opened, before READY: a later start that opens web1 again begins a new attempt.
  appendLog(logOf(env, 'shop'), [
    opening(ago(2000), 'web1'), lineOf('target_up', 'web1', ago(1900)),
    opening(ago(1000), 'web1'), lineOf('target_skipped', 'web1', ago(900), 'port 2222 is also used'),
  ]);
  assert.equal((await sessionView(env, project, { last: first })).word, WORDS.stopped);
});

test('sessionView: the pid of a killed session is not the pid of the next start', async () => {
  const env = world();
  const dead = deadPid();
  // A session killed with SIGKILL after READY, then a start that is stopped while it opens: it is closing.
  appendLog(logOf(env, 'shop'), [{ ...ready(ago(9000)), pid: dead }, opening(ago(3000)), closing(ago(2000))]);
  assert.equal((await viewOf(env, 'shop')).word, WORDS.closing);
  // An OPENING of a reconnect is part of the session of that READY: killed in its clean-up, it is stopped.
  const other = world();
  appendLog(logOf(other, 'shop'), [
    { ...ready(ago(9000)), pid: dead }, lineOf('target_reconnect', 'web1', ago(3100)), opening(ago(3000)), closing(ago(2000)),
  ]);
  assert.equal((await viewOf(other, 'shop')).word, WORDS.stopped);
});

test('sessionView: closing without a session file is stopped once the process of its READY is gone', async () => {
  const env = world();
  appendLog(logOf(env, 'shop'), [{ ...ready(ago(9000)), pid: deadPid() }, call(ago(8000)), closing(ago(7000))]);
  const project = projectOf(env, 'shop');
  const gone = await sessionView(env, project);
  assert.equal(gone.word, WORDS.stopped);
  assert.equal(gone.calls, 1);
  // A pid that is no number is no process either.
  const odd = world();
  appendLog(logOf(odd, 'shop'), [{ ...ready(ago(9000)), pid: 'web1' }, closing(ago(7000))]);
  assert.equal((await viewOf(odd, 'shop')).word, WORDS.stopped);
  // A stop asked while a later start opened: CLOSING without READY has no pid, and is closing until CLOSED.
  appendLog(logOf(env, 'shop'), [closed(ago(6000)), opening(ago(3000)), closing(ago(2000))]);
  assert.equal((await sessionView(env, project, { last: gone })).word, WORDS.closing);
  appendLog(logOf(env, 'shop'), [closed(ago(1000))]);
  assert.equal((await sessionView(env, project)).word, WORDS.stopped);
});

test('sessionView: a project that starts elsewhere while the screen is open', async () => {
  const env = world();
  const project = projectOf(env, 'shop');
  appendLog(logOf(env, 'shop'), [ready(ago(9000)), call(ago(8500)), closing(ago(8000)), closed(ago(7000))]);
  const first = await sessionView(env, project);
  assert.equal(first.word, WORDS.stopped);
  assert.equal(first.calls, 1);
  // Another terminal starts the project: OPENING, then UP, then READY and its session file.
  appendLog(logOf(env, 'shop'), [opening(ago(3000))]);
  const second = await sessionView(env, project, { last: first });
  assert.equal(second.word, WORDS.opening);
  appendLog(logOf(env, 'shop'), [lineOf('target_up', 'web1', ago(2500)), ready(ago(2000))]);
  writeSessionFile(env, 'shop', liveSession([record('web1')]));
  const server = await controlServer(env, 'shop');
  try {
    const third = await sessionView(env, project, { last: second });
    assert.equal(third.word, WORDS.elsewhere);
    assert.deepEqual(statesOf(third), { web1: 'up' });
    assert.equal(third.calls, 0);
    const at = ago(10);
    appendLog(logOf(env, 'shop'), [call(at), lineOf('target_down', 'web1', ago(5), 'connection lost')]);
    const fourth = await sessionView(env, project, { last: third });
    assert.equal(fourth.calls, 1);
    assert.equal(fourth.lastCall, at);
    assert.deepEqual(statesOf(fourth), { web1: 'down' });
    // The same last view twice: the lines are not counted twice.
    const again = await sessionView(env, project, { last: third });
    assert.deepEqual(again, fourth);
    assert.deepEqual(server.asked, []);
  } finally {
    await server.close();
  }
});

test('sessionView: the state of a target is the session file, then the lines after the last session_start', async () => {
  const env = world({ shop: { ssh: [web1, db1, app1] } });
  appendLog(logOf(env, 'shop'), [
    // Lines of an earlier session and of the opening do not count.
    ready(ago(9000)), lineOf('target_down', 'app1', ago(8900), 'connection lost'), closing(ago(8800)), closed(ago(8700)),
    lineOf('target_skipped', 'app1', ago(8000), 'port 5432 is also used'), lineOf('target_up', 'web1', ago(7900)),
    ready(ago(7000)),
    lineOf('target_down', 'web1', ago(6000), 'ssh: Could not resolve hostname bastion1'),
    lineOf('target_down', 'db1', ago(5000), 'connection lost'), lineOf('target_recovered', 'db1', ago(4000), 'connection is back'),
    // A line of a target that is no record and no part of the selection, and lines without a kind or a name.
    lineOf('target_down', 'other1', ago(3000), 'connection lost'),
    { ts: ago(3000), event: 'target_down', target: 'web1' }, { ts: ago(3000), event: 'target_down', kind: 'ssh', target: 5 },
    // A line about the target of another kind of the same name.
    { ts: ago(2000), event: 'target_up', kind: 'kube', target: 'web1' },
  ]);
  writeSessionFile(env, 'shop', liveSession([
    record('web1'), record('db1'), record('app1', { state: 'down', reason: 'port 18001 is already in use' }),
    { kind: 'kubernetes', name: 'kube1', state: 'auth' }, { kind: 'ssh', name: 'mid1', state: 'connecting' },
  ], { selected: [{ kind: 'ssh', name: 'web1' }, { kind: 'ssh', name: 'gone1' }, { kind: 'ssh', name: 'db1' }] }));
  const view = await viewOf(env, 'shop');
  // The selection's order first, a selected target without a record is skipped, then the other records.
  assert.deepEqual(view.targets.map((t) => t.name), ['web1', 'gone1', 'db1', 'app1', 'kube1', 'mid1']);
  assert.deepEqual(statesOf(view), {
    web1: 'down',
    gone1: 'skipped',
    db1: 'up',
    app1: 'down',
    kube1: 'down',
    mid1: 'connecting',
  });
  assert.equal(view.targets.find((t) => t.name === 'kube1').kind, 'kubernetes');
  // A state comes without its reason, of a line or of the file: one can name a host, a port or a file, and no screen
  // shows it. The reason is on the DOWN or SKIPPED line of the log.
  for (const target of view.targets) assert.deepEqual(Object.keys(target), ['kind', 'name', 'state', 'otherRules']);
  for (const value of ['bastion1', '18001', 'connection', 'resolve']) assert.ok(!JSON.stringify(view).includes(value), value);
});

test('sessionView: a target that went down an hour ago, more than 2,000 entries back in an older log file', async () => {
  const env = world({ shop: { ssh: [web1, db1] } });
  const hour = 3600000;
  const older = [ready(ago(hour + 1000)), lineOf('target_down', 'web1', ago(hour), 'connection lost')];
  for (let i = 0; i < 2100; i += 1) older.push(call(ago(hour - i * 1000)));
  appendLog(olderLog(env, 'shop', '20261215-080000'), [call(ago(2 * hour))]);
  appendLog(olderLog(env, 'shop', '20261215-090000'), older);
  const last = ago(10);
  const current = [];
  for (let i = 0; i < 500; i += 1) current.push(call(ago(1000 - i)));
  current.push(call(last));
  appendLog(logOf(env, 'shop'), current);
  writeSessionFile(env, 'shop', liveSession([record('web1'), record('db1')]));
  const view = await viewOf(env, 'shop');
  assert.deepEqual(statesOf(view), { web1: 'down', db1: 'up' });
  assert.equal(view.calls, 2601);
  assert.equal(view.lastCall, last);
  // The log of the screen keeps the last 2,000 entries: the DOWN line is not among them.
  const log = followLogs([projectOf(env, 'shop')], () => {});
  try {
    assert.equal(log.of('shop').length, KEPT_ENTRIES);
    assert.ok(log.of('shop').every((item) => item.entry.event === undefined));
  } finally {
    log.stop();
  }
});

test('sessionView: after a target_reconnect the session file counts again once it is newer', async () => {
  const env = world({ shop: { ssh: [web1, db1, app1] } });
  const reconnectAt = Date.now() - 60000;
  const iso = (ms) => new Date(ms).toISOString();
  appendLog(logOf(env, 'shop'), [
    ready(ago(120000)),
    lineOf('target_down', 'web1', ago(100000), 'connection lost'),
    // web1: the WARN line of the open replaced UP, so only the file says it is up.
    lineOf('target_reconnect', 'web1', iso(reconnectAt), 'the owner asked to connect this target again'),
    lineOf('target_opening', 'web1', iso(reconnectAt + 100)), lineOf('target_warn', 'web1', iso(reconnectAt + 200), 'a warning'),
    // db1: up after its reconnect. app1: the reconnect failed.
    lineOf('target_reconnect', 'db1', iso(reconnectAt)), lineOf('target_up', 'db1', iso(reconnectAt + 300)),
    lineOf('target_reconnect', 'app1', iso(reconnectAt)),
    lineOf('target_skipped', 'app1', iso(reconnectAt + 400), 'the reconnect failed inside start'),
  ]);
  const file = writeSessionFile(env, 'shop', liveSession([record('web1'), record('db1')], {
    selected: [{ kind: 'ssh', name: 'web1' }, { kind: 'ssh', name: 'db1' }, { kind: 'ssh', name: 'app1' }],
  }));
  // The file is older than the reconnect: it does not count.
  fs.utimesSync(file, new Date(reconnectAt - 10000), new Date(reconnectAt - 10000));
  assert.deepEqual(statesOf(await viewOf(env, 'shop')), {
    web1: 'connecting', db1: 'up', app1: 'skipped',
  });
  // The file is newer than the reconnect: it counts, and the lines after the reconnect come on top of it.
  fs.utimesSync(file, new Date(reconnectAt + 10000), new Date(reconnectAt + 10000));
  const newer = await viewOf(env, 'shop');
  assert.deepEqual(statesOf(newer), {
    web1: 'up', db1: 'up', app1: 'skipped',
  });
  appendLog(logOf(env, 'shop'), [lineOf('target_down', 'web1', ago(10), 'connection lost')]);
  assert.deepEqual(statesOf(await viewOf(env, 'shop', { last: newer })), {
    web1: 'down', db1: 'up', app1: 'skipped',
  });
});

test('sessionView: calls are counted from the last session_start, once each', async () => {
  const env = world();
  const at = ago(100);
  appendLog(logOf(env, 'shop'), [
    ready(ago(9000)), call(ago(8000)), call(ago(7000)), ready(ago(6000)),
    call(ago(5000), { event: 'call_start', callId: 'c1' }), call(ago(4000), { callId: 'c1' }),
    { ts: ago(3000), event: 'list' }, call(ago(2000), { event: 'call', decision: 'refused' }),
    call(at, { ts: 5 }),
    call(ago(50), { event: 'call_start', callId: 'c2' }),
  ]);
  const view = await viewOf(env, 'shop');
  assert.equal(view.calls, 3);
  assert.equal(view.lastCall, null);
  appendLog(logOf(env, 'shop'), [call(at)]);
  const after = await viewOf(env, 'shop');
  assert.equal(after.calls, 4);
  assert.equal(after.lastCall, at);
});

test('sessionView: a log renamed, cut short or taken away is read again from its start', async () => {
  const env = world();
  const log = logOf(env, 'shop');
  const none = await viewOf(env, 'shop');
  // No log: nothing to read, again.
  const still = await sessionView(env, projectOf(env, 'shop'), { last: none });
  assert.equal(still.calls, 0);
  appendLog(log, [ready(ago(9000)), call(ago(8000))]);
  const first = await sessionView(env, projectOf(env, 'shop'), { last: still });
  assert.equal(first.calls, 1);
  // The start renames the log at its limit and writes on in a new one.
  fs.renameSync(log, olderLog(env, 'shop'));
  appendLog(log, [call(ago(7000))]);
  const second = await sessionView(env, projectOf(env, 'shop'), { last: first });
  assert.equal(second.calls, 2);
  // A log cut short in place.
  fs.truncateSync(log, 0);
  const third = await sessionView(env, projectOf(env, 'shop'), { last: second });
  assert.equal(third.calls, 1);
  // A log taken away, with an older file that is a folder.
  fs.rmSync(log);
  fs.rmSync(olderLog(env, 'shop'));
  fs.mkdirSync(olderLog(env, 'shop', '20261215-100000'));
  const fourth = await sessionView(env, projectOf(env, 'shop'), { last: third });
  assert.equal(fourth.calls, 0);
  assert.equal(fourth.word, WORDS.stopped);
  // A log that is no regular file is not read, and never waited on.
  spawnSync('mkfifo', [log]);
  assert.equal((await viewOf(env, 'shop')).calls, 0);
});

test('sessionView: a session.json with wrong types, wrong names and 10,000 targets', async () => {
  const env = world({ shop: { ssh: [web1] } });
  const many = Array.from({ length: 10000 }, (_, i) => record(`t${i}`));
  const odd = [
    null, 5, 'web1', [], { kind: 'nope', name: 'web1' }, { kind: 'ssh', name: 'Not A Name' }, { kind: 'ssh', name: 42 },
    {
      kind: 'ssh', name: 'web1', state: 7, allow: 'everything', reason: 9,
    },
    record('web1'),
  ];
  writeSessionFile(env, 'shop', liveSession([...odd, ...many], { selected: 'everything', startedAt: 12345 }));
  const project = projectOf(env, 'shop');
  const view = await sessionView(env, project);
  assert.equal(view.word, WORDS.noRequests);
  assert.equal(view.startedAt, null);
  assert.equal(view.targets.length, MAX_TARGETS);
  assert.equal(view.moreTargets, 10002 - MAX_TARGETS);
  // As status shows them: a record of a kind and name that comes twice has a line each time.
  assert.deepEqual(view.targets.slice(0, 2), [
    {
      kind: 'ssh', name: 'web1', state: 'down', otherRules: true,
    },
    {
      kind: 'ssh', name: 'web1', state: 'up', otherRules: false,
    },
  ]);
  assert.equal(view.targets[2].name, 't0');
  // Asked again with the last view, the file that did not change gives the same view, with the same cap.
  let last = view;
  for (let i = 0; i < 20; i += 1) last = await sessionView(env, project, { last });
  assert.deepEqual(last, view);
  // A valid selection of 10,000 gives its order.
  const selected = many.map(({ kind, name }) => ({ kind, name })).reverse();
  writeSessionFile(env, 'shop', liveSession(many, { selected }));
  const ordered = await sessionView(env, project, { last });
  assert.equal(ordered.targets[0].name, 't9999');
  assert.equal(ordered.moreTargets, 10000 - MAX_TARGETS);
  // What is not a session object is no session.
  for (const text of ['[1]', '5', '{not json', `{"pid":${process.pid},"x":"${' '.repeat(4 * 1024 * 1024)}"}`, `{"pid":"${process.pid}"}`]) {
    writeSessionFile(env, 'shop', text);
    const seen = await sessionView(env, project);
    assert.equal(seen.word, WORDS.stopped, text.slice(0, 20));
    assert.deepEqual(seen.targets, []);
  }
  fs.rmSync(path.join(sessionDir(own(env, 'shop')), 'session.json'));
  fs.mkdirSync(path.join(sessionDir(own(env, 'shop')), 'session.json'));
  assert.equal((await sessionView(env, project)).word, WORDS.stopped);
});

test('sessionView and followLogs: values too deep for JSON.stringify do not throw', async () => {
  const env = world({ shop: { ssh: [web1, db1] } });
  const deep = `${'['.repeat(100000)}${']'.repeat(100000)}`;
  const records = `[${JSON.stringify(record('web1')).replace('["uptime"]', deep)}, ${JSON.stringify(record('db1', { block: ['rm *'] }))}]`;
  writeSessionFile(env, 'shop', `{"pid":${process.pid},"startedAt":${deep},"targets":${records}}`);
  appendLog(logOf(env, 'shop'), [
    ready(),
    `{"ts":${deep},"event":"target_reconnect","kind":"ssh","target":"web1"}\n`,
    `{"ts":${deep},"event":"target_reconnect","kind":"ssh","target":"db1"}\n`,
    lineOf('target_up', 'db1', ago(10)),
  ]);
  const view = await viewOf(env, 'shop');
  assert.equal(view.startedAt, null);
  // A reconnect without a time: the file never counts again, only the lines after it do.
  assert.deepEqual(view.targets, [
    {
      kind: 'ssh', name: 'web1', state: 'connecting', otherRules: true,
    },
    {
      kind: 'ssh', name: 'db1', state: 'up', otherRules: false,
    },
  ]);
  const log = followLogs([projectOf(env, 'shop')], () => {});
  try {
    assert.deepEqual(log.of('shop').map((item) => item.entry.event), ['session_start', 'target_reconnect', 'target_reconnect', 'target_up']);
    assert.equal(log.of('shop')[1].time, log.of('shop')[0].time);
  } finally {
    log.stop();
  }
});

test('sessionView: a session with other rules than the file has', async () => {
  const env = world({ shop: { ssh: [web1, db1, app1] }, billing: '{ broken' });
  writeSessionFile(env, 'shop', liveSession([
    record('web1', { allow: ['uptime', 'df'] }),
    record('db1', { block: ['rm *'] }),
    record('app1'),
    record('gone1'),
  ], { selected: [{ kind: 'ssh', name: 'web1' }, { kind: 'ssh', name: 'db1' }, { kind: 'ssh', name: 'app1' }, { kind: 'ssh', name: 'new1' }, { kind: 'ssh', name: 'gone1' }] }));
  const view = await viewOf(env, 'shop');
  assert.deepEqual(Object.fromEntries(view.targets.map((t) => [t.name, t.otherRules])), {
    web1: true, db1: false, app1: false, new1: false, gone1: true,
  });
  writeInventory(env, 'shop', { ssh: [web1, { ...db1, block: ['rm -rf *'] }, { ...app1, block: ['reboot'] }] });
  const changed = await viewOf(env, 'shop');
  assert.deepEqual(Object.fromEntries(changed.targets.map((t) => [t.name, t.otherRules])), {
    web1: true, db1: true, app1: true, new1: false, gone1: true,
  });
  // A target that the file no longer has, and every target of a broken file: the session runs with other rules than
  // the file has. A selected target that was skipped runs no rules.
  writeSessionFile(env, 'billing', liveSession([record('web1')], { selected: [{ kind: 'ssh', name: 'web1' }, { kind: 'ssh', name: 'new1' }] }));
  assert.deepEqual((await viewOf(env, 'billing')).targets.map((t) => [t.name, t.otherRules]), [['web1', true], ['new1', false]]);
});

test('followLogs: read once, then followed; the last 2,000 entries of each project', async () => {
  const env = world({ shop: { ssh: [web1] }, billing: { ssh: [web1] } });
  const base = Date.now() - 100000;
  const iso = (ms) => new Date(ms).toISOString();
  const older = [];
  for (let i = 0; i < 1000; i += 1) older.push(call(iso(base + 2 * i), { argv: [`older ${i}`] }));
  appendLog(olderLog(env, 'shop'), older);
  const current = [];
  for (let i = 0; i < 1500; i += 1) current.push(call(iso(base + 2000 + 2 * i), { argv: [`current ${i}`] }));
  appendLog(logOf(env, 'shop'), current);
  // billing: lines between those of shop, one without a time, and lines that are no entry.
  appendLog(logOf(env, 'billing'), [
    call(iso(base + 2999), { argv: ['billing 1'] }), { tool: 'ssh_exec', target: 'web1', argv: ['billing 2'] },
    '5\n', 'null\n', '[1]\n', 'not json\n', '\n',
    call(iso(base + 4999), { argv: ['billing 3'] }),
  ]);
  appendLog(logOf(env, 'ops'), [call(iso(base), { argv: ['ops 1'] })]);
  const seen = [];
  const projects = readProjects(env).projects;
  const log = followLogs(projects, (item) => seen.push(item), { intervalMs: 20 });
  try {
    const shop = log.of('shop');
    assert.equal(shop.length, KEPT_ENTRIES);
    assert.deepEqual(shop[0].entry.argv, ['older 500']);
    assert.deepEqual(shop.at(-1).entry.argv, ['current 1499']);
    assert.ok(shop.every((item) => item.project === 'shop'));
    assert.deepEqual(log.of('billing').map((item) => item.entry.argv[0]), ['billing 1', 'billing 2', 'billing 3']);
    // A line without a time keeps the time of the line before it.
    assert.equal(log.of('billing')[1].time, base + 2999);
    assert.deepEqual(log.of('ops'), []);
    // All projects together, by time.
    const all = log.all();
    assert.equal(all.length, KEPT_ENTRIES + 3);
    const names = all.map((item) => item.entry.argv[0]);
    assert.ok(names.indexOf('billing 1') === names.indexOf('current 499') + 1);
    assert.equal(names.at(-1), 'billing 3');
    assert.ok(all.every((item, i) => i === 0 || all[i - 1].time <= item.time));
    // A copy is given: changing it changes nothing kept.
    log.of('shop').pop();
    assert.equal(log.of('shop').length, KEPT_ENTRIES);
    // New lines come to onEntry, with their project, and the oldest is dropped.
    appendLog(logOf(env, 'shop'), [call(ago(5), { argv: ['new 1'] })]);
    await waitFor(() => seen.length === 1, 5000, 'the new line');
    assert.equal(seen[0].project, 'shop');
    assert.deepEqual(seen[0].entry.argv, ['new 1']);
    assert.equal(log.of('shop').length, KEPT_ENTRIES);
    assert.deepEqual(log.of('shop')[0].entry.argv, ['older 501']);
    assert.equal(log.of('shop').at(-1), seen[0]);
    // Lines that are no entry are not given.
    appendLog(logOf(env, 'billing'), ['7\n', '"text"\n', call(ago(1), { argv: ['billing 4'] })]);
    await waitFor(() => seen.length === 2, 5000, 'the billing line');
    assert.deepEqual(seen[1].entry.argv, ['billing 4']);
  } finally {
    log.stop();
  }
});

test('followLogs: a call_start whose end was read is not kept, at the first read and later', async () => {
  const env = world();
  appendLog(olderLog(env, 'shop'), [call(ago(9000), { event: 'call_start', callId: 'c1', argv: ['c1 start'] })]);
  // A newer name that is a folder is no log.
  fs.mkdirSync(olderLog(env, 'shop', '20261215-100000'));
  appendLog(logOf(env, 'shop'), [
    call(ago(8000), { callId: 'c1', argv: ['c1 end'] }),
    call(ago(7000), { event: 'call_start', callId: 'c2', argv: ['c2 start'] }),
    call(ago(6000), { event: 'call_start', callId: 'c3', argv: ['c3 start'] }),
    call(ago(5000), { event: 'call_start', argv: ['no id'] }),
  ]);
  const seen = [];
  const log = followLogs([projectOf(env, 'shop')], (item) => seen.push(item), { intervalMs: 20 });
  try {
    assert.deepEqual(log.of('shop').map((item) => item.entry.argv[0]), ['c1 end', 'c2 start', 'c3 start', 'no id']);
    appendLog(logOf(env, 'shop'), [call(ago(10), { callId: 'c2', argv: ['c2 end'] }), call(ago(5), { argv: ['no id end'] })]);
    await waitFor(() => seen.length === 2, 5000, 'the end of c2');
    assert.deepEqual(log.of('shop').map((item) => item.entry.argv[0]), ['c1 end', 'c3 start', 'no id', 'c2 end', 'no id end']);
  } finally {
    log.stop();
  }
});

test('followLogs: a log that is renamed while it is followed is read again from the new file', async () => {
  const env = world();
  appendLog(logOf(env, 'shop'), [call(ago(9000), { argv: ['first'] })]);
  const seen = [];
  const log = followLogs([projectOf(env, 'shop')], (item) => seen.push(item), { intervalMs: 20 });
  try {
    appendLog(logOf(env, 'shop'), [call(ago(5000), { argv: ['before'] })]);
    await waitFor(() => seen.length === 1, 5000, 'the line before the rename');
    fs.renameSync(logOf(env, 'shop'), olderLog(env, 'shop'));
    appendLog(logOf(env, 'shop'), [call(ago(10), { argv: ['after'] })]);
    await waitFor(() => seen.length === 2, 5000, 'the line after the rename');
    assert.deepEqual(log.of('shop').map((item) => item.entry.argv[0]), ['first', 'before', 'after']);
  } finally {
    log.stop();
  }
});

test('followLogs: the first read ends at the last whole line, and the follower reads the rest', async () => {
  const env = world();
  const whole = call(ago(9000), { argv: ['whole'] });
  const part = JSON.stringify(call(ago(8000), { argv: ['part'] }));
  appendLog(logOf(env, 'shop'), [whole, part.slice(0, 20)]);
  const seen = [];
  const log = followLogs([projectOf(env, 'shop')], (item) => seen.push(item), { intervalMs: 20 });
  try {
    assert.deepEqual(log.of('shop').map((item) => item.entry.argv[0]), ['whole']);
    appendLog(logOf(env, 'shop'), [`${part.slice(20)}\n`]);
    await waitFor(() => seen.length === 1, 5000, 'the rest of the line');
    assert.deepEqual(log.of('shop').map((item) => item.entry.argv[0]), ['whole', 'part']);
  } finally {
    log.stop();
  }
});

test('followLogs: a project added later, once; and stop leaves no timer', async () => {
  const env = world({ shop: { ssh: [web1] }, billing: { ssh: [web1] } });
  appendLog(logOf(env, 'billing'), [call(ago(9000), { argv: ['billing 1'] })]);
  const before = timers();
  const seen = [];
  const log = followLogs([projectOf(env, 'shop')], (item) => seen.push(item), { intervalMs: 20 });
  assert.equal(timers(), before + 1);
  log.add(projectOf(env, 'billing'));
  log.add(projectOf(env, 'billing'));
  assert.equal(timers(), before + 2);
  assert.deepEqual(log.of('billing').map((item) => item.entry.argv[0]), ['billing 1']);
  // The log of shop does not exist yet: it is followed from its start once it does.
  appendLog(logOf(env, 'shop'), [call(ago(10), { argv: ['shop 1'] })]);
  appendLog(logOf(env, 'billing'), [call(ago(5), { argv: ['billing 2'] })]);
  await waitFor(() => seen.length === 2, 5000, 'a line of each project');
  assert.deepEqual(seen.map((item) => item.entry.argv[0]).sort(), ['billing 2', 'shop 1']);
  log.stop();
  assert.equal(timers(), before);
  log.add(projectOf(env, 'shop'));
  log.stop();
  assert.equal(timers(), before);
  // The default project's log, with the default's name.
  const main1 = world({ default: { ssh: [web1] } });
  appendLog(logOf(main1, null), [call(ago(10), { argv: ['default 1'] })]);
  const other = followLogs(readProjects(main1).projects, () => {});
  assert.deepEqual(other.of(null).map((item) => [item.project, item.entry.argv[0]]), [[null, 'default 1']]);
  other.stop();
  assert.equal(timers(), before);
});

test('followLogs: an error of onEntry is not swallowed', async () => {
  const env = world();
  const errors = [];
  const log = followLogs([projectOf(env, 'shop')], (item) => {
    throw new Error(`the screen broke at ${item.entry.argv[0]}`);
  }, { intervalMs: 20, onError: (err) => errors.push(err.message) });
  try {
    appendLog(logOf(env, 'shop'), [call(ago(20), { argv: ['one'] })]);
    await waitFor(() => errors.length === 1, 5000, 'the first error');
    // The follower goes on, and the line was kept.
    appendLog(logOf(env, 'shop'), [call(ago(10), { argv: ['two'] })]);
    await waitFor(() => errors.length === 2, 5000, 'the second error');
    assert.deepEqual(errors, ['the screen broke at one', 'the screen broke at two']);
    assert.deepEqual(log.of('shop').map((item) => item.entry.argv[0]), ['one', 'two']);
  } finally {
    log.stop();
  }
  // Without onError, the error is thrown again outside the follower, where the process sees it.
  const caught = [];
  process.setUncaughtExceptionCaptureCallback((err) => caught.push(err.message));
  try {
    const other = followLogs([projectOf(env, 'shop')], () => {
      throw new Error('the screen broke');
    }, { intervalMs: 20 });
    try {
      appendLog(logOf(env, 'shop'), [call(ago(5), { argv: ['three'] })]);
      await waitFor(() => caught.length === 1, 5000, 'the error thrown again');
    } finally {
      other.stop();
    }
  } finally {
    process.setUncaughtExceptionCaptureCallback(null);
  }
  assert.deepEqual(caught, ['the screen broke']);
});

test('followLogs: no entry is given or kept once stop was asked', () => {
  const env = world();
  appendLog(logOf(env, 'shop'), [call(ago(20), { argv: ['first'] })]);
  const seen = [];
  const log = followLogs([projectOf(env, 'shop')], (item) => seen.push(item), { intervalMs: 600000 });
  // The last read of the follower, at its stop, finds this line.
  appendLog(logOf(env, 'shop'), [call(ago(10), { argv: ['late'] })]);
  log.stop();
  assert.deepEqual(seen, []);
  assert.deepEqual(log.of('shop').map((item) => item.entry.argv[0]), ['first']);
});

test('sessionView and followLogs: a log file seen under two names is read once', async () => {
  const env = world();
  appendLog(logOf(env, 'shop'), [call(ago(30), { argv: ['one'] }), call(ago(20), { argv: ['two'] })]);
  // As when the log is renamed between the read of the current file and the list of the older ones.
  fs.linkSync(logOf(env, 'shop'), olderLog(env, 'shop'));
  assert.equal((await viewOf(env, 'shop')).calls, 2);
  const log = followLogs([projectOf(env, 'shop')], () => {});
  try {
    assert.deepEqual(log.of('shop').map((item) => item.entry.argv[0]), ['one', 'two']);
  } finally {
    log.stop();
  }
});

test('followLogs: a log renamed between the first read and the follow is followed from its start', async () => {
  const env = world();
  const file = logOf(env, 'shop');
  appendLog(file, [call(ago(30), { argv: ['old'] })]);
  const project = projectOf(env, 'shop');
  const realStat = fs.statSync;
  let renamed = false;
  // A stand-in for another process that renames the log right after the first read: the new file is longer than the
  // part of the old one that was read.
  fs.statSync = (name, ...rest) => {
    if (name === file && !renamed) {
      renamed = true;
      fs.renameSync(file, olderLog(env, 'shop'));
      appendLog(file, [1, 2, 3].map((n) => call(ago(20), { argv: [`new ${n}`] })));
    }
    return realStat(name, ...rest);
  };
  const seen = [];
  let log;
  try {
    log = followLogs([project], (item) => seen.push(item), { intervalMs: 20 });
  } finally {
    fs.statSync = realStat;
  }
  try {
    assert.ok(renamed);
    await waitFor(() => seen.length === 3, 5000, 'the lines of the new file');
    assert.deepEqual(log.of('shop').map((item) => item.entry.argv[0]), ['old', 'new 1', 'new 2', 'new 3']);
  } finally {
    log?.stop();
  }
});

test('sessionView and followLogs: only the last part of a large log file is read', async () => {
  const env = world();
  // An older file with a session_start, and a current file over the limit whose session_start is cut away.
  appendLog(olderLog(env, 'shop'), [ready(ago(9000)), ...[1, 2, 3].map((n) => call(ago(8000), { argv: [`older ${n}`] }))]);
  const filler = `${'x'.repeat(1024 * 1024 - 1)}\n`;
  appendLog(logOf(env, 'shop'), [
    ready(ago(7000)), call(ago(6500), { argv: ['cut away'] }),
    ...Array.from({ length: Math.ceil(MAX_READ_BYTES / filler.length) }, () => filler),
    call(ago(5000), { argv: ['kept 1'] }), call(ago(4000), { argv: ['kept 2'] }),
  ]);
  const project = projectOf(env, 'shop');
  const first = await sessionView(env, project);
  assert.equal(first.calls, 2);
  assert.equal(first.word, WORDS.stopped);
  // More than the limit written between two views: only its last part is read.
  appendLog(logOf(env, 'shop'), [
    call(ago(3500), { argv: ['skipped'] }),
    ...Array.from({ length: Math.ceil(MAX_READ_BYTES / filler.length) }, () => filler),
    call(ago(3000), { argv: ['kept 3'] }),
  ]);
  assert.equal((await sessionView(env, project, { last: first })).calls, 3);
  const log = followLogs([project], () => {});
  try {
    assert.deepEqual(log.of('shop').map((item) => item.entry.argv[0]), ['kept 3']);
  } finally {
    log.stop();
  }
  // A file that cannot be read throws nothing out of these functions.
  const realRead = fs.readSync;
  fs.readSync = () => {
    throw Object.assign(new Error('i/o error'), { code: 'EIO' });
  };
  try {
    const view = await sessionView(env, project);
    assert.equal(view.calls, 0);
    const broken = followLogs([project], () => {});
    assert.deepEqual(broken.of('shop'), []);
    broken.stop();
  } finally {
    fs.readSync = realRead;
  }
});

test('no function starts a program: no ps, no ssh, nothing', async () => {
  const env = world({ shop: { ssh: [web1] }, billing: '{ broken', ops: { ssh: [web1] } });
  const dead = deadPid();
  appendLog(logOf(env, 'shop'), [ready(), call()]);
  writeSessionFile(env, 'shop', liveSession([record('web1')], { processStartedAt: Date.now() - 60000 }));
  writeSessionFile(env, 'billing', liveSession([record('web1')], { pid: dead }));
  appendLog(logOf(env, 'ops'), [opening()]);
  const names = ['spawn', 'spawnSync', 'exec', 'execSync', 'execFile', 'execFileSync', 'fork'];
  const saved = Object.fromEntries(names.map((name) => [name, childProcess[name]]));
  const started = [];
  for (const name of names) {
    childProcess[name] = (program) => {
      started.push(`${name} ${program}`);
      throw new Error('a program was started');
    };
  }
  syncBuiltinESMExports();
  const server = await controlServer(env, 'shop');
  const before = timers();
  try {
    // The stand-in is seen by a module that imports spawnSync by name, as isLive would run ps.
    assert.throws(() => processStartTime(process.pid), /a program was started/);
    assert.deepEqual(started.splice(0), [`spawnSync ps`]);
    const projects = readProjects(env);
    const words = [];
    for (const project of projects.projects) words.push((await sessionView(env, project, { waitMs: 50 })).word);
    words.push((await sessionView(env, projects.projects[0], { here: new Set(['billing']) })).word);
    assert.deepEqual(words, [WORDS.stopped, WORDS.opening, WORDS.elsewhere, WORDS.here]);
    const seen = [];
    const log = followLogs(projects.projects, (item) => seen.push(item), { intervalMs: 20 });
    appendLog(logOf(env, 'shop'), [call()]);
    await waitFor(() => seen.length === 1, 5000, 'a followed line');
    log.stop();
  } finally {
    Object.assign(childProcess, saved);
    syncBuiltinESMExports();
    await server.close();
  }
  assert.deepEqual(started, []);
  assert.equal(timers(), before);
});

test('sessionView with askOnce: the control socket is asked again only when the session file changed', async () => {
  const env = world();
  appendLog(logOf(env, 'shop'), [ready()]);
  writeSessionFile(env, 'shop', liveSession([record('web1')]));
  fs.mkdirSync(socketDir(own(env, 'shop')), { recursive: true });
  let connections = 0;
  const server = net.createServer((conn) => {
    connections += 1;
    conn.on('data', () => conn.end('{}\n'));
  });
  await new Promise((resolve) => { server.listen(controlSocketPath(own(env, 'shop')), resolve); });
  try {
    const first = await viewOf(env, 'shop', { askOnce: true });
    const second = await viewOf(env, 'shop', { askOnce: true, last: first });
    const third = await viewOf(env, 'shop', { askOnce: true, last: second });
    assert.deepEqual([first.word, second.word, third.word, connections], [WORDS.elsewhere, WORDS.elsewhere, WORDS.elsewhere, 1]);
    // Without askOnce, as the interactive screen asks: every time.
    await viewOf(env, 'shop', { last: third });
    assert.equal(connections, 2);
    writeSessionFile(env, 'shop', liveSession([record('web1')], { startedAt: ago(1) }));
    const fourth = await viewOf(env, 'shop', { askOnce: true, last: third });
    await viewOf(env, 'shop', { askOnce: true, last: fourth });
    assert.equal(connections, 3);
  } finally {
    server.close();
  }
});

test('inventoryOf: the valid inventory of a Project, null for one whose file is not valid; LINE_STATES', () => {
  const env = world({ shop: { ssh: [web1] }, broken: '{ not json' });
  const { projects } = readProjects(env);
  assert.deepEqual(inventoryOf(projects.find((p) => p.name === 'shop')).ssh.map((t) => t.name), ['web1']);
  assert.equal(inventoryOf(projects.find((p) => p.name === 'broken')), null);
  assert.equal(LINE_STATES.get('target_reconnect'), 'connecting');
});

test('sessionView with a tally of the caller reads no log; sessionTargets reads the session file alone', async () => {
  const env = world();
  writeSessionFile(env, 'shop', liveSession([record('web1')]));
  // The log file says nothing; the tally given says that the session ran a call and ended.
  appendLog(logOf(env, 'shop'), []);
  const tally = newLogTally();
  for (const entry of [ready(), call(), closing(), closed()]) feedLogTally(tally, entry);
  const view = await viewOf(env, 'shop', { tally });
  assert.deepEqual([view.word, view.calls], [WORDS.stopped, 1]);
  const project = projectOf(env, 'shop');
  assert.deepEqual(sessionTargets(env, project), [{
    kind: 'ssh', name: 'web1', state: 'up', otherRules: false,
  }]);
  writeSessionFile(env, 'shop', liveSession([record('web1')], { pid: deadPid() }));
  assert.deepEqual(sessionTargets(env, project), []);
  fs.rmSync(path.join(sessionDir(own(env, 'shop')), 'session.json'));
  assert.deepEqual(sessionTargets(env, project), []);
});
