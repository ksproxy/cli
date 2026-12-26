import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { makeRows, rowsOf } from '../src/start/start-live.js';
import { makeStream } from './start-helpers.js';

const ESC = '\u001b';
const UP = (n) => `${ESC}[${n}A\r${ESC}[2K`;
const DOWN = (n) => `${ESC}[${n}B\r`;

// A stand-in terminal stream: text written, a width, a height and the terminal it belongs to.
function tty(extra = {}) {
  const stream = makeStream();
  return Object.assign(stream, { isTTY: true, columns: 40, rows: 24 }, extra);
}
function rowsOn({
  out = tty(), err = tty(), env = {}, observe,
} = {}) {
  return {
    rows: makeRows({
      stdout: out, stderr: err, env, observe,
    }),
    out,
    err,
  };
}
const START = (callId, id = 1, ts = '2026-12-14T19:00:59.000Z') => ({
  callId, id, text: `STARTED ${callId}`, ts,
});

test('rowsOf: one row per short line, a wrapped line by its width, an empty line is one row', () => {
  assert.equal(rowsOf('abc\n', 10), 1);
  assert.equal(rowsOf('\n', 10), 1);
  assert.equal(rowsOf('a\nb\n', 10), 2);
  assert.equal(rowsOf(`${'x'.repeat(10)}\n`, 10), 1);
  assert.equal(rowsOf(`${'x'.repeat(11)}\n`, 10), 2);
  assert.equal(rowsOf(`${'x'.repeat(25)}\nb\n`, 10), 4);
});

test('rowsOf: a sign whose width is not certain (wide, combining, emoji, box drawing) cannot be counted; colour codes take no place', () => {
  for (const text of ['日本', `${'e\u0301'}`, '★', '─'.repeat(5), '\u2139\ufe0f']) assert.equal(rowsOf(`${text}\n`, 10), null, text);
  assert.equal(rowsOf(`${'é'.repeat(10)}\n`, 10), 1);
  assert.equal(rowsOf(`${'x'.repeat(9)}…\n`, 10), 1);
  assert.equal(rowsOf(`${ESC}[32mok${ESC}[0m${'x'.repeat(8)}\n`, 10), 1, 'colour codes take no place');
  assert.equal(rowsOf(`${ESC}[32m${'x'.repeat(11)}${ESC}[0m\n`, 10), 2);
});

test('rowsOf: a text that does not end in a newline, or holds a sign that moves the cursor, cannot be counted', () => {
  assert.equal(rowsOf('abc', 10), null);
  assert.equal(rowsOf('', 10), null);
  assert.equal(rowsOf('abc\r\n', 10), null);
  assert.equal(rowsOf('a\rb\n', 10), null);
  assert.equal(rowsOf('a\tb\n', 10), null);
  assert.equal(rowsOf('a\bb\n', 10), null);
  assert.equal(rowsOf(`a${ESC}[2Kb\n`, 10), null);
  assert.equal(rowsOf(`a${ESC}[1Ab\n`, 10), null);
  assert.equal(rowsOf('a\u0000b\n', 10), null);
  assert.equal(rowsOf('a\u007fb\n', 10), null);
  assert.equal(rowsOf('a\u0085b\n', 10), null);
  assert.equal(rowsOf('ok\nfine\nbad\r\n', 10), null, 'one sign anywhere spoils the count');
});

test('id: a counter from 1, shared by every caller of one rows object', () => {
  const { rows } = rowsOn();
  assert.deepEqual([rows.id(), rows.id(), rows.id()], [1, 2, 3]);
  assert.deepEqual([rowsOn().rows.id()], [1], 'each rows object counts for itself');
});

