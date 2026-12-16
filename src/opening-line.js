// The OPENING line of one target on the screen of ksproxy start. The log file gets its OPENING entry at once, with the
// connection; the screen shows a line only for an open that takes long, or at once for an open that may start an ssh
// that can ask its own question on the terminal, so that no later line lands in the middle of that question.

// How long the kind's open of a target may take before its OPENING line is shown.
export const OPENING_MS = 2000;

// The notice of one open. show writes the line; exclusive(fn) runs fn once no question of the terminal is open
// (terminal.exclusive), so that the line never lands in a question. now() shows the line at once, after a question
// that is open; start() starts the timer of ms; end() clears it, and from then on nothing is shown, also by a timer
// that already fired and waits for a question. The time of a question does not count: a timer that fires while a
// question is open starts again once it ended. signal, the stop signal of the open, ends the notice when it fires, or
// at once when it has fired already: no line comes after a stop. The line is shown once at most. A failed exclusive
// drops the line.
export function openingNotice({
  show, ms = OPENING_MS, exclusive = (fn) => Promise.resolve().then(fn), signal,
}) {
  let state = 'idle';
  let timer = null;
  const end = () => {
    clearTimeout(timer);
    timer = null;
    state = 'ended';
    signal?.removeEventListener('abort', end);
  };
  signal?.addEventListener('abort', end);
  if (signal?.aborted) end();
  const showIfWaiting = () => {
    if (state !== 'waiting') return;
    state = 'shown';
    show();
  };
  const whenFree = (fn) => Promise.resolve().then(() => exclusive(fn)).catch(() => {});
  // The timer fired. A free terminal runs fn of exclusive before the next turn of the event loop; one that runs it
  // later had a question open, and the timer starts again.
  const fired = () => {
    timer = null;
    let waited = false;
    const turn = setImmediate(() => { waited = true; });
    whenFree(() => {
      clearImmediate(turn);
      if (waited && state === 'waiting') timer = setTimeout(fired, ms);
      else showIfWaiting();
    });
  };
  return {
    async now() {
      if (state !== 'idle') return;
      state = 'waiting';
      await whenFree(showIfWaiting);
    },
    start() {
      if (state !== 'idle') return;
      state = 'waiting';
      timer = setTimeout(fired, ms);
    },
    end,
  };
}

// The notice of the open of one target, or of one port of the owner, for the caller that opens it: opening is { show(entry),
// ms, exclusive } of start, or undefined for a caller that shows none (doctor). kind is the label, name and description
// those of the target. The line shows the description, never the connection, which only the OPENING entry of the log file
// holds. signal is the stop signal of the open: no line after a stop.
export function noticeOf({ kind, name, description }, opening, signal) {
  if (opening === undefined) return { now: async () => {}, start() {}, end() {} };
  // A description that is not a text, which no kind gives today, is shown as none.
  const message = (typeof description === 'string' && description) || '';
  return openingNotice({
    show: () => opening.show({
      event: 'target_opening', kind, target: name, message,
    }),
    ms: opening.ms,
    exclusive: opening.exclusive,
    signal,
  });
}
