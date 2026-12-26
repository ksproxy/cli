import { httpStatusOf, statusColor } from '../log/audit.js';
import { isObject } from '../inventory/checks.js';
import { HIDDEN } from './fields.js';
import { clip } from '../cli/text.js';

// The lines that leave the page process: each is built here, field by field, from values of known types. No function
// here spreads or copies an object that it is given, so a field that a file, a log entry or a later version adds never
// goes out by itself. The list of the lines and their fields stands at the top of src/web/state.js.

// The longest text of a cell of the log in the stream and in older lines (3,500 characters: a whole command in nearly every
// case); a longer one is cut and ends in …, and the whole text, up to RECORD_MAX, comes with one record. The 8 MB of the
// ring in src/web/state.js bound the memory also when every line is this long.
export const CELL_MAX = 3500;
// The longest text of a whole record, and of any other text sent.
const RECORD_MAX = 32 * 1024;
const NAME_MAX = 200;
const MAX_ITEMS = 1000;
// The names of the colours of statusColor.
const COLORS = new Map([['32', 'green'], ['33', 'yellow'], ['31', 'red']]);

// A text clipped to max characters, and ending in … when it was cut. The cut is at a character: a pair of code units that
// make one character (an emoji) is never split.
function clipChars(value, max) {
  if (value.length <= max) return value;
  const end = max - 1;
  const high = value.charCodeAt(end - 1);
  return `${value.slice(0, high >= 0xd800 && high <= 0xdbff ? end - 1 : end)}…`;
}

// A text clipped to max, or null when it is no text.
const text = (value, max = NAME_MAX) => (typeof value === 'string' ? clip(value, max) : null);
// A whole number of at least 0, else 0.
const count = (value) => (Number.isInteger(value) && value >= 0 ? value : 0);
// A whole number, or null.
const whole = (value) => (Number.isInteger(value) ? value : null);
const texts = (list, max = NAME_MAX) => (Array.isArray(list) ? list.slice(0, MAX_ITEMS).map((one) => text(one, max)).filter((one) => one !== null) : []);
const kindName = (item) => ({ kind: text(item.kind), name: text(item.name) });

export const helloLine = ({ stopping }) => ({ t: 'hello', stopping: stopping === true });

// The absolute paths of node and of the ksproxy script, for the Full paths view of Agents only: nothing else gets them.
export const pathsLine = ({ node, bin }) => ({ t: 'paths', node: text(node, RECORD_MAX), bin: text(bin, RECORD_MAX) });

export const projectsLine = ({ names, problem }) => ({ t: 'projects', names: texts(names), problem: problem === true });

export function projectLine(p) {
  return {
    t: 'project',
    project: text(p.project),
    word: text(p.word),
    own: p.own === true,
    error: text(p.error),
    startedAt: text(p.startedAt, 64),
    calls: count(p.calls),
    lastCall: text(p.lastCall, 64),
    more: count(p.more),
    targets: p.targets.slice(0, MAX_ITEMS).map(kindName),
    forwards: texts(p.forwards),
  };
}

// The rows of fieldsOf and the rules of rulesOf (src/web/fields.js), as they are given: texts only.
const fieldRows = (fields) => fields.slice(0, MAX_ITEMS).map((row) => ({ name: text(row.name), value: text(row.value, RECORD_MAX) }));
const ruleRows = (rules) => (rules === null ? null : { allow: texts(rules.allow, RECORD_MAX), block: texts(rules.block, RECORD_MAX) });

// The tree of jsonOf (src/web/fields.js), built value by value: an object has its keys (at most JSON_KEYS in all, down
// to JSON_DEPTH levels), a list has its texts (at most MAX_ITEMS), a text is cut to RECORD_MAX, a number that is finite and a
// boolean stay, and any other value is HIDDEN. null when the tree is no object.
const JSON_KEYS = 1000;
const JSON_DEPTH = 6;
function jsonValue(value, room, depth) {
  if (typeof value === 'string') return clipChars(value, RECORD_MAX);
  if (typeof value === 'boolean' || Number.isFinite(value)) return value;
  if (Array.isArray(value)) return texts(value, RECORD_MAX);
  if (!isObject(value) || depth >= JSON_DEPTH) return HIDDEN;
  const keys = Object.keys(value).slice(0, room.left);
  room.left -= keys.length;
  return Object.fromEntries(keys.map((key) => [clipChars(key, NAME_MAX), jsonValue(value[key], room, depth + 1)]));
}
const jsonTree = (tree) => (isObject(tree) ? jsonValue(tree, { left: JSON_KEYS }, 0) : null);

export function targetLine(t) {
  return {
    t: 'target',
    project: text(t.project),
    kind: text(t.kind),
    // Only for a target of an own kind: the label of the kind that the page treats it as.
    ...(t.like === undefined ? {} : { like: text(t.like) }),
    name: text(t.name),
    description: text(t.description, RECORD_MAX),
    state: text(t.state),
    since: text(t.since, 64),
    otherRules: t.otherRules === true,
    running: count(t.running),
    fields: fieldRows(t.fields),
    rules: ruleRows(t.rules),
    json: jsonTree(t.json),
  };
}

