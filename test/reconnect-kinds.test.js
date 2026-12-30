import test, { after, afterEach } from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { askControl } from '../src/server/control.js';
import { closeCluster } from '../src/kinds/kubernetes/cluster.js';
import { SESSION_BUDGET } from '../src/kinds/mcp/export.js';
import { listWatch, listedTools } from '../src/server/mcp.js';
import { sessionDir, withProject } from '../src/inventory/paths.js';
import { processStartTime, writeSession } from '../src/server/session.js';
import { CONNECTING_WHY, callTool } from '../src/server/tools.js';
import {
  alive, cleanupAll, fakeKubectl, freePorts, launch, makeWorld, ready, stopWith, waitFor,
} from './start-helpers.js';
import { pidsOf } from './tunnel-helpers.js';
import { rowRe } from './start-rows.js';
import { tempDir } from './temp.js';

// What two kinds need at a reconnect: a Kubernetes target checks its ports again just before its open, and keeps its
// port; the tools file of the mcp kind takes the new tool list of the target connected again, and when the 1 MiB budget
// of a session runs out only that list is cut. start runs in-process with the fake kubectl and the stand-in MCP
// server; the reconnect is one request on the control socket of start.

const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const LIMIT = { timeout: 60000 };
const STAND_IN = fileURLToPath(new URL('./fixtures/mcp-server.js', import.meta.url));
const CUT_WORDS = 'more tools are not exported: the tools of a session take at most 1 MiB';
const LIST_CHANGED = '{"jsonrpc":"2.0","method":"notifications/tools/list_changed"}\n';

after(() => cleanupAll());
// Every start of a test is stopped when the test ends, also when it failed, so that one failure stays one failure.
const runs = new Set();
afterEach(async () => {
  for (const run of runs) {
    run.proc.emit('SIGINT');
    await run.done.catch(() => {});
  }
  runs.clear();
});

const begin = (w) => {
  const run = launch(w, { all: true }, { limits: { followMs: 50 } });
  runs.add(run);
  return run;
};
async function readyAll(run, w) {
  await ready(run);
  await waitFor(() => fs.existsSync(w.controlSocket), 20000, 'the control socket');
}
// One request on the control socket: the messages before the end, and how it ended.
async function reconnect(w, name) {
  const messages = [];
  const result = await askControl(w.controlSocket, name, (message) => messages.push(message));
  return { messages, result };
}
const sessionOf = (w) => JSON.parse(fs.readFileSync(path.join(w.sessionDir, 'session.json'), 'utf8'));
const recordOf = (w, name) => sessionOf(w).targets.find((t) => t.name === name);
const toolsOf = (w) => JSON.parse(fs.readFileSync(path.join(w.sessionDir, 'mcp-tools.json'), 'utf8'));
const linesOf = (text, re) => text.split('\n').filter((line) => re.test(line));

// The world of makeWorld with the inventory given in place of its own; the control socket is in its socket folder.
async function world({ kubernetes = [], inventory = null } = {}) {
  const w = await makeWorld({ ssh: [], kubernetes, extraEnv: { NO_COLOR: '1' } });
  if (inventory !== null) fs.writeFileSync(path.join(w.env[CONFIG_KEY], 'inventory.json'), JSON.stringify(inventory));
  w.controlSocket = path.join(w.socketDir, 'ctl-sock');
  return w;
}

// The pid of the proxy process of lab, from the pid file that its open wrote, or null when there is none.
const proxyPid = (w) => {
  try {
    return JSON.parse(fs.readFileSync(path.join(w.socketDir, 'kube-lab.pid'), 'utf8')).pid;
  } catch {
    return null;
  }
};
const kubeconfigOf = (w) => fs.readFileSync(path.join(w.sessionDir, 'kubeconfig'), 'utf8');

test('kubernetes: a reconnect keeps the proxy port, in kubeconfig and in the record, and the old proxy process is gone', LIMIT, async () => {
  const w = await world({ kubernetes: [{}] });
  const port = w.kube[0].proxyPort;
  const run = begin(w);
  await readyAll(run, w);
  const first = proxyPid(w);
  assert.ok(Number.isInteger(first) && alive(first));
  const config = kubeconfigOf(w);
  assert.ok(config.includes(`server: http://127.0.0.1:${port}\n`));
  const before = sessionOf(w);
  assert.equal(recordOf(w, 'lab').proxyPort, port);

  assert.deepEqual(await reconnect(w, 'lab'), { messages: [{ line: 'kube lab UP' }], result: { end: 0 } });
  const second = proxyPid(w);
  assert.ok(Number.isInteger(second) && second !== first);
  assert.equal(alive(first), false, 'the old proxy process is gone');
  assert.ok(alive(second));
  assert.equal(kubeconfigOf(w), config);
  assert.deepEqual(sessionOf(w), before, 'the same record: the same port, the same state');
  assert.equal(await stopWith(run), 0);
  assert.equal(alive(second), false);
});

