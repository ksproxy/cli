import fs from 'node:fs';
import path from 'node:path';
import {
  ALLOWED, BANNED, CODE_FILES, CODE_TEXTS, FIXED_ERRORS, FIXED_LINES, FROZEN, SSH_SETTING_ENTRIES,
} from './language-words.js';

// What test/language.test.js reads the texts of ksproxy with. Node has no JavaScript parser to import, so this is a
// small reader that finds the strings and templates of a file and nothing else.

// No keyword or word of control: a part of a longer name, a private name, or a name after one dot and white space.
const NOT_NAMED = String.raw`(?<![\p{ID_Continue}$#])(?<!(?<!\.\.)\. ?)`;
// A "/" starts a regular expression after these, else it divides. "@" marks the ")" of if, while, for or with.
const BEFORE_REGEX = new RegExp(String.raw`(^|[(,=:[!&|?{;+\-*/%^~<>@]|\.\.\.|${NOT_NAMED}(return|typeof|case|in|new|delete|void|throw|yield|await|else|do|instanceof|default))\s*$`, 'u');
// After a "}" a "/" may be either, so the reader does not guess.
const AFTER_BLOCK = /\}\s*$/;
// The code before a "(" of which the ")" is followed by a statement.
const CONTROL = new RegExp(String.raw`${NOT_NAMED}(if|while|with|for( await)?)\s*$`, 'u');
// "of" starts no division in the head of a for: after a name, or after the names it takes apart.
const AFTER_OF = /([\p{ID_Continue}$]\s+|[\]}]\s*)of\s*$/u;
// "++" and "--" are followed by a division, though "+" and "-" are not.
const AFTER_STEP = /(\+\+|--)\s*$/;
// The code before a text that is compared with another one, so it is what another program says.
const COMPARED = /(\.(includes|startsWith|endsWith|indexOf|lastIndexOf|split|has)\(|[=!]==?|(?<![\w$.])case)\s*$/;
// The signs that end a line, and with it a "//" comment.
const LINE_END = /[\n\u2028\u2029]/;
const SIMPLE_ESCAPES = {
  n: '\n', t: '\t', r: '\r', b: '\b', f: '\f', v: '\v', 0: '\0',
};

// Every string and template of a file: { line, text, compared }. A hole of a template is ${} in the text. It is not a
// parser: where it cannot follow the code, a "/" after "}" among them, it throws with file and the line.
export function literals(code, file = 'source') {
  // A template and a continued line read CR LF as one line break.
  const source = code.replace(/\r\n?/g, '\n');
  const found = [];
  let line = 1;
  let i = 0;
  // The last signs of the code before, each run of white space as one, to tell what a "/" or a text is.
  let before = '';
  const lost = (why, at = line) => new Error(`${file}:${at}: the reader lost its place: ${why}`);
  const step = () => {
    if (LINE_END.test(source[i])) line += 1;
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
  const toLineEnd = () => {
    while (i < source.length && !LINE_END.test(source[i])) step();
  };
  const comment = () => {
    if (source[i + 1] === '/') {
      toLineEnd();
      return;
    }
    const at = line;
    while (!(source[i] === '*' && source[i + 1] === '/')) {
      if (i >= source.length) throw lost('a comment does not close', at);
      step();
    }
    step();
    step();
  };
  const regex = () => {
    step();
    let inClass = false;
    while (inClass || source[i] !== '/') {
      if (i >= source.length || source[i] === '\n') throw lost('a regular expression does not close on its line');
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
    while (source[i] !== quote) {
      if (i >= source.length || (quote !== '`' && source[i] === '\n')) throw lost('a text does not close', at);
      if (source[i] === '\\') text += escape();
      else if (quote === '`' && source[i] === '$' && source[i + 1] === '{') {
        step();
        step();
        before = '{';
        read(true);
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
  function read(inHole) {
    let depth = 0;
    // For each "(" that is open, the word of control before it, or ''.
    const parens = [];
    while (i < source.length) {
      const sign = source[i];
      if (sign === '/' && (source[i + 1] === '/' || source[i + 1] === '*')) {
        comment();
        // A comment keeps the words around it apart, as a space does.
        if (!before.endsWith(' ')) before += ' ';
      }
      else if (sign === '\'' || sign === '"' || sign === '`') {
        literal(sign);
        before = 'x';
      } else if (sign === '/' && AFTER_BLOCK.test(before)) {
        throw lost('a "/" after "}" is not read');
      } else if (sign === '/' && !AFTER_STEP.test(before)
        && (BEFORE_REGEX.test(before) || (parens.at(-1)?.startsWith('for') && AFTER_OF.test(before)))) {
        regex();
        before = 'x';
      } else {
        if (sign === '}' && depth === 0) {
          if (!inHole) throw lost('a "}" closes nothing');
          step();
          return;
        }
        if (sign === '{') depth += 1;
        if (sign === '}') depth -= 1;
        if (sign === '(') parens.push(CONTROL.exec(before)?.[1] ?? '');
        let mark = '';
        if (sign === ')') {
          if (parens.length === 0) throw lost('a ")" closes nothing');
          if (parens.pop() !== '') mark = '@';
        }
        if (!/\s/.test(sign)) before = (before + sign + mark).slice(-24);
        else if (!before.endsWith(' ')) before += ' ';
        step();
      }
    }
    if (inHole || depth !== 0) throw lost('a "{" does not close');
  }
  if (source.startsWith('#!')) toLineEnd();
  read(false);
  return found;
}

// Only a text of more than one word is read: a single token is a code value, a flag or a name.
export const isText = (text) => /\S\s+\S/.test(text.trim()) && /[A-Za-z]{2}/.test(text);

// What a text says that it must not: the use of each banned word or form that it holds.
export function problems(text) {
  if (CODE_TEXTS.some(({ pattern }) => pattern.test(text)) || FIXED_LINES.some((line) => line.text === text)) return [];
  let left = text.replace(/\s+/g, ' ');
  for (const { pattern } of [...ALLOWED, ...FROZEN]) left = left.replace(pattern, ' ');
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
    for (const { text, compared } of literals(fs.readFileSync(path.join(root, file), 'utf8'), file)) {
      const fixed = [...FIXED_ERRORS, ...SSH_SETTING_ENTRIES].some((one) => one.file === file && one.text === text);
      const words = compared || fixed || !isText(text) ? [] : problems(text);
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
    ...(known.length === ceiling ? [] : [`the known list has ${known.length} entries, the number in the test is ${ceiling}: ${
      known.length > ceiling ? 'reword a new text instead of listing it' : 'lower the number'}`]),
  ];
}
