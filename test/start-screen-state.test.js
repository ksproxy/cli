import test from 'node:test';
import assert from 'node:assert/strict';
import { makeState, summaryOf, KEPT_ROWS } from '../src/start-screen/state.js';

const target = (name, project = null, kind = 'ssh', description = '') => ({
  project, target: name, kind, description,
});
const row = (id, text, extra = {}) => ({
  id, text: ` ${text}`, project: null, ...extra,
});
const withTargets = (...names) => {
  const api = makeState({ label: 'default' });
  api.setTargets(names.map((name) => target(name)));
  return api;
};
const byName = (api, name) => api.s.targets.find((one) => one.name === name);

test('a new state: empty, following the log, nothing selected', () => {
  const api = makeState({ label: 'acme' });
  assert.equal(api.s.label, 'acme');
  assert.deepEqual(api.s.targets, []);
  assert.deepEqual(api.s.rows, []);
  assert.equal(api.s.focus, 'log');
  assert.equal(api.s.follow, true);
  assert.equal(api.s.sel, null);
  assert.equal(api.s.mode, null);
  assert.equal(api.s.note, '');
  assert.equal(api.dividerText(), 'following');
  assert.equal(KEPT_ROWS, 5000);
});

test('setTargets: each target once, by project and name; texts are cleaned', () => {
  const api = makeState({ label: 'default' });
  api.setTargets([target('web1'), target('web1'), target('web1', 'acme'), target('db1', null, 'postgres', 'shop db')]);
  assert.deepEqual(api.s.targets.map((one) => [one.project, one.name, one.kind, one.description]), [
    [null, 'web1', 'ssh', ''], ['acme', 'web1', 'ssh', ''], [null, 'db1', 'postgres', 'shop db'],
  ]);
  assert.equal(byName(api, 'db1').status, undefined);
  api.setTargets([target('x\u001b[2Jy', null, 'ssh', 'a\rb')]);
  const cleaned = api.s.targets.at(-1);
  assert.equal(cleaned.name, 'x\\u001b[2Jy');
  assert.equal(cleaned.description, 'a\\u000db');
  api.setTargets([{ project: undefined, target: 'bastion1', kind: undefined, description: undefined }]);
  assert.equal(api.s.targets.at(-1).kind, '');
  assert.equal(api.s.targets.at(-1).project, null);
});

test('applyEntry: opening, up, recovered, reconnect, skipped and down set the status and the texts', () => {
  const api = withTargets('web1');
  const web1 = byName(api, 'web1');
  api.applyEntry({ event: 'target_opening', target: 'web1' }, null);
  assert.equal(web1.status, 'OPENING');
  api.applyEntry({ event: 'target_up', target: 'web1', count: '3 allowed' }, null);
  assert.equal(web1.status, 'UP');
  assert.equal(web1.count, '3 allowed');
  assert.equal(web1.text, '');
  api.applyEntry({ event: 'target_down', target: 'web1', message: 'connection lost' }, null);
  assert.equal(web1.status, 'DOWN');
  assert.equal(web1.reason, 'connection lost');
  assert.equal(web1.text, '');
  api.applyEntry({ event: 'target_reconnect', target: 'web1' }, null);
  assert.equal(web1.status, 'OPENING');
  assert.equal(web1.text, '');
  assert.equal(web1.reason, 'connection lost');
  // up without a count keeps the count, and clears the reason
  api.applyEntry({ event: 'target_recovered', target: 'web1' }, null);
  assert.equal(web1.status, 'UP');
  assert.equal(web1.count, '3 allowed');
  assert.equal(web1.reason, '');
  api.applyEntry({ event: 'target_skipped', target: 'web1', message: 'no key' }, null);
  assert.equal(web1.status, 'SKIPPED');
  assert.equal(web1.text, 'no key');
  assert.equal(web1.reason, 'no key');
});

