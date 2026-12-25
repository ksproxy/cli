import test from 'node:test';
import assert from 'node:assert/strict';
import { logFields } from '../src/log/audit.js';
import {
  DEFAULT_FORMAT, FIELDS, ID_WIDTH, idOf, makeLogPrinter, parseLogFormat,
} from '../src/log/log-format.js';

const at = (h, m, s) => new Date(2026, 11, 14, h, m, s).toISOString();
const TS = at(19, 0, 59);
const UNSAFE = /[\u0000-\u001f\u007f-\u009f\u061c\u200b-\u200f\u2028\u2029\u202a-\u202e\u2060-\u2064\u2066-\u2069\ufeff]/;

const OK = {
  ts: TS, event: 'call', kind: 'ssh', tool: 'ssh_exec', target: 'web1', command: 'uptime', decision: 'allowed', rule: 'uptime', exitCode: 0, durationMs: 120, stdoutBytes: 5, stderrBytes: 0,
};
const REFUSED = {
  ts: TS, event: 'call', kind: 'ssh', tool: 'ssh_exec', target: 'web1', command: 'reboot', decision: 'refused', reason: 'no rule allows it', short: 'not on allowlist',
};

function printer(options = {}) {
  return makeLogPrinter({ format: DEFAULT_FORMAT, ...options });
}

function pattern(text) {
  const { format, error } = parseLogFormat(text);
  assert.equal(error, undefined, text);
  return format;
}

// The plan's own sample: four projects, the name column as wide as the longest chosen name.
test('the default lines line up over several projects, as in the sample of the plan', () => {
  const names = [
    { project: 'shop', target: 'web1' }, { project: 'shop-prod', target: 'web-prod' }, { project: 'ops', target: 'lab' },
    { project: 'ops', target: 'web1' },
  ];
  const [shop, prod, ops] = ['shop', 'shop-prod', 'ops'].map((project) => printer({ project, several: true }));
  for (const p of [shop, prod, ops]) p.setNames(names);
  const lines = [
    shop.line({ ts: at(19, 0, 52), event: 'list' }),
    prod.line({
      ...OK, ts: at(19, 0, 59), target: 'web-prod', durationMs: 1500,
    }),
    ops.line({
      ts: at(19, 1, 1), event: 'call', kind: 'kube', tool: 'kubectl', target: 'lab', args: ['get', 'pods'], decision: 'allowed', exitCode: 127, durationMs: 62000,
    }),
    ops.line({ ...REFUSED, ts: at(19, 1, 20) }),
  ];
  assert.deepEqual(lines, [
    '19:00:52  --    shop                LIST              list_targets',
    '19:00:59  ssh   shop-prod/web-prod  ok          1.5s  uptime',
    '19:01:01  kube  ops/lab             exit 127   1m02s  get pods',
    '19:01:20  ssh   ops/web1            DENIED            reboot  [not on allowlist]',
  ]);
});

const KUBE = {
  ts: TS, event: 'call', kind: 'kube', tool: 'kubectl', target: 'lab', args: ['get', 'pods'], decision: 'allowed', exitCode: 0, durationMs: 61000,
};

// Each kind of event: the entry, its line with one project, its line with several. The name column is 10 wide in both.
const EVENTS = [
  [OK, '19:00:59  ssh   web1        ok          0.1s  uptime', '19:00:59  ssh   shop/web1   ok          0.1s  uptime'],
  [KUBE, '19:00:59  kube  lab         ok         1m01s  get pods', '19:00:59  kube  shop/lab    ok         1m01s  get pods'],
  [
    { ...OK, exitCode: 3, durationMs: 1500 },
    '19:00:59  ssh   web1        exit 3      1.5s  uptime', '19:00:59  ssh   shop/web1   exit 3      1.5s  uptime',
  ],
  [
    { ...OK, exitCode: null, timedOut: true, durationMs: 60000 },
    '19:00:59  ssh   web1        TIMEOUT    1m00s  uptime', '19:00:59  ssh   shop/web1   TIMEOUT    1m00s  uptime',
  ],
  [
    { ...OK, exitCode: null, spawnError: 'ENOENT', durationMs: 2 },
    '19:00:59  ssh   web1        ERROR       0.0s  uptime', '19:00:59  ssh   shop/web1   ERROR       0.0s  uptime',
  ],
  [
    REFUSED,
    '19:00:59  ssh   web1        DENIED            reboot  [not on allowlist]',
    '19:00:59  ssh   shop/web1   DENIED            reboot  [not on allowlist]',
  ],
  [
    { ...OK, event: 'call_start', exitCode: undefined, durationMs: undefined },
    '19:00:59  ssh   web1        STARTED           uptime', '19:00:59  ssh   shop/web1   STARTED           uptime',
  ],
  [
    { ...OK, from: '192.0.2.7' },
    '19:00:59  ssh   web1        ok          0.1s  from 192.0.2.7  uptime', '19:00:59  ssh   shop/web1   ok          0.1s  from 192.0.2.7  uptime',
  ],
  [
    { ts: TS, event: 'list' },
    '19:00:59  --    agent       LIST              list_targets', '19:00:59  --    shop        LIST              list_targets',
  ],
  [
    { ts: TS, event: 'target_opening', kind: 'ssh', target: 'web1', message: 'opening' },
    '19:00:59  ssh   web1        OPENING           opening', '19:00:59  ssh   shop/web1   OPENING           opening',
  ],
  [
    { ts: TS, event: 'target_reconnect', kind: 'ssh', target: 'web1', message: 'again' },
    '19:00:59  ssh   web1        REOPEN            again', '19:00:59  ssh   shop/web1   REOPEN            again',
  ],
  [
    { ts: TS, event: 'target_up', kind: 'kubernetes', target: 'lab', message: 'up' },
    '19:00:59  kube  lab         UP', '19:00:59  kube  shop/lab    UP',
  ],
  [
    { ts: TS, event: 'target_skipped', kind: 'ssh', target: 'web1', message: 'no key' },
    '19:00:59  ssh   web1        SKIPPED           no key', '19:00:59  ssh   shop/web1   SKIPPED           no key',
  ],
  [
    { ts: TS, event: 'target_warn', kind: 'ssh', target: 'web1', message: 'slow' },
    '19:00:59  ssh   web1        WARN              slow', '19:00:59  ssh   shop/web1   WARN              slow',
  ],
  [
    { ts: TS, event: 'target_review', kind: 'ssh', target: 'web1', message: 'model' },
    '19:00:59  ssh   web1        REVIEW            model', '19:00:59  ssh   shop/web1   REVIEW            model',
  ],
  [
    { ts: TS, event: 'target_down', kind: 'ssh', target: 'web1', message: 'lost' },
    '19:00:59  ssh   web1        DOWN', '19:00:59  ssh   shop/web1   DOWN',
  ],
  [
    { ts: TS, event: 'target_recovered', kind: 'ssh', target: 'web1', message: 'back' },
    '19:00:59  ssh   web1        UP', '19:00:59  ssh   shop/web1   UP',
  ],
  [
    { ts: TS, event: 'target_up', target: 'web1' },
    '19:00:59  --    web1        UP', '19:00:59  --    shop/web1   UP',
  ],
  [
    { ts: TS, event: 'session_start', project: 'shop', message: '2 targets, pid 42' },
    '19:00:59  --    session     READY             2 targets, pid 42', '19:00:59  --    shop        READY             2 targets, pid 42',
  ],
  [
    { ts: TS, event: 'session_closing', message: 'Ctrl-C' },
    '19:00:59  --    session     CLOSING           Ctrl-C', '19:00:59  --    shop        CLOSING           Ctrl-C',
  ],
  [
    { ts: TS, event: 'session_end', message: '3 calls' },
    '19:00:59  --    session     CLOSED            3 calls', '19:00:59  --    shop        CLOSED            3 calls',
  ],
  [
    { ts: TS, event: 'doctor_ok', target: 'token', message: 'fine' },
    '19:00:59  --    token       OK                fine', '19:00:59  --    shop/token  OK                fine',
  ],
  [
    { ts: TS, event: 'doctor_fail', kind: 'ssh', target: 'web1', message: 'bad' },
    '19:00:59  ssh   web1        FAIL              bad', '19:00:59  ssh   shop/web1   FAIL              bad',
  ],
];

