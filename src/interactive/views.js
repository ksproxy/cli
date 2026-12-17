import {
  clock, plainAscii, sanitizeForTerminal, statusColor,
} from '../audit.js';
import { bare, isCall } from '../log-read.js';
import { DEFAULT_FORMAT, makeLogPrinter, placesOf } from '../log-format.js';
import { PROJECT_DEFAULT } from '../paths.js';
import { WORDS } from './data.js';
import {
  fieldsOf, rulesOf,
} from './fields.js';

// The screens of ksproxy --interactive as pure functions: view gives the lines of the state, reduce the next state and at
// most one action for a key, putData the state with new data. No function here reads a file, starts a timer or writes
// to the terminal; the main loop does, and runs the actions. Every text of a file, a session or the log is untrusted:
// a cell that is not the last of its row goes through plainAscii, any other text through sanitizeForTerminal or the
// printer of the log lines, so that no text can move the cursor, colour a cell, write over the next row or shift a
// column. With color the only codes are the reset and the colours of statusColor, which the screen lets through.
//
// The state (initialState, then putData and reduce; never changed in place):
//   screen    projects, targets, target, log or help
//   trail     the screens that esc goes back to, the last one first
//   projects, problem   what readProjects of src/interactive/data.js gave
//   sessions  a Map of the key of a project (its name, default for the default) to its View of sessionView
//   entries   the Items of followLogs, by time; said, the lines a session said and did not log, by time:
//             { project, time, kind, target, text }, project the name, null for the default, time in ms
//   message   a line of the main loop, or null: the next key clears it
//   size      { columns, rows } of the terminal: a page and the end of a scroll are counted with it
//   chosen    { project, target }, each { key, at }: the selected row of the list of projects and of targets, by
//             its key, and its place for when that key is gone
//   project   the key of the project of the screens of targets and of one target
//   target    { kind, name, key } of the screen of one target, key the key of its row; scroll, the first line shown
//             there, and helpScroll the first line shown in help
//   log       { project, all, refused, search, typing, held, back }: the project of the log (a key, null for every
//             project), all projects, refused calls only, the search, the search being typed (null when not), the
//             entries and said lines held (null when following), and the lines moved down from the newest, toward the older ones
//
// The actions of reduce, for the main loop: { type: 'start' | 'stop' | 'doctor', project }, { type: 'reconnect',
// project, kind, target } and { type: 'quit', key }, project the name, null for the default. reduce asks nothing: the
// main loop asks, on the normal screen, and says why a project of another terminal does not stop.

