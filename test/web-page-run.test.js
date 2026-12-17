import test from 'node:test';
import assert from 'node:assert/strict';
import { COPIED_MS, PICTURE_MS, REFRESH_MS, newUi, retryAfter, start, takeKey } from '../src/web/page/run.js';
import { groupKey as groupKeyOf } from '../src/web/page/panels.js';
import { FLUSH_MS } from '../src/web/page/store.js';
import { TYPE_MS } from '../src/web/page/dropdown.js';
import { FakeDocument, fakeClock, nodesWhere } from './page-dom.js';
import { NOW, call, logOf, manyProjects, noProject, oneProject, panelEnv, recordOf } from './page-world.js';

// The life of the page: the stream, the store, the views and the nodes, joined by run.js, in a stand-in document, with a
// clock that moves only when the test moves it and a fetch that the test answers.

const KEY = 'ab'.repeat(32);
const settle = () => new Promise((resolve) => { setImmediate(resolve); });
const encoder = new TextEncoder();

// An answer of the stream that the test feeds.
function streamAnswer(status = 200) {
  let controller;
  const body = new ReadableStream({ start(c) { controller = c; } });
  return {
    response: { status, ok: status === 200, body },
    async push(lines) {
      controller.enqueue(encoder.encode(`${lines.map((l) => (typeof l === 'string' ? l : JSON.stringify(l))).join('\n')}\n`));
      await settle();
    },
    async partial(text) {
      controller.enqueue(encoder.encode(text));
      await settle();
    },
    async end() {
      controller.close();
      await settle();
    },
    async fail() {
      controller.error(new Error('broken'));
      await settle();
    },
  };
}

// The environment: answers is a list of what each fetch of the stream gives (a streamAnswer, or an Error to throw); other
// paths are answered by routes.
function world({ hash = `#k=${KEY}`, answers = [streamAnswer()], routes = {}, storage = new Map(), clipboard = { text: [] }, theme = { value: 'system', set: [] }, panels = { c: [], o: [] }, phone = false } = {}) {
  const stand = panelEnv(panels, phone);
  const doc = new FakeDocument();
  const clock = fakeClock(NOW);
  const windowListeners = new Map();
  const fetched = [];
  const replaced = [];
  const queue = [...answers];
  const location = { hash, pathname: '/' };
  const env = {
    doc,
    win: { addEventListener: (type, fn) => windowListeners.set(type, fn) },
    location,
    history: { replaceState: (...args) => replaced.push(args) },
    storage: () => ({ getItem: (k) => storage.get(k) ?? null, setItem: (k, v) => storage.set(k, v) }),
    theme: { get: () => theme.value, set: (choice) => { theme.value = choice; theme.set.push(choice); } },
    panels: stand.panels,
    matchMedia: stand.matchMedia,
    clipboard: () => ({ writeText: async (text) => { if (clipboard.fail) throw new Error('no'); clipboard.text.push(text); } }),
    fetch: async (path, options) => {
      fetched.push([path, options]);
      if (path === '/api/stream') {
        const next = queue.shift();
        if (next instanceof Error) throw next;
        return next.response;
      }
      const route = Object.entries(routes).find(([prefix]) => path.startsWith(prefix));
      if (route === undefined) return { ok: false, status: 404 };
      if (route[1] instanceof Error) throw route[1];
      return { ok: true, status: 200, json: async () => route[1] };
    },
    setTimeout: clock.setTimeout,
    clearTimeout: clock.clearTimeout,
    now: clock.now,
  };
  return { env, doc, clock, fetched, replaced, windowListeners, storage, location, clipboard, theme, held: stand.held };
}

const where = (doc, attr, value) => nodesWhere(doc.body, (n) => n.getAttribute(attr) === value);
const click = (doc, node) => doc.fire('click', node);
const rowsOf = (doc) => where(doc, 'data-act', 'row');
const text = (doc) => doc.body.textContent;
// The name of a button that is an icon: its aria-label. Its visible text is only the count, or nothing.
const label = (node) => node.getAttribute('aria-label');
// The popup: the dialog of the page, which is open while a line is opened.
const popupOf = (doc) => where(doc, 'data-popup', '')[0];

test('the key stands in the address once: it is kept for the tab, the address is cleaned, and no cookie is used', () => {
  const w = world();
  assert.equal(takeKey(w.env), KEY);
  assert.equal(w.storage.get('ksproxy-key'), KEY);
  assert.deepEqual(w.replaced, [[null, '', '/#/overview']]);
  // Later, in the same tab: no key in the address, so the storage has it.
  const again = world({ hash: '#/logs', storage: w.storage });
  assert.equal(takeKey(again.env), KEY);
  assert.deepEqual(again.replaced, []);
  assert.equal(takeKey(world({ hash: '#/logs' }).env), null);
  // A storage that cannot be used: the key is still taken from the address, and there is none without it.
  const broken = (hash) => ({ ...world({ hash }).env, storage: () => { throw new Error('private window'); } });
  assert.equal(takeKey(broken(`#k=${KEY}`)), KEY);
  assert.equal(takeKey(broken('#/logs')), null);
  // Only a key of hex signs is one.
  assert.equal(takeKey(world({ hash: '#k=not a key' }).env), null);
  assert.ok(!JSON.stringify(Object.keys(w.doc)).includes('cookie'));
});

test('without a key the page says so and asks for nothing', async () => {
  const w = world({ hash: '#/overview' });
  const app = start(w.env);
  await app.done;
  assert.ok(text(w.doc).includes('Key needed'));
  assert.deepEqual(w.fetched, []);
  assert.equal(w.clock.pending(), 0);
});

test('the stream: the key goes in the header, lines come in pieces, and the picture is drawn', async () => {
  const stream = streamAnswer();
  const w = world({ answers: [stream] });
  const app = start(w.env);
  await settle();
  assert.deepEqual(w.fetched[0], ['/api/stream', { headers: { Authorization: `Bearer ${KEY}` } }]);
  const lines = manyProjects().map((l) => JSON.stringify(l));
  const cut = lines[3].length >> 1;
  await stream.partial(`${lines.slice(0, 3).join('\n')}\n${lines[3].slice(0, cut)}`);
  await stream.partial(`${lines[3].slice(cut)}\n\nnot json\n5\nnull\n${lines.slice(4).join('\n')}\n`);
  assert.ok(text(w.doc).includes('billing-db'));
  assert.equal(rowsOf(w.doc).length, 6);
  assert.equal(app.model().data.names.length, 3);
  await stream.end();
  await app.done;
});

test('the stream ends: Start has ended after stopping, else No connection and a new try after a wait that grows', async () => {
  const first = streamAnswer();
  const second = streamAnswer();
  const third = streamAnswer();
  const w = world({ answers: [first, second, third] });
  const app = start(w.env);
  await settle();
  await first.push(oneProject());
  await first.end();
  await app.done;
  assert.ok(text(w.doc).includes('No connection to the page. Trying again.'));
  // The wait is 1 s, and the picture of the next connection is a new one.
  await w.clock.advance(999);
  assert.equal(w.fetched.filter(([p]) => p === '/api/stream').length, 1);
  await w.clock.advance(1);
  await settle();
  assert.equal(w.fetched.filter(([p]) => p === '/api/stream').length, 2);
  await second.push(noProject());
  assert.ok(!text(w.doc).includes('No connection'));
  assert.ok(!text(w.doc).includes('billing-db'));
  await second.end();
  await settle();
  // A connection that gave a picture starts the waits again at one second.
  await w.clock.advance(1000);
  await settle();
  assert.equal(w.fetched.filter(([p]) => p === '/api/stream').length, 3);
  await third.push([{ t: 'hello', stopping: true }]);
  await third.end();
  await settle();
  assert.ok(text(w.doc).includes('Start has ended. Run it again and open its new address.'));
  await w.clock.advance(120_000);
  assert.equal(w.fetched.filter(([p]) => p === '/api/stream').length, 3);
  assert.deepEqual([0, 1, 2, 3, 4, 5, 6, 9].map(retryAfter), [1000, 2000, 4000, 8000, 16000, 30000, 30000, 30000]);
});

test('a refused or broken connection: 401 is Key needed, 429 is too many tabs, another answer or none is No connection; all but 401 try again', async () => {
  const w = world({ answers: [streamAnswer(401)] });
  await start(w.env).done;
  assert.ok(text(w.doc).includes('Key needed'));
  await w.clock.advance(120_000);
  assert.equal(w.fetched.length, 1);
  for (const [answer, message] of [[streamAnswer(429), 'too many tabs'], [streamAnswer(500), 'No connection to the page. Trying again.'], [new Error('refused'), 'No connection to the page. Trying again.']]) {
    const good = streamAnswer();
    const v = world({ answers: [answer, good] });
    await start(v.env).done;
    assert.ok(text(v.doc).includes(message), message);
    await v.clock.advance(1000);
    await settle();
    assert.equal(v.fetched.filter(([p]) => p === '/api/stream').length, 2);
    await good.push(oneProject());
    assert.ok(!text(v.doc).includes(message));
    assert.ok(text(v.doc).includes('billing'));
  }
  const broken = streamAnswer();
  const b = world({ answers: [broken, streamAnswer()] });
  const app = start(b.env);
  await settle();
  await broken.fail();
  await app.done;
  assert.ok(text(b.doc).includes('No connection'));
});