test('the default line of each kind of event, with one project and with several', () => {
  const one = printer();
  one.setNames([{ project: null, target: 'web1' }, { project: null, target: 'lab' }]);
  const several = printer({ project: 'shop', several: true });
  several.setNames([{ project: 'shop', target: 'web1' }, { project: 'shop', target: 'lab' }]);
  for (const [entry, alone, many] of EVENTS) {
    assert.equal(one.line(entry), alone);
    assert.equal(several.line(entry), many);
  }
});

test('an event that has no line gives null, in every format', () => {
  for (const format of [DEFAULT_FORMAT, pattern('{command}'), pattern('json')]) {
    const p = makeLogPrinter({ format, project: 'shop', several: true });
    assert.equal(p.line({ ts: TS, event: 'mystery', message: 'm' }), null);
    assert.equal(p.line({ ts: TS, event: 'said', kind: 'ssh', target: 'web1', message: 'm' }), null);
    assert.equal(p.line({ ts: TS, event: 'toString' }), null);
  }
});

test('a project that holds a sign a terminal does not show is cleaned in every field and in the name', () => {
  const p = makeLogPrinter({ format: pattern('{project}|{name}|{status}'), project: 'sh\u001bop', several: true });
  assert.equal(p.line({ ts: TS, event: 'list' }), 'sh\\u001bop|sh\\u001bop|LIST');
  const fields = makeLogPrinter({ format: pattern('{project} {target} {status}'), project: 'sh\u001bop', several: true });
  assert.equal(fields.line(OK), 'sh\\u001bop web1    ok');
});

test('with several projects a call without a target shows the project alone, as a line that belongs to no target', () => {
  const p = printer({ project: 'shop', several: true });
  p.setNames([{ project: 'shop', target: 'web1' }]);
  const { target, ...none } = OK;
  assert.equal(target, 'web1');
  assert.equal(p.line(none), '19:00:59  ssh   shop        ok          0.1s  uptime');
  assert.equal(p.line({ ...OK, target: '' }), '19:00:59  ssh   shop        ok          0.1s  uptime');
  assert.equal(logFields(none, { project: null, several: true }).name, 'default');
  assert.equal(logFields(none, { project: 'shop' }).name, '');
});

test('the default project is named default with several projects', () => {
  const p = printer({ several: true });
  p.setNames([{ project: null, target: 'web1' }]);
  assert.equal(p.line(OK), '19:00:59  ssh   default/web1  ok          0.1s  uptime');
  assert.equal(p.line({ ts: TS, event: 'list' }), '19:00:59  --    default       LIST              list_targets');
});

test('verbose adds the rule and the sizes inside the command', () => {
  const p = printer({ verbose: true });
  assert.equal(p.line(OK), '19:00:59  ssh   web1        ok          0.1s  uptime  (rule: uptime, out 5B, err 0B)');
  assert.equal(printer().line(OK), '19:00:59  ssh   web1        ok          0.1s  uptime');
});

test('logFields: the cleaned text of every field, or null', () => {
  assert.deepEqual(logFields(OK, { project: 'shop', several: true }), {
    time: '19:00:59', date: '2026-12-14', kind: 'ssh', project: 'shop', target: 'web1', name: 'shop/web1', status: 'ok', duration: '0.1s', command: 'uptime',
  });
  assert.deepEqual(logFields(OK), {
    time: '19:00:59', date: '2026-12-14', kind: 'ssh', project: 'default', target: 'web1', name: 'web1', status: 'ok', duration: '0.1s', command: 'uptime',
  });
  assert.equal(logFields(OK, { verbose: true }).command, 'uptime  (rule: uptime, out 5B, err 0B)');
  assert.deepEqual(logFields({ ts: TS, event: 'list' }, { project: null, several: true }), {
    time: '19:00:59', date: '2026-12-14', kind: '--', project: 'default', target: 'agent', name: 'default', status: 'LIST', duration: '', command: 'list_targets',
  });
  assert.deepEqual(logFields({ ts: TS, event: 'session_end', message: 'done' }, { project: 'ops' }), {
    time: '19:00:59', date: '2026-12-14', kind: '--', project: 'ops', target: 'session', name: 'session', status: 'CLOSED', duration: '', command: 'done',
  });
  assert.deepEqual(logFields({ ts: 'not a time', target: 5, command: 'ls', exitCode: 0 }, { project: 'ops', several: true }), {
    time: '--:--:--', date: '----------', kind: 'ssh', project: 'ops', target: '5', name: 'ops/5', status: 'ok', duration: '', command: 'ls',
  });
  assert.equal(logFields({ ts: TS, event: 'mystery' }), null);
  const early = new Date(2026, 0, 2, 3, 4, 5);
  early.setFullYear(33);
  assert.equal(logFields({ ts: early.toISOString(), event: 'list' }).date, '0033-01-02');
});

test('logFields of a line that a target says: no status, no duration, the text as the command', () => {
  const said = {
    ts: TS, kind: 'mcp', target: 'jira', text: 'open\nthis',
  };
  assert.deepEqual(logFields(said, { project: 'shop', several: true, said: true }), {
    time: '19:00:59', date: '2026-12-14', kind: 'mcp', project: 'shop', target: 'jira', name: 'shop/jira', status: '', duration: '', command: 'open\\u000athis',
  });
  // An event field plays no part in a said line, and a said line from an entry is no said line.
  assert.equal(logFields({ ...said, event: 'mystery' }, { said: true }).command, 'open\\u000athis');
  assert.equal(logFields({ ...said, event: 'said' }), null);
  assert.equal(logFields({
    ts: TS, kind: 'x\u001b', target: 'a\u202eb', text: 42,
  }, { said: true }).kind, 'x\\u001b');
});

test('every field of a pattern, each padded to its width when another field follows it', () => {
  const p = makeLogPrinter({
    format: pattern('{date} {time} {kind} {project} {target} {name} {status} {duration} {command}'), project: 'shop', several: true,
  });
  p.setNames([{ project: 'shop', target: 'web1' }, { project: 'ops', target: 'lab-two' }]);
  assert.equal(p.line(OK), '2026-12-14 19:00:59 ssh  shop web1    shop/web1   ok         0.1s uptime');
  assert.equal(p.line(REFUSED), '2026-12-14 19:00:59 ssh  shop web1    shop/web1   DENIED          reboot  [not on allowlist]');
});

test('a field may come twice, and the last field is not padded, also when text follows it', () => {
  const names = [{ project: 'shop', target: 'web1' }, { project: 'ops', target: 'lab-two' }];
  const line = (text, entry = OK) => {
    const p = makeLogPrinter({ format: pattern(text), project: 'shop', several: true });
    p.setNames(names);
    return p.line(entry);
  };
  assert.equal(line('{status}{status}'), 'ok      ok');
  assert.equal(line('{target}:{target}'), 'web1   :web1');
  assert.equal(line('<{status}>'), '<ok>');
  assert.equal(line('{name}!'), 'shop/web1!');
  assert.equal(line('{name} {duration}'), 'shop/web1   0.1s');
  assert.equal(line('{duration}|{name}'), '  0.1s|shop/web1');
  assert.equal(line('{command} {status}'), 'uptime ok');
  assert.equal(line('{project}/{target}'), 'shop/web1');
  assert.equal(line('{time} {kind} {status} end'), '19:00:59 ssh  ok end');
  // Spaces at the end of a line are removed, also those of the pattern.
  assert.equal(line('{status} {command}   ', { ...OK, command: '' }), 'ok');
});

