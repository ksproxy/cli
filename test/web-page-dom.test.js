import test from 'node:test';
import assert from 'node:assert/strict';
import { SVG_NAMESPACE, SVG_TAGS, patch } from '../src/web/page/dom.js';
import { ICON_NAMES, icon } from '../src/web/page/icons.js';
import { FakeDocument } from './page-dom.js';

// dom.js makes nodes from trees of arrays and changes only what differs.

const tr = (key, text) => ['tr', { key }, ['td', {}, text]];

test('a tree becomes nodes, with text only set as text and the first body emptied', () => {
  const doc = new FakeDocument();
  patch(doc, doc.body, [['div', { class: 'a', title: 'x', hidden: true }, ['p', 'one'], 'loose', 7, null, false, undefined, ['b']]]);
  const div = doc.body.childNodes[0];
  assert.equal(div.tagName, 'DIV');
  assert.equal(div.getAttribute('class'), 'a');
  assert.equal(div.getAttribute('hidden'), '');
  assert.deepEqual(div.childNodes.map((n) => n.tagName), ['P', 'SPAN', 'SPAN', 'B']);
  assert.equal(div.textContent, 'oneloose7');
  assert.equal(doc.body.text, '');
});

test('markup in a text stays text, and a tag, an attribute or an address from text is not made', () => {
  const doc = new FakeDocument();
  const evil = '<img src=x onerror=alert(1)>‮</p><script>1</script>';
  patch(doc, doc.body, [['p', evil]]);
  assert.equal(doc.body.childNodes.length, 1);
  assert.equal(doc.body.childNodes[0].childNodes.length, 0);
  assert.equal(doc.body.childNodes[0].textContent, evil);
  for (const attrs of [{ onclick: 'x' }, { onError: 'x' }, { srcdoc: 'x' }, { style: 'color: red' }, { href: 'https://example.com/' }, { href: 'javascript:1' }]) {
    assert.throws(() => patch(doc, doc.body, [['a', attrs, 'x']]), /attribute refused|a link/, JSON.stringify(attrs));
  }
  patch(doc, doc.body, [['a', { href: '#/targets' }, 'x']]);
  assert.equal(doc.body.childNodes[0].getAttribute('href'), '#/targets');
});

test('a node that stays is not touched; a changed text, attribute and style are the only writes', () => {
  const doc = new FakeDocument();
  const tree = (text, cls, height) => [['div', { class: cls, style: { height } }, ['span', {}, text], ['em', {}, 'fixed']]];
  patch(doc, doc.body, tree('a', 'x', '10%'));
  const div = doc.body.childNodes[0];
  const [span, em] = div.childNodes;
  doc.touched.length = 0;
  patch(doc, doc.body, tree('a', 'x', '10%'));
  assert.deepEqual(doc.touched, []);
  patch(doc, doc.body, tree('b', 'y', '20%'));
  assert.deepEqual([...new Set(doc.touched)].sort((p, q) => p.tagName.localeCompare(q.tagName)), [div, span].sort((p, q) => p.tagName.localeCompare(q.tagName)));
  assert.equal(doc.body.childNodes[0], div);
  assert.equal(div.childNodes[1], em);
  assert.equal(div.styleValues.height, '20%');
  assert.equal(span.textContent, 'b');
});

test('an attribute that is gone is removed, and so is a style property', () => {
  const doc = new FakeDocument();
  patch(doc, doc.body, [['p', { title: 't', class: 'c', style: { height: '1px', width: '2px' } }, 'x']]);
  const p = doc.body.childNodes[0];
  patch(doc, doc.body, [['p', { class: null, style: { width: '2px' } }, 'x']]);
  assert.equal(p.getAttribute('title'), null);
  assert.equal(p.getAttribute('class'), null);
  assert.equal(p.styleValues.height, '');
  patch(doc, doc.body, [['p', {}, 'x']]);
  assert.equal(p.styleValues.width, '');
});

