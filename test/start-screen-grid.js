import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { PassThrough } from 'node:stream';

// Stand-ins of a terminal for the tests of src/interactive: a small model that plays the codes written to it onto a
// grid of cells, an input in the way of the fake terminals of test/select.test.js, a process, a clock, a count of
// listeners, and the check that the terminal came back.

const ESC = '\u001b';
const VARIATION = 0xfe0f;

// The cells that one sign takes on this model, by a table of its own, not the one of src/log/log-format.js: combining
// marks none, the wide signs of CJK, Hangul, full-width forms and two blocks of emoji two, any other sign one.
const WIDE = [
  [0x1100, 0x115f], [0x2e80, 0xa4cf], [0xac00, 0xd7a3], [0xf900, 0xfaff], [0xfe30, 0xfe4f], [0xff00, 0xff60],
  [0xffe0, 0xffe6], [0x1f300, 0x1f64f], [0x1f900, 0x1f9ff], [0x20000, 0x3fffd],
];
function cellsOf(code) {
  if (code >= 0x300 && code <= 0x36f) return 0;
  return WIDE.some(([low, high]) => code >= low && code <= high) ? 2 : 1;
}

const blankRow = (columns) => Array(columns).fill(' ');
const textOf = (row) => row.join('').trimEnd();

