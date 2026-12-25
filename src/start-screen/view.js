import { PORT_GLYPH, PORT_KIND, statusColor } from '../audit.js';
import { KINDS } from '../kinds/index.js';
import { signPlaces } from './places.js';
import { countStatus, summaryOf } from './state.js';

// The rows of the screen of ksproxy start --interactive, from the state of state.js and the size of the terminal: pure.
// Every row is at most `columns` places wide. The only codes in them are REVERSE, the colours of a status, KEY, QUIT_KEY, DIM
// and RESET, which term.js lets through.

const CSI = '\u001b[';
export const REVERSE = `${CSI}7m`;
export const RESET = `${CSI}0m`;
// The screen behind a box and the hint of an input, with colour.
const DIM = `${CSI}2m`;
// A key of the keys bar in bold cyan, the key that quits in bold red.
const KEY_CODE = '1;36';
const QUIT_CODE = '1;31';
export const KEY = `${CSI}${KEY_CODE}m`;
export const QUIT_KEY = `${CSI}${QUIT_CODE}m`;
export const BAR_TABLE = ' ↑↓ select  r reconnect  v view  a agent  tab switch  t hide table  q quit';
export const BAR_TABLE_SECRET = ' ↑↓ select  r reconnect  s secret  v view  a agent  tab switch  t hide table  q quit';
export const BAR_LOG = ' ↑↓ select  v view  / search  h history  f follow  a agent  tab switch  t hide table  q quit';
export const BAR_BOX = ' ↑↓ PgUp PgDn scroll · v or Esc close';
const GAP = '  ';
const MAX_NAME = 40;
const MAX_DESCRIPTION = 40;
// The most rows of targets that the list shows at once.
const LIST_ROWS = 10;
const STATUS_WIDTH = 8;
// The logo of a kind in the list of targets, by the label of the kind: an icon of ksproxy's own font, one place.
const GLYPHS = new Map([...KINDS.map((kind) => [kind.label, kind.glyph]), [PORT_KIND, PORT_GLYPH]]);
// The kind of a row of the list: its logo, one blank place that a wide drawing of the glyph may cover, a space and the
// letters. A kind that the owner defines has no logo, and a blank in its place.
const kindCell = (label) => `${GLYPHS.get(label) ?? ' '}  ${label}`;

export function placesIn(text) {
  let places = 0;
  for (const sign of text) places += signPlaces(sign);
  return places;
}

// The text cut to max places, with an ellipsis in its last place when it was cut; a text that fits stays whole.
export function fit(text, max) {
  if (max <= 0) return '';
  if (placesIn(text) <= max) return text;
  let kept = '';
  let places = 0;
  for (const sign of text) {
    if (places + signPlaces(sign) > max - 1) break;
    kept += sign;
    places += signPlaces(sign);
  }
  return `${kept}…`;
}

const pad = (text, width) => text + ' '.repeat(Math.max(0, width - placesIn(text)));
// The text cut to width places, with no ellipsis, and padded with spaces to that width.
function cutPad(text, width) {
  let kept = '';
  let places = 0;
  for (const sign of text) {
    if (places + signPlaces(sign) > width) break;
    kept += sign;
    places += signPlaces(sign);
  }
  return pad(kept, width);
}
const reverse = (text) => `${REVERSE}${text}${RESET}`;

// The word at [at, at + len) of an already cut text in the colour code, when the cut left the whole word.
function paintWord(text, at, len, code) {
  const kept = text.endsWith('…') ? text.length - 1 : text.length;
  if (code === undefined || at + len > kept) return text;
  return `${text.slice(0, at)}${CSI}${code}m${text.slice(at, at + len)}${RESET}${text.slice(at + len)}`;
}

// The short form of a keys bar, for a window too narrow for all of it: every key stays, with fewer words. The bar of the
// log, with its h, has two steps more for a window below 80 places: h hist, then tab.
function shortBar(bar, columns) {
  const short = bar.replace('↑↓ select', '↑↓').replace('t hide table', 't table');
  if (placesIn(short) <= columns || !short.includes('h history')) return short;
  const shorter = short.replace('h history', 'h hist');
  return placesIn(shorter) <= columns ? shorter : shorter.replace('tab switch', 'tab');
}

// The keys of a bar: the word that starts each of its parts, or for the bar of a box, which words them in one line, each key.
const PART_KEYS = /(?<=^ |  )\S+/g;
const BOX_KEYS = /↑↓|PgUp|PgDn|\b[av]\b|Esc/g;

