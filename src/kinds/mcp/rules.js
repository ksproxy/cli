import {
  MAX_REGEX_INPUT, TOO_SLOW_SHORT, caseGroupProblem, decide, markedWith, isRegexRule, matchRuleDetail, regexSource, ruleWarning, validateRule,
} from '../../rules/allowlist.js';
import { negativeLook } from '../../rules/block.js';
import { InventoryError, checkKeys, isObject } from '../../inventory/checks.js';
import { clip } from '../../cli/text.js';
import { MAX_JSON_DEPTH, tooDeep } from '../shared.js';

// The rules of an mcp target and its pinned arguments. A rule is a tool name, which allows that tool with any
// arguments, or { tool, arguments }, which also requires each named top-level argument to be present and to match: a
// JSON string, number or boolean that must be equal, "*" (present, any value), "\*" (the text *), or "regex(...)", which
// must match the whole text of the value (a string as it is, anything else as compact JSON with sorted keys). Arguments
// a rule does not name are free. A block rule has the same forms, and a call that one matches is refused whatever
// allow holds (blockedCall); it matches wider than the same rule in allow, never narrower.

export const TOOL_NAME = /^[A-Za-z0-9_.-]{1,128}$/;
const ARGUMENT_NAME = /^[A-Za-z0-9_][A-Za-z0-9_.-]{0,63}$/;
const PROTOTYPE_KEYS = ['__proto__', 'constructor', 'prototype'];
const MAX_NAMED = 50;
const MAX_VALUE_CHARS = 1000;
export const MAX_ARGUMENT_BYTES = 192 * 1024;
const REGEX_OPEN = 'regex(';
const LITERAL_STAR = '\\*';
const CALL_KEYS = ['tool', 'arguments'];
const MAX_ALLOWED_TEXT = 1000;

// A value as compact JSON with the keys of every object sorted, cut once it passes max characters: the text a regex
// value sees (which never matches past 1000 characters) and the audit keeps. Never throws, however deep the value.
export function sortedJson(value, max = MAX_VALUE_CHARS + 1) {
  let out = '';
  const write = (item) => {
    if (out.length > max) return;
    if (Array.isArray(item)) {
      out += '[';
      item.forEach((child, i) => {
        if (i > 0) out += ',';
        write(child);
      });
      out += ']';
    } else if (isObject(item)) {
      out += '{';
      Object.keys(item).sort().forEach((key, i) => {
        out += `${i > 0 ? ',' : ''}${JSON.stringify(key)}:`;
        write(item[key]);
      });
      out += '}';
    } else {
      out += JSON.stringify(item);
    }
  };
  write(value);
  return out.length > max ? out.slice(0, max) : out;
}

// The name of an argument in a rule or among the pinned arguments: never a name of the object prototype.
function checkArgumentName(name, at) {
  if (PROTOTYPE_KEYS.includes(name)) throw new InventoryError(`${at}: "${name}" is not an argument name ksproxy takes`);
  if (!ARGUMENT_NAME.test(name)) {
    throw new InventoryError(`${at}: ${JSON.stringify(clip(name, 64))} must be an argument name of letters, digits and _ . - (at most 64 characters)`);
  }
}

// One value of a rule: a string, a number or a boolean; a string that starts with regex( is a pattern that compiles
// and that this Node.js matches right (caseGroupProblem).
function checkRuleValue(value, at) {
  if (typeof value === 'number' || typeof value === 'boolean') return;
  if (typeof value !== 'string' || value.length > MAX_VALUE_CHARS) {
    throw new InventoryError(`${at}: must be a string of at most ${MAX_VALUE_CHARS} characters, a number, true or false`);
  }
  if (!value.trim().startsWith(REGEX_OPEN)) return;
  if (!isRegexRule(value)) throw new InventoryError(`${at}: regex(...) must be the whole value`);
  const source = regexSource(value);
  if (source.trim() === '') throw new InventoryError(`${at}: the regex pattern is empty`);
  try {
    RegExp(source);
    RegExp(`^(?:${source})$`);
  } catch (err) {
    throw new InventoryError(`${at}: the regex does not compile: ${err.message}`);
  }
  const problem = caseGroupProblem(source);
  if (problem !== null) throw new InventoryError(`${at}: ${problem}`);
}

// The named arguments of a rule, or the pinned arguments of a target: at most MAX_NAMED, each name checked.
function checkNamed(value, at, checkValue) {
  if (!isObject(value) || Object.keys(value).length > MAX_NAMED) {
    throw new InventoryError(`${at}: must be an object of at most ${MAX_NAMED} arguments`);
  }
  for (const [name, item] of Object.entries(value)) {
    checkArgumentName(name, at);
    checkValue(item, `${at}.${name}`);
  }
  return Object.fromEntries(Object.entries(value));
}