export const MIN_COLUMNS = 60;
export const MIN_ROWS = 10;
export const TOO_SMALL = 'The window is too small. Make it at least 60 columns wide and 10 rows high.';
export const OTHER_RULES = 'The running session has other rules. Stop and start the project to use these.';
const NO_PROJECTS = 'No inventory file yet. Run ksproxy init to make one.';
const ONLY_SESSION = 'This target runs in the session, and the inventory file no longer has it.';
const GONE = 'This target is no longer in the inventory file.';
const GONE_PROJECT = 'The inventory file of this project is no longer there.';
const NOT_VALID = 'The inventory file is not valid: ';
const NO_LINES = 'No log lines yet.';
const NO_MATCH = 'No lines match.';
// The most signs of a search, and the width of a log line that a search reads: the whole line.
const MAX_SEARCH = 200;
const WHOLE_LINE = 100000;
// The width of the names of fields and keys, the most lines of an error above the targets, the gap between cells.
const NAME_WIDTH = 21;
const ERROR_LINES = 3;
const GAP = '  ';
const ELLIPSIS = '\u2026';
const CSI = '\u001b[';
const RUNNING = new Set([WORDS.here, WORDS.elsewhere, WORDS.noRequests]);
const KNOWN_WORDS = new Set(Object.values(WORDS));
// The states of a target, and the status whose colour each one gets.
const STATES = ['up', 'down', 'connecting', 'skipped'];
const STATE_STATUS = {
  up: 'UP', down: 'DOWN', connecting: 'WARN', skipped: 'SKIPPED',
};
const ACTIONS = { s: 'start', x: 'stop', d: 'doctor' };
const PROJECT_COLUMNS = [
  { title: 'PROJECT', min: 11, max: 32 },
  { title: 'STATE', min: 26, max: 26 },
  { title: 'TARGETS', min: 16, max: 30 },
  {
    title: 'CALLS', min: 5, max: 9, right: true, optional: true,
  },
  {
    title: 'LAST CALL', min: 9, max: 9, optional: true,
  },
];
const TARGET_COLUMNS = [
  { title: 'NAME', min: 10, max: 32 },
  { title: 'KIND', min: 4, max: 13 },
  { title: 'STATE', min: 10, max: 10 },
  {
    title: 'ALLOW', min: 5, max: 5, right: true,
  },
  {
    title: 'BLOCK', min: 5, max: 5, right: true,
  },
  { title: 'DESCRIPTION', min: 11, max: 11 },
];
const FOOTERS = {
  projects: ['enter targets', 's start', 'x stop', 'l log', 'd doctor', '? help', 'q quit'],
  targets: ['enter settings', 'r reconnect', 'l log', 'esc back', '? help', 'q quit'],
  target: ['l log', 'esc back', '? help', 'q quit'],
  help: ['esc back', 'q quit'],
  typing: ['enter search', 'esc cancel'],
  // A question over a search being typed: only the quit question stands there, as Ctrl-C is the only key of a search
  // that asks one. Any key answers it, Ctrl-C yes too, and the search waits meanwhile.
  asked: ['y yes', 'ctrl-c yes', 'any other key no'],
};
const HELP = [
  ['Every screen', [
    ['enter', 'go in: the targets of a project, the settings of a target'],
    ['esc', 'go back'],
    ['up, k', 'move up'],
    ['down, j', 'move down'],
    ['pageup, pagedown', 'move by a page'],
    ['home, end', 'go to the first or the last'],
    ['l', 'the log of the project'],
    ['?', 'these keys'],
    ['q, ctrl-c', 'quit: the projects started on this screen stop, after a question'],
  ]],
  ['Projects', [['s', 'start the project'], ['x', 'stop the project'], ['d', 'doctor of the project']]],
  ['Targets of a project', [['r', 'reconnect the target']]],
  ['Log', [
    ['f', 'refused calls only, or every line'],
    ['/', 'search: type, then enter. Enter alone ends the search, esc keeps it as it was'],
    ['a', 'every project, or one'],
    ['space', 'hold the lines, or follow them'],
    ['*', 'marks a line that a session said and did not log'],
  ]],
];

const keyOf = (name) => name ?? PROJECT_DEFAULT;
const nameOf = (key) => (key === PROJECT_DEFAULT ? null : key);
const clamp = (value, low, high) => Math.max(low, Math.min(high, value));
const clean = (value) => sanitizeForTerminal(String(value));
const ascii = (value) => plainAscii(clean(value));
// The kind and the name of a target as one text: the key of a row of a valid file or of a session. An entry of a file
// that is not valid adds its place, as such entries can share a name or have none.
const rowKey = ({ kind, name }) => JSON.stringify([kind, name]);
const rawKey = ({ kind, name }, at) => JSON.stringify([kind, name, at]);

function placesOfText(text) {
  let places = 0;
  for (const sign of text) places += placesOf(sign);
  return places;
}

// The text cut to width places, the last of them an ellipsis when it is cut; a cut never leaves half of a wide sign.
function cut(text, width) {
  if (placesOfText(text) <= width) return text;
  let kept = '';
  let used = 0;
  for (const sign of text) {
    if (used + placesOf(sign) > width - 1) break;
    kept += sign;
    used += placesOf(sign);
  }
  return width < 1 ? '' : `${kept}${ELLIPSIS}`;
}

// The text in lines of at most width places: broken after the last space that fits, or inside a word longer than a
// line. A space at a break is left out.
function wrap(text, width) {
  const lines = [];
  let line = [];
  let used = 0;
  let space = -1;
  for (const sign of text) {
    if (used + placesOf(sign) > width && line.length > 0) {
      const at = sign === ' ' ? line.length : space;
      lines.push(line.slice(0, Math.max(at, 0) || line.length).join(''));
      line = at > 0 ? line.slice(at + 1) : [];
      used = placesOfText(line.join(''));
      space = -1;
      if (sign === ' ') continue;
    }
    if (sign === ' ') space = line.length;
    line.push(sign);
    used += placesOf(sign);
  }
  lines.push(line.join(''));
  return lines;
}

const paint = (text, code, color) => (color && code !== undefined && text !== '' ? `${CSI}${code}m${text}${CSI}0m` : text);

// One line of pieces { text, code }: each piece cut to the places that are left, coloured with color, the line ending
// at the first piece that was cut; the spaces at its end removed.
function render(pieces, columns, color) {
  let line = '';
  let room = columns;
  for (const { text, code } of pieces) {
    const kept = cut(text, room);
    line += paint(kept, code, color);
    room -= placesOfText(kept);
    if (kept !== text) break;
  }
  return line.trimEnd();
}

