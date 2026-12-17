// The entries of the log that the golden test of the log line shows in every form. The test of the page uses them too, so
// that the cells of the page are compared with logFields for every kind of entry.

export const TS = new Date(2026, 10, 21, 9, 5, 7).toISOString();

export function callBases() {
  return {
    ssh: { tool: 'ssh_exec', kind: 'ssh', command: 'uptime' },
    kube: { tool: 'kubectl', kind: 'kube', args: ['get', 'pods', '-n', 'web'] },
    local: { tool: 'local_exec', kind: 'loc', command: 'git status' },
  };
}

export function logEntries() {
  const rows = [];
  const add = (label, entry) => rows.push([label, { ts: TS, ...entry }]);
  for (const [name, b] of Object.entries(callBases())) {
    const call = { event: 'call', target: 'web1', ...b };
    add(`${name} allowed`, {
      ...call, decision: 'allowed', rule: 'uptime', exitCode: 0, durationMs: 120, stdoutBytes: 5, stderrBytes: 0,
    });
    add(`${name} allowed, slow`, {
      ...call, decision: 'allowed', rule: 'r', exitCode: 0, durationMs: 61000, stdoutBytes: 1200, stderrBytes: 3,
    });
    add(`${name} allowed, no timing`, { ...call, decision: 'allowed', exitCode: 0 });
    add(`${name} exit code`, {
      ...call, decision: 'allowed', rule: 'r', exitCode: 3, durationMs: 1500,
    });
    add(`${name} exit code missing`, { ...call, decision: 'allowed', durationMs: 10 });
    add(`${name} timed out`, {
      ...call, decision: 'allowed', rule: 'r', exitCode: null, timedOut: true, durationMs: 60000,
    });
    add(`${name} could not start`, {
      ...call, decision: 'allowed', rule: 'r', exitCode: null, spawnError: 'ENOENT', durationMs: 2,
    });
    add(`${name} reviewed with a reason`, {
      ...call, decision: 'allowed', rule: 'review', exitCode: 0, durationMs: 50, review: { certainty: 'sure', reason: 'only reads' },
    });
    add(`${name} reviewed without a reason`, {
      ...call, decision: 'allowed', rule: 'review', exitCode: 0, durationMs: 50, review: { certainty: 'likely' },
    });
    add(`${name} refused with a short text`, { ...call, decision: 'refused', reason: 'long reason', short: 'not on allowlist' });
    add(`${name} refused with a reason only`, { ...call, decision: 'refused', reason: 'r'.repeat(100) });
    add(`${name} refused with nothing`, { ...call, decision: 'refused' });
    add(`${name} refused with an unprintable text`, { ...call, decision: 'refused', short: 'a\u001bb\u202ec' });
    add(`${name} control characters`, {
      ...call, decision: 'allowed', rule: 'a\u0007b', exitCode: 0, command: 'a\u001b[31mb', args: ['x\u0000y'],
    });
    add(`${name} invalid detail`, { ...call, decision: 'refused', command: 5, args: 5, short: 'invalid arguments' });
    add(`${name} no detail`, { ...call, decision: 'refused', command: undefined, args: undefined, short: 'invalid arguments' });
    add(`${name} long target`, { ...call, target: 'averylongtargetname', decision: 'refused', short: 's' });
  }
  add('kube spelled in full', {
    event: 'call', kind: 'kubernetes', target: 'lab', args: ['get', 'pods'], decision: 'allowed', exitCode: 0,
  });
  add('local spelled in full', {
    event: 'call', kind: 'local', target: 'infra', command: 'ls', decision: 'allowed', exitCode: 0,
  });
  add('kube by tool only', {
    event: 'call', tool: 'kubectl', target: 'lab', args: ['get', 'pods'], decision: 'allowed', exitCode: 0,
  });
  add('local by tool only', {
    event: 'call', tool: 'local_exec', target: 'infra', command: 'ls', decision: 'allowed', exitCode: 0,
  });
  add('ssh by tool only', {
    event: 'call', tool: 'ssh_exec', target: 'web1', command: 'ls', decision: 'allowed', exitCode: 0,
  });
  add('no kind, no tool', {
    event: 'call', target: 'web1', command: 'ls', decision: 'allowed', exitCode: 0,
  });
  add('no event', { target: 'web1', command: 'ls', decision: 'allowed', exitCode: 0 });
  add('no target', { event: 'call', command: 'ls', decision: 'allowed', exitCode: 0 });
  add('no timestamp', { ts: undefined, event: 'call', command: 'ls', decision: 'allowed', exitCode: 0 });
  add('list', { event: 'list' });
  add('unknown event', { event: 'mystery' });
  const events = [
    'target_opening', 'target_up', 'target_skipped', 'target_warn', 'target_review', 'target_down', 'target_recovered',
    'session_start', 'session_closing', 'session_end',
  ];
  for (const event of events) {
    for (const kind of ['ssh', 'kube', 'kubernetes', 'loc', 'local', undefined, 'bogus']) {
      add(`${event} ${kind ?? 'no kind'}`, {
        event, kind, target: 'web1', message: `message for ${event}`,
      });
    }
  }
  add('target_reconnect', {
    event: 'target_reconnect', kind: 'ssh', target: 'web1', message: 'the owner asked to connect this target again',
  });
  add('lifecycle without a message', { event: 'target_up', kind: 'ssh', target: 'web1' });
  add('lifecycle with an unprintable message', {
    event: 'target_down', kind: 'kube', target: 'lab', message: 'a\u001bb',
  });
  for (const [label, entry] of ruleEntries()) add(label, entry);
  return rows;
}

