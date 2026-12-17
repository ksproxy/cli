// The pages of a log table: 100 lines a page, page 1 the newest. Pure functions: the model gives a tree for dom.js, and
// nothing here touches a node, a timer or the network; run.js joins them with the keys and the clicks.
//
// The rows are all the lines that the tab holds (after the search and the filters), newest first. While the reader is on
// page 2 or later, the page is kept by its records: ui.anchor is the key of its first row, so the rows do not move when
// new lines come in front of them; the lines that came since are only counted (the pill +12 of the dropdown, and the total).

import { dropdown } from './dropdown.js';
import { icon } from './icons.js';
import { rowKey } from './store.js';
import { WORDS } from './words.js';

export const PAGE_SIZE = 100;

// What one page shows: the page (never past the last one held), how many pages are held, the rows of the page, how many new
// lines came in front of it since the reader left page 1 (extra), and the range and the total for the text 101–200 of 262.
export function pageView(rows, ui) {
  const pages = Math.max(1, Math.ceil(rows.length / PAGE_SIZE));
  const page = Math.min(Math.max(1, ui.page), pages);
  const found = page === 1 || ui.anchor === null ? -1 : rows.findIndex((row) => rowKey(row) === ui.anchor);
  const first = (page - 1) * PAGE_SIZE;
  const start = page === 1 ? 0 : (found === -1 ? first : found);
  const shown = rows.slice(start, start + PAGE_SIZE);
  return {
    page, pages, rows: shown, extra: Math.max(0, start - first), start, total: rows.length, from: shown.length === 0 ? 0 : first + 1, to: first + shown.length,
  };
}

// The place in the rows where page n starts for a reader who is now on view.
export const startOf = (view, n) => (n === 1 ? 0 : (n - 1) * PAGE_SIZE + view.extra);

// The choices of the page dropdown, for run.js: every page that is held.
export function pageChoices(view) {
  return {
    label: WORDS.pager.page,
    value: String(view.page),
    options: Array.from({ length: view.pages }, (_, i) => ({ value: String(i + 1), label: `${WORDS.pager.page} ${i + 1}` })),
  };
}

const arrow = (act, name, label, disabled) => ['button', {
  type: 'button', class: 'iconbutton', 'data-act': act, 'aria-label': label, title: label, disabled,
}, icon(name)];

// The foot of a table: previous, the page dropdown, next, and the range at the right. older says that lines older than the
// ones held may be read, so that next is on also at the last page held.
export function pager(model, view, older) {
  const waiting = view.page >= 2 && view.extra > 0;
  const count = view.total === 0 ? `0 ${WORDS.of} 0` : `${view.from}–${view.to} ${WORDS.of} ${view.total}`;
  return ['div', { class: 'foot' },
    arrow('prev', 'left', WORDS.pager.previous, view.page === 1),
    dropdown({
      id: 'page',
      ...pageChoices(view),
      menu: model.ui.menu,
      pill: waiting ? `+${view.extra}` : null,
      pillTitle: waiting ? `${view.extra} ${view.extra === 1 ? WORDS.newLine : WORDS.newLines}` : null,
    }),
    arrow('next', 'right', WORDS.pager.next, view.page >= view.pages && !older),
    ['span', { class: 'range' }, count]];
}
