import { test } from 'node:test';
import assert from 'node:assert/strict';
import { makeStartTable } from '../src/start/start-table.js';
import './guard.js';

const TS = '2026-11-20T12:18:40.000Z';
const TARGETS = [
  {
    project: null, target: 'shop-live', kind: 'my', description: 'Shop database, read only',
  },
  {
    project: null, target: 'jira', kind: 'mcp', description: 'Jira',
  },
  {
    project: null, target: 'confluence', kind: 'mcp', description: 'Confluence',
  },
  {
    project: null, target: 'grafana', kind: 'http', description: 'Dashboards',
  },
];
const entry = (event, kind, target, extra = {}) => ({
  ts: TS, event, kind, target, ...extra,
});

test('the table of the opening: a header, a row for each target, the summary with an empty line before and after', async () => {
  const table = makeStartTable({ targets: TARGETS, projects: [null] });
  assert.equal(table.header({}), 'KIND  STATUS   NAME        DESCRIPTION               ALLOWED');
  // The header is given once.
  assert.equal(table.header({}), null);
  assert.equal(table.running, true);
  assert.equal(table.row(entry('target_up', 'mysql', 'shop-live', { description: 'Shop database, read only', count: '6 rules' })), 'my    UP       shop-live   Shop database, read only  6 rules');
  assert.equal(table.row(entry('target_up', 'mcp', 'jira', { description: 'Jira', count: '10 of 63 tools' })), 'mcp   UP       jira        Jira                      10 of 63 tools');
  assert.equal(table.row(entry('target_skipped', 'http', 'grafana', { message: 'SHOP_GRAFANA_TOKEN is not set' })), 'http  SKIPPED  grafana     Dashboards                SHOP_GRAFANA_TOKEN is not set');
  // WARN and REVIEW: the text in the last column, no description.
  assert.equal(table.row(entry('target_warn', 'mcp', 'jira', { message: 'allow[1]: the MCP server does not list the tool missing' })), 'mcp   WARN     jira' + ' '.repeat(34) + 'allow[1]: the MCP server does not list the tool missing');
  assert.equal(table.row(entry('target_review', 'mcp', 'jira', { message: 'reviewer ops, accepts low' })), 'mcp   REVIEW   jira' + ' '.repeat(34) + 'reviewer ops, accepts low');
  // OPENING: the description, the last column empty, so the line ends after the description.
  assert.equal(table.row(entry('target_opening', 'mcp', 'confluence', { message: 'Confluence' })), 'mcp   OPENING  confluence  Confluence');
  // A line that a target says: an empty status, the text where the description begins, never cut.
  assert.equal(table.said({ kind: 'mcp', target: 'jira', text: `open this address in a browser to log in: ${'x'.repeat(300)}` }), `mcp            jira        open this address in a browser to log in: ${'x'.repeat(300)}`);
  // The summary counts the rows on the screen: jira's WARN after its UP leaves it up, and confluence, with only its
  // OPENING row, is not counted.
  const written = [];
  await table.finish(null, (text) => written.push(text));
  assert.deepEqual(written, ['\n3 targets: 2 up, 1 skipped\n\n']);
  assert.equal(table.running, false);
});

test('a row of a target that the table does not know has no description, and an UP entry without a count no last column', () => {
  const table = makeStartTable({ targets: TARGETS, projects: [null] });
  table.header({});
  assert.equal(table.row(entry('target_up', 'mcp', 'other')), 'mcp   UP       other');
});

test('the summary: one target, no skipped part, nothing when nothing is up', async () => {
  const one = makeStartTable({ targets: TARGETS.slice(0, 1), projects: [null] });
  const written = [];
  one.header({});
  one.row(entry('target_up', 'mysql', 'shop-live', { count: '6 rules' }));
  await one.finish(null, (text) => written.push(text));
  assert.deepEqual(written, ['\n1 target: 1 up\n\n']);
  const none = makeStartTable({ targets: TARGETS.slice(0, 2), projects: [null] });
  none.header({});
  none.row(entry('target_skipped', 'mysql', 'shop-live', { message: 'no' }));
  // A WARN before a SKIPPED row, such as a warning of a rule, leaves the target skipped.
  none.row(entry('target_warn', 'mcp', 'jira', { message: 'allow[0]: a warning' }));
  none.row(entry('target_skipped', 'mcp', 'jira', { message: 'no' }));
  await none.finish(null, (text) => written.push(text));
  assert.equal(written.length, 1, 'no summary when nothing opened: the text of today stays');
});

