import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import { PassThrough } from 'node:stream';
import net from 'node:net';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  PORT_CLOSE_EVENT, PORT_OPEN_EVENT, appendAudit, logFields,
} from '../src/audit.js';
import { main } from '../src/cli.js';
import {
  ALL_OR_NAMES, LEAVE_RUNNING, NAMES_OF_ONE, NEEDS_TERMINAL, NONE_HERE, NOTHING_ANYWHERE, NOTHING_OPENED, NOT_HERE, PORT_GONE,
  parsePortforwardArgs, portInUse, portforwardCommand,
} from '../src/portforward-cli.js';
import { callTool } from '../src/tools.js';
import { startService } from './fixtures/kind-tunnelled.js';
import { HIDDEN, forwardWorld, ping } from './portforward-world.js';
import {
  alive, cleanupAll, fakeProcess, launch, ready, registerRun, stopWith, waitFor,
} from './start-helpers.js';
import { rowRe } from './start-rows.js';
import { noChildLeft } from './tunnel-helpers.js';

// ksproxy portforward: the ports for yourself of one project or several, opened without a start, in the foreground,
// through the four forms of a port forward of src/portforward.js (the world of ./portforward-world.js). Nothing of it
// reaches an agent; it runs beside a start of the same project and beside another ksproxy portforward.

const key = (...parts) => ['KSPROXY', ...parts].join('_');
const service = await startService();
const held = [];
after(async () => {
  cleanupAll();
  await service.close();
  for (const server of held) await new Promise((resolve) => { server.close(resolve); });
});

const world = (options) => forwardWorld(service.port, options);
const NAMES = ['cache-route', 'orders', 'billing', 'reports', 'reports-api'];

// A run of ksproxy portforward through main, with a terminal unless tty is false: { proc, done }.
function portforward(w, argv, { tty = true, checkbox, pid } = {}) {
  const proc = fakeProcess({ stdin: { isTTY: tty }, ...(pid === undefined ? {} : { pid }) });
  const run = { proc, done: main(['portforward', ...argv], w.env, { process: proc, ...(checkbox === undefined ? {} : { checkbox }) }) };
  registerRun(run);
  return run;
}
const opened = (run) => waitFor(() => run.proc.stdout.text.includes(LEAVE_RUNNING), 20000, 'the ports to be open');
// The temporary folders of ksproxy portforward in the root state folder.
const folders = (w) => (fs.existsSync(w.env[key('STATE', 'DIR')])
  ? fs.readdirSync(w.env[key('STATE', 'DIR')]).filter((name) => name.startsWith('f-')) : []);
const entries = (w, file = w.auditLog) => (fs.existsSync(file)
  ? fs.readFileSync(file, 'utf8').trim().split('\n').filter(Boolean).map((line) => JSON.parse(line)) : []);
const portEntries = (w, file) => entries(w, file).filter((e) => [PORT_OPEN_EVENT, PORT_CLOSE_EVENT].includes(e.event))
  .map((e) => `${e.event} ${e.port}`);
// A loopback server that holds port, as another program would.
async function hold(port) {
  const server = net.createServer((c) => c.destroy());
  await new Promise((resolve) => { server.listen(port, '127.0.0.1', resolve); });
  held.push(server);
  return server;
}
const reportsOnly = (one, tunnel) => ({
  kubernetes: [{
    name: 'reports', kubeconfig: one.reports, tunnel, to: 'reports.reports.svc:8080', localPort: one.ports[3], description: 'the reports page',
  }],
});

