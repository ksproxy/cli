// Draws random states with the screen of the Node version and writes them to pictures.jsonl.gz, which pictures.rs draws
// again. Run from the root of the repository: node rust/crates/screen/tests/pictures.mjs
import { writeFileSync } from 'node:fs';
import { gzipSync } from 'node:zlib';
import { sanitizeForTerminal } from '../../../../src/log/audit.js';
import { makeState } from '../../../../src/start/screen/state.js';
import {
  boxInner, boxOver, boxScroll, screenLines, wrapText,
} from '../../../../src/start/screen/view.js';
import { fitRow } from '../../../../src/start/screen/term.js';

let seed = 20261;
const random = (n) => {
  seed = (seed * 48271) % 2147483647;
  return seed % n;
};
const pick = (list) => list[random(list.length)];
const chance = (percent) => random(100) < percent;
const many = (max, make) => Array.from({ length: random(max + 1) }, make);

const PIECES = ['a', 'b', 'web1', 'UP', 'up', 'q', ' ', ' ', '  ', 'é', 'ß', 'İ', 'Σ', 'ΑΣ', '中', '文', '한', 'Ａ',
  '😀', '🧪', 'e\u0301', '\u2764\ufe0f', '\u200d', '─', '▌', '┌', '…', '↑↓', '\u00a0', '\u3000', '\t', '\n', '\r',
  '\u001b[31m', '\u001b[0m', '\u001b]0;t\u0007', '\u009b', '\u202e', '\ufeff', '\u0000', '\u24ff', '■'];
const text = (max) => many(max, () => (chance(60) ? pick(['a', 'b', 'x', ' ', '1', '.']) : pick(PIECES))).join('');
const word = () => (chance(20) ? text(70) : pick(['web1', 'web2', 'db1', 'bastion1', 'cache1', 'x', '中中', 'ssh']));
const KINDS = ['ssh', 'postgres', 'local', 'http', 'k8s', '', '中', 'a-very-long-kind'];
const EVENTS = ['target_opening', 'target_up', 'target_down', 'target_skipped', 'target_warn', 'target_review',
  'target_reconnect', 'target_recovered', 'call'];
const COLUMNS = [1, 2, 3, 4, 5, 6, 8, 10, 13, 20, 28, 40, 60, 79, 80, 81, 89, 100, 101, 120, 200];
const ROWS = [1, 2, 3, 4, 5, 6, 7, 8, 10, 12, 14, 24, 40];

const cases = [];
for (let one = 0; one < 1500; one += 1) {
  const label = chance(80) ? pick(['default', 'acme', '3 projects']) : text(30);
  const color = chance(70);
  const api = makeState({ label, color });
  const chosen = many(chance(20) ? 30 : 5, () => ({
    project: chance(70) ? null : 'acme', target: word(), kind: pick(KINDS), description: chance(50) ? '' : text(60),
  }));
  api.setTargets(chosen);
  const entries = many(12, () => {
    const known = chosen.length > 0 && chance(85) ? pick(chosen) : { project: null, target: word() };
    const entry = { event: pick(EVENTS), target: known.target };
    if (chance(70)) entry.message = text(50);
    if (chance(60)) entry.count = pick(['2 allowed', '1 allowed', text(20)]);
    if (chance(40)) entry.kind = pick(KINDS);
    return [entry, known.project];
  });
  for (const [entry, project] of entries) api.applyEntry(entry, project);
  const rows = many(chance(20) ? 60 : 8, (_, i) => {
    const row = { id: i + 1, text: ` ${text(60)}`, project: null };
    if (chance(30)) row.entry = { callId: pick(['3f9a1c0b00000001', '8e21d0f400000003']), event: 'call' };
    if (chance(40)) {
      // The word of a status, at whole signs of the text as it is kept.
      const signs = [...sanitizeForTerminal(row.text.replace(/\n/g, ' '))];
      const at = random(signs.length + 1);
      const len = random(6);
      row.paint = { at: signs.slice(0, at).join('').length, len: signs.slice(at, at + len).join('').length, code: pick(['31', '32', '33']) };
    }
    return row;
  });
  const set = {
    focus: pick(['log', 'table']),
    search: chance(70) ? '' : pick(['a', 'UP', 'web', 'σ', 'ας', 'i̇', '中', ' ', 'é', 'x1']),
    note: chance(80) ? '' : text(40),
    mode: chance(70) ? null : pick([{ type: 'box' }, { type: 'box', keys: ' v or Esc close' }, { type: 'box', keys: ' ↑↓ scroll · v or Esc close' }, { type: 'search', bottom: ` / ${text(30)}▌` }, { type: 'confirm', bottom: ' stop ksproxy and close every target? y/n' }]),
    hideTable: chance(15),
  };
  const half = random(rows.length + 1);
  const moves = [];
  for (const row of rows.slice(0, half)) api.addRow(row);
  Object.assign(api.s, { focus: set.focus, note: set.note, mode: set.mode, hideTable: set.hideTable });
  api.s.search.text = set.search;
  const move = () => {
    const name = pick(['moveLog', 'moveTable', 'setFollow', 'selectIdStart', 'toggleTable', 'focusNext']);
    const arg = {
      moveLog: pick([-10, -1, -1, -1, 1, 10]), moveTable: pick([-1, 1, 1, 1, 9]), setFollow: chance(50), selectIdStart: pick(['3', '8e', 'f']),
    }[name] ?? null;
    api[name](arg);
    return [name, arg];
  };
  moves.push(...many(8, move));
  for (const row of rows.slice(half)) api.addRow(row);
  const later = many(4, move);
  const canSecret = chance(30);
  api.canSecret = () => canSecret;
  const size = { columns: pick(COLUMNS), rows: pick(ROWS) };
  // The window keeps its first row from one drawing to the next.
  const first = { columns: size.columns, rows: pick(ROWS) };
  screenLines(api, first);
  const again = many(3, move);
  const lines = screenLines(api, size);
  const state = { label, color, chosen, entries, rows, half, set, moves, later, again, canSecret };
  const made = { ...state, first, size, lines, top: api.s.top };
  // As compose draws a box over the screen: from two columns on.
  if (size.columns >= 2 && chance(40)) {
    const box = { title: text(30), raw: many(chance(20) ? 40 : 6, () => text(80)), scroll: pick([0, 0, 1, 5, 100]) };
    const wrapped = box.raw.flatMap((line) => wrapText(line, boxInner(size.columns)));
    const scroll = boxScroll(box.scroll, wrapped.length, size.rows);
    made.box = box;
    made.over = boxOver(lines, { title: box.title, lines: wrapped, scroll }, { ...size, color });
  }
  // As term writes each row, and rows that no one cleaned.
  const dirty = many(4, () => many(20, () => pick([...PIECES, '\u001b[7m', '\u001b[1;36m', '\u001b[1;3', '\u001b', '[', 'm', '\u001b[2J', '\u001b[ !m', '\u001b[32m', '\u001b[2m'])).join(''));
  made.dirty = dirty.map((line) => { const other = pick([1, 2, 7, 1000]); return [line, fitRow(line, size.columns), other, fitRow(line, other)]; });
  made.written = lines.map((line) => fitRow(line, size.columns));
  cases.push(made);
}
writeFileSync(new URL('pictures.jsonl.gz', import.meta.url), gzipSync(cases.map((one) => JSON.stringify(one)).join('\n'), { level: 9 }));
console.log(`${cases.length} pictures`);
