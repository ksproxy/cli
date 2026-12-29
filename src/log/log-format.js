import {
  DEFAULT_WIDTH, clipEntry, logFields, sanitizeForTerminal, statusColor,
} from './audit.js';
import { NAME_RE } from '../inventory/checks.js';
import { PROJECT_DEFAULT } from '../inventory/paths.js';
import { clip } from '../cli/text.js';
import { sayText } from '../texts/say.js';

// The lines of the live log of ksproxy start and of ksproxy log, and of ksproxy doctor: the format, read once from the
// owner's --log-format, and a printer that builds each line with it. A format is { json: true } or { parts }, a list of { text } and
// { field }. Every value comes from logFields of src/log/audit.js, cleaned there; the pattern is read once, at the start,
// so a value that holds a brace is never read as a field.

const FLAG = '--log-format';
export const FIELDS = ['id', 'time', 'date', 'kind', 'project', 'target', 'name', 'status', 'duration', 'command'];
const FIELD_LIST = sayText('formatFields', { list: FIELDS.slice(0, -1).map((field) => `{${field}}`).join(', '), last: `{${FIELDS.at(-1)}}` });
// The two signs of a field, which a text of the list takes as values.
const BRACES = { open: '{', close: '}' };
// The width that a field is padded to when another field follows it; project, target and name get theirs from
// setNames, and command is never padded. duration is set to the right.
export const ID_WIDTH = 8;
const FIXED = {
  id: ID_WIDTH, time: 8, date: 10, kind: 4, status: 8, duration: 6, command: 0,
};
const MIN_NAME = 10;
const MAX_NAME = 40;
// The smallest width of the target field, so that the lines of agent and session line up with short targets.
const MIN_TARGET = 7;

// The id of a call as it is shown: the first ID_WIDTH characters of its callId (16 lower-case hex characters), else empty:
// a row that is no call, or an old entry without a callId.
export function idOf(entry) {
  const id = entry?.callId;
  return typeof id === 'string' && /^[0-9a-f]{16}$/.test(id) ? id.slice(0, ID_WIDTH) : '';
}

function failed(text) {
  return { error: `${FLAG}: ${text}` };
}

// Reads a pattern from the left: {{ and }} give a brace, {FIELD} a field, any other text stays as it is. { format } or
// { error }: a sign that sanitizeForTerminal would write out, an unknown or empty field, a brace without its partner,
// or a pattern without a field. The word json alone gives { json: true }.
export function parseLogFormat(text) {
  if (text === 'json') return { format: { json: true } };
  const unsafe = [...text].find((ch) => sanitizeForTerminal(ch) !== ch);
  if (unsafe !== undefined) return failed(sayText('formatUnsafeSign', { sign: sanitizeForTerminal(unsafe) }));
  const parts = [];
  let plain = '';
  let at = 0;
  while (at < text.length) {
    const pair = text.slice(at, at + 2);
    if (pair === '{{' || pair === '}}') {
      plain += pair[0];
      at += 2;
    } else if (text[at] === '}') {
      return failed(sayText('formatNoOpen', { at: at + 1, ...BRACES }));
    } else if (text[at] === '{') {
      const end = text.indexOf('}', at + 1);
      const open = text.indexOf('{', at + 1);
      if (end === -1 || (open !== -1 && open < end)) return failed(sayText('formatNoClose', { at: at + 1, ...BRACES }));
      const field = text.slice(at + 1, end);
      if (!FIELDS.includes(field)) return failed(sayText('formatUnknownField', { field: `{${field}}`, fields: FIELD_LIST }));
      if (plain !== '') parts.push({ text: plain });
      plain = '';
      parts.push({ field });
      at = end + 1;
    } else {
      plain += text[at];
      at += 1;
    }
  }
  if (plain !== '') parts.push({ text: plain });
  if (!parts.some((part) => part.field !== undefined)) return failed(sayText('formatNoField', { fields: FIELD_LIST }));
  return { format: { parts } };
}

// The default lines: time, kind, name, status, duration and command, two spaces apart. Frozen, as every printer shares it.
const DEFAULT_PATTERN = '{time}  {kind}  {name}  {status}  {duration}  {command}';
const freezeParts = (pattern) => Object.freeze(parseLogFormat(pattern).format.parts.map((part) => Object.freeze(part)));
export const DEFAULT_FORMAT = Object.freeze({ parts: freezeParts(DEFAULT_PATTERN) });
// The default lines of a terminal with the date before the time: the earlier rows of the screen of start --interactive.
export const DATED_FORMAT = Object.freeze({ parts: freezeParts(`{id}  {date} ${DEFAULT_PATTERN}`) });
// The default lines of a terminal, with the id of the call first (blank for a row that is no call): ksproxy start and
// ksproxy log give it, and only the default layout gets the column on its own; a pattern shows an id where it names {id}.
const ID_PARTS = freezeParts(`{id}  ${DEFAULT_PATTERN}`);
const partsFor = (parts, withId) => (withId && parts === DEFAULT_FORMAT.parts ? ID_PARTS : parts);