function checkRule(rule, at) {
  const toolProblem = `${at}: must be a tool name of letters, digits and _ . - (at most 128 characters), or {"tool": NAME, "arguments": {...}}`;
  if (typeof rule === 'string') {
    if (!TOOL_NAME.test(rule)) throw new InventoryError(toolProblem);
    return rule;
  }
  if (!isObject(rule)) throw new InventoryError(toolProblem);
  checkKeys(rule, CALL_KEYS, at);
  if (typeof rule.tool !== 'string' || !TOOL_NAME.test(rule.tool)) {
    throw new InventoryError(`${at}: tool: must be a tool name of letters, digits and _ . - (at most 128 characters)`);
  }
  const named = rule.arguments === undefined ? {} : checkNamed(rule.arguments, `${at}: arguments`, checkRuleValue);
  return { tool: rule.tool, arguments: named };
}

// The allow list of an inventory entry: a list of rules; "any" is refused, as for the command and SQL kinds.
export function checkMcpAllow(entry, where) {
  if (entry.allow === undefined) return [];
  if (entry.allow === 'any') throw new InventoryError(`${where}: allow: "any" is not supported for mcp targets; list the tools`);
  if (!Array.isArray(entry.allow)) {
    throw new InventoryError(`${where}: allow: must be a list of rules: a tool name, or {"tool": NAME, "arguments": {...}}`);
  }
  return entry.allow.map((rule, i) => checkRule(rule, `${where}: allow[${i}]`));
}

// The block list of an inventory entry: rules of the forms of allow, and [] when it is left out. A call that one of
// them matches is refused, whatever allow holds (blockedCall).
export function checkMcpBlock(entry, where) {
  if (entry.block === undefined) return [];
  if (!Array.isArray(entry.block)) {
    throw new InventoryError(`${where}: block: must be a list of rules: a tool name, or {"tool": NAME, "arguments": {...}}`);
  }
  return entry.block.map((rule, i) => checkRule(rule, `${where}: block[${i}]`));
}

// The pinned arguments of a target: values that ksproxy adds to every call; a string, a number or a boolean.
export function checkPinned(value, where) {
  if (value === undefined) return {};
  return checkNamed(value, `${where}: arguments`, (item, at) => {
    if (!['string', 'number', 'boolean'].includes(typeof item) || (typeof item === 'string' && item.length > MAX_VALUE_CHARS)) {
      throw new InventoryError(`${at}: must be a string of at most ${MAX_VALUE_CHARS} characters, a number, true or false`);
    }
  });
}

export const ruleTool = (rule) => (typeof rule === 'string' ? rule : rule.tool);
export const ruleArguments = (rule) => (typeof rule === 'string' ? {} : rule.arguments);

// A rule as one line: the tool, then its named arguments as compact JSON.
export function describeRule(rule) {
  const named = ruleArguments(rule);
  return Object.keys(named).length === 0 ? ruleTool(rule) : `${ruleTool(rule)} ${JSON.stringify(named)}`;
}

export function describeRules(allow) {
  return allow.length === 0 ? 'nothing (empty allowlist)' : clip(allow.map(describeRule).join('; '), MAX_ALLOWED_TEXT);
}

// The warnings of the regex values of the rules that can be very slow, as allowWarnings gives them for other kinds;
// field names the list, allow or block.
export function regexWarnings(rules, field = 'allow') {
  return rules.flatMap((rule, i) => Object.entries(ruleArguments(rule)).flatMap(([name, value]) => {
    const warning = typeof value === 'string' ? ruleWarning(value) : null;
    return warning === null ? [] : [`${field}[${i}].arguments.${name}: ${warning}`];
  }));
}

// Whether one value of the call matches what the rule asks of it.
function matchValue(present, actual, expected) {
  if (expected === '*') return present;
  if (!present) return false;
  if (expected === LITERAL_STAR) return actual === '*';
  if (isRegexRule(expected)) return matchRuleDetail([typeof actual === 'string' ? actual : sortedJson(actual)], expected) !== null;
  return actual === expected;
}

function matches(rule, tool, args) {
  if (ruleTool(rule) !== tool) return false;
  return Object.entries(ruleArguments(rule)).every(([name, expected]) => matchValue(Object.hasOwn(args, name), args[name], expected));
}

// The first rule that allows the tool with these arguments, or undefined. decideCall asks it with the pinned arguments
// added; perform asks it again with the arguments that are really sent.
export const allowingRule = (allow, tool, args) => allow.find((rule) => matches(rule, tool, args));

const refused = (reason, short) => ({ allowed: false, reason, short });
// The trace of a decision while marking (src/rules/allowlist.js marked): what decided, and the index of the rule or null.
// An MCP call has no words, so it has no marks.
const traceOf = (by, at = null) => ({ by, at, marks: [] });

