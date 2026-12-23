import { statusColor } from '../audit.js';
import { signPlaces } from './places.js';
import { summaryOf } from './state.js';

// The rows of the screen of ksproxy start --interactive, from the state of state.js and the size of the terminal: pure.
// Every row is at most `columns` places wide. The only codes in them are REVERSE, the colours of a status, KEY, QUIT_KEY and
// RESET, which term.js lets through.

const CSI = '\u001b[';
export const REVERSE = `${CSI}7m`;
export const RESET = `${CSI}0m`;
// A key of the keys bar in bold cyan, the key that quits in bold red.
const KEY_CODE = '1;36';
const QUIT_CODE = '1;31';
export const KEY = `${CSI}${KEY_CODE}m`;
export const QUIT_KEY = `${CSI}${QUIT_CODE}m`;
export const BAR_TABLE = ' ↑↓ select  r reconnect  v view  c connect  tab switch  t hide table  q quit';
export const BAR_TABLE_SECRET = ' ↑↓ select  r reconnect  s secret  v view  c connect  tab switch  t hide table  q quit';
export const BAR_LOG = ' ↑↓ select  v view  / search  g id  f follow  c connect  tab switch  t hide table  q quit';
export const BAR_BOX = ' ↑↓ scroll  v hide  esc hide';
const GAP = '  ';
const MAX_NAME = 40;
const MAX_DESCRIPTION = 40;
const STATUS_WIDTH = 8;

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

// The short form of a keys bar, for a window too narrow for all of it: every key stays, with fewer words.
const shortBar = (bar) => bar.replace('↑↓ select', '↑↓').replace('t hide table', 't table');

// A keys bar, or its short form, cut to the width. With colour, the key that starts each of its parts is painted when the cut left the whole key:
// from the last to the first, so that the codes of one do not move the place of the next.
function keyBar(full, columns, color) {
  const bar = placesIn(full) <= columns ? full : shortBar(full);
  const text = fit(bar, columns);
  if (!color) return text;
  return [...bar.matchAll(/(?<=^ |  )\S+/g)].reduceRight((out, { 0: key, index }) => paintWord(out, index, key.length, key === 'q' ? QUIT_CODE : KEY_CODE), text);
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

// The table: its header and one row per target. The columns are as wide as their longest text (the name and the description
// at most 40), the last column is never padded.
export function tableLines(targets, selected, columns, color = false) {
  const kind = Math.max(4, ...targets.map((t) => placesIn(t.kind)));
  const name = Math.min(MAX_NAME, Math.max(4, ...targets.map((t) => placesIn(t.name))));
  const description = Math.min(MAX_DESCRIPTION, Math.max(11, ...targets.map((t) => placesIn(t.description))));
  const withDescription = targets.some((t) => t.description !== '');
  const line = (marker, k, status, n, d, last) => `${marker}${pad(k, kind)}${GAP}${pad(status, STATUS_WIDTH)}${GAP}${pad(fit(n, name), name)}${GAP}${withDescription ? `${pad(fit(d, description), description)}${GAP}` : ''}${last}`.trimEnd();
  const lines = [fit(line(' ', 'KIND', 'STATUS', 'NAME', 'DESCRIPTION', 'ALLOWED'), columns)];
  targets.forEach((t, i) => {
    const text = fit(line(i === selected ? '>' : ' ', t.kind, t.status ?? '', t.name, t.description, t.text !== '' ? t.text : t.count), columns);
    const code = color && t.status !== undefined ? statusColor(t.status) : undefined;
    lines.push(i === selected ? reverse(text) : paintWord(text, 1 + kind + GAP.length, (t.status ?? '').length, code));
  });
  return lines;
}

// The whole screen as rows. What is not given (no terminal size) is the caller's concern: columns and rows are positive.
// `bottom` is the text of the bottom line when a question or an input holds it, else null for the bar of keys.
export function screenLines(api, { columns, rows }) {
  const { s } = api;
  const out = [];
  const states = summaryOf(s.targets);
  out.push(fit(` ksproxy  ${s.label}  running  ${states}`, columns));
  const showTable = !s.hideTable && s.targets.length > 0;
  if (showTable) {
    // The table never takes more than half of the rows: the others are one line, and the window follows the selection.
    const room = Math.max(2, Math.floor((rows - 4) / 2));
    const size = s.targets.length > room ? room - 1 : s.targets.length;
    const first = Math.max(0, Math.min(s.tableSel - size + 1, s.targets.length - size));
    out.push(...tableLines(s.targets.slice(first, first + size), s.focus === 'table' ? s.tableSel - first : -1, columns, s.color));
    if (size < s.targets.length) out.push(fit(`   … ${s.targets.length - size} more targets`, columns));
  }
  out.push('─'.repeat(columns));
  const height = Math.max(1, rows - out.length - 2);
  const { list, top, at } = api.windowFor(height);
  const needle = s.search.text;
  for (let i = top; i < Math.min(list.length, top + height); i += 1) {
    const marked = s.focus === 'log' && i === at;
    const text = fit(marked ? `>${list[i].text.slice(1)}` : list[i].text, columns);
    if (marked) out.push(reverse(text));
    else if (needle !== '') out.push(highlight(text, needle));
    else out.push(s.color && list[i].paint !== undefined ? paintWord(text, list[i].paint.at, list[i].paint.len, list[i].paint.code) : text);
  }
  while (out.length < rows - 2) out.push('');
  const divider = api.dividerText();
  const right = ` ${divider}`;
  out.push(`${'─'.repeat(Math.max(0, columns - placesIn(right)))}${fit(right, columns)}`);
  let bar = BAR_LOG;
  if (s.mode?.type === 'box') bar = BAR_BOX;
  else if (s.focus === 'table') bar = api.canSecret?.() === true ? BAR_TABLE_SECRET : BAR_TABLE;
  const held = s.mode?.bottom ?? (s.note !== '' ? ` ${s.note}` : undefined);
  out.push(held === undefined ? keyBar(bar, columns, s.color) : fit(held, columns));
  return out.slice(0, rows);
}

// A box in the middle of the screen: title and lines (already cut to the room by wrapText), scrolled by `scroll` rows.
// The first and the last row, the header and the keys bar, stay in sight.
export function boxOver(base, { title, lines, scroll }, { columns, rows }) {
  const width = Math.min(columns, 100);
  const inner = width - 4;
  const height = Math.min(rows - 2, lines.length + 2);
  const room = height - 2;
  const start = Math.max(0, Math.min(scroll, Math.max(0, lines.length - room)));
  const left = ' '.repeat(Math.floor((columns - width) / 2));
  const frame = (text) => `${left}│ ${cutPad(text, inner)} │`;
  const heading = fit(` ${title} `, width - 2);
  const box = [
    `${left}┌${heading}${'─'.repeat(Math.max(0, width - 2 - placesIn(heading)))}┐`,
    ...lines.slice(start, start + room).map(frame),
  ];
  box.push(`${left}└${'─'.repeat(width - 2)}┘`);
  const out = [...base];
  const top = 1 + Math.floor((rows - 2 - height) / 2);
  box.forEach((line, i) => { out[top + i] = line; });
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