test('{{ and }} give a brace, and other text stays as it is', () => {
  const line = (text) => makeLogPrinter({ format: pattern(text), project: 'shop', several: true }).line(OK);
  assert.equal(line('{{{time}}}'), '{19:00:59}');
  assert.equal(line('a {{b}} {kind}'), 'a {b} ssh');
  assert.equal(line('}}{{{status}'), '}{ok');
  assert.equal(line('· {status} ✓ "x" \\ %s'), '· ok ✓ "x" \\ %s');
  assert.deepEqual(pattern('a{{{time}}}b').parts, [{ text: 'a{' }, { field: 'time' }, { text: '}b' }]);
  assert.deepEqual(pattern('{time}{kind}').parts, [{ field: 'time' }, { field: 'kind' }]);
});

const FIELD_LIST = 'the fields are {id}, {time}, {date}, {kind}, {project}, {target}, {name}, {status}, {duration} and {command}';

test('each error of a pattern', () => {
  const errors = [
    ['', `--log-format: the pattern has no field; ${FIELD_LIST}`],
    ['hello', `--log-format: the pattern has no field; ${FIELD_LIST}`],
    ['{{time}}', `--log-format: the pattern has no field; ${FIELD_LIST}`],
    ['JSON', `--log-format: the pattern has no field; ${FIELD_LIST}`],
    ['{tme}', `--log-format: unknown field {tme}; ${FIELD_LIST}`],
    ['{time} {}', `--log-format: unknown field {}; ${FIELD_LIST}`],
    ['{ time }', `--log-format: unknown field { time }; ${FIELD_LIST}`],
    ['{TIME}', `--log-format: unknown field {TIME}; ${FIELD_LIST}`],
    ['{constructor}', `--log-format: unknown field {constructor}; ${FIELD_LIST}`],
    ['{time', '--log-format: the { at character 1 has no }; write {{ for a brace'],
    ['{ti{me}', '--log-format: the { at character 1 has no }; write {{ for a brace'],
    ['{time} {kind', '--log-format: the { at character 8 has no }; write {{ for a brace'],
    ['time}', '--log-format: the } at character 5 has no {; write }} for a brace'],
    ['{time}}', '--log-format: the } at character 7 has no {; write }} for a brace'],
    ['{time}\u001b[31m', '--log-format: the pattern holds a sign that a terminal does not show as it is: \\u001b'],
    ['{time}\u202e', '--log-format: the pattern holds a sign that a terminal does not show as it is: \\u202e'],
    ['{time}\t{command}', '--log-format: the pattern holds a sign that a terminal does not show as it is: \\u0009'],
    ['{time}\n', '--log-format: the pattern holds a sign that a terminal does not show as it is: \\u000a'],
    ['{time}\u0085', '--log-format: the pattern holds a sign that a terminal does not show as it is: \\u0085'],
    ['{na\u200bme}', '--log-format: the pattern holds a sign that a terminal does not show as it is: \\u200b'],
  ];
  for (const [text, error] of errors) assert.deepEqual(parseLogFormat(text), { error }, JSON.stringify(text));
});

test('json and the default format', () => {
  assert.deepEqual(parseLogFormat('json'), { format: { json: true } });
  assert.deepEqual(pattern('{time}  {kind}  {name}  {status}  {duration}  {command}'), {
    parts: [
      { field: 'time' }, { text: '  ' }, { field: 'kind' }, { text: '  ' }, { field: 'name' }, { text: '  ' }, { field: 'status' },
      { text: '  ' }, { field: 'duration' }, { text: '  ' }, { field: 'command' },
    ],
  });
  assert.deepEqual(DEFAULT_FORMAT, pattern('{time}  {kind}  {name}  {status}  {duration}  {command}'));
  assert.ok(Object.isFrozen(DEFAULT_FORMAT));
  assert.ok(Object.isFrozen(DEFAULT_FORMAT.parts));
  assert.ok(DEFAULT_FORMAT.parts.every((part) => Object.isFrozen(part)));
});

