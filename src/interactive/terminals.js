import { AsyncLocalStorage } from 'node:async_hooks';
import { makeTerminal, QUESTIONS_STOPPED } from '../terminal.js';

// The signals of the real terminal. readHidden of src/terminal.js listens to SIGTERM and SIGHUP of the process of the
// screen, and the SIGINT of a Ctrl-C at a question goes to the signals of the start that asked: the owner of the call,
// kept in owners. A question that no thin terminal asked sends it to the process of the screen.
function routedSignals(proc, owners) {
  const signals = {
    once(name, fn) {
      proc.once(name, fn);
      return signals;
    },
    off(name, fn) {
      proc.off(name, fn);
      return signals;
    },
    emit(name, ...args) {
      return (owners.getStore()?.signals ?? proc).emit(name, ...args);
    },
  };
  return signals;
}

// The one real terminal of the screen, shared by every start that runs in it: { terminal, aside, owners }. terminal is
// makeTerminal on the real input and output, so one question at a time over all starts, whose lender of the input is
// the wait for Enter of the screen (screen.reader); aside is screen.aside; owners tells which start a call belongs to.
// Only terminalFor uses it, and the caller stops terminal when the screen closes, never before.
export function makeShared({
  screen, input, output, process: proc,
}) {
  const owners = new AsyncLocalStorage();
  const terminal = makeTerminal({ input, output, signals: routedSignals(proc, owners) });
  terminal.lendInput(screen.reader);
  return { terminal, aside: screen.aside, owners };
}

// A thin terminal for one start, with the methods that start uses: the questions of the real terminal of shared, but a
// stop and a stopped of its own, and signals, the stand-in process of that start, gets the SIGINT of a Ctrl-C at its
// questions. See the section of this file in docs/LOGIC.md.
export function terminalFor(shared, { signals }) {
  const { terminal: real, aside, owners } = shared;
  const own = new AbortController();
  const owner = { signals };
  const stopped = () => own.signal.aborted || real.stopped;
  const asOwner = (fn) => owners.run(owner, fn);

  // fn of a block of hidden questions, ended at once by the own stop, as the real stop ends the block.
  async function untilStopped(fn) {
    let onStop;
    const stoppedHere = new Promise((resolve, reject) => {
      onStop = () => reject(new Error(QUESTIONS_STOPPED));
    });
    own.signal.addEventListener('abort', onStop, { once: true });
    try {
      return await Promise.race([fn(), stoppedHere]);
    } finally {
      own.signal.removeEventListener('abort', onStop);
    }
  }

  return {
    canAsk: real.canAsk,
    // When the start takes the terminal, the screen steps aside. After a stop nothing steps aside: a block is refused
    // as the real one refuses it, other work runs without the terminal. With line, fn only writes a line of the start,
    // such as OPENING: it waits for its turn, so that it lands in no question, and the screen does not step aside for it.
    exclusive(fn, { hidden = false, line = false } = {}) {
      return asOwner(() => real.exclusive(() => {
        if (stopped()) {
          if (hidden) throw new Error(QUESTIONS_STOPPED);
          return fn();
        }
        if (line) return fn();
        return aside(() => (hidden ? untilStopped(fn) : fn()));
      }, { hidden }));
    },
    // A question ends at the own stop too; after a stop it is cancelled at once.
    async ask(prompt, { stop } = {}) {
      if (stopped()) return { cancelled: true };
      const ending = stop === undefined ? own.signal : AbortSignal.any([own.signal, stop]);
      return asOwner(() => aside(() => real.ask(prompt, { stop: ending })));
    },
    ctrlCCancels(fn, options) {
      return asOwner(() => real.ctrlCCancels(fn, options));
    },
    stop() {
      own.abort();
    },
    get stopped() {
      return stopped();
    },
    // A note is written aside; after a stop it writes nothing. A write that fails throws, as the note of the real one.
    note(text) {
      if (stopped()) return;
      let failure = null;
      aside(() => {
        try {
          real.note(text);
        } catch (err) {
          failure = { err };
        }
      });
      if (failure !== null) throw failure.err;
    },
  };
}
