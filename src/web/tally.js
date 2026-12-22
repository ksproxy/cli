import { isCall } from '../log-read.js';
import { notSetName } from '../secret-sources.js';
import { LINE_STATES } from './data.js';
import { describeRule } from '../kinds/mcp/rules.js';
import { REVIEW_AT, ruleAtPlace } from '../rules-id.js';

// What the web page counts and keeps of the lines of a log, besides the lines themselves: for each project its Tally,
// what the lines of the session tell of its targets, and for each target its Counts, the calls of the last 24 hours.
// Both take each entry once, in the order of the log, and hold a bounded amount whatever the log holds.

// The calls that run now kept for one project, at most.
export const MAX_RUNNING = 1000;
// The targets and the secrets kept for one project, at most.
export const MAX_NAMES = 1000;
// The name under which the calls to a target that the project does not know are counted: an agent chooses the name.
export const UNKNOWN_NAME = 'unknown name';
export const UNKNOWN_KIND = '--';
const HOUR_MS = 60 * 60 * 1000;
const MINUTE_MS = 60 * 1000;
// The WARN of a reviewer whose key is missing starts with this; the rest is a text of notSetName.
const REVIEW_OFF = 'review is off: ';
// The WARN of ownerWarning of src/owner-ports.js: a port of the owner that every program on this machine can reach.
const OPEN_RE = /^port \d+ is open to every program on this machine/;
// The events that mark where a start is.
const MARKERS = new Set(['target_opening', 'session_start', 'session_closing', 'session_end']);
// The shorts of a refusal of the reviewer (src/review.js).
const REVIEWER_RE = /^(review |model )/;
// The shorts of a refusal that says no rule of the file allowed the call (src/allowlist.js, src/kinds/local/index.js, src/kinds/mcp/rules.js).
export const NO_RULE_SHORTS = Object.freeze(['not on allowlist', 'allowlist is empty']);
const BLOCK_RE = /\bblock\[(\d{1,4})\]/;

// A Tally of one project, since the start of its last session:
//   marker   the last of target_opening, session_start, session_closing, session_end, or null
//   states   KIND LABEL:NAME -> { state, at, reconnect }: the state of the last line of LINE_STATES or OPENING
//            (connecting) of each target, the ts of that line, and whether it was a target_reconnect
//   missing  KIND LABEL:NAME -> NAME of a secret that is not set, "env NAME" for a variable of env, "file NAME" for
//            a whole file; the key of a reviewer as KIND LABEL:NAME review
//   open     the keys of the ports with the WARN of ownerWarning
//   running  callId -> { key, at }: the calls whose call_start came and whose call did not
export const newTally = () => ({
  marker: null, states: new Map(), missing: new Map(), open: new Set(), running: new Map(),
});

// Sets key in map, unless map holds MAX_NAMES keys and not this one: the names of the lines are those of the log.
function keep(map, key, value) {
  if (map.size < MAX_NAMES || map.has(key)) map.set(key, value);
}

// A start begins: what an earlier one said of its targets goes.
function clearTargets(tally) {
  tally.states.clear();
  tally.missing.clear();
  tally.open.clear();
}

// A missing name as tally.missing holds it: a variable of "from": "env" as "env NAME", a whole file as "file NAME".
const missingText = ({ name, env, file }) => {
  if (env) return `env ${name}`;
  return file ? `file ${name}` : name;
};

// A line about one target: an OPENING after READY, CLOSING, CLOSED or none begins a new start, unless it is the OPENING
// of a reconnect, whose last line is its target_reconnect. So a target_skipped before session_start is kept.
function targetLine(tally, entry, key) {
  const { event } = entry;
  const message = typeof entry.message === 'string' ? entry.message : '';
  if (event === 'target_opening' && tally.marker !== 'target_opening' && tally.states.get(key)?.reconnect !== true) clearTargets(tally);
  const state = event === 'target_opening' ? 'connecting' : LINE_STATES.get(event);
  if (state !== undefined) {
    keep(tally.states, key, { state, at: typeof entry.ts === 'string' ? entry.ts : null, reconnect: event === 'target_reconnect' });
    if (state !== 'up') tally.open.delete(key);
    if (state === 'up' || state === 'connecting') {
      tally.missing.delete(key);
      tally.missing.delete(`${key} review`);
    }
  }
  const notSet = event === 'target_skipped' ? notSetName(message) : null;
  if (notSet !== null) keep(tally.missing, key, missingText(notSet));
  if (event === 'target_warn') {
    const reviewOff = message.startsWith(REVIEW_OFF) ? notSetName(message.slice(REVIEW_OFF.length)) : null;
    if (reviewOff !== null) keep(tally.missing, `${key} review`, missingText(reviewOff));
    if (OPEN_RE.test(message) && tally.open.size < MAX_NAMES) tally.open.add(key);
  }
}

// One entry of the log into the tally. kind is the label of the kind that logFields gives a call.
export function feedTally(tally, entry, kind) {
  const { event } = entry;
  if (typeof entry.kind === 'string' && typeof entry.target === 'string' && !isCall(entry) && event !== 'call_start') {
    targetLine(tally, entry, `${entry.kind}:${entry.target}`);
  }
  if (MARKERS.has(event)) tally.marker = event;
  if (event === 'session_start' || event === 'session_end') tally.running.clear();
  if (event === 'session_end') clearTargets(tally);
  if (typeof entry.callId !== 'string') return;
  if (event === 'call_start' && typeof entry.target === 'string' && tally.running.size < MAX_RUNNING) {
    tally.running.set(entry.callId, { key: `${kind}:${entry.target}`, at: entry.ts });
  } else if (isCall(entry)) {
    tally.running.delete(entry.callId);
  }
}

