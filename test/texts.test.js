import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { isText, literals, sourceFiles } from './language-reader.js';
import { FIXED_LINES } from './language-words.js';
import { fakeProcess } from './start-helpers.js';
import { tempDir } from './temp.js';
import { main } from '../src/cli/cli.js';
import { sayText } from '../src/texts/say.js';
import { FIXED_TEXTS, STATUS_TEXTS } from '../src/texts/status.js';

// The one list of texts (src/texts/): sayText prints an entry, and here: every text of the files of a surface that is
// in the list comes from it, every entry is used, and every entry follows docs/LANGUAGE.md. The word test reads the list
// as it reads every file of src/.

const ROOT = fileURLToPath(new URL('..', import.meta.url));
const read = (file) => fs.readFileSync(path.join(ROOT, file), 'utf8');

// The files of the surface "log lines and status rows".
const SURFACE = [
  'src/log/audit.js', 'src/log/log-follow.js', 'src/log/log-format.js', 'src/log/log-read.js',
  'src/start/opening-line.js', 'src/start/start-live.js', 'src/start/start-many.js', 'src/start/start-table.js',
  'src/start/start.js', 'src/start/started.js',
  'src/server/listen-status.js', 'src/server/listener-lines.js',
];

// What these files still write themselves, by reason. This list may only shrink.
const NOT_IN_THE_LIST = {
  'a status word or a prefix with a value': [
    ['src/log/audit.js', 'exit ${}'], ['src/start/start.js', 'SKIPPED ${}'], ['src/start/start.js', 'WARN ${}'], ['src/start/start.js', '${} ${} WARN ${}'],
  ],
  'a pattern, a command or a word of code': [
    ['src/log/log-follow.js', 'not a file'],
    ['src/log/log-format.js', '{time}  {kind}  {name}  {status}  {duration}  {command}'],
    ['src/log/log-format.js', '{id}  {date} ${}'], ['src/log/log-format.js', '{id}  ${}'],
    ['src/start/start.js', 'no check'], ['src/start/start.js', 'tunnel gone'],
    ['src/server/listener-lines.js', 'claude mcp add --transport http ksproxy-${} ${} --header "Authorization: Bearer ${}"'],
  ],
  'an error of a command: a later step': [
    ['src/log/log-format.js', 'the fields are ${} and {${}}'],
    ['src/log/log-format.js', 'the pattern holds a sign that a terminal does not show as it is: ${}'],
    ['src/log/log-format.js', 'the } at character ${} has no {; write }} for a brace'],
    ['src/log/log-format.js', 'the { at character ${} has no }; write {{ for a brace'],
    ['src/log/log-format.js', 'unknown field {${}}; ${}'],
    ['src/log/log-format.js', 'the pattern has no field; ${}'],
    ['src/start/start.js', 'unknown ${} target "${}"; known ${} targets: ${}'],
    ['src/start/start.js', '--${} needs a comma-separated list of names'],
    ['src/start/start.js', '--${} names targets of one project; use it with a single --project'],
    ['src/start/start.js', 'no targets selected: use ${} or --all when not running in a terminal'],
    ['src/start/start-many.js', 'several projects need --all when not running in a terminal'],
    ['src/server/listener-lines.js', '${}: run this expose once with its output on a terminal'],
    ['src/server/listener-lines.js', '${}: cannot read ${}${}'],
    ['src/server/listener-lines.js', '--tls-cert and --tls-key cannot be used together: ${}'],
    ['src/server/listener-lines.js', 'another ksproxy expose is listening (pid ${})'],
    ['src/server/listener-lines.js', 'cannot read ${}: run expose with --new-token to replace it'],
  ],
  'a question of the picker: a later step': [
    ['src/start/start.js', 'Which ${} targets?'], ['src/start/start.js', 'Which ports for yourself?'],
    ['src/start/start.js', 'Which kinds of proxy?'],
  ],
  'a word that hides a server name on the screen and the page: a later step': [
    ['src/log/log-read.js', 'the shared connections of two tunnels'],
    ['src/log/log-read.js', 'the shared connection of its tunnel'], ['src/log/log-read.js', 'its first server'],
    ['src/log/log-read.js', 'anyone on the way to the server'], ['src/log/log-read.js', 'the host name of the server'],
  ],
};
// The number of the texts above. Lower it when the list shrinks. Never raise it to keep a text out of src/texts/.
const CEILING = 35;

const key = ([file, text]) => JSON.stringify([file, text]);

test('every text of the files of the surface comes from src/texts/, but for those listed here', () => {
  const found = new Set();
  for (const file of SURFACE) {
    for (const { text, compared } of literals(read(file), file)) {
      if (!compared && isText(text)) found.add(key([file, text]));
    }
  }
  const listed = Object.values(NOT_IN_THE_LIST).flat().map(key);
  assert.deepEqual([...found].filter((one) => !listed.includes(one)), [], 'write the text in src/texts/status.js');
  assert.deepEqual(listed.filter((one) => !found.has(one)), [], 'take the text out of the list above');
  assert.equal(listed.length, CEILING);
});

