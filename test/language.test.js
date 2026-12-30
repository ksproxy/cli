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
  ALLOWED, BANNED, CODE_FILES, CODE_TEXTS, FIXED_ERRORS, FIXED_LINES, FROZEN, SSH_SETTING_ENTRIES,
} from './language-words.js';

// The test of docs/LANGUAGE.md: a sentence of ksproxy uses no word that the page says not to use. Today's failures are
// in test/language-known.json, and that list may only shrink.

const ROOT = fileURLToPath(new URL('..', import.meta.url));
const KNOWN = JSON.parse(fs.readFileSync(path.join(ROOT, 'test/language-known.json'), 'utf8'));
// The number of entries of the known list. Lower it when the list shrinks. Never raise it to let a new text in.
const CEILING = 3;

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
  assert.deepEqual(texts('return /"/.test(word) ? \'yes it is\' : (a + b) / 2;'), ['yes it is']);
});

test('the reader knows a regular expression after a keyword, a slash, three dots, instanceof and default', () => {
  const before = ['return', 'typeof', 'case', 'in', 'new', 'delete', 'void', 'throw', 'yield', 'await', 'else', 'do',
    'instanceof', 'export default', 'x = a /', '[...'];
  for (const code of before) assert.deepEqual(texts(`${code} /"/; say('after it');`), ['after it'], code);
});

test('the reader divides after ++, -- and a name that only ends like a keyword', () => {
  for (const code of ['a++', 'a--', 'x.return', 'obj.in', '$return', 'a$in', 'of']) {
    assert.deepEqual(texts(`n = ${code} / 2; say('after it'); m = n / 2;`), ['after it'], code);
  }
});

test('the reader skips a first line that starts with #!, and reads lines that end with CR LF', () => {
  assert.deepEqual(texts('#!/usr/bin/env node\n// it\'s here\nsay(\'a text\');'), ['a text']);
  assert.deepEqual(texts('#!/bin/it\'s\nsay(\'a text\');'), ['a text']);
  assert.deepEqual(texts('say(\'one \\\r\ntwo\');\r\nsay(`three\r\nfour`);\r\n'), ['one two', 'three\nfour']);
});

test('after the ")" of if, while or for a "/" starts a regular expression, so no text behind it is lost', () => {
  const lines = [
    String.raw`if (a) /https?:\/\//.test(b) && s('is not allowed');`,
    'if (a) /[^//]/.test(b); s(\'is not allowed\');',
    'if (a) /[/*]/.test(b); s(\'is not allowed\'); /* c */',
    'if (f(a, (b))) /x\'y z\'/.test(b); s(\'is not allowed\');',
    'while (a) /"/.test(b); s(\'is not allowed\');',
    'for (;;) /"/.test(b); s(\'is not allowed\');',
    'with (a) /"/.test(b); s(\'is not allowed\');',
    'if (a) /* c */ /"/.test(b); s(\'is not allowed\');',
    'for (const m of /"/[Symbol.matchAll](x)) s(\'is not allowed\');',
    'for await (const m of /"/[Symbol.matchAll](x)) s(\'is not allowed\');',
  ];
  for (const source of lines) assert.deepEqual(texts(source), ['is not allowed'], source);
});

test('after any other ")", and after a name such as of, a "/" divides', () => {
  for (const code of ['(a)', 'f(x)', 'x.if(a)', 'x.for(a)', 'x.while(a)', 'ñin', 'size of']) {
    assert.deepEqual(texts(`n = ${code} / 2; say('after it'); m = n / 2;`), ['after it'], code);
  }
  assert.deepEqual(texts('for (; of / 2 > n / 2;) say(\'after it\');'), ['after it']);
});

test('a private name, or a name after a dot and white space, is no keyword, so a "/" after it divides', () => {
  const codes = ['this.#default', 'this.#return', 'this.#if(a)', 'this.#while(a)', 'x. if(a)', 'x.\nfor(a)', 'x.\nreturn', 'x. default',
    'x?. in', 'x./* c */with(a)'];
  for (const code of codes) assert.deepEqual(texts(`n = ${code} / 2 + s('q r') / 2;`), ['q r'], code);
});

test('a keyword right after the ")" of if, or after three dots and white space, is still a keyword', () => {
  for (const code of ['if (a)return', 'if (a) x(); else if (b)throw', '[... typeof', '[...\nawait']) {
    assert.deepEqual(texts(`${code}/"/; say('after it');`), ['after it'], code);
  }
});

