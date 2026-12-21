import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { appendAudit } from '../src/audit.js';
import {
  cleanupAll, fakeProcess, launch, makeWorld, ready, stopWith, waitFor,
} from './start-helpers.js';

after(cleanupAll);

const term = (extra = {}) => {
  const proc = fakeProcess();
  for (const stream of [proc.stdout, proc.stderr]) Object.assign(stream, { isTTY: true, columns: 100, rows: 24 });
  return Object.assign(proc, extra);
};
const call = (extra) => ({
  ts: new Date().toISOString(), kind: 'ssh', target: 'web1', decision: 'allowed', command: 'uptime', exitCode: 0, durationMs: 1200, ...extra,
});

test('smoke: a STARTED row, then its result in place', async () => {
  const world = await makeWorld();
  const proc = term();
  const run = launch(world, { all: true }, { process: proc, limits: { followMs: 20 } });
  await ready(run);
  appendAudit(world.auditLog, { ...call({ callId: 'aaaaaaaaaaaaaaaa' }), event: 'call_start' });
  await waitFor(() => proc.stdout.text.includes('STARTED'), 5000, 'STARTED');
  appendAudit(world.auditLog, call({ callId: 'aaaaaaaaaaaaaaaa' }));
  await waitFor(() => proc.stdout.text.includes('1.2s'), 5000, 'result');
  console.log(JSON.stringify(proc.stdout.text));
  console.log(JSON.stringify(proc.stderr.text));
  await stopWith(run);
});
