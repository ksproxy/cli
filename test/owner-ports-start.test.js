import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { main } from '../src/cli.js';
import { reconnectCommand } from '../src/reconnect-cli.js';
import { callTool } from '../src/tools.js';
import { ownerWarning, sharedWarning } from '../src/owner-ports.js';
import { startService } from './fixtures/kind-tunnelled.js';
import {
  cleanupAll, fakeProcess, launch, makeWorld, ready, registerRun, stopWith, trackDir, waitFor,
} from './start-helpers.js';
import { rowRe } from './start-rows.js';
import { tempDir } from './temp.js';
import { noChildLeft } from './tunnel-helpers.js';

// A real start with ports of the owner: portforward entries with localPort, through ssh with the fake ssh in stream
// mode. Each port opens on 127.0.0.1 without any call, says its warning at every start, and its connections are in
// the log by size only; the agent's texts never name it; a port through jumps takes 2 connections.

const fakePsql = fileURLToPath(new URL('./fixtures/fake-psql.js', import.meta.url));
const key = (name) => ['KSPROXY', name].join('_');
const SECRET = 'own-S3CR3T-51c0de-unmistakable';
const VAR = 'OWN_START_PG_PASSWORD';
const service = await startService();
after(async () => {
  cleanupAll();
  await service.close();
});

const freePort = () => new Promise((resolve) => {
  const s = net.createServer();
  s.listen(0, '127.0.0.1', () => {
    const { port } = s.address();
    s.close(() => resolve(port));
  });
});
// Every wait of a socket has its own limit, and every socket is destroyed at the end of the file, so that one check
// that fails never hangs the suite.
const LIMIT_MS = 5000;
const sockets = new Set();
after(() => {
  for (const socket of sockets) socket.destroy();
});
const within = (promise, what) => {
  let timer;
  const late = new Promise((resolve, reject) => {
    timer = setTimeout(() => reject(new Error(`${what}: no answer within ${LIMIT_MS} ms`)), LIMIT_MS);
  });
  return Promise.race([promise, late]).finally(() => clearTimeout(timer));
};
const connectTo = (port) => within(new Promise((resolve, reject) => {
  const socket = net.connect(port, '127.0.0.1');
  sockets.add(socket);
  socket.once('connect', () => resolve(socket));
  socket.once('error', reject);
}), `a connection to port ${port}`);
const closedOf = (socket) => within(new Promise((resolve) => {
  if (socket.destroyed) resolve();
  else socket.once('close', resolve);
}), 'the close of a connection');
const answerOf = (socket, line) => within(new Promise((resolve) => {
  socket.once('data', (chunk) => resolve(String(chunk)));
  socket.write(`${line}\n`);
}), `the answer to ${line}`);

async function world(inventory) {
  const home = fs.realpathSync(tempDir('ks-own-'));
  trackDir(home);
  const w = await makeWorld({
    ssh: [],
    extraEnv: {
      [VAR]: SECRET, HOME: home, KSPROXY_PSQL: fakePsql, [key('FAKE_SSH_STREAM_PORT')]: String(service.port), [key('HEALTH_MS')]: '600000', NO_COLOR: '1',
    },
  });
  w.env[key('FAKE_SSH_LOG')] = path.join(w.base, 'calls.log');
  w.env[key('FAKE_SSH_PID_LOG')] = path.join(w.base, 'pids');
  fs.writeFileSync(path.join(w.env.KSPROXY_CONFIG_DIR, 'inventory.json'), JSON.stringify(inventory));
  w.agentEnv = { ...w.env };
  delete w.agentEnv[VAR];
  return w;
}
const auditOf = (w) => fs.readFileSync(w.auditLog, 'utf8').trim().split('\n').map((l) => JSON.parse(l));
const reconnect = async (w, name) => {
  const proc = fakeProcess();
  const ctx = { proc, out: (text) => proc.stdout.write(`${text}\n`), err: (text) => proc.stderr.write(`${text}\n`) };
  const code = await reconnectCommand({ project: null, named: false, rest: [name] }, w.env, ctx);
  return { code, out: proc.stdout.text, err: proc.stderr.text };
};

