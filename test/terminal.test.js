import test from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { readHidden, makeTerminal, QUESTIONS_STOPPED } from '../src/terminal.js';

const PROMPT = 'NAME for shop (hidden, Enter to skip): ';

function fakes({ tty = true } = {}) {
  const input = new EventEmitter();
  input.isTTY = tty;
  input.rawCalls = [];
  input.paused = false;
  input.setRawMode = (on) => { input.rawCalls.push(on); };
  input.resume = () => { input.paused = false; };
  input.pause = () => { input.paused = true; };
  const output = { text: '', write(s) { this.text += s; return true; } };
  const signals = new EventEmitter();
  signals.seen = [];
  signals.on('SIGINT', () => signals.seen.push('SIGINT'));
  return { input, output, signals };
}

// Start a read, wait until it listens, send the chunks, give the result.
async function typed(chunks, options = {}) {
  const f = fakes();
  const pending = readHidden({ prompt: PROMPT, ...f, ...options });
  for (const chunk of chunks) f.input.emit('data', chunk);
  const result = await pending;
  return { result, ...f };
}

function noListenersLeft(f) {
  for (const name of ['data', 'end', 'error']) assert.equal(f.input.listenerCount(name), 0, name);
  for (const name of ['SIGTERM', 'SIGHUP']) assert.equal(f.signals.listenerCount(name), 0, name);
}

test('readHidden never echoes and restores the terminal', async () => {
  const f = await typed(['s', '3', 'c', '\r']);
  assert.deepEqual(f.result, { value: 's3c' });
  assert.equal(f.output.text, `${PROMPT}\n`);
  assert.deepEqual(f.input.rawCalls, [true, false]);
  assert.equal(f.input.paused, true);
  assert.deepEqual(f.signals.seen, []);
  noListenersLeft(f);
});

test('readHidden takes a paste in one chunk', async () => {
  const f = await typed(['s3cret-pasted-at-once\r']);
  assert.deepEqual(f.result, { value: 's3cret-pasted-at-once' });
  assert.equal(f.output.text, `${PROMPT}\n`);
});

test('readHidden takes buffers and a character split between two chunks', async () => {
  const bytes = Buffer.from('é');
  const f = await typed([Buffer.from('a'), bytes.subarray(0, 1), bytes.subarray(1), Buffer.from('\r')]);
  assert.deepEqual(f.result, { value: 'aé' });
});

test('readHidden: Backspace removes one character', async () => {
  assert.deepEqual((await typed(['abX\u007f', 'c\n'])).result, { value: 'abc' });
  assert.deepEqual((await typed(['été\b\r'])).result, { value: 'ét' });
  assert.deepEqual((await typed(['\u007f\b\r'])).result, { value: '' });
  assert.deepEqual((await typed(['a😀\u007f\r'])).result, { value: 'a' });
});

test('readHidden drops escape sequences and other control characters', async () => {
  assert.deepEqual((await typed(['a\u001b[A\u001b[Db\r'])).result, { value: 'ab' });
  assert.deepEqual((await typed(['a\u001bOPb\r'])).result, { value: 'ab' });
  assert.deepEqual((await typed(['a\u001b[1;5', 'Cb\r'])).result, { value: 'ab' });
  assert.deepEqual((await typed(['a\u001bxb\r'])).result, { value: 'axb' });
  assert.deepEqual((await typed(['a\u001b[\u00e9bc\r'])).result, { value: 'ac' });
  assert.deepEqual((await typed(['a\u001b\r'])).result, { value: 'a' });
  assert.deepEqual((await typed(['a\u0001\t\u0000b\u0085\r'])).result, { value: 'ab' });
  assert.deepEqual((await typed(['a\u001b', '[', 'A', 'b\r'])).result, { value: 'ab' });
});

test('readHidden: a character cut just after Enter never starts the next read with a broken character', async () => {
  const smile = Buffer.from('😀');
  const e = Buffer.from('é');
  // The first read ends at Enter; the first bytes of a character after it are dropped with the rest of that chunk.
  for (const [cut, rest] of [[smile.subarray(0, 1), smile.subarray(1)], [smile.subarray(0, 3), smile.subarray(3)], [e.subarray(0, 1), e.subarray(1)]]) {
    assert.deepEqual((await typed([Buffer.concat([Buffer.from('one\r'), cut])])).result, { value: 'one' });
    // The next read gets the rest of that character first: it is dropped too, and what follows is read whole.
    assert.deepEqual((await typed([rest, Buffer.from('two\r')])).result, { value: 'two' });
    assert.deepEqual((await typed([Buffer.concat([rest, Buffer.from('twé\r')])])).result, { value: 'twé' });
    // Rest bytes that come one chunk at a time, before anything else.
    assert.deepEqual((await typed([...[...rest].map((b) => Buffer.from([b])), Buffer.from('é\r')])).result, { value: 'é' });
  }
  // A whole character at the start of a read is kept, as are text chunks.
  assert.deepEqual((await typed([Buffer.from('é\r')])).result, { value: 'é' });
  assert.deepEqual((await typed(['é', '\r'])).result, { value: 'é' });
});

test('readHidden drops the rest of a chunk after Enter', async () => {
  assert.deepEqual((await typed(['first\rsecond'])).result, { value: 'first' });
  assert.deepEqual((await typed(['\r'])).result, { value: '' });
});

test('readHidden: Ctrl-C cancels, tells the process once and restores the terminal', async () => {
  const f = await typed(['ab\u0003rest']);
  assert.deepEqual(f.result, { cancelled: true });
  assert.deepEqual(f.signals.seen, ['SIGINT']);
  assert.deepEqual(f.input.rawCalls, [true, false]);
  assert.equal(f.input.paused, true);
  assert.equal(f.output.text, `${PROMPT}\n`);
  noListenersLeft(f);
});

