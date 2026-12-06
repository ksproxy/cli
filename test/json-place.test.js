import test from 'node:test';
import assert from 'node:assert/strict';
import { jsonErrorPlace } from '../src/json-place.js';

const at = (line, column) => ({ line, column });

test('a mistake on the first line, and on the first column', () => {
  assert.deepEqual(jsonErrorPlace('{"a": x}'), at(1, 7));
  assert.deepEqual(jsonErrorPlace('x'), at(1, 1));
});

test('a mistake on a later line counts the line and the column of that line', () => {
  assert.deepEqual(jsonErrorPlace('{\n  "a": 1,\n  "b": x\n}'), at(3, 8));
  assert.deepEqual(jsonErrorPlace('{\n"a": 1\n}\n!'), at(4, 1));
  assert.deepEqual(jsonErrorPlace('\n\n\nx'), at(4, 1));
});

test('an unexpected word, a single quote and a comment', () => {
  assert.deepEqual(jsonErrorPlace('[1, undefined]'), at(1, 5));
  assert.deepEqual(jsonErrorPlace("{'a': 1}"), at(1, 2));
  assert.deepEqual(jsonErrorPlace('{"a": 1} // note'), at(1, 10));
  assert.deepEqual(jsonErrorPlace('{ /* c */ "a": 1 }'), at(1, 3));
});

test('a trailing comma, a missing comma and a missing colon', () => {
  assert.deepEqual(jsonErrorPlace('{"a": 1,}'), at(1, 9));
  assert.deepEqual(jsonErrorPlace('[1, 2,]'), at(1, 7));
  assert.deepEqual(jsonErrorPlace('[1 2]'), at(1, 4));
  assert.deepEqual(jsonErrorPlace('{"a": 1 "b": 2}'), at(1, 9));
  assert.deepEqual(jsonErrorPlace('{"a" 1}'), at(1, 6));
  assert.deepEqual(jsonErrorPlace('{"a"}'), at(1, 5));
  assert.deepEqual(jsonErrorPlace('{1: 2}'), at(1, 2));
});

test('a bad escape, a bad unicode escape and a raw line break inside a string', () => {
  assert.deepEqual(jsonErrorPlace('"a\\qb"'), at(1, 4));
  assert.deepEqual(jsonErrorPlace('"a\\u12G4"'), at(1, 7));
  assert.deepEqual(jsonErrorPlace('"a\\u12'), at(1, 7));
  assert.deepEqual(jsonErrorPlace('"a\\'), at(1, 4));
  assert.deepEqual(jsonErrorPlace('"ab\ncd"'), at(1, 4));
  assert.deepEqual(jsonErrorPlace('"ab\tcd"'), at(1, 4));
});

test('good escapes are accepted', () => {
  assert.equal(jsonErrorPlace('"\\" \\\\ \\/ \\b \\f \\n \\r \\t \\u00e9 \\uABCD"'), null);
});

test('a bad number', () => {
  assert.deepEqual(jsonErrorPlace('[01]'), at(1, 3));
  assert.deepEqual(jsonErrorPlace('1.'), at(1, 3));
  assert.deepEqual(jsonErrorPlace('1.x'), at(1, 3));
  assert.deepEqual(jsonErrorPlace('-'), at(1, 2));
  assert.deepEqual(jsonErrorPlace('-x'), at(1, 2));
  assert.deepEqual(jsonErrorPlace('1e'), at(1, 3));
  assert.deepEqual(jsonErrorPlace('1e+'), at(1, 4));
  assert.deepEqual(jsonErrorPlace('1ex'), at(1, 3));
  assert.deepEqual(jsonErrorPlace('+1'), at(1, 1));
  assert.deepEqual(jsonErrorPlace('.5'), at(1, 1));
});

test('good numbers are accepted', () => {
  assert.equal(jsonErrorPlace('[0, -0, 12, -3.5, 0.25, 1e5, 1E-5, 2.5e+10]'), null);
});

test('a broken word', () => {
  assert.deepEqual(jsonErrorPlace('tru'), at(1, 4));
  assert.deepEqual(jsonErrorPlace('[tru]'), at(1, 5));
  assert.deepEqual(jsonErrorPlace('nul1'), at(1, 4));
  assert.deepEqual(jsonErrorPlace('fals'), at(1, 5));
  assert.equal(jsonErrorPlace('[true, false, null]'), null);
});

test('an empty text and a text of white space only end just after the last character', () => {
  assert.deepEqual(jsonErrorPlace(''), at(1, 1));
  assert.deepEqual(jsonErrorPlace('  \n  '), at(2, 3));
});

test('a text that ends inside a string, an object and an array', () => {
  assert.deepEqual(jsonErrorPlace('"abc'), at(1, 5));
  assert.deepEqual(jsonErrorPlace('{"a": 1'), at(1, 8));
  assert.deepEqual(jsonErrorPlace('{"a": 1,'), at(1, 9));
  assert.deepEqual(jsonErrorPlace('{"a'), at(1, 4));
  assert.deepEqual(jsonErrorPlace('{'), at(1, 2));
  assert.deepEqual(jsonErrorPlace('[1, 2'), at(1, 6));
  assert.deepEqual(jsonErrorPlace('[\n'), at(2, 1));
  assert.deepEqual(jsonErrorPlace('{"a":'), at(1, 6));
});

