import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { FIELDS } from '../src/log/log-format.js';
import { KINDS, cliName, flaggedKinds } from '../src/kinds/index.js';
import {
  COMMANDS, GROUPS, commandCopy, commandText, flagsOf, matchCommands,
} from '../src/web/page/commands.js';
import { kindOf } from '../src/web/page/icons.js';
import { start } from '../src/web/page/run.js';
import { copyOf, hashOf, routeOf } from '../src/web/page/views.js';
import { WORDS } from '../src/web/page/words.js';
import { FakeDocument, byTag, fakeClock, nodesWhere } from './page-dom.js';
import { draw, modelOf } from './page-model.js';
import { NOW, manyProjects, noProject, panelEnv } from './page-world.js';

// The Commands screen: its data (src/web/page/commands.js) is the same as the real `ksproxy --help`, and the screen filters,
// counts and copies it.

const GOLDEN = path.join(path.dirname(fileURLToPath(import.meta.url)), 'golden', 'usage.txt');

// The help text: the stdout of the first block of the golden file (`### --help`), which test/golden.test.js keeps equal to what
// ksproxy prints. (The usage function of src/cli/cli.js is not exported, and the golden file is the text as a person sees it.)
function helpText() {
  const found = /^### --help\ncode: 0\n--- stdout\n([\s\S]*?)--- stderr\n/m.exec(fs.readFileSync(GOLDEN, 'utf8'));
  assert.notEqual(found, null);
  return found[1];
}

// The entries of the help, each as { section, syntax, description }: a line with two spaces in front starts one, a line with
// eight spaces goes on with its syntax, and the text after a gap of two spaces, or on a line of 44 spaces, is the description.
function helpEntries(text = helpText()) {
  const entries = [];
  let section = null;
  for (const line of text.split('\n')) {
    if (line === 'Commands:' || line === 'Options:') {
      section = line.slice(0, -1);
    } else if (section !== null && /^ {2}\S/.test(line)) {
      const [syntax, ...rest] = line.trim().split(/\s{2,}/);
      entries.push({ section, syntax, description: rest.join(' ') });
    } else if (section !== null && /^ {44}\S/.test(line)) {
      entries.at(-1).description = line.trim();
    } else if (section !== null && /^ {8}\S/.test(line)) {
      entries.at(-1).syntax += ` ${line.trim()}`;
    }
  }
  return entries;
}

// What the screen must have as the syntax of a help entry: a command is typed after ksproxy, an option of the program is not.
const syntaxOf = (entry) => (entry.section === 'Commands' ? `ksproxy ${entry.syntax}` : entry.syntax);

test('the help of the golden file is read in whole: its entries, with a description each', () => {
  const entries = helpEntries();
  assert.equal(entries.length, 26);
  assert.ok(entries.every((e) => e.description !== ''), JSON.stringify(entries.find((e) => e.description === '')));
  assert.equal(entries.filter((e) => e.section === 'Options').length, 3);
  assert.equal(entries.find((e) => e.syntax.startsWith('check ')).syntax, 'check [--project NAME] <ssh|kube|local|http|command|es|mq|redis|pg|mysql|sqlite|oracle|mongo|kafka|cassandra|mcp|mssql> <name> <command...>');
  assert.equal(entries.find((e) => e.syntax.startsWith('log [')).syntax, 'log [-n N] [--denied] [--json] [--from ADDRESS] [--project NAME]');
});

test('every command and option of ksproxy --help is in commands.js with the same syntax, and commands.js holds no other', () => {
  const wanted = helpEntries().map(syntaxOf);
  const have = COMMANDS.map((one) => one.syntax);
  assert.deepEqual([...have].sort(), [...wanted].sort());
  assert.equal(new Set(have).size, have.length);
  assert.equal(new Set(COMMANDS.map((one) => one.id)).size, COMMANDS.length);
});

