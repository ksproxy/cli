import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { isText, literals, sourceFiles } from './language-reader.js';
import { FIXED_ERRORS, FIXED_LINES } from './language-words.js';
import { fakeProcess } from './start-helpers.js';
import { tempDir } from './temp.js';
import { main } from '../src/cli/cli.js';
import { hideRoute } from '../src/ports/portforward.js';
import { feedTally, newTally } from '../src/web/tally.js';
import { sayText, TEXTS } from '../src/texts/say.js';
import { CLI_LABELS, CLI_TEXTS } from '../src/texts/cli.js';
import { DOCTOR_TEXTS } from '../src/texts/doctor.js';
import { HELP_TEXTS } from '../src/texts/help.js';
import { SCREEN_LABELS, SCREEN_TEXTS } from '../src/texts/screen.js';
import { VALIDATE_TEXTS } from '../src/texts/validate.js';
import { FIXED_TEXTS, STATUS_TEXTS } from '../src/texts/status.js';
import { INVENTORY_FIXED, INVENTORY_TEXTS } from '../src/texts/inventory.js';
import { VALUE_TEXTS } from '../src/texts/values.js';

// The one list of texts (src/texts/): sayText prints an entry, and here: every text of the files of a surface that is
// in the list comes from it, every entry is used, and every entry follows docs/LANGUAGE.md. The word test reads the list
// as it reads every file of src/.

const ROOT = fileURLToPath(new URL('..', import.meta.url));
const read = (file) => fs.readFileSync(path.join(ROOT, file), 'utf8');

// The files of the surfaces "log lines and status rows", "the screen of start --interactive", "doctor and validate", the
// errors and outputs of the commands (cli.js, expose and its list, secrets and the store, portforward, reconnect and the
// pickers) and the server side of the web page. The files that the browser loads are held by test/web-page-safety.test.js.
// The help page is a list of its own, src/texts/help.js, which src/cli/cli.js prints.
const SURFACE = [
  'src/start/screen/boxes.js', 'src/start/screen/connect.js', 'src/start/screen/index.js', 'src/start/screen/install-icons.js',
  'src/start/screen/keys.js', 'src/start/screen/places.js', 'src/start/screen/state.js', 'src/start/screen/view.js',
  'src/log/audit.js', 'src/log/log-follow.js', 'src/log/log-format.js', 'src/log/log-read.js',
  'src/start/opening-line.js', 'src/start/start-live.js', 'src/start/start-many.js', 'src/start/start-table.js',
  'src/start/start.js', 'src/start/started.js',
  'src/server/listen-status.js', 'src/server/listener-lines.js', 'src/server/token.js',
  'src/ports/owner-ports.js', 'src/kinds/kubernetes/routes.js',
  'src/cli/doctor.js', 'src/cli/validate.js', 'src/kinds/engines/doctor.js',
  'src/cli/cli.js', 'src/cli/expose-cli.js', 'src/server/expose.js',
  'src/secrets/secrets-cli.js', 'src/secrets/vault-access.js', 'src/cli/portforward-cli.js', 'src/cli/reconnect-cli.js',
  'src/inventory/select.js', 'src/cli/terminal.js',
  // The server side of the web page: its words for the page are those of src/web/page/words.js.
  'src/web/process.js', 'src/web/project-lines.js',
  'src/inventory/projects.js', 'src/inventory/inventory-access.js', 'src/inventory/trust.js', 'src/inventory/raw-inventory.js',
];

// What these files still write themselves, by reason. This list may only shrink.
const NOT_IN_THE_LIST = {
  'a status word or a prefix with a value': [
    ['src/kinds/kubernetes/routes.js', 'WARN ${}'], ['src/ports/owner-ports.js', 'SKIPPED ${}'],
    ['src/log/audit.js', 'exit ${}'], ['src/start/start.js', 'SKIPPED ${}'], ['src/start/start.js', 'WARN ${}'], ['src/start/start.js', '${} ${} WARN ${}'],
  ],
  'a pattern, a command or a word of code': [
    ['src/log/log-follow.js', 'not a file'],
    ['src/log/log-format.js', '{time}  {kind}  {name}  {status}  {duration}  {command}'],
    ['src/log/log-format.js', '{id}  {date} ${}'], ['src/log/log-format.js', '{id}  ${}'],
    ['src/ports/owner-ports.js', 'listen EADDRINUSE: address already in use 127.0.0.1:${}'],
    ['src/start/start.js', 'no check'], ['src/start/start.js', 'tunnel gone'],
    ['src/server/listener-lines.js', 'claude mcp add --transport http ksproxy-${} ${} --header "Authorization: Bearer ${}"'],
  ],
};
// The number of the texts above. Lower it when the list shrinks. Never raise it to keep a text out of src/texts/.
const CEILING = 14;

