import { AsyncLocalStorage } from 'node:async_hooks';
import { StringDecoder } from 'node:string_decoder';

const ESC = '\u001b';
const CTRL_C = '\u0003';

// The text of the error of a block, a hidden exclusive, that a stop ended.
export const QUESTIONS_STOPPED = 'the questions were stopped';

// Typing that is never shown. One state per read: the characters kept so far,
// the bytes they take, whether the limit was passed, and where an escape
// sequence stands (0 none, 1 after ESC, 2 inside ESC [, 3 after ESC O).
function addKey(state, ch, maxBytes) {
  // Enter and Ctrl-C always count, also inside an escape sequence.
  if (ch === '\r' || ch === '\n') return 'done';
  if (ch === CTRL_C) return 'cancel';
  if (state.escape === 1) {
    if (ch === '[') { state.escape = 2; return null; }
    if (ch === 'O') { state.escape = 3; return null; }
    state.escape = 0;
  } else if (state.escape === 2) {
    if (ch >= '@' && ch <= '~') state.escape = 0;
    return null;
  } else if (state.escape === 3) {
    state.escape = 0;
    return null;
  }
  if (ch === ESC) { state.escape = 1; return null; }
  if (ch === '\u007f' || ch === '\b') {
    if (!state.over) state.chars.pop();
    return null;
  }
  if (ch < ' ' || (ch >= '\u007f' && ch <= '\u009f')) return null;
  if (state.over) return null;
  state.bytes += Buffer.byteLength(ch);
  if (state.bytes > maxBytes) {
    state.over = true;
    state.chars = [];
  } else {
    state.chars.push(ch);
  }
  return null;
}

// stop, an optional AbortSignal, ends the read as cancelled when it fires, as the end of input does: no SIGINT then.
// When it fired already, the read gives cancelled at once: no prompt, no raw mode. quietCtrlC, asked when Ctrl-C ended
// the read, true when that Ctrl-C cancels only this question: then no SIGINT is emitted. held, given by a block of
// questions of makeTerminal, means that the block owns raw mode: the read neither turns it on nor off, nor resumes or
// pauses the input, and it reads first what held.typed kept (chunks typed while no question listened), in order, up
// to its own end; the chunks after that stay for the next question. held.ended: the input ended meanwhile. Inside a
// block a Ctrl-C emits no SIGINT here: it sets held.ctrlC, and the block emits SIGINT once raw mode is off.
export async function readHidden({
  prompt, input, output, signals, maxBytes = 65536, stop, quietCtrlC = () => false, held,
}) {
  if (stop?.aborted) return { cancelled: true };
  const state = {
    chars: [], bytes: 0, over: false, escape: 0,
  };
  const decoder = new StringDecoder('utf8');
  // True until the first byte of this read that does not only continue a character.
  let fresh = true;
  let outcome = null;
  let onData = null;
  let onEnd = null;
  let onError = null;
  try {
    if (held === undefined) {
      input.setRawMode(true);
      input.resume();
    }
    output.write(prompt);
    await new Promise((resolve, reject) => {
      const finish = (how) => {
        if (outcome) return;
        outcome = how;
        resolve();
      };
      onData = (chunk) => {
        // Only the first Enter or Ctrl-C counts: the rest of the chunk is dropped.
        if (outcome) return;
        // Bytes that only continue a character, before any other byte of this read, are the rest of a character that
        // was cut after the Enter of the read before: they are dropped with it, so this read never starts broken.
        let bytes = chunk;
        if (fresh && typeof chunk !== 'string') {
          let at = 0;
          while (at < chunk.length && (chunk[at] & 0xc0) === 0x80) at += 1;
          bytes = chunk.subarray(at);
        }
        if (bytes.length > 0) fresh = false;
        for (const ch of decoder.write(bytes)) {
          const key = addKey(state, ch, maxBytes);
          if (key) { finish(key); return; }
        }
      };
      onEnd = () => finish('cancel-quiet');
      onError = reject;
      input.on('data', onData);
      input.once('end', onEnd);
      input.once('error', onError);
      signals.once('SIGTERM', onEnd);
      signals.once('SIGHUP', onEnd);
      stop?.addEventListener('abort', onEnd, { once: true });
      if (held !== undefined) {
        while (!outcome && held.typed.length > 0) onData(held.typed.shift());
        if (held.ended) onEnd();
      }
    });
  } finally {
    if (onData) input.off('data', onData);
    if (onEnd) {
      input.off('end', onEnd);
      signals.off('SIGTERM', onEnd);
      signals.off('SIGHUP', onEnd);
      stop?.removeEventListener('abort', onEnd);
    }
    if (onError) input.off('error', onError);
    if (held === undefined) {
      try { input.setRawMode(false); } catch { /* terminal already gone */ }
      try { input.pause(); } catch { /* ignore */ }
    }
    try { output.write('\n'); } catch { /* ignore */ }
  }
  // Raw mode swallowed Ctrl-C, so tell the process, as a signal would have: at once for a question on its own, and at
  // the end of the block, after raw mode is off, for a question of a block.
  if (outcome === 'cancel' && !quietCtrlC()) {
    if (held === undefined) signals.emit('SIGINT');
    else held.ctrlC = true;
  }
  if (outcome !== 'done') return { cancelled: true };
  // A value past maxBytes is an empty one, marked tooLong for a caller that says so.
  return state.over ? { value: '', tooLong: true } : { value: state.chars.join('') };
}