// Every call of sayText in src/: [file, the first argument as written].
function calls() {
  return sourceFiles(ROOT).filter((file) => file !== 'src/texts/say.js')
    .flatMap((file) => [...read(file).matchAll(/\bsayText\(\s*([^,)]*)/g)].map((found) => [file, found[1]]));
}

test('the name of each call is written out, is an entry, and every entry is called', () => {
  const names = [...Object.keys(STATUS_TEXTS), ...Object.keys(FIXED_TEXTS)];
  assert.equal(new Set(names).size, names.length, 'a name stands in both lists');
  const used = new Set();
  for (const [file, argument] of calls()) {
    const name = /^'([a-zA-Z]+)'$/.exec(argument)?.[1];
    assert.ok(name !== undefined && names.includes(name), `${file}: sayText(${argument}) names no entry`);
    used.add(name);
  }
  assert.deepEqual(names.filter((name) => !used.has(name)), []);
});

// What the word test cannot see, on the list alone.
function formProblems(text) {
  const problems = [];
  const first = /^\s*(\S+)/.exec(text)[1];
  if (/^[A-Z]/.test(first) && !/^[A-Z]+:?$|^Ctrl-C$/.test(first)) problems.push('a capital first letter');
  if (/\.$/.test(text)) problems.push('a full stop at the end');
  if (text.includes('`')) problems.push('a backtick: a command in a terminal stands bare');
  if (/[{}]/.test(text.replace(/\{[a-zA-Z]+(\|[^|{}]*\|[^|{}]*)?\}/g, ''))) problems.push('a brace that is no hole');
  return problems;
}

test('the form check finds each broken form, and passes a good text', () => {
  assert.deepEqual(formProblems('Web page: here'), ['a capital first letter']);
  assert.deepEqual(formProblems('it is done.'), ['a full stop at the end']);
  assert.deepEqual(formProblems('run `ksproxy start`'), ['a backtick: a command in a terminal stands bare']);
  assert.deepEqual(formProblems('a {hole and b}'), ['a brace that is no hole']);
  for (const good of ['WARN the {name}', 'Ctrl-C', '{n} {n|call|calls}; run ksproxy start', 'KIND']) {
    assert.deepEqual(formProblems(good), [], good);
  }
});

test('every entry of the list follows the forms of docs/LANGUAGE.md', () => {
  for (const [name, text] of Object.entries(STATUS_TEXTS)) assert.deepEqual(formProblems(text), [], name);
});

test('the fixed lines stay as scripts read them, and the word test leaves out the one that needs it', () => {
  assert.deepEqual(FIXED_TEXTS, {
    webLine: 'Web page: {address}   (only on this machine, ends with this start)',
    sessionFolder: 'Session folder: {path}',
    leaveRunning: 'Leave this running. Ctrl-C closes every connection.',
    connectHint: 'Connect your agent (once): {command}',
    stopSigterm: 'terminated',
  });
  assert.deepEqual(FIXED_LINES.map(({ text }) => text), [FIXED_TEXTS.webLine]);
});

test('sayText fills the holes and takes the word for one or for many', () => {
  assert.equal(sayText('summaryCalls', {
    total: 1, ok: 1, failed: 0, denied: 0,
  }), '1 call: 1 ok, 0 failed, 0 denied');
  assert.equal(sayText('summaryCalls', {
    total: 0, ok: 0, failed: 0, denied: 0,
  }), '0 calls: 0 ok, 0 failed, 0 denied');
  assert.equal(sayText('checkTimedOut', { n: 30 }), 'the check timed out after 30 seconds');
  assert.equal(sayText('reconnectOff'), 'reconnect is off: the control socket could not be opened');
  assert.equal(sayText('webStopped'), 'WARN the web page stopped');
});

test('sayText leaves braces of a value as they are', () => {
  assert.equal(sayText('from', { from: '{from}' }), 'from {from}');
});

test('sayText throws on an unknown name, a hole without a value and a value without a hole', () => {
  assert.throws(() => sayText('nothing'), /^Error: no text is named nothing$/);
  assert.throws(() => sayText('toString'), /^Error: no text is named toString$/);
  assert.throws(() => sayText('from'), /^Error: the text from needs a value for from$/);
  assert.throws(() => sayText('from', { from: 'a', to: 'b' }), /^Error: the text from has no hole to$/);
});

test('ksproxy log prints a log that 0.32.0 wrote, each old sentence as it was written', async () => {
  const state = tempDir('ks-texts-');
  fs.mkdirSync(path.join(state, 'logs'), { recursive: true });
  const old = read('test/fixtures/log-0.32.0.log');
  fs.writeFileSync(path.join(state, 'logs', 'audit.log'), old);
  const proc = fakeProcess();
  assert.equal(await main(['log'], { ...process.env, KSPROXY_STATE_DIR: state }, { process: proc }), 0);
  for (const line of old.trim().split('\n')) {
    const { message } = JSON.parse(line);
    if (message !== undefined) assert.ok(proc.stdout.text.includes(message), message);
  }
  // The word for who approved is of the reader, not of the file.
  assert.match(proc.stdout.text, /uptime {2}\(reviewer: only reads\)/);
});