// A page that has its picture and has gone live.
async function live(lines = oneProject(), options = {}) {
  const stream = streamAnswer();
  const w = world({ answers: [stream], ...options });
  const app = start(w.env);
  await settle();
  await stream.push(lines);
  await w.clock.advance(PICTURE_MS);
  return { ...w, stream, app };
}

test('90 new lines in 10 seconds change the table at most 5 times, and no row that stays is touched; 500 lines never make a page longer than 100 rows', async () => {
  const w = await live();
  const body = nodesWhere(w.doc.body, (n) => n.tagName === 'TBODY')[0];
  const before = [...body.childNodes];
  assert.equal(before.length, 4);
  w.doc.touched.length = 0;
  let changes = 0;
  let last = [...body.childNodes];
  // The records come at 0, 111, 222 ... ms: the changes in these 10 seconds are those before the end.
  for (let n = 0; n < 90; n += 1) {
    await w.stream.push([logOf('billing', call({ command: `burst ${n}` }), `1:9:${n}`, 0)]);
    await w.clock.advance(111);
    const now = [...body.childNodes];
    if (now.length !== last.length && n < 89) changes += 1;
    last = now;
  }
  assert.ok(changes <= 5, `${changes} changes of the table`);
  assert.ok(changes >= 4);
  for (const row of before) assert.ok(!w.doc.touched.includes(row), 'a row that stays was touched');
  await w.clock.advance(FLUSH_MS);
  assert.equal(body.childNodes.length, 94);
  assert.deepEqual(body.childNodes.slice(-4), before);
  // 410 more: the store holds 504 rows, the table one page of 100, and the pager says so.
  for (let n = 90; n < 500; n += 1) await w.stream.push([logOf('billing', call({ command: `burst ${n}` }), `1:9:${n}`, 0)]);
  await w.clock.advance(FLUSH_MS);
  assert.equal(w.app.model().data.rows.length, 504);
  assert.equal(body.childNodes.length, 100);
  assert.ok(text(w.doc).includes('1–100 of 504'));
});

test('500 new lines in 10 seconds change the table at most 5 times (a change is a new first row or a new length), and a page stays at 100 rows', async () => {
  const w = await live();
  const body = nodesWhere(w.doc.body, (n) => n.tagName === 'TBODY')[0];
  let changes = 0;
  let last = [...body.childNodes];
  // The records come at 0, 20, 40 ... ms: the changes in these 10 seconds are those before the end.
  for (let n = 0; n < 500; n += 1) {
    await w.stream.push([logOf('billing', call({ command: `burst ${n}` }), `1:9:${n}`, 0)]);
    await w.clock.advance(20);
    const now = [...body.childNodes];
    if ((now.length !== last.length || now[0] !== last[0]) && n < 499) changes += 1;
    assert.ok(now.length <= 100);
    last = now;
  }
  assert.ok(changes <= 5, `${changes} changes of the table`);
  assert.ok(changes >= 4, `${changes} changes of the table`);
  await w.clock.advance(FLUSH_MS);
  assert.equal(w.app.model().data.rows.length, 504);
  assert.equal(body.childNodes.length, 100);
  assert.ok(text(w.doc).includes('1–100 of 504'));
});

test('lines wait while the pointer, the focus or the scroll is in the table, and the button counts them', async () => {
  const w = await live();
  const pause = () => where(w.doc, 'data-act', 'pause')[0];
  const box = nodesWhere(w.doc.body, (n) => n.getAttribute('data-hold') !== null)[0];
  const cell = box.find('[data-act="row"]');
  const rows = () => rowsOf(w.doc).length;
  const send = async (n) => {
    await w.stream.push([logOf('billing', call({ command: `more ${n}` }), `1:8:${n}`, 0)]);
    await w.clock.advance(FLUSH_MS);
  };
  assert.equal(rows(), 4);
  // The pointer is in the table.
  w.doc.fire('mouseover', cell);
  await send(1);
  await send(2);
  assert.equal(rows(), 4);
  assert.equal(label(pause()), 'Resume, 2');
  assert.equal(pause().textContent, '2');
  // The pointer moves to another cell of the table: still held. It leaves: the lines come in.
  w.doc.fire('mouseout', cell, { relatedTarget: box });
  await send(3);
  assert.equal(rows(), 4);
  w.doc.fire('mouseout', cell, { relatedTarget: null });
  assert.equal(rows(), 7);
  assert.equal(label(pause()), 'Pause');
  assert.equal(pause().textContent, '');
  // The focus is in the table.
  w.doc.fire('focusin', cell);
  await send(4);
  assert.equal(rows(), 7);
  w.doc.fire('focusout', cell);
  assert.equal(rows(), 8);
  // The table is scrolled down.
  box.scrollTop = 50;
  w.doc.fire('scroll', box);
  await send(5);
  assert.equal(rows(), 8);
  assert.equal(label(pause()), 'Resume, 1');
  box.scrollTop = 0;
  w.doc.fire('scroll', box);
  assert.equal(rows(), 9);
  // The table scrolled sideways holds the lines back as well, and lets them in when it is back at the left.
  box.scrollLeft = 40;
  w.doc.fire('scroll', box);
  await send(7);
  assert.equal(rows(), 9);
  assert.equal(label(pause()), 'Resume, 1');
  box.scrollLeft = 0;
  w.doc.fire('scroll', box);
  assert.equal(rows(), 10);
  assert.equal(w.app.model().ui.hold.scrolled, false);
  // Events outside the table, and a scroll of the document, hold nothing.
  const outside = w.doc.body.find('[data-act="search"]');
  for (const type of ['mouseover', 'mouseout', 'focusin', 'focusout']) w.doc.fire(type, outside, { relatedTarget: null });
  w.doc.fire('scroll', w.doc);
  w.doc.fire('mouseover', undefined);
  await send(6);
  assert.equal(rows(), 11);
});

test('Pause holds the table, counts, and Resume lets 12 lines in', async () => {
  const w = await live();
  const pause = () => where(w.doc, 'data-act', 'pause')[0];
  assert.equal(label(pause()), 'Pause');
  assert.equal(pause().getAttribute('title'), 'Pause');
  click(w.doc, pause());
  assert.equal(label(pause()), 'Resume, 0');
  assert.equal(pause().textContent, '0');
  for (let n = 0; n < 12; n += 1) await w.stream.push([logOf('billing', call({ command: `paused ${n}` }), `1:7:${n}`, 0)]);
  await w.clock.advance(60_000);
  assert.equal(rowsOf(w.doc).length, 4);
  assert.equal(label(pause()), 'Resume, 12');
  assert.equal(pause().textContent, '12');
  assert.equal(w.clock.pending(), 1);
  click(w.doc, pause());
  assert.equal(rowsOf(w.doc).length, 16);
  assert.equal(label(pause()), 'Pause');
});

