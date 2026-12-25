// The marks of src/rules/allowlist.js and src/rules/block.js, and the mapping of src/rules/spans.js from marks to places in a call as
// the log keeps it: unit tests with example targets.
import test from 'node:test';
import assert from 'node:assert/strict';
import {
  AllowError, blockMarks, decide, decideNamed, groupPlaces, marked, markedWith, plainWordsRefusal, readerTrace, refusalTrace, splitCommand,
  wordMarks, withAt,
} from '../src/rules/allowlist.js';
import { blockRefusal } from '../src/rules/block.js';
import { kindByKey } from '../src/kinds/index.js';
import {
  MAX_SPANS, argsPlaces, commandPlaces, requestPlaces, spansOf, statementPlaces,
} from '../src/rules/spans.js';

const ssh = kindByKey('ssh');
const kube = kindByKey('kubernetes');
const http = kindByKey('http');
const postgres = kindByKey('postgres');

test('marked: sets marking for its call alone, gives back what the work gives, and ends it also when the work throws', () => {
  const plain = decide(['uptime'], ['uptime']);
  assert.deepEqual(plain, { allowed: true, rule: 'uptime' });
  assert.deepEqual(marked(() => decide(['uptime'], ['uptime'])), {
    allowed: true, rule: 'uptime', trace: { by: 'allow', at: 0, marks: [{ from: 0, to: 6, role: 'match' }] },
  });
  assert.throws(() => marked(() => {
    throw new Error('boom');
  }), /boom/);
  assert.deepEqual(decide(['uptime'], ['uptime']), plain);
  // A marked call inside another keeps marking on for the rest of the outer one.
  assert.equal(marked(() => {
    marked(() => null);
    return decide(['x'], 'any').trace.by;
  }), 'any');
});

test('markedWith and withAt change nothing while marking is off; null stays null', () => {
  const decision = { allowed: false, reason: 'r', short: 's' };
  assert.equal(markedWith(decision, () => assert.fail('not called')), decision);
  assert.equal(withAt(decision, [0]), decision);
  assert.equal(marked(() => withAt(null, [0])), null);
  assert.deepEqual(marked(() => withAt(decision, [1])), { ...decision, at: [1] });
  assert.deepEqual(marked(() => withAt(decision, [1], 2)), { ...decision, at: [1], char: 2 });
});

test('readerTrace: the place of the refused character when the error has one', () => {
  assert.deepEqual(readerTrace(new AllowError('m', 's', 3)), { by: 'reader', at: null, marks: [{ c: 3, role: 'refuse' }] });
  assert.deepEqual(readerTrace(new AllowError('m', 's')), { by: 'reader', at: null, marks: [] });
  assert.equal('at' in new AllowError('m', 's'), false);
  assert.throws(() => splitCommand('ls a\u0001'), (err) => err.at === 4);
});

test('refuseMarks: a character outside the first plane is two units long; a refusal without indexes has no marks', () => {
  const words = ['cat', 'a\u{1F600}b'];
  const refusal = marked(() => plainWordsRefusal(words, []));
  assert.deepEqual(refusal.at, [1]);
  assert.equal(refusal.char, 1);
  assert.deepEqual(refusalTrace(words, refusal, null).marks, [{ from: 5, to: 7, role: 'refuse' }]);
  assert.deepEqual(refusalTrace(words, { reason: 'r', short: 's', at: [0, 1] }, 2).marks, [
    { from: 0, to: 3, role: 'refuse' }, { from: 4, to: 8, role: 'refuse' },
  ]);
  assert.deepEqual(refusalTrace(words, { reason: 'r', short: 's' }, null), { by: 'check', at: null, marks: [] });
  assert.deepEqual(marked(() => plainWordsRefusal(['-x'], [])).at, [0]);
});

test('decide and decideNamed: the trace of any, of a refusal of a check under "any", and of a matcher of a kind', () => {
  assert.deepEqual(marked(() => decide(['a'], 'any')).trace, { by: 'any', at: null, marks: [] });
  const refuse = () => ({ reason: 'no', short: 'no', at: [0] });
  assert.deepEqual(marked(() => decideNamed(['a'], 'any', refuse)).trace, { by: 'check', at: null, marks: [{ from: 0, to: 1, role: 'refuse' }] });
  assert.deepEqual(marked(() => decideNamed(['a'], 'any', () => null)).trace, { by: 'any', at: null, marks: [] });
  // A matcher of a kind: the rule and its index, no marks.
  assert.deepEqual(marked(() => decide(['b'], ['x', 'y'], (args, rule) => rule === 'y')).trace, { by: 'allow', at: 1, marks: [] });
  // A regex rule of decide names nothing: its words are wild, its groups marked.
  assert.deepEqual(marked(() => decide(['echo', 'hi'], ['regex(echo (h)i)'])).trace.marks, [
    { from: 0, to: 4, role: 'wild' }, { from: 5, to: 7, role: 'wild' }, {
      from: 5, to: 6, role: 'group', g: 1,
    },
  ]);
});

