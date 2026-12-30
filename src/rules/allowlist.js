import vm from 'node:vm';
import { sayText } from '../texts/say.js';
import { clip } from '../cli/text.js';

// A refusal of a reader. at, when given, is the index in the text that the reader read of the character it refuses,
// for the marks of a decision (readerTrace).
export class AllowError extends Error {
  constructor(message, short, at) {
    super(message);
    this.short = short;
    if (at !== undefined) this.at = at;
  }
}

const MAX_BYTES = 4096;
// A plain word: of a jump, of an ssh command on a target with rules, and of an ssh setting in "options".
export const SAFE_TOKEN = /^[A-Za-z0-9_@%+=:,./-]+$/;
const UNSAFE_CHAR = /[^A-Za-z0-9_@%+=:,./-]/;

const REGEX_OPEN = 'regex(';
export const MAX_REGEX_INPUT = 1000;
const LITERAL_STAR = '\\*';
const SLOW_PATTERN = sayText('ruleSlow');
const COUNTED = /^\{\d+(?:,\d*)?\}/;
const MATCH_TIME_MS = 100;
export const TOO_SLOW_SHORT = 'regex rule too slow';
const TOO_LONG_SHORT = 'regex rule too long';
const REPEAT = /^(?:[*+?]|\{\d+(?:,\d*)?\})\??/;
const UNBOUNDED = /^(?:[*+]|\{\d+,\})/;
const GROUP_OPEN = /^\((?:\?(?:[:=!]|<[=!]|<[A-Za-z_$][\w$]*>))?/;
// A quantifier that allows zero times: "?", "*", or a brace whose least count is 0 ({0}, {0,3}, {0,}).
const ZERO_TIMES = /^(?:[?*]|\{0+(?:,\d*)?\})/;
export const LOOKAROUNDS = ['(?=', '(?!', '(?<=', '(?<!'];
// Regex syntax that does not match itself, so a word holds it only where the pattern escapes it.
const NOT_ITSELF = '\\^$*+?()[]{}|';
const LETTER_OR_DIGIT = /[A-Za-z0-9]/;
const ONLY_DOTS = /^\.+$/;
// The opener of a group: "(", "(?:", a lookaround, a named group, or a group with flags such as "(?i:".
const GROUP_OPENER = /^\((?:\?(?:[:=!]|<[=!]|<[A-Za-z_$][\w$]*>|[a-z]*(?:-[a-z]*)?:))?/;
// The control characters of a command: C0 but tab, DEL and C1.
const CONTROL_CHAR = /[\u0000-\u0008\u000a-\u001f\u007f-\u009f]/;
const PROBES = [...Array.from({ length: 128 }, (_, code) => String.fromCharCode(code)), '\u00e9', '\u00a0'];

// A group that turns on the flag i: letters with an i before the minus or the colon, such as (?i: or (?si-m:.
const CASE_ON = /\(\?[a-z]*i[a-z]*[-:]/;
// Patterns with such a group, each with a text that it matches. The regex engine of Node.js 24 and 25 misses both: one
// after a "|", one in a repeat that takes as little as it can.
const CASE_PROBES = [['.*(?i:drop|[d]elete).*', 'DELETE'], ['(?i:[a]??)', 'A']];
const MISSES_CASE = CASE_PROBES.some(([source, text]) => !RegExp(`^(?:${source})$`).test(text));

// A regex match runs in this context under a time limit, so that a slow pattern cannot hang the process that decides.
const matchContext = vm.createContext({ re: null, text: '', jobs: null });
const matchScript = new vm.Script('re.test(text)');
// The places of the groups of a match, as JSON made in the context, so that no array of the context comes out.
const indicesScript = new vm.Script('(() => { const found = re.exec(text); return found === null ? null : JSON.stringify(found.indices); })()');
const batchScript = new vm.Script("jobs.map(([source, text]) => RegExp('^(?:' + source + ')$').test(text))");
// The scanner of patternSpans reads these at a position, with the flag y, so that it never copies the rest of the
// pattern. An escape whose match depends on the text around it: a word boundary, a numbered or a named backreference.
const CONTEXT_ESCAPE_AT = /\\(?:[bB1-9]|k<)/y;
// The whole of an escape: a hex, unicode or control escape with what follows it, an octal escape, or one character.
const ESCAPE_AT = /\\(?:x[0-9A-Fa-f]{0,2}|u(?:\{[0-9A-Fa-f]*\}?|[0-9A-Fa-f]{0,4})|c[A-Za-z]?|[0-7]{1,3}|[\s\S]?)/y;
// A group with flags that turn on m, such as (?m: or (?im-s:, where ^ and $ also hold at a newline.
const MULTILINE_OPENER_AT = /\(\?[a-z]*m[a-z]*(?:-[a-z]*)?:/y;
const GROUP_OPENER_AT = new RegExp(GROUP_OPENER.source.slice(1), 'y');
const COUNTED_AT = new RegExp(COUNTED.source.slice(1), 'y');
const ZERO_TIMES_AT = new RegExp(ZERO_TIMES.source.slice(1), 'y');
const REPEAT_AT = new RegExp(REPEAT.source.slice(1), 'y');
// The count of the naming of one decision: the characters of pattern and text that its runs read, RUN_CHARGE for
// each call that makes runs, and the characters of the pattern that its scans for places read. A direct call of
// matchNamed has a count of its own of the same size. It is worked out from the patterns and the command before any
// run, so it does not depend on time: a busy machine counts the same.
const NAMING_COUNT = 60000;
// What one call of namingBatch counts besides its characters: the call costs a thread for its time limit.
const RUN_CHARGE = 1000;
// The steps of a backtracking run that one unit of the count stands for: a run counts its runWays times the length
// of its pattern and text, divided by RUN_STEPS, besides its characters, since each way may read the pattern and the
// rest of the text again.
const RUN_STEPS = 500;
// The count of namedInPattern, which only scans for places. When it runs out, the answer is true.
const PLACES_COUNT = 100000;
// The most places of one word in an alternative; a word written more often is not named.
const MAX_PLACES = 64;
// The most written beginnings runWays keeps for one row of a pattern.
const MAX_LEADS = 16;
// The most ways runWays counts: past it no count could hold the steps, so it gives Infinity, and the numbers stay
// exact.
const WAYS_LIMIT = 1e12;
// The most steps of work runWays makes on one pattern, and the deepest groups it reads: past them, does not fit.
const WAYS_STEPS = 400000;
const MAX_DEPTH = 200;
// The most pattern sources whose spans namedInPattern keeps.
const MAX_KEPT_SPANS = 256;
// The most characters of the pattern sources whose readings namedInPattern keeps together.
const MAX_KEPT_CHARS = 1000000;
// The time limit of all the naming of one decision, in ms: a guard against a pattern that backtracks. The count
// keeps all the work of one decision on patterns that do not backtrack under half of it, even with every processor
// busy.
const NAMING_GUARD_MS = 1000;
// The most ways of naming one rule gives, and that decideNamed tries.
const MAX_WAYS = 8;
// The regex rules that ran out of time during a decision, each { rule, naming }, naming true when the time guard of
// the naming ran out and false when a match took longer than MATCH_TIME_MS; null outside decide and decideNamed.
let slowRules = null;
// The regex rules whose naming used up the count during a decision, or null outside decide and decideNamed.
let longRules = null;
// The count and the time guard of the naming of one decision, { left, out, slow, used }: what is left of the count,
// whether it is used up, whether the guard ran out, and the ms that the naming runs took so far; null outside
// decisions: then each rule has a count and a guard of its own.
let namingBudget = null;
// The ways of naming found during one decide or decideNamed, by rule and command, or null outside them.
let namingMemo = null;
// Whether decisions are marked now: true only while marked runs.
let marking = false;
// The most marks of one trace.
const MAX_MARKS = 64;
// The time limit of the one run that finds the places of the groups of a regex rule that decided, in ms.
const GROUPS_TIME_MS = 20;

// Runs work, a function that decides, with marking on, and gives what it gives: each decision made during it, by
// decide, decideNamed, blockRefusal and the decides of the kinds that mark, gets the field trace, { by, at, marks }:
// by says what decided ('allow', 'block', 'any', 'programs', 'none', 'check' or 'reader'), at is the index of the
// rule in its list, or null, and marks are the places in the words joined by single spaces, { from, to, role, g? },
// or a place in the text that the reader read, { c, role }. Every decision is synchronous, so the flag is set for the
// call alone, and given back after, also when work throws. A decision made with marking off has no trace, and is else
// the same: test/spans-corpus.test.js proves it.
export function marked(work) {
  const outer = marking;
  marking = true;
  try {
    return work();
  } finally {
    marking = outer;
  }
}

// The decision with the trace that traceOf() gives, while marking is on; else the decision itself.
export function markedWith(decision, traceOf) {
  return marking ? { ...decision, trace: traceOf() } : decision;
}

// A refusal of a check with the indexes of the words it refuses, and the place of the refused character in the first
// of them, while marking is on; else the refusal itself. null stays null.
export function withAt(refusal, at, char) {
  if (!marking || refusal === null) return refusal;
  return { ...refusal, at, ...(char === undefined ? {} : { char }) };
}

// The trace of a refusal of a reader: the place of the character it refuses, when the error has one.
export function readerTrace(err) {
  return { by: 'reader', at: null, marks: Number.isInteger(err.at) ? [{ c: err.at, role: 'refuse' }] : [] };
}

// The start of each word in the words joined by single spaces.
function joinedStarts(words) {
  let at = 0;
  return words.map((word) => {
    const start = at;
    at += word.length + 1;
    return start;
  });
}

// The marks of the words of a rule that decided: a word that it names gets named, every other word other; both at
// most MAX_MARKS.
export function wordMarks(words, named, role = 'match', other = 'wild') {
  const starts = joinedStarts(words);
  return words.slice(0, MAX_MARKS).map((word, i) => ({ from: starts[i], to: starts[i] + word.length, role: named[i] === true ? role : other }));
}

// The marks of the words that a check refuses, at their indexes; with char, only the character at that place of the
// first of them, one or two units long.
function refuseMarks(words, at, char) {
  if (!Array.isArray(at)) return [];
  const starts = joinedStarts(words);
  if (char !== undefined) {
    const from = starts[at[0]] + char;
    return [{ from, to: from + (words[at[0]].codePointAt(char) > 0xffff ? 2 : 1), role: 'refuse' }];
  }
  return at.slice(0, MAX_MARKS).map((i) => ({ from: starts[i], to: starts[i] + words[i].length, role: 'refuse' }));
}

// The trace of a refusal of a check on the words, made under the rule at index at, or null: the marks of the words it
// refuses (refuseMarks), none when it gives no indexes.
export function refusalTrace(words, refusal, at) {
  return { by: 'check', at, marks: refuseMarks(words, refusal.at, refusal.char) };
}

// The places [start, end] of the groups of a match of the pattern source, from start to end, on the text: one run of
// exec with the flag d, under GROUPS_TIME_MS. null when it does not match, does not compile or runs out of time. Run
// only after a decision, on the rule that made it: it never decides anything.
export function groupPlaces(source, text) {
  let pattern;
  try {
    pattern = RegExp(`^(?:${source})$`, 'd');
  } catch {
    return null;
  }
  const result = runWithin(indicesScript, pattern, text, GROUPS_TIME_MS);
  return typeof result?.value === 'string' ? JSON.parse(result.value).slice(1) : null;
}

// The marks of the groups of a regex rule that decided on the words: role group with g, the number of the group; a
// group that took nothing has none.
function groupMarks(source, words) {
  const places = groupPlaces(source, words.join(' ')) ?? [];
  return places.flatMap((place, n) => (place === null || place[0] === place[1] ? [] : [{
    from: place[0], to: place[1], role: 'group', g: n + 1,
  }]));
}

// The marks of a rule that allowed the words: wordMarks of what it names, and for a regex rule the marks of its groups;
// at most MAX_MARKS. named is null for a rule of decide, which names nothing: a word rule then names its literal words,
// a regex rule none.
function ruleMarks(words, rule, named) {
  if (!isRegexRule(rule)) return wordMarks(words, named ?? literalNamed(matchWords(words, ruleTokens(rule)).literal));
  return [...wordMarks(words, named ?? []), ...groupMarks(regexSource(rule), words)].slice(0, MAX_MARKS);
}

// The indexes of literal as one boolean for each index: true at each of them.
function literalNamed(literal) {
  const named = [];
  for (const i of literal) named[i] = true;
  return named;
}

// The marks of a block rule that matched the words: for a word rule the words it names (named) as block and the others
// as wild; for a regex rule, tried as tried, one mark over all the words and the marks of its groups.
export function blockMarks(words, rule, tried, named) {
  if (!isRegexRule(rule)) return wordMarks(words, named, 'block');
  return [{ from: 0, to: words.join(' ').length, role: 'block' }, ...groupMarks(regexSource(tried), words)].slice(0, MAX_MARKS);
}

export function ruleTokens(rule) {
  return rule.trim().split(/\s+/).filter(Boolean);
}

export function isRegexRule(rule) {
  if (typeof rule !== 'string') return false;
  const trimmed = rule.trim();
  return trimmed.startsWith(REGEX_OPEN) && trimmed.endsWith(')');
}

export function regexSource(rule) {
  return rule.trim().slice(REGEX_OPEN.length, -1);
}

// The pattern must compile on its own as well, so that it cannot close the group it is wrapped in.
function compileRegexRule(rule) {
  const source = regexSource(rule);
  RegExp(source);
  return RegExp(`^(?:${source})$`);
}

// Whether the work that runs lets the groups of caseGroupProblem through: see withCaseGroups.
let caseGroupsPass = false;

// What work gives, with the groups of caseGroupProblem let through: for a reader that takes names out of an inventory
// and decides no call, such as everyCredential of src/inventory/projects.js. Never for a decision.
export function withCaseGroups(work) {
  caseGroupsPass = true;
  try {
    return work();
  } finally {
    caseGroupsPass = false;
  }
}

// Why a pattern that compiles may not be used on this Node.js, or null. The regex engine of Node.js 24 and 25 can miss
// what a group with the flag i matches, and can match what it should not, so a rule could let a call through. No smaller
// set of such groups is known to be safe, so each of them is refused. An escape and the inside of a class open no group.
export function caseGroupProblem(source, misses = MISSES_CASE && !caseGroupsPass) {
  if (!misses || !CASE_ON.test(source.replace(/\\[\s\S]/g, ' ').replace(/\[[^\]]*\]/g, ' '))) return null;
  return sayText('ruleCaseGroup', { version: process.version });
}

export function validateRule(rule) {
  if (typeof rule !== 'string') throw new Error(sayText('ruleNotString'));
  const trimmed = rule.trim();
  if (trimmed.startsWith(REGEX_OPEN) ? !trimmed.endsWith(')') : trimmed.includes(REGEX_OPEN)) {
    throw new Error(sayText('ruleRegexWhole', { what: 'rule' }));
  }
  if (isRegexRule(trimmed)) {
    if (regexSource(trimmed).trim() === '') throw new Error(sayText('ruleRegexEmpty'));
    try {
      compileRegexRule(trimmed);
    } catch (err) {
      throw new Error(sayText('ruleRegexBad', { why: err.message }));
    }
    const problem = caseGroupProblem(regexSource(trimmed));
    if (problem !== null) throw new Error(problem);
    return;
  }
  const tokens = ruleTokens(rule);
  if (tokens.length === 0) throw new Error(sayText('ruleEmpty'));
  const rest = tokens.indexOf('...');
  if (rest !== -1 && rest !== tokens.length - 1) {
    throw new Error(sayText('ruleRestLast', { rule }));
  }
}

// A rule that validateRule refuses for its group with the flag i can come from the session of a start on another Node.js:
// it matches nothing here.
function matchRegexRule(args, rule) {
  const joined = args.join(' ');
  if (joined.length > MAX_REGEX_INPUT || caseGroupProblem(regexSource(rule)) !== null) return null;
  let pattern;
  try {
    pattern = compileRegexRule(rule);
  } catch {
    return null;
  }
  if (!testWithin(pattern, joined, rule)) return null;
  return { star: [], rest: [], regex: true };
}

// Runs script, re.test, of the pattern on the text within timeout ms: { value } with what it gives, or
// null when it takes longer or throws.
function runWithin(script, pattern, text, timeout) {
  matchContext.re = pattern;
  matchContext.text = text;
  let result = null;
  try {
    result = { value: script.runInContext(matchContext, { timeout }) };
  } catch {
    result = null;
  }
  matchContext.re = null;
  matchContext.text = '';
  return result;
}

// Whether the pattern matches the text. A match that takes longer than MATCH_TIME_MS, or throws, does not match, and
// the rule is noted for the refusal of decide.
function testWithin(pattern, text, rule) {
  const result = runWithin(matchScript, pattern, text, MATCH_TIME_MS);
  if (result === null) slowRules?.push({ rule, naming: false });
  return result?.value === true;
}

export function matchRuleDetail(args, rule) {
  if (isRegexRule(rule)) return matchRegexRule(args, rule);
  const detail = matchWords(args, ruleTokens(rule));
  return detail === null ? null : { star: detail.star, rest: detail.rest };
}

// A word rule already split into its words, for a kind that splits its rules its own way (SQL). literal holds the
// indexes of the arguments that a literal token, or the token \*, matched.
export function matchWords(args, tokens) {
  const open = tokens[tokens.length - 1] === '...';
  const fixed = open ? tokens.slice(0, -1) : tokens;
  if (open ? args.length < fixed.length : args.length !== fixed.length) return null;
  const star = [];
  const literal = [];
  for (let i = 0; i < fixed.length; i += 1) {
    if (fixed[i] === '*') {
      if (args[i].startsWith('-')) return null;
      star.push(args[i]);
    } else if (fixed[i] === LITERAL_STAR) {
      if (args[i] !== '*') return null;
      literal.push(i);
    } else if (args[i] !== fixed[i]) {
      return null;
    } else {
      literal.push(i);
    }
  }
  return { star, rest: open ? args.slice(fixed.length) : [], literal };
}

// The spans [open, close] of a pattern, found outside escapes: skippable, the groups whose words the match may do
// without (a group that a quantifier allows zero times, a group with an empty alternative at its own level, and a
// lookaround), classes, the character classes [...], bars, the places of the | that are at the top level, outside
// every group, groups, each group by the place of its "(", its "|" and its ")", and by the place right after its
// opener and right after its close with its quantifier: { start, openerEnd, bars, close, min, max, after }, where min
// and max are how often its quantifier lets it match, classCover, the number of characters inside or on a class up to
// each place, optional, the spaces that may be missing, a space with "?", "*", "{0}" or "{0,n}", from where each starts
// to where its quantifier ends, and optionalBefore, the same from the last character of each, and contextual, whether it holds a lookaround, \b, \B, \1 to \9, \k< or a group with the flag m,
// whose match depends on the text around a place.
function patternSpans(source) {
  const open = [];
  const skippable = [];
  const classes = [];
  const bars = [];
  const groups = {
    open: new Map(), bar: new Map(), close: new Map(), opened: new Map(), closed: new Map(),
  };
  const optional = new Map();
  const optionalBefore = new Map();
  let contextual = false;
  let i = 0;
  while (i < source.length) {
    const ch = source[i];
    const group = open[open.length - 1];
    const counted = ch === '{' ? stickyAt(COUNTED_AT, source, i) : null;
    if (ch === '\\') {
      contextual ||= stickyAt(CONTEXT_ESCAPE_AT, source, i) !== null;
      i += Math.max(stickyAt(ESCAPE_AT, source, i)[0].length, 2);
    } else if (counted !== null) {
      i += counted[0].length;
    } else if (ch === '[') {
      const start = i;
      i += 1;
      while (i < source.length && source[i] !== ']') i += source[i] === '\\' ? 2 : 1;
      classes.push([start, i]);
      i += 1;
    } else if (ch === '(') {
      const opener = stickyAt(GROUP_OPENER_AT, source, i)[0];
      contextual ||= stickyAt(MULTILINE_OPENER_AT, source, i) !== null;
      const made = {
        start: i, openerEnd: i + opener.length, bars: [], close: -1, min: 1, max: 1, after: -1,
      };
      groups.open.set(i, made);
      groups.opened.set(made.openerEnd, made);
      open.push({
        start: i, branch: i + opener.length, empty: false, made,
      });
      i += opener.length;
    } else if (ch === '|') {
      if (group === undefined) {
        bars.push(i);
      } else {
        group.empty ||= i === group.branch;
        group.branch = i + 1;
        group.made.bars.push(i);
        groups.bar.set(i, group.made);
      }
      i += 1;
    } else if (ch === ')' && group !== undefined) {
      open.pop();
      const empty = group.empty || i === group.branch;
      const lookaround = LOOKAROUNDS.some((opener) => source.startsWith(opener, group.start));
      contextual ||= lookaround;
      if (empty || lookaround || stickyAt(ZERO_TIMES_AT, source, i + 1) !== null) skippable.push([group.start, i]);
      i += 1;
      const { made } = group;
      made.close = i - 1;
      [made.min, made.max] = repeatCounts(source.slice(i, i + repeatAt(source, i)));
      made.after = i + repeatAt(source, i);
      if (made.after > i && source[made.after] === '?') made.after += 1;
      groups.close.set(made.close, made);
      groups.closed.set(made.after, made);
    } else if (ch === ' ' && stickyAt(ZERO_TIMES_AT, source, i + 1) !== null) {
      const quantifier = stickyAt(ZERO_TIMES_AT, source, i + 1)[0];
      let end = i + 1 + quantifier.length;
      if (source[end] === '?') end += 1;
      optional.set(i, end);
      optionalBefore.set(end - 1, i);
      i = end;
    } else {
      i += 1;
    }
  }
  const classCover = new Int32Array(source.length + 1);
  for (const [start, close] of classes) {
    classCover[start] += 1;
    if (close + 1 <= source.length) classCover[close + 1] -= 1;
  }
  let inside = 0;
  for (let at = 0; at <= source.length; at += 1) {
    inside += classCover[at];
    classCover[at] = inside;
  }
  for (let at = 1; at <= source.length; at += 1) classCover[at] = classCover[at - 1] + (classCover[at] > 0 ? 1 : 0);
  return {
    skippable, classes, bars: new Set(bars), groups, optional, optionalBefore, classCover, contextual,
  };
}

// How often a quantifier lets what it follows match, [least, most]; [1, 1] for none.
function repeatCounts(quantifier) {
  if (quantifier === '') return [1, 1];
  if (quantifier === '?') return [0, 1];
  if (quantifier === '*') return [0, Infinity];
  if (quantifier === '+') return [1, Infinity];
  const [least, most] = quantifier.slice(1, -1).split(',');
  return [Number(least), most === undefined ? Number(least) : (most === '' ? Infinity : Number(most))];
}

// The character that a piece of a pattern writes, or null: a character as itself, an escaped sign such as \. or \-,
// and \n, \r, \t, \f and \v. Other escapes, such as \x41, are not read as written.
function writtenChar(text) {
  if (text.length === 1) return text;
  if (/^\\[^A-Za-z0-9]$/.test(text)) return text[1];
  return { '\\n': '\n', '\\r': '\r', '\\t': '\t', '\\f': '\f', '\\v': '\v' }[text] ?? null;
}

// The end of the text, in the sets of what can come next of runWays: no piece matches it.
const END = '';
// What a group opener may be for runWays: a plain group, (?:, a named group or flags. A lookaround is not read.
const READ_OPENER = /^\((?:\?(?::|<[A-Za-z_$][\w$]*>|[a-z]*(?:-[a-z]*)?:))?$/;
// A group with the flag i, on or off: runWays then reads every piece without case, and no written beginning.
const CASE_OPENER = /\(\?[a-z-]*i[a-z-]*:/;

// The pieces of patterns that runWays compiled, by flags and text: the most MAX_KEPT_SPANS, the oldest let go first.
const pieceTests = new Map();

// Whether a piece of a pattern, alone, matches one character: compiled when first asked, and kept. Throws when the
// piece is no pattern alone.
function pieceTest(text, flags) {
  const key = `${flags}/${text}`;
  let one = pieceTests.get(key);
  if (one === undefined) {
    one = RegExp(`^(?:${text})$`, flags);
    if (pieceTests.size >= MAX_KEPT_SPANS) pieceTests.delete(pieceTests.keys().next().value);
    pieceTests.set(key, one);
  }
  return (ch) => ch !== END && one.test(ch);
}

// The tree of a pattern for runWays: the alternatives of a group, each a row of nodes. A node is a piece, { test,
// char }, where test says whether it matches one character and char is the character it writes or null, never for
// "." or with the flag i; an anchor,
// { anchor }; or a group, { alternatives }; each with least and most, the counts of its repeat, when it has one.
// Throws for anything it does not read: a lookaround, \b, \B, a backreference, a class or a group that does not close,
// a repeat of nothing or of an anchor, a piece that is no pattern alone.
function readPattern(source, flags, tick) {
  let i = 0;
  let depth = 0;
  const unread = () => {
    throw new RangeError('not read');
  };
  let alternation;
  const sequence = () => {
    const row = [];
    while (i < source.length && source[i] !== '|' && source[i] !== ')') {
      tick();
      const start = i;
      let node;
      if (source[i] === '(') {
        const opener = stickyAt(GROUP_OPENER_AT, source, i)[0];
        depth += 1;
        if (!READ_OPENER.test(opener) || depth > MAX_DEPTH) unread();
        i += opener.length;
        node = { alternatives: alternation() };
        if (source[i] !== ')') unread();
        i += 1;
        depth -= 1;
      } else if (source[i] === '^' || source[i] === '$') {
        i += 1;
        node = { anchor: source[start] };
      } else {
        if (source[i] === '\\') {
          i += stickyAt(ESCAPE_AT, source, i)[0].length;
          if (stickyAt(CONTEXT_ESCAPE_AT, source, start) !== null || i - start < 2) unread();
        } else if (source[i] === '[') {
          i += 1;
          while (i < source.length && source[i] !== ']') i += source[i] === '\\' ? 2 : 1;
          if (i >= source.length) unread();
          i += 1;
        } else if ('*+?'.includes(source[i])) {
          unread();
        } else {
          i += 1;
        }
        const text = source.slice(start, i);
        const char = flags === '' && text !== '.' ? writtenChar(text) : null;
        node = { test: char === null ? pieceTest(text, flags) : (ch) => ch === char, char, text };
      }
      const quantifier = stickyAt(REPEAT_AT, source, i);
      if (quantifier !== null) {
        if (node.anchor !== undefined) unread();
        i += quantifier[0].length;
        [node.least, node.most] = repeatCounts(quantifier[0].replace(/(?<=.)\?$/, ''));
      }
      row.push(node);
    }
    return row;
  };
  alternation = () => {
    const alternatives = [sequence()];
    while (source[i] === '|') {
      i += 1;
      alternatives.push(sequence());
    }
    return alternatives;
  };
  const tree = alternation();
  if (i !== source.length) unread();
  return tree;
}

// An upper bound, from the text of the pattern and of the text alone, of the work of a backtracking run of the
// pattern on the text, from start to end, in ways: each way a read of the pattern and the text. Infinity, which no
// count holds, for a pattern that readPattern does not read and for a number past WAYS_LIMIT. Its cost is one scan of
// the pattern, with no loop over the counts of a repeat. A part of the pattern gives [live, dead]: live bounds the
// ways of matching it that can each go on to the rest; dead the ways, for each of those, that end within the next
// written character, at a cost of no more than a way. Why each is an upper bound:
// - A piece or an anchor without a repeat, or with one count: one way to match it.
// - A repeated piece takes one character each time, each one it matches, so it takes at most the longest run of the
//   text of characters it matches: one way for each count it can then take, choices. When every character
//   that can come next, through optional parts, is written and the piece does not match it, only the longest count
//   can go on: a shorter one leaves a character that the piece matched where the next one must be; live 1, and the
//   other counts dead. Otherwise every count is live.
// - A row: a way of the row picks a way of each part, so live is the product, and dead adds up along the row.
// - Alternatives: at one place only alternatives whose written beginnings are one the start of the other can both
//   go on, the others end within their beginning, a part of the one read of the pattern; so live is the most, for one
//   alternative, of the sum of the live of those it meets. Beginnings are read only for written characters and groups
//   of them; without them, or with the flag i, an alternative meets all.
// - A repeated group: a round past its least count takes a character, else the match stops, so it has at most least
//   and the text length of rounds; when each alternative must take a written character, each round takes one of the
//   text, so the rounds are at most as many as those characters in the text. Each round has the live of its
//   alternatives: the sum of live to the power of each count.
//   Each round may try every alternative again: the others than one are dead, with the dead of a round, each round.
//   When a round has one live way and the group can start only with written characters that cannot come next, only
//   the longest count goes on, as for a piece. A repeat inside the group counts in the live of each round, so a
//   repeat in a repeat multiplies to the power of the rounds.
// Groups of every kind are looked through: what can come next of a part inside a group is read across its brackets.
// The work is about linear in the pattern: nullable, first and the beginnings once for each node, the beginnings of
// alternatives compared through a trie, groups at most MAX_DEPTH deep, and at most WAYS_STEPS steps; past either,
// Infinity.
// The total: live times one and dead. A test may pass work, an object: its steps are then the steps runWays made.
export function runWays(source, text, work = null) {
  const positions = text.length;
  const flags = CASE_OPENER.test(source) ? 'i' : '';
  let steps = 0;
  // One step of the work of runWays: past WAYS_STEPS the pattern does not fit.
  const tick = (count = 1) => {
    steps += count;
    if (steps > WAYS_STEPS) throw new RangeError('too much work');
  };
  const capped = (n) => (n <= WAYS_LIMIT ? n : Infinity);
  // The pattern is read, and runs, without the flag u: one unit of UTF-16 at a time, so the text is read so too, and a
  // character outside the first plane is two units.
  const unitsOf = (string) => Array.from({ length: string.length }, (_, k) => string[k]);
  // How often each unit stands in the text, and the longest run of characters that a piece matches, once for
  // each piece text.
  const counts = new Map();
  for (let k = 0; k < text.length; k += 1) counts.set(text[k], (counts.get(text[k]) ?? 0) + 1);
  const runs = new Map();
  const longestRun = (piece) => {
    if (!runs.has(piece.text)) {
      tick(text.length);
      let longest = 0;
      let run = 0;
      for (let k = 0; k < text.length; k += 1) {
        run = piece.test(text[k]) ? run + 1 : 0;
        longest = Math.max(longest, run);
      }
      runs.set(piece.text, longest);
    }
    return runs.get(piece.text);
  };
  // The most rounds a repeated group can make: when each of its alternatives must take a written character, as many
  // as those characters stand in the text, since each round takes one of its own; else its least and the length.
  const rounds = (part) => {
    const needed = new Set();
    for (const parts of part.alternatives) {
      const written = parts.filter((one) => one.least === undefined && typeof one.char === 'string');
      if (written.length === 0) return part.least + positions;
      const count = (ch) => counts.get(ch) ?? 0;
      needed.add(written.reduce((rare, one) => (count(one.char) < count(rare) ? one.char : rare), written[0].char));
    }
    return [...needed].reduce((sum, ch) => sum + (counts.get(ch) ?? 0), 0);
  };
  const union = (a, b) => {
    tick(a.chars.size + b.chars.size);
    return { chars: new Set([...a.chars, ...b.chars]), open: a.open || b.open };
  };
  const nothing = { chars: new Set(), open: false };
  // Whether a node can match nothing, and the set of the characters it can start with: open when not all written.
  // Each is worked out once for each node.
  const nullable = (node) => {
    node.nullable ??= node.least === 0 || node.anchor === '^'
      || (node.alternatives !== undefined && node.alternatives.some((row) => row.every(nullable)));
    return node.nullable;
  };
  const first = (node) => {
    if (node.anchor !== undefined) {
      node.first ??= node.anchor === '$' ? { chars: new Set([END]), open: false } : nothing;
    } else if (node.test !== undefined) {
      node.first ??= { chars: new Set(node.char === null ? [] : [node.char]), open: node.char === null };
    } else {
      if (node.first === undefined) {
        const chars = new Set();
        let open = false;
        for (const row of node.alternatives) {
          const set = firstOf(row, 0, nothing);
          tick(set.chars.size);
          for (const ch of set.chars) chars.add(ch);
          open ||= set.open;
        }
        node.first = { chars, open };
      }
    }
    return node.first;
  };
  const firstOf = (row, from, next) => {
    let set = nothing;
    for (let k = from; k < row.length; k += 1) {
      set = union(set, first(row[k]));
      if (!nullable(row[k])) return set;
    }
    return union(set, next);
  };
  // Whether nothing of next is matched by test: then a shorter count cannot go on.
  const shut = (test, next) => {
    tick(next.chars.size);
    return !next.open && [...next.chars].every((ch) => !test(ch));
  };
  let alternatives;
  const node = (part, next) => {
    tick();
    if (part.alternatives === undefined) {
      if (part.least === undefined || part.least === part.most) return [1, 0];
      const top = Math.min(part.most, longestRun(part));
      const choices = Math.max(top - part.least + 1, 1);
      return shut(part.test, next) ? [1, choices] : [choices, 0];
    }
    if (part.least === undefined) return alternatives(part.alternatives, next);
    const [live, inner] = alternatives(part.alternatives, union(first(part), next));
    const dead = inner + part.alternatives.length - 1;
    const top = Math.min(part.most, rounds(part));
    const choices = Math.max(top - part.least + 1, 1);
    const starts = first(part);
    const shutGroup = !starts.open && shut((ch) => starts.chars.has(ch), next);
    if (live === 1) return shutGroup ? [1, capped(top * dead + choices)] : [choices, capped(top * dead)];
    return [capped(live ** part.least * ((live ** choices - 1) / (live - 1))), capped(top * dead)];
  };
  const row = (parts, next) => {
    let live = 1;
    let dead = 0;
    let after = next;
    for (let k = parts.length - 1; k >= 0; k -= 1) {
      const [partLive, partDead] = node(parts[k], after);
      live = capped(live * partLive);
      dead = capped(dead + partDead);
      after = nullable(parts[k]) ? union(first(parts[k]), after) : first(parts[k]);
    }
    return [live, dead];
  };
  // The written texts a row can begin with, at most MAX_LEADS, and whether the whole row is written; once a row.
  const leads = (parts) => {
    if (parts.leads !== undefined) return parts.leads;
    let texts = [''];
    let whole = flags === '';
    for (const part of whole ? parts : []) {
      let more = null;
      if (part.least === undefined && typeof part.char === 'string') more = [part.char];
      if (part.least === undefined && part.alternatives !== undefined && part.alternatives.length <= MAX_LEADS) {
        const inner = part.alternatives.map(leads);
        if (inner.every(([, all]) => all)) more = inner.flatMap(([some]) => some);
      }
      if (more === null || texts.length * more.length > MAX_LEADS) {
        whole = false;
        break;
      }
      texts = texts.flatMap((start) => more.map((added) => start + added));
      tick(texts.length);
    }
    parts.leads = [texts, whole];
    return parts.leads;
  };
  // For each row, an upper bound of the sum of the live of the rows that can go on at the same place: itself, and
  // each row with a beginning that starts one of its own or that one of its own starts. The beginnings go into a trie:
  // those on the way to a beginning start it, those below its end it starts. A row is counted for each of its
  // beginnings that meets one of the other, which is never less than once; never against its own beginnings.
  const together = (counted) => {
    const root = { kids: new Map(), here: 0, below: 0 };
    const order = [root];
    for (const [live, , starts] of counted) {
      for (const start of starts) {
        let at = root;
        for (const ch of unitsOf(start)) {
          tick();
          if (!at.kids.has(ch)) {
            const kid = { kids: new Map(), here: 0, below: 0 };
            at.kids.set(ch, kid);
            order.push(kid);
          }
          at = at.kids.get(ch);
        }
        at.here += live;
      }
    }
    // order lists each node after the one above it, so from its end the nodes below are summed first.
    for (let k = order.length - 1; k >= 0; k -= 1) {
      const at = order[k];
      at.below = [...at.kids.values()].reduce((sum, kid) => sum + kid.below, at.here);
    }
    let most = 0;
    for (const [live, , starts] of counted) {
      let sum = live;
      for (const start of starts) {
        let at = root;
        let above = 0;
        for (const ch of unitsOf(start)) {
          tick();
          above += at.here;
          at = at.kids.get(ch);
        }
        tick(starts.length);
        const own = starts.filter((other) => other.startsWith(start) || start.startsWith(other)).length;
        sum += above + at.below - own * live;
      }
      most = Math.max(most, capped(sum));
    }
    return most;
  };
  alternatives = (rows, next) => {
    const counted = rows.map((parts) => [...row(parts, next), leads(parts)[0]]);
    const dead = counted.reduce((most, [, rowDead]) => Math.max(most, rowDead), 0);
    return [together(counted), dead];
  };
  let ways = Infinity;
  try {
    const [live, dead] = alternatives(readPattern(source, flags, tick), { chars: new Set([END]), open: false });
    ways = capped(live * (1 + dead));
  } catch {
    // Not read: Infinity.
  }
  if (work !== null) work.steps = steps;
  return ways;
}

// The alternatives of a group: where each begins, and where each ends, at its "|" or ")".
const begins = (group) => [group.openerEnd, ...group.bars.map((bar) => bar + 1)];
const ends = (group) => [...group.bars, group.close];

// Whether what a match reads from position p of the pattern on starts with a literal space or the end of the text,
// whatever path it takes through the groups: the end of the pattern, a top-level "|", a space or a "$"; a space that
// may be missing is looked past, so what follows it must start so; the "|" or ")" of a group, when what follows the group starts so, and,
// when the group may repeat, each of its alternatives begins so; the "(" of a group, when each of its alternatives
// begins so and, when it may be skipped, what follows it starts so. Anything else is no: an open piece, a class, a
// character, a quantifier. A position met again while it is being worked out is no: not
// sure.
function startsAlone(spans, source, p, known = new Map()) {
  if (p === source.length || spans.bars.has(p)) return true;
  if (known.has(p)) return known.get(p);
  known.set(p, false);
  const { groups } = spans;
  const left = groups.bar.get(p) ?? groups.close.get(p);
  const entered = groups.open.get(p);
  let alone = false;
  if (spans.optional.has(p)) {
    alone = startsAlone(spans, source, spans.optional.get(p), known);
  } else if (left !== undefined) {
    alone = startsAlone(spans, source, left.after, known)
      && (left.max <= 1 || begins(left).every((at) => startsAlone(spans, source, at, known)));
  } else if (entered !== undefined) {
    alone = begins(entered).every((at) => startsAlone(spans, source, at, known))
      && (entered.min > 0 || startsAlone(spans, source, entered.after, known));
  } else {
    // p is never escaped here: it follows the word, a group opener, a "|", a group close with its quantifier or a space
    // that may be missing.
    alone = source[p] === '$' || source[p] === ' ';
  }
  known.set(p, alone);
  return alone;
}

// The mirror of startsAlone: whether what a match has read up to position p of the pattern, p included, ends with a
// literal space or the start of the text: the start, a top-level "|", a space or a "^", none of them escaped, and a
// space that may be missing looked past; the "|" of a group or the end of its opener, when what comes before the group ends so and, when the
// group may repeat, each of its alternatives ends so; the end of a group with its quantifier, when each of its
// alternatives ends so and, when it may be skipped, what comes before it ends so. Anything else is no, and so is a
// loop.
function endsAlone(spans, source, p, known = new Map()) {
  if (p === -1 || spans.bars.has(p)) return true;
  if (known.has(p)) return known.get(p);
  known.set(p, false);
  const { groups } = spans;
  const entered = groups.bar.get(p) ?? groups.opened.get(p + 1);
  const left = groups.closed.get(p + 1);
  let alone = false;
  if (spans.optionalBefore.has(p)) {
    alone = endsAlone(spans, source, spans.optionalBefore.get(p) - 1, known);
  } else if (entered !== undefined) {
    alone = endsAlone(spans, source, entered.start - 1, known)
      && (entered.max <= 1 || ends(entered).every((at) => endsAlone(spans, source, at - 1, known)));
  } else if (left !== undefined) {
    alone = ends(left).every((at) => endsAlone(spans, source, at - 1, known))
      && (left.min > 0 || endsAlone(spans, source, left.start - 1, known));
  } else {
    alone = (source[p] === '^' || source[p] === ' ') && !escapedAt(source, p);
  }
  known.set(p, alone);
  return alone;
}

// Whether the character at position at is escaped: an odd number of backslashes right before it.
function escapedAt(source, at) {
  let count = 0;
  while (source[at - 1 - count] === '\\') count += 1;
  return count % 2 === 1;
}

// The end of the word written in the pattern from position at, or -1. Each character of the word is written as
// itself or after a backslash; a character that is regex syntax and never matches itself only after a backslash, and
// a letter or a digit never after one, since there the backslash makes a class or a special character. A word made
// only of dots is written only with each dot escaped. The word is read by UTF-16 unit, as the pattern is.
function writtenEnd(word, source, at, onlyDots = ONLY_DOTS.test(word)) {
  let i = at;
  for (let k = 0; k < word.length; k += 1) {
    const ch = word[k];
    if (source[i] === ch && !onlyDots && !NOT_ITSELF.includes(ch)) {
      i += 1;
    } else if (source[i] === '\\' && source[i + 1] === ch && !LETTER_OR_DIGIT.test(ch)) {
      i += 2;
    } else {
      return -1;
    }
  }
  return i;
}

// Whether a character of the pattern, from position from to position to, is inside or on a class.
function touchesClass(spans, from, to) {
  const { classCover } = spans;
  const last = Math.min(to, classCover.length - 1);
  const first = Math.max(from, 0);
  return first <= last && classCover[last] - (first > 0 ? classCover[first - 1] : 0) > 0;
}

// The places [at, end) of the pattern that write the word as a whole word, with the spans of the pattern worked out
// once. Only places that start with the first character of the word, or with a backslash, are tried; with no
// backslash in the pattern and none needed by the word, only where indexOf finds the word. Neither the word nor a
// character next to it may be inside or on a class.
// For writtenInPattern, budget is null: before the word the start, a space, "(", "(?:", "|" or "^", after it the end,
// a space, ")", "|" or "$", none of them escaped, and not inside a group that the match may do without.
// For the naming, with a budget: the word stands alone, endsAlone before it and startsAlone after it: a space or an
// end of the text on each side, whatever path the match takes through the groups around it. A word followed by "?",
// "*", "+" or "{", or next to an open piece such as ".", "\S" or a class, even past the brackets of a group, has no
// place. The scan counts in the budget: the pattern once and the word at each place tried. More than MAX_PLACES
// places: no place. When the budget is used up during the scan, the places found before it; the budget stays used
// up, so the naming then names nothing.
function wordPlaces(word, source, spans, budget = null) {
  if (word === '' || (budget !== null && !charge(budget, source.length))) return [];
  const onlyDots = ONLY_DOTS.test(word);
  const plain = !onlyDots && !source.includes('\\') && ![...NOT_ITSELF].some((ch) => word.includes(ch));
  const next = (from) => {
    if (plain) return source.indexOf(word, from);
    for (let at = from; at < source.length; at += 1) if (source[at] === word[0] || source[at] === '\\') return at;
    return -1;
  };
  const free = (at, chars) => chars.includes(source[at]) && !escapedAt(source, at);
  const opens = budget === null
    ? (at) => at === 0 || free(at - 1, ' (|^') || (source.slice(at - 3, at) === '(?:' && !escapedAt(source, at - 3))
    : (at) => endsAlone(spans, source, at - 1);
  const closes = budget === null
    ? (end) => end === source.length || free(end, ' )|$')
    : (end) => startsAlone(spans, source, end);
  const places = [];
  for (let at = next(0); at !== -1; at = next(at + 1)) {
    if (budget !== null && !charge(budget, word.length)) break;
    const end = writtenEnd(word, source, at, onlyDots);
    if (end === -1 || !opens(at) || !closes(end) || touchesClass(spans, at - 1, end)) continue;
    if (budget === null && spans.skippable.some(([start, close]) => start < at && at < close)) continue;
    places.push([at, end]);
  }
  return budget !== null && places.length > MAX_PLACES ? [] : places;
}

// Whether the pattern holds the word as a whole word: at the start or after a space, "(", "(?:", "|" or "^" that is
// not escaped, and at the end or before a space, ")", "|" or "$"; not inside or next to a character class, and not
// inside a group that the match may do without (a quantifier that allows zero times, "?", "*", {0}, {0,n}, an empty
// alternative, or a lookaround). The word may be written with its regex characters escaped: \$out, logs\.old. A text
// check: matchNamed also asks whether the place that writes the word is what matched the argument.
export function writtenInPattern(word, source) {
  return wordPlaces(word, source, patternSpans(source)).length > 0;
}

// Whether the pattern has a place that spells the word standing alone, as the naming of matchNamed reads it: the
// places of wordPlaces, with startsAlone and endsAlone, in each top-level alternative, under a count of its own. false
// for a word with a newline, and for a pattern in which nothing is ever named: one with a lookaround, \b, \B, a
// backreference or a group with the flag m. Each alternative counts its whole length before its places are scanned.
// When the count runs out, which includes an alternative longer than the count, before a place is found, the answer
// is not known, since the count may stop before the alternative that names the word, where the naming scans only the
// alternatives that match: then it gives unsure, true unless given. A place found before the count runs out gives
// true. A caller whose safe side is one warning too many keeps true; a caller that must not act on a guess passes
// null and tells the three answers apart. It is the half of the naming that needs no command:
// false only when every alternative was scanned and none has a place, and a word that some way of matching names
// always has such a place, so false means that no command can ever get this word named by this rule. The other way
// round does not hold in every case: a place in an alternative that can never match, or one that a wildcard of its
// own alternative can always take, gives true, though no command gets the word named there.
export function namedInPattern(word, source, unsure = true) {
  const reading = readingOf(source);
  if (reading === null || word.includes('\n')) return false;
  const budget = { left: PLACES_COUNT, out: false };
  for (const [alternative, spans] of reading) {
    if (wordPlaces(word, alternative, spans, budget).length > 0) return true;
    if (budget.out) return unsure;
  }
  return false;
}

// The reading of a pattern source for namedInPattern: each top-level alternative with its patternSpans, or null for
// a source in which nothing is ever named. Kept as one entry for each source, since namedInPattern is asked for many
// words of one source: the last MAX_KEPT_SPANS sources, of at most MAX_KEPT_CHARS characters together, the oldest let
// go first; the one read last is always kept, so the words asked of one source in a row read it once. The readings
// are only read, never changed.
const keptReadings = new Map();
let keptChars = 0;
let readingsMade = 0;
function readingOf(source) {
  let reading = keptReadings.get(source);
  if (reading !== undefined) return reading;
  readingsMade += 1;
  const spans = patternSpans(source);
  const cuts = [-1, ...spans.bars, source.length];
  reading = spans.contextual ? null : cuts.slice(1).map((cut, n) => {
    const alternative = source.slice(cuts[n] + 1, cut);
    return [alternative, patternSpans(alternative)];
  });
  for (const [kept] of keptReadings) {
    if (keptReadings.size < MAX_KEPT_SPANS && keptChars + source.length <= MAX_KEPT_CHARS) break;
    keptReadings.delete(kept);
    keptChars -= kept.length;
  }
  keptReadings.set(source, reading);
  keptChars += source.length;
  return reading;
}

// How many readings readingOf has made since the module was loaded: for the tests, which count them.
export function namingReadings() {
  return readingsMade;
}

// The match of a pattern with the flag y at position at of the text, or null.
function stickyAt(pattern, text, at) {
  pattern.lastIndex = at;
  return pattern.exec(text);
}

// Takes amount from what is left of the count of the naming: false, and the count used up, when it is not left.
function charge(budget, amount) {
  if (budget.out || amount > budget.left) {
    budget.out = true;
    return false;
  }
  budget.left -= amount;
  return true;
}

// Plain naming runs, each [pattern source, text]: whether each pattern, from start to end, matches its text. The runs
// count the characters of their patterns and texts, the steps that runWays says each may try, and RUN_CHARGE for
// the call, all before any run is made: null, and the count used up, when that is not left. They are compiled and
// made in matchContext in one call, under what is left of the time guard of the decision, since a run with a time
// limit of its own costs a thread. The guard counts only the time of these
// calls, not that of matching a rule or of the checks of the kind. null, with budget.slow set, when the guard is used
// up, or the call runs out of it or throws; a guard that ran out stays used up for the rest of the decision.
function namingBatch(jobs, budget) {
  // Each run is estimated only while the sum fits in what is left, so the estimates of a decision read about the count.
  let chars = RUN_CHARGE;
  for (const [pattern, text] of jobs) {
    chars += pattern.length + text.length;
    if (budget.out || chars > budget.left) break;
    chars += Math.ceil((runWays(pattern, text) * (pattern.length + text.length)) / RUN_STEPS);
  }
  if (!charge(budget, chars)) return null;
  const left = Math.ceil(NAMING_GUARD_MS - budget.used);
  let results = null;
  if (left > 0) {
    const started = performance.now();
    matchContext.jobs = jobs;
    try {
      results = batchScript.runInContext(matchContext, { timeout: left });
    } catch {
      results = null;
    }
    matchContext.jobs = null;
    budget.used += performance.now() - started;
  }
  if (results === null) budget.slow = true;
  return results;
}

// The stand-in of argument i: a newline, the index, a newline. No argument holds a newline, so it is found only there.
const standIn = (i) => `\n${i}\n`;

// The command with the arguments of the set made their stand-ins.
function standInText(args, set) {
  return args.map((arg, i) => (set.includes(i) ? standIn(i) : arg)).join(' ');
}

// The alternative in which each place that writes the word of a member may also take the stand-ins of the members
// with that word: (?:STAND-INS|PLACE). A place inside a longer one is left out; null when two places cross.
function withStandIns(members, naming) {
  const { args, source, places } = naming;
  const byWord = new Map();
  for (const i of members) byWord.set(args[i], [...(byWord.get(args[i]) ?? []), `\\n${i}\\n`]);
  const swaps = [];
  for (const [word, alternatives] of byWord) {
    for (const [at, end] of places.get(word)) {
      swaps.push({ at, end, text: `(?:${alternatives.join('|')}|${source.slice(at, end)})` });
    }
  }
  const kept = [];
  for (const swap of swaps.sort((x, y) => x.at - y.at || y.end - x.end)) {
    const last = kept[kept.length - 1];
    if (last !== undefined && swap.end <= last.end) continue;
    if (last !== undefined && swap.at < last.end) return null;
    kept.push(swap);
  }
  let out = '';
  let from = 0;
  for (const swap of kept) {
    out += source.slice(from, swap.at) + swap.text;
    from = swap.end;
  }
  return out + source.slice(from);
}

// The runs of together for a set: the alternative with all its stand-ins, then without the stand-ins of each member
// in turn, all on the command with the stand-ins. null when two places cross.
function togetherJobs(set, naming) {
  const text = standInText(naming.args, set);
  const patterns = [withStandIns(set, naming), ...set.map((j) => withStandIns(set.filter((i) => i !== j), naming))];
  return patterns.includes(null) ? null : patterns.map((pattern) => [pattern, text]);
}

// Whether the results of togetherJobs prove the set: the first run matches and no other does. The other runs prove
// that each stand-in is taken only by a place that writes its word, never by a wildcard such as [^a]+.
const proves = (results) => results[0] === true && results.slice(1).every((result) => result === false);

// For a set of argument indexes: whether one way of matching the alternative writes all of them, by togetherJobs. The
// answer for a set is kept, in whatever order its members come.
function together(set, naming) {
  const key = [...set].sort((a, b) => a - b).join(' ');
  if (!naming.known.has(key)) {
    const jobs = togetherJobs(set, naming);
    const results = jobs === null ? null : namingBatch(jobs, naming.budget);
    naming.known.set(key, results !== null && proves(results));
  }
  return naming.known.get(key);
}

// Of the candidates, the arguments that one way of matching names alone: together of each, all in one batch.
function singles(candidates, naming) {
  const tried = [];
  const jobs = [];
  for (const i of candidates) {
    const own = togetherJobs([i], naming);
    if (own !== null) {
      tried.push(i);
      jobs.push(...own);
    }
  }
  const results = tried.length === 0 ? null : namingBatch(jobs, naming.budget);
  return results === null ? [] : tried.filter((_, n) => proves(results.slice(2 * n, 2 * n + 2)));
}

// The ways of naming of one top-level alternative of the pattern that matches the command: the sets of arguments
// that one way of matching it writes. The arguments it names alone, then all of them together; only when that fails,
// for each in order, the others in order that together allows with it.
function alternativeWays(args, source, budget) {
  const spans = patternSpans(source);
  const places = new Map();
  for (const word of new Set(args)) places.set(word, wordPlaces(word, source, spans, budget));
  const naming = {
    args, source, places, budget, known: new Map(),
  };
  const candidates = args.flatMap((arg, i) => (places.get(arg).length > 0 ? [i] : []));
  const single = singles(candidates, naming);
  if (single.length <= 1 || together(single, naming)) return [single];
  const sets = [];
  for (const i of single) {
    const set = [i];
    for (const j of single) if (j !== i && together([...set, j], naming)) set.push(j);
    const key = [...set].sort((a, b) => a - b).join(' ');
    if (!sets.some((known) => [...known].sort((a, b) => a - b).join(' ') === key)) sets.push(set);
  }
  return sets;
}

// The ways of naming of a regex rule that matches the command, each as one boolean per argument. The pattern is split
// at its top-level |, and each alternative is named as a pattern of its own, from start to end: a match of the
// pattern is a match of one of them. Whether each alternative matches is found in one call of runs. The ways are
// those of the alternatives that match, in the order of the pattern, without one that another way holds entirely, at
// most MAX_WAYS. One way that names nothing for a pattern with a lookaround, \b, \B, a backreference or a group with
// the flag m, or a command with a newline in an argument. The naming counts in the count of the decision, or outside
// a decision in a count of its own, NAMING_COUNT. Each step is counted before it runs: when a step does not fit in
// what is left, this rule names nothing and is noted as too long or too open; what it spent stays spent, and a later
// rule tries with what is left. When the time guard runs out, this rule and every later rule of the decision name
// nothing, and the rule is noted as slow.
function regexWays(args, rule) {
  const none = args.map(() => false);
  const source = regexSource(rule);
  const spans = patternSpans(source);
  if (spans.contextual || args.some((arg) => arg.includes('\n'))) return [none];
  const budget = namingBudget ?? newBudget();
  budget.out = false;
  const cuts = [-1, ...spans.bars, source.length];
  const alternatives = cuts.slice(1).map((cut, n) => source.slice(cuts[n] + 1, cut));
  const text = args.join(' ');
  // A guard that ran out, also by a call that threw, stays used up for the rest of the decision.
  const runs = alternatives.map((alternative) => [alternative, text]);
  const matched = budget.slow ? [] : (namingBatch(runs, budget) ?? []);
  const vectors = [];
  for (let n = 0; n < matched.length && !budget.out && !budget.slow; n += 1) {
    if (!matched[n]) continue;
    for (const set of alternativeWays(args, alternatives[n], budget)) {
      const vector = args.map((_, i) => set.includes(i));
      if (!vectors.some((known) => known.every((v, i) => v === vector[i]))) vectors.push(vector);
    }
  }
  if (budget.slow) slowRules?.push({ rule, naming: true });
  else if (budget.out) longRules?.push(rule);
  if (budget.slow || budget.out) return [none];
  const held = (small, big) => small !== big && small.every((v, i) => !v || big[i]);
  const ways = vectors.filter((vector) => !vectors.some((other) => held(vector, other))).slice(0, MAX_WAYS);
  // A match of the pattern is a match of one of its alternatives, so at least one way is found.
  return ways;
}

// The ways of naming of a rule against the command, or null when the rule does not match. A word rule has one way:
// the arguments its literal tokens matched. During decide and decideNamed the ways of a rule and a command are kept.
function namingWays(args, rule) {
  if (!isRegexRule(rule)) {
    const detail = matchWords(args, ruleTokens(rule));
    return detail === null ? null : [args.map((_, i) => detail.literal.includes(i))];
  }
  const key = JSON.stringify([rule, args]);
  if (namingMemo?.has(key)) return namingMemo.get(key);
  if (matchRegexRule(args, rule) === null) return null;
  const ways = regexWays(args, rule);
  namingMemo?.set(key, ways);
  return ways;
}

// null when the rule does not match the arguments, else way number way of naming them: for each argument whether the
// rule names it, or null when the rule has no such way. A word rule names what its literal tokens matched, in way 0.
// A regex rule names an argument only when the pattern cannot match without the place that writes it, and the
// arguments of one way are written by one way of matching the pattern.
export function matchNamed(args, rule, way = 0) {
  const ways = namingWays(args, rule);
  return ways === null ? null : (ways[way] ?? null);
}

// Length of the repeat that starts at source[i], or 0 when there is none.
function repeatAt(source, i) {
  if ('*+?'.includes(source[i] ?? ' ')) return 1;
  const counted = stickyAt(COUNTED_AT, source, i);
  return counted === null ? 0 : counted[0].length;
}

// Scans a pattern for a backreference, or a repeat applied to a group that holds a repeat or "|".
function slowPattern(source) {
  const groups = [{ risky: false }];
  let i = 0;
  while (i < source.length) {
    const ch = source[i];
    const top = groups[groups.length - 1];
    if (ch === '\\') {
      const next = source[i + 1];
      if ((next >= '1' && next <= '9') || (next === 'k' && source[i + 2] === '<')) return true;
      i += 2;
    } else if (ch === '[') {
      i += 1;
      while (i < source.length && source[i] !== ']') i += source[i] === '\\' ? 2 : 1;
      i += 1;
    } else if (ch === '(') {
      groups.push({ risky: false });
      i += source[i + 1] === '?' ? 2 : 1;
    } else if (ch === ')' && groups.length > 1) {
      groups.pop();
      const parent = groups[groups.length - 1];
      const repeat = repeatAt(source, i + 1);
      if (repeat > 0 && top.risky) return true;
      parent.risky ||= top.risky || repeat > 0;
      i += 1 + repeat;
    } else {
      const repeat = repeatAt(source, i);
      if (repeat > 0 || ch === '|') top.risky = true;
      i += Math.max(repeat, 1);
    }
  }
  return false;
}

// The items of a pattern in order: an atom (one character, an escape, a class or a dot) and whether a repeat without
// an upper bound follows it. A group, "|", "^", "$" or a repeat after a group is null and ends a run of items.
function patternItems(source) {
  const items = [];
  let i = 0;
  while (i < source.length) {
    const rest = source.slice(i);
    const marker = GROUP_OPEN.exec(rest)?.[0] ?? (')|^$'.includes(source[i]) ? source[i] : REPEAT.exec(rest)?.[0]);
    if (marker !== undefined) {
      items.push(null);
      i += marker.length;
      continue;
    }
    let end = source[i] === '\\' ? i + 2 : i + 1;
    if (source[i] === '[') {
      while (end < source.length && source[end] !== ']') end += source[end] === '\\' ? 2 : 1;
      end += 1;
    }
    const repeat = REPEAT.exec(source.slice(end))?.[0] ?? '';
    items.push({ atom: source.slice(i, end), unbounded: UNBOUNDED.test(repeat) });
    i = end + repeat.length;
  }
  return items;
}

// Whether two atoms can match the same character, tried on every ASCII character and two others.
function overlap(a, b) {
  const first = RegExp(`^${a}$`);
  const second = RegExp(`^${b}$`);
  return PROBES.some((ch) => first.test(ch) && second.test(ch));
}

// Two atoms in a row, each repeated without an upper bound, that can match the same character, such as .*.* or \S*\S*.
function adjacentRepeats(source) {
  const items = patternItems(source);
  return items.some((item, i) => i > 0 && item?.unbounded === true && items[i - 1]?.unbounded === true
    && overlap(items[i - 1].atom, item.atom));
}

function compiles(source) {
  try {
    RegExp(source);
    return true;
  } catch {
    return false;
  }
}

export function ruleWarning(rule) {
  if (!isRegexRule(rule)) return null;
  const source = regexSource(rule);
  return slowPattern(source) || (compiles(source) && adjacentRepeats(source)) ? SLOW_PATTERN : null;
}

export function allowWarnings(allow) {
  if (!Array.isArray(allow)) return [];
  return allow.flatMap((rule, i) => {
    const warning = ruleWarning(rule);
    return warning === null ? [] : [sayText('ruleAt', { list: 'allow', i, text: warning })];
  });
}

export function matchRule(args, rule) {
  return matchRuleDetail(args, rule) !== null;
}

function describeChar(ch) {
  const code = ch.codePointAt(0);
  if (code < 0x20 || code === 0x7f || code > 0x7e) {
    return `U+${code.toString(16).toUpperCase().padStart(4, '0')}`;
  }
  return `"${ch}"`;
}

// The refusal of a character that is not plain.
function characterRefusal(ch) {
  return {
    reason: `character ${describeChar(ch)} is not allowed: this target only accepts plain commands `
      + 'made of letters, digits and _ @ % + = : , . / - (no quotes, pipes, redirects or shell syntax)',
    short: `character ${describeChar(ch)} not allowed`,
  };
}

// The words of a command: a string of at most MAX_BYTES bytes, split on runs of spaces and tabs, not empty.
function commandWords(command) {
  if (typeof command !== 'string') throw new AllowError('command must be a string', 'invalid command');
  if (Buffer.byteLength(command) > MAX_BYTES) {
    throw new AllowError(`command is longer than ${MAX_BYTES} bytes`, 'command too long');
  }
  const words = command.split(/[ \t]+/).filter(Boolean);
  if (words.length === 0) throw new AllowError('command is empty', 'empty command');
  return words;
}

export function tokenizeSshCommand(command) {
  const tokens = commandWords(command);
  const refusal = plainWordsRefusal(tokens, []);
  if (refusal !== null) throw new AllowError(refusal.reason, refusal.short);
  return tokens;
}

// The words of a command as tokenizeSshCommand cuts them, with a control character refused anywhere, and without
// its checks of plain characters and of a first word with "-": plainWordsRefusal makes those for the words that no
// rule names.
export function splitCommand(command) {
  const words = commandWords(command);
  const control = CONTROL_CHAR.exec(command);
  if (control !== null) {
    const refusal = characterRefusal(control[0]);
    throw new AllowError(refusal.reason, refusal.short, control.index);
  }
  return words;
}

// The checks of tokenizeSshCommand after the split, in its order, for the words that are not named: each word made
// only of plain characters, then a first word that does not start with "-". null when they pass.
// While marking, a refusal has at, the index of the word, and char, the place of the character in it.
export function plainWordsRefusal(words, named) {
  const index = words.findIndex((word, i) => named[i] !== true && !SAFE_TOKEN.test(word));
  if (index !== -1) {
    const bad = words[index];
    const ch = [...bad].find((c) => UNSAFE_CHAR.test(c));
    return withAt(characterRefusal(ch), [index], bad.indexOf(ch));
  }
  if (named[0] !== true && words[0]?.startsWith('-')) {
    return withAt({ reason: 'command may not start with "-"', short: 'starts with "-"' }, [0], 0);
  }
  return null;
}

export function checkRawSshCommand(command) {
  if (typeof command !== 'string') throw new AllowError('command must be a string', 'invalid command');
  if (Buffer.byteLength(command) > MAX_BYTES) {
    throw new AllowError(`command is longer than ${MAX_BYTES} bytes`, 'command too long');
  }
  if (command.trim() === '') throw new AllowError('command is empty', 'empty command');
  if (command.includes('\u0000')) throw new AllowError('command contains a NUL byte', 'control character', command.indexOf('\u0000'));
  const control = CONTROL_CHAR.exec(command);
  if (control !== null) throw new AllowError('command contains a control character', 'control character', control.index);
  if (command.trimStart().startsWith('-')) {
    throw new AllowError('command may not start with "-"', 'starts with "-"', command.length - command.trimStart().length);
  }
  return command;
}

// The count of an allow list for the UP line of a target: everything allowed for "any", else its rules; an MCP rule
// that is an object counts as one rule.
export function countRules(allow) {
  if (allow === 'any') return 'everything allowed';
  if (allow.length === 0) return 'no rules';
  return allow.length === 1 ? '1 rule' : `${allow.length} rules`;
}

export function describeAllow(allow) {
  if (allow === 'any') return 'any command';
  if (allow.length === 0) return 'nothing (empty allowlist)';
  return allow.join('; ');
}

// A count and a time guard for naming: NAMING_COUNT, and NAMING_GUARD_MS of naming runs.
function newBudget() {
  return {
    left: NAMING_COUNT, out: false, slow: false, used: 0,
  };
}

// Runs work as one decision: the lists slow and long of the regex rules too slow or too long, the ways of naming kept,
// and one count and one time guard for all the naming. A decision inside another, made by a check or a match, keeps
// lists of its own but shares the count and the guard of the outer one, so that no check can make the naming of one
// decision longer. The state of the decision around it, if any, is given back after, even when work throws.
function asDecision(slow, long, work) {
  const outer = [slowRules, longRules, namingMemo, namingBudget];
  slowRules = slow;
  longRules = long;
  namingMemo = new Map();
  namingBudget = outer[3] ?? newBudget();
  try {
    return work();
  } finally {
    [slowRules, longRules, namingMemo, namingBudget] = outer;
  }
}

// match(args, rule) says whether one rule matches; a kind whose words need their own matching passes its own.
// The trace of "any" and of no rule.
const ANY_TRACE = () => ({ by: 'any', at: null, marks: [] });
const NONE_TRACE = () => ({ by: 'none', at: null, marks: [] });

// match(args, rule) says whether one rule matches; a kind whose words need their own matching passes its own. While
// marking, an allowed decision has the trace of the rule, with the marks of ruleMarks for the matcher of this file
// and none for a matcher of a kind, whose words this file does not know.
export function decide(args, allow, match = matchRule) {
  if (allow === 'any') return markedWith({ allowed: true, rule: 'any' }, ANY_TRACE);
  const slow = [];
  const long = [];
  const rule = asDecision(slow, long, () => allow.find((r) => match(args, r)));
  if (rule !== undefined) {
    return markedWith({ allowed: true, rule }, () => ({ by: 'allow', at: allow.indexOf(rule), marks: match === matchRule ? ruleMarks(args, rule, null) : [] }));
  }
  return unmatchedRefusal(allow, slow, long);
}

// unmatchedDecision, with the trace of no rule while marking.
function unmatchedRefusal(allow, slow, long) {
  return markedWith(unmatchedDecision(allow, slow, long), NONE_TRACE);
}

// The refusal when no rule of the list matched: a regex rule that ran out of time, a regex rule whose naming used up
// the count, an empty list, or not on the list.
function unmatchedDecision(allow, slow, long) {
  const listed = `not on the allowlist for this target. Allowed: ${describeAllow(allow)}`;
  if (slow.length > 0) {
    const [{ rule, naming }] = slow;
    const what = naming
      ? `The naming of the words of this decision took longer than ${NAMING_GUARD_MS} ms, so the rule ${clip(rule, 64)} named nothing`
      : `The rule ${clip(rule, 64)} took longer than ${MATCH_TIME_MS} ms on this command, so it was treated as not matching`;
    return {
      allowed: false, reason: `${listed}. ${what}`, short: TOO_SLOW_SHORT, unmatched: true,
    };
  }
  if (long.length > 0) {
    return {
      allowed: false,
      reason: `${listed}. The rule ${clip(long[0], 64)} is too long or too open to name its words on this command, so it named nothing`,
      short: 'not on allowlist',
      unmatched: true,
    };
  }
  if (allow.length === 0) {
    return {
      allowed: false,
      reason: 'the allowlist for this target is empty, so every command is refused',
      short: 'allowlist is empty',
      unmatched: true,
    };
  }
  return {
    allowed: false,
    reason: listed,
    short: 'not on allowlist',
    unmatched: true,
  };
}

// A refusal of a check, as a decision.
function refused({ reason, short, needs }) {
  return { allowed: false, reason, short, ...(needs === undefined ? {} : { needs }) };
}

// What check gives, when it is null or a refusal with a reason and a short text; else a TypeError.
function checked(check, args, named, rule) {
  const refusal = check(args, named, rule);
  if (refusal === null || (typeof refusal?.reason === 'string' && typeof refusal.short === 'string')) return refusal;
  const what = typeof refusal === 'object' ? 'an object without them' : typeof refusal;
  throw new TypeError(`decideNamed: check must give null or an object with a reason and a short text, not ${what}`);
}

// decide for a kind whose built-in checks know which arguments a rule names. check(args, named, rule) gives null or
// a refusal { reason, short, needs? }; match(args, rule, way) gives null or one boolean per argument for each way of
// naming, 0, 1, 2 and on, until null. A way whose check refuses is passed over, since a later way or rule may name the
// thing; the first such refusal is given when no rule allows the command. A match that gives the same booleans again
// ends the ways of that rule.
// While marking, the decision has a trace: the rule that allowed, with the marks of what its way names (ruleMarks);
// for a refusal of the check, by 'check', the rule whose way gave it (null when no rule matched) and the marks of the
// words it refuses (refuseMarks); for no rule, by 'none'.
export function decideNamed(args, allow, check, match = matchNamed) {
  const none = args.map(() => false);
  const checkTrace = (refusal, at) => () => refusalTrace(args, refusal, at);
  if (allow === 'any') {
    const refusal = checked(check, args, none, null);
    return refusal === null ? markedWith({ allowed: true, rule: 'any' }, ANY_TRACE) : markedWith(refused(refusal), checkTrace(refusal, null));
  }
  const slow = [];
  const long = [];
  let first = null;
  let firstAt = null;
  let index = -1;
  let allowedNamed = null;
  const allowedBy = asDecision(slow, long, () => {
    for (const rule of allow) {
      index += 1;
      let previous = null;
      for (let way = 0; way < MAX_WAYS; way += 1) {
        const named = match(args, rule, way);
        if (named === null || (previous !== null && named.every((n, i) => n === previous[i]))) break;
        previous = named;
        const refusal = checked(check, args, named, rule);
        if (refusal === null) {
          allowedNamed = named;
          return rule;
        }
        if (first === null) {
          first = refusal;
          firstAt = index;
        }
      }
    }
    return null;
  });
  if (allowedBy !== null) {
    return markedWith({ allowed: true, rule: allowedBy }, () => ({ by: 'allow', at: index, marks: ruleMarks(args, allowedBy, allowedNamed) }));
  }
  const refusal = first ?? checked(check, args, none, null);
  if (refusal === null) return unmatchedRefusal(allow, slow, long);
  const trace = checkTrace(refusal, firstAt);
  // A regex rule that was too slow to match or to name, or too long or too open to name its words: the refusal says so.
  if (slow.length > 0) {
    return markedWith(refused({
      ...refusal,
      reason: `${refusal.reason}. The rule ${clip(slow[0].rule, 64)} was too slow on this command, so it named nothing`,
      short: TOO_SLOW_SHORT,
    }), trace);
  }
  if (long.length > 0) {
    return markedWith(refused({
      ...refusal,
      reason: `${refusal.reason}. The rule ${clip(long[0], 64)} is too long or too open to name its words on this command, so it named nothing`,
      short: TOO_LONG_SHORT,
    }), trace);
  }
  return markedWith(refused(refusal), trace);
}

// A word rule as the simplest command it allows: literals as written, \* as *, each * as sample, ... left out. null
// for a regex rule.
export function ruleSample(rule, sample = 'x') {
  if (isRegexRule(rule)) return null;
  return ruleTokens(rule).filter((token) => token !== '...')
    .map((token) => {
      if (token === LITERAL_STAR) return '*';
      return token === '*' ? sample : token;
    });
}

// The warning of the allow rule i that never allows anything, for the reason.
export const neverAllows = (i, reason) => sayText('ruleAt', { list: 'allow', i, text: sayText('ruleNever', { never: sayText('ruleNeverAllows'), reason }) });

// The warnings of the word rules that a field of the target stops: decideSample(words, rule, index) decides the
// sample of the rule, and a refusal with needs gives allow[N]: this rule never allows anything: NEEDS.
export function fieldWarnings(allow, decideSample) {
  if (!Array.isArray(allow)) return [];
  return allow.flatMap((rule, i) => {
    const words = ruleSample(rule);
    if (words === null) return [];
    const decision = decideSample(words, rule, i);
    return decision.allowed || decision.needs === undefined ? [] : [neverAllows(i, decision.needs)];
  });
}