// The terminal of one process. stop is called by start when a stop of its run is asked, never by a clean-up of a run
// that ended on its own. startMany shares one terminal among its projects and calls stop itself only after a signal
// was passed on to every project; each project calls it when it hears its own stop. stop ends a question in progress,
// and from then on ask writes no prompt and gives cancelled. stopped tells whether stop was called. Nothing else calls
// stop, so ksproxy doctor and ksproxy secrets keep what Ctrl-C does there.
// ctrlCCancels(fn, { stop }) runs fn, and while it runs a question that fn asks (also through exclusive) ends as
// cancelled at Ctrl-C without SIGINT, and ends as cancelled when stop fires. The scope follows fn's own calls only, by
// AsyncLocalStorage, and counts only while fn runs: a question asked by anything else, asked after fn ended (by a
// timer made inside fn), or still open when fn ended, keeps Ctrl-C as a stop and does not see the scope's stop.
// beforeBlock, an optional function, is called with nothing just before a block of hidden questions that fn asks (such
// as the passphrase of the store, also a new one) takes the input for its first question: once per block, never for a
// single question, and never for a block that started outside the scope. It must not throw: a throw of it rejects
// that question.
// exclusive(fn, { hidden: true }) runs fn as one block of hidden questions, such as the tries of a passphrase: the
// block owns raw mode from its first question to its end, so nothing typed between two questions, or while fn works
// after its last one, is ever echoed; such text is kept and read first by the next question, and a Ctrl-C in it acts
// as one typed in that question. At the end of the block, a Ctrl-C typed after the last question stops the process as
// one in a question does (outside a scope: SIGINT; inside: nothing, as no question is open), the rest is dropped, and
// raw mode goes off and the input is paused. A stop (of the terminal, or of a live scope) ends the block at once: it
// throws, a question of it gives cancelled and a note of it writes nothing from then on, while fn may go on in the
// background.
// Raw mode has one owner only when every question goes through exclusive: every ask must hold exclusive, since an
// ask outside it, between two questions of a block, would turn raw mode off in the middle of that block.
// lendInput({ stop, again }): the holder of the input, such as the reader of new-token, is told to stop reading
// before a question, or a block, takes the input and to read again after it gave it back: once per block. readHidden
// and the block pause the input at their end, so again must resume it. A second lendInput takes the place of the
// first. again must not throw: a throw of it rejects the question, and its answer is lost.
export function makeTerminal({ input, output, signals }) {
  let tail = Promise.resolve();
  const stopped = new AbortController();
  const cancelling = new AsyncLocalStorage();
  const blocks = new AsyncLocalStorage();
  let lender = null;

  // The scope of ctrlCCancels that this call runs in, while its fn still runs.
  const liveScope = () => {
    const scope = cancelling.getStore();
    return scope?.active ? scope : undefined;
  };

  // The signal that ends a question or a block: the stop of the terminal, the caller's stop when given, and the stop
  // of the scope, which counts only while its fn runs. release takes the listener off the scope's stop.
  function ending(stop, scope) {
    const all = [stopped.signal];
    if (stop !== undefined) all.push(stop);
    let release = () => {};
    if (scope?.stop !== undefined) {
      const own = new AbortController();
      const fire = () => {
        if (scope.active) own.abort();
      };
      if (scope.stop.aborted) fire();
      else {
        scope.stop.addEventListener('abort', fire, { once: true });
        release = () => scope.stop.removeEventListener('abort', fire);
      }
      all.push(own.signal);
    }
    return { signal: all.length === 1 ? all[0] : AbortSignal.any(all), release };
  }

  // One question on its own: it takes the input and the raw mode, and gives them back.
  async function single(prompt, stop, scope) {
    const end = ending(stop, scope);
    try {
      // A question that takes no input gives nothing to lend back.
      if (end.signal.aborted) return { cancelled: true };
      const holder = lender;
      holder?.stop();
      try {
        return await readHidden({
          prompt, input, output, signals, stop: end.signal, quietCtrlC: () => scope?.active === true,
        });
      } finally {
        holder?.again();
      }
    } finally {
      end.release();
    }
  }

  // A question of a block: the first one takes the input and raw mode for the whole block.
  async function inBlock(block, prompt, stop, scope) {
    if (block.done) return { cancelled: true };
    const end = ending(stop, scope);
    try {
      if (end.signal.aborted) return { cancelled: true };
      if (block.taken) {
        input.off('data', block.keep);
        input.off('end', block.markEnded);
      } else {
        // A block inside a live scope tells its beforeBlock first, before any prompt of the block.
        scope?.beforeBlock?.();
        const holder = lender;
        holder?.stop();
        block.holder = holder;
        block.taken = true;
        input.setRawMode(true);
        input.resume();
      }
      block.asking = readHidden({
        prompt, input, output, signals, stop: end.signal, quietCtrlC: () => scope?.active === true, held: block,
      });
      try {
        return await block.asking;
      } finally {
        block.asking = null;
        if (!block.done) {
          input.on('data', block.keep);
          input.on('end', block.markEnded);
        }
      }
    } finally {
      end.release();
    }
  }

  // The end of a block that took the input: what was typed after its last question, then raw mode off. SIGINT, for a
  // Ctrl-C that a question of the block read outside a scope or one typed after its last question, comes only then.
  function finishBlock(block, scope, wasStopped) {
    input.off('data', block.keep);
    input.off('end', block.markEnded);
    const typed = block.typed.splice(0);
    const typedCtrlC = !wasStopped && typed.some((chunk) => chunk.includes(typeof chunk === 'string' ? CTRL_C : 3));
    try { input.setRawMode(false); } catch { /* terminal already gone */ }
    try { input.pause(); } catch { /* ignore */ }
    if (block.ctrlC || (typedCtrlC && scope?.active !== true)) signals.emit('SIGINT');
    block.holder?.again();
  }

  async function hidden(fn) {
    const scope = liveScope();
    const block = {
      typed: [], ended: false, ctrlC: false, taken: false, done: false, holder: undefined, asking: null,
    };
    block.keep = (chunk) => block.typed.push(chunk);
    block.markEnded = () => { block.ended = true; };
    const end = ending(undefined, scope);
    let onStop;
    const stoppedHere = new Promise((resolve, reject) => {
      onStop = () => reject(new Error(QUESTIONS_STOPPED));
      if (end.signal.aborted) onStop();
      else end.signal.addEventListener('abort', onStop, { once: true });
    });
    stoppedHere.catch(() => {});
    try {
      return await Promise.race([blocks.run(block, fn), stoppedHere]);
    } finally {
      end.signal.removeEventListener('abort', onStop);
      end.release();
      block.done = true;
      // A question still open ends on the same stop: its new line comes before raw mode goes off.
      await Promise.allSettled([block.asking]);
      if (block.taken) finishBlock(block, scope, end.signal.aborted);
    }
  }

  return {
    canAsk: input?.isTTY === true && typeof input.setRawMode === 'function',
    exclusive(fn, { hidden: isBlock = false } = {}) {
      const run = tail.then(() => (isBlock ? hidden(fn) : fn()));
      tail = run.then(() => {}, () => {});
      return run;
    },
    // stop, an optional AbortSignal of the caller, ends this question too, as the stop of the terminal does.
    async ask(prompt, { stop } = {}) {
      const scope = liveScope();
      const block = blocks.getStore();
      return block === undefined ? single(prompt, stop, scope) : inBlock(block, prompt, stop, scope);
    },
    async ctrlCCancels(fn, { stop, beforeBlock } = {}) {
      const scope = { stop, active: true, beforeBlock };
      try {
        return await cancelling.run(scope, fn);
      } finally {
        scope.active = false;
      }
    },
    lendInput({ stop, again }) {
      lender = { stop, again };
    },
    stop() { stopped.abort(); },
    get stopped() { return stopped.signal.aborted; },
    note(text) {
      if (blocks.getStore()?.done) return;
      output.write(`${text}\n`);
    },
  };
}
