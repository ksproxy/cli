import test from 'node:test';
import assert from 'node:assert/strict';
import { COPIED_MS, PICTURE_MS, REFRESH_MS, retryAfter, start, takeKey } from '../src/web/page/run.js';
import { FLUSH_MS } from '../src/web/page/store.js';
import { TYPE_MS } from '../src/web/page/dropdown.js';
import { FakeDocument, fakeClock, nodesWhere } from './page-dom.js';
import { NOW, call, logOf, manyProjects, noProject, oneProject, recordOf } from './page-world.js';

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
function world({ hash = `#k=${KEY}`, answers = [streamAnswer()], routes = {}, storage = new Map(), clipboard = { text: [] } } = {}) {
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
  return { env, doc, clock, fetched, replaced, windowListeners, storage, location, clipboard };
}

const where = (doc, attr, value) => nodesWhere(doc.body, (n) => n.getAttribute(attr) === value);
const click = (doc, node) => doc.fire('click', node);
const rowsOf = (doc) => where(doc, 'data-act', 'row');
const text = (doc) => doc.body.textContent;
// The name of a button that is an icon: its aria-label. Its visible text is only the count, or nothing.
const label = (node) => node.getAttribute('aria-label');
const panelOf = (doc) => where(doc, 'class', 'panel record')[0];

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