// The block list of a target, [] when it has none.
export const blockOf = (target) => target.block ?? [];

// A block rule sees the tool name in any letter case, as a server may find its tools so.
const sameTool = (rule, tool) => ruleTool(rule).toLowerCase() === tool.toLowerCase();
const PLAIN_TYPES = ['string', 'number', 'boolean'];

// A plain value as a number: true is 1 and false is 0, a text as Number reads it, a blank text none.
function numberOf(value) {
  if (typeof value === 'number') return value;
  if (typeof value === 'boolean') return Number(value);
  return value.trim() === '' ? NaN : Number(value);
}

// Whether a value of the call is the value a block rule names: the same value, or a plain value of another type that
// a server may read as it: the same number (a text read as a number, true as 1, false as 0), or a boolean as its text
// in any letter case with spaces around. A list or an object is never a plain value.
function sameValue(actual, expected) {
  if (actual === expected) return true;
  if (!PLAIN_TYPES.includes(typeof actual) || typeof actual === typeof expected) return false;
  if (numberOf(actual) === numberOf(expected)) return true;
  const [text, other] = typeof actual === 'string' ? [actual, expected] : [expected, actual];
  return typeof text === 'string' && typeof other === 'boolean' && text.trim().toLowerCase() === String(other);
}

// What a regex value of a block rule may count as, besides matching or not.
const SLOW = 'slow';
const LONG = 'long';
const UNTRIED = 'untried';

// A regex value as a block rule tries it: its pattern inside (?s:...), so that a dot also matches a line break; null
// when that is no valid rule, which a checked rule gives only on another Node.js than the one that checked it
// (caseGroupProblem).
function dotAll(value) {
  const tried = `regex((?s:${regexSource(value)}))`;
  try {
    validateRule(tried);
  } catch {
    return null;
  }
  return tried;
}

// Whether one value of the call matches a value of a block rule: true, false, or SLOW, LONG or UNTRIED, which count
// as matching. An argument the call leaves out, or sends as null, matches, as the server may then use a value of its
// own; * matches any value; a regex is tried by decide of src/rules/allowlist.js on the text that allow sees, a text as it
// is, anything else as compact JSON with sorted keys, not tried when it is longer than MAX_REGEX_INPUT.
function blockValue(present, actual, expected) {
  if (!present || actual === null || expected === '*') return true;
  if (expected === LITERAL_STAR) return sameValue(actual, '*');
  if (!isRegexRule(expected)) return sameValue(actual, expected);
  const text = typeof actual === 'string' ? actual : sortedJson(actual);
  if (text.length > MAX_REGEX_INPUT) return LONG;
  const tried = dotAll(expected);
  if (tried === null) return UNTRIED;
  const decision = decide([text], [tried]);
  if (decision.allowed) return true;
  return decision.short === TOO_SLOW_SHORT ? SLOW : false;
}

// The text of a regex value that counts as matching, for the rule block[i] and its argument name.
function countedText(how, i, rule, name) {
  const shown = clip(describeRule(rule), 64);
  if (how === SLOW) return `blocked for this target: the rule block[${i}] ${shown} took longer than 100 ms on the argument ${name}, so it counts as matching`;
  if (how === LONG) return `blocked for this target: the argument ${name} is longer than ${MAX_REGEX_INPUT} characters, so the rule block[${i}] ${shown} counts as matching`;
  return `blocked for this target: the rule block[${i}] ${shown} cannot be tried, so it counts as matching`;
}

// The reason why the block rule i matches the call, or null: the tool in any letter case, and every argument it names
// through blockValue.
function blockReason(rule, i, tool, args) {
  if (!sameTool(rule, tool)) return null;
  let counted = null;
  for (const [name, expected] of Object.entries(ruleArguments(rule))) {
    const seen = blockValue(Object.hasOwn(args, name), args[name], expected);
    if (seen === false) return null;
    if (seen !== true && counted === null) counted = countedText(seen, i, rule, name);
  }
  return counted ?? `blocked for this target by the rule block[${i}]: ${describeRule(rule)}`;
}

// null, or the refusal of the first rule of block that matches the call: blocked, and no unmatched, so it is never
// sent to a reviewer. decideCall asks it with the pinned arguments added; perform asks it again with the arguments
// that are really sent. block may be left out.
export function blockedCall(block, tool, args) {
  if (!Array.isArray(block)) return null;
  for (const [i, rule] of block.entries()) {
    const reason = blockReason(rule, i, tool, args);
    if (reason !== null) {
      return markedWith({
        allowed: false, blocked: true, reason, short: 'blocked',
      }, () => traceOf('block', i));
    }
  }
  return null;
}

// Whether a block rule blocks every call of its tool: it names no argument, or only *, which every call matches.
const blocksWhole = (rule) => Object.values(ruleArguments(rule)).every((value) => value === '*');

