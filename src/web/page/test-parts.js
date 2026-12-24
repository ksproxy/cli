// The parts of the rule test that need no node: what goes to POST /api/test for each kind, how an answer is read, and the
// words that stand for a rule, a kind and a reason. Pure: text in, text or an object out; nothing of the server's text
// is used but the fields of an answer, each only when it has its type. All words come from words.js.

import { WORDS } from './words.js';

// The most characters of an input (the field has this maxlength; the server refuses more).
export const MAX_INPUT = 1000;
// The wait before a test that was typed is sent, and before the one new try of a test that was busy or late.
export const DEBOUNCE_MS = 80;
export const TEST_RETRY_MS = 1000;
const VERDICTS = ['allowed', 'refused', 'reviewer'];

// The kinds (by their label) that the page can test: those whose input is a text (ssh, loc, cmd, pg, my, sqlt, rds, kfk, ms), a list of
// words (kube) or the request of http. The kinds whose input is an object that a line of text cannot give (es, mq, mgo, mcp) and a
// port forward have no test: the page offers none for them. A test keeps this list as the server has it (the kinds whose tool takes
// no object, and http).
export const TESTABLE_KINDS = Object.freeze(['ssh', 'kube', 'loc', 'http', 'cmd', 'rds', 'pg', 'my', 'sqlt', 'ora', 'kfk', 'cass', 'ms']);
// like: the label that the target line of an own kind says it is like, else undefined.
export const testable = (kind, like) => TESTABLE_KINDS.includes(like ?? kind);

// The label of the field of a kind: a statement is a Query, a call of http a Request, the rest a Command.
const QUERY_KINDS = new Set(['pg', 'my', 'sqlt', 'ora', 'cass', 'ms']);
export const fieldOf = (kind) => {
  if (QUERY_KINDS.has(kind)) return WORDS.inputs.query;
  return kind === 'http' ? WORDS.inputs.request : WORDS.inputs.command;
};

// The input of a try for the text of the field, as the kind takes it: a list of words for kubernetes (kube), an object for
// http (METHOD /path, and +body for a body), a text for the others.
export function inputOf(kind, text) {
  if (kind === 'kube') return text.split(/\s+/).filter((word) => word !== '');
  if (kind !== 'http') return text;
  const [method = '', target = '', ...rest] = text.trim().split(/\s+/);
  // The text of the log shows the query after a ? in the path: it goes back to the query, as the request had it.
  const at = target.indexOf('?');
  const query = at === -1 ? {} : { query: Object.fromEntries(new URLSearchParams(target.slice(at + 1))) };
  return { method, path: at === -1 ? target : target.slice(0, at), ...query, ...(rest.includes('+body') ? { body: {} } : {}) };
}

// The text of the field for an input of an example, the inverse of inputOf.
export function textOfInput(input) {
  if (typeof input === 'string') return input;
  if (Array.isArray(input)) return input.join(' ');
  const parts = [input?.method, input?.path].filter((part) => typeof part === 'string');
  return `${parts.join(' ')}${input?.body === undefined ? '' : ' +body'}`;
}

// The body of the request of a mode: try (the text of the field), examples, or line (the place of a log line).
export const bodyOf = (mode, { project, kind, name, text, at }) => {
  if (mode === 'line') return { mode, project, at };
  if (mode === 'examples') return { mode, project, kind, name };
  return { mode, project, kind, name, input: inputOf(kind, text) };
};

const textOrNull = (value) => (typeof value === 'string' ? value : null);

// An answer of try or line as the page uses it, or null when it is none: the fields that it has, each of its type.
export function answerOf(json) {
  if (json === null || typeof json !== 'object' || json.ok !== true || !VERDICTS.includes(json.verdict)) return null;
  const marks = Array.isArray(json.marks) ? json.marks : null;
  return {
    verdict: json.verdict,
    ruleAt: textOrNull(json.ruleAt),
    rule: textOrNull(json.rule),
    reason: textOrNull(json.reason),
    marks: marks !== null && marks.length > 0 ? marks : null,
    why: textOrNull(json.why),
    text: textOrNull(json.text),
    ts: textOrNull(json.ts),
  };
}

// The examples of an answer of examples as the page uses them: { allowed, refused }, each a list of texts of the field, or null.
export function examplesOf(json) {
  if (json === null || typeof json !== 'object' || json.ok !== true || json.examples === null || typeof json.examples !== 'object') return null;
  const texts = (list) => (Array.isArray(list) ? list.map((one) => textOfInput(one?.input)).filter((text) => text !== '') : []);
  return { allowed: texts(json.examples.allowed), refused: texts(json.examples.refused) };
}

// The tag of the place that decided: allow[2] and block[0] as they are, and the words for no rule, a check and the reviewer.
export function tagOf(ruleAt) {
  if (ruleAt === null) return null;
  if (ruleAt === 'none') return WORDS.tags.none;
  if (ruleAt === 'check' || ruleAt.startsWith('check ')) return WORDS.tags.check;
  return ruleAt === 'review' ? WORDS.tags.review : ruleAt;
}

// The short reason that marks are not there, for the info icon: null when there is none to give (no why, or an old line).
export function whyText(why, name) {
  if (why === 'kind') return WORDS.noMarks;
  if (why === 'differs' || why === 'clipped') return `${WORDS.notHighlighted} ${WORDS.notHighlightedWhy[why]}`;
  return why === 'closed' ? `${WORDS.notHighlighted} ${name} ${WORDS.notHighlightedWhy.closed}` : null;
}