const padded = (text, width, right) => {
  const kept = cut(text, width);
  const room = ' '.repeat(width - placesOfText(kept));
  return right ? [{ text: room }, kept] : [kept, { text: room }];
};

// The widths of the columns of a table, and how many of them are shown: when all do not fit, the optional ones go.
// The last cell of a row counts for no width: it is never padded.
function layout(spec, rows, columns) {
  const texts = rows.map((cells) => cells.slice(0, -1).map((cell) => (cell.safe ? cell.text : ascii(cell.text))));
  const widths = spec.map((column, i) => clamp(Math.max(column.title.length, ...texts.map((t) => t[i]?.length ?? 0)), column.min, column.max));
  const total = 1 + widths.reduce((sum, w) => sum + w, 0) + GAP.length * (spec.length - 1);
  return { widths, count: total <= columns ? spec.length : spec.filter((column) => !column.optional).length };
}

// A row of a table after its mark: every cell but the last plain ASCII and padded to its column, the last one cleaned
// and cut at the end of the line. A cell is { text, safe, code }: safe for a text of this file, code its colour.
function tableLine(mark, cells, { widths, count }, spec, columns, color) {
  const shown = cells.slice(0, count);
  const pieces = [{ text: mark }];
  shown.forEach((cell, i) => {
    if (i > 0) pieces.push({ text: GAP });
    if (i === shown.length - 1) {
      pieces.push({ text: cell.safe ? cell.text : clean(cell.text), code: cell.code });
      return;
    }
    const [first, second] = padded(cell.safe ? cell.text : ascii(cell.text), widths[i], spec[i].right);
    pieces.push(...[first, second].map((piece) => (typeof piece === 'string' ? { text: piece, code: cell.code } : piece)));
  });
  return render(pieces, columns, color);
}

const titleCells = (spec) => spec.map((column) => ({ text: column.title, safe: true }));

// The list around the selected row: that row in the middle, unless the list starts or ends there.
function around(list, selected, height) {
  const top = clamp(selected - Math.floor(height / 2), 0, Math.max(0, list.length - height));
  return { top, items: list.slice(top, top + height) };
}

function titleLine(left, right, columns) {
  const head = cut(` ksproxy${left === '' ? '' : `  ${left}`}`, columns);
  const tail = cut(right, Math.max(0, columns - placesOfText(head) - 2));
  return `${head}${' '.repeat(columns - placesOfText(head) - placesOfText(tail))}${tail}`.trimEnd();
}

// The keys of a screen: the last two always, the others from the first while they fit.
function footerLine(items, columns) {
  const tail = items.slice(-2);
  const kept = [];
  for (const item of items.slice(0, -2)) {
    if (placesOfText(` ${[...kept, item, ...tail].join('   ')}`) <= columns) kept.push(item);
  }
  return cut(` ${[...kept, ...tail].join('   ')}`, columns);
}

// The whole screen: the title, the lines that stay, the body, the message and the keys; exactly rows lines.
function frame({ columns, rows }, {
  left = '', right = '', fixed = [], body, message, footer,
}) {
  const lines = [titleLine(left, right, columns), ...fixed, ...body.slice(0, rows - 3 - fixed.length)];
  while (lines.length < rows - 2) lines.push('');
  lines.push(message === null ? '' : cut(` ${clean(message)}`, columns), footerLine(footer, columns));
  return lines;
}

const note = (text, columns) => wrap(clean(text), columns - 1).map((piece) => ` ${piece}`.trimEnd());

// A name and its value: the name in its column, the value cleaned and wrapped after it.
function pair(name, value, columns) {
  const head = ` ${cut(name, NAME_WIDTH).padEnd(NAME_WIDTH)}${GAP}`;
  return wrap(clean(value), columns - head.length).map((piece, i) => `${i === 0 ? head : ' '.repeat(head.length)}${piece}`.trimEnd());
}

const indented = (texts, columns) => texts.flatMap((text) => wrap(clean(text), columns - 3).map((piece) => `   ${piece}`.trimEnd()));

// The keys of the projects, and of the target rows of the project of a key.
const projectKeys = (state) => state.projects.map((project) => keyOf(project.name));

