import test from 'node:test';
import assert from 'node:assert/strict';
import { makeState } from '../src/start-screen/state.js';
import {
  screenLines, tableLines, boxOver, boxKeys, boxRoom, boxScroll, boxInner, popupWidth, wrapText, fit, placesIn, REVERSE, RESET, BAR_TABLE, BAR_TABLE_SECRET, BAR_LOG, BAR_BOX, KEY, QUIT_KEY,
} from '../src/start-screen/view.js';
import * as audit from '../src/audit.js';
import { KINDS } from '../src/kinds/index.js';

const widthOf = (line) => placesIn(line.split(REVERSE).join('').split(RESET).join(''));
const plain = (line) => line.split(REVERSE).join('').split(RESET).join('');

function build({ targets = [], rows = [], label = 'default' } = {}) {
  const api = makeState({ label });
  api.setTargets(targets);
  for (const [i, text] of rows.entries()) api.addRow({ id: i + 1, text: ` ${text}`, project: null });
  return api;
}
// The logo of a kind before its letters in the list of targets: ksproxy's own icon, one cell, then one blank cell.
const LOGOS = Object.fromEntries([
  'ssh', 'kube', 'loc', 'http', 'es', 'mq', 'pg', 'my', 'sqlt', 'ora', 'cass', 'ms', 'rds', 'mgo', 'kfk', 'mcp', 'fwd',
].map((label, i) => [label, String.fromCodePoint(0x100000 + i)]));
const SSH = LOGOS.ssh;
const WEB = { target: 'web1', kind: 'ssh', description: 'web box' };
const DB = { target: 'db1', kind: 'postgres', description: '' };

test('placesIn and fit: places by placesOf, the cut has an ellipsis in its last place', () => {
  assert.equal(placesIn('abc'), 3);
  assert.equal(placesIn('a\u4e2db'), 4);
  assert.equal(fit('abcdef', 10), 'abcdef');
  assert.equal(fit('abcdef', 6), 'abcdef');
  assert.equal(fit('abcdef', 4), 'abc…');
  assert.equal(fit('abcdef', 1), '…');
  assert.equal(fit('abcdef', 0), '');
  assert.equal(fit('abcdef', -3), '');
  // A wide sign that does not fit leaves its place to the ellipsis.
  assert.equal(fit('ab\u4e2d\u4e2d', 4), 'ab…');
  assert.equal(placesIn(fit('a\u4e2d\u4e2d\u4e2d', 5)), 4);
});

test('wrapText: lines of at most the width, at the signs, every line of the text kept', () => {
  assert.deepEqual(wrapText('abcdefg', 3), ['abc', 'def', 'g']);
  assert.deepEqual(wrapText('ab\n\ncd', 10), ['ab', '', 'cd']);
  assert.deepEqual(wrapText('', 5), ['']);
  assert.deepEqual(wrapText('a\u4e2d\u4e2db', 3), ['a\u4e2d', '\u4e2db']);
  assert.deepEqual(wrapText(12345, 2), ['12', '34', '5']);
  for (const line of wrapText('x'.repeat(50) + '\u4e2d'.repeat(20), 7)) assert.ok(placesIn(line) <= 7);
});

test('tableLines: header, one row per target, columns as wide as their longest text, the selected row marked and in reverse video', () => {
  const api = build({ targets: [WEB, DB] });
  api.applyEntry({ event: 'target_up', target: 'web1', count: '2 allowed' }, null);
  api.applyEntry({ event: 'target_down', target: 'db1', message: 'refused' }, null);
  api.applyEntry({ event: 'target_skipped', target: 'bastion1', kind: 'ssh', message: 'no key' }, null);
  const lines = tableLines(api.s.targets, 1, 80);
  assert.deepEqual(lines, [
    ' KIND         STATUS    NAME      DESCRIPTION  ALLOWED',
    ` ${SSH}  ssh       UP        web1      web box      2 allowed`,
    `${REVERSE}>   postgres  DOWN      db1${RESET}`,
    ` ${SSH}  ssh       SKIPPED   bastion1               no key`,
  ]);
  // Nothing selected: no marker, no reverse video.
  assert.deepEqual(tableLines(api.s.targets, -1, 80).filter((line) => line.includes('>') || line.includes(REVERSE)), []);
});

test('tableLines: without any description the column is left out; long names are cut; rows are cut at the columns', () => {
  const api = build({ targets: [{ target: 'n'.repeat(60), kind: 'ssh', description: '' }] });
  const lines = tableLines(api.s.targets, 0, 200);
  assert.equal(lines[0], ' KIND    STATUS    NAME                                      ALLOWED');
  assert.ok(lines[1].includes(`${'n'.repeat(39)}…`));
  assert.ok(!lines[0].includes('DESCRIPTION'));
  const long = build({ targets: [{ target: 'web1', kind: 'ssh', description: 'd'.repeat(80) }] });
  const rows = tableLines(long.s.targets, -1, 200);
  assert.ok(rows[1].includes(`${'d'.repeat(39)}…`));
  for (const line of tableLines(long.s.targets, 0, 30)) assert.ok(widthOf(line) <= 30, line);
  // A status that is not known yet is empty; the last column is the text, else the count.
  const fresh = build({ targets: [WEB] });
  assert.equal(tableLines(fresh.s.targets, -1, 80)[1], ` ${SSH}  ssh            web1  web box`);
});

test('screenLines: header, table, divider, the last rows of the log, right-hand divider and the bar of the log', () => {
  const api = build({ targets: [WEB, DB], rows: Array.from({ length: 8 }, (_, i) => `row ${i + 1} uptime`) });
  api.applyEntry({ event: 'target_up', target: 'web1', count: '2 allowed' }, null);
  api.applyEntry({ event: 'target_down', target: 'db1', message: 'x' }, null);
  const lines = screenLines(api, { columns: 80, rows: 12 });
  assert.equal(lines.length, 12);
  assert.equal(lines[0], ' ksproxy  default  running  2 targets: 1 up, 1 down');
  assert.equal(lines[1], ' KIND         STATUS    NAME  DESCRIPTION  ALLOWED');
  assert.equal(lines[2], ` ${SSH}  ssh       UP        web1  web box      2 allowed`);
  assert.equal(lines[3], '    postgres  DOWN      db1');
  assert.equal(lines[4], ` 1 up · 1 down ${'─'.repeat(65)}`);
  // The log has the room that is left: the selected row is the newest, with > and reverse video.
  assert.deepEqual(lines.slice(5, 10), [' row 4 uptime', ' row 5 uptime', ' row 6 uptime', ' row 7 uptime', `${REVERSE}>row 8 uptime${RESET}`]);
  assert.equal(lines[10], `${'─'.repeat(80 - ' following'.length)} following`);
  assert.equal(lines[11], ' ↑↓  v view  / search  h history  f follow  a agent  tab switch  t table  q quit', 'the short form at 80 places');
});