test('isTerminal: a stream that is a terminal, unless TERM is dumb; a stream that is none never is', () => {
  const { rows } = rowsOn({ out: tty(), err: makeStream() });
  assert.equal(rows.isTerminal('stdout'), true);
  assert.equal(rows.isTerminal('stderr'), false);
  const dumb = rowsOn({ env: { TERM: 'dumb' } }).rows;
  assert.equal(dumb.isTerminal('stdout'), false);
  assert.equal(dumb.isTerminal('stderr'), false);
  assert.equal(rowsOn({ env: { TERM: 'xterm-256color' } }).rows.isTerminal('stdout'), true);
  const real = process.env.TERM;
  try {
    process.env.TERM = 'dumb';
    // env is not given: the real environment is read.
    assert.equal(makeRows({ stdout: tty(), stderr: tty() }).isTerminal('stdout'), false);
    process.env.TERM = 'xterm';
    assert.equal(makeRows({ stdout: tty(), stderr: tty() }).isTerminal('stdout'), true);
  } finally {
    if (real === undefined) delete process.env.TERM;
    else process.env.TERM = real;
  }
  assert.equal(rowsOn({ out: tty({ isTTY: 1 }) }).rows.isTerminal('stdout'), false, 'only true counts');
});

test('stream(): a view of the real stream that counts what is written, with its isTTY, columns, rows, ttyId and fd', () => {
  const out = tty({
    columns: 77, rows: 31, ttyId: 'T1', fd: 1,
  });
  const { rows } = rowsOn({ out });
  const view = rows.stream('stdout');
  assert.equal(rows.stream('stdout'), view, 'one view per stream');
  assert.notEqual(rows.stream('stderr'), view);
  assert.equal(view.isTTY, true);
  assert.equal(view.columns, 77);
  assert.equal(view.rows, 31);
  assert.equal(view.ttyId, 'T1');
  assert.equal(view.fd, 1);
  out.columns = 50;
  assert.equal(view.columns, 50, 'read at each call');
  assert.equal(view.write('one\n'), true);
  assert.equal(out.text, 'one\n');
  const seen = [];
  const handler = (...args) => seen.push(args);
  view.on('resize', handler);
  out.emit('resize', 1);
  assert.deepEqual(seen, [[1]]);
  view.off('resize', handler);
  out.emit('resize', 2);
  assert.deepEqual(seen, [[1]]);

  // The rows that the view writes count as rows of the terminal: a STARTED row before them goes up by their number.
  rows.started('stdout', START('c1'));
  view.write('a\nb\n');
  rows.take('c1').replace('RESULT');
  assert.equal(out.text.endsWith(`${UP(3)}RESULT${DOWN(3)}`), true);
});

test('stream(): a plain stream is no terminal and has no ttyId; a stream with no on() is allowed', () => {
  const plain = makeStream();
  const view = rowsOn({ out: plain }).rows.stream('stdout');
  assert.equal(view.isTTY, false);
  assert.equal(view.ttyId, undefined);
  const bare = { text: '', write(text) { this.text += text; return true; } };
  const rows = makeRows({ stdout: bare, stderr: bare, env: {} });
  rows.text('stdout', 'x\n');
  assert.equal(bare.text, 'x\n');
});

test('text(): whole lines go to the real stream as they are and are counted', () => {
  const { rows, out } = rowsOn();
  rows.started('stdout', START('c1'));
  rows.text('stdout', 'one\ntwo\n');
  assert.equal(out.text, 'STARTED c1\none\ntwo\n');
  rows.take('c1').replace('R');
  assert.equal(out.text.endsWith(`${UP(3)}R${DOWN(3)}`), true);
});

test('started, take, replace: the row is rewritten in place, with the id and the time of the start', () => {
  const { rows, out } = rowsOn();
  assert.equal(rows.take('nothing'), null);
  rows.started('stdout', START('c1', 7, 'TS1'));
  assert.equal(out.text, 'STARTED c1\n');
  const slot = rows.take('c1');
  assert.equal(slot.id, 7);
  assert.equal(slot.ts, 'TS1');
  assert.equal(slot.replace('RESULT'), true);
  assert.equal(out.text, `STARTED c1\n${UP(1)}RESULT${DOWN(1)}`);
  assert.equal(rows.take('c1'), null, 'a call is taken once');
});

