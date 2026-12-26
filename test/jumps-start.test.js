import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { agentMdText } from '../src/cli/agent-md.js';
import {
  cleanupAll, launch, makeWorld, ready, stopWith,
} from './start-helpers.js';
import { openingsOf, rowRe } from './start-rows.js';

after(() => cleanupAll());

const LINE = '- This server is reached through a further ssh step that the user set up; your command runs on the final server.';
const FIRST = 'ssh -i .ssh/app_key opsuser@192.0.2.10';
const SECOND = 'ssh -p 2222 deploy@10.9.8.7';
const SECRETS = ['app_key', '192.0.2', 'opsuser', '.ssh', '2222', 'deploy', '10.9.8.7', 'BatchMode'];

const sessionOf = (world) => JSON.parse(fs.readFileSync(path.join(world.sessionDir, 'session.json'), 'utf8'));
const agentMd = (world) => fs.readFileSync(path.join(world.sessionDir, 'AGENT.md'), 'utf8');

test('jumps are recorded, shown as a count in the opening line and kept out of AGENT.md', async () => {
  const w = await makeWorld({
    ssh: [
      {
        name: 'one', host: 'bastion1', jumps: [FIRST], allow: ['uptime'],
      },
      {
        name: 'two', host: 'sff_two', jumps: [FIRST, SECOND], allow: ['uptime'],
      },
      { name: 'plain', host: 'plain.example.com', allow: ['uptime'] },
    ],
  });
  const run = launch(w, { all: true });
  await ready(run);
  const targets = sessionOf(w).targets;
  assert.deepEqual(targets[0].jumps, [FIRST]);
  assert.deepEqual(targets[1].jumps, [FIRST, SECOND]);
  assert.equal(Object.hasOwn(targets[2], 'jumps'), false);

  const stderr = run.proc.stderr.text;
  // The screen has the OPENING rows with no route; the jumps count is in the audit log's opening message.
  for (const name of ['one', 'two', 'plain']) assert.match(stderr, rowRe('ssh', 'OPENING', name));
  assert.deepEqual(openingsOf(w.auditLog, 'one'), ['bastion1, then 1 jump']);
  assert.deepEqual(openingsOf(w.auditLog, 'two'), ['sff_two, then 2 jumps']);
  assert.deepEqual(openingsOf(w.auditLog, 'plain'), ['plain.example.com']);
  for (const word of SECRETS) assert.equal(stderr.includes(word), false, word);

  const md = agentMd(w);
  assert.equal(md.split(LINE).length - 1, 2);
  for (const word of SECRETS) assert.equal(md.includes(word), false, word);
  const plainSection = md.slice(md.indexOf('ssh server `plain`'), md.indexOf('## Off limits'));
  assert.equal(plainSection.includes('further ssh step'), false);
  assert.equal(await stopWith(run), 0);
});

test('agentMdText adds the line only for a target that has jumps', () => {
  const t = { kind: 'ssh', name: 'web1', description: '', allow: ['uptime'] };
  assert.equal(agentMdText({ targets: [t] }).includes(LINE), false);
  assert.equal(agentMdText({ targets: [{ ...t, jumps: [FIRST] }] }).includes(LINE), true);
});
