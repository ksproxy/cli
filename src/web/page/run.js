// Joins the stream, the store, the views and the nodes. start(env) gives the page its life: env holds what the browser
// gives (the document, the address, the history, the storage of the tab, fetch, timers, the clock and the clipboard), so
// that a test can give a stand-in for each.
//
// The key stands in the address, `#k=KEY`, only at the start. It is taken out of the address bar at once (replaceState),
// kept in the storage of this tab, and sent in the Authorization header. The key is in no cookie; the cookies of the page hold the theme (theme.js) and the folded panels (panels.js).
//
// ui, what the person chose, is { route, search: { logs, targets, secrets, commands }, filters: { project, name, status },
// secretFilters: { state, project }, page (the page of the log table, from 1), anchor (the key of the first row of the page when
// it is page 2 or later, so that the page keeps its rows while new lines come; null on page 1), menu (the open list of a
// dropdown, { id, active, typed, at }, or null), selected (the key of the row opened: the popup is open while it is set),
// record (its record line), lineMark ({ at, answer, note }: the answer of the line test of the line that is open, with the key of
// that line, and whether the note of its info icon is shown), test ({ open, rule (the place of the rule that was pressed, allow[2],
// or null), input (the text of the field), answer (the answer of the last test, or null), asked (the text it was for), examples
// ({ allowed, refused } of texts, or null), busy, project, kind, name (the target), state (unavailable, or null), note }: the popup
// of the test, on top of the popup of a line when it is opened from it), secret (the key of the secret opened), agent: { program, machine, project }, pretty (the command of the popup is laid out; on at the start), theme (system, light or dark), copied (what was just copied), message (a key of
// WORDS.messages or null), hold: { pointer, focus, scrolled } }. All events are caught once, on the document.

import { patch } from './dom.js';
import {
  clicked, comboKey, optionsOf,
} from './dropdown.js';
import { filterChoices } from './log-table.js';
import { toggled } from './panels.js';
import { nextTheme } from './theme.js';
import {
  PAGE_SIZE, pageChoices, pageView, startOf,
} from './pager.js';
import {
  MAX_ROWS, addOlder, apply, goLive, newStore, nextRelease, release, rowKey, toggle,
} from './store.js';
import { DEBOUNCE_MS, TEST_RETRY_MS, answerOf, bodyOf, examplesOf } from './test-parts.js';
import {
  chosenOf, copyOf, hashOf, olderOf, page, routeOf, shownRecord, tableRows,
} from './views.js';

// How long a copied button shows its tick, how long the picture of a connection may take, how often the page looks at the
// clock, and the waits before a new try.
export const COPIED_MS = 1500;
export const PICTURE_MS = 500;
export const REFRESH_MS = 15000;
export const RETRY_MS = 1000;
export const RETRY_MAX_MS = 30000;
// The width up to which the screen is a phone.
export const PHONE = '(max-width: 480px)';
const KEY_NAME = 'ksproxy-key';
// The status cell of a refused call (the Status filter holds the cells as they are).
const DENIED = 'DENIED';
const KEY_IN_ADDRESS = /^#k=([0-9a-f]{1,128})/;

const noHold = () => ({ pointer: false, focus: false, scrolled: false });
const noLineMark = () => ({ at: null, answer: null, note: false });
const noTest = () => ({
  open: false, rule: null, input: '', answer: null, asked: '', examples: null, busy: false, project: '', kind: '', name: '', state: null, note: false,
});

export function newUi(route) {
  return {
    route,
    search: { logs: '', targets: '', secrets: '', commands: '' },
    filters: { project: '', name: '', status: '' },
    secretFilters: { state: '', project: '' },
    page: 1,
    anchor: null,
    menu: null,
    selected: null,
    record: null,
    lineMark: noLineMark(),
    test: noTest(),
    secret: null,
    agent: { program: 'claude', machine: 'here', project: 'all' },
    pretty: true,
    // The view of Settings on the Targets screen: table or json; one choice for the page, kept while it is open.
    settingsView: 'table',
    theme: 'system',
    // The panels that the person folded or opened (panels.js, kept in a cookie), whether the screen is a phone (Settings and
    // Secrets start closed there), and the rule of the Rules panel that was pressed (the test of a rule will open from it).
    panels: { c: [], o: [] },
    phone: false,
    ruleOpen: null,
    copied: null,
    full: false,
    message: null,
    hold: noHold(),
  };
}

