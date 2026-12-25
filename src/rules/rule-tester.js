import { marked, ruleSample, isRegexRule } from './allowlist.js';
import { sanitizeForTerminal } from '../log/audit.js';
import { isObject } from '../inventory/checks.js';
import { kindByKey } from '../kinds/index.js';
import { baseOf, ownNameOfTool } from '../kinds/own.js';
import { ruleStatement, splitRule as splitSqlRule } from '../kinds/engines/sql.js';
import { describeRule } from '../kinds/mcp/rules.js';
import { rulesAt, ruleTextAt } from './rules-history.js';
import {
  ID_RE, REVIEW_AT, ruleAtOf, ruleAtPlace, targetRulesId,
} from './rules-id.js';
import { spansOf } from './spans.js';
import { clip } from '../cli/text.js';
import { reviewRoute } from '../server/tools.js';

// The rule test of the page of ksproxy start --view, on the side of start: the page asks over its standard output,
// one line per question, and start answers on the page's standard input. Start takes exactly one type of line,
//   {test: {id, mode, project, kind, name, input, logged}}
// with these seven fields and no other; any other line is dropped and counted, never acted on. mode is one of
//   try       decide input on the target as a call would be decided now
//   line      decide again the input of a line of the log, and compare with what the line says (logged)
//   examples  inputs made from the target's own rules, each decided, 3 allowed and 3 refused at most
// The answer goes back as {tested: {id, answer}}, the answer built field by field (never a decision spread), with no
// field of a connection, no value of the environment and no error text of a kind. A test never writes an audit entry,
// never runs a program, never asks the reviewer (reviewRoute is pure: "goes to the reviewer"), never changes a rule and
// only reads the rules history. Decisions are synchronous, so tests run one at a time, at most RATE_PER_SECOND.

// The modes of a test, and the why of a line answer without marks.
export const TEST_MODES = Object.freeze(['try', 'line', 'examples']);
export const WHY = Object.freeze(['differs', 'clipped', 'closed', 'kind', 'old']);
// The codes of a failed test, each with its fixed text.
export const TEST_ERRORS = Object.freeze({
  bad_request: 'the test is not valid',
  too_large: 'the test is too large',
  busy: 'a test is running; try again in a moment',
  timeout: 'the test took too long',
  unknown_target: 'no such target in this start',
  closed: 'the target is not open',
  unsupported: 'this test is not available for this target',
});
// The most tests that start takes in one second; more are answered busy.
export const RATE_PER_SECOND = 5;
// The most characters of an input to try.
export const MAX_INPUT = 1000;
// The most examples of each verdict, and the most decisions made for one list.
export const MAX_EXAMPLES = 3;
const MAX_CANDIDATES = 12;
// The time that the examples of one target may take, in ms: no decision starts after it. A decision is synchronous
// and holds start's loop (a slow regex rule up to its own time limit), so the examples stop early rather than late.
export const EXAMPLES_BUDGET_MS = 1000;
// The fixed reasons.
export const TO_REVIEWER = 'goes to the reviewer';
export const HIDDEN_REASON = 'refused: the reason names a setting of this target, so it is not shown here';
export const FAILED_REASON = 'the check could not be made';
const REASON_MAX = 500;
const RULE_MAX = 2000;
const NAME_MAX = 200;
// The fields of a message and of the logged part of a line test.
const MESSAGE_KEYS = ['id', 'mode', 'project', 'kind', 'name', 'input', 'logged'];
const LOGGED_KEYS = ['decision', 'ruleAt', 'rulesVersion'];
// The clips of clipEntry of src/log/audit.js and of the request of an http entry: a text that long and ending in "…" may
// have been cut.
const COMMAND_CLIP = 2000;
const ARG_CLIP = 500;
const MAX_ARGS = 50;
const METHOD_CLIP = 20;
const PATH_CLIP = 512;
// The variables of start whose values are never shown.
const HIDDEN_VARIABLES = ['HOME', 'KSPROXY_CONFIG_DIR', 'KSPROXY_STATE_DIR', 'XDG_CONFIG_HOME'];
// The fields of a target that a test may show: its rules and what the page shows anyway.
const SHOWN_FIELDS = ['kind', 'name', 'description', 'allow', 'block', 'review', 'state'];

// A failed test.
export const failure = (code) => ({ ok: false, code, error: TEST_ERRORS[code] });

const hasKeys = (value, keys) => {
  const own = Object.keys(value);
  return own.length === keys.length && keys.every((key) => Object.hasOwn(value, key));
};
const isName = (value) => typeof value === 'string' && value.length > 0 && value.length <= NAME_MAX;