// A keys bar, or its short form, cut to the width. With colour, each key that `keys` finds is painted when the cut left the whole key:
// from the last to the first, so that the codes of one do not move the place of the next.
function keyBar(full, columns, color, keys = PART_KEYS) {
  const bar = placesIn(full) <= columns ? full : shortBar(full, columns);
  const text = fit(bar, columns);
  if (!color) return text;
  return [...bar.matchAll(keys)].reduceRight((out, { 0: key, index }) => paintWord(out, index, key.length, key === 'q' ? QUIT_CODE : KEY_CODE), text);
}

// The bottom line of an input with its hint behind it, cut to the width, the hint dim with colour.
function hinted(held, hint, columns, color) {
  const line = fit(`${held}${GAP} ${hint}`, columns);
  const from = held.length + GAP.length + 1;
  return color && line.length > from ? `${line.slice(0, from)}${DIM}${line.slice(from)}${RESET}` : line;
}

// The text with every place of `needle` (any case) in reverse video.
function highlight(text, needle) {
  const low = text.toLowerCase();
  const find = needle.toLowerCase();
  // A change of case that changes the length would move the places: such a row is shown without the highlight.
  if (low.length !== text.length) return text;
  let out = '';
  let from = 0;
  for (let at = low.indexOf(find); at !== -1; at = low.indexOf(find, from)) {
    out += text.slice(from, at) + reverse(text.slice(at, at + find.length));
    from = at + find.length;
  }
  return out + text.slice(from);
}

// The table: its header and one row per target. The columns are as wide as their longest text among `all`, the whole list, of
// which `targets` may be the rows in view, so that they do not move while it scrolls (the name and the description at most 40), the last column is never padded. With a bar (a sign for each target) the rows of the targets are cut one place
// earlier and the sign stands in the last column, outside the reverse video of the selected row.
export function tableLines(targets, selected, columns, color = false, bar = null, all = targets) {
  const kind = Math.max(4, ...all.map((t) => placesIn(kindCell(t.kind))));
  const name = Math.min(MAX_NAME, Math.max(4, ...all.map((t) => placesIn(t.name))));
  const description = Math.min(MAX_DESCRIPTION, Math.max(11, ...all.map((t) => placesIn(t.description))));
  const withDescription = all.some((t) => t.description !== '');
  const line = (marker, k, status, n, d, last) => `${marker}${pad(k, kind)}${GAP}${pad(status, STATUS_WIDTH)}${GAP}${pad(fit(n, name), name)}${GAP}${withDescription ? `${pad(fit(d, description), description)}${GAP}` : ''}${last}`.trimEnd();
  const lines = [fit(line(' ', 'KIND', 'STATUS', 'NAME', 'DESCRIPTION', 'ALLOWED'), columns)];
  const width = bar === null ? columns : columns - 1;
  targets.forEach((t, i) => {
    const cell = kindCell(t.kind);
    const text = fit(line(i === selected ? '>' : ' ', cell, t.status ?? '', t.name, t.description, t.text !== '' ? t.text : t.count), width);
    const code = color && t.status !== undefined ? statusColor(t.status) : undefined;
    const row = i === selected ? reverse(text) : paintWord(text, 1 + pad(cell, kind).length + GAP.length, (t.status ?? '').length, code);
    lines.push(bar === null ? row : `${row}${' '.repeat(Math.max(0, width - placesIn(text)))}${bar[i]}`);
  });
  return lines;
}

// The rows of targets that the list shows on a screen of `rows` rows: at most LIST_ROWS, and never more than half of the
// rows, so that the log keeps its place; at least two, but no more than stand below the header of the table, so that the
// selected one is not cut off.
export const listSize = (total, rows) => Math.min(total, LIST_ROWS, Math.max(2, Math.floor((rows - 4) / 2)), Math.max(1, rows - 2));

// The line under the list: the targets in view of a list that scrolls (`range`, else ''), then how many targets are up and
// down, then the divider. In a narrow window the up count goes first, then the range, and then the rest is cut. With colour a
// count above 0 is in the colour of its status.
function listDivider(range, targets, columns, color) {
  const [up, down] = ['UP', 'DOWN'].map((status) => ({ number: countStatus(targets, status), code: statusColor(status) }));
  up.words = `${up.number} up`;
  down.words = `${down.number} down`;
  const forms = [[range, up.words, down.words], [range, down.words], [down.words]].map((parts) => ` ${parts.filter(Boolean).join(' · ')} `);
  const full = forms.find((form) => placesIn(form) <= columns) ?? forms.at(-1);
  const text = fit(full, columns);
  // The down count is painted first: it stands last, so its codes do not move the place of the up count.
  const painted = [down, up].reduce((out, { number, words, code }) => (color && number > 0 && full.includes(words) ? paintWord(out, full.indexOf(words), words.length, code) : out), text);
  return `${painted}${'─'.repeat(columns - placesIn(text))}`;
}