test('groupPlaces: null for a pattern that does not compile, does not match or runs out of its time', () => {
  assert.deepEqual(groupPlaces('a(b)?(c)', 'ac'), [null, [1, 2]]);
  assert.equal(groupPlaces('(', 'x'), null);
  assert.equal(groupPlaces('a', 'b'), null);
  assert.equal(groupPlaces('(a+)+b', 'a'.repeat(40)), null);
  // A group that took nothing has no mark.
  assert.deepEqual(marked(() => decide(['a'.repeat(30)], ['regex(a+|(a+)+b)'])).trace.marks, [{ from: 0, to: 30, role: 'wild' }]);
  // When the run finds no groups (here a pattern that does not match the words, as a run out of time gives), the words
  // keep their marks and there are no group marks.
  assert.deepEqual(blockMarks(['rm', 'x'], 'regex(zz)', 'regex((?s:zz))', null), [{ from: 0, to: 4, role: 'block' }]);
});

test('wordMarks and blockMarks: at most 64 marks; a block word rule marks what it names, a regex rule the whole call', () => {
  const words = Array.from({ length: 70 }, () => 'w');
  assert.equal(wordMarks(words, []).length, 64);
  assert.deepEqual(blockMarks(['rm', 'x'], 'rm *', null, [true, false]), [{ from: 0, to: 2, role: 'block' }, { from: 3, to: 4, role: 'wild' }]);
  assert.deepEqual(blockMarks(['rm', 'x'], 'regex(rm (x))', 'regex((?s:rm (x)))', null), [
    { from: 0, to: 4, role: 'block' }, {
      from: 3, to: 4, role: 'group', g: 1,
    },
  ]);
});

test('blockRefusal: the trace of each way a block rule counts as matching; a matcher of names that gives null marks nothing', () => {
  const traced = (args, block, ...more) => marked(() => blockRefusal(args, block, ...more)).trace;
  assert.deepEqual(traced(['rm', 'x'], ['ls', 'rm *']), { by: 'block', at: 1, marks: [{ from: 0, to: 2, role: 'block' }, { from: 3, to: 4, role: 'wild' }] });
  assert.deepEqual(traced(['rm', 'x'], ['rm *'], undefined, () => null), { by: 'block', at: 0, marks: [{ from: 0, to: 2, role: 'wild' }, { from: 3, to: 4, role: 'wild' }] });
  assert.deepEqual(traced(['a'.repeat(1001)], ['regex(b)']), { by: 'block', at: 0, marks: [] });
  assert.deepEqual(traced(['a'.repeat(30)], ['regex((a+)+b)']), { by: 'block', at: 0, marks: [] });
  assert.equal(marked(() => blockRefusal(['ls'], ['rm'])), null);
});

test('commandPlaces: the runs of characters other than space and tab, in the command as the log clips it', () => {
  assert.equal(commandPlaces(5), null);
  assert.deepEqual(commandPlaces(' ls\t -l '), {
    text: ' ls\t -l ', words: [{ at: 1, length: 2, kept: 2 }, { at: 5, length: 2, kept: 2 }], rawKept: 8,
  });
  const long = `cat ${'a'.repeat(2000)} end`;
  const places = commandPlaces(long);
  assert.equal(places.text.length, 2000);
  assert.equal(places.rawKept, 1999);
  assert.deepEqual(places.words.slice(1), [{ at: 4, length: 2000, kept: 1995 }, { at: 2005, length: 3, kept: 0 }]);
});

test('argsPlaces: the first 50 arguments, each clipped to 500, joined by single spaces; later arguments keep nothing', () => {
  assert.equal(argsPlaces('get pods'), null);
  assert.equal(argsPlaces(['get', 5]), null);
  const places = argsPlaces(['get', 'a'.repeat(600), 'x', ...Array(50).fill('p')]);
  assert.deepEqual(places.words.slice(0, 3), [{ at: 0, length: 3, kept: 3 }, { at: 4, length: 600, kept: 499 }, { at: 505, length: 1, kept: 1 }]);
  assert.equal(places.words[52].kept, 0);
  assert.equal(places.text.split(' ').length, 50);
});