test('started, take, replace: two calls in turn, each goes up by the rows written since its own', () => {
  const { rows, out } = rowsOn();
  rows.started('stdout', START('c1', 1));
  rows.started('stdout', START('c2', 2));
  rows.take('c1').replace('R1');
  rows.take('c2').replace('R2');
  assert.equal(out.text, `STARTED c1\nSTARTED c2\n${UP(2)}R1${DOWN(2)}${UP(1)}R2${DOWN(1)}`);
});

test('a row that scrolled off the screen is not rewritten, with the height given or the default of 24; it keeps its id', () => {
  for (const [height, limit] of [[10, 10], [24, 24], [undefined, 24], [0, 24], ['tall', 24], [1.5, 24]]) {
    const out = tty({ rows: height });
    if (height === undefined) delete out.rows;
    const { rows } = rowsOn({ out });
    // The last row of the screen is the cursor's: a row survives while limit - 2 rows follow it.
    const survives = limit - 2;
    rows.started('stdout', START('keep', 5));
    rows.started('stdout', START('lose', 6));
    for (let i = 0; i < survives; i += 1) rows.text('stdout', 'x\n');
    const lose = rows.take('lose');
    assert.equal(lose.replace('R'), true, `${height}: still on the screen`);
    const keep = rows.take('keep');
    assert.equal(keep.id, 5, `${height}: the id stays`);
    assert.equal(keep.replace('R'), false, `${height}: one row more and it scrolled off`);
    rows.started('stdout', START('edge'));
    for (let i = 0; i < survives + 1; i += 1) rows.text('stdout', 'x\n');
    assert.equal(rows.take('edge').replace('R'), false, `${height}: it is gone`);
    assert.equal(out.text.endsWith('x\n'), true, 'nothing was written by a refused rewrite');
  }
});

test('a row still counted when the call ends, but whose terminal has fewer rows now, is not rewritten', () => {
  const out = tty({ rows: 24 });
  const { rows } = rowsOn({ out });
  rows.started('stdout', START('c1'));
  for (let i = 0; i < 4; i += 1) rows.text('stdout', 'x\n');
  out.rows = 5;
  const slot = rows.take('c1');
  assert.equal(slot.replace('R'), false);
  assert.equal(out.text.includes(ESC), false, 'nothing was written');
});

test('wrapped rows count by their width: a line of 100 places on 40 columns is three rows', () => {
  const { rows, out } = rowsOn({ out: tty({ columns: 40 }) });
  rows.started('stdout', START('c1'));
  rows.text('stdout', `${'x'.repeat(100)}\n`);
  rows.take('c1').replace('R');
  assert.equal(out.text.endsWith(`${UP(4)}R${DOWN(4)}`), true);
  // Without columns the width is 120.
  const bare = tty();
  delete bare.columns;
  const second = rowsOn({ out: bare });
  second.rows.started('stdout', START('c1'));
  second.rows.text('stdout', `${'x'.repeat(120)}\n${'y'.repeat(121)}\n`);
  second.rows.take('c1').replace('R');
  assert.equal(second.out.text.endsWith(`${UP(4)}R${DOWN(4)}`), true);
});

test('a wrapped row that pushes the STARTED row off the screen makes the result a new row', () => {
  const { rows } = rowsOn({ out: tty({ columns: 10, rows: 5 }) });
  rows.started('stdout', START('c1'));
  rows.text('stdout', `${'x'.repeat(40)}\n`);
  const slot = rows.take('c1');
  assert.equal(slot.id, 1);
  assert.equal(slot.replace('R'), false, 'four rows plus its own are more than the four rows above the cursor');
});

