import test from 'node:test';
import assert from 'node:assert/strict';
import { makeTerminal } from '../src/terminal.js';
import { statusColor } from '../src/audit.js';
import { makeScreen, GO_BACK, DRAW_PACE_MS } from '../src/interactive/screen.js';
import {
  makeGrid, fakeInput, fakeProcess, fakeClock, listeners, until, cameBack,
} from './screen-grid.js';

// A screen on the model terminal, what its caller was told, and the listeners before it was made.
function setup({
  columns = 40, rows = 5, unsure = 1, clock = fakeClock(),
} = {}) {
  const output = makeGrid({ columns, rows, unsure });
  const input = fakeInput();
  const proc = fakeProcess();
  const before = listeners(input, output, proc);
  const screen = makeScreen({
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

const count = (text, part) => text.split(part).length - 1;

// What a terminal sends for a paste of text: with the marks around it while bracketed paste is on, else the text alone.
const pasted = (t, text) => (t.output.paste ? `\u001b[200~${text}\u001b[201~` : text);

// The next write of exactly this text throws once, as a terminal whose write failed.
function failOnce(t, text, err) {
  const { write } = t.output;
  t.output.write = (chunk) => {
    if (String(chunk) !== text) return write(chunk);
    t.output.write = write;
    throw err;
  };
}

// Writes each chunk and waits until the screen has read it.
async function feed(t, chunks) {
  for (const chunk of chunks) {
    t.input.write(chunk);
    // eslint-disable-next-line no-await-in-loop
    await until(() => t.input.readableLength === 0, `the chunk ${JSON.stringify(chunk)} read`);
  }
}

test('open: the full screen and raw input; close brings the terminal back, also when called twice', () => {
  const t = setup();
  assert.equal(t.screen.state, 'new');
  t.screen.open(t.handlers);
  assert.equal(t.screen.state, 'full');
  assert.equal(t.output.alternate, true);
  assert.equal(t.output.cursorShown, false);
  assert.equal(t.output.wrap, false);
  assert.equal(t.output.paste, true);
  assert.equal(t.input.isRaw, true);
  assert.equal(t.input.isPaused(), false);
  t.screen.close();
  assert.equal(t.screen.state, 'closed');
  cameBack(t);
  assert.equal(t.input.isPaused(), true);
  t.screen.close();
  cameBack(t);
  assert.deepEqual(t.output.switches, ['alternate', 'normal']);
  assert.deepEqual(t.told.ends, []);
});

test('open: a screen opens once', () => {
  const t = setup();
  t.screen.open(t.handlers);
  assert.throws(() => t.screen.open(t.handlers), /^Error: the screen was opened before$/);
  t.screen.close();
  assert.throws(() => t.screen.open(t.handlers), /^Error: the screen was opened before$/);
  cameBack(t);
  const never = setup();
  never.screen.close();
  assert.equal(never.screen.state, 'closed');
  assert.throws(() => never.screen.open(never.handlers), /the screen was opened before/);
  assert.equal(never.output.text, '');
  cameBack(never);
});

test('draw: each row is placed by its number, and only the rows that changed are written', () => {
  const t = setup();
  t.screen.open(t.handlers);
  t.screen.draw(['one', 'two', 'three', 'four', 'five']);
  assert.deepEqual(t.output.screenRows(), ['one', 'two', 'three', 'four', 'five']);
  t.output.since();
  t.clock.advance(DRAW_PACE_MS);
  t.screen.draw(['one', 'TWO', 'three', 'four', 'five']);
  const written = t.output.since();
  assert.match(written, /\u001b\[2;1H/);
  assert.doesNotMatch(written, /\u001b\[[13-5];1H/);
  assert.deepEqual(t.output.screenRows(), ['one', 'TWO', 'three', 'four', 'five']);
  // A shorter text clears the rest of its row; rows without a line are empty; lines past the last row are not drawn.
  t.clock.advance(DRAW_PACE_MS);
  t.screen.draw(['o', 't']);
  assert.deepEqual(t.output.screenRows(), ['o', 't', '', '', '']);
  t.clock.advance(DRAW_PACE_MS);
  t.screen.draw(['1', '2', '3', '4', '5', '6', '7']);
  assert.deepEqual(t.output.screenRows(), ['1', '2', '3', '4', '5']);
  assert.doesNotMatch(t.output.since(), /6|7/);
  // The same lines again: nothing is written.
  t.clock.advance(DRAW_PACE_MS);
  t.screen.draw(['1', '2', '3', '4', '5']);
  assert.equal(t.output.since(), '');
  t.screen.close();
  cameBack(t);
});

test('draw: at most once in DRAW_PACE_MS, and then the latest lines', () => {
  const t = setup();
  t.screen.open(t.handlers);
  t.screen.draw(['a']);
  assert.equal(t.output.screenRows()[0], 'a');
  t.screen.draw(['b']);
  assert.equal(t.output.screenRows()[0], 'a');
  assert.equal(t.clock.pending, 1);
  t.clock.advance(50);
  t.screen.draw(['c']);
  assert.equal(t.clock.pending, 1);
  t.clock.advance(49);
  assert.equal(t.output.screenRows()[0], 'a');
  t.clock.advance(1);
  assert.equal(t.output.screenRows()[0], 'c');
  assert.equal(t.clock.pending, 0);
  // A draw that waits is dropped at close.
  t.screen.draw(['d']);
  assert.equal(t.clock.pending, 1);
  t.screen.close();
  cameBack(t);
  assert.equal(t.output.screenRows('alternate')[0], 'c');
});

test('draw gives the number of its lines, and painted the number of the lines that the terminal shows', async () => {
  const t = setup();
  assert.equal(t.screen.painted, 0);
  t.screen.open(t.handlers);
  assert.equal(t.screen.draw(['a']), 1);
  assert.equal(t.screen.painted, 1);
  // Lines that wait for the pace are not shown yet; the paint shows the latest.
  assert.equal(t.screen.draw(['b']), 2);
  assert.equal(t.screen.draw(['c']), 3);
  assert.equal(t.screen.painted, 1);
  t.clock.advance(DRAW_PACE_MS);
  assert.equal(t.screen.painted, 3);
  // The same lines again: nothing is written, and the terminal shows them.
  t.clock.advance(DRAW_PACE_MS);
  t.output.since();
  assert.equal(t.screen.draw(['c']), 4);
  assert.equal(t.output.since(), '');
  assert.equal(t.screen.painted, 4);
  // Lines drawn while the screen stands aside are shown on the way back.
  await t.screen.aside(() => {
    assert.equal(t.screen.draw(['d']), 5);
  });
  assert.equal(t.screen.painted, 4);
  await until(() => t.output.normalText().includes(GO_BACK) && t.input.isRaw, 'the wait for Enter');
  t.input.write('\r');
  await until(() => t.screen.state === 'full', 'the full screen');
  assert.equal(t.screen.painted, 5);
  assert.equal(t.output.screenRows()[0], 'd');
  // A new size draws the latest lines again, at the pace.
  t.output.resize(30, 5);
  t.clock.advance(DRAW_PACE_MS);
  assert.equal(t.screen.painted, 6);
  t.screen.close();
  cameBack(t);
});

test('dropRead: the rest of a read goes, and a start of a sequence that waits, unless it is inside a paste', async () => {
  const t = setup();
  t.screen.open({
    ...t.handlers,
    onKey: (key) => {
      t.told.keys.push(key);
      if (key === 'x') t.screen.dropRead();
    },
  });
  await feed(t, ['axyz']);
  assert.deepEqual(t.told.keys, ['a', 'x']);
  // A lone esc at the end of the read would wait for its next sign: it goes, with its timer.
  await feed(t, ['bx\u001b']);
  assert.deepEqual(t.told.keys, ['a', 'x', 'b', 'x']);
  assert.equal(t.clock.pending, 0);
  // The next read counts.
  await feed(t, ['k']);
  assert.deepEqual(t.told.keys.slice(4), ['k']);
  // Inside a paste the reading is kept: the start of the end mark waits for its rest, and a paste stays no key.
  await feed(t, ['x\u001b[200~qy\u001b', '[201~j']);
  assert.deepEqual(t.told.keys.slice(5), ['x', 'j']);
  await feed(t, ['x\u001b[200~q', 'y\u001b[201~l']);
  assert.deepEqual(t.told.keys.slice(7), ['x', 'l']);
  // An esc that waits from an earlier read goes too when dropRead comes between two reads.
  await feed(t, ['\u001b']);
  assert.equal(t.clock.pending, 1);
  t.screen.dropRead();
  assert.equal(t.clock.pending, 0);
  await feed(t, ['m']);
  assert.deepEqual(t.told.keys.slice(9), ['m']);
  t.screen.close();
  cameBack(t);
});

test('draw before open and after close writes nothing', () => {
  const t = setup();
  t.screen.draw(['early']);
  assert.equal(t.output.text, '');
  t.screen.open(t.handlers);
  t.screen.close();
  t.output.since();
  t.screen.draw(['late']);
  assert.equal(t.output.since(), '');
  cameBack(t);
});

test('a new size: told to the caller, and every row is written again; a size too small is passed on', () => {
  const t = setup();
  t.screen.open(t.handlers);
  t.screen.draw(['a', 'b']);
  t.output.since();
  t.output.resize(30, 6);
  assert.deepEqual(t.told.sizes, [{ columns: 30, rows: 6 }]);
  assert.deepEqual(t.screen.size, { columns: 30, rows: 6 });
  t.clock.advance(DRAW_PACE_MS);
  const written = t.output.since();
  for (let row = 1; row <= 6; row += 1) assert.match(written, new RegExp(`\\u001b\\[${row};1H`));
  assert.deepEqual(t.output.screenRows(), ['a', 'b', '', '', '', '']);
  // The caller draws for the new size at once: those lines are drawn.
  t.output.resize(8, 2);
  t.screen.draw(['too small', 'x']);
  t.clock.advance(DRAW_PACE_MS);
  assert.deepEqual(t.told.sizes.at(-1), { columns: 8, rows: 2 });
  assert.deepEqual(t.output.screenRows(), ['too smal', 'x']);
  t.screen.close();
  cameBack(t);
});

test('an output without a size is 80 columns and 24 rows', () => {
  const t = setup();
  delete t.output.columns;
  t.output.rows = 0;
  assert.deepEqual(t.screen.size, { columns: 80, rows: 24 });
});

for (const unsure of [1, 2]) {
  test(`wide signs and signs of unsure width never reach the next row, a sign with U+FE0F taking ${unsure} cells`, () => {
    const t = setup({ columns: 10, rows: 7, unsure });
    t.screen.open(t.handlers);
    t.screen.draw([
      'abcdefghi\u4e2d',
      '\u4e2d'.repeat(6),
      'abcdefghi\u263a\ufe0f',
      'abcdefg\u2764\ufe0fx',
      'abcdefgh\u{1f600}',
      `ae${'\u0301'.repeat(9)}b`,
      'abcdefghi\u00a9\ufe0f',
    ]);
    assert.deepEqual(t.output.overflows, []);
    assert.deepEqual(t.output.screenRows(), [
      'abcdefghi', '\u4e2d'.repeat(5), 'abcdefghi', 'abcdefg\u2764\ufe0f', 'abcdefgh\u{1f600}', `ae${'\u0301'.repeat(9)}b`,
      'abcdefghi\u00a9',
    ]);
    t.screen.close();
    cameBack(t);
  });
}

test('untrusted text cannot move the cursor, clear the screen or write over the next row', () => {
  const t = setup({ columns: 60, rows: 4 });
  t.screen.open(t.handlers);
  t.screen.draw([
    'a\u001b[2Jb\nc\rd\u001b[1;1He\u0007',
    'next',
    '\u001b[31mred\u001b[0m plain',
    '\u009b2J\u202eabc\u001b]0;title\u0007\u001b[12',
  ]);
  assert.deepEqual(t.output.screenRows(), [
    'ab\\u000ac\\u000dde\\u0007',
    'next',
    'red plain',
    '\\u009b2J\\u202eabc\\u001b]0;title\\u0007\\u001b[12',
  ]);
  assert.doesNotMatch(t.output.text, /\u001b\[2J/);
  assert.equal(count(t.output.text, '\u001b[1;1H'), 1, 'only the screen places row 1');
  t.screen.close();
  cameBack(t);
});

test('only the colours of the log lines pass: any other colour code is dropped whole', () => {
  const t = setup({ columns: 60, rows: 4 });
  t.screen.open(t.handlers);
  t.screen.draw([
    'shop\u001b[8m DENIED',
    '\u001b[38;2;0;0;0;48;2;0;0;0mblack',
    '\u001b[5;7mblink\u001b[1;32mbold\u001b[m',
    '\u001b[31mDENIED\u001b[0m \u001b[32mOK\u001b[0m \u001b[33mWARN\u001b[0m',
  ]);
  assert.deepEqual(t.output.screenRows(), ['shop DENIED', 'black', 'blinkbold', 'DENIED OK WARN']);
  const codes = t.output.text.match(/\u001b\[[0-9;]*m/g);
  assert.deepEqual([...new Set(codes)].sort(), ['\u001b[0m', '\u001b[31m', '\u001b[32m', '\u001b[33m']);
  t.screen.close();
  cameBack(t);
});

test('every colour that statusColor gives a status passes', () => {
  const statuses = ['ok', 'OK', 'UP', 'READY', 'REVIEW', 'TIMEOUT', 'ERROR', 'WARN', 'SKIPPED', 'DENIED', 'DOWN', 'FAIL', 'exit 2'];
  const t = setup({ columns: 60, rows: statuses.length });
  t.screen.open(t.handlers);
  const lines = statuses.map((status) => `\u001b[${statusColor(status)}m${status}\u001b[0m`);
  t.screen.draw(lines);
  assert.deepEqual(t.output.screenRows(), statuses);
  for (const line of lines) assert.ok(t.output.text.includes(line), line);
  t.screen.close();
  cameBack(t);
});

test('a colour code past the cut is dropped, and a row starts and ends without colour', () => {
  const t = setup({ columns: 5, rows: 1 });
  t.screen.open(t.handlers);
  t.screen.draw(['\u001b[31mabcdefg\u001b[0m']);
  assert.deepEqual(t.output.screenRows(), ['abcde']);
  assert.match(t.output.text, /\u001b\[1;1H\u001b\[0m\u001b\[K\u001b\[31mabcde\u001b\[0m$/);
  t.screen.close();
  cameBack(t);
});

test('keys: from the bytes, an arrow in two pieces, a lone esc after ESC_WAIT_MS, nothing from a paste', async () => {
  const t = setup();
  t.screen.open(t.handlers);
  t.input.write('jk\u001b[A');
  await until(() => t.told.keys.length === 3, 'three keys');
  assert.deepEqual(t.told.keys, ['j', 'k', 'up']);
  t.input.write('\u001b');
  await until(() => t.clock.pending === 1, 'the wait for a next sign');
  t.input.write('[B');
  await until(() => t.told.keys.length === 4, 'down');
  assert.equal(t.told.keys[3], 'down');
  assert.equal(t.clock.pending, 0);
  t.input.write('\u001b');
  await until(() => t.clock.pending === 1, 'the wait for a next sign');
  t.clock.advance(49);
  assert.equal(t.told.keys.length, 4);
  t.clock.advance(1);
  assert.deepEqual(t.told.keys.slice(4), ['esc']);
  t.input.write('\u001b[200~q\rx\u0003\u001b[201~y');
  await until(() => t.told.keys.length === 6, 'y');
  assert.deepEqual(t.told.keys.slice(5), ['y']);
  const bytes = Buffer.from('é');
  t.input.write(bytes.subarray(0, 1));
  t.input.write(bytes.subarray(1));
  t.input.write('\u0003');
  await until(() => t.told.keys.length === 8, 'é and ctrl-c');
  assert.deepEqual(t.told.keys.slice(6), ['é', 'ctrl-c']);
  // A lone esc that waits at the close is dropped with its timer.
  t.input.write('\u001b');
  await until(() => t.clock.pending === 1, 'the wait for a next sign');
  t.screen.close();
  cameBack(t);
  assert.equal(t.told.keys.length, 8);
});

test('keys: a paste without its end mark ends at a Ctrl-C typed alone', async () => {
  const t = setup();
  t.screen.open(t.handlers);
  t.input.write('\u001b[200~qx');
  await until(() => t.input.readableLength === 0, 'the paste read');
  t.input.write('\u0003');
  await until(() => t.told.keys.length === 1, 'ctrl-c');
  t.input.write('q');
  await until(() => t.told.keys.length === 2, 'q');
  assert.deepEqual(t.told.keys, ['ctrl-c', 'q']);
  t.screen.close();
  cameBack(t);
});

test('keys: a key that closes the screen or steps aside ends the keys of its chunk; an esc that waits is dropped then', async () => {
  const t = setup();
  t.screen.open({
    ...t.handlers,
    onKey: (key) => {
      t.told.keys.push(key);
      if (key === 'q') t.screen.close();
    },
  });
  t.input.write('aqb\u001b');
  await until(() => t.screen.state === 'closed', 'the close');
  assert.deepEqual(t.told.keys, ['a', 'q']);
  cameBack(t);

  const s = setup();
  let away = null;
  s.screen.open({
    ...s.handlers,
    onKey: (key) => {
      s.told.keys.push(key);
      if (key === 's') away = s.screen.aside(() => 'aside');
    },
  });
  s.input.write('s\u001b');
  await until(() => away !== null, 'the aside');
  assert.equal(await away, 'aside');
  assert.deepEqual(s.told.keys, ['s']);
  assert.equal(s.clock.pending, 0);
  s.screen.close();
  cameBack(s);
});

test('aside: the normal screen and input, the result at once, then Enter goes back to the full screen', async () => {
  const t = setup();
  t.screen.open(t.handlers);
  t.screen.draw(['main']);
  t.clock.advance(1);
  t.screen.draw(['main', 'waits']);
  assert.equal(t.clock.pending, 1);
  const result = await t.screen.aside(async () => {
    assert.equal(t.output.alternate, false);
    assert.equal(t.output.cursorShown, true);
    assert.equal(t.output.wrap, true);
    assert.equal(t.output.paste, false);
    assert.equal(t.input.isRaw, false);
    assert.equal(t.input.isPaused(), true);
    assert.equal(t.clock.pending, 0);
    t.output.write('working\n');
    return 7;
  });
  assert.equal(result, 7);
  assert.equal(t.screen.state, 'aside');
  assert.equal(t.output.normalText(), `working\n${GO_BACK}`);
  assert.equal(t.input.isPaused(), false);
  assert.equal(t.input.isRaw, true);
  // A draw now is kept for the way back, and the keys typed now are none.
  t.output.since();
  t.screen.draw(['changed']);
  assert.equal(t.output.since(), '');
  t.input.write('q');
  await until(() => t.input.readableLength === 0, 'q read');
  assert.equal(t.screen.state, 'aside');
  t.input.write('\r');
  await until(() => t.screen.state === 'full', 'the full screen again');
  assert.equal(t.output.alternate, true);
  assert.equal(t.output.cursorShown, false);
  assert.equal(t.output.wrap, false);
  assert.equal(t.output.paste, true);
  assert.equal(t.input.isRaw, true);
  assert.deepEqual(t.output.screenRows(), ['changed', '', '', '', '']);
  assert.deepEqual(t.told.keys, []);
  t.input.write('k');
  await until(() => t.told.keys.length === 1, 'a key again');
  assert.deepEqual(t.told.keys, ['k']);
  t.screen.close();
  cameBack(t);
  assert.deepEqual(t.output.switches, ['alternate', 'normal', 'alternate', 'normal']);
});

test('aside: an error of fn is given at once, and the screen still waits for Enter', async () => {
  const t = setup();
  t.screen.open(t.handlers);
  await assert.rejects(t.screen.aside(async () => { throw new Error('the start failed'); }), /^Error: the start failed$/);
  await assert.rejects(t.screen.aside(() => { throw new Error('at once'); }), /^Error: at once$/);
  assert.equal(t.screen.state, 'aside');
  assert.equal(count(t.output.normalText(), GO_BACK), 2);
  t.input.write('\n');
  await until(() => t.screen.state === 'full', 'the full screen again');
  assert.deepEqual(t.told.ends, []);
  t.screen.close();
  cameBack(t);
});

test('an aside inside an aside joins it and has no Enter of its own', async () => {
  const t = setup();
  t.screen.open(t.handlers);
  const inner = [];
  const outer = await t.screen.aside(async () => {
    inner.push(await t.screen.aside(async () => 'inner'));
    assert.doesNotMatch(t.output.normalText(), /Press Enter/);
    inner.push(await t.screen.aside(() => 'again'));
    return 'outer';
  });
  assert.equal(outer, 'outer');
  assert.deepEqual(inner, ['inner', 'again']);
  assert.equal(count(t.output.normalText(), GO_BACK), 1);
  assert.deepEqual(t.output.switches, ['alternate', 'normal']);
  t.input.write('\r');
  await until(() => t.screen.state === 'full', 'the full screen again');
  t.screen.close();
  cameBack(t);
});

test('an aside during the wait for Enter stops the wait, and the wait starts again after it', async () => {
  const t = setup();
  t.screen.open(t.handlers);
  await t.screen.aside(() => t.output.write('first\n'));
  assert.equal(t.input.isPaused(), false);
  assert.equal(t.output.paste, true);
  const second = await t.screen.aside(() => {
    assert.equal(t.input.isPaused(), true);
    assert.equal(t.output.paste, false);
    t.output.write('second\n');
    return 2;
  });
  assert.equal(t.output.paste, true);
  assert.equal(second, 2);
  assert.equal(t.output.normalText(), `first\n${GO_BACK}\nsecond\n${GO_BACK}`);
  assert.equal(t.screen.state, 'aside');
  t.input.write('\r');
  await until(() => t.screen.state === 'full', 'the full screen again');
  t.screen.close();
  cameBack(t);
});

test('the wait for Enter reads in raw mode: Ctrl-D and other bytes do nothing, a Ctrl-C reaches onSignal', async () => {
  const t = setup();
  t.screen.open(t.handlers);
  await t.screen.aside(() => {});
  assert.equal(t.input.isRaw, true);
  t.input.write('\u0004');
  await until(() => t.input.readableLength === 0, 'Ctrl-D read');
  t.input.write('q\u001b[A\u0004');
  await until(() => t.input.readableLength === 0, 'more bytes read');
  assert.equal(t.screen.state, 'aside');
  assert.deepEqual(t.told.ends, []);
  t.input.write('\u0003');
  await until(() => t.told.signals.length === 1, 'the Ctrl-C');
  assert.deepEqual(t.told.signals, ['SIGINT']);
  assert.equal(t.screen.state, 'aside');
  t.input.write('\n');
  await until(() => t.screen.state === 'full', 'the full screen again');
  assert.deepEqual(t.told.keys, []);
  t.screen.close();
  cameBack(t);
});

test('a Ctrl-C at the wait whose onSignal steps aside: the rest of its chunk is no Enter', async () => {
  const t = setup();
  let away = null;
  t.screen.open({
    ...t.handlers,
    onSignal: (name) => {
      t.told.signals.push(name);
      away = t.screen.aside(() => 'stopped');
    },
  });
  await t.screen.aside(() => {});
  t.input.write('\u0003\r');
  await until(() => away !== null, 'the aside');
  assert.equal(await away, 'stopped');
  assert.equal(t.screen.state, 'aside');
  assert.equal(count(t.output.normalText(), GO_BACK), 2);
  t.input.write('\r');
  await until(() => t.screen.state === 'full', 'the full screen again');
  t.screen.close();
  cameBack(t);
});

test('a paste at the wait for Enter neither ends it nor gives keys, in one chunk or in several; an Enter alone goes back', async () => {
  const t = setup();
  t.screen.open(t.handlers);
  await t.screen.aside(() => {});
  assert.equal(t.output.paste, true, 'bracketed paste on at the wait');
  // One chunk: a new line in the middle, then q and y, as a quit and its yes would be on the full screen.
  await feed(t, [pasted(t, 'abc\rq\ny')]);
  // Several chunks, cut inside the marks too, each new line in a chunk of its own place.
  await feed(t, ['\u001b[20', '0~one\r', 'q', '\ry\n', 'x\u0003y\u001b[2', '01~']);
  assert.equal(t.screen.state, 'aside');
  assert.deepEqual(t.told.signals, []);
  assert.equal(count(t.output.normalText(), GO_BACK), 1);
  t.input.write('\r');
  await until(() => t.screen.state === 'full', 'the full screen again');
  assert.deepEqual(t.told.keys, []);
  t.input.write('k');
  await until(() => t.told.keys.length === 1, 'a key again');
  assert.deepEqual(t.told.keys, ['k']);
  t.screen.close();
  cameBack(t);
});

test('a paste that starts in the chunk of the Enter at the wait is no key on the full screen, to its end mark', async () => {
  const t = setup();
  t.screen.open(t.handlers);
  await t.screen.aside(() => {});
  await feed(t, ['\r\u001b[200~q']);
  assert.equal(t.screen.state, 'full');
  await feed(t, ['\ry', 'x\u001b[201~']);
  t.input.write('k');
  await until(() => t.told.keys.length === 1, 'a key after the paste');
  assert.deepEqual(t.told.keys, ['k']);
  // A mark cut at the end of the chunk of the Enter waits for its next piece too.
  await t.screen.aside(() => {});
  await feed(t, ['\n\u001b[20', '0~q\ry\u001b[201~']);
  t.input.write('j');
  await until(() => t.told.keys.length === 2, 'a key after the second paste');
  assert.deepEqual(t.told.keys, ['k', 'j']);
  t.screen.close();
  cameBack(t);
});

test('paste mode of the wait goes off at the close when its write failed at an aside that joins the wait or at a question', async () => {
  const err = new Error('write failed');
  const t = setup();
  t.screen.open(t.handlers);
  await t.screen.aside(() => {});
  assert.equal(t.output.paste, true);
  failOnce(t, '\u001b[?2004l', err);
  assert.equal(await t.screen.aside(() => 'ran'), 'ran');
  assert.equal(t.screen.state, 'closed');
  assert.deepEqual(t.told.ends, [err]);
  cameBack(t);

  const s = setup();
  const terminal = makeTerminal({ input: s.input, output: s.output, signals: s.proc });
  terminal.lendInput(s.screen.reader);
  s.screen.open(s.handlers);
  await s.screen.aside(() => {});
  failOnce(s, '\u001b[?2004l', err);
  const answer = terminal.exclusive(() => terminal.ask('Name: '));
  await until(() => s.output.normalText().includes('Name:'), 'the question');
  assert.equal(s.screen.state, 'closed');
  assert.deepEqual(s.told.ends, [err]);
  assert.equal(s.output.paste, false, 'paste mode off while the question asks');
  s.input.write(pasted(s, 'shop'));
  s.input.write('\r');
  assert.deepEqual(await answer, { value: 'shop' });
  cameBack(s);
});

test('a lone esc at the end of the chunk of the Enter at the wait is dropped: the next key counts', async () => {
  const t = setup();
  t.screen.open(t.handlers);
  await t.screen.aside(() => {});
  await feed(t, ['\r\u001b']);
  assert.equal(t.screen.state, 'full');
  assert.equal(t.clock.pending, 0);
  t.input.write('q');
  await until(() => t.told.keys.length === 1, 'q');
  assert.deepEqual(t.told.keys, ['q']);
  // Inside a paste the esc is kept: it may be the start of the end mark.
  await t.screen.aside(() => {});
  await feed(t, ['\r\u001b[200~q\u001b', '[201~']);
  t.input.write('k');
  await until(() => t.told.keys.length === 2, 'k after the paste');
  assert.deepEqual(t.told.keys, ['q', 'k']);
  t.screen.close();
  cameBack(t);
});

test('a question during the wait reads a paste as today: paste mode off while it asks, no marks in its answer', async () => {
  const t = setup();
  const terminal = makeTerminal({ input: t.input, output: t.output, signals: t.proc });
  terminal.lendInput(t.screen.reader);
  t.screen.open(t.handlers);
  await t.screen.aside(() => {});
  assert.equal(t.output.paste, true);
  // A paste that was cut off at the wait: the question takes the input, and the wait reads anew after it.
  await feed(t, ['\u001b[200~half']);
  const answer = terminal.exclusive(() => terminal.ask('Name: '));
  await until(() => t.output.normalText().includes('Name:'), 'the question');
  assert.equal(t.output.paste, false, 'paste mode off while the question asks');
  t.input.write(pasted(t, 'shop'));
  t.input.write('\r');
  assert.deepEqual(await answer, { value: 'shop' });
  assert.equal(t.screen.state, 'aside');
  assert.equal(t.output.paste, true, 'paste mode on again at the wait');
  t.input.write('\r');
  await until(() => t.screen.state === 'full', 'the full screen again');
  assert.deepEqual(t.told.keys, []);
  t.screen.close();
  cameBack(t);
});

test('raw mode that cannot come back after a question at the wait ends the screen', async () => {
  const t = setup();
  const terminal = makeTerminal({ input: t.input, output: t.output, signals: t.proc });
  terminal.lendInput(t.screen.reader);
  t.screen.open(t.handlers);
  await t.screen.aside(() => {});
  const answer = terminal.exclusive(() => terminal.ask('Name: '));
  await until(() => t.output.normalText().includes('Name:'), 'the question');
  const err = new Error('no terminal');
  t.input.rawFail = err;
  t.input.rawFailWhen = true;
  t.input.write('abc\r');
  assert.deepEqual(await answer, { value: 'abc' });
  assert.deepEqual(t.told.ends, [err]);
  delete t.input.rawFail;
  cameBack(t);
});

test('a question that comes during the wait for Enter takes the input first, and the wait goes on after it', async () => {
  const t = setup();
  const terminal = makeTerminal({ input: t.input, output: t.output, signals: t.proc });
  terminal.lendInput(t.screen.reader);
  t.screen.open(t.handlers);
  await t.screen.aside(() => {});
  const answer = terminal.exclusive(() => terminal.ask('Name: '));
  await until(() => t.output.normalText().includes('Name:'), 'the question');
  t.input.write('abc\r');
  assert.deepEqual(await answer, { value: 'abc' });
  assert.equal(t.screen.state, 'aside');
  assert.equal(t.input.isPaused(), false);
  assert.equal(t.input.isRaw, true);
  // A second question in one block, and an aside that joins while the block holds the input.
  const block = terminal.exclusive(async () => {
    const first = await terminal.ask('One: ');
    await t.screen.aside(() => {});
    return [first, await terminal.ask('Two: ')];
  }, { hidden: true });
  await until(() => t.output.normalText().includes('One:'), 'the first question');
  t.input.write('1\r');
  await until(() => t.output.normalText().includes('Two:'), 'the second question');
  t.input.write('2\r');
  assert.deepEqual(await block, [{ value: '1' }, { value: '2' }]);
  assert.equal(t.screen.state, 'aside');
  t.input.write('\r');
  await until(() => t.screen.state === 'full', 'the full screen again');
  t.screen.close();
  cameBack(t);
});

test('a question while the screen stands aside and no wait is on: the input is left to it', async () => {
  const t = setup();
  const terminal = makeTerminal({ input: t.input, output: t.output, signals: t.proc });
  terminal.lendInput(t.screen.reader);
  t.screen.open(t.handlers);
  const result = await t.screen.aside(async () => {
    const answer = terminal.exclusive(() => terminal.ask('Name: '));
    await until(() => t.output.normalText().includes('Name:'), 'the question');
    t.input.write('abc\r');
    return answer;
  });
  assert.deepEqual(result, { value: 'abc' });
  t.input.write('\r');
  await until(() => t.screen.state === 'full', 'the full screen again');
  t.screen.close();
  cameBack(t);
});

test('aside before open and after close only runs fn', async () => {
  const t = setup();
  assert.equal(await t.screen.aside(() => 'before'), 'before');
  t.screen.open(t.handlers);
  t.screen.close();
  t.output.since();
  assert.equal(await t.screen.aside(async () => 'after'), 'after');
  assert.equal(t.output.since(), '');
  cameBack(t);
});

test('close during an aside ends the wait; an aside that still runs ends without a wait', async () => {
  const t = setup();
  t.screen.open(t.handlers);
  await t.screen.aside(() => {});
  t.screen.close();
  cameBack(t);
  assert.equal(t.input.isPaused(), true);

  const s = setup();
  s.screen.open(s.handlers);
  const done = await s.screen.aside(() => {
    s.screen.close();
    return 'done';
  });
  assert.equal(done, 'done');
  assert.doesNotMatch(s.output.normalText(), /Press Enter/);
  cameBack(s);
});

test('close while a question holds raw mode aside leaves raw mode to the question', async () => {
  const t = setup();
  t.screen.open(t.handlers);
  await t.screen.aside(() => {
    t.input.setRawMode(true);
    t.screen.close();
    assert.equal(t.input.isRaw, true);
    t.input.setRawMode(false);
  });
  cameBack(t);
});

test('each signal: SIGINT is told and the screen stays; SIGTERM and SIGHUP close it first', async () => {
  for (const name of ['SIGTERM', 'SIGHUP']) {
    const t = setup();
    t.screen.open(t.handlers);
    t.proc.emit('SIGINT');
    assert.deepEqual(t.told.signals, ['SIGINT']);
    assert.equal(t.screen.state, 'full');
    await t.screen.aside(() => t.proc.emit('SIGINT'));
    assert.deepEqual(t.told.signals, ['SIGINT', 'SIGINT']);
    assert.equal(t.screen.state, 'aside');
    t.input.write('\r');
    await until(() => t.screen.state === 'full', 'the full screen again');
    t.proc.emit(name);
    assert.equal(t.screen.state, 'closed');
    assert.deepEqual(t.told.ends, [name]);
    cameBack(t);
    t.proc.emit('SIGINT');
    assert.deepEqual(t.told.signals, ['SIGINT', 'SIGINT']);
  }
  const aside = setup();
  aside.screen.open(aside.handlers);
  await aside.screen.aside(() => {});
  aside.proc.emit('SIGTERM');
  assert.deepEqual(aside.told.ends, ['SIGTERM']);
  cameBack(aside);
  assert.equal(aside.input.isPaused(), true);
});

// What a shell may do to the terminal while the screen's process is stopped: write its prompt over the screen, show the
// cursor, turn wrapping on and bracketed paste off, and leave raw mode. The calls of raw mode before SIGCONT are
// forgotten.
function shellWasHere(t) {
  t.output.write('\u001b[1;1H$ fg\u001b[?25h\u001b[?7h\u001b[?2004l');
  t.input.setRawMode(false);
  t.input.rawCalls.length = 0;
}

test('SIGCONT on the full screen: raw mode and the codes again, but not the alternate screen, and every row painted', async () => {
  const t = setup();
  t.screen.open(t.handlers);
  t.screen.draw(['main', 'rows']);
  shellWasHere(t);
  assert.deepEqual(t.output.screenRows(), ['$ fg', 'rows', '', '', '']);
  t.proc.emit('SIGCONT');
  // Raw mode off and on: the terminal of node does nothing for the mode it set last.
  assert.deepEqual(t.input.rawCalls, [false, true]);
  assert.equal(t.input.isRaw, true);
  assert.equal(t.output.cursorShown, false);
  assert.equal(t.output.wrap, false);
  assert.equal(t.output.paste, true);
  assert.deepEqual(t.output.switches, ['alternate']);
  assert.deepEqual(t.output.screenRows(), ['main', 'rows', '', '', '']);
  assert.equal(t.screen.painted, 1);
  t.input.write('k');
  await until(() => t.told.keys.length === 1, 'a key');
  // At the wait for Enter: its raw mode and bracketed paste again, and it still waits.
  await t.screen.aside(() => {});
  shellWasHere(t);
  t.proc.emit('SIGCONT');
  assert.deepEqual(t.input.rawCalls, [false, true]);
  assert.equal(t.output.paste, true);
  assert.equal(t.screen.state, 'aside');
  t.input.write('\r');
  await until(() => t.screen.state === 'full', 'the full screen again');
  // Aside while fn runs, and while a question holds the input: nothing changes.
  await t.screen.aside(() => {
    t.input.rawCalls.length = 0;
    t.proc.emit('SIGCONT');
    t.screen.reader.stop();
    t.proc.emit('SIGCONT');
    t.screen.reader.again();
    assert.deepEqual(t.input.rawCalls, []);
  });
  t.input.write('\r');
  await until(() => t.screen.state === 'full', 'the full screen once more');
  t.screen.close();
  cameBack(t);
  t.input.rawCalls.length = 0;
  t.proc.emit('SIGCONT');
  assert.deepEqual(t.input.rawCalls, []);
});

test('SIGCONT: raw mode that cannot come back ends the screen', () => {
  const t = setup();
  t.screen.open(t.handlers);
  const err = new Error('raw mode failed');
  t.input.rawFail = err;
  t.input.rawFailWhen = true;
  t.proc.emit('SIGCONT');
  assert.equal(t.screen.state, 'closed');
  assert.deepEqual(t.told.ends, [err]);
  t.input.rawFail = undefined;
  cameBack(t);
});

test('the end of input and an error of either stream close the screen and are told', async () => {
  const t = setup();
  t.screen.open(t.handlers);
  t.input.end();
  await until(() => t.screen.state === 'closed', 'the close');
  assert.deepEqual(t.told.ends, ['input ended']);
  cameBack(t);
  for (const stream of ['input', 'output']) {
    const s = setup();
    s.screen.open(s.handlers);
    const err = new Error(`${stream} broke`);
    s[stream].emit('error', err);
    assert.deepEqual(s.told.ends, [err]);
    cameBack(s);
  }
});

test('the exit of the process and an error that nothing caught bring the terminal back', async () => {
  for (const name of ['exit', 'uncaughtExceptionMonitor']) {
    const t = setup();
    t.screen.open(t.handlers);
    t.proc.emit(name, new Error('crash'));
    assert.equal(t.screen.state, 'closed');
    assert.deepEqual(t.told.ends, []);
    cameBack(t);
    const s = setup();
    s.screen.open(s.handlers);
    await s.screen.aside(() => {
      // A question has raw mode on when the process ends: it goes off too.
      s.input.setRawMode(true);
      s.proc.emit(name, new Error('crash'));
    });
    cameBack(s);
  }
});

test('an error in open: the terminal comes back and the error is thrown', () => {
  const t = setup();
  t.input.rawFail = new Error('no raw mode');
  assert.throws(() => t.screen.open(t.handlers), /^Error: no raw mode$/);
  assert.equal(t.screen.state, 'closed');
  delete t.input.rawFail;
  cameBack(t);
  assert.deepEqual(t.output.switches, ['alternate', 'normal']);
  const s = setup();
  s.output.failNext(new Error('output gone'));
  assert.throws(() => s.screen.open(s.handlers), /^Error: output gone$/);
  cameBack(s);
  assert.deepEqual(s.input.rawCalls, []);
});

test('an error in draw: the terminal comes back and the error is told, also from a draw that waited', () => {
  const t = setup();
  t.screen.open(t.handlers);
  const err = new Error('write failed');
  t.output.failNext(err);
  t.screen.draw(['a']);
  assert.equal(t.screen.state, 'closed');
  assert.deepEqual(t.told.ends, [err]);
  cameBack(t);
  const s = setup();
  s.screen.open(s.handlers);
  s.screen.draw(['a']);
  s.screen.draw(['b']);
  s.output.failNext(err);
  s.clock.advance(DRAW_PACE_MS);
  assert.deepEqual(s.told.ends, [err]);
  cameBack(s);
});

test('an error when the screen steps aside: told, and fn still runs on the normal screen', async () => {
  const t = setup();
  t.screen.open(t.handlers);
  const err = new Error('write failed');
  t.output.failNext(err);
  assert.equal(await t.screen.aside(() => 'ran'), 'ran');
  assert.deepEqual(t.told.ends, [err]);
  cameBack(t);
});

test('an error in the wait for Enter or on the way back: told, and the terminal comes back', async () => {
  const t = setup();
  t.screen.open(t.handlers);
  const err = new Error('write failed');
  assert.equal(await t.screen.aside(() => {
    t.output.failNext(err);
    return 'given';
  }), 'given');
  assert.deepEqual(t.told.ends, [err]);
  cameBack(t);
  const s = setup();
  s.screen.open(s.handlers);
  await s.screen.aside(() => {});
  s.output.failNext(err);
  s.input.write('\r');
  await until(() => s.screen.state === 'closed', 'the close');
  assert.deepEqual(s.told.ends, [err]);
  cameBack(s);
});

test('an error in close: close does not throw, and raw mode, the input and the listeners come back', () => {
  const t = setup();
  t.screen.open(t.handlers);
  t.output.failNext(new Error('output gone'));
  t.input.rawFail = new Error('no terminal');
  const { pause } = t.input;
  t.input.pause = () => { throw new Error('no terminal'); };
  t.screen.close();
  assert.equal(t.screen.state, 'closed');
  assert.deepEqual(listeners(t.input, t.output, t.proc), t.before);
  assert.equal(t.clock.pending, 0);
  delete t.input.rawFail;
  t.input.pause = pause;
  assert.deepEqual(t.told.ends, []);
});

test('an error of a callback of the caller closes the screen and is told', async () => {
  const err = new Error('a bug of the caller');
  const thrower = () => { throw err; };
  for (const name of ['onKey', 'onResize', 'onSignal']) {
    const t = setup();
    t.screen.open({ ...t.handlers, [name]: thrower });
    if (name === 'onKey') t.input.write('j');
    if (name === 'onResize') t.output.resize(30, 6);
    if (name === 'onSignal') t.proc.emit('SIGINT');
    await until(() => t.screen.state === 'closed', 'the close');
    assert.deepEqual(t.told.ends, [err]);
    cameBack(t);
  }
  // A callback that closes the screen and then throws: its error is told all the same.
  const s = setup();
  s.screen.open({
    ...s.handlers,
    onKey: () => {
      s.screen.close();
      throw err;
    },
  });
  s.input.write('q');
  await until(() => s.told.ends.length === 1, 'the error told');
  assert.deepEqual(s.told.ends, [err]);
  cameBack(s);
});

test('a screen without callbacks, and with the clock of the machine', async () => {
  const output = makeGrid({ columns: 10, rows: 2 });
  const input = fakeInput();
  const proc = fakeProcess();
  const before = listeners(input, output, proc);
  const screen = makeScreen({ input, output, process: proc });
  screen.open();
  input.write('j');
  await until(() => input.readableLength === 0, 'the key read');
  // No await from here on: the draw that waits is still waiting at the close.
  screen.draw(['x']);
  screen.draw(['y']);
  output.resize(12, 3);
  proc.emit('SIGINT');
  proc.emit('SIGTERM');
  assert.equal(screen.state, 'closed');
  assert.equal(output.alternate, false);
  assert.equal(input.isRaw, false);
  assert.deepEqual(listeners(input, output, proc), before);
});