test('kubernetes: a port that another project took meanwhile skips the target at its reconnect, with the text of start', LIMIT, async () => {
  const w = await world({ kubernetes: [{}] });
  const port = w.kube[0].proxyPort;
  const run = begin(w);
  await readyAll(run, w);
  const first = proxyPid(w);
  // A live session of the project ops, written now, names the same port: its start came after this one.
  const ops = sessionDir(withProject(w.env, 'ops'));
  const started = processStartTime(process.pid);
  writeSession(ops, {
    version: 1,
    pid: process.pid,
    startedAt: new Date().toISOString(),
    ...(started === null ? {} : { processStartedAt: started }),
    targets: [{ kind: 'kubernetes', name: 'lab', proxyPort: port }],
  });
  const errBefore = run.proc.stderr.text.length;
  const why = `port ${port} is also used by project "ops"; give each project its own port`;
  assert.deepEqual(await reconnect(w, 'lab'), { messages: [{ line: `kube lab SKIPPED ${why}` }], result: { end: 1 } });
  // A failed open: the SKIPPED line of start, never the text of a step that threw.
  const said = run.proc.stderr.text.slice(errBefore);
  assert.match(said, new RegExp(`kube +lab +SKIPPED +${why.replace(/[.;]/g, '\\$&')}\\n$`));
  assert.ok(!said.includes('the reconnect failed inside ksproxy start'));
  // The old proxy was closed before the open, and no new one was started.
  assert.equal(alive(first), false);
  assert.equal(proxyPid(w), null);
  // lab leaves the record and kubeconfig; it stays selected, so it can be connected again.
  const session = sessionOf(w);
  assert.deepEqual(session.targets, []);
  assert.deepEqual(session.selected, [{ kind: 'kubernetes', name: 'lab' }]);
  assert.ok(!kubeconfigOf(w).includes('lab'));

  // The other project gave the port back, but an inventory file of a project cannot be read now: the ports cannot be
  // checked, and the open fails with the text of start too.
  fs.rmSync(path.join(ops, 'session.json'));
  const projects = path.join(w.env[CONFIG_KEY], 'projects');
  fs.mkdirSync(projects);
  fs.writeFileSync(path.join(projects, 'shop.json'), 'not json');
  assert.deepEqual(await reconnect(w, 'lab'), {
    messages: [{ line: `kube lab SKIPPED could not read "${path.join(projects, 'shop.json')}" to check its ports` }], result: { end: 1 },
  });
  assert.equal(proxyPid(w), null);

  // Once the file is gone, the target opens again at the same port.
  fs.rmSync(path.join(projects, 'shop.json'));
  assert.deepEqual(await reconnect(w, 'lab'), { messages: [{ line: 'kube lab UP' }], result: { end: 0 } });
  assert.equal(recordOf(w, 'lab').proxyPort, port);
  assert.ok(kubeconfigOf(w).includes(`server: http://127.0.0.1:${port}\n`));
  assert.equal(await stopWith(run), 0);
});

// A stand-in MCP server whose tool list is the file it returns, read again at each tools/list.
function server(dir, name, tools) {
  const toolsFile = path.join(dir, `${name}-tools.json`);
  const options = path.join(dir, `${name}-server.json`);
  fs.writeFileSync(toolsFile, JSON.stringify(tools));
  fs.writeFileSync(options, JSON.stringify({ toolsFile }));
  return { toolsFile, command: [process.execPath, STAND_IN, `@${options}`] };
}
const plainTool = (name) => ({ name, description: `the tool ${name}`, inputSchema: { type: 'object', properties: { q: { type: 'string' } } } });