test('U+2028 and U+2029 end a line, so they end a "//" comment', () => {
  for (const sign of ['\u2028', '\u2029']) {
    assert.deepEqual(literals(`// c${sign}say('a text');`), [{ line: 2, text: 'a text', compared: false }]);
  }
});

test('"of" right after "]" or "}" in the head of a for starts no division', () => {
  for (const code of ['for (const [k]of', 'for (const {k}of']) {
    assert.deepEqual(texts(`${code}/'a b'/.x) say('after it');`), ['after it'], code);
  }
});

test('a comment keeps the two words around it apart', () => {
  for (const code of ['for (const m/* c */of /it\'s/.x)', 'else/* c */return /it\'s/.x;', 'a/**/in/it\'s/.x;']) {
    assert.deepEqual(texts(`${code} say('after it');`), ['after it'], code);
  }
});

test('a wrong read is loud: the reader throws with the file and the line', () => {
  const broken = [
    'x = {} / 2; s(\'is not allowed\'); y = 4 / 2;', // a "/" after "}" is not read
    'x = {a: 1} / 2;',
    'x = {a: 1}\n/ 2; s(\'is not allowed\'); y = 4 / 2;',
    'if (a) { b(); }\n/x/.test(c);',
    'f(a)); g();',
    'say(\'no end);\nnext();',
    'say(`no end);',
    'say(`a ${b',
    '/* no end',
    'f() { g();',
    'g(); }',
  ];
  for (const source of broken) assert.throws(() => literals(source, 'src/x.js'), /^Error: src\/x\.js:\d+: /, source);
  assert.throws(() => literals('\n\nsay(\'x);', 'src/x.js'), /src\/x\.js:3: /);
});

test('the reader decodes escapes as JavaScript does', () => {
  const source = String.raw`x('a \u2014 b \u{1F600} \x41 \n \' \\ end');` + "\ny('one \\\ntwo');";
  assert.deepEqual(texts(source), ['a \u2014 b \u{1F600} A \n \' \\ end', 'one two']);
});

test('the reader marks a text that is compared with what another program says', () => {
  const compared = [
    'a.includes(', 'a.startsWith(', 'a.endsWith(', 'a.indexOf(', 'a.lastIndexOf(', 'a.split(', 'a.has(',
    'a.includes(\n      ', 'x === ', 'x !== ', 'x == ', 'x != ', 'case ',
  ];
  for (const code of compared) {
    const source = /\(\s*$/.test(code) ? `${code}'no such');` : `${code}'no such';`;
    assert.deepEqual(literals(source).map((one) => one.compared), [true], code);
  }
  for (const code of ['say(', 'x = ', 'x >= ', 'x <= ', '() => ']) {
    assert.deepEqual(literals(`${code}'no such';`).map((one) => one.compared), [false], code);
  }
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
    'the known list has 1 entries, the number in the test is 0: reword a new text instead of listing it',
  ]);
});

test('fewer known entries than the number in the test fail, so a place that is freed is not used again', () => {
  assert.deepEqual(compareWithKnown([{ ...old, words: ['refused'] }], [old], 2), [
    'the known list has 1 entries, the number in the test is 2: lower the number',
  ]);
});

test('the known list holds each file and text once, and nothing else', () => {
  assert.equal(new Set(KNOWN.map((one) => JSON.stringify([one.file, one.text]))).size, KNOWN.length);
  for (const one of KNOWN) assert.deepEqual(Object.keys(one), ['file', 'text']);
});

// ---- the words, the frozen rules and the exceptions ---------------------------------------------------------------------

