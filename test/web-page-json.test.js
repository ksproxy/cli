import test from 'node:test';
import assert from 'node:assert/strict';
import { jsonParts, jsonText } from '../src/web/page/json-view.js';
import { WORDS } from '../src/web/page/words.js';

// The text of the JSON view of a target: the tree of the line as pretty text, in parts that say which are keys, values and the
// text [hidden]; the parts are the text, and the copy button copies that text.

const TREES = [
  null,
  {},
  { name: 'web1' },
  {
    name: 'web1', host: '[hidden]', port: 5, ok: true, off: false, none: null, ratio: 1.5, allow: ['uptime', 'df -h'], block: [], ssh: [], list: ['[hidden]', 'x'], nested: { deeper: { a: '[hidden]', b: {} } }, 'odd "key"': 'a "quoted" \\ value\nnext',
  },
  { __proto__x: 1, '': '', 'é ü': '日本 😀' },
];

test('the parts are exactly the pretty text of the tree, 2 spaces, for every shape of a tree', () => {
  for (const tree of TREES) {
    assert.equal(jsonText(tree), JSON.stringify(tree, null, 2));
    assert.equal(jsonParts(tree).map(([text]) => text).join(''), JSON.stringify(tree, null, 2));
  }
  assert.equal(jsonText(JSON.parse('{"__proto__":{"a":1},"name":"n"}')), '{\n  "__proto__": {\n    "a": 1\n  },\n  "name": "n"\n}');
});

test('the parts say which text is a key, which a string value, and which is [hidden]; nothing else is marked', () => {
  const parts = jsonParts({ name: 'web1', host: '[hidden]', port: 5, allow: ['uptime', '[hidden]'], nested: { x: '[hidden]' } });
  assert.deepEqual(parts.filter(([, kind]) => kind !== null), [
    ['"name"', 'k'], ['"web1"', 's'], ['"host"', 'k'], ['"[hidden]"', 'hid'], ['"port"', 'k'], ['"allow"', 'k'], ['"uptime"', 's'], ['"[hidden]"', 'hid'], ['"nested"', 'k'], ['"x"', 'k'], ['"[hidden]"', 'hid'],
  ]);
  // The punctuation between two marked parts is one plain part, never several.
  assert.ok(parts.every(([, kind], i) => !(kind === null && parts[i + 1]?.[1] === null)));
  assert.equal(WORDS.hidden, '[hidden]');
  assert.deepEqual(jsonParts(null), [['null', null]]);
  assert.deepEqual(jsonParts({}), [['{}', null]]);
});