test('applyEntry: warn and review lines stand only for a target that has no word beyond opening', () => {
  const api = withTargets('web1', 'db1', 'bastion1');
  api.applyEntry({ event: 'target_warn', target: 'web1', message: 'slow key' }, null);
  assert.equal(byName(api, 'web1').status, 'WARN');
  assert.equal(byName(api, 'web1').text, 'slow key');
  api.applyEntry({ event: 'target_opening', target: 'db1' }, null);
  api.applyEntry({ event: 'target_review', target: 'db1', message: 'review on' }, null);
  assert.equal(byName(api, 'db1').status, 'OPENING');
  assert.equal(byName(api, 'db1').text, 'review on');
  api.applyEntry({ event: 'target_up', target: 'bastion1' }, null);
  api.applyEntry({ event: 'target_warn', target: 'bastion1', message: 'late' }, null);
  api.applyEntry({ event: 'target_review', target: 'bastion1', message: 'late' }, null);
  assert.equal(byName(api, 'bastion1').status, 'UP');
  assert.equal(byName(api, 'bastion1').text, '');
});

test('applyEntry: an unknown target of a status line is added, any other line of an unknown target is ignored; texts are cleaned', () => {
  const api = makeState({ label: 'default' });
  api.applyEntry({ event: 'call', target: 'web1' }, null);
  api.applyEntry({ event: 'target_wat', target: 'web1' }, null);
  api.applyEntry({ event: 'target_up', target: 7 }, null);
  api.applyEntry({ target: 'web1' }, null);
  api.applyEntry({ event: 'session_start' }, null);
  assert.deepEqual(api.s.targets, []);
  api.applyEntry({ event: 'target_up', target: 'web1', kind: 'ssh' }, 'acme');
  api.applyEntry({ event: 'target_warn', target: 'db1' }, null);
  api.applyEntry({ event: 'target_review', target: 'bastion1', message: 'x\u001b]0;t\u0007' }, null);
  assert.deepEqual(api.s.targets.map((one) => [one.project, one.name, one.kind, one.status]), [
    ['acme', 'web1', 'ssh', 'UP'], [null, 'db1', '', 'WARN'], [null, 'bastion1', '', undefined],
  ]);
  assert.equal(byName(api, 'bastion1').text, 'x\\u001b]0;t\\u0007');
  // A call of a known target changes nothing.
  api.applyEntry({ event: 'call', target: 'web1' }, 'acme');
  assert.equal(api.s.targets[0].status, 'UP');
});

test('summaryOf: the counts of the header', () => {
  assert.equal(summaryOf([]), '0 targets');
  assert.equal(summaryOf([{ status: undefined }]), '1 target');
  const list = ['UP', 'UP', 'UP', 'DOWN', 'SKIPPED', 'WARN', 'OPENING', undefined].map((status) => ({ status }));
  assert.equal(summaryOf(list), '8 targets: 3 up, 1 down, 1 skipped, 1 with a warning, 1 opening');
  assert.equal(summaryOf([{ status: 'UP' }, { status: 'DOWN' }]), '2 targets: 1 up, 1 down');
});

test('addRow: rows are kept in order, cleaned, one line; a row with a kept id is changed in place', () => {
  const api = makeState({ label: 'default' });
  api.addRow(row(1, 'one'));
  api.addRow(row(2, 'two\nlines\u001b[2J', { said: { text: 'x' } }));
  assert.deepEqual(api.s.rows.map((one) => one.text), [' one', ' two lines\\u001b[2J']);
  api.addRow(row(1, 'one: finished', { entry: { event: 'call' } }));
  assert.equal(api.s.rows.length, 2);
  assert.equal(api.s.rows[0].text, ' one: finished');
  assert.deepEqual(api.s.rows[0].entry, { event: 'call' });
  assert.equal(api.rowOf(2).text, ' two lines\\u001b[2J');
  assert.equal(api.rowOf(99), undefined);
  api.addRow({ id: 3, text: undefined });
  assert.equal(api.rowOf(3).text, '');
});

test('addRow: only the last KEPT_ROWS rows are kept', () => {
  const api = makeState({ label: 'default' });
  for (let id = 1; id <= KEPT_ROWS + 3; id += 1) api.addRow(row(id, `line ${id}`));
  assert.equal(api.s.rows.length, KEPT_ROWS);
  assert.equal(api.s.rows[0].id, 4);
  assert.equal(api.s.rows.at(-1).id, KEPT_ROWS + 3);
});

