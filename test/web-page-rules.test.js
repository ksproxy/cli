import test from 'node:test';
import assert from 'node:assert/strict';
import { groupKey } from '../src/web/page/panels.js';
import { targetKey } from '../src/web/page/store.js';
import { WORDS } from '../src/web/page/words.js';
import { manyProjects } from './page-world.js';
import { draw, modelOf } from './page-model.js';
import { nodesWhere } from './page-dom.js';

// The Rules panel and the folding panels of the left column of Targets (views.js).

const HASH = '#/targets/billing/pg/billing-db';
const KEY = targetKey('billing', 'pg', 'billing-db');
const withRules = (rules, change = () => {}) => modelOf(manyProjects(), HASH, (ui, data) => {
  if (rules !== undefined) data.targets.set(KEY, { ...data.targets.get(KEY), rules });
  change(ui, data);
});
const cls = (n) => n.getAttribute('class');
const byClass = (root, name) => nodesWhere(root, (n) => (cls(n) ?? '').split(' ').includes(name));
const rulesOf = (doc) => nodesWhere(doc.body, (n) => cls(n) === 'panel rules')[0];
const toggles = (root) => nodesWhere(root, (n) => n.getAttribute('data-act') === 'panel');

test('Rules: two blocks, Allow and Block, each heading one toggle with a chevron, the word and the number of rules', () => {
  const panel = rulesOf(draw(withRules()));
  const [rules, allow, block] = toggles(panel);
  assert.deepEqual([rules, allow, block].map((n) => n.textContent), ['Rules', 'Allow2', 'Block1']);
  for (const one of [rules, allow, block]) {
    assert.equal(one.tagName, 'BUTTON');
    assert.equal(one.getAttribute('type'), 'button');
    assert.equal(one.getAttribute('aria-expanded'), 'true');
    assert.equal(one.getAttribute('class'), 'toggle');
    assert.equal(one.childNodes[0].getAttribute('class'), 'icon i-chevron');
  }
  assert.deepEqual([rules, allow, block].map((n) => n.getAttribute('data-panel')), ['rules', 'allow', 'block']);
  // The button names the part that it folds, and that part is there.
  for (const one of [rules, allow, block]) assert.equal(nodesWhere(panel, (n) => n.getAttribute('id') === one.getAttribute('aria-controls')).length, 1);
  assert.deepEqual(nodesWhere(panel, (n) => n.tagName === 'H3').map((n) => n.childNodes.length), [1, 1]);
  // The block is a heading with the button in it.
  assert.equal(nodesWhere(panel, (n) => n.tagName === 'H3')[0].childNodes[0], allow);
  assert.equal(nodesWhere(panel, (n) => n.tagName === 'H2')[0].childNodes[0], rules);
});

test('Rules: every rule is a button with its place, shown whole, with the parts marked in its text; no call count, no bar', () => {
  const rules = {
    allow: ['systemctl status *', 'journalctl -u myapp ...', 'df -h', 'regex(systemctl (is-active|is-enabled) (nginx|myapp))', 'get pods -l \\*'],
    block: ['rm ...', `regex(${'.*shadow.*|'.repeat(40)}x)`],
  };
  const panel = rulesOf(draw(withRules(rules)));
  const buttons = nodesWhere(panel, (n) => n.getAttribute('data-act') === 'rule');
  assert.deepEqual(buttons.map((n) => n.getAttribute('data-rule')), ['allow[0]', 'allow[1]', 'allow[2]', 'allow[3]', 'allow[4]', 'block[0]', 'block[1]']);
  assert.ok(buttons.every((n) => n.tagName === 'BUTTON' && n.getAttribute('type') === 'button' && cls(n) === 'rulebtn'));
  assert.deepEqual(buttons.map((n) => byClass(n, 'rtext')[0].textContent), [...rules.allow, ...rules.block]);
  assert.deepEqual(buttons.map((n) => byClass(n, 'rid')[0].textContent), ['[0]', '[1]', '[2]', '[3]', '[4]', '[0]', '[1]']);
  const parts = (n) => byClass(n, 'rtext')[0].childNodes.map((p) => `${cls(p)}:${p.textContent}`);
  assert.deepEqual(parts(buttons[0]), ['plain:systemctl status', 'wild: *']);
  assert.deepEqual(parts(buttons[1]), ['plain:journalctl -u myapp', 'rest: ...']);
  assert.deepEqual(parts(buttons[2]), ['plain:df -h']);
  assert.deepEqual(parts(buttons[3]), [`regex:${rules.allow[3]}`]);
  assert.deepEqual(parts(buttons[4]), ['plain:get pods -l \\*']);
  assert.deepEqual(parts(buttons[5]), ['plain:rm', 'rest: ...']);
  assert.equal(parts(buttons[6]).length, 1);
  // No count of calls and no meter: the only numbers are the two counts of the blocks and the places of the rules.
  assert.equal(byClass(panel, 'meter').length + byClass(panel, 'n').length + byClass(panel, 'rule').length, 0);
  assert.deepEqual(byClass(panel, 'cnt').map((n) => n.textContent), ['5', '2']);
});

