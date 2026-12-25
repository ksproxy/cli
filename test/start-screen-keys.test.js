import test from 'node:test';
import assert from 'node:assert/strict';
import {
  readKeys, flushKeys, KEYS_START, ESC_WAIT_MS,
} from '../src/start/screen/keys.js';

// The keys of all chunks, read one after the other, and the state at the end.
function readAll(chunks, state = KEYS_START) {
  const keys = [];
  let now = state;
  for (const chunk of chunks) {
    const read = readKeys(chunk, now);
    keys.push(...read.keys);
    now = read.state;
  }
  return { keys, state: now };
}

const keysOf = (...chunks) => readAll(chunks).keys;

test('readKeys: the named keys', () => {
  assert.deepEqual(keysOf('\r\n\t\u007f\b\u0003 '), ['enter', 'enter', 'tab', 'backspace', 'backspace', 'ctrl-c', 'space']);
  assert.deepEqual(keysOf('\u001b[A\u001b[B\u001b[C\u001b[D'), ['up', 'down', 'right', 'left']);
  assert.deepEqual(keysOf('\u001bOA\u001bOB\u001bOC\u001bOD\u001bOH\u001bOF'), ['up', 'down', 'right', 'left', 'home', 'end']);
  assert.deepEqual(keysOf('\u001b[H\u001b[F'), ['home', 'end']);
  assert.deepEqual(
    keysOf('\u001b[1~\u001b[7~\u001b[4~\u001b[8~\u001b[3~\u001b[5~\u001b[6~'),
    ['home', 'home', 'end', 'end', 'delete', 'pageup', 'pagedown'],
  );
});

test('readKeys: a typed sign is a key of its own, also a wide one or one of two UTF-16 units', () => {
  assert.deepEqual(keysOf('jkq/?A'), ['j', 'k', 'q', '/', '?', 'A']);
  assert.deepEqual(keysOf('é中😀'), ['é', '中', '😀']);
});

test('readKeys: other control signs give nothing', () => {
  assert.deepEqual(keysOf('\u0000\u0001\u0004\u001a\u001f\u0080\u009b\u009f'), []);
});

test('readKeys: an arrow that comes in two or three pieces is one key', () => {
  assert.deepEqual(keysOf('\u001b', '[A'), ['up']);
  assert.deepEqual(keysOf('\u001b[', 'B'), ['down']);
  assert.deepEqual(keysOf('\u001b', '[', 'C'), ['right']);
  assert.deepEqual(keysOf('\u001b', 'O', 'D'), ['left']);
  assert.deepEqual(keysOf('\u001b[5', '~'), ['pageup']);
});

test('readKeys: the start of a sequence waits in the state, and nothing else', () => {
  assert.equal(readKeys('j').state.pending, '');
  assert.equal(readKeys('j\u001b').state.pending, '\u001b');
  assert.equal(readKeys('\u001b[1;').state.pending, '\u001b[1;');
  assert.equal(readKeys('\u001bO').state.pending, '\u001bO');
  assert.deepEqual(readKeys('j\u001b').keys, ['j']);
});

test('flushKeys: a lone esc after the wait is esc, the start of a sequence is dropped', () => {
  assert.equal(ESC_WAIT_MS, 50);
  const lone = flushKeys(readKeys('\u001b').state);
  assert.deepEqual(lone, { keys: ['esc'], state: { pending: '', paste: false, text: '' } });
  assert.deepEqual(flushKeys(readKeys('\u001b[').state).keys, []);
  assert.deepEqual(flushKeys(readKeys('\u001bO').state).keys, []);
  assert.deepEqual(flushKeys(readKeys('\u001b[12;').state).keys, []);
  assert.deepEqual(flushKeys(KEYS_START), { keys: [], state: { pending: '', paste: false, text: '' } });
});

test('readKeys: two escs in a row: the first is esc, the second waits', () => {
  const read = readKeys('\u001b\u001b');
  assert.deepEqual(read.keys, ['esc']);
  assert.equal(read.state.pending, '\u001b');
  assert.deepEqual(keysOf('\u001b\u001b[A'), ['esc', 'up']);
});

test('readKeys: esc before a control sign or a sign past ASCII is esc, and that sign is read anew', () => {
  assert.deepEqual(keysOf('\u001b\r'), ['esc', 'enter']);
  assert.deepEqual(keysOf('\u001b\u0003'), ['esc', 'ctrl-c']);
  assert.deepEqual(keysOf('\u001bé'), ['esc', 'é']);
});

test('readKeys: esc and a printable sign, as Alt and that sign, is dropped whole', () => {
  assert.deepEqual(keysOf('\u001bjk'), ['k']);
  assert.deepEqual(keysOf('\u001b', 'q'), []);
});

