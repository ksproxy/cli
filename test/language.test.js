import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { tempDir } from './temp.js';
import {
  compareWithKnown, failingTexts, isText, literals, problems, sourceFiles,
} from './language-reader.js';
import {
  ALLOWED, BANNED, CODE_FILES, CODE_TEXTS, FROZEN,
} from './language-words.js';

// The test of docs/LANGUAGE.md: a sentence of ksproxy uses no word that the page says not to use. Today's failures are
// in test/language-known.json, and that list may only shrink.

const ROOT = fileURLToPath(new URL('..', import.meta.url));
const KNOWN = JSON.parse(fs.readFileSync(path.join(ROOT, 'test/language-known.json'), 'utf8'));
// The most entries the known list may hold. Lower it when the list shrinks. Never raise it to let a new text in.
const CEILING = 222;

test('no text of src/ or bin/ adds a word that docs/LANGUAGE.md says not to use', () => {
  assert.deepEqual(compareWithKnown(failingTexts(ROOT), KNOWN, CEILING), []);
});

// ---- the reader ---------------------------------------------------------------------------------------------------------

const texts = (source) => literals(source).map((found) => found.text);

test('the reader finds strings in both quotes, with the line of each', () => {
  assert.deepEqual(literals('const a = \'one two\';\n\nconst b = "three four";\n'), [
    { line: 1, text: 'one two', compared: false },
    { line: 3, text: 'three four', compared: false },
  ]);
});

test('the reader gives a template with its holes as ${}, and the strings inside the holes', () => {
  assert.deepEqual(texts('say(`a ${x ? \'in a hole\' : y} b`);'), ['in a hole', 'a ${} b']);
});

test('the reader follows templates inside templates and braces inside holes', () => {
  assert.deepEqual(texts('`out ${list.map((t) => { return `in ${t} side`; })} end`;'), ['in ${} side', 'out ${} end']);
});

test('the reader gives the pieces of a text joined with + one by one', () => {
  assert.deepEqual(texts('const a = \'first piece \' + name + \' second piece\';'), ['first piece ', ' second piece']);
});

test('the reader takes nothing from comments', () => {
  assert.deepEqual(texts('// it\'s "not a text"\n/* nor\n `this one` */\nconst a = \'a text\';'), ['a text']);
});

test('the reader takes nothing from a regular expression, and is not misled by a division', () => {
  assert.deepEqual(texts('const re = /["\'`\\/]+/g; const half = total / 2; const b = \'after both\';'), ['after both']);
  assert.deepEqual(texts('return /[/"]x/.test(word) ? \'yes it is\' : (a + b) / 2;'), ['yes it is']);
});

test('the reader decodes escapes as JavaScript does', () => {
  const source = String.raw`x('a \u2014 b \u{1F600} \x41 \n \' \\ end');` + "\ny('one \\\ntwo');";
  assert.deepEqual(texts(source), ['a \u2014 b \u{1F600} A \n \' \\ end', 'one two']);
});

test('the reader marks a text that is compared with what another program says', () => {
  const found = literals('a.includes(\'no such\'); b.startsWith(`is denied ${x}`); say(\'no such\');');
  assert.deepEqual(found.map((one) => one.compared), [true, true, false]);
});

test('only a text of two words or more is read: one token is a code value', () => {
  assert.equal(isText('DENIED'), false);
  assert.equal(isText(' denied '), false);
  assert.equal(isText('not allowed'), true);
  assert.equal(isText('${} ${}'), false);
});

// ---- the file list ------------------------------------------------------------------------------------------------------

function tree(files) {
  const root = tempDir('ksp-language-');
  for (const [file, content] of Object.entries(files)) {
    fs.mkdirSync(path.join(root, path.dirname(file)), { recursive: true });
    fs.writeFileSync(path.join(root, file), content);
  }
  return root;
}

test('every .js file of src/ and bin/ is read, a new one without anyone adding it', () => {
  const root = tree({
    'src/a.js': '', 'src/new/deeper/b.js': '', 'src/c.css': '', 'bin/d.js': '', 'test/e.js': '',
  });
  assert.deepEqual(sourceFiles(root), ['bin/d.js', 'src/a.js', 'src/new/deeper/b.js']);
});

test('a failing text is reported once for its file, with the words it fails on', () => {
  const root = tree({
    'bin/a.js': '',
    'src/a.js': 'say(\'this is not allowed\');\nsay(\'this is not allowed\');\nif (x.includes(\'no such thing\')) say(\'denied\');\n',
    [CODE_FILES[0].file]: 'run(\'a config file\');\n',
  });
  assert.deepEqual(failingTexts(root), [{ file: 'src/a.js', text: 'this is not allowed', words: ['refused'] }]);
});

// ---- the known list -----------------------------------------------------------------------------------------------------

const old = { file: 'src/a.js', text: 'this is not allowed' };

test('a known failing text passes', () => {
  assert.deepEqual(compareWithKnown([{ ...old, words: ['refused'] }], [old], 1), []);
});