test('screenLines: the table has the focus, its bars and its selected row; the log shows no selected row', () => {
  const api = build({ targets: [WEB, DB], rows: ['row 1', 'row 2'] });
  api.s.focus = 'table';
  api.s.tableSel = 1;
  let lines = screenLines(api, { columns: 120, rows: 12 });
  assert.equal(lines[2], ` ${SSH}  ssh                 web1  web box`);
  assert.ok(lines[3].startsWith(`${REVERSE}>   postgres`));
  assert.equal(lines.at(-1), BAR_TABLE);
  assert.ok(!lines.some((line, i) => i > 4 && line.includes(REVERSE)));
  assert.ok(!lines.some((line) => line.startsWith('>')));
  // The bar offers s for a target that has a secret to set, when the caller says so.
  api.canSecret = () => true;
  lines = screenLines(api, { columns: 120, rows: 12 });
  assert.equal(lines.at(-1), BAR_TABLE_SECRET);
  api.canSecret = () => false;
  assert.equal(screenLines(api, { columns: 120, rows: 12 }).at(-1), BAR_TABLE);
  // The log bar is the same whatever canSecret says.
  api.s.focus = 'log';
  assert.equal(screenLines(api, { columns: 120, rows: 12 }).at(-1), BAR_LOG);
});

test('screenLines: the bottom line is the question or input of the mode, else the note, else the bar', () => {
  const api = build({ targets: [WEB], rows: ['a'] });
  api.s.note = 'no such id';
  assert.equal(screenLines(api, { columns: 60, rows: 10 }).at(-1), ' no such id');
  api.s.mode = { type: 'search', bottom: ' /uptime' };
  assert.equal(screenLines(api, { columns: 60, rows: 10 }).at(-1), ' /uptime');
  api.s.mode = { type: 'box' };
  assert.equal(screenLines(api, { columns: 60, rows: 10 }).at(-1), ' no such id');
  api.s.note = '';
  assert.equal(screenLines(api, { columns: 200, rows: 10 }).at(-1), BAR_BOX);
  api.s.mode = null;
  assert.equal(screenLines(api, { columns: 200, rows: 10 }).at(-1), BAR_LOG);
});

test('screenLines: the divider tells paused lines and the search; a hidden or empty table leaves the room to the log', () => {
  const api = build({ rows: ['row 1', 'row 2', 'row 3', 'row 4'] });
  let lines = screenLines(api, { columns: 40, rows: 8 });
  assert.equal(lines[0].trim(), 'ksproxy  default  running  0 targets');
  assert.equal(lines[1], '─'.repeat(40));
  assert.deepEqual(lines.slice(2, 6), [' row 1', ' row 2', ' row 3', `${REVERSE}>row 4${RESET}`]);
  api.moveLog(-1);
  api.addRow({ id: 5, text: ' row 5', project: null });
  lines = screenLines(api, { columns: 40, rows: 8 });
  assert.ok(lines.at(-2).endsWith(' paused, 1 new line'));
  const hidden = build({ targets: [WEB], rows: ['row 1'] });
  hidden.toggleTable();
  lines = screenLines(hidden, { columns: 40, rows: 6 });
  assert.equal(lines[1], '─'.repeat(40));
  assert.equal(lines.length, 6);
  // Fewer rows than the log: the empty rows keep the divider and the bar at the bottom.
  assert.equal(lines[2], `${REVERSE}>row 1${RESET}`);
  assert.equal(lines[3], '');
  assert.ok(lines[4].endsWith(' following'));
});

const many = (count) => Array.from({ length: count }, (_, i) => ({ target: `web${i + 1}`, kind: 'ssh', description: '' }));
const lastWord = (line) => plain(line).replace(/ [█░]$/, '').split(/\s+/).filter(Boolean).pop();
// The rows of the targets: below the header of the table, up to the divider.
const listRows = (lines) => lines.slice(2, lines.findIndex((line, i) => i > 1 && line.includes('───')));
const listAt = (count, rows, { selected = 0, columns = 60, focus = 'table' } = {}) => {
  const api = build({ targets: many(count), rows: ['one'] });
  api.s.focus = focus;
  api.s.tableSel = selected;
  return screenLines(api, { columns, rows });
};
const countLine = (text, columns) => `${text}${'─'.repeat(columns - placesIn(text))}`;

test('screenLines: more than 10 targets show 10 rows, with a bar in the last column and the range in the divider', () => {
  const lines = listAt(23, 40, { selected: 11 });
  const list = listRows(lines);
  assert.deepEqual(list.map(lastWord), many(23).slice(2, 12).map((t) => t.target));
  // The window of 3-12 of 23: the thumb is 4 rows, below the top and above the bottom.
  assert.deepEqual(list.map((line) => line.at(-1)), [...'░████░░░░░']);
  for (const line of list) assert.equal(widthOf(line), 60);
  assert.equal(lines[12], countLine(' 3-12 of 23 · 0 up · 0 down ', 60));
  assert.ok(!lines.some((line) => line.includes('more targets')));
  assert.ok(!lines[1].includes('░') && !lines[1].includes('█'), 'no bar on the header');
  // The bar stands outside the reverse video of the selected row, which is as long as without a bar.
  assert.equal(list[9], `${REVERSE}>${SSH}  ssh            web12${RESET}${' '.repeat(60 - '>G  ssh            web12'.length - 1)}░`);
});

test('screenLines: the thumb of the list touches the top at the first row and the bottom at the last', () => {
  const bar = (selected) => listRows(listAt(23, 40, { selected })).map((line) => line.at(-1)).join('');
  assert.equal(bar(0), '████░░░░░░');
  assert.equal(bar(22), '░░░░░░████');
});

test('screenLines: with 10 targets or fewer that all fit, the list is as before, with no bar and no range in the divider', () => {
  for (const count of [1, 8, 10]) {
    const lines = listAt(count, 40);
    assert.equal(listRows(lines).length, count);
    assert.ok(!lines.join('').includes('░') && !lines.join('').includes('█'));
    assert.equal(lines[2 + count], countLine(' 0 up · 0 down ', 60));
  }
  assert.equal(listRows(listAt(11, 40)).length, 10);
});

