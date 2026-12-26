import { AsyncLocalStorage } from 'node:async_hooks';
import { notSetName } from '../../secrets/secret-sources.js';
import { sanitizeForTerminal } from '../../log/audit.js';
import { ID_WIDTH } from '../../log/log-format.js';
import { sayText } from '../../texts/say.js';
import { makeRows } from '../start-live.js';
import { moreBox, rowBox, targetBox } from './boxes.js';
import { connectLines } from './connect.js';
import { earlierRows } from './history.js';
import { makeState } from './state.js';
import { makeTerm } from './term.js';
import {
  boxInner, boxKeys, boxOver, boxRoom, boxScroll, fit, listSize, popupWidth, screenLines, wrapText,
} from './view.js';

// The screen of ksproxy start --interactive: it opens once start is ready (everything that start asks before it serves is
// asked as ever, on the normal screen), takes every row that start prints from then on, and gives the terminal back on every
// way out. See docs/START-INTERACTIVE.md. Nothing the agent sends reaches a key or a prompt: every text of a target, a
// server or the agent is cleaned by sanitizeForTerminal before it is kept, and a row is only ever drawn through fitRow.

const COLOUR = /\u001b\[[0-9;]*m/g;
// The status that start wrote in colour in a line: where it stands in the line without codes, its length and its colour code.
const PAINTED = /\u001b\[(3[123])m([^\u001b]*)\u001b\[0m/;
// Every row of the log starts with two blanks, where the selection draws its > and a space.
const LEAD = '  ';
const plainOf = (line) => `${LEAD}${line.replace(COLOUR, '')}`;
function paintOf(line) {
  const found = PAINTED.exec(line);
  return found === null ? undefined : { at: LEAD.length + line.slice(0, found.index).replace(COLOUR, '').length, len: found[2].length, code: found[1] };
}
const MAX_SECRET_BYTES = 65536;
const NAME = /^[A-Za-z_][A-Za-z0-9_]*$/;
const QUIT = sayText('screenStopAsk');
const MAX_SEARCH = 200;
// What the empty line of / says: what can be typed there.
const SEARCH_HINT = sayText('screenSearchHint');
const PAGE = 10;
// A terminal sends each step of the wheel or the trackpad as the key up or down, and a swipe goes on after the fingers have
// left. An up that comes this long after the one before it, or later, is a new move.
const SCROLL_REST_MS = 300;
const clean = (text) => sanitizeForTerminal(String(text));
// The id column of a row that is no call: blank, as wide as an id and its two spaces.
const NO_ID = ' '.repeat(ID_WIDTH);
const realClock = {
  now: () => Date.now(),
  setTimeout: (fn, ms) => setTimeout(fn, ms),
  clearTimeout: (timer) => clearTimeout(timer),
};

// The name of a secret that a target was SKIPPED for, or null: only a target that start skipped for a missing secret
// that can be typed, never for a variable of "from": "env" or a whole file.
export function secretVarOf(target) {
  if (target === undefined || target.status !== 'SKIPPED') return null;
  const found = notSetName(target.reason);
  return found !== null && !found.env && !found.file && NAME.test(found.name) ? found.name : null;
}

// The controller of the screen. proc is the real process; label what the header says of the projects; several says
// that the names are PROJECT/TARGET; serves the flags with which expose serves those projects; makeTerminal makes the
// real terminal of the questions before the screen opens; term and clock are given by a test; beforeOpen is called once,
// while the normal screen still shows, when the full screen is about to open. Gives { rows, terminal,
// targets, register, connect, open, close }, which start and startMany take as host.rows, host.terminal and
// host.screen.
export function makeScreen({
  process: proc, env, label, several = false, verbose = false, serves = '--all', clock = realClock, makeTerminal, term: given, beforeOpen = () => {},
}) {
  const state = makeState({ label, color: env.NO_COLOR === undefined && env.TERM !== 'dumb' });
  const { s } = state;
  const registry = new Map();
  // When this start began: what the log file holds from before it is what the key h shows.
  const began = clock.now();
  const calls = new Map();
  const buffers = { stdout: '', stderr: '' };
  // What the box of the key a shows: see connectLines.
  const connection = { web: null, local: null, serves };
  let seen = null;
  let opened = false;
  let closed = false;
  let drawTimer = null;
  // When the last up reached the log, and whether f or End ended the scroll that it may belong to.
  let lastUp = -Infinity;
  let scrollEnded = false;
  let rows = null;
  let real = null;
  const term = given ?? makeTerm({
    input: proc.stdin, output: proc.stderr, process: proc, clock,
  });

  const registered = (target) => registry.get(JSON.stringify(target.project ?? null));
  const canSecret = () => s.focus === 'table' && secretVarOf(state.selectedTarget()) !== null;

  // The text of a box, cut to the width of a box of this screen: wrapped, or for a box of whole lines (wide), which is as
  // wide and as high as they need (grows), cut with an ellipsis.
  function boxText(mode, size) {
    const { title, lines } = mode.make();
    if (!mode.wide) return { title, lines: lines.flatMap((line) => wrapText(line, boxInner(size.columns))) };
    const width = popupWidth(lines, size.columns, mode.least);
    return {
      title, lines: lines.map((line) => fit(line, width - 4)), width, close: mode.close, grows: true,
    };
  }

  // The keys that move the text of a box: by a row, by the rows in view, to the start or to the end.
  function scrollBox(mode, key) {
    const size = term.size;
    const page = boxRoom(size.rows);
    const to = {
      up: -1, down: 1, pageup: -page, pagedown: page, home: -Infinity, end: Infinity,
    };
    if (!Object.hasOwn(to, key)) return;
    mode.scroll = boxScroll(mode.scroll + to[key], boxText(mode, size).lines.length, size.rows);
  }

  // The lines of the screen now, with the box or the question over them.
  function compose() {
    const size = term.size;
    s.mode?.refresh?.();
    const box = s.mode?.type === 'box' ? boxText(s.mode, size) : null;
    if (box !== null) s.mode.keys = ` ${boxKeys(box.lines.length, size, box.close, box.width)}`;
    let lines = screenLines(state, size);
    if (box !== null) {
      s.mode.scroll = boxScroll(s.mode.scroll, box.lines.length, size.rows);
      lines = boxOver(lines, { ...box, scroll: s.mode.scroll }, { ...size, color: s.color });
    }
    return lines;
  }

  // A draw is asked for at most once for each turn of the loop: many rows in a row make one.
  function redraw() {
    if (closed || !opened || drawTimer !== null) return;
    drawTimer = clock.setTimeout(() => {
      drawTimer = null;
      if (!closed) term.draw(compose());
    }, 0);
  }

  const note = (text) => {
    s.note = clean(text);
    redraw();
  };

  // A row of the log from a line of text: a line start wrote with an id column, or a plain line that gets a blank id (and its own key).
  function addLine(line, info) {
    const text = plainOf(line);
    if (info !== null) {
      state.addRow({
        id: info.id, text, entry: info.entry, said: info.said, project: info.project, paint: paintOf(line),
      });
      return;
    }
    if (text.trim() === '') return;
    const id = rows.id();
    state.addRow({ id, text: `${LEAD}${NO_ID}  ${text.slice(LEAD.length)}`, project: null });
  }

  // What start told of the row with this key, if it is the latest (of any row when no key is given: a line that start wrote
  // whole follows the row that it told of at once): taken once.
  function takeSeen(key) {
    const info = seen !== null && (key === undefined || seen.id === key) ? seen : null;
    seen = null;
    return info;
  }

  const sink = {
    text(name, text, whole) {
      const lines = `${buffers[name]}${text}`.split('\n');
      buffers[name] = lines.pop();
      for (const line of lines) addLine(line, whole ? takeSeen() : null);
      redraw();
    },
    started({
      callId, id, text,
    }) {
      calls.set(callId, id);
      addLine(text, takeSeen(id) ?? { id, project: null });
      redraw();
    },
    take(callId) {
      const id = calls.get(callId);
      if (id === undefined) return null;
      calls.delete(callId);
      const row = state.rowOf(id);
      // A row that is no longer kept: the result is a new row with its id.
      if (row === undefined) return { id, ts: undefined, replace: () => false };
      return {
        id,
        ts: row.entry?.ts,
        replace(text) {
          const info = takeSeen(id);
          state.addRow({
            id, text: plainOf(text), entry: info?.entry ?? row.entry, said: row.said, project: row.project, paint: paintOf(text),
          });
          redraw();
          return true;
        },
      };
    },
  };

  // What start tells of each row: the table follows the entries of the targets; the row itself comes next, to text or
  // started, which pair it with this.
  function observe(info) {
    if (info.entry !== undefined) state.applyEntry(info.entry, info.project);
    seen = info.id === undefined ? null : info;
    redraw();
  }

  rows = makeRows({
    stdout: proc.stdout, stderr: proc.stderr, env, observe,
  });

  real = makeTerminal?.(rows) ?? null;

  // The question on the bottom line, typed hidden: { value } or { cancelled: true }. A box that was open shows again after it.
  function askBottom(prompt, stop) {
    if (stop?.aborted) return Promise.resolve({ cancelled: true });
    return new Promise((resolve) => {
      const previous = s.mode;
      const finish = (result) => {
        stop?.removeEventListener('abort', onStop);
        s.mode = previous;
        resolve(result);
        redraw();
      };
      const onStop = () => finish({ cancelled: true });
      stop?.addEventListener('abort', onStop, { once: true });
      let value = '';
      s.mode = {
        type: 'prompt',
        bottom: ` ${clean(prompt)}`,
        paste(text) {
          if (Buffer.byteLength(value) + Buffer.byteLength(text) <= MAX_SECRET_BYTES) value += text;
        },
        key(key) {
          if (key === 'enter') finish({ value });
          else if (key === 'esc' || key === 'ctrl-c') finish({ cancelled: true });
          else if (key === 'backspace') value = [...value].slice(0, -1).join('');
          else if (key === 'space') value += ' ';
          else if ([...key].length === 1 && Buffer.byteLength(value) + Buffer.byteLength(key) <= MAX_SECRET_BYTES) value += key;
        },
      };
      redraw();
    });
  }

  // The terminal that start asks its questions through: the real one until the screen is open, then the bottom line. One
  // question at a time, as the real terminal holds it.
  let tail = Promise.resolve();
  // The scope of ctrlCCancels that a question is asked in: its stop ends the question, and its beforeBlock is told once,
  // when the first question of the scope is shown on the bottom line (the owner who asked for a reconnect is then told to
  // look at the terminal).
  const scopes = new AsyncLocalStorage();
  const showing = () => opened && !closed;
  const terminal = {
    get canAsk() {
      return showing() ? true : real?.canAsk === true;
    },
    exclusive(fn, options) {
      if (!showing()) return real.exclusive(fn, options);
      const run = tail.then(() => fn());
      tail = run.then(() => {}, () => {});
      return run;
    },
    ask(prompt, options) {
      if (!showing()) return real.ask(prompt, options);
      const found = scopes.getStore();
      // A scope that has ended (a timer made inside it, asking later) counts for nothing.
      const scope = found?.active === true ? found : undefined;
      const stops = [options?.stop, scope?.stop].filter((one) => one !== undefined);
      if (scope !== undefined && !scope.told && !stops.some((one) => one.aborted)) {
        scope.told = true;
        scope.beforeBlock?.();
      }
      return askBottom(prompt, stops.length === 0 ? undefined : AbortSignal.any(stops));
    },
    ctrlCCancels(fn, options) {
      if (!showing()) return real.ctrlCCancels(fn, options);
      const scope = {
        stop: options?.stop, beforeBlock: options?.beforeBlock, told: false, active: true,
      };
      return Promise.resolve(scopes.run(scope, fn)).finally(() => { scope.active = false; });
    },
    stop() {
      real?.stop();
    },
    get stopped() {
      return real?.stopped === true;
    },
    note(text) {
      if (showing()) sink.text('stderr', `${text}\n`, false);
      else real.note(text);
    },
  };

  // The way out: the terminal is given back, then the rows go to the normal screen again.
  function leave() {
    if (closed) return;
    closed = true;
    if (s.mode?.type === 'prompt') s.mode.key('esc');
    if (drawTimer !== null) clock.clearTimeout(drawTimer);
    drawTimer = null;
    term.close();
    rows.detach();
  }

  function stopNow() {
    leave();
    proc.emit('SIGINT');
  }

  function openBox(make, options) {
    s.mode = {
      type: 'box', make, scroll: 0, close: 'v', ...options,
    };
  }

  const boxOfConnect = () => ({ title: sayText('titleConnect'), lines: connectLines(connection) });

  const boxOfMore = () => moreBox({ reconnect: s.focus === 'table' && state.selectedTarget() !== undefined, secret: canSecret() });

  const boxOfRow = (id) => () => {
    const row = state.rowOf(id);
    return row === undefined ? { title: sayText('titleLine'), lines: [sayText('boxLineGone')] } : rowBox(row, { several, ruleText: registered({ project: row.project })?.ruleText });
  };

  // Reconnects a target through the handle of its start, as ksproxy reconnect does: the rows of it come through the log.
  function reconnect(target) {
    const reg = registered(target);
    if (reg === undefined) {
      note(sayText('screenNoReconnect'));
      return Promise.resolve();
    }
    const send = (message) => {
      if (typeof message.line === 'string') addLine(clean(message.line), null);
      else if (typeof message.error === 'string') addLine(clean(message.error), null);
      else if (Object.hasOwn(message, 'wait')) addLine(sayText('screenWaiting'), null);
      redraw();
      return true;
    };
    return reg.reconnect(target.name, send).catch(() => note(sayText('screenReconnectFailed')));
  }

  async function secretFlow(target) {
    const name = secretVarOf(target);
    const reg = registered(target);
    if (reg === undefined) {
      note(sayText('screenNoChange'));
      return;
    }
    const answer = await askBottom(sayText('screenSecretAsk', { name }));
    if (answer.cancelled || answer.value === undefined || answer.value === '') {
      note(sayText('screenNothingChanged'));
      return;
    }
    const written = await reg.vault.write('secret', name, answer.value);
    answer.value = '';
    if (written.error) {
      note(written.error);
      return;
    }
    note(sayText('screenRemembered', { name }));
    await reconnect(target);
  }

  // The key h: the earlier rows of the log above the rows of this run, or away again. The focus goes to the log.
  function toggleHistory() {
    s.focus = 'log';
    if (s.history !== null) {
      state.hideHistory();
      return;
    }
    const found = earlierRows({
      env, projects: [...registry.values()], before: began, several, verbose, color: s.color,
    });
    if (found.length === 0) note(sayText('screenNoOldLines'));
    else state.showHistory(found.map((row) => ({ ...row, text: plainOf(row.line), paint: paintOf(row.line) })));
  }

  function inTable(key) {
    const target = state.selectedTarget();
    // A page is the rows of targets that the list shows.
    const page = listSize(s.targets.length, term.size.rows);
    const moves = {
      up: -1, down: 1, pageup: -page, pagedown: page, home: -Infinity, end: Infinity,
    };
    if (Object.hasOwn(moves, key)) state.moveTable(moves[key]);
    else if (target === undefined) return;
    else if (key === 'v') openBox(() => targetBox(target, registered(target)?.item(target.name) ?? null));
    else if (key === 'r') {
      if (target.status === 'UP') {
        s.mode = {
          type: 'confirm', bottom: ` ${sayText('screenReconnectAsk', { name: target.name })}`, yes: () => reconnect(target),
        };
      } else reconnect(target);
    } else if (key === 's' && secretVarOf(target) !== null) secretFlow(target);
  }

  function follow(on) {
    state.setFollow(on);
    scrollEnded = on && clock.now() - lastUp < SCROLL_REST_MS;
  }

  // One row up in the log. The rest of a scroll that f or End ended moves nothing, else it would leave the newest row again.
  function upInLog() {
    const now = clock.now();
    const goesOn = now - lastUp < SCROLL_REST_MS;
    lastUp = now;
    if (scrollEnded && goesOn) return;
    scrollEnded = false;
    state.moveLog(-1);
  }

  function inLog(key) {
    const row = state.selectedRow();
    if (key === 'up') upInLog();
    else if (key === 'down') state.moveLog(1);
    else if (key === 'pageup') state.moveLog(-PAGE);
    else if (key === 'pagedown') state.moveLog(PAGE);
    else if (key === 'home') state.moveLog(-Infinity);
    else if (key === 'end') follow(true);
    else if (key === 'f') follow(!s.follow);
    else if (key === 'v' && row !== undefined && !row.marker) openBox(boxOfRow(row.id));
    else if (key === '/') {
      s.mode = {
        type: 'search',
        // The characters of an id typed after a # that came first, else null: the line is a text search.
        id: null,
        // A paste works like typing: after a #, or with a # first into the empty line, it is an id.
        paste(text) {
          if (this.id === null && !(s.search.text === '' && text.startsWith('#'))) {
            s.search.text = `${s.search.text}${text}`.slice(0, MAX_SEARCH);
            return;
          }
          this.id ??= '';
          for (const sign of text) typeId(this, sign);
        },
        refresh() {
          this.bottom = this.id === null ? ` / ${s.search.text}▌` : ` /# ${this.id}▌`;
          this.hint = this.id === null && s.search.text === '' ? SEARCH_HINT : undefined;
        },
      };
      s.search.editing = true;
    } else if (key === 'esc' && s.search.text !== '') s.search.text = '';
  }

  function goToId(text) {
    if (text === '') return;
    if (!state.selectIdStart(text)) note(sayText('screenNoLineId', { id: text }));
  }

  // A key after the #: only 0-9 and a-f, up to the characters of an id; backspace over the # is a text search again.
  function typeId(mode, key) {
    if (key === 'backspace') mode.id = mode.id === '' ? null : mode.id.slice(0, -1);
    else if (/^[0-9a-f]$/i.test(key) && mode.id.length < ID_WIDTH) mode.id += key.toLowerCase();
  }

  function inMode(mode, key) {
    if (mode.type === 'prompt') {
      mode.key(key);
      return;
    }
    if (mode.type === 'confirm') {
      s.mode = null;
      if (key === 'y') mode.yes();
      return;
    }
    if (mode.type === 'box') {
      if (key === 'esc' || key === mode.close) s.mode = null;
      // A key that the box of ? names closes it and does what it does from the screen.
      else if (mode.make().keys?.includes(key)) {
        s.mode = null;
        onScreen(key);
      } else scrollBox(mode, key);
      return;
    }
    // The line of /: a text to search, or the id of a row to go to.
    if (key === 'enter') {
      s.search.editing = false;
      s.mode = null;
      if (mode.id !== null) goToId(mode.id);
    } else if (key === 'esc') {
      s.search = { text: '', editing: false };
      s.mode = null;
    } else if (mode.id !== null) typeId(mode, key);
    else if (key === '#' && s.search.text === '') mode.id = '';
    else if (key === 'backspace') s.search.text = [...s.search.text].slice(0, -1).join('');
    else if (key === 'space') s.search.text = `${s.search.text} `.slice(0, MAX_SEARCH);
    else if ([...key].length === 1) s.search.text = `${s.search.text}${key}`.slice(0, MAX_SEARCH);
  }

  // A key on the screen, with no box, question or input open.
  function onScreen(key) {
    if (key === 'q') s.mode = { type: 'confirm', bottom: ` ${QUIT}`, yes: stopNow };
    else if (key === 'a') openBox(boxOfConnect, { close: 'a', wide: true });
    else if (key === '?') openBox(boxOfMore, { close: '?', wide: true, least: 0 });
    else if (key === 't') state.toggleTable();
    else if (key === 'tab') state.focusNext();
    else if (key === 'h') toggleHistory();
    else if (s.focus === 'table') inTable(key);
    else inLog(key);
  }

  function onKey(key) {
    if (key === 'ctrl-c') {
      stopNow();
      return;
    }
    s.note = '';
    // A paste goes only where text is typed: a secret or a search; anywhere else it is nothing.
    if (typeof key !== 'string') s.mode?.paste?.(key.paste);
    else if (s.mode !== null) inMode(s.mode, key);
    else onScreen(key);
    redraw();
  }

  function open() {
    if (opened || closed) return;
    opened = true;
    beforeOpen();
    try {
      term.open({
        onKey,
        onResize: () => redraw(),
        onSignal: () => stopNow(),
        onEnd: (reason) => {
          leave();
          if (typeof reason !== 'string' || reason === 'input closed') proc.emit('SIGHUP');
        },
      });
    } catch (err) {
      opened = false;
      closed = true;
      throw err;
    }
    seen = null;
    rows.attach(sink);
    redraw();
  }

  return {
    rows,
    terminal,
    state,
    targets: (list) => state.setTargets(list),
    register(info) {
      registry.set(JSON.stringify(info.project ?? null), info);
    },
    // A part of what the box of the key a shows: web or local, as connectLines takes them.
    connect(part) {
      Object.assign(connection, part);
      redraw();
    },
    // A line that a program wrote on its own (the ssh of a connection): a row of the log while the screen shows, else a line
    // on the normal screen, cleaned either way.
    say(text) {
      const line = sayText('screenSshLine', { line: clean(text) });
      if (showing()) {
        addLine(line, null);
        redraw();
      } else rows.stream('stderr').write(`${line}\n`);
    },
    open,
    close: leave,
    get isOpen() {
      return opened && !closed;
    },
  };
}
