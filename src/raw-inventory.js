import { isObject } from './checks.js';

// The places of a file where the two forms have their kinds: the top level and "targets".
export const placesOfForms = (raw) => [raw, raw.targets];

// Every place where a file may hold a list: the top level, and every object directly in it. So the kinds are found under a
// misspelled "targets" too.
const everyPlace = (raw) => [raw, ...Object.values(raw)];

// The items of the list that an object has under key, whatever they are, or none.
const itemsAt = (holder, key) => (isObject(holder) && Array.isArray(holder[key]) ? holder[key] : []);

// The items that an inventory file read as JSON, and not checked, has under key, the key of a kind or extraCaFiles: those
// of the list at each place that placesOf gives, the top level first. Every place is read when placesOf is not given: the
// file may mix the two forms or misspell "targets", which is not valid, and what it names must still be kept from the
// targets of other projects. The screen, which shows the targets of a file, gives placesOfForms. Every reader of a raw
// inventory takes its entries from here. It never throws, whatever the JSON holds, and gives a new list.
export function rawItems(raw, key, placesOf = everyPlace) {
  return isObject(raw) ? placesOf(raw).flatMap((place) => itemsAt(place, key)) : [];
}
