// The one log table, with its search, filters and button. Overview, Logs and the screen of a target use these functions,
// so the three tables are the same: the cells come finished in the log lines (src/web/state.js made them with logFields
// of src/log/audit.js, the line of ksproxy log, column for column), and only the columns shown differ. The search, the filter
// and Pause are icons (icons.js); each has its name for a screen reader and its tooltip.

import { dropdown } from './dropdown.js';
import { icon, kindOf } from './icons.js';
import { rowKey } from './store.js';
import { WORDS } from './words.js';

export const ALL_COLUMNS = ['time', 'kind', 'name', 'status', 'duration', 'command'];
// The target screen shows no kind and no name: the screen says which target it is.
export const TARGET_COLUMNS = ['time', 'status', 'duration', 'command'];

const MONTHS = new Intl.DateTimeFormat('en-GB', { day: 'numeric', month: 'short' });

// A day as this machine reads it: 15 Dec, with the year (15 Dec 2025) only when it is not the year of now.
export const dayOf = (d, now) => `${MONTHS.format(d)}${d.getFullYear() === new Date(now).getFullYear() ? '' : ` ${d.getFullYear()}`}`;

// The Time cell of a line: its time, and, when the line is not from today (this machine's day of now), the day before it, so
// that a list that crosses midnight does not read 00:12, 00:05, 23:58 with no date: 16 Dec 23:58:07. A line whose ms is no
// finite number has only its time.
export function timeOf(line, now) {
  if (typeof line.ms !== 'number' || !Number.isFinite(line.ms)) return line.time;
  const d = new Date(line.ms);
  const today = new Date(now);
  const same = d.getFullYear() === today.getFullYear() && d.getMonth() === today.getMonth() && d.getDate() === today.getDate();
  return same ? line.time : `${dayOf(d, now)} ${line.time}`;
}

const haystack = (row) => [row.time, row.kind, row.name, row.status, row.duration, row.command].join(' ').toLowerCase();

// The rows that pass the search and the filters, and, for the screen of a target, only the calls of that target
// ({ project, kind, name }). The search is a search for plain text: a sign of a regular expression is only a sign.
export function shownRows(rows, ui, scope = null) {
  const query = ui.search.logs.toLowerCase();
  const { project, name, status } = ui.filters;
  return rows.filter((row) => (scope === null || (row.project === scope.project && row.kind === scope.kind && row.target === scope.name))
    && (project === '' || row.project === project)
    && (name === '' || row.name === name)
    && (status === '' || row.status === status)
    && (query === '' || haystack(row).includes(query)));
}

// The kind of a line: its icon and its short label, with the full name of the kind as the tooltip and the name for a screen
// reader (role img: a name on a plain span is not read, on an image it is). The label -- (no target) has no icon.
export function kindTag(label, className = 'kindtag', like = undefined) {
  if (label === '--') return label;
  const { icon: name, name: full } = kindOf(label, like);
  return ['span', { class: className, title: full, role: 'img', 'aria-label': full }, icon(name), ['span', {}, label]];
}

// One row: a node that stays the same while its line stays, found again by its key.
function rowTree(row, columns, selected, now, likeOf) {
  const key = rowKey(row);
  return ['tr', {
    key, class: key === selected ? 'sel' : null, 'data-act': 'row', 'data-key': key, tabindex: 0,
  }, ...columns.map((name) => ['td', {
    class: name === 'status' && row.color !== null ? `status ${row.color}` : name,
  }, name === 'kind' ? kindTag(row.kind, undefined, likeOf(row)) : (name === 'time' ? timeOf(row, now) : row[name])])];
}

// The width of the two columns that grow with their text, in characters of the mono font; the others have none here.
const widthOf = (name, nameWidth, timeWidth) => {
  if (name === 'name') return { width: `calc(${nameWidth}ch + 16px)` };
  return name === 'time' ? { width: `calc(${timeWidth}ch + 20px)` } : {};
};