test('a resize makes every earlier row final, on either stream of a terminal', () => {
  const { rows, out, err } = rowsOn({ out: tty({ ttyId: 'A' }), err: tty({ ttyId: 'A' }) });
  rows.started('stdout', START('c1'));
  out.emit('resize');
  assert.equal(rows.take('c1').replace('R'), false);
  rows.started('stdout', START('c2'));
  err.emit('resize');
  assert.equal(rows.take('c2').replace('R'), false);
  rows.started('stdout', START('c3'));
  assert.equal(rows.take('c3').replace('R'), true, 'a row after the resize is fine');
  assert.equal(out.text.includes('R'), true);
});

test('a resize of another terminal does not touch the rows of this one', () => {
  const { rows, err } = rowsOn({ out: tty({ ttyId: 'A' }), err: tty({ ttyId: 'B' }) });
  rows.started('stdout', START('c1'));
  err.emit('resize');
  assert.equal(rows.take('c1').replace('R'), true);
});

test('a partial line, or a write with control signs, is a barrier: earlier rows are final', () => {
  for (const foreign of ['partial', 'a\rb\n', `${ESC}[2J`, 'tab\there\n']) {
    const { rows, out } = rowsOn();
    rows.started('stdout', START('c1'));
    rows.stream('stdout').write(foreign);
    assert.equal(rows.take('c1').replace('R'), false, JSON.stringify(foreign));
    assert.equal(out.text.endsWith(foreign), true, 'the text itself was written as it is');
    rows.started('stdout', START('c2'));
    rows.text('stdout', foreign);
    assert.equal(rows.take('c2').replace('R'), false, JSON.stringify(foreign));
  }
});

test('a row started after a barrier can be rewritten again', () => {
  const { rows } = rowsOn();
  rows.stream('stdout').write('partial');
  rows.started('stdout', START('c1'));
  assert.equal(rows.take('c1').replace('R'), true);
});

test('a frozen row keeps its id after later rows: the result is a new row with it', () => {
  const { rows } = rowsOn();
  rows.started('stdout', START('c1', 4));
  rows.stream('stdout').write('partial');
  rows.text('stdout', 'x\n');
  const slot = rows.take('c1');
  assert.equal(slot.id, 4);
  assert.equal(slot.replace('R'), false);
});

test('stdout and stderr on the same terminal count each other\'s rows; on another terminal they do not', () => {
  const same = rowsOn({ out: tty({ ttyId: 'A' }), err: tty({ ttyId: 'A' }) });
  same.rows.started('stdout', START('c1'));
  same.rows.text('stderr', 'warning\n');
  same.rows.take('c1').replace('R');
  assert.equal(same.out.text.endsWith(`${UP(2)}R${DOWN(2)}`), true);

  const apart = rowsOn({ out: tty({ ttyId: 'A' }), err: tty({ ttyId: 'B' }) });
  apart.rows.started('stdout', START('c1'));
  apart.rows.text('stderr', 'warning\n');
  apart.rows.take('c1').replace('R');
  assert.equal(apart.out.text.endsWith(`${UP(1)}R${DOWN(1)}`), true, 'only the rows of its own terminal count');

  // A stream with no ttyId and no descriptor is a terminal of its own.
  const own = rowsOn();
  own.rows.started('stdout', START('c1'));
  own.rows.text('stderr', 'warning\n');
  own.rows.take('c1').replace('R');
  assert.equal(own.out.text.endsWith(`${UP(1)}R${DOWN(1)}`), true);

  // A STARTED row on stderr counts the lines of stdout on the same terminal.
  const both = rowsOn({ out: tty({ ttyId: 'A' }), err: tty({ ttyId: 'A' }) });
  both.rows.started('stderr', START('e1'));
  both.rows.text('stdout', 'x\n');
  both.rows.take('e1').replace('R');
  assert.equal(both.err.text.endsWith(`${UP(2)}R${DOWN(2)}`), true);
});