test('an input keeps its node and its value while its tree says the same value; a select takes its value after its options', () => {
  const doc = new FakeDocument();
  const tree = (value) => [['div', {}, ['input', { value }], ['select', { value }, ['option', { value: 'a' }, 'a'], ['option', { value: 'b' }, 'b']]]];
  patch(doc, doc.body, tree('b'));
  const [input, select] = doc.body.childNodes[0].childNodes;
  assert.equal(input.value, 'b');
  assert.equal(select.value, 'b');
  input.valueText = 'typed';
  doc.touched.length = 0;
  patch(doc, doc.body, tree('typed'));
  assert.deepEqual(doc.touched.filter((n) => n === input), []);
  assert.equal(doc.body.childNodes[0].childNodes[0], input);
});

test('rows with keys: new rows go in front, the rows that stay are the same nodes and are not touched, gone rows go', () => {
  const doc = new FakeDocument();
  const table = (keys) => [['table', {}, ['tbody', ...keys.map((k) => tr(k, `row ${k}`))]]];
  patch(doc, doc.body, table(['b', 'c', 'd']));
  const tbody = doc.body.childNodes[0].childNodes[0];
  const [b, c, d] = tbody.childNodes;
  doc.touched.length = 0;
  patch(doc, doc.body, table(['a', 'b', 'c', 'd']));
  assert.equal(tbody.childNodes.length, 4);
  assert.deepEqual(tbody.childNodes.slice(1), [b, c, d]);
  for (const stays of [b, c, d]) assert.ok(!doc.touched.includes(stays));
  patch(doc, doc.body, table(['b', 'd']));
  assert.deepEqual(tbody.childNodes, [b, d]);
  patch(doc, doc.body, table(['d', 'b']));
  assert.deepEqual(tbody.childNodes, [d, b]);
  patch(doc, doc.body, table(['d', 'd']));
  assert.equal(tbody.childNodes.length, 2);
  assert.equal(tbody.childNodes[0], d);
});

test('a node of another tag is replaced, a text becomes children and children become a text, and keyed and plain nodes mix', () => {
  const doc = new FakeDocument();
  patch(doc, doc.body, [['p', 'text']]);
  const p = doc.body.childNodes[0];
  patch(doc, doc.body, [['div', {}, 'text']]);
  assert.notEqual(doc.body.childNodes[0], p);
  const div = doc.body.childNodes[0];
  patch(doc, doc.body, [['div', {}, ['b', {}, 'x'], 'y']]);
  assert.equal(doc.body.childNodes[0], div);
  assert.equal(div.textContent, 'xy');
  patch(doc, doc.body, [['div', {}, 'plain']]);
  assert.equal(div.childNodes.length, 0);
  assert.equal(div.textContent, 'plain');
  patch(doc, doc.body, [['div', {}, '']]);
  assert.equal(div.textContent, '');
  patch(doc, doc.body, [['div', { key: 'k' }, 'x'], ['div', {}, 'y'], ['div', { key: 'z' }, 'w']]);
  patch(doc, doc.body, [['div', {}, 'y'], ['div', { key: 'z' }, 'w']]);
  assert.deepEqual(doc.body.childNodes.map((n) => n.textContent), ['y', 'w']);
  patch(doc, doc.body, [['div', { key: 'z' }, 'w'], ['div', {}, 'q']]);
  assert.deepEqual(doc.body.childNodes.map((n) => n.textContent), ['w', 'q']);
  patch(doc, doc.body, []);
  assert.equal(doc.body.childNodes.length, 0);
});