const key = ([file, text]) => JSON.stringify([file, text]);

test('every text of the files of the surface comes from src/texts/, but for those listed here', () => {
  const found = new Set();
  for (const file of SURFACE) {
    for (const { text, compared } of literals(read(file), file)) {
      if (!compared && isText(text)) found.add(key([file, text]));
    }
  }
  const listed = Object.values(NOT_IN_THE_LIST).flat().map(key);
  assert.deepEqual([...found].filter((one) => !listed.includes(one)), [], 'write the text in a list of src/texts/');
  assert.deepEqual(listed.filter((one) => !found.has(one)), [], 'take the text out of the list above');
  assert.equal(listed.length, CEILING);
});

// Each way that a file uses sayText against the check: it is imported under its own name, and every other place that names it
// is a call with a name written out. A second name, or the function in a variable, would hide a call.
function uses(source) {
  const imports = [...source.matchAll(/^import\b[^;]*?texts\/say\.js';$/gm)].map((found) => found[0]);
  const problems = imports.filter((line) => !/^import \{ (sayText|sayText, TEXTS) \} from /.test(line));
  const rest = imports.reduce((text, line) => text.replace(line, ''), source).replace(/^\s*\/\/.*$/gm, '');
  const names = [];
  for (const found of rest.matchAll(/\bsayText\b(\(\s*'([a-zA-Z]+)'\s*[,)])?/g)) {
    if (found[2] === undefined) problems.push(rest.slice(found.index, found.index + 30));
    else names.push(found[2]);
  }
  return { problems, names };
}

test('the check of the calls finds a second name, a variable and a name that is not written out', () => {
  const bad = [
    'import { sayText as s } from \'../texts/say.js\';\ns(\'from\');',
    'import * as texts from \'../texts/say.js\';',
    'const s = sayText;',
    'sayText(name);',
    'sayText(on ? \'a\' : \'b\');',
    'names.map(sayText);',
  ];
  for (const source of bad) assert.equal(uses(source).problems.length, 1, source);
  const good = 'import { sayText } from \'../texts/say.js\';\n// sayText prints it\nsayText(\'from\', { from });';
  assert.deepEqual(uses(good), { problems: [], names: ['from'] });
});

test('the name of each call is written out, is an entry, and every entry is called', () => {
  const names = [STATUS_TEXTS, FIXED_TEXTS, SCREEN_TEXTS, SCREEN_LABELS, DOCTOR_TEXTS, VALIDATE_TEXTS, HELP_TEXTS, CLI_TEXTS, CLI_LABELS, INVENTORY_FIXED, INVENTORY_TEXTS, VALUE_TEXTS].flatMap((list) => Object.keys(list));
  assert.equal(new Set(names).size, names.length, 'a name stands in two lists');
  const used = new Set();
  for (const file of sourceFiles(ROOT).filter((one) => one !== 'src/texts/say.js')) {
    const found = uses(read(file));
    assert.deepEqual(found.problems, [], file);
    for (const name of found.names) {
      assert.ok(names.includes(name), `${file}: no entry is named ${name}`);
      used.add(name);
    }
  }
  assert.deepEqual(names.filter((name) => !used.has(name)), []);
});

test('the lists of the texts cannot be changed', () => {
  for (const list of [STATUS_TEXTS, FIXED_TEXTS, SCREEN_TEXTS, SCREEN_LABELS, DOCTOR_TEXTS, VALIDATE_TEXTS, HELP_TEXTS, CLI_TEXTS, CLI_LABELS, INVENTORY_FIXED, INVENTORY_TEXTS, VALUE_TEXTS, TEXTS]) {
    assert.ok(Object.isFrozen(list));
  }
});

// The refusals of the rules of an inventory, which a later step moves to src/texts/: each by its file and the start of
// what it throws. This list may only shrink.
const RULE_REFUSALS = [
  ['src/inventory/checks.js', '`${where}: allow'], ['src/inventory/checks.js', '`${where}: allow'], ['src/inventory/checks.js', '`${where}: allow'],
  ['src/inventory/checks.js', '`${where}: block'], ['src/inventory/checks.js', '`${where}: block'],
  ['src/kinds/engines/http-block.js', '`${at}: ${NO_E'], ['src/kinds/engines/http-block.js', '`${at}: ${prob'],
  ['src/kinds/engines/http-service.js', '`${where}: allow'], ['src/kinds/http/index.js', '`${where}: allow'],
  ['src/kinds/engines/sql-service.js', '`${where}: allow'], ['src/kinds/engines/sql-service.js', '`${where}: block'],
  ['src/kinds/mongodb/index.js', '`${where}: allow'], ['src/kinds/mongodb/index.js', '`${where}: block'],
  ['src/kinds/mcp/rules.js', '`${at}: regex('], ['src/kinds/mcp/rules.js', '`${at}: the reg'], ['src/kinds/mcp/rules.js', '`${at}: the reg'],
  ['src/kinds/mcp/rules.js', '`${at}: ${probl'], ['src/kinds/mcp/rules.js', '`${at}: tool: m'],
  ['src/kinds/mcp/rules.js', '`${where}: allow'], ['src/kinds/mcp/rules.js', '`${where}: block'],
];

// The place after the ")" that closes the "(" at from, past the texts between them.
function closing(source, from) {
  let depth = 0;
  for (let at = from; at < source.length; at += 1) {
    const sign = source[at];
    if (sign === '\'' || sign === '"' || sign === '`') {
      for (at += 1; at < source.length && source[at] !== sign; at += 1) if (source[at] === '\\') at += 1;
    } else if (sign === '(') depth += 1;
    else if (sign === ')') {
      depth -= 1;
      if (depth === 0) return at + 1;
    }
  }
  return source.length;
}

// The start of what each new InventoryError of source is given, when that is not one call of sayText and nothing else.
function otherRefusals(source) {
  return [...source.matchAll(/\bnew InventoryError\s*\(/g)].flatMap((match) => {
    const given = source.slice(match.index + match[0].length);
    const call = /^\s*sayText\s*\(/.exec(given);
    if (call !== null && /^\s*,?\s*\)/.test(given.slice(closing(given, call[0].length - 1)))) return [];
    return [given.slice(0, 14)];
  });
}

test('the check of the refusals finds a space before "(", a joined text and another maker of words', () => {
  const bad = [
    'new InventoryError (\'x\');', 'new InventoryError\n(`x`);', 'new InventoryError(sayText(\'a\') + \' more\');',
    'new InventoryError(sayText(\'a\', { b: f(\')\') }) + tail);', 'new InventoryError(said(where));', 'new InventoryError(sayText(\'a\') || \'x\');',
  ];
  for (const source of bad) assert.equal(otherRefusals(source).length, 1, source);
  const good = 'new InventoryError(sayText(\'a\'));\nnew InventoryError (sayText(\'a\', {\n  b: f(\')\'),\n}));\nnew InventoryError(\n  sayText(\'a\'),\n);';
  assert.deepEqual(otherRefusals(good), []);
});

// What it cannot see: the words that fill a hole (a problem that another function words, such as the message of a rule
// or of the reader of a command), a plain Error whose message a refusal takes, a refusal made under another name than
// new InventoryError, and a message that is changed after it was made.
test('every InventoryError that src/ throws gets its words from sayText', () => {
  const found = sourceFiles(ROOT).flatMap((file) => otherRefusals(read(file)).map((given) => [file, given]));
  const sorted = (list) => list.map((one) => JSON.stringify([one[0], one[1].slice(0, 14)])).sort();
  assert.deepEqual(sorted(found), sorted(RULE_REFUSALS));
});

test('no refusal of a value says "may not" or "unknown key"', () => {
  for (const [name, text] of Object.entries(VALUE_TEXTS)) assert.doesNotMatch(text, /\bmay not\b|\bunknown key\b/, name);
});

// What the word test cannot see, on the list alone.
function formProblems(text) {
  const problems = [];
  const first = /^\s*(?:(?:WARN|note:|error:|ksproxy:|\[[a-z]+\]) +)?(\S+)/.exec(text)[1];
  if (/^[A-Z]/.test(first) && !/^[A-Z]+:?$|^Ctrl-C$/.test(first)) problems.push('a capital first letter');
  if (/\.$/.test(text)) problems.push('a full stop at the end');
  if (text.includes('`')) problems.push('a backtick: a command in a terminal stands bare');
  if (/[{}]/.test(text.replace(/\{[a-zA-Z]+(\|[^|{}]*\|[^|{}]*)?\}/g, ''))) problems.push('a brace that is no hole');
  return problems;
}

test('the form check finds each broken form, and passes a good text', () => {
  assert.deepEqual(formProblems('Web page: here'), ['a capital first letter']);
  for (const prefix of ['WARN ', 'note: ', 'error: ', 'ksproxy: ', '[listen] ']) {
    assert.deepEqual(formProblems(`${prefix}No log yet`), ['a capital first letter'], prefix);
  }
  assert.deepEqual(formProblems('it is done.'), ['a full stop at the end']);
  assert.deepEqual(formProblems('run `ksproxy start`'), ['a backtick: a command in a terminal stands bare']);
  assert.deepEqual(formProblems('a {hole and b}'), ['a brace that is no hole']);
  for (const good of ['WARN the {name}', 'Ctrl-C', '{n} {n|call|calls}; run ksproxy start', 'KIND']) {
    assert.deepEqual(formProblems(good), [], good);
  }
});

test('every entry of the list follows the forms of docs/LANGUAGE.md', () => {
  const lists = {
    ...STATUS_TEXTS, ...SCREEN_TEXTS, ...DOCTOR_TEXTS, ...VALIDATE_TEXTS, ...CLI_TEXTS, ...INVENTORY_TEXTS, ...VALUE_TEXTS,
  };
  for (const [name, text] of Object.entries(lists)) assert.deepEqual(formProblems(text), [], name);
});

// The page of --help is a long text: it has sentences, capitals and full stops, so only its holes are checked. The
// usage lines are messages, and follow every form.
test('the help page has only holes between braces, and each usage line follows the forms', () => {
  const { usage: page, ...messages } = HELP_TEXTS;
  assert.deepEqual(formProblems(page).filter((problem) => problem === 'a brace that is no hole'), []);
  assert.deepEqual(Object.keys(messages), ['usageCheck', 'usageToken', 'usageSecrets', 'usageReconnect']);
  for (const [name, text] of Object.entries(messages)) assert.deepEqual(formProblems(text), [], name);
});

test('a title of a picker starts with a capital, and follows the other forms', () => {
  for (const [name, text] of Object.entries(CLI_LABELS)) assert.deepEqual(formProblems(text), ['a capital first letter'], name);
});

// The name of a secret stands bare, like in the fixed line remembered NAME, in these entries only (docs/LANGUAGE.md).
const SECRET_NAME_BARE = [
  'secretLoginListed', 'secretNotRemembered', 'secretForgot', 'storeValueUnreadableReplace', 'storeLoginUnreadable', 'storeValueUnreadable',
];

test('the name of a secret stands bare only in the entries of secrets and of the store that are named here', () => {
  const bare = Object.entries(CLI_TEXTS)
    .filter(([name, text]) => /^(secret|store)/.test(name) && /(?<!")\{name\}/.test(text))
    .map(([name]) => name);
  assert.deepEqual(bare, SECRET_NAME_BARE);
});

test('a title or a heading of the screen may start with a capital, and follows the other forms', () => {
  // Those that do are named here: a sentence does not belong in SCREEN_LABELS.
  const capital = Object.values(SCREEN_LABELS).filter((text) => formProblems(text).includes('a capital first letter'));
  assert.deepEqual(capital, ['Connect an agent', 'Web page:', 'This machine:', 'Other machines:']);
  for (const [name, text] of Object.entries(SCREEN_LABELS)) {
    assert.deepEqual(formProblems(text).filter((problem) => problem !== 'a capital first letter'), [], name);
  }
});

test('the fixed lines stay as scripts read them, and the word test leaves out the one that needs it', () => {
  assert.deepEqual(FIXED_TEXTS, {
    webLine: 'Web page: {address}   (only on this machine, ends with this start)',
    sessionFolder: 'Session folder: {path}',
    leaveRunning: 'Leave this running. Ctrl-C closes every connection.',
    connectHint: 'Connect your agent (once): {command}',
    stopSigterm: 'terminated',
    leaveRunningPorts: 'Leave this running. Ctrl-C closes every port.',
    secretRemembered: 'remembered {name}, {hint}',
    secretListed: 'secret {name}, {shown}, remembered {day}',
    secretListedPlain: 'secret {name}, remembered {day}',
    secretAsk: '{name} (hidden, Enter to skip): ',
    storeAskPassphrase: 'passphrase of the ksproxy store (hidden): ',
    storeAskNewPassphrase: 'new passphrase for the ksproxy store (hidden): ',
    storeAskAgain: 'the same passphrase again (hidden): ',
    targetsOk: '{ok} of {total} targets OK',
    portForwardsOk: '; {ok} of {total} port forwards OK',
  });
  // The commands of a refusal for a file that others can change: the owner copies them.
  assert.deepEqual(INVENTORY_FIXED, { chownFix: 'sudo chown $(id -un) {path}', chmodFix: '{sudo}chmod {who}-w {path}' });
  assert.deepEqual(FIXED_LINES.map(({ text }) => text), [FIXED_TEXTS.webLine]);
  // The error texts of the HTTP API of the web page that a program receives, and the one that a running start answers.
  assert.deepEqual(FIXED_ERRORS.map(({ file, text }) => [file, text]), [['src/web/server.js', 'not allowed'], ['src/rules/rule-tester.js', 'no such target in this start'], ['src/web/tester-route.js', 'no such target in this start']]);
  // And each stands in its file, so that a reworded one is not left out unseen.
  for (const { file, text } of FIXED_ERRORS) assert.ok(literals(read(file), file).some((one) => one.text === text), `${file}: ${text}`);
});

test('sayText fills the holes and takes the word for one or for many', () => {
  assert.equal(sayText('summaryCalls', {
    total: 1, ok: 1, failed: 0, denied: 0,
  }), '1 call: 1 ok, 0 failed, 0 denied');
  assert.equal(sayText('summaryCalls', {
    total: 0, ok: 0, failed: 0, denied: 0,
  }), '0 calls: 0 ok, 0 failed, 0 denied');
  assert.equal(sayText('checkTimedOut', { n: 30 }), 'the check timed out after 30 seconds');
  assert.equal(sayText('checkTimedOut', { n: '1' }), 'the check timed out after 1 second', 'a value that is a text');
  assert.equal(sayText('reconnectOff'), 'reconnect is off: the control socket could not be opened');
  assert.equal(sayText('webStopped'), 'WARN the web page stopped');
});

// Scripts read the last line of doctor and validate, so it says targets also for one.
test('the count of the OK targets stays as it was, for one too', () => {
  assert.equal(sayText('targetsOk', { ok: 1, total: 1 }), '1 of 1 targets OK');
  assert.equal(sayText('portForwardsOk', { ok: 1, total: 1 }), '; 1 of 1 port forwards OK');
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

// Code reads two texts of the list: a rewording of one must move with its reader.
test('the web page and the hiding of routes still read the texts of the list that they match', () => {
  const tally = newTally();
  feedTally(tally, {
    event: 'target_warn', kind: 'pg', target: 'db1', message: sayText('reviewOff', { why: 'env PW is not set' }),
  });
  assert.deepEqual([...tally.missing], [['pg:db1 review', 'env PW']]);
  // Words with a dot are hidden unless the head before the text of a missing secret is known.
  const why = 'ssh tunnel: credentials.password: secrets PW is not set; run ksproxy secrets set PW';
  const behind = sayText('forwardsProblem', { name: 'k8s-dev', why });
  assert.equal(hideRoute(behind), behind);
});
