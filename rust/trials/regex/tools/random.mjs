// Patterns and texts made at random. Each pattern comes with texts made from it, so that many match.
export const ODD = ['\n', '\r', '\u2028', '\u2029', '\u0085', '\u00a0', '\ufeff', '\u1680', '\u180e', '\u2003', '\u200b', '\u202f', '\u3000', '\t', '\v', '\f', '\0', '\x08', '\x1f', '\x7f', '😀', '\ud83d', '\ude00', '\u00e9', '\u00df', '\u1e9e', '\u017f', '\u212a', '\u0130', '\u0131', '\u03c3', '\u03c2', '\u01c5', '\u00b5', '\uffff', '\ud800', '\udfff'];
const PLAIN = [...'abcABCxyz019 _-./:=,', 'k', 'K', 's', 'S', 'i', 'I'];
const SIGNS = [...'\\^$*+?()[]{}|'];

export function oddText(r, texts) {
  let text = r.next() < 0.7 ? r.pick(texts).slice(0, 80) : '';
  for (let n = 1 + r.below(4); n > 0; n -= 1) {
    const at = r.below(text.length + 1);
    text = text.slice(0, at) + (r.next() < 0.8 ? r.pick(ODD) : r.pick(SIGNS)) + text.slice(at + r.below(2));
  }
  return text;
}

const char = (r) => (r.next() < 0.85 ? r.pick(PLAIN) : r.pick(ODD));
const unit4 = (c) => c.charCodeAt(0).toString(16).padStart(4, '0');
const escaped = (c) => (SIGNS.includes(c) || c === '/' ? `\\${c}` : c);

// A class or an escape of one character: [source, how to make a character].
export const ESCAPES = [['\\d', '019'], ['\\D', 'a -\u0660'], ['\\w', 'aZ_9'], ['\\W', ' -\u017f\u212a'], ['\\s', ' \t\u00a0\ufeff\u2028'], ['\\S', 'a\u180e\u200b'], ['.', 'a \u0085\u2028'], ['\\n', '\n'], ['\\r', '\r'], ['\\t', '\t'], ['\\v', '\v'], ['\\f', '\f'], ['\\0', '\0'], ['\\x41', 'A'], ['\\u0041', 'A'], ['\\cJ', '\n'], ['\\101', 'A'], ['\\60', '0'], ['\\8', '8'], ['\\-', '-'], ['\\/', '/'], ['\\e', 'e'], ['\\u{3}', 'u'], ['\\x4', 'x'], ['\\u004', 'u'], ['\\c', '\\'], ['\\p{L}', 'p'], ['\\a', 'a'], ['{', '{'], ['}', '}'], [']', ']'], ['{a', '{'], ['{,2}', '{'], ['{2', '{']];

export function classOf(r) {
  const parts = [];
  const made = [];
  for (let n = r.below(4) + (r.next() < 0.95 ? 1 : 0); n > 0; n -= 1) {
    const kind = r.next();
    if (kind < 0.4) { const c = char(r); parts.push(']\\^-'.includes(c) ? `\\${c}` : c); made.push(c); } else if (kind < 0.7) {
      let [a, b] = [char(r), char(r)];
      if (a.length > 1 || b.length > 1) [a, b] = ['a', 'z'];
      if (a > b && r.next() < 0.98) [a, b] = [b, a];
      parts.push(`${']\\^-'.includes(a) ? '\\' : ''}${a}-${']\\^-'.includes(b) ? '\\' : ''}${b}`);
      made.push(a, b, String.fromCharCode((a.charCodeAt(0) + b.charCodeAt(0)) >> 1));
    } else if (kind < 0.92) { const [s, m] = r.pick(ESCAPES); parts.push(s === ']' ? '\\]' : s); made.push(...m); } else { const s = r.pick(['-', '\\b', '\\B', '\\c1', '\\c_', '\\c-', '\\w-a', 'a-\\d', '^', '[', '\\-', '\\u{61}', '\\1', '\\18']); parts.push(s); made.push(...'-\b\x11a\\'); }
  }
  const not = r.next() < 0.25;
  return [`[${not ? '^' : ''}${parts.join('')}]`, () => (not || made.length === 0 ? char(r) : r.pick(made))];
}

const QUANTIFIERS = [['*', 0, 3], ['+', 1, 3], ['?', 0, 1], ['{0}', 0, 0], ['{1}', 1, 1], ['{2}', 2, 2], ['{0,2}', 0, 2], ['{1,}', 1, 3], ['{2,3}', 2, 3], ['{0,}', 0, 2], ['{00,01}', 0, 1], ['{1,6}', 1, 6], ['{6}', 6, 6], ['{0,2147483647}', 0, 2], ['{0,99999999999999999999}', 0, 2]];

