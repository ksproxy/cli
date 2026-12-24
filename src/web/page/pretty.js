// Pretty print of the command in the detail popup of a log row. Pure: no page, no clock. Only white space changes, and
// only outside strings, quoted names and comments. Anything it cannot read safely comes back as it was run.

const MAX_CHARS = 200000;
const SQL_KINDS = new Set(['pg', 'my', 'sqlt', 'ora', 'cass', 'ms']);
const JSON_KINDS = new Set(['http', 'es', 'mgo']);
const INDENT = '  ';
const LIST_CHARS = 60;
const LIST_ITEMS = 3;
const MAX_TRIES = 20;
const SPACE = /\s/;
const DIGIT = /\d/;
const WORD_CHAR = /[\p{L}\p{N}\p{M}_]/u;
const NUM_CHAR = /[\p{L}\p{N}\p{M}_.]/u;
const PUNCT = /[!-/:-@[-`{-~]/;
const DOLLAR = /\$(?:[\p{L}_][\p{L}\p{N}_]*)?\$/uy;
const OPENERS = /[{[]/g;
const JOIN_MODS = new Set(['inner', 'left', 'right', 'full', 'cross', 'natural']);
const AFTER_MODS = new Set(['outer', 'lateral', ...JOIN_MODS]);
const PLAIN_CLAUSES = new Set(['select', 'from', 'where', 'having', 'limit', 'offset', 'union', 'intersect', 'except', 'values', 'set', 'returning', 'with']);
const STATEMENT_WORDS = new Set(['insert', 'update', 'delete']);
const CONDITIONS = new Set(['where', 'having', 'on']);

// The tokens of a SQL text, each { t, s, sp, nl }: the kind (word, num, str, name, lc for a line comment, bc for a
// block comment, p for one punctuation mark), the text, whether white space stood before it and whether that white
// space held a line end. Gives null when a quote or a comment is not closed or a character is not known.
function tokenize(text, kind) {
  const tokens = [];
  let i = 0;
  let sp = false;
  let nl = false;
  const push = (t, end) => {
    tokens.push({ t, s: text.slice(i, end), sp, nl });
    i = end;
    sp = false;
    nl = false;
  };
  while (i < text.length) {
    const c = text[i];
    const next = text[i + 1] ?? '';
    DOLLAR.lastIndex = i;
    const dollar = c === '$' ? DOLLAR.exec(text) : null;
    if (SPACE.test(c)) {
      sp = true;
      if (c === '\n' || c === '\r') nl = true;
      i += 1;
    } else if (c === '-' && next === '-' || c === '#' && kind === 'my') {
      let end = i;
      while (end < text.length && text[end] !== '\n' && text[end] !== '\r') end += 1;
      while (SPACE.test(text[end - 1])) end -= 1;
      push('lc', end);
    } else if (c === '/' && next === '*') {
      let depth = 1;
      let end = i + 2;
      while (end < text.length && depth > 0) {
        const pair = text.slice(end, end + 2);
        if (pair === '*/') depth -= 1;
        if (pair === '/*' && kind === 'pg') depth += 1;
        end += pair === '*/' || pair === '/*' && kind === 'pg' ? 2 : 1;
      }
      if (depth > 0) return null;
      push('bc', end);
    } else if (c === "'" || c === '"' || c === '`') {
      const last = tokens[tokens.length - 1];
      const escapes = c !== '`' && (kind === 'my' || kind === 'pg' && c === "'" && !sp && last?.s.toLowerCase() === 'e');
      let end = i + 1;
      let closed = false;
      while (end < text.length && !closed) {
        if (escapes && text[end] === '\\') end += 2;
        else if (text[end] === c && text[end + 1] === c) end += 2;
        else {
          closed = text[end] === c;
          end += 1;
        }
      }
      if (!closed) return null;
      push(c === "'" ? 'str' : 'name', end);
    } else if (dollar !== null) {
      const close = text.indexOf(dollar[0], i + dollar[0].length);
      if (close < 0) return null;
      push('str', close + dollar[0].length);
    } else if (DIGIT.test(c) || c === '.' && DIGIT.test(next)) {
      let end = i + 1;
      while (end < text.length && (NUM_CHAR.test(text[end]) || '+-'.includes(text[end]) && /[eE]/.test(text[end - 1]) && DIGIT.test(text[end + 1] ?? ''))) end += 1;
      push('num', end);
    } else if (WORD_CHAR.test(c) || c === '$' && DIGIT.test(next)) {
      let end = i + 1;
      while (end < text.length && (WORD_CHAR.test(text[end]) || text[end] === '$')) end += 1;
      push('word', end);
    } else if (PUNCT.test(c)) push('p', i + 1);
    else return null;
  }
  return tokens;
}