// The output: write plays the codes onto the cells of the normal or the alternate screen. unsure is the number of
// cells that a sign followed by the variation selector U+FE0F takes, 1 or 2, as terminals differ there. Anything it does
// not know is kept in unknown, and every sign that does not fit in its row is kept in overflows, with the screen it
// was written on: a long line of a start or of doctor wraps on the normal screen, as on any terminal.
export function makeGrid({ columns = 80, rows = 24, unsure = 1 } = {}) {
  const grid = new EventEmitter();
  Object.assign(grid, {
    isTTY: true,
    columns,
    rows,
    alternate: false,
    cursorShown: true,
    wrap: true,
    paste: false,
    switches: [],
    overflows: [],
    unknown: [],
    text: '',
  });
  const blank = () => Array.from({ length: grid.rows }, () => blankRow(grid.columns));
  const screens = { normal: blank(), alternate: blank() };
  const scrolled = [];
  let cursor = { row: 0, col: 0 };
  let saved = { row: 0, col: 0 };
  let lastWidth = 0;
  let last = null;
  let mark = 0;

  const cells = () => (grid.alternate ? screens.alternate : screens.normal);
  const clamp = (value, size) => Math.min(Math.max(value, 0), size - 1);

  function lineFeed() {
    cursor.col = 0;
    if (cursor.row < grid.rows - 1) {
      cursor.row += 1;
      return;
    }
    const screen = cells();
    const top = screen.shift();
    if (!grid.alternate) scrolled.push(textOf(top));
    screen.push(blankRow(grid.columns));
  }

  // A sign of no width, a combining mark or the variation selector, joins the cell of the sign before it.
  function join(sign) {
    if (last !== null) cells()[last.row][last.col] += sign;
  }

  function put(sign, width) {
    if (width === 0) {
      join(sign);
      return;
    }
    if (cursor.col + width > grid.columns) {
      grid.overflows.push({
        row: cursor.row, col: cursor.col, sign, screen: grid.alternate ? 'alternate' : 'normal',
      });
      if (grid.wrap) lineFeed();
      else cursor.col = Math.max(grid.columns - width, 0);
    }
    const row = cells()[cursor.row];
    row[cursor.col] = sign;
    if (width === 2) row[cursor.col + 1] = '';
    last = { row: cursor.row, col: cursor.col };
    cursor.col += width;
    lastWidth = width;
  }

  // The variation selector: with unsure 2, a sign of one cell before it takes two.
  function widen() {
    join(String.fromCodePoint(VARIATION));
    if (unsure !== 2 || lastWidth !== 1) return;
    if (cursor.col + 1 > grid.columns) {
      grid.overflows.push({
        row: cursor.row, col: cursor.col, sign: 'U+FE0F', screen: grid.alternate ? 'alternate' : 'normal',
      });
      return;
    }
    cells()[cursor.row][cursor.col] = '';
    cursor.col += 1;
    lastWidth = 2;
  }

  function mode(number, on) {
    if (number === '1049') {
      if (on) {
        saved = { ...cursor };
        screens.alternate = blank();
      } else {
        cursor = { ...saved };
      }
      grid.alternate = on;
      grid.switches.push(on ? 'alternate' : 'normal');
    } else if (number === '25') grid.cursorShown = on;
    else if (number === '7') grid.wrap = on;
    else if (number === '2004') grid.paste = on;
    else return false;
    return true;
  }

  function csi(params, final) {
    const known = () => {
      if (params.startsWith('?') && (final === 'h' || final === 'l')) return mode(params.slice(1), final === 'h');
      if (final === 'm') return /^[0-9;]*$/.test(params);
      if (final === 'H' && /^(\d+;\d+)?$/.test(params)) {
        const [row, col] = params === '' ? [1, 1] : params.split(';').map(Number);
        cursor = { row: clamp(row - 1, grid.rows), col: clamp(col - 1, grid.columns) };
        return true;
      }
      if (final === 'K' && (params === '' || params === '0')) {
        const row = cells()[cursor.row];
        for (let col = cursor.col; col < grid.columns; col += 1) row[col] = ' ';
        return true;
      }
      if (final === 'J' && params === '2') {
        if (grid.alternate) screens.alternate = blank();
        else screens.normal = blank();
        return true;
      }
      // The picker of start (src/inventory/select.js) draws itself again: the cursor up N rows, then the screen cleared from the
      // cursor to its end.
      if (final === 'A' && /^\d*$/.test(params)) {
        cursor = { row: clamp(cursor.row - Number(params || 1), grid.rows), col: cursor.col };
        return true;
      }
      if (final === 'J' && (params === '' || params === '0')) {
        const screen = cells();
        for (let col = cursor.col; col < grid.columns; col += 1) screen[cursor.row][col] = ' ';
        for (let row = cursor.row + 1; row < grid.rows; row += 1) screen[row] = blankRow(grid.columns);
        return true;
      }
      return false;
    };
    if (!known()) grid.unknown.push(`ESC[${params}${final}`);
  }

  function play(text) {
    let at = 0;
    while (at < text.length) {
      const code = text.codePointAt(at);
      const sign = String.fromCodePoint(code);
      at += sign.length;
      if (sign === ESC) {
        if (text[at] !== '[') {
          grid.unknown.push(`ESC${text[at] ?? ''}`);
          at += 1;
          continue;
        }
        let end = at + 1;
        while (end < text.length && text[end] >= ' ' && text[end] <= '?') end += 1;
        csi(text.slice(at + 1, end), text[end] ?? '');
        at = end + 1;
      } else if (sign === '\r') cursor.col = 0;
      else if (sign === '\n') lineFeed();
      else if (code < 0x20 || (code >= 0x7f && code <= 0x9f)) grid.unknown.push(`U+${code.toString(16)}`);
      else if (code === VARIATION) widen();
      else put(sign, cellsOf(code));
    }
  }

  // The next count writes throw err, as those to a terminal that is gone.
  let failures = { count: 0, err: null };
  grid.failNext = (err, count = 1) => {
    failures = { count, err };
  };
  grid.write = (chunk) => {
    if (failures.count > 0) {
      failures.count -= 1;
      throw failures.err;
    }
    const text = String(chunk);
    grid.text += text;
    play(text);
    return true;
  };
  // The rows of the screen that shows now, or of the one named, each without the spaces at its end.
  grid.screenRows = (which = grid.alternate ? 'alternate' : 'normal') => screens[which].map(textOf);
  // All that the normal screen got: the rows that scrolled off its top, then its rows, without empty rows at the end.
  grid.normalText = () => [...scrolled, ...screens.normal.map(textOf)].join('\n').trimEnd();
  // The text written since the last call.
  grid.since = () => {
    const text = grid.text.slice(mark);
    mark = grid.text.length;
    return text;
  };
  grid.resize = (newColumns, newRows) => {
    for (const name of ['normal', 'alternate']) {
      const old = screens[name];
      screens[name] = Array.from({ length: newRows }, (_, row) => {
        const kept = (old[row] ?? []).slice(0, newColumns);
        return [...kept, ...blankRow(newColumns - kept.length)];
      });
    }
    grid.columns = newColumns;
    grid.rows = newRows;
    cursor = { row: clamp(cursor.row, newRows), col: Math.min(cursor.col, newColumns) };
    grid.emit('resize');
  };
  return grid;
}

