// The OPENING line of one target on the screen of ksproxy start. The log file gets its OPENING entry at once, with the
// connection; the screen shows a line only for an open that takes long, or at once for an open that may start an ssh
// that can ask its own question on the terminal, so that no later line lands in the middle of that question.

// How long the kind's open of a target may take before its OPENING line is shown.
export const OPENING_MS = 2000;

// The notice of one open. show writes the line; exclusive(fn) runs fn once no question of the terminal is open
// (terminal.exclusive), so that the line never lands in a question. now() shows the line at once, after a question
// that is open; start() starts the timer of ms; end() clears it, and from then on nothing is shown, also by a timer
// that already fired and waits for a question. The line is shown once at most. A failed exclusive drops the line.
export function openingNotice({ show, ms = OPENING_MS, exclusive = (fn) => Promise.resolve().then(fn) }) {
  let state = 'idle';
  let timer = null;
  const showIfWaiting = () => {
    if (state !== 'waiting') return;
    state = 'shown';
    show();
  };
  const whenFree = () => Promise.resolve().then(() => exclusive(showIfWaiting)).catch(() => {});
  return {
    async now() {
      if (state !== 'idle') return;
      state = 'waiting';
      await whenFree();
    },
    start() {
      if (state !== 'idle') return;
      state = 'waiting';
      timer = setTimeout(() => {
        timer = null;
        whenFree();
      }, ms);
    },
    end() {
      clearTimeout(timer);
      timer = null;
      state = 'ended';
    },
  };
}