// The token as a lower case word, or '' when it is not a plain word (or there is no token).
function wordOf(token) {
  return token?.t === 'word' ? token.s.toLowerCase() : '';
}

// For every "(" the place of its ")", or -1 when it is never closed.
function matchParens(toks) {
  const match = new Array(toks.length).fill(-1);
  const open = [];
  toks.forEach((tok, i) => {
    if (tok.t !== 'p') return;
    if (tok.s === '(') open.push(i);
    else if (tok.s === ')' && open.length > 0) match[open.pop()] = i;
  });
  return match;
}

// The clause that the token at place i starts, or '' when it starts none. It looks at the tokens only, so the answer
// is the same for a text and for the same text formatted.
function clauseOf(toks, i) {
  const word = wordOf(toks[i]);
  const prev = toks[i - 1];
  const prevWord = wordOf(prev);
  if (word === '' || prev?.s === '.') return '';
  if (PLAIN_CLAUSES.has(word)) {
    if (word === 'from') return prevWord === 'delete' || prevWord === 'distinct' ? '' : word;
    if (word === 'with') return i === 0 || prev.s === '(' || prev.s === ';' ? word : '';
    return word;
  }
  if (word === 'group' || word === 'order') return wordOf(toks[i + 1]) === 'by' ? word : '';
  if (STATEMENT_WORDS.has(word)) return i === 0 || [';', ')', '('].includes(prev.s) || prevWord === 'explain' ? word : '';
  if (AFTER_MODS.has(prevWord)) return '';
  if (word === 'join') return word;
  let k = i + 1;
  while (AFTER_MODS.has(wordOf(toks[k]))) k += 1;
  return JOIN_MODS.has(word) && wordOf(toks[k]) === 'join' ? 'join' : '';
}

// Whether the select list that starts at place from is better one item per line: more than LIST_ITEMS items or more
// than LIST_CHARS characters (counted from the tokens, so white space does not change the answer).
function longList(toks, match, from) {
  let size = 0;
  let items = 1;
  let k = from;
  while (k < toks.length && clauseOf(toks, k) === '' && toks[k].s !== ';' && toks[k].s !== ')') {
    const last = toks[k].s === '(' && match[k] >= 0 ? match[k] : k;
    for (; k <= last; k += 1) {
      size += toks[k].s.length + 1;
      if (toks[k].s === ',' && last === k) items += 1;
    }
  }
  return size > LIST_CHARS || items > LIST_ITEMS;
}

// A level of parentheses at the top of a statement or around a sub-query (sub true), or any other parentheses.
function newFrame(ind, sub) {
  return { ind, cont: sub ? ind : ind + 1, sub, clause: '', list: false, first: -1, between: false, cases: 0 };
}

// The place of the first item of a select list that starts at place i, after all or distinct (on (...)).
function firstItem(toks, match, i) {
  let k = i + 1;
  if (wordOf(toks[k]) === 'all') return k + 1;
  if (wordOf(toks[k]) !== 'distinct') return k;
  k += 1;
  return wordOf(toks[k]) === 'on' && toks[k + 1]?.s === '(' && match[k + 1] >= 0 ? match[k + 1] + 1 : k;
}

// The SQL text laid out in lines, or null when it cannot be read.
function layoutSql(text, kind) {
  const toks = tokenize(text, kind);
  if (toks === null) return null;
  const match = matchParens(toks);
  const lines = [];
  const stack = [newFrame(0, true)];
  let cur = '';
  let fresh = true;
  let indent = 0;
  let pend = 0;
  let afterSemi = false;
  const newline = (level) => {
    if (!fresh) lines.push(cur.trimEnd());
    cur = INDENT.repeat(level);
    indent = level;
    fresh = true;
  };
  toks.forEach((tok, i) => {
    const frame = stack[stack.length - 1];
    const word = wordOf(tok);
    const comment = tok.t === 'lc' || tok.t === 'bc';
    let want = -1;
    if (afterSemi && !(tok.t === 'lc' && !tok.nl)) {
      newline(0);
      lines.push('');
      afterSemi = false;
    }
    const clause = frame.sub ? clauseOf(toks, i) : '';
    if (clause !== '') {
      want = frame.ind;
      frame.clause = clause;
      frame.cont = frame.ind;
      frame.between = false;
      frame.list = clause === 'select' && longList(toks, match, i + 1);
      frame.first = frame.list ? firstItem(toks, match, i) : -1;
      if (frame.list) frame.cont = frame.ind + 1;
    } else if (frame.sub && (word === 'and' || word === 'or') && CONDITIONS.has(frame.clause) && frame.cases === 0) {
      if (word === 'and' && frame.between) frame.between = false;
      else {
        want = frame.ind + 1;
        frame.cont = frame.ind + 1;
      }
    } else if (i === frame.first) want = frame.ind + 1;
    if (frame.sub && word === 'on' && frame.clause === 'join') frame.clause = 'on';
    if (word === 'between') frame.between = true;
    if (word === 'case') frame.cases += 1;
    if (word === 'end' && frame.cases > 0) frame.cases -= 1;
    if (tok.s === ')' && tok.t === 'p' && stack.length > 1) {
      const closing = stack.pop();
      if (closing.sub) want = closing.ind - 1;
    }
    if (want < 0 && (pend === 2 || pend === 1 && !comment || comment && tok.nl && !fresh)) want = frame.cont;
    if (pend === 2 || !comment) pend = 0;
    if (want >= 0) newline(want);
    else if (tok.sp && !fresh) cur += ' ';
    cur += tok.s;
    fresh = false;
    if (tok.t === 'lc') pend = 2;
    if (tok.t === 'p' && tok.s === '(' && match[i] >= 0) {
      const sub = ['select', 'with'].includes(wordOf(toks[i + 1]));
      stack.push(sub ? newFrame(indent + 1, true) : newFrame(indent, false));
    }
    const top = stack[stack.length - 1];
    if (tok.t === 'p' && tok.s === ',' && top.sub && (top.list || top.clause === 'with')) pend = 1;
    if (tok.t === 'p' && tok.s === ';' && stack.length === 1) {
      afterSemi = true;
      pend = 0;
      stack[0] = newFrame(0, true);
    }
  });
  if (!fresh) lines.push(cur.trimEnd());
  return lines.join('\n');
}