test('the arguments: names or --all, names with one project only, and every option of start refused with its own text', () => {
  assert.deepEqual(parsePortforwardArgs([], 1), { all: false, names: [] });
  assert.deepEqual(parsePortforwardArgs(['--all'], Infinity), { all: true, names: [] });
  assert.deepEqual(parsePortforwardArgs(['billing', 'orders'], 1), { all: false, names: ['billing', 'orders'] });
  assert.deepEqual(parsePortforwardArgs(['--all', 'billing'], 1), { error: ALL_OR_NAMES });
  assert.deepEqual(parsePortforwardArgs(['billing'], 2), { error: NAMES_OF_ONE });
  assert.deepEqual(parsePortforwardArgs(['billing'], Infinity), { error: NAMES_OF_ONE });
  for (const flag of ['--ssh', '--kube', '--redis', '--portforward', '-v', '--verbose', '--listen', '--new-token', '--tls-cert', '--tls-key', '--extra-ca-file', '--log-format', '--view']) {
    assert.deepEqual(parsePortforwardArgs([flag, 'x'], 1), { error: NOT_HERE(flag) }, flag);
  }
  assert.deepEqual(parsePortforwardArgs(['--kube=k8s-dev'], 1), { error: NOT_HERE('--kube') });
  assert.equal(NOT_HERE('--ssh'), '--ssh is an option of start: ksproxy portforward takes only --project, --all-projects, --all and the names of port forwards');
  assert.deepEqual(parsePortforwardArgs(['--every'], 1), { error: 'unknown option for portforward: --every' });
  assert.deepEqual(parsePortforwardArgs(['--all=yes'], 1), { error: 'unknown option for portforward: --all=yes' });
});

test('through main: a usage error is exit 2 with the usage, and the input must be a terminal, also with names or --all', async () => {
  const w = await world();
  for (const [argv, text] of [
    [['--kube', 'k8s-dev'], NOT_HERE('--kube')],
    [['--project', 'default,ops', 'billing'], NAMES_OF_ONE],
    [['--all', 'billing'], ALL_OR_NAMES],
  ]) {
    const run = portforward(w, argv);
    assert.equal(await run.done, 2, argv.join(' '));
    assert.ok(run.proc.stderr.text.startsWith(`${text}\nUsage: ksproxy <command>`), run.proc.stderr.text);
    assert.match(run.proc.stderr.text, /^ {2}portforward \[--project a,b \| --all-projects\] \[--all \| NAME\.\.\.\]$/m);
  }
  for (const argv of [['--all'], ['billing'], []]) {
    const run = portforward(w, argv, { tty: false });
    assert.equal(await run.done, 1);
    assert.equal(run.proc.stderr.text, `${NEEDS_TERMINAL}\n`);
  }
  assert.deepEqual(folders(w), []);
  assert.equal(fs.existsSync(w.auditLog), false);
});