test('values with control characters, bidi signs, {name} and line ends stay one line, cleaned, never read as a pattern', () => {
  const hostile = {
    ...REFUSED, target: '\u202eweb1', command: 'reboot {name}\r\n{status}\u2028', short: 'a\u001b[2Jb', from: '192.0.2.7\u0007',
  };
  for (const format of [DEFAULT_FORMAT, pattern('{date} {time} {kind} {project} {target} {name} {status} {duration} {command}')]) {
    for (const several of [false, true]) {
      const p = makeLogPrinter({ format, project: 'shop', several });
      const line = p.line(hostile, { color: true });
      assert.ok(!UNSAFE.test(line.replace(/\u001b\[3[123]m|\u001b\[0m/g, '')), line);
      // The hostile target is no chosen name: cleaned, then cut to its column, which is 10 wide.
      assert.ok(line.includes(several ? 'shop/\\u20…' : '\\u202eweb1'), line);
      assert.ok(line.includes('from 192.0.2.7\\u0007  reboot {name}\\u000d\\u000a{status}\\u2028  [a\\u001b[2Jb]'), line);
    }
  }
  const p = printer({ project: 'shop', several: true, verbose: true });
  const lifecycle = p.line({
    ts: TS, event: 'target_down', kind: 'ssh', target: 'web1', message: 'line one\nline two {time}\u202e',
  });
  assert.equal(lifecycle, '19:00:59  ssh   shop/web1   DOWN              line one\\u000aline two {time}\\u202e');
  assert.equal(p.line({ ...OK, exitCode: '\u001b[31m' }).includes('exit \\u001b…'), true);
  const said = p.said({
    ts: TS, kind: 'mcp', target: 'jira', text: 'open\r\nhttps://192.0.2.1/{name}\u001b]8;;x\u0007',
  });
  assert.equal(said, '19:00:59  mcp   shop/jira                     open\\u000d\\u000ahttps://192.0.2.1/{name}\\u001b]8;;x\\u0007');
});

test('the status has its colour where it stands: first, in the middle, last, twice, and none when it is cut off', () => {
  const one = printer();
  const g = (text) => `\u001b[32m${text}\u001b[0m`;
  assert.equal(one.line(OK, { color: true }), `19:00:59  ssh   web1        ${g('ok')}          0.1s  uptime`);
  assert.equal(one.line(REFUSED, { color: true }), '19:00:59  ssh   web1        \u001b[31mDENIED\u001b[0m            reboot  [not on allowlist]');
  assert.equal(one.line({ ...OK, exitCode: 3 }, { color: true }), '19:00:59  ssh   web1        \u001b[33mexit 3\u001b[0m      0.1s  uptime');
  const first = makeLogPrinter({ format: pattern('{status} {command}') });
  assert.equal(first.line(OK, { color: true }), `${g('ok')}       uptime`);
  const last = makeLogPrinter({ format: pattern('{command} {status}') });
  assert.equal(last.line(REFUSED, { color: true }), 'reboot  [not on allowlist] \u001b[31mDENIED\u001b[0m');
  const twice = makeLogPrinter({ format: pattern('{status}|{status}') });
  assert.equal(twice.line(OK, { color: true }), `${g('ok')}      |${g('ok')}`);
  // The status starts at character 29: cut at 30 it is not whole and has no colour; cut at 31 it is whole.
  assert.equal(one.line(OK, { width: 30, color: true }), '19:00:59  ssh   web1        o…');
  assert.equal(one.line(OK, { width: 31, color: true }), `19:00:59  ssh   web1        ${g('ok')}…`);
  assert.equal(one.line(OK, { width: 29, color: true }), '19:00:59  ssh   web1        …');
  // A status that ends with spaces is cut by the removal of the spaces at the end: no colour.
  assert.equal(last.line({ ...OK, command: 'x', exitCode: ' ' }, { color: true }), 'x exit');
  // A status without a colour, and no colour asked.
  for (const entry of [
    { ...OK, event: 'call_start' }, { ts: TS, event: 'target_opening', kind: 'ssh', target: 'web1' }, { ts: TS, event: 'list' },
  ]) {
    assert.ok(!one.line(entry, { color: true }).includes('\u001b'));
  }
  assert.ok(!one.line(OK, { color: false }).includes('\u001b'));
  assert.ok(!one.line(OK).includes('\u001b'));
});

test('a narrow terminal cuts the line at its width, and a width that is no integer of at least 2 means 240', () => {
  const one = printer();
  const long = { ...OK, command: 'x'.repeat(1000) };
  assert.equal(one.line(OK, { width: 30 }), '19:00:59  ssh   web1        o…');
  assert.equal(one.line(OK, { width: 2 }), '1…');
  for (const width of [60, 120]) {
    const line = one.line(long, { width });
    assert.equal(line.length, width);
    assert.ok(line.endsWith('…'));
  }
  for (const width of [undefined, 1, 0, -5, 1.5, Number.NaN, Infinity, '80']) assert.equal(one.line(long, { width }).length, 240);
  assert.equal(one.line(OK, { width: 52 }), '19:00:59  ssh   web1        ok          0.1s  uptime');
  assert.equal(one.line(OK, { width: 51 }), '19:00:59  ssh   web1        ok          0.1s  upti…');
  assert.equal(one.line(long, { width: Number.MAX_SAFE_INTEGER }).length, 1000 + 46);
});

// The places of a line on a terminal, counted apart from the code: a table of wide ranges with numbers, and of the
// ranges that take no place; only the combining marks are found by their Unicode category.
const WIDE_RANGES = [
  [0x1100, 0x115f], [0x2300, 0x2bff], [0x2e80, 0xa4cf], [0xa960, 0xa97f], [0xac00, 0xd7a3], [0xf900, 0xfaff],
  [0xfe10, 0xfe6f], [0xff00, 0xff60], [0xffe0, 0xffe6],
  [0x16fe0, 0x18d7f], [0x1aff0, 0x1b2ff], [0x1d300, 0x1d37f], [0x1f000, 0x1faff], [0x20000, 0x3fffd],
];
const NO_PLACE = [[0xfe00, 0xfe0f], [0xe0000, 0xe007f], [0xe0100, 0xe01ef]];
const inRanges = (ranges, code) => ranges.some(([low, high]) => code >= low && code <= high);

function places(text) {
  let total = 0;
  for (const sign of text.replace(/\u001b\[\d+m/g, '')) {
    const code = sign.codePointAt(0);
    if (/\p{Mn}|\p{Me}/u.test(sign) || inRanges(NO_PLACE, code)) continue;
    total += inRanges(WIDE_RANGES, code) ? 2 : 1;
  }
  return total;
}

test('a line is cut by places: a wide sign takes two, and a cut never leaves half of a sign', () => {
  const one = printer();
  const smiles = { ...OK, command: '\u{1F600}'.repeat(30) };
  const head = '19:00:59  ssh   web1        ok          0.1s  ';
  // 46 places of head, then 3 places are left before the ellipsis: one smile.
  const cut = one.line(smiles, { width: 50 });
  assert.equal(cut, `${head}\u{1F600}…`);
  assert.equal(places(cut), 49);
  assert.ok(cut.isWellFormed());
  assert.equal(one.line(smiles, { width: 106 }), `${head}${'\u{1F600}'.repeat(30)}`);
  assert.equal(one.line(smiles, { width: 105 }), `${head}${'\u{1F600}'.repeat(29)}…`);
  assert.equal(one.line(smiles, { width: 51 }), `${head}${'\u{1F600}'.repeat(2)}…`);
  // A wide sign exactly at the last place before the ellipsis stays; one that would pass it goes.
  const edge = (command, width) => one.line({ ...OK, command }, { width });
  assert.equal(edge('a　bc', 50), `${head}a　…`);
  assert.equal(places(edge('a　bc', 50)), 50);
  assert.equal(edge('a　b', 50), `${head}a　b`);
  assert.equal(edge('ab　c', 50), `${head}ab…`);
  // A width of 2: a wide sign alone fits, two do not and leave the ellipsis alone, a narrow one keeps one sign.
  const bare = makeLogPrinter({ format: pattern('{command}') });
  assert.equal(bare.line({ ...OK, command: '\u91cd' }, { width: 2 }), '\u91cd');
  assert.equal(bare.line({ ...OK, command: '\u91cd\u542f' }, { width: 2 }), '…');
  assert.equal(bare.line({ ...OK, command: 'abc' }, { width: 2 }), 'a…');
  // The narrow signs of other scripts and the ellipsis and dashes count 1: a line of them that fits is not cut.
  const narrow = 'ệạ…—é'.repeat(8);
  assert.equal(edge(narrow, 86), `${head}${narrow}`);
  assert.equal(edge(narrow, 85), `${head}${narrow.slice(0, 38)}…`);
  // A status after wide signs, whole before the cut, keeps its colour; one that the cut takes does not.
  const status = { ...OK, command: 'x'.repeat(20), exitCode: 3 };
  const name = '\u{1F600}'.repeat(5);
  const first = '19:00:59  ssh   ';
  assert.equal(one.line(status, { width: 35, color: true, name }), `${first}${name}  \u001b[33mexit 3\u001b[0m…`);
  assert.equal(one.line(status, { width: 34, color: true, name }), `${first}${name}  exit …`);
});

// The fourteen ranges of wide signs, written out here and not taken from the source, so that a change of the source is seen.
// For each range: its first and last sign, then the sign just before and just after it that is in no other range. Those are
// chosen where they pass the printer: U+FEFF (before U+FF00) is removed on the way, so U+FEFE stands in; U+E000-F8FF is
// private use. U+A980 is a combining mark and U+FE0F a variation selector, which take no place, so U+A984 and U+FDFC
// stand in. From U+10000 only these blocks are wide: the ideographic symbols, Tangut and Khitan, the kana and Nushu, the
// Tai Xuan Jing and counting rod signs, the emoji and other pictographs, and the ideographs of planes 2 and 3.
const RANGES = [
  { low: 0x1100, high: 0x115f, before: 0x10ff, after: 0x1160 },
  { low: 0x2300, high: 0x2bff, before: 0x22ff, after: 0x2c00 },
  { low: 0x2e80, high: 0xa4cf, before: 0x2e7f, after: 0xa4d0 },
  { low: 0xa960, high: 0xa97f, before: 0xa95f, after: 0xa984 },
  { low: 0xac00, high: 0xd7a3, before: 0xabff, after: 0xd7a4 },
  { low: 0xf900, high: 0xfaff, before: 0xf8ff, after: 0xfb00 },
  { low: 0xfe10, high: 0xfe6f, before: 0xfdfc, after: 0xfe70 },
  { low: 0xff00, high: 0xff60, before: 0xfefe, after: 0xff61 },
  { low: 0xffe0, high: 0xffe6, before: 0xffdf, after: 0xffe7 },
  { low: 0x16fe0, high: 0x18d7f, before: 0x16fdf, after: 0x18d80 },
  { low: 0x1aff0, high: 0x1b2ff, before: 0x1afef, after: 0x1b300 },
  { low: 0x1d300, high: 0x1d37f, before: 0x1d2ff, after: 0x1d380 },
  { low: 0x1f000, high: 0x1faff, before: 0x1efff, after: 0x1fb00 },
  { low: 0x20000, high: 0x3fffd, before: 0x1ffff, after: 0x3fffe },
];

test('each of the fourteen ranges of wide signs counts two places at both ends and one place just outside', () => {
  const bare = makeLogPrinter({ format: pattern('{command}') });
  const at20 = (sign, count) => bare.line({ ...OK, command: String.fromCodePoint(sign).repeat(count) }, { width: 20 });
  const wide = (code) => {
    const sign = String.fromCodePoint(code);
    assert.equal(at20(code, 10), sign.repeat(10), code.toString(16));
    assert.equal(at20(code, 11), `${sign.repeat(9)}…`, code.toString(16));
  };
  const narrow = (code) => {
    const sign = String.fromCodePoint(code);
    assert.equal(at20(code, 20), sign.repeat(20), code.toString(16));
    assert.equal(at20(code, 21), `${sign.repeat(19)}…`, code.toString(16));
  };
  for (const range of RANGES) {
    wide(range.low);
    wide(range.high);
    narrow(range.before);
    narrow(range.after);
  }
  // Outside the wide blocks a sign from U+10000 takes one place: a letter of an old script, a sign of music, a sign for
  // legacy computing, a private sign of the last plane.
  for (const code of [0x10000, 0x10400, 0x1d11e, 0x1fb00, 0x10fffd]) narrow(code);
});

test('a combining mark, a variation selector and a tag sign take no place, and a cut never leaves one without its sign', () => {
  const bare = makeLogPrinter({ format: pattern('{command}') });
  const at = (command, width) => bare.line({ ...OK, command }, { width });
  // Each of these follows a sign and takes no place of its own: e with an acute accent, a circle around a letter, the
  // emoji form of a heart, a selector of an ideograph, and the flag of a region, written with tag signs.
  const zero = ['e\u0301', 'a\u20dd', '\u2764\ufe0f', '\u845b\u{e0100}', '\u{1f3f4}\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f}'];
  const placesOfSign = [1, 1, 2, 2, 2];
  zero.forEach((sign, i) => {
    const count = Math.floor(20 / placesOfSign[i]);
    assert.equal(at(sign.repeat(count), 20), sign.repeat(count), sign);
    assert.equal(places(sign.repeat(count)), 20, sign);
    // One sign more is cut: the ellipsis comes after a whole sign, its marks with it.
    const cut = at(sign.repeat(count + 1), 20);
    assert.ok(cut.endsWith(`${sign}…`), sign);
    assert.ok(places(cut) <= 20, sign);
    assert.ok(cut.isWellFormed(), sign);
  });
  // Marks after the last place that fits stay with their sign: a line of 19 places, then e with three accents, fits 20.
  assert.equal(at(`${'x'.repeat(19)}e\u0301\u0302\u0303`, 20), `${'x'.repeat(19)}e\u0301\u0302\u0303`);
  assert.equal(at(`${'x'.repeat(19)}e\u0301\u0302\u0303y`, 20), `${'x'.repeat(19)}…`);
});

test('refused calls with wide signs never pass the width of the terminal, plain or coloured', () => {
  const one = printer();
  const commands = {
    'U+3000': `reboot　　now　${'　'.repeat(40)}`,
    Chinese: '重启服务器'.repeat(30),
    Hangul: '한글명령'.repeat(30),
    'full-width letters': 'ｒｅｂｏｏｔ'.repeat(30),
    emoji: '\u{1F600}\u{1F4A5}'.repeat(60),
    'emoji of several parts': '\u{1F468}‍\u{1F469}‍\u{1F467}\u{1F3FD}'.repeat(40),
    mixed: 'a　b\u{1F600}c重'.repeat(40),
  };
  for (const [what, command] of Object.entries(commands)) {
    for (const width of [60, 80, 120, 160]) {
      for (const color of [false, true]) {
        const line = one.line({ ...REFUSED, command }, { width, color });
        assert.ok(places(line) <= width, `${what} ${width} ${color}: ${places(line)}`);
        assert.ok(places(line) >= width - 2, `${what} ${width} ${color}: cut too early at ${places(line)}`);
        assert.ok(line.includes('DENIED'), what);
        assert.ok(line.isWellFormed(), what);
        assert.ok(line.endsWith('…'), what);
        assert.equal(line.includes('\u001b['), color, what);
      }
    }
  }
});

test('the name column: names of 9, 10, 40, 41 and 56 characters with several projects', () => {
  const p24 = 'p'.repeat(24);
  const line = (project, target, names) => {
    const p = makeLogPrinter({ format: pattern('{name}|{status}'), project, several: true });
    p.setNames(names ?? [{ project, target }]);
    return p.line({ ...OK, target });
  };
  assert.equal(line('shop', 'web1'), 'shop/web1 |ok');
  assert.equal(line('shop', 'web12'), 'shop/web12|ok');
  assert.equal(line(p24, 't'.repeat(15)), `${p24}/${'t'.repeat(15)}|ok`);
  assert.equal(line(p24, 't'.repeat(16)), `${'p'.repeat(22)}…/${'t'.repeat(16)}|ok`);
  assert.equal(line(p24, 't'.repeat(31)), `${'p'.repeat(7)}…/${'t'.repeat(31)}|ok`);
  // The shortest name is padded to the longest, at most 40.
  const names = [{ project: 'shop', target: 'web1' }, { project: p24, target: 't'.repeat(31) }];
  assert.equal(line('shop', 'web1', names), `shop/web1${' '.repeat(31)}|ok`);
  assert.equal(line(p24, 't'.repeat(31), names), `${'p'.repeat(7)}…/${'t'.repeat(31)}|ok`);
  // The project part is cut down to the ellipsis alone; a target that does not fit even then cuts the whole name at its end.
  const web1 = [{ project: 'shop', target: 'web1' }];
  assert.equal(line('shop', 'x'.repeat(7), web1), `s…/${'x'.repeat(7)}|ok`);
  assert.equal(line('shop', 'x'.repeat(8), web1), `…/${'x'.repeat(8)}|ok`);
  assert.equal(line('shop', 'x'.repeat(9), web1), 'shop/xxxx…|ok');
  assert.equal(line('shop', 'x'.repeat(64), web1), 'shop/xxxx…|ok');
  // A line that belongs to no target shows the project, whole when a chosen target of it sets the column, else cut to it.
  const list = makeLogPrinter({ format: pattern('{name}|{status}'), project: p24, several: true });
  assert.equal(list.line({ ts: TS, event: 'list' }), `${'p'.repeat(9)}…|LIST`);
  list.setNames([{ project: p24, target: 'web1' }]);
  assert.equal(list.line({ ts: TS, event: 'list' }), `${p24}     |LIST`);
});

test('the name column with one project: at least 10, the target whole', () => {
  const line = (names, target) => {
    const p = makeLogPrinter({ format: pattern('{name}|{status}') });
    p.setNames(names.map((name) => ({ project: null, target: name })));
    return p.line({ ...OK, target });
  };
  assert.equal(line(['abcdefghi'], 'abcdefghi'), 'abcdefghi |ok');
  assert.equal(line(['abcdefghij'], 'abcdefghij'), 'abcdefghij|ok');
  assert.equal(line(['a'.repeat(31), 'web1'], 'web1'), `web1${' '.repeat(27)}|ok`);
  assert.equal(line(['web1'], 'x'.repeat(40)), `${'x'.repeat(9)}…|ok`);
  assert.equal(line(['web1'], 'agent'), 'agent     |ok');
});

test('setNames gives the widths: the smallest before it is called, then the longest chosen names', () => {
  const p = makeLogPrinter({ format: pattern('{project}|{target}|{name}|{status}'), project: 'shop', several: true });
  assert.equal(p.line(OK), 'shop|web1   |shop/web1 |ok');
  p.setNames([{ project: 'shop', target: 'web1' }, { project: 'ops', target: 'lab-two' }]);
  assert.equal(p.line(OK), 'shop|web1   |shop/web1  |ok');
  // Only names that pass the rule for target names count.
  p.setNames([
    { project: 'shop', target: 'x'.repeat(64) }, { project: 'shop', target: 'Web1' }, { project: 'shop', target: 5 }, { project: 'shop' },
    { project: 'shop', target: 'a b' }, { project: 'shop', target: 'web1' },
  ]);
  assert.equal(p.line(OK), 'shop|web1   |shop/web1 |ok');
  // The default project counts as default.
  p.setNames([{ project: null, target: 'web1' }]);
  assert.equal(p.line(OK), 'shop   |web1   |shop/web1   |ok');
  // A name given whole counts for the name column alone, at most 40.
  p.setNames([{ name: 'shop inventory' }, { project: 'shop', target: 'web1' }]);
  assert.equal(p.line(OK), 'shop|web1   |shop/web1     |ok');
  // A name given whole counts as it is shown, cleaned: 9 characters as given, 14 once the escape is written out.
  p.setNames([{ name: 'ab\u001bcdefgh' }]);
  assert.equal(p.line(OK), 'shop|web1   |shop/web1     |ok');
  p.setNames([{ name: 'x'.repeat(50) }]);
  assert.equal(p.line(OK), `shop|web1   |shop/web1${' '.repeat(31)}|ok`);
  // Each call replaces the widths of the one before.
  p.setNames([]);
  assert.equal(p.line(OK), 'shop|web1   |shop/web1 |ok');
});

test('a name given for a line replaces the one built from the entry: cleaned, padded, never cut', () => {
  const p = printer({ project: 'shop', several: true });
  p.setNames([{ name: 'shop inventory' }, { project: 'shop', target: 'web1' }]);
  const check = {
    ts: TS, event: 'doctor_ok', target: 'inventory', message: 'loaded',
  };
  assert.equal(p.line(check, { name: 'shop inventory' }), '19:00:59  --    shop inventory  OK                loaded');
  assert.equal(p.line(check, { name: 'listen' }), '19:00:59  --    listen          OK                loaded');
  assert.equal(p.line({ ...OK }, {}), '19:00:59  ssh   shop/web1       ok          0.1s  uptime');
  assert.equal(p.line(check, { name: 'x'.repeat(50) }), `19:00:59  --    ${'x'.repeat(50)}  OK                loaded`);
  assert.equal(p.line(check, { name: 'a\u001bb' }), '19:00:59  --    a\\u001bb        OK                loaded');
  assert.equal(p.line(check, { name: null }), '19:00:59  --    shop/inventory  OK                loaded');
});

test('a line that a target says: never coloured, cut only at a width it gets, in the default format when the pattern has no command', () => {
  const one = printer();
  const text = `open https://192.0.2.1/login?state=${'s'.repeat(300)} to sign in`;
  const said = {
    ts: TS, kind: 'mcp', target: 'jira', text,
  };
  assert.equal(one.said(said, { color: true }), `19:00:59  mcp   jira                          ${text}`);
  // A width is given only for a line that repeats the output of another program, while the table of start runs.
  assert.equal(one.said(said, { width: 30 }), '19:00:59  mcp   jira         …');
  const several = printer({ project: 'shop', several: true });
  several.setNames([{ project: 'shop', target: 'jira' }]);
  assert.equal(several.said(said), `19:00:59  mcp   shop/jira                     ${text}`);
  assert.equal(several.said({ ...said, text: '' }), '19:00:59  mcp   shop/jira');
  const withCommand = makeLogPrinter({ format: pattern('{name}: {command} [{status}]'), project: 'shop', several: true });
  assert.equal(withCommand.said({ ...said, text: 'go' }), 'shop/jira : go []');
  const without = makeLogPrinter({ format: pattern('{time} {status}'), project: 'shop', several: true });
  assert.equal(without.said(said), `19:00:59  mcp   shop/jira   ${' '.repeat(18)}${text}`);
  assert.equal(one.said({ ...said, text: 42 }), '19:00:59  mcp   jira                          42');
  // JSON is never cut.
  const json = makeLogPrinter({ format: pattern('json'), project: 'shop', several: true });
  assert.equal(JSON.parse(json.said(said, { width: 30 })).message, text);
});

test('json: one object per line, the project first and once, never cut, never coloured', () => {
  const shop = makeLogPrinter({ format: pattern('json'), project: 'shop', several: true });
  const start = {
    ts: TS, event: 'session_start', project: 'shop', pid: 42, targets: [{ kind: 'ssh', name: 'web1', state: 'open' }], message: '1 targets, pid 42',
  };
  const line = shop.line(start, { width: 10, color: true });
  assert.equal(line, `{"project":"shop","ts":"${TS}","event":"session_start","pid":42,"targets":[{"kind":"ssh","name":"web1","state":"open"}],"message":"1 targets, pid 42"}`);
  assert.equal(line.split('"project"').length, 2);
  assert.deepEqual(Object.keys(JSON.parse(line)), ['project', 'ts', 'event', 'pid', 'targets', 'message']);
  // The printer's project wins over a project field of the entry.
  assert.equal(JSON.parse(shop.line({ ...start, project: 'other' })).project, 'shop');
  const plain = makeLogPrinter({ format: pattern('json') });
  const own = JSON.parse(plain.line({ ts: TS, event: 'session_start', message: 'm' }));
  assert.deepEqual(own, {
    project: 'default', ts: TS, event: 'session_start', message: 'm',
  });
  // The entry as the file holds it: cut by clipEntry, the line itself never cut.
  const long = JSON.parse(shop.line({ ts: TS, event: 'target_down', kind: 'ssh', target: 'web1', message: 'm'.repeat(2500) }, { width: 30 }));
  assert.equal(long.message, `${'m'.repeat(1999)}…`);
  const call = JSON.parse(shop.line({ ...OK, command: 'c'.repeat(3000), target: 't'.repeat(100) }, { width: 30 }));
  assert.equal(call.command.length, 2000);
  assert.equal(call.target.length, 64);
  // The entry is not changed.
  assert.equal(start.project, 'shop');
});

test('json: values with control characters are cleaned after JSON.stringify and parse back to what they were', () => {
  const shop = makeLogPrinter({ format: pattern('json'), project: 'shop' });
  const command = 'a\u001b[31mb\u202ec\u2028d\u0085e\u0000f\\\u200bg {name}';
  const line = shop.line({ ...OK, command }, { color: true });
  assert.ok(!UNSAFE.test(line), line);
  assert.equal(JSON.parse(line).command, command);
  assert.ok(line.includes('\\u202e'));
  assert.ok(line.includes('\\\\\\u200b'));
});

test('json: a line that a target says', () => {
  const shop = makeLogPrinter({ format: pattern('json'), project: 'shop', several: true });
  const text = `open https://192.0.2.1/login\u001b]8;;x\u0007 ${'s'.repeat(300)}`;
  const line = shop.said({
    ts: TS, kind: 'mcp', target: 'jira', text,
  }, { width: 20, color: true });
  assert.ok(!UNSAFE.test(line), line);
  assert.deepEqual(JSON.parse(line), {
    project: 'shop', ts: TS, event: 'said', kind: 'mcp', target: 'jira', message: text,
  });
  assert.ok(line.startsWith(`{"project":"shop","ts":"${TS}","event":"said","kind":"mcp","target":"jira","message":"open`));
  const plain = makeLogPrinter({ format: pattern('json') });
  assert.equal(plain.said({
    ts: TS, kind: 'ssh', target: 'web1', text: 42,
  }), `{"project":"default","ts":"${TS}","event":"said","kind":"ssh","target":"web1","message":"42"}`);
});

test('a name that the agent chose never passes its column: the status stays at its place', () => {
  const fake = 'web1        ok          0.1s  uptime  (rule: uptime)';
  const names = [{ project: 'shop', target: 'web1' }, { project: 'ops', target: 'lab' }];
  const refused = { ...REFUSED, target: fake };
  for (const [format, expected] of [
    ['{name}|{status}', 'shop/web1…|DENIED'],
    ['{target} {status}', 'web1\\u… DENIED'],
    ['{name}  {status}  {command}', 'shop/web1…  DENIED    reboot  [not on allowlist]'],
  ]) {
    const p = makeLogPrinter({ format: pattern(format), project: 'shop', several: true });
    p.setNames(names);
    assert.equal(p.line(refused), expected, format);
  }
  // One project: the same cut, and no ok before the status.
  const one = makeLogPrinter({ format: pattern('{name}|{status}') });
  one.setNames([{ project: null, target: 'web1' }]);
  assert.equal(one.line(refused), 'web1\\u002…|DENIED');
});

test('a made-up target with spaces never reads as a status, with a name column of 40 at 60 columns', () => {
  const p = makeLogPrinter({ project: 'shop', several: true, format: DEFAULT_FORMAT });
  p.setNames([{ project: 'shop-prod', target: 't'.repeat(31) }]);
  const fake = 'web1  ok          1.5s  uptime';
  const line = p.line({ ...REFUSED, target: fake }, { width: 60 });
  assert.equal(line, '19:00:59  ssh   shop/web1\\u0020\\u0020ok\\u0020\\u0020\\u00…  D…');
  assert.ok(!line.includes(' ok '), line);
  assert.equal(line.length, 60);
  const wide = p.line({ ...REFUSED, target: fake }, { width: 120 });
  assert.equal(wide.slice(16, 56), 'shop/web1\\u0020\\u0020ok\\u0020\\u0020\\u00…');
  assert.ok(wide.endsWith('  DENIED            reboot  [not on allowlist]'), wide);
});

test('a chosen target of 31 characters under a project of 24 stays whole; a valid target that was not chosen is cut', () => {
  const p24 = 'p'.repeat(24);
  const t31 = 't'.repeat(31);
  const p = makeLogPrinter({ format: pattern('{name}|{target}|{status}'), project: p24, several: true });
  p.setNames([{ project: p24, target: t31 }]);
  assert.equal(p.line({ ...OK, target: t31 }), `${'p'.repeat(7)}…/${t31}|${t31}|ok`);
  assert.equal(p.line({ ...OK, target: 'u'.repeat(31) }), `${'p'.repeat(7)}…/${'u'.repeat(31)}|${'u'.repeat(31)}|ok`);
  const small = makeLogPrinter({ format: pattern('{name}|{target}|{status}'), project: 'shop', several: true });
  small.setNames([{ project: 'shop', target: 'web1' }]);
  assert.equal(small.line({ ...OK, target: 'u'.repeat(31) }), `shop/uuuu…|${'u'.repeat(6)}…|ok`);
  assert.equal(small.line({ ...OK, target: 'agent' }), 'shop/agent|agent  |ok');
});

test('the target field is at least 7 wide, so that agent and session line up with short targets', () => {
  const p = makeLogPrinter({ format: pattern('{target}|{status}'), project: 'shop', several: true });
  p.setNames([{ project: 'shop', target: 'web1' }]);
  assert.equal(p.line(OK), 'web1   |ok');
  assert.equal(p.line({ ts: TS, event: 'session_start' }), 'session|READY');
});

test('a made-up name with an emoji is written in plain ASCII before it is cut, so no half of a sign is left', () => {
  const smiles = `a${'\u{1F600}'.repeat(4)}web`;
  const p = makeLogPrinter({ format: pattern('{name}|{target}|{status}'), project: 'shop', several: true });
  p.setNames([{ project: 'shop', target: 'web1' }]);
  const line = p.line({ ...REFUSED, target: smiles });
  assert.ok(line.isWellFormed(), line);
  assert.equal(line, 'shop/a\\ud…|a\\ud83…|DENIED');
});

test('a target that breaks the rule for target names is never kept whole, however short it is', () => {
  const p24 = 'p'.repeat(24);
  const p = makeLogPrinter({ format: pattern('{name}|{status}'), project: p24, several: true });
  assert.equal(p.line({ ...OK, target: 'a b' }), `${'p'.repeat(9)}…|ok`);
  assert.equal(p.line({ ...OK, target: 'ab' }), `${'p'.repeat(6)}…/ab|ok`);
});

test('maxName lifts the upper width of the name column, so that no name is cut', () => {
  const p24 = 'p'.repeat(24);
  const t31 = 't'.repeat(31);
  const names = [{ project: p24, target: t31 }, { project: 'shop', target: 'web1' }];
  const line = (maxName, owner, target) => {
    const p = makeLogPrinter({
      format: pattern('{name}|{status}'), project: owner, several: true, maxName,
    });
    p.setNames(names);
    return p.line({ ...OK, target });
  };
  assert.equal(line(Infinity, p24, t31), `${p24}/${t31}|ok`);
  assert.equal(line(Infinity, 'shop', 'web1'), `shop/web1${' '.repeat(47)}|ok`);
  assert.equal(line(45, p24, t31), `${'p'.repeat(12)}…/${t31}|ok`);
});

// The agent chooses the target of a refused call, and a wide sign (Chinese, emoji, U+3000) takes two places on the
// terminal while it counts one character: logFields writes each such sign of the target as \uXXXX, so the line is plain
// ASCII up to the status and the status stands where its column is, counted in terminal columns.
test('a made-up target of wide signs never moves the status out of its place', () => {
  const made = {
    chinese: '中文'.repeat(20),
    emoji: '\u{1F600}'.repeat(20),
    ideographic: '　'.repeat(40),
    mixed: `web1　ok${'\u{1F600}'.repeat(3)}`,
  };
  // A name column of 10, and the widest one: 40 with several projects, 31 with one, as a target name is at most 31 long.
  const columns = [
    [false, 10, []], [false, 31, [{ target: 'a'.repeat(31) }]],
    [true, 10, []], [true, 40, [{ project: 'p'.repeat(20), target: 'a'.repeat(19) }]],
  ];
  for (const [label, target] of Object.entries(made)) {
    for (const [several, width, list] of columns) {
      const p = makeLogPrinter({ format: DEFAULT_FORMAT, project: 'shop', several });
      p.setNames(list);
      const line = p.line({ ...REFUSED, target });
      const place = 8 + 2 + 4 + 2 + width + 2;
      const what = `${label} ${several} ${width}: ${line}`;
      assert.match(line.slice(0, place), /^[\x20-\x7e…]*$/, what);
      assert.ok(line.slice(place).startsWith('DENIED'), what);
    }
  }
  const p = makeLogPrinter({ format: DEFAULT_FORMAT, project: 'shop', several: true });
  p.setNames([{ project: 'shop', target: 'web1' }]);
  assert.equal(p.line({ ...REFUSED, target: '中\u{1F600}　a' }), '19:00:59  ssh   shop/\\u4e…  DENIED            reboot  [not on allowlist]');
  assert.deepEqual(logFields({ ...REFUSED, target: '中\u{1F600}　a' }).target, '\\u4e2d\\ud83d\\ude00\\u3000a');
  assert.equal(logFields({ ...REFUSED, command: '中\u{1F600}', short: '　' }).command, '中\u{1F600}  [　]');
});

test('json keeps the target as the agent wrote it, whatever its signs', () => {
  const p = makeLogPrinter({ format: { json: true }, project: 'shop', several: true });
  const target = '中\u{1F600}　';
  assert.equal(JSON.parse(p.line({ ...REFUSED, target })).target, target);
});

test('the target as the last field is cut to its width as well, and not padded', () => {
  const p = makeLogPrinter({ format: pattern('{status} {target}'), project: 'shop', several: true });
  p.setNames([{ project: 'shop', target: 'web1' }]);
  assert.equal(p.line({ ...OK, target: 'u'.repeat(31) }), `ok       ${'u'.repeat(6)}…`);
  assert.equal(p.line(OK), 'ok       web1');
  assert.equal(p.line({ ...REFUSED, target: '中\u{1F600}' }), 'DENIED   \\u4e2d…');
});

const CALL_ID = '3f9a1c0b7d2e4a65';
const WITH_ID = { ...OK, callId: CALL_ID };

test('idOf: the first 8 characters of a callId of 16 lower-case hex characters, else empty', () => {
  assert.equal(ID_WIDTH, 8);
  assert.equal(idOf(WITH_ID), '3f9a1c0b');
  assert.equal(idOf(OK), '', 'an old entry has none');
  assert.equal(idOf(undefined), '', 'a row that is no call has none');
  assert.equal(idOf({ callId: 7 }), '');
  assert.equal(idOf({ callId: '3F9A1C0B7D2E4A65' }), '', 'upper case is no callId');
  assert.equal(idOf({ callId: '3f9a1c0b' }), '', 'too short');
  assert.equal(idOf({ callId: `${CALL_ID}0` }), '', 'too long');
  assert.equal(idOf({ callId: '3f9a\u001b[31m1c0b7d2e4a65' }), '', 'a sign that is no hex digit');
});

test('{id}: the 8 characters of the callId, as wide as 8 when a field follows it, whole when it is last, empty for a row without one', () => {
  const line = (text, options, entry = WITH_ID) => makeLogPrinter({ format: pattern(text), project: 'shop', several: true }).line(entry, options);
  assert.equal(line('{id}|{status}'), '3f9a1c0b|ok');
  assert.equal(line('{status} {id}'), 'ok       3f9a1c0b');
  assert.equal(line('{status}  {id}  {id}'), 'ok        3f9a1c0b  3f9a1c0b');
  assert.equal(line('{id}|{status}', undefined, OK), '        |ok', 'a row with no id has an empty field, padded as every field');
  assert.equal(line('{id}|{status}', { showId: true }), '3f9a1c0b|ok', 'showId adds no column to a pattern');
  assert.equal(line('{time} {status}', { showId: true }), '19:00:59 ok', 'a pattern without {id} has no id column');
  assert.match(line('{id} {status} {command}', undefined, { ...REFUSED, callId: CALL_ID }), /^3f9a1c0b DENIED {3}reboot/, 'a refused call has one');
  assert.equal(line('{id}', undefined, { ts: TS, event: 'mystery', callId: CALL_ID }), null);
});

test('{id}: the default layout of a terminal has the column first, blank for a row that is no call', () => {
  const p = printer({ project: 'shop', several: true });
  p.setNames([{ project: 'shop', target: 'web1' }]);
  const plain = p.line(OK);
  assert.equal(plain, '19:00:59  ssh   shop/web1   ok          0.1s  uptime');
  assert.equal(p.line(WITH_ID), plain, 'without showId there is no column');
  assert.equal(p.line(WITH_ID, { showId: true }), `3f9a1c0b  ${plain}`);
  assert.equal(p.line(OK, { showId: true }), `          ${plain}`, 'an old entry: a blank column of the same width');
  assert.equal(p.line(WITH_ID, { showId: true, width: 30 }), '3f9a1c0b  19:00:59  ssh   sho…', 'the id counts for the width');
  assert.equal(p.line({ ...REFUSED, callId: 'ffeeddccbbaa9988' }, { showId: true }), `ffeeddcc  ${p.line(REFUSED)}`);
  assert.match(p.line(WITH_ID, { showId: true, name: 'given' }), /^3f9a1c0b {2}19:00:59 {2}ssh {3}given {7}ok /);
  // The colour of the status stays where it stands.
  assert.equal(p.line(WITH_ID, { showId: true, color: true }), `3f9a1c0b  ${p.line(OK, { color: true })}`);
  // A line that a target says has no id.
  const said = {
    ts: TS, kind: 'mcp', target: 'jira', text: 'open',
  };
  assert.equal(p.said(said), '19:00:59  mcp   shop/jira                     open');
  assert.equal(p.said(said, { showId: true }), `          ${p.said(said)}`);
  const custom = makeLogPrinter({ format: pattern('{id} {command}'), project: 'shop' });
  assert.equal(custom.said(said), '         open', 'no id, an empty field');
  assert.equal(custom.said(said, { showId: true }), '         open');
});

test('json lines have no "id": the callId of the entry stays whole, also for a line that a target says', () => {
  const shop = makeLogPrinter({ format: pattern('json'), project: 'shop', several: true });
  const parsed = JSON.parse(shop.line(WITH_ID, { showId: true }));
  assert.equal('id' in parsed, false);
  assert.equal(parsed.callId, CALL_ID);
  assert.deepEqual(Object.keys(parsed).slice(0, 2), ['project', 'ts']);
  const said = shop.said({
    ts: TS, kind: 'mcp', target: 'jira', text: 'open',
  }, { showId: true });
  assert.deepEqual(JSON.parse(said), {
    project: 'shop', ts: TS, event: 'said', kind: 'mcp', target: 'jira', message: 'open',
  });
});

test('logFields: the id is the first field, as text, only when it is given', () => {
  const fields = logFields(OK, { project: 'shop', id: 12 });
  assert.equal(fields.id, '12');
  assert.deepEqual(Object.keys(fields).slice(0, 2), ['id', 'time']);
  assert.equal('id' in logFields(OK, { project: 'shop' }), false);
  assert.equal(logFields({ ts: TS, kind: 'mcp', target: 'x', text: 't' }, { said: true, id: 3 }).id, '3');
});

test('FIELDS: id first, then the others, and each is a field of a pattern', () => {
  assert.deepEqual(FIELDS, ['id', 'time', 'date', 'kind', 'project', 'target', 'name', 'status', 'duration', 'command']);
  assert.deepEqual(pattern('{id}{time}').parts, [{ field: 'id' }, { field: 'time' }]);
  assert.equal(parseLogFormat('{ids}').error, `--log-format: unknown field {ids}; ${FIELD_LIST}`);
});

// The state words of a target that a health check or a reconnect writes, each with a text behind it.
const STATES = [
  [{ event: 'target_down', kind: 'mcp', message: 'no answer' }, 'DOWN', 'no answer'],
  [{ event: 'target_recovered', kind: 'mcp', message: 'back again' }, 'UP', 'back again'],
  [{ event: 'target_up', kind: 'mcp', description: 'The docs server', count: '2 of 3 tools' }, 'UP', 'The docs server, 2 of 3 tools'],
  [{ event: 'target_up', kind: 'fwd', count: '127.0.0.1:18080' }, 'UP', '127.0.0.1:18080'],
];

test('the default line ends after DOWN or UP without -v, whatever the kind, and keeps the text with -v', () => {
  for (const [rest, status, text] of STATES) {
    const entry = { ts: TS, target: 'docs', ...rest };
    assert.ok(printer().line(entry).endsWith(`  ${status}`), printer().line(entry));
    assert.ok(printer({ verbose: true }).line(entry).endsWith(`  ${text}`));
    // With the id column of a terminal and with colour it ends after the word as well.
    assert.ok(printer().line(entry, { showId: true }).endsWith(`  ${status}`));
    assert.ok(printer().line(entry, { color: true }).endsWith(`m${status}\u001b[0m`));
  }
});

test('without -v every other state line keeps its text', () => {
  for (const [event, status] of [['target_skipped', 'SKIPPED'], ['target_warn', 'WARN'], ['target_review', 'REVIEW'], ['target_reconnect', 'REOPEN'], ['target_opening', 'OPENING'], ['session_closing', 'CLOSING'], ['session_end', 'CLOSED'], ['session_start', 'READY'], ['session_exposed', 'EXPOSED'], ['session_unexposed', 'CLOSED'], ['doctor_ok', 'OK'], ['doctor_fail', 'FAIL']]) {
    const line = printer().line({ ts: TS, event, kind: 'mcp', target: 'docs', message: 'why' });
    assert.match(line, new RegExp(`${status} +why$`), event);
  }
});

test('--log-format and --json give the text of a DOWN and UP line as before, with and without -v', () => {
  for (const [rest, status, text] of STATES) {
    const entry = { ts: TS, target: 'docs', ...rest };
    for (const verbose of [false, true]) {
      // Also a pattern that is the default one, written by the owner.
      assert.ok(makeLogPrinter({ format: pattern('{time}  {kind}  {name}  {status}  {duration}  {command}'), verbose }).line(entry).endsWith(text));
      assert.equal(makeLogPrinter({ format: pattern('{status}|{command}'), verbose }).line(entry), `${status.padEnd(8)}|${text}`);
      assert.deepEqual(JSON.parse(makeLogPrinter({ format: pattern('json'), verbose }).line(entry)), { project: 'default', ...entry });
    }
  }
});
