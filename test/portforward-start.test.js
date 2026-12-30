import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { main } from '../src/cli/cli.js';
import { callTool } from '../src/server/tools.js';
import { startService } from './fixtures/kind-tunnelled.js';
import {
  cleanupAll, fakeProcess, launch, makeWorld, ready, stopWith, trackDir,
} from './start-helpers.js';
import { openingsOf, rowRe } from './start-rows.js';
import { tempDir } from './temp.js';
import { noChildLeft } from './tunnel-helpers.js';

// A real start of postgres targets that use a portforward entry through ssh, with the stand-in psql and the fake ssh in
// stream mode: they open as a target with the same tunnel does, through one shared connection, and nothing of the
// entry or its route reaches the agent.

const fakePsql = fileURLToPath(new URL('./fixtures/fake-psql.js', import.meta.url));
const key = (name) => ['KSPROXY', name].join('_');
const SECRET = 'pf-S3CR3T-0a7c11-unmistakable';
const VAR = 'PF_START_PG_PASSWORD';
const service = await startService();
after(async () => {
  cleanupAll();
  await service.close();
});

const FORWARD = { name: 'billing-pg', to: 'db1.example.com:5433', host: 'bastion1', jumps: ['ssh -i .ssh/app_key opsuser@192.0.2.10'] };
const PARTS = ['billing-pg', 'bastion1', 'app_key', 'opsuser', '192.0.2.10'];
const pg = (name) => ({
  name, portforward: 'billing-pg', database: 'billing', user: 'agent_ro', passwordEnv: VAR, allow: ['select ...'],
});

async function world(inventory) {
  const home = fs.realpathSync(tempDir('ks-pfst-'));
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

const reportOf = (reply) => JSON.parse(reply.text.split('\n--- stdout ---\n')[1]);
const auditOf = (w) => fs.readFileSync(w.auditLog, 'utf8').trim().split('\n').map((l) => JSON.parse(l));

test('two postgres targets through one ssh entry open through one shared connection; a call gets the host of "to" and a loopback port', async () => {
  const w = await world({ portforwards: { ssh: [FORWARD] }, postgres: [pg('billing-db'), pg('billing-ro')] });
  const run = launch(w, { pg: ['billing-db', 'billing-ro'] });
  await ready(run);
  try {
    const err = run.proc.stderr.text;
    assert.equal(/SKIPPED/.test(err), false, err);
    // The connection is in the log only, and its route by the name of the port forward: the OPENING row, which comes at
    // once for a route whose first server may ask, has the description alone, here none.
    assert.deepEqual(openingsOf(w.auditLog, 'billing-db'), ['agent_ro@db1.example.com:5433/billing, read-only, TLS prefer, through the port forward "billing-pg"']);
    for (const part of PARTS.slice(1)) assert.ok(!fs.readFileSync(w.auditLog, 'utf8').includes(part), part);
    assert.match(err, rowRe('pg', 'OPENING', 'billing-db'));
    assert.match(err, rowRe('pg', 'UP', 'billing-db', '1 rule'));
    for (const part of ['db1.example.com', '5433', ...PARTS]) assert.ok(!err.includes(part), `${part} in ${err}`);
    const masters = fs.readFileSync(w.env[key('FAKE_SSH_LOG')], 'utf8').trim().split('\n')
      .filter((line) => JSON.parse(line).includes('-M'));
    assert.equal(masters.length, 1, 'one shared connection for the two targets');
    const report = reportOf(await callTool('postgres_query', { target: 'billing-db', query: 'select * from invoices' }, w.agentEnv));
    assert.equal(report.argv[report.argv.indexOf('--host') + 1], 'db1.example.com');
    assert.equal(report.env.PGHOSTADDR, '127.0.0.1');
    assert.notEqual(report.argv[report.argv.indexOf('--port') + 1], '5433');
    const listed = await callTool('list_targets', {}, w.agentEnv);
    const files = fs.readdirSync(w.sessionDir, { withFileTypes: true }).filter((item) => item.isFile())
      .map((item) => fs.readFileSync(path.join(w.sessionDir, item.name), 'utf8'));
    const calls = auditOf(w).filter((e) => e.event === 'call' || e.event === 'list').map((e) => JSON.stringify(e));
    for (const text of [...files, listed.text, ...calls]) {
      for (const part of [...PARTS, SECRET]) assert.ok(!text.includes(part), `${part} in ${text}`);
    }
  } finally {
    assert.equal(await stopWith(run), 0);
  }
  await noChildLeft(w.env[key('FAKE_SSH_PID_LOG')]);
});

test('a certificate that does not verify: the way out names the "to" of the portforward, not a "host" that the target does not have, at start and in doctor', async () => {
  const w = await world({
    portforwards: { ssh: [{ ...FORWARD, to: 'bad-cert.example.com:5433' }] }, postgres: [{ ...pg('billing-db'), tls: 'verify' }],
  });
  const WAY = 'the certificate was checked against the system\'s CAs and the host in "to" of the port forward "billing-pg"; name the CA that signed it in "caFile"';
  const run = launch(w, { pg: ['billing-db'] });
  assert.equal(await run.done, 1);
  const err = run.proc.stderr.text;
  assert.match(err, rowRe('pg', 'SKIPPED', 'billing-db', 'the server\'s TLS certificate did not verify'));
  assert.ok(err.includes(WAY), err);
  const proc = fakeProcess();
  assert.equal(await main(['doctor', '--pg', 'billing-db'], w.env, { process: proc }), 1);
  assert.ok(proc.stdout.text.includes(WAY), proc.stdout.text);
  for (const text of [err, proc.stdout.text]) assert.ok(!text.includes('bad-cert'), text);
  await noChildLeft(w.env[key('FAKE_SSH_PID_LOG')]);
});
