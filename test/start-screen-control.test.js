import test from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { makeScreen, secretVarOf } from '../src/start/screen/index.js';
import { idOf } from '../src/log/log-format.js';
import { placesIn } from '../src/start/screen/view.js';
import { fakeProcess } from './start-helpers.js';

// The controller of the screen of start --interactive, driven through the rows that start gives it (rows.record and
// rows.text), with a fake terminal driver and a clock that only moves when the test says.

const selectedLine = (world) => world.lines().map((line) => line.replace(/\u001b\[[0-9;]*m/g, '')).find((line) => line.startsWith('>'));
const PAD = (id) => String(id).padStart(5);
const NOW = '2026-11-20T14:20:10.000Z';
const REVERSE = '\u001b[7m';

function fakeClock() {
  const timers = [];
  let time = 0;
  return {
    now: () => time,
    pass(ms) { time += ms; },
    setTimeout: (fn) => { timers.push(fn); return fn; },
    clearTimeout: (timer) => { const at = timers.indexOf(timer); if (at !== -1) timers.splice(at, 1); },
    flush() { while (timers.length > 0) timers.shift()(); },
  };
}

function fakeTerm(columns, rows) {
  return {
    size: { columns, rows },
    lines: [],
    handlers: null,
    state: 'new',
    open(handlers) {
      if (this.failOpen) throw new Error('no terminal');
      this.handlers = handlers;
      this.state = 'full';
    },
    draw(lines) { this.lines = lines; },
    close() { this.state = 'closed'; },
  };
}

// A real terminal stand-in for the questions before the screen opens.
function fakeReal() {
  const log = [];
  return {
    log,
    canAsk: true,
    exclusive(fn, options) { log.push(['exclusive', options]); return fn(); },
    ask(prompt) { log.push(['ask', prompt]); return Promise.resolve({ value: 'before' }); },
    ctrlCCancels(fn) { log.push(['ctrlCCancels']); return fn(); },
    stop() { log.push(['stop']); },
    stopped: false,
    note(text) { log.push(['note', text]); },
  };
}

function fixture({
  columns = 80, rows = 16, targets = [], real = fakeReal(), env = { NO_COLOR: '1' },
} = {}) {
  const proc = fakeProcess();
  proc.stdout.isTTY = true;
  proc.stderr.isTTY = true;
  const clock = fakeClock();
  const term = fakeTerm(columns, rows);
  const screen = makeScreen({
    process: proc, env, label: 'default', term, clock, makeTerminal: () => real,
  });
  screen.targets(targets);
  const api = {
    proc,
    clock,
    term,
    screen,
    real,
    sent: [],
    stored: [],
    open() {
      screen.open();
      clock.flush();
    },
    key(...keys) {
      for (const key of keys) term.handlers.onKey(key);
      clock.flush();
    },
    // A row as show of start.js gives it: its entry first, then its text.
    row(id, entry, text, project = null) {
      screen.rows.record({
        id, entry, project, stream: 'stdout',
      });
      screen.rows.text('stdout', `${idOf(entry).padEnd(8)}  ${text}\n`, true);
      clock.flush();
    },
    lines: () => term.lines,
    text: () => term.lines.join('\n'),
    register(over = {}) {
      screen.register({
        project: null,
        reconnect: (name, send) => {
          api.sent.push(name);
          send({ line: `ssh ${name} UP` });
          send({ error: 'WARN slow' });
          send({ wait: true });
          send({ login: 'x' });
          return Promise.resolve();
        },
        item: () => null,
        vault: { write: (type, name, value) => { api.stored.push([type, name, value]); return Promise.resolve({}); } },
        ruleText: () => null,
        ...over,
      });
    },
  };
  return api;
}

const TARGETS = [
  {
    project: null, target: 'web1', kind: 'ssh', description: 'web servers',
  },
  {
    project: null, target: 'db1', kind: 'pg', description: 'orders database',
  },
];
const up = (target, kind, count) => ({
  ts: NOW, event: 'target_up', kind, target, count,
});
const call = (extra = {}) => ({
  ts: NOW, event: 'call', kind: 'ssh', target: 'web1', decision: 'allowed', command: 'uptime', exitCode: 0, durationMs: 400, ...extra,
});

function ready(world) {
  world.screen.rows.record({ entry: up('web1', 'ssh', '2 rules'), project: null });
  world.screen.rows.record({ entry: up('db1', 'pg', '1 rule'), project: null });
  world.open();
}

test('the main screen: header, table, divider, log rows with the newest selected, the divider text and the keys', () => {
  const world = fixture({ targets: TARGETS });
  ready(world);
  world.row(1, call({ callId: '3f9a1c0b00000001' }), '14:19:58  ssh   web1    ok          0.4s  uptime');
  world.row(2, call({ command: 'ls', callId: 'c51b8f3e00000002' }), '14:20:03  ssh   web1    ok          0.1s  ls');
  assert.equal(world.text(), [
    ' ksproxy  default  running  2 targets: 2 up',
    ' KIND    STATUS    NAME  DESCRIPTION      ALLOWED',
    ' \u{100000}  ssh  UP        web1  web servers      2 rules',
    ' \u{100006}  pg   UP        db1   orders database  1 rule',
    ` 2 up · 0 down ${'─'.repeat(65)}`,
    '  3f9a1c0b  14:19:58  ssh   web1    ok          0.4s  uptime',
    `${REVERSE}> c51b8f3e  14:20:03  ssh   web1    ok          0.1s  ls\u001b[0m`,
    '', '', '', '', '', '', '',
    `${'─'.repeat(70)} following`,
    ' ↑↓ select  v view  / search  f follow  tab switch  t hide table  ? more  q quit',
  ].join('\n').replace('ALLOWED', 'ALLOWED'));
});

test('a row longer than the window is cut with an ellipsis, and the screen redraws at the new size', () => {
  const world = fixture({ columns: 40, targets: TARGETS });
  ready(world);
  world.row(1, call(), '14:19:58  ssh   web1    ok          0.4s  a very long command that does not fit the window');
  assert.ok(world.lines().some((line) => line.includes('…') && line.length <= 60));
  world.term.size = { columns: 130, rows: 16 };
  world.term.handlers.onResize({ columns: 130, rows: 16 });
  world.clock.flush();
  assert.ok(world.text().includes('does not fit the window'));
});

test('tab moves the selection between the table and the log, each with its bar', () => {
  const world = fixture({ targets: TARGETS });
  ready(world);
  world.key('tab');
  assert.ok(world.text().includes('↑↓ select  v view  tab switch  t hide table  ? more  q quit'));
  assert.ok(world.lines().some((line) => line.startsWith(`${REVERSE}>\u{100000}  ssh`)));
  world.key('down');
  assert.ok(world.lines().some((line) => line.startsWith(`${REVERSE}>\u{100006}  pg`)));
  world.key('tab');
  assert.ok(world.text().includes('/ search'));
});

test('t hides and shows the table; with it hidden tab does nothing', () => {
  const world = fixture({ targets: TARGETS });
  ready(world);
  world.key('t');
  assert.ok(!world.text().includes('KIND'));
  world.key('tab');
  assert.ok(world.text().includes('/ search'));
  world.key('t');
  assert.ok(world.text().includes('KIND'));
});

// A terminal sends each step of the wheel or the trackpad as an up or a down, and a swipe goes on after the fingers have left.
for (const [name, press] of [['f', 'f'], ['End', 'end']]) {
  test(`${name} during a scroll up: the rest of that scroll moves nothing, the newest row stays selected`, () => {
    const world = fixture({ rows: 14 });
    world.open();
    for (let i = 1; i <= 30; i += 1) world.row(PAD(i), { type: 'message', ts: NOW, message: 'x' }, `${PAD(i)}  line ${i}`);
    const scroll = (steps, every) => {
      for (let i = 0; i < steps; i += 1) {
        world.clock.pass(every);
        world.key('up');
      }
    };
    // Past the top: the selection stays on the first row.
    scroll(60, 16);
    assert.match(selectedLine(world), /line 1$/);
    world.clock.pass(40);
    world.key(press);
    scroll(20, 16);
    // The end of a swipe comes slowly.
    scroll(3, 250);
    assert.match(selectedLine(world), /line 30$/);
    assert.ok(world.text().includes('following'));
    // A new row is still followed.
    world.row(PAD(31), { type: 'message', ts: NOW, message: 'x' }, `${PAD(31)}  line 31`);
    assert.match(selectedLine(world), /line 31$/);
    // After a rest, up is a new move.
    world.clock.pass(300);
    world.key('up');
    assert.match(selectedLine(world), /line 30$/);
    assert.ok(world.text().includes('paused'));
    // And f with no scroll before it holds nothing back.
    world.clock.pass(300);
    world.key(press, 'up');
    assert.match(selectedLine(world), /line 30$/);
  });
}

test('f during a scroll that has not reached the top goes to the newest row too, and f that pauses holds no up back', () => {
  const world = fixture({ rows: 14 });
  world.open();
  for (let i = 1; i <= 30; i += 1) world.row(PAD(i), { type: 'message', ts: NOW, message: 'x' }, `${PAD(i)}  line ${i}`);
  world.key('up', 'up', 'up', 'f', 'up', 'up');
  assert.match(selectedLine(world), /line 30$/);
  assert.ok(world.text().includes('following'));
  // Any other key is done at once, and down goes on from there.
  world.key('home');
  assert.match(selectedLine(world), /line 1$/);
  world.clock.pass(300);
  world.key('f');
  world.key('f');
  assert.ok(world.text().includes('paused'));
  world.key('up');
  assert.match(selectedLine(world), /line 29$/);
});

test('up pauses the log and counts the new rows; f and End follow again; PgUp, PgDn and Home move', () => {
  const world = fixture({ rows: 10, targets: TARGETS });
  ready(world);
  for (let id = 1; id <= 12; id += 1) world.row(id, call({ command: `c${id}` }), `14:20:00  ssh   web1    ok  0.4s  c${id}`);
  world.key('up');
  assert.ok(world.text().includes('paused, 0 new lines'));
  world.row(13, call({ command: 'c13' }), '14:20:00  ssh   web1    ok  0.4s  c13');
  assert.ok(world.text().includes('paused, 1 new line'));
  world.key('f');
  assert.ok(world.text().includes('following'));
  world.key('f');
  assert.ok(world.text().includes('paused'));
  world.key('end');
  assert.ok(world.text().includes('following'));
  world.key('pageup');
  assert.ok(world.text().includes('paused'));
  world.key('home');
  assert.ok(world.text().includes('c1'));
  world.key('pagedown');
  world.key('down');
  assert.ok(world.text().includes('paused'));
});

test('search: only rows that contain the text, any case, over the whole row, with the match marked; enter keeps it, esc clears it', () => {
  const world = fixture({ columns: 60, targets: TARGETS });
  ready(world);
  world.row(1, call({ command: 'uptime' }), '14:20:00  ssh   web1    ok  0.4s  uptime');
  world.row(2, call({ command: 'df -h' }), '14:20:01  ssh   web1    ok  0.4s  df -h  and a long tail with PushFiles beyond the width of this window');
  world.key('/');
  assert.ok(world.text().includes(' / ▌'));
  world.key('p', 'u', 's', 'h', 'f', 'i', 'backspace', 'i', 'l', 'space', 'x', 'backspace');
  assert.ok(world.text().includes(' / pushfil ▌') || world.text().includes('/ pushfil'));
  world.key('backspace', 'e');
  assert.ok(world.text().includes('search "pushfile": 1 of 2 lines'));
  world.key('enter');
  assert.ok(world.text().includes('search "pushfile": 1 of 2 lines'));
  assert.ok(world.text().includes('v view  / search'));
  world.row(3, call(), '14:20:02  ssh   web1    ok  0.4s  PUSHFILE again');
  assert.ok(world.text().includes('search "pushfile": 2 of 3 lines'));
  world.key('up');
  assert.ok(world.lines().some((line) => line.includes(`${REVERSE}PUSHFILE`)), JSON.stringify(world.lines()));
  world.key('esc');
  assert.ok(world.text().includes('paused'));
  world.key('/', 'z', 'esc');
  assert.ok(world.text().includes('paused'));
});

test('/# goes to the newest row whose id starts with the characters typed, and says when there is none', () => {
  const world = fixture({ targets: TARGETS });
  ready(world);
  world.screen.rows.text('stdout', 'a note nobody asked for\n', false);
  world.row(2, call({ callId: '3f9a1c0b00000001' }), '14:20:00  ssh   web1    ok  0.4s  uptime');
  world.row(5, call({ callId: '3f9ab00000000002' }), '14:20:01  ssh   web1    ok  0.4s  ls');
  world.row(6, up('web1', 'ssh', '2 rules'), '14:20:02  ssh   web1    UP');
  world.key('/', '#');
  assert.equal(world.lines().at(-1), ' /# ▌');
  // Only 0-9 and a-f, either case, up to the 8 characters of an id: nothing else is taken, and the log is not filtered.
  world.key('x', '9', 'F', 'g', '#', 'space');
  assert.equal(world.lines().at(-1), ' /# 9f▌');
  assert.ok(world.text().includes('uptime'));
  assert.ok(world.text().includes('following'));
  world.key('backspace', 'backspace', '3', 'F', '9', 'A', 'enter');
  assert.ok(world.text().includes('paused'));
  assert.match(selectedLine(world), /f9ab000 .*ls/, 'the newest row that starts with 3f9a');
  world.key('/', '#', '3', 'f', '9', 'a', '1', 'enter');
  assert.match(selectedLine(world), /f9a1c0b .*uptime/);
  world.key('/', '#', '4', 'enter');
  assert.ok(world.text().includes('no row with an id that starts with 4'));
  world.key('/', '#', '3', 'f', '9', 'a', '2', 'enter');
  assert.ok(world.text().includes('no row with an id that starts with 3f9a2'));
  // Esc leaves, and Enter on # alone does nothing.
  world.key('/', '#', '8', 'esc');
  assert.ok(world.text().includes('v view  / search'));
  world.key('/', '#', 'enter');
  assert.ok(world.text().includes('v view  / search'));
  assert.match(selectedLine(world), /f9a1c0b .*uptime/);
  // The most that an id shows: 8 characters; more are not taken.
  world.key('/', '#', ...'3f9ab000'.split(''), '7', 'enter');
  assert.match(selectedLine(world), /f9ab000 .*ls/);
});

test('backspace over the # is a text search again', () => {
  const world = fixture({ targets: TARGETS });
  ready(world);
  world.row(2, call({ callId: '3f9a1c0b00000001' }), '14:20:00  ssh   web1    ok  0.4s  uptime');
  world.row(3, call({ callId: '8e21d0f400000002' }), '14:20:01  ssh   web1    ok  0.4s  ls');
  world.key('/', '#', '3', 'backspace');
  assert.equal(world.lines().at(-1), ' /# ▌');
  world.key('backspace');
  assert.ok(world.lines().at(-1).startsWith(' / ▌'));
  world.key('l', 's');
  assert.equal(world.lines().at(-1), ' / ls▌');
  assert.ok(world.text().includes('search "ls": 1 of 2 lines'));
});

test('a # that is not first is text, also in a kept search opened again', () => {
  const world = fixture({ targets: TARGETS });
  ready(world);
  world.row(2, call(), '14:20:00  ssh   web1    ok  0.4s  grep a# x');
  world.key('/', 'a', '#');
  assert.equal(world.lines().at(-1), ' / a#▌');
  world.key('enter', '/', '#');
  assert.equal(world.lines().at(-1), ' / a##▌');
});

test('a paste works like typing: an id after the #, or a pasted # and id into the empty line', () => {
  const world = fixture({ targets: TARGETS });
  ready(world);
  world.row(2, call({ callId: '3f9a1c0b00000001' }), '14:20:00  ssh   web1    ok  0.4s  uptime');
  world.row(3, call({ callId: '8e21d0f400000002' }), '14:20:01  ssh   web1    ok  0.4s  ls');
  // Only what typing would take is taken: 0-9 and a-f, up to 8 characters.
  world.key('/', '#', { paste: ' 3F9a-1c0b77\n' });
  assert.equal(world.lines().at(-1), ' /# 3f9a1c0b▌');
  world.key('enter');
  assert.match(selectedLine(world), /f9a1c0b .*uptime/);
  world.key('/', { paste: '#8e21' });
  assert.equal(world.lines().at(-1), ' /# 8e21▌');
  assert.ok(world.text().includes('uptime'), 'the log is not filtered');
  world.key('enter');
  assert.match(selectedLine(world), /e21d0f4 .*ls/);
  // A paste goes behind the characters of an id that are there, typed or pasted.
  world.key('/', '#', '3', { paste: 'f9a' });
  assert.equal(world.lines().at(-1), ' /# 3f9a▌');
  world.key({ paste: '1c' });
  assert.equal(world.lines().at(-1), ' /# 3f9a1c▌');
  world.key('esc');
  // A # behind other text is text, pasted or typed.
  world.key('/', 'a', { paste: '#b' });
  assert.equal(world.lines().at(-1), ' / a#b▌');
});

test('the empty search line says the two ways, until the first character', () => {
  const world = fixture({ columns: 80, targets: TARGETS });
  ready(world);
  world.key('/');
  assert.equal(world.lines().at(-1), ' / ▌   text to search, or #id to go to a call');
  world.key('d');
  assert.equal(world.lines().at(-1), ' / d▌');
  world.key('backspace');
  assert.equal(world.lines().at(-1), ' / ▌   text to search, or #id to go to a call');
});

test('the key g does nothing', () => {
  const world = fixture({ targets: TARGETS });
  ready(world);
  world.row(2, call(), '14:20:00  ssh   web1    ok  0.4s  uptime');
  const before = world.text();
  world.key('g');
  assert.equal(world.text(), before);
  world.key('/');
  assert.ok(world.lines().at(-1).startsWith(' / ▌'), 'no id input took the keys');
});

test('the log keeps the last 5000 rows: the id of a row that is gone is not found', () => {
  const world = fixture({ targets: [] });
  world.open();
  const hex = (n) => `${n.toString(16).padStart(8, '0')}00000000`;
  for (let id = 1; id <= 5002; id += 1) world.row(id, call({ callId: hex(id) }), `14:20:00  ssh   web1    ok  0.4s  c${id}`);
  world.key('/', '#', '0', '0', '0', '0', '0', '0', '0', '1', 'enter');
  assert.ok(world.text().includes('no row with an id that starts with 00000001'));
  world.key('/', '#', '0', '0', '0', '0', '1', '3', '8', 'a', 'enter');
  assert.ok(world.text().includes('paused'));
});

test('v on a log row opens a box with the call, scrolls, closes with esc, and a STARTED row updates in it', () => {
  const world = fixture({ rows: 12, targets: TARGETS });
  ready(world);
  const started = call({
    event: 'call_start', callId: 'aaaaaaaaaaaaaaaa', rule: 'uptime', command: 'uptime',
  });
  world.screen.rows.record({
    id: 7, entry: started, project: null, stream: 'stdout',
  });
  world.screen.rows.started('stdout', {
    callId: 'aaaaaaaaaaaaaaaa', id: 7, text: `${PAD(7)}  14:20:10  ssh   web1    STARTED           uptime`, ts: NOW,
  });
  world.clock.flush();
  assert.ok(world.text().includes('STARTED'));
  world.key('v');
  assert.ok(world.text().includes('status: STARTED'));
  // The call ends: the box shows the result.
  const slot = world.screen.rows.take('aaaaaaaaaaaaaaaa');
  assert.equal(slot.id, 7);
  assert.equal(slot.ts, NOW);
  world.screen.rows.record({
    id: 7, entry: call({ stdoutBytes: 10, stderrBytes: 0, review: { certainty: 'high', reason: 'looks fine' }, rule: 'uptime' }), project: null, stream: 'stdout',
  });
  assert.equal(slot.replace(`${PAD(7)}  14:20:10  ssh   web1    ok          0.4s  uptime`), true);
  world.clock.flush();
  assert.ok(world.text().includes('status: ok, exit 0, 0.4s'));
  assert.ok(world.text().includes('size: out 10B'));
  assert.ok(world.text().includes('review: looks fine'));
  world.key('down', 'down', 'pagedown', 'up', 'pageup');
  world.key('esc');
  assert.ok(world.text().includes('/ search'));
});

test('v on a row that is no longer kept says so; v on an empty log does nothing', () => {
  const world = fixture({ targets: [] });
  world.open();
  world.key('v');
  assert.ok(!world.text().includes('╭'));
  world.row(1, call(), '14:20:00  ssh   web1    ok  0.4s  uptime');
  world.key('v');
  assert.ok(world.text().includes('╭'));
  world.screen.state.s.rows.length = 0;
  world.clock.flush();
  world.key('down');
  assert.ok(world.text().includes('this row is no longer kept'));
});

test('v on a target opens its box: the status and reason, never a connection', () => {
  const world = fixture({ targets: TARGETS });
  world.register({
    item: () => ({
      kind: 'ssh',
      target: {
        name: 'web1', kind: 'ssh', host: 'web1.example.com', allow: ['uptime'], block: ['rm *'], description: 'web servers', readOnly: undefined,
      },
      raw: {},
    }),
  });
  ready(world);
  world.screen.rows.record({ entry: { ts: NOW, event: 'target_down', kind: 'ssh', target: 'web1', message: 'the connection closed' }, project: null });
  world.key('tab', 'v');
  assert.ok(world.text().includes('status: DOWN'));
  assert.ok(world.text().includes('reason: the connection closed'));
  assert.ok(world.text().includes('  uptime'));
  assert.ok(!world.text().includes('web1.example.com'));
  world.key('esc');
  world.key('down', 'v');
  assert.ok(world.text().includes('status: UP'));
});

test('r reconnects a target that is down at once, asks for one that is up, and shows what the command answers', async () => {
  const world = fixture({ targets: TARGETS });
  world.register();
  ready(world);
  world.screen.rows.record({ entry: { ts: NOW, event: 'target_down', kind: 'ssh', target: 'web1', message: 'down' }, project: null });
  world.key('tab', 'r');
  await new Promise((resolve) => { setImmediate(resolve); });
  world.clock.flush();
  assert.deepEqual(world.sent, ['web1']);
  assert.ok(world.text().includes('ssh web1 UP'));
  assert.ok(world.text().includes('WARN slow'));
  assert.ok(world.text().includes('waiting for the passphrase of the store'));
  world.key('down', 'r');
  assert.ok(world.text().includes('db1 is up: reconnect? y/n'));
  world.key('n');
  assert.deepEqual(world.sent, ['web1']);
  world.key('r', 'y');
  assert.deepEqual(world.sent, ['web1', 'db1']);
});

test('r says so when the project of the target has no running start, and when the reconnect throws', async () => {
  const world = fixture({ targets: TARGETS });
  ready(world);
  world.key('tab', 'r', 'y');
  assert.ok(world.text().includes('this target cannot be reconnected now'));
  world.register({ reconnect: () => Promise.reject(new Error('boom')) });
  world.key('r', 'y');
  await new Promise((resolve) => { setImmediate(resolve); });
  world.clock.flush();
  assert.ok(world.text().includes('the reconnect failed'));
});

test('s asks for the secret on the bottom line, typed hidden, saves it, reconnects, and the value is nowhere', async () => {
  const world = fixture({ targets: TARGETS });
  world.register();
  ready(world);
  world.screen.rows.record({ entry: { ts: NOW, event: 'target_skipped', kind: 'pg', target: 'db1', message: 'DB_PASSWORD is not set' }, project: null });
  world.clock.flush();
  world.key('tab', 's');
  world.key('down');
  world.key('s');
  assert.ok(world.text().includes('DB_PASSWORD (typed hidden): '));
  world.key('h', 'u', 'n', 't', 'e', 'r', '2', 'backspace', 'space', 'enter');
  await new Promise((resolve) => { setImmediate(resolve); });
  await new Promise((resolve) => { setImmediate(resolve); });
  world.clock.flush();
  assert.deepEqual(world.stored, [['secret', 'DB_PASSWORD', 'hunter ']]);
  assert.deepEqual(world.sent, ['db1']);
  assert.ok(!world.text().includes('hunter'));
  assert.ok(!JSON.stringify(world.screen.state.s).includes('hunter'));
  assert.ok(world.text().includes('remembered DB_PASSWORD'));
});

test('s: an empty answer, a cancelled one and an error of the store change nothing and say why', async () => {
  const world = fixture({ targets: TARGETS });
  world.register({ vault: { write: () => Promise.resolve({ error: 'the store is locked' }) } });
  ready(world);
  world.screen.rows.record({ entry: { ts: NOW, event: 'target_skipped', kind: 'pg', target: 'db1', message: 'DB_PASSWORD is not set' }, project: null });
  world.key('tab', 'down', 's', 'enter');
  await new Promise((resolve) => { setImmediate(resolve); });
  world.clock.flush();
  assert.ok(world.text().includes('nothing changed'));
  world.key('s', 'esc');
  await new Promise((resolve) => { setImmediate(resolve); });
  world.clock.flush();
  assert.ok(world.text().includes('nothing changed'));
  world.key('s', 'x', 'enter');
  await new Promise((resolve) => { setImmediate(resolve); });
  world.clock.flush();
  assert.ok(world.text().includes('the store is locked'));
  world.key('s', 'ctrl-c');
});

test('s without a start behind the target says so and asks nothing', () => {
  const world = fixture({ targets: TARGETS });
  ready(world);
  world.screen.rows.record({ entry: { ts: NOW, event: 'target_skipped', kind: 'pg', target: 'db1', message: 'DB_PASSWORD is not set' }, project: null });
  world.key('tab', 'down', 's');
  assert.ok(world.text().includes('this target cannot be changed now'));
});

test('secretVarOf: only a target skipped for a missing secret with a plain name', () => {
  assert.equal(secretVarOf(undefined), null);
  assert.equal(secretVarOf({ status: 'UP', reason: '' }), null);
  assert.equal(secretVarOf({ status: 'SKIPPED', reason: 'the host is down' }), null);
  assert.equal(secretVarOf({ status: 'SKIPPED', reason: 'a b is not set' }), null);
  assert.equal(secretVarOf({ status: 'SKIPPED', reason: 'DB_PASSWORD is not set' }), 'DB_PASSWORD');
});

test('q asks before it stops; y gives the terminal back and stops start as Ctrl-C does; n and any other key go on', () => {
  const world = fixture({ targets: TARGETS });
  ready(world);
  const stops = [];
  world.proc.on('SIGINT', () => stops.push('SIGINT'));
  world.key('q');
  assert.ok(world.text().includes('stop ksproxy and close every target? y/n'));
  world.key('n');
  assert.deepEqual(stops, []);
  assert.equal(world.term.state, 'full');
  world.key('q', 'y');
  assert.deepEqual(stops, ['SIGINT']);
  assert.equal(world.term.state, 'closed');
  assert.equal(world.screen.isOpen, false);
});

test('Ctrl-C stops at once from any mode, and the signal of the driver does the same', () => {
  const world = fixture({ targets: TARGETS });
  ready(world);
  const stops = [];
  world.proc.on('SIGINT', () => stops.push('SIGINT'));
  world.key('/', 'ctrl-c');
  assert.deepEqual(stops, ['SIGINT']);
  const second = fixture({ targets: TARGETS });
  ready(second);
  second.proc.on('SIGINT', () => stops.push('again'));
  second.term.handlers.onSignal('SIGINT');
  assert.deepEqual(stops, ['SIGINT', 'again']);
});

test('the terminal ends on its own: the screen closes and start is told, but for a signal that start hears itself', () => {
  const stops = [];
  const first = fixture({ targets: TARGETS });
  first.proc.on('SIGHUP', () => stops.push('input'));
  ready(first);
  first.term.handlers.onEnd('input ended');
  const second = fixture({ targets: TARGETS });
  second.proc.on('SIGHUP', () => stops.push('error'));
  ready(second);
  second.term.handlers.onEnd(new Error('write failed'));
  const third = fixture({ targets: TARGETS });
  third.proc.on('SIGHUP', () => stops.push('signal'));
  ready(third);
  third.term.handlers.onEnd('SIGTERM');
  assert.deepEqual(stops, ['input', 'error']);
  for (const world of [first, second, third]) assert.equal(world.screen.isOpen, false);
});

test('a terminal that cannot be opened is an error, and nothing is left open', () => {
  const world = fixture({ targets: TARGETS });
  world.term.failOpen = true;
  assert.throws(() => world.screen.open(), /no terminal/);
  assert.equal(world.screen.isOpen, false);
  world.screen.open();
  assert.equal(world.term.state, 'new');
});

test('open twice opens once; close twice closes once, and the rows go to the normal screen again', () => {
  const world = fixture({ targets: TARGETS });
  ready(world);
  world.screen.open();
  world.screen.close();
  world.screen.close();
  assert.equal(world.term.state, 'closed');
  world.screen.rows.text('stdout', 'on the normal screen\n');
  assert.equal(world.proc.stdout.text, 'on the normal screen\n');
});

test('the terminal of the questions: the real one before the screen opens, the bottom line while it shows, the real one again after', async () => {
  const world = fixture({ targets: TARGETS });
  const { terminal } = world.screen;
  assert.equal(terminal.canAsk, true);
  assert.deepEqual(await terminal.ask('before: '), { value: 'before' });
  assert.equal(await terminal.exclusive(() => 'ran', { hidden: true }), 'ran');
  assert.equal(await terminal.ctrlCCancels(() => 'c'), 'c');
  terminal.note('a note');
  terminal.stop();
  assert.equal(terminal.stopped, false);
  assert.deepEqual(world.real.log.map(([name]) => name), ['ask', 'exclusive', 'ctrlCCancels', 'note', 'stop']);
  ready(world);
  const answered = terminal.exclusive(() => terminal.ask('passphrase: '));
  await new Promise((resolve) => { setImmediate(resolve); });
  world.clock.flush();
  assert.ok(world.text().includes('passphrase: '));
  world.key('a', 'b', 'enter');
  assert.deepEqual(await answered, { value: 'ab' });
  assert.ok(!world.text().includes('ab\n'));
  assert.equal(await terminal.ctrlCCancels(() => 'inside'), 'inside');
  terminal.note('shown in the log');
  world.clock.flush();
  assert.ok(world.text().includes('shown in the log'));
  const stop = new AbortController();
  const second = terminal.ask('again: ', { stop: stop.signal });
  stop.abort();
  assert.deepEqual(await second, { cancelled: true });
  assert.deepEqual(await terminal.ask('aborted: ', { stop: stop.signal }), { cancelled: true });
  const third = terminal.ask('pending: ');
  world.screen.close();
  assert.deepEqual(await third, { cancelled: true });
  assert.deepEqual(await terminal.ask('after: '), { value: 'before' });
  assert.equal(terminal.canAsk, true);
});

test('a question that no real terminal can ask: canAsk is false and stopped too', () => {
  const proc = fakeProcess();
  const screen = makeScreen({
    process: proc, env: {}, label: 'x', term: fakeTerm(80, 10), clock: fakeClock(),
  });
  assert.equal(screen.terminal.canAsk, false);
  assert.equal(screen.terminal.stopped, false);
  screen.terminal.stop();
});

test('a prompt holds only its text: a long secret is cut at the limit and never shown', async () => {
  const world = fixture({ targets: TARGETS });
  ready(world);
  const answer = world.screen.terminal.ask('secret: ');
  world.clock.flush();
  for (let i = 0; i < 700; i += 1) world.term.handlers.onKey('x'.repeat(100).length === 100 ? 'é' : 'x');
  world.key('left', 'enter');
  const got = await answer;
  assert.ok(Buffer.byteLength(got.value) <= 65536);
  assert.ok(!world.text().includes('é'));
});

test('the table follows the entries: opening, up with its count, warn and review, skipped, down, recovered, a target of no list', () => {
  const world = fixture({ targets: TARGETS });
  const rows = world.screen.rows;
  rows.record({ entry: { ts: NOW, event: 'target_opening', kind: 'ssh', target: 'web1' }, project: null });
  rows.record({ entry: { ts: NOW, event: 'target_warn', kind: 'ssh', target: 'web1', message: 'slow' }, project: null });
  rows.record({ entry: { ts: NOW, event: 'target_review', kind: 'pg', target: 'db1', message: 'a reviewer is needed' }, project: null });
  rows.record({ entry: { ts: NOW, event: 'target_up', kind: 'ssh', target: 'web1', count: '2 rules' }, project: null });
  rows.record({ entry: { ts: NOW, event: 'target_warn', kind: 'ssh', target: 'web1', message: 'late' }, project: null });
  rows.record({ entry: { ts: NOW, event: 'target_down', kind: 'ssh', target: 'web1', message: 'gone' }, project: null });
  rows.record({ entry: { ts: NOW, event: 'target_reconnect', kind: 'ssh', target: 'web1' }, project: null });
  rows.record({ entry: { ts: NOW, event: 'target_recovered', kind: 'ssh', target: 'web1', count: '3 rules' }, project: null });
  rows.record({ entry: { ts: NOW, event: 'target_up', kind: 'redis', target: 'cache1' }, project: 'acme' });
  rows.record({ entry: { ts: NOW, event: 'session_start', target: 'x' }, project: null });
  rows.record({ entry: { ts: NOW, event: 'call', target: 'ghost' }, project: null });
  rows.record({ entry: { ts: NOW, event: 'target_warn', kind: 'ssh', target: 'new1', message: 'w' }, project: null });
  rows.record({ entry: { ts: NOW }, project: null });
  rows.record({ said: { text: 'x' }, project: null });
  world.open();
  assert.ok(world.text().includes('4 targets: 2 up, 1 with a warning'));
  assert.ok(world.text().includes('3 rules'));
});

test('a leak test: a target with a URL, host and token, and agent text with escape codes: none of it is shown raw', async () => {
  const world = fixture({ targets: [{ project: null, target: 'wiki', kind: 'mcp', description: 'wiki \u001b[2J\u001b]0;pwned\u0007' }] });
  world.register({
    item: () => ({
      kind: 'mcp',
      target: {
        name: 'wiki', kind: 'mcp', url: 'https://wiki.example.com/mcp?token=SECRET-TOKEN', tokenEnv: 'WIKI_TOKEN', allow: ['any'], block: [], env: { TOKEN: 'SECRET-TOKEN' },
      },
      raw: {},
    }),
  });
  world.screen.rows.record({ entry: { ts: NOW, event: 'target_up', kind: 'mcp', target: 'wiki', count: '1 of 2 tools' }, project: null });
  world.open();
  const bad = call({
    kind: 'mcp', target: 'wiki', command: 'x\u001b[2Jy\rz', decision: 'refused', reason: 'no\u001b]0;t\u0007', exitCode: 1,
  });
  world.row(1, bad, '14:20:00  mcp   wiki    DENIED        a\u001b[2Jb\rc\u001b]0;t\u0007');
  world.key('v');
  const screen = world.text();
  world.key('esc', 'tab', 'v');
  const box = world.text();
  for (const text of [screen, box]) {
    assert.ok(!text.includes('SECRET-TOKEN'));
    assert.ok(!text.includes('wiki.example.com'));
    assert.ok(!/\u001b\](?!\[)/.test(text.replaceAll('\u001b[7m', '').replaceAll('\u001b[0m', '')));
    assert.ok(!text.includes('\u001b[2J'));
    assert.ok(!text.includes('\r'));
    assert.ok(!text.includes('\u0007'));
  }
  assert.ok(box.includes('WIKI_TOKEN'));
});

test('the screen is only for lines: a note without a newline waits for its end, and an empty line is dropped', () => {
  const world = fixture({ targets: [] });
  world.open();
  world.screen.rows.text('stderr', 'half', false);
  assert.equal(world.screen.state.s.rows.length, 0);
  world.screen.rows.text('stderr', ' done\n\n', false);
  world.screen.rows.text('stderr', '\n', true);
  world.clock.flush();
  assert.equal(world.screen.state.s.rows.length, 1);
  assert.ok(world.text().includes('half done'));
});

test('the rows of the stream views count as lines of the screen too, and a call that ended long ago has no STARTED row to take', () => {
  const world = fixture({ targets: [] });
  world.open();
  world.screen.rows.stream('stdout').write('[acme] a prefixed line\n');
  world.clock.flush();
  assert.ok(world.text().includes('[acme] a prefixed line'));
  assert.equal(world.screen.rows.take('bbbbbbbbbbbbbbbb'), null);
  world.screen.rows.started('stdout', {
    callId: 'cccccccccccccccc', id: 9, text: `${PAD(9)}  x`, ts: NOW,
  });
  world.screen.state.s.rows.length = 0;
  const gone = world.screen.rows.take('cccccccccccccccc');
  assert.equal(gone.id, 9);
  assert.equal(gone.replace('x'), false);
});

test('a start that is still opening: the table follows, and nothing is drawn before the screen is open', () => {
  const world = fixture({ targets: TARGETS });
  world.screen.rows.record({ entry: up('web1', 'ssh', '2 rules'), project: null });
  world.clock.flush();
  assert.deepEqual(world.lines(), []);
  assert.ok(new EventEmitter());
});

test('an empty table: its keys do nothing; up moves back; the box of a target that has no start behind it still shows its status', () => {
  const world = fixture({ targets: [] });
  world.open();
  world.key('tab', 'r', 'v', 'up', 'down');
  const other = fixture({ targets: TARGETS });
  ready(other);
  other.key('tab', 'down', 'up', 'v');
  assert.ok(other.text().includes('status: UP'));
  assert.ok(other.text().includes('allowed: 2 rules'));
  other.key('esc');
  // an entry whose texts are missing
  other.screen.rows.record({ entry: { ts: NOW, event: 'target_down', kind: 'ssh', target: 'web1' }, project: null });
  other.screen.rows.text('stdout', 'a line with no entry behind it\n', true);
  other.clock.flush();
  assert.ok(other.text().includes('a line with no entry behind it'));
});

test('a result that comes without an entry of its own keeps the entry of the STARTED row', () => {
  const world = fixture({ targets: [] });
  world.open();
  world.screen.rows.record({
    id: 3, entry: call({ event: 'call_start' }), project: null, stream: 'stdout',
  });
  world.screen.rows.started('stdout', {
    callId: 'dddddddddddddddd', id: 3, text: `${PAD(3)}  x STARTED`, ts: NOW,
  });
  const slot = world.screen.rows.take('dddddddddddddddd');
  assert.equal(slot.replace(`${PAD(3)}  x ok`), true);
  assert.equal(world.screen.state.rowOf(3).entry.event, 'call_start');
});

test('the real driver and the real timers: the screen opens on the streams it is given and q then y stops start', async () => {
  const proc = fakeProcess();
  const written = [];
  proc.stdin = Object.assign(new EventEmitter(), {
    isTTY: true, setRawMode() {}, resume() {}, pause() {},
  });
  proc.stderr = Object.assign(new EventEmitter(), {
    isTTY: true, columns: 80, rows: 10, write: (text) => { written.push(text); return true; },
  });
  const screen = makeScreen({ process: proc, env: {}, label: 'default' });
  screen.open();
  await new Promise((resolve) => { setTimeout(resolve, 150); });
  assert.ok(written.join('').includes('\u001b[?1049h'));
  assert.ok(written.join('').includes('ksproxy'));
  const stops = [];
  proc.on('SIGINT', () => stops.push('SIGINT'));
  proc.stdin.emit('data', Buffer.from('q'));
  proc.stdin.emit('data', Buffer.from('y'));
  assert.deepEqual(stops, ['SIGINT']);
  assert.ok(written.join('').includes('\u001b[?1049l'));
  const second = makeScreen({ process: proc, env: {}, label: 'default' });
  second.open();
  second.close();
});

test('a paste goes into a secret prompt or a search, and nowhere else', async () => {
  const world = fixture({ targets: TARGETS });
  ready(world);
  world.row(1, call(), '14:20:00  ssh   web1    ok  0.4s  uptime');
  const answer = world.screen.terminal.ask('secret: ');
  world.clock.flush();
  world.key({ paste: 'pa ste' }, 'enter');
  assert.deepEqual(await answer, { value: 'pa ste' });
  const long = world.screen.terminal.ask('secret: ');
  world.clock.flush();
  world.key({ paste: 'x'.repeat(65536) }, { paste: 'y' }, 'enter');
  assert.equal((await long).value.length, 65536);
  world.key({ paste: 'q' });
  assert.equal(world.term.state, 'full');
  world.key('/', { paste: 'upt' });
  assert.ok(world.text().includes('search "upt": 1 of 1 lines'));
});

test('while the screen shows, the terminal can always ask; a resize of the driver redraws', () => {
  const world = fixture({ targets: TARGETS });
  ready(world);
  assert.equal(world.screen.terminal.canAsk, true);
  world.term.handlers.onResize();
  world.clock.flush();
  assert.ok(world.text().includes('ksproxy'));
});

test('a question block that fails does not hold the next one', async () => {
  const world = fixture({ targets: TARGETS });
  ready(world);
  await assert.rejects(world.screen.terminal.exclusive(() => Promise.reject(new Error('failed'))), /failed/);
  assert.equal(await world.screen.terminal.exclusive(() => 'next'), 'next');
});

test('a search is cut at 200 signs, typed or pasted', () => {
  const world = fixture({ targets: TARGETS });
  ready(world);
  world.key('/', { paste: 'a'.repeat(300) }, 'b', 'space');
  assert.equal(world.screen.state.s.search.text.length, 200);
});

test('a question inside ctrlCCancels: beforeBlock is told once at the first question, and the stop of the scope cancels it', async () => {
  const world = fixture({ targets: TARGETS });
  ready(world);
  const told = [];
  const stop = new AbortController();
  const answers = world.screen.terminal.ctrlCCancels(async () => {
    const first = world.screen.terminal.ask('one: ');
    world.clock.flush();
    world.key('a', 'enter');
    const a = await first;
    const second = world.screen.terminal.ask('two: ');
    world.clock.flush();
    stop.abort();
    return [a, await second];
  }, { stop: stop.signal, beforeBlock: () => told.push('told') });
  assert.deepEqual(await answers, [{ value: 'a' }, { cancelled: true }]);
  assert.deepEqual(told, ['told']);
});

test('say: a line of a program is a row of the log while the screen shows, a line of the normal screen before, cleaned', () => {
  const world = fixture({ targets: TARGETS });
  world.screen.say('before \u001b[2J');
  assert.ok(world.proc.stderr.text.includes('ssh: before \\u001b[2J\n'));
  ready(world);
  world.screen.say('Timeout, server not responding\u0007');
  world.clock.flush();
  assert.ok(world.text().includes('ssh: Timeout, server not responding\\u0007'));
});

test('colours: the status of a row of the log and of the table is written in colour as plain start writes it, but not with NO_COLOR; the selected row stays reverse', () => {
  const world = fixture({ targets: TARGETS, env: {} });
  ready(world);
  const green = (word) => `\u001b[32m${word}\u001b[0m`;
  world.row(1, call(), `14:19:58  ssh   web1    ${green('ok')}          0.4s  uptime`);
  world.row(2, call(), `14:19:59  ssh   web1    ${green('ok')}          0.4s  ls`);
  assert.ok(world.text().includes(`web1    ${green('ok')}`));
  assert.ok(world.text().includes(`ssh  ${green('UP')}`));
  assert.ok(world.lines().some((line) => line.startsWith(`${REVERSE}>`) && !line.includes('\u001b[32m')));
  world.key('tab', 'down');
  assert.ok(world.lines().some((line) => line.startsWith(`${REVERSE}>\u{100006}  pg`)));
  world.screen.rows.started('stdout', {
    callId: 'ffffffffffffffff', id: 3, text: `${PAD(3)}  14:20:00  ssh   web1    STARTED           x`, ts: NOW,
  });
  world.screen.rows.take('ffffffffffffffff').replace(`${PAD(3)}  14:20:00  ssh   web1    ${green('ok')}          0.1s  x`);
  world.clock.flush();
  assert.ok(world.text().includes(`web1    ${green('ok')}          0.1s`));
  const plain = fixture({ targets: TARGETS });
  ready(plain);
  plain.row(1, call(), `14:19:58  ssh   web1    ${green('ok')}          0.4s  uptime`);
  assert.ok(!plain.text().includes('\u001b[32m'));
});

test('a scope that already ended counts for nothing, and a stop that fired before the first question is not told as a wait', async () => {
  const world = fixture({ targets: TARGETS });
  ready(world);
  const told = [];
  let later;
  await world.screen.terminal.ctrlCCancels(async () => {
    later = new Promise((resolve) => {
      setTimeout(() => resolve(world.screen.terminal.ask('late: ')), 5);
    });
  }, { beforeBlock: () => told.push('scope') });
  world.clock.flush();
  await new Promise((resolve) => { setTimeout(resolve, 20); });
  world.clock.flush();
  world.key('a', 'enter');
  assert.deepEqual(await later, { value: 'a' });
  assert.deepEqual(told, []);
  const stop = new AbortController();
  stop.abort();
  const cancelled = await world.screen.terminal.ctrlCCancels(() => world.screen.terminal.ask('x: '), { stop: stop.signal, beforeBlock: () => told.push('aborted') });
  assert.deepEqual(cancelled, { cancelled: true });
  assert.deepEqual(told, []);
});

test('v closes the box of a row and the box of a target, as esc does, and the bottom line shows the keys of the box', () => {
  const world = fixture({ targets: TARGETS });
  ready(world);
  world.row(1, call(), '14:20:00  ssh   web1    ok  0.4s  uptime');
  const bottom = () => world.lines().at(-1);
  for (const [focus, bar] of [[[], '↑↓ select  v view  / search'], [['tab'], '↑↓ select  v view  tab']]) {
    world.key(...focus);
    for (const close of ['v', 'esc']) {
      world.key('v');
      assert.ok(world.text().includes('╭'));
      assert.equal(bottom(), ' v or Esc close');
      world.key(close);
      assert.ok(!world.text().includes('╭'));
      assert.ok(bottom().includes(bar));
    }
  }
});

test('a question over a box keeps the bottom line, and the box and its keys come back', async () => {
  const world = fixture({ targets: TARGETS });
  ready(world);
  world.row(1, call(), '14:20:00  ssh   web1    ok  0.4s  uptime');
  world.key('v');
  const answer = world.screen.terminal.ask('secret: ');
  world.clock.flush();
  assert.equal(world.lines().at(-1), ' secret: ');
  world.key('v', 'enter');
  assert.deepEqual(await answer, { value: 'v' });
  assert.equal(world.lines().at(-1), ' v or Esc close');
});

test('colours: the keys of the bar are in colour, but not with NO_COLOR or TERM=dumb', () => {
  const bottom = (env) => {
    const world = fixture({ targets: TARGETS, env });
    ready(world);
    return world.lines().at(-1);
  };
  assert.ok(bottom({}).includes('\u001b[1;36mv\u001b[0m view'));
  assert.ok(bottom({}).includes('\u001b[1;31mq\u001b[0m quit'));
  for (const env of [{ NO_COLOR: '1' }, { TERM: 'dumb' }]) assert.ok(!bottom(env).includes('\u001b'));
});

const boxRows = (world) => world.lines().slice(world.lines().findIndex((line) => line.includes('╭')), world.lines().findIndex((line) => line.includes('╰')) + 1);
// The text of the rows of the box, without its edges.
const boxBody = (world) => boxRows(world).slice(1, -1).map((line) => line.slice(line.indexOf('│') + 2, line.lastIndexOf('│') - 1).trimEnd());
const CONNECT = { web: 'http://127.0.0.1:52144/#k=4fa9', local: 'ksproxy mcp-template claude' };
const connectWorld = (options = {}, parts = CONNECT) => {
  const world = fixture({ targets: TARGETS, ...options });
  ready(world);
  world.screen.connect(parts);
  return world;
};

test('a opens the box of what an agent and a browser need, in the table and in the log; a and Esc close it', () => {
  const world = connectWorld({ rows: 24 });
  for (const key of ['a', 'esc']) {
    world.key('a');
    assert.ok(boxRows(world)[0].includes('╭─ Connect an agent ─'), boxRows(world)[0]);
    assert.deepEqual(boxBody(world), [
      'Web page:',
      '  http://127.0.0.1:52144/#k=4fa9',
      '',
      'This machine:',
      '  ksproxy mcp-template claude',
      '',
      'Other machines:',
      '  ksproxy expose --all --listen HOST:PORT',
      '  in a second terminal',
    ]);
    assert.ok(boxRows(world).at(-1).includes('╰─ a or Esc close ─'));
    assert.equal(world.lines().at(-1), ' a or Esc close');
    assert.ok(world.lines()[0].startsWith(' ksproxy'), 'the screen stays behind');
    // Every other key is nothing, Enter, c, v and q too, and a paste.
    world.key('enter', 'c', 'v', 'q', 'n', 'y', 'tab', { paste: 'aqy' });
    assert.equal(boxRows(world).length, 11);
    world.key(key);
    assert.ok(!world.text().includes('╭'), key);
    world.key('tab');
  }
  assert.ok(!world.text().includes('52144'), 'the address is in the box only');
});

test('c does nothing on the screen', () => {
  const world = connectWorld();
  const before = world.text();
  world.key('c');
  assert.equal(world.text(), before);
});

test('a is a letter where text is typed, and nothing in a box of v or a question', () => {
  const world = connectWorld();
  world.row(1, call(), 'row one');
  world.key('/', 'a');
  assert.ok(world.text().includes(' / a▌'));
  world.key('esc', 'v', 'a');
  assert.ok(!world.text().includes('Connect an agent'));
  world.key('esc', 'q', 'a');
  assert.ok(!world.text().includes('Connect an agent'));
});

test('the box of a: the page that ends while it is open says ended there', () => {
  const world = connectWorld();
  world.key('a');
  world.screen.connect({ web: 'ended' });
  world.clock.flush();
  assert.equal(boxBody(world)[1], '  ended');
});

test('the box of a: as wide as the window needs, past 100 columns, and a line that does not fit is cut with …, never wrapped', () => {
  const local = `ksproxy mcp-template claude --project ${'p'.repeat(90)}`;
  const world = connectWorld({ columns: 140, rows: 24 }, { local });
  world.key('a');
  assert.equal(boxBody(world)[4], `  ${local}`);
  assert.equal(placesIn(boxRows(world)[0].trim()), placesIn(local) + 6);
  world.term.size = { columns: 80, rows: 24 };
  world.term.handlers.onResize(world.term.size);
  world.clock.flush();
  assert.equal(placesIn(boxRows(world)[0]), 80);
  assert.equal(boxBody(world)[4], `  ${local}`.slice(0, 75) + '…');
  assert.equal(boxBody(world).length, 9);
});

test('the box of a: longer than the window it scrolls as the box of v does, and a window too small for a box shows none', () => {
  const world = connectWorld({ rows: 10 });
  world.key('a');
  assert.ok(boxRows(world)[0].includes(' 1-6 of 9 '));
  assert.equal(world.lines().at(-1), ' ↑↓ PgUp PgDn scroll · a or Esc close');
  world.key('end');
  assert.ok(boxRows(world)[0].includes(' 4-9 of 9 '));
  world.key('home', 'down');
  assert.ok(boxRows(world)[0].includes(' 2-7 of 9 '));
  world.term.size = { columns: 19, rows: 10 };
  world.term.handlers.onResize(world.term.size);
  world.clock.flush();
  assert.ok(!world.text().includes('╭'));
  world.key('q');
  assert.ok(!world.text().includes('stop ksproxy'), 'the box still takes the keys, as that of v');
  world.key('a', 'q');
  assert.ok(world.lines().at(-1).startsWith(' stop ksproxy'));
});

test('the box of a: rows that come meanwhile are on the screen after it, a question takes its place until the answer, and Ctrl-C stops', async () => {
  const world = connectWorld({ rows: 24 });
  world.key('a');
  world.row(1, call(), 'a row of that time');
  world.key('esc');
  assert.ok(world.text().includes('a row of that time'));
  world.key('a');
  const answer = world.screen.terminal.ask('Passphrase: ');
  world.clock.flush();
  assert.equal(world.lines().at(-1), ' Passphrase: ');
  assert.ok(!world.text().includes('╭'), 'the question is on the screen');
  world.key('s', 'enter');
  assert.deepEqual(await answer, { value: 's' });
  world.clock.flush();
  assert.ok(boxRows(world)[0].includes('Connect an agent'), 'the box is back after the answer, as that of v');
  assert.equal(world.lines().at(-1), ' a or Esc close');
  world.key('esc');
  let stopped = 0;
  world.proc.on('SIGINT', () => { stopped += 1; });
  world.key('a', 'ctrl-c');
  assert.equal(stopped, 1);
  assert.equal(world.term.state, 'closed');
});

// The box of the key ?: the keys that the bar does not name.
const skipped = (world) => {
  world.screen.rows.record({ entry: { ts: NOW, event: 'target_skipped', kind: 'pg', target: 'db1', message: 'DB_PASSWORD is not set' }, project: null });
  world.clock.flush();
};
const moreWorld = (options = {}) => {
  const world = fixture({ targets: TARGETS, ...options });
  world.register();
  ready(world);
  return world;
};
const boxed = (world) => boxRows(world).map((line) => line.trim());
const HISTORY = 'h  history    earlier runs';
const AGENT = 'a  agent      connect an agent';
const RECONNECT = 'r  reconnect  the selected target';
const SECRET = 's  secret     type the missing secret';
const settle = async (world) => {
  await new Promise((resolve) => { setImmediate(resolve); });
  await new Promise((resolve) => { setImmediate(resolve); });
  world.clock.flush();
};

test('? in the log opens the box more in the middle, dimmed behind, with h and a; ? and Esc close it with nothing done', () => {
  const world = moreWorld({ env: {} });
  const before = world.text();
  for (const close of ['?', 'esc']) {
    world.key('?');
    assert.deepEqual(boxRows(world).map((line) => /[╭│╰].*[╮│╯]/.exec(line)[0]), [
      `╭─ more ${'─'.repeat(25)}╮`,
      '│ h  history    earlier runs     │',
      '│ a  agent      connect an agent │',
      `╰─ ? or Esc close ${'─'.repeat(15)}╯`,
    ]);
    assert.ok(world.lines()[0].startsWith('\u001b[2m'));
    assert.equal(world.lines().at(-1).replace(/\u001b\[[0-9;]*m/g, ''), ' ? or Esc close');
    world.key(close);
    assert.equal(world.text(), before);
  }
  assert.deepEqual(world.sent, []);
});

test('the box of ? is as wide as its longest line, in the middle of the screen', () => {
  const world = moreWorld({ rows: 24 });
  world.key('?');
  const rows = world.lines();
  const top = rows.findIndex((line) => line.includes('╭'));
  assert.equal(top, 10);
  assert.equal(rows[top].indexOf('╭'), (80 - 34) / 2);
  assert.deepEqual(boxed(world), [
    `╭─ more ${'─'.repeat(25)}╮`, `│ ${HISTORY.padEnd(30)} │`, `│ ${AGENT.padEnd(30)} │`, `╰─ ? or Esc close ${'─'.repeat(15)}╯`,
  ]);
});

test('the box of ? in the table names r, and s only for a target that waits for a secret', () => {
  const world = moreWorld();
  const names = () => boxBody(world).map((line) => line.trimEnd());
  world.key('tab', '?');
  assert.deepEqual(names(), [HISTORY, AGENT, RECONNECT]);
  world.key('esc');
  skipped(world);
  world.key('down', '?');
  assert.deepEqual(names(), [HISTORY, AGENT, RECONNECT, SECRET]);
  assert.equal(placesIn(boxed(world)[0]), placesIn(SECRET) + 4);
  // The box follows the target while it is open.
  world.screen.rows.record({ entry: up('db1', 'pg', '1 rule'), project: null });
  world.clock.flush();
  assert.deepEqual(names(), [HISTORY, AGENT, RECONNECT]);
});

test('? in the log names no r and no s, also with a target that waits for a secret selected in the table', () => {
  const world = moreWorld();
  skipped(world);
  world.key('tab', 'down', 'tab', '?');
  assert.deepEqual(boxBody(world).map((line) => line.trimEnd()), [HISTORY, AGENT]);
  world.key('s');
  assert.ok(boxRows(world)[0].includes('╭─ more '));
});

test('? in an empty table names no r', () => {
  const world = fixture();
  world.open();
  world.key('tab', '?');
  assert.deepEqual(boxBody(world).map((line) => line.trimEnd()), [HISTORY, AGENT]);
});

test('h, a and r in the box of ? close it and do what the key does from the screen', () => {
  const world = moreWorld();
  world.key('?');
  assert.ok(boxRows(world)[0].includes('╭─ more '));
  world.key('h');
  assert.ok(!world.text().includes('╭'));
  assert.ok(world.text().includes('no earlier rows in the log'));
  world.key('?', 'a');
  assert.ok(boxRows(world)[0].includes('Connect an agent'));
  world.key('a', 'tab', '?', 'r');
  assert.ok(!world.text().includes('╭'));
  assert.ok(world.text().includes('web1 is up: reconnect? y/n'));
  world.key('y');
  assert.deepEqual(world.sent, ['web1']);
  world.screen.rows.record({ entry: { ts: NOW, event: 'target_down', kind: 'ssh', target: 'web1', message: 'down' }, project: null });
  world.key('?', 'r');
  assert.deepEqual(world.sent, ['web1', 'web1']);
});

test('s in the box of ? closes it and asks for the secret, as s does from the screen', async () => {
  const world = moreWorld();
  skipped(world);
  world.key('tab', 'down', '?');
  assert.ok(boxRows(world)[0].includes('╭─ more '));
  world.key('s');
  assert.ok(!world.text().includes('╭'));
  assert.ok(world.text().includes('DB_PASSWORD (typed hidden): '));
  world.key('x', 'enter');
  await settle(world);
  assert.deepEqual(world.stored, [['secret', 'DB_PASSWORD', 'x']]);
});

test('any other key in the box of ? is nothing, r and s too while the box does not name them', () => {
  const world = moreWorld();
  world.key('?');
  const open = world.text();
  world.key('r', 's', 'v', 'c', 'q', 'n', 'y', 't', 'f', '/', 'tab', 'enter', 'space', 'up', 'down', 'pagedown', 'end', { paste: 'ha?' });
  assert.equal(world.text(), open);
  world.key('esc', 'tab', '?');
  const inTable = world.text();
  world.key('s', 'down');
  assert.equal(world.text(), inTable);
  assert.deepEqual(world.sent, []);
});

test('? does nothing in another box or a question, and is a letter where text is typed', async () => {
  const world = moreWorld();
  world.row(1, call(), 'row one');
  for (const key of ['v', 'a']) {
    world.key(key);
    const open = world.text();
    world.key('?');
    assert.equal(world.text(), open);
    world.key('esc');
  }
  world.key('q', '?');
  assert.ok(!world.text().includes('╭'));
  world.key('/', '?');
  assert.ok(world.text().includes(' / ?▌'));
  world.key('esc');
  const answer = world.screen.terminal.ask('secret: ');
  world.clock.flush();
  world.key('?', 'enter');
  assert.deepEqual(await answer, { value: '?' });
});

test('the box of ? in a small window: smaller, its lines cut with …, scrolled when it is too low, none below 20 by 5', () => {
  const size = (world, columns, rows) => {
    world.term.size = { columns, rows };
    world.term.handlers.onResize(world.term.size);
    world.clock.flush();
  };
  const world = moreWorld();
  world.key('?');
  size(world, 24, 16);
  assert.deepEqual(boxBody(world), ['h  history    earli…', 'a  agent      conne…']);
  assert.equal(placesIn(boxRows(world)[0]), 24);
  size(world, 80, 5);
  assert.ok(boxRows(world)[0].includes(' 1-1 of 2 '));
  assert.ok(boxRows(world).at(-1).includes('╰─ ↑↓ scroll · ? or Esc close ─'));
  world.key('down');
  assert.ok(boxRows(world)[0].includes(' 2-2 of 2 '));
  size(world, 19, 16);
  assert.ok(!world.text().includes('╭'));
  world.key('?');
  size(world, 80, 16);
  assert.ok(!world.text().includes('╭'));
});

// A target whose rules are longer than the box of a screen of 24 rows.
const RULES = ['uptime', 'df -h', 'free -m', 'whoami', 'hostname', 'date', 'uname -a', 'ls /var/log', 'ls /srv', 'cat /etc/os-release', 'tail -n 200 /var/log/nginx/error.log', 'tail -n 200 /var/log/nginx/access.log', 'systemctl status nginx', 'systemctl status ssh', 'journalctl -u nginx -n 100', 'du -sh /srv', 'ps aux', 'ss -tln', 'id', 'nproc'];
const longTarget = () => ({
  kind: 'ssh',
  target: {
    name: 'web1', kind: 'ssh', host: 'web1.example.com', allow: RULES, block: ['rm *', 'reboot'], description: 'web servers', readOnly: undefined,
  },
  raw: {},
});
function longBox(options = {}) {
  const world = fixture({ rows: 24, targets: TARGETS, ...options });
  world.register({ item: longTarget });
  ready(world);
  world.screen.rows.record({ entry: up('web1', 'ssh', '22 rules'), project: null });
  world.key('tab', 'v');
  return world;
}
const countOf = (world) => / (\d+-\d+ of \d+) /.exec(boxRows(world)[0])?.[1];

test('a box scrolls by a row, by the rows in view, to the end and back; the list and the log behind stay where they are', () => {
  const world = longBox();
  const { s } = world.screen.state;
  world.row(1, call(), '14:20:00  ssh   web1    ok  0.4s  uptime');
  const behind = () => [s.tableSel, s.sel, s.follow];
  const before = behind();
  assert.equal(countOf(world), '1-15 of 28');
  for (const [key, count] of [['down', '2-16 of 28'], ['down', '3-17 of 28'], ['up', '2-16 of 28'], ['pagedown', '14-28 of 28'], ['down', '14-28 of 28'],
    ['pageup', '1-15 of 28'], ['up', '1-15 of 28'], ['end', '14-28 of 28'], ['up', '13-27 of 28'], ['home', '1-15 of 28'], ['x', '1-15 of 28']]) {
    world.key(key);
    assert.equal(countOf(world), count, key);
  }
  // Several keys before a draw, as one swipe of the wheel gives them: each one counts.
  for (const key of ['end', 'up', 'up']) world.term.handlers.onKey(key);
  world.clock.flush();
  assert.equal(countOf(world), '12-26 of 28');
  assert.deepEqual(behind(), before);
});

test('PgUp and PgDn move a box by the rows it shows, so that no line is passed over', () => {
  const world = longBox({ rows: 12 });
  assert.equal(countOf(world), '1-8 of 28');
  world.key('pagedown');
  assert.equal(countOf(world), '9-16 of 28');
  world.key('pageup');
  assert.equal(countOf(world), '1-8 of 28');
});

test('a resize with a box open cuts its text anew and keeps the place; a screen too small for it shows no box, and v closes it', () => {
  const world = longBox();
  const size = (columns, rows) => {
    world.term.size = { columns, rows };
    world.term.handlers.onResize(world.term.size);
    world.clock.flush();
  };
  world.key('end');
  size(80, 10);
  assert.equal(countOf(world), '14-19 of 28');
  size(80, 50);
  assert.equal(countOf(world), '14-28 of 28', 'a taller window shows 15 lines at most, and fills them');
  assert.ok(boxRows(world).some((line) => line.includes('  nproc')));
  size(40, 12);
  assert.equal(countOf(world), '14-21 of 30', 'the long rules are two lines here');
  size(19, 12);
  assert.ok(!world.text().includes('╭'));
  size(40, 4);
  assert.ok(!world.text().includes('╭'));
  world.key('v');
  size(40, 12);
  assert.ok(!world.text().includes('╭'));
});

test('the keys bar under a box words the keys as the bottom line of the box does', () => {
  const world = longBox();
  const words = () => {
    const bottom = boxRows(world).at(-1).trim();
    return ` ${/^╰─ (.*?) ─*╯$/.exec(bottom)[1]}`;
  };
  for (const [columns, rows, keys] of [[80, 24, ' ↑↓ PgUp PgDn scroll · v or Esc close'], [40, 12, ' ↑↓ scroll · v or Esc close'], [80, 50, ' ↑↓ PgUp PgDn scroll · v or Esc close']]) {
    world.term.size = { columns, rows };
    world.term.handlers.onResize(world.term.size);
    world.clock.flush();
    assert.equal(words(), keys);
    assert.equal(world.lines().at(-1), keys);
  }
  // A screen too small for a box has the bar alone.
  // Also one narrower than the words: the bar is cut as any bar.
  for (const [columns, bar] of [[19, ' v or Esc close'], [18, ' v or Esc close'], [10, ' v or Esc…']]) {
    world.term.size = { columns, rows: 24 };
    world.term.handlers.onResize(world.term.size);
    world.clock.flush();
    assert.ok(!world.text().includes('╭'));
    assert.equal(world.lines().at(-1), bar);
  }
});

test('a log that grows behind an open box leaves its text where it is', () => {
  const world = longBox();
  world.key('down', 'down');
  const before = boxRows(world);
  for (let i = 0; i < 30; i += 1) world.row(100 + i, call(), `14:20:00  ssh   web1    ok  0.4s  echo ${i}`);
  assert.deepEqual(boxRows(world), before);
  world.key('esc');
  assert.ok(world.text().includes('echo 29'));
});

test('after a box, a scroll to the top of the log and f still selects the newest row', () => {
  const world = fixture({ targets: TARGETS });
  ready(world);
  for (let i = 0; i < 30; i += 1) world.row(i, call(), `14:20:00  ssh   web1    ok  0.4s  echo ${i}`);
  world.key('v', 'down', 'pagedown', 'esc');
  for (let i = 0; i < 60; i += 1) world.key('up');
  assert.ok(selectedLine(world).endsWith('echo 0'));
  world.key('f', 'up', 'up');
  assert.ok(selectedLine(world).endsWith('echo 29'));
});

test('a box dims the screen behind it with colour, and not with NO_COLOR or TERM=dumb', () => {
  for (const [env, dimmed] of [[{}, true], [{ NO_COLOR: '1' }, false], [{ TERM: 'dumb' }, false]]) {
    const world = fixture({ env, targets: TARGETS });
    ready(world);
    world.row(1, call(), '14:20:00  ssh   web1    ok  0.4s  uptime');
    world.key('v');
    assert.equal(world.lines()[0].startsWith('\u001b[2m'), dimmed, JSON.stringify(env));
    assert.equal(world.lines().at(-1).startsWith('\u001b[2m'), dimmed);
    // The box itself has no code; the screen beside it is dimmed.
    assert.ok(boxRows(world).every((line) => !/[╭│╰].*[╮│╯]/.exec(line)[0].includes('\u001b')));
    world.key('v');
    assert.ok(!world.text().includes('\u001b[2m'));
  }
});

// The boxes as they are drawn, row by row.
test('the box of a target with a long rule list, scrolled to the middle, on 80 by 24', () => {
  const world = longBox();
  world.key('down', 'down', 'down', 'down');
  assert.deepEqual(boxRows(world).map((line) => line.trim()), [
    '╭─ ssh  web1 ───────────────────────────────────────────── 5-19 of 28 ─╮',
    '│ allow:                                                              ░│',
    '│   uptime                                                            ░│',
    '│   df -h                                                             █│',
    '│   free -m                                                           █│',
    '│   whoami                                                            █│',
    '│   hostname                                                          █│',
    '│   date                                                              █│',
    '│   uname -a                                                          █│',
    '│   ls /var/log                                                       █│',
    '│   ls /srv                                                           █│',
    '│   cat /etc/os-release                                               ░│',
    '│   tail -n 200 /var/log/nginx/error.log                              ░│',
    '│   tail -n 200 /var/log/nginx/access.log                             ░│',
    '│   systemctl status nginx                                            ░│',
    '│   systemctl status ssh                                              ░│',
    '╰─ ↑↓ PgUp PgDn scroll · v or Esc close ───────────────────────────────╯',
  ]);
});

test('the box of a row of the log, short: the same size, with blank lines and no bar', () => {
  const world = fixture({ rows: 24, targets: TARGETS });
  ready(world);
  world.screen.rows.record({
    id: 3, entry: { ts: NOW, event: 'target_down', kind: 'mcp', target: 'docs', message: 'the MCP server did not answer server/discover' }, project: null, stream: 'stderr',
  });
  world.screen.rows.text('stderr', '14:20:10  mcp   docs        DOWN\n', true);
  world.clock.flush();
  world.key('v');
  assert.deepEqual(boxRows(world).map((line) => line.trim()), [
    '╭─ 14:20:10  mcp  docs ────────────────────────────────────────────────╮',
    '│ 14:20:10  mcp   docs        DOWN                                     │',
    '│ reason: the MCP server did not answer server/discover                │',
    '│                                                                      │',
    '│                                                                      │',
    '│                                                                      │',
    '│                                                                      │',
    '│                                                                      │',
    '│                                                                      │',
    '│                                                                      │',
    '│                                                                      │',
    '│                                                                      │',
    '│                                                                      │',
    '│                                                                      │',
    '│                                                                      │',
    '│                                                                      │',
    '╰─ v or Esc close ─────────────────────────────────────────────────────╯',
  ]);
});

test('the box of the same target on 80 by 24 and on 40 by 12', () => {
  assert.deepEqual(boxRows(longBox()).map((line) => line.trim()), [
    '╭─ ssh  web1 ───────────────────────────────────────────── 1-15 of 28 ─╮',
    '│ status: UP                                                          █│',
    '│ description: web servers                                            █│',
    '│ allowed: 22 rules                                                   █│',
    '│                                                                     █│',
    '│ allow:                                                              █│',
    '│   uptime                                                            █│',
    '│   df -h                                                             █│',
    '│   free -m                                                           █│',
    '│   whoami                                                            ░│',
    '│   hostname                                                          ░│',
    '│   date                                                              ░│',
    '│   uname -a                                                          ░│',
    '│   ls /var/log                                                       ░│',
    '│   ls /srv                                                           ░│',
    '│   cat /etc/os-release                                               ░│',
    '╰─ ↑↓ PgUp PgDn scroll · v or Esc close ───────────────────────────────╯',
  ]);
  assert.deepEqual(boxRows(longBox({ columns: 40, rows: 12 })), [
    '╭─ ssh  web1 ────────────── 1-8 of 30 ─╮',
    '│ status: UP                          █│',
    '│ description: web servers            █│',
    '│ allowed: 22 rules                   ░│',
    '│                                     ░│',
    '│ allow:                              ░│',
    '│   uptime                            ░│',
    '│   df -h                             ░│',
    '│   free -m                           ░│',
    '╰─ ↑↓ scroll · v or Esc close ─────────╯',
  ]);
});

const MANY = Array.from({ length: 23 }, (_, i) => ({
  project: null, target: `web${i + 1}`, kind: 'ssh', description: '',
}));
const chosen = (world) => /web\d+/.exec(selectedLine(world))[0];

test('in the list PgUp and PgDn move by the rows it shows, Home and End to the first and the last target', () => {
  const world = fixture({ rows: 40, targets: MANY });
  world.open();
  world.key('tab');
  for (const [key, name] of [['pagedown', 'web11'], ['pagedown', 'web21'], ['pagedown', 'web23'], ['pageup', 'web13'],
    ['end', 'web23'], ['home', 'web1'], ['pageup', 'web1'], ['down', 'web2']]) {
    world.key(key);
    assert.equal(chosen(world), name, key);
  }
  // A smaller window shows 8 rows, and a page is 8.
  world.term.size = { columns: 80, rows: 20 };
  world.term.handlers.onResize();
  world.key('home', 'pagedown');
  assert.equal(chosen(world), 'web9');
});

test('the list keys do nothing without a target, and in the log PgUp, Home and End still move the log', () => {
  const world = fixture({ targets: [] });
  world.open();
  world.key('tab', 'pagedown', 'pageup', 'home', 'end');
  assert.equal(world.screen.state.s.tableSel, 0);
  const other = fixture({ rows: 40, targets: MANY });
  other.open();
  other.key('pagedown', 'end', 'home');
  assert.equal(other.screen.state.s.tableSel, 0);
});

test('t hides a long list with its bar and shows it again with the selection, and v opens the box of the chosen target', () => {
  const world = fixture({ rows: 40, targets: MANY });
  world.open();
  world.key('tab', 'end', 't');
  assert.ok(!world.text().includes('░') && !world.text().includes(' of 23 '));
  world.key('t', 'tab');
  assert.equal(chosen(world), 'web23');
  assert.ok(world.text().includes(' 14-23 of 23 '));
  world.key('v');
  assert.ok(world.text().includes('╭─ ssh  web23'));
});
