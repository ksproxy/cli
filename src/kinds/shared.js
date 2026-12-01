export const REVIEWED = '- A command that is not on this list is reviewed before it runs and may be refused.';

// The most levels of objects and arrays that a call's arguments or a request body may hold, the object itself counted as
// the first level. The three checks that refused a deep value only when JSON.stringify failed now check tooDeep first:
// Node 24 fails from about 6000 levels, Node 26 does not fail at all, and the refusal must not depend on the version.
export const MAX_JSON_DEPTH = 64;

const isContainer = (item) => item !== null && typeof item === 'object';
const childrenOf = (container) => (Array.isArray(container) ? container : Object.values(container));

// Whether a value holds more than limit levels of objects and arrays, found without recursion; a cycle is too deep. The
// stack holds one list of children for each open level (at most limit of them) and the index reached in it: arrays are
// read by index, plain values are never kept, and an empty object or array is counted without being opened, so the cost
// stays near that of reading the value once, whatever its size.
export function tooDeep(value, limit) {
  if (!isContainer(value)) return false;
  if (limit < 1) return true;
  const lists = [childrenOf(value)];
  const reached = [0];
  while (lists.length > 0) {
    const top = lists.length - 1;
    if (reached[top] === lists[top].length) {
      lists.pop();
      reached.pop();
    } else {
      const child = lists[top][reached[top]];
      reached[top] += 1;
      if (isContainer(child)) {
        if (lists.length === limit) return true;
        const children = childrenOf(child);
        if (children.length > 0) {
          lists.push(children);
          reached.push(0);
        }
      }
    }
  }
  return false;
}

// Each value as JSON writes it inside a string (a quote, a backslash and the control characters escaped, as
// JSON.stringify does), where that is not one of the values as it is: a reply in JSON shows a secret in that form, and
// the core hides it with the values.
export function jsonForms(values) {
  return values.map((value) => JSON.stringify(value).slice(1, -1)).filter((form) => !values.includes(form));
}

// jsonForms for the body of a service whose JSON writer is not known, each form once: as JSON.stringify writes it; that
// with a slash written as a backslash and a slash (PHP); and that with the less-than, greater-than and ampersand signs
// written as \u003c, \u003e and \u0026 (Go, Rails). Other ways of writing JSON are not known here.
const HTML_SAFE = { '<': '\\u003c', '>': '\\u003e', '&': '\\u0026' };
export function jsonBodyForms(values) {
  const forms = values.flatMap((value) => {
    const plain = JSON.stringify(value).slice(1, -1);
    return [plain, plain.replaceAll('/', '\\/'), plain.replace(/[<>&]/g, (sign) => HTML_SAFE[sign])];
  });
  return [...new Set(forms)].filter((form) => !values.includes(form));
}