test('--all opens each port of the four forms: the rows show name and description only, the log has each open and close, and nothing reaches the agent', async () => {
  const w = await world();
  // An entry without localPort opens with a target only: --all leaves it.
  w.raw.portforwards.ssh.push({ name: 'plain', target: 'web1', to: '192.0.2.40:6379' });
  fs.writeFileSync(w.file, JSON.stringify(w.raw));
  const run = portforward(w, ['--all']);
  await opened(run);
  const err = run.proc.stderr.text;
  try {
    assert.match(err, /^KIND {2}STATUS +NAME +DESCRIPTION +ALLOWED\n/);
    assert.match(err, rowRe('fwd', 'UP', 'cache-route', `the cache +127\\.0\\.0\\.1:${w.ports[0]}`));
    assert.match(err, rowRe('fwd', 'UP', 'orders', `127\\.0\\.0\\.1:${w.ports[1]}`));
    assert.match(err, rowRe('fwd', 'UP', 'billing', `127\\.0\\.0\\.1:${w.ports[2]}`));
    assert.match(err, rowRe('fwd', 'UP', 'reports', `the reports page +127\\.0\\.0\\.1:${w.ports[3]}`));
    assert.match(err, rowRe('fwd', 'UP', 'reports-api', `127\\.0\\.0\\.1:${w.ports[4]}`));
    assert.match(err, /\n5 ports: 5 up\n/);
    assert.doesNotMatch(err, /plain|SKIPPED|^(ssh|kube) /m);
    for (const port of w.ports.slice(0, 5)) assert.equal(await ping(port), 'PONG\n', `port ${port}`);
    // Its own folder, nothing in the folders of the project: no session, no socket of start.
    assert.equal(folders(w).length, 1);
    assert.equal(fs.existsSync(w.sessionDir) && fs.readdirSync(w.sessionDir).length > 0, false);
    assert.equal(fs.existsSync(w.socketDir) && fs.readdirSync(w.socketDir).length > 0, false);
    const listed = await callTool('list_targets', {}, w.agentEnv);
    for (const name of NAMES) assert.ok(!listed.text.includes(name), `${name} in ${listed.text}`);
    assert.deepEqual(portEntries(w), NAMES.map((name) => `${PORT_OPEN_EVENT} ${name}`));
    const own = entries(w).filter((e) => e.event === PORT_OPEN_EVENT);
    assert.ok(own.every((e) => e.pid === run.proc.pid && typeof e.ts === 'string'), 'each entry names the pid of the run');
  } finally {
    run.proc.emit('SIGINT');
  }
  assert.equal(await run.done, 0);
  assert.match(run.proc.stderr.text, / -- +session +CLOSING +Ctrl-C\n.* -- +session +CLOSED +5 ports closed\n$/);
  assert.deepEqual(portEntries(w), [...NAMES.map((name) => `${PORT_OPEN_EVENT} ${name}`), ...NAMES.map((name) => `${PORT_CLOSE_EVENT} ${name}`)]);
  for (const part of HIDDEN) {
    assert.ok(!run.proc.stderr.text.includes(part), `${part} on the screen`);
    assert.ok(!fs.readFileSync(w.auditLog, 'utf8').includes(part), `${part} in the log`);
  }
  assert.deepEqual(folders(w), []);
  for (const port of w.ports.slice(0, 5)) await assert.rejects(ping(port), { code: 'ECONNREFUSED' });
  await noChildLeft(w.env[key('FAKE', 'SSH', 'PID', 'LOG')]);
  // ksproxy log shows them as lines of the ports, with the pid.
  const log = fakeProcess();
  assert.equal(await main(['log', '-n', '20'], w.env, { process: log }), 0);
  assert.match(log.stdout.text, new RegExp(`fwd +billing +OPEN +ksproxy portforward, pid ${run.proc.pid}`));
  assert.match(log.stdout.text, new RegExp(`fwd +billing +CLOSED +ksproxy portforward, pid ${run.proc.pid}`));
});

test('names: only those open; an unknown name, or one without localPort, stops before anything opens, with the texts of start', async () => {
  const w = await world();
  w.raw.portforwards.ssh.push({ name: 'plain', target: 'web1', to: '192.0.2.40:6379' });
  fs.writeFileSync(w.file, JSON.stringify(w.raw));
  for (const [name, text] of [
    ['nope', `unknown portforward target "nope"; known portforward targets: ${NAMES.join(', ')}`],
    ['plain', 'portforward "plain" has no localPort, so it opens with the target that uses it'],
  ]) {
    const run = portforward(w, ['orders', name]);
    assert.equal(await run.done, 1);
    assert.equal(run.proc.stderr.text, `${text}\n`);
  }
  const run = portforward(w, ['orders']);
  await opened(run);
  assert.match(run.proc.stderr.text, rowRe('fwd', 'UP', 'orders', '.*'));
  assert.doesNotMatch(run.proc.stderr.text, /billing|reports|cache-route/);
  await assert.rejects(ping(w.ports[2]), { code: 'ECONNREFUSED' });
  assert.equal(await stopWith(run, 'SIGTERM'), 0);
  assert.match(run.proc.stderr.text, / -- +session +CLOSING +terminated\n.*CLOSED +1 port closed\n$/);
  assert.deepEqual(folders(w), []);
});