// The version id of the rules of the call lines that have ruleAt (lines of 0.20 and later: no rule text).
export const RULES_VERSION = '2e6b9305782fadf2';

// Call lines of 0.20 and later: the place of the rule (ruleAt) and the version of the rules (rulesVersion) instead of the
// text of the rule. The lines before them, with rule, stay as 0.19.1 wrote them, and read as they did.
export function ruleEntries() {
  const call = {
    event: 'call', tool: 'ssh_exec', kind: 'ssh', target: 'web1', command: 'ls -la', rulesVersion: RULES_VERSION,
  };
  const ran = {
    decision: 'allowed', exitCode: 0, durationMs: 120, stdoutBytes: 5, stderrBytes: 0,
  };
  return [
    ['ruleAt allow', { ts: TS, ...call, ruleAt: 'allow[1]', ...ran }],
    ['ruleAt allow, call_start', {
      ts: TS, ...call, event: 'call_start', ruleAt: 'allow[1]', callId: 'a'.repeat(16), decision: 'allowed',
    }],
    ['ruleAt any', { ts: TS, ...call, ruleAt: 'any', ...ran }],
    ['ruleAt review', {
      ts: TS, ...call, ruleAt: 'review', ...ran, review: { certainty: 'sure', reason: 'only reads' },
    }],
    ['ruleAt of another version', { ts: TS, ...call, rulesVersion: '0000000000000000', ruleAt: 'allow[0]', ...ran }],
    ['ruleAt unprintable', { ts: TS, ...call, ruleAt: 'allow[\u0007]', ...ran }],
    ['ruleAt block, refused', {
      ts: TS, ...call, command: 'rm -rf /', ruleAt: 'block[0]', decision: 'refused', reason: 'blocked for this target by the rule block[0]: rm *', short: 'blocked',
    }],
  ];
}


// The three events of a port forward: a port that ksproxy portforward opened and closed, and one connection of a port of
// the owner, which has no line at all (logFields gives null for it).
export function portEntries() {
  return [
    ['port open', { ts: TS, event: 'portforward_open', port: 'grafana-ui', pid: 4242 }],
    ['port close', { ts: TS, event: 'portforward_close', port: 'grafana-ui', pid: 4242 }],
    ['port connection', {
      ts: TS, event: 'forward_connection', kind: 'fwd', target: 'grafana-ui', stdoutBytes: 10, stderrBytes: 0,
    }],
  ];
}
