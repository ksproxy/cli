// What src/cli/terminal.js makes of random typing, for src/terminal/tests.rs: one question with random pieces of bytes, and a
// block of questions with what is typed for them and between them.
//   cd rust/crates/secrets/tests/cases && node terminal.mjs ../../../../../src/cli/terminal.js | gzip -9n > terminal.jsonl.gz
// A second argument makes that many times more cases, with another start, for a run that is not kept.
import { EventEmitter } from 'node:events';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const { makeTerminal, readHidden } = await import(pathToFileURL(path.resolve(process.argv[2])).href);
const times = Number(process.argv[3] ?? 1);
let state = times === 1 ? 20261227 : Date.now() | 0;
const next = () => {
  state = (state + 0x6d2b79f5) | 0;
  let t = Math.imul(state ^ (state >>> 15), 1 | state);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 2 ** 32;
};
const below = (n) => Math.floor(next() * n);
const pick = (list) => list[below(list.length)];
const SIGNS = ['a', 'b', 'Z', ' ', '[', 'O', '~', '@', '\r', '\n', '\u001b', '\u001b[', '\u001bO', '\u001b[A', '\u007f', '\b', '\u0001', '\t', '\u0000', '\u0085', '\u009f', '\u00a0', '\u00e9', '\u4e2d', '\u{1f600}', '\ufffd', '\u2028'];
const RARE = ['\u0003', '\r'];
const BYTES = [0x80, 0xbf, 0xc0, 0xc3, 0xe2, 0x82, 0xed, 0xa0, 0xf0, 0x9f, 0x98, 0xf4, 0x90, 0xf5, 0xff];
// Typing as bytes, cut at random places, also inside a character.
function pieces(most, ends) {
  const parts = Array.from({ length: below(most) }, () => {
    if (below(12) === 0) return Buffer.from([pick(BYTES)]);
    return Buffer.from(below(ends) === 0 ? pick(RARE) : pick(SIGNS.filter((sign) => ends < 20 || (sign !== '\r' && sign !== '\n'))));
  });
  let rest = Buffer.concat(parts);
  const out = [];
  while (rest.length > 0) {
    const length = 1 + below(pick([1, 4, 12]));
    out.push(rest.subarray(0, length));
    rest = rest.subarray(length);
  }
  return out;
}
function streams() {
  const input = new EventEmitter();
  Object.assign(input, { isTTY: true, setRawMode() {}, resume() {}, pause() {} });
  const signals = new EventEmitter();
  const seen = [];
  signals.on('SIGINT', () => seen.push('SIGINT'));
  return { input, output: { write: () => true }, signals, seen };
}
const tick = () => new Promise((resolve) => { setImmediate(resolve); });
const say = (line) => process.stdout.write(`${JSON.stringify(line)}\n`);

for (let i = 0; i < 4000 * times; i += 1) {
  const typed = pieces(12, pick([8, 40]));
  const maxBytes = pick([1, 3, 6, 65536]);
  const f = streams();
  const pending = readHidden({ prompt: '', ...f, maxBytes });
  for (const piece of typed) f.input.emit('data', piece);
  f.input.emit('end');
  say({ t: 'one', typed: typed.map((piece) => piece.toString('base64')), maxBytes, got: await pending, interrupts: f.seen.length });
}
for (let i = 0; i < 1500 * times; i += 1) {
  const typed = pieces(30, 8);
  const questions = 1 + below(4);
  const f = streams();
  const terminal = makeTerminal(f);
  let release;
  const all = new Promise((resolve) => { release = resolve; });
  const answers = [];
  const block = terminal.exclusive(async () => {
    for (let n = 0; n < questions; n += 1) answers.push(await terminal.ask(''));
    // The block works until everything was typed.
    await all;
  }, { hidden: true });
  await tick();
  for (const piece of typed) {
    f.input.emit('data', piece);
    await tick();
  }
  // Each question that is left hears of the end: Node tells it once, to the one that is open.
  while (answers.length < questions) {
    f.input.emit('end');
    await tick();
  }
  release();
  await block;
  say({ t: 'block', typed: typed.map((piece) => piece.toString('base64')), questions, answers, interrupts: f.seen.length });
}