test('readHidden: the end of input, SIGTERM and SIGHUP cancel', async () => {
  for (const how of ['end', 'SIGTERM', 'SIGHUP']) {
    const f = fakes();
    const pending = readHidden({ prompt: PROMPT, ...f });
    f.input.emit('data', 'abc');
    if (how === 'end') f.input.emit('end');
    else f.signals.emit(how);
    assert.deepEqual(await pending, { cancelled: true }, how);
    assert.deepEqual(f.input.rawCalls, [true, false]);
    assert.deepEqual(f.signals.seen, []);
    assert.equal(f.output.text, `${PROMPT}\n`);
    noListenersLeft(f);
  }
});

test('readHidden: an input error is thrown and the terminal is restored', async () => {
  const f = fakes();
  const pending = readHidden({ prompt: PROMPT, ...f });
  f.input.emit('error', new Error('gone'));
  await assert.rejects(pending, /gone/);
  assert.deepEqual(f.input.rawCalls, [true, false]);
  noListenersLeft(f);
});

test('readHidden: a terminal that is already gone does not hide the result', async () => {
  const f = fakes();
  f.input.setRawMode = (on) => { if (!on) throw new Error('gone'); };
  f.input.pause = () => { throw new Error('gone'); };
  f.output.write = function write(s) { if (s === '\n') throw new Error('gone'); this.text += s; };
  const pending = readHidden({ prompt: PROMPT, ...f });
  f.input.emit('data', 'ok\r');
  assert.deepEqual(await pending, { value: 'ok' });
});

test('readHidden: more than maxBytes typed gives an empty value, marked too long', async () => {
  const f = await typed(['abcd', 'e\u007f', 'f\r'], { maxBytes: 4 });
  assert.deepEqual(f.result, { value: '', tooLong: true });
  assert.deepEqual((await typed(['abcd\r'], { maxBytes: 4 })).result, { value: 'abcd' });
  assert.deepEqual((await typed(['aaé\r'], { maxBytes: 4 })).result, { value: 'aaé' });
  assert.deepEqual((await typed(['aaaé\r'], { maxBytes: 4 })).result, { value: '', tooLong: true });
  assert.equal(f.output.text, `${PROMPT}\n`);
});

test('readHidden: no typed character is ever written to the output', async () => {
  const f = await typed(['p4ss\u007fw0rd-é\u001b[A\r']);
  assert.equal(f.output.text, `${PROMPT}\n`);
});

test('makeTerminal: canAsk needs a TTY with setRawMode', () => {
  const { input, output, signals } = fakes();
  assert.equal(makeTerminal({ input, output, signals }).canAsk, true);
  assert.equal(makeTerminal({ input: fakes({ tty: false }).input, output, signals }).canAsk, false);
  assert.equal(makeTerminal({ input: new EventEmitter(), output, signals }).canAsk, false);
  assert.equal(makeTerminal({ input: undefined, output, signals }).canAsk, false);
  const noRaw = fakes().input;
  delete noRaw.setRawMode;
  assert.equal(makeTerminal({ input: noRaw, output, signals }).canAsk, false);
});

test('makeTerminal: exclusive runs one after the other, also after an error', async () => {
  const terminal = makeTerminal(fakes());
  const log = [];
  let release;
  const first = terminal.exclusive(async () => {
    log.push('first start');
    await new Promise((resolve) => { release = resolve; });
    log.push('first end');
    throw new Error('first failed');
  });
  const second = terminal.exclusive(async () => { log.push('second start'); return 'two'; });
  const third = terminal.exclusive(() => { log.push('third start'); return 'three'; });
  await new Promise((resolve) => setImmediate(resolve));
  assert.deepEqual(log, ['first start']);
  release();
  await assert.rejects(first, /first failed/);
  assert.equal(await second, 'two');
  assert.equal(await third, 'three');
  assert.deepEqual(log, ['first start', 'first end', 'second start', 'third start']);
});

test('makeTerminal: ask is readHidden on the terminal streams, note writes a line', async () => {
  const f = fakes();
  const terminal = makeTerminal(f);
  const pending = terminal.exclusive(() => terminal.ask(PROMPT));
  await new Promise((resolve) => setImmediate(resolve));
  f.input.emit('data', 'v1\r');
  assert.deepEqual(await pending, { value: 'v1' });
  terminal.note('remembered NAME');
  assert.equal(f.output.text, `${PROMPT}\nremembered NAME\n`);
});

test('readHidden: the first ending wins', async () => {
  let f = await typed(['a\r', '\u0003']);
  assert.deepEqual(f.result, { value: 'a' });
  assert.deepEqual(f.signals.seen, []);
  f = await typed(['a\u0003', 'b\r']);
  assert.deepEqual(f.result, { cancelled: true });
  assert.deepEqual(f.signals.seen, ['SIGINT']);
  f = fakes();
  const pending = readHidden({ prompt: PROMPT, ...f });
  f.input.emit('data', 'a\r');
  f.signals.emit('SIGTERM');
  f.input.emit('end');
  assert.deepEqual(await pending, { value: 'a' });
});

test('readHidden: Enter and Ctrl-C work inside an escape sequence', async () => {
  assert.deepEqual((await typed(['a\u001b[', '\r'])).result, { value: 'a' });
  assert.deepEqual((await typed(['a\u001bO', '\r'])).result, { value: 'a' });
  for (const open of ['\u001b[', '\u001bO', '\u001b']) {
    const f = await typed([`a${open}`, '\u0003']);
    assert.deepEqual(f.result, { cancelled: true });
    assert.deepEqual(f.signals.seen, ['SIGINT']);
  }
  assert.deepEqual((await typed(['abcde\r'], { maxBytes: 2 })).result, { value: '', tooLong: true });
});