// The logged part of a line test: { decision, ruleAt, rulesVersion }, the decision allowed or refused, the others a
// short text or null.
function isLogged(value) {
  if (!isObject(value) || !hasKeys(value, LOGGED_KEYS)) return false;
  const short = (text) => text === null || (typeof text === 'string' && text.length <= 64);
  return (value.decision === 'allowed' || value.decision === 'refused') && short(value.ruleAt) && short(value.rulesVersion);
}

// The test of one line from the page, or null for anything else: exactly {test: {...}} with the seven fields, each of
// its type: id a whole number from 0, mode one of TEST_MODES, project and name short texts, kind the key of a kind of
// ksproxy or what has the shape of the name of an own kind (the project is not known yet; answerTest says whether it
// has such a kind),
// input null for examples and not null to try, logged the logged part for line and null else.
export function readTestMessage(line) {
  if (!isObject(line) || !hasKeys(line, ['test']) || !isObject(line.test) || !hasKeys(line.test, MESSAGE_KEYS)) return null;
  const {
    id, mode, project, kind, name, input, logged,
  } = line.test;
  const fits = Number.isSafeInteger(id) && id >= 0 && TEST_MODES.includes(mode) && isName(project) && typeof kind === 'string'
    && (kindByKey(kind) !== undefined || ownNameOfTool(`${kind}_exec`) !== null) && isName(name)
    && (mode === 'examples' ? input === null : mode === 'line' || input !== null)
    && (mode === 'line' ? isLogged(logged) : logged === null);
  return fits ? {
    id, mode, project, kind, name, input, logged,
  } : null;
}

// The router of start for the lines of the page: onLine takes each line, register(project, tester) adds the tester of
// a project of this start and gives the function that takes it away again, dropped() the number of lines dropped. A
// test of a project with no tester is unknown_target; more than perSecond tests in a second are busy; a tester that
// throws gives unsupported. Every answer goes to send as {tested: {id, answer}}.
export function makeTestRouter({ send, now = Date.now, perSecond = RATE_PER_SECOND }) {
  const testers = new Map();
  const times = [];
  let dropped = 0;
  function onLine(line) {
    const request = readTestMessage(line);
    if (request === null) {
      dropped += 1;
      return;
    }
    const answer = (value) => send({ tested: { id: request.id, answer: value } });
    const at = now();
    while (times.length > 0 && at - times[0] >= 1000) times.shift();
    if (times.length >= perSecond) {
      answer(failure('busy'));
      return;
    }
    times.push(at);
    const tester = testers.get(request.project);
    if (tester === undefined) {
      answer(failure('unknown_target'));
      return;
    }
    let value;
    try {
      value = tester(request);
    } catch {
      value = failure('unsupported');
    }
    answer(value);
  }
  function register(project, tester) {
    testers.set(project, tester);
    return () => {
      if (testers.get(project) === tester) testers.delete(project);
    };
  }
  return { onLine, register, dropped: () => dropped };
}

// The by of a ruleAt: allow, block, check, review, or the bare form; null for none.
export function byOf(ruleAt) {
  if (typeof ruleAt !== 'string') return null;
  if (ruleAt === REVIEW_AT) return 'review';
  if (ruleAt.startsWith('check')) return 'check';
  const place = ruleAtPlace(ruleAt);
  if (place !== null) return place.list;
  return ['any', 'programs', 'none', 'reader'].includes(ruleAt) ? ruleAt : null;
}

// The text of the rule that ruleAt names in the target's own lists, or null: a text rule as it is, an MCP rule as
// describeRule writes it, cut at RULE_MAX.
export function ruleTextOf(target, ruleAt) {
  const place = ruleAtPlace(ruleAt);
  const list = place === null ? null : target[place.list];
  if (!Array.isArray(list) || place.index >= list.length) return null;
  const rule = list[place.index];
  let text = null;
  if (typeof rule === 'string') text = rule;
  else {
    try {
      text = describeRule(rule);
    } catch {
      text = null;
    }
  }
  return typeof text === 'string' ? clip(text, RULE_MAX) : null;
}

// Every value of a target that is not shown: each text and number of every field but SHOWN_FIELDS, at every depth (the
// pieces of a text between ":" too, such as the folders of a PATH), and the folders of start's environment. Only those
// of 3 characters and more.
export function hiddenValues(target, env = {}) {
  const out = new Set();
  const add = (value) => {
    if (typeof value === 'number') add(String(value));
    if (typeof value !== 'string') return;
    for (const piece of [value, ...value.split(':')]) {
      if (piece.length >= 3) out.add(piece);
    }
  };
  const walk = (value) => {
    if (Array.isArray(value)) value.forEach(walk);
    else if (isObject(value)) Object.values(value).forEach(walk);
    else add(value);
  };
  for (const [key, value] of Object.entries(target)) {
    if (!SHOWN_FIELDS.includes(key)) walk(value);
  }
  for (const name of HIDDEN_VARIABLES) add(env[name]);
  return [...out];
}