test('a new failing text fails, also the old text in another file', () => {
  const found = compareWithKnown([{ ...old, words: ['refused'] }, { ...old, file: 'src/b.js', words: ['refused'] }], [old], 1);
  assert.deepEqual(found, ['new: src/b.js "this is not allowed": use refused (docs/LANGUAGE.md)']);
});

test('a known entry that no longer fails must leave the list', () => {
  assert.deepEqual(compareWithKnown([], [old], 1), [
    'no longer fails, take it out of test/language-known.json: src/a.js "this is not allowed"',
  ]);
});

test('more known entries than the number in the test fail', () => {
  assert.deepEqual(compareWithKnown([{ ...old, words: ['refused'] }], [old], 0), [
    'the known list has 1 entries, more than 0: reword the text instead of listing it',
  ]);
});

test('the known list holds each file and text once, and nothing else', () => {
  assert.equal(new Set(KNOWN.map((one) => JSON.stringify([one.file, one.text]))).size, KNOWN.length);
  for (const one of KNOWN) assert.deepEqual(Object.keys(one), ['file', 'text']);
});

// ---- the words, the frozen rules and the exceptions ---------------------------------------------------------------------

// One sentence for each banned word or form that must fail.
const BAD = {
  refused: ['it is not allowed', 'never allowed here', 'not permitted here', 'the call was denied', 'the token was rejected', 'it rejects that', 'a forbidden key', 'the call is blocked', 'it blocks all'],
  end: ['the call did not end', 'the session ends now', 'the login ended today', 'ending the session now'],
  stopped: ['press it to quit now', 'it was killed here', 'the call was terminated', 'it is shutting down'],
  target: ['a read only endpoint'],
  inventory: ['the config of it', 'a configuration file', 'the settings file'],
  allowlist: ['on the allow list', 'on the whitelist today'],
  folder: ['in this directory', 'the dir is gone', 'two directories here'],
  answer: ['the reply was cut', 'no response came'],
  agent: ['ask the assistant now'],
  reviewer: ['model refused it', 'model approved it'],
  user: ['ask the owner now'],
  cannot: ['unable to read it', 'it failed to start'],
  notFound: ['there is no such file'],
  needs: ['a path is needed', 'it requires a path'],
  timedOut: ['it took longer than that', 'it did not finish within 5 seconds', 'no answer in time', 'it answered in time'],
  cut: ['the rest was left out', 'the text was truncated', 'the line was shortened'],
  noAnswer: ['the service is not answering', 'the host is unreachable', 'it is not reachable'],
  variable: ['set the env var'],
  plural: ['two target(s) here', 'two process(es) here'],
  warning: ['WARNING: it is open'],
  contraction: ['it can\'t be read', 'it doesn\'t work'],
};

test('every banned word and form has a sentence here, and each sentence fails on it', () => {
  assert.deepEqual(BANNED.map((one) => one.id), Object.keys(BAD));
  for (const { id, use } of BANNED) {
    for (const sentence of BAD[id]) assert.ok(problems(sentence).includes(use), `${id}: "${sentence}" passes`);
  }
});

// One sentence for each exception, which passes only because of it.
const EXCEPTED = {
  place: 'it must end with a slash',
  endKey: 'press End to go down',
  ruleEnding: 'a rule may have an ending',
  otherSettings: 'no client configuration',
  clientWords: 'write EXIT or QUIT here',
  tlsValue: 'set "tls" to "require" now',
  browserPolicy: 'require-trusted-types-for \'script\' only',
};

test('every exception is needed for its sentence', () => {
  assert.deepEqual(ALLOWED.map((one) => one.id), Object.keys(EXCEPTED));
  for (const { id, pattern } of ALLOWED) {
    const sentence = EXCEPTED[id];
    assert.deepEqual(problems(sentence), [], `${id}: "${sentence}" fails`);
    assert.ok(BANNED.some((banned) => banned.pattern.test(sentence)), `${id}: "${sentence}" passes without the exception`);
    assert.notEqual(sentence.replace(pattern, ' '), sentence, `${id}: the exception does not match its sentence`);
  }
});

test('what is never changed is left out: status words, flags, names, codes', () => {
  const samples = [
    'DOWN ${} DENIED ${}', 'run it with --denied only', 'the event session_end came', 'exit ${} and HTTP 403 and ECONNREFUSED',
  ];
  for (const sample of samples) assert.deepEqual(problems(sample), [], sample);
  assert.deepEqual(problems('the call was denied'), ['refused'], 'the word in a sentence is not the status word');
  assert.equal(FROZEN.length, 4);
});

test('program text inside the code is left out', () => {
  assert.deepEqual(problems('case when n >= 1 then 2 end'), []);
  assert.deepEqual(problems('[ "$PPID" -gt 1 ] && kill -KILL "$PPID" ;;'), []);
});

test('every word, rule and exception gives its reason', () => {
  for (const one of [...ALLOWED, ...FROZEN, ...CODE_FILES, ...CODE_TEXTS]) assert.ok(one.reason.length > 10, String(one.pattern ?? one.file));
  for (const one of BANNED) assert.ok(one.use.length > 0, one.id);
});
