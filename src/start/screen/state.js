import { sanitizeForTerminal } from '../../log/audit.js';
import { idOf } from '../../log/log-format.js';
import { sayText } from '../../texts/say.js';

// What the screen of ksproxy start --interactive knows and what its keys do to it: the targets of the table, the rows of the
// log (the last KEPT_ROWS), the selection, the search and the boxes. Pure: no terminal and no timer; view.js draws it.
// Every text that comes in from a target, a server or the agent is cleaned here, by sanitizeForTerminal, before it is kept.

export const KEPT_ROWS = 5000;
const OPENING = 'OPENING';
// The row between the earlier rows and the rows of this run: view.js fills it to the width.
const MARKER = { id: 'marker', marker: true, text: sayText('screenMarker') };
const STATUS_OF = {
  target_opening: OPENING, target_reconnect: OPENING, target_up: 'UP', target_recovered: 'UP', target_skipped: 'SKIPPED', target_down: 'DOWN',
};
// The statuses that a WARN or a REVIEW line may still stand for: a target that has no word beyond opening yet.
const UNSETTLED = new Set([undefined, OPENING]);

const clean = (text) => sanitizeForTerminal(String(text ?? ''));

// The key of a target: its project (null for the default) and its name.
const keyOf = (project, name) => JSON.stringify([project ?? null, name]);

// The targets with this status: what the header and the line under the list count.
export const countStatus = (targets, status) => targets.filter((target) => target.status === status).length;

// The counts of the header, such as "4 targets: 3 up, 1 down".
export function summaryOf(targets) {
  const count = (status) => countStatus(targets, status);
  const parts = [
    [count('UP'), (n) => sayText('summaryUp', { n })], [count('DOWN'), (n) => sayText('screenDown', { n })],
    [count('SKIPPED'), (n) => sayText('summarySkipped', { n })], [count('WARN'), (n) => sayText('summaryWarned', { n })],
    [count(OPENING), (n) => sayText('screenOpening', { n })],
  ].filter(([number]) => number > 0).map(([number, say]) => say(number));
  const n = targets.length;
  return parts.length === 0 ? sayText('screenTargets', { n }) : sayText('summaryTargets', { n, parts: parts.join(', ') });
}

