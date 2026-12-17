import { WORDS } from './words.js';

// The JSON view of a target (Settings of the Targets screen): the tree that the line of the target carries, as the pretty
// text of JSON.stringify (2 spaces), cut into parts of [text, kind]: kind k for a key, s for a string value, hid for the text
// [hidden] and null for the rest. The page draws the parts as text nodes and spans (textContent only), and the copy button
// copies jsonText, which is the parts joined: the text that is copied is the text that is shown. The server has hidden every
// value that is not shown (jsonOf of src/interactive/fields.js): nothing here knows a field.

const INDENT = '  ';

// The parts of a value at a level (0 is the top), in the text of JSON.stringify(value, null, 2).
function partsOf(value, level, out) {
  const plain = (text) => {
    if (out.length > 0 && out.at(-1)[1] === null) out.at(-1)[0] += text;
    else out.push([text, null]);
  };
  const pad = INDENT.repeat(level + 1);
  if (Array.isArray(value) && value.length > 0) {
    plain('[\n');
    value.forEach((one, i) => {
      plain(pad);
      partsOf(one, level + 1, out);
      plain(i < value.length - 1 ? ',\n' : '\n');
    });
    plain(`${INDENT.repeat(level)}]`);
  } else if (value !== null && typeof value === 'object' && !Array.isArray(value) && Object.keys(value).length > 0) {
    plain('{\n');
    const keys = Object.keys(value);
    keys.forEach((key, i) => {
      plain(pad);
      out.push([JSON.stringify(key), 'k']);
      plain(': ');
      partsOf(value[key], level + 1, out);
      plain(i < keys.length - 1 ? ',\n' : '\n');
    });
    plain(`${INDENT.repeat(level)}}`);
  } else if (typeof value === 'string') {
    out.push([JSON.stringify(value), value === WORDS.hidden ? 'hid' : 's']);
  } else {
    plain(JSON.stringify(value));
  }
  return out;
}

export const jsonParts = (tree) => partsOf(tree, 0, []);
export const jsonText = (tree) => jsonParts(tree).map(([text]) => text).join('');