// The widths of project, target and name for a list of names: each item a chosen target { project, target }, project
// null for the default, or a name given whole { name }, which counts for the name column alone. A target that breaks
// the rule for target names does not count. The name column is at least MIN_NAME and at most maxName wide, the target
// field at least MIN_TARGET.
function widthsOf(list, several, maxName) {
  const widths = { project: 0, target: 0, name: 0 };
  for (const item of list) {
    if (typeof item.name === 'string') {
      widths.name = Math.max(widths.name, sanitizeForTerminal(item.name).length);
    } else if (typeof item.target === 'string' && NAME_RE.test(item.target)) {
      const owner = item.project ?? PROJECT_DEFAULT;
      widths.project = Math.max(widths.project, owner.length);
      widths.target = Math.max(widths.target, item.target.length);
      widths.name = Math.max(widths.name, several ? owner.length + 1 + item.target.length : item.target.length);
    }
  }
  widths.name = Math.min(Math.max(widths.name, MIN_NAME), maxName);
  widths.target = Math.max(widths.target, MIN_TARGET);
  return widths;
}

// The name of a line in a column of width characters; it is never wider, because the agent chooses the target of a
// refused call, and a name that pushes the status out of its place can pass for the status of a call that ran. The
// target of logFields is plain ASCII, so a cut never leaves half of a sign. A name that fits stays whole. A name
// PROJECT/TARGET whose target passes the rule for target names is cut in its project part, down to the ellipsis alone,
// so that the target stays whole. Any other name is cut at its end.
export function fitName({ name, project, target }, width) {
  const room = width - target.length - 1;
  if (name.length <= width) return name;
  if (name !== `${project}/${target}` || !NAME_RE.test(target) || room < 1) return clip(name, width);
  return `${clip(project, room)}/${target}`;
}

// The pieces of a line: the text of each part, a field padded to its width unless it is the last field of the
// pattern, and the status apart from its padding, marked, so that it can be coloured.
function piecesOf(parts, fields, widths, name) {
  const last = parts.findLastIndex((part) => part.field !== undefined);
  const pieces = [];
  parts.forEach((part, i) => {
    const { field } = part;
    if (field === undefined) {
      pieces.push({ text: part.text });
      return;
    }
    let value = fields[field];
    if (field === 'name') value = name ?? fitName(fields, widths.name);
    if (field === 'target') value = clip(value, widths.target);
    let padded = value;
    if (i !== last) padded = field === 'duration' ? value.padStart(FIXED[field]) : value.padEnd(FIXED[field] ?? widths[field]);
    if (field === 'status') pieces.push({ text: value, status: true }, { text: padded.slice(value.length) });
    else pieces.push({ text: padded });
  });
  return pieces;
}

// The signs that take two places on a terminal: Hangul Jamo, symbols and arrows, CJK, Hangul, compatibility and
// full-width forms, and from U+10000 the blocks of wide signs: the ideographic symbols, Tangut and Khitan, the kana and
// Nushu, the Tai Xuan Jing and counting rod signs, the emoji and other pictographs, and the ideographs of planes 2 and
// 3. A range is narrow in part, so a line is sometimes cut a little early, which is safe. Not "from U+1100 up": that
// would count Vietnamese letters, the ellipsis and dashes as wide; not "from U+10000 up": that would count the letters
// of old scripts, the signs of music and the private signs as wide.
const WIDE = /[\u1100-\u115f\u2300-\u2bff\u2e80-\ua4cf\ua960-\ua97f\uac00-\ud7a3\uf900-\ufaff\ufe10-\ufe6f\uff00-\uff60\uffe0-\uffe6\u{16fe0}-\u{18d7f}\u{1aff0}-\u{1b2ff}\u{1d300}-\u{1d37f}\u{1f000}-\u{1faff}\u{20000}-\u{3fffd}]/u;
// The signs that take no place: they are drawn on the sign before them. Combining marks (not the spacing ones), the
// variation selectors and the tag signs, with which a flag of a region is written.
const NO_PLACE = /[\p{Mn}\p{Me}\ufe00-\ufe0f\u{e0000}-\u{e007f}\u{e0100}-\u{e01ef}]/u;

