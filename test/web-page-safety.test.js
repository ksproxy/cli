import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { logFields } from '../src/log/audit.js';
import { bare } from '../src/log/log-read.js';
import { WORDS as PROJECT_WORDS, readProjects } from '../src/web/data.js';
import { listenDir, auditLogPath, inventoryPath, sessionDir, withProject } from '../src/inventory/paths.js';
import { newToken } from '../src/server/token.js';
import { PAGE_DIR, PAGE_TYPES, VENDOR_FILE, pageFiles } from '../src/web/page-process.js';
import { makeState } from '../src/web/state.js';
import { allWords, PROJECT_ERRORS, WORDS } from '../src/web/page/words.js';
import { COMMANDS, GROUPS } from '../src/web/page/commands.js';
import { KIND_NAMES } from '../src/web/page/icons.js';
import { apply, newStore, release, targetKey } from '../src/web/page/store.js';
import { newUi } from '../src/web/page/run.js';
import { agentOf, routeOf, secretCommands, secretRows } from '../src/web/page/views.js';
import { logEntries, portEntries } from './golden-entries.js';
import { CONNECTION, FULL, MARK } from './web-fixtures.js';
import { waitFor } from './start-helpers.js';
import { tempDir } from './temp.js';
import { FakeDocument, nodesWhere, texts } from './page-dom.js';
import { draw, modelOf } from './page-model.js';
import { groupKey } from '../src/web/page/panels.js';
import { BIN_PATH, NODE_PATH, NOW, logOf, manyProjects, noProject, oneProject, recordOf, call, ruledRecord, testAnswer, testState } from './page-world.js';
import { CELL_MAX, logLine } from '../src/web/lines.js';

// What the page may and may not do, over the files themselves.

const FILES = fs.readdirSync(PAGE_DIR).filter((name) => /\.(js|html|css|svg)$/.test(name));

test('the folder of the page holds the files that the server serves, with their types, and nothing else', () => {
  assert.deepEqual(FILES.sort(), ['agent-text.js', 'app.js', 'charts.js', 'commands.js', 'dom.js', 'dropdown.js', 'icons.js', 'index.html', 'json-view.js', 'log-table.js', 'marks.js', 'pager.js', 'panels.js', 'pretty.js', 'rule-parts.js', 'run.js', 'store.js', 'style.css', 'test-parts.js', 'theme-init.js', 'theme.js', 'views.js', 'words.js']);
  const served = pageFiles();
  // The style sheet of Pico CSS in vendor/ is served, and nothing else of that folder (its licence is a file of the package).
  assert.deepEqual(Object.keys(served).sort(), [...FILES, VENDOR].sort());
  assert.deepEqual(fs.readdirSync(path.join(PAGE_DIR, 'vendor')).sort(), ['PICO-LICENSE.txt', 'pico.min.css']);
  assert.equal(served[VENDOR].type, PAGE_TYPES['.css']);
  assert.equal(served['index.html'].type, PAGE_TYPES['.html']);
  assert.equal(served['style.css'].type, PAGE_TYPES['.css']);
  assert.equal(served['app.js'].type, PAGE_TYPES['.js']);
  // Pico first, then our own rules, which win over it.
  assert.ok(String(served['index.html'].body).includes('<link rel="stylesheet" href="vendor/pico.min.css">\n<link rel="stylesheet" href="style.css">'));
});

// The style sheet of Pico CSS, vendored (src/web/page/vendor): its first bytes are a licence comment, /*! ... */, which
// holds the address of Pico and is the one place where an address may stand, in this file only.
const VENDOR = VENDOR_FILE;
const LICENCE_ADDRESSES = ['https://picocss.com'];

// The text of a file as it is scanned: the whole file, except for the vendored style sheet, which is scanned without its
// licence comment. The comment must be the first bytes of the file, end at the first */, and hold no address but Pico's.
function scanned(name, source) {
  if (name !== VENDOR) return source;
  assert.ok(source.startsWith('/*!'), 'the licence comment is the first bytes');
  const end = source.indexOf('*/');
  assert.ok(end > 0, 'the licence comment ends');
  const comment = source.slice(0, end + 2);
  assert.deepEqual(comment.match(/[a-z]+:\/\/[^\s)]*/gi) ?? [], LICENCE_ADDRESSES);
  return source.slice(end + 2);
}

