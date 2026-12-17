import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import vm from 'node:vm';
import { THEMES, nextTheme, readTheme, themeStore } from '../src/web/page/theme.js';

// A document with a cookie that works like the one of a browser for one name, a root with attributes, and nothing else.
function fakeDoc({ cookie = '', blocked = false } = {}) {
  const attributes = new Map();
  const writes = [];
  return {
    attributes,
    writes,
    documentElement: { setAttribute: (k, v) => attributes.set(k, v), removeAttribute: (k) => attributes.delete(k) },
    get cookie() {
      if (blocked) throw new Error('no cookie');
      return cookie;
    },
    set cookie(text) {
      if (blocked) throw new Error('no cookie');
      writes.push(text);
      cookie = text.startsWith('ksproxy-theme=;') ? '' : text.split(';')[0];
    },
  };
}

test('readTheme: light or dark when the cookie holds it, else system, also among other cookies and for a wrong value', () => {
  assert.equal(readTheme(''), 'system');
  assert.equal(readTheme('ksproxy-theme=light'), 'light');
  assert.equal(readTheme('a=1; ksproxy-theme=dark; b=2'), 'dark');
  assert.equal(readTheme('ksproxy-theme=blue'), 'system');
  assert.equal(readTheme('xksproxy-theme=dark'), 'system');
  assert.equal(readTheme('ksproxy-theme=darker'), 'system');
});

test('nextTheme goes System, Light, Dark and round', () => {
  assert.deepEqual(THEMES, ['system', 'light', 'dark']);
  assert.deepEqual(['system', 'light', 'dark', 'system'].map(nextTheme), ['light', 'dark', 'system', 'light']);
});

test('the store: Light and Dark set data-theme and a cookie of one year for the same site; System removes both; get reads the cookie', () => {
  const doc = fakeDoc();
  const store = themeStore(doc);
  assert.equal(store.get(), 'system');
  store.set('dark');
  assert.equal(doc.attributes.get('data-theme'), 'dark');
  assert.equal(doc.writes[0], 'ksproxy-theme=dark; Max-Age=31536000; Path=/; SameSite=Strict');
  assert.equal(store.get(), 'dark');
  store.set('light');
  assert.equal(doc.attributes.get('data-theme'), 'light');
  assert.equal(themeStore(doc).get(), 'light');
  store.set('system');
  assert.equal(doc.attributes.has('data-theme'), false);
  assert.equal(doc.writes[2], 'ksproxy-theme=; Max-Age=0; Path=/; SameSite=Strict');
  assert.equal(themeStore(doc).get(), 'system');
  // Nothing else is in the cookie: no key, no address, no name.
  assert.ok(doc.writes.every((text) => /^ksproxy-theme=(light|dark|); Max-Age=\d+; Path=\/; SameSite=Strict$/.test(text)));
});

test('a browser that gives no cookie: the choice holds for the page, and nothing fails', () => {
  const doc = fakeDoc({ blocked: true });
  const store = themeStore(doc);
  assert.equal(store.get(), 'system');
  store.set('dark');
  assert.equal(doc.attributes.get('data-theme'), 'dark');
  assert.equal(store.get(), 'dark');
});

test('theme-init.js, before the first draw: a cookie with light or dark sets data-theme; none, or another value, leaves it', async () => {
  const file = new URL('../src/web/page/theme-init.js', import.meta.url);
  // As the browser runs it: a classic script, in a context with a document.
  const viaScript = (cookie) => {
    const attributes = new Map();
    vm.runInNewContext(fs.readFileSync(file, 'utf8'), { document: { cookie, documentElement: { setAttribute: (k, v) => attributes.set(k, v) } } });
    return [...attributes];
  };
  assert.deepEqual(viaScript('ksproxy-theme=dark'), [['data-theme', 'dark']]);
  assert.deepEqual(viaScript('x=1; ksproxy-theme=light'), [['data-theme', 'light']]);
  assert.deepEqual(viaScript(''), []);
  assert.deepEqual(viaScript('ksproxy-theme=blue'), []);
  assert.deepEqual(viaScript('ksproxy-theme=darker'), []);
  // The same file as a module of this test, so that it is counted.
  const attributes = new Map();
  globalThis.document = { cookie: 'a=1; ksproxy-theme=dark', documentElement: { setAttribute: (k, v) => attributes.set(k, v) } };
  try {
    await import('../src/web/page/theme-init.js');
  } finally {
    delete globalThis.document;
  }
  assert.deepEqual([...attributes], [['data-theme', 'dark']]);
});