test('--all opens the ports of the owner below the targets, with their warnings; the port works without a call; the agent never sees it', async () => {
  const [adminPort, jumpPort] = [await freePort(), await freePort()];
  const w = await world({
    portforwards: {
      ssh: [
        {
          name: 'admin-ui', to: 'db1.example.com:5433', host: 'bastion1', localPort: adminPort, description: 'the admin page',
        },
        {
          name: 'jump-ui', to: 'db1.example.com:5434', host: 'bastion1', jumps: ['ssh -i .ssh/app_key opsuser@192.0.2.10'], localPort: jumpPort,
        },
      ],
    },
    postgres: [{
      name: 'billing-db', portforward: 'admin-ui', database: 'billing', user: 'agent_ro', passwordEnv: VAR, allow: ['select ...'],
    }],
  });
  const run = launch(w, { all: true });
  await ready(run);
  try {
    const err = run.proc.stderr.text;
    assert.equal(/SKIPPED/.test(err), false, err);
    const lines = err.split('\n');
    const up = (kind, name) => lines.findIndex((line) => new RegExp(`^${kind} +UP +${name} `).test(line));
    assert.ok(up('pg', 'billing-db') > 0 && up('fwd', 'admin-ui') > up('pg', 'billing-db'), 'the ports come below the targets');
    assert.match(err, rowRe('fwd', 'OPENING', 'admin-ui', 'the admin page'));
    // The row of a port: its description and, in the last column, the address that the owner connects to.
    assert.match(err, rowRe('fwd', 'UP', 'admin-ui', `the admin page +127\\.0\\.0\\.1:${adminPort}`));
    assert.match(err, rowRe('fwd', 'UP', 'jump-ui', `127\\.0\\.0\\.1:${jumpPort}`));
    assert.ok(lines.some((line) => /^fwd +WARN +admin-ui +/.test(line) && line.endsWith(ownerWarning(adminPort))), err);
    assert.match(err, rowRe('fwd', 'WARN', 'jump-ui', `port ${jumpPort} is open to every program on this machine, also to an agent with a shell\\. No rule and no log of what is sent\\.`));
    assert.match(err, rowRe('pg', 'WARN', 'billing-db', sharedWarning('admin-ui')));
    assert.ok(err.includes('\n\n1 target: 1 up; 2 ports: 2 up\n\n'), err);
    // Every row of the table keeps its columns: the status and the name begin at the same place in each.
    const table = lines.slice(lines.findIndex((line) => line.startsWith('KIND ')), lines.indexOf('1 target: 1 up; 2 ports: 2 up') - 1);
    const place = table[0].indexOf('NAME');
    for (const row of table) assert.match(row.slice(place), /^(NAME|billing-db|admin-ui|jump-ui)( |$)/, row);
    // No row of a port shows its route or its address.
    const rows = lines.filter((l) => /^fwd /.test(l));
    assert.equal(rows.length, 6, err);
    for (const line of rows) {
      for (const part of ['bastion1', 'db1', 'app_key', 'opsuser', '192.0.2.10']) assert.ok(!line.includes(part), line);
    }

    // The port works without any call: the service answers.
    const calls = auditOf(w).filter((e) => e.event === 'call').length;
    const socket = await connectTo(adminPort);
    assert.equal(await answerOf(socket, 'PING'), 'PONG\n');
    socket.end();
    await closedOf(socket);
    assert.equal(auditOf(w).filter((e) => e.event === 'call').length, calls);

    // Through jumps two connections at once; a third is closed at once.
    const first = await connectTo(jumpPort);
    const second = await connectTo(jumpPort);
    assert.equal(await answerOf(first, 'PING'), 'PONG\n');
    assert.equal(await answerOf(second, 'PING'), 'PONG\n');
    const third = await connectTo(jumpPort);
    await closedOf(third);
    first.destroy();
    second.destroy();

    // The log: the size of each connection, never what was sent.
    const connections = () => auditOf(w).filter((e) => e.event === 'forward_connection');
    await waitFor(() => connections().some((e) => e.target === 'admin-ui'), LIMIT_MS, 'the log entry of the connection');
    const admin = connections().find((e) => e.target === 'admin-ui');
    assert.deepEqual(Object.keys(admin).sort(), ['bytesIn', 'bytesOut', 'event', 'kind', 'ms', 'target', 'ts']);
    assert.equal(admin.bytesIn, 5);
    assert.equal(admin.bytesOut, 5);
    assert.ok(!JSON.stringify(auditOf(w)).includes('PING'));

    // session.json lists the ports by name and state, for ksproxy reconnect; AGENT.md and list_targets do not.
    const session = JSON.parse(fs.readFileSync(path.join(w.sessionDir, 'session.json'), 'utf8'));
    assert.deepEqual(session.forwards, [{ name: 'admin-ui', description: 'the admin page', state: 'up' }, { name: 'jump-ui', description: '', state: 'up' }]);
    assert.deepEqual(session.forwardPorts, [adminPort, jumpPort]);
    const listed = await callTool('list_targets', {}, w.agentEnv);
    for (const text of [listed.text, fs.readFileSync(path.join(w.sessionDir, 'AGENT.md'), 'utf8')]) {
      for (const part of ['admin-ui', 'jump-ui', String(adminPort), String(jumpPort)]) assert.ok(!text.includes(part), `${part} in ${text}`);
    }

    // ksproxy reconnect of a port: closed and opened again.
    const again = await reconnect(w, 'admin-ui');
    assert.equal(again.code, 0, again.err);
    assert.equal(again.out, `fwd admin-ui UP on 127.0.0.1:${adminPort}\n`);
    const later = await connectTo(adminPort);
    assert.equal(await answerOf(later, 'PING'), 'PONG\n');
    later.destroy();
  } finally {
    assert.equal(await stopWith(run), 0);
  }
  await assert.rejects(connectTo(adminPort), { code: 'ECONNREFUSED' });
  await noChildLeft(w.env[key('FAKE_SSH_PID_LOG')]);
});