test('readKeys: unknown sequences are dropped whole', () => {
  assert.deepEqual(keysOf('\u001b[1;5Aj'), ['j']);
  assert.deepEqual(keysOf('\u001b[2~\u001b[15~\u001b[Zk'), ['k']);
  assert.deepEqual(keysOf('\u001b[?1;2c\u001b[I\u001b[O'), []);
  assert.deepEqual(keysOf('\u001bOPq'), ['q']);
  assert.deepEqual(keysOf('\u001b[ AB'), ['B']);
});

test('readKeys: a sequence broken by a sign outside it is dropped, and that sign is read anew', () => {
  assert.deepEqual(keysOf('\u001b[1\u0003'), ['ctrl-c']);
  assert.deepEqual(keysOf('\u001b[\r'), ['enter']);
  assert.deepEqual(keysOf('\u001bO\r'), ['enter']);
  assert.deepEqual(keysOf('\u001b[1', 'é'), ['é']);
});

test('readKeys: an unfinished sequence longer than the limit is dropped, and reading starts anew', () => {
  const long = `\u001b[${'1'.repeat(40)}`;
  const read = readKeys(long);
  assert.deepEqual(read.keys, []);
  assert.equal(read.state.pending, '');
  assert.deepEqual(keysOf(long, 'j'), ['j']);
  // Below the limit it waits, and a final sign drops it whole.
  assert.deepEqual(keysOf(`\u001b[${'1'.repeat(20)}`, `${'2'.repeat(9)}~j`), ['j']);
  // Piece by piece, it never grows past the limit.
  let state = KEYS_START;
  for (let i = 0; i < 100; i += 1) state = readKeys(i === 0 ? '\u001b[' : '1', state).state;
  assert.ok(state.pending.length <= 32, state.pending.length);
});

test('readKeys: a paste gives one key with its text, no control sign, also when its marks come in pieces', () => {
  assert.deepEqual(keysOf('a\u001b[200~q\rx\u0003\u001b[A\u001b[201~b'), ['a', { paste: 'qx' }, 'b']);
  assert.deepEqual(keysOf('\u001b[20', '0~qq', '\u001b', '[201', '~j'), [{ paste: 'qq' }, 'j']);
  const inside = readAll(['\u001b[200~abc']).state;
  assert.equal(inside.paste, true);
  assert.equal(inside.text, 'abc');
  // A second start mark inside a paste starts the text anew, and an end mark outside a paste is dropped.
  assert.deepEqual(keysOf('\u001b[200~\u001b[200~q\u001b[201~k\u001b[201~j'), [{ paste: 'q' }, 'k', 'j']);
  // An empty paste gives nothing. A lone esc inside a paste is no key, also after the wait.
  assert.deepEqual(keysOf('\u001b[200~\u001b[201~'), []);
  const read = readKeys('\u001b', inside);
  assert.deepEqual(read.keys, []);
  assert.deepEqual(flushKeys(read.state), { keys: [], state: { pending: '', paste: true, text: 'abc' } });
});

test('readKeys: a chunk of one Ctrl-C alone ends a paste without its end mark, and is ctrl-c', () => {
  const open = readKeys('\u001b[200~abc').state;
  assert.deepEqual(readKeys('\u0003', open), { keys: ['ctrl-c'], state: { pending: '', paste: false, text: '' } });
  const waiting = readKeys('\u001b[200~abc\u001b[2').state;
  assert.deepEqual(waiting, { pending: '\u001b[2', paste: true, text: 'abc' });
  assert.deepEqual(readKeys('\u0003', waiting), { keys: ['ctrl-c'], state: { pending: '', paste: false, text: '' } });
  assert.deepEqual(keysOf('\u001b[200~abc', '\u0003', 'q'), ['ctrl-c', 'q']);
  // A Ctrl-C among other bytes is pasted text, as the bytes of a paste come with its marks.
  assert.deepEqual(readKeys('a\u0003', open), { keys: [], state: { pending: '', paste: true, text: 'abca' } });
  assert.deepEqual(readKeys('\u0003\u0003', open).keys, []);
});

test('readKeys and flushKeys do not change the state given', () => {
  const state = { pending: '\u001b[', paste: false, text: '' };
  const copy = { ...state };
  readKeys('A', state);
  flushKeys(state);
  assert.deepEqual(state, copy);
  assert.deepEqual(KEYS_START, { pending: '', paste: false, text: '' });
  assert.ok(Object.isFrozen(KEYS_START));
});

test('readKeys without a state starts from KEYS_START', () => {
  assert.deepEqual(readKeys('\u001b[A'), { keys: ['up'], state: { pending: '', paste: false, text: '' } });
});

test('readKeys: a paste that never ends keeps only its first 70000 signs', () => {
  const read = readKeys(`\u001b[200~${'a'.repeat(80000)}`);
  assert.equal(read.state.text.length, 70000);
});