test('mcp: after a reconnect the tools file holds the new tool list, the session keeps its pid, and ksproxy mcp is told once', LIMIT, async () => {
  const dir = tempDir('ksp-again-');
  const cf = server(dir, 'cloudflare', [plainTool('search')]);
  const w = await world({
    inventory: {
      mcp: [{
        name: 'cloudflare', command: cf.command, description: 'cloudflare server', allow: ['search', 'fetch'],
      }],
    },
  });
  const run = begin(w);
  await readyAll(run, w);
  const before = toolsOf(w);
  assert.deepEqual(before.tools.map((t) => t.definition.name), ['cloudflare__search']);
  assert.deepEqual(recordOf(w, 'cloudflare').tools, ['search']);
  const session = sessionOf(w);
  // The agent's side: it was given the list of now.
  const written = [];
  const watch = listWatch(w.env, (text) => written.push(text));
  assert.equal(watch.declare(), true);
  watch.gave(listedTools(w.env));
  assert.equal(watch.tick(), false);

  fs.writeFileSync(cf.toolsFile, JSON.stringify([plainTool('search'), plainTool('fetch')]));
  assert.deepEqual(await reconnect(w, 'cloudflare'), { messages: [{ line: 'mcp cloudflare UP' }], result: { end: 0 } });
  const now = toolsOf(w);
  assert.deepEqual(now.tools.map((t) => t.definition.name), ['cloudflare__search', 'cloudflare__fetch']);
  assert.deepEqual([now.pid, now.processStartedAt], [before.pid, before.processStartedAt]);
  assert.deepEqual(recordOf(w, 'cloudflare').tools, ['search', 'fetch']);
  const after = sessionOf(w);
  assert.deepEqual([after.pid, after.processStartedAt, after.startedAt], [session.pid, session.processStartedAt, session.startedAt]);
  assert.equal(watch.tick(), true);
  assert.deepEqual(written, [LIST_CHANGED]);
  assert.equal(watch.tick(), false);
  watch.stop();
  assert.equal(await stopWith(run), 0);
});

// Tools of about SIZE bytes of definition each: the schema of each holds a description of SIZE characters.
const SIZE = 50000;
const bigTool = (name) => ({
  name, description: `the tool ${name}`, inputSchema: { type: 'object', properties: { q: { type: 'string', description: 'x'.repeat(SIZE) } } },
});
// The names have one length, t00 to t13, so that every definition has the same size.
const toolName = (i) => `t${String(i).padStart(2, '0')}`;
const bigTools = (count) => Array.from({ length: count }, (_, i) => bigTool(toolName(i)));
const RULES = Array.from({ length: 14 }, (_, i) => toolName(i));
const bytesOf = (tools) => tools.reduce((sum, t) => sum + Buffer.byteLength(JSON.stringify(t.definition)), 0);
// The entries of one target in a tools file, as their names and a digest of the whole entries, so that a difference
// shows short.
const ofTarget = (file, name) => {
  const tools = file.tools.filter((t) => t.target === name);
  return { names: tools.map((t) => t.definition.name), digest: createHash('sha256').update(JSON.stringify(tools)).digest('hex'), tools };
};
const same = (a, b) => assert.deepEqual([a.names, a.digest], [b.names, b.digest]);
// The lines of start that say a list was cut, as [target, count]: a said row of the table at start, a log line at a reconnect.
const cutLines = (text) => linesOf(text, /more tools are not exported/).map((line) => {
  const [, name, count] = line.match(/(?:^| )mcp +(m[12]) +(\d+) /);
  assert.ok(line.endsWith(`${count} ${CUT_WORDS}`), line);
  return [name, Number(count)];
});

// The count of each UP entry of the audit log, in order, as [target, count].
const upCounts = (w) => fs.readFileSync(w.auditLog, 'utf8').trim().split('\n').map((line) => JSON.parse(line))
  .filter((entry) => entry.event === 'target_up').map((entry) => [entry.target, entry.count]);