test('Rules: an allow list that is any shows one line; a list with no rule shows nothing but its heading and the count 0', () => {
  const any = rulesOf(draw(withRules({ allow: ['any'], block: [] })));
  assert.deepEqual(byClass(any, 'every').map((n) => n.textContent), [WORDS.everything]);
  assert.equal(WORDS.everything, 'Everything is allowed');
  assert.equal(nodesWhere(any, (n) => n.getAttribute('data-act') === 'rule').length, 0);
  assert.deepEqual(toggles(any).map((n) => n.textContent), ['Rules', 'Allow', 'Block0']);
  // A word rule that is any in the block list is a rule, and so is any with more rules around it.
  const block = rulesOf(draw(withRules({ allow: ['any', 'x'], block: ['any'] })));
  assert.equal(byClass(block, 'every').length, 0);
  assert.deepEqual(nodesWhere(block, (n) => n.getAttribute('data-act') === 'rule').map((n) => n.getAttribute('data-rule')), ['allow[0]', 'allow[1]', 'block[0]']);
  const none = rulesOf(draw(withRules({ allow: [], block: [] })));
  assert.deepEqual(toggles(none).map((n) => n.textContent), ['Rules', 'Allow0', 'Block0']);
  assert.equal(nodesWhere(none, (n) => n.tagName === 'LI').length, 0);
  assert.equal(byClass(none, 'every').length, 0);
});

test('Rules: under Block two plain links with no number, which go to Logs on the denied calls; a list that cannot be read has only the links', () => {
  for (const rules of [undefined, { allow: ['x'], block: [] }]) {
    const panel = rulesOf(draw(withRules(rules)));
    const links = nodesWhere(panel, (n) => n.getAttribute('data-act') === 'rule-denied');
    assert.deepEqual(links.map((n) => n.textContent), ['No rule', 'ksproxy check']);
    assert.deepEqual(links.map((n) => n.tagName), ['A', 'A']);
    assert.deepEqual(links.map((n) => n.getAttribute('title')), [WORDS.why.noRule, WORDS.why.builtIn]);
    assert.deepEqual(links.map((n) => [n.getAttribute('href'), n.getAttribute('data-project'), n.getAttribute('data-name')]), [['#/logs', 'billing', 'billing/billing-db'], ['#/logs', 'billing', 'billing/billing-db']]);
    // They stand in the Block block, after its rules.
    assert.equal(byClass(panel, 'block')[0].childNodes[2], byClass(panel, 'rlinks')[0]);
  }
  const unreadable = rulesOf(draw(modelOf(manyProjects(), '#/targets/billing/http/invoices-api')));
  assert.deepEqual(toggles(unreadable).map((n) => n.textContent), ['Rules']);
  assert.equal(nodesWhere(unreadable, (n) => n.getAttribute('data-act') === 'rule-denied').length, 2);
  const missing = rulesOf(draw(modelOf(manyProjects(), '#/targets/billing/pg/nothing-here')));
  assert.deepEqual(toggles(missing).map((n) => n.textContent), ['Rules']);
});

