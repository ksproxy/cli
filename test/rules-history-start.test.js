// Start writes the rules history of its project (src/rules/rules-history.js), once, after its inventory is read: every target
// of the inventory, opened or not. The id that the process deciding a call (here ksproxy mcp, for ssh and local) gives
// its call entry is the id start wrote, and the readers find the text of the rule there. A history that cannot be
// written is one WARN, and the start goes on.
import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { readAuditEntries } from '../src/log/audit.js';
import { main } from '../src/cli/cli.js';
import { SERVER_INFO } from '../src/server/mcp.js';
import { latestRules, ruleTextAt, rulesHistoryPath } from '../src/rules/rules-history.js';
import { rulesId } from '../src/rules/rules-id.js';
import { callTool } from '../src/server/tools.js';
import {
  cleanupAll, fakeProcess, launch, makeWorld, ready, stopWith, waitFor,
} from './start-helpers.js';

after(() => cleanupAll());

const ssh = [
  {
    name: 'web1', host: 'web1.example.com', description: 'web box', allow: ['uptime', 'fail', 'cat *'], block: ['cat /etc/shadow'],
  },
  { name: 'web2', host: 'web2.example.com', description: 'not opened', allow: ['df -h'] },
];

const records = (world) => fs.readFileSync(rulesHistoryPath(world.env), 'utf8').trim().split('\n').map((line) => JSON.parse(line));

test('start writes one record for every target of the inventory, opened or not, and the call entries name its ids', async () => {
  const world = await makeWorld({ ssh, local: [{}] });
  const run = launch(world, { ssh: ['web1'] });
  await ready(run);
  const file = rulesHistoryPath(world.env);
  assert.equal(file, path.join(world.logDir, 'rules.jsonl'));
  assert.equal(fs.statSync(file).mode & 0o777, 0o600);
  assert.deepEqual(records(world).map((one) => [one.kind, one.name, one.allow, one.block, one.version]), [
    ['ssh', 'web1', ['uptime', 'fail', 'cat *'], ['cat /etc/shadow'], SERVER_INFO.version],
    ['ssh', 'web2', ['df -h'], [], SERVER_INFO.version],
    ['local', 'infra', ['ls ...', 'cat *'], [], SERVER_INFO.version],
  ]);
  const text = fs.readFileSync(file, 'utf8');
  for (const word of ['example.com', 'web box', 'a repo', world.proj]) assert.ok(!text.includes(word), word);
  // The record of the session, which ksproxy mcp decides with, gives the id that start wrote.
  const session = JSON.parse(fs.readFileSync(path.join(world.sessionDir, 'session.json'), 'utf8'));
  const [web1] = session.targets;
  assert.equal(rulesId('ssh', web1.allow, web1.block), latestRules(world.env, 'ssh', 'web1').v);

  assert.equal((await callTool('ssh_exec', { server: 'web1', command: 'cat a.txt' }, world.env)).isError, false);
  assert.equal((await callTool('ssh_exec', { server: 'web1', command: 'cat /etc/shadow' }, world.env)).isError, true);
  await waitFor(() => /DENIED/.test(run.proc.stdout.text), 10000, 'the refused call');
  assert.equal(await stopWith(run), 0);
  const calls = readAuditEntries(world.auditLog).map(({ entry }) => entry).filter((entry) => entry.event === 'call');
  assert.deepEqual(calls.map((entry) => [entry.decision, entry.ruleAt, entry.rulesVersion]), [
    ['allowed', 'allow[2]', records(world)[0].v], ['refused', 'block[0]', records(world)[0].v],
  ]);
  assert.ok(calls.every((entry) => !Object.hasOwn(entry, 'rule')));
  assert.equal(ruleTextAt(world.env, 'ssh', 'web1', calls[0].rulesVersion, calls[0].ruleAt), 'cat *');

  // ksproxy log shows the text of the rule from the history; --json prints the entries as they are, with no rule.
  const proc = fakeProcess();
  assert.equal(await main(['log'], world.env, { process: proc }), 0);
  assert.match(proc.stdout.text, /ssh +web1 +ok .*cat a\.txt {2}\(rule: allow\[2\] cat \*, out \d+B, err 0B\)/);
  const json = fakeProcess();
  assert.equal(await main(['log', '--json'], world.env, { process: json }), 0);
  const shown = json.stdout.text.trim().split('\n').map((line) => JSON.parse(line)).filter((entry) => entry.event === 'call');
  assert.deepEqual(shown.map((entry) => [entry.ruleAt, entry.rulesVersion, entry.rule]), [
    ['block[0]', calls[0].rulesVersion, undefined], ['allow[2]', calls[0].rulesVersion, undefined],
  ]);

  // A second start with the same rules writes nothing; a change of one target writes one record.
  const again = launch(world, { ssh: ['web1'] });
  await ready(again);
  assert.equal(await stopWith(again), 0);
  assert.equal(records(world).length, 3);
  const inventory = path.join(world.env.KSPROXY_CONFIG_DIR, 'inventory.json');
  const raw = JSON.parse(fs.readFileSync(inventory, 'utf8'));
  raw.ssh[1].allow = ['df -h', 'free -m'];
  fs.writeFileSync(inventory, JSON.stringify(raw));
  const third = launch(world, { ssh: ['web1'] });
  await ready(third);
  assert.equal(await stopWith(third), 0);
  assert.deepEqual(records(world).slice(3).map((one) => [one.name, one.allow]), [['web2', ['df -h', 'free -m']]]);
});

test('a rules history that cannot be written is one WARN, and the start goes on', async () => {
  const world = await makeWorld();
  fs.mkdirSync(path.join(world.logDir, 'rules.jsonl'), { recursive: true });
  const run = launch(world, { ssh: ['web1'] });
  await ready(run);
  assert.equal((await callTool('ssh_exec', { server: 'web1', command: 'uptime' }, world.env)).isError, false);
  assert.equal(await stopWith(run), 0);
  const warned = `${run.proc.stdout.text}${run.proc.stderr.text}`.split('\n').filter((line) => line.includes('rules history'));
  assert.equal(warned.length, 1, warned.join('\n'));
  assert.match(warned[0], /WARN could not write the rules history: .*EISDIR/);
  // The call is logged with its place and version all the same; a reader finds no text and shows the index.
  const proc = fakeProcess();
  assert.equal(await main(['log'], world.env, { process: proc }), 0);
  assert.match(proc.stdout.text, /uptime {2}\(rule: allow\[0\], out \d+B, err 0B\)/);
});
