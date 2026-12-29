import { isObject } from './checks.js';
import { repeatedKey } from './json-place.js';
import { clip, sanitizeForTerminal } from '../cli/text.js';
import { sayText } from '../texts/say.js';

// What is read of an inventory file before it is checked: the items of its lists, and whether a key stands twice.

// The most characters of a key in a message.
const MAX_KEY = 64;

// The places of a file where the two forms have their kinds: the top level and "targets".
export const placesOfForms = (raw) => [raw, raw.targets];

// The places of the lists of a file: the top level, and every object directly in it. So the kinds are found under a
// misspelled "targets" too.
const places = (raw) => [raw, ...Object.values(raw)];

// The places of the lists of the port forwards: the "portforwards" of each place of places, the top level first, also
// one under "targets", which is not valid.
const forwardPlaces = (raw) => places(raw).filter(isObject).map((place) => place.portforwards);

// Every place where a file may hold a list: those of places, and each of forwardPlaces that is not one of them. So the
// entries of the port forwards of a kind count with its targets, wherever they stand.
const everyPlace = (raw) => [...new Set([...places(raw), ...forwardPlaces(raw)])];

// The items of the list that an object has under key, whatever they are, or none.
const itemsAt = (holder, key) => (isObject(holder) && Array.isArray(holder[key]) ? holder[key] : []);

// The items that an inventory file read as JSON, and not checked, has under key, the key of a kind or extraCaFiles:
// those of the list at each place that placesOf gives, the top level first. Every place is read when placesOf is not
// given, the lists of the port forwards included: the file may mix the two forms, misspell "targets" or put
// "portforwards" into it, which is not valid, and what it names must still be kept from the targets of other projects.
// The web page, which shows the targets of a file, gives placesOfForms, which holds no port forward. Every reader of a raw
// inventory takes its entries from here. It never throws, whatever the JSON holds, and gives a new list.
export function rawItems(raw, key, placesOf = everyPlace) {
  return isObject(raw) ? placesOf(raw).flatMap((place) => itemsAt(place, key)) : [];
}

// The items of the list of the port forwards of the kind key, wherever "portforwards" stands (rawItems with
// forwardPlaces): only the entries of the port forwards, for what only they have, such as localPort.
export const forwardItems = (raw, key) => rawItems(raw, key, forwardPlaces);

// What is wrong with the text of an inventory file, valid JSON, in which a key is written twice in one object, at any
// depth, or null. The text names the key and the place of the second, and no value. At the top level and directly in
// "targets", "portforwards" or "kinds" it asks to put both into one, anywhere else to keep one.
export function repeatedKeyProblem(text) {
  const found = repeatedKey(text, ['targets', 'portforwards', 'kinds']);
  if (found === null) return null;
  const where = found.deep === true || found.parent === null ? '' : sayText('invInParent', { parent: found.parent });
  const action = found.deep === true ? sayText('invKeepOne') : sayText('invPutBoth');
  return sayText('invWrittenTwice', {
    key: sanitizeForTerminal(clip(found.key, MAX_KEY)), where, line: found.line, column: found.column, action,
  });
}