test('the picker asks, as start does, with only the ports for yourself; nothing picked, or a picker that was left, opens nothing', async () => {
  const w = await world();
  const asked = [];
  const answer = (picked) => async (request) => {
    asked.push(request);
    return picked;
  };
  const run = portforward(w, [], { checkbox: answer([3]) });
  await opened(run);
  assert.deepEqual(asked, [{
    title: 'Which ports for yourself?',
    items: NAMES.map((name) => ({ label: name, hint: { 'cache-route': 'the cache', reports: 'the reports page' }[name] ?? '' })),
  }]);
  assert.match(run.proc.stderr.text, rowRe('fwd', 'UP', 'reports', '.*'));
  assert.doesNotMatch(run.proc.stderr.text, /orders|billing/);
  assert.equal(await stopWith(run, 'SIGHUP'), 0);
  assert.match(run.proc.stderr.text, / -- +session +CLOSING +terminal closed\n/);
  for (const picked of [[], null]) {
    const none = portforward(w, [], { checkbox: answer(picked) });
    assert.equal(await none.done, 1);
    assert.equal(none.proc.stderr.text, 'nothing selected\n');
  }
  assert.deepEqual(folders(w), []);
  // The picker of the terminal, here one that reads lines; and an access log that cannot be written stops nothing.
  fs.rmSync(w.logDir, { recursive: true, force: true });
  fs.writeFileSync(w.logDir, '');
  const input = new PassThrough();
  input.isTTY = true;
  const proc = fakeProcess({ stdin: input });
  const done = main(['portforward'], w.env, { process: proc });
  registerRun({ proc, done });
  await waitFor(() => proc.stderr.text.includes('Choose'), 10000, 'the picker');
  assert.match(proc.stderr.text, /Which ports for yourself\?/);
  input.write('2\n');
  await waitFor(() => proc.stdout.text.includes(LEAVE_RUNNING), 20000, 'the ports to be open');
  assert.match(proc.stderr.text, rowRe('fwd', 'UP', 'orders', '.*'));
  assert.doesNotMatch(proc.stderr.text, /fwd +UP +(billing|reports)/);
  proc.emit('SIGINT');
  proc.emit('SIGTERM');
  assert.equal(await done, 0);
  assert.match(proc.stderr.text, / -- +session +CLOSING +Ctrl-C\n.*CLOSED +1 port closed\n$/);
  assert.equal(fs.readFileSync(w.logDir, 'utf8'), '');
});

test('several projects: --all-projects leaves out one without ports; a list stops at it; names of the rows carry the project', async () => {
  const w = await world({ forwards: reportsOnly });
  const projects = path.join(w.env[key('CONFIG', 'DIR')], 'projects');
  fs.mkdirSync(projects, { recursive: true });
  fs.writeFileSync(path.join(projects, 'ops.json'), JSON.stringify({ ssh: [{ name: 'box', host: 'box.example.com', allow: ['uptime'] }] }));
  const every = portforward(w, ['--all-projects', '--all']);
  await opened(every);
  assert.match(every.proc.stderr.text, /^\[ops\] nothing to open: left out\n/);
  assert.match(every.proc.stderr.text, rowRe('fwd', 'UP', 'default/reports', '.*'));
  assert.equal(await stopWith(every), 0);
  assert.deepEqual(portEntries(w), [`${PORT_OPEN_EVENT} reports`, `${PORT_CLOSE_EVENT} reports`]);
  const list = portforward(w, ['--project', 'default,ops', '--all']);
  assert.equal(await list.done, 1);
  assert.equal(list.proc.stderr.text, `[ops] ${NONE_HERE}\n`);
  // The picker asks for each project, with its prefix; one that is left stops the command.
  const titles = [];
  const picks = portforward(w, ['--all-projects'], {
    checkbox: async (request) => {
      titles.push(request.title);
      return null;
    },
  });
  assert.equal(await picks.done, 1);
  assert.deepEqual(titles, ['[default] Which ports for yourself?']);
  assert.equal(picks.proc.stderr.text, '[default] nothing selected\n');
  // With --all-projects, nothing picked in a project leaves it out; none left is an error.
  const empty = portforward(w, ['--all-projects'], { checkbox: async () => [] });
  assert.equal(await empty.done, 1);
  assert.equal(empty.proc.stderr.text, `[default] nothing to open: left out\n[ops] nothing to open: left out\n${NOTHING_ANYWHERE}\n`);
  const alone = portforward(w, ['--project', 'ops', '--all']);
  assert.equal(await alone.done, 1);
  assert.equal(alone.proc.stderr.text, `${NONE_HERE}\n`);
  // An inventory that does not load stops the command, with the project.
  fs.writeFileSync(path.join(projects, 'ops.json'), '{"portforwards": 1}');
  const broken = portforward(w, ['--all-projects', '--all']);
  assert.equal(await broken.done, 1);
  assert.match(broken.proc.stderr.text, /^\[ops\] /);
  assert.deepEqual(folders(w), []);
});

