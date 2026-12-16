import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { main } from '../src/cli.js';
import { startFollower } from '../src/start.js';
import { startService } from './fixtures/kind-tunnelled.js';
import {
  cleanupAll, fakeProcess, freePorts, makeWorld, registerRun, waitFor,
} from './start-helpers.js';
import { rowRe } from './start-rows.js';
import { noChildLeft } from './tunnel-helpers.js';

// The ports of the owner of several projects in one start: their rows in the one table, whose size stays the same when
// a port is slow, skipped, goes down or comes back; and a project that has only ports.

const key = (...parts) => ['KSPROXY', ...parts].join('_');
const fakePsql = fileURLToPath(new URL('./fixtures/fake-psql.js', import.meta.url));
const VAR = 'OWN_PROJECTS_PG_PASSWORD';
const service = await startService();
after(async () => {
  cleanupAll();
  await service.close();
});

const entry = (name, localPort, extra = {}) => ({
  name, to: 'db1.example.com:5433', tunnel: { host: 'bastion1' }, localPort, ...extra,
});

// A world with a default inventory without targets, and the projects given.
async function world(projects, extraEnv = {}) {
  const w = await makeWorld({
    ssh: [],
    extraEnv: {
      [VAR]: 'own-projects-S3CR3T-unmistakable',
      [key('PSQL')]: fakePsql,
      [key('FAKE', 'SSH', 'STREAM', 'PORT')]: String(service.port),
      [key('HEALTH', 'MS')]: '200',
      NO_COLOR: '1',
      ...extraEnv,
    },
  });
  delete w.env[key('PROJECT')];
  w.env[key('FAKE', 'SSH', 'PID', 'LOG')] = path.join(w.base, 'pids');
  const dir = path.join(w.env[key('CONFIG', 'DIR')], 'projects');
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  for (const [name, inventory] of Object.entries(projects)) fs.writeFileSync(path.join(dir, `${name}.json`), JSON.stringify(inventory));
  return w;
}

function launchAll(w, host = {}) {
  const proc = fakeProcess();
  const run = { proc, done: main(['start', '--all-projects', '--all'], w.env, { limits: { followMs: 50 }, ...host, process: proc }) };
  registerRun(run);
  return run;
}
const readyOf = (run, names) => waitFor(() => names.every((name) => run.proc.stdout.text.includes(`[${name}] Leave this running`)), 20000, 'every project to be ready');
const pingPort = (port) => new Promise((resolve, reject) => {
  const socket = net.connect(port, '127.0.0.1');
  socket.setTimeout(5000, () => socket.destroy(new Error('no answer')));
  socket.once('data', (chunk) => {
    resolve(String(chunk));
    socket.destroy();
  });
  socket.once('error', reject);
  socket.write('PING\n');
});

test('the ports of every project are rows of the one table, which stays as it is when a port goes down and comes back; a project with only ports is not left out', async () => {
  const [adminPort, opsPort, busyPort] = await freePorts(3);
  const w = await world({
    shop: {
      portforward: [entry('admin-ui', adminPort, { description: 'the admin page', tunnel: { host: 'bastion2' } }), { name: 'billing-pg', to: 'db1.example.com:5432', tunnel: { host: 'bastion1' } }],
      postgres: [{
        name: 'billing-db', portforward: 'billing-pg', database: 'billing', user: 'agent_ro', passwordEnv: VAR, description: 'Billing', allow: ['select ...'],
      }],
    },
    ops: { portforward: [entry('ops-ui', opsPort), entry('busy-ui', busyPort)] },
  });
  const failOnce = path.join(w.base, 'fail-once');
  w.env[key('FAKE', 'SSH', 'CHECK', 'FAIL', 'ONCE')] = failOnce;
  const busy = net.createServer();
  await new Promise((resolve) => { busy.listen(busyPort, '127.0.0.1', resolve); });
  const run = launchAll(w);
  try {
    await readyOf(run, ['shop', 'ops']);
    const opened = run.proc.stderr.text;
    assert.deepEqual(opened.match(/^.*left out$/gm), ['[default] nothing to open: left out'], opened);
    assert.match(opened, rowRe('fwd', 'UP', 'shop/admin-ui', `the admin page +127\\.0\\.0\\.1:${adminPort}`));
    assert.match(opened, rowRe('fwd', 'UP', 'ops/ops-ui', `127\\.0\\.0\\.1:${opsPort}`));
    assert.match(opened, rowRe('fwd', 'SKIPPED', 'ops/busy-ui', `port ${busyPort} could not be opened: EADDRINUSE`));
    const summary = '1 target: 1 up; 3 ports: 2 up, 1 skipped';
    assert.equal(opened.split(`\n\n${summary}\n\n`).length, 2, opened);
    const rows = () => {
      const lines = run.proc.stderr.text.split('\n');
      return lines.slice(lines.findIndex((line) => line.startsWith('KIND ')), lines.indexOf(summary) - 1);
    };
    // One header, and the name and the last column begin at the same place in every row.
    const before = rows();
    const at = before[0].indexOf('NAME');
    const last = before[0].indexOf('ALLOWED');
    for (const row of before.slice(1)) {
      assert.match(row.slice(at), /^(shop|ops)\/[a-z-]+( |$)/, row);
      if (row.length > last) assert.match(row.slice(last - 2), /^ {2}\S/, row);
    }
    for (const row of before) assert.doesNotMatch(row, /bastion|db1|543[23]/, row);
    assert.equal(await pingPort(opsPort), 'PONG\n');

    // The health round: the port goes down, and comes back. Both are log lines after the table, which names the project.
    fs.writeFileSync(failOnce, 'bastion2');
    const back = /^\d\d:\d\d:\d\d {2}fwd {3}shop\/admin-ui +UP +its route answers again$/m;
    await waitFor(() => back.test(run.proc.stderr.text), 20000, 'the port to come back');
    assert.match(run.proc.stderr.text, /^\d\d:\d\d:\d\d {2}fwd {3}shop\/admin-ui +DOWN +its route does not answer: if it stays down, run ksproxy reconnect admin-ui or ksproxy start again$/m);
    assert.ok(run.proc.stderr.text.startsWith(opened), 'nothing of the table was written again');
    assert.deepEqual(rows(), before);
  } finally {
    run.proc.emit('SIGINT');
    assert.equal(await run.done, 0);
    await new Promise((resolve) => { busy.close(resolve); });
  }
  await noChildLeft(w.env[key('FAKE', 'SSH', 'PID', 'LOG')]);
});

test('--all-projects: a project whose open things are only ports, and that ends on its own, stops the others, as one with a target does', async () => {
  const [opsPort] = await freePorts(1);
  const w = await world({
    ops: { portforward: [entry('ops-ui', opsPort)] },
    shop: { http: [{ name: 'api', baseUrl: 'https://api.example.com/', allow: ['GET /x'] }] },
  });
  const run = launchAll(w, {
    startFollower: (file, ...rest) => {
      if (file.includes(`${path.sep}ops${path.sep}`)) throw new Error('made-up failure');
      return startFollower(file, ...rest);
    },
  });
  assert.equal(await run.done, 1, run.proc.stderr.text);
  assert.match(run.proc.stderr.text, /ops +CLOSING +error: made-up failure$/m);
  assert.match(run.proc.stderr.text, /shop +CLOSING +another project stopped$/m);
  assert.doesNotMatch(run.proc.stderr.text, /\[ops\] nothing to open: left out/);
  await noChildLeft(w.env[key('FAKE', 'SSH', 'PID', 'LOG')]);
});
