import test from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { makeScreen, GO_BACK } from '../src/interactive/screen.js';
import { makeShared, terminalFor } from '../src/interactive/terminals.js';
import { QUESTIONS_STOPPED } from '../src/terminal.js';
import {
  makeGrid, fakeInput, fakeProcess, fakeClock, listeners, until, cameBack,
} from './screen-grid.js';

// An open screen on the model terminal, the shared part of its terminals, and what the screen told its caller.
function setup() {
  const output = makeGrid({ columns: 60, rows: 6 });
  const input = fakeInput();
  const proc = fakeProcess();
  const clock = fakeClock();
  const before = listeners(input, output, proc);
  const screen = makeScreen({
    input, output, process: proc, clock,
  });
  const ends = [];
  const signals = [];
  screen.open({ onEnd: (reason) => ends.push(reason), onSignal: (name) => signals.push(name) });
  screen.draw(['the screen']);
  const shared = makeShared({
    screen, input, output, process: proc,
  });
  return {
    output, input, proc, clock, before, screen, shared, ends, signals,
  };
}

// The stand-in process of one start: the SIGINTs it got.
function standIn() {
  const signals = new EventEmitter();
  signals.seen = [];
  signals.on('SIGINT', () => signals.seen.push('SIGINT'));
  return signals;
}

const count = (text, part) => text.split(part).length - 1;

// Types text once the question is shown for the nth time on the normal screen.
async function answer(t, prompt, text, nth = 1) {
  await until(() => count(t.output.normalText(), prompt) >= nth, `the question ${prompt}`);
  t.input.write(text);
}

// Enter, once the screen waits for it, and the full screen again.
async function goBack(t) {
  await until(
    () => t.screen.state === 'aside' && t.output.normalText().endsWith(GO_BACK) && !t.input.isPaused(),
    'the wait for Enter',
  );
  t.input.write('\r');
  await until(() => t.screen.state === 'full', 'the full screen');
  assert.equal(t.output.screenRows()[0], 'the screen');
}

// The screen closes, and the terminal came back with no listener and no timer left.
function finish(t) {
  t.shared.terminal.stop();
  t.screen.close();
  cameBack(t);
}

test('exclusive of a thin terminal steps aside when it takes the terminal: the address, then the question', async () => {
  const t = setup();
  const shop = terminalFor(t.shared, { signals: standIn() });
  assert.equal(shop.canAsk, true);
  assert.equal(t.screen.state, 'full');
  const got = shop.exclusive(async () => {
    assert.equal(t.screen.state, 'aside');
    shop.note('Open https://web1.example.com/login to log in');
    return shop.ask('Code for shop: ');
  });
  await answer(t, 'Code for shop:', 'xyz\r');
  assert.deepEqual(await got, { value: 'xyz' });
  assert.equal(
    t.output.normalText(),
    `Open https://web1.example.com/login to log in\nCode for shop:\n${GO_BACK}`,
  );
  await goBack(t);
  assert.doesNotMatch(t.output.text, /xyz/);
  finish(t);
});

test('exclusive for a mere line waits its turn, and the screen does not step aside for it; also after a stop', async () => {
  const t = setup();
  const shop = terminalFor(t.shared, { signals: standIn() });
  const billing = terminalFor(t.shared, { signals: standIn() });
  const seen = [];
  const line = (text) => () => {
    seen.push(`${text} ${t.screen.state}`);
    return text;
  };
  assert.equal(await shop.exclusive(line('first'), { line: true }), 'first');
  assert.deepEqual(seen, ['first full']);
  assert.equal(t.screen.state, 'full');
  assert.equal(t.output.normalText(), '');
  // A question of another start holds the terminal: the line comes after it.
  const asked = billing.exclusive(() => billing.ask('Code for billing: '));
  const late = shop.exclusive(line('second'), { line: true });
  await answer(t, 'Code for billing:', 'xyz\r');
  assert.deepEqual(seen, ['first full'], 'not in the middle of the question');
  assert.deepEqual(await asked, { value: 'xyz' });
  assert.equal(await late, 'second');
  await goBack(t);
  shop.stop();
  assert.equal(await shop.exclusive(line('third'), { line: true }), 'third');
  assert.equal(seen.at(-1), 'third full');
  assert.equal(t.screen.state, 'full');
  finish(t);
});

