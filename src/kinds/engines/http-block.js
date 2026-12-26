import { allowWarnings, isRegexRule, regexSource } from '../../rules/allowlist.js';
import { blockRefusal, blockWarnings, describeBlock } from '../../rules/block.js';
import { InventoryError, checkBlock } from '../../inventory/checks.js';
import {
  BODY_WORD, matchRequestNamed, matchRequestRule, readRequest, requestWords, ruleProblem, splitRule,
} from './http.js';

// The block list of the three kinds on the http engine: http, elasticsearch and rabbitmq. A block rule is a request
// line without an ending, or a regex(...) rule, and it sees the very words of requestWords that an allow rule sees.

const NO_ENDING = 'a block rule takes no ending: it blocks the request whatever comes with it';
// A regex block rule that looks for an ending: its text holds \+key:, [+]key:, \+query: or [+]query:, in any letter case.
const REGEX_ENDING = /(?:\\\+|\[\+\])(?:key|query):/i;
// The method and the segment that stand in for * in the path of a rule, for the reader.
const ANY_METHOD = 'GET';
const ANY_SEGMENT = 'x';

// block: the rules as checkBlock checks them; a word rule must also be a request line as allow takes it (ruleProblem
// with the options of the kind), and take no ending: a word after the path that starts with "+" is an error, the rule
// split on white space as the matcher splits it. A regex rule is only compiled, by checkBlock.
export function checkHttpBlock(entry, where, example, options = {}) {
  const block = checkBlock(entry, where);
  const form = `a block rule is a method and a path, for example ${example}, with no ending`;
  block.forEach((rule, i) => {
    if (isRegexRule(rule)) return;
    const after = rule.trim().split(/\s+/).slice(2);
    const at = `${where}: block[${i}]`;
    if (after.some((word) => word.startsWith('+'))) throw new InventoryError(`${at}: ${NO_ENDING}`);
    const problem = after.length > 0 ? form : ruleProblem(rule, form, options);
    if (problem !== null) throw new InventoryError(`${at}: ${problem}`);
  });
  return block;
}

// The index N of a refusal of blockRefusal: every text of it names block[N] before the rule.
const blockIndex = (refusal) => Number(/block\[(\d+)\]/.exec(refusal.reason)[1]);

// null, or the refusal of the first rule of block that matches the request: blockRefusal of the words with the body
// word, and, when the request has a body, of the words without it; of the two refusals, the one of the rule that comes
// first in the list, and the one with the body word when it is the same rule. A word rule has no +body, so it matches
// only the words without the body word; a regex rule may match either.
export function httpBlockRefusal(request, block, options = {}) {
  const words = requestWords(request);
  const forms = request.body === undefined ? [words] : [words, words.filter((word) => word !== BODY_WORD)];
  const match = (args, rule) => matchRequestRule(args, rule, options);
  const named = (args, rule) => matchRequestNamed(args, rule, options);
  const refusals = forms.map((form) => blockRefusal(form, block, match, named)).filter((refusal) => refusal !== null);
  if (refusals.length === 0) return null;
  return refusals.reduce((first, other) => (blockIndex(other) < blockIndex(first) ? other : first));
}

// The warning of a regex block rule that looks for +key: or +query:, or null: an ending is part of a rule and never
// of the words of a request, so such a pattern matches only a path segment that holds the text.
function endingWarning(rule, i) {
  if (!REGEX_ENDING.test(regexSource(rule))) return null;
  return `block[${i}]: this pattern looks for +key: or +query:, which are part of a rule and never of the words of a request; it matches only a path segment that holds it`;
}

