// The list of ksproxy expose: the targets that it serves to the network. Each word of the command line is
// ENTRY[,ENTRY...], and an entry is PROJECT, PROJECT/KIND or PROJECT/KIND/NAME. A * stands for the last part only, and
// says what leaving that part out says. The list opens nothing and allows nothing: it only says which targets a caller of
// the listener can see.
import { NAME_RE } from './checks.js';
import { KINDS } from './kinds/index.js';
import { PROJECT_DEFAULT, PROJECT_RE } from './paths.js';

const FORM = 'write PROJECT, PROJECT/KIND or PROJECT/KIND/NAME';

// The entry of one text, { text, project, kind, name }, or { error }. project is null for the default project, kind the
// key of a kind or null, name the name of a target or null.
function parseEntry(text) {
  const malformed = { error: `${text === '' ? '""' : text}: ${FORM}` };
  const parts = text.split('/');
  // The parts are counted as written, a * too.
  if (parts.length > 3) return malformed;
  if (parts.length > 1 && parts.at(-1) === '*') parts.pop();
  const [project, word, name] = parts;
  if (!PROJECT_RE.test(project)) return malformed;
  if (parts.some((part, at) => at > 0 && !NAME_RE.test(part))) return malformed;
  const kind = word === undefined ? undefined : KINDS.find((k) => k.key === word || k.flag === word);
  if (word !== undefined && kind === undefined) return { error: `${text}: ${word} is no kind of target` };
  return {
    text, project: project === PROJECT_DEFAULT ? null : project, kind: kind?.key ?? null, name: name ?? null,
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
  return entries.size === 0 ? { error: `nothing is named: ${FORM}` } : { entries: [...entries.values()] };
}

// Whether an entry of this project names the target name of the kind with the key kind.
const names = (entry, kind, name) => (entry.kind === null || entry.kind === kind) && (entry.name === null || entry.name === name);

// The targets of a loaded inventory, as { kind, name }, kind by its key.
const targetsOf = (inventory) => KINDS.flatMap(({ key }) => (inventory[key] ?? []).map(({ name }) => ({ kind: key, name })));

// The text for the first entry that matches no target, else null. inventories is a Map from a project, null for the
// default, to its loaded inventory: a project that is not in it does not exist.
export function exposeProblem(entries, inventories) {
  for (const entry of entries) {
    const {
      text, project, kind, name,
    } = entry;
    const shown = project ?? PROJECT_DEFAULT;
    const inventory = inventories.get(project);
    if (inventory === undefined) return `${text}: there is no project ${shown}`;
    if (targetsOf(inventory).some((target) => names(entry, target.kind, target.name))) continue;
    const what = [kind, 'target', name].filter((part) => part !== null).join(' ');
    return `${text}: the project ${shown} has no ${what}`;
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
  const noun = all.length === 1 ? 'target' : 'targets';
  if (exposed.length === all.length) return `all ${all.length} ${noun}`;
  const count = `${exposed.length} of ${all.length} ${noun}`;
  return exposed.length === 0 ? count : `${count}: ${exposed.join(', ')}`;
}