// The whole screen as rows. What is not given (no terminal size) is the caller's concern: columns and rows are positive.
// `bottom` is the text of the bottom line when a question or an input holds it, else null for the bar of keys.
export function screenLines(api, { columns, rows }) {
  const { s } = api;
  const out = [];
  const states = summaryOf(s.targets);
  out.push(fit(` ksproxy  ${s.label}  running  ${states}`, columns));
  let divider = '─'.repeat(columns);
  if (!s.hideTable && s.targets.length > 0) {
    const total = s.targets.length;
    const size = listSize(total, rows);
    // The window follows the selection.
    const first = Math.max(0, Math.min(s.tableSel - size + 1, total - size));
    const bar = size < total ? scrollBar(total, first, size) : null;
    const range = bar === null ? '' : `${first + 1}-${first + size} of ${total}`;
    divider = listDivider(range, s.targets, columns, s.color);
    out.push(...tableLines(s.targets.slice(first, first + size), s.focus === 'table' ? s.tableSel - first : -1, columns, s.color, bar, s.targets));
  }
  out.push(divider);
  const height = Math.max(1, rows - out.length - 2);
  const { list, top, at } = api.windowFor(height);
  const needle = s.search.text;
  for (let i = top; i < Math.min(list.length, top + height); i += 1) {
    const marked = s.focus === 'log' && i === at;
    const row = list[i];
    // The marker line of the key h is filled to the width, and a search marks nothing in it.
    const whole = row.marker ? `${row.text}${'─'.repeat(Math.max(0, columns - placesIn(row.text)))}` : row.text;
    const text = fit(marked ? `>${whole.slice(1)}` : whole, columns);
    if (marked) out.push(reverse(text));
    else if (needle !== '' && !row.marker) out.push(highlight(text, needle));
    else out.push(s.color && list[i].paint !== undefined ? paintWord(text, list[i].paint.at, list[i].paint.len, list[i].paint.code) : text);
  }
  while (out.length < rows - 2) out.push('');
  const right = ` ${api.dividerText()}`;
  out.push(`${'─'.repeat(Math.max(0, columns - placesIn(right)))}${fit(right, columns)}`);
  const boxed = s.mode?.type === 'box';
  let bar = BAR_LOG;
  if (boxed) bar = s.mode.keys ?? BAR_BOX;
  else if (s.focus === 'table') bar = api.canSecret?.() === true ? BAR_TABLE_SECRET : BAR_TABLE;
  const held = s.mode?.bottom ?? (s.note !== '' ? ` ${s.note}` : undefined);
  const hint = s.mode?.hint;
  if (held === undefined) out.push(keyBar(bar, columns, s.color, boxed ? BOX_KEYS : PART_KEYS));
  else out.push(hint === undefined ? fit(held, columns) : hinted(held, hint, columns, s.color));
  return out.slice(0, rows);
}