test('makeTerminal: stop ends a read in progress, and an ask after it writes nothing and gives cancelled', async () => {
  const f = fakes();
  const terminal = makeTerminal(f);
  const pending = terminal.exclusive(() => terminal.ask(PROMPT));
  await new Promise((resolve) => setImmediate(resolve));
  terminal.stop();
  assert.deepEqual(await pending, { cancelled: true });
  assert.deepEqual(f.input.rawCalls, [true, false]);
  assert.deepEqual(f.signals.seen, [], 'a stop is no Ctrl-C: no SIGINT is emitted');
  noListenersLeft(f);
  const before = f.output.text;
  assert.deepEqual(await terminal.exclusive(() => terminal.ask(PROMPT)), { cancelled: true });
  terminal.stop();
  assert.deepEqual(await terminal.ask(PROMPT), { cancelled: true });
  assert.equal(f.output.text, before, 'no prompt after the stop');
  assert.deepEqual(f.input.rawCalls, [true, false]);
});

test('readHidden: a stop signal that fires ends the read as cancelled, and a read without one is unchanged', async () => {
  const f = fakes();
  const stop = new AbortController();
  const pending = readHidden({ prompt: PROMPT, ...f, stop: stop.signal });
  stop.abort();
  assert.deepEqual(await pending, { cancelled: true });
  assert.deepEqual(f.input.rawCalls, [true, false]);
  assert.deepEqual(f.signals.seen, []);
  noListenersLeft(f);
  const done = new AbortController();
  const g = fakes();
  const typedOne = readHidden({ prompt: PROMPT, ...g, stop: done.signal });
  g.input.emit('data', 'v1\r');
  assert.deepEqual(await typedOne, { value: 'v1' });
  done.abort();
});

test('readHidden: a stop signal that already fired gives cancelled at once, with no prompt and no raw mode', async () => {
  const f = fakes();
  const stop = new AbortController();
  stop.abort();
  assert.deepEqual(await readHidden({ prompt: PROMPT, ...f, stop: stop.signal }), { cancelled: true });
  assert.equal(f.output.text, '');
  assert.deepEqual(f.input.rawCalls, []);
  noListenersLeft(f);
});

test('makeTerminal: stopped tells whether stop was called', () => {
  const terminal = makeTerminal(fakes());
  assert.equal(terminal.stopped, false);
  terminal.stop();
  assert.equal(terminal.stopped, true);
});

test('makeTerminal: ask with a stop signal ends as cancelled when it fires, as for the end of input, without SIGINT', async () => {
  const f = fakes();
  const terminal = makeTerminal(f);
  const stop = new AbortController();
  const pending = terminal.ask(PROMPT, { stop: stop.signal });
  await new Promise((resolve) => setImmediate(resolve));
  f.input.emit('data', 'half typ');
  stop.abort();
  assert.deepEqual(await pending, { cancelled: true });
  assert.deepEqual(f.input.rawCalls, [true, false]);
  assert.deepEqual(f.signals.seen, [], 'a stop is no Ctrl-C: no SIGINT is emitted');
  noListenersLeft(f);
  assert.equal(terminal.stopped, false, 'the stop of one question is not the stop of the terminal');
  // A stop that fired already: cancelled at once, no prompt, no raw mode.
  const before = f.output.text;
  assert.deepEqual(await terminal.ask(PROMPT, { stop: stop.signal }), { cancelled: true });
  assert.equal(f.output.text, before);
  assert.deepEqual(f.input.rawCalls, [true, false]);
  // The question goes on until it is answered when its stop does not fire.
  const open = new AbortController();
  const answered = terminal.ask(PROMPT, { stop: open.signal });
  await new Promise((resolve) => setImmediate(resolve));
  f.input.emit('data', 'v2\r');
  assert.deepEqual(await answered, { value: 'v2' });
  noListenersLeft(f);
});

test('makeTerminal: the stop of the terminal still ends a question that has its own stop', async () => {
  const f = fakes();
  const terminal = makeTerminal(f);
  const own = new AbortController();
  const pending = terminal.ask(PROMPT, { stop: own.signal });
  await new Promise((resolve) => setImmediate(resolve));
  terminal.stop();
  assert.deepEqual(await pending, { cancelled: true });
  assert.deepEqual(f.signals.seen, []);
  assert.deepEqual(await terminal.ask(PROMPT, { stop: own.signal }), { cancelled: true });
  assert.deepEqual(f.input.rawCalls, [true, false]);
  noListenersLeft(f);
});

// ctrlCCancels and lendInput, for a question that start asks at a reconnect.

const tick = () => new Promise((resolve) => setImmediate(resolve));
// Waits until check gives true, for at most ms: then it throws with what it waited for, so that a broken rule makes
// a test fail and never keeps the process alive.
async function waitFor(check, what, ms = 3000) {
  const deadline = Date.now() + ms;
  while (!check()) {
    if (Date.now() > deadline) throw new Error(`timed out waiting for ${what}`);
    await tick();
  }
}
// Waits until a read of the fake input listens for data: a question is open.
const listening = (f) => waitFor(() => f.input.listenerCount('data') > 0, 'a question that listens');

test('makeTerminal: without ctrlCCancels a Ctrl-C in ask stops the process as before', { timeout: 5000 }, async () => {
  const f = fakes();
  const terminal = makeTerminal(f);
  const pending = terminal.exclusive(() => terminal.ask(PROMPT));
  await listening(f);
  f.input.emit('data', 'ab\u0003');
  assert.deepEqual(await pending, { cancelled: true });
  assert.deepEqual(f.signals.seen, ['SIGINT']);
});