// The table: a box of fixed size that scrolls inside both ways, a header row that stays, one line for each row, every
// cell whole (the page cuts nothing), and a word when there is none. likeOf(row) gives the label that the page treats
// the kind of a row of an own kind as, else undefined. data-hold says that a pointer, the focus or the scroll in it holds the new lines back.
export function logTable(rows, columns, selected, nameWidth, now, likeOf) {
  // The Time column is as wide as the longest time shown: 8 characters, more only when a line is not from today.
  const timeWidth = Math.max(8, ...rows.map((row) => timeOf(row, now).length));
  return ['div', { class: 'logbox', 'data-hold': '' },
    ['table', { class: 'log' },
      // The Name column is as wide as the longest name shown so far (the cells are in a mono font: the width is in
      // characters, and 16 px is the room of the cell); the table never moves a column when a longer name comes, but once.
      ['colgroup', ...columns.map((name) => ['col', { class: name, style: widthOf(name, nameWidth, timeWidth) }])],
      ['thead', ['tr', ...columns.map((name) => ['th', { class: name }, WORDS.columns[name]])]],
      ['tbody', ...rows.map((row) => rowTree(row, columns, selected, now, likeOf))]],
    rows.length === 0 ? ['div', { class: 'empty' }, WORDS.noLogs] : null];
}

const unique = (rows, name) => [...new Set(rows.map((row) => row[name]))].sort();

// A field with a magnifier inside it. The icon says what the field is; the name is the label of the field.
export const searchBox = (field, value, label = WORDS.search) => ['div', { class: 'searchbox' },
  icon('search'),
  ['input', {
    type: 'search', class: 'search', 'data-act': 'search', 'data-field': field, value, title: label, 'aria-label': label,
  }]];

// A chosen value stays in the list also when no loaded line has it (a Rules row of a target sets the filters before its
// denied lines are held), so the box shows the choice and not its own name.
const withChosen = (values, chosen) => (chosen === '' || values.includes(chosen) ? values : [...values, chosen]);

// The filters of the page by their field: the name (it is also the first choice, which means all), the choice now, and the
// values that can be chosen. The three of the log table, and the two of Secrets.
export function filterChoices({ data, ui }, field) {
  const { filters, secretFilters } = ui;
  const labels = WORDS.filters;
  const choices = {
    project: () => [labels.project, filters.project, data.names],
    name: () => [labels.name, filters.name, withChosen(unique(data.rows, 'name'), filters.name)],
    status: () => [labels.status, filters.status, withChosen(unique(data.rows, 'status'), filters.status)],
    'secret-state': () => [WORDS.secretColumns.state, secretFilters.state, [WORDS.secret.set, WORDS.secret.missing, WORDS.secret.notUsed]],
    'secret-project': () => [labels.project, secretFilters.project, data.names],
  };
  const [label, value, values] = choices[field]();
  return { label, value, values };
}

// A choice among values: one of our dropdowns (dropdown.js), whose first choice is its name and means all.
export const filterBox = (model, field) => dropdown({ id: field, ...filterChoices(model, field), menu: model.ui.menu });

// One box with a funnel that holds the choices.
export const filterGroup = (...boxes) => ['div', { class: 'filters', role: 'group', 'aria-label': WORDS.filter, title: WORDS.filter }, icon('filter'), ...boxes];

// The button of the table: Pause, or, while it is paused or lines wait, Resume with their number. Its width is fixed.
export function pauseButton(data) {
  const waiting = data.paused || data.pending > 0;
  const name = waiting ? `${WORDS.resume}, ${data.pending}` : WORDS.pause;
  return ['button', {
    type: 'button', class: 'pause iconbutton', 'data-act': 'pause', 'aria-label': name, title: name,
  }, icon(waiting ? 'play' : 'pause'), waiting ? ['span', { class: 'count' }, String(data.pending)] : null];
}

// The search, the filter with its three choices, and the button.
export function logBar(model) {
  const { data, ui } = model;
  return ['div', { class: 'bar' },
    searchBox('logs', ui.search.logs),
    filterGroup(filterBox(model, 'project'), filterBox(model, 'name'), filterBox(model, 'status')),
    pauseButton(data)];
}