// The rows of the targets of a project: each target of its inventory file with the TargetView of its session, then
// the targets that only the session has. { key, kind, name, item, live }, item a Target of readProjects or null. A
// project that is no longer in the list has no rows.
function targetRows(state, key) {
  const project = state.projects.find((p) => keyOf(p.name) === key);
  if (project === undefined) return [];
  const live = new Map();
  for (const target of state.sessions.get(key)?.targets ?? []) {
    if (!live.has(rowKey(target))) live.set(rowKey(target), target);
  }
  const rows = project.targets.map((item, at) => ({
    key: item.target === null ? rawKey(item, at) : rowKey(item), kind: item.kind, name: item.name, item, live: live.get(rowKey(item)) ?? null,
  }));
  const inFile = new Set(rows.map(rowKey));
  const extra = [...live.values()].filter((target) => !inFile.has(rowKey(target))).map((target) => ({
    key: rowKey(target), kind: target.kind, name: target.name, item: null, live: target,
  }));
  return [...rows, ...extra];
}

const targetKeys = (state) => targetRows(state, state.project).map((row) => row.key);

// The place of a selection in a list of keys: where its key is, else its old place, within the list.
function indexOfKey(keys, chosen) {
  const found = keys.indexOf(chosen.key);
  return found === -1 ? clamp(chosen.at, 0, Math.max(0, keys.length - 1)) : found;
}

function resolve(keys, chosen) {
  const at = indexOfKey(keys, chosen);
  return { key: keys[at] ?? null, at };
}

export function initialState() {
  return {
    screen: 'projects',
    trail: [],
    projects: [],
    problem: null,
    sessions: new Map(),
    entries: [],
    said: [],
    message: null,
    size: { columns: 80, rows: 24 },
    chosen: { project: { key: null, at: 0 }, target: { key: null, at: 0 } },
    project: null,
    target: null,
    scroll: 0,
    helpScroll: 0,
    log: {
      project: null, all: false, refused: false, search: '', typing: null, held: null, back: 0,
    },
  };
}

// The state with the data given: any of projects and problem (as readProjects gives them), sessions (a list of the
// Views of sessionView, which takes the place of the ones before), entries (the Items of followLogs), said, message and
// size. What is not given stays. The selected project and target keep their row when rows move, and take the row at
// their place when theirs is gone.
export function putData(state, data) {
  const next = { ...state };
  for (const name of ['projects', 'problem', 'entries', 'said', 'message', 'size']) {
    if (Object.hasOwn(data, name)) next[name] = data[name];
  }
  if (Object.hasOwn(data, 'sessions')) next.sessions = new Map([...data.sessions].map((v) => [keyOf(v.project), v]));
  next.chosen = { project: resolve(projectKeys(next), next.chosen.project), target: resolve(targetKeys(next), next.chosen.target) };
  return next;
}

// The text of the targets of a project: how many in each state while its session runs, else how many it has.
function targetCount(project, session) {
  const live = session?.targets ?? [];
  if (live.length === 0) return String(project.targets.length);
  const counts = STATES.map((state) => [state, live.filter((target) => target.state === state).length])
    .filter(([, count]) => count > 0).map(([state, count]) => `${count} ${state}`);
  const other = live.filter((target) => !STATES.includes(target.state)).length;
  if (other > 0) counts.push(`${other} other`);
  if (session.moreTargets > 0) counts.push(`${session.moreTargets} more`);
  return counts.join(', ');
}

const wordCell = (word) => ({ text: word, safe: KNOWN_WORDS.has(word) });

// The cells of a project: its name, the word of its session, then its error, or its targets, calls and last call.
function projectCells(state, project) {
  const session = state.sessions.get(keyOf(project.name));
  const cells = [{ text: keyOf(project.name) }, wordCell(session?.word ?? '')];
  if (project.error !== null) return [...cells, { text: project.error }];
  const called = session !== undefined && (session.calls > 0 || session.lastCall !== null);
  return [...cells, { text: targetCount(project, session), safe: true }, { text: called ? session.calls : '' },
    { text: called && session.lastCall !== null ? clock(session.lastCall) : '' }];
}

function projectsScreen(state, size, color) {
  const rows = state.projects.map((project) => projectCells(state, project));
  const shape = layout(PROJECT_COLUMNS, rows, size.columns);
  const selected = indexOfKey(projectKeys(state), state.chosen.project);
  const { top, items } = around(rows, selected, size.rows - 4);
  const running = state.projects.filter((project) => RUNNING.has(state.sessions.get(keyOf(project.name))?.word)).length;
  const count = state.projects.length;
  return frame(size, {
    right: `${count} project${count === 1 ? '' : 's'}, ${running} running`,
    fixed: [tableLine(' ', titleCells(PROJECT_COLUMNS), shape, PROJECT_COLUMNS, size.columns, color)],
    body: count === 0 ? [cut(` ${NO_PROJECTS}`, size.columns)]
      : items.map((cells, i) => tableLine(top + i === selected ? '>' : ' ', cells, shape, PROJECT_COLUMNS, size.columns, color)),
    message: state.message ?? state.problem,
    footer: FOOTERS.projects,
  });
}