// The box of the key v is always BOX_WIDTH wide with BOX_TEXT rows of text, less in a smaller window. That of the key a
// grows with its text: popupWidth wide, at least CONNECT_WIDTH, and as high as its lines. A smaller screen than these
// shows no box.
const BOX_WIDTH = 72;
const BOX_TEXT = 15;
const CONNECT_WIDTH = 100;
const BOX_MIN_COLUMNS = 20;
const BOX_MIN_ROWS = 5;
// The keys in the bottom line of a box: the first that fits, and the last fits the narrowest box. Only a text longer than
// the box is scrolled.
// close is the key that opened the box and closes it too.
const closeKeys = (close) => `${close} or Esc close`;
const scrollKeys = (close) => [`↑↓ PgUp PgDn scroll · ${closeKeys(close)}`, `↑↓ scroll · ${closeKeys(close)}`, closeKeys(close)];
const CODE = /\u001b\[[0-9;]*m/g;
// The emoji form selector: some terminals draw the sign before it two places wide, which would move the edge of a box.
const EMOJI_FORM = /\ufe0f/g;

const boxWidth = (columns) => Math.min(columns, BOX_WIDTH);
const boxFits = ({ columns, rows }) => columns >= BOX_MIN_COLUMNS && rows >= BOX_MIN_ROWS;
// The places of the text in a row of the box of v, and the rows of text that a box of a screen of `rows` rows has at most:
// with `grows`, the box of the key a, as many as the window has.
export const boxInner = (columns) => boxWidth(columns) - 4;
export const boxRoom = (rows, grows = false) => Math.max(1, Math.min(rows - 4, grows ? Infinity : BOX_TEXT));
// The width of a box whose lines are not to be wrapped: CONNECT_WIDTH, or as much more as the longest line needs, up to
// the window.
export const popupWidth = (lines, columns) => Math.min(columns, Math.max(CONNECT_WIDTH, ...lines.map((line) => placesIn(line) + 4)));
// The first line shown: not before the first one, and not so far that the box ends below the last one.
export const boxScroll = (scroll, total, rows, grows = false) => Math.max(0, Math.min(scroll, total - boxRoom(rows, grows)));

// The words for the keys of a box whose text has `total` lines, as its bottom line and the keys bar say them. A screen too
// small for a box scrolls nothing that shows.
export function boxKeys(total, size, close = 'v', width = boxWidth(size.columns), grows = false) {
  const keys = boxFits(size) && total > boxRoom(size.rows, grows) ? scrollKeys(close) : [closeKeys(close)];
  return keys.find((text) => placesIn(text) <= width - 5) ?? keys.at(-1);
}

// The bar in the right edge of a box or of the list: █ on the part in view, ░ on the rest, always at least one █. It touches
// the bottom only when the last line is in view, and with three rows or more the top only when the first one is; a bar of
// two rows shows the top until the end, and a bar of one row is █.
function scrollBar(total, start, room) {
  const size = Math.max(1, Math.min(room - 2, Math.round((room * room) / total)));
  const last = total - room;
  let at = 0;
  if (start === last) at = room - size;
  else if (start > 0 && room - size > 1) at = Math.max(1, Math.min(room - size - 1, Math.round((start / last) * (room - size))));
  return Array.from({ length: room }, (_, i) => (i >= at && i < at + size ? '█' : '░'));
}

// The text without its first `places` places; a wide sign that stands on that edge is a blank after it.
function skip(text, places) {
  let at = 0;
  let out = '';
  for (const sign of text) {
    const size = signPlaces(sign);
    if (at >= places && (out !== '' || size > 0)) out += sign;
    else {
      at += size;
      if (at > places) out += ' '.repeat(at - places);
    }
  }
  return out;
}

const dim = (text) => (text.trim() === '' ? text : `${DIM}${text}${RESET}`);

// A box in the middle of the screen, over the rows of base: the title in its top line, the keys in its bottom line, the
// text of lines (cut by wrapText or fit to the width less 4) scrolled by `scroll` rows, and, when the text is longer than the box, a bar
// in its right edge and the lines in view in the top line. The first and the last row of the screen, the header and the
// keys bar, stay in sight. With color the screen behind is dimmed. A screen too small for a box is base as it is.
export function boxOver(base, shown, { columns, rows, color = false }) {
  if (!boxFits({ columns, rows })) return base.slice(0, rows);
  const {
    title, lines, scroll, close, width = boxWidth(columns), grows = false,
  } = shown;
  const room = grows ? Math.min(rows - 4, lines.length) : boxRoom(rows);
  const height = room + 2;
  const start = boxScroll(scroll, lines.length, rows, grows);
  const scrolls = lines.length > room;
  const bar = scrolls ? scrollBar(lines.length, start, room) : [];
  let count = scrolls ? ` ${start + 1}-${start + room} of ${lines.length} ─` : '';
  if (placesIn(count) > width - 7) count = '';
  const name = title.replace(EMOJI_FORM, '');
  const heading = name === '' ? '' : fit(` ${name} `, width - 3 - placesIn(count) - (count === '' ? 0 : 1));
  const keys = ` ${boxKeys(lines.length, { columns, rows }, close, width, grows)} `;
  const inner = width - 4;
  const box = [
    `╭─${heading}${'─'.repeat(width - 3 - placesIn(heading) - placesIn(count))}${count}╮`,
    ...Array.from({ length: room }, (_, i) => `│ ${cutPad((lines[start + i] ?? '').replace(EMOJI_FORM, ''), inner)}${bar[i] ?? ' '}│`),
    `╰─${keys}${'─'.repeat(width - 3 - placesIn(keys))}╯`,
  ];
  const left = Math.floor((columns - width) / 2);
  const behind = base.map((line) => line.replace(CODE, '').replace(EMOJI_FORM, ''));
  const out = color ? behind.map(dim) : [...base];
  const top = 1 + Math.floor((rows - 2 - height) / 2);
  box.forEach((line, i) => {
    const under = color ? behind[top + i] ?? '' : '';
    const beside = color ? dim(cutPad(skip(under, left + width), columns - left - width)) : '';
    out[top + i] = `${color ? dim(cutPad(under, left)) : ' '.repeat(left)}${line}${beside}`;
  });
  return out.slice(0, rows);
}

// The text cut into lines of at most `width` places, at the signs, keeping each line of the text.
export function wrapText(text, width) {
  const lines = [];
  for (const part of String(text).split('\n')) {
    let line = '';
    let places = 0;
    for (const sign of part) {
      const size = signPlaces(sign);
      if (places + size > width) {
        lines.push(line);
        line = '';
        places = 0;
      }
      line += sign;
      places += size;
    }
    lines.push(line);
  }
  return lines;
}