test('the summary counts the rows on the screen: a target with only WARN rows is with a warning, a part of 0 is left out', async () => {
  const names = ['a', 'b', 'c', 'd', 'e', 'f'];
  const table = makeStartTable({ targets: names.map((target) => ({ project: null, target, kind: 'live' })), projects: [null] });
  table.header({});
  const row = (event, target, message = 'text') => table.row(entry(event, 'live', target, { message }));
  row('target_up', 'a');
  // b opened with a warning in place of UP, after a warning of a rule: only WARN rows.
  row('target_warn', 'b');
  row('target_warn', 'b');
  row('target_skipped', 'c');
  // d: a warning of a rule, UP, then a warning of its open: up.
  row('target_warn', 'd');
  row('target_up', 'd');
  row('target_warn', 'd');
  row('target_review', 'd');
  // e: a warning of a rule, then SKIPPED.
  row('target_warn', 'e');
  row('target_skipped', 'e');
  // f: only an OPENING row, as when a stop came while it opened: not counted.
  row('target_opening', 'f');
  const written = [];
  await table.finish(null, (text) => written.push(text));
  assert.deepEqual(written, ['\n5 targets: 2 up, 1 with a warning, 2 skipped\n\n']);

  // Only targets with a warning: the parts of 0 are left out, and the summary is written, as they are open.
  const warned = makeStartTable({ targets: [{ project: null, target: 'w', kind: 'live' }], projects: [null] });
  warned.header({});
  warned.row(entry('target_warn', 'live', 'w', { message: 'opened with a warning' }));
  await warned.finish(null, (text) => written.push(text));
  assert.deepEqual(written.slice(1), ['\n1 target: 1 with a warning\n\n']);
});

test('a said line is cut at the width when one is given, as the output of another program is; without a width never', () => {
  const table = makeStartTable({ targets: TARGETS, projects: [null] });
  table.header({});
  const text = `stderr: ${'x'.repeat(100)}`;
  const head = 'mcp            jira        ';
  const cut = table.said({ kind: 'mcp', target: 'jira', text }, { project: null, width: 60 });
  assert.equal(cut, `${head}stderr: ${'x'.repeat(60 - head.length - 9)}…`);
  assert.equal(cut.length, 60);
  // A line that fits is whole, and cleaned as any said line.
  assert.equal(table.said({ kind: 'mcp', target: 'jira', text: 'stderr: a\u001b[2Jb' }, { width: 60 }), `${head}stderr: a\\u001b[2Jb`);
  assert.equal(table.said({ kind: 'mcp', target: 'jira', text }), `${head}${text}`);
});

test('no description on any target: no DESCRIPTION column, and a said line begins where ALLOWED does', () => {
  const table = makeStartTable({ targets: [{ project: null, target: 'web1', kind: 'ssh' }], projects: [null] });
  assert.equal(table.header({}), 'KIND  STATUS   NAME  ALLOWED');
  assert.equal(table.row(entry('target_up', 'ssh', 'web1', { count: 'everything allowed' })), 'ssh   UP       web1  everything allowed');
  assert.equal(table.row(entry('target_opening', 'ssh', 'web1', { message: '' })), 'ssh   OPENING  web1');
  assert.equal(table.said({ kind: 'ssh', target: 'web1', text: 'hello' }), 'ssh            web1  hello');
});