test('ctrlCCancels: a Ctrl-C inside fn cancels only the question, and the terminal leaves raw mode', { timeout: 5000 }, async () => {
  const f = fakes();
  const terminal = makeTerminal(f);
  const outcome = terminal.ctrlCCancels(async () => {
    const answer = await terminal.exclusive(() => terminal.ask(PROMPT));
    return { answer, more: 'fn went on' };
  });
  await listening(f);
  f.input.emit('data', 'half\u0003');
  assert.deepEqual(await outcome, { answer: { cancelled: true }, more: 'fn went on' });
  assert.deepEqual(f.signals.seen, [], 'no SIGINT');
  assert.deepEqual(f.input.rawCalls, [true, false]);
  noListenersLeft(f);
  // After fn ended, Ctrl-C stops the process as before.
  const after = terminal.ask(PROMPT);
  await listening(f);
  f.input.emit('data', '\u0003');
  assert.deepEqual(await after, { cancelled: true });
  assert.deepEqual(f.signals.seen, ['SIGINT']);
});

test('ctrlCCancels: an answer inside fn is given as usual', { timeout: 5000 }, async () => {
  const f = fakes();
  const terminal = makeTerminal(f);
  const outcome = terminal.ctrlCCancels(() => terminal.ask(PROMPT), { stop: new AbortController().signal });
  await listening(f);
  f.input.emit('data', 'v1\r');
  assert.deepEqual(await outcome, { value: 'v1' });
  assert.deepEqual(f.signals.seen, []);
});

test('ctrlCCancels: a question asked outside fn while fn runs keeps Ctrl-C as a stop', { timeout: 5000 }, async () => {
  const f = fakes();
  const terminal = makeTerminal(f);
  let release;
  const outcome = terminal.ctrlCCancels(() => new Promise((resolve) => { release = resolve; }));
  const outside = terminal.ask(PROMPT);
  await listening(f);
  f.input.emit('data', '\u0003');
  assert.deepEqual(await outside, { cancelled: true });
  assert.deepEqual(f.signals.seen, ['SIGINT']);
  release('done');
  assert.equal(await outcome, 'done');
});

test('ctrlCCancels: a question that fn left running stops the process at a Ctrl-C once fn ended', { timeout: 5000 }, async () => {
  const f = fakes();
  const terminal = makeTerminal(f);
  let left;
  await terminal.ctrlCCancels(() => {
    left = terminal.ask(PROMPT);
  });
  await listening(f);
  f.input.emit('data', '\u0003');
  assert.deepEqual(await left, { cancelled: true });
  assert.deepEqual(f.signals.seen, ['SIGINT']);
});

test('ctrlCCancels: stop ends a waiting question at once, and it reads nothing more', { timeout: 5000 }, async () => {
  const f = fakes();
  const terminal = makeTerminal(f);
  const stop = new AbortController();
  const seen = [];
  const outcome = terminal.ctrlCCancels(async () => {
    seen.push(await terminal.exclusive(() => terminal.ask(PROMPT)));
    // A question after the stop asks nothing.
    seen.push(await terminal.exclusive(() => terminal.ask(PROMPT)));
    return 'ended';
  }, { stop: stop.signal });
  await listening(f);
  f.input.emit('data', 'half typ');
  stop.abort();
  assert.equal(await outcome, 'ended');
  assert.deepEqual(seen, [{ cancelled: true }, { cancelled: true }]);
  noListenersLeft(f);
  f.input.emit('data', 'ed\r');
  assert.equal(f.output.text, `${PROMPT}\n`, 'one prompt only');
  assert.deepEqual(f.input.rawCalls, [true, false]);
  assert.deepEqual(f.signals.seen, []);
  assert.equal(terminal.stopped, false, 'the stop of a question is not the stop of the terminal');
});

test('ctrlCCancels: a stop that fired before asks nothing, and the stop of the terminal still ends a question', { timeout: 5000 }, async () => {
  const f = fakes();
  const terminal = makeTerminal(f);
  assert.deepEqual(await terminal.ctrlCCancels(() => terminal.ask(PROMPT), { stop: AbortSignal.abort() }), { cancelled: true });
  assert.equal(f.output.text, '');
  assert.deepEqual(f.input.rawCalls, []);
  const outcome = terminal.ctrlCCancels(() => terminal.ask(PROMPT, { stop: new AbortController().signal }));
  await listening(f);
  terminal.stop();
  assert.deepEqual(await outcome, { cancelled: true });
  assert.deepEqual(f.signals.seen, []);
});

test('ctrlCCancels: a throw of fn reaches the caller, and Ctrl-C stops the process again afterwards', { timeout: 5000 }, async () => {
  const f = fakes();
  const terminal = makeTerminal(f);
  await assert.rejects(terminal.ctrlCCancels(() => { throw new Error('fn failed'); }), /fn failed/);
  await assert.rejects(terminal.ctrlCCancels(async () => { throw new Error('fn rejected'); }), /fn rejected/);
  const after = terminal.ask(PROMPT);
  await listening(f);
  f.input.emit('data', '\u0003');
  assert.deepEqual(await after, { cancelled: true });
  assert.deepEqual(f.signals.seen, ['SIGINT']);
});

test('lendInput: ask calls stop before it takes the input and again after it gave it back', { timeout: 5000 }, async () => {
  const f = fakes();
  const order = [];
  const setRawMode = f.input.setRawMode;
  f.input.setRawMode = (on) => {
    order.push(`raw ${on}`);
    setRawMode(on);
  };
  const pause = f.input.pause;
  f.input.pause = () => {
    order.push('pause');
    pause();
  };
  const terminal = makeTerminal(f);
  terminal.lendInput({
    stop() { order.push('stop'); },
    again() {
      order.push('again');
      f.input.resume();
    },
  });
  const pending = terminal.ask(PROMPT);
  await listening(f);
  f.input.emit('data', 'new-token\r');
  assert.deepEqual(await pending, { value: 'new-token' });
  assert.deepEqual(order, ['stop', 'raw true', 'raw false', 'pause', 'again']);
  assert.equal(f.input.paused, false, 'the reader takes the input again');
  // An ask that ends with an error of the input gives it back too.
  order.length = 0;
  const failing = terminal.ask(PROMPT);
  await listening(f);
  f.input.emit('error', new Error('gone'));
  await assert.rejects(failing, /gone/);
  assert.deepEqual(order, ['stop', 'raw true', 'raw false', 'pause', 'again']);
});

