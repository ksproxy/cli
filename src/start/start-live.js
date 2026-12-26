import fs from 'node:fs';
import { placesOf } from '../log/log-format.js';

// The rows that ksproxy start prints after its targets table, on a plain terminal: the id of each row, and the rewriting
// of a STARTED row in place when its call ends. All of it is here, so that start.js only asks.
//
// keys: one counter for the whole start process (every project of it), from 1. Every row has a key, which only the screen
// of start --interactive uses to tell its rows apart; it is never shown. The id that a terminal shows is the call id.
//
// in place: a STARTED row is rewritten only while that is sure, by counting every terminal row written to the same
// terminal since (a wrapped line by its display width against the columns): it must still be on the screen; the window
// must not have been resized since; and nothing else may have written to that terminal since. Anything not sure
// makes the row final ("frozen"), and the result is printed as a new row with the same key and the same call id.

const ESC = '\u001b';
const CSI = `${ESC}[`;
const DEFAULT_COLUMNS = 120;
// The width that start cuts its lines at while the screen holds them: the screen cuts them at its own width.
const SCREEN_WIDTH = 100000;
const DEFAULT_ROWS = 24;
// Colour codes of statusColor of src/log/audit.js: the only escape sequences that an own row holds; they take no place.
const COLOUR = /\u001b\[[0-9;]*m/g;
// Any other control sign than a newline (and the colour codes, taken away first): the cursor may move, so no count holds.
// eslint-disable-next-line no-control-regex
const CONTROL = /[\u0000-\u0009\u000b-\u001f\u007f-\u009f]/;
// Signs whose width on a terminal is certain: ASCII, Latin letters and the ellipsis. Any other sign (a wide one, an emoji, a
// box drawing sign) may take another number of places than placesOf says, so a line with one cannot be counted.
const CERTAIN = /^[\u0020-\u007e\u00a0-\u024f\u2026\n]*$/;

const sizeOr = (value, fallback) => (Number.isInteger(value) && value > 0 ? value : fallback);

// The places that a text takes on a terminal, by placesOf of src/log/log-format.js.
function placesIn(text) {
  let places = 0;
  for (const sign of text) places += placesOf(sign);
  return places;
}

// The identity of the terminal of a stream, so that two streams of one terminal share a count: a test gives ttyId, a real
// terminal is known by its device (rdev of its descriptor), any other stream is its own.
function terminalKey(stream) {
  if (stream.ttyId !== undefined) return stream.ttyId;
  if (stream.isTTY === true && Number.isInteger(stream.fd)) {
    try {
      return `dev:${fs.fstatSync(stream.fd).rdev}`;
    } catch {
      // the descriptor is gone: the stream is its own terminal
    }
  }
  return stream;
}

// The rows of a text that ends in a newline on a terminal of columns places, or null when the count cannot be trusted: the
// text does not end in a newline, or it holds a sign that moves the cursor.
export function rowsOf(text, columns) {
  if (!text.endsWith('\n')) return null;
  const plain = text.replace(COLOUR, '');
  if (CONTROL.test(plain.slice(0, -1)) || !CERTAIN.test(plain)) return null;
  let rows = 0;
  for (const line of plain.slice(0, -1).split('\n')) rows += Math.max(1, Math.ceil(placesIn(line) / columns));
  return rows;
}

// The rows of one start process: streams are { stdout, stderr }, the real ones (or a stand-in of a test), env the
// environment (TERM). Gives the counter and the writers that start.js uses.
export function makeRows({
  stdout, stderr, env = process.env, observe,
}) {
  const streams = { stdout, stderr };
  let counter = 0;
  // The count of each terminal: written is the number of terminal rows written to it, epoch goes up at each barrier, and
  // pending are the STARTED rows that can still be rewritten.
  const places = new Map();
  const callIds = new Map();
  // The screen of start --interactive, once it is open: it takes every row, as { text, started, take }; observe is told of each row.
  let sink = null;
  const views = new Map();
  // The questions and programs that hold the terminal now (guard): what they write is not counted, so no row is rewritten.
  let busy = 0;

  const placeOf = (name) => {
    const key = terminalKey(streams[name]);
    let place = places.get(key);
    if (place === undefined) {
      place = {
        written: 0, epoch: 0, pending: new Map(),
      };
      places.set(key, place);
    }
    return place;
  };
  // A resize: what was written before it may have been wrapped again, so every row of that terminal is final.
  for (const name of Object.keys(streams)) {
    if (typeof streams[name].on === 'function') streams[name].on('resize', () => { placeOf(name).epoch += 1; });
  }
  const isTerminal = (name) => sink !== null || (streams[name].isTTY === true && env.TERM !== 'dumb');
  const columnsOf = (name) => sizeOr(streams[name].columns, DEFAULT_COLUMNS);
  const heightOf = (name) => sizeOr(streams[name].rows, DEFAULT_ROWS);

  // Everything written to every terminal before now is final: a question, a prompt, anything that is not a row.
  function barrier() {
    for (const place of places.values()) place.epoch += 1;
  }

  // The rows of an own write, counted; a write that cannot be counted is a barrier. A STARTED row that scrolled off the
  // top or was frozen keeps its id until its call ends: replace then says no, and the result is a new row with that id.
  function count(name, text) {
    const place = placeOf(name);
    const rows = rowsOf(text, columnsOf(name));
    if (rows === null || busy > 0) {
      place.epoch += 1;
      return;
    }
    place.written += rows;
  }

  return {
    // The next key: every row has one, from 1.
    id() {
      counter += 1;
      return counter;
    },
    isTerminal,
    barrier,
    // The screen takes the rows from now on: what stands on the terminal is final. detach gives them back.
    attach(next) {
      barrier();
      for (const place of places.values()) place.pending.clear();
      callIds.clear();
      sink = next;
    },
    detach() {
      sink = null;
    },
    // What a row is, for the screen: { id, entry, project, stream } for a log line of an entry, { id, said, project } for a
    // line that a target says. Nothing on a plain terminal.
    record(info) {
      observe?.(info);
    },
    // The terminal of the questions, with every question and every program that takes the terminal made a barrier: what
    // it writes is no row of start, and an ssh that asks for its password writes outside the process. A line of start
    // (exclusive with line) is none of them.
    guard(terminal) {
      const around = (fn) => async (...args) => {
        busy += 1;
        barrier();
        try {
          return await fn(...args);
        } finally {
          busy -= 1;
          barrier();
        }
      };
      return new Proxy(terminal, {
        get(target, prop) {
          const value = target[prop];
          if (typeof value !== 'function') return value;
          if (prop === 'exclusive') {
            return (fn, options) => (options?.line === true ? value.call(target, fn, options) : value.call(target, around(fn), options));
          }
          if (prop === 'ask' || prop === 'note') {
            return (...args) => {
              barrier();
              return around((...given) => value.apply(target, given))(...args);
            };
          }
          return value.bind(target);
        },
      });
    },
    // A stream that counts what start writes to it as its own: the one that a LineStream of startMany writes through, and
    // that start writes its lines without an id through. write gives the text to the stream as it is.
    stream(name) {
      if (views.has(name)) return views.get(name);
      const real = streams[name];
      const view = {
        get isTTY() {
          return sink !== null || real.isTTY;
        },
        get columns() {
          return sink !== null ? SCREEN_WIDTH : real.columns;
        },
        get rows() {
          return real.rows;
        },
        get ttyId() {
          return real.ttyId;
        },
        get fd() {
          return real.fd;
        },
        on: (...args) => real.on(...args),
        off: (...args) => real.off(...args),
        write(text) {
          if (sink !== null) sink.text(name, text, false);
          else {
            real.write(text);
            count(name, text);
          }
          return true;
        },
      };
      views.set(name, view);
      return view;
    },
    // Whole lines of start's own log, as they are: written to the real stream, past any prefix of a project, and counted.
    text(name, text) {
      if (sink !== null) {
        sink.text(name, text, true);
        return;
      }
      streams[name].write(text);
      count(name, text);
    },
    // The STARTED row of a call, written as a row and kept for the end of the call. Only on a terminal: the caller asks
    // isTerminal first.
    started(name, {
      callId, id, text, ts,
    }) {
      if (sink !== null) {
        sink.started({
          callId, id, text, ts,
        });
        return;
      }
      this.text(name, `${text}\n`);
      const place = placeOf(name);
      place.pending.set(callId, {
        at: place.written, epoch: busy > 0 ? -1 : place.epoch, id, ts, name,
      });
      callIds.set(callId, place);
    },
    // The STARTED row of a call that ended, taken away from the rows that wait: { id, ts, replace(text) } or null for a
    // call that has none. replace gives true when it rewrote the row in place.
    take(callId) {
      if (sink !== null) return sink.take(callId);
      const place = callIds.get(callId);
      if (place === undefined) return null;
      callIds.delete(callId);
      const slot = place.pending.get(callId);
      place.pending.delete(callId);
      return {
        id: slot.id,
        ts: slot.ts,
        replace(text) {
          const up = place.written - slot.at + 1;
          if (slot.epoch !== place.epoch || up > heightOf(slot.name) - 1) return false;
          const real = streams[slot.name];
          real.write(`${CSI}${up}A\r${CSI}2K${text}${CSI}${up}B\r`);
          return true;
        },
      };
    },
  };
}