test('extra text after a valid document gives the place of the first extra character', () => {
  assert.deepEqual(jsonErrorPlace('{} x'), at(1, 4));
  assert.deepEqual(jsonErrorPlace('{}\n{}'), at(2, 1));
  assert.deepEqual(jsonErrorPlace('1 2'), at(1, 3));
});

test('a byte order mark at the start is not white space', () => {
  assert.deepEqual(jsonErrorPlace('\uFEFF{}'), at(1, 1));
});

test('a line ends at a line feed, at a carriage return and line feed together, or at a carriage return alone', () => {
  assert.deepEqual(jsonErrorPlace('{\r\n  "a": x\r\n}'), at(2, 8));
  assert.deepEqual(jsonErrorPlace('{\r\n}\r\n!'), at(3, 1));
  assert.deepEqual(jsonErrorPlace('{\r'), at(2, 1));
  assert.deepEqual(jsonErrorPlace('{\r  "a": 1,\r  "b": x\r}'), at(3, 8));
  assert.deepEqual(jsonErrorPlace('{\r\r\n}x'), at(3, 2));
});

test('a tab counts as one column, and a character outside the basic plane counts as two', () => {
  assert.deepEqual(jsonErrorPlace('{\n\t\t"a": x}'), at(2, 8));
  assert.deepEqual(jsonErrorPlace('["\u{1F600}", x]'), at(1, 8));
});

test('empty containers and nested documents are valid', () => {
  assert.equal(jsonErrorPlace(' { "a" : [ ] , "b" : { } , "c" : [ { "d" : [ 1 , [ 2 ] ] } ] } \r\n\t'), null);
  assert.equal(jsonErrorPlace('{}'), null);
  assert.equal(jsonErrorPlace('[]'), null);
});

test('a text nested 200,000 deep does not throw', () => {
  const deep = 200000;
  assert.equal(jsonErrorPlace('['.repeat(deep) + ']'.repeat(deep)), null);
  assert.deepEqual(jsonErrorPlace('['.repeat(deep)), at(1, deep + 1));
  assert.deepEqual(jsonErrorPlace('{"a":'.repeat(deep) + 'x'), at(1, 5 * deep + 1));
});

test('the answer holds numbers only, never text of the file', () => {
  const place = jsonErrorPlace('{"TOKEN": s3cr3tVALUE}');
  assert.deepEqual(Object.keys(place), ['line', 'column']);
  assert.equal(typeof place.line, 'number');
  assert.equal(typeof place.column, 'number');
});

// Each text with the place written here. Where Node's own message gives "(line N column M)", the place is the same.
const BROKEN = [
  ['{"a": x}', 1, 7], ['{"a": 1,}', 1, 9], ['[1, 2,]', 1, 7], ['[1 2]', 1, 4], ['{"a": 1 "b": 2}', 1, 9],
  ['{"a" 1}', 1, 6], ['{"a"}', 1, 5], ['{1: 2}', 1, 2], ["{'a': 1}", 1, 2], ['{"a": 1} // note', 1, 10],
  ['{ /* c */ "a": 1 }', 1, 3], ['[1, undefined]', 1, 5], ['x', 1, 1], ['{\n  "a": 1,\n  "b": x\n}', 3, 8],
  ['{\r\n  "a": x\r\n}', 2, 8], ['{\n\t\t"a": x}', 2, 8], ['[01]', 1, 3], ['1.', 1, 3], ['-', 1, 2], ['1e', 1, 3],
  ['tru', 1, 4], ['[tru]', 1, 5], ['nul1', 1, 4], ['"a\\qb"', 1, 4], ['"a\\u12G4"', 1, 7], ['"ab\ncd"', 1, 4],
  ['"ab\tcd"', 1, 4], ['{} x', 1, 4], ['{}\n{}', 2, 1], ['1 2', 1, 3], ['\uFEFF{}', 1, 1], ['', 1, 1],
  ['  \n  ', 2, 3], ['"abc', 1, 5], ['{"a": 1', 1, 8], ['[1, 2', 1, 6], ['{', 1, 2], ['{"a":', 1, 6], ['+1', 1, 1],
  ['.5', 1, 1],
  ['{\r', 2, 1], ['{"a": 1,\r}', 2, 1], ['{"a" 1\r}', 1, 6], ['{\r\r"a": 1,\r}', 4, 1],
  ['{\r\n\r"a" 1}', 3, 5], ['{"a": 1}\r{}', 2, 1], ['{\r\r\n}x', 3, 2], ['{"a":\r\r\n 1,}', 3, 4],
  ['{"a": 1\r\n\r}\r\r\n x', 5, 2], ['{"TOKEN": s3cr3tVALUE}', 1, 11], ['[1,\n2,\n3,\n]', 4, 1], ['{"a": [1, {"b": tru}]}', 1, 20],
];

test('the place is the written place, and the place that Node gives where Node gives one', () => {
  let compared = 0;
  for (const [text, line, column] of BROKEN) {
    let message = null;
    try { JSON.parse(text); } catch (err) { message = err.message; }
    assert.notEqual(message, null, `${JSON.stringify(text)} is valid`);
    assert.deepEqual(jsonErrorPlace(text), at(line, column), `${JSON.stringify(text)}: ${message}`);
    const found = /\(line (\d+) column (\d+)\)/.exec(message);
    if (found !== null) {
      compared += 1;
      assert.deepEqual(at(Number(found[1]), Number(found[2])), at(line, column), `${JSON.stringify(text)}: ${message}`);
    }
  }
  assert.ok(compared >= 15, `only ${compared} compared with Node`);
});