test('lendInput: an ask that takes no input calls neither, and a second lender takes the place of the first', { timeout: 5000 }, async () => {
  const f = fakes();
  const terminal = makeTerminal(f);
  const calls = [];
  terminal.lendInput({ stop() { calls.push('first stop'); }, again() { calls.push('first again'); } });
  assert.deepEqual(await terminal.ask(PROMPT, { stop: AbortSignal.abort() }), { cancelled: true });
  assert.deepEqual(await terminal.ctrlCCancels(() => terminal.ask(PROMPT), { stop: AbortSignal.abort() }), { cancelled: true });
  assert.deepEqual(calls, []);
  terminal.lendInput({ stop() { calls.push('second stop'); }, again() { calls.push('second again'); } });
  const pending = terminal.ask(PROMPT);
  await listening(f);
  f.input.emit('data', 'v\r');
  await pending;
  assert.deepEqual(calls, ['second stop', 'second again']);
  terminal.stop();
  assert.deepEqual(await terminal.ask(PROMPT), { cancelled: true });
  assert.deepEqual(calls, ['second stop', 'second again'], 'after the stop of the terminal nothing is lent');
});

test('lendInput and ctrlCCancels: a Ctrl-C inside fn gives the input back and emits no SIGINT', { timeout: 5000 }, async () => {
  const f = fakes();
  const terminal = makeTerminal(f);
  const calls = [];
  terminal.lendInput({ stop() { calls.push('stop'); }, again() { calls.push('again'); } });
  const outcome = terminal.ctrlCCancels(() => terminal.ask(PROMPT));
  await listening(f);
  f.input.emit('data', '\u0003');
  assert.deepEqual(await outcome, { cancelled: true });
  assert.deepEqual(calls, ['stop', 'again']);
  assert.deepEqual(f.signals.seen, []);
});

// Point 3: the stop of a scope counts only while fn runs, as Ctrl-C does.

test('ctrlCCancels: a question asked after fn ended, by a timer made inside fn, sees neither the scope stop nor its Ctrl-C rule', { timeout: 5000 }, async () => {
  const f = fakes();
  const terminal = makeTerminal(f);
  const stop = new AbortController();
  let later;
  let asked;
  await terminal.ctrlCCancels(() => {
    later = new Promise((resolve) => { asked = resolve; });
    setTimeout(() => asked({ question: terminal.ask(PROMPT) }), 50);
  }, { stop: stop.signal });
  stop.abort();
  const { question } = await later;
  await listening(f);
  assert.equal(f.output.text, PROMPT, 'the question was asked, not cancelled at once');
  f.input.emit('data', '\u0003');
  assert.deepEqual(await question, { cancelled: true });
  assert.deepEqual(f.signals.seen, ['SIGINT']);
});

test('ctrlCCancels: a question left open when fn ended is not ended by the scope stop afterwards', { timeout: 5000 }, async () => {
  const f = fakes();
  const terminal = makeTerminal(f);
  const stop = new AbortController();
  let left;
  await terminal.ctrlCCancels(() => {
    left = terminal.ask(PROMPT);
  }, { stop: stop.signal });
  await listening(f);
  stop.abort();
  await tick();
  f.input.emit('data', 'v3\r');
  assert.deepEqual(await left, { value: 'v3' });
});

// Point 1: one block of hidden questions owns raw mode from its first question to its end.

// Fake streams that record, in order, what happens to the terminal: raw mode, resume, pause, each write, SIGINT;
// raw is the raw mode now.
function recorded() {
  const f = fakes();
  f.events = [];
  f.raw = false;
  const { setRawMode, resume, pause } = f.input;
  f.input.setRawMode = (on) => {
    f.events.push(`raw ${on}`);
    f.raw = on;
    setRawMode(on);
  };
  f.input.resume = () => { f.events.push('resume'); resume(); };
  f.input.pause = () => { f.events.push('pause'); pause(); };
  const write = f.output.write.bind(f.output);
  f.output.write = (text) => {
    f.events.push(text === '\n' ? 'new line' : `write ${text}`);
    return write(text);
  };
  f.signals.on('SIGINT', () => f.events.push('SIGINT'));
  f.prompts = () => f.events.filter((event) => event === `write ${PROMPT}`).length;
  f.lines = () => f.events.filter((event) => event === 'new line').length;
  return f;
}
const gate = () => {
  let open;
  const promise = new Promise((resolve) => { open = resolve; });
  return { promise, open };
};
// Listeners that a block must leave as it found them.
const listenerCounts = (f) => [
  ...['data', 'end', 'error'].map((name) => f.input.listenerCount(name)),
  ...['SIGINT', 'SIGTERM', 'SIGHUP'].map((name) => f.signals.listenerCount(name)),
  ...['SIGINT', 'SIGTERM', 'SIGHUP', 'exit'].map((name) => process.listenerCount(name)),
];
// The tries of a passphrase as the store asks them: a question, then the key is computed (the step's gate), then
// the key, or a note and the next try.
function tries(terminal, steps) {
  return terminal.exclusive(async () => {
    for (const step of steps) {
      const answer = await terminal.ask(PROMPT);
      if (answer.cancelled) return 'locked';
      await step.promise;
      if (answer.value === 'pw') return 'key';
      terminal.note('wrong passphrase');
    }
    return 'locked';
  }, { hidden: true });
}
const P = `write ${PROMPT}`;
const WRONG = 'write wrong passphrase\n';