// The cell of the state of a target, in the colour of its status.
function stateCell(live) {
  if (live === null) return { text: '' };
  return { text: live.state, code: Object.hasOwn(STATE_STATUS, live.state) ? statusColor(STATE_STATUS[live.state]) : undefined };
}

function ruleCounts(row) {
  const rules = row.item === null ? null : rulesOf(row.item);
  if (rules === null) return [{ text: '-', safe: true }, { text: '-', safe: true }];
  return [{ text: row.item.target.allow === 'any' ? 'any' : String(rules.allow.length) }, { text: String(rules.block.length) }];
}

const projectOf = (state) => state.projects.find((project) => keyOf(project.name) === state.project);
const wordOf = (state) => clean(state.sessions.get(state.project)?.word ?? '');

// The lines above the targets: the error of the inventory, or that the project is gone, at most ERROR_LINES of them;
// an error that is longer ends with an ellipsis.
function errorLines(state, columns) {
  const project = projectOf(state);
  const error = project === undefined ? GONE_PROJECT : project.error;
  if (error === null) return [];
  const lines = note(error, columns);
  if (lines.length <= ERROR_LINES) return lines;
  return [...lines.slice(0, ERROR_LINES - 1), cut(`${lines[ERROR_LINES - 1]}${ELLIPSIS}`, columns)];
}

// The description of the Target of a row, or an empty text: none for a row without one, an entry of a file that is not
// valid, or a description that is no text.
function descriptionOf(item) {
  const description = item?.target?.description;
  return typeof description === 'string' ? description : '';
}

function targetsScreen(state, size, color) {
  const rows = targetRows(state, state.project);
  const cells = rows.map((row) => [{ text: row.name ?? '-' }, { text: row.kind }, stateCell(row.live), ...ruleCounts(row),
    { text: descriptionOf(row.item) }]);
  const shape = layout(TARGET_COLUMNS, cells, size.columns);
  const fixed = [...errorLines(state, size.columns), tableLine(' ', titleCells(TARGET_COLUMNS), shape, TARGET_COLUMNS, size.columns, color)];
  const selected = indexOfKey(rows.map((row) => row.key), state.chosen.target);
  const { top, items } = around(cells, selected, size.rows - 3 - fixed.length);
  return frame(size, {
    left: ascii(state.project),
    right: wordOf(state),
    fixed,
    body: items.map((row, i) => tableLine(top + i === selected ? '>' : ' ', row, shape, TARGET_COLUMNS, size.columns, color)),
    message: state.message,
    footer: FOOTERS.targets,
  });
}

// The lines of the screen of one target, in sections apart by an empty line: what it is when it is no target of a
// valid file, the word of its state, the sentence of other rules, its fields and its rules whole. The state is its word
// only, never a reason, and no warning of ksproxy check is shown: a reason or a warning can name the host, a port or a
// file of the target, and the screens show no connection. The row is found by its key, else by its kind and name, as
// when the file became valid or not valid while it was shown.
function targetLines(state, columns) {
  const rows = targetRows(state, state.project);
  const { key, kind, name } = state.target;
  const row = rows.find((r) => r.key === key) ?? rows.find((r) => r.kind === kind && r.name === name);
  if (row === undefined) return note(GONE, columns);
  const sections = [];
  if (row.item === null) sections.push(note(ONLY_SESSION, columns));
  else if (row.item.target === null) sections.push(note(`${NOT_VALID}${projectOf(state).error}`, columns));
  if (row.live !== null) sections.push(pair('state', row.live.state, columns));
  if (row.live?.otherRules === true) sections.push(note(OTHER_RULES, columns));
  if (row.item !== null) {
    sections.push(fieldsOf(row.item).flatMap(({ name, value }) => pair(ascii(name), value, columns)));
    const rules = rulesOf(row.item);
    const section = (title, list) => (list.length === 0 ? [` ${title}: none`] : [` ${title}`, ...indented(list, columns)]);
    if (rules !== null) sections.push([...section('allow', rules.allow), ...section('block', rules.block)]);
  }
  return sections.flatMap((lines, i) => (i === 0 ? lines : ['', ...lines]));
}

function helpLines(columns) {
  return HELP.flatMap(([title, keys], i) => [...(i === 0 ? [] : ['']), ` ${title}`, ...keys.flatMap(([key, text]) => pair(key, text, columns))]);
}

