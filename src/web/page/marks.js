// The marks of an answer of the rule test as pieces of text: the text and its marks, { from, to, role, g? } in UTF-16 units
// of that text, give the pieces { text, roles, g } that the page draws, in order, with nothing left out or twice: put
// together, the texts of the pieces are the text. Pure: no node, and nothing of a mark but its place, role and group.
//
// A mark that is not one (a place that is not a whole number, a role that is not known, an empty place, a place that begins
// at or after the end of the text) is dropped; a mark that goes past the end ends at the end; a place that falls inside a
// pair of units of one character (an emoji) moves to after the pair, so that no piece holds half of a character. At most
// MAX_MARKS marks are taken, the first ones. Where marks overlap, a piece has all their roles, in the order of ROLES, and
// g is that of the narrowest group mark over it (the last of equals), or null. Pieces next to each other with the same
// roles and group are one.

// The roles of a mark, as src/rules/spans.js has them (a test holds the two lists the same: a page file imports no file but its own).
export const ROLES = Object.freeze(['match', 'wild', 'group', 'block', 'refuse']);
export const MAX_MARKS = 32;

const isHigh = (unit) => unit >= 0xd800 && unit <= 0xdbff;
const isLow = (unit) => unit >= 0xdc00 && unit <= 0xdfff;

// A place moved out of the middle of a pair.
const snapped = (text, at) => (at > 0 && at < text.length && isHigh(text.charCodeAt(at - 1)) && isLow(text.charCodeAt(at)) ? at + 1 : at);

// The marks that are good, each as { from, to, role, g }, from and to inside the text.
function goodMarks(text, marks) {
  if (!Array.isArray(marks)) return [];
  const found = [];
  for (const mark of marks) {
    if (found.length === MAX_MARKS) break;
    if (mark === null || typeof mark !== 'object' || !ROLES.includes(mark.role)) continue;
    if (!Number.isInteger(mark.from) || !Number.isInteger(mark.to) || mark.from < 0 || mark.from >= text.length) continue;
    const from = snapped(text, mark.from);
    const to = snapped(text, Math.min(mark.to, text.length));
    if (to > from) found.push({ from, to, role: mark.role, g: Number.isInteger(mark.g) && mark.g >= 1 ? mark.g : null });
  }
  return found;
}

export function segmentsOf(text, marks) {
  if (typeof text !== 'string' || text === '') return [];
  const found = goodMarks(text, marks);
  const cuts = [...new Set([0, text.length, ...found.flatMap((mark) => [mark.from, mark.to])])].sort((a, b) => a - b);
  const pieces = [];
  for (let i = 0; i + 1 < cuts.length; i += 1) {
    const [a, b] = [cuts[i], cuts[i + 1]];
    const over = found.filter((mark) => mark.from <= a && mark.to >= b);
    const roles = ROLES.filter((role) => over.some((mark) => mark.role === role));
    const groups = over.filter((mark) => mark.role === 'group' && mark.g !== null);
    const narrow = groups.reduce((best, mark) => (best === null || mark.to - mark.from <= best.to - best.from ? mark : best), null);
    const g = narrow === null ? null : narrow.g;
    const last = pieces[pieces.length - 1];
    if (last !== undefined && last.g === g && last.roles.join() === roles.join()) last.text += text.slice(a, b);
    else pieces.push({ text: text.slice(a, b), roles, g });
  }
  return pieces;
}
