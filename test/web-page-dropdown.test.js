import test from 'node:test';
import assert from 'node:assert/strict';
import {
  TYPE_MS, clicked, comboKey, dropdown, menuOn, optionsOf,
} from '../src/web/page/dropdown.js';
import { patch } from '../src/web/page/dom.js';
import { FakeDocument, byTag, nodesWhere } from './page-dom.js';

// The dropdown of the page: its tree (a button with the role combobox and, open, a listbox of options), and the keys.

const VALUES = ['billing', 'default', 'shop'];
const drawn = (props) => {
  const doc = new FakeDocument();
  patch(doc, doc.body, [dropdown({ id: 'project', label: 'Project', value: '', values: VALUES, menu: null, ...props })]);
  return doc;
};
const button = (doc) => byTag(doc.body, 'button')[0];
const optionsOfDoc = (doc) => nodesWhere(doc.body, (n) => n.getAttribute('role') === 'option');

test('closed: a button with the role combobox, the name of the filter as value, a chevron, and no list', () => {
  const doc = drawn({});
  const b = button(doc);
  assert.equal(b.getAttribute('role'), 'combobox');
  assert.equal(b.getAttribute('aria-haspopup'), 'listbox');
  assert.equal(b.getAttribute('aria-expanded'), 'false');
  assert.equal(b.getAttribute('aria-controls'), null);
  assert.equal(b.getAttribute('aria-activedescendant'), null);
  assert.equal(b.getAttribute('aria-label'), 'Project');
  assert.equal(b.getAttribute('class'), 'combo');
  assert.equal(b.getAttribute('type'), 'button');
  assert.equal(b.getAttribute('disabled'), null);
  assert.equal(b.textContent, 'Project');
  assert.deepEqual(byTag(b, 'svg').map((n) => n.getAttribute('class')), ['icon i-chevron']);
  assert.equal(nodesWhere(doc.body, (n) => n.getAttribute('role') === 'listbox').length, 0);
  // Another dropdown being open does not open this one.
  assert.equal(button(drawn({ menu: menuOn('name', 1) })).getAttribute('aria-expanded'), 'false');
});

test('a value shows in the button, and one that is not in the list shows the name', () => {
  const chosen = button(drawn({ value: 'shop' }));
  assert.equal(chosen.textContent, 'shop');
  assert.equal(chosen.getAttribute('class'), 'combo set');
  assert.equal(button(drawn({ value: 'gone' })).textContent, 'Project');
});

test('open: a listbox with an option for each value after the first, which is the name and means all; the chosen one is selected, the active one marked', () => {
  const doc = drawn({ value: 'default', menu: menuOn('project', 3) });
  const b = button(doc);
  assert.equal(b.getAttribute('aria-expanded'), 'true');
  assert.equal(b.getAttribute('aria-controls'), 'dd-project');
  assert.equal(b.getAttribute('aria-activedescendant'), 'dd-project-3');
  const [list] = nodesWhere(doc.body, (n) => n.getAttribute('role') === 'listbox');
  assert.equal(list.getAttribute('id'), 'dd-project');
  assert.equal(list.getAttribute('aria-label'), 'Project');
  const options = optionsOfDoc(doc);
  assert.deepEqual(options.map((n) => n.textContent), ['Project', 'billing', 'default', 'shop']);
  assert.deepEqual(options.map((n) => n.getAttribute('id')), ['dd-project-0', 'dd-project-1', 'dd-project-2', 'dd-project-3']);
  assert.deepEqual(options.map((n) => n.getAttribute('aria-selected')), ['false', 'false', 'true', 'false']);
  assert.deepEqual(options.map((n) => n.getAttribute('data-active')), [null, null, null, '']);
  assert.deepEqual(options.map((n) => n.getAttribute('class')), ['opt', 'opt', 'opt', 'opt active']);
  assert.deepEqual(options.map((n) => n.getAttribute('data-value')), ['', 'billing', 'default', 'shop']);
  assert.ok(options.every((n) => n.getAttribute('data-act') === 'option' && n.getAttribute('data-combo') === 'project'));
  // No inner list element of a native kind.
  assert.equal(byTag(doc.body, 'select').length + byTag(doc.body, 'option').length, 0);
  // All is selected when the value is empty.
  assert.deepEqual(optionsOfDoc(drawn({ menu: menuOn('project', 0) })).map((n) => n.getAttribute('aria-selected')), ['true', 'false', 'false', 'false']);
});

