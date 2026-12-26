import test from 'node:test';
import assert from 'node:assert/strict';
import { MAX_MARKS, ROLES, segmentsOf } from '../src/web/page/marks.js';
import { SPAN_ROLES } from '../src/rules/spans.js';

// The pieces of a text that marks cover (src/web/page/marks.js).

const piece = (text, roles = [], g = null) => ({ text, roles, g });

test('the roles are those of src/rules/spans.js, in the same order', () => {
  assert.deepEqual([...ROLES], [...SPAN_ROLES]);
  assert.equal(MAX_MARKS, 32);
});

test('no marks, no text, or marks that are not a list: the text is one piece; no text, no piece', () => {
  assert.deepEqual(segmentsOf('cat /etc', []), [piece('cat /etc')]);
  assert.deepEqual(segmentsOf('cat /etc', null), [piece('cat /etc')]);
  assert.deepEqual(segmentsOf('cat /etc', undefined), [piece('cat /etc')]);
  assert.deepEqual(segmentsOf('cat /etc', 'match'), [piece('cat /etc')]);
  assert.deepEqual(segmentsOf('', [{ from: 0, to: 1, role: 'match' }]), []);
  assert.deepEqual(segmentsOf(null, [{ from: 0, to: 1, role: 'match' }]), []);
  assert.deepEqual(segmentsOf(5, []), []);
});

test('marks cut the text into pieces that together are the text', () => {
  const marks = [{ from: 0, to: 3, role: 'match' }, { from: 4, to: 8, role: 'wild' }];
  const pieces = segmentsOf('cat /etc/hosts', marks);
  assert.deepEqual(pieces, [piece('cat', ['match']), piece(' '), piece('/etc', ['wild']), piece('/hosts')]);
  assert.equal(pieces.map((one) => one.text).join(''), 'cat /etc/hosts');
  // A mark that covers all of it, and marks that touch, are one piece when their roles are the same.
  assert.deepEqual(segmentsOf('abcd', [{ from: 0, to: 4, role: 'refuse' }]), [piece('abcd', ['refuse'])]);
  assert.deepEqual(segmentsOf('abcd', [{ from: 0, to: 2, role: 'match' }, { from: 2, to: 4, role: 'match' }]), [piece('abcd', ['match'])]);
  assert.deepEqual(segmentsOf('abcd', [{ from: 0, to: 2, role: 'match' }, { from: 2, to: 4, role: 'wild' }]), [piece('ab', ['match']), piece('cd', ['wild'])]);
});

test('marks that overlap give a piece all their roles, in the order of the roles', () => {
  const marks = [{ from: 2, to: 8, role: 'refuse' }, { from: 0, to: 6, role: 'match' }];
  assert.deepEqual(segmentsOf('0123456789', marks), [piece('01', ['match']), piece('2345', ['match', 'refuse']), piece('67', ['refuse']), piece('89')]);
  assert.deepEqual(segmentsOf('abcdef', [{ from: 0, to: 6, role: 'block' }, { from: 1, to: 3, role: 'wild' }]), [piece('a', ['block']), piece('bc', ['wild', 'block']), piece('def', ['block'])]);
});

test('a group gives its number; of nested groups the narrowest, and of equal ones the last', () => {
  const groups = [{ from: 0, to: 10, role: 'group', g: 1 }, { from: 2, to: 5, role: 'group', g: 2 }];
  assert.deepEqual(segmentsOf('0123456789', groups), [piece('01', ['group'], 1), piece('234', ['group'], 2), piece('56789', ['group'], 1)]);
  assert.deepEqual(segmentsOf('abcd', [{ from: 0, to: 4, role: 'group', g: 3 }, { from: 0, to: 4, role: 'group', g: 4 }]), [piece('abcd', ['group'], 4)]);
  // The narrow one wins whichever comes first.
  assert.deepEqual(segmentsOf('0123456789', [{ from: 2, to: 5, role: 'group', g: 2 }, { from: 0, to: 10, role: 'group', g: 1 }]), [piece('01', ['group'], 1), piece('234', ['group'], 2), piece('56789', ['group'], 1)]);
  // A group with no number (or one that is no number) has none; a number does not leak to a piece that no group covers; another role has no number.
  assert.deepEqual(segmentsOf('abcd', [{ from: 0, to: 2, role: 'group' }, { from: 2, to: 4, role: 'group', g: 0 }]), [piece('abcd', ['group'])]);
  assert.deepEqual(segmentsOf('abcd', [{ from: 0, to: 2, role: 'match', g: 5 }, { from: 1, to: 4, role: 'group', g: 2.5 }]), [piece('a', ['match']), piece('b', ['match', 'group']), piece('cd', ['group'])]);
  assert.deepEqual(segmentsOf('abcd', [{ from: 0, to: 2, role: 'group', g: 2 }, { from: 2, to: 4, role: 'wild' }]), [piece('ab', ['group'], 2), piece('cd', ['wild'])]);
});

