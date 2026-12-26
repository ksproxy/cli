import { MAX_REGEX_INPUT, isRegexRule, regexSource } from '../../rules/allowlist.js';

// The warnings of a block rule that surely never matches a command of the command and kafka kinds. The words of such a
// command hold no empty word, no tab, no line break and no control character, and a regex rule sees them joined by single
// spaces. A warning is given only where that is sure; a rule that may match gets none.

const CONTROL_CHAR = /[\u0000-\u0008\u000a-\u001f\u007f-\u009f]/;
const BRACES = /^\{(\d+)(?:,\d*)?\}/;
const GROUP_OPENER = /^\?(?:(:)|(=|!|<=|<!)|<[^>]*>|[a-z]*(?:-[a-z]*)?:)/;
const ESCAPE = /^\\(?:x[0-9A-Fa-f]{2}|u[0-9A-Fa-f]{4}|c[A-Za-z]|k<[^>]*>|.)/s;
const ESCAPED_CHAR = { t: '\t', n: '\n', r: '\r' };

// What every warning of a pattern that never matches adds: blockRefusal refuses a command whose words joined are over
// MAX_REGEX_INPUT characters for every regex rule, so even such a pattern blocks that command.
const OVER_LIMIT = ` (a command whose words joined are over ${MAX_REGEX_INPUT} characters is blocked by every regex rule anyway)`;

// A quantifier at the start of s: its least number of matches and its length; { min: 1, length: 0 } when there is none.
function quantifier(s) {
  const braces = BRACES.exec(s);
  let length = 0;
  let min = 1;
  if (braces !== null) {
    length = braces[0].length;
    min = Number(braces[1]);
  } else if (s[0] === '*' || s[0] === '?') {
    length = 1;
    min = 0;
  } else if (s[0] === '+') {
    length = 1;
  }
  if (length > 0 && s[length] === '?') length += 1;
  return { min, length };
}

// The pattern of a regex rule (it compiles) as a list of alternatives, each a list of items: a literal (a plain
// character, a character after a backslash that is not a letter or a digit, and \t, \n and \r), a group (with its
// alternatives, and look: whether it is a lookaround), an anchor, or other (a class, a dot, any other escape). Each item
// has min, the least number of times its quantifier lets it match.
function patternTree(source) {
  let at = 0;
  const alternatives = () => {
    const found = [[]];
    while (at < source.length && source[at] !== ')') {
      let item;
      if (source[at] === '|') {
        found.push([]);
        at += 1;
        continue;
      } else if (source[at] === '(') {
        const opener = GROUP_OPENER.exec(source.slice(at + 1));
        at += 1 + (opener === null ? 0 : opener[0].length);
        item = { kind: 'group', look: opener?.[2] !== undefined };
        item.alternatives = alternatives();
        at += 1;
      } else if (source[at] === '[') {
        at += source[at + 1] === '^' ? 2 : 1;
        while (source[at] !== ']') at += source[at] === '\\' ? 2 : 1;
        at += 1;
        item = { kind: 'other' };
      } else if (source[at] === '\\') {
        const [text] = ESCAPE.exec(source.slice(at));
        at += text.length;
        if (text.length === 2 && ESCAPED_CHAR[text[1]] !== undefined) item = { kind: 'literal', ch: ESCAPED_CHAR[text[1]] };
        else item = text.length === 2 && !/[A-Za-z0-9]/.test(text[1]) ? { kind: 'literal', ch: text[1] } : { kind: 'other' };
      } else {
        const ch = source[at];
        at += 1;
        if (ch === '^' || ch === '$') item = { kind: 'anchor' };
        else item = ch === '.' ? { kind: 'other' } : { kind: 'literal', ch };
      }
      const q = quantifier(source.slice(at));
      at += q.length;
      item.min = q.min;
      found.at(-1).push(item);
    }
    return found;
  };
  return alternatives();
}

// The runs of items that every match of the pattern goes through: the one alternative of the pattern, and inside it,
// again and again, the one alternative of a group that must match at least once; never a lookaround, an optional
// group or a group with several alternatives.
function requiredRuns(alternatives, runs = []) {
  if (alternatives.length !== 1) return runs;
  runs.push(alternatives[0]);
  for (const item of alternatives[0]) {
    if (item.kind === 'group' && !item.look && item.min >= 1) requiredRuns(item.alternatives, runs);
  }
  return runs;
}

const isChar = (item, test) => item !== undefined && item.kind === 'literal' && item.min >= 1 && test(item.ch);
const isSpace = (item) => isChar(item, (ch) => ch === ' ');

// The first or last item of a run that every match goes through, past anchors and into a group that must match once.
function edgeItem(items, last) {
  const list = items.filter((item) => item.kind !== 'anchor');
  const item = last ? list.at(-1) : list[0];
  if (item?.kind === 'group' && !item.look && item.min >= 1 && item.alternatives.length === 1) return edgeItem(item.alternatives[0], last);
  return item;
}

// The warning text for a pattern that surely never matches, or null. Only characters that every match goes through
// count: no alternative at the top level, no class, no optional part and no lookaround. The first fault found is told,
// in the order start, end, two spaces, tab, line break.
function neverMatchesReason(source) {
  const runs = requiredRuns(patternTree(source));
  if (runs.length === 0) return null;
  if (isSpace(edgeItem(runs[0], false))) return 'this pattern starts with a space, which never matches: the words of a command never start with a space';
  if (isSpace(edgeItem(runs[0], true))) return 'this pattern ends with a space, which never matches: the words of a command never end with a space';
  if (runs.some((run) => run.some((item, k) => isSpace(item) && (item.min >= 2 || isSpace(run[k + 1]))))) {
    return 'this pattern writes two spaces in a row, which never match: the words of a command are joined by single spaces';
  }
  if (runs.some((run) => run.some((item) => isChar(item, (ch) => ch === '\t')))) {
    return 'this pattern writes a tab, which never matches: the words of a command hold no tab and are joined by single spaces';
  }
  if (runs.some((run) => run.some((item) => isChar(item, (ch) => ch === '\n' || ch === '\r')))) {
    return 'this pattern writes a line break, which never matches: the words of a command hold no line break';
  }
  return null;
}

// The words of a word rule.
export const ruleWords = (rule) => rule.trim().split(/\s+/);

// The text of the warning for a block rule that surely never matches, whatever the kind, or null: a regex rule that
// writes what no command holds (with OVER_LIMIT, which is true of every regex block rule), or a word rule with a control
// character in a word, since a command with a control character is refused before the block list.
export function neverBlocksText(rule) {
  if (isRegexRule(rule)) {
    const text = neverMatchesReason(regexSource(rule));
    return text === null ? null : `${text}${OVER_LIMIT}`;
  }
  if (!ruleWords(rule).some((word) => CONTROL_CHAR.test(word))) return null;
  return 'this rule never blocks anything: it holds a control character, and a command with a control character is refused';
}