// A screen of lines that scroll: from scroll on, within the end.
const scrolled = (lines, scroll, height) => lines.slice(clamp(scroll, 0, Math.max(0, lines.length - height))).slice(0, height);

function targetScreen(state, size) {
  const { kind, name } = state.target;
  return frame(size, {
    left: `${ascii(state.project)} / ${ascii(kind)} ${ascii(name ?? '-')}`,
    right: wordOf(state),
    body: scrolled(targetLines(state, size.columns), state.scroll, size.rows - 3),
    message: state.message,
    footer: FOOTERS.target,
  });
}

function helpScreen(state, size) {
  return frame(size, {
    left: 'keys', body: scrolled(helpLines(size.columns), state.helpScroll, size.rows - 3), message: state.message, footer: FOOTERS.help,
  });
}

// What fn gives, or null when it throws: a log entry of the wrong shape gives no line.
function attempt(fn) {
  try {
    return fn();
  } catch {
    return null;
  }
}

// The lines of the log, newest first, at most need of them: the entries and the said lines of the project, or of every
// project, held or as they come, that pass refused only and the search. An entry is the line of ksproxy log, by
// makeLogPrinter of src/log-format.js with the names of the targets and of the ports of the owner of the inventory
// files; a said line has a mark. rulesOf(project) gives the ruleText of a project for its printer (ruleShown of
// src/audit.js), when given.
function logRows(state, need, { columns, color, rulesOf }) {
  const { log } = state;
  const source = log.held ?? { entries: state.entries, said: state.said };
  const search = log.search.toLowerCase();
  const printers = new Map();
  const printerOf = (owner) => {
    if (!printers.has(owner)) {
      const printer = makeLogPrinter({
        format: DEFAULT_FORMAT, project: nameOf(owner), several: log.all, verbose: true, ruleText: rulesOf?.(nameOf(owner)),
      });
      printer.setNames(state.projects.filter((p) => log.all || keyOf(p.name) === owner)
        .flatMap((p) => [...p.targets.map((t) => t.name), ...p.ports].map((target) => ({ project: p.name, target }))));
      printers.set(owner, printer);
    }
    return printers.get(owner);
  };
  const shows = (owner) => log.all || owner === log.project;
  const entryLine = ({ project, entry: written }) => {
    const owner = keyOf(project);
    if (!shows(owner) || (log.refused && !(isCall(written) && written.decision === 'refused'))) return null;
    const entry = bare(written);
    const whole = attempt(() => printerOf(owner).line(entry, { width: WHOLE_LINE }));
    if (whole === null || !whole.toLowerCase().includes(search)) return null;
    return `  ${printerOf(owner).line(entry, { width: columns - 2, color })}`;
  };
  const saidLine = (said) => {
    const owner = keyOf(said.project);
    if (!shows(owner) || log.refused) return null;
    const whole = attempt(() => printerOf(owner).said({
      ts: said.time, kind: said.kind, target: said.target, text: said.text,
    }));
    if (whole === null || !whole.toLowerCase().includes(search)) return null;
    return `* ${cut(whole, columns - 2)}`;
  };
  const found = [];
  let i = source.entries.length - 1;
  let j = source.said.length - 1;
  while (found.length < need && (i >= 0 || j >= 0)) {
    const takeSaid = j >= 0 && (i < 0 || source.said[j].time > source.entries[i].time);
    const line = takeSaid ? saidLine(source.said[j]) : entryLine(source.entries[i]);
    if (takeSaid) j -= 1;
    else i -= 1;
    if (line !== null) found.push(line);
  }
  return found;
}

// The keys while a search is typed: those of the search, or those of a question that stands over it.
const typingFooter = (state) => (state.message === null ? FOOTERS.typing : FOOTERS.asked);

function logScreen(state, size, color, rulesOf) {
  const { log } = state;
  const height = size.rows - 3;
  const found = logRows(state, height + log.back, { columns: size.columns, color, rulesOf });
  // The newest line is at the top; back is how many lines the view has moved down, toward the older ones.
  const top = Math.min(log.back, Math.max(0, found.length - height));
  const flags = [log.held === null ? 'following' : 'held', ...(log.refused ? ['refused only'] : []), ...(log.search === '' ? [] : [`search: ${clean(log.search)}`])];
  const typing = log.typing !== null;
  return frame(size, {
    left: `log of ${log.all ? 'all projects' : ascii(log.project)}`,
    right: flags.join(', '),
    body: found.length === 0 ? [` ${log.refused || log.search !== '' ? NO_MATCH : NO_LINES}`] : found.slice(top, top + height),
    // A question of the main loop stands in the place of the search being typed, so that it is seen, and the keys say
    // how to answer it.
    message: state.message ?? (typing ? `search: ${log.typing}` : null),
    footer: typing ? typingFooter(state) : [log.refused ? 'f all lines' : 'f refused only', '/ search', log.all ? 'a one project' : 'a all projects',
      log.held === null ? 'space hold' : 'space follow', 'esc back', '? help', 'q quit'],
  });
}