test('the widths: a long name and a long description are cut at 40 with an ellipsis, a wide sign counts two places', () => {
  const name = `n${'a'.repeat(50)}`;
  const description = `${'d'.repeat(45)}`;
  const table = makeStartTable({ targets: [{ project: null, target: name, kind: 'loc', description }, { project: null, target: 'x', kind: 'loc', description: '数据库' }], projects: [null] });
  const header = table.header({});
  assert.equal(header, `KIND  STATUS   NAME${' '.repeat(38)}DESCRIPTION${' '.repeat(31)}ALLOWED`);
  assert.equal(table.row(entry('target_up', 'local', name, { count: '1 rule' })), `loc   UP       ${'n'}${'a'.repeat(38)}…  ${'d'.repeat(39)}…  1 rule`);
  // 数据库 takes six places: the column after it stays in its place.
  const wide = table.row(entry('target_up', 'local', 'x', { count: '2 rules' }));
  assert.equal(wide, `loc   UP       x${' '.repeat(41)}数据库${' '.repeat(36)}2 rules`);
});

test('the widths: combining marks, variation selectors and tag signs take no place, an old script one, the column stays', () => {
  const marks = 'Cafe\u0301 cre\u0300me bru\u0302le\u0301e';
  const flag = '\u{1f3f4}\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f} \u2764\ufe0f';
  const old = '\u{10330}\u{10331}\u{10332}';
  const table = makeStartTable({
    targets: [
      { project: null, target: 'a', kind: 'loc', description: marks },
      { project: null, target: 'b', kind: 'loc', description: flag },
      { project: null, target: 'c', kind: 'loc', description: old },
    ],
    projects: [null],
  });
  // The longest description, marks, takes 17 places.
  assert.equal(table.header({}), `KIND  STATUS   NAME  DESCRIPTION${' '.repeat(8)}ALLOWED`);
  assert.equal(table.row(entry('target_up', 'local', 'a', { description: marks, count: '1 rule' })), `loc   UP       a     ${marks}  1 rule`);
  // The flag takes two places, a space one, the heart two.
  assert.equal(table.row(entry('target_up', 'local', 'b', { description: flag, count: '1 rule' })), `loc   UP       b     ${flag}${' '.repeat(14)}1 rule`);
  // A letter of an old script takes one place.
  assert.equal(table.row(entry('target_up', 'local', 'c', { description: old, count: '1 rule' })), `loc   UP       c     ${old}${' '.repeat(16)}1 rule`);
});

test('a row is cleaned, cut at the width with an ellipsis and coloured as a log line; the header never is coloured', () => {
  const table = makeStartTable({ targets: [{ project: null, target: 'web1', kind: 'ssh', description: 'Web\u001b[31m' }], projects: [null] });
  assert.equal(table.header({ width: 20 }), 'KIND  STATUS   NAME…');
  const row = table.row(entry('target_up', 'ssh', 'web1', { count: '1\u0007 rule' }), { color: true });
  assert.equal(row, 'ssh   \u001b[32mUP\u001b[0m       web1  Web\\u001b[31m  1\\u0007 rule');
  assert.equal(table.row(entry('target_skipped', 'ssh', 'web1', { message: 'x'.repeat(100) }), { width: 40 }), `ssh   SKIPPED  web1  Web\\u001b[31m  ${'x'.repeat(3)}…`);
});

test('several projects: the name is PROJECT/TARGET, the summary counts every project and waits for all of them', async () => {
  const table = makeStartTable({
    targets: [{ project: 'shop', target: 'db', kind: 'pg' }, { project: null, target: 'web1', kind: 'ssh', description: 'Web' }],
    projects: ['shop', null],
    several: true,
  });
  assert.equal(table.header({}), 'KIND  STATUS   NAME          DESCRIPTION  ALLOWED');
  assert.equal(table.row(entry('target_up', 'postgres', 'db', { count: '2 rules' }), { project: 'shop' }), 'pg    UP       shop/db' + ' '.repeat(20) + '2 rules');
  assert.equal(table.row(entry('target_up', 'ssh', 'web1', { description: 'Web', count: '1 rule' }), { project: null }), 'ssh   UP       default/web1  Web' + ' '.repeat(10) + '1 rule');
  assert.equal(table.said({ kind: 'ssh', target: 'web1', text: 'hi' }, { project: null }), 'ssh            default/web1  hi');
  // A target of the same name in another project is a target of its own.
  table.row(entry('target_skipped', 'postgres', 'db', { message: 'no' }), { project: null });
  const written = [];
  let firstDone = false;
  const first = table.finish('shop', (text) => written.push(text)).then(() => { firstDone = true; });
  await Promise.resolve();
  assert.equal(firstDone, false, 'a project waits for the others');
  assert.equal(table.running, true);
  await table.finish(null, (text) => written.push(text));
  await first;
  assert.deepEqual(written, ['\n3 targets: 2 up, 1 skipped\n\n']);
  // A second finish of a project changes nothing.
  await table.finish('shop', (text) => written.push(text));
  assert.equal(written.length, 1);
});