test('mcp: when the budget of a session runs out at a reconnect, only the list of the target connected again is cut, and each UP count is what the file gives', LIMIT, async () => {
  const dir = tempDir('ksp-again-');
  const m1 = server(dir, 'm1', bigTools(12));
  const m2 = server(dir, 'm2', bigTools(12));
  const entry = (name, s) => ({
    name, command: s.command, description: `${name} server`, allow: RULES,
  });
  const w = await world({ inventory: { mcp: [entry('m1', m1), entry('m2', m2)] } });
  const run = begin(w);
  await readyAll(run, w);
  // At start m1 fits whole and m2 is cut by n: the two lists fill the budget.
  const start = toolsOf(w);
  const size = bytesOf(ofTarget(start, 'm1').tools) / 12;
  assert.equal(ofTarget(start, 'm1').names.length, 12);
  const kept2 = ofTarget(start, 'm2').names.length;
  assert.ok(kept2 > 0 && kept2 < 12);
  assert.ok(bytesOf(start.tools) <= SESSION_BUDGET && bytesOf(start.tools) + size > SESSION_BUDGET);
  assert.deepEqual(cutLines(run.proc.stderr.text), [['m2', 12 - kept2]]);
  assert.equal(recordOf(w, 'm2').tools.length, kept2);
  assert.deepEqual(upCounts(w), [['m1', '12 of 12 tools'], ['m2', `${kept2} of 12 tools`]]);
  const m2Tools = ofTarget(start, 'm2');
  const m2Record = recordOf(w, 'm2');

  // m1 grew: its reconnect cuts m1 only, to what m2 leaves of the budget, and says so for m1 only.
  fs.writeFileSync(m1.toolsFile, JSON.stringify(bigTools(14)));
  let errBefore = run.proc.stderr.text.length;
  assert.deepEqual(await reconnect(w, 'm1'), { messages: [{ line: 'mcp m1 UP' }], result: { end: 0 } });
  let now = toolsOf(w);
  same(ofTarget(now, 'm2'), m2Tools);
  assert.deepEqual(recordOf(w, 'm2'), m2Record);
  const kept1 = ofTarget(now, 'm1').names.length;
  assert.equal(kept1, Math.floor((SESSION_BUDGET - bytesOf(m2Tools.tools)) / size));
  assert.ok(kept1 < 14);
  assert.deepEqual(upCounts(w).at(-1), ['m1', `${kept1} of 14 tools`]);
  assert.deepEqual(recordOf(w, 'm1').tools, RULES.slice(0, kept1));
  assert.deepEqual(cutLines(run.proc.stderr.text.slice(errBefore)), [['m1', 14 - kept1]]);
  assert.deepEqual([now.pid, now.processStartedAt], [start.pid, start.processStartedAt]);

  // A reconnect of m1 that fails: m1 leaves the file, and m2 keeps its list as it was; nothing is said of a cut.
  fs.writeFileSync(m1.toolsFile, 'not a list');
  errBefore = run.proc.stderr.text.length;
  assert.equal((await reconnect(w, 'm1')).result.end, 1);
  now = toolsOf(w);
  same(ofTarget(now, 'm2'), m2Tools);
  assert.equal(now.tools.length, m2Tools.names.length);
  assert.deepEqual(recordOf(w, 'm2'), m2Record);
  assert.deepEqual(cutLines(run.proc.stderr.text.slice(errBefore)), []);

  // m1 shrank: it opens whole. Then a reconnect of m2 gives m2 its whole list, which fits now; m1 keeps its list.
  fs.writeFileSync(m1.toolsFile, JSON.stringify(bigTools(2)));
  errBefore = run.proc.stderr.text.length;
  assert.deepEqual(await reconnect(w, 'm1'), { messages: [{ line: 'mcp m1 UP' }], result: { end: 0 } });
  const m1Tools = ofTarget(toolsOf(w), 'm1');
  assert.equal(m1Tools.names.length, 2);
  assert.deepEqual(upCounts(w).at(-1), ['m1', '2 of 2 tools']);
  assert.deepEqual(await reconnect(w, 'm2'), { messages: [{ line: 'mcp m2 UP' }], result: { end: 0 } });
  now = toolsOf(w);
  same(ofTarget(now, 'm1'), m1Tools);
  assert.equal(ofTarget(now, 'm2').names.length, 12);
  assert.deepEqual(upCounts(w).at(-1), ['m2', '12 of 12 tools']);
  assert.deepEqual(now.tools.map((t) => t.target), [...Array(2).fill('m1'), ...Array(12).fill('m2')], 'in selection order');
  assert.deepEqual(recordOf(w, 'm2').tools, RULES.slice(0, 12));
  assert.deepEqual(cutLines(run.proc.stderr.text.slice(errBefore)), []);
  assert.equal(await stopWith(run), 0);
});

