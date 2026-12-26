import { InventoryError, checkKeys, isObject } from '../inventory/checks.js';
import { clip } from '../cli/text.js';
import command, { TOOL_TEXT, commandKind } from './command/index.js';
import { KINDS } from './index.js';

// The kinds that the owner defines in the inventory. KINDS stays the list of the kinds of ksproxy: each reader takes its
// list from what it reads, the inventory (kindsOf) or the session file (kindsOfSession).

export const OWN_NAME = /^[a-z][a-z0-9]{1,15}$/;
export const OWN_LABEL = /^[a-z][a-z0-9-]{0,3}$/;
// The words that the file and the code use for something else.
const RESERVED = ['secrets', 'reviewers', 'reviewer', 'portforward', 'portforwards', 'targets', 'kinds', 'constructor', 'fwd'];
// The kind column of the ports of the owner (PORT_KIND of src/log/audit.js), which the log uses.
const PORT_LABEL = 'fwd';
const DEFINITION_KEYS = ['program', 'args', 'ping', 'pingEvery', 'label', 'description'];
const TARGET_KEYS = ['name', 'args', 'env', 'description', 'allow', 'block', 'review'];

const ofKsproxy = (name) => KINDS.some((kind) => [kind.key, kind.flag, kind.label].includes(name));
const isKindLabel = (label) => label === PORT_LABEL || KINDS.some((kind) => kind.label === label);
const isOwnName = (name) => typeof name === 'string' && OWN_NAME.test(name) && !RESERVED.includes(name) && !ofKsproxy(name);
const isOwnLabel = (label) => typeof label === 'string' && OWN_LABEL.test(label) && !isKindLabel(label);
const defaultLabel = (name) => name.slice(0, 4);

// The kind object of a definition of "kinds", which it does not check: a command kind under the name of the owner,
// with the program, the fixed arguments and the ping of the definition.
export function ownKind({
  name, label, description, program, args, ping, pingEvery,
}) {
  const made = commandKind({
    key: name,
    label: label ?? defaultLabel(name),
    word: name,
    noun: `${name} target`,
    countNoun: `${name} target(s)`,
    sample: [],
    tool: `${name}_exec`,
    title: `${name} target`,
    description: description ?? TOOL_TEXT,
    bullet: (description ?? TOOL_TEXT).replace(/[\r\n\u2028\u2029]+/g, ' '),
  });
  // Own kinds run their programs in the folder of command, whose reapStale removes it.
  const { reapStale, ...kind } = made;
  return {
    ...kind,
    base: 'command',
    ...(description === undefined ? {} : { description }),
    validate(entry, where, ctx) {
      checkKeys(entry, TARGET_KEYS, where);
      // The arguments of the kind come first. A value that is no list goes on as it is, so that the check refuses it.
      const more = entry.args === undefined ? [] : entry.args;
      const all = Array.isArray(more) ? [...(args ?? []), ...more] : more;
      return made.validate({
        ...entry, program, args: all, ping, pingEvery,
      }, where, ctx);
    },
  };
}

// The kind of one entry of "kinds" of an inventory, checked: its name, its keys, its label, and its program, args and
// ping as the command kind checks those of a target. Throws InventoryError.
export function checkedKind(name, definition) {
  const quoted = `inventory: kinds: ${JSON.stringify(clip(name, 64))}`;
  if (RESERVED.includes(name)) throw new InventoryError(`${quoted} is a word that ksproxy uses itself; choose another name`);
  if (ofKsproxy(name)) throw new InventoryError(`${quoted} is a kind of ksproxy itself; choose another name`);
  if (!OWN_NAME.test(name)) throw new InventoryError(`${quoted}: name: must be 2 to 16 lower-case letters and digits, starting with a letter`);
  const where = `inventory: kinds: ${name}`;
  if (!isObject(definition)) throw new InventoryError(`${where}: must be an object`);
  checkKeys(definition, DEFINITION_KEYS, where);
  const { label, description, program, args, ping, pingEvery } = definition;
  if (label !== undefined && !(typeof label === 'string' && OWN_LABEL.test(label))) {
    throw new InventoryError(`${quoted}: label: must be 1 to 4 lower-case letters, digits and "-", starting with a letter`);
  }
  const shown = label ?? defaultLabel(name);
  if (isKindLabel(shown)) {
    throw new InventoryError(`${quoted}: label: "${shown}" is the label of a kind of ksproxy itself; write another "label"`);
  }
  if (description !== undefined && typeof description !== 'string') throw new InventoryError(`${where}: description: must be a string`);
  command.validate({
    name, program, args, ping, pingEvery, allow: [],
  }, where, { reviewers: {} });
  return ownKind({ ...definition, name });
}

// The own kinds of each inventory, outside the object, where its lists of targets are.
const OWN = new WeakMap();

export function keepKinds(inventory, own) {
  OWN.set(inventory, own);
}

// The kinds of an inventory that keepKinds got: those of ksproxy, then its own, the same objects at each call. Any other
// value, a copy included, gives those of ksproxy.
export function kindsOf(inventory) {
  return [...KINDS, ...(OWN.get(inventory) ?? [])];
}

// The kinds of pairs [name, written], written being what a file says about the kind: the first of each name whose name,
// label and description can be used.
function withOwn(pairs) {
  const own = new Map();
  for (const [name, written] of pairs) {
    if (!isOwnName(name) || own.has(name)) continue;
    const { label = defaultLabel(name), description } = written;
    if (isOwnLabel(label) && (description === undefined || typeof description === 'string')) {
      own.set(name, ownKind({ name, label, description }));
    }
  }
  return [...KINDS, ...own.values()];
}

// The kinds of a session file, from its kinds: [{ name, label, description }]. The file may have been changed: an entry
// that cannot be used is left out, and a name of ksproxy never gets another meaning. These objects are for names, texts
// and rules only: they hold no program.
export function kindsOfSession(session) {
  const written = Array.isArray(session?.kinds) ? session.kinds.filter(isObject) : [];
  return withOwn(written.map((one) => [one.name, one]));
}

// The kinds of a file that is not valid, for the web page: those of ksproxy, then the usable ones of raw.kinds.
export function rawKinds(raw) {
  const written = isObject(raw?.kinds) ? Object.entries(raw.kinds) : [];
  return withOwn(written.map(([name, one]) => [name, isObject(one) ? one : {}]));
}

// The value of kinds in the session file: the own kinds of kinds that selected, a list of { kind, name }, names; or
// undefined when there is none.
export function sessionKinds(kinds, selected) {
  const used = kinds.filter((kind) => kind.base !== undefined && selected.some((one) => one.kind === kind.key))
    .map((kind) => ({ name: kind.key, label: kind.label, ...(kind.description === undefined ? {} : { description: kind.description }) }));
  return used.length === 0 ? undefined : used;
}

// The name of the own kind that a tool name can belong to: NAME for NAME_exec, else null.
export function ownNameOfTool(tool) {
  const name = typeof tool === 'string' && tool.endsWith('_exec') ? tool.slice(0, -'_exec'.length) : null;
  return isOwnName(name) ? name : null;
}

// The kind whose fields and formats a kind has: command for an own kind.
export const baseOf = (kind) => kind.base ?? kind.key;
