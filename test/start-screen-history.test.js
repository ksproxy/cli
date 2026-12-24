import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { auditLogPath, logDir, withProject } from '../src/paths.js';
import { makeScreen } from '../src/start-screen/index.js';
import { KEPT_ROWS } from '../src/start-screen/state.js';
import { fakeProcess } from './start-helpers.js';
import { tempDir } from './temp.js';

// The key h of the screen of start --interactive: the rows of the log file from before this start, above the rows of
// this run.

const REVERSE = '\u001b[7m';
const RESET = '\u001b[0m';
// Local times, so that the date and the time that a row shows are the same in every time zone.
const at = (day, h, m, s) => new Date(2026, 11, day, h, m, s).toISOString();
const START = new Date(2026, 11, 24, 9, 0, 0).getTime();

function fakeClock() {
  const timers = [];
  return {
    now: () => START,
    setTimeout: (fn) => { timers.push(fn); return fn; },
    clearTimeout: (timer) => { const i = timers.indexOf(timer); if (i !== -1) timers.splice(i, 1); },
    flush() { while (timers.length > 0) timers.shift()(); },
  };
}

function fakeTerm(columns, rows) {
  return {
    size: { columns, rows },
    lines: [],
    handlers: null,
    open(handlers) { this.handlers = handlers; },
    draw(lines) { this.lines = lines; },
    page() {},
    back() {},
    close() {},
  };
}

const call = (ts, extra = {}) => ({
  ts, event: 'call', kind: 'ssh', target: 'web1', decision: 'allowed', command: 'uptime', exitCode: 0, durationMs: 1200, ...extra,
});

function world({
  columns = 110, rows = 14, several = false, verbose = false, env: extra = { NO_COLOR: '1' }, projects = [null],
} = {}) {
  const env = { KSPROXY_STATE_DIR: tempDir('ksp-history-'), ...extra };
  const clock = fakeClock();
  const term = fakeTerm(columns, rows);
  const proc = fakeProcess();
  const screen = makeScreen({
    process: proc, env, label: 'default', several, verbose, term, clock, makeTerminal: () => null,
  });
  screen.targets([{
    project: null, target: 'web1', kind: 'ssh', description: '',
  }]);
  for (const project of projects) {
    screen.register({ project, ruleText: () => null });
  }
  const api = {
    env,
    screen,
    term,
    clock,
    // Writes entries to the log file of a project.
    log(entries, project = null, name) {
      const dir = logDir(withProject(env, project));
      fs.mkdirSync(dir, { recursive: true });
      const file = name === undefined ? auditLogPath(withProject(env, project)) : path.join(dir, name);
      fs.appendFileSync(file, entries.map((e) => `${typeof e === 'string' ? e : JSON.stringify(e)}\n`).join(''));
    },
    open() { screen.open(); clock.flush(); },
    key(...keys) {
      for (const key of keys) term.handlers.onKey(key);
      clock.flush();
    },
    // A row of this run, as start gives it.
    row(id, text, entry = call(at(24, 9, 15, id), { callId: `${String(id).padStart(8, '0')}00000000` })) {
      screen.rows.record({
        id, entry, project: null, stream: 'stdout',
      });
      screen.rows.text('stdout', `${text}\n`, true);
      clock.flush();
    },
    lines: () => term.lines,
    plain: () => term.lines.map((line) => line.split(REVERSE).join('').split(RESET).join('')),
    // The rows of the log, between the rule above it and the divider below it, without the empty ones at the end.
    logRows() {
      const lines = api.plain();
      const from = lines.findIndex((line) => /^─+$/.test(line)) + 1;
      const out = lines.slice(from, -2);
      while (out.length > 0 && out.at(-1) === '') out.pop();
      return out;
    },
    selected: () => api.plain().find((line) => line.startsWith('>')),
    bottom: () => api.plain().at(-1),
    divider: () => api.plain().at(-2),
  };
  return api;
}