// The proxy of a Kubernetes target at a reconnect: one that ignores SIGTERM is killed, and its exit is waited for
// before the new one starts; a target behind a jump host has its own ssh connection closed, and its local port free,
// before its new open.
const kubeKey = (name) => ['KSPROXY', name].join('_');
const portFree = (port) => new Promise((resolve) => {
  const probe = net.createServer();
  probe.once('error', () => resolve(false));
  probe.listen(port, '127.0.0.1', () => probe.close(() => resolve(true)));
});

// One GET /version to the port, ended after at most 300 ms; it settles whatever the answer.
const askVersion = (port) => new Promise((resolve) => {
  const req = http.get({ host: '127.0.0.1', port, path: '/version' }, (res) => {
    res.resume();
    res.on('end', resolve);
  });
  req.setTimeout(300, () => req.destroy());
  req.on('error', resolve);
  req.on('close', resolve);
});
// The proxy stand-in on a free port, once THIS child listens there: it answers the first GET /version and holds the
// next ones, each held one adding a line to a file of its own (a proxy of another test that took the port writes to
// another file). A child that could not take the port (another process took it first) exits: then a new port is tried,
// at most 5 times, each one for at most 20 seconds. Gives { child, port }.
async function ownProxy(env) {
  for (let tries = 0; tries < 5; tries += 1) {
    const [port] = await freePorts(1);
    const held = path.join(tempDir('ksp-kproxy-'), 'held');
    const child = spawn(fakeKubectl, ['proxy', `--port=${port}`], { env: { ...env, [kubeKey('FAKE_KUBECTL_HOLD')]: held }, stdio: 'ignore' });
    const deadline = Date.now() + 20000;
    while (child.exitCode === null && child.signalCode === null && !fs.existsSync(held) && Date.now() < deadline) {
      await askVersion(port);
      await new Promise((resolve) => { setTimeout(resolve, 20); });
    }
    if (fs.existsSync(held)) return { child, port };
    child.kill('SIGKILL');
  }
  throw new Error('the proxy stand-in could not take a port in 5 tries');
}

test('closeCluster: a proxy that ignores SIGTERM gets SIGKILL, and its exit is waited for before closeCluster ends', LIMIT, async () => {
  const env = { ...process.env, [kubeKey('FAKE_KUBECTL_IGNORE_TERM')]: '1' };
  const { child, port } = await ownProxy(env);
  try {
    await closeCluster({ child }, env, { graceMs: 100 });
    assert.equal(child.signalCode, 'SIGKILL', 'the proxy had exited when closeCluster ended');
    assert.equal(await portFree(port), true);
  } finally {
    child.kill('SIGKILL');
  }
});

test('kubernetes: a reconnect of a target whose proxy ignores SIGTERM ends UP, and the old proxy is gone', LIMIT, async () => {
  const w = await world({ kubernetes: [{}] });
  w.env[kubeKey('FAKE_KUBECTL_IGNORE_TERM')] = '1';
  const run = begin(w);
  await readyAll(run, w);
  const first = proxyPid(w);
  assert.deepEqual(await reconnect(w, 'lab'), { messages: [{ line: 'kube lab UP' }], result: { end: 0 } });
  const second = proxyPid(w);
  assert.ok(second !== first && alive(second));
  assert.equal(alive(first), false);
  assert.equal(await stopWith(run), 0);
  assert.equal(alive(second), false);
});