test('the search and the filters: typing keeps the field, Escape empties the search, the first choice empties a filter, and the key / goes to the search', async () => {
  const w = await live(manyProjects());
  const field = w.doc.body.find('[data-act="search"]');
  const typed = (value) => {
    field.valueText = value;
    w.doc.fire('input', field);
  };
  w.doc.fire('input', w.doc.body);
  typed('.*');
  assert.equal(rowsOf(w.doc).length, 0);
  assert.ok(text(w.doc).includes('No logs'));
  typed('(');
  typed('');
  assert.equal(w.doc.body.find('[data-act="search"]'), field);
  typed('ttl');
  assert.equal(rowsOf(w.doc).length, 1);
  // A choice with the pointer: the button opens the list, an option of it chooses.
  const filter = (name, value) => {
    click(w.doc, where(w.doc, 'data-combo', name).find((n) => n.tagName === 'BUTTON'));
    click(w.doc, where(w.doc, 'data-act', 'option').find((n) => n.getAttribute('data-value') === value));
  };
  filter('project', 'default');
  assert.equal(rowsOf(w.doc).length, 0);
  // There is no Clear button: the first choice of a filter, its name, means all.
  assert.equal(where(w.doc, 'data-act', 'clear').length, 0);
  const button = () => where(w.doc, 'data-combo', 'project').find((n) => n.tagName === 'BUTTON');
  assert.equal(button().textContent, 'default');
  click(w.doc, button());
  assert.equal(where(w.doc, 'data-act', 'option')[0].textContent, 'Project');
  click(w.doc, where(w.doc, 'data-act', 'option')[0]);
  assert.equal(button().textContent, 'Project');
  assert.equal(w.doc.activeElement, button());
  assert.equal(rowsOf(w.doc).length, 1);
  // Escape in the search field empties it, and only that.
  assert.equal(w.doc.fire('keydown', field, { key: 'Escape' }).defaultPrevented, false);
  assert.equal(w.app.model().ui.search.logs, '');
  assert.equal(field.value, '');
  assert.equal(rowsOf(w.doc).length, 6);
  // Escape in an empty field, with no line open, does nothing; Escape elsewhere does not touch a search.
  w.doc.fire('keydown', field, { key: 'Escape' });
  assert.equal(rowsOf(w.doc).length, 6);
  typed('ttl');
  w.doc.fire('keydown', w.doc.body, { key: 'Escape' });
  assert.equal(w.app.model().ui.search.logs, 'ttl');
  typed('');
  filter('project', 'default');
  assert.equal(rowsOf(w.doc).length, 2);
  filter('name', 'default/web1');
  assert.equal(rowsOf(w.doc).length, 1);
  filter('status', 'ok');
  assert.equal(rowsOf(w.doc).length, 0);
  filter('project', '');
  filter('name', '');
  filter('status', '');
  assert.equal(rowsOf(w.doc).length, 6);
  // The key /
  const slash = w.doc.fire('keydown', w.doc.body, { key: '/' });
  assert.equal(slash.defaultPrevented, true);
  assert.equal(w.doc.activeElement, field);
  w.doc.activeElement = null;
  for (const tagName of ['INPUT', 'TEXTAREA']) assert.equal(w.doc.fire('keydown', { tagName }, { key: '/' }).defaultPrevented, false);
  assert.equal(w.doc.fire('keydown', w.doc.body, { key: 'a' }).defaultPrevented, false);
  assert.equal(w.doc.activeElement, null);
  // Targets and Secrets have the same field, with their own text.
  w.env.location.hash = '#/targets';
  w.windowListeners.get('hashchange')();
  w.doc.fire('input', (() => { const f = w.doc.body.find('[data-act="search"]'); f.valueText = 'k8s'; return f; })());
  assert.ok(!text(w.doc).includes('billing-db'));
  w.env.location.hash = '#/secrets';
  w.windowListeners.get('hashchange')();
  const secrets = w.doc.body.find('[data-act="search"]');
  secrets.valueText = 'crm';
  w.doc.fire('input', secrets);
  assert.equal(nodesWhere(w.doc.body, (n) => n.getAttribute('data-act') === 'secret').length, 1);
  filter('secret-state', 'missing');
  assert.equal(nodesWhere(w.doc.body, (n) => n.getAttribute('data-act') === 'secret').length, 0);
  filter('secret-project', 'default');
  filter('secret-state', '');
  filter('secret-project', '');
  assert.equal(nodesWhere(w.doc.body, (n) => n.getAttribute('data-act') === 'secret').length, 1);
  w.doc.fire('keydown', secrets, { key: 'Escape' });
  assert.equal(nodesWhere(w.doc.body, (n) => n.getAttribute('data-act') === 'secret').length, 5);
  assert.equal(where(w.doc, 'data-act', 'clear').length, 0);
  // No search field on a screen without one: the key does nothing.
  w.env.location.hash = '#/agents';
  w.windowListeners.get('hashchange')();
  assert.equal(w.doc.fire('keydown', w.doc.body, { key: '/' }).defaultPrevented, false);
});

test('a click on a row opens the popup with its whole record, and a second click before the answer wins', async () => {
  const record = recordOf('billing', '1:1:100', call({ command: 'select count(*) from invoices', from: 'this machine' }));
  const w = await live(oneProject(), { routes: { '/api/record?project=billing&at=1%3A1%3A100': record, '/api/record?project=billing&at=1%3A1%3A200': { ...record, command: 'second' } } });
  assert.equal(popupOf(w.doc).open, false);
  click(w.doc, w.doc.body);
  click(w.doc, rowsOf(w.doc)[0]);
  // The cells of the line are in the popup at once, and the dialog is opened as a modal.
  assert.equal(popupOf(w.doc).open, true);
  assert.equal(popupOf(w.doc).modal, true);
  assert.equal(popupOf(w.doc).opened, 1);
  await settle();
  assert.equal(w.fetched.at(-1)[0], '/api/record?project=billing&at=1%3A1%3A100');
  assert.deepEqual(w.fetched.at(-1)[1], { headers: { Authorization: `Bearer ${KEY}` } });
  assert.ok(popupOf(w.doc).textContent.includes('this machine'));
  // The record that comes while the popup is open does not open it again.
  assert.equal(popupOf(w.doc).opened, 1);
  assert.equal(where(w.doc, 'class', 'sel').length, 1);
  // Escape closes the popup and gives the focus back to the row; with no popup open it does nothing.
  const opener = rowsOf(w.doc)[0];
  w.doc.activeElement = null;
  w.doc.fire('keydown', w.doc.body, { key: 'Escape' });
  assert.equal(w.app.model().ui.selected, null);
  assert.equal(w.app.model().ui.record, null);
  assert.equal(popupOf(w.doc).open, false);
  assert.equal(popupOf(w.doc).closed, 1);
  assert.equal(w.doc.activeElement, opener);
  w.doc.activeElement = null;
  assert.equal(w.doc.fire('keydown', w.doc.body, { key: 'Escape' }).defaultPrevented, false);
  assert.equal(w.doc.activeElement, null);
  click(w.doc, rowsOf(w.doc)[0]);
  await settle();
  // A later click: the answer of the earlier one, if it came last, is dropped.
  click(w.doc, rowsOf(w.doc)[0]);
  click(w.doc, rowsOf(w.doc)[1]);
  await settle();
  assert.equal(w.app.model().ui.record.command, 'second');
  // A row that is not there, a record that cannot be read, and a fetch that throws.
  const fake = w.doc.createElement('tr');
  fake.setAttribute('data-act', 'row');
  fake.setAttribute('data-key', 'nothing 1:1:1');
  click(w.doc, fake);
  await settle();
  assert.equal(w.app.model().ui.selected, 'nothing 1:1:1');
  assert.equal(popupOf(w.doc).open, false);
  // A record that the server does not have: no answer, but the popup shows the cells of the line at once, no dead click.
  click(w.doc, rowsOf(w.doc)[2]);
  assert.equal(w.app.model().ui.record, null);
  assert.equal(popupOf(w.doc).open, true);
  assert.ok(popupOf(w.doc).textContent.includes(w.app.model().data.rows[2].command));
  await settle();
  assert.equal(w.app.model().ui.record, null);
  assert.ok(popupOf(w.doc).textContent.includes(w.app.model().data.rows[2].command));
  const t = await live(oneProject(), { routes: { '/api/record': new Error('down') } });
  click(t.doc, rowsOf(t.doc)[0]);
  await settle();
  assert.equal(t.app.model().ui.record, null);
});

test('the popup closes by its X, by a click on the backdrop (not by a click in it), by Escape and by the browser; the focus goes back to the row', async () => {
  const w = await live(oneProject());
  const opener = () => rowsOf(w.doc)[1];
  const open = async () => {
    click(w.doc, opener());
    await settle();
    assert.equal(popupOf(w.doc).open, true);
    w.doc.activeElement = null;
  };
  // The X.
  await open();
  click(w.doc, where(w.doc, 'data-act', 'close')[0]);
  assert.deepEqual([popupOf(w.doc).open, w.app.model().ui.selected, w.doc.activeElement === opener()], [false, null, true]);
  // A click inside the popup (on its title, or on the dialog's body) does not close it; a click on the dialog itself (the backdrop) does.
  await open();
  click(w.doc, nodesWhere(popupOf(w.doc), (n) => n.tagName === 'H2')[0]);
  assert.equal(popupOf(w.doc).open, true);
  click(w.doc, popupOf(w.doc));
  assert.deepEqual([popupOf(w.doc).open, w.app.model().ui.selected, w.doc.activeElement === opener()], [false, null, true]);
  // The cancel of the browser (Escape) is left to the page: the key does the closing, and a close that the browser did alone is taken in.
  await open();
  w.doc.fire('cancel', popupOf(w.doc));
  assert.equal(w.app.model().ui.selected !== null, true);
  popupOf(w.doc).attributes.delete('open');
  w.doc.fire('close', popupOf(w.doc));
  assert.deepEqual([w.app.model().ui.selected, w.doc.activeElement === opener()], [null, true]);
  // A close of something that is no popup, and a close when nothing is open, do nothing.
  await open();
  w.doc.fire('close', w.doc.body);
  w.doc.fire('close', rowsOf(w.doc)[0]);
  assert.notEqual(w.app.model().ui.selected, null);
  w.doc.fire('keydown', w.doc.body, { key: 'Escape' });
  w.doc.fire('close', popupOf(w.doc));
  assert.equal(w.app.model().ui.selected, null);
  // The row that opened the popup is gone when it closes: no focus is given to a node that is not there.
  await open();
  const gone = w.doc.createElement('tr');
  gone.setAttribute('data-act', 'row');
  gone.setAttribute('data-key', 'nothing 1:1:1');
  click(w.doc, gone);
  w.doc.activeElement = null;
  click(w.doc, where(w.doc, 'data-act', 'close')[0] ?? popupOf(w.doc));
  assert.equal(w.doc.activeElement, null);
});

test('the table stands still while the popup is open, and takes the new lines when it closes', async () => {
  const w = await live(oneProject());
  click(w.doc, rowsOf(w.doc)[0]);
  await settle();
  const before = rowsOf(w.doc).map((n) => n.getAttribute('data-key'));
  await w.stream.push([logOf('billing', call({ command: 'while open' }), '1:6:1', -500)]);
  await w.clock.advance(FLUSH_MS * 3);
  assert.deepEqual(rowsOf(w.doc).map((n) => n.getAttribute('data-key')), before);
  assert.equal(w.app.model().data.pending, 1);
  w.doc.fire('keydown', w.doc.body, { key: 'Escape' });
  await w.clock.advance(FLUSH_MS);
  assert.equal(rowsOf(w.doc).length, before.length + 1);
  assert.equal(w.app.model().data.pending, 0);
});

