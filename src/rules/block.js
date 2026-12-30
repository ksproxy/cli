import { clip } from '../cli/text.js';
import { sayText } from '../texts/say.js';
import {
  MAX_REGEX_INPUT, TOO_SLOW_SHORT, blockMarks, decide, isRegexRule, markedWith, matchNamed, matchRule, neverAllows, regexSource, ruleTokens,
  ruleWarning, validateRule,
} from './allowlist.js';

// The block list of a target: rules in the language of allow, and a call that one of them matches is refused,
// whatever allow holds. Every kind calls blockRefusal in its decide, right after the call is read into words.
// These helpers are for rules that are strings: an mcp rule can be an object, and the mcp kind builds a refusal of
// the same form in its own file (blockedCall), whose texts for a slow or a long value name the argument.

const REST = '...';
const STAR = '*';
// The group that makes a dot match a line break too, around the pattern of a regex block rule.
const DOT_ALL_OPEN = '(?s:';

function refusal(reason) {
  return {
    allowed: false, blocked: true, reason, short: 'blocked',
  };
}

// The regex rule as a block rule is tried: its pattern inside the group DOT_ALL_OPEN, so that a dot also matches a line
// break; null when that is no valid rule, which a rule that validateRule accepted gives only on another Node.js than the
// one that accepted it (caseGroupProblem).
function dotAll(rule) {
  const tried = `regex(${DOT_ALL_OPEN}${regexSource(rule)}))`;
  try {
    validateRule(tried);
  } catch {
    return null;
  }
  return tried;
}

// null, or the refusal of the first rule of block that matches args. args are the very words that the kind matches a
// regex rule on. A regex rule is tried here, by matchRule, with a dot that also matches a line break (DOT_ALL_OPEN); it
// counts as matching when it runs out of time, and when args joined by spaces are longer than MAX_REGEX_INPUT, on which
// the pattern is not tried. A kind that tries two forms of one call (the http kinds, with and without +body) calls this
// once per form. match(args, rule) is the kind's plain matcher of a word rule, matchRule for most kinds, and is never
// given a regex rule: never a matcher that also judges names, flags, a program or an ending. The texts show the rule
// as the owner wrote it. A rule that is not a string, which checkBlock never lets through, throws a TypeError before
// any rule is tried.
// The trace of a block rule that counts as matching without a match: no marks.
const blockTrace = (i) => () => ({ by: 'block', at: i, marks: [] });

// While marking, a refusal has the trace by 'block' with the index of the rule, and for a rule that matched the marks
// of blockMarks: named(args, rule) gives what a word rule names, one boolean per word, matchNamed by default (the
// literal words of the rule), or the kind's own for a kind whose words a rule matches its own way. A rule that counts
// as matching without a match has no marks.
export function blockRefusal(args, block, match = matchRule, named = matchNamed) {
  if (!Array.isArray(block)) return null;
  if (block.some((rule) => typeof rule !== 'string')) throw new TypeError('a block rule must be a string');
  const tooLong = args.join(' ').length > MAX_REGEX_INPUT;
  for (const [i, rule] of block.entries()) {
    let decision;
    let tried = null;
    if (isRegexRule(rule)) {
      if (tooLong) {
        return markedWith(refusal(`blocked for this target: the command is longer than ${MAX_REGEX_INPUT} characters, so the rule block[${i}] ${clip(rule, 64)} counts as matching`), blockTrace(i));
      }
      tried = dotAll(rule);
      if (tried === null) return markedWith(refusal(`blocked for this target: the rule block[${i}] ${clip(rule, 64)} cannot be tried, so it counts as matching`), blockTrace(i));
      decision = decide(args, [tried]);
    } else {
      decision = decide(args, [rule], match);
    }
    if (decision.allowed) {
      return markedWith(refusal(`blocked for this target by the rule block[${i}]: ${rule}`), () => ({
        by: 'block', at: i, marks: blockMarks(args, rule, tried, tried === null ? (named(args, rule) ?? []) : null),
      }));
    }
    if (decision.short === TOO_SLOW_SHORT) {
      return markedWith(refusal(`blocked for this target: the rule block[${i}] ${clip(rule, 64)} took longer than 100 ms on this command, so it counts as matching`), blockTrace(i));
    }
  }
  return null;
}

// The block rules, for the line of the agent notes.
export function describeBlock(block) {
  return block.join('; ');
}

// Whether the block token b matches every word that the allow token a matches, at one place. A star matches one word
// that does not start with "-": the word *, which \* matches, or a literal that does not start with "-".
function tokenCovers(b, a) {
  if (b === a) return true;
  return b === STAR && a !== REST && !a.startsWith('-');
}

// Whether the word rule of blockTokens matches every command that the word rule of allowTokens matches. It may say
// false when the answer is true, never true when it is false.
export function ruleCovers(blockTokens, allowTokens) {
  const open = blockTokens[blockTokens.length - 1] === REST;
  const fixed = open ? blockTokens.slice(0, -1) : blockTokens;
  // Three dots in the allow rule are never covered at a place before the dots of the block rule: tokenCovers says so.
  if (open ? allowTokens.length < fixed.length : allowTokens.length !== fixed.length) return false;
  return fixed.every((token, i) => tokenCovers(token, allowTokens[i]));
}

function wordTokens(rule) {
  return typeof rule === 'string' && !isRegexRule(rule) ? ruleTokens(rule) : null;
}

// Whether a rule is a regex rule that writes a negative look-around, (?! or (?<!, anywhere, also escaped. A regex block
// rule is tried with a dot that also matches a line break (DOT_ALL_OPEN), which matches more, but inside a negative
// look-around more is less: so such a block rule may not block a command that the same text allows. The mcp kind asks
// it for a regex value too.
export function negativeLook(rule) {
  return isRegexRule(rule) && /\(\?<?!/.test(regexSource(rule));
}

// Whether two rules are the same text, once trimmed, and the block rule matches every command the allow rule matches:
// not for a regex rule with a negative look-around.
function sameText(a, b) {
  return typeof a === 'string' && typeof b === 'string' && a.trim() === b.trim() && !negativeLook(a);
}

// The index of the first block rule that matches every command the allow rule matches, or -1.
function coveringRule(rule, block, tokensOf) {
  const allowTokens = tokensOf(rule);
  return block.findIndex((blockRule) => {
    if (sameText(rule, blockRule)) return true;
    if (allowTokens === null) return false;
    const blockTokens = tokensOf(blockRule);
    return blockTokens !== null && ruleCovers(blockTokens, allowTokens);
  });
}

// The warnings of start and check: the slow block rules, then the allow rules that a block rule makes dead.
// tokensOf(rule) gives the tokens of a word rule as the kind matches them, or null for a rule not to judge.
export function blockWarnings(allow, block, tokensOf = wordTokens) {
  if (!Array.isArray(block)) return [];
  const slow = block.flatMap((rule, i) => {
    const warning = ruleWarning(rule);
    return warning === null ? [] : [sayText('ruleAt', { list: 'block', i, text: warning })];
  });
  if (!Array.isArray(allow)) return slow;
  const dead = allow.flatMap((rule, i) => {
    const j = coveringRule(rule, block, tokensOf);
    return j === -1 ? [] : [neverAllows(i, sayText('ruleRefusedByBlock', { j, what: 'command' }))];
  });
  return [...slow, ...dead];
}