test('a block: right at the first try keeps raw mode until the key is computed, and drops what was typed then', { timeout: 5000 }, async () => {
  const f = recorded();
  const before = listenerCounts(f);
  const terminal = makeTerminal(f);
  const steps = [gate()];
  const outcome = tries(terminal, steps);
  await waitFor(() => f.prompts() === 1, 'the question');
  f.input.emit('data', 'pw\r');
  await waitFor(() => f.lines() === 1, 'the answer');
  assert.equal(f.raw, true, 'typed while the key is computed: raw mode, so no echo');
  f.input.emit('data', 'typed-ahead\r');
  steps[0].open();
  assert.equal(await outcome, 'key');
  assert.deepEqual(f.events, ['raw true', 'resume', P, 'new line', 'raw false', 'pause']);
  assert.equal(f.output.text.includes('typed-ahead'), false);
  assert.deepEqual(listenerCounts(f), before);
  // What was typed after the last answer is no line of the next reader.
  const next = terminal.ask(PROMPT);
  await listening(f);
  f.input.emit('data', 'v\r');
  assert.deepEqual(await next, { value: 'v' });
});

test('a block: wrong then right, raw mode on once, and text typed between two tries is the next answer', { timeout: 5000 }, async () => {
  const f = recorded();
  const before = listenerCounts(f);
  const terminal = makeTerminal(f);
  const steps = [gate(), gate()];
  const outcome = tries(terminal, steps);
  await waitFor(() => f.prompts() === 1, 'the first question');
  f.input.emit('data', 'wrong\r');
  await waitFor(() => f.lines() === 1, 'the first answer');
  assert.equal(f.raw, true);
  f.input.emit('data', 'p');
  f.input.emit('data', 'w\r');
  steps[0].open();
  await waitFor(() => f.prompts() === 2 && f.lines() === 2, 'the second question, answered from what was typed');
  steps[1].open();
  assert.equal(await outcome, 'key');
  assert.deepEqual(f.events, ['raw true', 'resume', P, 'new line', WRONG, P, 'new line', 'raw false', 'pause']);
  assert.equal(f.output.text.includes('pw'), false);
  assert.deepEqual(listenerCounts(f), before);
});

test('a block: three wrong tries, raw mode on once', { timeout: 5000 }, async () => {
  const f = recorded();
  const terminal = makeTerminal(f);
  const steps = [gate(), gate(), gate()];
  const outcome = tries(terminal, steps);
  for (let i = 0; i < 3; i += 1) {
    await waitFor(() => f.prompts() === i + 1, 'a question');
    f.input.emit('data', 'wrong\r');
    await waitFor(() => f.lines() === i + 1, 'its answer');
    steps[i].open();
  }
  assert.equal(await outcome, 'locked');
  assert.deepEqual(f.events, ['raw true', 'resume', P, 'new line', WRONG, P, 'new line', WRONG, P, 'new line', WRONG, 'raw false', 'pause']);
  assert.deepEqual(f.signals.seen, []);
});

for (const inScope of [false, true]) {
  const where = inScope ? 'inside ctrlCCancels: the question is cancelled quietly' : 'outside: SIGINT once, as today';
  test(`a block: a Ctrl-C typed between two tries acts as one in the next question, ${where}`, { timeout: 5000 }, async () => {
    const f = recorded();
    const before = listenerCounts(f);
    const terminal = makeTerminal(f);
    const steps = [gate(), gate()];
    const run = () => tries(terminal, steps);
    const outcome = inScope ? terminal.ctrlCCancels(run) : run();
    await waitFor(() => f.prompts() === 1, 'the first question');
    f.input.emit('data', 'wrong\r');
    await waitFor(() => f.lines() === 1, 'the first answer');
    f.input.emit('data', '\u0003');
    assert.deepEqual(f.signals.seen, [], 'nothing until the next question reads it');
    steps[0].open();
    assert.equal(await outcome, 'locked');
    const sigint = inScope ? [] : ['SIGINT'];
    // SIGINT comes only once raw mode is off and the input is paused, so a handler that ends the process at once never
    // leaves the terminal raw.
    assert.deepEqual(f.events, ['raw true', 'resume', P, 'new line', WRONG, P, 'new line', 'raw false', 'pause', ...sigint]);
    assert.deepEqual(f.signals.seen, sigint);
    assert.deepEqual(listenerCounts(f), before);
  });

  test(`a block: a Ctrl-C typed after the last answer, ${inScope ? 'inside ctrlCCancels: the key stands, no SIGINT' : 'outside: SIGINT once at the end'}`, { timeout: 5000 }, async () => {
    const f = recorded();
    const terminal = makeTerminal(f);
    const steps = [gate()];
    const run = () => tries(terminal, steps);
    const outcome = inScope ? terminal.ctrlCCancels(run) : run();
    await waitFor(() => f.prompts() === 1, 'the question');
    f.input.emit('data', 'pw\r');
    await waitFor(() => f.lines() === 1, 'the answer');
    f.input.emit('data', Buffer.from('x\u0003y'));
    steps[0].open();
    assert.equal(await outcome, 'key');
    const sigint = inScope ? [] : ['SIGINT'];
    assert.deepEqual(f.events, ['raw true', 'resume', P, 'new line', 'raw false', 'pause', ...sigint]);
  });

  test(`a block: a Ctrl-C in a question, ${inScope ? 'inside ctrlCCancels' : 'outside'}, ends the block with raw mode off`, { timeout: 5000 }, async () => {
    const f = recorded();
    const terminal = makeTerminal(f);
    const run = () => tries(terminal, [gate()]);
    const outcome = inScope ? terminal.ctrlCCancels(run) : run();
    await waitFor(() => f.prompts() === 1, 'the question');
    f.input.emit('data', 'p\u0003');
    assert.equal(await outcome, 'locked');
    const sigint = inScope ? [] : ['SIGINT'];
    assert.deepEqual(f.events, ['raw true', 'resume', P, 'new line', 'raw false', 'pause', ...sigint]);
  });
}