// Lines of project billing, the newest first: n lines from 1:7:from on, each 10 ms older than the one before it.
const bulk = (n, from = 0, base = 1000) => Array.from({ length: n }, (_, i) => logOf('billing', call({ command: `line ${from + i}` }), `1:7:${from + i}`, base + (from + i) * 10));
const rangeOf = (w) => where(w.doc, 'class', 'range')[0].textContent;
const keysOf = (w) => rowsOf(w.doc).map((n) => n.getAttribute('data-key'));
const pagerButton = (w, act) => where(w.doc, 'data-act', act)[0];

test('pages: 100 lines a page, page 1 the newest; previous, next and the dropdown go between the pages held', async () => {
  const w = await live([...oneProject(), ...bulk(246)]);
  assert.equal(w.app.model().data.rows.length, 250);
  w.env.location.hash = '#/logs';
  w.windowListeners.get('hashchange')();
  assert.equal(rangeOf(w), '1–100 of 250');
  assert.equal(rowsOf(w.doc).length, 100);
  const all = w.app.model().data.rows.map((r) => `${r.project} ${r.at}`);
  assert.deepEqual(keysOf(w), all.slice(0, 100));
  assert.equal(pagerButton(w, 'prev').getAttribute('disabled'), '');
  // Next: page 2 is lines 101 to 200; the dropdown says so.
  click(w.doc, pagerButton(w, 'next'));
  await settle();
  assert.equal(rangeOf(w), '101–200 of 250');
  assert.deepEqual(keysOf(w), all.slice(100, 200));
  assert.equal(where(w.doc, 'data-combo', 'page').find((n) => n.tagName === 'BUTTON').textContent, 'Page 2');
  assert.equal(pagerButton(w, 'prev').getAttribute('disabled'), null);
  // The last page holds the rest (a part of a page): the lines before it are not there, and no older line is known.
  click(w.doc, pagerButton(w, 'next'));
  await settle();
  assert.equal(rangeOf(w), '201–250 of 250');
  assert.deepEqual(keysOf(w), all.slice(200));
  // The dropdown lists every page that is held, and a choice goes to it.
  click(w.doc, where(w.doc, 'data-combo', 'page').find((n) => n.tagName === 'BUTTON'));
  assert.deepEqual(where(w.doc, 'data-act', 'option').map((n) => n.textContent), ['Page 1', 'Page 2', 'Page 3']);
  click(w.doc, where(w.doc, 'data-act', 'option')[0]);
  await settle();
  assert.equal(rangeOf(w), '1–100 of 250');
  assert.deepEqual(keysOf(w), all.slice(0, 100));
  assert.equal(w.app.model().ui.anchor, null);
  // The keys of the dropdown choose a page too; previous goes back.
  keyOn(w, 'page', 'ArrowDown');
  keyOn(w, 'page', 'ArrowDown');
  keyOn(w, 'page', 'Enter');
  await settle();
  assert.equal(rangeOf(w), '101–200 of 250');
  click(w.doc, pagerButton(w, 'prev'));
  await settle();
  assert.equal(rangeOf(w), '1–100 of 250');
  // A search or a filter goes back to page 1, and pages the lines that pass.
  click(w.doc, pagerButton(w, 'next'));
  await settle();
  const field = where(w.doc, 'data-act', 'search')[0];
  field.value = 'line 1';
  w.doc.fire('input', field);
  assert.equal(w.app.model().ui.page, 1);
  assert.equal(w.app.model().ui.anchor, null);
  assert.equal(rangeOf(w), '1–100 of 111');
  field.value = '';
  w.doc.fire('input', field);
  click(w.doc, pagerButton(w, 'next'));
  await settle();
  w.app.model().ui.menu = null;
  click(w.doc, combo(w, 'project'));
  click(w.doc, where(w.doc, 'data-act', 'option').find((n) => n.getAttribute('data-value') === 'billing'));
  assert.equal(w.app.model().ui.page, 1);
  // The screen changing goes back to page 1 too.
  click(w.doc, pagerButton(w, 'next'));
  await settle();
  w.env.location.hash = '#/overview';
  w.windowListeners.get('hashchange')();
  assert.equal(w.app.model().ui.page, 1);
  assert.equal(rangeOf(w), '1–100 of 250');
});

test('on page 2 the rows stay where they are while new lines come: they are counted by the pill +N, the total grows, and page 1 has them', async () => {
  const w = await live([...oneProject(), ...bulk(246)]);
  w.env.location.hash = '#/logs';
  w.windowListeners.get('hashchange')();
  click(w.doc, pagerButton(w, 'next'));
  await settle();
  const before = rowsOf(w.doc);
  const keys = keysOf(w);
  w.doc.touched.length = 0;
  const dropdown = () => where(w.doc, 'data-combo', 'page').find((n) => n.tagName === 'BUTTON');
  assert.equal(where(w.doc, 'class', 'pill').length, 0);
  await w.stream.push(bulk(12, 0, -5000).map((line, i) => ({ ...line, at: `1:8:${i}`, command: `new ${i}` })));
  await w.clock.advance(FLUSH_MS);
  assert.equal(w.app.model().data.rows.length, 262);
  // The same rows, the same nodes, not touched; the range counts the page as it was and the total grows.
  assert.deepEqual(keysOf(w), keys);
  assert.deepEqual(rowsOf(w.doc), before);
  for (const row of before) assert.ok(!w.doc.touched.includes(row));
  assert.equal(rangeOf(w), '101–200 of 262');
  const [pill] = where(w.doc, 'class', 'pill');
  assert.equal(pill.textContent, '+12');
  assert.equal(pill.getAttribute('title'), '12 new lines are on page 1');
  assert.equal(dropdown().textContent, 'Page 2+12');
  // One more line: the pill says 1 new line. Next goes on from where the reader is: page 3 follows the rows of page 2.
  await w.stream.push([{ ...bulk(1)[0], at: '1:8:99', ms: w.app.model().now + 90_000, command: 'one more' }]);
  await w.clock.advance(FLUSH_MS);
  assert.equal(where(w.doc, 'class', 'pill')[0].textContent, '+13');
  assert.deepEqual(keysOf(w), keys);
  click(w.doc, pagerButton(w, 'next'));
  await settle();
  assert.deepEqual(keysOf(w), w.app.model().data.rows.slice(213, 313).map((r) => `${r.project} ${r.at}`));
  assert.equal(rangeOf(w), '201–250 of 263');
  // Back to page 1 shows the new lines, newest first, and the pill is gone.
  click(w.doc, pagerButton(w, 'prev'));
  click(w.doc, pagerButton(w, 'prev'));
  await settle();
  assert.deepEqual(keysOf(w), w.app.model().data.rows.slice(0, 100).map((r) => `${r.project} ${r.at}`));
  assert.ok(text(w.doc).includes('one more'));
  assert.equal(where(w.doc, 'class', 'pill').length, 0);
  assert.equal(rangeOf(w), '1–100 of 263');
  // The page is kept by its records: when the first row of the page is gone, the page starts where it started.
  click(w.doc, pagerButton(w, 'next'));
  await settle();
  const anchor = w.app.model().ui.anchor;
  w.app.model().data.rows.splice(w.app.model().data.rows.findIndex((r) => `${r.project} ${r.at}` === anchor), 1);
  click(w.doc, pagerButton(w, 'prev'));
  click(w.doc, pagerButton(w, 'next'));
  await settle();
  assert.equal(rowsOf(w.doc).length, 100);
});

test('a page that is not held yet reads older lines (once for a page), and next is off when there are no older ones', async () => {
  const older = { lines: bulk(120, 250, 1000) };
  const w = await live([...oneProject(), ...bulk(246)], { routes: { '/api/log': older } });
  w.env.location.hash = '#/logs';
  w.windowListeners.get('hashchange')();
  assert.equal(w.app.model().data.rows.length, 250);
  click(w.doc, pagerButton(w, 'next'));
  await settle();
  assert.equal(rangeOf(w), '101–200 of 250');
  assert.equal(w.fetched.filter(([path]) => path.startsWith('/api/log')).length, 0);
  // Page 3 is held in part: it reads the lines before the oldest one (of the project, from its place) and then shows its page.
  assert.equal(pagerButton(w, 'next').getAttribute('disabled'), null);
  click(w.doc, pagerButton(w, 'next'));
  await settle();
  const asked = w.fetched.filter(([path]) => path.startsWith('/api/log'));
  assert.equal(asked.length, 1);
  assert.ok(asked[0][0].startsWith('/api/log?project=billing&at='));
  assert.deepEqual(asked[0][1], { headers: { Authorization: `Bearer ${KEY}` } });
  assert.equal(w.app.model().data.rows.length, 370);
  assert.equal(rangeOf(w), '201–300 of 370');
  // Page 4 is held in part too: the read gives nothing new, so there are no older lines, and next is off.
  click(w.doc, pagerButton(w, 'next'));
  await settle();
  assert.equal(w.fetched.filter(([path]) => path.startsWith('/api/log')).length, 2);
  assert.equal(rangeOf(w), '301–370 of 370');
  assert.equal(pagerButton(w, 'next').getAttribute('disabled'), '');
  // A click on it changes nothing, and asks nothing.
  click(w.doc, pagerButton(w, 'next'));
  await settle();
  assert.equal(w.fetched.filter(([path]) => path.startsWith('/api/log')).length, 2);
  assert.equal(w.app.model().ui.page, 4);
  assert.equal(rangeOf(w), '301–370 of 370');
  // Nothing at all: next is off and nothing is asked.
  const none = await live(noProject());
  none.env.location.hash = '#/logs';
  none.windowListeners.get('hashchange')();
  click(none.doc, pagerButton(none, 'next'));
  await settle();
  assert.equal(none.fetched.length, 1);
  assert.equal(pagerButton(none, 'next').getAttribute('disabled'), '');
  // A read that throws ends it too.
  const thrown = await live(oneProject(), { routes: { '/api/log': new Error('x') } });
  thrown.env.location.hash = '#/logs';
  thrown.windowListeners.get('hashchange')();
  click(thrown.doc, pagerButton(thrown, 'next'));
  await settle();
  assert.equal(pagerButton(thrown, 'next').getAttribute('disabled'), '');
});