test('500 new lines in 10 seconds change the table at most 5 times, and no row that stays is touched', async () => {
  const w = await live();
  const body = nodesWhere(w.doc.body, (n) => n.tagName === 'TBODY')[0];
  const before = [...body.childNodes];
  assert.equal(before.length, 4);
  w.doc.touched.length = 0;
  let changes = 0;
  let last = [...body.childNodes];
  // The records come at 0, 20, 40 ... 9,980 ms: the changes in these 10 seconds are those before the 10,000th ms.
  for (let n = 0; n < 500; n += 1) {
    await w.stream.push([logOf('billing', call({ command: `burst ${n}` }), `1:9:${n}`, 0)]);
    await w.clock.advance(20);
    const now = [...body.childNodes];
    if (now.length !== last.length && n < 499) changes += 1;
    last = now;
  }
  assert.ok(changes <= 5, `${changes} changes of the table`);
  assert.ok(changes >= 4);
  for (const row of before) assert.ok(!w.doc.touched.includes(row), 'a row that stays was touched');
  assert.equal(body.childNodes.length, 4 + 500 - (last.length === 504 ? 0 : 500 - (last.length - 4)));
  await w.clock.advance(FLUSH_MS);
  assert.equal(body.childNodes.length, 504);
  assert.deepEqual(body.childNodes.slice(-4), before);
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

test('a click on a row reads its whole record, and a second click before the answer wins', async () => {
  const record = recordOf('billing', '1:1:100', call({ command: 'select count(*) from invoices', from: 'this machine' }));
  const w = await live(oneProject(), { routes: { '/api/record?project=billing&at=1%3A1%3A100': record, '/api/record?project=billing&at=1%3A1%3A200': { ...record, command: 'second' } } });
  click(w.doc, w.doc.body);
  click(w.doc, rowsOf(w.doc)[0]);
  await settle();
  assert.equal(w.fetched.at(-1)[0], '/api/record?project=billing&at=1%3A1%3A100');
  assert.deepEqual(w.fetched.at(-1)[1], { headers: { Authorization: `Bearer ${KEY}` } });
  assert.ok(text(w.doc).includes('this machine'));
  assert.ok(panelOf(w.doc) !== undefined);
  assert.equal(where(w.doc, 'class', 'sel').length, 1);
  // Escape closes the record and gives the focus back to the row; with no record open it does nothing.
  const opener = rowsOf(w.doc)[0];
  w.doc.activeElement = null;
  w.doc.fire('keydown', w.doc.body, { key: 'Escape' });
  assert.equal(w.app.model().ui.selected, null);
  assert.equal(w.app.model().ui.record, null);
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
  // A record that the server does not have: no answer, but the panel shows the cells of the line at once, no dead click.
  click(w.doc, rowsOf(w.doc)[2]);
  assert.equal(w.app.model().ui.record, null);
  assert.ok(panelOf(w.doc).textContent.includes(w.app.model().data.rows[2].command));
  await settle();
  assert.equal(w.app.model().ui.record, null);
  assert.ok(panelOf(w.doc).textContent.includes(w.app.model().data.rows[2].command));
  const t = await live(oneProject(), { routes: { '/api/record': new Error('down') } });
  click(t.doc, rowsOf(t.doc)[0]);
  await settle();
  assert.equal(t.app.model().ui.record, null);
});

test('Older reads the lines before the oldest row; a failed read or none new ends it', async () => {
  const older = { lines: [logOf('billing', call({ command: 'older one' }), '1:0:1', 90_000), logOf('billing', call({ command: 'older two' }), '1:0:2', 80_000)] };
  const w = await live(oneProject(), { routes: { '/api/log?project=billing&at=1%3A1%3A400': older } });
  w.env.location.hash = '#/logs';
  w.windowListeners.get('hashchange')();
  const button = () => where(w.doc, 'data-act', 'older')[0];
  click(w.doc, button());
  await settle();
  assert.equal(rowsOf(w.doc).length, 6);
  assert.equal(button().getAttribute('disabled'), null);
  // The next read has no route: it fails, and the button is disabled.
  click(w.doc, button());
  await settle();
  assert.equal(rowsOf(w.doc).length, 6);
  assert.equal(button().getAttribute('disabled'), '');
  click(w.doc, button());
  await settle();
  const none = await live(noProject());
  none.env.location.hash = '#/logs';
  none.windowListeners.get('hashchange')();
  click(none.doc, where(none.doc, 'data-act', 'older')[0]);
  await settle();
  assert.equal(none.fetched.length, 1);
  const thrown = await live(oneProject(), { routes: { '/api/log': new Error('x') } });
  thrown.env.location.hash = '#/logs';
  thrown.windowListeners.get('hashchange')();
  click(thrown.doc, where(thrown.doc, 'data-act', 'older')[0]);
  await settle();
  assert.equal(where(thrown.doc, 'data-act', 'older')[0].getAttribute('disabled'), '');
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
  assert.equal(label(where(w.doc, 'data-what', 'command')[0]), 'Copy');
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

test('the choices of Agents, a secret opened and closed, Check and a click elsewhere', async () => {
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
  // Check: nothing, then list_targets, then LIST and the time of the line of an agent that came after the click.
  assert.equal(where(w.doc, 'class', 'seen')[0].textContent, '');
  click(w.doc, where(w.doc, 'data-act', 'check')[0]);
  assert.equal(where(w.doc, 'class', 'seen')[0].textContent, 'list_targets');
  await w.stream.push([logOf('billing', { event: 'list' }, '1:5:5', 100)]);
  assert.equal(where(w.doc, 'class', 'seen')[0].textContent, 'list_targets');
  const listed = logOf('billing', { event: 'list' }, '1:5:6', -1000);
  await w.stream.push([listed]);
  assert.equal(where(w.doc, 'class', 'seen')[0].textContent, `LIST ${listed.time}`);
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
  assert.equal(panelOf(w.doc), undefined);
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
  const names = ['document', 'window', 'location', 'history', 'sessionStorage', 'navigator', 'fetch', 'setTimeout', 'clearTimeout'];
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
  assert.equal(full().getAttribute('aria-pressed'), 'false');
  assert.ok(!text(w.doc).includes('/opt/node/bin/node'));
  click(w.doc, full());
  assert.equal(full().getAttribute('aria-pressed'), 'true');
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
  assert.equal(full().getAttribute('aria-pressed'), 'false');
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

test('a line opened under the fold is brought into view once, as far as needed; one in view is not moved', async () => {
  const record = recordOf('billing', '1:1:100', call({ command: 'select 1' }));
  const w = await live(oneProject(), { routes: { '/api/record': record } });
  w.env.win.innerHeight = 800;
  const panel = () => where(w.doc, 'data-record', '')[0];
  // The panel is in view (a wide screen): nothing is scrolled.
  click(w.doc, rowsOf(w.doc)[0]);
  const seen = panel();
  assert.deepEqual(seen.scrolledIntoView, []);
  await settle();
  assert.deepEqual(panel().scrolledIntoView, []);
  w.doc.fire('keydown', w.doc.body, { key: 'Escape' });
  // Below the fold (a narrow screen): the panel is made once, when the row opens, and scrolled once, not again when the record comes.
  // (The panel may reuse the node of another panel that stood in its place, so every node answers for the screen.)
  const order = [];
  const proto = Object.getPrototypeOf(w.doc.body);
  const originals = [proto.getBoundingClientRect, proto.scrollIntoView];
  proto.getBoundingClientRect = () => ({ top: 1500, bottom: 1900 });
  proto.scrollIntoView = (options) => order.push(options);
  click(w.doc, rowsOf(w.doc)[0]);
  assert.deepEqual(order, [{ block: 'nearest' }]);
  await settle();
  assert.deepEqual(order, [{ block: 'nearest' }]);
  assert.equal(w.app.model().ui.record.command, record.command);
  // Escape closes it and gives the focus back to the row.
  w.doc.activeElement = null;
  w.doc.fire('keydown', w.doc.body, { key: 'Escape' });
  assert.equal(w.doc.activeElement, rowsOf(w.doc)[0]);
  // A click on a row that is not there opens no panel, so nothing is scrolled.
  const fake = w.doc.createElement('tr');
  fake.setAttribute('data-act', 'row');
  fake.setAttribute('data-key', 'nothing 1:1:1');
  click(w.doc, fake);
  assert.deepEqual(order, [{ block: 'nearest' }]);
  [proto.getBoundingClientRect, proto.scrollIntoView] = originals;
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