// The key of the start: from the address when it holds one (and then the address is cleaned), else from the storage of
// the tab. Null when there is none. A storage that cannot be used is no reason to fail.
export function takeKey(env) {
  const found = KEY_IN_ADDRESS.exec(env.location.hash);
  let key = found === null ? null : found[1];
  try {
    if (key === null) key = env.storage().getItem(KEY_NAME);
    else env.storage().setItem(KEY_NAME, key);
  } catch {
    // no storage: the key lives in this variable only
  }
  if (found !== null) env.history.replaceState(null, '', `${env.location.pathname}${hashOf({ screen: 'overview', name: null })}`);
  return key;
}

// The seconds to wait before try number n (0, 1, ...): one, two, four, up to thirty.
export const retryAfter = (n) => Math.min(RETRY_MAX_MS, RETRY_MS * 2 ** n);

export function start(env) {
  const { doc } = env;
  const key = takeKey(env);
  const ui = newUi(routeOf(env.location.hash));
  ui.theme = env.theme.get();
  ui.panels = env.panels.get();
  ui.phone = env.matchMedia(PHONE).matches;
  let data = newStore();
  let failures = 0;
  let timer = null;
  const model = () => ({ data, ui, now: env.now() });
  // The popup is a native dialog: it is opened with showModal when there is a record to show, and closed when there is none.
  function syncDialog(selector, wanted) {
    const dialog = doc.querySelector(selector);
    if (wanted && !dialog.open) dialog.showModal();
    else if (!wanted && dialog.open) dialog.close();
  }
  // The test popup is a second dialog, opened after the first, so it is on top of it.
  function syncPopup() {
    syncDialog('[data-popup]', shownRecord(model()) !== null);
    syncDialog('[data-test]', ui.test.open);
  }
  const render = () => {
    patch(doc, doc.body, page(model()));
    syncPopup();
  };
  // The table stands still while the pointer, the focus or the scroll is in it, and while the popup is open.
  const held = () => ui.hold.pointer || ui.hold.focus || ui.hold.scrolled || ui.selected !== null;

  // Lets waiting lines in when it is time, and waits for the next time.
  function tick() {
    env.clearTimeout(timer);
    timer = null;
    if (release(data, env.now(), held())) render();
    const wait = nextRelease(data, env.now());
    if (wait !== null && !held()) timer = env.setTimeout(tick, wait);
  }

  const headers = { headers: { Authorization: `Bearer ${key}` } };
  async function getJson(path) {
    try {
      const response = await env.fetch(path, headers);
      return response.ok ? await response.json() : null;
    } catch {
      return null;
    }
  }

  function take(text) {
    try {
      apply(data, JSON.parse(text));
      // A line was taken: the connection is real, so the waits start again.
      failures = 0;
    } catch {
      // a line that is not understood is dropped
    }
  }

  // Reads the stream to its end: whole lines go to the store, and after each piece the page is drawn and the table may
  // take what waited.
  async function read(response) {
    const reader = response.body.getReader();
    const decoder = new TextDecoder();
    let rest = '';
    for (;;) {
      let piece;
      try {
        piece = await reader.read();
      } catch {
        return;
      }
      if (piece.done) return;
      const parts = (rest + decoder.decode(piece.value, { stream: true })).split('\n');
      rest = parts.pop();
      parts.filter((text) => text !== '').forEach(take);
      render();
      tick();
    }
  }

  function retry() {
    env.setTimeout(connect, retryAfter(failures));
    failures += 1;
  }

  async function connect() {
    let response;
    try {
      response = await env.fetch('/api/stream', headers);
    } catch {
      ui.message = 'lost';
      render();
      retry();
      return;
    }
    if (response.status === 401) {
      ui.message = 'key';
      render();
      return;
    }
    if (response.status === 429 || !response.ok) {
      ui.message = response.status === 429 ? 'tabs' : 'lost';
      render();
      retry();
      return;
    }
    const { paused, nameWidth } = data;
    const mine = newStore();
    data = mine;
    data.paused = paused;
    // The Name column keeps the width it had, so a new connection does not move the columns.
    data.nameWidth = nameWidth;
    ui.message = null;
    ui.selected = null;
    ui.record = null;
    ui.lineMark = noLineMark();
    ui.page = 1;
    ui.anchor = null;
    env.setTimeout(() => {
      // Only the store of the connection that started this timer goes live.
      if (data === mine) goLive(data);
      tick();
    }, PICTURE_MS);
    await read(response);
    ui.message = data.hello.stopping ? 'ended' : 'lost';
    render();
    if (!data.hello.stopping) retry();
  }

  const SECRET_FILTERS = { 'secret-state': 'state', 'secret-project': 'project' };

  // The row that opened the popup, to give the focus back to it when the popup closes.
  let opener = null;

  async function openRow(rowId) {
    const row = data.rows.find((one) => rowKey(one) === rowId);
    // The popup shows the cells of the line at once; the whole record replaces them when it comes.
    ui.selected = rowId;
    ui.record = null;
    ui.lineMark = noLineMark();
    render();
    const found = row === undefined ? null : await getJson(`/api/record?project=${encodeURIComponent(row.project)}&at=${encodeURIComponent(row.at)}`);
    if (found !== null && ui.selected === rowId) {
      ui.record = found;
      const mine = noLineMark();
      mine.at = rowId;
      ui.lineMark = mine;
      render();
      // A line that has the version of its rules is decided again, to mark the command; an old line asks for nothing.
      if (typeof found.detail.rulesVersion === 'string') {
        const answer = answerOf(await postTest(bodyOf('line', { project: found.project, at: found.at }), () => ui.lineMark === mine));
        // An answer is for the line that asked: not for another line, nor for the popup that was closed since.
        if (ui.lineMark === mine && answer !== null) {
          mine.answer = answer;
          render();
        }
      }
    }
  }

  // The popup closes (by Escape, by its X or by a click on the backdrop): the table may take new lines again, and the focus
  // goes back to the row.
  function closePopup() {
    ui.selected = null;
    ui.record = null;
    ui.lineMark = noLineMark();
    render();
    tick();
    if (opener !== null && opener.parentNode !== null) opener.focus();
  }

  // ------------------------------------------------------------------------------------------------ the rule test

  // One request to POST /api/test with a body: the json of the answer, or null when there is none. A 429 or a 503 is tried once
  // more after a second, unless alive() says that nobody waits for it any more (then null at once). Whatever the server says
  // of an error is not used: the caller shows a fixed word or nothing.
  const sleep = (ms) => new Promise((resolve) => { env.setTimeout(resolve, ms); });
  async function postTest(body, alive, again = true) {
    let response;
    try {
      response = await env.fetch('/api/test', {
        method: 'POST', headers: { Authorization: `Bearer ${key}`, 'Content-Type': 'application/json' }, body: JSON.stringify(body),
      });
    } catch {
      return null;
    }
    if (response.ok) {
      try {
        return await response.json();
      } catch {
        return null;
      }
    }
    if (!again || (response.status !== 429 && response.status !== 503)) return null;
    await sleep(TEST_RETRY_MS);
    return alive() ? postTest(body, alive, false) : null;
  }

  // The test popup: the element that opened it (the focus goes back to it), how many times it was opened and how many times its field
  // changed (an answer is only for the open and the text that asked), the timer of the wait before a typed text is sent, and
  // whether a request is out and whether the field changed again while it was.
  let testOpener = null;
  let testOpens = 0;
  let testTexts = 0;
  let testTimer = null;
  let testBusy = false;
  let testAgain = false;

  // Tests the text of the field now: one request at a time; a text that changed while it was out is asked for after it.
  async function runTry() {
    env.clearTimeout(testTimer);
    testTimer = null;
    const { test } = ui;
    if (!test.open || test.input.trim() === '') return;
    if (testBusy) {
      testAgain = true;
      return;
    }
    testBusy = true;
    test.busy = true;
    const [opens, texts, sent] = [testOpens, testTexts, test.input];
    const answer = await postTest(bodyOf('try', {
      project: test.project, kind: test.kind, name: test.name, text: sent,
    }), () => testOpens === opens);
    testBusy = false;
    test.busy = false;
    if (testOpens === opens) {
      // The answer of a text that has changed since is not shown.
      if (testTexts === texts) {
        test.answer = answerOf(answer);
        test.asked = sent;
        test.state = test.answer === null ? 'unavailable' : null;
        test.note = false;
      }
      render();
    }
    if (testAgain) {
      testAgain = false;
      runTry();
    }
  }

  // The examples of the target of the test, once when the popup opens; a target with none (or an error) shows none.
  async function loadExamples() {
    const { test } = ui;
    const opens = testOpens;
    const found = examplesOf(await postTest(bodyOf('examples', { project: test.project, kind: test.kind, name: test.name }), () => testOpens === opens));
    if (testOpens === opens && test.open) {
      test.examples = found;
      render();
    }
  }

  // Opens the test of a target, with a rule pinned (allow[2]) or not, and the text of the field; a text is tested at once.
  function openTest({ project, kind, name }, rule, input, from) {
    testOpener = from;
    testOpens += 1;
    testTexts += 1;
    env.clearTimeout(testTimer);
    testTimer = null;
    ui.test = {
      ...noTest(), open: true, rule, input, project, kind, name,
    };
    render();
    doc.querySelector('[data-autofocus]').focus();
    loadExamples();
    runTry();
  }

  // The test popup closes (Escape, its X, the backdrop, or the browser): what is waiting for it is dropped and the focus goes back.
  function closeTest() {
    testOpens += 1;
    env.clearTimeout(testTimer);
    testTimer = null;
    ui.test = noTest();
    render();
    if (testOpener !== null && testOpener.parentNode !== null) testOpener.focus();
  }

  // The field has a text: it is tested after a short wait without a key, and an empty field has no answer.
  function typed(text) {
    if (text === ui.test.input) return;
    testTexts += 1;
    ui.test.input = text;
    if (text.trim() === '') {
      ui.test.answer = null;
      ui.test.state = null;
      env.clearTimeout(testTimer);
      testTimer = null;
    } else {
      env.clearTimeout(testTimer);
      testTimer = env.setTimeout(runTry, DEBOUNCE_MS);
    }
    render();
  }

  // Reads the lines older than the oldest one held, once: none new means no older ones.
  async function older() {
    const place = olderOf(model());
    if (place === null) return;
    const found = await getJson(`/api/log?project=${encodeURIComponent(place.project)}&at=${encodeURIComponent(place.at)}`);
    addOlder(data, place.project, found === null ? [] : found.lines);
  }

  // Goes to page n of the log table. A page that is not held yet (or held in part) reads older lines first. Page 1 is the
  // newest lines; any later page is kept by the key of its first row, so that its rows do not move when new lines come.
  async function goPage(n) {
    const start = startOf(pageView(tableRows(model()), ui), n);
    if (tableRows(model()).length < start + PAGE_SIZE && tableRows(model()).length < MAX_ROWS) await older();
    const rows = tableRows(model());
    if (n > 1 && rows[start] === undefined) {
      render();
      return;
    }
    ui.page = n;
    ui.anchor = n === 1 ? null : rowKey(rows[start]);
    render();
  }

  // The search or a filter changed: the table starts at page 1 again.
  function firstPage() {
    ui.page = 1;
    ui.anchor = null;
  }

  async function copy(what) {
    try {
      await env.clipboard().writeText(copyOf(model(), what));
    } catch {
      return;
    }
    ui.copied = what;
    render();
    env.setTimeout(() => {
      ui.copied = null;
      render();
    }, COPIED_MS);
  }

  // A filter has a new choice: the log filters are ui.filters[id], the two of Secrets ui.secretFilters; the page is no filter.
  function setFilter(id, value) {
    if (id === 'page') {
      goPage(Number(value));
    } else if (Object.hasOwn(SECRET_FILTERS, id)) {
      ui.secretFilters[SECRET_FILTERS[id]] = value;
    } else {
      ui.filters[id] = value;
      firstPage();
    }
  }

  // The choices of a dropdown: its name, the value now, and its options (the pages for the page dropdown).
  function choicesOf(id) {
    if (id === 'page') return pageChoices(pageView(tableRows(model()), ui));
    const { label, value, values } = filterChoices(model(), id);
    return { label, value, options: optionsOf(label, values) };
  }

  // The option that the keys are on is brought into view in the list, which scrolls when it is long.
  const showActive = () => doc.querySelector('[data-active]').scrollIntoView({ block: 'nearest' });

  // An option is chosen, by the pointer or by a key: the filter changes, the list closes and the button has the focus.
  function choose(id, value) {
    setFilter(id, value);
    ui.menu = null;
    render();
    doc.querySelector(`[data-combo="${id}"]`).focus();
  }

  // A key on the button of dropdown id. False when the key is not for the dropdown (Escape when it is closed, Tab, the key
  // / ...): the page does with it what it does.
  function comboAct(id, event) {
    const { value, options } = choicesOf(id);
    const done = comboKey(ui.menu, id, options, value, event, env.now());
    if (done === null) return false;
    if (done.prevent) event.preventDefault();
    if (done.choose !== null) setFilter(id, done.choose);
    ui.menu = done.menu;
    render();
    if (ui.menu !== null) showActive();
    return true;
  }

  // What a click, or Enter on a focused row, does.
  function activate(el) {
    const act = el.getAttribute('data-act');
    if (act === 'pause') {
      toggle(data, env.now());
      tick();
    } else if (act === 'row') {
      opener = el;
      openRow(el.getAttribute('data-key'));
      return;
    } else if (act === 'prev' || act === 'next') {
      goPage(pageView(tableRows(model()), ui).page + (act === 'next' ? 1 : -1));
      return;
    } else if (act === 'close') {
      closePopup();
      return;
    } else if (act === 'secret') {
      const id = el.getAttribute('data-key');
      ui.secret = ui.secret === id ? null : id;
    } else if (act === 'dropdown') {
      const id = el.getAttribute('data-combo');
      const { value, options } = choicesOf(id);
      ui.menu = clicked(ui.menu, id, options, value);
    } else if (act === 'option') {
      choose(el.getAttribute('data-combo'), el.getAttribute('data-value'));
      return;
    } else if (act === 'agent') {
      ui.agent[el.getAttribute('data-group')] = el.getAttribute('data-value');
    } else if (act === 'rule-denied') {
      // The denied calls of the target of a row of Rules: the three filters of Logs say so, and no search is left over.
      ui.filters = { project: el.getAttribute('data-project'), name: el.getAttribute('data-name'), status: DENIED };
      ui.search.logs = '';
      firstPage();
      env.location.hash = hashOf({ screen: 'logs', name: null });
    } else if (act === 'panel') {
      ui.panels = toggled(ui.panels, el.getAttribute('data-panel'), ui.phone);
      env.panels.set(ui.panels);
    } else if (act === 'rule') {
      ui.ruleOpen = el.getAttribute('data-rule');
      openTest(chosenOf(model()), ui.ruleOpen, '', el);
      return;
    } else if (act === 'test-this') {
      const record = shownRecord(model());
      openTest({ project: record.project, kind: record.kind, name: record.target }, null, record.command, el);
      return;
    } else if (act === 'close-test') {
      closeTest();
      return;
    } else if (act === 'example') {
      typed(el.getAttribute('data-value'));
      doc.querySelector('[data-autofocus]').focus();
      runTry();
      return;
    } else if (act === 'info') {
      const note = el.getAttribute('data-for') === 'test' ? ui.test : ui.lineMark;
      note.note = !note.note;
    } else if (act === 'theme') {
      ui.theme = nextTheme(ui.theme);
      env.theme.set(ui.theme);
    } else if (act === 'pretty') {
      ui.pretty = !ui.pretty;
    } else if (act === 'settings-view') {
      ui.settingsView = el.getAttribute('data-value') === 'json' ? 'json' : 'table';
    } else if (act === 'full') {
      ui.full = !ui.full;
    } else if (act === 'copy') {
      copy(el.getAttribute('data-what'));
      return;
    }
    render();
  }

  // The id of the dropdown whose button an element is, or null.
  const comboOf = (el) => (el.tagName === 'BUTTON' ? el.getAttribute('data-combo') : null);

  // A click outside the dropdowns closes the open list.
  function onClick(event) {
    const el = event.target.closest('[data-act]');
    // The popup (a dialog) is the backdrop too: only a click on the dialog itself, not on what is in it, closes it.
    if (el !== null && (el.getAttribute('data-act') === 'backdrop' || el.getAttribute('data-act') === 'backdrop-test')) {
      if (event.target === el) (el.getAttribute('data-act') === 'backdrop' ? closePopup : closeTest)();
      return;
    }
    const outside = ui.menu !== null && (el === null || el.getAttribute('data-combo') === null);
    if (outside) ui.menu = null;
    if (el !== null) activate(el);
    else if (outside) render();
  }

  // The text of a search field was changed.
  function onChange(event) {
    const el = event.target.closest('[data-act]');
    if (el === null) return;
    if (el.getAttribute('data-act') === 'test-input') {
      typed(el.value);
      return;
    }
    ui.search[el.getAttribute('data-field')] = el.value;
    if (el.getAttribute('data-field') === 'logs') firstPage();
    render();
  }

  // The key / goes to the search field, unless a field has the keys already.
  function onKey(event) {
    const combo = comboOf(event.target);
    if (combo !== null && comboAct(combo, event)) return;
    if (event.key === 'Enter' || event.key === ' ') {
      // A row has the focus: the key opens it, as a click does.
      const row = event.target.closest('[data-key]');
      if (row !== null) {
        event.preventDefault();
        activate(row);
      }
      return;
    }
    if (event.key === 'Escape') {
      // The test popup is on top of the popup of a line: Escape closes it alone, and the browser is told that the key is done, so
      // that it does not close the popup under it too.
      if (ui.test.open) {
        event.preventDefault();
        closeTest();
        return;
      }
      // A search field (the only input) that has a text: Escape empties it, and the next Escape closes the record.
      const field = event.target.tagName === 'INPUT' ? event.target.getAttribute('data-field') : null;
      if (field !== null && ui.search[field] !== '') {
        ui.search[field] = '';
        firstPage();
        render();
        return;
      }
      if (ui.selected !== null) closePopup();
      return;
    }
    if (event.key !== '/' || ['INPUT', 'TEXTAREA'].includes(event.target.tagName)) return;
    if (doc.querySelector('[data-act="search"]') === null) return;
    event.preventDefault();
    // An open list closes: the focus leaves its button.
    if (ui.menu !== null) {
      ui.menu = null;
      render();
    }
    doc.querySelector('[data-act="search"]').focus();
  }

  // The pointer, the focus or the scroll in the table holds new lines back; when it leaves, they may come.
  const inTable = (el) => el !== null && el !== undefined && el.closest !== undefined && el.closest('[data-hold]') !== null;
  function hold(name, value) {
    ui.hold[name] = value;
    tick();
  }

  const listeners = {
    click: onClick,
    input: onChange,
    change: onChange,
    keydown: onKey,
    // The space that opens a list on the keydown must not click the button again when the key is up.
    keyup: (event) => event.key === ' ' && comboOf(event.target) !== null && event.preventDefault(),
    mouseover: (event) => inTable(event.target) && hold('pointer', true),
    mouseout: (event) => inTable(event.target) && hold('pointer', inTable(event.relatedTarget)),
    focusin: (event) => inTable(event.target) && hold('focus', true),
    focusout: (event) => {
      // The note of an info icon goes when the icon loses the focus.
      if (event.target.getAttribute('data-act') === 'info') {
        ui.test.note = false;
        ui.lineMark.note = false;
        render();
      }
      if (inTable(event.target)) hold('focus', false);
    },
  };
  for (const [name, listener] of Object.entries(listeners)) doc.addEventListener(name, listener);
  // The dialog tells that it closed with an event that does not rise, so it is caught on the way down. A close that the page
  // did not ask for (the browser closed it) clears the line that was open.
  doc.addEventListener('close', (event) => {
    if (event.target.closest('[data-test]') !== null) {
      if (ui.test.open) closeTest();
    } else if (event.target.closest('[data-popup]') !== null && ui.selected !== null) {
      closePopup();
    }
  }, true);
  doc.addEventListener('scroll', (event) => {
    if (inTable(event.target)) hold('scrolled', event.target.closest('[data-hold]').scrollTop > 0 || event.target.closest('[data-hold]').scrollLeft > 0);
  }, true);
  env.win.addEventListener('hashchange', () => {
    ui.route = routeOf(env.location.hash);
    ui.hold = noHold();
    ui.menu = null;
    firstPage();
    // The line that was open belongs to the screen it was opened on.
    ui.selected = null;
    ui.record = null;
    ui.lineMark = noLineMark();
    if (ui.test.open) closeTest();
    render();
    tick();
  });

  // The clock moves the charts: look at it now and then.
  function refresh() {
    render();
    env.setTimeout(refresh, REFRESH_MS);
  }

  render();
  if (key === null) {
    ui.message = 'key';
    render();
    return { model, done: Promise.resolve() };
  }
  env.setTimeout(refresh, REFRESH_MS);
  return { model, done: connect() };
}