export function forwardLine(f) {
  return {
    t: 'forward',
    project: text(f.project),
    name: text(f.name),
    description: text(f.description, RECORD_MAX),
    port: whole(f.port),
    state: text(f.state),
  };
}

const bucket = ([at, allowed, denied]) => ({ at: whole(at), allowed: count(allowed), denied: count(denied) });

export function countsLine(c) {
  return {
    t: 'counts',
    project: text(c.project),
    kind: text(c.kind),
    name: text(c.name),
    hours: c.hours.map(bucket),
    minutes: c.minutes.map(bucket),
    rules: c.rules.map(([rule, allowed, denied]) => ({ rule: text(rule), allowed: count(allowed), denied: count(denied) })),
  };
}

// The cells of logFields of src/log/audit.js, of an entry after bare, with the colour of statusColor; the command cut to max.
function cellsOf(cells, max) {
  const command = cells.command;
  return {
    time: text(cells.time, 16),
    date: text(cells.date, 16),
    kind: text(cells.kind, 64),
    name: text(cells.name),
    target: text(cells.target),
    status: text(cells.status, 64),
    color: COLORS.get(statusColor(cells.status)) ?? null,
    duration: text(cells.duration, 32),
    command: clipChars(command, max),
    cut: command.length > max,
  };
}

// One line of the log: the place of its line in the file (device:inode:offset), its time in ms, and its cells.
export function logLine({
  project, at, ms, cells,
}) {
  return {
    t: 'log', project: text(project), at: text(at, 64), ms: Number.isFinite(ms) ? ms : null, ...cellsOf(cells, CELL_MAX),
  };
}

export const unlogLine = ({ project, at }) => ({ t: 'unlog', project: text(project), at: text(at, 64) });

// The fields of an entry that one record shows beside its cells, each only when it has the type it should.
const DETAIL_TEXTS = ['event', 'rule', 'ruleAt', 'rulesVersion', 'decision', 'short', 'reason', 'from', 'client', 'callId'];
const DETAIL_NUMBERS = ['exitCode', 'durationMs', 'stdoutBytes', 'stderrBytes'];

function detailOf(entry) {
  const detail = {};
  for (const name of DETAIL_TEXTS) {
    if (typeof entry[name] === 'string') detail[name] = clip(entry[name], RECORD_MAX);
  }
  for (const name of DETAIL_NUMBERS) {
    if (Number.isFinite(entry[name])) detail[name] = entry[name];
  }
  const httpStatus = httpStatusOf(entry);
  if (httpStatus !== undefined) detail.httpStatus = httpStatus;
  if (typeof entry.timedOut === 'boolean') detail.timedOut = entry.timedOut;
  if (isObject(entry.review)) {
    detail.review = { certainty: text(entry.review.certainty, 64), reason: text(entry.review.reason, RECORD_MAX) };
  }
  return detail;
}

// One whole record: an entry after bare, its cells whole (verbose, as ksproxy log -v), and its detail.
export function recordLine({
  project, at, cells, entry,
}) {
  return {
    t: 'record', project: text(project), at: text(at, 64), ...cellsOf(cells, RECORD_MAX), detail: detailOf(entry),
  };
}

export function secretsLine(s) {
  return {
    t: 'secrets',
    project: text(s.project),
    known: s.known === true,
    items: s.items.slice(0, MAX_ITEMS).map((item) => ({
      name: text(item.name),
      ...(item.env === true ? { env: true } : {}),
      ...(item.file === true ? { file: true } : {}),
      source: text(item.source),
      since: text(item.since, 64),
      state: text(item.state),
      usedBy: item.usedBy.slice(0, MAX_ITEMS).map(kindName),
    })),
  };
}

export const rememberedLine = ({ items }) => ({
  t: 'remembered',
  items: items === null ? null : items.slice(0, MAX_ITEMS).map((item) => ({ name: text(item.name), since: text(item.since, 64) })),
});

// The listener of listen.json, as readListener gives it, and the state and dates of its token: never its digest.
export function listenerLine({ record, token }) {
  if (record === null) return { t: 'listener', on: false };
  return {
    t: 'listener',
    on: true,
    addresses: texts(record.addresses),
    tls: record.tls === true,
    token: { state: text(token.state), created: text(token.created, 64), expires: text(token.expires, 64) },
    clients: record.clients.slice(0, MAX_ITEMS).map((c) => ({
      from: text(c.from, 64),
      client: text(c.client, 64),
      connected: count(c.open) > 0,
      lastCall: text(c.lastCall, 64),
      calls: count(c.calls),
      wrong: count(c.wrong),
      projects: texts(c.projects, 64),
    })),
  };
}
