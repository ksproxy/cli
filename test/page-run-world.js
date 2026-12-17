import { PICTURE_MS } from '../src/web/page/run.js';
import { FakeDocument, fakeClock, nodesWhere } from './page-dom.js';
import { NOW, panelEnv } from './page-world.js';

// The stand-ins of the browser for the tests of run.js, shared by the files that test the life of the page: the key, a stream that
// the test feeds, the environment (document, clock, fetch that the test answers, storage, clipboard, theme, panels) and a few finders.

export const KEY = 'ab'.repeat(32);
export const settle = () => new Promise((resolve) => { setImmediate(resolve); });
export const encoder = new TextEncoder();

// An answer of the stream that the test feeds.
export function streamAnswer(status = 200) {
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
export function world({ hash = `#k=${KEY}`, answers = [streamAnswer()], routes = {}, storage = new Map(), clipboard = { text: [] }, theme = { value: 'system', set: [] }, panels = { c: [], o: [] }, phone = false } = {}) {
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
      // A function answers each request itself: it gets the path and the options, and gives { status, json } (or throws, or never answers).
      if (typeof route[1] === 'function') {
        const answer = await route[1](path, options);
        return { ok: answer.status === 200, status: answer.status, json: async () => { if (answer.broken) throw new Error('not json'); return answer.json; } };
      }
      return { ok: true, status: 200, json: async () => route[1] };
    },
    setTimeout: clock.setTimeout,
    clearTimeout: clock.clearTimeout,
    now: clock.now,
  };
  return { env, doc, clock, fetched, replaced, windowListeners, storage, location, clipboard, theme, held: stand.held };
}

export const where = (doc, attr, value) => nodesWhere(doc.body, (n) => n.getAttribute(attr) === value);
export const click = (doc, node) => doc.fire('click', node);
export const rowsOf = (doc) => where(doc, 'data-act', 'row');
export const text = (doc) => doc.body.textContent;
// The name of a button that is an icon: its aria-label. Its visible text is only the count, or nothing.
export const label = (node) => node.getAttribute('aria-label');
// The popup: the dialog of the page, which is open while a line is opened.
export const popupOf = (doc) => where(doc, 'data-popup', '')[0];
