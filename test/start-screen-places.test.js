import test from 'node:test';
import assert from 'node:assert/strict';
import { signPlaces } from '../src/start/screen/places.js';

test('signPlaces: box drawing and block elements take one place, other signs those of placesOf', () => {
  for (const sign of ['─', '│', '┌', '┘', '▌', '\u2500', '\u259f']) assert.equal(signPlaces(sign), 1, sign);
  for (const sign of ['a', '↑', '…']) assert.equal(signPlaces(sign), 1, sign);
  // Just outside the range, placesOf decides.
  for (const sign of ['\u24ff', '\u25a0']) assert.equal(signPlaces(sign), 2, sign);
  assert.equal(signPlaces('\u4e2d'), 2);
  assert.equal(signPlaces('\u0301'), 0);
});
