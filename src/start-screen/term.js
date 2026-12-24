import { StringDecoder } from 'node:string_decoder';
import { sanitizeForTerminal } from '../audit.js';
import { signPlaces } from './places.js';
import {
  readKeys, flushKeys, KEYS_START, ESC_WAIT_MS,
} from './keys.js';

const ESC = '\u001b';
const CSI = `${ESC}[`;
// The modes of the full screen: the cursor hidden, automatic wrapping off, bracketed paste on.
const FULL_MODES = `${CSI}?25l${CSI}?7l${CSI}?2004h`;
const ENTER_FULL = `${CSI}?1049h${FULL_MODES}`;
// Bracketed paste alone, on and off: the page on the normal screen keeps it, so that a paste there is not typed keys.
const PASTE_ON = `${CSI}?2004h`;
const PASTE_OFF = `${CSI}?2004l`;
// The normal screen again: colours reset, bracketed paste off, wrapping on, the cursor shown, the normal screen.
const LEAVE_FULL = `${CSI}0m${CSI}?2004l${CSI}?7h${CSI}?25h${CSI}?1049l`;
const CSI_CODE = /(\u001b\[[0-?]*[ -/]*[@-~])/;
// The only codes that a row may hold: the reset, dim, reverse video, the three colours of a status (statusColor of src/audit.js) and the two of a key of the keys bar (KEY and QUIT_KEY of view.js). Any other CSI is dropped whole.
const CODES = new Set(['0', '2', '7', '31', '32', '33', '1;36', '1;31'].map((code) => `${CSI}${code}m`));
const EMOJI_FORM = '\ufe0f';
const SIGNALS = ['SIGINT', 'SIGTERM', 'SIGHUP'];
// A draw writes at most once in this time: at most ten times a second.
export const DRAW_PACE_MS = 100;

const realClock = {
  now: () => Date.now(),
  setTimeout: (fn, ms) => setTimeout(fn, ms),
  clearTimeout: (timer) => clearTimeout(timer),
};
const sizeOr = (value, fallback) => (Number.isInteger(value) && value > 0 ? value : fallback);

// One row as it is written: at most columns places, the codes of CODES kept and taking no place, every other code dropped,
// every other sign that a terminal does not show as it is written out by sanitizeForTerminal, so that no text can move the
// cursor or write over the next row. The last net only: a producer cleans every untrusted text first.
export function fitRow(line, columns) {
  const parts = String(line).split(CSI_CODE);
  let row = '';
  let places = 0;
  for (let i = 0; i < parts.length; i += 1) {
    if (i % 2 === 1) {
      if (CODES.has(parts[i])) row += parts[i];
      continue;
    }
    for (const sign of sanitizeForTerminal(parts[i])) {
      places += sign === EMOJI_FORM ? 1 : signPlaces(sign);
      if (places > columns) return row;
      row += sign;
    }
  }
  return row;
}

// The full screen of start --interactive on one terminal: input and output are its streams, process the process whose
// signals and exit it listens to. open takes the handlers { onKey, onResize, onSignal, onEnd }; draw gives the rows; page
// shows plain lines instead, until back; close puts every thing it changed back, on every way out.
export function makeTerm({
  input, output, process: proc, clock = realClock,
}) {
  let state = 'new';
  let handlers = {};
  let latest = [];
  let drawn = [];
  let lastPaint = -Infinity;
  let drawTimer = null;
  let escTimer = null;
  let keys = KEYS_START;
  let decoder = new StringDecoder('utf8');
  let fullOn = false;
  // Whether the plain lines of page show instead of the full screen.
  let paged = false;
  let rawOn = false;
  let reading = false;

  const size = () => ({ columns: sizeOr(output.columns, 80), rows: sizeOr(output.rows, 24) });
  // A step of the screen itself or of a handler: a throw of it, such as a write to a terminal that is gone, ends the screen.
  const safely = (step) => {
    try {
      step();
    } catch (err) {
      end(err);
    }
  };

  function paint() {
    lastPaint = clock.now();
    const { columns, rows } = size();
    let out = '';
    for (let row = 0; row < rows; row += 1) {
      const text = fitRow(latest[row] ?? '', columns);
      if (drawn[row] === text) continue;
      drawn[row] = text;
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
    if (state !== 'full' || !fullOn || drawTimer !== null) return;
    const wait = lastPaint + DRAW_PACE_MS - clock.now();
    if (wait > 0) drawTimer = clock.setTimeout(paced, wait);
    else safely(paint);
  }

  function give(list) {
    for (const key of list) {
      if (state !== 'full') return;
      safely(() => handlers.onKey(key));
    }
  }

  function flushEsc() {
    escTimer = null;
    const read = flushKeys(keys);
    keys = read.state;
    give(read.keys);
  }

  const onData = (chunk) => {
    if (escTimer !== null) clock.clearTimeout(escTimer);
    escTimer = null;
    const read = readKeys(decoder.write(chunk), keys);
    keys = read.state;
    give(read.keys);
    if (state === 'full' && keys.pending !== '') escTimer = clock.setTimeout(flushEsc, ESC_WAIT_MS);
  };
  const onInputEnd = () => end('input ended');
  const onStreamError = (err) => end(err);
  const onResize = () => {
    drawn = [];
    safely(() => handlers.onResize(size()));
    draw(latest);
  };
  const onSignals = SIGNALS.map((name) => [name, () => {
    if (name === 'SIGINT') safely(() => handlers.onSignal(name));
    else end(name);
  }]);
  const onExit = () => close();
  // The process goes on after a stop: the shell may have changed the terminal meanwhile, so the modes are written again and
  // every row is painted again.
  const onContinue = () => safely(() => {
    if (fullOn) output.write(FULL_MODES);
    if (paged) output.write(PASTE_ON);
    input.setRawMode(false);
    input.setRawMode(true);
    drawn = [];
    if (fullOn) paint();
  });
  const listening = [
    [input, 'data', onData], [input, 'end', onInputEnd], [input, 'error', onStreamError],
    [output, 'resize', onResize], [output, 'error', onStreamError],
    ...onSignals.map(([name, fn]) => [proc, name, fn]),
    [proc, 'SIGCONT', onContinue],
    [proc, 'exit', onExit], [proc, 'uncaughtExceptionMonitor', onExit],
  ];

  // Everything comes back, each step in its own try: the full screen, raw mode and the reading of the input.
  function close() {
    if (state === 'closed') return;
    state = 'closed';
    if (drawTimer !== null) clock.clearTimeout(drawTimer);
    if (escTimer !== null) clock.clearTimeout(escTimer);
    drawTimer = null;
    escTimer = null;
    for (const [emitter, name, fn] of listening) emitter.off(name, fn);
    if (fullOn) {
      fullOn = false;
      try { output.write(LEAVE_FULL); } catch { /* the terminal is gone */ }
    }
    if (paged) {
      paged = false;
      try { output.write(PASTE_OFF); } catch { /* the terminal is gone */ }
    }
    if (rawOn) {
      rawOn = false;
      try { input.setRawMode(false); } catch { /* the terminal is gone */ }
    }
    if (reading) {
      reading = false;
      try { input.pause(); } catch { /* the terminal is gone */ }
    }
  }

  // Plain lines on the normal screen, which the terminal wraps itself, so that a long one is copied whole. The full screen
  // is left for them and nothing is painted until back, but the keys still come here. Each line goes through fitRow, uncut.
  function page(lines) {
    if (state !== 'full') return;
    safely(() => {
      if (fullOn) {
        if (drawTimer !== null) clock.clearTimeout(drawTimer);
        drawTimer = null;
        output.write(`${LEAVE_FULL}${PASTE_ON}`);
        fullOn = false;
        paged = true;
      }
      output.write(`${lines.map((line) => fitRow(line, Infinity)).join('\n')}\n`);
    });
  }

  function back() {
    if (state !== 'full' || fullOn) return;
    safely(() => {
      fullOn = true;
      paged = false;
      output.write(ENTER_FULL);
      drawn = [];
      draw(latest);
    });
  }

  // The screen ends on its own: it closes first, then the caller is told why.
  function end(reason) {
    close();
    handlers.onEnd(reason);
  }

  function open(given) {
    if (state !== 'new') throw new Error('the screen was opened before');
    handlers = given;
    state = 'full';
    reading = true;
    for (const [emitter, name, fn] of listening) emitter.on(name, fn);
    try {
      fullOn = true;
      output.write(ENTER_FULL);
      rawOn = true;
      input.setRawMode(true);
      input.resume();
    } catch (err) {
      close();
      throw err;
    }
  }

  return {
    open,
    draw,
    page,
    back,
    close,
    get state() {
      return state;
    },
    get size() {
      return size();
    },
  };
}
