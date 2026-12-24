import test from 'node:test';
import assert from 'node:assert/strict';
import { makeState } from '../src/start-screen/state.js';
import {
  screenLines, tableLines, boxOver, boxKeys, popupWidth, wrapText, fit, placesIn, REVERSE, RESET, BAR_TABLE, BAR_TABLE_SECRET, BAR_LOG, BAR_BOX, KEY, QUIT_KEY,
} from '../src/start-screen/view.js';

const widthOf = (line) => placesIn(line.split(REVERSE).join('').split(RESET).join(''));
const plain = (line) => line.split(REVERSE).join('').split(RESET).join('');

function build({ targets = [], rows = [], label = 'default' } = {}) {
  const api = makeState({ label });
  api.setTargets(targets);
  for (const [i, text] of rows.entries()) api.addRow({ id: i + 1, text: ` ${text}`, project: null });
  return api;
}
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
    ' KIND      STATUS    NAME      DESCRIPTION  ALLOWED',
    ' ssh       UP        web1      web box      2 allowed',
    `${REVERSE}>postgres  DOWN      db1${RESET}`,
    ' ssh       SKIPPED   bastion1               no key',
  ]);
  // Nothing selected: no marker, no reverse video.
  assert.deepEqual(tableLines(api.s.targets, -1, 80).filter((line) => line.includes('>') || line.includes(REVERSE)), []);
});

test('tableLines: without any description the column is left out; long names are cut; rows are cut at the columns', () => {
  const api = build({ targets: [{ target: 'n'.repeat(60), kind: 'ssh', description: '' }] });
  const lines = tableLines(api.s.targets, 0, 200);
  assert.equal(lines[0], ' KIND  STATUS    NAME                                      ALLOWED');
  assert.ok(lines[1].includes(`${'n'.repeat(39)}…`));
  assert.ok(!lines[0].includes('DESCRIPTION'));
  const long = build({ targets: [{ target: 'web1', kind: 'ssh', description: 'd'.repeat(80) }] });
  const rows = tableLines(long.s.targets, -1, 200);
  assert.ok(rows[1].includes(`${'d'.repeat(39)}…`));
  for (const line of tableLines(long.s.targets, 0, 30)) assert.ok(widthOf(line) <= 30, line);
  // A status that is not known yet is empty; the last column is the text, else the count.
  const fresh = build({ targets: [WEB] });
  assert.equal(tableLines(fresh.s.targets, -1, 80)[1], ' ssh             web1  web box');
});

test('screenLines: header, table, divider, the last rows of the log, right-hand divider and the bar of the log', () => {
  const api = build({ targets: [WEB, DB], rows: Array.from({ length: 8 }, (_, i) => `row ${i + 1} uptime`) });
  api.applyEntry({ event: 'target_up', target: 'web1', count: '2 allowed' }, null);
  api.applyEntry({ event: 'target_down', target: 'db1', message: 'x' }, null);
  const lines = screenLines(api, { columns: 80, rows: 12 });
  assert.equal(lines.length, 12);
  assert.equal(lines[0], ' ksproxy  default  running  2 targets: 1 up, 1 down');
  assert.equal(lines[1], ' KIND      STATUS    NAME  DESCRIPTION  ALLOWED');
  assert.equal(lines[2], ' ssh       UP        web1  web box      2 allowed');
  assert.equal(lines[3], ' postgres  DOWN      db1');
  assert.equal(lines[4], '─'.repeat(80));
  // The log has the room that is left: the selected row is the newest, with > and reverse video.
  assert.deepEqual(lines.slice(5, 10), [' row 4 uptime', ' row 5 uptime', ' row 6 uptime', ' row 7 uptime', `${REVERSE}>row 8 uptime${RESET}`]);
  assert.equal(lines[10], `${'─'.repeat(80 - ' following'.length)} following`);
  assert.equal(lines[11], BAR_LOG.replace(' select', '').replace('t hide table', 't table'), 'the short form at 80 places');
});