// A sentence for each alternative of each banned word or form: every one must fail.
const BAD = {
  refused: ['the allowlist is blocking command ${}', 'the rule is blocking commands', '${} calls were denied', 'it is not allowed', 'never allowed here', 'not permitted here', 'it cannot be allowed', 'it disallows that',
    'that is disallowed', 'we deny that', 'it denies that', 'the call was denied', 'denying the call',
    'it was ok, but 2 denied', 'the target is ok, ${} denied the call', 'the login is ok, but the server ${} denied it',
    'the check is ok, so the call ${} denied by the allowlist', '${} calls: ${} ok, ${} failed, ${} denied by the allowlist', '{ok} ok, {failed} failed, {denied} denied the call',
    '{a} ok, {b} failed, {c} denied', 'it will reject that',
    'the token was rejected', 'it rejects that', 'rejecting the call', 'we forbid that', 'it forbids that', 'a forbidden key',
    'forbidding that now', 'it blocks all', 'the call is blocked', 'it is blocking the call', 'it is not  allowed', 'it is not\nallowed'],
  end: ['End the session now', 'the call did not end', 'the session ends now', 'the login ended today', 'ending the session now',
    'the ending of the session', 'the connection ends in 5 seconds', 'the session ends in ${} seconds', 'the session ends in ${}', 'the session ends in ${} ms',
    'the session ends with the terminal', 'the connection is at its end', 'the session endings differ', 'the session ENDED today',
    'it ends a session', 'from the start to the end of it', '"x" is not an ending of it', 'stop it at the ending', 'the session has an ending', 'each ending closes the target'],
  stopped: ['press it to quit now', 'it quits now', 'quitting the program', 'we kill it', 'it kills that', 'it was killed here',
    'killing the program', 'terminate the call', 'it terminates the call', 'the call was terminated', 'terminating the call',
    'shut down now', 'it shuts down', 'it is shutting down'],
  target: ['a read only endpoint', 'two endpoints here'],
  inventory: ['the inventory.config is missing', 'edit ksproxy.config now', 'the "settings" of ksproxy', 'the "config" of ksproxy is wrong',
    'the ssh config of the target in the inventory', 'the client configuration of ksproxy is wrong', 'the ssh settings of ksproxy',
    'the configuration folder of it', 'the MCP client config', 'the config of it', 'a configuration file', 'the settings file'],
  allowlist: ['on the allow list', 'on the allow-list', 'on the whitelist today'],
  folder: ['in this directory', 'two directories here', 'a subdirectory here', 'a sub-directory here', 'the dir is gone', 'two dirs here'],
  answer: ['the reply was cut', 'two replies came', 'it replied late', 'replying to it', 'no response came', 'two responses came',
    'it may respond late', 'it responds late', 'it responded late', 'responding to it'],
  agent: ['ask the assistant now'],
  reviewer: ['model refused it', 'model approved it', 'model only here'],
  user: ['ask the owner now'],
  cannot: ['unable to read it', 'it fails to start', 'it failed to start', 'did it fail to start'],
  notFound: ['there is no such file'],
  needs: ['a path is needed', 'two are needed', 'it was needed', 'they were needed', 'it may be needed', 'a path is required',
    'it requires a path'],
  timedOut: ['it may take longer than that', 'it takes longer than that', 'it took longer than that',
    'it did not finish within 5 seconds', 'init did not finish in ${} seconds', 'no answer in time', 'it answered in time',
    'no answer on port ${} in time'],
  cut: ['the rest was left out', 'two were left out', 'the text was truncated', 'the line was shortened'],
  noAnswer: ['the service is not answering', 'the host is unreachable', 'it is not reachable'],
  variable: ['set the env var', 'set two env vars'],
  plural: ['two target(s) here', 'two process(es) here'],
  warning: ['WARNING: it is open', 'Warning: it is open', 'note: WARNING: it is open'],
  contraction: ['what\'s new', 'let\'s go', 'I\'m here', 'he\'s here', 'she\'s here', 'here\'s one', 'who\'s that', 'where\'s it', 'how\'s that', 'you\'d see', 'it can\'t be read', 'it doesn\'t work', 'it didn\'t work', 'it couldn\'t work', 'it won’t work',
    'they\'re here', 'we\'ll see', 'we\'ve seen', 'it\'s here', 'that\'s all', 'there\'s none'],
  pick: ['pick a target', 'the targets you pick', 'it picks one', 'it was picked', 'picking a target'],
  hasTo: ['it has to be a text', 'they have to be texts'],
  display: ['it can display that', 'it displays that', 'it was displayed', 'displaying the log', 'Display the log'],
  redacted: ['the value is redacted'],
  alive: ['the target is alive'],
  workspace: ['one workspace here', 'two workspaces here'],
  dash: ['no session — run it'],
};

test('every banned word and form has sentences here, and each sentence fails on it', () => {
  assert.deepEqual(BANNED.map((one) => one.id), Object.keys(BAD));
  for (const { id, use } of BANNED) {
    for (const sentence of BAD[id]) assert.ok(problems(sentence).includes(use), `${id}: ${JSON.stringify(sentence)} passes`);
  }
});