test('fresh lines: counted while paused, and with a search only the rows that match', () => {
  const api = makeState({ label: 'default' });
  api.addRow(row(1, 'uptime web1'));
  assert.equal(api.s.fresh, 0);
  api.moveLog(-1);
  assert.equal(api.s.follow, false);
  api.addRow(row(2, 'df -h web1'));
  api.addRow(row(3, 'uptime db1'));
  assert.equal(api.s.fresh, 2);
  assert.equal(api.dividerText(), 'paused, 2 new lines');
  api.s.search.text = 'UPTIME';
  api.addRow(row(4, 'df -h db1'));
  assert.equal(api.s.fresh, 2);
  api.addRow(row(5, 'Uptime bastion1'));
  assert.equal(api.s.fresh, 3);
  api.setFollow(true);
  assert.equal(api.s.fresh, 0);
});

test('setFollow: on goes to the newest row; off keeps the newest row selected', () => {
  const api = makeState({ label: 'default' });
  api.setFollow(false);
  assert.equal(api.s.sel, null);
  assert.equal(api.dividerText(), 'paused, 0 new lines');
  api.addRow(row(1, 'a'));
  api.addRow(row(2, 'b'));
  assert.equal(api.dividerText(), 'paused, 2 new lines');
  api.setFollow(true);
  assert.equal(api.dividerText(), 'following');
  api.setFollow(false);
  assert.equal(api.s.sel, 2);
  assert.equal(api.dividerText(), 'paused, 0 new lines');
  api.addRow(row(3, 'c'));
  assert.equal(api.dividerText(), 'paused, 1 new line');
  api.setFollow(false);
  assert.equal(api.s.sel, 2);
  api.setFollow(true);
  assert.equal(api.s.sel, null);
  assert.equal(api.s.follow, true);
  assert.equal(api.selectedRow().id, 3);
});

test('moveLog: up pauses, down to the end follows again, moves stop at the ends, an empty log stays', () => {
  const api = makeState({ label: 'default' });
  api.moveLog(1);
  assert.equal(api.s.sel, null);
  for (const id of [1, 2, 3]) api.addRow(row(id, `row ${id}`));
  assert.equal(api.selectedRow().id, 3);
  api.moveLog(-1);
  assert.equal(api.s.follow, false);
  assert.equal(api.s.sel, 2);
  api.moveLog(-10);
  assert.equal(api.s.sel, 1);
  api.moveLog(1);
  assert.equal(api.s.sel, 2);
  // Down to the end while paused keeps the row selected; follow stays off.
  api.moveLog(5);
  assert.equal(api.s.sel, 3);
  assert.equal(api.s.follow, false);
  // Following and moving down only: the end means the newest.
  api.setFollow(true);
  api.moveLog(1);
  assert.equal(api.s.sel, null);
  assert.equal(api.s.follow, true);
});

test('moveLog and selectedRow: a selected id that is gone selects the last row; the search narrows the rows', () => {
  const api = makeState({ label: 'default' });
  assert.equal(api.selectedRow(), undefined);
  for (const [id, text] of [[1, 'web1 uptime'], [2, 'db1 df'], [3, 'web1 df']]) api.addRow(row(id, text));
  api.s.sel = 99;
  assert.equal(api.selectedRow().id, 3);
  api.s.sel = null;
  api.s.search.text = 'WEB1';
  assert.deepEqual(api.visible().map((one) => one.id), [1, 3]);
  api.moveLog(-1);
  assert.equal(api.s.sel, 1);
});

test('search: any case, over the whole row; empty shows all', () => {
  const api = makeState({ label: 'default' });
  api.addRow(row(1, 'ssh web1 uptime'));
  api.addRow(row(2, 'ssh DB1 DF'));
  api.addRow(row(3, 'kubectl get pods'));
  assert.equal(api.visible().length, 3);
  for (const [text, ids] of [['db1', [2]], ['SSH', [1, 2]], ['get PODS', [3]], ['nothing', []]]) {
    api.s.search.text = text;
    assert.deepEqual(api.visible().map((one) => one.id), ids, text);
  }
  api.s.search.text = 'ssh';
  assert.equal(api.dividerText(), 'search "ssh": 2 of 3 lines');
  api.s.follow = false;
  assert.equal(api.dividerText(), 'search "ssh": 2 of 3 lines');
});