// The SQL text formatted, or as run when it cannot be read.
function sqlOf(text, kind) {
  return layoutSql(text, kind) ?? text;
}

// The place after the bracket that closes the one at place start (strings skipped), or -1.
function endOf(text, start) {
  let depth = 0;
  let inString = false;
  for (let i = start; i < text.length; i += 1) {
    const c = text[i];
    if (inString) {
      if (c === '\\') i += 1;
      else if (c === '"') inString = false;
    } else if (c === '"') inString = true;
    else if (c === '{' || c === '[') depth += 1;
    else if ((c === '}' || c === ']') && --depth === 0) return i + 1;
  }
  return -1;
}

// A valid JSON document laid out with two spaces per level. Every string, number and literal is copied as it is.
function printJson(src) {
  let out = '';
  let depth = 0;
  let i = 0;
  const lineBreak = () => {
    out += `\n${INDENT.repeat(depth)}`;
  };
  while (i < src.length) {
    const c = src[i];
    if (SPACE.test(c)) i += 1;
    else if (c === '"') {
      let end = i + 1;
      while (src[end] !== '"') end += src[end] === '\\' ? 2 : 1;
      out += src.slice(i, end + 1);
      i = end + 1;
    } else if (c === '{' || c === '[') {
      let k = i + 1;
      while (SPACE.test(src[k])) k += 1;
      if (src[k] === (c === '{' ? '}' : ']')) {
        out += c + src[k];
        i = k + 1;
      } else {
        out += c;
        depth += 1;
        lineBreak();
        i += 1;
      }
    } else if (c === '}' || c === ']') {
      depth -= 1;
      lineBreak();
      out += c;
      i += 1;
    } else if (c === ',') {
      out += c;
      lineBreak();
      i += 1;
    } else if (c === ':') {
      out += ': ';
      i += 1;
    } else {
      let end = i;
      while (end < src.length && !/[\s,:\]}]/.test(src[end])) end += 1;
      out += src.slice(i, end);
      i = end;
    }
  }
  return out;
}

// The text with its first JSON document (after the start of the text or white space) laid out; the text before and
// after it stays. As run when no document parses.
function jsonOf(text) {
  OPENERS.lastIndex = 0;
  for (let tries = 0; tries < MAX_TRIES; tries += 1) {
    const found = OPENERS.exec(text);
    if (found === null) break;
    const start = found.index;
    const end = start === 0 || SPACE.test(text[start - 1]) ? endOf(text, start) : -1;
    if (end < 0) continue;
    const slice = text.slice(start, end);
    try {
      JSON.parse(slice);
      return text.slice(0, start) + printJson(slice) + text.slice(end);
    } catch {
      // not a document: try the next bracket
    }
  }
  return text;
}

// The command text of a log row for the popup: { text, changed }. kind is the label of the kind: pg, my, sqlt and ms hold
// SQL; http, es and mgo may hold a JSON document; any other kind is not changed. Never throws.
export function prettyOf(text, kind) {
  try {
    const label = String(kind);
    let out = text;
    if (typeof text === 'string' && text.length <= MAX_CHARS) {
      if (SQL_KINDS.has(label)) out = sqlOf(text, label);
      else if (JSON_KINDS.has(label)) out = jsonOf(text);
    }
    return { text: out, changed: out !== text };
  } catch {
    return { text, changed: false };
  }
}
