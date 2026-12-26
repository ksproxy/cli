import test from 'node:test';
import assert from 'node:assert/strict';
import { PAGE_SIZE, pageChoices, pageView, pager, startOf } from '../src/web/page/pager.js';
import { ICON_NAMES, KIND_NAMES, icon, kindOf } from '../src/web/page/icons.js';
import { kindTag } from '../src/web/page/log-table.js';
import { counted, WORDS } from '../src/web/page/words.js';
import { KINDS } from '../src/kinds/index.js';
import { PORT_KIND, logFields } from '../src/log/audit.js';
import { patch } from '../src/web/page/dom.js';
import { FakeDocument, byTag, nodesWhere } from './page-dom.js';

// The pages of a log table (pager.js), the icons of the kinds, and the nouns of the counts.

const rowsOf = (n) => Array.from({ length: n }, (_, i) => ({ project: 'billing', at: `1:1:${i}` }));
const keyOf = (row) => `${row.project} ${row.at}`;
const uiAt = (page, anchor = null) => ({ page, anchor, menu: null });

test('pageView: 100 lines a page, page 1 the newest, never a page past the last, and a page with no lines', () => {
  assert.equal(PAGE_SIZE, 100);
  const rows = rowsOf(250);
  const first = pageView(rows, uiAt(1));
  assert.deepEqual([first.page, first.pages, first.rows.length, first.extra, first.from, first.to, first.total], [1, 3, 100, 0, 1, 100, 250]);
  const last = pageView(rows, uiAt(3, keyOf(rows[200])));
  assert.deepEqual([last.page, last.rows.length, last.from, last.to, last.extra], [3, 50, 201, 250, 0]);
  // A page past the last one held is the last one; a page under 1 is page 1; with no line there is one empty page.
  assert.equal(pageView(rows, uiAt(9, keyOf(rows[200]))).page, 3);
  assert.equal(pageView(rows, uiAt(0)).page, 1);
  const none = pageView([], uiAt(1));
  assert.deepEqual([none.page, none.pages, none.rows, none.from, none.to, none.total], [1, 1, [], 0, 0, 0]);
});

test('pageView: a page after page 1 is kept by the key of its first row; lines that came in front are only counted', () => {
  const rows = rowsOf(250);
  const anchor = keyOf(rows[100]);
  // Twelve lines came in front: the same rows, the range of the page as it was, the total grown.
  const grown = [...rowsOf(12).map((row) => ({ ...row, at: `2:2:${row.at}` })), ...rows];
  const view = pageView(grown, uiAt(2, anchor));
  assert.deepEqual(view.rows.map(keyOf), rows.slice(100, 200).map(keyOf));
  assert.deepEqual([view.extra, view.from, view.to, view.total, view.pages], [12, 101, 200, 262, 3]);
  // No anchor, or an anchor that is gone: the page starts where its number says.
  assert.deepEqual(pageView(rows, uiAt(2)).rows.map(keyOf), rows.slice(100, 200).map(keyOf));
  assert.deepEqual(pageView(rows, uiAt(2, 'billing gone')).rows.map(keyOf), rows.slice(100, 200).map(keyOf));
  assert.equal(pageView(rows, uiAt(2, 'billing gone')).extra, 0);
  // An anchor on page 1 means nothing: page 1 is the newest lines.
  assert.deepEqual(pageView(grown, uiAt(1, anchor)).rows.map(keyOf), grown.slice(0, 100).map(keyOf));
  // A line that left before the page: the page is not negative.
  assert.equal(pageView(rows.slice(1), uiAt(2, keyOf(rows[1]))).extra, 0);
});

test('startOf: where page n starts for a reader who has extra new lines in front of the page', () => {
  assert.equal(startOf({ extra: 12 }, 1), 0);
  assert.equal(startOf({ extra: 12 }, 2), 112);
  assert.equal(startOf({ extra: 0 }, 3), 200);
});

test('pageChoices: a dropdown with one option for each page held', () => {
  const choice = pageChoices(pageView(rowsOf(250), uiAt(2)));
  assert.deepEqual(choice, { label: 'Page', value: '2', options: [{ value: '1', label: 'Page 1' }, { value: '2', label: 'Page 2' }, { value: '3', label: 'Page 3' }] });
});

