import test from 'node:test';
import assert from 'node:assert/strict';
import {
  MAX_ITEMS, PHONE_CLOSED, cookieOf, groupKey, isOpen, newPanels, panelStore, panelText, readPanels, toggled,
} from '../src/web/page/panels.js';
import { ruleParts } from '../src/web/page/rule-parts.js';

// A document with a cookie that works like the one of a browser for one name, and nothing else.
function fakeDoc({ cookie = '', blocked = false } = {}) {
  const writes = [];
  return {
    writes,
    get cookie() {
      if (blocked) throw new Error('no cookie');
      return cookie;
    },
    set cookie(text) {
      if (blocked) throw new Error('no cookie');
      writes.push(text);
      cookie = text.startsWith('ksproxy-panels=;') ? '' : text.split(';')[0];
    },
  };
}

test('readPanels: the closed and the opened keys of the cookie, also among other cookies; what is not understood is dropped', () => {
  assert.deepEqual(readPanels(''), newPanels());
  assert.deepEqual(readPanels('ksproxy-panels=c:rules.c:allow.o:settings'), { c: ['rules', 'allow'], o: ['settings'] });
  assert.deepEqual(readPanels('a=1; ksproxy-panels=c:g1a2b3c; b=2'), { c: ['g1a2b3c'], o: [] });
  // Garbled: wrong prefix, no key, a key with a capital or too long, a doubled item, a key in both lists (closed wins), no dot.
  assert.deepEqual(readPanels('ksproxy-panels=x:rules.c:.c:Rules.c:abcdefghi.c:a.c:a.o:a.o:b.junk.c:1a'), { c: ['a'], o: ['b'] });
  assert.deepEqual(readPanels('xksproxy-panels=c:rules'), newPanels());
  assert.deepEqual(readPanels('ksproxy-panels='), newPanels());
  // Only so many items are read.
  const many = Array.from({ length: 100 }, (_, i) => `c:k${i}`).join('.');
  assert.equal(readPanels(`ksproxy-panels=${many}`).c.length, MAX_ITEMS);
});

test('the cookie: compact, one year, the same site only; empty choices remove it; at most MAX_ITEMS items', () => {
  assert.equal(panelText({ c: ['rules', 'allow'], o: ['settings'] }), 'c:rules.c:allow.o:settings');
  assert.equal(cookieOf({ c: ['rules'], o: ['secrets'] }), 'ksproxy-panels=c:rules.o:secrets; Max-Age=31536000; Path=/; SameSite=Strict');
  assert.equal(cookieOf(newPanels()), 'ksproxy-panels=; Max-Age=0; Path=/; SameSite=Strict');
  assert.equal(panelText({ c: Array.from({ length: 100 }, (_, i) => `k${i}`), o: [] }).split('.').length, MAX_ITEMS);
  // What is written is what is read.
  const panels = { c: ['rules', 'g0a1b2c'], o: ['settings'] };
  assert.deepEqual(readPanels(cookieOf(panels).split(';')[0]), panels);
});

test('groupKey: g and six hex digits, the same for a name each time, different for different names, and no name in it', () => {
  assert.match(groupKey('billing'), /^g[0-9a-f]{6}$/);
  assert.equal(groupKey('billing'), groupKey('billing'));
  assert.notEqual(groupKey('billing'), groupKey('shop'));
  assert.match(groupKey(''), /^g[0-9a-f]{6}$/);
  assert.ok(!groupKey('billing').includes('billing'));
  // A key is a key of the cookie.
  assert.deepEqual(readPanels(`ksproxy-panels=c:${groupKey('billing')}`).c, [groupKey('billing')]);
});

