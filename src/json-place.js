// Where a text stops being valid JSON, for the error of a file that is not JSON, and where a key stands twice, which
// JSON.parse does not say. The place is two numbers: it never holds text of the file, which can hold a secret, and it
// does not depend on the wording of the parser of a Node version.

const ESCAPES = '"\\/bfnrt';
const HEX = /^[0-9a-fA-F]$/;
const DIGIT = /^[0-9]$/;
const WORDS = { t: 'true', f: 'false', n: 'null' };
const isSpace = (c) => c === ' ' || c === '\t' || c === '\n' || c === '\r';

// The index of the first character at or after i that is not white space; the length of the text when none is.
function skipSpace(text, i) {
  let at = i;
  while (isSpace(text[at])) at += 1;
  return at;
}

// A result of a step of the scan: the scan goes on at next, or it stops at bad, an index in the text.
const goOn = (next) => ({ bad: -1, next });
const stopAt = (bad) => ({ bad, next: bad });

// The end of the string that starts at the quote at i, or the place of the first character that breaks it.
function scanString(text, i) {
  let at = i + 1;
  for (;;) {
    const c = text[at];
    if (c === undefined || c < ' ') return stopAt(at);
    if (c === '"') return goOn(at + 1);
    if (c !== '\\') {
      at += 1;
      continue;
    }
    const escaped = text[at + 1];
    if (escaped === 'u') {
      for (let k = 2; k < 6; k += 1) {
        if (!HEX.test(text[at + k] ?? '')) return stopAt(at + k);
      }
      at += 6;
    } else if (escaped !== undefined && ESCAPES.includes(escaped)) {
      at += 2;
    } else {
      return stopAt(at + 1);
    }
  }
}

// The index after the digits that start at i, or the place where a digit was needed and is not.
function scanDigits(text, i) {
  if (!DIGIT.test(text[i] ?? '')) return stopAt(i);
  let at = i;
  while (DIGIT.test(text[at] ?? '')) at += 1;
  return goOn(at);
}

// The end of the number that starts at i, or the place of the first character that breaks it.
function scanNumber(text, i) {
  let at = text[i] === '-' ? i + 1 : i;
  if (text[at] === '0') {
    at += 1;
  } else {
    const whole = scanDigits(text, at);
    if (whole.bad >= 0) return whole;
    at = whole.next;
  }
  if (text[at] === '.') {
    const fraction = scanDigits(text, at + 1);
    if (fraction.bad >= 0) return fraction;
    at = fraction.next;
  }
  if (text[at] === 'e' || text[at] === 'E') {
    at += 1;
    if (text[at] === '+' || text[at] === '-') at += 1;
    const power = scanDigits(text, at);
    if (power.bad >= 0) return power;
    at = power.next;
  }
  return goOn(at);
}

// The end of the word true, false or null that starts at i, or the place of the first character that is not the word.
function scanWord(text, i) {
  const word = WORDS[text[i]];
  for (let k = 1; k < word.length; k += 1) {
    if (text[i + k] !== word[k]) return stopAt(i + k);
  }
  return goOn(i + word.length);
}

// The end of a value that is not a container, which starts at i, or the place of the first character that breaks it.
function scanSimple(text, i) {
  const c = text[i];
  if (c === '"') return scanString(text, i);
  if (c === '-' || DIGIT.test(c ?? '')) return scanNumber(text, i);
  if (c === 't' || c === 'f' || c === 'n') return scanWord(text, i);
  return stopAt(i);
}

// The index of the first character that cannot continue a valid document, the length of the text when it ends too
// early, or -1 when the text is one valid document. Containers are kept on a stack, so that no depth can overflow.
// onKey gets each key: how deep its object is, 1 for the outermost one, and the indexes where the text of the key, with
// its quotes, starts and ends. onOpen gets the depth of each container that has something in it, before its first key.
function scanText(text, onKey = () => {}, onOpen = () => {}) {
  const stack = [];
  let i = 0;
  let want = 'value';
  for (;;) {
    i = skipSpace(text, i);
    if (want === 'key') {
      const key = text[i] === '"' ? scanString(text, i) : stopAt(i);
      if (key.bad >= 0) return key.bad;
      onKey(stack.length, i, key.next);
      i = skipSpace(text, key.next);
      if (text[i] !== ':') return i;
      i += 1;
      want = 'value';
      continue;
    }
    const c = text[i];
    if (c === '{' || c === '[') {
      const closer = c === '{' ? '}' : ']';
      const inner = skipSpace(text, i + 1);
      if (text[inner] === closer) {
        i = inner + 1;
      } else {
        stack.push(closer);
        onOpen(stack.length);
        i += 1;
        want = c === '{' ? 'key' : 'value';
        continue;
      }
    } else {
      const done = scanSimple(text, i);
      if (done.bad >= 0) return done.bad;
      i = done.next;
    }
    // A value has ended: close containers, or go on after a comma.
    for (;;) {
      i = skipSpace(text, i);
      if (stack.length === 0) return i < text.length ? i : -1;
      const c = text[i];
      if (c === stack[stack.length - 1]) {
        stack.pop();
        i += 1;
      } else if (c === ',') {
        want = stack[stack.length - 1] === '}' ? 'key' : 'value';
        i += 1;
        break;
      } else {
        return i;
      }
    }
  }
}

// The place of an index of text: { line, column }, both counted from 1. The column counts UTF-16 units, a tab as one. A
// line ends at a line feed, at a carriage return and line feed together, or at a carriage return alone, as Node's parser
// and editors count.
function placeOf(text, index) {
  let line = 1;
  let lineStart = 0;
  const ends = /\r\n|\r|\n/g;
  for (let end = ends.exec(text); end !== null && end.index < index; end = ends.exec(text)) {
    line += 1;
    lineStart = end.index + end[0].length;
  }
  return { line, column: index - lineStart + 1 };
}

// The place where text stops being valid JSON, as placeOf gives it, or null when no such place is found. It never throws,
// as the scan keeps its own stack and not the call stack, and never returns text of the file.
export function jsonErrorPlace(text) {
  const index = scanText(text);
  return index < 0 ? null : placeOf(text, index);
}

// The first key of text, a valid JSON document, that stands a second time in one object, the place being the one of the
// second, or null. In the outermost object it is { parent: null, key, line, column }, and in the one directly under a key
// of it that inside names, that key is the parent. In any other object, at any depth, it is { deep: true, key, line,
// column }. Two spellings of one key, with and without an escape, are the same key. It goes through the text once, with
// the stack of scanText, so no depth can overflow.
export function repeatedKey(text, inside) {
  // The keys seen so far of the open object at each depth.
  const seen = [];
  let parent = null;
  let found = null;
  scanText(text, (depth, start, end) => {
    if (found !== null) return;
    const key = JSON.parse(text.slice(start, end));
    if (seen[depth].has(key)) {
      const named = depth === 1 || (depth === 2 && inside.includes(parent));
      found = { ...(named ? { parent: depth === 1 ? null : parent } : { deep: true }), key, ...placeOf(text, start) };
    }
    seen[depth].add(key);
    if (depth === 1) parent = key;
  }, (depth) => {
    seen[depth] = new Set();
  });
  return found;
}