test('Overview and the screen of a target have the pages too, for their own lines', async () => {
  const w = await live([...manyProjects(), ...bulk(150)]);
  assert.equal(rangeOf(w), '1–100 of 156');
  click(w.doc, pagerButton(w, 'next'));
  await settle();
  assert.equal(rangeOf(w), '101–156 of 156');
  w.env.location.hash = '#/targets/billing/ssh/web1';
  w.windowListeners.get('hashchange')();
  assert.equal(w.app.model().ui.page, 1);
  // Every line of the bulk is a call of web1 (and the page cuts them at 100).
  const target = w.app.model().data.rows.filter((r) => r.project === 'billing' && r.kind === 'ssh' && r.target === 'web1');
  assert.equal(target.length, 151);
  assert.equal(rangeOf(w), '1–100 of 151');
  assert.equal(rowsOf(w.doc).length, 100);
});

test('Pretty: on at the start, the click flips it, the choice stays across records and screens, Copy copies what is shown and JSON the raw record', async () => {
  const sql = 'select a, b from t where a = 1 and b = 2 order by a';
  const record = recordOf('billing', '1:1:100', call({ tool: 'postgres_query', kind: 'pg', target: 'billing-db', query: sql }));
  const w = await live(oneProject(), { routes: { '/api/record': record } });
  w.env.location.hash = '#/logs';
  w.windowListeners.get('hashchange')();
  assert.equal(newUi('#/logs').pretty, true);
  click(w.doc, rowsOf(w.doc)[0]);
  await settle();
  const shown = () => where(w.doc, 'data-act', 'pretty')[0];
  const block = () => nodesWhere(nodesWhere(w.doc.body, (n) => n.getAttribute('class') === 'cmd')[0], (n) => n.tagName === 'PRE')[0].textContent;
  assert.equal(shown().getAttribute('aria-pressed'), 'true');
  assert.equal(shown().getAttribute('title'), 'Pretty format');
  const pretty = block();
  assert.notEqual(pretty, sql);
  click(w.doc, where(w.doc, 'data-what', 'command')[0]);
  await settle();
  assert.deepEqual(w.clipboard.text, [pretty]);
  click(w.doc, shown());
  await settle();
  assert.equal(shown().getAttribute('aria-pressed'), 'false');
  assert.equal(shown().getAttribute('title'), 'As run');
  assert.equal(shown().getAttribute('aria-label'), 'Pretty format');
  assert.equal(block(), sql);
  click(w.doc, where(w.doc, 'data-what', 'command')[0]);
  await settle();
  assert.equal(w.clipboard.text[1], sql);
  click(w.doc, where(w.doc, 'data-what', 'json')[0]);
  await settle();
  assert.deepEqual(JSON.parse(w.clipboard.text[2]), record);
  // The choice stays while the page is open: close the popup, open the record again, change screen and come back.
  click(w.doc, where(w.doc, 'data-act', 'close')[0]);
  await settle();
  w.env.location.hash = '#/overview';
  w.windowListeners.get('hashchange')();
  click(w.doc, rowsOf(w.doc)[0]);
  await settle();
  assert.equal(shown().getAttribute('aria-pressed'), 'false');
  assert.equal(block(), sql);
});

test('Settings: Table is the start, the switch shows the JSON view and back, the choice is one for the page, and Copy JSON copies exactly the shown text with [hidden] in place', async () => {
  assert.equal(newUi('#/targets').settingsView, 'table');
  const w = await live(manyProjects());
  w.env.location.hash = '#/targets/billing/pg/billing-db';
  w.windowListeners.get('hashchange')();
  const panel = () => where(w.doc, 'class', 'panel settings')[0];
  const switchOf = (value) => where(w.doc, 'data-value', value)[0];
  const shownTree = () => nodesWhere(panel(), (n) => n.tagName === 'PRE')[0].textContent;
  assert.equal(switchOf('table').getAttribute('aria-pressed'), 'true');
  assert.equal(where(w.doc, 'data-what', 'settings-json').length, 0);
  assert.ok(text(w.doc).includes('maxOutputKiB'));
  click(w.doc, switchOf('json'));
  await settle();
  assert.equal(switchOf('json').getAttribute('aria-pressed'), 'true');
  assert.equal(switchOf('table').getAttribute('aria-pressed'), 'false');
  assert.ok(shownTree().includes('"host": "[hidden]"'));
  assert.ok(!panel().textContent.includes('maxOutputKiB256'));
  click(w.doc, where(w.doc, 'data-what', 'settings-json')[0]);
  await settle();
  assert.deepEqual(w.clipboard.text, [shownTree()]);
  assert.ok(w.clipboard.text[0].includes('"host": "[hidden]"'));
  assert.equal(where(w.doc, 'data-what', 'settings-json')[0].textContent, '✓');
  // One choice for the page: another target and another screen keep it, and Table brings the rows back.
  w.env.location.hash = '#/targets/default/ssh/web2';
  w.windowListeners.get('hashchange')();
  assert.equal(switchOf('json').getAttribute('aria-pressed'), 'true');
  assert.ok(shownTree().includes('"name": "web2"'));
  w.env.location.hash = '#/overview';
  w.windowListeners.get('hashchange')();
  w.env.location.hash = '#/targets/billing/pg/billing-db';
  w.windowListeners.get('hashchange')();
  assert.equal(switchOf('json').getAttribute('aria-pressed'), 'true');
  click(w.doc, switchOf('table'));
  await settle();
  assert.equal(switchOf('table').getAttribute('aria-pressed'), 'true');
  assert.equal(where(w.doc, 'data-what', 'settings-json').length, 0);
  assert.ok(panel().textContent.includes('maxOutputKiB'));
  // A value of the button that is none of the two is Table.
  switchOf('json').setAttribute('data-value', 'later');
  click(w.doc, switchOf('later'));
  await settle();
  assert.equal(panel().textContent.includes('maxOutputKiB'), true);
});

test('Copy puts the text on the clipboard and shows a tick for a moment; a clipboard that fails shows none', async () => {
  const record = recordOf('billing', '1:1:100', call({ command: 'select 1' }));
  const w = await live(oneProject(), { routes: { '/api/record': record } });
  w.env.location.hash = '#/logs';
  w.windowListeners.get('hashchange')();
  click(w.doc, rowsOf(w.doc)[0]);
  await settle();
  click(w.doc, where(w.doc, 'data-what', 'command')[0]);
  await settle();
  assert.deepEqual(w.clipboard.text, [record.command]);
  assert.equal(where(w.doc, 'data-what', 'command')[0].textContent, '✓');
  await w.clock.advance(COPIED_MS);
  assert.equal(where(w.doc, 'data-what', 'command')[0].textContent, '');
  assert.equal(label(where(w.doc, 'data-what', 'command')[0]), 'Copy what is shown');
  assert.equal(label(where(w.doc, 'data-what', 'json')[0]), 'Copy JSON');
  assert.equal(where(w.doc, 'data-what', 'json')[0].textContent, 'JSON');
  click(w.doc, where(w.doc, 'data-what', 'json')[0]);
  await settle();
  assert.deepEqual(JSON.parse(w.clipboard.text[1]), record);
  const bad = await live(oneProject(), { routes: { '/api/record': record }, clipboard: { text: [], fail: true } });
  bad.env.location.hash = '#/logs';
  bad.windowListeners.get('hashchange')();
  click(bad.doc, rowsOf(bad.doc)[0]);
  await settle();
  click(bad.doc, where(bad.doc, 'data-what', 'command')[0]);
  await settle();
  assert.equal(where(bad.doc, 'data-what', 'command')[0].textContent, '');
});