// What a style sheet may not do: load a file, or draw an image from text (the headers allow no data: image).
const cssBanned = (source) => [/@import/i, /url\(/i, /data:/i].filter((pattern) => pattern.test(source));

// The one address-looking text of the page: the name of the SVG space, written once, in dom.js, which never fetches it.
const SVG_NAME = 'http://www.w3.org/2000/svg';

// The patterns that no file of the page may match, and the matches of a file. Only dom.js may hold SVG_NAME, once, as the
// text of its constant: everything else that looks like an address is still refused there and in every other file.
function bannedIn(name, source) {
  const banned = [/innerHTML/, /outerHTML/, /insertAdjacentHTML/, /setAttribute\(\s*['"`]style/i, /\beval\b/, /new\s+Function/, /document\s*\.\s*write/, /\b[a-z][a-z0-9+.-]*:\/\//i, /(^|[^:\w])\/\/[a-z0-9-]+\.[a-z]/i, /\[\s*['"`](cookie|send|Web|Event)/, /\blocation\b\s*(\.\s*(href|assign|replace)|=)/, /\bimport\s*\(/, /XMLHttpRequest/, /\.cookie\b/, /\bWebSocket\b|\bEventSource\b|\bsendBeacon\b/, /localStorage/, /createContextualFragment/, /DOMParser/];
  // The two cookies of the page: the theme (see theme.js), read and written in theme.js and read in theme-init.js, and the folded panels (see panels.js), read and written in panels.js; any other file that holds .cookie is refused.
  const cookieOk = ['theme.js', 'theme-init.js', 'panels.js'].includes(name) ? source.replace(/\b(doc|document)\.cookie\b/g, '') : source;
  const allowed = name === 'dom.js' ? cookieOk.replace(`export const SVG_NAMESPACE = '${SVG_NAME}';`, '') : cookieOk;
  return banned.filter((pattern) => pattern.test(allowed));
}

test('no file of the page makes markup from text, runs text as code, writes a style as text or holds an address of the internet', () => {
  for (const name of [...FILES, VENDOR]) {
    const source = scanned(name, fs.readFileSync(path.join(PAGE_DIR, name), 'utf8'));
    assert.deepEqual(bannedIn(name, source), [], name);
    // A script or a style of the page that is not a file, and an event attribute, would be blocked by the headers.
    if (name.endsWith('.html')) {
      assert.deepEqual([...source.matchAll(/<script\b[^>]*>/g)].map((m) => m[0]), ['<script src="theme-init.js">', '<script type="module" src="app.js">']);
      assert.ok(!/<style\b|\sstyle=|\son\w+=/i.test(source));
    }
    if (name.endsWith('.js')) {
      // Only files of the folder are imported, and the nodes are made with createElement and textContent only.
      for (const [, from] of source.matchAll(/from '([^']+)'/g)) assert.ok(/^\.\/[a-z-]+\.js$/.test(from), `${name} imports ${from}`);
    }
    if (name.endsWith('.css')) assert.deepEqual(cssBanned(source), [], 'no file is loaded from a style');
  }
});

test('the scan refuses any scheme, a socket, a beacon, and a cookie outside theme.js, theme-init.js and panels.js', () => {
  for (const text of ['x = "ws://example.com"', "x = 'ftp://a'", 'new WebSocket(a)', 'new EventSource(a)', 'navigator.sendBeacon(a)', 'x = https://a.b', "fetch('https://' + host)", "fetch('//evil.example/x')", "location.href = 'x'", "window['Web' + 'Socket']", "navigator['send' + 'Beacon']", "doc['cookie'] = 'a'"]) assert.ok(bannedIn('views.js', text).length > 0, text);
  for (const text of ['document.cookie = "a=1"', 'const d = document; d.cookie = "a"', 'doc.cookie']) assert.ok(bannedIn('views.js', text).length > 0, text);
  assert.equal(bannedIn('theme.js', 'doc.cookie = "a"; return doc.cookie;').length, 0);
  assert.equal(bannedIn('theme-init.js', 'document.cookie.matchAll(/x/g)').length, 0);
  assert.equal(bannedIn('panels.js', 'doc.cookie = "a"; return doc.cookie;').length, 0);
  assert.ok(bannedIn('theme.js', 'x.cookie = "a"').length > 0);
  assert.ok(bannedIn('panels.js', 'x.cookie = "a"').length > 0);
  assert.ok(bannedIn('panels.js', "doc['cookie'] = 'a'").length > 0);
  assert.ok(bannedIn('rule-parts.js', 'doc.cookie').length > 0);
});

test('the licence comment of the vendored style sheet is the one place of an address: first bytes, first */, Pico only, that file only', () => {
  const vendor = fs.readFileSync(path.join(PAGE_DIR, VENDOR), 'utf8');
  assert.ok(/^\/\*!\n \* Pico CSS .* v2\.1\.1 \(https:\/\/picocss\.com\)\n \* Copyright 2019-2025 - Licensed under MIT\n/.test(vendor));
  assert.ok(vendor.includes('data: images removed because the page CSP does not allow them'));
  const body = scanned(VENDOR, vendor);
  assert.ok(!/https?:|data:|url\(|@import/i.test(body));
  assert.deepEqual(bannedIn(VENDOR, body), []);
  assert.deepEqual(cssBanned(body), []);
  // An address after the comment, in the file, is refused, as is a data: image or a file loaded from a style.
  const after = (text) => scanned(VENDOR, vendor.replace('*/', `*/${text}`));
  assert.equal(bannedIn(VENDOR, after('a{b:"http://example.com"}')).length, 1);
  assert.equal(bannedIn(VENDOR, after('a{b:"https://example.com"}')).length, 1);
  assert.equal(bannedIn(VENDOR, after(`a{b:"${SVG_NAME}"}`)).length, 1);
  assert.equal(cssBanned(after('a{b:url("data:image/svg+xml,x")}')).length, 2);
  assert.equal(cssBanned(after('@import "x.css";')).length, 1);
  // A second comment is not the licence comment: its address is found. The comment must be the first bytes, and must end.
  assert.equal(bannedIn(VENDOR, scanned(VENDOR, `${vendor.slice(0, vendor.indexOf('*/') + 2)}/* https://example.com */`)).length, 1);
  assert.throws(() => scanned(VENDOR, `\n${vendor}`), /first bytes/);
  assert.throws(() => scanned(VENDOR, '/*! https://picocss.com'), /ends/);
  assert.throws(() => scanned(VENDOR, vendor.replace('https://picocss.com', 'https://example.com')));
  assert.throws(() => scanned(VENDOR, vendor.replace(' * Nothing else is changed.', ' * See https://example.com')));
  // Another file has no such comment: an address in a comment at its start is an address.
  assert.equal(bannedIn('style.css', scanned('style.css', '/*! https://picocss.com */ a{}')).length, 1);
  assert.equal(bannedIn('dom.js', scanned('dom.js', '/*! https://picocss.com */')).length, 1);
  assert.equal(bannedIn('views.js', scanned('views.js', '/*! (https://picocss.com) */')).length, 1);
  assert.equal(cssBanned('a{b:url(x)}').length, 1);
  assert.equal(cssBanned('a{b:"data:x"}').length, 1);
  assert.equal(cssBanned('a{b:c}').length, 0);
});

test('the licence of Pico is a file next to its style sheet: MIT, with the copyright line of the package', () => {
  const licence = fs.readFileSync(path.join(PAGE_DIR, 'vendor', 'PICO-LICENSE.txt'), 'utf8');
  assert.ok(licence.startsWith('MIT License\n\nCopyright (c) 2019-2024 Pico\n\nPermission is hereby granted, free of charge'));
  assert.ok(licence.includes('THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND'));
  // The package that is published holds the whole folder src.
  const manifest = JSON.parse(fs.readFileSync(path.join(PAGE_DIR, '..', '..', '..', 'package.json'), 'utf8'));
  assert.ok(manifest.files.includes('src'));
});

test('the name of the SVG space is allowed once, in dom.js only; any other address there, or anywhere else, is refused', () => {
  const dom = fs.readFileSync(path.join(PAGE_DIR, 'dom.js'), 'utf8');
  assert.equal(dom.split(SVG_NAME).length - 1, 1);
  assert.ok(dom.includes(`export const SVG_NAMESPACE = '${SVG_NAME}';`));
  for (const name of FILES.filter((one) => one !== 'dom.js')) assert.ok(!fs.readFileSync(path.join(PAGE_DIR, name), 'utf8').includes(SVG_NAME), name);
  // The exception is that one line of that one file.
  assert.deepEqual(bannedIn('dom.js', dom), []);
  assert.equal(bannedIn('dom.js', `${dom}\nconst a = 'http://example.com';`).length, 1);
  assert.equal(bannedIn('dom.js', `${dom}\nconst a = 'https://example.com';`).length, 1);
  assert.equal(bannedIn('dom.js', `${dom}\nconst a = '${SVG_NAME}';`).length, 1);
  assert.equal(bannedIn('dom.js', dom.replace(SVG_NAME, 'http://www.w3.org/1999/xhtml')).length, 1);
  assert.equal(bannedIn('views.js', `const a = '${SVG_NAME}';`).length, 1);
  assert.equal(bannedIn('icons.js', `export const SVG_NAMESPACE = '${SVG_NAME}';`).length, 1);
  assert.equal(bannedIn('style.css', 'a { b: c }').length, 0);
});

// ------------------------------------------------------------------------------------------------ the words

const SCREENS = ['#/overview', '#/targets', '#/logs', '#/secrets', '#/agents', '#/commands'];

// The text that a page shows: its texts, and the placeholders of its fields.
function shownText(doc) {
  const placeholders = nodesWhere(doc.body, (n) => n.getAttribute('placeholder') !== null).map((n) => n.getAttribute('placeholder'));
  return [...texts(doc.body), ...placeholders];
}

// Everything that a page holds: its texts and the value of every attribute (title, href, aria-label, data-...).
function shown(doc) {
  return [...texts(doc.body), ...nodesWhere(doc.body, () => true).flatMap((n) => [...n.attributes.values()].map(String))];
}

// The scenes that show everything the page can show.
function scenes() {
  const record = recordOf('billing', '1:1:100', call({ rule: 'review', review: { certainty: 'sure', reason: 'only reads' }, from: 'this machine', stdoutBytes: 4 }));
  const refused = recordOf('billing', '1:1:100', call({ decision: 'refused', short: 'not on allowlist', reason: 'a reason' }));
  const out = [];
  for (const hash of [...SCREENS, '#/targets/billing/pg/billing-db', '#/targets/billing/fwd/grafana-ui']) {
    out.push([hash, modelOf(manyProjects(), hash)]);
    out.push([hash, modelOf(noProject(), hash)]);
    out.push([hash, modelOf(manyProjects(), hash, (ui, data) => { ui.record = record; ui.selected = 'billing 1:1:100'; ui.copied = 'command'; ui.secret = 'billing\u0000BILLING_DB_PASSWORD'; data.pending = 3; })]);
    // A command that is laid out: the Pretty toggle and the text of Copy.
    out.push([hash, modelOf(manyProjects(), hash, (ui) => { ui.record = recordOf('billing', '1:1:100', call({ tool: 'postgres_query', kind: 'pg', target: 'billing-db', query: 'select a from t where a = 1' })); ui.selected = 'billing 1:1:100'; })]);
    out.push([hash, modelOf(manyProjects(), hash, (ui) => { ui.record = recordOf('billing', '1:1:100', call({ tool: 'postgres_query', kind: 'pg', target: 'billing-db', query: 'select a from t where a = 1' })); ui.selected = 'billing 1:1:100'; ui.pretty = false; })]);
    out.push([hash, modelOf(manyProjects(), hash, (ui, data) => { ui.agent.machine = 'other'; ui.secret = '\u0000OLD_API_TOKEN'; data.paused = true; ui.record = refused; ui.selected = 'billing 1:1:100'; })]);
    out.push([hash, modelOf(manyProjects(), hash, (ui, data) => { ui.agent.machine = 'other'; ui.agent.program = 'json'; ui.secret = 'default\u0000CRM_DB_PASSWORD'; data.listener = { ...data.listener, tls: true }; })]);
    out.push([hash, modelOf(manyProjects(), hash, (ui, data) => { ui.agent.machine = 'other'; data.listener = { on: false }; })]);
    out.push([hash, modelOf(manyProjects(), hash, (ui) => { ui.full = true; ui.agent.program = 'json'; })]);
    out.push([hash, modelOf(manyProjects(), hash, (ui) => { ui.full = true; ui.agent.project = 'billing'; })]);
    // The Commands screen with a filter that keeps one command, and with one that keeps none (the word No commands).
    out.push([hash, modelOf(manyProjects(), hash, (ui) => { ui.search.commands = 'token revoke'; })]);
    out.push([hash, modelOf(noProject(), hash, (ui) => { ui.search.commands = 'no such command'; })]);
    // The Settings of a target as JSON: the text of the tree, its legend and the copy button.
    out.push([hash, modelOf(manyProjects(), hash, (ui) => { ui.settingsView = 'json'; })]);
    out.push([hash, modelOf(manyProjects(), hash, (ui) => { ui.settingsView = 'json'; ui.copied = 'settings-json'; })]);
    // The Rules panel of a target whose allow list is any, with the panels folded as they are on a phone, and all of them folded by the person.
    out.push([hash, modelOf(manyProjects(), hash, (ui, data) => {
      const key = targetKey('billing', 'pg', 'billing-db');
      data.targets.set(key, { ...data.targets.get(key), rules: { allow: ['any'], block: [] } });
      ui.phone = true;
    })]);
    out.push([hash, modelOf(manyProjects(), hash, (ui) => { ui.panels = { c: ['rules', 'allow', 'block', 'settings', 'secrets', groupKey('billing')], o: [] }; })]);
    // The rule test: its popup open with each verdict and each kind of mark, a rule pinned (that matches and that does not), the
    // examples, the word of a test with no answer, and the note of the info icon; and the popup of a line that has the version of
    // its rules, with marks and with each short reason that there are none, with the test on top of it.
    const found = [{ from: 0, to: 6, role: 'match' }, { from: 7, to: 15, role: 'wild' }, { from: 16, to: 20, role: 'group', g: 1 }];
    const examples = { allowed: ['select count(*) from invoices'], refused: ['delete from invoices', 'drop table x'] };
    out.push([hash, modelOf(manyProjects(), hash, (ui) => { ui.test = testState({ answer: testAnswer({ marks: found }), examples }); })]);
    out.push([hash, modelOf(manyProjects(), hash, (ui) => {
      ui.test = testState({
        rule: 'allow[1]', input: 'delete from invoices', asked: 'delete from invoices', examples, answer: testAnswer({ verdict: 'refused', ruleAt: 'block[0]', rule: 'delete from invoices', reason: 'a reason', text: 'delete from invoices', marks: [{ from: 0, to: 6, role: 'block' }, { from: 7, to: 11, role: 'refuse' }] }),
      });
    })]);
    out.push([hash, modelOf(manyProjects(), hash, (ui) => { ui.test = testState({ rule: 'allow[0]', answer: testAnswer({ marks: found }) }); })]);
    for (const [verdict, ruleAt] of [['reviewer', 'review'], ['refused', 'none'], ['refused', 'check allow[1]'], ['refused', 'check']]) {
      out.push([hash, modelOf(manyProjects(), hash, (ui) => { ui.test = testState({ note: true, answer: testAnswer({ verdict, ruleAt, rule: null, marks: null, why: 'kind', text: null }) }); })]);
    }
    out.push([hash, modelOf(manyProjects(), hash, (ui) => { ui.test = testState({ state: 'unavailable' }); })]);
    out.push([hash, modelOf(manyProjects(), hash, (ui) => { ui.test = testState({ kind: 'http', name: 'invoices-api', input: 'GET /v1', answer: testAnswer({ ruleAt: 'allow[0]', rule: 'GET /v1/...', text: 'GET /v1', marks: [{ from: 0, to: 3, role: 'match' }] }) }); })]);
    const line = (answer, note = false) => (ui) => { ui.record = ruledRecord(); ui.selected = 'billing 1:1:100'; ui.lineMark = { at: 'billing 1:1:100', answer, note }; };
    out.push([hash, modelOf(manyProjects(), hash, line(testAnswer({ marks: found })))]);
    out.push([hash, modelOf(manyProjects(), hash, line(null))]);
    for (const why of ['differs', 'clipped', 'closed', 'kind']) {
      out.push([hash, modelOf(manyProjects(), hash, line(testAnswer({ marks: null, why, text: null }), true))]);
    }
    out.push([hash, modelOf(manyProjects(), hash, (ui) => { line(testAnswer({ marks: found }))(ui); ui.test = testState({ rule: null, answer: testAnswer({ marks: found }), examples }); })]);
    // The theme button says the choice: Light and Dark.
    out.push([hash, modelOf(noProject(), hash, (ui) => { ui.theme = 'light'; })]);
    out.push([hash, modelOf(noProject(), hash, (ui) => { ui.theme = 'dark'; })]);
    // A page 2 with one new line on page 1: the pill says +1 and its tooltip says 1 new line.
    out.push([hash, modelOf([...manyProjects(), ...Array.from({ length: 203 }, (_, i) => logOf('billing', call({ command: `line ${i}` }), `9:9:${i}`, 100000 + i))], hash, (ui, data) => {
      ui.page = 2;
      ui.anchor = `${data.rows[101].project} ${data.rows[101].at}`;
    })]);
    out.push([hash, modelOf([...manyProjects(), ...Array.from({ length: 203 }, (_, i) => logOf('billing', call({ command: `line ${i}` }), `9:9:${i}`, 100000 + i))], hash, (ui, data) => {
      ui.page = 2;
      ui.anchor = `${data.rows[102].project} ${data.rows[102].at}`;
    })]);
  }
  // Every scene of a target again with its Settings as JSON, so that the words of the JSON view are counted with those of the popup and the rest.
  return out.flatMap(([hash, model]) => [[hash, model], ...(hash.startsWith('#/targets/') ? [[hash, { ...model, ui: { ...model.ui, settingsView: 'json' } }]] : [])]);
}

test('every word of the list is used on some screen, and every word of the table of the plan is in the list', () => {
  const everything = new Set();
  for (const [, model] of scenes()) for (const text of shown(draw(model))) everything.add(text);
  for (const key of ['ended', 'lost', 'tabs', 'key']) for (const text of shown(draw(modelOf(noProject(), '#/overview', (ui) => { ui.message = key; })))) everything.add(text);
  const all = [...everything].join('\n');
  for (const word of allWords()) assert.ok(all.includes(word), `the word "${word}" is not used`);
  // The "Word" column of the table "The words" of the plan.
  const planned = ['Overview', 'Targets', 'Logs', 'Secrets', 'Agents', 'Commands', 'target', 'Name', 'call', 'Command', 'allowed', 'denied', 'Duration', 'allow', 'block', 'no rule', 'ksproxy check', 'reviewer', 'set', 'missing', 'not used',
    'variable', 'command', 'store', 'question', 'Source', 'Used by', 'Set', 'Reconnect', 'Forget', 'Calls per minute', 'Calls per hour', 'Last 10 minutes', 'Program', 'Machine', 'Projects',
    'Copy', 'Copy JSON', 'Pause', 'Resume', 'Page', 'Close', 'No log lines', 'No secrets', 'Commands', 'No commands', 'Syntax', 'Options', 'Examples'];
  const listed = allWords().join('\n').toLowerCase();
  for (const word of planned) assert.ok(listed.includes(word.toLowerCase()), `the plan has "${word}"`);
  // DENIED is a status, and the words of a project are those of src/web/data.js: they come with the data.
  assert.ok(all.includes('DENIED'));
  for (const word of [PROJECT_WORDS.here, PROJECT_WORDS.elsewhere, PROJECT_WORDS.stopped]) assert.ok(all.includes(word), word);
  // The words that the plan forbids are not in the list.
  // The column "Never" of the plan. "up" is also the state of a target, which the CLI spells so: it stands in the list as such.
  const never = ['ran', 'refused', 'stopped', 'blocked', 'live', 'fixed', 'fine', 'remembered', 'Log', 'Connections', 'Live log', 'Connect an agent', 'Took', 'Pick', 'Runs on', 'Sees', 'Comes from', 'Goes to', 'Remove', 'Remember', 'No line matches', 'Records', 'entries', 'request', 'server', 'connection'];
  assert.deepEqual(allWords(WORDS.states), ['up', 'down']);
  // (The text of the stream that is gone has the words of the plan: No connection to the page.)
  // (The verdict of the rule test is the word Refused, as the design has it, and its legend says refused: these two exact strings are
  // the only own texts allowed to hold the never-word refused, with the two tooltips of Rules, which say Refused, the word of
  // docs/LANGUAGE.md; the empty table says No log lines. Each of those three may hold that one word and no other never-word.
  // The log table says denied. The label of the field of an http test is
  // the word Request, as the design has it: that exact string is the only own text allowed to hold the never-word request.)
  assert.deepEqual([WORDS.verdicts.refused, WORDS.legend.refused, WORDS.inputs.request], ['Refused', 'refused', 'Request']);
  const ownList = allWords({
    ...WORDS,
    messages: {},
    why: {},
    noLogs: '',
    verdicts: { allowed: WORDS.verdicts.allowed, reviewer: WORDS.verdicts.reviewer },
    legend: { matched: WORDS.legend.matched },
    inputs: { command: WORDS.inputs.command, query: WORDS.inputs.query },
  });
  const wordsOf = (w) => w.toLowerCase().split(/[^a-z']+/);
  const wholeWords = ownList.flatMap(wordsOf);
  for (const word of never) assert.ok(!wholeWords.includes(word.toLowerCase()) && !ownList.map((w) => w.toLowerCase()).includes(word.toLowerCase()), word);
  for (const [text, may] of [[WORDS.why.noRule, 'refused'], [WORDS.why.builtIn, 'refused'], [WORDS.noLogs, 'log']]) {
    for (const word of never.map((one) => one.toLowerCase()).filter((one) => one !== may)) assert.ok(!wordsOf(text).includes(word), `${word}: ${text}`);
  }
  for (const word of ['Connections', 'Live log', 'Connect an agent', 'Took', 'Comes from', 'Goes to', 'No line matches']) assert.ok(!all.includes(word), word);
});

test('titles and labels begin with a capital, values do not, and a warning has at most 8 words', () => {
  const capital = ['menu', 'columns', 'filters', 'search', 'filter', 'pause', 'resume', 'close', 'pager', 'copy', 'copyJson', 'copyShown', 'pretty', 'asRun', 'theme', 'themes', 'charts', 'projects', 'forwards', 'listener', 'settings', 'settingsView', 'rules', 'ruleBlocks', 'everything', 'ruleLinks.noRule', 'why', 'secretsOf', 'secretColumns',
    'secretActions', 'detail', 'agents', 'network', 'networkColumns', 'token', 'noLogs', 'noSecrets', 'noCommands', 'commands', 'warnings.plain', 'warnings.token', 'messages.ended', 'messages.lost', 'messages.tabs', 'messages.key',
    // The rule test: its title, the flask button, the verdicts, the labels of the field, the fixed word of a test with no answer, and the first words of the info icon.
    'test', 'testThis', 'verdicts', 'inputs', 'unavailable', 'noMarks', 'notHighlighted'];
  const lower = ['nouns', 'of', 'newLine', 'newLines', 'bytes', 'states', 'allowed', 'denied', 'secret', 'sources', 'clientStates', 'never', 'ruleLinks.check', 'warnings.notListening', 'notShown',
    // The rule test: the words for no rule, a check and the reviewer, the line of a pinned rule, the legend, and the reasons that there are no marks.
    'tags', 'pin', 'legend', 'notHighlightedWhy'];
  const at = (path) => path.split('.').reduce((one, key) => one[key], WORDS);
  const leaves = (value) => (typeof value === 'string' ? [value] : allWords(value));
  for (const path of capital) for (const word of leaves(at(path))) assert.match(word, /^[A-Z0-9]/, path);
  for (const path of lower) for (const word of leaves(at(path))) assert.match(word, /^[a-z]/, path);
  assert.equal(WORDS.brand, 'ksproxy');
  for (const word of leaves(WORDS.warnings)) assert.ok(word.split(' ').length <= 8, word);
  // Everything in the list is in one of the two groups, apart from the brand, the tick and the other words of agents.
  const grouped = new Set([...capital, ...lower].map((p) => p.split('.')[0]));
  const rest = Object.keys(WORDS).filter((key) => !grouped.has(key));
  // (hidden is the text [hidden] of the JSON view, a marker that begins with a bracket, so it is in neither group.)
  assert.deepEqual(rest.sort(), ['brand', 'copied', 'files', 'hidden']);
  for (const word of leaves(WORDS.agents)) assert.match(word, /^[A-Z]/);
  assert.ok(Object.values(WORDS.messages).every((m) => m.split(' ').length <= 12));
});

// The words of its own that a screen shows: those of the list (words.js) that stand in a text of the screen, whole and
// as written, counted once each. A text of the data (a name, a command, an error of a project, a description) is no word of
// the list, so it is left out by construction, also when it holds a common word such as "the". Each text of the list that is
// found gives its words, so a screen that adds a text of the list adds its words. The brand is one word.
function ownWordsOf(texts, leaves) {
  const own = new Set(['ksproxy']);
  for (const leaf of leaves) {
    const escaped = leaf.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    const found = new RegExp(`(?<![A-Za-z0-9])${escaped}(?![A-Za-z0-9])`);
    if (!texts.some((text) => found.test(text))) continue;
    for (const token of leaf.toLowerCase().split(/[\s,:]+/)) if (/[a-z]/.test(token) && token !== 'ksproxy') own.add(token);
  }
  return own;
}

const ownWords = (doc) => ownWordsOf(shownText(doc), allWords());

test('the counter of own words counts the words of the list that stand in a text, and no word of the data', () => {
  const leaves = ['Name', 'Resume', 'Open to every local program', 'the'];
  assert.deepEqual([...ownWordsOf([], leaves)], ['ksproxy']);
  // A text of the data with common words in it adds nothing; "the" is a word of the list only where it stands whole.
  assert.deepEqual([...ownWordsOf(['shop cannot read inventory', 'Names', 'uptime'], ['Name', 'cannot'])].sort(), ['cannot', 'ksproxy']);
  assert.deepEqual([...ownWordsOf(['x Resume, 12', 'Name'], leaves)].sort(), ['ksproxy', 'name', 'resume']);
  // A text of the list that comes in adds its words: a 41st word would be counted.
  const forty = Array.from({ length: 39 }, (_, i) => `w${String.fromCharCode(97 + (i % 26))}${String.fromCharCode(97 + Math.floor(i / 26))}x`);
  assert.equal(ownWordsOf(forty, forty).size, 40);
  assert.equal(ownWordsOf([...forty, 'one more'], [...forty, 'one more']).size, 42);
  assert.equal(ownWordsOf(forty, [...forty, 'absent']).size, 40);
});

// The texts of a drawn page outside its dialogs (the screen), with the placeholders of its fields; and the texts of each open dialog.
const outsideDialogs = (node) => (node.tagName === 'DIALOG' ? [] : [...(node.childNodes.length === 0 && node.text !== '' ? [node.text] : []), ...node.childNodes.flatMap(outsideDialogs)]);
const screenText = (doc) => [...outsideDialogs(doc.body), ...nodesWhere(doc.body, (n) => n.getAttribute('placeholder') !== null && n.closest('[data-popup]') === null).map((n) => n.getAttribute('placeholder'))];
const dialogsOf = (doc) => nodesWhere(doc.body, (n) => n.tagName === 'DIALOG' && n.childNodes.length > 0);

// The limits: a screen has at most 36 words of its own (the Commands screen: its chrome, its sentences are counted apart), a popup 30,
// each counted on its own. A text behind a tap or in a tooltip or a name is not counted: only the text that is shown.
const SCREEN_WORDS = 36;
const POPUP_WORDS = 30;

test('at most 36 words of its own on each screen and 30 in each popup, data not counted', () => {
  const screens = [];
  const popups = [];
  for (const [hash, model] of scenes()) {
    const doc = draw(model);
    const own = ownWordsOf(screenText(doc), allWords());
    screens.push([hash, own.size]);
    assert.ok(own.size <= SCREEN_WORDS, `${hash}: ${own.size} words: ${[...own].join(' ')}`);
    for (const dialog of dialogsOf(doc)) {
      const inside = ownWordsOf(texts(dialog), allWords());
      popups.push([hash, inside.size]);
      assert.ok(inside.size <= POPUP_WORDS, `${hash} popup: ${inside.size} words: ${[...inside].join(' ')}`);
    }
  }
  assert.ok(screens.every(([, n]) => n >= 6));
  assert.ok(popups.length > 100);
  assert.ok(Math.max(...popups.map(([, n]) => n)) >= 5);
});

test('the Commands screen: its sentences are at most 20 words, and no option sentence is shown twice on one screen state', () => {
  const classOf = (doc, name) => nodesWhere(doc.body, (n) => n.getAttribute('class') === name).map((n) => n.textContent);
  for (const change of [() => {}, (ui) => { ui.search.commands = 'project'; }, (ui) => { ui.search.commands = 'log'; }, (ui) => { ui.search.commands = 'token'; }]) {
    const doc = draw(modelOf(manyProjects(), '#/commands', change));
    const [commandSentences, optionSentences] = [classOf(doc, 'what'), classOf(doc, 'text')];
    assert.ok(commandSentences.length > 0 && optionSentences.length > 0);
    for (const sentence of [...commandSentences, ...optionSentences].flatMap((text) => text.split(/(?<=[.!?])\s+/))) assert.ok(sentence.split(/\s+/).length <= 20, sentence);
    // (The sentence of the command --project is the same as that of the option, and is a sentence of a command: it stays.)
    assert.equal(new Set(optionSentences).size, optionSentences.length, 'an option sentence is shown twice');
    assert.equal(new Set(commandSentences).size, commandSentences.length, 'a command sentence is shown twice');
  }
});

test('no sentence: a text of its own is a word or a few, only a warning is longer', () => {
  const sentences = allWords().filter((w) => /[.!?]$/.test(w));
  // (The two tooltips of Rules have no full stop, as no message of one sentence has: they are only long.)
  assert.deepEqual(sentences.sort(), [WORDS.messages.ended, WORDS.messages.lost].sort());
  const long = allWords().filter((w) => w.split(' ').length > 4 && !Object.values(WORDS.warnings).includes(w));
  // (The pager and the tooltip of the pill are texts of the feature.)
  // (And the reason of the info icon that a target is not open: a tooltip, and a line shown only when the icon is pressed.)
  assert.deepEqual(long.sort(), [WORDS.messages.ended, WORDS.messages.lost, WORDS.newLine, WORDS.newLines, WORDS.why.noRule, WORDS.why.builtIn, WORDS.notHighlightedWhy.closed].sort());
});

// ------------------------------------------------------------------------------------- where each text comes from

// Every string and number of a value, and the keys of the JSON view of a target, which the screen shows too.
function dataOf(value, out, keys = false) {
  if (typeof value === 'string' || typeof value === 'number') out.add(String(value));
  else if (value instanceof Map) for (const [key, one] of value) { dataOf(key, out); dataOf(one, out, keys); }
  else if (value !== null && typeof value === 'object') {
    for (const [key, one] of Object.entries(value)) {
      if (keys && !Array.isArray(value)) out.add(key);
      dataOf(one, out, keys || key === 'json');
    }
  }
  return out;
}

const commandTexts = () => [...GROUPS, ...COMMANDS.flatMap((one) => [one.name, one.syntax, one.what,
  ...one.options.flatMap((o) => [o.flag, o.what]),
  ...(one.kinds === null ? [] : one.kinds.rows.flatMap((k) => [k.flag, k.label, k.what])),
  ...(one.formats === null ? [] : [...one.formats.fields.map((name) => `{${name}}`), one.formats.word]),
  ...one.examples.map((e) => e.text)])];

// What a screen may show: the words of the list, the texts of the Commands screen, the data of the model, the names of
// the kinds, and the commands that the page builds from the data to be copied.
function allowedFor(model) {
  const built = [agentOf(model).text, ...secretRows(model.data).flatMap((row) => Object.values(secretCommands(row)))];
  return [...allWords(), ...Object.values(WORDS.nouns).map((noun) => noun.slice(0, -1)), ...commandTexts(),
    ...dataOf(model.data, new Set()), ...dataOf(model.ui, new Set()), ...Object.values(KIND_NAMES), ...built.filter((one) => one !== null)]
    .filter((one) => /[A-Za-z]/.test(one)).sort((a, b) => b.length - a.length);
}

// The elements that hold data only, cut into pieces by the marks: a command, the text of a rule, the text of a test.
// (sw-m and sw-x are the sample letters ab of the legend of the marks: a picture of a mark, no word.)
const DATA_BOXES = ['rtext', 'hl-rule', 'hl-in', 'sw-m', 'sw-x'];
const isDataBox = (node) => node.tagName === 'PRE' || DATA_BOXES.includes(node.getAttribute('class'));

// Each shown text, title, aria-label and placeholder of a drawn page.
const spoken = (node) => [
  ...['title', 'aria-label', 'placeholder'].map((name) => node.getAttribute(name)).filter((one) => one !== null),
  ...(isDataBox(node) ? [] : [...(node.childNodes.length === 0 && node.text !== '' ? [node.text] : []), ...node.childNodes.flatMap(spoken)]),
];

// The texts that hold a word that is in none of the allowed ones. A date of a month and a size in bytes are made by the page.
function foreign(texts, allowed) {
  const escaped = allowed.map((one) => one.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));
  const known = new RegExp(`(?<![A-Za-z0-9])(?:${escaped.join('|')})(?![A-Za-z0-9])`, 'g');
  return texts.filter((text) => /[A-Za-z]/.test(text.replace(known, ' ')
    .replace(/\b\d{1,2} (Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sept?|Oct|Nov|Dec)\b|\d+B\b/g, ' ')));
}

test('the check of the texts finds a word that neither the lists nor the data have', () => {
  const allowed = ['Close', 'web1', 'No log lines'];
  assert.deepEqual(foreign(['Close', 'web1 3', 'No log lines', '15 Dec', '12B'], allowed), []);
  assert.deepEqual(foreign(['Shut', 'Close web1 now', 'No logs'], allowed), ['Shut', 'Close web1 now', 'No logs']);
});

test('every shown text, title and aria-label of every screen and popup is of words.js, of commands.js or of the data', () => {
  const banners = ['ended', 'lost', 'tabs', 'key'].map((key) => ['#/overview', modelOf(noProject(), '#/overview', (ui) => { ui.message = key; })]);
  const broken = modelOf(manyProjects(), '#/overview', (ui, data) => {
    data.projects.set('shop', { ...data.projects.get('shop'), error: PROJECT_ERRORS.notValid });
  });
  for (const [hash, model] of [...scenes(), ...banners, ['#/overview', broken]]) {
    assert.deepEqual(foreign(spoken(draw(model).body), allowedFor(model)), [], hash);
  }
});

// ------------------------------------------------------------------------------------------------ the cells

test('the cells of the page are those of logFields, for every entry of the golden test and the port events', () => {
  const entries = [...logEntries(), ...portEntries()];
  assert.ok(entries.length > 100, String(entries.length));
  let lines = 0;
  for (const [label, entry] of entries) {
    for (const options of [{ project: null, several: true, verbose: false }, { project: 'shop', several: true, verbose: false }]) {
      const cells = logFields(entry, options);
      if (cells === null) continue;
      lines += 1;
      // (ms is today of the model, NOW: the Time cell shows a day before the time for a line of another day, see the views test.)
      const line = logLine({ project: options.project ?? 'default', at: '1:1:1', ms: NOW, cells });
      // The line of the stream holds the finished cells, cut only when they are longer than the table holds.
      assert.equal(line.time, cells.time, label);
      assert.equal(line.kind, cells.kind, label);
      assert.equal(line.name, cells.name, label);
      assert.equal(line.status, cells.status, label);
      assert.equal(line.duration, cells.duration, label);
      assert.equal(line.command, cells.command.length > CELL_MAX ? `${cells.command.slice(0, CELL_MAX - 1)}…` : cells.command, label);
      // And the table shows exactly those cells, in the order of the columns.
      const doc = draw(modelOf([{ t: 'projects', names: ['shop'], problem: false }, line]));
      const row = nodesWhere(doc.body, (n) => n.tagName === 'TR' && n.getAttribute('data-act') === 'row')[0];
      assert.deepEqual(row.childNodes.map((td) => td.textContent), [line.time, line.kind, line.name, line.status, line.duration, line.command], label);
    }
  }
  assert.ok(lines > 150, String(lines));
  // A connection of a port has no line at all.
  assert.equal(logFields(portEntries()[2][1], { several: true }), null);
});

test('state.js makes the lines of the golden entries: the line of the stream equals logFields', async () => {
  const root = tempDir('ks-page-golden-');
  const env = { KSPROXY_CONFIG_DIR: path.join(root, 'config'), KSPROXY_STATE_DIR: path.join(root, 'state') };
  fs.mkdirSync(path.dirname(inventoryPath(withProject(env, 'shop'))), { recursive: true });
  fs.writeFileSync(inventoryPath(withProject(env, 'shop')), JSON.stringify({ targets: { ssh: [{ name: 'web1', host: 'web1.example.com', allow: ['uptime'] }] } }));
  const file = auditLogPath(withProject(env, 'shop'));
  fs.mkdirSync(path.dirname(file), { recursive: true });
  const now = Date.now();
  const entries = [...logEntries(), ...portEntries()].filter(([, entry]) => entry.ts !== undefined).slice(0, 120)
    .map(([label, entry], i) => [label, { ...entry, ts: new Date(now - (200 - i) * 1000).toISOString() }]);
  fs.writeFileSync(file, entries.map(([, entry]) => `${JSON.stringify(entry)}\n`).join(''));
  const state = makeState(env, { followMs: 20, sessionMs: 40, waitMs: 300 });
  state.open(() => {});
  try {
    await waitFor(() => state.picture().some((l) => l.t === 'log'), 5000, 'the first read');
    const logs = state.picture().filter((l) => l.t === 'log');
    const expected = entries.map(([, entry]) => logFields(bare(entry), { project: 'shop', several: true })).filter((cells) => cells !== null);
    assert.ok(expected.length > 50);
    const text = (cells) => [cells.kind, cells.name, cells.status, cells.duration, cells.command.length > CELL_MAX ? `${cells.command.slice(0, CELL_MAX - 1)}…` : cells.command];
    assert.deepEqual(logs.map((l) => [l.kind, l.name, l.status, l.duration, l.command]).sort(), expected.map(text).sort());
    // The page draws these lines as they are.
    const store = newStore();
    for (const line of state.picture()) apply(store, line);
    release(store, 0, false);
    assert.equal(store.rows.length, expected.length);
  } finally {
    state.close();
  }
});

// ------------------------------------------------------------------------------------------------- no host

const NEVER = [MARK, ...CONNECTION.filter((piece) => piece !== '18082')];

test('no screen holds a host, a port, a user, a database, a folder, a file, a program, a tunnel or a jump of a target', async () => {
  const full = {
    ...FULL,
    extraCaFiles: [`/home/someone/${MARK}-ca.pem`],
    portforwards: { ssh: [{ ...FULL.portforwards.ssh[0], description: 'shop tunnel' }] },
  };
  const root = tempDir('ks-page-host-');
  const env = { KSPROXY_CONFIG_DIR: path.join(root, 'config'), KSPROXY_STATE_DIR: path.join(root, 'state') };
  for (const name of ['shop', 'default']) {
    const file = inventoryPath(withProject(env, name === 'default' ? null : name));
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, JSON.stringify(full));
  }
  const ts = (ms) => new Date(Date.now() - ms).toISOString();
  const opening = (kind, target, ago) => ({ ts: ts(ago), event: 'target_opening', kind, target, message: `${MARK} web1.example.com:22 via bastion1` });
  const logFile = auditLogPath(withProject(env, 'shop'));
  fs.mkdirSync(path.dirname(logFile), { recursive: true });
  const entries = [
    opening('ssh', 'web1', 9000), opening('pg', 'pg', 8000), opening('kube', 'kube1', 7000), opening('fwd', 'shop-way', 6000),
    { ts: ts(5000), event: 'target_up', kind: 'ssh', target: 'web1' },
    { ts: ts(4000), event: 'session_start', pid: process.pid },
    { ts: ts(300), tool: 'ssh_exec', kind: 'ssh', target: 'web1', command: 'uptime', decision: 'allowed', rule: 'uptime', exitCode: 0, durationMs: 300 },
    { ts: ts(200), tool: 'ssh_exec', kind: 'ssh', target: 'web1', command: 'reboot', decision: 'refused', short: 'not on allowlist', reason: 'no' },
  ];
  fs.writeFileSync(logFile, entries.map((entry) => `${JSON.stringify(entry)}\n`).join(''));
  const items = readProjects(env).projects.find((p) => p.name === 'shop').targets;
  const dir = sessionDir(withProject(env, 'shop'));
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, 'session.json'), JSON.stringify({
    version: 1,
    project: 'shop',
    pid: process.pid,
    startedAt: ts(60000),
    targets: items.filter((t) => t.kind !== 'mcp').map((t) => ({ ...t.target, kind: t.kind, state: 'up', extra: MARK })),
    forwards: [{ name: 'shop-way', description: MARK, state: 'up' }],
    secret: MARK,
  }));
  fs.mkdirSync(listenDir(env), { recursive: true });
  newToken(env);
  fs.writeFileSync(path.join(listenDir(env), 'listen.json'), JSON.stringify({
    version: 1, pid: process.pid, addresses: ['127.0.0.1:7777'], tls: true, secret: MARK, clients: [{
      from: '127.0.0.1', client: 'claude-code', firstSeen: null, lastCall: null, calls: 2, open: 1, wrong: 1, projects: ['shop'], secret: MARK,
    }],
  }));
  const state = makeState(env, { followMs: 20, sessionMs: 40, waitMs: 300 });
  state.told({ project: 'shop' });
  state.told({ secrets: { project: 'shop', items: [{ name: 'PG_PASS', source: 'command', since: '2026-12-01', value: MARK, command: [MARK] }] } });
  state.told({ remembered: [{ name: 'OLD', since: '2026-10-03', value: MARK }] });
  state.open(() => {});
  try {
    await waitFor(() => {
      const picture = state.picture();
      return picture.some((l) => l.t === 'listener' && l.on) && picture.some((l) => l.t === 'project' && l.project === 'shop' && l.word === PROJECT_WORDS.here);
    }, 5000, 'the picture').catch((err) => {
      const types = {};
      for (const l of state.picture()) types[l.t] = (types[l.t] ?? 0) + 1;
      throw new Error(`${err.message}: ${JSON.stringify(types)} ${JSON.stringify(state.picture().filter((l) => l.t === 'project' || l.t === 'listener'))}`);
    });
    const lines = state.picture();
    assert.ok(lines.filter((l) => l.t === 'target').length > 30);
    const store = newStore();
    for (const line of lines) apply(store, line);
    release(store, 0, false);
    const records = new Map(lines.filter((l) => l.t === 'log').map((l) => [`${l.project} ${l.at}`, state.record(l.project, l.at)]));
    const everyTarget = [...store.targets.values()].map((t) => `#/targets/${t.project}/${t.kind}/${t.name}`);
    const forwards = [...store.forwards.values()].map((f) => `#/targets/${f.project}/fwd/${f.name}`);
    let screens = 0;
    for (const hash of [...SCREENS, ...everyTarget, ...forwards]) {
      for (const [key, record] of [[null, null], ...records]) {
        for (const machine of ['here', 'other']) {
          // The Settings of a target as a table and as JSON: the JSON view is the entry as written, with a mark in every hidden field.
          for (const view of hash.startsWith('#/targets/') ? ['table', 'json'] : ['table']) {
            const ui = newUi(routeOf(hash));
            ui.record = record;
            ui.selected = key;
            ui.agent.machine = machine;
            ui.settingsView = view;
            ui.secret = [...store.secrets.values()].flatMap((s) => s.items.map((i) => `${s.project}\u0000${i.name}`))[0] ?? null;
            const text = JSON.stringify(shown(draw({ data: store, ui, now: Date.now() })));
            // A piece of only digits (a port) is looked for as a whole number, outside the places dev:inode:offset and the clock
            // times of the lines: the inode and device of a log file differ from run to run and can hold 6443 or 9200 by chance.
            const plain = text.replace(/\d+:\d+:\d+/g, ' ');
            for (const piece of NEVER) assert.ok(!(/^\d+$/.test(piece) ? new RegExp(`(?<!\\d)${piece}(?!\\d)`).test(plain) : text.includes(piece)), `${hash} ${view}: ${piece}`);
            screens += 1;
          }
          if (key !== null && hash !== '#/logs') break;
        }
      }
    }
    assert.ok(screens > 200);
    // The settings are those of fieldsOf: what the page shows of a target is there, and only that.
    const targetsText = JSON.stringify(shown(draw({ data: store, ui: newUi(routeOf('#/targets/shop/pg/pg')), now: Date.now() })));
    assert.ok(targetsText.includes('shop db'));
    assert.ok(targetsText.includes('readOnly'));
    // The JSON view of the same target: the entry as written, the variable of its password, and no connection.
    const ui = newUi(routeOf('#/targets/shop/pg/pg'));
    ui.settingsView = 'json';
    const jsonText = shown(draw({ data: store, ui, now: Date.now() }));
    for (const piece of ['"passwordEnv"', '"PG_PASS"', '"host"', '"database"', '"[hidden]"', '"shop db"']) assert.ok(jsonText.includes(piece), piece);
    assert.ok(!store.targets.get(targetKey('shop', 'pg', 'pg')).json.host.includes('192'));
  } finally {
    state.close();
  }
});

test('no screen holds a host, in a text or in any attribute, when the lines hold a marker in every field that a later version could add', () => {
  const extra = { host: `${MARK}-host`, url: `${MARK}-url`, tunnel: `${MARK}-tunnel`, user: `${MARK}-user`, raw: { host: `${MARK}-raw` } };
  const lines = manyProjects().map((l) => (['target', 'project', 'forward', 'secrets', 'counts', 'log', 'listener'].includes(l.t) ? { ...l, ...extra } : l));
  for (const hash of [...SCREENS, '#/targets/billing/pg/billing-db', '#/targets/billing/fwd/grafana-ui']) {
    for (const view of ['table', 'json']) {
      const doc = draw(modelOf(lines, hash, (ui) => { ui.settingsView = view; ui.record = { ...recordOf('billing', '1:1:100', call()), ...extra }; ui.secret = 'billing\u0000BILLING_DB_PASSWORD'; }));
      assert.ok(!JSON.stringify(shown(doc)).includes(MARK), `${hash} ${view}`);
      assert.ok(doc.body.textContent.length > 50);
    }
  }
  assert.ok(new FakeDocument().body.textContent === 'old text of the file');
  assert.ok(logOf('billing', call(), '1:1:1').t === 'log');
});

test('shown holds the value of every attribute, so a title with the raw line would be seen', () => {
  const doc = draw(modelOf(oneProject(), '#/logs'));
  const all = shown(doc);
  assert.ok(all.includes('#/logs'));
  assert.ok(all.some((v) => v === 'Search'));
  assert.ok(all.some((v) => v.includes('reboot')));
});

test('the paths of node and of the script are on the Agents screen only, and only with Full paths on, for the machine here', () => {
  const lines = manyProjects();
  for (const hash of [...SCREENS, '#/targets/billing/pg/billing-db', '#/targets/billing/fwd/grafana-ui']) {
    for (const full of [false, true]) {
      for (const machine of ['here', 'other']) {
        const text = JSON.stringify(shown(draw(modelOf(lines, hash, (ui) => { ui.full = full; ui.agent.machine = machine; })))).concat(JSON.stringify(shown(draw(modelOf(lines, hash, (ui) => { ui.full = full; ui.agent.machine = machine; ui.agent.program = 'json'; })))));
        const there = text.includes(NODE_PATH) && text.includes(BIN_PATH);
        assert.equal(text.includes(NODE_PATH), text.includes(BIN_PATH), hash);
        assert.equal(there, hash === '#/agents' && full && machine === 'here', `${hash} ${full} ${machine}`);
      }
    }
  }
});