function row(r, depth, state) {
  const nodes = Array.from({ length: r.below(4) + (depth > 2 ? 0 : 1) }, () => piece(r, depth, state));
  return [nodes.map(([s]) => s).join(''), () => nodes.map(([, make]) => make()).join('')];
}

function choice(r, depth, state) {
  const rows = Array.from({ length: r.next() < 0.7 ? 1 : 1 + r.below(3) }, () => row(r, depth, state));
  return [rows.map(([s]) => s).join('|'), () => r.pick(rows)[1]()];
}

function piece(r, depth, state) {
  const kind = r.next();
  let node;
  let fixed = false;
  if (kind < 0.36) { const c = char(r); const form = r.next(); node = [form < 0.06 && c.length === 1 ? `\\u${unit4(c)}` : escaped(c), () => (state.fold && r.next() < 0.5 ? (r.next() < 0.5 ? c.toUpperCase() : c.toLowerCase()) : c)]; } else if (kind < 0.5) { const [s, made] = r.pick(ESCAPES); node = [s, () => r.pick([...made])]; } else if (kind < 0.6) node = classOf(r);
  else if (kind < 0.84 && depth < 4) {
    const opener = r.pick(['(', '(', '(?:', '(?:', '(?<n>', '(?=', '(?!', '(?<=', '(?<!', '(?i:', '(?s:', '(?m:', '(?i-s:', '(?-i:', '(?im:']);
    if (opener === '(' || opener === '(?<n>') state.groups += 1;
    const name = opener === '(?<n>' && r.next() < 0.97 ? `(?<n${state.groups}>` : opener;
    const outer = state.fold;
    if (opener.startsWith('(?i')) state.fold = true;
    const [s, make] = choice(r, depth + 1, state);
    state.fold = outer;
    const looks = ['(?=', '(?!', '(?<=', '(?<!'].includes(opener);
    fixed = looks && r.next() < (opener.includes('<') ? 0.98 : 0.8);
    node = [`${name}${s})`, looks ? () => (r.next() < 0.1 ? make() : '') : make];
  } else if (kind < 0.9) { node = [r.pick(['\\b', '\\B', '^', '$']), () => (r.next() < 0.2 ? ' ' : '')]; fixed = r.next() < 0.99; } else if (kind < 0.94) node = [`\\${1 + r.below(Math.max(1, state.groups + 1))}`, () => (r.next() < 0.7 ? '' : 'a')];
  else if (kind < 0.96) node = [`\\k<n${1 + r.below(Math.max(1, state.groups))}>`, () => ''];
  else { const c = char(r); node = [escaped(c), () => c]; }
  if (fixed || r.next() < 0.62) return node;
  const [q, least, most] = r.pick(QUANTIFIERS);
  return [`${node[0]}${q}${r.next() < 0.3 ? '?' : ''}`, () => Array.from({ length: least + r.below(most - least + 1) }, () => node[1]()).join('')];
}

export function patternAndTexts(r) {
  const [source, make] = choice(r, 0, { groups: 0, fold: false });
  const texts = new Set(['']);
  for (let n = 0; n < 10; n += 1) texts.add(make().slice(0, 60));
  for (const text of [...texts].slice(0, 6)) {
    const at = r.below(text.length + 1);
    texts.add(text.slice(0, at) + char(r) + text.slice(at + r.below(2)));
  }
  return [[source], [...texts]];
}

const TOKENS = [...SIGNS, ...SIGNS, ...'ab1-,:=!<>?nkucx0 ', '(?:', '(?<', '(?<a>', '\\k<a>', '\\k', '(?=', '(?!', '(?<=', '(?<!', '(?i:', '(?-', '(?s-i:', '(?ii:', '(?-:', '{1}', '{1,', '{2,1}', '{,1}', '\\1', '\\9', '\\07', '\\08', '\\c', '\\cA', '\\x', '\\x4', '\\x41', '\\u', '\\u{', '\\u{61}', '\\u0061', '\\ud83d', '\\p{', '\\b', '\\B', '\\d', '\\w', '[^', '[]', '[^]', 'a-z', 'z-a', '\\d-', '😀', '\ud83d', '\n', '\u2028', '\u00e9', '\u{1d49c}', '(?<\\u0061>', '(?<é>', '(?<1>', '(?<$_>', '(?<😀>', '(?<\ud835\udc9c>', '&&', '--'];

// Pieces of syntax in any order: most do not compile, which is the question.
export function garbage(r) {
  const source = Array.from({ length: 1 + r.below(7) }, () => r.pick(TOKENS)).join('');
  return [[source], ['', 'a', source.slice(0, 40), 'aa1', '\ud83d', 'k<a>', 'b\\c-']];
}
