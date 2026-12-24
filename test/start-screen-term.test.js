import test from 'node:test';
import assert from 'node:assert/strict';
import { makeTerm, fitRow, DRAW_PACE_MS } from '../src/start-screen/term.js';
import { ESC_WAIT_MS } from '../src/start-screen/keys.js';
import {
  makeGrid, fakeInput, fakeProcess, fakeClock, listeners, until, cameBack,
} from './start-screen-grid.js';

// A terminal on the model grid, what its caller was told, and the listeners before it was made.
function setup({ columns = 40, rows = 5, clock = fakeClock() } = {}) {
  const output = makeGrid({ columns, rows });
  const input = fakeInput();
  const proc = fakeProcess();
  const before = listeners(input, output, proc);
  const screen = makeTerm({
    input, output, process: proc, clock,
  });
  const told = {
    keys: [], sizes: [], signals: [], ends: [],
  };
  const handlers = {
    onKey: (key) => told.keys.push(key),
    onResize: (size) => told.sizes.push(size),
    onSignal: (name) => told.signals.push(name),
    onEnd: (reason) => told.ends.push(reason),
  };
  return {
    output, input, proc, screen, clock, told, handlers, before,
  };
}

async function feed(t, chunks) {
  for (const chunk of chunks) {
    t.input.write(chunk);
    // eslint-disable-next-line no-await-in-loop
    await until(() => t.input.readableLength === 0, `the chunk ${JSON.stringify(chunk)} read`);
  }
}

test('fitRow: cut at the columns, only reverse and reset kept, other codes dropped and signs written out', () => {
  assert.equal(fitRow('abcdef', 4), 'abcd');
  assert.equal(fitRow('abc', 10), 'abc');
  assert.equal(fitRow('\u001b[7mab\u001b[0m', 2), '\u001b[7mab\u001b[0m');
  assert.equal(fitRow('a\u001b[2Jb\u001b[34mc', 10), 'abc');
  assert.equal(fitRow('\u001b[32mUP\u001b[0m \u001b[33mW\u001b[31mD\u001b[0m', 10), '\u001b[32mUP\u001b[0m \u001b[33mW\u001b[31mD\u001b[0m');
  // The two colours of a key of the keys bar take no place, and no other bold or compound code passes.
  assert.equal(fitRow('\u001b[1;36mv\u001b[0m \u001b[1;31mq\u001b[0m', 3), '\u001b[1;36mv\u001b[0m \u001b[1;31mq\u001b[0m');
  assert.equal(fitRow('\u001b[1ma\u001b[36mb\u001b[1;32mc\u001b[36;1md', 10), 'abcd');
  // The dimmed screen behind a box.
  assert.equal(fitRow('\u001b[2mab\u001b[0m', 2), '\u001b[2mab\u001b[0m');
  assert.equal(fitRow(42, 10), '42');
  // A wide sign that does not fit whole ends the row.
  assert.equal(fitRow('ab\u4e2d', 3), 'ab');
  assert.equal(fitRow('a\u4e2d', 3), 'a\u4e2d');
  // The emoji form selector takes one more place.
  assert.equal(fitRow('e\ufe0f', 1), 'e');
  assert.equal(fitRow('e\ufe0f', 2), 'e\ufe0f');
  // No raw escape, carriage return or bell comes out of a text.
  const out = fitRow('a\u001b]0;title\u0007b\rc\u001b', 100);
  assert.doesNotMatch(out, /[\u001b\r\u0007]/);
});

test('open and close: the full screen and raw input come back, also when closed twice', () => {
  const t = setup();
  assert.equal(t.screen.state, 'new');
  t.screen.open(t.handlers);
  assert.equal(t.screen.state, 'full');
  assert.equal(t.output.alternate, true);
  assert.equal(t.output.cursorShown, false);
  assert.equal(t.output.wrap, false);
  assert.equal(t.output.paste, true);
  assert.equal(t.input.isRaw, true);
  t.screen.close();
  t.screen.close();
  assert.equal(t.screen.state, 'closed');
  cameBack(t);
  assert.equal(t.input.isPaused(), true);
  assert.deepEqual(t.told.ends, []);
});

test('open: once only; a failed open puts everything back and throws', () => {
  const t = setup();
  t.screen.open(t.handlers);
  assert.throws(() => t.screen.open(t.handlers), /^Error: the screen was opened before$/);
  t.screen.close();
  cameBack(t);
  const raw = setup();
  raw.input.rawFail = new Error('no raw');
  assert.throws(() => raw.screen.open(raw.handlers), /no raw/);
  assert.equal(raw.screen.state, 'closed');
  raw.input.rawFail = undefined;
  cameBack(raw);
  const out = setup();
  out.output.failNext(new Error('no write'));
  assert.throws(() => out.screen.open(out.handlers), /no write/);
  cameBack(out);
});