// Sentences for each alternative of each exception: every one passes only because of it.
const EXCEPTED = {
  place: ['only at the end of it', 'only at the very end', 'no space at its ends', 'it ends with a space', 'it starts or ends with a slash',
    'they end with APPLY BATCH', 'it may not end with "-"', 'it may not end with \'x\'', 'it ends with `x`',
    'a path that ends in ${}', 'it may end in +body', 'it must end in CRLF', 'it ends in `_search`', 'it ends in "x"',
    'it ends in \'x\'', 'a path under queues that ends in get', 'the end of the batch', 'no end of input here', 'at end of line',
    'the end of a stream', 'the end of each stream', 'it ends the name at the first one', 'so its end is not shown', 'with no end part', 'it holds a line end', 'the client ends a statement there'],
  ruleEnding: ['a rule takes no ending', 'a rule with no ending', 'with an ending, such as +x',
    'an ending is written so', '"x" is not an ending of a rule', 'one ending +key:${} here'],
  shellKill: ['run kill -KILL "$PPID" here'],
  kubeconfigKind: ['kind: Config'],
  configPath: ['users[${}].user.auth-provider.config is relative'],
  quotedSetting: ['the "config" command', 'verb "config" unavailable'],
  otherSettings: ['no client configuration', 'with a client configuration file', 'the server and the client configuration',
    'the server or the client configuration', 'the server address and the client configuration',
    'the ksproxy configuration folder', 'changing cluster settings', 'the secure settings', 'the query settings', 'users and global settings', 'a file, a configuration or a property'],
  codeWords: ['write EXIT or QUIT here', 'a KILL here', 'DATA or INDEX DIRECTORY here', 'CONFIG GET ${}', 'CLIENT REPLY ${}'],
  pastePrompt: ['or paste here the address the browser ended on (hidden): '],
  redisBlocking: ['blocking command'],
  quitKey: [' ↑↓ select  ? more  q quit', ' ↑↓  v view  ? more  q quit'],
};

test('every exception is needed for each of its sentences', () => {
  assert.deepEqual(ALLOWED.map((one) => one.id), Object.keys(EXCEPTED));
  for (const { id, pattern } of ALLOWED) {
    for (const sentence of EXCEPTED[id]) {
      assert.deepEqual(problems(sentence), [], `${id}: ${JSON.stringify(sentence)} fails`);
      assert.ok(BANNED.some((banned) => banned.pattern.test(sentence)), `${id}: "${sentence}" passes without the exception`);
      assert.notEqual(sentence.replace(pattern, ' '), sentence, `${id}: the exception does not match "${sentence}"`);
    }
  }
});

test('the entries that name the settings of ssh are left out in their own file only, word for word', () => {
  for (const { file, text, reason } of SSH_SETTING_ENTRIES) {
    assert.ok(reason.length > 10, text);
    assert.ok(literals(fs.readFileSync(path.join(ROOT, file), 'utf8'), file).some((one) => one.text === text), `${file}: ${text}`);
    assert.deepEqual(problems(text), ['inventory, for the file of ksproxy'], text);
    const root = tree({ 'bin/a.js': '', 'src/a.js': `say(${JSON.stringify(text)});`, [file]: `say(${JSON.stringify(`x: ${text}`)});` });
    assert.deepEqual(failingTexts(root).map((one) => one.file), ['src/a.js', file], text);
  }
  // Neither "for other" nor "to {max}" lets the words through in another text.
  for (const other of ['for other ssh settings write it again', 'a list of 1 to {max} ssh settings']) assert.notDeepEqual(problems(other), [], other);
});

test('the word beside the key q passes at the end of a keys bar only', () => {
  for (const sample of ['press q quit the program', '? more  q quit the program', 'press q quit', 'q quit', 'more q quit']) {
    assert.notDeepEqual(problems(sample), [], sample);
  }
});

test('an exception takes out its own words only, not the whole text', () => {
  assert.deepEqual(problems('kill -KILL "$PPID" was not allowed'), ['refused']);
  assert.deepEqual(problems('a back-end of it'), [], 'a word joined by a hyphen is another word');
  assert.deepEqual(problems('the client kafka-log-dirs here'), [], 'the name of a program is not the word');
});