test('screenLines: the list takes at most half of the rows, and scrolls with its bar when not all targets fit', () => {
  // [rows of the window, rows of targets shown]
  for (const [rows, shown] of [[5, 2], [14, 5], [20, 8], [23, 9], [24, 10], [60, 10]]) {
    const lines = listAt(23, rows);
    assert.equal(listRows(lines).length, Math.min(shown, rows - 2), `rows ${rows}`);
    assert.equal(lines.length, rows);
  }
  // Fewer than 10 targets that do not fit have the bar too.
  const lines = listAt(9, 20, { selected: 8 });
  assert.deepEqual(listRows(lines).map(lastWord), many(9).slice(1).map((t) => t.target));
  assert.equal(listRows(lines).at(-1).at(-1), '█');
  assert.equal(lines[10], countLine(' 2-9 of 9 · 0 up · 0 down ', 60));
});

test('screenLines: a row is cut one place earlier so that the bar does not cover its text', () => {
  const api = build({ targets: many(12).map((t) => ({ ...t, description: 'd'.repeat(40) })) });
  const list = listRows(screenLines(api, { columns: 40, rows: 40 }));
  for (const line of list) {
    assert.equal(widthOf(line), 40);
    assert.match(plain(line), /d… *[█░]$/);
  }
  for (const columns of [1, 2, 3]) {
    for (const line of screenLines(api, { columns, rows: 40 })) assert.ok(widthOf(line) <= columns, `${columns}: ${line}`);
  }
});