const SCREENS = {
  projects: projectsScreen, targets: targetsScreen, target: targetScreen, log: logScreen, help: helpScreen,
};

// Whether a size shows the screens, with their message line: at least MIN_COLUMNS and MIN_ROWS.
export const fits = ({ columns, rows }) => columns >= MIN_COLUMNS && rows >= MIN_ROWS;

// The lines of the screen of the state: exactly rows lines of at most columns places. Under MIN_COLUMNS or MIN_ROWS,
// only TOO_SMALL. rulesOf(project), when given, gives the function that finds the text of the rule of a call of that
// project (ruleLookup of src/rules-history.js), for the lines of the log.
export function view(state, {
  columns, rows, color, rulesOf,
}) {
  if (!fits({ columns, rows })) {
    const lines = columns < 1 ? [] : wrap(TOO_SMALL, columns);
    return Array.from({ length: Math.max(0, rows) }, (_, i) => lines[i] ?? '');
  }
  return SCREENS[state.screen](state, { columns, rows }, color === true, rulesOf);
}

// To a screen: the screen of now is put on the trail. Help is left, never kept in the trail, when another screen is
// opened from it, and opening the screen under help goes back to it. Any other screen opens only one after it in the
// order projects, targets, one target, log, or help: so a screen is in the trail at most once, and it holds at most
// four.
function visit(state, screen, changes = {}) {
  const from = state.screen === 'help' && screen !== 'help' ? back(state) : state;
  if (from.screen === screen) return { ...from, ...changes };
  return {
    ...from, ...changes, screen, trail: [...from.trail, from.screen],
  };
}

function back(state) {
  if (state.trail.length === 0) return state;
  return { ...state, screen: state.trail.at(-1), trail: state.trail.slice(0, -1) };
}

const withLog = (state, changes) => ({ ...state, log: { ...state.log, ...changes } });

function selectedProject(state) {
  const keys = projectKeys(state);
  return keys.length === 0 ? null : keys[indexOfKey(keys, state.chosen.project)];
}

// The log of the project of the screen, or of the screen under help: back to the log as it was from help over it.
function openLog(state) {
  const under = state.screen === 'help' ? state.trail.at(-1) : state.screen;
  if (under === 'log') return visit(state, 'log');
  const project = under === 'projects' ? selectedProject(state) : state.project;
  return visit(state, 'log', {
    log: {
      ...state.log, project, all: project === null, held: null, back: 0,
    },
  });
}

function enter(state) {
  if (state.screen === 'projects') {
    const project = selectedProject(state);
    if (project === null) return state;
    const target = resolve(targetRows(state, project).map((row) => row.key), { key: null, at: 0 });
    return visit(state, 'targets', { project, chosen: { ...state.chosen, target } });
  }
  const row = state.screen === 'targets' ? selectedRow(state) : undefined;
  if (row === undefined) return state;
  return visit(state, 'target', { target: { kind: row.kind, name: row.name, key: row.key }, scroll: 0 });
}

// The selected row of the targets of the project, undefined when it has none.
function selectedRow(state) {
  const rows = targetRows(state, state.project);
  return rows[indexOfKey(rows.map((row) => row.key), state.chosen.target)];
}

const MOVES = new Set(['up', 'k', 'down', 'j', 'pageup', 'pagedown', 'home', 'end']);

// How far a key moves: one row, a page, or to the first or the last.
function step(key, page) {
  if (key === 'up' || key === 'k') return -1;
  if (key === 'down' || key === 'j') return 1;
  if (key === 'pageup') return -page;
  if (key === 'pagedown') return page;
  return key === 'home' ? -Infinity : Infinity;
}

// The selection moved by delta rows within the list; the same state when it does not move.
function select(state, which, keys, delta) {
  const now = indexOfKey(keys, state.chosen[which]);
  const at = clamp(now + delta, 0, Math.max(0, keys.length - 1));
  if (at === now) return state;
  return { ...state, chosen: { ...state.chosen, [which]: { key: keys[at], at } } };
}