test('real streams are told apart by the device of their descriptor', () => {
  const fds = [];
  try {
    fds.push(fs.openSync('/dev/null', 'w'), fs.openSync('/dev/null', 'w'), fs.openSync('/dev/zero', 'r'));
    const [nullA, nullB, zero] = fds;
    const same = rowsOn({ out: tty({ fd: nullA }), err: tty({ fd: nullB }) });
    same.rows.started('stdout', START('c1'));
    same.rows.text('stderr', 'x\n');
    same.rows.take('c1').replace('R');
    assert.equal(same.out.text.endsWith(`${UP(2)}R${DOWN(2)}`), true, 'one device is one terminal');

    const apart = rowsOn({ out: tty({ fd: nullA }), err: tty({ fd: zero }) });
    apart.rows.started('stdout', START('c1'));
    apart.rows.text('stderr', 'x\n');
    apart.rows.take('c1').replace('R');
    assert.equal(apart.out.text.endsWith(`${UP(1)}R${DOWN(1)}`), true, 'two devices are two terminals');

    // A descriptor that is gone: the stream stands for itself.
    const gone = rowsOn({ out: tty({ fd: 987654 }), err: tty({ fd: 987654 }) });
    gone.rows.started('stdout', START('c1'));
    gone.rows.text('stderr', 'x\n');
    gone.rows.take('c1').replace('R');
    assert.equal(gone.out.text.endsWith(`${UP(1)}R${DOWN(1)}`), true);
    // Not a terminal: the descriptor is not looked at.
    const none = rowsOn({ out: tty({ fd: nullA, isTTY: false }), err: tty({ fd: nullA, isTTY: false }) });
    none.rows.started('stdout', START('c1'));
    none.rows.text('stderr', 'x\n');
    none.rows.take('c1').replace('R');
    assert.equal(none.out.text.endsWith(`${UP(1)}R${DOWN(1)}`), true);
  } finally {
    for (const fd of fds) fs.closeSync(fd);
  }
});

test('guard: a question of the terminal is a barrier before and after, a line of start is none', async () => {
  const log = [];
  const terminal = {
    flag: 'value',
    async ask(...args) { log.push(['ask', args]); return 'answer'; },
    note(...args) { log.push(['note', args, this === terminal]); return 'noted'; },
    stop() { log.push(['stop', this === terminal]); return 'stopped'; },
    async exclusive(fn, options) { log.push(['exclusive', options]); return fn('arg'); },
  };
  const { rows } = rowsOn();
  const guarded = rows.guard(terminal);
  assert.equal(guarded.flag, 'value');
  assert.equal(guarded.stop(), 'stopped');
  assert.deepEqual(log.pop(), ['stop', true], 'any other function is bound to the terminal');

  const frozen = async (run) => {
    rows.started('stdout', START('c1'));
    const result = await run();
    return { result, slot: rows.take('c1') };
  };
  let outcome = await frozen(() => guarded.ask('Password: ', { secret: true }));
  assert.equal(outcome.result, 'answer');
  assert.deepEqual(log.pop(), ['ask', ['Password: ', { secret: true }]]);
  assert.equal(outcome.slot.replace('R'), false, 'ask');

  outcome = await frozen(() => guarded.note('hello'));
  assert.equal(outcome.result, 'noted');
  assert.deepEqual(log.pop(), ['note', ['hello'], true]);
  assert.equal(outcome.slot.replace('R'), false, 'note');

  outcome = await frozen(() => guarded.exclusive(async (x) => `done ${x}`));
  assert.equal(outcome.result, 'done arg');
  assert.equal(outcome.slot.replace('R'), false, 'exclusive');

  // A failing question leaves the barrier after it too, and what started inside it is final.
  rows.started('stdout', START('c2'));
  await assert.rejects(guarded.exclusive(async () => {
    rows.started('stdout', START('inside'));
    throw new Error('boom');
  }, { x: 1 }), { message: 'boom' });
  assert.deepEqual(log.pop(), ['exclusive', { x: 1 }]);
  assert.equal(rows.take('c2').replace('R'), false);
  assert.equal(rows.take('inside').replace('R'), false);

  // A line of start (exclusive with line) is no barrier, and its function is not wrapped.
  rows.started('stdout', START('c3'));
  const direct = await guarded.exclusive((x) => x, { line: true });
  assert.equal(direct, 'arg', 'the function goes through as it is');
  assert.deepEqual(log.pop(), ['exclusive', { line: true }]);
  assert.equal(rows.take('c3').replace('R'), true);
});