const MARK = (columns) => ` ── earlier runs above · this run below ${'─'.repeat(columns)}`.slice(0, columns);
const OLD = [
  call(at(22, 18, 40, 12), { callId: 'a1b2c3d400000000' }),
  call(at(22, 18, 41, 3), {
    kind: 'postgres', target: 'db1', decision: 'refused', short: 'not on allowlist', query: 'drop table t', callId: '9f8e7d6c00000000',
  }),
];
const OLD_ROWS = [
  '  a1b2c3d4  2026-12-22 18:40:12  ssh   web1        ok          1.2s  uptime',
  '  9f8e7d6c  2026-12-22 18:41:03  pg    db1         DENIED            drop table t  [not on allowlist]',
];

function two(options) {
  const w = world(options);
  w.log(OLD);
  w.open();
  w.row(1, '00000001  09:15:01  ssh   web1    ok          0.8s  df -h');
  return w;
}
const RUN_ROW = '  00000001  09:15:01  ssh   web1    ok          0.8s  df -h';

test('h puts the earlier rows of the log file above the rows of this run, and selects the marker line between them', () => {
  const w = two();
  assert.deepEqual(w.logRows(), [`>${RUN_ROW.slice(1)}`]);
  w.key('h');
  assert.deepEqual(w.logRows(), [...OLD_ROWS, `>${MARK(110).slice(1)}`, RUN_ROW]);
  assert.ok(w.divider().endsWith(' paused, 0 new lines'));
});

test('h again takes the earlier rows away, and the screen is as before', () => {
  const w = two();
  const before = w.lines();
  w.key('h', 'h');
  assert.deepEqual(w.lines(), before);
});

test('h again from an earlier row gives back the paused row that was selected before', () => {
  const w = two();
  w.row(2, '00000002  09:16:01  ssh   web1    ok          0.8s  ls');
  w.key('up');
  const before = w.lines();
  w.key('h', 'up', 'h');
  assert.deepEqual(w.lines(), before);
});

test('h again from a row of this run keeps that row', () => {
  const w = two();
  w.row(2, '00000002  09:16:01  ssh   web1    ok          0.8s  ls');
  w.key('h', 'down', 'h');
  assert.ok(w.selected().includes('09:15:01'));
});

test('only entries written before this start began are earlier rows', () => {
  const w = world();
  w.log([...OLD, call(at(24, 9, 0, 0), { command: 'this run' }), call(at(24, 9, 5, 0), { command: 'this run' }), call('no date', { command: 'no date' })]);
  w.open();
  w.key('h');
  assert.deepEqual(w.logRows(), [...OLD_ROWS, `>${MARK(110).slice(1)}`]);
});

test('the walk up from the marker: up and PgUp, Home, and End follows the newest row again', () => {
  const w = two();
  w.key('h', 'up');
  assert.ok(w.selected().includes('9f8e7d6c'));
  w.key('pageup');
  assert.ok(w.selected().includes('a1b2c3d4'));
  w.key('end');
  assert.ok(w.selected().includes('09:15:01'));
  assert.ok(w.divider().endsWith(' following'));
  w.key('home');
  assert.ok(w.selected().includes('a1b2c3d4'));
});

test('the marker is in the middle of the window, earlier rows above it and this run below', () => {
  const w = world({ rows: 12 });
  w.log(Array.from({ length: 20 }, (_, i) => call(at(22, 10, 0, i), { command: `old ${i}` })));
  w.open();
  for (let i = 1; i <= 20; i += 1) w.row(i, `${String(i).padStart(8, '0')}  09:15:0${i % 10}  ssh   web1    ok  run ${i}`);
  w.key('h');
  const rows = w.logRows();
  const mark = rows.findIndex((line) => line.startsWith('>──'));
  assert.ok(mark >= 2 && rows.length - mark > 2, rows.join('\n'));
  assert.ok(rows[mark - 1].includes('old 19'));
  assert.ok(rows[mark + 1].includes('run 1'));
});