test('isOpen and toggled: open at the start, but Settings and Secrets on a phone; only a state that differs from the start is kept', () => {
  assert.deepEqual(PHONE_CLOSED, ['settings', 'secrets']);
  const none = newPanels();
  assert.deepEqual(['rules', 'allow', 'block', 'settings', 'secrets', 'g000000'].map((k) => isOpen(none, k, false)), [true, true, true, true, true, true]);
  assert.deepEqual(['rules', 'allow', 'block', 'settings', 'secrets', 'g000000'].map((k) => isOpen(none, k, true)), [true, true, true, false, false, true]);
  assert.equal(isOpen({ c: ['rules'], o: [] }, 'rules', false), false);
  assert.equal(isOpen({ c: [], o: ['settings'] }, 'settings', true), true);
  // The same key in both: closed wins.
  assert.equal(isOpen({ c: ['rules'], o: ['rules'] }, 'rules', false), false);
  assert.deepEqual(toggled(none, 'rules', false), { c: ['rules'], o: [] });
  assert.deepEqual(toggled({ c: ['rules'], o: [] }, 'rules', false), none);
  assert.deepEqual(toggled(none, 'settings', true), { c: [], o: ['settings'] });
  assert.deepEqual(toggled({ c: [], o: ['settings'] }, 'settings', true), none);
  assert.deepEqual(toggled(none, 'rules', true), { c: ['rules'], o: [] });
  // The other keys stay, and the old lists are not changed.
  const before = { c: ['allow'], o: ['secrets'] };
  assert.deepEqual(toggled(before, 'rules', false), { c: ['allow', 'rules'], o: ['secrets'] });
  assert.deepEqual(before, { c: ['allow'], o: ['secrets'] });
});

test('the store: set writes the cookie, get reads it; a browser that gives no cookie keeps the choice for the page', () => {
  const doc = fakeDoc();
  const store = panelStore(doc);
  assert.deepEqual(store.get(), newPanels());
  store.set({ c: ['rules'], o: [] });
  assert.deepEqual(doc.writes, ['ksproxy-panels=c:rules; Max-Age=31536000; Path=/; SameSite=Strict']);
  assert.deepEqual(panelStore(doc).get(), { c: ['rules'], o: [] });
  store.set(newPanels());
  assert.equal(doc.writes[1], 'ksproxy-panels=; Max-Age=0; Path=/; SameSite=Strict');
  assert.deepEqual(panelStore(doc).get(), newPanels());
  // Only the panels are in the cookie: no name, no key, no address.
  assert.ok(doc.writes.every((text) => /^ksproxy-panels=[a-z0-9:.]*; Max-Age=\d+; Path=\/; SameSite=Strict$/.test(text)));
  const blocked = panelStore(fakeDoc({ blocked: true }));
  assert.deepEqual(blocked.get(), newPanels());
  blocked.set({ c: ['block'], o: [] });
  assert.deepEqual(blocked.get(), { c: ['block'], o: [] });
});

test('ruleParts: every form of docs/RULES.md', () => {
  const kinds = (rule) => ruleParts(rule).map(({ text, kind }) => `${kind}:${text}`);
  assert.deepEqual(kinds('df -h'), ['plain:df', 'plain:-h']);
  assert.deepEqual(kinds('systemctl status *'), ['plain:systemctl', 'plain:status', 'wild:*']);
  assert.deepEqual(kinds('journalctl -u myapp ...'), ['plain:journalctl', 'plain:-u', 'plain:myapp', 'rest:...']);
  assert.deepEqual(kinds('get pods -l \\*'), ['plain:get', 'plain:pods', 'plain:-l', 'plain:\\*']);
  assert.deepEqual(kinds('regex(\\./run\\.sh)'), ['regex:regex(\\./run\\.sh)']);
  assert.deepEqual(kinds('regex(systemctl (is-active|is-enabled) (nginx|myapp))'), ['regex:regex(systemctl (is-active|is-enabled) (nginx|myapp))']);
  // ... is a rest only as the last word; * and ... inside a word are plain; regex( without a closing ) is words.
  assert.deepEqual(kinds('... x'), ['plain:...', 'plain:x']);
  assert.deepEqual(kinds('a* ...b ** x...'), ['plain:a*', 'plain:...b', 'plain:**', 'plain:x...']);
  assert.deepEqual(kinds('regex(abc'), ['plain:regex(abc']);
  assert.deepEqual(kinds('regex (a)'), ['plain:regex', 'plain:(a)']);
  // A regex may hold spaces, a new line and more than one ), and is one part; space around a rule and between words goes.
  assert.deepEqual(kinds('  regex(a\nb)(c)  '), ['regex:regex(a\nb)(c)']);
  assert.deepEqual(kinds('  get   pods  *  '), ['plain:get', 'plain:pods', 'wild:*']);
  assert.deepEqual(kinds('*'), ['wild:*']);
  assert.deepEqual(kinds('...'), ['rest:...']);
  assert.deepEqual(kinds(''), []);
});