test('stop A, then B asks and gets its answer; A started again asks its password', async () => {
  const t = setup();
  const shopSignals = standIn();
  const billingSignals = standIn();
  const shop = terminalFor(t.shared, { signals: shopSignals });
  const billing = terminalFor(t.shared, { signals: billingSignals });
  const asked = shop.exclusive(() => shop.ask('Passphrase for shop: '));
  await answer(t, 'Passphrase for shop:', 'par');
  shop.stop();
  assert.deepEqual(await asked, { cancelled: true });
  assert.equal(shop.stopped, true);
  assert.equal(billing.stopped, false);
  // B asks during the wait for Enter that A left: its question takes the input first.
  await until(() => t.output.normalText().endsWith(GO_BACK), 'the wait for Enter');
  const fromBilling = billing.exclusive(() => billing.ask('Token for billing: '));
  await answer(t, 'Token for billing:', 'tok\r');
  assert.deepEqual(await fromBilling, { value: 'tok' });
  assert.equal(count(t.output.normalText(), GO_BACK), 2);
  await goBack(t);
  // A again: a new thin terminal, and a block of hidden questions.
  const again = terminalFor(t.shared, { signals: standIn() });
  const password = again.exclusive(() => again.ask('Passphrase for shop: '), { hidden: true });
  await answer(t, 'Passphrase for shop:', 's3cret\r', 2);
  assert.deepEqual(await password, { value: 's3cret' });
  assert.equal(again.stopped, false);
  await goBack(t);
  assert.doesNotMatch(t.output.text, /s3cret|par|tok/);
  assert.deepEqual(shopSignals.seen, []);
  assert.deepEqual(billingSignals.seen, []);
  finish(t);
});

test('a Ctrl-C at a question goes to the project that asked, never to the screen', async () => {
  const t = setup();
  const shopSignals = standIn();
  const billingSignals = standIn();
  const shop = terminalFor(t.shared, { signals: shopSignals });
  const billing = terminalFor(t.shared, { signals: billingSignals });
  const single = shop.exclusive(() => shop.ask('Code for shop: '));
  await answer(t, 'Code for shop:', '\u0003');
  assert.deepEqual(await single, { cancelled: true });
  assert.deepEqual(shopSignals.seen, ['SIGINT']);
  assert.deepEqual(billingSignals.seen, []);
  // In a block of hidden questions, the SIGINT comes at the end of the block.
  const block = billing.exclusive(() => billing.ask('Passphrase for billing: '), { hidden: true });
  await answer(t, 'Passphrase for billing:', '\u0003');
  assert.deepEqual(await block, { cancelled: true });
  assert.deepEqual(billingSignals.seen, ['SIGINT']);
  // Inside ctrlCCancels only the question ends.
  const quiet = shop.ctrlCCancels(() => shop.exclusive(() => shop.ask('Login for shop: ')));
  await answer(t, 'Login for shop:', '\u0003');
  assert.deepEqual(await quiet, { cancelled: true });
  assert.deepEqual(shopSignals.seen, ['SIGINT']);
  assert.deepEqual(t.signals, []);
  await goBack(t);
  finish(t);
});

test('a question of the real terminal itself sends its Ctrl-C to the process of the screen', async () => {
  const t = setup();
  const real = t.shared.terminal;
  const asked = real.exclusive(() => t.shared.aside(() => real.ask('Question: ')));
  await answer(t, 'Question:', '\u0003');
  assert.deepEqual(await asked, { cancelled: true });
  assert.deepEqual(t.signals, ['SIGINT']);
  await goBack(t);
  finish(t);
});

test('an open question ends at the stop of the real terminal, and stopped of each thin terminal tells it', async () => {
  const t = setup();
  const shop = terminalFor(t.shared, { signals: standIn() });
  const billing = terminalFor(t.shared, { signals: standIn() });
  const asked = shop.exclusive(() => shop.ask('Code for shop: '));
  await answer(t, 'Code for shop:', 'x');
  t.shared.terminal.stop();
  assert.deepEqual(await asked, { cancelled: true });
  assert.equal(shop.stopped, true);
  assert.equal(billing.stopped, true);
  await goBack(t);
  // After the stop nothing steps aside: no question, no note, a block is refused, other work runs.
  assert.deepEqual(await billing.ask('Token: '), { cancelled: true });
  billing.note('nothing');
  await assert.rejects(billing.exclusive(() => 'never', { hidden: true }), { message: QUESTIONS_STOPPED });
  assert.equal(await billing.exclusive(() => 'ran'), 'ran');
  assert.equal(t.screen.state, 'full');
  assert.doesNotMatch(t.output.normalText(), /Token|nothing/);
  finish(t);
});

