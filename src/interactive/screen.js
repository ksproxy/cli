import { StringDecoder } from 'node:string_decoder';
import { sanitizeForTerminal } from '../audit.js';
import { placesOf } from '../log-format.js';
import {
  readKeys, flushKeys, KEYS_START, ESC_WAIT_MS,
} from './keys.js';

const CSI = '\u001b[';
// The full screen: the alternate screen, the cursor hidden, automatic wrapping off, bracketed paste on.
const ENTER_FULL = `${CSI}?1049h${CSI}?25l${CSI}?7l${CSI}?2004h`;
// The normal screen again: colours reset, bracketed paste off, wrapping on, the cursor shown, the normal screen. It is
// written only after ENTER_FULL: the normal screen puts the cursor back where it was at ENTER_FULL.
const LEAVE_FULL = `${CSI}0m${CSI}?2004l${CSI}?7h${CSI}?25h${CSI}?1049l`;
// A colour code, the one code that a row may hold. The parentheses keep it in the parts of split.
const COLOUR = /(\u001b\[[0-9;]*m)/;
// The variation selector that asks for the emoji form of the sign before it, in two cells on some terminals.
const EMOJI_FORM = '\ufe0f';
const SIGNALS = ['SIGINT', 'SIGTERM', 'SIGHUP'];

export const GO_BACK = 'Press Enter to go back';
// A draw writes at most once in this time: at most ten times a second.
export const DRAW_PACE_MS = 100;

const realClock = {
  now: () => Date.now(),
  setTimeout: (fn, ms) => setTimeout(fn, ms),
  clearTimeout: (timer) => clearTimeout(timer),
};

const noop = () => {};
const sizeOr = (value, fallback) => (Number.isInteger(value) && value > 0 ? value : fallback);

// One row as it is written: at most columns places, each sign counted by placesOf of src/log-format.js, and cut
// before the first sign that does not fit whole. Colour codes are kept and take no place; every other sign that a
// terminal does not show as it is, the escape of any other code too, is written out by sanitizeForTerminal, so no text
// can move the cursor or write over the next row. A sign of unsure width, such as one with the variation selector
// U+FE0F, is counted with that selector as one more place, never fewer than a terminal gives it.
function fitRow(line, columns) {
  const parts = String(line).split(COLOUR);
  let row = '';
  let places = 0;
  for (let i = 0; i < parts.length; i += 1) {
    if (i % 2 === 1) {
      row += parts[i];
      continue;
    }
    for (const sign of sanitizeForTerminal(parts[i])) {
      places += sign === EMOJI_FORM ? 1 : placesOf(sign);
      if (places > columns) return row;
      row += sign;
    }
  }
  return row;
}

// The full screen of the interactive mode on one terminal: input and output are its streams, process the process
// whose signals, exit and crash it listens to, clock the time and timers (the machine's by default; a test gives its
// own). See the section of this file in docs/LOGIC.md for what each method does.
export function makeScreen({
  input, output, process: proc, clock = realClock,
}) {
  // new, full, aside or closed.
  let state = 'new';
  let handlers = {};
  let latest = [];
  let drawn = [];
  let lastPaint = -Infinity;
  let drawTimer = null;
  let escTimer = null;
  let keys = KEYS_START;
  let decoder = new StringDecoder('utf8');
  // The asides whose fn runs, the wait for Enter, and a question of the terminal that holds the input.
  let running = 0;
  let waiting = false;
  let lent = false;
  // What this screen did to the terminal and did not take back yet.
  let fullOn = false;
  let rawOn = false;
  let reading = false;

  const size = () => ({ columns: sizeOr(output.columns, 80), rows: sizeOr(output.rows, 24) });
  // A callback of the caller: a throw of it ends the screen.
  const call = (name, ...args) => {
    try {
      handlers[name](...args);
    } catch (err) {
      end(err);
    }
  };
  // A step of the screen itself: a throw of it, such as a write to a terminal that is gone, ends the screen.
  const safely = (step) => {
    try {
      step();
    } catch (err) {
      end(err);
    }
  };

  function clearTimers() {
    if (drawTimer !== null) clock.clearTimeout(drawTimer);
    if (escTimer !== null) clock.clearTimeout(escTimer);
    drawTimer = null;
    escTimer = null;
  }

  function paint() {
    lastPaint = clock.now();
    const { columns, rows } = size();
    let out = '';
    for (let row = 0; row < rows; row += 1) {
      const text = fitRow(latest[row] ?? '', columns);
      if (drawn[row] === text) continue;
      drawn[row] = text;
      // Placed by its number, cleared to its end before its text, so that a text up to the last place is never cut.
      out += `${CSI}${row + 1};1H${CSI}0m${CSI}K${text}`;
    }
    if (out !== '') output.write(`${out}${CSI}0m`);
  }

  function paced() {
    drawTimer = null;
    safely(paint);
  }

  function draw(lines) {
    latest = lines;
    if (state !== 'full' || drawTimer !== null) return;
    const wait = lastPaint + DRAW_PACE_MS - clock.now();
    if (wait > 0) drawTimer = clock.setTimeout(paced, wait);
    else safely(paint);
  }

  function give(list) {
    for (const key of list) {
      if (state !== 'full') return;
      call('onKey', key);
    }
  }

  function flushEsc() {
    escTimer = null;
    const read = flushKeys(keys);
    keys = read.state;
    give(read.keys);
  }

  function readChunk(chunk) {
    if (escTimer !== null) clock.clearTimeout(escTimer);
    escTimer = null;
    const read = readKeys(decoder.write(chunk), keys);
    keys = read.state;
    give(read.keys);
    if (state === 'full' && keys.pending !== '') escTimer = clock.setTimeout(flushEsc, ESC_WAIT_MS);
  }

  function stepAside() {
    state = 'aside';
    clearTimers();
    keys = KEYS_START;
    output.write(LEAVE_FULL);
    fullOn = false;
    input.setRawMode(false);
    rawOn = false;
    input.pause();
    reading = false;
  }

  function startWait() {
    waiting = true;
    output.write(`${GO_BACK}\n`);
    if (lent) return;
    reading = true;
    input.resume();
  }

  function stopWait() {
    waiting = false;
    if (lent) return;
    reading = false;
    input.pause();
  }

  function back() {
    waiting = false;
    state = 'full';
    keys = KEYS_START;
    decoder = new StringDecoder('utf8');
    drawn = [];
    fullOn = true;
    output.write(ENTER_FULL);
    rawOn = true;
    input.setRawMode(true);
    paint();
  }

  const onData = (chunk) => {
    if (lent) return;
    if (state === 'full') readChunk(chunk);
    else if (waiting && /[\r\n]/.test(String(chunk))) safely(back);
  };
  const onInputEnd = () => end('input ended');
  const onStreamError = (err) => end(err);
  const onResize = () => {
    drawn = [];
    call('onResize', size());
    draw(latest);
  };
  const onSignals = SIGNALS.map((name) => [name, () => {
    if (name === 'SIGINT') call('onSignal', name);
    else end(name);
  }]);
  const onExit = () => close({ final: true });
  const listening = [
    [input, 'data', onData], [input, 'end', onInputEnd], [input, 'error', onStreamError],
    [output, 'resize', onResize], [output, 'error', onStreamError],
    ...onSignals.map(([name, fn]) => [proc, name, fn]),
    [proc, 'exit', onExit], [proc, 'uncaughtExceptionMonitor', onExit],
  ];

  // Everything comes back, each step in its own try, and only what this screen did: from the full screen its codes,
  // raw mode and the reading of the input. Aside, a question may hold raw mode and the input: they stay its own. final,
  // at the exit of the process or a crash, also turns raw mode off and pauses the input then.
  function close({ final = false } = {}) {
    if (state === 'closed') return;
    state = 'closed';
    waiting = false;
    clearTimers();
    for (const [emitter, name, fn] of listening) emitter.off(name, fn);
    if (fullOn) {
      fullOn = false;
      try { output.write(LEAVE_FULL); } catch { /* the terminal is gone */ }
    }
    if (rawOn || final) {
      rawOn = false;
      try { input.setRawMode(false); } catch { /* the terminal is gone */ }
    }
    if (reading || final) {
      reading = false;
      try { input.pause(); } catch { /* the terminal is gone */ }
    }
  }

  // The screen ends on its own: it closes first, then the caller is told why. Also when it was closed already, by a
  // callback that closed it and then threw: no error is lost.
  function end(reason) {
    close();
    handlers.onEnd(reason);
  }

  function open(given = {}) {
    if (state !== 'new') throw new Error('the screen was opened before');
    handlers = {
      onKey: noop, onResize: noop, onSignal: noop, onEnd: noop, ...given,
    };
    state = 'full';
    for (const [emitter, name, fn] of listening) emitter.on(name, fn);
    try {
      fullOn = true;
      output.write(ENTER_FULL);
      rawOn = true;
      input.setRawMode(true);
      reading = true;
      input.resume();
    } catch (err) {
      close();
      throw err;
    }
  }

  async function aside(fn) {
    if (state === 'full') safely(stepAside);
    else if (waiting) safely(stopWait);
    if (state !== 'aside') return fn();
    running += 1;
    try {
      return await fn();
    } finally {
      running -= 1;
      if (running === 0 && state === 'aside') safely(startWait);
    }
  }

  // The holder of the input for lendInput of src/terminal.js: a question takes the input from the wait for Enter, and
  // gives it back, which the question paused.
  const reader = {
    stop() {
      lent = true;
    },
    again() {
      lent = false;
      if (!waiting) return;
      reading = true;
      input.resume();
    },
  };

  return {
    open,
    draw,
    aside,
    close: () => close(),
    reader,
    get state() {
      return state;
    },
    get size() {
      return size();
    },
  };
}
