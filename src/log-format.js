import {
  DEFAULT_WIDTH, clipEntry, logFields, sanitizeForTerminal, statusColor,
} from './audit.js';
import { NAME_RE } from './checks.js';
import { PROJECT_DEFAULT } from './paths.js';
import { clip } from './text.js';

// The lines of the live log of ksproxy start and of ksproxy log: the format, read once from the owner's --log-format,
// and a printer that builds each line with it. A format is { json: true } or { parts }, a list of { text } and
// { field }. Every value comes from logFields of src/audit.js, cleaned there; the pattern is read once, at the start,
// so a value that holds a brace is never read as a field.

const FLAG = '--log-format';
const FIELDS = ['time', 'date', 'kind', 'project', 'target', 'name', 'status', 'duration', 'command'];
const FIELD_LIST = `the fields are ${FIELDS.slice(0, -1).map((field) => `{${field}}`).join(', ')} and {${FIELDS.at(-1)}}`;
// The width that a field is padded to when another field follows it; project, target and name get theirs from
// setNames, and command is never padded. duration is set to the right.
const FIXED = {
  time: 8, date: 10, kind: 4, status: 8, duration: 6, command: 0,
};
const MIN_NAME = 10;
const MAX_NAME = 40;
// The smallest width of the target field, so that the lines of agent and session line up with short targets.
const MIN_TARGET = 7;

function failed(text) {
  return { error: `${FLAG}: ${text}` };
}

// Reads a pattern from the left: {{ and }} give a brace, {FIELD} a field, any other text stays as it is. { format } or
// { error }: a sign that sanitizeForTerminal would write out, an unknown or empty field, a brace without its partner,
// or a pattern without a field. The word json alone gives { json: true }.
export function parseLogFormat(text) {
  if (text === 'json') return { format: { json: true } };
  const unsafe = [...text].find((ch) => sanitizeForTerminal(ch) !== ch);
  if (unsafe !== undefined) return failed(`the pattern holds a sign that a terminal does not show as it is: ${sanitizeForTerminal(unsafe)}`);
  const parts = [];
  let plain = '';
  let at = 0;
  while (at < text.length) {
    const pair = text.slice(at, at + 2);
    if (pair === '{{' || pair === '}}') {
      plain += pair[0];
      at += 2;
    } else if (text[at] === '}') {
      return failed(`the } at character ${at + 1} has no {; write }} for a brace`);
    } else if (text[at] === '{') {
      const end = text.indexOf('}', at + 1);
      const open = text.indexOf('{', at + 1);
      if (end === -1 || (open !== -1 && open < end)) return failed(`the { at character ${at + 1} has no }; write {{ for a brace`);
      const field = text.slice(at + 1, end);
      if (!FIELDS.includes(field)) return failed(`unknown field {${field}}; ${FIELD_LIST}`);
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
  if (!parts.some((part) => part.field !== undefined)) return failed(`the pattern has no field; ${FIELD_LIST}`);
  return { format: { parts } };
}

// The default lines: time, kind, name, status, duration and command, two spaces apart. Frozen, as every printer shares it.
const DEFAULT_PATTERN = '{time}  {kind}  {name}  {status}  {duration}  {command}';
export const DEFAULT_FORMAT = Object.freeze({
  parts: Object.freeze(parseLogFormat(DEFAULT_PATTERN).format.parts.map((part) => Object.freeze(part))),
});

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

// The text cut to width UTF-16 units with an ellipsis at its end, as clip does, but never in the middle of a sign of two
// units: such a sign is dropped whole, and the cut text is then one unit shorter.
function cutAt(text, width) {
  if (text.length <= width) return text;
  let kept = text.slice(0, width - 1);
  if (/[\ud800-\udbff]$/.test(kept)) kept = kept.slice(0, -1);
  return `${kept}…`;
}

// The name of a line in a column of width characters; it is never wider, because the agent chooses the target of a
// refused call, and a name that pushes the status out of its place can pass for the status of a call that ran. A name
// that fits stays whole. A name PROJECT/TARGET whose target passes the rule for target names is cut in its project part,
// down to the ellipsis alone, so that the target stays whole. Any other name is cut at its end.
function fitName({ name, project, target }, width) {
  const room = width - target.length - 1;
  if (name.length <= width) return name;
  if (name !== `${project}/${target}` || !NAME_RE.test(target) || room < 1) return cutAt(name, width);
  return `${cutAt(project, room)}/${target}`;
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
    if (field === 'target') value = cutAt(value, widths.target);
    let whole = value;
    if (i !== last) whole = field === 'duration' ? value.padStart(FIXED.duration) : value.padEnd(FIXED[field] ?? widths[field]);
    if (field === 'status') pieces.push({ text: value, status: true }, { text: whole.slice(value.length) });
    else pieces.push({ text: whole });
  });
  return pieces;
}

// The line of the pieces: the spaces at the end removed, cut to max code points with an ellipsis, so that a cut never
// leaves half of a sign of two UTF-16 units, and with color each status that stands whole before the cut in the ANSI
// colour that statusColor gives it. whole, the place of the cut, counts UTF-16 units, as the places of the pieces do.
function render(pieces, max, color) {
  const plain = pieces.map((piece) => piece.text).join('').trimEnd();
  const signs = [...plain];
  const cut = signs.length > max;
  const kept = cut ? signs.slice(0, max - 1).join('') : plain;
  const line = cut ? `${kept}…` : plain;
  if (!color) return line;
  const whole = kept.length;
  let out = '';
  let from = 0;
  let end = 0;
  for (const piece of pieces) {
    const start = end;
    end += piece.text.length;
    const code = piece.status ? statusColor(piece.text) : undefined;
    if (code === undefined || end > whole) continue;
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

// A printer of log lines for one project (null for the default), of a run with several projects or one. setNames gives
// the widths of project, target and name; before it is called they are the smallest ones. maxName is the widest that
// the name column gets, which a caller can lift. line builds the line of an
// entry, or null for an event that has no line, cut at width and with the status coloured when color is true; name,
// when given, is the text of the name column instead of the one built from the entry. said builds the line that a
// target says, never cut and never coloured, in the default format when the pattern has no command. With json each
// line is one JSON object, never cut and never coloured: the entry as the file holds it, cut by clipEntry, or
// { ts, event said, kind, target, message } for a said line.
export function makeLogPrinter({
  format, project = null, several = false, verbose = false, maxName = MAX_NAME,
}) {
  const owner = project ?? PROJECT_DEFAULT;
  const options = { project, several, verbose };
  let widths = widthsOf([], several, maxName);
  return {
    setNames(list) {
      widths = widthsOf(list, several, maxName);
    },
    line(entry, { width, color = false, name } = {}) {
      const fields = logFields(entry, options);
      if (fields === null) return null;
      if (format.json) return jsonLine(owner, clipEntry(entry));
      const max = Number.isInteger(width) && width >= 2 ? width : DEFAULT_WIDTH;
      const given = name === undefined || name === null ? undefined : sanitizeForTerminal(name);
      return render(piecesOf(format.parts, fields, widths, given), max, color);
    },
    said({
      ts, kind, target, text,
    }) {
      if (format.json) {
        return jsonLine(owner, {
          ts, event: 'said', kind, target, message: String(text),
        });
      }
      const fields = logFields({
        ts, kind, target, text,
      }, { ...options, said: true });
      const parts = format.parts.some((part) => part.field === 'command') ? format.parts : DEFAULT_FORMAT.parts;
      return render(piecesOf(parts, fields, widths, undefined), Infinity, false);
    },
  };
}