// Whether a rule of block blocks every call of the tool, which is then not exported.
export function blocksTool(block, tool) {
  return Array.isArray(block) && block.some((rule) => blocksWhole(rule) && sameTool(rule, tool));
}

// Whether the block rule matches every call that the allow rule allows: the same tool in any letter case, and each
// argument the block rule names is * or the very value the allow rule names for it, but a regex value with a negative
// look-around (negativeLook of src/rules/block.js), which a block rule may match less. Unsure is false.
function covers(blockRule, allowRule) {
  const named = ruleArguments(allowRule);
  const same = (name, value) => Object.hasOwn(named, name) && named[name] === value && !negativeLook(value);
  return sameTool(blockRule, ruleTool(allowRule))
    && Object.entries(ruleArguments(blockRule)).every(([name, value]) => value === '*' || same(name, value));
}

// The warnings of start and check: the slow regex values of the block rules, then each allow rule that a block rule
// makes dead, naming the first such block rule.
export function mcpBlockWarnings(allow, block) {
  const dead = allow.flatMap((rule, i) => {
    const j = block.findIndex((blockRule) => covers(blockRule, rule));
    return j === -1 ? [] : [`allow[${i}]: this rule never allows anything: block[${j}] blocks every call it matches`];
  });
  return [...regexWarnings(block, 'block'), ...dead];
}

// The call as the tool gets it: { call: { tool, arguments } } or { refusal }. arguments may be left out. The arguments
// are given after a JSON round trip, as the session gets them over its socket: so ksproxy check judges what the session
// judges, and a number that JSON cannot hold, such as 1e999, is null.
export function readCall(input) {
  if (!isObject(input)) return { refusal: refused('the call must be an object with tool and arguments', 'invalid call') };
  const extra = Object.keys(input).find((key) => !CALL_KEYS.includes(key));
  if (extra !== undefined) {
    return { refusal: refused(`the call has the unknown field ${JSON.stringify(clip(extra, 64))}; give tool and arguments`, 'invalid call') };
  }
  if (typeof input.tool !== 'string' || !TOOL_NAME.test(input.tool)) {
    return { refusal: refused('tool must be the name of a tool of this MCP server: letters, digits and _ . -', 'invalid tool name') };
  }
  const args = input.arguments ?? {};
  if (!isObject(args)) return { refusal: refused('arguments must be a JSON object', 'invalid arguments') };
  if (tooDeep(args, MAX_JSON_DEPTH)) {
    return { refusal: refused(`the arguments are nested more than ${MAX_JSON_DEPTH} levels deep`, 'arguments too deep') };
  }
  let text;
  try {
    text = JSON.stringify(args);
  } catch {
    return { refusal: refused('the arguments cannot be written as JSON', 'invalid arguments') };
  }
  if (Buffer.byteLength(text) > MAX_ARGUMENT_BYTES) {
    return { refusal: refused(`the arguments are larger than ${MAX_ARGUMENT_BYTES} bytes of JSON`, 'arguments too large') };
  }
  return { call: { tool: input.tool, arguments: JSON.parse(text) } };
}

// The decision on one call: the call read, then the block list, then a pinned argument the call gives another value
// refused, then the first rule that allows the tool with the arguments. Both the block list and allow see the
// arguments with the pinned ones put over the call's, as perform would send them. No rule: refused, and never sent to
// the server.
// While marking, each decision has a trace: reader, block, check (a fixed argument), none or allow.
export function decideCall(target, input) {
  const read = readCall(input);
  if (read.refusal !== undefined) return markedWith(read.refusal, () => traceOf('reader'));
  const { tool, arguments: given } = read.call;
  const pinned = target.arguments ?? {};
  const args = { ...given, ...pinned };
  const blocked = blockedCall(target.block, tool, args);
  if (blocked !== null) return blocked;
  const differs = Object.keys(pinned).find((name) => Object.hasOwn(given, name) && given[name] !== pinned[name]);
  if (differs !== undefined) {
    return markedWith(
      refused(`the argument ${differs} is fixed to ${JSON.stringify(pinned[differs])} for this target; leave it out`, 'fixed argument differs'),
      () => traceOf('check'),
    );
  }
  if (target.allow.length === 0) return markedWith(refused('the allowlist for this target is empty, so every call is refused', 'allowlist is empty'), () => traceOf('none'));
  const rule = allowingRule(target.allow, tool, args);
  if (rule !== undefined) return markedWith({ allowed: true, rule: describeRule(rule) }, () => traceOf('allow', target.allow.indexOf(rule)));
  const named = target.allow.some((r) => ruleTool(r) === tool);
  return markedWith(refused(
    `no rule allows ${tool}${named ? ' with these arguments' : ''}. Allowed: ${describeRules(target.allow)}`,
    'not on allowlist',
  ), () => traceOf('none'));
}
