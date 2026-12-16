import { isObject } from './checks.js';
import { repeatedKey } from './json-place.js';
import { clip } from './text.js';

// What is read of an inventory file before it is checked: the items of its lists, and whether a key stands twice.

// The most characters of a key in a message.
const MAX_KEY = 64;

// The places of a file where the two forms have their kinds: the top level and "targets".
export const placesOfForms = (raw) => [raw, raw.targets];

// Every place where a file may hold a list: the top level, and every object directly in it. So the kinds are found under a
// misspelled "targets" too.
const everyPlace = (raw) => [raw, ...Object.values(raw)];

// The items of the list that an object has under key, whatever they are, or none.
const itemsAt = (holder, key) => (isObject(holder) && Array.isArray(holder[key]) ? holder[key] : []);

// The items that an inventory file read as JSON, and not checked, has under key, the key of a kind, portforward or
// extraCaFiles: those of the list at each place that placesOf gives, the top level first. Every place is read when
// placesOf is not given: the file may mix the two forms or misspell "targets", which is not valid, and what it names must
// still be kept from the targets of other projects. The screen, which shows the targets of a file, gives placesOfForms.
// Every reader of a raw inventory takes its entries from here. It never throws, whatever the JSON holds, and gives a new
// list.
export function rawItems(raw, key, placesOf = everyPlace) {
  return isObject(raw) ? placesOf(raw).flatMap((place) => itemsAt(place, key)) : [];
}

// What is wrong with the text of an inventory file, valid JSON, in which a key stands twice at the top level or directly in
// "targets", or null. JSON.parse keeps the last of two equal keys and says nothing, so the targets, settings and protected
// files of the first would be gone without a message. The text names the key and the place of the second, and no value.
export function repeatedKeyProblem(text) {
  const found = repeatedKey(text, ['targets']);
  if (found === null) return null;
  const where = found.parent === null ? '' : ` in "${found.parent}"`;
  return `"${clip(found.key, MAX_KEY)}" is written twice${where}, again at line ${found.line}, column ${found.column}: put both into one`;
}
