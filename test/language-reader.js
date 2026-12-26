import fs from 'node:fs';
import path from 'node:path';
import {
  ALLOWED, BANNED, CODE_FILES, CODE_TEXTS, FROZEN,
} from './language-words.js';

// What test/language.test.js reads the texts of ksproxy with. Node has no JavaScript parser to import, so this is a
// small reader that finds the strings and templates of a file and nothing else.

// A "/" starts a regular expression after these, else it divides.
const BEFORE_REGEX = /(^|[(,=:[!&|?{};+\-*%^~<>]|\b(return|typeof|case|in|of|new|delete|void|throw|yield|await|else|do))\s*$/;
// The code before a text that is compared with what another program says.
const COMPARED = /\.(includes|startsWith|endsWith|indexOf|split)\($/;
const SIMPLE_ESCAPES = {
  n: '\n', t: '\t', r: '\r', b: '\b', f: '\f', v: '\v', 0: '\0',
};

// Every string and template of a file: { line, text, compared }. A hole of a template is ${} in the text.
export function literals(source) {
  const found = [];
  let line = 1;
  let i = 0;
  // The last signs of the code before, to tell a regular expression from a division.
  let before = '';
  const step = () => {
    if (source[i] === '\n') line += 1;
    i += 1;
  };
  // The sign or signs that the escape at i, a backslash, stands for.
  const escape = () => {
    step();
    const sign = source[i];
    const hex = /^(?:u\{([0-9a-fA-F]+)\}|u([0-9a-fA-F]{4})|x([0-9a-fA-F]{2}))/.exec(source.slice(i, i + 10));
    if (hex !== null) {
      i += hex[0].length;
      return String.fromCodePoint(Number.parseInt(hex[1] ?? hex[2] ?? hex[3], 16));
    }
    step();
    if (sign === '\n') return '';
    return SIMPLE_ESCAPES[sign] ?? sign;
  };
  const comment = () => {
    if (source[i + 1] === '/') {
      while (i < source.length && source[i] !== '\n') step();
      return;
    }
    while (i < source.length && !(source[i] === '*' && source[i + 1] === '/')) step();
    step();
    step();
  };
  const regex = () => {
    step();
    let inClass = false;
    while (i < source.length && source[i] !== '\n' && (inClass || source[i] !== '/')) {
      if (source[i] === '\\') step();
      else if (source[i] === '[') inClass = true;
      else if (source[i] === ']') inClass = false;
      step();
    }
    step();
  };
  // A string or a template that opens at i with the sign quote.
  const literal = (quote) => {
    const at = line;
    const compared = COMPARED.test(before);
    let text = '';
    step();
    while (i < source.length && source[i] !== quote) {
      if (source[i] === '\\') text += escape();
      else if (quote === '`' && source[i] === '$' && source[i + 1] === '{') {
        step();
        step();
        before = '{';
        code(true);
        text += '${}';
      } else {
        text += source[i];
        step();
      }
    }
    step();
    found.push({ line: at, text, compared });
  };
  // Reads code until the end, or until the "}" that closes a hole.
  function code(inHole) {
    let depth = 0;
    while (i < source.length) {
      const sign = source[i];
      if (sign === '/' && (source[i + 1] === '/' || source[i + 1] === '*')) comment();
      else if (sign === '\'' || sign === '"' || sign === '`') {
        literal(sign);
        before = 'x';
      } else if (sign === '/' && BEFORE_REGEX.test(before)) {
        regex();
        before = 'x';
      } else {
        if (inHole && depth === 0 && sign === '}') {
          step();
          return;
        }
        if (sign === '{') depth += 1;
        if (sign === '}') depth -= 1;
        before = (before + sign).slice(-12);
        step();
      }
    }
  }
  code(false);
  return found;
}

// Only a text of more than one word is read: a single token is a code value, a flag or a name.
export const isText = (text) => /\S\s+\S/.test(text.trim()) && /[A-Za-z]{2}/.test(text);

// What a text says that it must not: the use of each banned word or form that it holds.
export function problems(text) {
  if (CODE_TEXTS.some(({ pattern }) => pattern.test(text))) return [];
  let left = text;
  for (const { pattern } of [...FROZEN, ...ALLOWED]) left = left.replace(pattern, ' ');
  return BANNED.filter(({ pattern }) => pattern.test(left)).map(({ use }) => use);
}

// Every .js file under src/ and bin/ of root, by its path from there.
export function sourceFiles(root) {
  return ['bin', 'src'].flatMap((top) => fs.readdirSync(path.join(root, top), { recursive: true })
    .filter((file) => file.endsWith('.js'))
    .map((file) => `${top}/${file.split(path.sep).join('/')}`)).sort();
}

// The texts of root that fail, each file and text once.
export function failingTexts(root) {
  const code = new Set(CODE_FILES.map(({ file }) => file));
  const failing = new Map();
  for (const file of sourceFiles(root).filter((one) => !code.has(one))) {
    for (const { text, compared } of literals(fs.readFileSync(path.join(root, file), 'utf8'))) {
      const words = compared || !isText(text) ? [] : problems(text);
      if (words.length > 0) failing.set(JSON.stringify([file, text]), { file, text, words });
    }
  }
  return [...failing.values()];
}

// What is wrong between the failing texts of today and the known list: one line for each thing, none when all is well.
export function compareWithKnown(failing, known, ceiling) {
  const key = ({ file, text }) => JSON.stringify([file, text]);
  const listed = new Set(known.map(key));
  const today = new Set(failing.map(key));
  const named = ({ file, text }) => `${file} ${JSON.stringify(text)}`;
  return [
    ...failing.filter((one) => !listed.has(key(one)))
      .map((one) => `new: ${named(one)}: use ${one.words.join(' and ')} (docs/LANGUAGE.md)`),
    ...known.filter((one) => !today.has(key(one)))
      .map((one) => `no longer fails, take it out of test/language-known.json: ${named(one)}`),
    ...(known.length > ceiling ? [`the known list has ${known.length} entries, more than ${ceiling}: reword the text instead of listing it`] : []),
  ];
}