// The text of a rule as rulesOf of src/web/fields.js writes it, or null.
function ruleText(rule) {
  if (typeof rule === 'string') return rule;
  try {
    return describeRule(rule);
  } catch {
    return null;
  }
}

// The row of a newer line (ruleAt, rulesVersion) for the list (allow or block) and the index that its ruleAt names:
// list[N] when its rulesVersion is version, the id of the rules of the file, so that N is a rule of the file; else the
// rule of the file with the text that textOf(entry) finds for it in the rules history, when the session has the rules
// of the file; else the list alone.
function placedRow(entry, place, rules, otherRules, { version = null, textOf = () => null }) {
  const { list, index } = place;
  if (rules === null) return list;
  if (version !== null && entry.rulesVersion === version && index < rules[list].length) return `${list}[${index}]`;
  const text = otherRules ? null : textOf(entry);
  const at = text === null ? -1 : rules[list].indexOf(text);
  return at === -1 ? list : `${list}[${at}]`;
}

// The rule a call is counted under: allow[N] for the rule of rules.allow that allowed it (allow when none of them is
// it), reviewer for a call the reviewer allowed or refused, block[N] for a refusal of a block rule (block when the
// session has other rules than the file, so N would name another rule, or when N is no rule of the file), no-rule for a
// refusal because no rule allows the call or the list is empty (NO_RULE_SHORTS), and built-in, a check of ksproxy itself,
// for any other refusal. rules is what rulesOf gives, or null. A line of 0.19.1 and before is counted by the text of its
// rule (rule) and the index in its reason; a newer one by its ruleAt (allow[N], block[N], review; placedRow), with
// options { version, textOf }: the id of the rules of the file and the text of the rule of an entry in the history.
export function ruleOf(entry, rules, otherRules, options = {}) {
  const place = ruleAtPlace(entry.ruleAt);
  if (entry.decision !== 'refused') {
    if (entry.rule === 'review' || entry.ruleAt === REVIEW_AT) return 'reviewer';
    if (typeof entry.ruleAt === 'string') return place?.list === 'allow' ? placedRow(entry, place, rules, otherRules, options) : 'allow';
    const at = rules === null || otherRules ? -1 : rules.allow.indexOf(ruleText(entry.rule));
    return at === -1 ? 'allow' : `allow[${at}]`;
  }
  if (entry.short === 'blocked') {
    if (place?.list === 'block') return placedRow(entry, place, rules, otherRules, options);
    const block = typeof entry.reason === 'string' ? BLOCK_RE.exec(entry.reason) : null;
    const at = block === null ? -1 : Number(block[1]);
    return rules === null || otherRules || at >= rules.block.length || at === -1 ? 'block' : `block[${at}]`;
  }
  if (typeof entry.short === 'string' && REVIEWER_RE.test(entry.short)) return 'reviewer';
  return NO_RULE_SHORTS.includes(entry.short) ? 'no-rule' : 'built-in';
}

// The start of the hour and of the minute of a time, in local time, in ms.
// The hour is that of the time itself: setting the minutes of a Date would take the first of two hours of the same
// name when the clock goes back, as it does once a year.
function hourOf(ms) {
  const d = new Date(ms);
  return ms - (d.getMinutes() * MINUTE_MS + d.getSeconds() * 1000 + d.getMilliseconds());
}
const minuteOf = (ms) => ms - (ms % MINUTE_MS);

// Counts of one target: hours and minutes, start in ms -> [allowed, denied]; rules, rule -> [allowed, denied].
export const newCounts = () => ({ hours: new Map(), minutes: new Map(), rules: new Map() });

// The first ms that counts: the start of the hour 23 hours before the hour of now, so that 24 hours are shown.
const firstCounted = (now) => hourOf(now) - 23 * HOUR_MS;

// Adds one to [allowed, denied] of key in map.
function add(map, key, allowed) {
  const pair = map.get(key) ?? [0, 0];
  pair[allowed ? 0 : 1] += 1;
  map.set(key, pair);
}

// Drops the keys of map before oldest.
function trim(map, oldest) {
  for (const key of map.keys()) {
    if (key < oldest) map.delete(key);
  }
}

// One call into the counts, at ms: allowed or denied, under its rule. A call before the first hour that counts, or
// more than an hour after now (a ts that is no real time), is not counted, so the maps stay small. Gives whether it was.
export function countCall(counts, { ms, allowed, rule }, now) {
  if (!Number.isFinite(ms) || ms < firstCounted(now) || ms > now + HOUR_MS) return false;
  add(counts.hours, hourOf(ms), allowed);
  add(counts.minutes, minuteOf(ms), allowed);
  add(counts.rules, rule, allowed);
  trim(counts.hours, firstCounted(now));
  trim(counts.minutes, minuteOf(now) - HOUR_MS);
  return true;
}

// The counts as lists for countsLine, oldest first: the 24 hours up to the hour of now, the 60 minutes up to the minute
// of now, each that has a call, and every rule, with every call counted since the reading began.
export function countsOf(counts, now) {
  const since = (map, from) => [...map].filter(([at]) => at >= from).sort((a, b) => a[0] - b[0]).map(([at, [allowed, denied]]) => [at, allowed, denied]);
  return {
    hours: since(counts.hours, firstCounted(now)),
    minutes: since(counts.minutes, minuteOf(now) - 59 * MINUTE_MS),
    rules: [...counts.rules].map(([rule, [allowed, denied]]) => [rule, allowed, denied]),
  };
}