test('an active option past the end of a list that became shorter is the last one', () => {
  const doc = drawn({ menu: menuOn('project', 40) });
  assert.equal(button(doc).getAttribute('aria-activedescendant'), 'dd-project-3');
  assert.deepEqual(optionsOfDoc(doc).map((n) => n.getAttribute('data-active')), [null, null, null, '']);
});

test('a pill, a leading icon and the disabled state', () => {
  const doc = drawn({ pill: '+12', lead: 'filter', disabled: true });
  const b = button(doc);
  assert.deepEqual(byTag(b, 'svg').map((n) => n.getAttribute('class')), ['icon i-filter', 'icon i-chevron']);
  const pill = nodesWhere(b, (n) => n.getAttribute('class') === 'pill');
  assert.deepEqual(pill.map((n) => n.textContent), ['+12']);
  assert.equal(b.getAttribute('disabled'), '');
  assert.equal(nodesWhere(button(drawn({})), (n) => n.getAttribute('class') === 'pill').length, 0);
});

// ------------------------------------------------------------------------------------------------------ the keys

const options = optionsOf('Project', VALUES);
const press = (menu, key, current = '', now = 1000, extra = {}) => comboKey(menu, 'project', options, current, { key, ...extra }, now);
const OPEN = (active, typed = '', at = 0) => menuOn('project', active, typed, at);

test('the options: the name first, with the value of all', () => {
  assert.deepEqual(options.map((o) => [o.value, o.label]), [['', 'Project'], ['billing', 'billing'], ['default', 'default'], ['shop', 'shop']]);
});

test('closed: the arrows, Enter, Space, Home and End open the list, on the chosen value, or at the end for Home and End', () => {
  for (const key of ['ArrowDown', 'ArrowUp', 'Enter', ' ']) {
    assert.deepEqual(press(null, key, 'default'), { menu: OPEN(2), choose: null, prevent: true }, key);
    assert.deepEqual(press(null, key), { menu: OPEN(0), choose: null, prevent: true }, key);
    // A value that is gone is the first.
    assert.deepEqual(press(null, key, 'gone'), { menu: OPEN(0), choose: null, prevent: true }, key);
    // The list of another dropdown is not this one's.
    assert.deepEqual(press(menuOn('name', 3), key, 'shop'), { menu: OPEN(3), choose: null, prevent: true }, key);
  }
  assert.deepEqual(press(null, 'Home', 'shop'), { menu: OPEN(0), choose: null, prevent: true });
  assert.deepEqual(press(null, 'End'), { menu: OPEN(3), choose: null, prevent: true });
});

test('closed: Escape and Tab are not for the dropdown', () => {
  assert.equal(press(null, 'Escape'), null);
  assert.equal(press(null, 'Tab'), null);
  assert.equal(press(menuOn('name', 1), 'Escape'), null);
});

test('open: the arrows move and stop at the ends, Home and End go to the ends', () => {
  assert.deepEqual(press(OPEN(1), 'ArrowDown'), { menu: OPEN(2), choose: null, prevent: true });
  assert.deepEqual(press(OPEN(3), 'ArrowDown'), { menu: OPEN(3), choose: null, prevent: true });
  assert.deepEqual(press(OPEN(2), 'ArrowUp'), { menu: OPEN(1), choose: null, prevent: true });
  assert.deepEqual(press(OPEN(0), 'ArrowUp'), { menu: OPEN(0), choose: null, prevent: true });
  assert.deepEqual(press(OPEN(2), 'Home'), { menu: OPEN(0), choose: null, prevent: true });
  assert.deepEqual(press(OPEN(1), 'End'), { menu: OPEN(3), choose: null, prevent: true });
  // A list that became shorter: the active option is the last one.
  assert.deepEqual(press(OPEN(9), 'ArrowDown'), { menu: OPEN(3), choose: null, prevent: true });
  assert.deepEqual(press(OPEN(9), 'ArrowUp'), { menu: OPEN(2), choose: null, prevent: true });
});

test('open: Enter and Space choose the active option and close, Escape closes, Tab closes and leaves the key to the browser', () => {
  assert.deepEqual(press(OPEN(2), 'Enter'), { menu: null, choose: 'default', prevent: true });
  assert.deepEqual(press(OPEN(2), ' '), { menu: null, choose: 'default', prevent: true });
  // The first option is all: it chooses the empty value, which is not nothing.
  assert.deepEqual(press(OPEN(0), 'Enter', 'shop'), { menu: null, choose: '', prevent: true });
  assert.deepEqual(press(OPEN(9), 'Enter'), { menu: null, choose: 'shop', prevent: true });
  assert.deepEqual(press(OPEN(2), 'Escape'), { menu: null, choose: null, prevent: true });
  assert.deepEqual(press(OPEN(2), 'Tab'), { menu: null, choose: null, prevent: false });
});

