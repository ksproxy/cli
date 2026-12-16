// The one log table, with its search, filters and button. Overview, Logs and the screen of a target use these functions,
// so the three tables are the same: the cells come finished in the log lines (src/web/state.js made them with logFields
// of src/audit.js, the line of ksproxy log, column for column), and only the columns shown differ.

import { rowKey } from './store.js';
import { WORDS } from './words.js';

export const ALL_COLUMNS = ['time', 'kind', 'name', 'status', 'duration', 'command'];
// The target screen shows no kind and no name: the screen says which target it is.
export const TARGET_COLUMNS = ['time', 'status', 'duration', 'command'];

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

// One row: a node that stays the same while its line stays, found again by its key.
function rowTree(row, columns, selected) {
  const key = rowKey(row);
  return ['tr', {
    key, class: key === selected ? 'sel' : null, 'data-act': 'row', 'data-key': key, tabindex: 0,
  }, ...columns.map((name) => ['td', {
    class: name === 'status' && row.color !== null ? `status ${row.color}` : name,
    title: row[name],
  }, row[name]])];
}

// The table: a box of fixed size that scrolls inside, a header row that stays, one line for each row, and a word when
// there is none. data-hold says that a pointer, the focus or the scroll in it holds the new lines back.
export function logTable(rows, columns, selected) {
  return ['div', { class: 'logbox', 'data-hold': '' },
    ['table', { class: 'log' },
      ['thead', ['tr', ...columns.map((name) => ['th', { class: name }, WORDS.columns[name]])]],
      ['tbody', ...rows.map((row) => rowTree(row, columns, selected))]],
    rows.length === 0 ? ['div', { class: 'empty' }, WORDS.noLogs] : null];
}

const unique = (rows, name) => [...new Set(rows.map((row) => row[name]))].sort();

export const searchBox = (field, value) => ['input', {
  type: 'search', class: 'search', 'data-act': 'search', 'data-field': field, value, placeholder: WORDS.search, 'aria-label': WORDS.search,
}];

// A choice among values, whose first choice is its name and means all.
export const filterBox = (field, label, value, values) => ['select', {
  class: 'filter', 'data-act': 'filter', 'data-field': field, value, 'aria-label': label,
}, ['option', { value: '' }, label], ...values.map((one) => ['option', { value: one }, one])];

// The button of the table: Pause, or, while it is paused or lines wait, Resume with their number. Its width is fixed.
export const pauseButton = (data) => ['button', { type: 'button', class: 'pause', 'data-act': 'pause' },
  data.paused || data.pending > 0 ? `${WORDS.resume}, ${data.pending}` : WORDS.pause];

// The search, the three filters, the button and Clear.
export function logBar(model) {
  const { data, ui } = model;
  return ['div', { class: 'bar' },
    searchBox('logs', ui.search.logs),
    filterBox('project', WORDS.filters.project, ui.filters.project, data.names),
    filterBox('name', WORDS.filters.name, ui.filters.name, unique(data.rows, 'name')),
    filterBox('status', WORDS.filters.status, ui.filters.status, unique(data.rows, 'status')),
    pauseButton(data),
    ['button', { type: 'button', class: 'clear', 'data-act': 'clear' }, WORDS.clear]];
}
