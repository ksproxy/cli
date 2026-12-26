import { test } from 'node:test';
import assert from 'node:assert/strict';
import { OPENING_MS, openingNotice } from '../src/start/opening-line.js';
import { makeTerminal } from '../src/cli/terminal.js';
import { waitFor } from './start-helpers.js';
import './guard.js';

// A queue like terminal.exclusive: fn runs once the one before it ended.
function queue() {
  let tail = Promise.resolve();
  return (fn) => {
    const run = tail.then(fn);
    tail = run.then(() => {}, () => {});
    return run;
  };
}

test('the late OPENING line: shown once the open takes longer than ms, never after its end', async () => {
  assert.equal(OPENING_MS, 2000);
  const shown = [];
  const late = openingNotice({ show: () => shown.push('late'), ms: 1, exclusive: queue() });
  late.start();
  await waitFor(() => shown.length === 1, 5000, 'the late line');
  late.end();
  late.start();
  await late.now();
  assert.deepEqual(shown, ['late'], 'once only');

  const quick = openingNotice({ show: () => shown.push('quick'), ms: 60000, exclusive: queue() });
  quick.start();
  quick.end();
  assert.deepEqual(shown, ['late'], 'an open that ended in time shows nothing, and its timer is cleared');
});

test('the line waits for a question of the terminal, and is dropped when the open ended meanwhile', async () => {
  const exclusive = queue();
  let answer;
  const question = exclusive(() => new Promise((resolve) => { answer = resolve; }));
  const shown = [];
  const notice = openingNotice({ show: () => shown.push('line'), ms: 1, exclusive });
  notice.start();
  await waitFor(() => answer !== undefined, 5000, 'the question');
  assert.deepEqual(shown, []);
  notice.end();
  answer();
  await question;
  await exclusive(() => {});
  assert.deepEqual(shown, [], 'the open ended during the question: no line after it');

  // The same with a real terminal: an open question holds the line until it ends.
  const asked = [];
  const output = { write: (text) => asked.push(text) };
  const input = Object.assign(new (await import('node:events')).EventEmitter(), {
    isTTY: true, setRawMode() {}, resume() {}, pause() {},
  });
  const terminal = makeTerminal({ input, output, signals: new (await import('node:events')).EventEmitter() });
  const open = terminal.exclusive(() => terminal.ask('name: '));
  let queued = 0;
  const late = openingNotice({
    show: () => asked.push('OPENING\n'),
    ms: 1,
    exclusive: (fn) => {
      queued += 1;
      return terminal.exclusive(fn);
    },
  });
  late.start();
  await waitFor(() => asked.includes('name: ') && queued === 1, 5000, 'the question, and the line waiting behind it');
  assert.deepEqual(asked, ['name: ']);
  input.emit('data', 'x\r');
  await open;
  await waitFor(() => asked.includes('OPENING\n'), 5000, 'the line after the question');
  assert.deepEqual(asked, ['name: ', '\n', 'OPENING\n']);
  assert.equal(queued, 2, 'the timer started again once the question ended');
  late.end();
});

test('a timer that fires while a question is open starts again once it ends: the time of a question does not count', async () => {
  let release;
  const question = new Promise((resolve) => { release = resolve; });
  const shown = [];
  let calls = 0;
  // The first call waits behind a question; the others find the terminal free.
  const exclusive = (fn) => {
    calls += 1;
    return calls === 1 ? question.then(fn) : Promise.resolve().then(fn);
  };
  const notice = openingNotice({ show: () => shown.push('line'), ms: 1, exclusive });
  notice.start();
  await waitFor(() => calls === 1, 5000, 'the timer');
  await new Promise((resolve) => { setImmediate(resolve); });
  release();
  await question;
  await null;
  assert.deepEqual(shown, [], 'nothing at the end of the question');
  await waitFor(() => shown.length === 1, 5000, 'the line, ms after the question');
  assert.equal(calls, 2);
  notice.end();

  // An open that ends after the question and before the new timer fires shows nothing.
  let again;
  const second = new Promise((resolve) => { again = resolve; });
  let tries = 0;
  const quiet = openingNotice({
    show: () => shown.push('quiet'),
    ms: 1,
    exclusive: (fn) => {
      tries += 1;
      return second.then(fn);
    },
  });
  quiet.start();
  await waitFor(() => tries === 1, 5000, 'the timer');
  await new Promise((resolve) => { setImmediate(resolve); });
  again();
  await second;
  await null;
  quiet.end();
  // A timer of the same ms made after it fires after it: once this one showed, the other one would have fired.
  const marker = openingNotice({ show: () => shown.push('marker'), ms: 1 });
  marker.start();
  await waitFor(() => shown.includes('marker'), 5000, 'the marker');
  assert.equal(tries, 1, 'the new timer was cleared');
  assert.deepEqual(shown, ['line', 'marker']);
});

test('the signal of the open: a stop ends the notice, so that no line comes after it', async () => {
  const shown = [];
  const controller = new AbortController();
  const stopped = openingNotice({ show: () => shown.push('stopped'), ms: 1, signal: controller.signal });
  stopped.start();
  controller.abort();
  // A timer of the same ms made after it fires after it: once this one showed, the other one would have fired.
  const free = new AbortController();
  const marker = openingNotice({ show: () => shown.push('marker'), ms: 1, signal: free.signal });
  marker.start();
  await waitFor(() => shown.includes('marker'), 5000, 'the marker');
  marker.end();
  free.abort();
  assert.deepEqual(shown, ['marker']);
  // A signal that fired before the notice was made: nothing, also at once.
  const late = openingNotice({ show: () => shown.push('late'), signal: controller.signal });
  await late.now();
  late.start();
  assert.deepEqual(shown, ['marker']);
});

test('now: the line at once, after a question that is open, and never twice', async () => {
  const exclusive = queue();
  const shown = [];
  const notice = openingNotice({ show: () => shown.push('now'), exclusive });
  await notice.now();
  await notice.now();
  notice.start();
  notice.end();
  assert.deepEqual(shown, ['now']);
  // A notice with the default queue shows at once too.
  const plain = openingNotice({ show: () => shown.push('plain') });
  await plain.now();
  assert.deepEqual(shown, ['now', 'plain']);
  // A queue that fails drops the line quietly.
  const failing = openingNotice({ show: () => shown.push('x'), exclusive: () => Promise.reject(new Error('gone')), ms: 1 });
  await failing.now();
  failing.start();
  failing.end();
  let tried = false;
  const late = openingNotice({
    show: () => shown.push('y'),
    exclusive: () => {
      tried = true;
      return Promise.reject(new Error('gone'));
    },
    ms: 1,
  });
  late.start();
  await waitFor(() => tried, 5000, 'the timer');
  late.end();
  assert.deepEqual(shown, ['now', 'plain']);
});
