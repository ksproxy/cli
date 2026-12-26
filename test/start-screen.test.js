import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { appendAudit } from '../src/log/audit.js';
import { makeScreen } from '../src/start/screen/index.js';
import {
  cleanupAll, fakeProcess, launch, makeWorld, stopWith, waitFor,
} from './start-helpers.js';

after(cleanupAll);

function fakeTerm(columns = 80, rows = 14) {
  return {
    size: { columns, rows },
    lines: [],
    handlers: null,
    state: 'new',
    open(handlers) { this.handlers = handlers; this.state = 'full'; },
    draw(lines) { this.lines = lines; },
    close() { this.state = 'closed'; },
    key(...keys) { for (const key of keys) this.handlers.onKey(key); },
  };
}
const tick = () => new Promise((resolve) => { setTimeout(resolve, 30); });

test('smoke: the screen', async () => {
  const world = await makeWorld();
  const proc = fakeProcess();
  const term = fakeTerm();
  const screen = makeScreen({ process: proc, env: world.env, label: 'default', term, makeTerminal: () => null });
  const run = launch(world, { all: true }, { process: proc, limits: { followMs: 20 }, screen, rows: screen.rows, terminal: screen.terminal });
  await waitFor(() => screen.isOpen, 10000, 'open');
  appendAudit(world.auditLog, { ts: new Date().toISOString(), kind: 'ssh', target: 'web1', decision: 'allowed', callId: 'aaaaaaaaaaaaaaaa', command: 'uptime', event: 'call_start' });
  await waitFor(() => screen.state.s.rows.length >= 1, 5000, 'rows');
  await tick(); await tick();
  console.log(term.lines.join('\n'));
  term.key('tab', 'v');
  await tick(); await tick();
  console.log(term.lines.join('\n'));
  proc.emit('SIGINT');
  await run.done;
});