test('the choices of Agents, a secret opened and closed and a click elsewhere', async () => {
  const w = await live(manyProjects());
  w.env.location.hash = '#/agents';
  w.windowListeners.get('hashchange')();
  const pick = (group, value) => click(w.doc, nodesWhere(w.doc.body, (n) => n.getAttribute('data-group') === group && n.getAttribute('data-value') === value)[0]);
  pick('program', 'json');
  assert.ok(text(w.doc).includes('"mcpServers"'));
  pick('program', 'claude');
  pick('machine', 'other');
  pick('project', 'billing');
  assert.ok(text(w.doc).includes('ksproxy-billing'));
  click(w.doc, where(w.doc, 'data-what', 'agent')[0]);
  await settle();
  assert.ok(w.clipboard.text[0].includes('Bearer TOKEN'));
  w.env.location.hash = '#/secrets';
  w.windowListeners.get('hashchange')();
  const first = () => where(w.doc, 'data-act', 'secret')[0];
  click(w.doc, first());
  assert.ok(text(w.doc).includes('Forget'));
  click(w.doc, first());
  assert.ok(!text(w.doc).includes('Forget'));
});

test('a change of the address changes the screen and clears what the table held', async () => {
  const w = await live();
  assert.equal(w.app.model().ui.route.screen, 'overview');
  const cell = rowsOf(w.doc)[0];
  w.doc.fire('mouseover', cell);
  assert.equal(w.app.model().ui.hold.pointer, true);
  w.env.location.hash = '#/targets/billing/pg/billing-db';
  w.windowListeners.get('hashchange')();
  assert.deepEqual(w.app.model().ui.route, { screen: 'targets', project: 'billing', kind: 'pg', name: 'billing-db' });
  assert.equal(w.app.model().ui.hold.pointer, false);
  assert.ok(text(w.doc).includes('billing/billing-db'));
  // A line that was open belongs to the screen it was opened on.
  click(w.doc, rowsOf(w.doc)[0]);
  assert.ok(w.app.model().ui.selected !== null);
  w.env.location.hash = '#/logs';
  w.windowListeners.get('hashchange')();
  assert.equal(w.app.model().ui.selected, null);
  assert.equal(w.app.model().ui.record, null);
  assert.equal(popupOf(w.doc).open, false);
});

test('the clock moves the charts now and then, and a live page keeps one timer for it', async () => {
  const w = await live();
  const created = w.doc.created;
  await w.clock.advance(REFRESH_MS * 3);
  assert.ok(w.doc.created >= created);
  assert.equal(w.app.model().now, w.clock.now());
  await w.stream.end();
  await w.app.done;
});

test('the entry app.js starts the page with what the browser has', async () => {
  const w = world({ answers: [streamAnswer()], hash: `#k=${KEY}` });
  const names = ['document', 'window', 'location', 'history', 'sessionStorage', 'navigator', 'fetch', 'setTimeout', 'clearTimeout', 'matchMedia'];
  const saved = Object.fromEntries(names.map((name) => [name, Object.getOwnPropertyDescriptor(globalThis, name)]));
  const set = (name, value) => Object.defineProperty(globalThis, name, { value, configurable: true, writable: true });
  const storage = new Map();
  set('document', w.doc);
  set('window', w.env.win);
  set('location', w.location);
  set('history', w.env.history);
  set('sessionStorage', { getItem: (k) => storage.get(k) ?? null, setItem: (k, v) => storage.set(k, v) });
  const written = [];
  set('navigator', { clipboard: { writeText: async (t) => { written.push(t); } } });
  const calls = [];
  set('fetch', async (path, options) => { calls.push([path, options]); return { status: 401, ok: false }; });
  set('setTimeout', w.clock.setTimeout);
  set('clearTimeout', w.clock.clearTimeout);
  set('matchMedia', w.env.matchMedia);
  try {
    await import('../src/web/page/app.js');
    await settle();
    assert.equal(calls[0][0], '/api/stream');
    assert.deepEqual(calls[0][1], { headers: { Authorization: `Bearer ${KEY}` } });
    assert.ok(text(w.doc).includes('Key needed'));
    assert.equal(storage.get('ksproxy-key'), KEY);
    // The clipboard, the clock and the timers of the entry are those of the browser.
    w.location.hash = '#/agents';
    w.windowListeners.get('hashchange')();
    click(w.doc, where(w.doc, 'data-what', 'agent')[0]);
    await settle();
    assert.deepEqual(written, ['']);
    await w.clock.advance(REFRESH_MS);
  } finally {
    for (const [name, descriptor] of Object.entries(saved)) {
      if (descriptor === undefined) delete globalThis[name];
      else Object.defineProperty(globalThis, name, descriptor);
    }
  }
});

test('Enter and Space open a focused row, and a secret; other keys on a row do nothing; the focus in the table holds new lines', async () => {
  const record = recordOf('billing', '1:1:100', call({ command: 'select 1', from: 'this machine' }));
  const w = await live(manyProjects(), { routes: { '/api/record': record } });
  const row = rowsOf(w.doc)[0];
  assert.equal(row.getAttribute('tabindex'), '0');
  const box = nodesWhere(w.doc.body, (n) => n.getAttribute('data-hold') !== null)[0];
  w.doc.fire('focusin', row);
  assert.equal(w.app.model().ui.hold.focus, true);
  for (const key of ['Enter', ' ']) {
    const event = w.doc.fire('keydown', row, { key });
    assert.equal(event.defaultPrevented, true);
    await settle();
    assert.equal(w.app.model().ui.selected, `${w.app.model().data.rows[0].project} ${w.app.model().data.rows[0].at}`);
  }
  assert.equal(w.app.model().ui.record.command, record.command);
  // A key on something that is no row does nothing; a held table lets nothing in, and lets it in when the focus leaves.
  assert.equal(w.doc.fire('keydown', w.doc.body, { key: 'Enter' }).defaultPrevented, false);
  await w.stream.push([logOf('billing', call({ command: 'while focused' }), '1:6:1', 0)]);
  await w.clock.advance(FLUSH_MS);
  assert.equal(rowsOf(w.doc).length, 6);
  assert.ok(box);
  w.doc.fire('focusout', row);
  // The popup of the line is open, which holds the table too: the new line comes when it closes.
  assert.equal(rowsOf(w.doc).length, 6);
  w.doc.fire('keydown', w.doc.body, { key: 'Escape' });
  assert.equal(rowsOf(w.doc).length, 7);
  w.env.location.hash = '#/secrets';
  w.windowListeners.get('hashchange')();
  const secret = where(w.doc, 'data-act', 'secret')[0];
  assert.equal(secret.getAttribute('tabindex'), '0');
  w.doc.fire('keydown', secret, { key: 'Enter' });
  assert.ok(text(w.doc).includes('Forget'));
});

test('a stream that answers 200 and ends at once keeps the waits growing; the pause and the store of an old connection do not leak', async () => {
  const empty1 = streamAnswer();
  const empty2 = streamAnswer();
  const real = streamAnswer();
  const w = world({ answers: [empty1, empty2, real] });
  const app = start(w.env);
  await settle();
  await empty1.end();
  await app.done;
  const streams = () => w.fetched.filter(([p]) => p === '/api/stream').length;
  await w.clock.advance(1000);
  await settle();
  assert.equal(streams(), 2);
  await empty2.end();
  await settle();
  // The second wait is 2 s, not 1 s: no line came, so nothing reset it.
  await w.clock.advance(1999);
  assert.equal(streams(), 2);
  await w.clock.advance(1);
  await settle();
  assert.equal(streams(), 3);
  // Paused stays paused over a new connection, and the timer of an old store does not make the new one live.
  app.model().data.paused = true;
  await real.push(oneProject());
  await real.end();
  await settle();
  assert.equal(app.model().data.paused, true);
});

test('a timer of the picture of an old connection does not make the store of a new one live', async () => {
  const first = streamAnswer();
  const second = streamAnswer();
  const w = world({ answers: [first, second] });
  const app = start(w.env);
  await settle();
  await first.push(oneProject());
  await first.end();
  await app.done;
  await w.clock.advance(1000);
  await settle();
  assert.equal(app.model().data.live, false);
  await w.clock.advance(PICTURE_MS);
  assert.equal(app.model().data.live, true);
  await second.push(noProject());
});

test('Full paths toggles by click and by keyboard focus order, and puts the paths into the copied text', async () => {
  const w = await live(manyProjects());
  w.env.location.hash = '#/agents';
  w.windowListeners.get('hashchange')();
  const full = () => where(w.doc, 'data-act', 'full')[0];
  assert.equal(full().tagName, 'BUTTON');
  assert.equal(full().getAttribute('role'), 'switch');
  assert.equal(full().getAttribute('aria-checked'), 'false');
  assert.ok(!text(w.doc).includes('/opt/node/bin/node'));
  click(w.doc, full());
  assert.equal(full().getAttribute('aria-checked'), 'true');
  assert.ok(text(w.doc).includes('/opt/node/bin/node --disable-sigusr1 /opt/ksproxy/bin/ksproxy.js mcp --all-projects'));
  click(w.doc, where(w.doc, 'data-what', 'agent')[0]);
  await settle();
  assert.ok(w.clipboard.text[0].includes('/opt/ksproxy/bin/ksproxy.js'));
  w.env.location.hash = '#/overview';
  w.windowListeners.get('hashchange')();
  assert.ok(!text(w.doc).includes('/opt/node/bin/node'));
  w.env.location.hash = '#/agents';
  w.windowListeners.get('hashchange')();
  click(w.doc, full());
  assert.equal(full().getAttribute('aria-checked'), 'false');
  assert.ok(!text(w.doc).includes('/opt/node/bin/node'));
});