test('a block: a Ctrl-C in a question outside ctrlCCancels gives SIGINT after raw mode is off, also when the block goes on', { timeout: 5000 }, async () => {
  const f = recorded();
  const terminal = makeTerminal(f);
  const later = gate();
  // fn does not end at the cancelled question: it works a little more, and SIGINT waits for the end of the block.
  const outcome = terminal.exclusive(async () => {
    const answer = await terminal.ask(PROMPT);
    await later.promise;
    return answer;
  }, { hidden: true });
  await waitFor(() => f.prompts() === 1, 'the question');
  f.input.emit('data', '\u0003');
  await waitFor(() => f.lines() === 1, 'the end of the question');
  await tick();
  assert.deepEqual(f.signals.seen, [], 'no SIGINT while the block still holds raw mode');
  later.open();
  assert.deepEqual(await outcome, { cancelled: true });
  assert.deepEqual(f.events, ['raw true', 'resume', P, 'new line', 'raw false', 'pause', 'SIGINT']);
});

test('a block: text dropped at its end never reaches a later question, which gets only what is typed for it', { timeout: 5000 }, async () => {
  const f = recorded();
  const terminal = makeTerminal(f);
  const steps = [gate()];
  const outcome = tries(terminal, steps);
  await waitFor(() => f.prompts() === 1, 'the question');
  f.input.emit('data', 'pw\r');
  await waitFor(() => f.lines() === 1, 'the answer');
  f.input.emit('data', 'left-over');
  steps[0].open();
  assert.equal(await outcome, 'key');
  const next = terminal.exclusive(() => terminal.ask(PROMPT));
  await listening(f);
  f.input.emit('data', '\r');
  assert.deepEqual(await next, { value: '' });
  assert.equal(f.output.text.includes('left-over'), false);
});

test('a block: a stop while the key is computed ends it at once, and nothing more is read or written', { timeout: 5000 }, async () => {
  for (const how of ['terminal', 'scope']) {
    const f = recorded();
    const before = listenerCounts(f);
    const terminal = makeTerminal(f);
    const stop = new AbortController();
    const steps = [gate(), gate()];
    const outcome = how === 'scope' ? terminal.ctrlCCancels(() => tries(terminal, steps), { stop: stop.signal }) : tries(terminal, steps);
    await waitFor(() => f.prompts() === 1, 'the question');
    f.input.emit('data', 'wrong\r');
    await waitFor(() => f.lines() === 1, 'the answer');
    if (how === 'scope') stop.abort();
    else terminal.stop();
    await assert.rejects(outcome, /the questions were stopped/);
    assert.deepEqual(f.events, ['raw true', 'resume', P, 'new line', 'raw false', 'pause'], how);
    assert.deepEqual(listenerCounts(f), before);
    // The key is computed in the background: its note and its next question write and read nothing.
    steps[0].open();
    await tick();
    await tick();
    f.input.emit('data', 'pw\r');
    steps[1].open();
    await tick();
    assert.deepEqual(f.events, ['raw true', 'resume', P, 'new line', 'raw false', 'pause'], how);
    assert.equal(terminal.stopped, how === 'terminal');
  }
});

test('a block: a stop in a question ends the question first, then raw mode goes off', { timeout: 5000 }, async () => {
  const f = recorded();
  const terminal = makeTerminal(f);
  const outcome = tries(terminal, [gate()]);
  await waitFor(() => f.prompts() === 1, 'the question');
  f.input.emit('data', 'half');
  terminal.stop();
  await assert.rejects(outcome, /the questions were stopped/);
  assert.deepEqual(f.events, ['raw true', 'resume', P, 'new line', 'raw false', 'pause']);
  assert.deepEqual(f.signals.seen, []);
});

test('a block: a stop that fired before takes no input, and a block that asks nothing takes none either', { timeout: 5000 }, async () => {
  const f = recorded();
  const terminal = makeTerminal(f);
  const calls = [];
  terminal.lendInput({ stop() { calls.push('stop'); }, again() { calls.push('again'); } });
  assert.equal(await terminal.exclusive(async () => 'nothing asked', { hidden: true }), 'nothing asked');
  assert.equal(await terminal.exclusive(() => 'at once', { hidden: true }), 'at once');
  terminal.stop();
  assert.equal(QUESTIONS_STOPPED, 'the questions were stopped');
  await assert.rejects(tries(terminal, [gate()]), { message: QUESTIONS_STOPPED });
  assert.deepEqual(f.events, []);
  assert.deepEqual(calls, []);
});

test('a block: the end of input between two tries cancels the next question quietly', { timeout: 5000 }, async () => {
  const f = recorded();
  const terminal = makeTerminal(f);
  const steps = [gate(), gate()];
  const outcome = tries(terminal, steps);
  await waitFor(() => f.prompts() === 1, 'the question');
  f.input.emit('data', 'wrong\r');
  await waitFor(() => f.lines() === 1, 'the answer');
  f.input.emit('end');
  steps[0].open();
  assert.equal(await outcome, 'locked');
  assert.deepEqual(f.events, ['raw true', 'resume', P, 'new line', WRONG, P, 'new line', 'raw false', 'pause']);
  assert.deepEqual(f.signals.seen, []);
});