test('beside a running start of the same project: a port that the start holds is SKIPPED before its route opens; the start and its agent see no change', async () => {
  const w = await world();
  const start = launch(w, { portforward: ['orders', 'reports'] });
  await ready(start);
  const sessionFile = path.join(w.sessionDir, 'session.json');
  const before = fs.readFileSync(sessionFile, 'utf8');
  const listedBefore = (await callTool('list_targets', {}, w.agentEnv)).text;
  try {
    const run = portforward(w, ['orders', 'billing']);
    await opened(run);
    const err = run.proc.stderr.text;
    assert.match(err, rowRe('fwd', 'SKIPPED', 'orders', portInUse(w.ports[1])));
    assert.match(err, rowRe('fwd', 'UP', 'billing', '.*'));
    assert.equal(await ping(w.ports[2]), 'PONG\n');
    assert.equal(fs.readFileSync(sessionFile, 'utf8'), before);
    assert.equal((await callTool('list_targets', {}, w.agentEnv)).text, listedBefore);
    assert.equal(await stopWith(run), 0);
    // Alone, a port that the start holds: nothing could be opened.
    const taken = portforward(w, ['orders']);
    assert.equal(await taken.done, 1);
    assert.match(taken.proc.stderr.text, rowRe('fwd', 'SKIPPED', 'orders', portInUse(w.ports[1])));
    assert.ok(taken.proc.stderr.text.endsWith(`${NOTHING_OPENED}\n`), taken.proc.stderr.text);
    assert.equal(taken.proc.stdout.text, '');
    assert.equal(fs.readFileSync(sessionFile, 'utf8'), before);
    // The check of a port that the start holds made no connection through it: the start logged none.
    assert.deepEqual(entries(w).filter((e) => e.event === 'forward_connection'), []);
    assert.equal(await ping(w.ports[1]), 'PONG\n', 'the port of the start still answers');
  } finally {
    assert.equal(await stopWith(start), 0);
  }
  assert.deepEqual(folders(w), []);
  assert.deepEqual(portEntries(w), [`${PORT_OPEN_EVENT} billing`, `${PORT_CLOSE_EVENT} billing`]);
});

test('two at once: each its own folder and its own routes; a port that the other holds is SKIPPED; a port of another project too', async () => {
  const w = await world();
  const first = portforward(w, ['orders', 'cache-route']);
  await opened(first);
  const projects = path.join(w.env[key('CONFIG', 'DIR')], 'projects');
  fs.mkdirSync(projects, { recursive: true });
  fs.writeFileSync(path.join(projects, 'ops.json'), JSON.stringify({ portforwards: { ssh: [{ localPort: w.ports[2] }] } }));
  const second = portforward(w, ['orders', 'reports', 'billing']);
  await opened(second);
  assert.match(second.proc.stderr.text, rowRe('fwd', 'SKIPPED', 'orders', portInUse(w.ports[1])));
  assert.match(second.proc.stderr.text, rowRe('fwd', 'SKIPPED', 'billing', `port ${w.ports[2]} is also used by project ops; give each project its own port`));
  assert.match(second.proc.stderr.text, rowRe('fwd', 'UP', 'reports', '.*'));
  assert.equal(folders(w).length, 2);
  assert.equal(await stopWith(second), 0);
  assert.equal(await ping(w.ports[1]), 'PONG\n', 'the first still runs');
  assert.equal(await stopWith(first), 0);
  assert.deepEqual(folders(w), []);
});