test('screenLines: the table has the focus, its bars and its selected row; the log shows no selected row', () => {
  const api = build({ targets: [WEB, DB], rows: ['row 1', 'row 2'] });
  api.s.focus = 'table';
  api.s.tableSel = 1;
  let lines = screenLines(api, { columns: 120, rows: 12 });
  assert.equal(lines[2], ' ssh                 web1  web box');
  assert.ok(lines[3].startsWith(`${REVERSE}>postgres`));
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

test('screenLines: a table of many targets takes at most half of the rows, follows the selection and tells the rest', () => {
  const names = ['web1', 'web2', 'web3', 'db1', 'db2', 'bastion1', 'bastion2', 'cache1'];
  const api = build({ targets: names.map((target) => ({ target, kind: 'ssh', description: '' })), rows: ['one'] });
  let lines = screenLines(api, { columns: 60, rows: 14 });
  // room = 5: four targets and the line of the rest.
  assert.equal(lines[1].trim().startsWith('KIND'), true);
  assert.deepEqual(lines.slice(2, 6).map((line) => line.split(/\s+/).filter(Boolean).pop()), ['web1', 'web2', 'web3', 'db1']);
  assert.equal(lines[6], '   … 4 more targets');
  assert.equal(lines[7], '─'.repeat(60));
  api.s.focus = 'table';
  api.s.tableSel = 6;
  lines = screenLines(api, { columns: 60, rows: 14 });
  assert.deepEqual(lines.slice(2, 6).map((line) => plain(line).split(/\s+/).filter(Boolean).pop()), ['db1', 'db2', 'bastion1', 'bastion2']);
  assert.ok(lines[5].startsWith(`${REVERSE}>`));
  assert.equal(lines.length, 14);
  // The log keeps a row at least.
  assert.equal(screenLines(api, { columns: 60, rows: 5 }).length, 5);
  assert.equal(screenLines(api, { columns: 60, rows: 1 }).length, 1);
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

test('boxOver: rounded corners, the title in the top line, the keys in the bottom line; a text that fits has no bar and no count', () => {
  const base = Array.from({ length: 12 }, (_, i) => `base ${i}`);
  const out = boxOver(base, { title: 'web1', lines: ['one', 'two'], scroll: 0 }, { columns: 40, rows: 12 });
  assert.deepEqual(out, [
    'base 0', 'base 1', 'base 2', 'base 3',
    topRow('web1', 40), textRow('one', 40), textRow('two', 40), bottomRow(CLOSE_KEYS, 40),
    'base 8', 'base 9', 'base 10', 'base 11',
  ]);
  assert.equal(out[4], `╭─ web1 ${'─'.repeat(31)}╮`);
  assert.deepEqual(out.slice(4, 8).map(placesIn), [40, 40, 40, 40]);
  assert.equal(base[4], 'base 4');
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
  assert.deepEqual(place(2, 12), [4, 4]);
  assert.deepEqual(place(3, 12), [3, 4]);
  assert.deepEqual(place(7, 12), [1, 2]);
  assert.deepEqual(place(8, 12), [1, 1]);
  // The header and the keys bar stay in sight, however long the text is.
  assert.deepEqual(place(50, 12), [1, 1]);
});

test('boxOver with colour: the screen behind is dimmed, without its own codes, also beside a box that is at most 100 wide', () => {
  const row = `${REVERSE}>${'b'.repeat(119)}${RESET}`;
  const base = [`\u001b[32mUP\u001b[0m header`, row, row, row, row, '', `${KEY}q${RESET} quit`];
  const out = boxOver(base, { title: 't', lines: ['x'], scroll: 0 }, { columns: 120, rows: 7, color: true });
  const side = dim(`${'b'.repeat(10)}`);
  assert.deepEqual(out, [
    dim('UP header'),
    dim(`>${'b'.repeat(119)}`),
    `${dim(`>${'b'.repeat(9)}`)}${topRow('t', 100)}${side}`,
    `${dim(`>${'b'.repeat(9)}`)}${textRow('x', 100)}${side}`,
    `${dim(`>${'b'.repeat(9)}`)}${bottomRow(CLOSE_KEYS, 100)}${side}`,
    '',
    dim('q quit'),
  ]);
  // Rows that the screen behind does not have are blank beside the box.
  assert.equal(boxOver(['only'], { title: 't', lines: ['x'], scroll: 0 }, { columns: 20, rows: 5, color: true })[1], topRow('t', 20));
  // Without colour nothing is dimmed, and the rows of the box have blanks beside it.
  const plain = boxOver(base, { title: 't', lines: ['x'], scroll: 0 }, { columns: 120, rows: 7 });
  assert.equal(plain[0], base[0]);
  assert.equal(plain[2], `${' '.repeat(10)}${topRow('t', 100)}`);
});

test('boxOver: wide signs keep the edges of the box in their places, in the text and behind the box', () => {
  const wide = '\u4e2d'.repeat(60);
  const base = [wide, wide, `a${wide}`, `a${wide}`, wide];
  const out = boxOver(base, { title: '\u4e2d', lines: ['\u4e2d'.repeat(48), 'e\ufe0f'], scroll: 0 }, { columns: 102, rows: 6, color: true });
  for (const line of out.slice(1, 5)) assert.equal(widthOf(line.split(DIM).join('')), 102, JSON.stringify(line));
  assert.ok(out[1].startsWith(' ╭─ \u4e2d '), out[1]);
  // A wide sign that the edge of the box would cut is a blank there; no emoji form sign is left, which a terminal may draw wider.
  assert.ok(out[2].startsWith(`${dim('a')}│ `), out[2]);
  assert.ok(out[3].includes('│ e '));
  assert.ok(!out.join('').includes('\ufe0f'));
});

test('the keys bars: v view and a agent in all three, and the box has its own keys', () => {
  assert.equal(BAR_TABLE, ' ↑↓ select  r reconnect  v view  a agent  tab switch  t hide table  q quit');
  assert.equal(BAR_TABLE_SECRET, ' ↑↓ select  r reconnect  s secret  v view  a agent  tab switch  t hide table  q quit');
  assert.equal(BAR_LOG, ' ↑↓ select  v view  / search  g id  f follow  a agent  tab switch  t hide table  q quit');
  assert.equal(BAR_BOX, ' ↑↓ PgUp PgDn scroll · v or Esc close');
});

test('a window too narrow for a keys bar gets its short form, so that every key fits in 80 places', () => {
  assert.equal(barOf(80, { color: false }), ' ↑↓  v view  / search  g id  f follow  a agent  tab switch  t table  q quit');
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
  assert.equal(barOf(100), ` ${cyan('↑↓')} select  ${cyan('v')} view  ${cyan('/')} search  ${cyan('g')} id  ${cyan('f')} follow  ${cyan('a')} agent  ${cyan('tab')} switch  ${cyan('t')} hide table  ${red('q')} quit`);
  assert.equal(barOf(100, { focus: 'table' }), ` ${cyan('↑↓')} select  ${cyan('r')} reconnect  ${cyan('v')} view  ${cyan('a')} agent  ${cyan('tab')} switch  ${cyan('t')} hide table  ${red('q')} quit`);
  assert.equal(barOf(100, { focus: 'table', secret: true }), ` ${cyan('↑↓')} select  ${cyan('r')} reconnect  ${cyan('s')} secret  ${cyan('v')} view  ${cyan('a')} agent  ${cyan('tab')} switch  ${cyan('t')} hide table  ${red('q')} quit`);
  assert.equal(barOf(100, { mode: { type: 'box' } }), ` ${cyan('↑↓')} ${cyan('PgUp')} ${cyan('PgDn')} scroll · ${cyan('v')} or ${cyan('Esc')} close`);
  // The controller gives the words that the box itself shows.
  assert.equal(barOf(100, { mode: { type: 'box', keys: ' v or Esc close' } }), ` ${cyan('v')} or ${cyan('Esc')} close`);
  assert.equal(barOf(100, { color: false }), BAR_LOG);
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
  const tab = barOf(80, { color: false }).indexOf('tab');
  assert.ok(barOf(tab + 3).endsWith('  ta…'));
  assert.ok(barOf(tab + 4).endsWith(`  ${cyan('tab')}…`));
});

test('screenLines: a question, a note, a search and an id input on the bottom line stay plain, also with a box open', () => {
  assert.equal(barOf(80, { mode: { type: 'prompt', bottom: ' q v esc: ' } }), ' q v esc: ');
  assert.equal(barOf(80, { note: 'v q' }), ' v q');
  assert.equal(barOf(80, { note: 'v q', mode: { type: 'box' } }), ' v q');
  assert.equal(barOf(80, { mode: { type: 'search', bottom: ' / q▌' } }), ' / q▌');
  assert.equal(barOf(80, { mode: { type: 'id', bottom: ' id: f▌' } }), ' id: f▌');
});

test('popupWidth: that of the box of v, wider when a line needs it, never wider than the window', () => {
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
    title: 't', lines: ['x'], scroll: 0, width: 110, close: 'a',
  }, size);
  assert.equal(out[2], `     ${topRow('t', 110)}`);
  assert.equal(out[4], `     ${bottomRow('a or Esc close', 110)}`);
  assert.equal(barOf(100, { mode: { type: 'box', keys: ' a or Esc close' } }), ` ${cyan('a')} or ${cyan('Esc')} close`);
});