test('a new connection keeps the width of the Name column; a longer name grows it once', async () => {
  const first = streamAnswer();
  const second = streamAnswer();
  const w = world({ answers: [first, second] });
  const app = start(w.env);
  await settle();
  await first.push(oneProject());
  await w.clock.advance(PICTURE_MS);
  assert.equal(app.model().data.nameWidth, 'billing/invoices-api'.length);
  await first.push([logOf('billing', call({ target: 'a-much-longer-target-name' }), '1:9:1', 0)]);
  await w.clock.advance(FLUSH_MS);
  assert.equal(app.model().data.nameWidth, 'billing/a-much-longer-target-name'.length);
  await first.end();
  await app.done;
  await w.clock.advance(1000);
  await settle();
  await second.push(noProject());
  assert.equal(app.model().data.nameWidth, 'billing/a-much-longer-target-name'.length);
  assert.equal(app.model().data.rows.length, 0);
});

// ------------------------------------------------------------------------------------------------------ the dropdowns

const combo = (w, id) => where(w.doc, 'data-combo', id).find((n) => n.tagName === 'BUTTON');
const keyOn = (w, id, key, extra = {}) => w.doc.fire('keydown', combo(w, id), { key, ...extra });
const menuOf = (w) => w.app.model().ui.menu;
const optionNodes = (w) => where(w.doc, 'data-act', 'option');

test('the keys on a dropdown: open, move, choose, close, and the browser is told to leave the keys alone', async () => {
  const w = await live(manyProjects());
  assert.equal(menuOf(w), null);
  // A closed list opens on the chosen value; nothing else happens to the page.
  const down = keyOn(w, 'project', 'ArrowDown');
  assert.equal(down.defaultPrevented, true);
  assert.deepEqual(menuOf(w), { id: 'project', active: 0, typed: '', at: 0 });
  assert.equal(combo(w, 'project').getAttribute('aria-expanded'), 'true');
  assert.equal(optionNodes(w).length, 4);
  assert.equal(optionNodes(w)[0].scrolledIntoView.length, 1);
  keyOn(w, 'project', 'ArrowDown');
  keyOn(w, 'project', 'ArrowDown');
  assert.equal(combo(w, 'project').getAttribute('aria-activedescendant'), 'dd-project-2');
  const active = where(w.doc, 'data-active', '');
  assert.deepEqual(active.map((n) => n.textContent), ['default']);
  assert.deepEqual(active[0].scrolledIntoView, [{ block: 'nearest' }]);
  keyOn(w, 'project', 'ArrowUp');
  keyOn(w, 'project', 'End');
  assert.equal(menuOf(w).active, 3);
  keyOn(w, 'project', 'Home');
  assert.equal(menuOf(w).active, 0);
  keyOn(w, 'project', 'ArrowDown');
  keyOn(w, 'project', 'ArrowDown');
  // Enter chooses and closes; the filter is the page's filter, and the button keeps the focus.
  const enter = keyOn(w, 'project', 'Enter');
  assert.equal(enter.defaultPrevented, true);
  assert.equal(menuOf(w), null);
  assert.equal(w.app.model().ui.filters.project, 'default');
  assert.equal(rowsOf(w.doc).length, 2);
  assert.equal(combo(w, 'project').textContent, 'default');
  assert.equal(optionNodes(w).length, 0);
  // Space opens on the chosen value and chooses.
  keyOn(w, 'project', ' ');
  assert.equal(menuOf(w).active, 2);
  keyOn(w, 'project', 'Home');
  keyOn(w, 'project', ' ');
  assert.equal(w.app.model().ui.filters.project, '');
  assert.equal(rowsOf(w.doc).length, 6);
  // The same on the filters of the other screens.
  keyOn(w, 'status', 'ArrowDown');
  assert.equal(menuOf(w).id, 'status');
  keyOn(w, 'status', 'End');
  keyOn(w, 'status', 'Enter');
  assert.equal(w.app.model().ui.filters.status, 'ok');
});

test('Escape closes an open list and nothing else; Tab closes it and the browser moves the focus; a closed list leaves both keys to the page', async () => {
  const w = await live(manyProjects());
  w.app.model().ui.selected = 'billing 1:1:100';
  keyOn(w, 'name', 'ArrowDown');
  const escape = keyOn(w, 'name', 'Escape');
  assert.equal(escape.defaultPrevented, true);
  assert.equal(menuOf(w), null);
  assert.equal(w.app.model().ui.selected, 'billing 1:1:100');
  assert.equal(w.app.model().ui.filters.name, '');
  // Closed: Escape is the page's Escape, which closes the line that is open.
  const again = keyOn(w, 'name', 'Escape');
  assert.equal(again.defaultPrevented, false);
  assert.equal(w.app.model().ui.selected, null);
  keyOn(w, 'status', 'ArrowDown');
  keyOn(w, 'status', 'ArrowDown');
  const tab = keyOn(w, 'status', 'Tab');
  assert.equal(tab.defaultPrevented, false);
  assert.equal(menuOf(w), null);
  assert.equal(w.app.model().ui.filters.status, '');
  assert.equal(keyOn(w, 'status', 'Tab').defaultPrevented, false);
  // A key that is not for the dropdown does what it does for the page: the key / goes to the search field.
  assert.equal(keyOn(w, 'status', 'Shift').defaultPrevented, false);
  assert.equal(keyOn(w, 'status', 'a', { ctrlKey: true }).defaultPrevented, false);
  const slash = keyOn(w, 'status', '/');
  assert.equal(slash.defaultPrevented, true);
  assert.equal(w.doc.activeElement, w.doc.body.find('[data-act="search"]'));
  assert.equal(menuOf(w), null);
  // Enter on another button of the page (Pause) is not a key of a dropdown.
  assert.equal(w.doc.fire('keydown', where(w.doc, 'data-act', 'pause')[0], { key: 'Enter' }).defaultPrevented, false);
});

test('Escape in a search field on page 2 empties it and goes back to page 1; the key / closes an open list', async () => {
  const w = await live([...oneProject(), ...bulk(246)]);
  w.env.location.hash = '#/logs';
  w.windowListeners.get('hashchange')();
  const field = w.doc.body.find('[data-act="search"]');
  field.valueText = '.';
  w.doc.fire('input', field);
  click(w.doc, pagerButton(w, 'next'));
  await settle();
  assert.equal(rangeOf(w), '101–200 of 249');
  w.doc.fire('keydown', field, { key: 'Escape' });
  assert.equal(w.app.model().ui.search.logs, '');
  assert.equal(w.app.model().ui.page, 1);
  assert.equal(rangeOf(w), '1–100 of 250');
  // A list is open on a filter: / closes it and the focus goes to the search.
  click(w.doc, where(w.doc, 'data-combo', 'status').find((n) => n.tagName === 'BUTTON'));
  assert.notEqual(w.app.model().ui.menu, null);
  const slash = w.doc.fire('keydown', where(w.doc, 'data-combo', 'status').find((n) => n.tagName === 'BUTTON'), { key: '/' });
  assert.equal(slash.defaultPrevented, true);
  assert.equal(w.app.model().ui.menu, null);
  assert.equal(w.doc.activeElement, w.doc.body.find('[data-act="search"]'));
});

test('type-ahead on the button: letters open the list on the option, letters in time go together, and after a pause they start again', async () => {
  const w = await live(manyProjects());
  keyOn(w, 'project', 'd');
  assert.equal(menuOf(w).active, 2);
  assert.equal(menuOf(w).typed, 'd');
  keyOn(w, 'project', 'x');
  assert.equal(menuOf(w).active, 2);
  assert.equal(menuOf(w).typed, 'dx');
  await w.clock.advance(TYPE_MS);
  keyOn(w, 'project', 's');
  assert.equal(menuOf(w).active, 3);
  await w.clock.advance(TYPE_MS);
  keyOn(w, 'project', 'b');
  assert.equal(menuOf(w).active, 1);
  keyOn(w, 'project', 'Enter');
  assert.equal(w.app.model().ui.filters.project, 'billing');
  // Secrets: a space among the letters is a letter.
  w.env.location.hash = '#/secrets';
  w.windowListeners.get('hashchange')();
  for (const key of ['n', 'o', 't', ' ']) keyOn(w, 'secret-state', key);
  assert.equal(menuOf(w).typed, 'not ');
  assert.equal(menuOf(w).active, 3);
  keyOn(w, 'secret-state', 'Enter');
  assert.equal(w.app.model().ui.secretFilters.state, 'not used');
  assert.equal(combo(w, 'secret-state').textContent, 'not used');
});

test('a list that became shorter while it was open: the keys keep to the last option', async () => {
  const w = await live(manyProjects());
  w.app.model().ui.menu = { id: 'project', active: 40, typed: '', at: 0 };
  keyOn(w, 'project', 'ArrowDown');
  assert.equal(menuOf(w).active, 3);
  w.app.model().ui.menu = { id: 'project', active: 40, typed: '', at: 0 };
  keyOn(w, 'project', 'Enter');
  assert.equal(w.app.model().ui.filters.project, 'shop');
});