const STATUS = ['OPENING', 'UP', 'DOWN', 'SKIPPED', 'WARN', 'REVIEW', 'REOPEN', 'STARTED', 'READY', 'EXPOSED', 'CLOSING', 'CLOSED',
  'OPEN', 'LIST', 'DENIED', 'ERROR', 'TIMEOUT', 'OK', 'FAIL', 'REFUSED', 'ALLOWED', 'NOT ON THE ALLOWLIST'];

test('what is never changed is left out: status words, flags, names, codes', () => {
  assert.equal(FROZEN.length, 5);
  assert.deepEqual(problems('${} calls: ${} ok, ${} failed, ${} denied'), [], 'the count of the DENIED calls in a summary');
  assert.deepEqual(problems('3 calls: 2 ok, 0 failed, 1 denied'), []);
  assert.deepEqual(problems('{total} {total|call|calls}: {ok} ok, {failed} failed, {denied} denied'), [], 'the named holes of the list');
  const [status] = FROZEN;
  for (const word of STATUS) assert.equal(`a ${word} b`.replace(status.pattern, ''), 'a  b', word);
  const samples = [
    'DOWN ${} DENIED ${}', 'run it with --denied only', 'the event session_end came', 'exit ${} and exit -1 came',
    'HTTP 403 and HTTP ${} came', 'ECONNREFUSED EADDRINUSE ENOENT came', 'ERR_SSL_WRONG_VERSION_NUMBER came here',
  ];
  for (const sample of samples) assert.deepEqual(problems(sample), [], sample);
  // A code holds no banned word today, so each is shown to be taken out.
  const codes = ['exit ${}', 'exit 1', 'exit -1', 'HTTP ${}', 'HTTP 404', 'ERR_SSL_WRONG', ...[
    'ADDRINUSE', 'ADDRNOTAVAIL', 'AFNOSUPPORT', 'NOENT', 'NOTDIR', 'ACCES', 'PERM', 'ROFS', 'EXIST', 'SRCH', 'LOOP',
    'CONNREFUSED', 'CONNRESET', 'TIMEDOUT', 'HOSTUNREACH', 'NETUNREACH', 'PIPE',
  ].map((name) => `E${name}`)];
  for (const code of codes) assert.equal(`a ${code} b`.replace(FROZEN[3].pattern, ''), 'a  b', code);
  assert.deepEqual(problems('the call was denied'), ['refused'], 'the word in a sentence is not the status word');
  assert.deepEqual(problems('the call ENDED here'), ['closed or stopped, not "end"'], 'a word in capitals that starts with E is no code');
  assert.equal(problems('it was--denied').length, 1, 'two dashes inside a word are no flag');
});

test('an error text that a program receives from the web page is left out, in its own file only', () => {
  const root = tempDir('ks-words-');
  fs.mkdirSync(path.join(root, 'bin'));
  fs.mkdirSync(path.join(root, 'src', 'web'), { recursive: true });
  for (const file of ['server.js', 'other.js']) fs.writeFileSync(path.join(root, 'src', 'web', file), "send({ error: 'not allowed' });\n");
  assert.deepEqual(failingTexts(root), [{ file: 'src/web/other.js', text: 'not allowed', words: ['refused'] }]);
  for (const one of FIXED_ERRORS) assert.ok(one.reason.length > 10, one.text);
});

test('a line that scripts wait for is left out, the whole line only', () => {
  const [{ text }] = FIXED_LINES;
  assert.deepEqual(problems(text), []);
  assert.deepEqual(problems(`${text} now`), ['closed or stopped, not "end"']);
  assert.deepEqual(problems('it ends with this start'), ['closed or stopped, not "end"']);
});

test('program text inside the code is left out', () => {
  assert.deepEqual(problems('case when n >= 1 then 2 end'), []);
  assert.deepEqual(problems('to_char(case when n then 1 end)'), []);
  assert.deepEqual(problems('(select level + ${} n from dual connect by level <= case when 1 then 2 end)'), []);
});

test('every word, rule and exception gives its reason', () => {
  for (const one of [...ALLOWED, ...FROZEN, ...CODE_FILES, ...CODE_TEXTS, ...FIXED_LINES]) assert.ok(one.reason.length > 10, String(one.pattern ?? one.file));
  for (const one of BANNED) assert.ok(one.use.length > 0, one.id);
});
