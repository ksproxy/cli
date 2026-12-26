import { placesOf } from '../../log/log-format.js';

// The places of one sign on the full screen: box drawing and block elements (U+2500 to U+259F) take one place, as on every
// terminal, though placesOf of src/log/log-format.js counts that range as wide (it is cut early there, which is safe for a
// line of the log). Every other sign takes the places of placesOf.
export function signPlaces(sign) {
  const code = sign.codePointAt(0);
  return code >= 0x2500 && code <= 0x259f ? 1 : placesOf(sign);
}