// The lines that a screen that scrolls shows at the size of putData: never fewer than one.
const bodyHeight = (state) => Math.max(1, state.size.rows - 3);

// A page: the rows of a list under its header, and on the targets under the lines of the error too, or the lines of a
// screen that scrolls. Never less than one.
function pageOf(state) {
  const { columns, rows } = state.size;
  if (state.screen === 'projects') return Math.max(1, rows - 4);
  if (state.screen === 'targets') return Math.max(1, rows - 4 - errorLines(state, columns).length);
  return bodyHeight(state);
}

// Down in the log, toward its older lines, by delta lines, within its lines (up is a negative delta); the same state when
// that does not move it. A move away from the newest line while it follows holds what is shown.
function scrollLog(state, delta) {
  const total = logRows(state, Infinity, { columns: state.size.columns, color: false }).length;
  const back = clamp(state.log.back + delta, 0, Math.max(0, total - bodyHeight(state)));
  if (back === state.log.back) return state;
  return withLog(state, { back, held: state.log.held ?? { entries: state.entries, said: state.said } });
}

function move(state, key) {
  const delta = step(key, pageOf(state));
  if (state.screen === 'projects') return select(state, 'project', projectKeys(state), delta);
  if (state.screen === 'targets') return select(state, 'target', targetKeys(state), delta);
  if (state.screen === 'log') return scrollLog(state, delta);
  // Help and the screen of one target scroll each on its own, so a target is where it was after help.
  const field = state.screen === 'help' ? 'helpScroll' : 'scroll';
  const lines = state.screen === 'help' ? helpLines(state.size.columns) : targetLines(state, state.size.columns);
  const scroll = clamp(state[field] + delta, 0, Math.max(0, lines.length - bodyHeight(state)));
  return scroll === state[field] ? state : { ...state, [field]: scroll };
}

// A key while the search is typed: a sign or a space is added, backspace takes the last sign, enter searches, esc
// leaves the search as it was. Every other key does nothing there, q too.
function typed(state, key) {
  const { typing } = state.log;
  if (key === 'enter') return withLog(state, { search: typing, typing: null, back: 0 });
  if (key === 'esc') return withLog(state, { typing: null });
  if (key === 'backspace') return typing === '' ? state : withLog(state, { typing: [...typing].slice(0, -1).join('') });
  const sign = key === 'space' ? ' ' : key;
  if ([...sign].length !== 1 || [...typing].length >= MAX_SEARCH) return state;
  return withLog(state, { typing: typing + sign });
}

// The keys that only one screen has.
function ownKey(state, key) {
  if (state.screen === 'projects' && Object.hasOwn(ACTIONS, key)) {
    const project = selectedProject(state);
    return project === null ? null : { type: ACTIONS[key], project: nameOf(project) };
  }
  if (state.screen === 'targets' && key === 'r') {
    const row = selectedRow(state);
    if (row === undefined || row.name === null) return null;
    return {
      type: 'reconnect', project: nameOf(state.project), kind: row.kind, target: row.name,
    };
  }
  return null;
}

function logKey(state, key) {
  const { log } = state;
  if (key === 'f') return withLog(state, { refused: !log.refused, back: 0 });
  if (key === '/') return withLog(state, { typing: '' });
  if (key === 'a') return log.project === null ? state : withLog(state, { all: !log.all, back: 0 });
  if (key === 'space') return withLog(state, log.held === null ? { held: { entries: state.entries, said: state.said } } : { held: null, back: 0 });
  return state;
}

// The next state for a key and at most one action. Every key clears the message; a key that changes nothing else gives
// the same state. ctrl-c and q quit, also while a search is typed for ctrl-c.
export function reduce(state, key) {
  const s = state.message === null ? state : { ...state, message: null };
  const none = (next) => ({ state: next, action: null });
  if (key === 'ctrl-c') return { state: s, action: { type: 'quit', key } };
  if (s.screen === 'log' && s.log.typing !== null) return none(typed(s, key));
  if (key === 'q') return { state: s, action: { type: 'quit', key } };
  if (key === '?') return none(s.screen === 'help' ? back(s) : visit(s, 'help', { helpScroll: 0 }));
  if (key === 'l') return none(s.screen === 'log' ? s : openLog(s));
  if (key === 'esc') return none(back(s));
  if (key === 'enter') return none(enter(s));
  if (MOVES.has(key)) return none(move(s, key));
  if (s.screen === 'log') return none(logKey(s, key));
  return { state: s, action: ownKey(s, key) };
}