// The places of one sign on a terminal: 0, 1 or 2. Every other sign takes one.
export function placesOf(sign) {
  if (NO_PLACE.test(sign)) return 0;
  return WIDE.test(sign) ? 2 : 1;
}

// The line of the pieces: the spaces at the end removed, cut to max places with an ellipsis, so that the line, the
// ellipsis too, is never wider than the terminal. A sign counts the places of placesOf, and a cut never leaves half of a
// sign: the signs of no place after the last sign that is kept stay with it. With color each status that stands whole before the cut is written in the ANSI colour that
// statusColor gives it. keptUnits, the place of the cut, counts UTF-16 units, as the places of the pieces do.
export function render(pieces, max, color) {
  const plain = pieces.map((piece) => piece.text).join('').trimEnd();
  let places = 0;
  let units = 0;
  let cutUnits = -1;
  for (const sign of plain) {
    if (cutUnits === -1 && places + placesOf(sign) > max - 1) cutUnits = units;
    places += placesOf(sign);
    units += sign.length;
  }
  const cut = places > max;
  const kept = cut ? plain.slice(0, cutUnits) : plain;
  const line = cut ? `${kept}…` : plain;
  if (!color) return line;
  const keptUnits = kept.length;
  let out = '';
  let from = 0;
  let end = 0;
  for (const piece of pieces) {
    const start = end;
    end += piece.text.length;
    const code = piece.status ? statusColor(piece.text) : undefined;
    if (code === undefined || end > keptUnits) continue;
    out += `${line.slice(from, start)}\u001b[${code}m${piece.text}\u001b[0m`;
    from = end;
  }
  return out + line.slice(from);
}

// One JSON line: the project first, once, then the rest of the entry; the finished line cleaned by sanitizeForTerminal,
// as ksproxy log --json cleans the line of the file, so that a value reads back as it was.
function jsonLine(owner, entry) {
  const rest = { ...entry };
  delete rest.project;
  return sanitizeForTerminal(JSON.stringify({ project: owner, ...rest }));
}

// The events of a target whose line says UP or DOWN. Without verbose the default line ends after that word; the text
// stays in the log file, and every other format gives it.
const BARE_EVENTS = new Set(['target_up', 'target_recovered', 'target_down']);

// A printer of log lines for one project (null for the default), of a run with several projects or one. setNames gives
// the widths of project, target and name; before it is called they are the smallest ones. maxName is the widest that
// the name column gets, which a caller can lift. line builds the line of an entry, or null for an event that has no
// line, cut at width and with the status coloured when color is true; name, when given, is the text of the name column
// instead of the one built from the entry. said builds the line that a target says, never coloured and never cut but at
// the width that it gets, in the default format when the pattern has no command. With json each line is one JSON object, never cut and never
// coloured: the entry as the file holds it, cut by clipEntry, or { ts, event said, kind, target, message } for a said
// line. ruleText, for verbose, finds the text of the rule of a newer call line (ruleShown of src/log/audit.js). Without
// verbose, a default line of a target ends after UP or DOWN (BARE_EVENTS).
export function makeLogPrinter({
  format, project = null, several = false, verbose = false, maxName = MAX_NAME, ruleText,
}) {
  const owner = project ?? PROJECT_DEFAULT;
  const options = {
    project, several, verbose, ruleText,
  };
  let widths = widthsOf([], several, maxName);
  return {
    setNames(list) {
      widths = widthsOf(list, several, maxName);
    },
    line(entry, {
      width, color = false, name, showId = false,
    } = {}) {
      const fields = logFields(entry, { ...options, id: idOf(entry) });
      if (fields === null) return null;
      if (format.json) return jsonLine(owner, clipEntry(entry));
      const byDefault = format.parts === DEFAULT_FORMAT.parts || format.parts === DATED_FORMAT.parts;
      if (!verbose && byDefault && BARE_EVENTS.has(entry.event)) fields.command = '';
      const max = Number.isInteger(width) && width >= 2 ? width : DEFAULT_WIDTH;
      const given = name === undefined || name === null ? undefined : sanitizeForTerminal(name);
      return render(piecesOf(partsFor(format.parts, showId), fields, widths, given), max, color);
    },
    said({
      ts, kind, target, text,
    }, { width, showId = false } = {}) {
      if (format.json) {
        return jsonLine(owner, {
          ts, event: 'said', kind, target, message: String(text),
        });
      }
      const fields = logFields({
        ts, kind, target, text,
      }, { ...options, said: true, id: '' });
      const parts = format.parts.some((part) => part.field === 'command') ? format.parts : DEFAULT_FORMAT.parts;
      return render(piecesOf(partsFor(parts, showId), fields, widths, undefined), width ?? Infinity, false);
    },
  };
}
