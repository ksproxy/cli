import test from 'node:test';
import assert from 'node:assert/strict';
import { logLine } from './log-line.js';

const call = {
  ts: '2026-11-21T14:02:11.000Z', event: 'call', tool: 'ssh_exec', kind: 'ssh', target: 'web1',
  command: 'journalctl -u k3s', decision: 'allowed', rule: 'review', exitCode: 0, durationMs: 400,
  stdoutBytes: 10, stderrBytes: 0, review: { certainty: 'sure', reason: 'read-only log view' },
};

test('an approved reviewed call names the model and its reason', () => {
  assert.match(logLine(call), /ok\s+0\.4s\s+journalctl -u k3s {2}\(reviewer: read-only log view\)$/);
});

test('the verbose form lists the model reason with the rule', () => {
  assert.match(logLine(call, { verbose: true }), /\(rule: review, reviewer: read-only log view, out 10B, err 0B\)$/);
});

test('a reviewed call without a reason still names the model, and the reason is made terminal safe', () => {
  assert.match(logLine({ ...call, review: { certainty: 'sure', reason: '' } }), /journalctl -u k3s {2}\(reviewer\)$/);
  assert.match(logLine({ ...call, review: { certainty: 'sure', reason: 'a\u001b[31mb' } }), /\(reviewer: a\\u001b\[31mb\)$/);
});

test('a reviewer refusal shows in the bracket like any short reason', () => {
  const line = logLine({ ...call, decision: 'refused', short: 'reviewer refused: restarts a service', review: undefined });
  assert.match(line, /DENIED\s+journalctl -u k3s {2}\[reviewer refused: restarts a service\]$/);
});

test('the review line of a target', () => {
  const line = logLine({ ts: call.ts, event: 'target_review', kind: 'ssh', target: 'web1', message: 'reviewer groq, accepts sure' });
  assert.match(line, /ssh\s+web1\s+REVIEW\s+reviewer groq, accepts sure$/);
});