test('pager: previous, the dropdown with its pill, next, and the range; next is on at the last page only when older lines may come', () => {
  const draw = (rows, ui, older) => {
    const doc = new FakeDocument();
    patch(doc, doc.body, [pager({ ui }, pageView(rows, ui), older)]);
    return doc.body.childNodes[0];
  };
  const parts = (foot) => ({
    prev: nodesWhere(foot, (n) => n.getAttribute('data-act') === 'prev')[0],
    next: nodesWhere(foot, (n) => n.getAttribute('data-act') === 'next')[0],
    pill: nodesWhere(foot, (n) => n.getAttribute('class') === 'pill')[0],
    range: nodesWhere(foot, (n) => n.getAttribute('class') === 'range')[0].textContent,
  });
  const rows = rowsOf(250);
  const one = parts(draw(rows, uiAt(1), false));
  assert.deepEqual([one.prev.getAttribute('disabled'), one.next.getAttribute('disabled'), one.pill, one.range], ['', null, undefined, '1–100 of 250']);
  const lastPage = draw(rows, uiAt(3, keyOf(rows[200])), false);
  assert.equal(parts(lastPage).next.getAttribute('disabled'), '');
  assert.equal(parts(draw(rows, uiAt(3, keyOf(rows[200])), true)).next.getAttribute('disabled'), null);
  // New lines on page 1 while the reader is on page 2: the pill, with one line and with several.
  const grown = (n) => [...rowsOf(n).map((row) => ({ ...row, at: `2:2:${row.at}` })), ...rows];
  const some = parts(draw(grown(12), uiAt(2, keyOf(rows[100])), false));
  assert.deepEqual([some.pill.textContent, some.pill.getAttribute('title'), some.range], ['+12', '12 new lines are on page 1', '101–200 of 262']);
  assert.equal(parts(draw(grown(1), uiAt(2, keyOf(rows[100])), false)).pill.getAttribute('title'), '1 new line is on page 1');
  assert.equal(parts(draw(grown(0), uiAt(2, keyOf(rows[100])), false)).pill, undefined);
  assert.equal(parts(draw([], uiAt(1), false)).range, '0 of 0');
  const foot = draw(rows, uiAt(1), false);
  assert.deepEqual(byTag(foot, 'BUTTON').map((n) => n.getAttribute('aria-label')), ['Previous page', 'Page', 'Next page']);
});

test('kinds: every label of src/kinds and the port forward has an icon and a full name; any other label has the generic icon and is its own name', () => {
  const labels = [...KINDS.map((kind) => kind.label), PORT_KIND];
  assert.equal(new Set(labels).size, 18);
  assert.deepEqual(Object.keys(KIND_NAMES).sort(), [...labels].sort());
  for (const label of labels) {
    const { icon: name, name: full } = kindOf(label);
    assert.ok(ICON_NAMES.includes(name) && name !== 'k-other', label);
    assert.equal(full, KIND_NAMES[label]);
    assert.ok(icon(name).length > 2);
  }
  assert.deepEqual(kindOf('http'), { icon: 'k-web', name: 'http' });
  assert.deepEqual(kindOf('kube'), { icon: 'k-kube', name: 'kubernetes' });
  assert.deepEqual(kindOf('fwd'), { icon: 'k-fwd', name: 'port forward' });
  assert.deepEqual(kindOf('zzz'), { icon: 'k-other', name: 'zzz' });
  assert.deepEqual(kindOf('toString'), { icon: 'k-other', name: 'toString' });
  // The icons of the kinds are shapes only: no text of a person, and nothing of a brand.
  for (const name of ICON_NAMES.filter((one) => one.startsWith('k-'))) assert.ok(!JSON.stringify(icon(name)).includes('"text"'), name);
});

test('kindTag: the icon and the short label with the full name as the tooltip and the name; -- has none', () => {
  assert.equal(kindTag('--'), '--');
  const doc = new FakeDocument();
  patch(doc, doc.body, [kindTag('pg'), kindTag('zzz', 'kindtag kind')]);
  const [pg, other] = doc.body.childNodes;
  assert.deepEqual([pg.getAttribute('class'), pg.getAttribute('title'), pg.getAttribute('aria-label'), pg.textContent], ['kindtag', 'postgres', 'postgres', 'pg']);
  // A name on a plain span is not read by a screen reader: the tag is an image, with that name.
  assert.equal(pg.getAttribute('role'), 'img');
  assert.equal(byTag(pg, 'svg')[0].getAttribute('class'), 'icon i-k-pg');
  assert.deepEqual([other.getAttribute('class'), other.getAttribute('title'), byTag(other, 'svg')[0].getAttribute('class')], ['kindtag kind', 'zzz', 'icon i-k-other']);
  // The label the log gives is what each kind of the code gives to logFields.
  for (const kind of KINDS) {
    const cells = logFields({ ts: new Date(0).toISOString(), tool: kind.tool.name, kind: kind.key, target: 't', decision: 'allowed' }, {});
    if (cells !== null && Object.hasOwn(KIND_NAMES, cells.kind)) assert.equal(cells.kind, kind.label);
  }
});

test('counted: a number with its noun in the right number', () => {
  assert.equal(counted(0, 'call'), '0 calls');
  assert.equal(counted(1, 'call'), '1 call');
  assert.equal(counted(114, 'call'), '114 calls');
  assert.equal(counted(1, 'secret'), '1 secret');
  assert.equal(counted(3, 'project'), '3 projects');
  assert.equal(counted(1, 'target'), '1 target');
  assert.equal(WORDS.nouns.target, 'targets');
});