test('a folded panel: aria-expanded is false, the chevron points right, and its body is hidden but stays for aria-controls', () => {
  const doc = draw(withRules(undefined, (ui) => { ui.panels = { c: ['rules', 'block', 'settings', 'secrets'], o: [] }; }));
  const rules = rulesOf(doc);
  const [top, allow, block] = toggles(rules);
  assert.deepEqual([top, allow, block].map((n) => n.getAttribute('aria-expanded')), ['false', 'true', 'false']);
  assert.deepEqual([top, allow, block].map((n) => n.childNodes[0].getAttribute('class')), ['icon i-right', 'icon i-chevron', 'icon i-right']);
  const body = (id) => nodesWhere(doc.body, (n) => n.getAttribute('id') === id)[0];
  assert.deepEqual(['body-rules', 'body-allow', 'body-block', 'body-settings', 'body-secrets'].map((id) => body(id).getAttribute('hidden')), ['', null, '', '', '']);
  assert.ok(['body-rules', 'body-allow', 'body-block', 'body-settings', 'body-secrets'].every((id) => cls(body(id)) === 'pbody'));
  // The head of the folded Settings keeps its title only: the switch Table | JSON is not offered on a closed panel.
  const settings = nodesWhere(doc.body, (n) => cls(n) === 'panel settings')[0];
  assert.deepEqual(settings.childNodes[0].childNodes.map((n) => n.tagName), ['H2']);
  assert.equal(nodesWhere(settings, (n) => n.getAttribute('data-act') === 'settings-view').length, 0);
});

test('the project groups of the list fold by their heading, with the name, its title and the number of targets', () => {
  const key = groupKey('billing');
  const doc = draw(modelOf(manyProjects(), HASH, (ui) => { ui.panels = { c: [key], o: [] }; }));
  const list = nodesWhere(doc.body, (n) => cls(n) === 'a-list list')[0];
  const groups = byClass(list, 'grp');
  assert.deepEqual(groups.map((g) => g.childNodes[0].textContent), ['billing3 targets', 'default3 targets']);
  const [first, second] = groups.map((g) => g.childNodes[0].childNodes[0]);
  assert.deepEqual([first, second].map((n) => [n.getAttribute('data-panel'), n.getAttribute('aria-expanded')]), [[key, 'false'], [groupKey('default'), 'true']]);
  assert.deepEqual(byClass(first, 'gname').map((n) => [n.textContent, n.getAttribute('title')]), [['billing', 'billing']]);
  assert.equal(groups[0].childNodes[1].getAttribute('hidden'), '');
  assert.equal(groups[1].childNodes[1].getAttribute('hidden'), null);
  assert.equal(groups[0].childNodes[1].getAttribute('id'), first.getAttribute('aria-controls'));
  // The items stay in their group, and the search field stays whatever is folded.
  assert.equal(byClass(groups[0], 'item').length, 3);
  assert.equal(nodesWhere(list, (n) => n.getAttribute('data-act') === 'search').length, 1);
});

test('on a phone Settings and Secrets are closed at the start; a choice that opens them beats that', () => {
  const state = (ui) => toggles(draw(withRules(undefined, (u) => Object.assign(u, ui))).body).map((n) => [n.getAttribute('data-panel'), n.getAttribute('aria-expanded')]).filter(([k]) => ['rules', 'settings', 'secrets'].includes(k));
  assert.deepEqual(state({ phone: true }), [['rules', 'true'], ['settings', 'false'], ['secrets', 'false']]);
  assert.deepEqual(state({ phone: true, panels: { c: [], o: ['settings'] } }), [['rules', 'true'], ['settings', 'true'], ['secrets', 'false']]);
  assert.deepEqual(state({}), [['rules', 'true'], ['settings', 'true'], ['secrets', 'true']]);
});

test('the folded Settings in JSON mode hides its block and keeps the choice of the view', () => {
  const doc = draw(withRules(undefined, (ui) => { ui.settingsView = 'json'; ui.panels = { c: ['settings'], o: [] }; }));
  const settings = nodesWhere(doc.body, (n) => cls(n) === 'panel settings')[0];
  assert.equal(settings.childNodes[1].getAttribute('hidden'), '');
  assert.equal(nodesWhere(settings, (n) => n.tagName === 'PRE').length, 1);
});

test('the tooltips of the two links of Rules, whole', () => {
  assert.equal(WORDS.why.noRule, 'Refused because no rule of the inventory allows the call, or the allowlist is empty');
  assert.equal(WORDS.why.builtIn, 'Refused by a check of ksproxy itself: a shell trick, a refused flag, a write on a read-only target, or a word that no rule names');
});