test('the own stop: a block ends at once, its notes write nothing; a stopped terminal never steps aside', async () => {
  const t = setup();
  const shop = terminalFor(t.shared, { signals: standIn() });
  let computing;
  const computed = new Promise((resolve) => { computing = resolve; });
  let answered = false;
  const block = shop.exclusive(async () => {
    const first = await shop.ask('Passphrase for shop: ');
    answered = true;
    await computed;
    shop.note('wrong passphrase');
    return first;
  }, { hidden: true });
  await answer(t, 'Passphrase for shop:', 'p\r');
  await until(() => answered, 'the first answer');
  shop.stop();
  await assert.rejects(block, { message: QUESTIONS_STOPPED });
  computing();
  await goBack(t);
  assert.doesNotMatch(t.output.normalText(), /wrong passphrase/);
  // Stopped: nothing of it steps aside, not even a block that waited for its turn before the stop.
  const billing = terminalFor(t.shared, { signals: standIn() });
  const first = billing.exclusive(() => billing.ask('Token for billing: '));
  const queued = shop.exclusive(() => shop.ask('Never: '), { hidden: true });
  await answer(t, 'Token for billing:', 'tok\r');
  assert.deepEqual(await first, { value: 'tok' });
  await assert.rejects(queued, { message: QUESTIONS_STOPPED });
  await goBack(t);
  assert.deepEqual(await shop.ask('Never: '), { cancelled: true });
  shop.note('never');
  assert.equal(await shop.exclusive(() => 'ran'), 'ran');
  assert.equal(t.screen.state, 'full');
  assert.doesNotMatch(t.output.normalText(), /Never|never/);
  finish(t);
});

test('a question ends at the stop the caller gives', async () => {
  const t = setup();
  const shop = terminalFor(t.shared, { signals: standIn() });
  const caller = new AbortController();
  const asked = shop.exclusive(() => shop.ask('Code for shop: ', { stop: caller.signal }));
  await answer(t, 'Code for shop:', 'x');
  caller.abort();
  assert.deepEqual(await asked, { cancelled: true });
  assert.equal(shop.stopped, false);
  await goBack(t);
  finish(t);
});

test('a note or a question outside exclusive steps aside too; a note that cannot be written throws', async () => {
  const t = setup();
  const shop = terminalFor(t.shared, { signals: standIn() });
  shop.note('a line of shop');
  assert.equal(t.screen.state, 'aside');
  await until(() => t.output.normalText().endsWith(GO_BACK), 'the wait for Enter');
  assert.equal(t.output.normalText(), `a line of shop\n${GO_BACK}`);
  await goBack(t);
  const asked = shop.ask('Code for shop: ');
  await answer(t, 'Code for shop:', 'c\r');
  assert.deepEqual(await asked, { value: 'c' });
  await goBack(t);
  const err = new Error('output gone');
  await shop.exclusive(() => {
    t.output.failNext(err);
    assert.throws(() => shop.note('lost'), /^Error: output gone$/);
  });
  await goBack(t);
  assert.deepEqual(t.ends, []);
  finish(t);
});

for (const name of ['SIGTERM', 'SIGHUP']) {
  test(`${name} during a question: the screen closes, the question ends, no Ctrl-C is sent`, async () => {
    const t = setup();
    const shopSignals = standIn();
    const shop = terminalFor(t.shared, { signals: shopSignals });
    const asked = shop.exclusive(() => shop.ask('Code for shop: '));
    await answer(t, 'Code for shop:', 'x');
    t.proc.emit(name);
    assert.deepEqual(await asked, { cancelled: true });
    assert.deepEqual(t.ends, [name]);
    assert.deepEqual(shopSignals.seen, []);
    finish(t);
  });
}