test('size: the size of the output, 80 by 24 when it has none', () => {
  const t = setup({ columns: 30, rows: 7 });
  assert.deepEqual(t.screen.size, { columns: 30, rows: 7 });
  t.output.columns = undefined;
  t.output.rows = 0;
  assert.deepEqual(t.screen.size, { columns: 80, rows: 24 });
});

test('draw: rows are placed by number, only changed rows are written, the pace is kept', () => {
  const t = setup();
  t.screen.draw(['early']);
  assert.equal(t.output.text, '');
  t.screen.open(t.handlers);
  t.screen.draw(['one', 'two', 'three']);
  assert.deepEqual(t.output.screenRows(), ['one', 'two', 'three', '', '']);
  t.output.since();
  // Within the pace: a timer holds the latest lines, a second draw only replaces them.
  t.screen.draw(['one', 'TWO', 'three']);
  t.screen.draw(['one', 'TWO!', 'three', 'x', 'y', 'cut']);
  assert.equal(t.output.since(), '');
  assert.equal(t.clock.pending, 1);
  t.clock.advance(DRAW_PACE_MS);
  const written = t.output.since();
  assert.match(written, /\u001b\[2;1H/);
  assert.doesNotMatch(written, /\u001b\[1;1H/);
  assert.deepEqual(t.output.screenRows(), ['one', 'TWO!', 'three', 'x', 'y']);
  // The same lines after the pace: nothing is written.
  t.clock.advance(DRAW_PACE_MS);
  t.screen.draw(['one', 'TWO!', 'three', 'x', 'y']);
  assert.equal(t.output.since(), '');
  // A draw with a wide row is cut at the columns.
  t.clock.advance(DRAW_PACE_MS);
  t.screen.draw(['z'.repeat(60)]);
  assert.equal(t.output.screenRows()[0], 'z'.repeat(40));
  t.screen.close();
  cameBack(t);
});

test('draw: a write that throws ends the screen, the paced one too', () => {
  const t = setup();
  t.screen.open(t.handlers);
  t.output.failNext(new Error('gone'));
  t.screen.draw(['a']);
  assert.equal(t.screen.state, 'closed');
  assert.equal(t.told.ends[0].message, 'gone');
  const p = setup();
  p.screen.open(p.handlers);
  p.screen.draw(['a']);
  p.screen.draw(['b']);
  p.output.failNext(new Error('gone later'));
  p.clock.advance(DRAW_PACE_MS);
  assert.equal(p.screen.state, 'closed');
  assert.equal(p.told.ends[0].message, 'gone later');
  // A draw after the close writes nothing.
  p.screen.draw(['c']);
});

test('keys: given to onKey; a lone esc waits and is given after its time; more input cancels the wait', async () => {
  const t = setup();
  t.screen.open(t.handlers);
  await feed(t, ['ab', '\u001b[A']);
  assert.deepEqual(t.told.keys, ['a', 'b', 'up']);
  await feed(t, ['\u001b']);
  assert.equal(t.clock.pending, 1);
  t.clock.advance(ESC_WAIT_MS);
  assert.deepEqual(t.told.keys.slice(3), ['esc']);
  await feed(t, ['\u001b', '[B']);
  assert.deepEqual(t.told.keys.slice(4), ['down']);
  assert.equal(t.clock.pending, 0);
  t.screen.close();
  cameBack(t);
});

test('keys: a handler that throws ends the screen; later keys of the chunk are not given', async () => {
  const t = setup();
  t.handlers.onKey = (key) => {
    t.told.keys.push(key);
    throw new Error('boom');
  };
  t.screen.open(t.handlers);
  await feed(t, ['xyz']);
  assert.deepEqual(t.told.keys, ['x']);
  assert.equal(t.screen.state, 'closed');
  assert.equal(t.told.ends[0].message, 'boom');
  cameBack(t);
});

test('end of the input and errors of the streams end the screen', () => {
  const a = setup();
  a.screen.open(a.handlers);
  a.input.emit('end');
  assert.deepEqual(a.told.ends, ['input ended']);
  cameBack(a);
  const b = setup();
  b.screen.open(b.handlers);
  const err = new Error('stream');
  b.output.emit('error', err);
  assert.deepEqual(b.told.ends, [err]);
  cameBack(b);
  const c = setup();
  c.screen.open(c.handlers);
  c.input.emit('error', err);
  assert.deepEqual(c.told.ends, [err]);
  cameBack(c);
});

test('signals: SIGINT goes to onSignal, SIGTERM and SIGHUP end the screen', () => {
  const t = setup();
  t.screen.open(t.handlers);
  t.proc.emit('SIGINT');
  assert.deepEqual(t.told.signals, ['SIGINT']);
  assert.equal(t.screen.state, 'full');
  t.handlers.onSignal = () => { throw new Error('sig'); };
  t.proc.emit('SIGINT');
  assert.equal(t.told.ends[0].message, 'sig');
  cameBack(t);
  for (const name of ['SIGTERM', 'SIGHUP']) {
    const s = setup();
    s.screen.open(s.handlers);
    s.proc.emit(name);
    assert.deepEqual(s.told.ends, [name]);
    cameBack(s);
  }
});

test('the exit of the process and a crash close the screen without a call to onEnd', () => {
  for (const name of ['exit', 'uncaughtExceptionMonitor']) {
    const t = setup();
    t.screen.open(t.handlers);
    t.proc.emit(name);
    assert.equal(t.screen.state, 'closed');
    assert.deepEqual(t.told.ends, []);
    cameBack(t);
  }
});

test('resize: the caller is told the size and every row is drawn again', () => {
  const t = setup();
  t.screen.open(t.handlers);
  t.screen.draw(['one', 'two']);
  t.output.since();
  t.clock.advance(DRAW_PACE_MS);
  t.output.resize(20, 3);
  assert.deepEqual(t.told.sizes, [{ columns: 20, rows: 3 }]);
  t.clock.advance(DRAW_PACE_MS);
  assert.deepEqual(t.output.screenRows(), ['one', 'two', '']);
  t.handlers.onResize = () => { throw new Error('size'); };
  t.output.resize(10, 3);
  assert.equal(t.told.ends[0].message, 'size');
  cameBack(t);
});

test('SIGCONT: raw mode and the modes are set again and every row is painted again', () => {
  const t = setup();
  t.screen.open(t.handlers);
  t.screen.draw(['one']);
  t.output.since();
  t.input.rawCalls.length = 0;
  t.proc.emit('SIGCONT');
  assert.deepEqual(t.input.rawCalls, [false, true]);
  assert.match(t.output.since(), /\u001b\[\?25l\u001b\[\?7l\u001b\[\?2004h.*\u001b\[1;1H/s);
  t.input.rawFail = new Error('lost');
  t.input.rawFailWhen = true;
  t.proc.emit('SIGCONT');
  assert.equal(t.told.ends[0].message, 'lost');
  t.input.rawFail = undefined;
  cameBack(t);
});

test('close: each step is tried, a terminal that is gone does not stop the rest', () => {
  const t = setup();
  t.screen.open(t.handlers);
  t.screen.draw(['a']);
  t.screen.draw(['b']);
  assert.equal(t.clock.pending, 1);
  t.output.failNext(new Error('gone'));
  t.input.rawFail = new Error('gone');
  t.input.pause = () => { throw new Error('gone'); };
  t.screen.close();
  assert.equal(t.clock.pending, 0);
  assert.deepEqual(listeners(t.input, t.output, t.proc), t.before);
});

test('the real clock is the default: a held draw is written after the pace, a lone esc after its time', async () => {
  const output = makeGrid({ columns: 20, rows: 3 });
  const input = fakeInput();
  const proc = fakeProcess();
  const screen = makeTerm({ input, output, process: proc });
  const keys = [];
  screen.open({
    onKey: (key) => keys.push(key), onResize() {}, onSignal() {}, onEnd() {},
  });
  screen.draw(['first']);
  screen.draw(['second']);
  assert.deepEqual(output.screenRows(), ['first', '', '']);
  await until(() => output.screenRows()[0] === 'second', 'the held draw');
  input.write('\u001b');
  await until(() => keys.length === 1, 'the lone esc');
  assert.deepEqual(keys, ['esc']);
  // A timer that is held at the close is cleared with the real clock.
  screen.draw(['third']);
  screen.draw(['fourth']);
  input.write('\u001b');
  await until(() => input.readableLength === 0, 'the esc read');
  screen.close();
  assert.equal(output.alternate, false);
});

test('fitRow: box drawing and block signs take one place each, as the full screen draws them', () => {
  assert.equal(fitRow('─'.repeat(10), 10), '─'.repeat(10));
  assert.equal(fitRow('─'.repeat(10), 4), '─'.repeat(4));
  assert.equal(fitRow('│ ▌ ┐', 5), '│ ▌ ┐');
});

test('page: the normal screen for plain lines, whole however long they are; back paints the full screen again', async () => {
  const t = setup({ columns: 20, rows: 5 });
  t.screen.open(t.handlers);
  t.screen.draw(['one', 'two']);
  t.screen.draw(['one', 'three']);
  const long = ` ${'x'.repeat(50)} end`;
  t.screen.page(['', long, 'a\u001b[2Jb \u001b[1;36mn\u001b[0m']);
  assert.equal(t.screen.state, 'full');
  assert.equal(t.output.alternate, false);
  assert.equal(t.output.wrap, true);
  assert.equal(t.output.cursorShown, true);
  assert.equal(t.output.paste, true, 'a paste on the page is not read as typed keys');
  assert.equal(t.input.isRaw, true, 'the keys stay with the screen');
  assert.ok(t.output.since().includes(`\n${long}\nab \u001b[1;36mn\u001b[0m\n`), 'the long line is written whole, with no code of its own');
  assert.equal(t.clock.pending, 0, 'the held draw is dropped');
  // Nothing is painted over the lines: not by a draw, a resize or a SIGCONT.
  t.screen.draw(['one', 'four']);
  t.output.resize(30, 6);
  assert.equal(t.output.since(), '');
  // A SIGCONT writes the paste mode of the page again, as the shell may have changed it, and nothing else.
  t.proc.emit('SIGCONT');
  t.clock.advance(DRAW_PACE_MS);
  assert.equal(t.output.since(), '\u001b[?2004h');
  assert.equal(t.input.isRaw, true);
  // More lines go below, and the keys come.
  t.screen.page(['more']);
  assert.equal(t.output.since(), 'more\n');
  await feed(t, ['n']);
  assert.deepEqual(t.told.keys, ['n']);
  t.screen.back();
  t.screen.back();
  t.clock.advance(DRAW_PACE_MS);
  assert.equal(t.output.alternate, true);
  assert.equal(t.output.cursorShown, false);
  assert.equal(t.output.wrap, false);
  assert.deepEqual(t.output.screenRows().slice(0, 2), ['one', 'four']);
  assert.deepEqual(t.output.switches, ['alternate', 'normal', 'alternate']);
  t.screen.close();
  cameBack(t);
});

test('page: a close during it leaves the lines alone, and before or after the full screen it is nothing', () => {
  const t = setup();
  t.screen.page(['early']);
  t.screen.back();
  assert.equal(t.output.text, '');
  t.screen.open(t.handlers);
  t.screen.page(['here']);
  t.output.since();
  t.screen.close();
  assert.equal(t.output.since(), '\u001b[?2004l', 'the normal screen was back already, so the paste mode alone goes');
  cameBack(t);
  t.screen.page(['late']);
  t.screen.back();
  assert.equal(t.output.since(), '');
});

test('page: a write that throws ends the screen, on the way to it and on the way back', () => {
  for (const step of ['page', 'back']) {
    const t = setup();
    t.screen.open(t.handlers);
    if (step === 'back') t.screen.page(['x']);
    t.output.failNext(new Error('gone'));
    t.screen[step](['y']);
    assert.equal(t.screen.state, 'closed', step);
    assert.equal(t.told.ends[0].message, 'gone', step);
    cameBack(t);
  }
});

test('page: a paste on the page comes as a paste, not as keys', async () => {
  const t = setup();
  t.screen.open(t.handlers);
  t.screen.page(['here']);
  await feed(t, ['\u001b[200~cqy\u001b[201~']);
  assert.deepEqual(t.told.keys, [{ paste: 'cqy' }]);
  t.screen.close();
  cameBack(t);
});

test('page: back paints every row again, with no resize and no SIGCONT in between', () => {
  const t = setup({ columns: 20, rows: 5 });
  t.screen.open(t.handlers);
  t.screen.draw(['one', 'two']);
  t.screen.page(['here']);
  t.screen.back();
  t.clock.advance(DRAW_PACE_MS);
  assert.deepEqual(t.output.screenRows().slice(0, 2), ['one', 'two']);
  t.screen.close();
  cameBack(t);
});

test('page: after back, a SIGCONT writes the modes of the full screen and a close leaves it', () => {
  const t = setup();
  t.screen.open(t.handlers);
  t.screen.page(['here']);
  t.screen.back();
  t.output.since();
  t.proc.emit('SIGCONT');
  assert.match(t.output.since(), /\u001b\[\?25l\u001b\[\?7l\u001b\[\?2004h/);
  t.screen.close();
  assert.match(t.output.since(), /\u001b\[\?1049l/);
  cameBack(t);
});

test('page: a close whose write throws, with the page shown, still turns raw mode off', () => {
  const t = setup();
  t.screen.open(t.handlers);
  t.screen.page(['here']);
  t.output.failNext(new Error('gone'));
  t.screen.close();
  assert.equal(t.screen.state, 'closed');
  assert.equal(t.input.isRaw, false);
  assert.equal(t.input.isPaused(), true);
});