// A new state. label is what the header says of the project: its name, or the count of projects.
export function makeState({ label, color = false }) {
  const s = {
    label,
    // Whether the statuses, as plain start writes them, and the keys of the keys bar are in colour (no NO_COLOR, no TERM=dumb).
    color,
    targets: [],
    byKey: new Map(),
    rows: [],
    // What the key h put above the rows: { rows, sel, follow } with the selection of before, or null while it shows none.
    history: null,
    // True for one window after h: the marker line goes to the middle of it.
    center: false,
    focus: 'log',
    tableSel: 0,
    // The id of the selected row of the log; null follows the newest one.
    sel: null,
    top: 0,
    follow: true,
    fresh: 0,
    hideTable: false,
    search: { text: '', editing: false },
    // The one thing that takes the keys: null, or { type: 'search' | 'confirm' | 'box' | 'prompt', ... }.
    mode: null,
    // A line for the bottom bar, until the next key.
    note: '',
  };

  const all = () => (s.history === null ? s.rows : [...s.history.rows, MARKER, ...s.rows]);
  // The rows that the log shows now: all, or those that hold the text searched for, in any case, over the whole row. The
  // marker line shows in a search too.
  const visible = () => {
    const text = s.search.text.toLowerCase();
    return text === '' ? all() : all().filter((row) => row.marker || row.text.toLowerCase().includes(text));
  };
  const counted = (list) => list.filter((row) => !row.marker).length;
  const ownRow = (row) => ({ ...row, text: clean(String(row.text ?? '').replace(/\n/g, ' ')) });
  const indexOfSel = (list) => {
    if (s.sel === null) return list.length - 1;
    const at = list.findIndex((row) => row.id === s.sel);
    return at === -1 ? list.length - 1 : at;
  };

  const api = {
    s,
    visible,
    // The targets that start chose, { project, target, kind, description }: each key once.
    setTargets(list) {
      for (const item of list) {
        const key = keyOf(item.project, item.target);
        if (s.byKey.has(key)) continue;
        const target = {
          key, project: item.project ?? null, name: clean(item.target), kind: clean(item.kind), description: clean(item.description), status: undefined, text: '', count: '', reason: '',
        };
        s.byKey.set(key, target);
        s.targets.push(target);
      }
    },
    // What an entry of a target says to the table: the status, and the texts of the last column.
    applyEntry(entry, project) {
      if (typeof entry.target !== 'string' || entry.event === undefined) return;
      const key = keyOf(project, entry.target);
      let target = s.byKey.get(key);
      if (target === undefined) {
        if (!Object.hasOwn(STATUS_OF, entry.event) && entry.event !== 'target_warn' && entry.event !== 'target_review') return;
        api.setTargets([{ project, target: entry.target, kind: entry.kind ?? '', description: '' }]);
        target = s.byKey.get(key);
      }
      const message = clean(entry.message);
      if (Object.hasOwn(STATUS_OF, entry.event)) {
        target.status = STATUS_OF[entry.event];
        if (entry.event === 'target_up' || entry.event === 'target_recovered') {
          if (typeof entry.count === 'string') target.count = clean(entry.count);
          target.text = '';
          target.reason = '';
        } else if (entry.event === 'target_opening' || entry.event === 'target_reconnect') {
          target.text = '';
        } else {
          target.reason = message;
          if (entry.event === 'target_skipped') target.text = message;
        }
      } else if (entry.event === 'target_warn' || entry.event === 'target_review') {
        if (UNSETTLED.has(target.status)) {
          if (entry.event === 'target_warn') target.status = 'WARN';
          target.text = message;
        }
      }
    },
    // A row of the log: { id, text, entry?, said?, project }. A row that is kept already (its id) is changed in place.
    addRow(row) {
      const own = ownRow(row);
      const at = s.rows.findIndex((kept) => kept.id === own.id);
      if (at !== -1) {
        s.rows[at] = { ...s.rows[at], ...own };
        return;
      }
      s.rows.push(own);
      if (s.rows.length > KEPT_ROWS) s.rows.shift();
      const text = s.search.text.toLowerCase();
      if (!s.follow && (text === '' || own.text.toLowerCase().includes(text))) s.fresh += 1;
    },
    // The row with this id, or undefined.
    rowOf: (id) => all().find((row) => row.id === id),
    // Puts earlier rows above the rows, apart from them, so that they push none of this run out; the selection goes to the
    // marker line between the two.
    showHistory(rows) {
      s.history = {
        rows: rows.map(ownRow), sel: s.sel, follow: s.follow, top: s.top,
      };
      s.sel = MARKER.id;
      s.follow = false;
      s.center = true;
    },
    // Takes them away. A selection on one of them, or on the marker, goes back to what it was before, with the window; any
    // other stays where it is in the window, which loses the rows that went.
    hideHistory() {
      const {
        rows, sel, follow, top,
      } = s.history;
      const shown = visible().length;
      s.history = null;
      s.center = false;
      if (s.sel !== MARKER.id && !rows.some((row) => row.id === s.sel)) {
        s.top = Math.max(0, s.top - (shown - visible().length));
        return;
      }
      s.top = top;
      s.sel = sel;
      s.follow = follow;
      if (follow) s.fresh = 0;
    },
    // Follow on: the selection goes to the newest row. Off: the view stays where it is.
    setFollow(on) {
      s.follow = on;
      if (on) {
        s.sel = null;
        s.fresh = 0;
      } else if (s.sel === null) {
        s.sel = visible().at(-1)?.id ?? null;
      }
    },
    // Moves the selection of the log by delta rows; going up pauses the following.
    moveLog(delta) {
      const list = visible();
      if (list.length === 0) return;
      const to = Math.max(0, Math.min(list.length - 1, indexOfSel(list) + delta));
      s.sel = list[to].id;
      if (delta < 0) s.follow = false;
      if (to === list.length - 1 && s.follow) s.sel = null;
    },
    moveTable(delta) {
      s.tableSel = Math.max(0, Math.min(s.targets.length - 1, s.tableSel + delta));
    },
    selectedRow() {
      const list = visible();
      return list[indexOfSel(list)];
    },
    selectedTarget: () => s.targets[s.tableSel],
    // Selects the newest row, in the list that the log shows now, whose id (the first characters of its callId) starts with
    // these characters; false when none does.
    selectIdStart(start) {
      const row = visible().findLast((one) => idOf(one.entry) !== '' && idOf(one.entry).startsWith(start));
      if (row === undefined) return false;
      s.sel = row.id;
      s.follow = false;
      return true;
    },
    // The text of the divider under the log.
    dividerText() {
      if (s.search.text !== '') return sayText('screenSearch', { text: s.search.text, shown: counted(visible()), all: counted(all()) });
      if (s.follow) return sayText('screenFollowing');
      return sayText('screenPaused', { n: s.fresh });
    },
    // The first row of the log to show for a window of h rows: the window follows the end while following, else keeps the
    // selection in view.
    windowFor(h) {
      const list = visible();
      const last = Math.max(0, list.length - h);
      if (s.center) {
        s.top = Math.max(0, Math.min(last, indexOfSel(list) - Math.floor(h / 2)));
        s.center = false;
      }
      if (s.follow || s.sel === null) s.top = last;
      else {
        const at = indexOfSel(list);
        if (at < s.top) s.top = at;
        if (at >= s.top + h) s.top = at - h + 1;
        s.top = Math.max(0, Math.min(last, s.top));
      }
      return { list, top: s.top, at: indexOfSel(list) };
    },
    focusNext() {
      if (s.hideTable) return;
      s.focus = s.focus === 'log' ? 'table' : 'log';
    },
    toggleTable() {
      s.hideTable = !s.hideTable;
      if (s.hideTable) s.focus = 'log';
    },
  };
  return api;
}