test('the options of each command are the flags of its syntax: none missing, none more, and each has a sentence', () => {
  for (const one of COMMANDS) {
    const listed = [...one.options.flatMap((o) => flagsOf(o.flag)), ...(one.kinds !== null && one.kinds.head === 'flag' ? one.kinds.rows.map((k) => k.flag) : [])];
    if (one.flag) {
      assert.deepEqual(one.options, [], one.id);
    } else {
      assert.deepEqual([...new Set(listed)].sort(), [...new Set(flagsOf(one.syntax))].sort(), one.id);
      assert.equal(new Set(listed).size, listed.length, `${one.id}: a flag twice`);
    }
    for (const o of one.options) assert.match(o.what, /^[A-Z].*[.']$|^[A-Z].*\.$/, `${one.id} ${o.flag}`);
    assert.match(one.what, /^[A-Z][^]*\.$/, one.id);
    assert.ok(one.examples.length >= 1 && one.examples.length <= 2, one.id);
  }
  // The flags of the program that stand in the list of options of the help.
  assert.deepEqual(COMMANDS.filter((one) => one.flag).map((one) => one.syntax), ['-h, --help', '--version', '--project NAME']);
});

test('the groups: the order of the screen and what each holds', () => {
  assert.deepEqual(GROUPS, ['Set up', 'Run', 'Log', 'Agents', 'Network', 'Secrets', 'Global options']);
  const by = (group) => COMMANDS.filter((one) => one.group === group).map((one) => one.name);
  assert.deepEqual(by('Set up'), ['init']);
  assert.deepEqual(by('Run').filter((n) => !n.startsWith('start ')), ['start', 'doctor', 'validate', 'portforward', 'status', 'list', 'reconnect', 'check']);
  assert.deepEqual(by('Log'), ['log', 'log --log-format']);
  assert.deepEqual(by('Agents'), ['mcp', 'mcp-template']);
  assert.deepEqual(by('Network'), ['token', 'token revoke', 'expose']);
  assert.deepEqual(by('Secrets'), ['secrets', 'secrets set', 'secrets set --from-file', 'secrets forget']);
  assert.deepEqual(by('Global options'), ['--help', '--version', '--project']);
  assert.ok(COMMANDS.every((one) => GROUPS.includes(one.group)));
});

test('the kind flags of start are the flags of the kinds, and the names that check takes are those of its help line', () => {
  const start = COMMANDS.find((one) => one.id === 'start').kinds;
  assert.equal(start.head, 'flag');
  assert.deepEqual(start.rows.map((k) => k.flag), [...flaggedKinds().map((kind) => `--${kind.flag}`), '--portforward']);
  assert.deepEqual(start.rows.map((k) => k.label), [...flaggedKinds().map((kind) => kind.label), 'fwd']);
  const check = COMMANDS.find((one) => one.id === 'check').kinds;
  assert.equal(check.head, 'name');
  assert.deepEqual(check.rows.map((k) => k.flag), KINDS.map(cliName));
  assert.deepEqual(check.rows.map((k) => k.label), KINDS.map((kind) => kind.label));
  const helped = /<(ssh\|[a-z|]+)>/.exec(helpEntries().find((e) => e.syntax.startsWith('check ')).syntax)[1].split('|');
  assert.deepEqual(check.rows.map((k) => k.flag), helped);
  // Each has a kind icon of its own (not the one for a label that has none), and one short phrase.
  for (const row of [...start.rows, ...check.rows]) {
    assert.notEqual(kindOf(row.label).icon, 'k-other', row.label);
    assert.ok(row.what.length > 0 && row.what.length <= 30, row.what);
  }
  assert.ok(check.rows.some((k) => k.flag === 'sqlite') && check.rows.some((k) => k.flag === 'mcp'));
  assert.ok(!start.rows.some((k) => k.flag === '--sqlite' || k.flag === '--mcp'));
});

test('the table of kinds calls an http target an HTTP API, for start and for check', () => {
  const rows = ['start', 'check'].map((id) => COMMANDS.find((one) => one.id === id).kinds.rows.find((row) => row.label === 'http'));
  assert.deepEqual(rows.map((row) => row.what), ['an HTTP API', 'an HTTP API']);
});

test('the fields of --log-format are the fields of src/log/log-format.js, and the word json', () => {
  const formatted = COMMANDS.filter((one) => one.formats !== null);
  assert.deepEqual(formatted.map((one) => one.id), ['start-log-format', 'log-format']);
  for (const one of formatted) {
    assert.deepEqual(one.formats.fields, FIELDS, one.id);
    assert.equal(one.formats.word, 'json');
  }
  assert.deepEqual(FIELDS, ['id', 'time', 'date', 'kind', 'project', 'target', 'name', 'status', 'duration', 'command']);
  assert.equal(COMMANDS.filter((one) => one.options.some((o) => o.flag.startsWith('--log-format'))).length, 2);
});

// The hosts of a text: a dotted name or an address. Only example.com (and a name before it), 192.0.2.x, the loopback address and
// the names of files that the examples use are no real host.
const DOTTED = /[A-Za-z0-9_-]+(?:\.[A-Za-z0-9_-]+)+/g;
const FILE = /\.(?:pem|json)$/;
const placeholder = (name) => /^(?:[a-z0-9-]+\.)?example\.com$/.test(name) || /^192\.0\.2\.\d{1,3}$/.test(name) || name === '127.0.0.1' || FILE.test(name);
const strangers = (text) => (text.match(DOTTED) ?? []).filter((name) => !placeholder(name));

test('every text of commands.js and every example holds no real-looking host: only example.com, 192.0.2.x, loopback and file names', () => {
  for (const one of COMMANDS) {
    assert.deepEqual(strangers(commandText(one)), [], one.id);
    for (const example of one.examples) {
      assert.ok(example.text.startsWith('ksproxy '), example.text);
      assert.deepEqual(strangers(example.text), [], example.text);
    }
  }
  // The scan itself: a real-looking host, an address and a name with two dots are found; the placeholders are not.
  assert.deepEqual(strangers('ssh web1.corp.test 10.0.0.5 api.internal'), ['web1.corp.test', '10.0.0.5', 'api.internal']);
  assert.deepEqual(strangers('web1 db1 bastion1 web1.example.com example.com 192.0.2.7 127.0.0.1 cert.pem x.json'), []);
  assert.deepEqual(strangers('192.0.20.1 example.com.evil.net'), ['192.0.20.1', 'example.com.evil.net']);
});

test('the first word of each example is a command of the help or an option of it', () => {
  const names = new Set(helpEntries().filter((e) => e.section === 'Commands').map((e) => e.syntax.split(' ')[0]));
  for (const one of COMMANDS) {
    for (const { text } of one.examples) {
      const [, second] = text.split(' ');
      assert.ok(names.has(second) || second.startsWith('-'), text);
    }
  }
});

// ------------------------------------------------------------------------------------------------------- the filter and the count

const ids = (query) => matchCommands(query).map((one) => one.id);

test('the filter: plain text, any case, in the name, the syntax, the flags and the text; no sign is a pattern', () => {
  assert.equal(matchCommands('').length, COMMANDS.length);
  assert.deepEqual(ids('token revoke'), ['token-revoke']);
  assert.deepEqual(ids('TOKEN REVOKE'), ['token-revoke']);
  // The flags of an option and of a kind, the text of a sentence, an example and a field.
  assert.ok(ids('--tls-key').includes('expose'));
  assert.ok(ids('--denied').includes('log'));
  assert.ok(ids('rabbitmq').includes('start') && ids('rabbitmq').includes('check'));
  assert.ok(ids('hidden').includes('secrets-set'));
  assert.ok(ids('ksproxy log -n 20').includes('log'));
  assert.ok(ids('duration').includes('log-format'));
  assert.ok(ids('Network').includes('token'));
  // A sign of a regular expression is only a sign.
  assert.deepEqual(ids('.*'), []);
  assert.deepEqual(ids('^start'), []);
  assert.deepEqual(ids('token|secrets'), []);
  // A bracket is plain text, not a pattern: nothing throws, and a command whose syntax holds it is found.
  assert.ok(ids('[--ssh').includes('start'));
  assert.deepEqual(ids('['), ids('[').filter((id) => ids('[').includes(id)));
  assert.ok(ids('[').length > 0);
  assert.ok(ids('[--ssh a,b]').includes('start'));
  assert.deepEqual(ids('no such command anywhere'), []);
  assert.equal(commandText(COMMANDS[0]), commandText(COMMANDS[0]).toLowerCase());
  assert.deepEqual(matchCommands('x', []), []);
});

const doc = (hash = '#/commands', change = () => {}, lines = manyProjects()) => draw(modelOf(lines, hash, change));
const sections = (d) => nodesWhere(d.body, (n) => (n.getAttribute('class') ?? '') === 'panel command');
const counts = (d) => nodesWhere(d.body, (n) => (n.getAttribute('class') ?? '').split(' ')[0] === 'stat').map((n) => n.textContent);

test('the heading counts the commands that match, with the noun in the right number', () => {
  assert.deepEqual(counts(doc()), [`${COMMANDS.length} commands`]);
  assert.equal(nodesWhere(doc().body, (n) => n.tagName === 'H1')[0].textContent, 'Commands');
  assert.deepEqual(counts(doc('#/commands', (ui) => { ui.search.commands = 'token revoke'; })), ['1 command']);
  assert.deepEqual(counts(doc('#/commands', (ui) => { ui.search.commands = 'token'; })), [`${ids('token').length} commands`]);
  assert.deepEqual(counts(doc('#/commands', (ui) => { ui.search.commands = 'zzz'; })), ['0 commands']);
});

test('render with many commands: a section for each under its group heading, and with none: the word No commands', () => {
  const many = doc();
  assert.equal(sections(many).length, COMMANDS.length);
  const headings = nodesWhere(many.body, (n) => n.tagName === 'H2' && n.getAttribute('class') === 'group').map((n) => n.textContent);
  assert.deepEqual(headings, GROUPS);
  assert.deepEqual(sections(many).map((n) => byTag(n, 'H3')[0].textContent), COMMANDS.map((one) => one.name));
  assert.equal(nodesWhere(many.body, (n) => n.getAttribute('class') === 'empty').length, 0);
  // With the filter, only the groups that still hold a command have a heading.
  const some = doc('#/commands', (ui) => { ui.search.commands = 'forget'; });
  assert.deepEqual(nodesWhere(some.body, (n) => n.tagName === 'H2' && n.getAttribute('class') === 'group').map((n) => n.textContent), ['Secrets']);
  assert.equal(sections(some).length, 1);
  // None: no section, no heading of a group, and the word.
  for (const lines of [manyProjects(), noProject(), []]) {
    const none = doc('#/commands', (ui) => { ui.search.commands = 'zzz'; }, lines);
    assert.equal(sections(none).length, 0);
    assert.equal(nodesWhere(none.body, (n) => n.getAttribute('class') === 'group').length, 0);
    assert.deepEqual(nodesWhere(none.body, (n) => n.getAttribute('class') === 'empty').map((n) => n.textContent), [WORDS.noCommands]);
    assert.equal(WORDS.noCommands, 'No commands');
  }
});

test('a section: the sentence, the syntax in a code block, the options, the table of kinds, the fields and the examples', () => {
  const only = (query) => sections(doc('#/commands', (ui) => { ui.search.commands = query; }))[0];
  const start = only('ksproxy start [--ssh');
  assert.equal(byTag(start, 'H3')[0].textContent, 'start');
  const pres = byTag(start, 'PRE').map((n) => n.textContent);
  assert.equal(pres[0], COMMANDS.find((one) => one.id === 'start').syntax);
  assert.deepEqual(pres.slice(1), COMMANDS.find((one) => one.id === 'start').examples.map((e) => e.text));
  assert.ok(!pres[0].includes('\n'));
  assert.ok(pres[0].includes('[--view]') && !pres[0].includes('--web'));
  // The labels of the parts come from words.js.
  const labels = nodesWhere(start, (n) => n.getAttribute('class') === 'sub').map((n) => n.textContent);
  assert.deepEqual(labels, [WORDS.commands.syntax, WORDS.commands.options, WORDS.commands.examples]);
  assert.deepEqual(labels, ['Syntax', 'Options', 'Examples']);
  // The table of kinds: a flag, the icon and label of the kind with its full name, and a phrase; a heading row.
  const rows = nodesWhere(start, (n) => n.tagName === 'TR' && n.parentNode.tagName === 'TBODY');
  assert.equal(rows.length, 13);
  assert.deepEqual(rows[0].childNodes.map((td) => td.textContent), ['--ssh', 'ssh', 'a server, over ssh']);
  const tag = byTag(rows[3], 'span').find((n) => n.getAttribute('class') === 'kindtag');
  assert.equal(tag.getAttribute('title'), 'http');
  assert.equal(byTag(tag, 'svg')[0].getAttribute('class'), 'icon i-k-web');
  assert.deepEqual(byTag(start, 'TH').map((n) => n.textContent), ['Flag', 'Kind', 'For']);
  // Check has the names, not flags. The fields: each in braces, then json.
  assert.deepEqual(byTag(only('ksproxy check'), 'TH').map((n) => n.textContent), ['Name', 'Kind', 'For']);
  const fields = nodesWhere(only('ksproxy log ... --log-format'), (n) => n.getAttribute('class') === 'row fields')[0];
  assert.deepEqual(fields.childNodes.map((n) => n.textContent), ['Fields', ...FIELDS.map((f) => `{${f}}`), 'json']);
  // A command that has no options and no table has neither part, and an option of the program has no options part.
  assert.deepEqual(nodesWhere(only('ksproxy doctor'), (n) => n.getAttribute('class') === 'sub').map((n) => n.textContent), ['Syntax', 'Examples']);
  assert.equal(byTag(only('--version'), 'TABLE').length, 0);
  assert.equal(nodesWhere(only('--version'), (n) => n.getAttribute('class') === 'row').length, 0);
});

// ------------------------------------------------------------------------------------------------------------------- copy

test('copy: `cmd:ID` is the syntax, `cmd:ID:N` an example; the buttons name what they copy, and their text is what is shown', () => {
  assert.equal(commandCopy('cmd:log'), 'ksproxy log [-n N] [--denied] [--json] [--from ADDRESS] [--project NAME]');
  assert.equal(commandCopy('cmd:log:0'), 'ksproxy log');
  assert.equal(commandCopy('cmd:log:1'), 'ksproxy log -n 20 --denied --from 127.0.0.1');
  assert.equal(commandCopy('cmd:help'), '-h, --help');
  assert.equal(commandCopy('cmd:log:2'), null);
  assert.equal(commandCopy('cmd:nothing'), null);
  assert.equal(commandCopy('cmd:nothing:0'), null);
  const model = modelOf(manyProjects(), '#/commands');
  assert.equal(copyOf(model, 'cmd:token-revoke'), 'ksproxy token revoke');
  assert.equal(copyOf(model, 'cmd:token-revoke:0'), 'ksproxy token revoke');
  const d = draw(model);
  const buttons = nodesWhere(d.body, (n) => n.getAttribute('data-act') === 'copy');
  assert.equal(buttons.length, COMMANDS.length + COMMANDS.reduce((sum, one) => sum + one.examples.length, 0));
  for (const button of buttons) {
    const what = button.getAttribute('data-what');
    const text = commandCopy(what);
    assert.notEqual(text, null, what);
    // The block that holds the button shows the text that it copies, and the name of the button says it.
    assert.equal(byTag(button.parentNode, 'PRE')[0].textContent, text);
    assert.equal(button.getAttribute('aria-label'), `Copy: ${text}`);
    assert.equal(button.getAttribute('title'), `Copy: ${text}`);
    assert.ok(button.getAttribute('class').split(' ').includes('iconbutton'));
    assert.equal(byTag(button, 'svg').length, 1);
  }
  // A copied button shows the tick for a while.
  const ticked = draw(modelOf(manyProjects(), '#/commands', (ui) => { ui.copied = 'cmd:init'; }));
  assert.equal(nodesWhere(ticked.body, (n) => n.getAttribute('data-act') === 'copy' && n.textContent === '✓').length, 1);
});

test('read only: no text of the screen is run, no link leaves the page, no node holds html', () => {
  const d = doc();
  assert.equal(nodesWhere(d.body, (n) => n.tagName === 'A' && !n.getAttribute('href').startsWith('#/')).length, 0);
  // The only things that act: the copy buttons, the filter, the theme, and the two empty popups that every screen has (a line, and the rule test).
  const acts = new Set(nodesWhere(d.body, (n) => n.getAttribute('data-act') !== null).map((n) => n.getAttribute('data-act')));
  assert.deepEqual([...acts].sort(), ['backdrop', 'backdrop-test', 'copy', 'search', 'theme']);
  const source = fs.readFileSync(path.join(path.dirname(GOLDEN), '..', '..', 'src', 'web', 'page', 'views.js'), 'utf8');
  assert.ok(!/innerHTML|outerHTML|insertAdjacentHTML|eval\(/.test(source));
});

// ------------------------------------------------------------------------------------------------------- the menu and the route

test('the route #/commands, and the menu: the entry has the terminal icon beside its word, the other entries have none', () => {
  assert.deepEqual(routeOf('#/commands'), { screen: 'commands', project: null, kind: null, name: null });
  assert.equal(hashOf(routeOf('#/commands')), '#/commands');
  assert.equal(routeOf('#/commands/billing/pg/billing-db').screen, 'commands');
  assert.equal(routeOf('#/commands/billing/pg/billing-db').name, null);
  for (const hash of ['#/overview', '#/commands']) {
    const links = nodesWhere(nodesWhere(doc(hash).body, (n) => n.tagName === 'NAV')[0], (n) => n.tagName === 'A');
    assert.deepEqual(links.map((n) => n.getAttribute('href')), ['#/overview', '#/targets', '#/logs', '#/secrets', '#/agents', '#/commands']);
    assert.deepEqual(links.map((n) => n.textContent), ['Overview', 'Targets', 'Logs', 'Secrets', 'Agents', 'Commands']);
    assert.deepEqual(links.map((n) => byTag(n, 'svg').length), [0, 0, 0, 0, 0, 1]);
    const icon = byTag(links[5], 'svg')[0];
    assert.equal(icon.getAttribute('class'), 'icon i-terminal');
    assert.equal(icon.getAttribute('aria-hidden'), 'true');
    assert.deepEqual(links.map((n) => n.getAttribute('class')), hash === '#/commands'
      ? [null, null, null, null, null, 'on ico'] : [hash === '#/overview' ? 'on' : null, null, null, null, null, 'ico']);
    assert.deepEqual(links.map((n) => n.getAttribute('aria-current')), hash === '#/commands' ? [null, null, null, null, null, 'page'] : ['page', null, null, null, null, null]);
  }
});

// -------------------------------------------------------------------------------------------- the keys and the clipboard (run.js)

// The page without a key: it draws, and listens for the keys, but asks the network for nothing.
function bare(hash) {
  const d = new FakeDocument();
  const clock = fakeClock(NOW);
  const written = [];
  const windowListeners = new Map();
  const env = {
    doc: d,
    win: { addEventListener: (type, fn) => windowListeners.set(type, fn) },
    location: { hash, pathname: '/' },
    history: { replaceState() {} },
    storage: () => ({ getItem: () => null, setItem() {} }),
    theme: { get: () => 'system', set() {} },
    ...panelEnv(),
    clipboard: () => ({ writeText: async (text) => { written.push(text); } }),
    fetch: async () => { throw new Error('no network'); },
    setTimeout: clock.setTimeout,
    clearTimeout: clock.clearTimeout,
    now: clock.now,
  };
  return { app: start(env), doc: d, clock, written, windowListeners, env };
}

test('typing narrows the list, / goes to the field, Escape empties it, and a copy button writes the text to the clipboard only', async () => {
  const w = bare('#/commands');
  await w.app.done;
  const field = () => w.doc.body.find('[data-act="search"]');
  assert.equal(field().getAttribute('aria-label'), 'Filter commands');
  assert.equal(field().getAttribute('title'), 'Filter commands');
  assert.equal(sections(w.doc).length, COMMANDS.length);
  // The key / goes to the field.
  const slash = w.doc.fire('keydown', w.doc.body, { key: '/' });
  assert.equal(slash.defaultPrevented, true);
  assert.equal(w.doc.activeElement, field());
  // Typing: the text is kept in ui.search.commands, the list and the count follow, the field stays the same node.
  const node = field();
  node.valueText = 'Token';
  w.doc.fire('input', node);
  assert.equal(w.app.model().ui.search.commands, 'Token');
  assert.equal(field(), node);
  assert.deepEqual(counts(w.doc), [`${ids('token').length} commands`]);
  node.valueText = 'zzz';
  w.doc.fire('input', node);
  assert.deepEqual(counts(w.doc), ['0 commands']);
  assert.ok(w.doc.body.textContent.includes('No commands'));
  // Escape empties the field, and the list is whole again.
  w.doc.fire('keydown', node, { key: 'Escape' });
  assert.equal(w.app.model().ui.search.commands, '');
  assert.deepEqual(counts(w.doc), [`${COMMANDS.length} commands`]);
  // Another screen has its own text; this one is kept while the page is open.
  node.valueText = 'log';
  w.doc.fire('input', node);
  w.env.location.hash = '#/logs';
  w.windowListeners.get('hashchange')();
  assert.equal(w.app.model().ui.search.logs, '');
  w.env.location.hash = '#/commands';
  w.windowListeners.get('hashchange')();
  assert.equal(field().valueText, 'log');
  // A copy button: the clipboard gets the text, and the button shows its tick for a while.
  const button = nodesWhere(w.doc.body, (n) => n.getAttribute('data-what') === 'cmd:log-format:1')[0];
  w.doc.fire('click', button);
  await new Promise((resolve) => { setImmediate(resolve); });
  assert.deepEqual(w.written, ['ksproxy log --log-format json']);
  assert.equal(nodesWhere(w.doc.body, (n) => n.getAttribute('data-what') === 'cmd:log-format:1')[0].textContent, '✓');
  await w.clock.advance(1500);
  assert.equal(nodesWhere(w.doc.body, (n) => n.getAttribute('data-what') === 'cmd:log-format:1')[0].textContent, '');
});

test('an option sentence that repeats is shown once, at its first place on the screen; later options show only their flag; 15 repeats on the whole screen', () => {
  const total = COMMANDS.flatMap((one) => one.options);
  const sentences = new Set(total.map((o) => o.what));
  assert.equal(total.length - sentences.size, 15);
  const shown = draw(modelOf(manyProjects(), '#/commands'));
  const rows = nodesWhere(shown.body, (n) => n.getAttribute('class') === 'row' && n.childNodes[0] !== undefined && (n.childNodes[0].getAttribute('class') ?? '').includes('flag') && n.childNodes[0].getAttribute('class') !== 'flag');
  assert.equal(rows.length, total.length);
  assert.equal(rows.filter((row) => row.childNodes.length === 2).length, sentences.size);
  // The first option with a sentence has it: the project sentence stands in the first command that has the option, and the others have the flag only.
  const project = rows.filter((row) => row.childNodes[0].textContent === '--project NAME');
  assert.equal(project.length, 10);
  assert.deepEqual(project.map((row) => row.childNodes.length), [2, 1, 1, 1, 1, 1, 1, 1, 1, 1]);
  // A filter that keeps one command: its options show every sentence (it is the first place on that screen).
  const one = draw(modelOf(manyProjects(), '#/commands', (ui) => { ui.search.commands = 'ksproxy portforward'; }));
  const cmd = COMMANDS.filter((c) => matchCommands('ksproxy portforward').includes(c));
  const oneRows = nodesWhere(one.body, (n) => n.getAttribute('class') === 'row' && n.childNodes.length > 0 && (n.childNodes[0].getAttribute('class') ?? '').includes('flag') && n.childNodes[0].getAttribute('class') !== 'flag');
  assert.equal(oneRows.length, cmd.flatMap((c) => c.options).length);
  // The copy text, the syntax and the examples are the data, whatever is shown.
  assert.equal(commandCopy('cmd:init'), COMMANDS.find((c) => c.id === 'init').syntax);
});

test('the sentences that use the words of ksproxy --help, whole', () => {
  const byId = (id) => COMMANDS.find((one) => one.id === id);
  const what = (id, flag) => (flag === undefined ? byId(id).what : byId(id).options.find((o) => o.flag === flag).what);
  for (const [id, flag, sentence] of [
    ['start', undefined, 'Opens the targets you choose and stays in the foreground, so your agent can use them.'],
    ['start', '--all', 'Open every target, without asking which.'],
    ['start', '--view', 'Print the address of a read-only page for your browser: the targets, the log and the names of the secrets.'],
    ['status', undefined, 'Shows every running session and the state of each target.'],
    ['reconnect', undefined, 'Connects one target of the running session again.'],
    ['expose', undefined, 'Serves targets of the running sessions over HTTP on the local network.'],
    ['log', undefined, 'Shows the last log lines, 50 by default.'],
    ['log', '-n N', 'How many lines to show, from 1 to 5000.'],
    ['log', '--denied', 'Show only the calls that were refused.'],
    ['log', '--json', 'Print each line as JSON.'],
    ['token', undefined, 'Shows when the network token was made, when it expires and when it was last used.'],
  ]) assert.equal(what(id, flag), sentence, `${id} ${flag ?? ''}`);
});