test('requestPlaces: the method, each segment at its "/", and +body at the end, in the request as the log shows it', () => {
  assert.equal(requestPlaces(null, 'x'), null);
  assert.equal(requestPlaces({ method: 'GET', path: 5 }, 'x'), null);
  assert.equal(requestPlaces({ method: 'GET', path: '/' }, null), null);
  assert.deepEqual(requestPlaces({ method: 'GET', path: '/' }, 'GET /').words, [{ at: 0, length: 3, kept: 3 }]);
  const input = { method: 'post', path: '/api/items', query: { q: 'v' }, body: {} };
  const places = http.wordPlaces(input);
  assert.equal(places.text, 'post /api/items?q=v +body');
  assert.deepEqual(places.words.map(({ at, length }) => places.text.slice(at, at + length)), ['post', '/api', '/items', '+body']);
  const long = http.wordPlaces({ method: 'GET', path: `/a/${'s'.repeat(600)}` });
  assert.deepEqual(long.words[2], { at: 6, length: 601, kept: 509 });
});

test('statementPlaces: the words of the reader at their starts, the last ";" left out; a refused statement has no words', () => {
  assert.equal(statementPlaces(5, 'postgres'), null);
  const places = statementPlaces("SELECT 'A b' FROM t;", 'postgres');
  assert.deepEqual(places.words, [{ at: 0, length: 6, kept: 6 }, { at: 7, length: 5, kept: 5 }, { at: 13, length: 4, kept: 4 }, { at: 18, length: 1, kept: 1 }]);
  assert.deepEqual(statementPlaces('select $1', 'postgres'), { text: 'select $1', words: [], rawKept: 9 });
});

test('spansOf: marks in the logged text, merged across spaces and tabs, the same span once, sorted, at most 32', () => {
  const trace = { marks: [{ from: 3, to: 5, role: 'match' }, { from: 0, to: 2, role: 'match' }, { from: 0, to: 2, role: 'match' }] };
  assert.deepEqual(spansOf(ssh, 'ls\t -l', trace), [{ from: 0, to: 6, role: 'match' }]);
  // A mark on the separator maps to the end of the word before it; groups keep their number and are never merged.
  const groups = { marks: [{ from: 0, to: 5, role: 'group', g: 1 }, { from: 3, to: 4, role: 'group', g: 2 }, { from: 2, to: 3, role: 'wild' }] };
  assert.deepEqual(spansOf(ssh, 'ls  -l', groups), [{
    from: 0, to: 6, role: 'group', g: 1,
  }, { from: 2, to: 4, role: 'wild' }, {
    from: 4, to: 5, role: 'group', g: 2,
  }]);
  // A mark past the joined words is dropped.
  assert.deepEqual(spansOf(ssh, 'ls  -l', { marks: [{ from: 5, to: 6, role: 'wild' }] }), []);
  const many = { marks: Array.from({ length: 40 }, (_, i) => ({ from: 2 * i, to: 2 * i + 1, role: i % 2 === 0 ? 'match' : 'wild' })) };
  assert.equal(spansOf(ssh, Array(40).fill('a').join(' '), many).length, MAX_SPANS);
});

test('spansOf: a place the log does not keep is dropped, and a mark of a character needs the text the reader read', () => {
  const long = `cat ${'a'.repeat(2100)}`;
  assert.deepEqual(spansOf(ssh, long, { marks: [{ from: 4, to: 2004, role: 'wild' }] }), []);
  assert.deepEqual(spansOf(ssh, long, { marks: [{ from: 4, to: 1999, role: 'wild' }] }), [{ from: 4, to: 1999, role: 'wild' }]);
  assert.deepEqual(spansOf(ssh, 'ls a\u{1F600}', { marks: [{ c: 4, role: 'refuse' }] }), [{ from: 4, to: 6, role: 'refuse' }]);
  assert.deepEqual(spansOf(ssh, long, { marks: [{ c: 2050, role: 'refuse' }] }), []);
  // kubernetes has no character places, and a statement without words no word places.
  assert.deepEqual(spansOf(kube, ['get'], { marks: [{ c: 0, role: 'refuse' }] }), []);
  assert.deepEqual(spansOf(postgres, 'select $1', { marks: [{ c: 7, role: 'refuse' }, { from: 0, to: 6, role: 'match' }] }), [{ from: 7, to: 8, role: 'refuse' }]);
});

test('spansOf: none without marks, for a kind without wordPlaces, or when wordPlaces throws or gives null', () => {
  const marks = { marks: [{ from: 0, to: 1, role: 'match' }] };
  assert.deepEqual(spansOf(ssh, 'ls', undefined), []);
  assert.deepEqual(spansOf(ssh, 'ls', { marks: [] }), []);
  assert.deepEqual(spansOf(kindByKey('redis'), 'get x', marks), []);
  assert.deepEqual(spansOf({ wordPlaces: () => { throw new Error('x'); } }, 'ls', marks), []);
  assert.deepEqual(spansOf(ssh, 5, marks), []);
});