test('a route that stops answering is DOWN, says to run again, and UP once it answers; a tunnel port that is taken is SKIPPED', async () => {
  const w = await world();
  // The shared connection of orders fails one health check, then answers again: the route comes back by itself.
  const failOnce = path.join(w.base, 'check-fail-once');
  w.env[key('FAKE', 'SSH', 'CHECK', 'FAIL', 'ONCE')] = failOnce;
  const run = portforward(w, ['orders']);
  await opened(run);
  fs.writeFileSync(failOnce, 'bastion1.example.com');
  await waitFor(() => / fwd +orders +DOWN /.test(run.proc.stderr.text), 10000, 'the DOWN line');
  assert.match(run.proc.stderr.text, new RegExp(` fwd +orders +DOWN +${PORT_GONE.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}\\n`));
  await waitFor(() => / fwd +orders +UP +its route answers again\n/.test(run.proc.stderr.text), 10000, 'the UP line');
  assert.equal(await ping(w.ports[1]), 'PONG\n');
  assert.equal(await stopWith(run), 0);
  assert.deepEqual(folders(w), []);
  // Something holds the port of the tunnel of a new cluster: its ports are SKIPPED before its ssh runs.
  const one = await world({ forwards: reportsOnly });
  await hold(one.ports[5]);
  const blocked = portforward(one, ['--all']);
  assert.equal(await blocked.done, 1);
  assert.match(blocked.proc.stderr.text, rowRe('fwd', 'SKIPPED', 'reports', `the reports page +the forwards of reports: port ${one.ports[5]} of its tunnel is already in use`));
  assert.ok(blocked.proc.stderr.text.endsWith(`${NOTHING_OPENED}\n`));
  assert.deepEqual(folders(one), []);
});

// A run of the command in a process of its own, with a terminal as its input, as the owner runs it: { child, out }.
function ownProcess(w) {
  const command = fileURLToPath(new URL('../src/portforward-cli.js', import.meta.url));
  const code = `import { EventEmitter } from 'node:events';
import(${JSON.stringify(command)}).then(({ portforwardCommand }) => {
  const proc = Object.assign(new EventEmitter(), {
    stdin: { isTTY: true }, stdout: process.stdout, stderr: process.stderr, pid: process.pid, execPath: process.execPath,
  });
  return portforwardCommand({ projects: [null], all: true, names: [] }, process.env, { process: proc });
});`;
  const child = spawn(process.execPath, ['--input-type=module', '-e', code], { env: w.env, stdio: ['ignore', 'pipe', 'ignore'] });
  const run = { child, out: '' };
  child.stdout.on('data', (chunk) => { run.out += chunk; });
  return run;
}

