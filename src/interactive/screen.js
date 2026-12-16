import { StringDecoder } from 'node:string_decoder';
import { sanitizeForTerminal } from '../audit.js';
import { placesOf } from '../log-format.js';
import {
  readKeys, flushKeys, KEYS_START, ESC_WAIT_MS,
} from './keys.js';

const ESC = '\u001b';
const CSI = `${ESC}[`;
// The modes of the full screen: the cursor hidden, automatic wrapping off, bracketed paste on.
const FULL_MODES = `${CSI}?25l${CSI}?7l${CSI}?2004h`;
// The full screen: the alternate screen and its modes.
const ENTER_FULL = `${CSI}?1049h${FULL_MODES}`;
// The normal screen again: colours reset, bracketed paste off, wrapping on, the cursor shown, the normal screen. It is
// written only after ENTER_FULL: the normal screen puts the cursor back where it was at ENTER_FULL.
const LEAVE_FULL = `${CSI}0m${CSI}?2004l${CSI}?7h${CSI}?25h${CSI}?1049l`;
// Bracketed paste alone, for the wait for Enter: the terminal puts marks around a paste, and what is between them is no
// Enter and no key.
const PASTE_ON = `${CSI}?2004h`;
const PASTE_OFF = `${CSI}?2004l`;
// Any sequence of ESC and a left bracket, a CSI, whole. The parentheses keep it in the parts of split.
const CSI_CODE = /(\u001b\[[0-?]*[ -/]*[@-~])/;
// The only codes that a row may hold: the reset and the three colours that statusColor of src/audit.js gives a status,
// which makeLogPrinter of src/log-format.js writes with color on. Any other CSI is dropped whole: one that conceals,
// blinks or paints a cell in the colour of its background could hide a word such as DENIED.
const COLOURS = new Set(['0', '31', '32', '33'].map((code) => `${CSI}${code}m`));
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
// before the first sign that does not fit whole. The codes of COLOURS are kept and take no place, any other CSI is
// dropped whole, and every other sign that a terminal does not show as it is, a lone ESC too, is written out by
// sanitizeForTerminal: so no text can move the cursor, hide a word or write over the next row. A sign of unsure width,
// such as one with the variation selector U+FE0F, is counted with that selector as one more place, never fewer than a
// terminal gives it. This is the last net only: a producer cleans every untrusted text before it goes into a line.
function fitRow(line, columns) {
  const parts = String(line).split(CSI_CODE);
  let row = '';
  let places = 0;
  for (let i = 0; i < parts.length; i += 1) {
    if (i % 2 === 1) {
      if (COLOURS.has(parts[i])) row += parts[i];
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
  // The number of the latest lines, one more at each draw, and that of the lines that the terminal shows.
  let drawCount = 0;
  let paintedCount = 0;
  // dropRead was called during the keys of a read: the rest of them goes.
  let dropping = false;
  let lastPaint = -Infinity;
  let drawTimer = null;
  let escTimer = null;
  let keys = KEYS_START;
  let decoder = new StringDecoder('utf8');
  // The asides whose fn runs, the wait for Enter, and a question of the terminal that holds the input.
  let running = 0;
  let waiting = false;
  let lent = false;
  // What this screen did to the terminal and did not take back yet: pasteOn is bracketed paste of the wait for Enter.
  let fullOn = false;
  let pasteOn = false;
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
    // Written, or there already: the terminal shows the latest lines now.
    paintedCount = drawCount;
  }

  function paced() {
    drawTimer = null;
    safely(paint);
  }

  // lines: the rows of the screen, from the views. Every untrusted text in them (names, commands, reasons, anything read
  // from a file or a session) must be cleaned by its producer first, with sanitizeForTerminal or plainAscii; the only
  // codes a line may hold are those of COLOURS. fitRow is the last net, not the cleaning. Gives the number of these
  // lines: painted reaches it once the terminal shows them.
  function draw(lines) {
    latest = lines;
    drawCount += 1;
    const number = drawCount;
    if (state !== 'full' || drawTimer !== null) return number;
    const wait = lastPaint + DRAW_PACE_MS - clock.now();
    if (wait > 0) drawTimer = clock.setTimeout(paced, wait);
    else safely(paint);
    return number;
  }

  function give(list) {
    dropping = false;
    for (const key of list) {
      if (state !== 'full' || dropping) return;
      call('onKey', key);
    }
  }

  // The rest of the keys of the read that is given now goes, and so does the start of a sequence that waits for its
  // next chunk, with its timer: for a question that a key put up, so that no key typed before it was shown answers it.
  // Inside a paste the reading is kept, as the start that waits may be that of its end mark, and a paste gives no key.
  function dropRead() {
    dropping = true;
    if (keys.paste) return;
    keys = KEYS_START;
    if (escTimer !== null) clock.clearTimeout(escTimer);
    escTimer = null;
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
    decoder = new StringDecoder('utf8');
    output.write(LEAVE_FULL);
    fullOn = false;
    input.setRawMode(false);
    rawOn = false;
    input.pause();
    reading = false;
  }

  // The wait reads in raw mode: a Ctrl-D is then a byte that is dropped, not the end of the input, and a Ctrl-C is
  // onSignal, as one typed while an aside runs. Bracketed paste is on, as on the full screen: a paste is no Enter.
  function readWait() {
    pasteOn = true;
    output.write(PASTE_ON);
    rawOn = true;
    input.setRawMode(true);
    reading = true;
    input.resume();
  }

  function startWait() {
    waiting = true;
    output.write(`${GO_BACK}\n`);
    if (!lent) readWait();
  }

  function stopWait() {
    waiting = false;
    if (lent) return;
    // Off only once written: a write that throws ends the screen, and close then writes PASTE_OFF once more.
    output.write(PASTE_OFF);
    pasteOn = false;
    input.setRawMode(false);
    rawOn = false;
    input.pause();
    reading = false;
  }

  // A chunk read at the wait, by readKeys as on the full screen, so nothing between the marks of a paste is a key: an
  // enter goes back to the full screen, and the keys after it in the chunk are dropped; a ctrl-c is told to onSignal;
  // every other key is dropped. The state of the reading goes on to the full screen: a paste that began in the chunk
  // of the enter gives no key there either, up to its end mark. A lone esc at the end of that chunk, outside a paste,
  // is one of the keys after the enter: back drops it, so that it does not wait, with no timer, and swallow the next
  // key. Inside a paste it is kept, as it may start the end mark.
  function readAtWait(chunk) {
    const read = readKeys(decoder.write(chunk), keys);
    keys = read.state;
    for (const key of read.keys) {
      if (!waiting) return;
      if (key === 'enter') {
        safely(back);
        return;
      }
      if (key === 'ctrl-c') call('onSignal', 'SIGINT');
    }
  }

  function back() {
    waiting = false;
    state = 'full';
    if (keys.pending === ESC && !keys.paste) keys = KEYS_START;
    drawn = [];
    pasteOn = false;
    fullOn = true;
    output.write(ENTER_FULL);
    rawOn = true;
    input.setRawMode(true);
    paint();
  }

  const onData = (chunk) => {
    if (lent) return;
    if (state === 'full') readChunk(chunk);
    else readAtWait(chunk);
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
  // A SIGCONT: the process goes on after a stop, and the shell may have changed the terminal meanwhile: written over the
  // screen, shown the cursor, turned bracketed paste off, left raw mode. On the full screen, its modes are written again,
  // not the alternate screen (written twice, it saves the cursor again), raw mode goes on again, and every row is
  // painted again. At the wait for Enter, its raw mode and bracketed paste go on again (readWait). Raw mode goes off
  // first: the terminal of node does nothing when it is asked for the mode it set last, also when another program
  // changed the terminal since. Aside otherwise, the input is a question's or nobody's: nothing changes.
  const onContinue = () => {
    if (state === 'full') {
      safely(() => {
        output.write(FULL_MODES);
        input.setRawMode(false);
        input.setRawMode(true);
        drawn = [];
        paint();
      });
    } else if (waiting && !lent) {
      safely(() => {
        input.setRawMode(false);
        readWait();
      });
    }
  };
  const listening = [
    [input, 'data', onData], [input, 'end', onInputEnd], [input, 'error', onStreamError],
    [output, 'resize', onResize], [output, 'error', onStreamError],
    ...onSignals.map(([name, fn]) => [proc, name, fn]),
    [proc, 'SIGCONT', onContinue],
    [proc, 'exit', onExit], [proc, 'uncaughtExceptionMonitor', onExit],
  ];

  // Everything comes back, each step in its own try, and only what this screen did: from the full screen its codes,
  // and from the full screen or the wait for Enter raw mode and the reading of the input. Aside, a question may hold
  // raw mode and the input: they stay its own. final, at the exit of the process or a crash, also turns raw mode off
  // and pauses the input then.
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
    if (pasteOn) {
      pasteOn = false;
      try { output.write(PASTE_OFF); } catch { /* the terminal is gone */ }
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
    // A listener of data makes the input flow: reading is set first, so that close pauses it also when open fails.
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

  // The holder of the input for lendInput of src/terminal.js: a question takes the input, with raw mode, from the wait
  // for Enter; they are the question's until it gives them back, and close leaves them to it. Bracketed paste goes off
  // first, so that a paste into the question holds no marks, and the keys are read anew after it: what it read is its
  // own. Then the wait reads again in raw mode, which the question turned off, and the input resumed, which it paused.
  // stop and again never throw: a terminal that is gone ends the screen.
  const reader = {
    stop() {
      lent = true;
      rawOn = false;
      reading = false;
      keys = KEYS_START;
      decoder = new StringDecoder('utf8');
      if (pasteOn) {
        safely(() => {
          output.write(PASTE_OFF);
          pasteOn = false;
        });
      }
    },
    again() {
      lent = false;
      if (waiting) safely(readWait);
    },
  };

  return {
    open,
    draw,
    dropRead,
    aside,
    close: () => close(),
    reader,
    get state() {
      return state;
    },
    // The number of the lines of the last draw that the terminal shows; 0 before the first paint.
    get painted() {
      return paintedCount;
    },
    get size() {
      return size();
    },
  };
}