// The reason of a refusal as the page gets it: control and invisible characters written out, cut at REASON_MAX; the
// fixed HIDDEN_REASON when it holds a value of hiddenValues.
export function cleanReason(text, target, env) {
  const raw = String(text);
  const cleaned = clip(sanitizeForTerminal(raw), REASON_MAX);
  const hidden = hiddenValues(target, env);
  return hidden.some((value) => raw.includes(value) || cleaned.includes(value)) ? HIDDEN_REASON : cleaned;
}

// The size of an input in characters: a text's length, the words of a list joined by spaces, an object as JSON.
export function inputSize(input) {
  if (typeof input === 'string') return input.length;
  if (Array.isArray(input)) return input.join(' ').length;
  return JSON.stringify(input).length;
}

// Whether an input has the type that the tool of the kind takes: a text, a non-empty list of texts, or an object.
export function inputTyped(kind, input) {
  const { tool } = kind;
  if (tool.detailShape === 'object') return isObject(input);
  if (tool.detailIsArray) return Array.isArray(input) && input.length > 0 && input.every((one) => typeof one === 'string');
  return typeof input === 'string';
}

// The decision of the kind on the input, made while marking, split into the decision and its trace; null when decide
// throws.
function decideNow(kind, target, input, env) {
  try {
    const { trace, ...decision } = marked(() => kind.decide(target, input, env));
    return { decision, trace: trace ?? null };
  } catch {
    return null;
  }
}

// The verdict of a decision as a call would have it before the reviewer: allowed, reviewer (the refusal goes to the
// reviewer of a target with review on), or refused with the note of reviewRoute, when it gives one.
function verdictOf(kind, target, decision) {
  if (decision.allowed === true) return { verdict: 'allowed', note: null };
  const route = reviewRoute(kind, decision, target.review === true);
  if (route?.argv !== undefined) return { verdict: 'reviewer', note: null };
  return { verdict: 'refused', note: route?.note ?? null };
}

// The logged text of an input and the marks of a trace in it: null for a kind without wordPlaces, or whose places
// cannot be found.
function placesOf(kind, input, trace) {
  if (typeof kind.wordPlaces !== 'function') return null;
  let places;
  try {
    places = kind.wordPlaces(input);
  } catch {
    places = null;
  }
  if (places === null) return null;
  return { text: places.text, marks: spansOf(kind, input, trace) };
}

// The reason of a refusal, with the note of reviewRoute when it gives one (cleanReason).
const refusalReason = (decision, note, target, env) => cleanReason(note === null ? decision.reason : `${decision.reason}. ${note}`, target, env);

// An answer, field by field.
function answerOf({
  verdict, ruleAt = null, rule = null, reason = null, marks = null, why = null, text = null, ts = null,
}) {
  return {
    ok: true, verdict, ruleAt, rule, by: byOf(ruleAt), reason, marks, why, text, ts,
  };
}

// One decision as the answer of try: the verdict, the rule and its text, the reason, and the marks with the text they
// are in.
function decidedAnswer(kind, target, input, env) {
  const fresh = decideNow(kind, target, input, env);
  if (fresh === null) return answerOf({ verdict: 'refused', reason: FAILED_REASON });
  const { decision, trace } = fresh;
  const { verdict, note } = verdictOf(kind, target, decision);
  const ruleAt = ruleAtOf({ ...decision, trace }, target.allow);
  let reason = null;
  if (verdict === 'reviewer') reason = TO_REVIEWER;
  if (verdict === 'refused') reason = refusalReason(decision, note, target, env);
  const places = placesOf(kind, input, trace);
  return answerOf({
    verdict,
    ruleAt,
    rule: ruleTextOf(target, ruleAt),
    reason,
    marks: places === null ? null : places.marks,
    why: places === null ? 'kind' : null,
    text: places === null ? null : places.text,
  });
}

