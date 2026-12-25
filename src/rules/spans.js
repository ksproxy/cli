import { clip } from '../cli/text.js';
import { readStatement, wordStarts } from '../kinds/engines/sql.js';

// The spans of a decision in a call as the log keeps it: the places that made the decision, each { from, to, role, g? }
// in UTF-16 units of the logged text, after its clip, for a highlight worked out when a line is shown. They come from
// the trace of a decision (marked, src/rules/allowlist.js), whose marks are in the words of the decision joined by single
// spaces, or, for { c }, in the text the reader read. The places of the words in the logged text come from wordPlaces
// of the kind; a kind without it gets none. Offsets only: never a text, a rule or an index of a rule. Nothing here
// writes to the log.

// The most spans of one decision.
export const MAX_SPANS = 32;
// The clips of clipEntry of src/log/audit.js: a command, and each of the first 50 arguments.
const COMMAND_CLIP = 2000;
const ARG_CLIP = 500;
const MAX_ARGS = 50;
// The roles of a span.
export const SPAN_ROLES = Object.freeze(['match', 'wild', 'group', 'block', 'refuse']);

// The kept length of a text clipped to max: all of it, or max - 1 before the "…" of clip.
const keptOf = (length, max) => (length <= max ? length : max - 1);

// The word of a place: where it starts in the logged text, its length, and how many of its units the logged text keeps
// as they are.
const placeOf = (at, length, kept) => ({ at, length, kept: Math.max(0, Math.min(length, kept)) });

// The places of the words of a command of ssh, local and command: the runs of characters other than space and tab,
// the words of splitCommand, in the command as clipEntry clips it. rawKept: the units of the command that the log keeps.
export function commandPlaces(command) {
  if (typeof command !== 'string') return null;
  const rawKept = keptOf(command.length, COMMAND_CLIP);
  const words = [...command.matchAll(/[^ \t]+/g)].map((m) => placeOf(m.index, m[0].length, rawKept - m.index));
  return { text: clip(command, COMMAND_CLIP), words, rawKept };
}

// The places of the arguments of a kubernetes call, as clipEntry keeps them: the first 50, each clipped to 500, joined
// by single spaces; an argument after the 50th keeps nothing.
export function argsPlaces(args) {
  if (!Array.isArray(args) || !args.every((arg) => typeof arg === 'string')) return null;
  const shown = args.slice(0, MAX_ARGS).map((arg) => clip(arg, ARG_CLIP));
  let at = 0;
  const words = args.map((arg, i) => {
    if (i >= MAX_ARGS) return placeOf(at, arg.length, 0);
    const place = placeOf(at, arg.length, keptOf(arg.length, ARG_CLIP));
    at += shown[i].length + 1;
    return place;
  });
  return { text: shown.join(' '), words, rawKept: null };
}

// The places of the words of an http request (requestWords: the method, each path segment with its "/", then +body),
// in text, the request as the log shows it: the method clipped to 20, the path as written clipped to 512, the query,
// then " +body". The words of the path stand where their "/" stands. null for a request whose method or path is not a
// string.
export function requestPlaces(request, text) {
  if (typeof request?.method !== 'string' || typeof request.path !== 'string' || typeof text !== 'string') return null;
  const { method, path } = request;
  const words = [placeOf(0, method.length, keptOf(method.length, 20))];
  const pathAt = Math.min(method.length, 20) + 1;
  const pathKept = keptOf(path.length, 512);
  if (path !== '/') {
    for (let slash = 0; slash !== -1 && slash < path.length; slash = path.indexOf('/', slash + 1)) {
      const end = path.indexOf('/', slash + 1);
      const length = (end === -1 ? path.length : end) - slash;
      words.push(placeOf(pathAt + slash, length, pathKept - slash));
    }
  }
  if (request.body !== undefined) words.push(placeOf(text.length - 5, 5, 5));
  return { text, words, rawKept: null };
}

// The places of the words of a SQL statement (readStatement of the dialect, the last ";" left out), where each starts
// (wordStarts); the log keeps the statement whole. A statement the reader refuses has no words, and keeps its places
// of characters.
export function statementPlaces(text, dialect) {
  if (typeof text !== 'string') return null;
  let read = [];
  try {
    read = readStatement(text, dialect);
  } catch {
    // a refusal of the reader: no words
  }
  const starts = read.length === 0 ? [] : wordStarts(text, dialect);
  return { text, words: read.map((word, i) => placeOf(starts[i], word.length, word.length)), rawKept: text.length };
}

// The index of the word that holds the joined place, given the start of each word in the joined text: the last word
// that starts at or before it.
function wordAt(starts, place) {
  let low = 0;
  let high = starts.length - 1;
  while (low < high) {
    const mid = Math.ceil((low + high) / 2);
    if (starts[mid] <= place) low = mid;
    else high = mid - 1;
  }
  return low;
}

// A joined place in the logged text, or null when the log does not keep it as it is.
function loggedPlace(places, starts, place) {
  const i = wordAt(starts, place);
  const word = places.words[i];
  const k = place - starts[i];
  return k <= word.kept ? word.at + k : null;
}

// One mark as a span of the logged text, or null when the log does not keep all of it.
function spanOf(places, starts, mark) {
  if (mark.c !== undefined) {
    const width = places.text.codePointAt(mark.c) > 0xffff ? 2 : 1;
    return places.rawKept !== null && mark.c + width <= places.rawKept ? { from: mark.c, to: mark.c + width, role: mark.role } : null;
  }
  if (places.words.length === 0) return null;
  const from = loggedPlace(places, starts, mark.from);
  const to = loggedPlace(places, starts, mark.to);
  if (from === null || to === null || from >= to) return null;
  return { from, to, role: mark.role, ...(mark.g === undefined ? {} : { g: mark.g }) };
}

// The spans of a call in its logged text, from the trace of its decision: each mark in the logged text, sorted, one
// span for marks of one role (not group) with only spaces and tabs between them, the same span once, at most
// MAX_SPANS. None without a trace with marks, for a kind without wordPlaces, or when wordPlaces throws or gives null.
export function spansOf(kind, input, trace) {
  if (!Array.isArray(trace?.marks) || trace.marks.length === 0 || typeof kind?.wordPlaces !== 'function') return [];
  let places;
  try {
    places = kind.wordPlaces(input);
  } catch {
    return [];
  }
  if (places === null) return [];
  let at = 0;
  const starts = places.words.map((word) => {
    const start = at;
    at += word.length + 1;
    return start;
  });
  const spans = trace.marks.map((mark) => spanOf(places, starts, mark)).filter((span) => span !== null)
    .sort((a, b) => a.from - b.from || a.to - b.to);
  const kept = [];
  for (const span of spans) {
    const last = kept[kept.length - 1];
    const same = last !== undefined && last.role === span.role && last.g === span.g;
    if (same && last.from === span.from && last.to === span.to) continue;
    if (same && span.g === undefined && span.from >= last.to && /^[ \t]*$/.test(places.text.slice(last.to, span.from))) {
      last.to = span.to;
    } else {
      kept.push(span);
    }
  }
  return kept.slice(0, MAX_SPANS);
}
