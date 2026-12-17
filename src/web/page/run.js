// Joins the stream, the store, the views and the nodes. start(env) gives the page its life: env holds what the browser
// gives (the document, the address, the history, the storage of the tab, fetch, timers, the clock and the clipboard), so
// that a test can give a stand-in for each.
//
// The key stands in the address, `#k=KEY`, only at the start. It is taken out of the address bar at once (replaceState),
// kept in the storage of this tab, and sent in the Authorization header. There is no cookie.
//
// ui, what the person chose, is { route, search: { logs, targets, secrets }, filters: { project, name, status },
// secretFilters: { state, project }, selected (the key of the row opened), record (its record line), secret (the key of
// the secret opened), agent: { program, machine, project }, copied (what was just copied), message (a key of
// WORDS.messages or null), hold: { pointer, focus, scrolled } }. All events are caught once, on the document.

import { patch } from './dom.js';
import {
  addOlder, apply, goLive, newStore, nextRelease, release, rowKey, toggle,
} from './store.js';
import {
  copyOf, hashOf, olderOf, page, routeOf,
} from './views.js';

// How long a copied button shows its tick, how long the picture of a connection may take, how often the page looks at the
// clock, and the waits before a new try.
export const COPIED_MS = 1500;
export const PICTURE_MS = 500;
export const REFRESH_MS = 15000;
export const RETRY_MS = 1000;
export const RETRY_MAX_MS = 30000;
const KEY_NAME = 'ksproxy-key';
const KEY_IN_ADDRESS = /^#k=([0-9a-f]{1,128})/;

const noHold = () => ({ pointer: false, focus: false, scrolled: false });

export function newUi(route) {
  return {
    route,
    search: { logs: '', targets: '', secrets: '' },
    filters: { project: '', name: '', status: '' },
    secretFilters: { state: '', project: '' },
    selected: null,
    record: null,
    secret: null,
    agent: { program: 'claude', machine: 'here', project: 'all' },
    copied: null,
    check: null,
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
  let data = newStore();
  let failures = 0;
  let timer = null;
  const model = () => ({ data, ui, now: env.now() });
  const render = () => patch(doc, doc.body, page(model()));
  const held = () => ui.hold.pointer || ui.hold.focus || ui.hold.scrolled;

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

  const FILTERS = { project: 'project', name: 'name', status: 'status' };
  const SECRET_FILTERS = { 'secret-state': 'state', 'secret-project': 'project' };

  async function openRow(rowId) {
    const row = data.rows.find((one) => rowKey(one) === rowId);
    // The panel shows the cells of the line at once; the whole record replaces them when it comes.
    ui.selected = rowId;
    ui.record = null;
    render();
    // A panel that is under the fold (a narrow screen) is brought into view, once, as far as needed.
    const panel = doc.querySelector('[data-record]');
    if (panel !== null && panel.getBoundingClientRect().top > env.win.innerHeight) panel.scrollIntoView({ block: 'nearest' });
    const found = row === undefined ? null : await getJson(`/api/record?project=${encodeURIComponent(row.project)}&at=${encodeURIComponent(row.at)}`);
    if (found !== null && ui.selected === rowId) {
      ui.record = found;
      render();
    }
  }

  async function older() {
    const place = olderOf(model());
    if (place === null) return;
    const found = await getJson(`/api/log?project=${encodeURIComponent(place.project)}&at=${encodeURIComponent(place.at)}`);
    addOlder(data, place.project, found === null ? [] : found.lines);
    render();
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

  // The row that opened the record, to give the focus back to it when Escape closes the record.
  let opener = null;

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
    } else if (act === 'older') {
      older();
      return;
    } else if (act === 'secret') {
      const id = el.getAttribute('data-key');
      ui.secret = ui.secret === id ? null : id;
    } else if (act === 'agent') {
      ui.agent[el.getAttribute('data-group')] = el.getAttribute('data-value');
    } else if (act === 'full') {
      ui.full = !ui.full;
    } else if (act === 'check') {
      ui.check = env.now();
    } else if (act === 'copy') {
      copy(el.getAttribute('data-what'));
      return;
    }
    render();
  }

  function onClick(event) {
    const el = event.target.closest('[data-act]');
    if (el !== null) activate(el);
  }

  // A search field or a choice of a filter was changed.
  function onChange(event) {
    const el = event.target.closest('[data-act]');
    if (el === null) return;
    const act = el.getAttribute('data-act');
    const field = el.getAttribute('data-field');
    if (act === 'search') ui.search[field] = el.value;
    else if (act === 'filter' && Object.hasOwn(SECRET_FILTERS, field)) ui.secretFilters[SECRET_FILTERS[field]] = el.value;
    else if (act === 'filter') ui.filters[FILTERS[field]] = el.value;
    render();
  }

  // The key / goes to the search field, unless a field has the keys already.
  function onKey(event) {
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
      // A search field (the only input) that has a text: Escape empties it, and the next Escape closes the record.
      const field = event.target.tagName === 'INPUT' ? event.target.getAttribute('data-field') : null;
      if (field !== null && ui.search[field] !== '') {
        ui.search[field] = '';
        render();
        return;
      }
      if (ui.selected === null) return;
      ui.selected = null;
      ui.record = null;
      render();
      if (opener !== null && opener.parentNode !== null) opener.focus();
      return;
    }
    if (event.key !== '/' || ['INPUT', 'SELECT', 'TEXTAREA'].includes(event.target.tagName)) return;
    const field = doc.querySelector('[data-act="search"]');
    if (field === null) return;
    event.preventDefault();
    field.focus();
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
    mouseover: (event) => inTable(event.target) && hold('pointer', true),
    mouseout: (event) => inTable(event.target) && hold('pointer', inTable(event.relatedTarget)),
    focusin: (event) => inTable(event.target) && hold('focus', true),
    focusout: (event) => inTable(event.target) && hold('focus', false),
  };
  for (const [name, listener] of Object.entries(listeners)) doc.addEventListener(name, listener);
  doc.addEventListener('scroll', (event) => {
    if (inTable(event.target)) hold('scrolled', event.target.closest('[data-hold]').scrollTop > 0 || event.target.closest('[data-hold]').scrollLeft > 0);
  }, true);
  env.win.addEventListener('hashchange', () => {
    ui.route = routeOf(env.location.hash);
    ui.hold = noHold();
    // The line that was open belongs to the screen it was opened on.
    ui.selected = null;
    ui.record = null;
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