test('type-ahead: a letter goes to the next option that begins with it, letters in time go together, and an old one starts again', () => {
  // Closed: opens on the match. One letter looks after the active option, and goes round.
  assert.deepEqual(press(null, 'd', '', 1000), { menu: OPEN(2, 'd', 1000), choose: null, prevent: true });
  assert.deepEqual(press(null, 'D', '', 1000), { menu: OPEN(2, 'd', 1000), choose: null, prevent: true });
  assert.deepEqual(press(null, 'p', '', 1000), { menu: OPEN(0, 'p', 1000), choose: null, prevent: true });
  // No match: the active option stays, and the letters are kept.
  assert.deepEqual(press(OPEN(1), 'x', '', 1000), { menu: OPEN(1, 'x', 1000), choose: null, prevent: true });
  // Open: from the active option on, round the list.
  assert.deepEqual(press(OPEN(2), 's', '', 1000), { menu: OPEN(3, 's', 1000), choose: null, prevent: true });
  assert.deepEqual(press(OPEN(3), 's', '', 1000), { menu: OPEN(3, 's', 1000), choose: null, prevent: true });
  assert.deepEqual(press(OPEN(3), 'b', '', 1000), { menu: OPEN(1, 'b', 1000), choose: null, prevent: true });
  // Letters in time go together and keep the option they lead to; too late, they start again.
  assert.deepEqual(press(OPEN(2, 'd', 1000), 'e', '', 1000 + TYPE_MS - 1), { menu: OPEN(2, 'de', 1000 + TYPE_MS - 1), choose: null, prevent: true });
  assert.deepEqual(press(OPEN(2, 'd', 1000), 's', '', 1000 + TYPE_MS - 1), { menu: OPEN(2, 'ds', 1000 + TYPE_MS - 1), choose: null, prevent: true });
  assert.deepEqual(press(OPEN(2, 'd', 1000), 's', '', 1000 + TYPE_MS), { menu: OPEN(3, 's', 1000 + TYPE_MS), choose: null, prevent: true });
  // The list of another dropdown does not give its letters.
  assert.deepEqual(comboKey(menuOn('name', 2, 'd', 1000), 'project', options, '', { key: 'e' }, 1001), { menu: OPEN(0, 'e', 1001), choose: null, prevent: true });
});

test('type-ahead: a space in the middle of the letters is a letter, a space alone chooses', () => {
  const words = optionsOf('State', ['set', 'missing', 'not used']);
  const type = (menu, key, now) => comboKey(menu, 'state', words, '', { key }, now);
  const first = type(null, 'n', 1000);
  assert.deepEqual(first.menu, menuOn('state', 3, 'n', 1000));
  const space = type(first.menu, ' ', 1100);
  assert.deepEqual(space, { menu: menuOn('state', 3, 'n ', 1100), choose: null, prevent: true });
  const more = type(space.menu, 'u', 1200);
  assert.deepEqual(more.menu, menuOn('state', 3, 'n u', 1200));
  // Too late for the letters: the space chooses.
  assert.deepEqual(type(first.menu, ' ', 1000 + TYPE_MS), { menu: null, choose: 'not used', prevent: true });
  // Nothing typed: the space chooses.
  assert.deepEqual(type(menuOn('state', 1), ' ', 1000), { menu: null, choose: 'set', prevent: true });
});

test('keys that are not for the dropdown: a key with Control, Alt or Meta, a key of more than one letter, and the key /', () => {
  for (const extra of [{ ctrlKey: true }, { altKey: true }, { metaKey: true }]) {
    assert.equal(press(null, 'a', '', 1000, extra), null);
    assert.equal(press(OPEN(1), 'a', '', 1000, extra), null);
  }
  for (const key of ['Shift', 'F5', 'Backspace', 'PageDown', '/']) assert.equal(press(OPEN(1), key), null, key);
});

test('a click on the button opens the list on the chosen value, and the next click closes it', () => {
  assert.deepEqual(clicked(null, 'project', options, 'shop'), OPEN(3));
  assert.deepEqual(clicked(null, 'project', options, 'gone'), OPEN(0));
  assert.deepEqual(clicked(menuOn('name', 2), 'project', options, ''), OPEN(0));
  assert.equal(clicked(OPEN(2), 'project', options, ''), null);
});