test('what a killed run left, its proxy and its ssh connection, the next run cleans up, and then opens the same port', async () => {
  const w = await world({ forwards: reportsOnly });
  // A credential that the inventory names: no ssh gets it, not the one that closes what the killed run left either.
  w.raw.redis = [{
    name: 'cache', host: '192.0.2.31', port: 6379, passwordEnv: 'PFC_CACHE_PASSWORD', allow: ['PING'],
  }];
  fs.writeFileSync(w.file, JSON.stringify(w.raw));
  w.env.PFC_CACHE_PASSWORD = 'pw-K1LLED-run-unmistakable';
  const envLog = path.join(w.base, 'ssh-env.log');
  w.env[key('FAKE', 'SSH', 'ENV', 'LOG')] = envLog;
  const killed = ownProcess(w);
  const exited = new Promise((resolve) => { killed.child.once('exit', (code, signal) => resolve(signal)); });
  await waitFor(() => killed.out.includes(LEAVE_RUNNING), 20000, 'the ports of the other process to be open');
  const [folder] = folders(w);
  const { pid } = JSON.parse(fs.readFileSync(path.join(w.env[key('STATE', 'DIR')], folder, 's', 'fwd-reports.pid'), 'utf8'));
  killed.child.kill('SIGKILL');
  assert.equal(await exited, 'SIGKILL');
  // It left its folder and its proxy.
  assert.deepEqual(folders(w), [folder]);
  assert.equal(alive(pid), true);
  const run = portforward(w, ['--all']);
  await opened(run);
  assert.match(run.proc.stderr.text, /^closed 1 proxy process\(es\) left by an earlier run\n/);
  assert.match(run.proc.stderr.text, rowRe('fwd', 'UP', 'reports', '.*'));
  await waitFor(() => !alive(pid), 10000, 'the proxy that the killed run left to end');
  assert.deepEqual(folders(w).filter((name) => name === folder), []);
  assert.equal(await ping(w.ports[3]), 'PONG\n');
  assert.equal(await stopWith(run), 0);
  assert.deepEqual(folders(w), []);
  // Its open is in the log, with no close; the next run has both.
  assert.deepEqual(portEntries(w), [`${PORT_OPEN_EVENT} reports`, `${PORT_OPEN_EVENT} reports`, `${PORT_CLOSE_EVENT} reports`]);
  const calls = fs.readFileSync(envLog, 'utf8').trim().split('\n').map((line) => JSON.parse(line));
  assert.ok(calls.some(({ argv }) => argv.includes('-O') && argv.includes('exit')), 'an ssh -O exit ran');
  assert.deepEqual(calls.filter(({ env }) => 'PFC_CACHE_PASSWORD' in env).map(({ argv }) => argv), []);
});

test('an error that nothing caught ends the run as a stop does, with exit code 1, and leaves nothing', async () => {
  const w = await world({ forwards: reportsOnly });
  const run = portforward(w, ['--all']);
  await opened(run);
  run.proc.emit('uncaughtException', new Error('getaddrinfo ENOTFOUND bastion2.example.com'));
  run.proc.emit('unhandledRejection', 'later');
  assert.equal(await run.done, 1);
  assert.match(run.proc.stderr.text, / -- +session +CLOSING +error: getaddrinfo ENOTFOUND <hidden>\n.* -- +session +CLOSED +1 port closed\n$/);
  assert.doesNotMatch(run.proc.stderr.text, /bastion2/);
  assert.deepEqual(folders(w), []);
  assert.deepEqual(portEntries(w), [`${PORT_OPEN_EVENT} reports`, `${PORT_CLOSE_EVENT} reports`]);
  for (const name of ['uncaughtException', 'unhandledRejection', 'SIGINT']) assert.equal(run.proc.listenerCount(name), 0, name);
});

test('Ctrl-C while a route opens: it ends at once with 0, says CLOSING, opens no other project, and leaves nothing', async () => {
  const w = await world({ forwards: reportsOnly });
  const projects = path.join(w.env[key('CONFIG', 'DIR')], 'projects');
  fs.mkdirSync(projects, { recursive: true });
  fs.writeFileSync(path.join(projects, 'ops.json'), JSON.stringify({
    portforwards: { ssh: [{ name: 'ops-db', host: 'bastion3.example.com', to: '192.0.2.50:5432', localPort: w.ports[0] }] },
  }));
  const wait = path.join(w.base, 'master-wait');
  fs.writeFileSync(wait, '');
  w.env[key('FAKE', 'SSH', 'MASTER', 'WAIT')] = wait;
  const pids = w.env[key('FAKE', 'SSH', 'PID', 'LOG')];
  const run = portforward(w, ['--all-projects', '--all']);
  await waitFor(() => fs.existsSync(pids) && fs.readFileSync(pids, 'utf8').trim() !== '', 20000, 'the ssh of the tunnel to wait');
  assert.match(run.proc.stderr.text, rowRe('fwd', 'OPENING', 'default/reports', 'the reports page'));
  run.proc.emit('SIGINT');
  fs.rmSync(wait);
  assert.equal(await run.done, 0);
  assert.match(run.proc.stderr.text, / -- +session +CLOSING +Ctrl-C\n.*CLOSED +0 ports closed\n$/);
  assert.doesNotMatch(run.proc.stderr.text, /ops-db/);
  await assert.rejects(ping(w.ports[0]), { code: 'ECONNREFUSED' });
  assert.equal(run.proc.stdout.text, '');
  assert.deepEqual(portEntries(w), []);
  assert.deepEqual(folders(w), []);
  await noChildLeft(pids);
});

