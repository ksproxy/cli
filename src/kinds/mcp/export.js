import { hideSecrets } from '../engines/http.js';
import { shownText } from '../engines/mcp-client.js';
import { isObject } from '../../checks.js';
import {
  blockOf, blocksTool, ruleArguments, ruleTool,
} from './rules.js';
import { MAX_JSON_DEPTH, tooDeep } from '../shared.js';

// What an mcp target gives the agent's tool list, and the file mcp-tools.json that ksproxy mcp reads it from. Only a
// tool a rule names is exported, and only when its definition is safe for the agent's API: a name of letters, digits,
// _ and -, the whole TARGET__TOOL at most MAX_NAME characters, an input schema that is an object at the top and holds
// no oneOf, anyOf or allOf there, at most MAX_SCHEMA_BYTES and MAX_JSON_DEPTH levels, and no hidden character in a key or in
// a value the server checks. Never outputSchema or annotations. Descriptions and titles lose their hidden characters,
// and a description is clipped; pinned arguments leave the schema; every secret value of the target is hidden in every
// text and in every number of the schema (in default, enum, const and examples such a number becomes a text, elsewhere
// it is left out with its keyword), before it is cleaned or clipped. Anything else is not exported, with a warning.

export const MAX_EXPORTED = 200;
export const MAX_NAME = 50;
export const MAX_SCHEMA_BYTES = 64 * 1024;
export const MAX_DESCRIPTION = 1000;
export const SESSION_BUDGET = 1024 * 1024;
export const TOOLS_FILE = 'mcp-tools.json';
const EXPORT_NAME = /^[A-Za-z0-9_-]+$/;
const TOP_COMBINERS = ['oneOf', 'anyOf', 'allOf'];
const TEXT_KEYS = ['description', 'title'];
// The hidden characters, the one set both for cleaning and for refusing: control characters but the newline and the
// tab, format characters (direction marks, Unicode tags, zero-width marks), lone surrogates, the line and paragraph
// separators, and the variation selectors U+FE00 to U+FE0F and U+E0100 to U+E01EF.
const HIDDEN_CHARS = /(?![\n\t])[\p{Cc}\p{Cf}\p{Cs}\u2028\u2029\uFE00-\uFE0F\u{E0100}-\u{E01EF}]/gu;
const HIDDEN_REASON = 'its input schema holds a hidden character (a control, format or variation selector character) in a key or in a value other than a description or a title';
const DUPLICATE = Symbol('listed twice');

const cleaned = (text) => text.replace(/\t/g, ' ').replace(HIDDEN_CHARS, '');
const holdsHidden = (text) => text.search(HIDDEN_CHARS) !== -1;

// A text of the server as the agent may see it: every secret hidden, then tabs as spaces and the hidden characters
// removed, then every secret hidden again, as removing a character can join the pieces of one.
export function cleanText(text, hidden) {
  return hideSecrets(cleaned(hideSecrets(text, hidden, { lines: false })), hidden);
}

// Whether a schema holds a hidden character in a key, or in a text that is not the value of a description or a title,
// found without recursion. Such a character cannot be removed, as the server checks the value, so the tool stays out.
function schemaHidesText(schema) {
  const stack = [[schema, false]];
  while (stack.length > 0) {
    const [item, isText] = stack.pop();
    if (typeof item === 'string') {
      if (!isText && holdsHidden(item)) return true;
    } else if (item !== null && typeof item === 'object') {
      for (const [key, child] of Object.entries(item)) {
        if (holdsHidden(key)) return true;
        stack.push([child, TEXT_KEYS.includes(key)]);
      }
    }
  }
  return false;
}