test('a project with only ports of the owner starts; a port that is taken is skipped, and then nothing could be opened', async () => {
  const port = await freePort();
  const w = await world({ portforwards: { ssh: [{ name: 'admin-ui', to: 'db1.example.com:5433', host: 'bastion1', localPort: port }] } });
  const run = launch(w, { named: { portforward: ['admin-ui'] } });
  await ready(run);
  try {
    assert.match(run.proc.stderr.text, rowRe('fwd', 'OPENING', 'admin-ui'));
    assert.ok(run.proc.stderr.text.includes('\n\n1 port: 1 up\n\n'), run.proc.stderr.text);
    const socket = await connectTo(port);
    assert.equal(await answerOf(socket, 'PING'), 'PONG\n');
    socket.destroy();
  } finally {
    assert.equal(await stopWith(run), 0);
  }

  const busy = net.createServer();
  await new Promise((resolve) => { busy.listen(port, '127.0.0.1', resolve); });
  try {
    const taken = launch(w, { all: true });
    assert.equal(await taken.done, 1);
    assert.match(taken.proc.stderr.text, rowRe('fwd', 'SKIPPED', 'admin-ui', `port ${port} could not be opened: EADDRINUSE`));
    assert.match(taken.proc.stderr.text, /nothing could be opened/);
  } finally {
    await new Promise((resolve) => { busy.close(resolve); });
  }
  const none = launch(w, { named: { portforward: [] } });
  assert.equal(await none.done, 1);
  assert.match(none.proc.stderr.text, /nothing selected/);
});

test('ksproxy start --portforward NAME opens only that port, with no picker and no target; with a kind flag both open', async () => {
  const [adminPort, otherPort] = [await freePort(), await freePort()];
  const w = await world({
    portforwards: {
      ssh: [
        { name: 'admin-ui', to: 'db1.example.com:5433', host: 'bastion1', localPort: adminPort },
        { name: 'other-ui', to: 'db1.example.com:5434', host: 'bastion1', localPort: otherPort },
      ],
    },
    postgres: [{
      name: 'billing-db', portforward: 'admin-ui', database: 'billing', user: 'agent_ro', passwordEnv: VAR, allow: ['select ...'],
    }],
  });
  const viaMain = (argv) => {
    const proc = fakeProcess({ stdin: { isTTY: true } });
    const run = { proc, done: main(argv, w.env, { process: proc }) };
    registerRun(run);
    return run;
  };
  const alone = viaMain(['start', '--portforward', 'admin-ui']);
  await ready(alone);
  try {
    const err = alone.proc.stderr.text;
    assert.match(err, rowRe('fwd', 'UP', 'admin-ui', `127\\.0\\.0\\.1:${adminPort}`));
    assert.doesNotMatch(err, /other-ui|billing-db/);
    const socket = await connectTo(adminPort);
    assert.equal(await answerOf(socket, 'PING'), 'PONG\n');
    socket.destroy();
    await assert.rejects(connectTo(otherPort), { code: 'ECONNREFUSED' });
    const session = JSON.parse(fs.readFileSync(path.join(w.sessionDir, 'session.json'), 'utf8'));
    assert.deepEqual(session.forwards, [{ name: 'admin-ui', description: '', state: 'up' }]);
  } finally {
    assert.equal(await stopWith(alone), 0);
  }

  const both = viaMain(['start', '--pg', 'billing-db', '--portforward=other-ui']);
  await ready(both);
  try {
    const err = both.proc.stderr.text;
    assert.match(err, rowRe('pg', 'UP', 'billing-db', '1 rule'));
    assert.match(err, rowRe('fwd', 'UP', 'other-ui', `127\\.0\\.0\\.1:${otherPort}`));
    assert.doesNotMatch(err, /(OPENING|UP) +admin-ui/);
  } finally {
    assert.equal(await stopWith(both), 0);
  }
  await noChildLeft(w.env[key('FAKE_SSH_PID_LOG')]);
});