test('kubernetes behind a jump host: a reconnect closes its own ssh connection, so its local port is free for the new one, with the same ports and nothing left', LIMIT, async () => {
  const w = await world({ kubernetes: [{ tunnel: {} }] });
  const log = path.join(w.base, 'ssh.log');
  Object.assign(w.env, {
    [kubeKey('FAKE_SSH_MASTER_PROCESS')]: '1', [kubeKey('FAKE_SSH_FORWARD')]: '1', [kubeKey('FAKE_SSH_LOG')]: log,
  });
  const { proxyPort, tunnel: { localPort } } = w.kube[0];
  // The pid of the ssh connection of lab, from its socket file; each one seen is ended at the end of the test.
  const seen = [];
  const masterOf = () => {
    const pid = Number(fs.readFileSync(recordOf(w, 'lab').tunnel.socket, 'utf8'));
    seen.push(pid);
    return pid;
  };
  const run = begin(w);
  await readyAll(run, w);
  try {
    const firstProxy = proxyPid(w);
    const firstMaster = masterOf();
    assert.equal(await portFree(localPort), false, 'the ssh connection listens on the local port');
    const config = kubeconfigOf(w);
    const before = recordOf(w, 'lab');
    assert.deepEqual(await reconnect(w, 'lab'), { messages: [{ line: 'kube lab UP' }], result: { end: 0 } });
    const secondProxy = proxyPid(w);
    const secondMaster = masterOf();
    assert.ok(secondMaster !== firstMaster && alive(secondMaster));
    assert.equal(alive(firstMaster), false);
    assert.equal(alive(firstProxy), false);
    // The order of the ssh commands of the connection: the exit of the old one, then the exit and -M of the open.
    const ssh = fs.readFileSync(log, 'utf8').trim().split('\n').map((line) => JSON.parse(line))
      .map((argv) => (argv.includes('-M') ? 'master' : argv[argv.indexOf('-O') + 1]));
    assert.deepEqual(ssh, ['exit', 'master', 'check', 'exit', 'exit', 'master', 'check']);
    const after = recordOf(w, 'lab');
    assert.deepEqual([after.proxyPort, after.tunnel.host, after.tunnel.socket], [proxyPort, before.tunnel.host, before.tunnel.socket]);
    assert.equal(kubeconfigOf(w), config);
    assert.equal(await stopWith(run), 0);
    assert.equal(alive(secondMaster), false);
    assert.equal(alive(secondProxy), false);
    assert.deepEqual([await portFree(localPort), await portFree(proxyPort)], [true, true]);
    assert.deepEqual(fs.readdirSync(w.socketDir), []);
  } finally {
    for (const pid of seen) {
      try {
        process.kill(pid, 'SIGKILL');
      } catch {
        // gone already
      }
    }
  }
});

test('kubernetes behind a jump host: a stop during the ssh of its reconnect ends that ssh at once, and nothing is left', LIMIT, async (t) => {
  const w = await world({ kubernetes: [{ tunnel: {} }] });
  const wait = path.join(w.base, 'master-wait');
  const pids = path.join(w.base, 'pids');
  Object.assign(w.env, {
    [kubeKey('FAKE_SSH_MASTER_PROCESS')]: '1', [kubeKey('FAKE_SSH_MASTER_WAIT')]: wait, [kubeKey('FAKE_SSH_PID_LOG')]: pids,
  });
  const run = begin(w);
  await readyAll(run, w);
  const first = Number(fs.readFileSync(recordOf(w, 'lab').tunnel.socket, 'utf8'));
  const firstProxy = proxyPid(w);
  fs.writeFileSync(wait, '');
  try {
    const pending = reconnect(w, 'lab');
    await waitFor(() => pidsOf(pids).length > 0, 20000, 'the -M of the reconnect');
    const [held] = pidsOf(pids);
    const from = Date.now();
    run.proc.emit('SIGINT');
    assert.equal(await run.done, 0);
    t.diagnostic(`the stop took ${Date.now() - from} ms`);
    assert.ok(Date.now() - from < 8000);
    assert.equal(alive(held), false, 'the -M is gone when start returns');
    assert.deepEqual([alive(first), alive(firstProxy)], [false, false]);
    assert.deepEqual(fs.readdirSync(w.socketDir), []);
    assert.deepEqual(await pending, { messages: [], result: { gone: 'closed' } });
    // The open that the stop ended failed: it counts as a late open, with no line and no audit entry after CLOSING.
    const err = run.proc.stderr.text;
    assert.deepEqual(linesOf(err.slice(err.indexOf('CLOSING')), / lab /), []);
    const audit = fs.readFileSync(path.join(w.logDir, 'audit.log'), 'utf8').trim().split('\n').map((line) => JSON.parse(line));
    assert.deepEqual(audit.slice(audit.findIndex((e) => e.event === 'session_closing')).filter((e) => e.target === 'lab'), []);
  } finally {
    fs.rmSync(wait, { force: true });
    try {
      process.kill(first, 'SIGKILL');
    } catch {
      // gone already
    }
  }
});