test('a block: a throw while the key is computed, or a raw mode that cannot be set, ends with raw mode off', { timeout: 5000 }, async () => {
  const f = recorded();
  const before = listenerCounts(f);
  const terminal = makeTerminal(f);
  const failing = terminal.exclusive(async () => {
    await terminal.ask(PROMPT);
    throw new Error('derive failed');
  }, { hidden: true });
  await waitFor(() => f.prompts() === 1, 'the question');
  f.input.emit('data', 'pw\r');
  await assert.rejects(failing, /derive failed/);
  assert.deepEqual(f.events, ['raw true', 'resume', P, 'new line', 'raw false', 'pause']);
  assert.deepEqual(listenerCounts(f), before);

  const g = recorded();
  const setRawMode = g.input.setRawMode;
  g.input.setRawMode = (on) => {
    setRawMode(on);
    if (on) throw new Error('not a terminal any more');
  };
  const broken = makeTerminal(g);
  const calls = [];
  broken.lendInput({ stop() { calls.push('stop'); }, again() { calls.push('again'); } });
  await assert.rejects(broken.exclusive(() => broken.ask(PROMPT), { hidden: true }), /not a terminal any more/);
  assert.deepEqual(g.events, ['raw true', 'raw false', 'pause']);
  assert.deepEqual(calls, ['stop', 'again']);
});

test('a block: a lender whose stop throws: no input is taken and nothing is given back', { timeout: 5000 }, async () => {
  const f = recorded();
  const terminal = makeTerminal(f);
  const calls = [];
  terminal.lendInput({ stop() { throw new Error('reader broke'); }, again() { calls.push('again'); } });
  await assert.rejects(terminal.exclusive(() => terminal.ask(PROMPT), { hidden: true }), /reader broke/);
  assert.deepEqual(f.events, []);
  assert.deepEqual(calls, []);
});

test('a block: the lender is told once per block, before raw mode goes on and after it went off', { timeout: 5000 }, async () => {
  const f = recorded();
  const terminal = makeTerminal(f);
  terminal.lendInput({
    stop() { f.events.push('lender stop'); },
    again() { f.events.push('lender again'); },
  });
  const steps = [gate(), gate()];
  const outcome = tries(terminal, steps);
  await waitFor(() => f.prompts() === 1, 'the first question');
  f.input.emit('data', 'wrong\r');
  await waitFor(() => f.lines() === 1, 'the first answer');
  steps[0].open();
  await waitFor(() => f.prompts() === 2, 'the second question');
  f.input.emit('data', 'pw\r');
  steps[1].open();
  assert.equal(await outcome, 'key');
  assert.deepEqual(f.events, ['lender stop', 'raw true', 'resume', P, 'new line', WRONG, P, 'new line', 'raw false', 'pause', 'lender again']);
});

test('a single question keeps the events of before, and its lender is told around it', { timeout: 5000 }, async () => {
  const f = recorded();
  const terminal = makeTerminal(f);
  terminal.lendInput({
    stop() { f.events.push('lender stop'); },
    again() { f.events.push('lender again'); },
  });
  const pending = terminal.exclusive(() => terminal.ask(PROMPT));
  await listening(f);
  f.input.emit('data', 'v\r');
  assert.deepEqual(await pending, { value: 'v' });
  assert.deepEqual(f.events, ['lender stop', 'raw true', 'resume', P, 'raw false', 'pause', 'new line', 'lender again']);
});

test('a block: a terminal already gone at the end does not hide the answer, and the lender is told', { timeout: 5000 }, async () => {
  const f = recorded();
  const setRawMode = f.input.setRawMode;
  f.input.setRawMode = (on) => {
    setRawMode(on);
    if (!on) throw new Error('gone');
  };
  f.input.pause = () => { throw new Error('gone'); };
  const terminal = makeTerminal(f);
  const calls = [];
  terminal.lendInput({ stop() { calls.push('stop'); }, again() { calls.push('again'); } });
  const steps = [gate()];
  const outcome = tries(terminal, steps);
  await waitFor(() => f.prompts() === 1, 'the question');
  f.input.emit('data', 'pw\r');
  steps[0].open();
  assert.equal(await outcome, 'key');
  assert.deepEqual(f.events, ['raw true', 'resume', P, 'new line', 'raw false']);
  assert.deepEqual(calls, ['stop', 'again']);
});

// beforeBlock of ctrlCCancels: start tells ksproxy reconnect that it waits for the passphrase just before the store
// asks it, also when the store is made with a new passphrase.
test('ctrlCCancels: beforeBlock is called once before the first prompt of each block of fn, and never for a single question', { timeout: 5000 }, async () => {
  const f = fakes();
  const terminal = makeTerminal(f);
  const seen = [];
  const output = f.output;
  const write = output.write.bind(output);
  output.write = (text) => { seen.push(`write ${text}`); return write(text); };
  const beforeBlock = () => seen.push('before');
  const outcome = terminal.ctrlCCancels(async () => {
    const single = await terminal.exclusive(() => terminal.ask('single: '));
    const block = await terminal.exclusive(async () => [await terminal.ask('one: '), await terminal.ask('two: ')], { hidden: true });
    const again = await terminal.exclusive(() => terminal.ask('three: '), { hidden: true });
    return { single, block, again };
  }, { beforeBlock });
  for (const [prompt, answer] of [['single: ', 's\r'], ['one: ', 'a\r'], ['two: ', 'b\r'], ['three: ', 'c\r']]) {
    await waitFor(() => output.text.includes(prompt), prompt);
    f.input.emit('data', answer);
  }
  assert.deepEqual(await outcome, {
    single: { value: 's' }, block: [{ value: 'a' }, { value: 'b' }], again: { value: 'c' },
  });
  const order = seen.filter((item) => item === 'before' || /write (single|one|two|three): /.test(item));
  assert.deepEqual(order, ['write single: ', 'before', 'write one: ', 'write two: ', 'before', 'write three: ']);
  // Outside the scope, a block calls nothing.
  const outside = terminal.exclusive(() => terminal.ask('four: '), { hidden: true });
  await waitFor(() => output.text.includes('four: '), 'four');
  f.input.emit('data', 'd\r');
  assert.deepEqual(await outside, { value: 'd' });
  assert.equal(seen.filter((item) => item === 'before').length, 2);
  noListenersLeft(f);
});