// The characters that a path segment may hold, as a literal of a pattern stands for them (readPath of the engine).
const SEGMENT_CHAR = /^[A-Za-z0-9\-._~!$&'()*+,=:%]$/;
const CAPITAL = /^[A-Z]$/;
const SMALL = /^[a-z]$/;
// A character that may stand right after the space that follows the method: the second word starts with "/" or is +body.
const NOT_SECOND = /^[A-Za-z0-9_-]$/;
// A quantifier in braces, {n}, {n,} or {n,m}; any other brace is a literal.
const BRACES = /^\{(\d+)(?:,\d*)?\}/;
// The opener of a group after "(?": a plain group, a lookaround, a named group, or a group of flags.
const GROUP_OPENER = /^\?(?:(:)|(=|!|<=|<!)|<[^>]*>|([a-z]*)(?:-([a-z]*))?:)/;
// The length of an escape that stands for a character or a class: \xHH, \uHHHH, \cX, \k<name>, else two.
const ESCAPE = /^\\(?:x[0-9A-Fa-f]{2}|u[0-9A-Fa-f]{4}|c[A-Za-z]|k<[^>]*>|.)/s;

// The pattern of a regex rule as a tree: a list of alternatives, each a list of items. An item is a literal with its
// character, a group with its type (plain, look or flags), its flags on and off and its alternatives, or other (a
// class, an escape of a class, a dot, a back reference); an anchor is ^ or $. Each item has min, the least number of
// times its quantifier lets it match, and text, the item with its quantifier as the pattern writes it. The pattern
// compiled, so the tree is read without checks.
function parsePattern(source) {
  let at = 0;
  const quantifier = () => {
    let min = 1;
    const ch = source[at];
    const braces = BRACES.exec(source.slice(at));
    if (ch === '*' || ch === '?') min = 0;
    else if (braces !== null) min = Number(braces[1]);
    else if (ch !== '+') return 1;
    at += braces === null ? 1 : braces[0].length;
    if (source[at] === '?') at += 1;
    return min;
  };
  const group = () => {
    const opener = GROUP_OPENER.exec(source.slice(at + 1));
    at += 1 + (opener === null ? 0 : opener[0].length);
    let item = { kind: 'group', type: 'plain' };
    if (opener?.[2] !== undefined) item = { kind: 'group', type: 'look' };
    if (opener?.[3] !== undefined) item = { kind: 'group', type: 'flags', on: opener[3], off: opener[4] ?? '' };
    item.alternatives = alternatives();
    at += 1;
    return item;
  };
  const charClass = () => {
    at += source[at + 1] === '^' ? 2 : 1;
    while (source[at] !== ']') at += source[at] === '\\' ? 2 : 1;
    at += 1;
    return { kind: 'other' };
  };
  const escape = () => {
    const [text] = ESCAPE.exec(source.slice(at));
    at += text.length;
    return text.length === 2 && !/[A-Za-z0-9]/.test(text[1]) ? { kind: 'literal', ch: text[1] } : { kind: 'other' };
  };
  const single = () => {
    const ch = source[at];
    at += 1;
    if (ch === '^' || ch === '$') return { kind: 'anchor' };
    return ch === '.' ? { kind: 'other' } : { kind: 'literal', ch };
  };
  function alternatives() {
    const found = [[]];
    while (at < source.length && source[at] !== ')') {
      if (source[at] === '|') {
        found.push([]);
        at += 1;
      } else {
        const from = at;
        let item;
        if (source[at] === '(') item = group();
        else if (source[at] === '[') item = charClass();
        else if (source[at] === '\\') item = escape();
        else item = single();
        item.plus = source[at] === '+';
        item.min = quantifier();
        item.text = source.slice(from, at);
        found.at(-1).push(item);
      }
    }
    return found;
  }
  return alternatives();
}

// Whether an item is a literal that must match at least once and whose character passes test.
const isLiteral = (item, test) => item !== undefined && item.kind === 'literal' && item.min >= 1 && test(item.ch);
const isChar = (ch) => (item) => isLiteral(item, (one) => one === ch);
const isSlash = isChar('/');
const isSegment = (item) => isLiteral(item, (ch) => SEGMENT_CHAR.test(ch));
// Whether a group turns on the flag i, given whether it is on around it.
const caseless = (item, around) => (item.type === 'flags' ? item.on.includes('i') || (around && !item.off.includes('i')) : around);

// The runs of items that every match of the pattern goes through: the one alternative of the pattern, and inside it,
// again and again, the one alternative of a plain or flags group that must match at least once; never a lookaround,
// an optional group or a group with several alternatives. Each run with whether the flag i is on there.
function requiredRuns(alternatives, around = false, runs = []) {
  if (alternatives.length !== 1) return runs;
  runs.push({ items: alternatives[0], caseless: around });
  for (const item of alternatives[0]) {
    if (item.kind === 'group' && item.type !== 'look' && item.min >= 1) requiredRuns(item.alternatives, caseless(item, around), runs);
  }
  return runs;
}

// The first place of a run where test(items, k) holds, as [run, k], or null.
function firstPlace(runs, test) {
  for (const run of runs) {
    const k = run.items.findIndex((_, i) => test(run.items, i, run));
    if (k !== -1) return [run, k];
  }
  return null;
}

// The piece of a required run that writes a "/" right after a character of a segment, as written: the characters of
// the segment before it, and after it the characters and the slashes that a character of a segment follows; or null.
function slashPiece(runs) {
  const place = firstPlace(runs, (items, k) => isSegment(items[k]) && isSlash(items[k + 1]));
  if (place === null) return null;
  const [{ items }, k] = place;
  let start = k;
  while (isSegment(items[start - 1])) start -= 1;
  let end = k + 1;
  while (isSegment(items[end + 1]) || (isSlash(items[end + 1]) && isSegment(items[end + 2]))) end += 1;
  return items.slice(start, end + 1).map((item) => item.ch).join('');
}

// Whether a required run writes two spaces in a row.
const twoSpaces = (runs) => firstPlace(runs, (items, k) => isChar(' ')(items[k]) && isChar(' ')(items[k + 1])) !== null;

// The piece that a required run writes after a space, when a letter, a digit, "_" or "-" follows it: those characters,
// whether the space is repeated by a plain "+", and written, the space and those characters as the pattern writes them,
// with their counts; or null. After the method, every word of a request starts with "/" or is +body.
function spaceBeforeWord(runs) {
  const place = firstPlace(runs, (items, k) => isChar(' ')(items[k]) && isLiteral(items[k + 1], (ch) => NOT_SECOND.test(ch)));
  if (place === null) return null;
  const [{ items }, k] = place;
  let end = k + 1;
  while (isLiteral(items[end + 1], (ch) => NOT_SECOND.test(ch))) end += 1;
  return {
    piece: items.slice(k + 1, end + 1).map((item) => item.ch).join(''),
    plus: items[k].plus,
    written: items.slice(k, end + 1).map((item) => item.text).join(''),
  };
}

// The encoded "/" that a required run writes, without the flag i, as written: %2f, and on a kind without the virtual
// host also %2F; or null.
function encodedSlash(runs, vhost) {
  const letters = vhost ? ['f'] : ['f', 'F'];
  const place = firstPlace(runs, (items, k, run) => !run.caseless && isChar('%')(items[k]) && isChar('2')(items[k + 1])
    && isLiteral(items[k + 2], (ch) => letters.includes(ch)));
  return place === null ? null : `%2${place[0].items[place[1] + 2].ch}`;
}

// Whether every alternative surely never matches at the start of the words, which start with the method in capitals
// and a space, then a word that starts with "/" or is +body. An alternative, after its anchors ^, starts with a plain
// group that must match and all of whose alternatives never match; or with letters that must each match, one of them a
// small letter; or with capitals, none at all included, a space and a letter, a digit, "_" or "-". A group of flags, a lookaround, a class
// or an optional item is not judged.
function deadStart(alternatives) {
  return alternatives.every((items) => {
    let k = 0;
    while (items[k]?.kind === 'anchor') k += 1;
    const first = items[k];
    if (first?.kind === 'group') return first.type === 'plain' && first.min >= 1 && deadStart(first.alternatives);
    for (; isLiteral(items[k], (ch) => CAPITAL.test(ch) || SMALL.test(ch)); k += 1) {
      if (SMALL.test(items[k].ch)) return true;
    }
    return isChar(' ')(items[k]) && isLiteral(items[k + 1], (ch) => NOT_SECOND.test(ch));
  });
}

// The warnings of a regex block rule that surely never matches, or never matches where it writes something: its start
// (deadStart), a "/" right after a character of a segment (slashPiece), two spaces (twoSpaces), a space before a
// letter, a digit, "_" or "-" (spaceBeforeWord, not when the start is already warned about) and an encoded "/"
// (encodedSlash), each in a run that every match goes through.
function patternWarnings(rule, i, options) {
  const tree = parsePattern(regexSource(rule));
  const runs = requiredRuns(tree);
  const found = [];
  const dead = deadStart(tree);
  if (dead) found.push(`block[${i}]: this pattern never matches: the words of a request are the method in capital letters, then each path segment with its leading "/"`);
  const piece = slashPiece(runs);
  if (piece !== null) found.push(`block[${i}]: this pattern writes "${piece}": a path is matched one segment at a time, each with its "/", with a space between them; write "/${piece.split('/').join(' /')}"`);
  if (twoSpaces(runs)) found.push(`block[${i}]: this pattern writes two spaces in a row, which never match: the words of a request are joined by single spaces`);
  const word = dead ? null : spaceBeforeWord(runs);
  if (word?.plus && word.piece === 'body') found.push(`block[${i}]: this pattern writes " +body" with a plain "+", which repeats the space: write " \\+body"`);
  else if (word !== null) found.push(`block[${i}]: this pattern writes "${word.written}" with no "/" after the space, which never matches: after the method, every word of a request starts with "/" or is +body`);
  const encoded = encodedSlash(runs, options.vhostSegment === true);
  if (encoded !== null) {
    found.push(options.vhostSegment === true
      ? `block[${i}]: this pattern writes "${encoded}", which never matches: the reader gives the default virtual host as the word "/%2F", in capitals, and refuses every other encoded "/"`
      : `block[${i}]: this pattern writes "${encoded}", which never matches: the reader refuses an encoded "/" in a path`);
  }
  return found;
}

// The warning of a word block rule whose path the reader refuses in every request that the rule matches, or null. The
// path is the rule's own, with "x" for *, "*" for \*, and nothing for ...: a request that the rule matches has these
// literal segments and is at least as long. The method * is tried as GET.
function pathWarning(rule, i, options) {
  const [method, ...segments] = splitRule(rule, options).words;
  const path = segments.filter((word) => word !== '...').map((word) => (word === '*' ? ANY_SEGMENT : word.slice(1)));
  try {
    readRequest({ method: method === '*' ? ANY_METHOD : method, path: `/${path.join('/')}` }, options);
    return null;
  } catch (err) {
    return `block[${i}]: this rule never blocks anything: every request with this path is refused before any rule: ${err.message}`;
  }
}

// The warnings of one block rule that never matches or matches less than it seems.
function ownWarnings(rule, i, options) {
  if (!isRegexRule(rule)) return [pathWarning(rule, i, options)].filter((warning) => warning !== null);
  return [endingWarning(rule, i), ...patternWarnings(rule, i, options)].filter((warning) => warning !== null);
}

// The tokens of a rule for the cover test: the words of a word rule as the matcher sees them, without its endings
// (splitRule), none for a regex rule.
const tokensOf = (options) => (rule) => (isRegexRule(rule) ? null : splitRule(rule, options).words);

// The index N of a warning that starts with allow[N] or block[N].
const indexOf = (warning) => Number(/^\w+\[(\d+)\]/.exec(warning)[1]);
const byIndex = (a, b) => indexOf(a) - indexOf(b);

// The warnings of the rules, for start and check: first those of the block rules (the slow ones, then ownWarnings of
// each), in the order of the block rules; then those of allow (allowWarnings, then the rules that a block rule makes
// dead), in the order of the allow rules. Without a block list, allowWarnings alone.
export function httpRuleWarnings(target, options = {}) {
  const block = Array.isArray(target.block) ? target.block : [];
  const shared = blockWarnings(target.allow, block, tokensOf(options));
  const ofBlock = shared.filter((warning) => warning.startsWith('block['));
  const dead = shared.filter((warning) => warning.startsWith('allow['));
  const own = block.flatMap((rule, i) => ownWarnings(rule, i, options));
  return [...[...ofBlock, ...own].sort(byIndex), ...[...allowWarnings(target.allow), ...dead].sort(byIndex)];
}

// The line of the agent notes after the allowed requests, in a list: none without a block list.
export function blockLines(target) {
  if (!Array.isArray(target.block) || target.block.length === 0) return [];
  return [`- Blocked requests: ${describeBlock(target.block)} (refused whatever is allowed, and never sent to a reviewer)`];
}

// The field of the record and of list_targets: block only when the list is not empty.
export function blockField(target) {
  return Array.isArray(target.block) && target.block.length > 0 ? { block: target.block } : {};
}