test('while the history shows, new rows arrive below and f follows', () => {
  const w = two();
  w.key('h');
  w.row(2, '00000002  09:16:01  ssh   web1    ok          0.8s  ls');
  assert.ok(w.divider().endsWith(' paused, 1 new line'));
  assert.ok(w.logRows().at(-1).includes('ls'));
  w.key('f');
  assert.ok(w.selected().includes('ls'));
  w.row(3, '00000003  09:16:02  ssh   web1    ok          0.8s  id');
  assert.ok(w.selected().includes('id'));
  assert.ok(w.logRows()[0].includes('a1b2c3d4'));
});

test('h again keeps following when the user went back to following with the history shown', () => {
  const w = two();
  w.row(2, '00000002  09:16:01  ssh   web1    ok          0.8s  ls');
  w.key('up', 'h', 'f', 'h');
  assert.ok(w.selected().includes('ls'));
  assert.ok(w.divider().endsWith(' following'));
});

test('the last 500 earlier rows, from the current file and the older ones', () => {
  const w = world();
  const many = (day, from, count) => Array.from({ length: count }, (_, i) => call(at(day, 10, 0, 0), { command: `n${from + i}` }));
  w.log(many(20, 0, 10), null, 'audit-20261220-100000.log');
  w.log(many(21, 10, 300), null, 'audit-20261221-100000.log');
  w.log(many(22, 310, 300));
  w.open();
  w.key('h', 'home');
  assert.ok(w.selected().includes('n110'), w.selected());
  assert.ok(w.screen.state.visible().filter((row) => !row.marker).length === 500);
});

test('the 500 earlier rows drop no row of this run', () => {
  const w = two();
  for (let i = 2; i <= KEPT_ROWS; i += 1) w.screen.state.addRow({ id: i, text: `  run ${i}` });
  w.key('h');
  w.screen.state.addRow({ id: KEPT_ROWS + 1, text: '  one more' });
  assert.equal(w.screen.state.s.rows.length, KEPT_ROWS);
  assert.equal(w.screen.state.visible().length, KEPT_ROWS + 1 + OLD.length);
});

test('v opens the box of an earlier row with what the log file holds, the date in its title', () => {
  const w = two({ rows: 16 });
  w.key('h', 'up', 'v');
  const text = w.plain().join('\n');
  assert.ok(text.includes('9f8e7d6c  2026-12-22 18:41:03  pg  db1'), text);
  assert.ok(text.includes('status: DENIED'));
  assert.ok(text.includes('command: drop table t'));
  w.key('esc');
  assert.equal(w.screen.state.s.mode, null);
});

test('v on the marker line opens nothing', () => {
  const w = two();
  w.key('h', 'v');
  assert.equal(w.screen.state.s.mode, null);
});

test('a search looks through the earlier rows too and does not count or mark the marker line', () => {
  const w = two();
  w.key('h', '/', 'r', 'u', 'n', 'enter');
  assert.deepEqual(w.logRows(), [`>${MARK(110).slice(1)}`]);
  assert.ok(w.divider().endsWith(' search "run": 0 of 3 lines'));
  w.key('esc', '/', 'u', 'p', 'enter');
  assert.deepEqual(w.logRows().map((line) => line.slice(1)), [OLD_ROWS[0].slice(1), MARK(110).slice(1)]);
  assert.ok(w.divider().endsWith(' search "up": 1 of 3 lines'));
});

test('g goes to the id of an earlier row', () => {
  const w = two();
  w.key('h', 'g', 'a', '1', 'enter');
  assert.ok(w.selected().includes('a1b2c3d4'));
});

test('h from the table does the same, and the focus moves to the log', () => {
  const w = two();
  w.key('tab', 'h');
  assert.equal(w.screen.state.s.focus, 'log');
  assert.ok(w.selected().startsWith('>──'));
});