test('an output that closes stops the run with 0; a socket path that is too long stops it before anything opens', async () => {
  const w = await world({ forwards: reportsOnly });
  const run = portforward(w, ['--all']);
  await opened(run);
  run.proc.stderr.write = () => {
    throw new Error('EPIPE');
  };
  run.proc.stderr.emit('error', new Error('EPIPE'));
  assert.equal(await run.done, 0);
  assert.deepEqual(folders(w), []);
  const writes = portforward(w, ['--all']);
  await opened(writes);
  writes.proc.stdout.emit('error', new Error('EPIPE'));
  assert.equal(await writes.done, 0);
  // A thrown write stops it too.
  const thrown = fakeProcess({ stdin: { isTTY: true } });
  thrown.stdout.write = () => {
    throw new Error('EPIPE');
  };
  assert.equal(await portforwardCommand({ projects: [null], all: true, names: [] }, w.env, { process: thrown }), 0);
  // A root state folder so deep that the socket of the tunnel does not fit.
  const deep = path.join(w.base, 'd'.repeat(90));
  const long = portforward({ ...w, env: { ...w.env, [key('STATE', 'DIR')]: deep } }, ['--all']);
  assert.equal(await long.done, 1);
  assert.match(long.proc.stderr.text, /^socket path too long \(\d+ bytes, limit 83\): .*\/f-[A-Za-z0-9]{6}\/s\/tun-reports; set KSPROXY_STATE_DIR to a shorter directory\n$/);
  assert.deepEqual(fs.readdirSync(deep).filter((name) => name.startsWith('f-')), []);
});

test('two processes that append to one access log at once lose no line and break none', async () => {
  const w = await world();
  const file = path.join(w.base, 'audit.log');
  const script = fileURLToPath(new URL('../src/audit.js', import.meta.url));
  const code = `import(${JSON.stringify(script)}).then(({ appendAudit }) => { for (let i = 0; i < 2000; i += 1) appendAudit(process.argv[1], { event: 'portforward_open', port: 'p' + process.argv[2] + '-' + i, pid: process.pid, pad: 'x'.repeat(i % 300) }); })`;
  const children = ['a', 'b'].map((tag) => spawn(process.execPath, ['-e', code, file, tag], { stdio: 'ignore' }));
  await Promise.all(children.map((child) => new Promise((resolve) => { child.once('exit', resolve); })));
  appendAudit(file, { event: PORT_CLOSE_EVENT, port: 'last', pid: 1 });
  const lines = fs.readFileSync(file, 'utf8').split('\n');
  assert.equal(lines.pop(), '');
  const parsed = lines.map((line) => JSON.parse(line));
  assert.equal(parsed.length, 4001);
  for (const tag of ['a', 'b']) assert.equal(parsed.filter((e) => e.port.startsWith(`p${tag}-`)).length, 2000);
  // Each entry is a line of the log: fwd, the name of the port, OPEN or CLOSED.
  assert.deepEqual(logFields(parsed.at(-1), {}), {
    ...logFields(parsed.at(-1), {}), kind: 'fwd', target: 'last', name: 'last', status: 'CLOSED', command: 'ksproxy portforward, pid 1',
  });
  assert.equal(logFields({ event: PORT_OPEN_EVENT, port: 'billing', pid: 7 }, { project: 'ops', several: true }).name, 'ops/billing');
  assert.equal(logFields({ event: PORT_OPEN_EVENT }, {}).command, 'ksproxy portforward, pid ?');
});
