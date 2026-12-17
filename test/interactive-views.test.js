import test from 'node:test';
import assert from 'node:assert/strict';
import { clock, statusColor } from '../src/audit.js';
import { WORDS } from '../src/interactive/data.js';
import { fieldsOf } from '../src/interactive/fields.js';
import {
  MIN_COLUMNS, MIN_ROWS, OTHER_RULES, TOO_SMALL, fits, initialState, putData, reduce, view,
} from '../src/interactive/views.js';
import { DEFAULT_FORMAT, makeLogPrinter, placesOf } from '../src/log-format.js';
import {
  CONNECTION, FULL, MARK, portsOf, projectOf, targetsOf,
} from './interactive-fixtures.js';

const CODE = /\u001b\[([0-9;]*)m/g;
// The codes that the screen lets through: the reset and the colours of a status.
const LET_THROUGH = new Set(['0', ...['OK', 'WARN', 'DOWN'].map(statusColor)]);
// Every sign that a terminal does not show as it is, the escape sign too.
const UNSAFE = /[\u0000-\u001f\u007f-\u009f\u061c\u200b-\u200f\u2028\u2029\u202a-\u202e\u2060-\u2064\u2066-\u2069\ufeff]/;
const SIZES = [[60, 10], [60, 24], [80, 24], [160, 50], [61, 11], [100, 12]];

const plain = (line) => line.replace(CODE, '');
const width = (line) => [...plain(line)].reduce((sum, sign) => sum + placesOf(sign), 0);

// Exactly rows lines, each at most columns places, no sign that moves the cursor, and colour codes only with color and
// only those that the screen lets through.
function checkLines(lines, { columns, rows, color }, what = '') {
  assert.equal(lines.length, rows, `${what}: ${columns}x${rows}`);
  for (const line of lines) {
    assert.equal(typeof line, 'string');
    assert.ok(width(line) <= columns, `${what}: ${columns}x${rows}: ${JSON.stringify(line)} is ${width(line)} places`);
    assert.ok(!UNSAFE.test(plain(line)), `${what}: ${JSON.stringify(line)}`);
    const codes = [...line.matchAll(CODE)].map((match) => match[1]);
    if (!color) assert.deepEqual(codes, [], what);
    for (const code of codes) assert.ok(LET_THROUGH.has(code), `${what}: code ${code}`);
  }
}

// The made-up projects of the example of the plan: billing runs here, the default elsewhere, shop is stopped.
const LAST_BILLING = '2026-12-15T14:01:50.000Z';
const LAST_DEFAULT = '2026-12-15T14:02:11.000Z';
const billingTargets = targetsOf({
  ssh: [{ name: 'web1', host: 'web1.example.com', allow: ['uptime'] }],
  redis: [{ name: 'cache', host: '192.0.2.22', allow: ['GET *'] }],
  kafka: [{ name: 'events', bootstrap: '192.0.2.25:9092', allow: ['topics --list'] }],
});
const defaultTargets = targetsOf({
  ssh: ['app1', 'app2', 'app3', 'app4', 'app5', 'app6'].map((name, i) => ({ name, host: `192.0.2.${i + 1}`, allow: ['uptime'] })),
});
const shopTargets = targetsOf({
  ssh: [{
    name: 'web1', host: 'web1.example.com', description: 'web box', allow: ['uptime', 'df -h'], block: ['rm *'],
  }],
  http: [{
    name: 'api', baseUrl: 'https://web1.example.com', description: `status api of the shop ${'x'.repeat(60)}`, allow: ['GET /status'],
  }],
  postgres: [{
    name: 'db1', host: '192.0.2.10', database: 'shop', user: 'reader', passwordEnv: 'PG_PASS', description: 'shop\u001b[2Jdb', allow: ['select 1'],
  }],
  local: [{ name: 'infra', cwd: '/srv/infra', allow: ['ls'] }],
});
const PROJECTS = [projectOf(null, defaultTargets), projectOf('billing', billingTargets), projectOf('shop', shopTargets)];

const live = (targets, state = () => 'up') => targets.map((item, i) => ({
  kind: item.kind, name: item.name, state: state(i), otherRules: false,
}));
const SESSIONS = [
  {
    project: null, word: WORDS.elsewhere, pid: 41, startedAt: 'x', targets: live(defaultTargets, (i) => (i === 5 ? 'down' : 'up')), moreTargets: 0, calls: 132, lastCall: LAST_DEFAULT,
  },
  {
    project: 'billing', word: WORDS.here, pid: 42, startedAt: 'x', targets: live(billingTargets), moreTargets: 0, calls: 12, lastCall: LAST_BILLING,
  },
  {
    project: 'shop', word: WORDS.stopped, pid: null, startedAt: null, targets: [], moreTargets: 0, calls: 0, lastCall: null,
  },
];

const world = (extra = {}) => putData(initialState(), {
  projects: PROJECTS, problem: null, sessions: SESSIONS, ...extra,
});
// The state after the keys, each through reduce; the actions of the keys too.
function press(state, ...keys) {
  let s = state;
  const actions = [];
  for (const key of keys) {
    const r = reduce(s, key);
    s = r.state;
    actions.push(r.action);
  }
  return { state: s, actions };
}
const go = (state, ...keys) => press(state, ...keys).state;

test('the limits and the texts', () => {
  assert.equal(MIN_COLUMNS, 60);
  assert.equal(MIN_ROWS, 10);
  assert.equal(OTHER_RULES, 'The running session has other rules. Stop and start the project to use these.');
  assert.match(TOO_SMALL, /too small/);
});

test('under 60 columns or 10 rows the screen only says that the window is too small', () => {
  for (const [columns, rows] of [[59, 24], [80, 9], [20, 5], [1, 1], [3, 30], [59, 9]]) {
    for (const color of [false, true]) {
      const lines = view(world(), { columns, rows, color });
      checkLines(lines, { columns, rows, color }, 'too small');
      assert.ok(!lines.join('').includes('billing'));
    }
  }
  const lines = view(world(), { columns: 59, rows: 24, color: false });
  assert.equal(lines.filter((line) => line !== '').join(' ').replace(/\s+/g, ' ').trim(), TOO_SMALL);
  // fits: whether a size shows the screens, and with them the message line.
  assert.deepEqual([[60, 10], [59, 10], [60, 9], [200, 50]].map(([columns, rows]) => fits({ columns, rows })), [true, false, false, true]);
  assert.deepEqual(view(world(), { columns: 59, rows: 0, color: false }), []);
  assert.deepEqual(view(world(), { columns: 0, rows: 3, color: false }), ['', '', '']);
});

test('the projects screen at 80 columns: every project, its state, its targets, its calls and the time of the last', () => {
  const lines = view(world(), { columns: 80, rows: 24, color: false });
  const row = (mark, name, word, targets, calls = '', last = '') => `${mark}${name.padEnd(11)}  ${word.padEnd(26)}  ${targets.padEnd(16)}  ${calls.padStart(5)}  ${last}`.trimEnd();
  assert.deepEqual(lines, [
    ` ksproxy${' '.repeat(80 - 8 - 21)}3 projects, 2 running`,
    row(' ', 'PROJECT', 'STATE', 'TARGETS', 'CALLS', 'LAST CALL'),
    row('>', 'default', 'running elsewhere', '5 up, 1 down', '132', clock(LAST_DEFAULT)),
    row(' ', 'billing', 'running here', '3 up', '12', clock(LAST_BILLING)),
    row(' ', 'shop', 'stopped', '4'),
    ...Array(18).fill(''),
    ' enter targets   s start   x stop   l log   d doctor   ? help   q quit',
  ]);
});

test('the projects screen at 60 and 160 columns: the calls go first when the row is too wide, the keys that do not fit too', () => {
  const narrow = view(world(), { columns: 60, rows: 10, color: false });
  checkLines(narrow, { columns: 60, rows: 10, color: false }, 'projects 60');
  assert.equal(narrow[0], ` ksproxy${' '.repeat(60 - 8 - 21)}3 projects, 2 running`);
  assert.equal(narrow[1], ` ${'PROJECT'.padEnd(11)}  ${'STATE'.padEnd(26)}  TARGETS`);
  assert.equal(narrow[2], `>${'default'.padEnd(11)}  ${'running elsewhere'.padEnd(26)}  5 up, 1 down`);
  assert.equal(narrow[9], ' enter targets   s start   x stop   l log   ? help   q quit');
  const wide = view(world(), { columns: 160, rows: 50, color: false });
  checkLines(wide, { columns: 160, rows: 50, color: false }, 'projects 160');
  assert.equal(wide[0], ` ksproxy${' '.repeat(160 - 8 - 21)}3 projects, 2 running`);
  assert.equal(wide[3], ` ${'billing'.padEnd(11)}  ${'running here'.padEnd(26)}  ${'3 up'.padEnd(16)}  ${'12'.padStart(5)}  ${clock(LAST_BILLING)}`);
  assert.equal(wide[49], ' enter targets   s start   x stop   l log   d doctor   ? help   q quit');
});

test('a project whose inventory cannot be read stands in the list with its error in place of its targets', () => {
  const broken = projectOf('broken', [], 'inventory /home/someone/.config/ksproxy/projects/broken.json is not valid JSON at line 3, column 7');
  const s = putData(world(), { projects: [...PROJECTS, broken], problem: 'cannot read /home/someone/.config/ksproxy/projects: EACCES' });
  const lines = view(s, { columns: 160, rows: 12, color: false });
  checkLines(lines, { columns: 160, rows: 12, color: false });
  assert.equal(lines[5], ` ${'broken'.padEnd(11)}  ${''.padEnd(26)}  ${broken.error}`);
  assert.equal(lines[10], ' cannot read /home/someone/.config/ksproxy/projects: EACCES');
  // A message of the main loop comes first.
  const told = putData(s, { message: 'Stop it with Ctrl-C in its terminal.' });
  assert.equal(view(told, { columns: 160, rows: 12, color: false })[10], ' Stop it with Ctrl-C in its terminal.');
});

test('no project yet: the screen says how to make one, and no key acts on a project', () => {
  const s = putData(initialState(), { projects: [], problem: null, sessions: [] });
  const lines = view(s, { columns: 80, rows: 12, color: false });
  checkLines(lines, { columns: 80, rows: 12, color: false });
  assert.equal(lines[0], ` ksproxy${' '.repeat(80 - 8 - 21)}0 projects, 0 running`);
  assert.equal(lines[2], ' No inventory file yet. Run ksproxy init to make one.');
  for (const key of ['s', 'x', 'd', 'enter', 'up', 'down', 'end']) {
    const r = reduce(s, key);
    assert.equal(r.action, null, key);
    assert.equal(r.state.screen, 'projects', key);
  }
  // The log of no project is the log of all of them, and a does not make it the log of one.
  const log = go(s, 'l');
  assert.equal(log.log.all, true);
  assert.equal(reduce(log, 'a').state, log);
});

test('more projects than fit: the list scrolls with the selection, which keeps its place when rows move', () => {
  const many = Array.from({ length: 40 }, (_, i) => projectOf(`p${String(i).padStart(2, '0')}`, shopTargets));
  let s = putData(initialState(), { projects: many, sessions: [] });
  s = go(s, ...Array(20).fill('j'));
  const lines = view(s, { columns: 80, rows: 10, color: false });
  checkLines(lines, { columns: 80, rows: 10, color: false });
  const shown = lines.slice(2, 8).map((line) => line.slice(0, 4));
  assert.deepEqual(shown, [' p17', ' p18', ' p19', '>p20', ' p21', ' p22']);
  // A project added before the selection, and one removed: the selection stays on p20.
  s = putData(s, { projects: [projectOf('a-new', []), ...many.filter((p) => p.name !== 'p03')] });
  assert.ok(view(s, { columns: 80, rows: 10, color: false }).some((line) => line.startsWith('>p20')));
  // The selected project goes: the selection takes the row that is now at its place.
  s = putData(s, { projects: many.filter((p) => p.name !== 'p20') });
  assert.ok(view(s, { columns: 80, rows: 10, color: false }).some((line) => line.startsWith('>p21')));
  s = go(s, 'home');
  assert.ok(view(s, { columns: 80, rows: 10, color: false })[2].startsWith('>p00'));
  s = go(s, 'end');
  assert.equal(view(s, { columns: 80, rows: 10, color: false })[7].slice(0, 4), '>p39');
  // A page is the height of the list at the size that putData was told of: 80 x 24 until then.
  s = go(s, 'pageup');
  assert.ok(view(s, { columns: 80, rows: 10, color: false }).some((line) => line.startsWith('>p18')));
  s = go(s, 'pagedown', 'k', 'up', 'down');
  assert.ok(view(s, { columns: 80, rows: 10, color: false }).some((line) => line.startsWith('>p38')));
  s = putData(go(s, 'home'), { size: { columns: 80, rows: 20 } });
  assert.ok(view(go(s, 'pagedown'), { columns: 80, rows: 20, color: false }).some((line) => line.startsWith('>p16')));
});

test('the targets of a project: name, kind, state, number of rules and the description, cleaned and cut, no connection', () => {
  const s = go(world(), 'j', 'j', 'enter');
  assert.equal(s.screen, 'targets');
  const lines = view(s, { columns: 80, rows: 12, color: false });
  checkLines(lines, { columns: 80, rows: 12, color: false });
  const row = (mark, name, kind, state, allow, block, description) => `${mark}${name.padEnd(10)}  ${kind.padEnd(8)}  ${state.padEnd(10)}  ${allow.padStart(5)}  ${block.padStart(5)}  ${description}`.trimEnd();
  assert.deepEqual(lines, [
    ` ksproxy  shop${' '.repeat(80 - 14 - 7)}stopped`,
    row(' ', 'NAME', 'KIND', 'STATE', 'ALLOW', 'BLOCK', 'DESCRIPTION'),
    row('>', 'web1', 'ssh', '', '2', '1', 'web box'),
    row(' ', 'infra', 'local', '', '1', '0', ''),
    // Cut at the end of the screen, with an ellipsis.
    row(' ', 'api', 'http', '', '1', '0', `status api of the shop ${'x'.repeat(80 - 49 - 23 - 1)}\u2026`),
    row(' ', 'db1', 'postgres', '', '1', '0', 'shop\\u001b[2Jdb'),
    '', '', '', '', '',
    ' enter settings   r reconnect   l log   esc back   ? help   q quit',
  ]);
  for (const value of CONNECTION) assert.ok(!lines.join('\n').includes(value), value);
  for (const [columns, rows] of SIZES) {
    for (const color of [false, true]) checkLines(view(s, { columns, rows, color }), { columns, rows, color }, 'targets');
  }
});

test('one project: its targets in a state of a later version, the targets the session does not list, and allow any', () => {
  const [item] = targetsOf({ ssh: [{ name: 'build1', host: 'web1.example.com', allow: 'any' }] });
  const sessions = [{
    project: 'build',
    word: WORDS.here,
    pid: 5,
    startedAt: 'x',
    targets: [{
      kind: 'ssh', name: 'build1', state: 'waiting', otherRules: false,
    }, {
      kind: 'ssh', name: 'web2', state: 'up', otherRules: false,
    }],
    moreTargets: 3,
    calls: 0,
    lastCall: null,
  }];
  const s = putData(initialState(), { projects: [projectOf('build', [item])], sessions });
  const lines = view(s, { columns: 80, rows: 12, color: true });
  checkLines(lines, { columns: 80, rows: 12, color: true });
  assert.equal(lines[0], ` ksproxy${' '.repeat(80 - 8 - 20)}1 project, 1 running`);
  assert.match(lines[2], /^>build +running here +1 up, 1 other, 3 more$/);
  const targets = view(go(s, 'enter'), { columns: 80, rows: 12, color: true });
  checkLines(targets, { columns: 80, rows: 12, color: true });
  assert.match(targets[2], /^>build1 +ssh +waiting +any +0$/);
  assert.match(targets[3], /^ web2 +ssh +\u001b\[32mup\u001b\[0m +- +- *$/);
});

test('the targets of a running project carry their state, coloured only with color, and the targets of the session alone', () => {
  const extra = {
    kind: 'ssh', name: 'gone1', state: 'down', otherRules: true,
  };
  const s0 = putData(world(), {
    sessions: SESSIONS.map((v) => (v.project === 'billing' ? { ...v, targets: [{ ...v.targets[0], state: 'down' }, ...v.targets.slice(1), extra] } : v)),
  });
  const s = go(s0, 'j', 'enter');
  const plainLines = view(s, { columns: 80, rows: 12, color: false });
  checkLines(plainLines, { columns: 80, rows: 12, color: false });
  assert.match(plainLines[0], /^ ksproxy {2}billing +running here$/);
  assert.match(plainLines[2], /^>web1 +ssh +down +1 +0$/);
  assert.match(plainLines[3], /^ cache +redis +up +1 +0$/);
  assert.match(plainLines[5], /^ gone1 +ssh +down +- +- *$/);
  const colored = view(s, { columns: 80, rows: 12, color: true });
  checkLines(colored, { columns: 80, rows: 12, color: true });
  assert.ok(colored[2].includes(`\u001b[${statusColor('DOWN')}mdown\u001b[0m`));
  assert.ok(colored[3].includes(`\u001b[${statusColor('UP')}mup\u001b[0m`));
  assert.deepEqual(colored.map(plain), plainLines);
});

test('the screen of one target shows the word of its state only, never a reason: one can name a host, a port or a file', () => {
  // Reasons as a program or a server gives them. A TargetView of sessionView has no reason; one that had would still
  // show only its state.
  const reasons = {
    web1: 'ssh: Could not resolve hostname bastion1: Name or service not known',
    cache: 'port 18001 is already in use',
    events: 'kubeconfig not found: /home/someone/kube.yaml',
  };
  const states = { web1: 'down', cache: 'skipped', events: 'skipped' };
  const sessions = SESSIONS.map((v) => (v.project === 'billing'
    ? { ...v, targets: v.targets.map((t) => ({ ...t, state: states[t.name], reason: reasons[t.name] })) }
    : v));
  const s = go(putData(world(), { sessions }), 'j', 'enter');
  ['web1', 'cache', 'events'].forEach((name, i) => {
    const one = go(s, ...Array(i).fill('j'), 'enter');
    assert.equal(one.target.name, name);
    for (const [columns, rows] of [...SIZES, [160, 40]]) {
      for (const color of [false, true]) {
        const lines = view(one, { columns, rows, color });
        checkLines(lines, { columns, rows, color }, name);
        assert.equal(lines[1], ` state                  ${states[name]}`, `${name} at ${columns}x${rows}`);
        for (const value of [reasons[name], ...CONNECTION, 'resolve', 'in use', 'not found']) {
          assert.ok(!lines.join('\n').includes(value), `${name} at ${columns}x${rows}: ${value}`);
        }
      }
    }
  });
});

test('texts of an agent cannot move the cursor, colour a cell, write over the next row or shift a column', () => {
  const nasty = 'a b\u001b[2J\u001b[31mRED\r\nnext\u0007\u009b2J\u202eevil\u4e2d\u6587e\u0301\ud83d\ude00\u3000end';
  const rawItem = {
    kind: 'ssh', name: nasty, target: null, raw: { name: nasty, host: nasty }, tunnel: false,
  };
  const broken = projectOf('broken', [rawItem, { ...rawItem, name: null, raw: { host: 1 } }], `inventory is not valid: ssh "${nasty}": host: must match`);
  const views = [...SESSIONS, {
    project: 'broken',
    word: WORDS.noRequests,
    pid: 43,
    startedAt: nasty,
    targets: [{
      kind: 'ssh', name: nasty, state: 'down', otherRules: true,
    }, {
      kind: nasty, name: 'x1', state: nasty, otherRules: false,
    }],
    moreTargets: 2,
    calls: 3,
    lastCall: nasty,
  }];
  let s = putData(initialState(), { projects: [...PROJECTS, broken], sessions: views, message: nasty });
  for (const [columns, rows] of SIZES) {
    for (const color of [false, true]) checkLines(view(s, { columns, rows, color }), { columns, rows, color }, 'projects');
  }
  const list = view(s, { columns: 160, rows: 12, color: false });
  assert.ok(list[5].startsWith(` broken       ${WORDS.noRequests}  ${'inventory is not valid: ssh "a b\\u001b[2J'}`), list[5]);
  assert.ok(list[10].startsWith(' a b\\u001b[2J\\u001b[31mRED\\u000d\\u000anext\\u0007\\u009b2J\\u202eevil\u4e2d\u6587e\u0301\ud83d\ude00'), list[10]);
  s = go(putData(s, { message: null }), 'end', 'enter');
  for (const [columns, rows] of SIZES) {
    for (const color of [false, true]) checkLines(view(s, { columns, rows, color }), { columns, rows, color }, 'targets');
  }
  const lines = view(s, { columns: 160, rows: 14, color: false });
  // The cells before the last are plain ASCII: a space, a wide sign or a mark of the agent is written as \uXXXX, so the
  // columns stay in their place.
  const name = 'a\\u0020b\\u001b[2J\\u001b[31mRED\\u000d\\u000anext\\u0007\\u009b2J\\u202eevil\\u4e2d\\u6587e\\u0301\\ud83d\\ude00\\u3000end';
  const header = lines.findIndex((line) => line.includes('KIND'));
  const kindAt = lines[header].indexOf('KIND');
  const table = lines.slice(header + 1, header + 4);
  assert.deepEqual(table.map((line) => line.indexOf('ssh')), [kindAt, kindAt, -1], lines.join('\n'));
  assert.ok(table[0].includes(name.slice(0, 30)), lines.join('\n'));
  assert.ok(table.every((line) => !line.includes('\u4e2d')));
  // The rows of one target of the session alone, of a raw entry and of a raw entry without a name.
  for (const keys of [['enter'], ['j', 'enter'], ['j', 'j', 'enter'], ['j', 'j', 'j', 'enter']]) {
    const one = go(s, ...keys);
    for (const [columns, rows] of SIZES) {
      for (const color of [false, true]) checkLines(view(one, { columns, rows, color }), { columns, rows, color }, `target ${keys}`);
    }
  }
});

test('the screen of one target: its settings from the list of fields, its rules whole, no warning of check, no connection', () => {
  const full = targetsOf(FULL);
  const project = projectOf('shop', full);
  const sessions = [{
    project: 'shop', word: WORDS.here, pid: 1, startedAt: 'x', targets: live(full), moreTargets: 0, calls: 0, lastCall: null,
  }];
  const base = putData(initialState(), { projects: [project], sessions, size: { columns: 160, rows: 10 } });
  full.forEach((item, i) => {
    const s = go(base, 'enter', ...Array(i).fill('j'), 'enter');
    assert.equal(s.screen, 'target');
    assert.deepEqual({ kind: s.target.kind, name: s.target.name }, { kind: item.kind, name: item.name });
    for (const [columns, rows] of [...SIZES, [160, 80]]) {
      for (const color of [false, true]) {
        const lines = view(s, { columns, rows, color });
        checkLines(lines, { columns, rows, color }, `${item.kind} ${item.name}`);
        for (const value of [MARK, ...CONNECTION]) assert.ok(!lines.join('\n').includes(value), `${item.kind} ${item.name} at ${columns}x${rows}: ${value}`);
      }
    }
    // Scrolled to its end, every line of it has been on the screen.
    let seen = '';
    let at = s;
    for (let n = 0; n < 60; n += 1) {
      seen += view(at, { columns: 160, rows: 10, color: false }).join('\n');
      at = go(at, 'j');
    }
    for (const { name, value } of fieldsOf(item)) assert.ok(seen.includes(name) && seen.includes(value), `${item.kind}: ${name}`);
    for (const value of [MARK, ...CONNECTION]) assert.ok(!seen.includes(value), `${item.kind} ${item.name}: ${value}`);
  });
  const ssh = view(go(base, 'enter', 'enter'), { columns: 80, rows: 40, color: false });
  assert.equal(ssh[0], ` ksproxy  shop / ssh web1${' '.repeat(80 - 25 - 12)}running here`);
  assert.equal(ssh[1], ' state                  up');
  assert.deepEqual(ssh.slice(3, 5), [' description            web box', ' maxOutputKiB           2048']);
  assert.ok(ssh.includes(' allow'));
  assert.ok(ssh.includes('   uptime'));
  assert.ok(ssh.includes('   df -h'));
  assert.ok(ssh.includes(' block'));
  assert.ok(ssh.includes('   rm *'));
  assert.equal(ssh.at(-1), ' l log   esc back   ? help   q quit');
  const pgAt = full.findIndex((item) => item.kind === 'postgres');
  const pg = view(go(base, 'enter', ...Array(pgAt).fill('j'), 'enter'), { columns: 80, rows: 40, color: false });
  // The TLS mode of a target with a URL: only its scheme, https or plain http.
  for (const [name, scheme] of [['api', 'https'], ['es1', 'https'], ['mq1', 'http'], ['remote', 'https'], ['oauth1', 'http']]) {
    const at = full.findIndex((item) => item.name === name);
    const lines = view(go(base, 'enter', ...Array(at).fill('j'), 'enter'), { columns: 80, rows: 40, color: false });
    assert.ok(lines.includes(` tls                    ${scheme}`), `${name}:\n${lines.join('\n')}`);
  }
  // No warning of ksproxy check, such as that of plain http, which names the host.
  for (const name of ['pg', 'mq1']) {
    const at = full.findIndex((item) => item.name === name);
    const lines = view(go(base, 'enter', ...Array(at).fill('j'), 'enter'), { columns: 80, rows: 40, color: false });
    assert.ok(lines.some((line) => line.trim() === 'select *' || line.trim() === 'GET /api/queues'), name);
    assert.ok(!lines.some((line) => line.includes('warning') || line.includes('WARNING')), name);
  }
});

test('a long value or rule is wrapped onto the next lines, never cut', () => {
  const long = `GET /${'a'.repeat(150)}/end`;
  const [item] = targetsOf({ http: [{ name: 'api', baseUrl: 'https://web1.example.com', description: `d${'b'.repeat(120)}`, allow: [long] }] });
  const s = go(putData(initialState(), { projects: [projectOf('shop', [item])], sessions: [] }), 'enter', 'enter');
  const lines = view(s, { columns: 60, rows: 40, color: false });
  checkLines(lines, { columns: 60, rows: 40, color: false });
  // A line is broken at a space, and that space is left out.
  const text = lines.map((line) => line.trim()).join('');
  assert.ok(text.includes(long.replace(' ', '')), lines.join('\n'));
  assert.ok(text.includes(`d${'b'.repeat(120)}`));
});

test('the sentence when the running session has other rules, and a target that only the session has', () => {
  const sessions = SESSIONS.map((v) => (v.project === 'billing'
    ? {
      ...v,
      targets: [{ ...v.targets[0], otherRules: true }, ...v.targets.slice(1), {
        kind: 'ssh', name: 'gone1', state: 'up', otherRules: true,
      }],
    }
    : v));
  const s = go(putData(world(), { sessions }), 'j', 'enter');
  const first = view(go(s, 'enter'), { columns: 80, rows: 24, color: false });
  assert.ok(first.some((line) => line.trim() === OTHER_RULES), first.join('\n'));
  const second = view(go(s, 'j', 'enter'), { columns: 80, rows: 24, color: false });
  assert.ok(!second.some((line) => line.trim() === OTHER_RULES));
  const gone = view(go(s, 'end', 'enter'), { columns: 80, rows: 24, color: false });
  assert.ok(gone.some((line) => line.trim() === OTHER_RULES));
  assert.ok(gone.some((line) => line.trim() === 'This target runs in the session, and the inventory file no longer has it.'));
  // A target that went from the file and from the session while it was shown.
  const away = putData(go(s, 'enter'), {
    projects: PROJECTS.map((p) => (p.name === 'billing' ? { ...p, targets: [] } : p)),
    sessions: SESSIONS.map((v) => (v.project === 'billing' ? { ...v, targets: [] } : v)),
  });
  const lines = view(away, { columns: 80, rows: 24, color: false });
  assert.ok(lines.some((line) => line.trim() === 'This target is no longer in the inventory file.'));
  // A project that went while its targets were shown.
  const lost = putData(s, { projects: PROJECTS.filter((p) => p.name !== 'billing') });
  const lostLines = view(lost, { columns: 80, rows: 24, color: false });
  checkLines(lostLines, { columns: 80, rows: 24, color: false });
  assert.equal(lostLines[1], ' The inventory file of this project is no longer there.');
  assert.equal(reduce(lost, 'enter').state, lost);
  assert.equal(reduce(lost, 'r').action, null);
});

test('an entry of a file that is not valid: the error, then the fields of the list that it has, as set', () => {
  const rawItem = {
    kind: 'ssh', name: 'web1', target: null, raw: { name: 'web1', host: `${MARK}-60`, description: `${MARK}-61`, allow: ['uptime'] }, tunnel: false,
  };
  const broken = projectOf('broken', [rawItem], 'ssh "web1": host: must match');
  const s = go(putData(initialState(), { projects: [broken], sessions: [] }), 'enter');
  const list = view(s, { columns: 80, rows: 12, color: false });
  assert.equal(list[1], ' ssh "web1": host: must match');
  assert.match(list[3], /^>web1 +ssh +- +- *$/);
  const one = view(go(s, 'enter'), { columns: 80, rows: 12, color: false });
  assert.ok(one.some((line) => line.trim() === 'The inventory file is not valid: ssh "web1": host: must match'), one.join('\n'));
  assert.ok(one.some((line) => /^ description +set$/.test(line)));
  assert.ok(!one.some((line) => /^ (host|name) /.test(line)), one.join('\n'));
  assert.ok(!one.join('\n').includes(MARK));
});

// Log entries of two projects, a said line, and entries with texts of an agent.
const at = (s) => Date.parse(`2026-12-15T14:00:${String(s).padStart(2, '0')}.000Z`);
const item = (project, s, entry) => ({ project, time: at(s), entry: { ts: new Date(at(s)).toISOString(), ...entry } });
const ENTRIES = [
  item('shop', 1, { event: 'session_start', pid: 1 }),
  item('shop', 2, {
    tool: 'ssh_exec', target: 'web1', command: 'uptime', exitCode: 0, durationMs: 40,
  }),
  item('billing', 3, {
    tool: 'ssh_exec', target: 'web1', command: 'df -h', exitCode: 0, durationMs: 10,
  }),
  item('shop', 4, {
    tool: 'ssh_exec', target: 'web1', command: 'rm -rf /', decision: 'refused', reason: 'no rule allows it',
  }),
  item('shop', 6, { event: 'unknown_event' }),
  item('shop', 7, {
    tool: 'ssh_exec', target: 'web1', command: 'cat /etc/hosts', exitCode: 1, durationMs: 5,
  }),
  item('shop', 8, { message: { toString: 1 }, event: 'target_down', target: 'web1' }),
];
const SAID = [{
  project: 'shop', time: at(5), kind: 'mcp', target: 'jira', text: 'login was not remembered',
}];

function shopLog(extra = {}) {
  return go(world({ entries: ENTRIES, said: SAID, ...extra }), 'end', 'l');
}

// The lines of ksproxy log for the entries, by the printer of src/log-format.js.
function printed(entries, { columns, color, project = 'shop', several = false }) {
  const printers = new Map();
  const names = PROJECTS.flatMap((p) => p.targets.map((t) => ({ project: p.name, target: t.name })));
  return entries.map(({ project: owner, entry }) => {
    if (!printers.has(owner)) {
      const printer = makeLogPrinter({
        format: DEFAULT_FORMAT, project: several ? owner : project, several, verbose: true,
      });
      printer.setNames(several ? names : names.filter((n) => n.project === project));
      printers.set(owner, printer);
    }
    return `  ${printers.get(owner).line(entry, { width: columns - 2, color })}`;
  });
}

test('the log: a line with ruleAt shows the text of its rule that rulesOf of its project finds, else the index alone', () => {
  const entry = {
    tool: 'ssh_exec', target: 'web1', command: 'uptime', exitCode: 0, durationMs: 40, ruleAt: 'allow[0]', rulesVersion: 'a'.repeat(16),
  };
  const s = go(world({ entries: [item('shop', 2, entry)], said: [] }), 'end', 'l');
  const asked = [];
  const rulesOf = (project) => (kind, target, version, ruleAt) => {
    asked.push([project, kind, target, version, ruleAt]);
    return 'uptime';
  };
  assert.ok(view(s, { columns: 120, rows: 12, rulesOf })[1].endsWith('uptime  (rule: allow[0] uptime)'));
  assert.ok(asked.length > 0);
  for (const one of asked) assert.deepEqual(one, ['shop', 'ssh', 'web1', 'a'.repeat(16), 'allow[0]']);
  assert.ok(view(s, { columns: 120, rows: 12 })[1].endsWith('uptime  (rule: allow[0])'));
});

test('the log of a project: the lines of ksproxy log, and the lines a session said but did not log, with a mark', () => {
  const s = shopLog();
  assert.equal(s.screen, 'log');
  for (const color of [false, true]) {
    const lines = view(s, { columns: 100, rows: 12, color });
    checkLines(lines, { columns: 100, rows: 12, color }, 'log');
    const said = makeLogPrinter({ format: DEFAULT_FORMAT, project: 'shop', verbose: true });
    said.setNames(PROJECTS[2].targets.map((t) => ({ project: 'shop', target: t.name })));
    const [start, uptime, refused, cat] = printed([ENTRIES[0], ENTRIES[1], ENTRIES[3], ENTRIES[5]], { columns: 100, color });
    assert.deepEqual(lines, [
      ` ksproxy  log of shop${' '.repeat(100 - 21 - 9)}following`,
      cat,
      `* ${said.said({
        ts: new Date(at(5)).toISOString(), kind: 'mcp', target: 'jira', text: 'login was not remembered',
      })}`,
      refused, uptime, start,
      '', '', '', '', '',
      ' f refused only   / search   a all projects   space hold   esc back   ? help   q quit',
    ]);
  }
  for (const [columns, rows] of SIZES) {
    for (const color of [false, true]) checkLines(view(s, { columns, rows, color }), { columns, rows, color }, 'log');
  }
});

test('the log: an OPENING line shows no connection, and a search does not find one; every other line as ksproxy log', () => {
  const size = { columns: 100, rows: 12, color: false };
  const opening = item('shop', 1, {
    event: 'target_opening', kind: 'ssh', target: 'web1', message: 'web1.example.com, then 1 jump, through bastion1',
  });
  const skipped = item('shop', 2, {
    event: 'target_skipped', kind: 'ssh', target: 'web1', message: 'secret not found',
  });
  const s = shopLog({ entries: [opening, skipped], said: [] });
  const lines = view(s, size);
  checkLines(lines, size, 'log');
  // The line of ksproxy log for the entry without its text.
  const { message, ...bare } = opening.entry;
  assert.deepEqual(lines.slice(1, 3), [...printed([skipped], size), ...printed([{ ...opening, entry: bare }], size)]);
  assert.match(lines[2], /OPENING *$/);
  for (const value of CONNECTION) assert.ok(!lines.join('\n').includes(value), value);
  assert.deepEqual(view(go(s, '/', ...[...'bastion'], 'enter'), size)[1], ' No lines match.');
  assert.match(view(go(s, '/', ...[...'opening'], 'enter'), size)[1], /OPENING *$/);
});

test('a project with a port of the owner: it is no row of the targets, and its lines in the log line up with the others, without its way', () => {
  const raw = {
    portforwards: {
      ssh: [{
        name: 'the-admin-page-ui', to: '192.0.2.30:8080', host: 'bastion1', localPort: 18080, description: 'the admin page',
      }],
    },
    ssh: [{ name: 'web1', host: 'web1.example.com', allow: ['uptime'] }],
  };
  const project = projectOf('shop', targetsOf(raw), null, portsOf(raw));
  const port = (seconds, entry) => item('shop', seconds, { kind: 'fwd', target: 'the-admin-page-ui', ...entry });
  const entries = [
    port(1, { event: 'target_opening', message: 'the admin page' }),
    port(2, { event: 'target_up', description: 'the admin page', count: '127.0.0.1:18080' }),
    item('shop', 3, {
      tool: 'ssh_exec', target: 'web1', command: 'uptime', exitCode: 0, durationMs: 40,
    }),
    port(4, { event: 'target_down', message: 'its route does not answer' }),
    port(5, {
      event: 'forward_connection', ms: 12, bytesIn: 5, bytesOut: 7,
    }),
  ];
  const size = { columns: 100, rows: 12, color: false };
  const s = go(putData(initialState(), {
    projects: [project], problem: null, sessions: [], entries, said: [],
  }), 'enter');
  const targets = view(s, size);
  assert.ok(!targets.join('\n').includes('the-admin-page-ui'), targets.join('\n'));
  const lines = view(go(s, 'l'), size);
  checkLines(lines, size, 'log');
  const rows = lines.slice(1, 5);
  assert.match(rows[0], /fwd +the-admin-page-ui +DOWN +its route does not answer$/);
  assert.match(rows[1], /ssh +web1 +ok .* uptime$/);
  assert.match(rows[2], /fwd +the-admin-page-ui +UP +the admin page, 127\.0\.0\.1:18080$/);
  assert.match(rows[3], /fwd +the-admin-page-ui +OPENING$/);
  assert.equal(rows[1].indexOf(' ok '), rows[2].indexOf(' UP '), lines.join('\n'));
  assert.equal(lines[5], '', 'a connection of a port has no line');
});

test('texts of an agent in the log and in the lines a session said cannot move the cursor or colour a line', () => {
  const nasty = 'a b\u001b[2J\u001b[31mRED\r\nnext\u0007\u009b2J\u202eevil\u4e2d\u6587e\u0301\ud83d\ude00\u3000end';
  const entries = [item('shop', 1, {
    tool: 'ssh_exec', target: nasty, command: nasty, decision: 'refused', reason: nasty,
  }), item(nasty, 2, { event: 'target_down', target: nasty, message: nasty })];
  const said = [{
    project: 'shop', time: at(3), kind: nasty, target: nasty, text: nasty,
  }, {
    project: nasty, time: at(4), kind: 'mcp', target: 'jira', text: nasty,
  }];
  const s = shopLog({ entries, said });
  for (const state of [s, go(s, 'a'), go(s, '/', ...[...'next'], 'enter'), go(s, '/', '\u001b', '\u0007', 'enter')]) {
    for (const [columns, rows] of SIZES) {
      for (const color of [false, true]) checkLines(view(state, { columns, rows, color }), { columns, rows, color }, 'log');
    }
  }
  assert.equal(view(go(s, 'a'), { columns: 100, rows: 12, color: false }).filter((line) => line.startsWith('* ')).length, 2);
});

test('the log: f shows refused calls only, / searches, a shows every project, space holds', () => {
  const size = { columns: 100, rows: 12, color: false };
  const body = (s) => view(s, size).slice(1, 10).filter((line) => line !== '');
  const s = shopLog();
  const refused = go(s, 'f');
  assert.deepEqual(body(refused), printed([ENTRIES[3]], size));
  assert.match(view(refused, size)[0], /refused only$/);
  assert.match(view(refused, size)[11], /^ f all lines /);
  assert.equal(body(go(refused, 'f')).length, 5);
  // Search: typed, then enter; the typed line shows on the message line, and q is a sign there.
  let typing = go(s, '/', 'c', 'a', 't', 'space', 'x', 'backspace', 'backspace');
  assert.equal(typing.log.typing, 'cat');
  assert.equal(view(typing, size)[10], ' search: cat');
  assert.equal(view(typing, size)[11], ' enter search   esc cancel');
  // A question of the main loop while the search is typed, such as that of a quit by Ctrl-C, stands on the message line
  // in its place, so that it is seen; once answered, the search shows again.
  // The keys then answer it, as the footer says: enter and esc are no too, the search waits.
  const asked = putData(typing, { message: 'This stops shop. Quit? y/n' });
  assert.equal(view(asked, size)[10], ' This stops shop. Quit? y/n');
  assert.equal(view(asked, size)[11], ' y yes   ctrl-c yes   any other key no');
  assert.equal(view(asked, { ...size, columns: 60 })[11], ' y yes   ctrl-c yes   any other key no');
  assert.equal(view(putData(asked, { message: null }), size)[10], ' search: cat');
  assert.equal(view(putData(asked, { message: null }), size)[11], ' enter search   esc cancel');
  typing = go(typing, 'q', 'backspace', 'up', 'enter');
  assert.equal(typing.log.search, 'cat');
  assert.equal(typing.screen, 'log');
  assert.deepEqual(body(typing), printed([ENTRIES[5]], size));
  assert.match(view(typing, size)[0], /search: cat$/);
  assert.deepEqual(body(go(typing, '/', 'L', 'O', 'G', 'I', 'N', 'enter')), [body(s)[1]]);
  assert.equal(go(typing, '/', 'z', 'esc').log.search, 'cat');
  assert.deepEqual(view(go(typing, '/', 'z', 'z', 'z', 'enter'), size)[1], ' No lines match.');
  assert.equal(go(typing, '/', 'enter').log.search, '');
  for (const key of ['s', 'x', 'd', 'r', 'z', 'tab']) assert.equal(reduce(s, key).state, s, key);
  const capped = go(s, '/', ...Array(250).fill('a'));
  assert.equal(capped.log.typing.length, 200);
  // a: every project, the name of the project before the target.
  const all = go(s, 'a');
  const saidAll = makeLogPrinter({
    format: DEFAULT_FORMAT, project: 'shop', several: true, verbose: true,
  });
  saidAll.setNames(PROJECTS.flatMap((p) => p.targets.map((t) => ({ project: p.name, target: t.name }))));
  const [catAll, refusedAll] = printed([ENTRIES[5], ENTRIES[3]], { ...size, several: true });
  assert.deepEqual(body(all).slice(0, 3), [catAll, `* ${saidAll.said({
    ts: new Date(at(5)).toISOString(), kind: 'mcp', target: 'jira', text: 'login was not remembered',
  })}`, refusedAll]);
  assert.match(view(all, size)[0], /^ ksproxy {2}log of all projects/);
  assert.equal(go(all, 'a').log.all, false);
  // space: the screen holds; new lines do not move it until space again.
  const held = go(s, 'space');
  const more = [...ENTRIES, item('shop', 9, {
    tool: 'ssh_exec', target: 'web1', command: 'whoami', exitCode: 0, durationMs: 1,
  })];
  const heldLater = putData(held, { entries: more });
  assert.deepEqual(body(heldLater), body(s));
  assert.match(view(heldLater, size)[0], /held$/);
  assert.match(view(heldLater, size)[11], / space follow /);
  const following = go(heldLater, 'space');
  assert.deepEqual(body(following)[0], printed([more.at(-1)], size)[0]);
  assert.deepEqual(body(putData(s, { entries: more }))[0], printed([more.at(-1)], size)[0]);
});

test('the log scrolls down to older lines, holds, and comes back to the newest', () => {
  const many = Array.from({ length: 30 }, (_, i) => item('shop', i, {
    tool: 'ssh_exec', target: 'web1', command: `echo ${i}`, exitCode: 0, durationMs: 1,
  }));
  const size = { columns: 80, rows: 10, color: false };
  const s = putData(shopLog({ entries: many, said: [] }), { size });
  // The newest line is at the top; down moves toward older lines, up toward newer ones.
  const firstOf = (state) => view(state, size)[1];
  const lastOf = (state) => view(state, size).slice(1, 8).at(-1);
  assert.match(firstOf(s), /echo 29$/);
  const back = go(s, 'j', 'down');
  assert.match(firstOf(back), /echo 27$/);
  assert.notEqual(back.log.held, null);
  assert.match(firstOf(go(back, 'k')), /echo 28$/);
  assert.match(lastOf(go(back, 'end')), /echo 0$/);
  // The view stops at the oldest line: 30 lines, a body of 7.
  assert.equal(go(back, 'end').log.back, 23);
  assert.match(firstOf(go(back, 'end', 'k')), /echo 7$/);
  assert.match(firstOf(go(back, 'end', 'home')), /echo 29$/);
  assert.match(firstOf(go(back, 'pagedown')), /echo 20$/);
  assert.match(firstOf(go(back, 'pageup')), /echo 29$/);
  assert.match(firstOf(go(back, 'space')), /echo 29$/);
  // An empty log says so.
  const empty = putData(shopLog(), { entries: [], said: [] });
  assert.equal(view(empty, size)[1], ' No log lines yet.');
  assert.equal(go(empty, 'j').log.back, 0);
  assert.equal(go(empty, 'j').log.held, null);
});

test('help lists every key, and scrolls', () => {
  const s = go(world(), '?');
  assert.equal(s.screen, 'help');
  const lines = view(s, { columns: 80, rows: 60, color: false });
  checkLines(lines, { columns: 80, rows: 60, color: false });
  const text = lines.join('\n');
  for (const key of ['enter', 'esc', 'up', 'down', 'j', 'k', 'l', 'q', '?', 's', 'x', 'd', 'r', 'f', '/', 'a', 'space', 'ctrl-c', 'pageup', 'home']) {
    assert.ok(text.includes(key), key);
  }
  assert.ok(text.includes('*'));
  const small = { columns: 60, rows: 10, color: false };
  const top = view(s, small);
  const scrolled = view(go(s, 'j', 'j'), small);
  assert.equal(scrolled[1], top[3]);
  assert.deepEqual(view(go(s, 'end', 'j', 'j'), small), view(go(s, 'end'), small));
  assert.deepEqual(view(go(s, 'end', 'home'), small), top);
  for (const [columns, rows] of SIZES) {
    for (const color of [false, true]) checkLines(view(s, { columns, rows, color }), { columns, rows, color }, 'help');
  }
});

test('reduce on the projects screen: enter, the actions s, x and d, l, ?, q and ctrl-c', () => {
  const s = world();
  assert.deepEqual(reduce(s, 's').action, { type: 'start', project: null });
  assert.deepEqual(reduce(s, 'x').action, { type: 'stop', project: null });
  assert.deepEqual(reduce(s, 'd').action, { type: 'doctor', project: null });
  // A project of another terminal: the action is given, and the main loop says Stop it with Ctrl-C in its terminal.
  assert.deepEqual(reduce(go(s, 'j'), 'x').action, { type: 'stop', project: 'billing' });
  assert.deepEqual(reduce(go(s, 'j', 'j'), 's').action, { type: 'start', project: 'shop' });
  assert.deepEqual(reduce(s, 'q').action, { type: 'quit', key: 'q' });
  assert.deepEqual(reduce(s, 'ctrl-c').action, { type: 'quit', key: 'ctrl-c' });
  for (const key of ['s', 'x', 'd', 'q', 'ctrl-c']) assert.equal(reduce(s, key).state, s, key);
  const into = go(s, 'j', 'enter');
  assert.equal(into.screen, 'targets');
  assert.equal(into.project, 'billing');
  const log = go(s, 'j', 'l');
  assert.equal(log.screen, 'log');
  assert.equal(log.log.project, 'billing');
  assert.equal(log.log.all, false);
  assert.equal(go(s, '?').screen, 'help');
  // Keys that do nothing here give the same state and no action.
  for (const key of ['esc', 'r', 'f', '/', 'a', 'space', 'tab', 'left', 'right', 'delete', 'backspace', 'z', '\u4e2d']) {
    const r = reduce(s, key);
    assert.equal(r.state, s, key);
    assert.equal(r.action, null, key);
  }
});

test('reduce on the targets screen: r reconnects the selected target, esc goes back, the actions of projects do nothing', () => {
  const s = go(world(), 'j', 'enter', 'j');
  assert.deepEqual(reduce(s, 'r').action, {
    type: 'reconnect', project: 'billing', kind: 'redis', target: 'cache',
  });
  assert.deepEqual(reduce(go(world(), 'enter'), 'r').action, {
    type: 'reconnect', project: null, kind: 'ssh', target: 'app1',
  });
  for (const key of ['s', 'x', 'd', 'f', '/', 'a', 'space', 'tab', 'z']) {
    const r = reduce(s, key);
    assert.equal(r.state, s, key);
    assert.equal(r.action, null, key);
  }
  const back = go(s, 'esc');
  assert.equal(back.screen, 'projects');
  assert.equal(view(back, { columns: 80, rows: 12, color: false })[3][0], '>');
  const log = go(s, 'l');
  assert.equal(log.log.project, 'billing');
  assert.equal(go(log, 'esc').screen, 'targets');
  assert.equal(go(s, '?', 'esc').screen, 'targets');
  assert.equal(go(s, '?', '?').screen, 'targets');
  assert.equal(go(s, 'enter').screen, 'target');
  assert.deepEqual({ kind: go(s, 'enter').target.kind, name: go(s, 'enter').target.name }, { kind: 'redis', name: 'cache' });
  assert.deepEqual(reduce(s, 'q').action, { type: 'quit', key: 'q' });
  // A row without a name cannot be reconnected; a project without targets has nothing to go into.
  const raw = projectOf('broken', [{
    kind: 'ssh', name: null, target: null, raw: {}, tunnel: false,
  }], 'not valid');
  const noName = go(putData(initialState(), { projects: [raw], sessions: [] }), 'enter');
  assert.equal(reduce(noName, 'r').action, null);
  const empty = go(putData(initialState(), { projects: [projectOf('empty', [])], sessions: [] }), 'enter');
  assert.equal(reduce(empty, 'enter').state, empty);
  checkLines(view(empty, { columns: 80, rows: 12, color: false }), { columns: 80, rows: 12, color: false });
});

test('reduce on the screen of one target, the log and help: moves, esc and l, and the screens in a trail', () => {
  const target = go(world(), 'j', 'enter', 'enter');
  assert.equal(target.screen, 'target');
  for (const key of ['s', 'x', 'd', 'r', 'f', '/', 'a', 'space', 'enter', 'z']) {
    const r = reduce(target, key);
    assert.equal(r.state, target, key);
    assert.equal(r.action, null, key);
  }
  assert.equal(go(target, 'esc').screen, 'targets');
  assert.equal(go(target, 'esc', 'esc').screen, 'projects');
  assert.equal(go(target, 'esc', 'esc', 'esc').screen, 'projects');
  const log = go(target, 'l');
  assert.equal(log.log.project, 'billing');
  assert.equal(reduce(log, 'l').state, log);
  assert.equal(reduce(log, 'enter').state, log);
  assert.equal(go(log, 'esc').screen, 'target');
  // Back and forth between help and the log never makes the trail longer.
  const forth = go(log, '?', 'l', '?', 'l', '?', 'l');
  assert.equal(forth.screen, 'log');
  assert.equal(go(forth, 'esc').screen, 'target');
  // Help over the log goes back to the log, also when the log was opened from help over the projects.
  const helpOverLog = go(world(), 'j', '?', 'l', '?');
  assert.equal(helpOverLog.screen, 'help');
  assert.equal(go(helpOverLog, 'esc').screen, 'log');
  assert.equal(go(helpOverLog, 'esc', 'esc').screen, 'projects');
  assert.equal(go(helpOverLog, 'l', 'esc').screen, 'projects');
  assert.ok(go(log, '?', 'l', '?', 'l', '?').trail.length <= 4);
  // The log of the project under help.
  assert.equal(go(world(), 'j', '?', 'l').log.project, 'billing');
  assert.equal(go(world(), 'j', 'enter', '?', 'l').log.project, 'billing');
  assert.deepEqual(reduce(log, 'ctrl-c').action, { type: 'quit', key: 'ctrl-c' });
  assert.deepEqual(reduce(go(log, '/'), 'ctrl-c').action, { type: 'quit', key: 'ctrl-c' });
  assert.equal(reduce(go(log, '/'), 'q').action, null);
  const help = go(world(), '?');
  for (const key of ['s', 'x', 'enter', 'r', 'f', 'space']) assert.equal(reduce(help, key).state, help, key);
});

test('raw entries that share a name, or have none, are rows of their own: each can be selected and opened', () => {
  const raws = [
    { name: 'web1', host: 'x', description: `${MARK}-70` }, { name: 'web1', maxOutputKiB: `${MARK}-71` },
    { name: 'web2', description: 'b', maxOutputKiB: 22 }, { description: 1 }, { maxOutputKiB: 2, jumps: 2 },
  ];
  const items = raws.map((raw) => ({
    kind: 'ssh', name: typeof raw.name === 'string' ? raw.name : null, target: null, raw, tunnel: false,
  }));
  const s = go(putData(initialState(), { projects: [projectOf('broken', items, 'ssh: "web1" is used twice')], sessions: [] }), 'enter');
  const size = { columns: 80, rows: 14, color: false };
  const marked = (state) => view(state, size).filter((line) => line.startsWith('>'));
  const opened = (state) => view(go(state, 'enter'), size).filter((line) => /^ [A-Za-z]+ +set$/.test(line)).map((line) => line.trim().split(/ +/)[0]);
  const expected = [['description'], ['maxOutputKiB'], ['description', 'maxOutputKiB'], ['description'], ['maxOutputKiB']];
  const first = view(s, size).findIndex((line) => line.startsWith(' NAME')) + 1;
  for (let i = 0; i < raws.length; i += 1) {
    const at = go(s, ...Array(i).fill('j'));
    assert.equal(marked(at).length, 1);
    assert.equal(view(at, size).indexOf(marked(at)[0]), first + i, `row ${i}`);
    assert.deepEqual(opened(at), expected[i], `row ${i}`);
    assert.ok(!view(go(at, 'enter'), size).join('\n').includes(MARK));
  }
  // Five moves down stay on the last row, and up comes back through each.
  const last = go(s, ...Array(5).fill('j'));
  assert.equal(view(last, size).indexOf(marked(last)[0]), first + 4);
  assert.equal(view(go(last, 'k', 'k'), size).indexOf(marked(go(last, 'k', 'k'))[0]), first + 2);
  // The second web1 stays open when the file becomes valid: its target is found by kind and name.
  const second = go(s, 'j', 'enter');
  const [valid] = targetsOf({ ssh: [{ name: 'web1', host: 'web1.example.com', description: 'web box', allow: ['uptime'] }] });
  const fixed = putData(second, { projects: [projectOf('broken', [valid])] });
  assert.ok(view(fixed, size).includes(' description            web box'));
});

test('a key that changes nothing gives the same state', () => {
  const same = (state, ...keys) => {
    for (const key of keys) assert.equal(reduce(state, key).state, state, `${state.screen}: ${key}`);
  };
  const projects = world();
  same(projects, 'up', 'k', 'home', 'pageup');
  same(go(projects, 'end'), 'down', 'j', 'end', 'pagedown');
  const targets = go(projects, 'j', 'enter');
  same(targets, 'up', 'home');
  same(go(targets, 'end'), 'down', 'end');
  const target = go(targets, 'enter');
  same(target, 'up', 'k', 'home', 'pageup', 'down', 'j', 'end', 'pagedown');
  const help = go(projects, '?');
  same(help, 'up', 'home');
  same(go(help, 'end'), 'down', 'end');
  // A log that follows: down and end change nothing; a log shorter than the screen does not scroll, nor hold.
  const log = shopLog();
  same(log, 'down', 'j', 'end', 'pagedown', 'up', 'k', 'home', 'pageup');
  assert.equal(go(log, 'up').log.held, null);
  same(go(log, '/'), 'backspace', 'tab', 'up');
});

test('a page is never less than one row, and on the targets it is the rows under the error and the header', () => {
  const many = Array.from({ length: 30 }, (_, i) => projectOf(`p${String(i).padStart(2, '0')}`, []));
  const tiny = putData(initialState(), { projects: many, sessions: [], size: { columns: 80, rows: 3 } });
  assert.equal(go(tiny, 'pagedown').chosen.project.key, 'p01');
  assert.equal(go(tiny, 'pagedown', 'pagedown', 'pageup').chosen.project.key, 'p01');
  const raws = Array.from({ length: 20 }, (_, i) => ({
    kind: 'ssh', name: `t${String(i).padStart(2, '0')}`, target: null, raw: { name: `t${i}` }, tunnel: false,
  }));
  const error = `inventory is not valid: ${'a very long reason '.repeat(5)}`;
  const s = go(putData(initialState(), { projects: [projectOf('broken', raws, error)], sessions: [], size: { columns: 80, rows: 12 } }), 'enter');
  const lines = view(s, { columns: 80, rows: 12, color: false });
  const header = lines.findIndex((line) => line.startsWith(' NAME'));
  const height = 12 - 2 - header - 1;
  assert.equal(go(s, 'pagedown').chosen.target.at, height);
  const paged = view(go(s, 'pagedown'), { columns: 80, rows: 12, color: false });
  assert.ok(paged.some((line) => line.startsWith(`>t${String(height).padStart(2, '0')}`)));
});

test('an error above the targets that is longer than its lines ends with a mark', () => {
  const error = `inventory is not valid: ${'a very long reason '.repeat(20)}END`;
  const s = go(putData(initialState(), { projects: [projectOf('broken', [], error)], sessions: [] }), 'enter');
  const lines = view(s, { columns: 80, rows: 12, color: false });
  checkLines(lines, { columns: 80, rows: 12, color: false });
  assert.ok(lines[3].endsWith('\u2026'), lines[3]);
  assert.ok(!lines.join('').includes('END'));
  assert.ok(lines[4].startsWith(' NAME'));
  // A short error has no mark.
  const short = go(putData(initialState(), { projects: [projectOf('broken', [], 'not valid')], sessions: [] }), 'enter');
  assert.equal(view(short, { columns: 80, rows: 12, color: false })[1], ' not valid');
});

test('help scrolls on its own: the screen of a target is where it was after help', () => {
  const full = targetsOf(FULL);
  const base = putData(initialState(), { projects: [projectOf('shop', full)], sessions: [], size: { columns: 80, rows: 10 } });
  const target = go(base, 'enter', 'enter', 'j', 'j', 'j');
  const size = { columns: 80, rows: 10, color: false };
  const before = view(target, size);
  const after = go(target, '?', 'j', 'j', 'esc');
  assert.deepEqual(view(after, size), before);
  assert.notDeepEqual(view(go(target, '?', 'j', 'j'), size), view(go(target, '?'), size));
  assert.deepEqual(view(go(target, '?'), size), view(go(base, '?'), size));
});

test('a key clears the message of the main loop; putData keeps what it is not given', () => {
  const told = putData(world(), { message: 'Stop it with Ctrl-C in its terminal.' });
  assert.equal(told.message, 'Stop it with Ctrl-C in its terminal.');
  const after = reduce(told, 'z');
  assert.equal(after.state.message, null);
  assert.equal(after.action, null);
  assert.equal(putData(told, {}).message, told.message);
  assert.equal(putData(told, {}).projects, told.projects);
  const s = initialState();
  assert.equal(s.screen, 'projects');
  assert.deepEqual(s.projects, []);
  assert.deepEqual([...s.sessions], []);
  for (const [columns, rows] of SIZES) {
    for (const color of [false, true]) checkLines(view(s, { columns, rows, color }), { columns, rows, color }, 'initial');
  }
});

test('view and reduce change nothing of the state they are given', () => {
  const s = shopLog();
  const before = JSON.stringify(s, (key, value) => (value instanceof Map ? [...value] : value));
  for (const key of ['f', '/', 'a', 'space', 'k', 'j', 'esc', '?', 'q']) reduce(s, key);
  view(s, { columns: 80, rows: 24, color: true });
  assert.equal(JSON.stringify(s, (key, value) => (value instanceof Map ? [...value] : value)), before);
});