test('a box, a search input and a question take h first', () => {
  const w = two();
  w.key('v', 'h');
  assert.equal(w.screen.state.s.history, null);
  w.key('esc', '/', 'h');
  assert.equal(w.screen.state.s.search.text, 'h');
  assert.equal(w.screen.state.s.history, null);
});

for (const [name, make] of [
  ['no log file', () => {}],
  ['an empty log file', (w) => w.log([])],
  ['a log file that cannot be read', (w) => fs.mkdirSync(auditLogPath(w.env), { recursive: true })],
  ['a log file with no earlier line', (w) => w.log(['not json', call(at(24, 9, 5, 0))])],
]) {
  test(`h with ${name}: a note in the bottom line, and nothing else changes`, () => {
    const w = world();
    make(w);
    w.open();
    w.row(1, '00000001  09:15:01  ssh   web1    ok          0.8s  df -h');
    const before = w.lines().slice(0, -1);
    w.key('h');
    assert.equal(w.bottom(), ' no earlier rows in the log');
    assert.deepEqual(w.lines().slice(0, -1), before);
    w.key('down');
    assert.ok(w.bottom().includes('h history'));
  });
}

test('several projects: the rows of each, merged by time, named PROJECT/TARGET', () => {
  const w = world({ several: true, projects: [null, 'shop'], columns: 120 });
  w.log([call(at(22, 10, 0, 0), { command: 'a' }), call(at(22, 12, 0, 0), { command: 'c' })]);
  w.log([call(at(22, 11, 0, 0), { command: 'b' })], 'shop');
  w.log([call(at(22, 9, 0, 0), { command: 'not run here' })], 'other');
  w.open();
  w.key('h');
  const rows = w.logRows().slice(0, -1).map((line) => line.trim().replace(/ +/g, ' '));
  assert.deepEqual(rows, [
    '2026-12-22 10:00:00 ssh default/web1 ok 1.2s a',
    '2026-12-22 11:00:00 ssh shop/web1 ok 1.2s b',
    '2026-12-22 12:00:00 ssh default/web1 ok 1.2s c',
  ]);
});

test('an earlier row is written as start writes it: a bare DOWN without -v, the reason and the rule with -v', () => {
  const down = {
    ts: at(22, 10, 0, 0), event: 'target_down', kind: 'ssh', target: 'web1', message: 'connection lost',
  };
  const ruled = call(at(22, 10, 0, 1), { ruleAt: 'allow[0]' });
  const plain = world();
  plain.log([down, ruled]);
  plain.open();
  plain.key('h');
  assert.ok(plain.logRows()[0].endsWith('web1        DOWN'), plain.logRows()[0]);
  assert.ok(plain.logRows()[1].endsWith('uptime'));
  const verbose = world({ verbose: true });
  verbose.log([down, ruled]);
  verbose.open();
  verbose.key('h');
  assert.ok(verbose.logRows()[0].endsWith('connection lost'));
  assert.ok(verbose.logRows()[1].endsWith('(rule: allow[0])'));
});

test('an earlier row has its status in colour, as a row of this run', () => {
  const w = world({ env: {} });
  w.log(OLD);
  w.open();
  w.key('h');
  assert.ok(w.lines().some((line) => line.includes('\u001b[32mok\u001b[0m')));
  assert.ok(w.lines().some((line) => line.includes('\u001b[31mDENIED\u001b[0m')));
});

test('an earlier OPENING row never says where the target leads: not in the row, not in its box, not to a search', () => {
  const w = world({ verbose: true });
  w.log([{
    ts: at(22, 10, 0, 0), event: 'target_opening', kind: 'ssh', target: 'web1', message: 'deploy@192.0.2.7:22',
  }]);
  w.open();
  w.key('h', 'up');
  assert.ok(w.selected().endsWith('web1        OPENING'), w.selected());
  w.key('v');
  assert.ok(!w.plain().join('\n').includes('192.0.2.7'), w.plain().join('\n'));
  w.key('esc', '/', '1', '9', '2', 'enter');
  assert.ok(w.divider().endsWith(' search "192": 0 of 1 lines'));
});
