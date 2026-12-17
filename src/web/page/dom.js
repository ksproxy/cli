// Makes nodes from a tree of plain arrays, ['td', { class: 'time' }, '14:01:50'], and changes only what differs. A tree is
// [tag, attributes?, ...children]; a child is a text, a number or another tree, and null, undefined and false are left
// out. Text is only ever set with textContent: no markup is parsed anywhere, so the text of an agent stays text. A tree
// whose children are all texts is one text; mixed texts are wrapped in a span. The attribute key stands for the node and
// is never written: a node with a key is found again wherever it moved, and a node that stays is not touched.
//
// The seven names of SVG shapes below are made with createElementNS: they are the icons of icons.js, drawn from data. They
// take attributes only (setAttribute): no style text and no markup.

// The name of the SVG space. It is a name that the browser needs to know the shapes: it is never fetched, and it is the only
// address-looking text in the files of the page (test/web-page-safety.test.js lets this one literal stand in this file).
export const SVG_NAMESPACE = 'http://www.w3.org/2000/svg';
// The only tags that are made in that space.
export const SVG_TAGS = new Set(['svg', 'path', 'circle', 'rect', 'line', 'polyline', 'g']);

// What the page knows of each node it made: its key, attributes, style and text.
const info = new WeakMap();

// An attribute of a tree that could run code or style from text: refused.
const FORBIDDEN = /^(on|srcdoc$)/i;
// Not written as attributes: the key stands for the node, and the style is set property by property.
const SPECIAL = new Set(['key', 'style']);

function parse(tree) {
  const [tag, second, ...rest] = tree;
  const given = second instanceof Object && !Array.isArray(second);
  const all = (given ? rest : [second, ...rest]).filter((one) => one !== undefined && one !== null && one !== false);
  const attrs = given ? second : {};
  if (all.every((one) => !Array.isArray(one))) return { tag, attrs, text: all.join(''), items: null };
  return { tag, attrs, text: null, items: all.map((one) => (Array.isArray(one) ? one : ['span', {}, one])) };
}

// The style of a node: each property that differs is set, with el.style.x = value, and one that is gone is emptied.
function patchStyle(node, before, next) {
  for (const name of Object.keys(before)) {
    if (!Object.hasOwn(next, name)) node.style[name] = '';
  }
  for (const [name, value] of Object.entries(next)) {
    if (before[name] !== value) node.style[name] = value;
  }
}

function setAttribute(node, name, value) {
  if (name === 'value') {
    if (node.value !== value) node.value = value;
  } else if (value === false || value === null || value === undefined) {
    node.removeAttribute(name);
  } else {
    node.setAttribute(name, value === true ? '' : String(value));
  }
}

function check(attrs) {
  for (const [name, value] of Object.entries(attrs)) {
    if (FORBIDDEN.test(name) || (name === 'style' && typeof value === 'string')) throw new Error(`attribute not allowed: ${name}`);
    if (name === 'href' && !String(value).startsWith('#')) throw new Error('only a place of this page can be a link');
  }
}

function patchAttributes(node, state, next) {
  check(next);
  for (const name of Object.keys(state.attrs)) {
    if (!SPECIAL.has(name) && !Object.hasOwn(next, name)) setAttribute(node, name, null);
  }
  for (const [name, value] of Object.entries(next)) {
    if (!SPECIAL.has(name) && state.attrs[name] !== value) setAttribute(node, name, value);
  }
  const style = next.style ?? {};
  patchStyle(node, state.style, style);
  state.attrs = next;
  state.style = style;
}

function patchNode(doc, node, parsed) {
  const state = info.get(node);
  if (parsed.items === null) {
    if (state.mode !== 'text' || state.text !== parsed.text) node.textContent = parsed.text;
    state.mode = 'text';
    state.text = parsed.text;
  } else {
    if (state.mode === 'text' && state.text !== '') node.textContent = '';
    state.mode = 'items';
    patchChildren(doc, node, parsed.items);
  }
  // After the children: a select takes its value only when its options are there.
  patchAttributes(node, state, parsed.attrs);
}

function create(doc, parsed) {
  const node = SVG_TAGS.has(parsed.tag) ? doc.createElementNS(SVG_NAMESPACE, parsed.tag) : doc.createElement(parsed.tag);
  info.set(node, {
    key: parsed.attrs.key, attrs: {}, style: {}, mode: 'text', text: '',
  });
  patchNode(doc, node, parsed);
  return node;
}

// Makes the children of parent the nodes of trees, in order. An old node is used again when its key is the same, or when
// it has no key, stands at the place and has the same tag. Nodes that are not used any more are removed at the end.
function patchChildren(doc, parent, trees) {
  const byKey = new Map();
  for (const child of parent.childNodes) {
    const key = info.get(child).key;
    if (key !== undefined) byKey.set(key, child);
  }
  let cursor = parent.firstChild;
  for (const tree of trees) {
    const parsed = parse(tree);
    const key = parsed.attrs.key;
    let node = key === undefined ? cursor : byKey.get(key);
    byKey.delete(key);
    if (node === null || node === undefined || node.tagName.toLowerCase() !== parsed.tag
      || (key === undefined && info.get(node).key !== undefined)) {
      node = create(doc, parsed);
      parent.insertBefore(node, cursor);
    } else {
      patchNode(doc, node, parsed);
      if (node === cursor) cursor = cursor.nextSibling;
      else parent.insertBefore(node, cursor);
    }
  }
  while (cursor !== null) {
    const next = cursor.nextSibling;
    parent.removeChild(cursor);
    cursor = next;
  }
}

// Makes the children of parent (the body of the page) the nodes of trees.
export function patch(doc, parent, trees) {
  if (!info.has(parent)) {
    // Whatever stood there before is not ours.
    parent.textContent = '';
    info.set(parent, {
      key: undefined, attrs: {}, style: {}, mode: 'items', text: '',
    });
  }
  patchChildren(doc, parent, trees);
}