test('kubernetes behind a jump host: the ssh of a reconnect cannot ask a question, and the ssh at the begin of start is as before', LIMIT, async () => {
  const w = await world({ kubernetes: [{ tunnel: { options: ['Port=2222', 'ProxyJump=hop1.example.com'] } }] });
  const log = path.join(w.base, 'env.log');
  Object.assign(w.env, {
    [kubeKey('FAKE_SSH_MASTER_PROCESS')]: '1', [kubeKey('FAKE_SSH_FORWARD')]: '1', [kubeKey('FAKE_SSH_ENV_LOG')]: log,
  });
  const masters = () => fs.readFileSync(log, 'utf8').trim().split('\n').map((line) => JSON.parse(line))
    .filter(({ argv }) => argv.includes('-M'))
    .map(({ argv, env }) => ({ argv, asks: [env.SSH_ASKPASS ?? null, env.SSH_ASKPASS_REQUIRE ?? null] }));
  const run = begin(w);
  await readyAll(run, w);
  const seen = [Number(fs.readFileSync(recordOf(w, 'lab').tunnel.socket, 'utf8'))];
  try {
    const [first] = masters();
    assert.equal(first.argv.includes('BatchMode=yes'), false);
    assert.deepEqual(first.asks, [w.env.SSH_ASKPASS ?? null, w.env.SSH_ASKPASS_REQUIRE ?? null]);
    assert.deepEqual(await reconnect(w, 'lab'), { messages: [{ line: 'kube lab UP' }], result: { end: 0 } });
    seen.push(Number(fs.readFileSync(recordOf(w, 'lab').tunnel.socket, 'utf8')));
    const [, again] = masters();
    assert.deepEqual(again.argv, [...first.argv.slice(0, 3), '-o', 'BatchMode=yes', ...first.argv.slice(3)]);
    assert.ok(again.argv.indexOf('BatchMode=yes') < again.argv.indexOf('Port=2222'));
    assert.deepEqual(again.asks, ['/usr/bin/false', 'force']);
    assert.equal(await stopWith(run), 0);
  } finally {
    for (const pid of seen) {
      try {
        process.kill(pid, 'SIGKILL');
      } catch {
        // gone already
      }
    }
  }
});

// fileRoots at a reconnect. The files that ksproxy protects, and whether they could be worked out, are the ones that
// start found when it began: a reconnect gives the open and the record of the cluster the same ones, so --from-file
// gets the same answers before and after it.
const CREATES = ['get ...', 'create configmap ...'];
// Two folders of fileRoots in a temporary folder: config, which can be used, holds a file and a file with a name that
// usually holds secrets; held holds the kubeconfig of lab, a file that ksproxy protects, so it cannot be used. outside.txt
// lies in neither.
function fileRootsWorld() {
  const dir = fs.realpathSync(tempDir('ksp-roots-'));
  const config = path.join(dir, 'config');
  const held = path.join(dir, 'held');
  fs.mkdirSync(config);
  fs.mkdirSync(held);
  fs.writeFileSync(path.join(config, 'app.properties'), 'color=blue\n');
  fs.writeFileSync(path.join(config, 'id_rsa'), 'not a key\n');
  fs.writeFileSync(path.join(held, 'lab.yaml'), 'apiVersion: v1\n');
  fs.writeFileSync(path.join(held, 'data.txt'), 'd\n');
  fs.writeFileSync(path.join(dir, 'outside.txt'), 'o\n');
  return {
    config,
    held,
    kubeconfig: path.join(held, 'lab.yaml'),
    paths: [path.join(config, 'app.properties'), path.join(config, 'id_rsa'), path.join(held, 'data.txt'), path.join(dir, 'outside.txt')],
  };
}
const fromFile = (file) => ['create', 'configmap', 'web-config', '-n', 'shop', `--from-file=${file}`];
// The answer of one kubectl call of the agent to lab, as ksproxy mcp gives it.
const askLab = (w, args) => callTool('kubectl', { cluster: 'lab', args }, w.env);
// The four answers to --from-file: a file inside a root, a secret-looking file, a file in the root that cannot be
// used, and a file outside the roots.
async function fromFileAnswers(w, roots) {
  const answers = [];
  for (const file of roots.paths) answers.push(await askLab(w, fromFile(file)));
  return answers;
}
const refusedLab = (reason) => ({ text: `REFUSED (kube lab): ${reason}`, isError: true });

