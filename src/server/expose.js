// The list of ksproxy expose: the targets that it serves to the network. Each word of the command line is
// ENTRY[,ENTRY...], and an entry is PROJECT, PROJECT/KIND or PROJECT/KIND/NAME. A * stands for the last part only, and
// says what leaving that part out says. The list opens nothing and allows nothing: it only says which targets a caller of
// the listener can see.
import { NAME_RE } from '../inventory/checks.js';
import { KINDS } from '../kinds/index.js';
import { kindsOf, ownNameOfTool } from '../kinds/own.js';
import { PROJECT_DEFAULT, PROJECT_RE } from '../inventory/paths.js';
import { sayText } from '../texts/say.js';

const FORM = sayText('entryForm');

const noKind = (entry, word) => sayText('entryUnknownKind', { entry, word });

// The key of the kind that a word names, by its key or its flag; a word that could be the name of an own kind is kept
// as it is, since no file is read yet (unknownKind asks the project); else undefined.
function keyOfWord(word) {
  const kind = KINDS.find((k) => k.key === word || k.flag === word);
  if (kind !== undefined) return kind.key;
  return ownNameOfTool(`${word}_exec`) ?? undefined;
}

// The entry of one text, { text, project, kind, name }, or { error }. project is null for the default project, kind the
// key of a kind, or of what may be one, or null, name the name of a target or null.
function parseEntry(text) {
  const malformed = { error: `${text === '' ? '""' : text}: ${FORM}` };
  const parts = text.split('/');
  // The parts are counted as written, a * too.
  if (parts.length > 3) return malformed;
  if (parts.length > 1 && parts.at(-1) === '*') parts.pop();
  const [project, word, name] = parts;
  if (!PROJECT_RE.test(project)) return malformed;
  if (parts.some((part, at) => at > 0 && !NAME_RE.test(part))) return malformed;
  const kind = word === undefined ? undefined : keyOfWord(word);
  if (word !== undefined && kind === undefined) return { error: noKind(text, word) };
  return {
    text, project: project === PROJECT_DEFAULT ? null : project, kind: kind ?? null, name: name ?? null,
  };
}

// { entries } of the words of the command line, each entry once however often and however it is written, or { error } for
// the first one that cannot be read.
export function parseExpose(words) {
  const entries = new Map();
  for (const text of words.flatMap((word) => word.split(','))) {
    const entry = parseEntry(text);
    if (entry.error !== undefined) return entry;
    const key = JSON.stringify([entry.project, entry.kind, entry.name]);
    if (!entries.has(key)) entries.set(key, entry);
  }
  return entries.size === 0 ? { error: sayText('entryNothing', { form: FORM }) } : { entries: [...entries.values()] };
}

// Whether an entry of this project names the target name of the kind with the key kind.
const names = (entry, kind, name) => (entry.kind === null || entry.kind === kind) && (entry.name === null || entry.name === name);

// The targets of a loaded inventory, as { kind, name }, kind by its key.
const targetsOf = (inventory) => kindsOf(inventory).flatMap(({ key }) => (inventory[key] ?? []).map(({ name }) => ({ kind: key, name })));

// Whether the project of an entry has no kind of the word that the entry names; a project that is not there says nothing.
const lacksKind = ({ project, kind }, inventories) => kind !== null && inventories.has(project)
  && !kindsOf(inventories.get(project)).some(({ key }) => key === kind);

// The text for the first entry whose word is no kind of target of its project, else null.
export function unknownKind(entries, inventories) {
  const entry = entries.find((one) => lacksKind(one, inventories));
  return entry === undefined ? null : noKind(entry.text, entry.kind);
}

// The text for the first entry that matches no target, else null. inventories is a Map from a project, null for the
// default, to its loaded inventory: a project that is not in it does not exist.
export function exposeProblem(entries, inventories) {
  for (const entry of entries) {
    const {
      text, project, kind, name,
    } = entry;
    const shown = project ?? PROJECT_DEFAULT;
    const inventory = inventories.get(project);
    if (inventory === undefined) return sayText('entryNoProject', { entry: text, project: shown });
    if (lacksKind(entry, inventories)) return noKind(text, kind);
    if (targetsOf(inventory).some((target) => names(entry, target.kind, target.name))) continue;
    const what = [kind, 'target', name === null ? null : `"${name}"`].filter((part) => part !== null).join(' ');
    return sayText('entryNoTarget', { entry: text, project: shown, what });
  }
  return null;
}

// What of one project is exposed: null when nothing of it is named, else a function (kind, name) => boolean, kind by its
// key. entries null means everything, as --all-projects --all says.
export function exposedOf(entries, project) {
  if (entries === null) return () => true;
  const own = entries.filter((entry) => entry.project === project);
  return own.length === 0 ? null : (kind, name) => own.some((entry) => names(entry, kind, name));
}

// How much of an inventory only, a function of exposedOf, exposes: "2 of 6 targets: local/work, ssh/dev", or
// "all 3 targets".
export function countText(only, inventory) {
  const all = targetsOf(inventory);
  const exposed = all.filter(({ kind, name }) => only(kind, name)).map(({ kind, name }) => `${kind}/${name}`).sort();
  if (exposed.length === all.length) return sayText('exposeCountAll', { n: all.length });
  const count = sayText('exposeCountSome', { count: exposed.length, n: all.length });
  return exposed.length === 0 ? count : `${count}: ${exposed.join(', ')}`;
}