test('the pointer: the button opens and closes the list, an option chooses, a click outside closes, another button changes the list, the screen changing closes', async () => {
  const w = await live(manyProjects());
  click(w.doc, combo(w, 'project'));
  assert.equal(menuOf(w).id, 'project');
  assert.equal(optionNodes(w).length, 4);
  click(w.doc, combo(w, 'project'));
  assert.equal(menuOf(w), null);
  assert.equal(optionNodes(w).length, 0);
  // A click outside any dropdown closes the list, on a node without an action, on the document, and on a line (which opens as it does).
  click(w.doc, combo(w, 'name'));
  click(w.doc, w.doc.body);
  assert.equal(menuOf(w), null);
  assert.equal(optionNodes(w).length, 0);
  click(w.doc, combo(w, 'name'));
  click(w.doc, rowsOf(w.doc)[0]);
  assert.equal(menuOf(w), null);
  assert.ok(w.app.model().ui.selected !== null);
  // Another button takes the list over; an option of the open list chooses; the open list does not hold when the screen changes.
  click(w.doc, combo(w, 'name'));
  click(w.doc, combo(w, 'status'));
  assert.equal(menuOf(w).id, 'status');
  click(w.doc, optionNodes(w).find((n) => n.textContent === 'DENIED'));
  assert.equal(w.app.model().ui.filters.status, 'DENIED');
  assert.equal(menuOf(w), null);
  click(w.doc, combo(w, 'status'));
  w.env.location.hash = '#/agents';
  w.windowListeners.get('hashchange')();
  assert.equal(menuOf(w), null);
});

test('the key up of the space on a button of a dropdown is not given to the browser, so that it does not click the button again', async () => {
  const w = await live(manyProjects());
  assert.equal(w.doc.fire('keyup', combo(w, 'project'), { key: ' ' }).defaultPrevented, true);
  assert.equal(w.doc.fire('keyup', combo(w, 'project'), { key: 'Enter' }).defaultPrevented, false);
  assert.equal(w.doc.fire('keyup', where(w.doc, 'data-act', 'pause')[0], { key: ' ' }).defaultPrevented, false);
  assert.equal(w.doc.fire('keyup', w.doc.body, { key: ' ' }).defaultPrevented, false);
});

test('Theme: the button in the top bar cycles System, Light, Dark and System, says the choice, and keeps it through the store of the theme', async () => {
  const w = await live(oneProject(), { theme: { value: 'light', set: [] } });
  const button = () => where(w.doc, 'data-act', 'theme')[0];
  // The choice kept earlier is the one shown at the start.
  assert.equal(button().getAttribute('aria-label'), 'Theme: Light');
  assert.equal(button().getAttribute('title'), 'Theme: Light');
  click(w.doc, button());
  await settle();
  assert.equal(button().getAttribute('aria-label'), 'Theme: Dark');
  click(w.doc, button());
  await settle();
  assert.equal(button().getAttribute('aria-label'), 'Theme: System');
  click(w.doc, button());
  await settle();
  assert.equal(button().getAttribute('aria-label'), 'Theme: Light');
  assert.deepEqual(w.theme.set, ['dark', 'system', 'light']);
  assert.equal(newUi('#/logs').theme, 'system');
});

test('a link of Rules (no rule, ksproxy check) opens Logs on the denied calls of its target, with the search emptied and page 1', async () => {
  const refused = (command, at) => logOf('billing', call({ decision: 'refused', short: 'not on allowlist', command, kind: 'pg', target: 'billing-db' }), `1:7:${at}`, 1000 + at);
  const w = await live([...manyProjects(), refused('drop table x', 1)]);
  w.env.location.hash = '#/targets/billing/pg/billing-db';
  w.windowListeners.get('hashchange')();
  const links = where(w.doc, 'data-act', 'rule-denied');
  assert.deepEqual(links.map((n) => n.textContent), ['No rule', 'ksproxy check']);
  assert.deepEqual(links.map((n) => [n.tagName, n.getAttribute('href')]), [['A', '#/logs'], ['A', '#/logs']]);
  // Something is left over: a search of the logs, another filter, page 2.
  w.app.model().ui.search.logs = 'something';
  w.app.model().ui.filters.status = 'ok';
  w.app.model().ui.page = 2;
  click(w.doc, links[1]);
  const { ui } = w.app.model();
  assert.deepEqual(ui.filters, { project: 'billing', name: 'billing/billing-db', status: 'DENIED' });
  assert.equal(ui.search.logs, '');
  assert.equal(ui.page, 1);
  assert.equal(w.env.location.hash, '#/logs');
  // The address changed: Logs is shown, and its filters show the choices.
  w.windowListeners.get('hashchange')();
  assert.equal(w.app.model().ui.route.screen, 'logs');
  assert.deepEqual(['project', 'name', 'status'].map((id) => combo(w, id).textContent), ['billing', 'billing/billing-db', 'DENIED']);
  assert.equal(rowsOf(w.doc).length, 1);
});

// ------------------------------------------------------------------------------------------------ the panels of the left column

const toggleOf = (w, key) => where(w.doc, 'data-panel', key)[0];
const open = (w, key) => toggleOf(w, key).getAttribute('aria-expanded');
const TARGET = '#/targets/billing/pg/billing-db';

async function onTarget(options = {}) {
  const w = await live(manyProjects(), options);
  w.env.location.hash = TARGET;
  w.windowListeners.get('hashchange')();
  return w;
}

test('the heading of a panel folds it: the click changes aria-expanded and the body, and the choice is given to the store', async () => {
  const w = await onTarget();
  const keys = where(w.doc, 'data-act', 'panel').map((n) => n.getAttribute('data-panel'));
  assert.deepEqual(keys.slice(0, 2), [groupKeyOf('billing'), groupKeyOf('default')]);
  assert.deepEqual(keys.slice(2), ['rules', 'allow', 'block', 'settings', 'secrets']);
  assert.ok(keys.every((key) => open(w, key) === 'true'));
  click(w.doc, toggleOf(w, 'rules'));
  assert.equal(open(w, 'rules'), 'false');
  assert.equal(w.doc.body.findAll((n) => n.getAttribute('id') === 'body-rules')[0].getAttribute('hidden'), '');
  assert.equal(w.doc.body.findAll((n) => n.getAttribute('id') === 'body-secrets')[0].getAttribute('hidden'), null);
  assert.deepEqual(w.held.sets, [{ c: ['rules'], o: [] }]);
  // Allow keeps its own state under the folded panel; a second click opens the panel again and nothing is kept.
  assert.equal(open(w, 'allow'), 'true');
  click(w.doc, toggleOf(w, 'rules'));
  assert.equal(open(w, 'rules'), 'true');
  assert.deepEqual(w.held.sets.at(-1), { c: [], o: [] });
  // A project group folds, and the search stays.
  click(w.doc, toggleOf(w, groupKeyOf('billing')));
  assert.equal(open(w, groupKeyOf('billing')), 'false');
  assert.equal(where(w.doc, 'data-act', 'search').length, 1);
  assert.deepEqual(w.app.model().ui.panels, { c: [groupKeyOf('billing')], o: [] });
});

test('what the store holds at the start is what the page shows, and on a phone Settings and Secrets start closed unless a saved choice says open', async () => {
  const saved = await onTarget({ panels: { c: ['block', groupKeyOf('default')], o: [] } });
  assert.deepEqual(['block', 'rules', groupKeyOf('default')].map((key) => open(saved, key)), ['false', 'true', 'false']);
  const phone = await onTarget({ phone: true });
  assert.deepEqual(['settings', 'secrets', 'rules', 'allow'].map((key) => open(phone, key)), ['false', 'false', 'true', 'true']);
  // The phone opens one: the open choice is kept, and the other stays closed; a click again closes it and drops the choice.
  click(phone.doc, toggleOf(phone, 'settings'));
  assert.equal(open(phone, 'settings'), 'true');
  assert.deepEqual(phone.held.sets, [{ c: [], o: ['settings'] }]);
  click(phone.doc, toggleOf(phone, 'settings'));
  assert.deepEqual(phone.held.sets.at(-1), { c: [], o: [] });
  // A saved choice beats the phone: opened stays open, and a panel closed by the person stays closed.
  const kept = await onTarget({ phone: true, panels: { c: ['rules'], o: ['secrets'] } });
  assert.deepEqual(['rules', 'secrets', 'settings'].map((key) => open(kept, key)), ['false', 'true', 'false']);
  // The page asks the screen with the width of a phone.
  assert.equal(newUi('#/targets').phone, false);
  assert.equal(phone.app.model().ui.phone, true);
});

test('a rule is a button that sets ui.ruleOpen and changes nothing that shows', async () => {
  const w = await onTarget();
  const rules = where(w.doc, 'data-act', 'rule');
  assert.deepEqual(rules.map((n) => n.getAttribute('data-rule')), ['allow[0]', 'allow[1]', 'block[0]']);
  assert.equal(w.app.model().ui.ruleOpen, null);
  const before = w.doc.body.textContent;
  click(w.doc, rules[2]);
  assert.equal(w.app.model().ui.ruleOpen, 'block[0]');
  assert.equal(w.doc.body.textContent, before);
  click(w.doc, where(w.doc, 'data-act', 'rule')[0]);
  assert.equal(w.app.model().ui.ruleOpen, 'allow[0]');
});
