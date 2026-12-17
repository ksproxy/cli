// Our own dropdown, the "select-only combobox" of the WAI-ARIA authoring practices: a button that shows the current value
// and a chevron (role combobox) and, while it is open, a list under it (role listbox) of options (role option). No native
// select is used anywhere in the page. The first option means all: its label is the name of the filter. The open list,
// the option it is on and the letters typed are in ui.menu, { id, active, typed, at }, or null when no list is open; the
// views are pure functions that make trees for dom.js, and comboKey is the pure function of the keys. run.js joins them.

import { icon } from './icons.js';

// How long the letters typed stay together, in milliseconds.
export const TYPE_MS = 500;

// The options of a dropdown: the first has the value '' (all) and the name of the dropdown, then one for each value.
export const optionsOf = (label, values) => [{ value: '', label }, ...values.map((one) => ({ value: one, label: one }))];

const listId = (id) => `dd-${id}`;
const optionId = (id, index) => `dd-${id}-${index}`;
const isOpen = (menu, id) => menu !== null && menu.id === id;

// The tree of one dropdown: id (also the field it sets), label (its name, the label for a screen reader), value (the
// current value, '' for all), values, menu (ui.menu), and the optional options (a list of { value, label } in place of the
// values), pill (a small badge text, such as +12) with pillTitle (its tooltip), lead (the name of an icon before the value)
// and disabled.
export function dropdown({
  id, label, value, values = [], options: given = null, menu, pill = null, pillTitle = null, lead = null, disabled = false,
}) {
  const options = given ?? optionsOf(label, values);
  const open = isOpen(menu, id);
  const current = options.find((one) => one.value === value) ?? options[0];
  const active = open ? Math.min(menu.active, options.length - 1) : -1;
  return ['div', { class: 'dd' },
    ['button', {
      type: 'button',
      class: current.value === '' ? 'combo' : 'combo set',
      role: 'combobox',
      'aria-haspopup': 'listbox',
      'aria-expanded': String(open),
      'aria-controls': open ? listId(id) : null,
      'aria-activedescendant': open ? optionId(id, active) : null,
      'aria-label': label,
      title: label,
      'data-act': 'dropdown',
      'data-combo': id,
      disabled,
    }, lead === null ? null : icon(lead), ['span', { class: 'val' }, current.label], pill === null ? null : ['span', { class: 'pill', title: pillTitle }, pill], icon('chevron')],
    open ? ['div', {
      role: 'listbox', id: listId(id), class: 'dd-list', 'aria-label': label,
    }, ...options.map((one, index) => ['div', {
      role: 'option',
      id: optionId(id, index),
      class: index === active ? 'opt active' : 'opt',
      'aria-selected': String(one.value === current.value),
      'data-act': 'option',
      'data-combo': id,
      'data-value': one.value,
      'data-active': index === active ? '' : null,
    }, one.label])] : null];
}

// The menu of dropdown id opened on option number active.
export const menuOn = (id, active, typed = '', at = 0) => ({
  id, active, typed, at,
});

// A click on the button: opens the list on the current value, or closes it.
export function clicked(menu, id, options, current) {
  return isOpen(menu, id) ? null : menuOn(id, Math.max(0, options.findIndex((one) => one.value === current)));
}

// The letters typed so far (when the last one is not older than TYPE_MS) and the option they lead to: the first option
// that begins with them, searched after the active one (when one letter is typed, so that the same letter goes on to the
// next option) or from it, round the list; the active one stays when none matches.
function typeAhead(menu, id, options, active, character, now) {
  const typed = isOpen(menu, id) && now - menu.at < TYPE_MS ? menu.typed + character : character;
  const first = typed.length === 1 ? active + 1 : active;
  for (let step = 0; step < options.length; step += 1) {
    const index = (first + step) % options.length;
    if (options[index].label.toLowerCase().startsWith(typed)) return menuOn(id, index, typed, now);
  }
  return menuOn(id, active, typed, now);
}

const CLOSE = { menu: null, choose: null, prevent: true };

// What a key does on the button of dropdown id (menu is ui.menu, current the value now chosen). Null: the key is not for
// the dropdown, the page does with it what it does. Else { menu (the new ui.menu), choose (a value that is chosen, or
// null), prevent (whether the browser must not do its own with the key) }.
export function comboKey(menu, id, options, current, event, now) {
  const { key } = event;
  const open = isOpen(menu, id);
  if (key === 'Tab') return open ? { menu: null, choose: null, prevent: false } : null;
  if (key === 'Escape') return open ? CLOSE : null;
  const selected = Math.max(0, options.findIndex((one) => one.value === current));
  const last = options.length - 1;
  // The list may be shorter than when it was opened: the option is the last one then.
  const active = Math.min(open ? menu.active : selected, last);
  const go = (index) => ({ menu: menuOn(id, index), choose: null, prevent: true });
  const typing = open && menu.typed !== '' && now - menu.at < TYPE_MS;
  if (key === ' ' && typing) return { menu: typeAhead(menu, id, options, active, ' ', now), choose: null, prevent: true };
  if (key === 'Enter' || key === ' ') return open ? { menu: null, choose: options[active].value, prevent: true } : go(selected);
  if (key === 'ArrowDown') return go(open ? Math.min(active + 1, last) : selected);
  if (key === 'ArrowUp') return go(open ? Math.max(active - 1, 0) : selected);
  if (key === 'Home') return go(0);
  if (key === 'End') return go(last);
  // A letter, a digit or a sign (not the key /, which goes to the search field of the page) without Control, Alt or Meta.
  if (key.length === 1 && key !== '/' && !event.ctrlKey && !event.metaKey && !event.altKey) {
    return { menu: typeAhead(menu, id, options, active, key.toLowerCase(), now), choose: null, prevent: true };
  }
  return null;
}