// The selection of a row by its key, as selectIdStart leaves it.
const select = (api, id) => {
  api.s.sel = id;
  api.s.follow = false;
};
const call = (id, callId) => row(id, `call ${id}`, { entry: { event: 'call', callId } });

test('selectIdStart: the newest visible row whose id starts with the characters, and it pauses; false when none', () => {
  const api = makeState({ label: 'default' });
  api.addRow(call(1, '3f9a1c0b00000001'));
  api.addRow(call(2, '3f9a1c0b00000002'));
  api.addRow(call(3, '8e21d0f400000003'));
  api.addRow(row(4, 'a row that is no call'));
  api.addRow(row(5, 'an old entry', { entry: { event: 'call' } }));
  assert.equal(api.selectIdStart('3f9a'), true);
  assert.equal(api.s.sel, 2, 'the newest of two');
  assert.equal(api.s.follow, false);
  assert.equal(api.selectIdStart('8e'), true);
  assert.equal(api.s.sel, 3);
  assert.equal(api.selectIdStart('3f9a1c0b'), true, 'the whole id');
  assert.equal(api.s.sel, 2);
  assert.equal(api.selectIdStart('9'), false);
  assert.equal(api.selectIdStart('3f9a1c0b00000001'), false, 'more than the id shown never matches');
  api.s.search.text = 'call 3';
  assert.equal(api.selectIdStart('3f9a'), false, 'a row that the search hides');
  assert.equal(api.selectIdStart('8e21'), true);
});

test('windowFor: follows the end while following, else keeps the selection in view', () => {
  const api = makeState({ label: 'default' });
  for (let id = 1; id <= 10; id += 1) api.addRow(row(id, `row ${id}`));
  let win = api.windowFor(4);
  assert.deepEqual([win.top, win.at, win.list.length], [6, 9, 10]);
  assert.deepEqual(api.windowFor(20).top, 0);
  select(api, 9);
  win = api.windowFor(4);
  assert.deepEqual([win.top, win.at], [5, 8]);
  select(api, 2);
  win = api.windowFor(4);
  assert.deepEqual([win.top, win.at], [1, 1]);
  select(api, 3);
  win = api.windowFor(4);
  assert.deepEqual([win.top, win.at], [1, 2]);
  select(api, 6);
  win = api.windowFor(4);
  assert.deepEqual([win.top, win.at], [2, 5]);
  select(api, 7);
  win = api.windowFor(4);
  assert.deepEqual([win.top, win.at], [3, 6]);
  // A window that grows again is kept inside the list.
  win = api.windowFor(50);
  assert.equal(win.top, 0);
  // Paused with nothing selected follows the end.
  api.s.follow = false;
  api.s.sel = null;
  assert.equal(api.windowFor(4).top, 6);
});

test('table: moves stop at the ends; the selected target; focus and the table switch', () => {
  const api = withTargets('web1', 'db1', 'bastion1');
  assert.equal(api.selectedTarget().name, 'web1');
  api.moveTable(1);
  api.moveTable(5);
  assert.equal(api.selectedTarget().name, 'bastion1');
  api.moveTable(-9);
  assert.equal(api.s.tableSel, 0);
  assert.equal(api.s.focus, 'log');
  api.focusNext();
  assert.equal(api.s.focus, 'table');
  api.focusNext();
  assert.equal(api.s.focus, 'log');
  api.focusNext();
  api.toggleTable();
  assert.equal(api.s.hideTable, true);
  assert.equal(api.s.focus, 'log');
  api.focusNext();
  assert.equal(api.s.focus, 'log');
  api.toggleTable();
  assert.equal(api.s.hideTable, false);
  api.focusNext();
  assert.equal(api.s.focus, 'table');
});