test('attach and detach: a screen takes every row, and the real stream gets them again after detach', () => {
  const plainOut = makeStream();
  const { rows } = rowsOn({ out: plainOut, err: makeStream() });
  assert.equal(rows.isTerminal('stdout'), false);
  const calls = [];
  const sink = {
    text: (...args) => calls.push(['text', ...args]),
    started: (info) => calls.push(['started', info]),
    take: (callId) => { calls.push(['take', callId]); return { id: 9 }; },
  };
  const view = rows.stream('stdout');
  rows.attach(sink);
  assert.equal(rows.isTerminal('stdout'), true, 'a screen is a terminal');
  assert.equal(rows.isTerminal('stderr'), true);
  assert.equal(view.isTTY, true);
  assert.equal(view.columns, 100000);
  assert.equal(view.write('line\n'), true);
  rows.text('stderr', 'whole\n');
  rows.started('stdout', START('c1', 3));
  assert.deepEqual(rows.take('c1'), { id: 9 });
  assert.deepEqual(calls, [
    ['text', 'stdout', 'line\n', false],
    ['text', 'stderr', 'whole\n', true],
    ['started', {
      callId: 'c1', id: 3, text: 'STARTED c1', ts: '2026-12-14T19:00:59.000Z',
    }],
    ['take', 'c1'],
  ]);
  assert.equal(plainOut.text, '', 'nothing reached the real stream');
  rows.detach();
  assert.equal(rows.isTerminal('stdout'), false);
  assert.equal(view.isTTY, false);
  assert.equal(view.columns, undefined);
  view.write('back\n');
  assert.equal(plainOut.text, 'back\n');
});

test('attach: the rows that wait are final, so a call that ends after the screen closes is a new row', () => {
  const { rows } = rowsOn();
  rows.started('stdout', START('c1'));
  rows.attach({ text() {}, started() {}, take: () => null });
  rows.detach();
  assert.equal(rows.take('c1'), null);
  rows.started('stdout', START('c2'));
  assert.equal(rows.take('c2').replace('R'), true, 'a row started after detach is fine');
});

test('record: tells the observer of each row, and does nothing without one', () => {
  const seen = [];
  const { rows } = rowsOn({ observe: (info) => seen.push(info) });
  rows.record({ id: 1, said: { text: 'x' } });
  assert.deepEqual(seen, [{ id: 1, said: { text: 'x' } }]);
  assert.doesNotThrow(() => rowsOn().rows.record({ id: 2 }));
});

test('guard: a row printed while a question holds the terminal keeps its id but is never rewritten', async () => {
  let release;
  const waiting = new Promise((resolve) => { release = resolve; });
  const terminal = { async exclusive(fn) { return fn(); }, async ask() { await waiting; return 'x'; } };
  const { rows, out } = rowsOn();
  const guarded = rows.guard(terminal);
  const asked = guarded.exclusive(() => guarded.ask('Password: '));
  await new Promise((resolve) => { setImmediate(resolve); });
  rows.started('stdout', START('b1', 7));
  rows.text('stdout', 'a later line\n');
  const slot = rows.take('b1');
  assert.equal(slot.id, 7);
  const before = out.text;
  assert.equal(slot.replace('result'), false);
  assert.equal(out.text, before);
  release();
  await asked;
  rows.started('stdout', START('b2', 8));
  assert.equal(rows.take('b2').replace('ok'), true);
});