// An input like the fake terminal of test/select.test.js, that also tells whether raw mode is on.
export function fakeInput() {
  const input = new PassThrough();
  input.isTTY = true;
  input.isRaw = false;
  input.rawCalls = [];
  input.setRawMode = (on) => {
    // rawFail is thrown by every call, or with rawFailWhen only by the calls with that value.
    if (input.rawFail !== undefined && (input.rawFailWhen === undefined || input.rawFailWhen === on)) throw input.rawFail;
    input.isRaw = on;
    input.rawCalls.push(on);
    return input;
  };
  return input;
}

// A process: its signals, its exit and its errors are events that a test emits.
export function fakeProcess() {
  return new EventEmitter();
}

// A clock whose time moves only when a test moves it.
export function fakeClock() {
  let now = 0;
  let next = 1;
  const timers = new Map();
  return {
    now: () => now,
    setTimeout(fn, ms) {
      const id = next;
      next += 1;
      timers.set(id, { at: now + ms, fn });
      return id;
    },
    clearTimeout(id) {
      timers.delete(id);
    },
    get pending() {
      return timers.size;
    },
    // Moves the time on by ms and runs every timer that is due, in the order of their time.
    advance(ms) {
      const until = now + ms;
      for (;;) {
        const due = [...timers.entries()].filter(([, timer]) => timer.at <= until).sort((a, b) => a[1].at - b[1].at)[0];
        if (due === undefined) break;
        timers.delete(due[0]);
        now = due[1].at;
        due[1].fn();
      }
      now = until;
    },
  };
}

// The number of listeners of each event of each emitter, to compare before and after.
export function listeners(...emitters) {
  return emitters.map((emitter) => Object.fromEntries(
    emitter.eventNames().map((name) => [String(name), emitter.listenerCount(name)]).filter(([, count]) => count > 0),
  ));
}

// Waits for a condition, with a deadline: a turn of the event loop between two checks.
export async function until(predicate, what, ms = 5000) {
  const deadline = Date.now() + ms;
  while (!predicate()) {
    if (Date.now() > deadline) throw new Error(`timed out waiting for ${what}`);
    await new Promise((resolve) => { setImmediate(resolve); });
  }
}

// The terminal came back: the normal screen, the cursor, the wrapping, no paste mode, the normal input, which no longer
// flows (a flowing input keeps the process alive); no listener and no timer of the screen is left, and nothing was
// written that the model does not know or that went past the edge of a row. t holds output, input, proc, clock and
// before, the listeners before the screen was made.
export function cameBack(t) {
  assert.equal(t.output.alternate, false, 'the normal screen');
  assert.equal(t.output.cursorShown, true, 'the cursor');
  assert.equal(t.output.wrap, true, 'the wrapping');
  assert.equal(t.output.paste, false, 'paste mode off');
  assert.equal(t.input.isRaw, false, 'the normal input');
  assert.notEqual(t.input.readableFlowing, true, 'the input does not flow');
  assert.deepEqual(listeners(t.input, t.output, t.proc), t.before, 'no listener left');
  assert.equal(t.clock.pending, 0, 'no timer left');
  assert.deepEqual(t.output.unknown, [], 'only known codes');
  assert.deepEqual(t.output.overflows.filter((o) => o.screen === 'alternate'), [], 'nothing past the edge of a row of the full screen');
}