test('a mark that is not one is dropped: a place that is not a whole number, a role that is not known, nothing covered, outside the text', () => {
  const bad = [
    null, 'x', 5, {}, { from: 0, to: 2, role: 'other' }, { from: 0, to: 2 }, { from: '0', to: 2, role: 'match' }, { from: 0, to: 2.5, role: 'match' }, { from: NaN, to: 2, role: 'match' },
    { from: -1, to: 2, role: 'match' }, { from: 2, to: 2, role: 'match' }, { from: 3, to: 1, role: 'match' }, { from: 4, to: 9, role: 'match' }, { from: 9, to: 12, role: 'match' },
  ];
  assert.deepEqual(segmentsOf('abcd', bad), [piece('abcd')]);
  assert.deepEqual(segmentsOf('abcd', [...bad, { from: 1, to: 2, role: 'wild' }]), [piece('a'), piece('b', ['wild']), piece('cd')]);
});

test('a mark past the end ends at the end', () => {
  assert.deepEqual(segmentsOf('abcd', [{ from: 2, to: 99, role: 'match' }]), [piece('ab'), piece('cd', ['match'])]);
});

test('places are UTF-16 units; a place inside a pair moves after the pair, so that no piece holds half of a character', () => {
  const text = 'a\u{1F600}b';
  assert.equal(text.length, 4);
  assert.deepEqual(segmentsOf(text, [{ from: 1, to: 3, role: 'match' }]), [piece('a'), piece('\u{1F600}', ['match']), piece('b')]);
  assert.deepEqual(segmentsOf(text, [{ from: 0, to: 2, role: 'match' }]), [piece('a\u{1F600}', ['match']), piece('b')]);
  assert.deepEqual(segmentsOf(text, [{ from: 2, to: 4, role: 'wild' }]), [piece('a\u{1F600}'), piece('b', ['wild'])]);
  // A mark inside one pair only is empty after the move, and is dropped; a lone surrogate is not a pair.
  assert.deepEqual(segmentsOf(text, [{ from: 2, to: 3, role: 'match' }]), [piece(text)]);
  assert.deepEqual(segmentsOf('a\ud83db', [{ from: 1, to: 2, role: 'match' }]), [piece('a'), piece('\ud83d', ['match']), piece('b')]);
  assert.deepEqual(segmentsOf('a\ude00b', [{ from: 1, to: 2, role: 'match' }]), [piece('a'), piece('\ude00', ['match']), piece('b')]);
  for (const piecesOfText of [segmentsOf(text, [{ from: 1, to: 3, role: 'match' }])]) assert.equal(piecesOfText.map((one) => one.text).join(''), text);
});

test('at most MAX_MARKS marks are taken: the first ones', () => {
  const text = 'x'.repeat(100);
  const marks = Array.from({ length: 40 }, (_, i) => ({ from: i * 2, to: i * 2 + 1, role: 'match' }));
  const pieces = segmentsOf(text, marks);
  assert.equal(pieces.filter((one) => one.roles.length > 0).length, MAX_MARKS);
  assert.equal(pieces.map((one) => one.text).join(''), text);
  // (Marks that are dropped do not count towards the limit.)
  const noise = Array.from({ length: 40 }, () => ({ from: 500, to: 501, role: 'match' }));
  assert.equal(segmentsOf(text, [...noise, ...marks]).filter((one) => one.roles.length > 0).length, MAX_MARKS);
});
