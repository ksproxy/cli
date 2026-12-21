// The keys of the screen of ksproxy start --interactive, read from what the terminal sends in raw mode. Pure: the caller keeps
// the state between two chunks and owns the timer of a lone esc.

const ESC = '\u001b';
const CTRL_C = '\u0003';

// The state before the first chunk: nothing waits, no paste is open. pending is the start of an escape sequence that
// waits for its next sign; paste is true between the start and the end mark of a bracketed paste.
export const KEYS_START = Object.freeze({ pending: '', paste: false, text: '' });

// A lone esc and the first sign of an arrow are the same: only this long a time without a next sign makes it esc.
export const ESC_WAIT_MS = 50;

// The longest start of a sequence that waits for its end. A longer one is dropped, so that no sequence that never ends
// swallows the input for ever.
const MAX_SEQUENCE = 32;
// The most of a paste that is kept: a secret may be long, but a paste that never ends cannot fill the memory.
const MAX_PASTE = 70000;

const NAMED = {
  '\r': 'enter',
  '\n': 'enter',
  '\t': 'tab',
  '\u007f': 'backspace',
  '\b': 'backspace',
  [CTRL_C]: 'ctrl-c',
  ' ': 'space',
};

// The known sequences of ESC [ without parameters, of ESC O, and of ESC [ number ~.
const CSI_KEYS = {
  A: 'up', B: 'down', C: 'right', D: 'left', H: 'home', F: 'end',
};
const SS3_KEYS = CSI_KEYS;
const TILDE_KEYS = {
  1: 'home', 7: 'home', 4: 'end', 8: 'end', 3: 'delete', 5: 'pageup', 6: 'pagedown',
};
const PASTE_START = '200';
const PASTE_END = '201';

const isPrintableAscii = (sign) => sign >= ' ' && sign <= '~';
// Parameter and middle signs of ESC [: from space to question mark.
const inSequence = (sign) => sign >= ' ' && sign <= '?';
// Final signs of ESC [: from at sign to tilde.
const isFinal = (sign) => sign >= '@' && sign <= '~';

// The escape sequence that starts at text[at], an ESC: { end } where reading goes on, with key, a key or null for one
// that is dropped, and paste, a mark of a bracketed paste; or { waits: true } when its end has not come yet.
function sequenceAt(text, at) {
  const next = text[at + 1];
  if (next === undefined) return { waits: true };
  if (next === '[') {
    let end = at + 2;
    while (end < text.length && inSequence(text[end])) end += 1;
    if (end === text.length) return { waits: true };
    // A sign outside the sequence breaks it: the sequence is dropped, and that sign is read anew.
    if (!isFinal(text[end])) return { end, key: null };
    const params = text.slice(at + 2, end);
    const final = text[end];
    if (final === '~') {
      if (params === PASTE_START || params === PASTE_END) return { end: end + 1, key: null, paste: params };
      return { end: end + 1, key: TILDE_KEYS[params] ?? null };
    }
    return { end: end + 1, key: params === '' ? CSI_KEYS[final] ?? null : null };
  }
  if (next === 'O') {
    const final = text[at + 2];
    if (final === undefined) return { waits: true };
    if (!isPrintableAscii(final)) return { end: at + 2, key: null };
    return { end: at + 3, key: SS3_KEYS[final] ?? null };
  }
  // Two escs: the first is esc; the second starts anew.
  if (next === ESC) return { end: at + 1, key: 'esc' };
  // Alt and a sign: dropped whole.
  if (isPrintableAscii(next)) return { end: at + 2, key: null };
  // A control sign or one past ASCII: esc, and that sign is read anew.
  return { end: at + 1, key: 'esc' };
}

// The key of one sign that is not ESC, or null for a control sign that means nothing here.
function keyOf(sign) {
  if (Object.hasOwn(NAMED, sign)) return NAMED[sign];
  const code = sign.codePointAt(0);
  if (code < 0x20 || (code >= 0x7f && code <= 0x9f)) return null;
  return sign;
}

// The keys of text, one chunk of the input, read after state: { keys, state }. A key is the name of a key (up, down,
// left, right, home, end, pageup, pagedown, delete, enter, esc, tab, backspace, space, ctrl-c) or a typed sign itself,
// one code point. Inside a bracketed paste nothing is a key, but for a chunk that is one Ctrl-C alone: a terminal sends
// the bytes of a paste together with its marks, so that Ctrl-C was typed. It ends a paste whose end mark never came,
// so that no paste makes the screen deaf for ever. state is never changed: a new one is given.
export function readKeys(text, state = KEYS_START) {
  if (state.paste && text === CTRL_C) return { keys: ['ctrl-c'], state: { pending: '', paste: false, text: '' } };
  const all = state.pending + text;
  const keys = [];
  let { paste, text: pasted } = state;
  let pending = '';
  let at = 0;
  while (at < all.length) {
    const sign = String.fromCodePoint(all.codePointAt(at));
    if (sign !== ESC) {
      const key = keyOf(sign);
      if (key !== null && !paste) keys.push(key);
      else if (paste && pasted.length < MAX_PASTE && sign >= ' ' && !(sign >= '\u007f' && sign <= '\u009f')) pasted += sign;
      at += sign.length;
      continue;
    }
    const sequence = sequenceAt(all, at);
    if (sequence.waits) {
      // A start that waits longer than the limit is dropped whole.
      if (all.length - at <= MAX_SEQUENCE) pending = all.slice(at);
      break;
    }
    if (sequence.paste !== undefined) {
      paste = sequence.paste === PASTE_START;
      // The end of a paste gives its text, with no control sign, as one key { paste }; the start of one starts it anew.
      if (!paste && pasted !== '') keys.push({ paste: pasted });
      pasted = '';
    } else if (sequence.key !== null && !paste) keys.push(sequence.key);
    at = sequence.end;
  }
  return { keys, state: { pending, paste, text: pasted } };
}

// The end of the wait for a next sign: a lone esc that waits is esc, unless a paste is open; any other start of a
// sequence is dropped. A paste stays open: only its end mark ends it.
export function flushKeys(state) {
  const keys = state.pending === ESC && !state.paste ? ['esc'] : [];
  return { keys, state: { pending: '', paste: state.paste, text: state.text } };
}
