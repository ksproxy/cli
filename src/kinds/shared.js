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

// The scheme words that a variable may start with, the token after them being the secret.
const SCHEME_AND_TOKEN = /^(?:Bearer|Basic|Token|ApiKey|Key) +(\S.*)$/i;
const LEAST_ECHOED = 8;
const PERCENT_PAIR = /%[0-9A-F]{2}/g;
const STRICT = { '!': '%21', "'": '%27', '(': '%28', ')': '%29', '*': '%2A' };

// The id and the key of an API key that is base64 of "id:key" (Elasticsearch), or null when the value is not one.
function decodedKey(value) {
  if (!/^[A-Za-z0-9+/_-]+={0,2}$/.test(value)) return null;
  const text = Buffer.from(value, 'base64').toString('utf8');
  const printable = /^[\x20-\x7e]+$/.test(text) && text.includes(':') && !text.startsWith(':') && !text.endsWith(':');
  return printable && Buffer.from(text).toString('base64').replace(/=+$/, '') === value.replace(/=+$/, '').replaceAll('-', '+').replaceAll('_', '/') ? text : null;
}

// The ways a server may print a text in a URL: percent-encoded with capital letters and with small letters, written in
// the strict way (also "!'()*"), and as form text (a space is "+"), each once, and none that is the text itself.
function urlForms(text) {
  const percent = encodeURIComponent(text);
  const strict = percent.replace(/[!'()*]/g, (sign) => STRICT[sign]);
  const form = new URLSearchParams({ a: text }).toString().slice(2);
  const forms = [percent, strict, form];
  return [...new Set([...forms, ...forms.map((form1) => form1.replace(PERCENT_PAIR, (pair) => pair.toLowerCase()))])].filter((form1) => form1 !== text);
}

// The forms of a secret value that a server may print, where they differ from the value, each of 8 characters or more
// (a shorter one is not hidden, as the value is not, and start says so): the token alone when the value is a scheme word
// and a token ("Token abc"), the value without the spaces and line ends at its ends, the decoded "id:key" of an Elasticsearch API key and its key, and each of these and the
// value percent-encoded (capital and small letters) and as form text. The core hides them with the value.
export function echoForms(value) {
  const key = decodedKey(value);
  const trimmed = value.replace(/^[ \t\r\n]+|[ \t\r\n]+$/g, '');
  const parts = [SCHEME_AND_TOKEN.exec(value)?.[1], key, key?.slice(key.indexOf(':') + 1)].filter((text) => typeof text === 'string');
  const long = (text) => [...text].length >= LEAST_ECHOED;
  const bases = [...new Set([value, trimmed, ...parts])].filter(long);
  const forms = [...parts, ...bases.flatMap(urlForms)];
  return [...new Set(forms)].filter((text) => text !== value && long(text));
}