// The input of a line exactly as the call had it, or null when the log may keep only part of it: a command of 2000
// characters that ends in "…", 50 arguments or an argument of 500 that ends in "…", a request with a query or a body,
// or a method or path at its clip; and an input of the wrong type.
export function exactInput(kind, input) {
  const cut = (text, max) => text.length === max && text.endsWith('…');
  if (!inputTyped(kind, input)) return null;
  const { tool } = kind;
  if (tool.detailShape === 'object') {
    const { method, path } = input;
    if (typeof method !== 'string' || typeof path !== 'string' || input.query !== undefined || input.body === true) return null;
    return cut(method, METHOD_CLIP) || cut(path, PATH_CLIP) ? null : { method, path };
  }
  if (tool.detailIsArray) return input.length >= MAX_ARGS || input.some((arg) => cut(arg, ARG_CLIP)) ? null : input;
  return tool.detailKey === 'command' && cut(input, COMMAND_CLIP) ? null : input;
}

// Whether a decision made now agrees with the line: the same rule (ruleAt) and the same outcome. A line that the
// reviewer allowed (ruleAt review) agrees with a refusal that goes to the reviewer; a line that the reviewer refused
// has the ruleAt of the first decision.
function agrees(logged, verdict, ruleAt) {
  if (logged.ruleAt === REVIEW_AT) return verdict === 'reviewer' && logged.decision === 'allowed';
  return ruleAt === logged.ruleAt && (verdict === 'allowed') === (logged.decision === 'allowed');
}

// The answer for a line of the log: the verdict and rule of the line, its rule text and ts from the rules history of
// env, and the marks only when deciding again now agrees with the line; else why. An old line (no rulesVersion) is
// never decided again.
function lineAnswer(kind, request, env, targetOf) {
  const { logged, name, input } = request;
  const base = { verdict: logged.decision, ruleAt: logged.ruleAt };
  const v = logged.rulesVersion;
  if (v === null || !ID_RE.test(v)) return answerOf({ ...base, why: 'old' });
  let rule = null;
  let ts = null;
  try {
    rule = ruleTextAt(env, kind.key, name, v, logged.ruleAt);
    ts = rulesAt(env, kind.key, name, v)?.ts ?? null;
  } catch {
    // the history cannot be read: the index alone
  }
  const known = { ...base, rule: rule === null ? null : clip(rule, RULE_MAX), ts };
  if (typeof kind.wordPlaces !== 'function') return answerOf({ ...known, why: 'kind' });
  const found = targetOf(kind.key, name);
  if (found?.state !== 'open') return answerOf({ ...known, why: 'closed' });
  const exact = exactInput(kind, input);
  if (exact === null) return answerOf({ ...known, why: 'clipped' });
  const { target } = found;
  const fresh = targetRulesId(kind.key, target) === v ? decideNow(kind, target, exact, env) : null;
  if (fresh === null) return answerOf({ ...known, why: 'differs' });
  const { decision, trace } = fresh;
  const { verdict, note } = verdictOf(kind, target, decision);
  if (!agrees(logged, verdict, ruleAtOf({ ...decision, trace }, target.allow))) return answerOf({ ...known, why: 'differs' });
  const places = placesOf(kind, exact, trace);
  const reason = verdict === 'refused' ? refusalReason(decision, note, target, env) : null;
  return answerOf({
    ...known, reason, marks: places?.marks ?? null, why: places === null ? 'kind' : null, text: places?.text ?? null,
  });
}

// The simplest input of a word rule as words, or null (a regex rule, a rule of no words).
const wordsOf = (rule) => {
  const words = typeof rule === 'string' ? ruleSample(rule) : null;
  return words === null || words.length === 0 ? null : words;
};

// The simplest request of an http rule METHOD /path [+body ...]: a method * as GET, a segment * as x, \* as *, ...
// left out; a body {} with +body. null for a regex rule or another form.
export function requestSample(rule) {
  if (typeof rule !== 'string' || isRegexRule(rule)) return null;
  const [method, path, ...endings] = rule.trim().split(/\s+/);
  if (path === undefined || !path.startsWith('/')) return null;
  const segments = path.slice(1).split('/').filter((one) => one !== '...').map((one) => {
    if (one === '*') return 'x';
    return one === '\\*' ? '*' : one;
  });
  return { method: method === '*' ? 'GET' : method, path: `/${segments.join('/')}`, ...(endings.includes('+body') ? { body: {} } : {}) };
}

// The simplest statement of a SQL word rule (ruleStatement), or null.
const statementSample = (dialect) => (rule) => {
  if (typeof rule !== 'string' || isRegexRule(rule)) return null;
  try {
    const words = ruleStatement(splitSqlRule(rule, dialect));
    return words.length === 0 ? null : words.join(' ');
  } catch {
    return null;
  }
};