test('the seven SVG names are made in the SVG space with attributes only; every other tag is made as before', () => {
  assert.equal(SVG_NAMESPACE, 'http://www.w3.org/2000/svg');
  assert.deepEqual([...SVG_TAGS].sort(), ['circle', 'g', 'line', 'path', 'polyline', 'rect', 'svg']);
  const doc = new FakeDocument();
  patch(doc, doc.body, [['span', {}, ['svg', { viewBox: '0 0 24 24', class: 'icon' }, ['g', {}, ['circle', { cx: 1, cy: 2, r: 3 }]], ['path', { d: 'M0 0' }], ['rect', { width: 4 }], ['line', { x1: 0 }], ['polyline', { points: '0 0' }]]]]);
  const svg = doc.body.childNodes[0].childNodes[0];
  assert.equal(svg.tagName, 'svg');
  assert.equal(svg.space, SVG_NAMESPACE);
  assert.equal(svg.getAttribute('viewBox'), '0 0 24 24');
  assert.deepEqual(svg.childNodes.map((n) => n.tagName), ['g', 'path', 'rect', 'line', 'polyline']);
  assert.ok(svg.childNodes.every((n) => n.space === SVG_NAMESPACE));
  assert.equal(doc.body.childNodes[0].space, undefined);
  // The same shapes again touch nothing; another shape in the same place is made new; a style as text or an event is refused.
  doc.touched.length = 0;
  patch(doc, doc.body, [['span', {}, ['svg', { viewBox: '0 0 24 24', class: 'icon' }, ['g', {}, ['circle', { cx: 1, cy: 2, r: 3 }]], ['path', { d: 'M0 0' }], ['rect', { width: 4 }], ['line', { x1: 0 }], ['polyline', { points: '0 0' }]]]]);
  assert.equal(doc.touched.length, 0);
  patch(doc, doc.body, [['span', {}, ['svg', { viewBox: '0 0 24 24', class: 'icon' }, ['rect', { width: 4 }]]]]);
  assert.deepEqual(doc.body.childNodes[0].childNodes[0].childNodes.map((n) => n.tagName), ['rect']);
  assert.throws(() => patch(doc, doc.body, [['svg', { onload: 'x' }]]), /attribute refused/);
  assert.throws(() => patch(doc, doc.body, [['svg', { style: 'fill: red' }]]), /attribute refused/);
  // A tag that is not in the list is made as an HTML element, also when it is a SVG name such as use or script.
  patch(doc, doc.body, [['use', {}], ['script', {}]]);
  assert.ok(doc.body.childNodes.every((n) => n.space === undefined));
});

test('icons: a name gives a tree of SVG shapes that follows the colour of the text, hidden from a screen reader', () => {
  assert.deepEqual(ICON_NAMES, ['search', 'filter', 'chevron', 'pause', 'play', 'copy', 'check', 'cross', 'key', 'left', 'right', 'lines', 'sun', 'moon', 'monitor', 'terminal', 'flask', 'info', 'braces',
    ...['ssh', 'kube', 'loc', 'web', 'cmd', 'es', 'mq', 'rds', 'pg', 'my', 'ora', 'sqlt', 'mgo', 'cass', 'kfk', 'mcp', 'ms', 'fwd', 'other'].map((name) => `k-${name}`)]);
  const doc = new FakeDocument();
  for (const name of ICON_NAMES) {
    const tree = icon(name);
    assert.deepEqual(tree, icon(name));
    patch(doc, doc.body, [tree]);
    const svg = doc.body.childNodes[0];
    assert.equal(svg.tagName, 'svg');
    assert.equal(svg.getAttribute('class'), `icon i-${name}`);
    assert.equal(svg.getAttribute('aria-hidden'), 'true');
    assert.equal(svg.getAttribute('viewBox'), '0 0 24 24');
    // Colour only as currentColor: no colour of its own, no style, no text.
    const all = JSON.stringify(tree);
    assert.ok(!/#[0-9a-f]{3}|rgb|style|http/i.test(all), name);
    assert.ok(all.includes('currentColor'), name);
    assert.equal(svg.textContent, '');
    assert.ok(svg.childNodes.length > 0);
  }
  // The size is 18 as a rule, and the info icon of the page is 24.
  assert.equal(icon('info')[1].width, 18);
  assert.deepEqual([icon('info', 24)[1].width, icon('info', 24)[1].height], [24, 24]);
  assert.throws(() => icon('toString'), /unknown icon/);
  assert.throws(() => icon('nothing'), /unknown icon: nothing/);
});