// Where a value of a schema is: KEYWORDS, an object whose keys are keywords (the schema itself, a schema in it);
// NAMES, an object whose keys are names and whose values are schemas (properties and the like); VALUES, a value the
// schema gives as data (default, enum, const, examples), at any depth.
const KEYWORDS = 'keywords';
const NAMES = 'names';
const VALUES = 'values';
const VALUE_KEYS = ['default', 'enum', 'const', 'examples'];
const NAME_KEYS = ['properties', 'patternProperties', '$defs', 'definitions', 'dependentSchemas', 'dependencies'];
const LEFT_OUT = Symbol('left out');
// A secret written as a decimal number, which a server may write in a schema as that number.
const DECIMAL = /^[+-]?(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?$/;

// The fewest characters of the JSON text of a secret number, as SHORT_SECRET of start: a shorter one, such as 42 of
// the secret 00000042, would be hidden wherever it is and so tell the value of the secret.
const SHORT_NUMBER = 8;

// The numbers that the secrets written as decimal numbers are, as JSON.parse reads them: a long one is rounded, and
// its text then no longer holds the secret. Only a number whose JSON text has SHORT_NUMBER characters or more counts.
function secretNumbers(hidden) {
  return hidden.filter((text) => DECIMAL.test(text)).map(Number)
    .filter((value) => Number.isFinite(value) && JSON.stringify(value).length >= SHORT_NUMBER);
}

function placeOf(key, place) {
  if (place === VALUES || (place === KEYWORDS && VALUE_KEYS.includes(key))) return VALUES;
  return place === KEYWORDS && NAME_KEYS.includes(key) ? NAMES : KEYWORDS;
}

// A number as the agent may see it. One that equals a secret number, or whose text as JSON writes it holds a secret,
// is in VALUES that text with the secret hidden, a string, as a number cannot hold [hidden]; anywhere else, where the
// schema needs a number, it is LEFT_OUT, so that the schema stays valid. Any other number stays as it is.
function hiddenNumber(value, { hidden, numbers }, place) {
  const text = JSON.stringify(value);
  const shown = numbers.includes(value) ? hideSecrets(text, [text]) : hideSecrets(text, hidden);
  if (shown === text) return value;
  return place === VALUES ? shown : LEFT_OUT;
}

// A copy of a schema value with every key, text and number hidden, and description and title texts cleaned; an entry
// or an item that hiddenNumber leaves out is not in the copy. Object.fromEntries makes a key such as __proto__ an
// ordinary key. A boolean and null hold no secret. secrets: the hidden texts and their secretNumbers.
function copySchema(value, secrets, place = KEYWORDS) {
  if (Array.isArray(value)) return value.map((item) => copySchema(item, secrets, place)).filter((item) => item !== LEFT_OUT);
  if (isObject(value)) {
    return Object.fromEntries(Object.entries(value).map(([key, item]) => [
      hideSecrets(key, secrets.hidden),
      TEXT_KEYS.includes(key) && typeof item === 'string' ? cleanText(item, secrets.hidden) : copySchema(item, secrets, placeOf(key, place)),
    ]).filter(([, item]) => item !== LEFT_OUT));
  }
  if (typeof value === 'number') return hiddenNumber(value, secrets, place);
  return typeof value === 'string' ? hideSecrets(value, secrets.hidden) : value;
}

// The schema the agent sees: pinned arguments out of properties and required, then the copy of copySchema.
function agentSchema(schema, pinned) {
  const names = Object.keys(pinned);
  const out = { ...schema };
  if (isObject(schema.properties)) {
    out.properties = Object.fromEntries(Object.entries(schema.properties).filter(([name]) => !names.includes(name)));
  }
  if (Array.isArray(schema.required)) out.required = schema.required.filter((name) => !names.includes(name));
  return out;
}

// The definition of one listed tool for the agent, or { reason } why it is not exported.
function definitionOf(target, tool, hidden) {
  const full = `${target.name}__${tool.name}`;
  if (!EXPORT_NAME.test(tool.name)) return { reason: 'its name holds characters other than letters, digits, _ and -' };
  if (full.length > MAX_NAME) return { reason: `${full} is longer than ${MAX_NAME} characters` };
  const schema = tool.inputSchema;
  if (!isObject(schema) || schema.type !== 'object') return { reason: 'its input schema does not have type "object" at the top' };
  if (TOP_COMBINERS.some((key) => Object.hasOwn(schema, key))) return { reason: 'its input schema has oneOf, anyOf or allOf at the top' };
  if (tooDeep(schema, MAX_JSON_DEPTH)) return { reason: `its input schema is nested more than ${MAX_JSON_DEPTH} levels deep` };
  if (schemaHidesText(schema)) return { reason: HIDDEN_REASON };
  const inputSchema = copySchema(agentSchema(schema, target.arguments), { hidden, numbers: secretNumbers(hidden) });
  if (Buffer.byteLength(JSON.stringify(inputSchema)) > MAX_SCHEMA_BYTES) return { reason: `its input schema is larger than ${MAX_SCHEMA_BYTES / 1024} KiB` };
  const description = shownText(typeof tool.description === 'string' ? tool.description : '', { hidden, max: MAX_DESCRIPTION, clean: cleaned });
  return {
    definition: {
      name: full,
      description: `[from the MCP server "${target.name}"] ${description}`.trimEnd(),
      inputSchema,
    },
  };
}

// The listed tools by name: a tool listed twice is DUPLICATE; an entry that is not an object with a text name is left
// out. Each kept tool has properties, the names of the top-level properties of its schema, or null when it has none.
export function indexTools(tools) {
  const byName = new Map();
  for (const tool of tools) {
    if (!isObject(tool) || typeof tool.name !== 'string') continue;
    const schema = tool.inputSchema;
    const properties = isObject(schema) && isObject(schema.properties) ? new Set(Object.keys(schema.properties)) : null;
    byName.set(tool.name, byName.has(tool.name) ? DUPLICATE : { tool, properties });
  }
  return byName;
}

export const isDuplicate = (entry) => entry === DUPLICATE;

// The notes of the block rules: a tool the server does not list in any letter case, an argument the tool does not
// declare. byName: the index of indexTools.
function blockNotes(block, byName) {
  const names = [...byName.keys()].map((name) => name.toLowerCase());
  return block.flatMap((rule, i) => {
    const name = ruleTool(rule);
    if (!names.includes(name.toLowerCase())) return [`block[${i}]: the MCP server does not list the tool ${name}`];
    const listed = byName.get(name);
    if (listed === undefined || isDuplicate(listed) || listed.properties === null) return [];
    return Object.keys(ruleArguments(rule)).filter((a) => !listed.properties.has(a)).map((a) => `block[${i}]: the tool ${name} declares no argument ${a}`);
  });
}

// What a target exports, from its rules and the tools its server listed: { exported: [{ tool, definition }], notes }.
// The tools are taken in the order the rules first name them, at most MAX_EXPORTED; a tool that a block rule blocks
// whole (blocksTool) is left out, as start and check warn that its rules are dead. hidden: the secret texts.
export function exportTools(target, byName, hidden) {
  const notes = [];
  const exported = [];
  const seen = new Set();
  const block = blockOf(target);
  let over = 0;
  target.allow.forEach((rule, i) => {
    const name = ruleTool(rule);
    if (blocksTool(block, name)) return;
    const listed = byName.get(name);
    if (listed === undefined) {
      notes.push(`allow[${i}]: the MCP server does not list the tool ${name}`);
      return;
    }
    if (listed !== DUPLICATE && listed.properties !== null) {
      for (const argument of Object.keys(ruleArguments(rule)).filter((a) => !listed.properties.has(a))) {
        notes.push(`allow[${i}]: the tool ${name} declares no argument ${argument}`);
      }
    }
    if (seen.has(name)) return;
    seen.add(name);
    if (listed === DUPLICATE) {
      notes.push(`tool ${name} is not exported: the MCP server lists it more than once`);
      return;
    }
    const made = definitionOf(target, listed.tool, hidden);
    if (made.reason !== undefined) {
      notes.push(`tool ${name} is not exported: ${made.reason}`);
    } else if (exported.length === MAX_EXPORTED) {
      over += 1;
    } else {
      exported.push({ tool: name, definition: made.definition });
    }
  });
  if (over > 0) notes.push(`${over} more tools that the rules name are not exported: a target exports at most ${MAX_EXPORTED}`);
  return { exported, notes: [...notes, ...blockNotes(block, byName)] };
}

// The tools of the opened targets that the agent gets, in list order, within SESSION_BUDGET bytes of definitions:
// { given, cuts }, given the { entry, item } of each tool that fits, cuts the number of tools that each entry that
// lost tools lost, by entry, in list order. The first definition that does not fit ends the list. An entry for which
// keeps(entry) is true gives the items of its live.exported whose tool is in its live.toolNames, the tools it has, and
// is never cut; their bytes are counted first, and every other entry is cut from its full live.exported, in list
// order, to what they leave of the budget. Without keeps, no entry keeps its list. It changes nothing: the count of
// an UP row and the tools file both read it.
export function fitTools(entries, { keeps = () => false } = {}) {
  const listOf = (entry) => {
    if (!keeps(entry)) return entry.live.exported;
    const names = new Set(entry.live.toolNames);
    return entry.live.exported.filter((item) => names.has(item.tool));
  };
  const bytesOf = (item) => Buffer.byteLength(JSON.stringify(item.definition));
  const given = [];
  const cuts = new Map();
  let used = entries.filter(keeps).reduce((sum, entry) => listOf(entry).reduce((total, item) => total + bytesOf(item), sum), 0);
  let full = false;
  for (const entry of entries) {
    const list = listOf(entry);
    let kept = 0;
    for (const item of list) {
      if (!keeps(entry)) {
        used += bytesOf(item);
        if (full || used > SESSION_BUDGET) {
          full = true;
          break;
        }
      }
      given.push({ entry, item });
      kept += 1;
    }
    if (kept < list.length) cuts.set(entry, list.length - kept);
  }
  return { given, cuts };
}

// The text of mcp-tools.json for the opened targets, in list order: the session's pid and start time, then each tool
// of fitTools with its target, its server name, the target's time limit and its definition. Each target that lost
// tools is told through cut(entry, count), in list order. Gives null when no target is open.
export function toolsFileText(entries, { pid, processStartedAt }, cut, { keeps } = {}) {
  if (entries.length === 0) return null;
  const { given, cuts } = fitTools(entries, { keeps });
  for (const [entry, count] of cuts) cut(entry, count);
  const tools = given.map(({ entry, item }) => ({
    target: entry.target.name, tool: item.tool, timeoutSeconds: entry.target.timeoutSeconds, definition: item.definition,
  }));
  return `${JSON.stringify({
    version: 1, pid, processStartedAt, tools,
  })}\n`;
}