// The examples of each kind that has them: sample(rule) the simplest input of a rule or null, base an input to start
// from when no rule gives one, hostile(input) inputs that a target should refuse, and none an input of no rule.
const commandSamples = {
  sample: (rule) => wordsOf(rule)?.join(' ') ?? null,
  base: 'ls',
  hostile: (input) => [`${input}; id`, `${input} | sh`],
  none: 'xyz',
};
const sqlSamples = (dialect) => ({
  sample: statementSample(dialect),
  base: 'select 1',
  hostile: (input) => ['drop table x', `${input}; delete from x`],
  none: 'xyz',
});
export const SAMPLERS = Object.freeze({
  ssh: commandSamples,
  local: commandSamples,
  command: commandSamples,
  kubernetes: {
    sample: wordsOf,
    base: ['get', 'pods'],
    hostile: (input) => {
      const rest = input.length > 1 ? input.slice(1) : ['pod', 'x'];
      return [['delete', ...rest], ['exec', ...rest, '--', 'id']];
    },
    none: ['xyz'],
  },
  http: {
    sample: requestSample,
    base: { method: 'GET', path: '/' },
    hostile: (input) => [{ method: 'DELETE', path: input.path }, { method: input.method, path: `${input.path}/../x` }],
    none: { method: 'GET', path: '/xyz' },
  },
  postgres: sqlSamples('postgres'),
  mysql: sqlSamples('mysql'),
  oracle: sqlSamples('oracle'),
  sqlite: sqlSamples('sqlite'),
  cassandra: sqlSamples('cql'),
  mssql: sqlSamples('tsql'),
});

// The examples of a target: { allowed, refused }, each at most MAX_EXAMPLES of { input, ruleAt, rule }, each decided by
// the kind as a call would be. Allowed: the sample of each allow rule, kept when an allow rule allows it. Refused: the
// sample of each block rule, the hostile forms of the first sample, and an input of no rule, kept when refused (not
// when it goes to the reviewer). At most MAX_CANDIDATES decisions for each list, none after EXAMPLES_BUDGET_MS; an
// input over MAX_INPUT is passed over.
function examplesAnswer(kind, target, env, now) {
  const sampler = SAMPLERS[baseOf(kind)];
  if (sampler === undefined || typeof kind.wordPlaces !== 'function') return failure('unsupported');
  const listOf = (rules) => (Array.isArray(rules) ? rules : []);
  const samplesOf = (rules) => listOf(rules).map(sampler.sample).filter((input) => input !== null);
  const allowSamples = samplesOf(target.allow);
  const first = allowSamples[0] ?? sampler.base;
  const started = now();
  const pick = (candidates, keep) => {
    const kept = [];
    const seen = new Set();
    let tries = 0;
    for (const input of candidates) {
      const json = JSON.stringify(input);
      if (kept.length >= MAX_EXAMPLES || tries >= MAX_CANDIDATES || now() - started >= EXAMPLES_BUDGET_MS) break;
      if (seen.has(json) || inputSize(input) > MAX_INPUT) continue;
      seen.add(json);
      tries += 1;
      const fresh = decideNow(kind, target, input, env);
      const ruleAt = fresh === null ? null : ruleAtOf({ ...fresh.decision, trace: fresh.trace }, target.allow);
      if (fresh !== null && keep(verdictOf(kind, target, fresh.decision).verdict, byOf(ruleAt))) {
        kept.push({ input, ruleAt, rule: ruleTextOf(target, ruleAt) });
      }
    }
    return kept;
  };
  return {
    ok: true,
    examples: {
      allowed: pick(allowSamples, (verdict, by) => verdict === 'allowed' && by === 'allow'),
      refused: pick([...samplesOf(target.block), ...sampler.hostile(first), sampler.none], (verdict) => verdict === 'refused'),
    },
  };
}

// The answer of start to one test of a project: targetOf(kindKey, name) gives { state: 'open', target } with the very
// object that a call of that target is decided on, { state } for a target of this start that is not open, or null for
// one that it does not have. env is start's environment of the project: its rules history is read for a line. kindOf
// and now are for a test.
export function answerTest(request, {
  env, targetOf, kindOf = kindByKey, now = Date.now,
}) {
  const kind = kindOf(request.kind);
  if (kind === undefined) return failure('unknown_target');
  if (request.mode === 'line') return lineAnswer(kind, request, env, targetOf);
  const found = targetOf(kind.key, request.name);
  if (found === null) return failure('unknown_target');
  if (found.state !== 'open') return failure('closed');
  if (request.mode === 'examples') return examplesAnswer(kind, found.target, env, now);
  if (!inputTyped(kind, request.input)) return failure('bad_request');
  if (inputSize(request.input) > MAX_INPUT) return failure('too_large');
  return decidedAnswer(kind, found.target, request.input, env);
}
