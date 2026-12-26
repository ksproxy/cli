import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { bare } from '../src/log/log-read.js';
import { auditLogPath, logDir, withProject } from '../src/inventory/paths.js';
import { makeScreen } from '../src/start/screen/index.js';
import { KEPT_ROWS } from '../src/start/screen/state.js';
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
      const from = lines.findIndex((line) => /^( \d+ up · \d+ down )?─+$/.test(line)) + 1;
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

test('/# goes to the id of an earlier row', () => {
  const w = two();
  w.key('h', '/', '#', 'a', '1', 'enter');
  assert.ok(w.selected().includes('a1b2c3d4'));
});

test('/# passes the marker line by: an id that no row has leaves the selection on it', () => {
  const w = two();
  w.key('h', '/', '#', 'f', 'f', 'enter');
  assert.equal(w.bottom(), ' no row with an id that starts with ff');
  assert.ok(w.selected().startsWith('>──'));
});

test('h does nothing while the box of a is open', () => {
  const w = two();
  w.key('a', 'h');
  assert.equal(w.screen.state.s.history, null);
  assert.ok(w.lines().join('\n').includes('Connect an agent'));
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
    assert.ok(w.bottom().includes('? more'));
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

test('an earlier row is written as start writes it: the rule of a call with -v, with its text', () => {
  const ruled = call(at(22, 10, 0, 1), { ruleAt: 'allow[0]' });
  const plain = world();
  plain.log([ruled]);
  plain.open();
  plain.key('h');
  assert.ok(plain.logRows()[0].endsWith('uptime'));
  const verbose = world({ verbose: true });
  verbose.screen.register({ project: null, ruleText: () => 'uptime *' });
  verbose.log([ruled]);
  verbose.open();
  verbose.key('h', 'up');
  assert.ok(verbose.selected().endsWith('(rule: allow[0] uptime *)'), verbose.selected());
  verbose.key('v');
  assert.ok(verbose.plain().join('\n').includes('rule: allow[0] uptime *'));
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

// What a log line of a target or of CLOSING can hold: texts of ksproxy, of ssh and of a server, which can name a host.
const HOST = 'bastion1.example.com';
const NAMING = [
  ['target_skipped', `the route failed: the shared connection to deploy@${HOST} does not answer`],
  ['target_down', `the shared connection to ${HOST} does not answer: if it stays down, run ksproxy reconnect db1 or ksproxy start again`],
  ['target_warn', `tls: anyone on the way to ${HOST} can read them`],
  ['target_review', `reviewer on ${HOST}`],
  ['target_recovered', `${HOST} answers again`],
  ['target_up', `UP through ${HOST}`],
  ['target_reconnect', `connecting to ${HOST}`],
  ['doctor_fail', `ssh: connect to host ${HOST} port 22: Connection refused`],
  ['session_closing', `error: listen EADDRINUSE ${HOST}:5432`],
];

for (const verbose of [false, true]) {
  test(`an earlier row of a target or of CLOSING has no text, so it names no host: row, box and search${verbose ? ', with -v' : ''}`, () => {
    for (const [event, message] of NAMING) {
      const w = world({ verbose, columns: 200 });
      w.log([{
        ts: at(22, 10, 0, 0), event, kind: 'pg', target: 'db1', message,
      }]);
      w.open();
      w.key('h', 'up');
      assert.ok(w.selected().includes('2026-12-22 10:00:00'), event);
      assert.ok(!w.plain().join('\n').includes('example.com'), `${event}: ${w.selected()}`);
      w.key('v');
      assert.ok(!w.plain().join('\n').includes('example.com'), `${event}: the box`);
      w.key('esc', '/', ...'example', 'enter');
      assert.ok(w.divider().endsWith(' search "example": 0 of 1 lines'), `${event}: ${w.divider()}`);
    }
  });
}

test('an earlier row keeps the text of READY, CLOSED and EXPOSED, and the description and count of an UP row', () => {
  const w = world({ verbose: true, columns: 200 });
  const entry = (event, message, more = {}) => ({
    ts: at(22, 10, 0, 0), event, kind: 'mcp', target: 'docs', message, ...more,
  });
  w.log([entry('session_start', '2 targets, pid 7'), entry('session_end', '1 calls: 1 ok'), entry('session_exposed', '1 target on 192.0.2.1:8080'), entry('session_unexposed', 'no longer exposed on 192.0.2.1:8080'), entry('target_up', undefined, { description: 'Docs', count: '1 of 2 tools' })]);
  w.open();
  w.key('h');
  const rows = w.logRows().join('\n');
  for (const text of ['2 targets, pid 7', '1 calls: 1 ok', '1 target on 192.0.2.1:8080', 'no longer exposed on 192.0.2.1:8080']) assert.ok(rows.includes(text), rows);
  assert.ok(w.logRows().some((line) => /UP +Docs, 1 of 2 tools$/.test(line)), rows);
  // Without -v the row ends after UP, and the box says the rest.
  const plain = world();
  plain.log([entry('target_up', undefined, { description: 'Docs', count: '1 of 2 tools' })]);
  plain.open();
  plain.key('h', 'up');
  assert.ok(plain.selected().endsWith('UP'), plain.selected());
  plain.key('v');
  assert.ok(plain.plain().join('\n').includes('reason: Docs, 1 of 2 tools'), plain.plain().join('\n'));
});

test('a call that names a server in its reason is shown without the name', () => {
  const w = world({ columns: 200 });
  w.log([call(at(22, 10, 0, 0), { decision: 'refused', reason: `the shared connection to ${HOST} does not answer` })]);
  w.open();
  w.key('h', 'up', 'v');
  assert.ok(!w.plain().join('\n').includes(HOST), w.plain().join('\n'));
  assert.ok(w.plain().join('\n').includes('reason: the shared connection of its tunnel does not answer'));
});

test('bare: a server that a line of the log names is left out of its message and its reason', () => {
  const cases = [
    [`the shared connection to ${HOST} is gone: the target stays down until ksproxy start is run again`, 'the shared connection of its tunnel is gone: the target stays down until ksproxy start is run again'],
    [`the shared connection to ${HOST} does not answer: run ksproxy start again if it stays down`, 'the shared connection of its tunnel does not answer: run ksproxy start again if it stays down'],
    [`the route failed: the shared connection to deploy@${HOST} does not answer`, 'the route failed: the shared connection of its tunnel does not answer'],
    [`the first server ${HOST} failed: no answer`, 'its first server failed: no answer'],
    [`the shared connections to ${HOST} and web1 would use the same socket; write one of them in another form`, 'the shared connections of two tunnels would use the same socket; write one of them in another form'],
    [`url: plain http: anyone on the way to ${HOST} can read them; use https`, 'url: plain http: anyone on the way to the server can read them; use https'],
    [`the browser login: anyone on the way to ${HOST} and web1.example.com can read them`, 'the browser login: anyone on the way to the server can read them'],
    [`the certificate was checked against the CA in "caFile" and the host name ${HOST}; check it`, 'the certificate was checked against the CA in "caFile" and the host name of the server; check it'],
    ['the host name was not found', 'the host name was not found'],
  ];
  for (const [message, shown] of cases) {
    assert.deepEqual(bare({ event: 'target_down', message, reason: message }), { event: 'target_down', message: shown, reason: shown });
  }
  const odd = { event: 'call', reason: { toString: 1 } };
  assert.deepEqual(bare(odd), odd);
});

for (const [name, extra] of [
  ['rule', { rule: { toString: 1 } }],
  ['reason', { decision: 'refused', short: 'no', reason: { toString: 1 } }],
  ['exit code', { timedOut: true, exitCode: { toString: 1 } }],
  ['time', { ts: { toString: 1 } }],
]) {
  test(`an earlier row whose ${name} has a wrong type is left out: never an exception`, () => {
    for (const verbose of [false, true]) {
      const w = world({ verbose });
      w.log([call(at(22, 9, 0, 0), { command: 'good' }), call(at(22, 10, 0, 0), { command: 'odd', ...extra })]);
      w.open();
      w.key('h', 'up', 'v');
      const text = w.plain().join('\n');
      assert.ok(text.includes('command: good'), text);
      assert.ok(!text.includes('odd'));
    }
  });
}

// A log longer than the window: 300 earlier rows and 200 of this run, in a window of 20 rows of the log.
function long() {
  const w = world({ rows: 27 });
  w.log(Array.from({ length: 300 }, (_, i) => call(at(22, 10, 0, i), { command: `old ${i}` })));
  w.open();
  for (let i = 1; i <= 200; i += 1) w.row(i, `${String(i).padStart(8, '0')}  09:15:00  ssh   web1    ok  run ${i}`);
  return w;
}
const times = (key, n) => Array.from({ length: n }, () => key);

test('h twice gives the same screen in a log longer than the window', () => {
  for (const between of [[], ['pageup'], times('up', 25)]) {
    const w = long();
    w.key(...times('up', 30));
    w.key(...times('down', 5));
    const before = w.lines();
    w.key('h');
    w.key(...between);
    w.key('h');
    assert.deepEqual(w.lines(), before, between.join(' '));
  }
});

test('h again with a row of this run selected keeps the window on it, also with a search', () => {
  for (const search of [[], ['/', ...'run', 'enter'], ['/', ...'o', 'enter']]) {
    const w = long();
    w.key(...search);
    w.key('h');
    w.key(...times('down', 60));
    w.key(...times('up', 8));
    const selected = w.selected();
    const row = w.plain().indexOf(selected);
    w.key('h');
    assert.equal(w.selected(), selected, search.join(''));
    assert.equal(w.plain().indexOf(selected), row, search.join(''));
  }
});

test('h twice with no draw between gives the same screen', () => {
  const w = long();
  w.key(...times('up', 30));
  w.key(...times('down', 5));
  const before = w.lines();
  w.term.handlers.onKey('h');
  w.key('h');
  assert.deepEqual(w.lines(), before);
});

test('after h the window moves only as the selection needs', () => {
  const w = long();
  w.key('h');
  const mark = () => w.plain().findIndex((line) => line.includes('earlier runs above'));
  const line = mark();
  w.key('up', 'up');
  assert.equal(mark(), line);
});

test('h back to following counts no old new lines at the next pause', () => {
  const w = two();
  w.key('h');
  w.row(2, '00000002  09:16:01  ssh   web1    ok          0.8s  ls');
  assert.ok(w.divider().endsWith(' paused, 1 new line'));
  w.key('h', 'up');
  assert.ok(w.divider().endsWith(' paused, 0 new lines'), w.divider());
});

test('the last 500 earlier rows of all projects together', () => {
  const w = world({ several: true, projects: [null, 'shop'] });
  const many = (hour, name) => Array.from({ length: 300 }, (_, i) => call(at(22, hour, 0, i), { command: `${name}${i}` }));
  w.log(many(10, 'a'));
  w.log(many(11, 'b'), 'shop');
  w.open();
  w.key('h', 'home');
  assert.equal(w.screen.state.visible().filter((row) => !row.marker).length, 500);
  assert.ok(w.selected().endsWith('a100'), w.selected());
});

test('only 500 rows that show are made: an end entry and its start are one row, a line that shows nothing is none', () => {
  const w = world();
  const id = (i) => String(i).padStart(16, '0');
  const pair = (i) => [call(at(22, 10, 0, i), { event: 'call_start', callId: id(i), command: `n${i}` }), call(at(22, 10, 0, i), { callId: id(i), command: `n${i}` })];
  w.log(Array.from({ length: 510 }, (_, i) => [...pair(i), { ts: at(22, 10, 0, i), event: 'no such event' }]).flat());
  w.open();
  w.key('h', 'home');
  assert.ok(w.selected().endsWith('n10'), w.selected());
});

test('search and the box see a command past the width of a plain line', () => {
  const w = world();
  w.log([call(at(22, 10, 0, 0), { command: `echo ${'x'.repeat(400)} tailword` })]);
  w.open();
  w.key('h', '/', ...'tailword', 'enter');
  assert.ok(w.divider().endsWith(' search "tailword": 1 of 1 lines'), w.divider());
  w.key('up', 'v');
  assert.ok(w.plain().join('\n').includes('tailword'));
});

test('a port that ksproxy portforward opened or closed is no earlier row, as it is no row of this run', () => {
  const w = world();
  w.log([...OLD, { ts: at(22, 19, 0, 0), event: 'portforward_open', port: 'billing', pid: 7 }, { ts: at(22, 19, 0, 1), event: 'portforward_close', port: 'billing', pid: 7 }]);
  w.open();
  w.key('h');
  assert.deepEqual(w.logRows(), [...OLD_ROWS, `>${MARK(110).slice(1)}`]);
});

test('bare: a server that a cut text names is left out too', () => {
  const cut = (text) => `${text}…`;
  const cases = [
    [cut(`url: plain http: anyone on the way to ${HOST.slice(0, 7)}`), 'url: plain http: anyone on the way to the server…'],
    [cut(`url: plain http: anyone on the way to ${HOST} can rea`), 'url: plain http: anyone on the way to the server can rea…'],
    [cut(`and the host name ${HOST.slice(0, 12)}`), 'and the host name of the server…'],
    [cut(`the shared connection to ${HOST.slice(0, 7)}`), 'the shared connection of its tunnel…'],
    [cut(`the route failed: the shared connection to ${HOST} does not an`), 'the route failed: the shared connection of its tunnel does not an…'],
    [cut(`the first server ${HOST.slice(0, 7)}`), 'its first server…'],
    [cut(`the shared connections to ${HOST} and web`), 'the shared connections of two tunnels…'],
    ['anyone on the way to the login server can read them', 'anyone on the way to the login server can read them'],
    ['anyone on the way to the server can read them', 'anyone on the way to the server can read them'],
  ];
  for (const [message, shown] of cases) assert.equal(bare({ event: 'target_warn', message }).message, shown, message);
});

test('bare: a long line of repeats takes no long time', () => {
  for (const words of ['anyone on the way to ', 'the host name ', 'the shared connection to ', 'the shared connections to ', 'the first server ']) {
    const message = words.repeat(Math.ceil((400 * 1024) / words.length));
    const from = performance.now();
    bare({ event: 'target_warn', message });
    assert.ok(performance.now() - from < 500, words);
  }
});