test('screenLines: with colour the bar is plain signs, and the status keeps its colour', () => {
  const api = build({ targets: many(12) });
  api.s.color = true;
  api.applyEntry({ event: 'target_up', target: 'web1', count: '1 rule' }, null);
  const [first] = listRows(screenLines(api, { columns: 60, rows: 40 }));
  assert.match(first, /\u001b\[32mUP\u001b\[0m.* █$/);
});

test('screenLines: a list that grows while the screen runs keeps the selection in view', () => {
  const api = build({ targets: many(10) });
  api.s.focus = 'table';
  api.s.tableSel = 9;
  assert.equal(listRows(screenLines(api, { columns: 60, rows: 40 })).length, 10);
  api.setTargets([{ target: 'db1', kind: 'pg', description: '' }]);
  const lines = screenLines(api, { columns: 60, rows: 40 });
  assert.ok(listRows(lines).at(-1).startsWith(`${REVERSE}>${SSH}  ssh`));
  assert.equal(lines[12], countLine(' 1-10 of 11 · 0 up · 0 down ', 60));
  // A smaller window: fewer rows, the selection still among them.
  assert.ok(listRows(screenLines(api, { columns: 60, rows: 12 })).at(-1).startsWith(`${REVERSE}>${SSH}  ssh`));
});

test('screenLines: the log scrolls to keep the selected row, with its > and reverse video', () => {
  const api = build({ rows: Array.from({ length: 20 }, (_, i) => `row ${i + 1}`) });
  api.s.sel = 5;
  api.s.follow = false;
  const lines = screenLines(api, { columns: 40, rows: 8 });
  assert.deepEqual(lines.slice(2, 6).map(plain), [' row 2', ' row 3', ' row 4', '>row 5']);
  assert.equal(lines[5], `${REVERSE}>row 5${RESET}`);
});

test('screenLines: a search match is in reverse video, in any case, every place of it; the text is the same', () => {
  const api = build({ rows: ['ssh web1 Uptime and UPTIME', 'df -h', 'kubectl get pods'] });
  api.s.search.text = 'uptime';
  api.s.focus = 'table';
  const lines = screenLines(api, { columns: 60, rows: 8 });
  assert.equal(lines[2], ` ssh web1 ${REVERSE}Uptime${RESET} and ${REVERSE}UPTIME${RESET}`);
  assert.equal(lines.length, 8);
  assert.ok(lines.at(-2).endsWith(' search "uptime": 1 of 3 lines'));
  assert.ok(!lines.some((line) => line.includes('df -h')));
  // The selected row has the reverse video of the whole row, and no mark inside it.
  api.s.focus = 'log';
  assert.equal(screenLines(api, { columns: 60, rows: 8 })[2], `${REVERSE}>ssh web1 Uptime and UPTIME${RESET}`);
  // No match in the part that is cut: the highlight follows the cut text.
  api.s.focus = 'table';
  assert.equal(plain(screenLines(api, { columns: 12, rows: 8 })[2]), ' ssh web1 U…');
});

test('screenLines: a row whose lower case has another length is shown without highlight', () => {
  const api = build({ rows: ['\u0130 uptime'] });
  api.s.search.text = 'uptime';
  api.s.focus = 'table';
  assert.equal(screenLines(api, { columns: 40, rows: 6 })[2], ' \u0130 uptime');
});

test('screenLines: no row is wider than the columns, whatever the size, wide signs and long texts', () => {
  const rows = ['x'.repeat(300), '\u4e2d'.repeat(100), 'a\u4e2d'.repeat(30), 'ok'];
  const api = build({
    targets: [{ target: 'n'.repeat(90), kind: 'k'.repeat(30), description: '\u4e2d'.repeat(50) }, WEB],
    rows,
    label: 'acme '.repeat(30),
  });
  api.applyEntry({ event: 'target_skipped', target: 'web1', message: 'm'.repeat(200) }, null);
  api.s.note = 'n'.repeat(300);
  for (const focus of ['log', 'table']) {
    api.s.focus = focus;
    for (const [columns, rowsCount] of [[10, 6], [20, 8], [40, 12], [80, 24], [200, 10], [3, 3]]) {
      const lines = screenLines(api, { columns, rows: rowsCount });
      assert.ok(lines.length <= rowsCount);
      for (const line of lines) assert.ok(widthOf(line) <= columns, `${columns}: ${JSON.stringify(line)}`);
    }
  }
});

test('screenLines: a text with escape codes shows no raw code; the only codes are reverse and reset', () => {
  const evil = 'x\u001b[2Jy\u001b]0;title\u0007z\rw\u001b[31m';
  const api = build({ targets: [{ target: `web1${evil}`, kind: 'ssh', description: evil }], rows: [evil, `${evil} uptime`] });
  api.applyEntry({ event: 'target_down', target: `web1${evil}`, message: evil }, null);
  api.applyEntry({ event: 'target_skipped', target: `web1${evil}`, message: evil }, null);
  api.s.search.text = 'uptime';
  for (const focus of ['log', 'table']) {
    api.s.focus = focus;
    for (const line of screenLines(api, { columns: 300, rows: 12 })) {
      const rest = line.split(REVERSE).join('').split(RESET).join('');
      assert.doesNotMatch(rest, /[\u001b\u0007\r]/, JSON.stringify(line));
    }
  }
  const shown = screenLines(api, { columns: 300, rows: 12 }).join('\n');
  assert.ok(shown.includes('x\\u001b[2Jy\\u001b]0;title\\u0007z\\u000dw\\u001b[31m'));
});

// The rows of a box as strings, to say what a test expects: a text row, with the place of the bar in its right edge.
const textRow = (text, width, bar = ' ') => `│ ${text}${' '.repeat(width - 4 - placesIn(text))}${bar}│`;
const topRow = (title, width, count = '') => {
  const head = title === '' ? '' : ` ${title} `;
  const tail = count === '' ? '' : ` ${count} ─`;
  return `╭─${head}${'─'.repeat(width - 3 - placesIn(head) - tail.length)}${tail}╮`;
};
const bottomRow = (keys, width) => `╰─ ${keys} ${'─'.repeat(width - 5 - placesIn(keys))}╯`;
const SCROLL_KEYS = '↑↓ PgUp PgDn scroll · v or Esc close';
const CLOSE_KEYS = 'v or Esc close';
const DIM = '\u001b[2m';
const dim = (text) => `${DIM}${text}${RESET}`;
const numbered = (count) => Array.from({ length: count }, (_, i) => `line ${i + 1}`);

// The rows of a box from its top edge to its bottom edge, without what stands left and right of it.
const framed = (out) => {
  const top = out.findIndex((line) => line.includes('╭'));
  const from = out[top].indexOf('╭');
  const bottom = out.findIndex((line) => line.includes('╰'));
  return out.slice(top, bottom + 1).map((line) => line.slice(from, line.lastIndexOf(line.includes('│') ? '│' : line.includes('╮') ? '╮' : '╯') + 1));
};
const screenOf = (columns, rows) => Array.from({ length: rows }, () => '');

test('boxOver: rounded corners, the title in the top line, the keys in the bottom line; a short text leaves the rest of the box blank, with no bar and no count', () => {
  const base = Array.from({ length: 12 }, (_, i) => `base ${i}`);
  const out = boxOver(base, { title: 'web1', lines: ['one', 'two'], scroll: 0 }, { columns: 40, rows: 12 });
  assert.deepEqual(out, [
    'base 0',
    topRow('web1', 40), textRow('one', 40), textRow('two', 40), ...Array.from({ length: 6 }, () => textRow('', 40)), bottomRow(CLOSE_KEYS, 40),
    'base 11',
  ]);
  assert.equal(out[1], `╭─ web1 ${'─'.repeat(31)}╮`);
  assert.ok(out.slice(1, 11).every((line) => placesIn(line) === 40));
  assert.equal(base[1], 'base 1');
});

test('boxOver: the box is 17 rows by 72 columns for a short and for a long text, in the middle of the screen', () => {
  const size = { columns: 100, rows: 30 };
  for (const count of [0, 1, 15, 16, 31]) {
    const out = boxOver(screenOf(100, 30), { title: 'web1', lines: numbered(count), scroll: 0 }, size);
    // 28 rows between the header and the keys bar: 5 above the box, 6 below; 14 columns left of it and 14 right.
    assert.equal(out.findIndex((line) => line.includes('╭')), 6, `${count}`);
    assert.equal(out.findIndex((line) => line.includes('╰')), 22, `${count}`);
    assert.ok(out.slice(6, 23).every((line) => line.startsWith(' '.repeat(14)) && placesIn(line) === 86), `${count}`);
    const box = framed(out);
    assert.equal(box.length, 17);
    assert.ok(box.every((line) => placesIn(line) === 72));
  }
  const short = framed(boxOver(screenOf(100, 30), { title: 'web1', lines: ['one'], scroll: 0 }, size));
  assert.deepEqual(short, [topRow('web1', 72), textRow('one', 72), ...Array.from({ length: 14 }, () => textRow('', 72)), bottomRow(CLOSE_KEYS, 72)]);
  const long = framed(boxOver(screenOf(100, 30), { title: 'web1', lines: numbered(31), scroll: 0 }, size));
  assert.deepEqual(long, [
    topRow('web1', 72, '1-15 of 31'), ...numbered(15).map((line, i) => textRow(line, 72, i < 7 ? '█' : '░')), bottomRow(SCROLL_KEYS, 72),
  ]);
});

test('boxRoom, boxScroll and boxInner: at most 15 lines of text in a box of 72 columns; the box of a keeps the whole window', () => {
  assert.deepEqual([50, 30, 24, 19, 18, 12, 5].map((rows) => boxRoom(rows)), [15, 15, 15, 15, 14, 8, 1]);
  assert.deepEqual([50, 30, 5].map((rows) => boxRoom(rows, true)), [46, 26, 1]);
  assert.equal(boxScroll(Infinity, 31, 30), 16);
  assert.equal(boxScroll(Infinity, 31, 30, true), 5);
  assert.equal(boxScroll(Infinity, 15, 30), 0);
  assert.deepEqual([140, 72, 71, 20].map(boxInner), [68, 68, 67, 16]);
  assert.equal(boxKeys(16, { columns: 100, rows: 30 }), SCROLL_KEYS);
  assert.equal(boxKeys(15, { columns: 100, rows: 30 }), CLOSE_KEYS);
  assert.equal(boxKeys(16, { columns: 100, rows: 30 }, 'a', 100, true), 'a or Esc close');
});

test('boxOver: a smaller terminal makes the box smaller, and below 20 columns or 5 rows there is none', () => {
  const shape = (columns, rows) => {
    const out = boxOver(screenOf(columns, rows), { title: 't', lines: ['x'], scroll: 0 }, { columns, rows });
    const box = out.some((line) => line.includes('╭')) ? framed(out) : [];
    return [box.length, box.length === 0 ? 0 : placesIn(box[0])];
  };
  assert.deepEqual(shape(100, 30), [17, 72]);
  assert.deepEqual(shape(80, 24), [17, 72]);
  assert.deepEqual(shape(60, 12), [10, 60]);
  assert.deepEqual(shape(30, 8), [6, 30]);
  assert.deepEqual(shape(20, 5), [3, 20]);
  assert.deepEqual(shape(19, 30), [0, 0]);
  assert.deepEqual(shape(100, 4), [0, 0]);
});

test('boxOver: the box of a is as high as its text and as wide as it is told, as before', () => {
  const lines = ['Web page:', '  http://127.0.0.1:52144/#k=4fa9', '', 'This machine:'];
  const out = boxOver(screenOf(120, 30), {
    title: 'Connect an agent', lines, scroll: 0, width: 100, close: 'a', grows: true,
  }, { columns: 120, rows: 30 });
  assert.deepEqual(framed(out), [topRow('Connect an agent', 100), ...lines.map((line) => textRow(line, 100)), bottomRow('a or Esc close', 100)]);
  assert.equal(out.findIndex((line) => line.includes('╭')), 12);
});

test('boxOver: a text longer than the box has a bar in the right edge and the place in the top line', () => {
  const base = Array.from({ length: 8 }, () => 'base');
  const at = (scroll) => boxOver(base, { title: 't', lines: numbered(23), scroll }, { columns: 50, rows: 8 }).slice(1, 7);
  const box = (count, first, bars) => [
    topRow('t', 50, count), ...bars.map((bar, i) => textRow(`line ${first + i}`, 50, bar)), bottomRow(SCROLL_KEYS, 50),
  ];
  assert.deepEqual(at(0), box('1-4 of 23', 1, ['█', '░', '░', '░']));
  assert.deepEqual(at(10), box('11-14 of 23', 11, ['░', '░', '█', '░']));
  assert.deepEqual(at(19), box('20-23 of 23', 20, ['░', '░', '░', '█']));
  // A scroll past the end stops with the last line at the bottom; a negative one starts at the top.
  assert.deepEqual(at(500), at(19));
  assert.deepEqual(at(-5), at(0));
});

test('boxOver: the bar is as long as the part in view, and touches an end only when the text is there', () => {
  const bars = (total, scroll, rows) => boxOver(Array.from({ length: rows }, () => ''), { title: 't', lines: numbered(total), scroll }, { columns: 40, rows })
    .filter((line) => line.startsWith('│')).map((line) => line.at(-2)).join('');
  assert.equal(bars(20, 0, 14), '█████░░░░░');
  assert.equal(bars(20, 1, 14), '░█████░░░░');
  assert.equal(bars(20, 9, 14), '░░░░█████░');
  assert.equal(bars(20, 10, 14), '░░░░░█████');
  // A text a little longer than the box: the bar is short enough to have a place between the top and the bottom.
  assert.equal(bars(11, 0, 14), '████████░░');
  assert.equal(bars(11, 1, 14), '░░████████');
  assert.equal(bars(12, 1, 14), '░████████░');
  assert.equal(bars(100, 1, 14), '░█░░░░░░░░');
  assert.equal(bars(100, 89, 14), '░░░░░░░░█░');
  // One row of text: it is the bar. Two rows: the bottom one only when the last line is in view.
  for (const start of [0, 1, 4, 7, 8]) assert.equal(bars(9, start, 5), '█', `${start}`);
  for (const start of [0, 1, 3, 6]) assert.equal(bars(9, start, 6), '█░', `${start}`);
  assert.equal(bars(9, 7, 6), '░█');
  // Three rows have a middle.
  assert.deepEqual([0, 1, 5, 6].map((start) => bars(9, start, 7)), ['█░░', '░█░', '░█░', '░░█']);
});

test('boxOver: a narrow box has fewer words in its bottom line, a count that does not fit is left out, a long title is cut', () => {
  const base = Array.from({ length: 5 }, () => '');
  const box = (columns, lines, title = 't') => boxOver(base, { title, lines, scroll: 0 }, { columns, rows: 5 }).slice(1, 4);
  assert.equal(box(43, numbered(9))[2], bottomRow(SCROLL_KEYS, 43));
  assert.equal(box(40, numbered(9))[2], bottomRow('↑↓ scroll · v or Esc close', 40));
  assert.equal(box(20, numbered(9))[2], bottomRow(CLOSE_KEYS, 20));
  assert.equal(box(20, numbered(9))[0], topRow('t', 20, '1-1 of 9'));
  assert.equal(box(20, numbered(5000))[0], topRow('t', 20));
  const long = box(30, numbered(9), 'T'.repeat(80))[0];
  assert.equal(long, `╭─ ${'T'.repeat(13)}…─ 1-1 of 9 ─╮`);
  assert.equal(placesIn(long), 30);
  assert.equal(box(40, [], '')[0], `╭${'─'.repeat(38)}╮`);
});

test('boxOver: the smallest screen is 20 columns by 5 rows; a smaller one shows the screen as it is', () => {
  const base = Array.from({ length: 5 }, (_, i) => `base ${i}`);
  const box = { title: 't', lines: ['x'], scroll: 0 };
  assert.deepEqual(boxOver(base, box, { columns: 20, rows: 5 }), [
    'base 0', topRow('t', 20), textRow('x', 20), bottomRow(CLOSE_KEYS, 20), 'base 4',
  ]);
  assert.deepEqual(boxOver(base, box, { columns: 19, rows: 5 }), base);
  assert.deepEqual(boxOver(base.slice(1), box, { columns: 20, rows: 4, color: true }), base.slice(1));
});

test('boxOver: as many rows above the box as below it, one more below when they are odd', () => {
  const place = (count, rows) => {
    const base = Array.from({ length: rows }, () => 'base');
    const out = boxOver(base, { title: 't', lines: numbered(count), scroll: 0 }, { columns: 20, rows });
    assert.equal(out.length, rows);
    return [out.findIndex((line) => line.startsWith('╭')), rows - 1 - out.findIndex((line) => line.startsWith('╰'))];
  };
  assert.deepEqual(place(2, 19), [1, 1]);
  assert.deepEqual(place(2, 20), [1, 2]);
  assert.deepEqual(place(2, 21), [2, 2]);
  assert.deepEqual(place(50, 24), [3, 4]);
  // The header and the keys bar stay in sight in a small window.
  assert.deepEqual(place(50, 12), [1, 1]);
});

test('boxOver with colour: the screen behind is dimmed, without its own codes, also beside a box that is at most 72 wide', () => {
  const row = `${REVERSE}>${'b'.repeat(119)}${RESET}`;
  const base = [`\u001b[32mUP\u001b[0m header`, row, row, row, row, '', `${KEY}q${RESET} quit`];
  const out = boxOver(base, { title: 't', lines: ['x'], scroll: 0 }, { columns: 120, rows: 7, color: true });
  const left = dim(`>${'b'.repeat(23)}`);
  const side = dim(`${'b'.repeat(24)}`);
  assert.deepEqual(out, [
    dim('UP header'),
    `${left}${topRow('t', 72)}${side}`,
    `${left}${textRow('x', 72)}${side}`,
    `${left}${textRow('', 72)}${side}`,
    `${left}${textRow('', 72)}${side}`,
    `${' '.repeat(24)}${bottomRow(CLOSE_KEYS, 72)}${' '.repeat(24)}`,
    dim('q quit'),
  ]);
  // Rows that the screen behind does not have are blank beside the box.
  assert.equal(boxOver(['only'], { title: 't', lines: ['x'], scroll: 0 }, { columns: 20, rows: 5, color: true })[1], topRow('t', 20));
  // Without colour nothing is dimmed, and the rows of the box have blanks beside it.
  const plain = boxOver(base, { title: 't', lines: ['x'], scroll: 0 }, { columns: 120, rows: 7 });
  assert.equal(plain[0], base[0]);
  assert.equal(plain[1], `${' '.repeat(24)}${topRow('t', 72)}`);
});

test('boxOver: wide signs keep the edges of the box in their places, in the text and behind the box', () => {
  const wide = '\u4e2d'.repeat(60);
  const base = [wide, wide, `a${wide}`, `a${wide}`, wide];
  const out = boxOver(base, { title: '\u4e2d', lines: ['\u4e2d'.repeat(34), 'e\ufe0f'], scroll: 0 }, { columns: 74, rows: 6, color: true });
  for (const line of out.slice(1, 5)) assert.equal(widthOf(line.split(DIM).join('')), 74, JSON.stringify(line));
  assert.ok(out[1].startsWith(' ╭─ \u4e2d '), out[1]);
  // A wide sign that the edge of the box would cut is a blank there; no emoji form sign is left, which a terminal may draw wider.
  assert.ok(out[2].startsWith(`${dim('a')}│ `), out[2]);
  assert.ok(out[3].includes('│ e '));
  assert.ok(!out.join('').includes('\ufe0f'));
});

test('the keys bars: v view and a agent in all three, and the box has its own keys', () => {
  assert.equal(BAR_TABLE, ' ↑↓ select  r reconnect  v view  a agent  tab switch  t hide table  q quit');
  assert.equal(BAR_TABLE_SECRET, ' ↑↓ select  r reconnect  s secret  v view  a agent  tab switch  t hide table  q quit');
  assert.equal(BAR_LOG, ' ↑↓ select  v view  / search  h history  f follow  a agent  tab switch  t hide table  q quit');
  assert.equal(BAR_BOX, ' ↑↓ PgUp PgDn scroll · v or Esc close');
});

test('a window too narrow for a keys bar gets its short form, so that every key fits in 80 places', () => {
  assert.equal(barOf(80, { color: false }), ' ↑↓  v view  / search  h history  f follow  a agent  tab switch  t table  q quit');
  // Narrower than the short form: h hist, then tab, so that every key still shows.
  assert.equal(barOf(79, { color: false }), ' ↑↓  v view  / search  h hist  f follow  a agent  tab switch  t table  q quit');
  assert.equal(barOf(77, { color: false }), barOf(79, { color: false }));
  assert.equal(barOf(76, { color: false }), ' ↑↓  v view  / search  h hist  f follow  a agent  tab  t table  q quit');
  assert.equal(barOf(70, { color: false }), barOf(76, { color: false }));
  assert.equal(barOf(80, { color: false, focus: 'table' }), BAR_TABLE);
  assert.equal(barOf(80, { color: false, focus: 'table', secret: true }), ' ↑↓  r reconnect  s secret  v view  a agent  tab switch  t table  q quit');
  assert.equal(barOf(placesIn(BAR_LOG), { color: false }), BAR_LOG);
  assert.ok(barOf(80).endsWith(`${cyan('t')} table  ${red('q')} quit`));
});

const cyan = (key) => `${KEY}${key}${RESET}`;
const red = (key) => `${QUIT_KEY}${key}${RESET}`;
function barOf(columns, { color = true, focus = 'log', secret = false, mode = null, note = '' } = {}) {
  const api = makeState({ label: 'default', color });
  Object.assign(api.s, { focus, mode, note });
  api.canSecret = () => secret;
  return screenLines(api, { columns, rows: 8 }).at(-1);
}

test('screenLines with colour: every key of a bar in bold cyan, q in bold red, the words plain, the same text', () => {
  assert.equal(KEY, '\u001b[1;36m');
  assert.equal(QUIT_KEY, '\u001b[1;31m');
  assert.equal(barOf(100), ` ${cyan('↑↓')} select  ${cyan('v')} view  ${cyan('/')} search  ${cyan('h')} history  ${cyan('f')} follow  ${cyan('a')} agent  ${cyan('tab')} switch  ${cyan('t')} hide table  ${red('q')} quit`);
  assert.equal(barOf(100, { focus: 'table' }), ` ${cyan('↑↓')} select  ${cyan('r')} reconnect  ${cyan('v')} view  ${cyan('a')} agent  ${cyan('tab')} switch  ${cyan('t')} hide table  ${red('q')} quit`);
  assert.equal(barOf(100, { focus: 'table', secret: true }), ` ${cyan('↑↓')} select  ${cyan('r')} reconnect  ${cyan('s')} secret  ${cyan('v')} view  ${cyan('a')} agent  ${cyan('tab')} switch  ${cyan('t')} hide table  ${red('q')} quit`);
  assert.equal(barOf(100, { mode: { type: 'box' } }), ` ${cyan('↑↓')} ${cyan('PgUp')} ${cyan('PgDn')} scroll · ${cyan('v')} or ${cyan('Esc')} close`);
  // The controller gives the words that the box itself shows.
  assert.equal(barOf(100, { mode: { type: 'box', keys: ' v or Esc close' } }), ` ${cyan('v')} or ${cyan('Esc')} close`);
  assert.equal(barOf(101, { color: false }), BAR_LOG);
  assert.equal(barOf(100, { color: false, mode: { type: 'box' } }), BAR_BOX);
});

test('screenLines: a cut bar is the cut plain text, and a key that the cut touched stays plain', () => {
  const unpainted = (line) => line.split(KEY).join('').split(QUIT_KEY).join('').split(RESET).join('');
  for (const mode of [null, { type: 'box' }]) {
    for (let columns = 1; columns <= 90; columns += 1) {
      const line = barOf(columns, { mode });
      assert.equal(unpainted(line), barOf(columns, { color: false, mode }), `${columns}`);
      // Every code is closed: one reset for each.
      assert.equal(line.split(KEY).length + line.split(QUIT_KEY).length - 2, line.split(RESET).length - 1, `${columns}`);
    }
  }
  // The short form cut in its first key, and right after it.
  assert.equal(barOf(3), ' ↑…');
  assert.equal(barOf(4), ` ${cyan('↑↓')}…`);
  const tab = barOf(69, { color: false }).indexOf('tab'); // the narrowest form, cut
  assert.ok(barOf(tab + 3).endsWith('  ta…'));
  assert.ok(barOf(tab + 4).endsWith(`  ${cyan('tab')}…`));
});

test('screenLines: a question, a note, and a search on the bottom line stay plain, also with a box open', () => {
  assert.equal(barOf(80, { mode: { type: 'prompt', bottom: ' q v esc: ' } }), ' q v esc: ');
  assert.equal(barOf(80, { note: 'v q' }), ' v q');
  assert.equal(barOf(80, { note: 'v q', mode: { type: 'box' } }), ' v q');
  assert.equal(barOf(80, { mode: { type: 'search', bottom: ' / q▌' } }), ' / q▌');
});

test('screenLines: the hint of an input is dim with colour, plain without, and cut with the line', () => {
  const mode = { type: 'search', bottom: ' / ▌', hint: 'text to search' };
  assert.equal(barOf(80, { mode }), ' / ▌   \u001b[2mtext to search\u001b[0m');
  assert.equal(barOf(80, { color: false, mode }), ' / ▌   text to search');
  assert.equal(barOf(12, { mode }), ' / ▌   \u001b[2mtext…\u001b[0m');
  assert.equal(barOf(4, { mode }), ' / …');
});

test('screenLines: the columns are as wide as the longest text of all targets, so they do not move while the list scrolls', () => {
  // The longest kind, name and description stand at the end, out of the first window.
  const api = build({ targets: [...many(14), { target: 'a-very-long-name', kind: 'postgres', description: 'the only description' }] });
  api.s.focus = 'table';
  const header = (selected) => {
    api.s.tableSel = selected;
    return screenLines(api, { columns: 100, rows: 40 })[1];
  };
  assert.equal(header(0), ' KIND         STATUS    NAME              DESCRIPTION           ALLOWED');
  assert.equal(header(14), header(0));
  api.s.tableSel = 0;
  const first = listRows(screenLines(api, { columns: 100, rows: 40 }))[0];
  assert.ok(plain(first).startsWith(`>${SSH}  ssh                 web1  `), first);
});

test('screenLines: the selected target is on the screen in a window of any height that shows a target', () => {
  for (let rows = 3; rows <= 30; rows += 1) {
    for (const selected of [0, 1, 2, 11, 22]) {
      const lines = listAt(23, rows, { selected });
      assert.ok(lines.some((line) => line.startsWith(`${REVERSE}>`) && lastWord(line.split(RESET)[0]) === `web${selected + 1}`), `rows ${rows}, web${selected + 1}`);
    }
  }
});

test('popupWidth: 100 places, wider when a line needs it, never wider than the window', () => {
  const lines = (places) => ['x', 'y'.repeat(places)];
  assert.equal(popupWidth(lines(10), 80), 80);
  assert.equal(popupWidth(lines(10), 120), 100);
  assert.equal(popupWidth(lines(96), 120), 100);
  assert.equal(popupWidth(lines(97), 120), 101);
  assert.equal(popupWidth(lines(200), 120), 120);
});

test('boxOver and boxKeys: a box with its own width and closing key, and a bar that paints that key', () => {
  const size = { columns: 120, rows: 8 };
  assert.equal(boxKeys(2, size, 'a', 110), 'a or Esc close');
  assert.equal(boxKeys(20, size, 'a', 110), '↑↓ PgUp PgDn scroll · a or Esc close');
  assert.equal(boxKeys(20, { columns: 32, rows: 8 }, 'a', 32), '↑↓ scroll · a or Esc close');
  assert.equal(boxKeys(20, { columns: 24, rows: 8 }, 'a', 24), 'a or Esc close');
  const base = Array.from({ length: 8 }, () => '');
  const out = boxOver(base, {
    title: 't', lines: ['x'], scroll: 0, width: 110, close: 'a', grows: true,
  }, size);
  assert.equal(out[2], `     ${topRow('t', 110)}`);
  assert.equal(out[4], `     ${bottomRow('a or Esc close', 110)}`);
  assert.equal(barOf(100, { mode: { type: 'box', keys: ' a or Esc close' } }), ` ${cyan('a')} or ${cyan('Esc')} close`);
});

// The line under the list: the counts of the targets that are up and down, after the range of a list that scrolls.
const ANSI = /\u001b\[[0-9;]*m/g;
const stripped = (line) => line.replace(ANSI, '');
const GREEN = '\u001b[32m';
const RED = '\u001b[31m';
// A screen of `count` targets of which the first `down` are DOWN and all others UP.
function counted({
  count = 23, down = 2, columns = 80, rows = 30, color = false, selected = 11,
} = {}) {
  const api = makeState({ label: 'default', color });
  api.setTargets(many(count));
  for (let i = 0; i < count; i += 1) api.applyEntry({ event: i < down ? 'target_down' : 'target_up', target: `web${i + 1}` }, null);
  api.focusNext();
  api.s.tableSel = Math.min(selected, count - 1);
  const size = Math.min(count, 10);
  return { api, lines: () => screenLines(api, { columns, rows }), under: () => screenLines(api, { columns, rows })[2 + size] };
}

test('the line under a list that scrolls: the range, then the counts of up and down', () => {
  assert.equal(counted().under(), countLine(' 3-12 of 23 · 21 up · 2 down ', 80));
});

test('the line under a list that fits: the counts without a range, both also when 0', () => {
  assert.equal(counted({ count: 3, down: 1, selected: 0 }).under(), countLine(' 2 up · 1 down ', 80));
  assert.equal(counted({ count: 3, down: 0, selected: 0 }).under(), countLine(' 3 up · 0 down ', 80));
  assert.equal(counted({ count: 3, down: 3, selected: 0 }).under(), countLine(' 0 up · 3 down ', 80));
});

test('the line under the list counts as the top line does: skipped, opening and warn are neither up nor down', () => {
  const api = build({ targets: many(6) });
  for (const [i, event] of ['target_up', 'target_down', 'target_skipped', 'target_opening', 'target_warn'].entries()) {
    api.applyEntry({ event, target: `web${i + 1}`, message: 'x' }, null);
  }
  const lines = screenLines(api, { columns: 100, rows: 30 });
  assert.equal(lines[0], ' ksproxy  default  running  6 targets: 1 up, 1 down, 1 skipped, 1 with a warning, 1 opening');
  assert.equal(lines[8], countLine(' 1 up · 1 down ', 100));
});

test('the counts under the list follow a target that goes down and comes back', () => {
  const { api, under } = counted({ count: 3, down: 0, selected: 0 });
  api.applyEntry({ event: 'target_down', target: 'web2', message: 'gone' }, null);
  assert.equal(under(), countLine(' 2 up · 1 down ', 80));
  api.applyEntry({ event: 'target_recovered', target: 'web2' }, null);
  assert.equal(under(), countLine(' 3 up · 0 down ', 80));
});

test('a narrow window: the up count goes first, then the range, the down count stays longest, then it is cut', () => {
  const at = (columns) => counted({ columns }).under();
  assert.equal(at(29), ' 3-12 of 23 · 21 up · 2 down ');
  assert.equal(at(28), countLine(' 3-12 of 23 · 2 down ', 28));
  assert.equal(at(21), ' 3-12 of 23 · 2 down ');
  assert.equal(at(20), countLine(' 2 down ', 20));
  assert.equal(at(8), ' 2 down ');
  assert.equal(at(7), ' 2 dow…');
  const fits = (columns) => counted({
    count: 3, down: 1, selected: 0, columns,
  }).under();
  assert.equal(fits(15), ' 2 up · 1 down ');
  assert.equal(fits(14), countLine(' 1 down ', 14));
});

test('with colour: up in green and down in red when above 0, else plain, the same text', () => {
  assert.equal(counted({ color: true }).under(), ` 3-12 of 23 · ${GREEN}21 up${RESET} · ${RED}2 down${RESET} ${'─'.repeat(51)}`);
  assert.equal(counted({
    count: 3, down: 0, selected: 0, color: true,
  }).under(), ` ${GREEN}3 up${RESET} · 0 down ${'─'.repeat(65)}`);
  assert.equal(counted({
    count: 3, down: 3, selected: 0, color: true,
  }).under(), ` 0 up · ${RED}3 down${RESET} ${'─'.repeat(65)}`);
  assert.equal(counted({ columns: 28, color: true }).under(), ` 3-12 of 23 · ${RED}2 down${RESET} ${'─'.repeat(7)}`);
  // A count that the cut touched stays plain.
  assert.equal(counted({ columns: 7, color: true }).under(), ' 2 dow…');
});

test('the line under the list is never wider than the columns, from 10 to 140, and the same text with and without colour', () => {
  for (let columns = 10; columns <= 140; columns += 1) {
    for (const [count, down, selected] of [[23, 2, 11], [23, 23, 22], [23, 0, 0], [3, 1, 0]]) {
      const plainLine = counted({
        count, down, selected, columns,
      }).under();
      const painted = counted({
        count, down, selected, columns, color: true,
      }).under();
      assert.equal(placesIn(plainLine), columns, `${columns}: ${plainLine}`);
      assert.equal(stripped(painted), plainLine, `${columns}`);
      assert.ok(plainLine.includes(`${down} down`) || columns < 10, `${columns}: ${plainLine}`);
    }
  }
});

test('a hidden table and a screen without targets have the plain line', () => {
  const { api, lines } = counted();
  api.toggleTable();
  assert.equal(lines()[1], '─'.repeat(80));
  assert.equal(screenLines(build(), { columns: 40, rows: 8 })[1], '─'.repeat(40));
});

const PRIVATE = /[\u{E000}-\u{F8FF}\u{F0000}-\u{FFFFD}\u{100000}-\u{10FFFD}]/u;
const ofKind = (kinds) => kinds.map((kind, i) => ({ target: `t${i + 1}`, kind, description: 'd' }));

test('every kind of ksproxy declares the glyph of its logo, and the ports of the owner have one', () => {
  const declared = [...KINDS.map((kind) => [kind.label, kind.glyph]), [audit.PORT_KIND, audit.PORT_GLYPH]];
  // A command target is a program that you name, so its kind has no logo.
  assert.deepEqual(declared.filter(([, glyph]) => glyph === undefined).map(([label]) => label), ['cmd']);
  assert.deepEqual(Object.fromEntries(declared.filter(([, glyph]) => glyph !== undefined)), LOGOS);
  for (const glyph of Object.values(LOGOS)) assert.equal(placesIn(glyph), 1);
});

test('tableLines: the logo, a blank, a space and the letters; a kind you define has three blanks before the letters', () => {
  const api = build({ targets: ofKind(['ssh', 'kube', 'cmd', 'fwd']) });
  assert.deepEqual(tableLines(api.s.targets, -1, 80), [
    ' KIND     STATUS    NAME  DESCRIPTION  ALLOWED',
    ` ${LOGOS.ssh}  ssh             t1    d`,
    ` ${LOGOS.kube}  kube            t2    d`,
    '    cmd             t3    d',
    ` ${LOGOS.fwd}  fwd             t4    d`,
  ]);
});

test('tableLines: the column of a kind you define stands in line also when no kind in the list has a logo', () => {
  const api = build({ targets: ofKind(['cmd']) });
  assert.equal(tableLines(api.s.targets, -1, 80)[1], '    cmd            t1    d');
});

test('tableLines with colour: the status keeps its colour after a logo of two code units', () => {
  const api = build({ targets: ofKind(['http', 'ssh', 'mcp']) });
  for (const [target, event] of [['t1', 'target_up'], ['t2', 'target_down'], ['t3', 'target_up']]) api.applyEntry({ event, target }, null);
  const lines = tableLines(api.s.targets, -1, 80, true);
  assert.equal(lines[1], ` ${LOGOS.http}  http  ${GREEN}UP${RESET}        t1    d`);
  assert.equal(lines[2], ` ${LOGOS.ssh}  ssh   ${RED}DOWN${RESET}      t2    d`);
  assert.equal(lines[3], ` ${LOGOS.mcp}  mcp   ${GREEN}UP${RESET}        t3    d`);
});

test('screenLines: the logos stand only in the list of targets, also without colour, and no line is too wide', () => {
  const kinds = [...Object.keys(LOGOS), 'cmd'];
  for (const count of [0, 1, 3, 10, 11, 23]) {
    const api = build({ targets: Array.from({ length: count }, (_, i) => ({ target: `target${i + 1}`, kind: kinds[i % kinds.length], description: 'a long description of it' })), rows: ['10:00:00  ssh  web1  ok'] });
    for (let i = 0; i < count; i += 1) api.applyEntry({ event: i % 3 === 0 ? 'target_down' : 'target_up', target: `target${i + 1}` }, null);
    api.s.focus = 'table';
    api.s.tableSel = Math.floor(count / 2);
    for (let columns = 10; columns <= 140; columns += 1) {
      for (const color of [false, true]) {
        api.s.color = color;
        const lines = screenLines(api, { columns, rows: 30 });
        for (const line of lines) assert.ok(placesIn(stripped(line)) <= columns, `${count} targets, ${columns}: ${line}`);
        const withLogo = lines.filter((line) => PRIVATE.test(line)).length;
        // At 10 columns or more every row in view keeps its logo.
        assert.equal(withLogo, lines.slice(2, 2 + Math.min(count, 10)).filter((line) => PRIVATE.test(line)).length);
        if (count > 0) assert.ok(PRIVATE.test(lines[2]));
      }
    }
  }
});