test('the ports of the owner: rows of the kind fwd, the local address in the last column, counted apart from the targets', async () => {
  const targets = [
    { project: null, target: 'billing-db', kind: 'pg', description: 'Billing' },
    { project: null, target: 'admin-ui', kind: 'fwd', description: 'The admin page' },
    { project: null, target: 'jump-ui', kind: 'fwd', description: '' },
  ];
  const table = makeStartTable({ targets, projects: [null] });
  // The widths take the ports in, so that no row of one moves a column.
  assert.equal(table.header({}), 'KIND  STATUS   NAME        DESCRIPTION     ALLOWED');
  assert.equal(table.row(entry('target_up', 'postgres', 'billing-db', { description: 'Billing', count: '2 rules' })), 'pg    UP       billing-db  Billing         2 rules');
  assert.equal(table.row(entry('target_opening', 'fwd', 'admin-ui', { message: 'The admin page' })), 'fwd   OPENING  admin-ui    The admin page');
  assert.equal(table.row(entry('target_up', 'fwd', 'admin-ui', { description: 'The admin page', count: '127.0.0.1:15432' })), 'fwd   UP       admin-ui    The admin page  127.0.0.1:15432');
  assert.equal(table.row(entry('target_warn', 'fwd', 'admin-ui', { message: 'a warning' })), `fwd   WARN     admin-ui${' '.repeat(20)}a warning`);
  assert.equal(table.row(entry('target_skipped', 'fwd', 'jump-ui', { message: 'port 15434 could not be opened: EADDRINUSE' })), `fwd   SKIPPED  jump-ui${' '.repeat(21)}port 15434 could not be opened: EADDRINUSE`);
  const written = [];
  await table.finish(null, (text) => written.push(text));
  assert.deepEqual(written, ['\n1 target: 1 up; 2 ports: 1 up, 1 skipped\n\n']);

  // Only ports, and only one of them: no part for the targets. A skipped target beside an open port: both are said.
  const only = makeStartTable({ targets: targets.slice(1, 2), projects: [null] });
  only.header({});
  only.row(entry('target_up', 'fwd', 'admin-ui', { count: '127.0.0.1:15432' }));
  await only.finish(null, (text) => written.push(text));
  const beside = makeStartTable({ targets, projects: [null] });
  beside.header({});
  beside.row(entry('target_skipped', 'postgres', 'billing-db', { message: 'no' }));
  beside.row(entry('target_up', 'fwd', 'admin-ui', { count: '127.0.0.1:15432' }));
  await beside.finish(null, (text) => written.push(text));
  // Nothing open, neither a target nor a port: no summary.
  const none = makeStartTable({ targets, projects: [null] });
  none.header({});
  none.row(entry('target_skipped', 'fwd', 'admin-ui', { message: 'no' }));
  await none.finish(null, (text) => written.push(text));
  assert.deepEqual(written.slice(1), ['\n1 port: 1 up\n\n', '\n1 target: 1 skipped; 1 port: 1 up\n\n']);
});

test('close ends the table without a summary and frees every project that waits', async () => {
  const table = makeStartTable({ targets: TARGETS, projects: ['a', 'b'], several: true });
  table.header({});
  const written = [];
  table.row(entry('target_up', 'mcp', 'jira'), { project: 'a' });
  const waiting = table.finish('a', (text) => written.push(text));
  table.close();
  await waiting;
  assert.equal(table.running, false);
  await table.finish('b', (text) => written.push(text));
  assert.deepEqual(written, []);
  // A table closed before its header gives no header.
  const early = makeStartTable({ targets: TARGETS, projects: [null] });
  early.close();
  assert.equal(early.header({}), null);
  assert.equal(early.running, false);
});