test('kubernetes with fileRoots: a reconnect keeps the record, and --from-file gets the same four answers after it', LIMIT, async () => {
  const roots = fileRootsWorld();
  const w = await world({ kubernetes: [{ kubeconfig: roots.kubeconfig, fileRoots: [roots.config, roots.held], allow: CREATES }] });
  const run = begin(w);
  await readyAll(run, w);
  const before = recordOf(w, 'lab');
  assert.deepEqual(before.fileRoots, [roots.config, roots.held]);
  assert.ok(before.protected.includes(roots.kubeconfig), 'the kubeconfig is protected');
  assert.equal(Object.hasOwn(before, 'protectedProblem'), false);
  const first = await fromFileAnswers(w, roots);
  assert.equal(first[0].isError, false, first[0].text);
  assert.ok(first[0].text.includes(JSON.stringify(fromFile(roots.paths[0])).slice(1)), first[0].text);
  assert.deepEqual(first.slice(1), [
    refusedLab('--from-file is refused: "id_rsa" looks like a file that holds secrets'),
    refusedLab('--from-file is refused: the "fileRoots" folder that holds this path cannot be used: folder contains a file that ksproxy keeps from local targets (a kubeconfig, key, CA or client file named in an inventory, or the --tls-key file of ksproxy expose)'),
    refusedLab('--from-file path is outside the "fileRoots" of this target'),
  ]);

  assert.deepEqual(await reconnect(w, 'lab'), { messages: [{ line: 'kube lab UP' }], result: { end: 0 } });
  assert.deepEqual(recordOf(w, 'lab'), before, 'the same fileRoots and protected files, and no protectedProblem');
  assert.deepEqual(await fromFileAnswers(w, roots), first, 'the same texts as before the reconnect');
  assert.equal(await stopWith(run), 0);
});

test('kubernetes with fileRoots: an inventory file that could not be read when start began keeps --from-file refused after a reconnect that follows its fix', LIMIT, async () => {
  const roots = fileRootsWorld();
  // web1, an ssh target, opens, so that start runs; lab is skipped at the begin, by its ports.
  const w = await makeWorld({ kubernetes: [{ fileRoots: [roots.config], allow: CREATES }], extraEnv: { NO_COLOR: '1' } });
  w.controlSocket = path.join(w.socketDir, 'ctl-sock');
  const projects = path.join(w.env[CONFIG_KEY], 'projects');
  fs.mkdirSync(projects);
  const bad = path.join(projects, 'shop.json');
  fs.writeFileSync(bad, 'not json');
  const run = begin(w);
  await readyAll(run, w);
  assert.match(run.proc.stderr.text, rowRe('kube', 'SKIPPED', 'lab', `lab cluster +could not read "${bad.replace(/[.]/g, '\\.')}" to check its ports`));
  assert.equal(recordOf(w, 'lab'), undefined);

  // The owner fixes the file and connects lab again: it opens, but the protected files are still the ones of the begin.
  fs.rmSync(bad);
  assert.deepEqual(await reconnect(w, 'lab'), { messages: [{ line: 'kube lab UP' }], result: { end: 0 } });
  const record = recordOf(w, 'lab');
  assert.deepEqual([record.fileRoots, record.protectedProblem], [[roots.config], true]);
  assert.ok(record.protected.includes(w.kubeconfig));
  assert.deepEqual(
    await askLab(w, fromFile(roots.paths[0])),
    refusedLab('--from-file is refused: the files that ksproxy protects could not be worked out'),
  );
  const other = await askLab(w, ['get', 'pods', '-n', 'shop']);
  assert.equal(other.isError, false, other.text);
  assert.equal(await stopWith(run), 0);
});

test('kubernetes with fileRoots: while lab is connecting, --from-file is refused as every call, and the record keeps fileRoots and protected', LIMIT, async () => {
  const roots = fileRootsWorld();
  const w = await world({ kubernetes: [{ kubeconfig: roots.kubeconfig, fileRoots: [roots.config, roots.held], allow: CREATES }] });
  // A proxy that stays up after SIGTERM: its close takes the 2 seconds before SIGKILL, and lab is connecting meanwhile.
  w.env[kubeKey('FAKE_KUBECTL_IGNORE_TERM')] = '1';
  const run = begin(w);
  await readyAll(run, w);
  const before = recordOf(w, 'lab');
  const pending = reconnect(w, 'lab');
  await waitFor(() => recordOf(w, 'lab')?.state === 'connecting', 20000, 'lab to be connecting');
  assert.deepEqual(await askLab(w, fromFile(roots.paths[0])), refusedLab(CONNECTING_WHY));
  assert.deepEqual(recordOf(w, 'lab'), { ...before, state: 'connecting' });
  assert.deepEqual(await pending, { messages: [{ line: 'kube lab UP' }], result: { end: 0 } });
  assert.deepEqual(recordOf(w, 'lab'), before);
  assert.equal(await stopWith(run), 0);
});
