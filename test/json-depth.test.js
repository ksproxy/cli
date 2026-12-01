import test from 'node:test';
import assert from 'node:assert/strict';
import { MAX_JSON_DEPTH, tooDeep } from '../src/kinds/shared.js';

// Arrays nested `levels` deep around one number: [[1]] is 2 levels.
const nestedArrays = (levels) => {
  let value = 1;
  for (let i = 0; i < levels; i += 1) value = [value];
  return value;
};

test('MAX_JSON_DEPTH is 64 levels', () => {
  assert.equal(MAX_JSON_DEPTH, 64);
});

test('tooDeep: a value that is no object or array is never too deep', () => {
  for (const value of [null, undefined, 1, 'a'.repeat(1000), true]) assert.equal(tooDeep(value, 0), false);
});

test('tooDeep: every object and array counts as one level, a string inside does not', () => {
  assert.equal(tooDeep({}, 1), false);
  assert.equal(tooDeep({}, 0), true);
  assert.equal(tooDeep([[1]], 2), false);
  assert.equal(tooDeep([[1]], 1), true);
  assert.equal(tooDeep({ a: [{ b: '[[[[' }] }, 3), false);
  assert.equal(tooDeep({ a: [{ b: '[[[[' }] }, 2), true);
});

test('tooDeep: an empty object or array is a level too', () => {
  assert.equal(tooDeep([[]], 1), true);
  assert.equal(tooDeep([[]], 2), false);
  assert.equal(tooDeep({ a: {}, b: [] }, 1), true);
  assert.equal(tooDeep({ a: {}, b: [[], {}] }, 3), false);
  assert.equal(tooDeep({ a: {}, b: [[], {}] }, 2), true);
});

test('tooDeep: a million plain values are read without keeping them', () => {
  assert.equal(tooDeep({ list: new Array(1000000).fill(0) }, 2), false);
});

test('tooDeep: the limit is the number of levels allowed', () => {
  assert.equal(tooDeep(nestedArrays(MAX_JSON_DEPTH), MAX_JSON_DEPTH), false);
  assert.equal(tooDeep(nestedArrays(MAX_JSON_DEPTH + 1), MAX_JSON_DEPTH), true);
});

test('tooDeep: the deepest branch decides, wherever it is', () => {
  const wide = { list: Array.from({ length: 10000 }, (_, i) => ({ i })) };
  assert.equal(tooDeep(wide, 3), false);
  wide.list[5000] = nestedArrays(3);
  assert.equal(tooDeep(wide, 5), false);
  assert.equal(tooDeep(wide, 4), true);
});

test('tooDeep: no recursion, so a value 300000 levels deep and a cycle are only too deep', () => {
  assert.equal(tooDeep(JSON.parse(`${'['.repeat(300000)}${']'.repeat(300000)}`), MAX_JSON_DEPTH), true);
  const cyclic = { a: 1 };
  cyclic.self = cyclic;
  assert.equal(tooDeep(cyclic, MAX_JSON_DEPTH), true);
});
